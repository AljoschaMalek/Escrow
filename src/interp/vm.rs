//! Stage 5b — Control-Flow Graph Virtual Machine (Interpreter).
//!
//! Executes verified [`ControlFlowGraph`] basic blocks against [`SimulatedHeap`].
//! Every stack slot carries an explicit `initialized` flag that simultaneously serves as:
//! 1. The runtime **drop flag** for conditional `free?` instructions created by Drop Elaboration.
//! 2. A sanity check catching any impossible read/move/double-drop as an ICE.
//!
//! # Real Rust Counterpart
//! Corresponds to Miri (`miri`), the MIR interpreter used to verify Rust's operational semantics.

use std::collections::BTreeMap;

use crate::cfg::ir::*;
use crate::diag::{Diagnostic, ErrorKind, SourceMap, Span};
use crate::frontend::ast::{BinOp, UnaryOp};
use crate::interp::heap::{Address, HeapEvent, HeapStats, HeapValue, SimulatedHeap};
use crate::sema::core_tree::{BuiltinFn, Callee, FnId, VarId};

/// Runtime pointer to a specific local slot in an active call frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotAddr {
    pub frame_idx: usize,
    pub var: VarId,
}

/// Runtime value held in a stack slot or struct field.
#[derive(Debug, Clone)]
pub enum Value {
    Uninit,
    Void,
    Int(i64),
    Bool(bool),
    HeapRef(Address),
    Ref(SlotAddr),
}

#[derive(Debug, Clone)]
struct Slot {
    value: Value,
    /// Doubles as the runtime drop flag for `Free { conditional: true }`.
    initialized: bool,
}

impl Slot {
    fn uninit() -> Self {
        Self {
            value: Value::Uninit,
            initialized: false,
        }
    }

    fn set(&mut self, value: Value) {
        self.value = value;
        self.initialized = true;
    }

    fn take(&mut self) -> Value {
        self.initialized = false;
        std::mem::replace(&mut self.value, Value::Uninit)
    }
}

struct Frame {
    fn_id: FnId,
    slots: Vec<Slot>,
}

/// Result of executing a verified program in Stage 5.
#[derive(Debug, Clone)]
pub struct RunReport {
    pub stdout: Vec<String>,
    pub heap_stats: HeapStats,
    pub heap_trace_text: String,
    pub heap_trace_json: String,
    pub heap_events: Vec<HeapEvent>,
}

/// Execute `program` starting at `program.main_fn`.
pub fn run(
    program: &CfgProgram,
    source_map: &SourceMap,
    print_stdout: bool,
) -> Result<RunReport, Diagnostic> {
    let mut vm = Vm {
        program,
        heap: SimulatedHeap::new(),
        frames: Vec::new(),
        stdout: Vec::new(),
        print_stdout,
    };

    let main_ret = vm
        .exec_function(program.main_fn, Vec::new(), None)
        .map_err(|d| d.attach_source_map(source_map))?;

    // If `main` returned a heap-backed value, free it cleanly (though main normally returns void/int).
    if let Value::HeapRef(addr) = main_ret {
        vm.heap
            .free(addr, None)
            .map_err(|d| d.attach_source_map(source_map))?;
    }

    let heap_stats = vm
        .heap
        .verify_no_leaks()
        .map_err(|d| d.attach_source_map(source_map))?;

    Ok(RunReport {
        stdout: vm.stdout,
        heap_stats,
        heap_trace_text: vm.heap.format_trace(),
        heap_trace_json: vm.heap.format_json(),
        heap_events: vm.heap.events().to_vec(),
    })
}

struct Vm<'a> {
    program: &'a CfgProgram,
    heap: SimulatedHeap,
    frames: Vec<Frame>,
    stdout: Vec<String>,
    print_stdout: bool,
}

impl<'a> Vm<'a> {
    fn exec_function(
        &mut self,
        fn_id: FnId,
        args: Vec<Value>,
        call_span: Option<Span>,
    ) -> Result<Value, Diagnostic> {
        const MAX_CALL_DEPTH: usize = 256;
        if self.frames.len() >= MAX_CALL_DEPTH {
            return Err(Diagnostic::new(
                ErrorKind::InternalCompilerError,
                "runtime error: maximum call stack depth exceeded",
                call_span,
            ));
        }

        let cfg = self.program.get_fn(fn_id);
        let mut slots = vec![Slot::uninit(); cfg.vars.len()];
        for (&param_var, arg_val) in cfg.params.iter().zip(args.into_iter()) {
            slots[param_var.0 as usize].set(arg_val);
        }

        let frame_idx = self.frames.len();
        self.frames.push(Frame { fn_id, slots });

        let mut cur_block = cfg.entry;
        let result = loop {
            let bb = cfg.block(cur_block);

            for inst in &bb.instructions {
                self.exec_inst(frame_idx, cfg, &inst.kind, inst.span)?;
            }

            match &bb.terminator {
                Terminator::Goto(next) => cur_block = *next,
                Terminator::Branch {
                    cond,
                    then_block,
                    else_block,
                } => {
                    let val = self.read_slot(frame_idx, *cond, bb.term_span)?;
                    match val {
                        Value::Bool(true) => cur_block = *then_block,
                        Value::Bool(false) => cur_block = *else_block,
                        _ => {
                            return Err(Diagnostic::new(
                                ErrorKind::InternalCompilerError,
                                "ICE: non-bool condition in Branch terminator",
                                bb.term_span,
                            ));
                        }
                    }
                }
                Terminator::Return(opt_var) => {
                    let ret_val = match opt_var {
                        Some(v) => {
                            let is_copy = cfg.var_info(*v).ty.is_copyable();
                            if is_copy {
                                self.read_slot(frame_idx, *v, bb.term_span)?
                            } else {
                                self.take_slot(frame_idx, *v, bb.term_span)?
                            }
                        }
                        None => Value::Void,
                    };
                    break Ok(ret_val);
                }
                Terminator::Unreachable => {
                    break Err(Diagnostic::new(
                        ErrorKind::InternalCompilerError,
                        format!("ICE: reached Unreachable terminator in fn '{}'", cfg.name),
                        bb.term_span,
                    ));
                }
            }
        };

        self.frames.pop();
        result
    }

    fn read_slot(
        &self,
        frame_idx: usize,
        var: VarId,
        span: Option<Span>,
    ) -> Result<Value, Diagnostic> {
        let frame = self.frames.get(frame_idx).ok_or_else(|| {
            Diagnostic::new(
                ErrorKind::InternalCompilerError,
                "ICE: dangling stack frame reference (use-after-return)",
                span,
            )
            .with_code("ICE001")
        })?;
        let slot = &frame.slots[var.0 as usize];
        if !slot.initialized {
            let fn_cfg = self.program.get_fn(frame.fn_id);
            return Err(Diagnostic::new(
                ErrorKind::InternalCompilerError,
                format!(
                    "ICE: runtime read of uninitialized or moved variable '{}'",
                    fn_cfg.var_name(var)
                ),
                span,
            )
            .with_code("ICE001"));
        }
        Ok(slot.value.clone())
    }

    fn take_slot(
        &mut self,
        frame_idx: usize,
        var: VarId,
        span: Option<Span>,
    ) -> Result<Value, Diagnostic> {
        let frame = self.frames.get_mut(frame_idx).ok_or_else(|| {
            Diagnostic::new(
                ErrorKind::InternalCompilerError,
                "ICE: dangling stack frame reference",
                span,
            )
            .with_code("ICE001")
        })?;
        let slot = &mut frame.slots[var.0 as usize];
        if !slot.initialized {
            return Err(Diagnostic::new(
                ErrorKind::InternalCompilerError,
                "ICE: runtime move out of uninitialized or already-moved slot",
                span,
            )
            .with_code("ICE001"));
        }
        Ok(slot.take())
    }

    fn eval_call_arg(
        &mut self,
        frame_idx: usize,
        arg: CallArg,
        span: Option<Span>,
    ) -> Result<Value, Diagnostic> {
        match arg {
            CallArg::Copy(v) | CallArg::Read(v) => self.read_slot(frame_idx, v, span),
            CallArg::Move(v) => self.take_slot(frame_idx, v, span),
        }
    }

    fn exec_inst(
        &mut self,
        frame_idx: usize,
        cfg: &ControlFlowGraph,
        inst: &Instruction,
        span: Option<Span>,
    ) -> Result<(), Diagnostic> {
        match inst {
            Instruction::AssignConst { dest, value } => {
                let v = match value {
                    Literal::Int(n) => Value::Int(*n),
                    Literal::Bool(b) => Value::Bool(*b),
                    Literal::String(s) => {
                        let addr = self.heap.alloc(
                            HeapValue::Str(s.clone()),
                            format!("{}::{}", cfg.name, cfg.var_name(*dest)),
                            span,
                        );
                        Value::HeapRef(addr)
                    }
                    Literal::Void => Value::Void,
                };
                self.frames[frame_idx].slots[dest.0 as usize].set(v);
            }

            Instruction::Copy { dest, src } => {
                let v = self.read_slot(frame_idx, *src, span)?;
                self.frames[frame_idx].slots[dest.0 as usize].set(v);
            }

            Instruction::Move { dest, src } => {
                let is_copy = cfg.var_info(*src).ty.is_copyable();
                let v = if is_copy {
                    self.read_slot(frame_idx, *src, span)?
                } else {
                    self.take_slot(frame_idx, *src, span)?
                };
                self.frames[frame_idx].slots[dest.0 as usize].set(v);
            }

            Instruction::BorrowRead { dest, target }
            | Instruction::BorrowWrite { dest, target } => {
                // Verify target is initialized (and if heap-backed, still live!).
                let target_val = self.read_slot(frame_idx, *target, span)?;
                if let Value::HeapRef(addr) = target_val {
                    let _ = self.heap.get_unchecked_live(addr, span)?;
                }
                self.frames[frame_idx].slots[dest.0 as usize]
                    .set(Value::Ref(SlotAddr { frame_idx, var: *target }));
            }

            Instruction::Mutate {
                target,
                value,
                through_ref,
                move_value,
            } => {
                if *through_ref {
                    let ref_val = self.read_slot(frame_idx, *target, span)?;
                    let slot_addr = match ref_val {
                        Value::Ref(sa) => sa,
                        _ => {
                            return Err(Diagnostic::new(
                                ErrorKind::InternalCompilerError,
                                "ICE: Mutate(through_ref=true) on non-reference value",
                                span,
                            ));
                        }
                    };
                    let val = if *move_value {
                        self.take_slot(frame_idx, *value, span)?
                    } else {
                        self.read_slot(frame_idx, *value, span)?
                    };

                    // Special case: `write(w: Edit<Buffer>, s: string)` appends string bytes into Buffer!
                    let target_cur = self.read_slot(slot_addr.frame_idx, slot_addr.var, span)?;
                    if !*move_value {
                        if let (Value::HeapRef(buf_addr), Value::HeapRef(str_addr)) =
                            (&target_cur, &val)
                        {
                            let s_text = match self.heap.read(*str_addr, span)? {
                                HeapValue::Str(s) => s.clone(),
                                _ => {
                                    return Err(Diagnostic::new(
                                        ErrorKind::InternalCompilerError,
                                        "ICE: expected string in write()",
                                        span,
                                    ));
                                }
                            };
                            self.heap.write_buffer(*buf_addr, &s_text, span)?;
                            return Ok(());
                        }
                    }

                    // General case: `set(w: Edit<T>, val: T)` replaces the target slot's value,
                    // deterministically freeing any previous heap allocation in that slot!
                    if let Value::HeapRef(old_addr) = target_cur {
                        self.heap.free(old_addr, span)?;
                    }
                    self.frames[slot_addr.frame_idx].slots[slot_addr.var.0 as usize].set(val);
                } else {
                    let val = if *move_value {
                        self.take_slot(frame_idx, *value, span)?
                    } else {
                        self.read_slot(frame_idx, *value, span)?
                    };
                    self.frames[frame_idx].slots[target.0 as usize].set(val);
                }
            }

            Instruction::BinaryOp { dest, op, lhs, rhs } => {
                let lv = self.read_slot(frame_idx, *lhs, span)?;
                let rv = self.read_slot(frame_idx, *rhs, span)?;
                let out = match (op, lv, rv) {
                    (BinOp::Add, Value::Int(a), Value::Int(b)) => Value::Int(a + b),
                    (BinOp::Sub, Value::Int(a), Value::Int(b)) => Value::Int(a - b),
                    (BinOp::Mul, Value::Int(a), Value::Int(b)) => Value::Int(a * b),
                    (BinOp::Div, Value::Int(a), Value::Int(b)) => {
                        if b == 0 {
                            return Err(Diagnostic::new(
                                ErrorKind::InternalCompilerError,
                                "runtime error: division by zero",
                                span,
                            ));
                        }
                        Value::Int(a / b)
                    }
                    (BinOp::Mod, Value::Int(a), Value::Int(b)) => {
                        if b == 0 {
                            return Err(Diagnostic::new(
                                ErrorKind::InternalCompilerError,
                                "runtime error: modulo by zero",
                                span,
                            ));
                        }
                        Value::Int(a % b)
                    }
                    (BinOp::Lt, Value::Int(a), Value::Int(b)) => Value::Bool(a < b),
                    (BinOp::Le, Value::Int(a), Value::Int(b)) => Value::Bool(a <= b),
                    (BinOp::Gt, Value::Int(a), Value::Int(b)) => Value::Bool(a > b),
                    (BinOp::Ge, Value::Int(a), Value::Int(b)) => Value::Bool(a >= b),
                    (BinOp::Eq, Value::Int(a), Value::Int(b)) => Value::Bool(a == b),
                    (BinOp::Ne, Value::Int(a), Value::Int(b)) => Value::Bool(a != b),
                    (BinOp::Eq, Value::Bool(a), Value::Bool(b)) => Value::Bool(a == b),
                    (BinOp::Ne, Value::Bool(a), Value::Bool(b)) => Value::Bool(a != b),
                    (BinOp::Eq, Value::HeapRef(a), Value::HeapRef(b)) => {
                        let sa = match self.heap.read(a, span)? {
                            HeapValue::Str(s) => s.clone(),
                            _ => unreachable!(),
                        };
                        let sb = match self.heap.read(b, span)? {
                            HeapValue::Str(s) => s.clone(),
                            _ => unreachable!(),
                        };
                        Value::Bool(sa == sb)
                    }
                    (BinOp::Ne, Value::HeapRef(a), Value::HeapRef(b)) => {
                        let sa = match self.heap.read(a, span)? {
                            HeapValue::Str(s) => s.clone(),
                            _ => unreachable!(),
                        };
                        let sb = match self.heap.read(b, span)? {
                            HeapValue::Str(s) => s.clone(),
                            _ => unreachable!(),
                        };
                        Value::Bool(sa != sb)
                    }
                    _ => {
                        return Err(Diagnostic::new(
                            ErrorKind::InternalCompilerError,
                            format!("ICE: invalid operands for binary op {:?}", op),
                            span,
                        ));
                    }
                };
                self.frames[frame_idx].slots[dest.0 as usize].set(out);
            }

            Instruction::UnaryOp { dest, op, operand } => {
                let v = self.read_slot(frame_idx, *operand, span)?;
                let out = match (op, v) {
                    (UnaryOp::Neg, Value::Int(n)) => Value::Int(-n),
                    (UnaryOp::Not, Value::Bool(b)) => Value::Bool(!b),
                    _ => {
                        return Err(Diagnostic::new(
                            ErrorKind::InternalCompilerError,
                            format!("ICE: invalid operand for unary op {:?}", op),
                            span,
                        ));
                    }
                };
                self.frames[frame_idx].slots[dest.0 as usize].set(out);
            }

            Instruction::MakeStruct {
                dest,
                struct_id,
                fields,
            } => {
                let sdef = self.program.get_struct(*struct_id);
                let mut field_map = BTreeMap::new();
                for (fname, arg) in fields {
                    let val = self.eval_call_arg(frame_idx, *arg, span)?;
                    field_map.insert(fname.clone(), val);
                }
                let addr = self.heap.alloc(
                    HeapValue::Struct {
                        name: sdef.name.clone(),
                        fields: field_map,
                    },
                    format!("{}::{}", cfg.name, cfg.var_name(*dest)),
                    span,
                );
                self.frames[frame_idx].slots[dest.0 as usize].set(Value::HeapRef(addr));
            }

            Instruction::FieldRead { dest, base, field } => {
                let base_val = self.read_slot(frame_idx, *base, span)?;
                let addr = self.resolve_to_heap_addr(base_val, span)?;
                let field_val = match self.heap.read(addr, span)? {
                    HeapValue::Struct { fields, .. } => fields.get(field).cloned().ok_or_else(|| {
                        Diagnostic::new(
                            ErrorKind::InternalCompilerError,
                            format!("ICE: missing field '{}'", field),
                            span,
                        )
                    })?,
                    _ => {
                        return Err(Diagnostic::new(
                            ErrorKind::InternalCompilerError,
                            "ICE: FieldRead on non-struct",
                            span,
                        ));
                    }
                };
                self.frames[frame_idx].slots[dest.0 as usize].set(field_val);
            }

            Instruction::FieldWrite {
                base,
                field,
                value,
                ..
            } => {
                let base_val = self.read_slot(frame_idx, *base, span)?;
                let addr = self.resolve_to_heap_addr(base_val, span)?;
                let val = self.eval_call_arg(frame_idx, *value, span)?;
                self.heap.write_struct_field(addr, field, val, span)?;
            }

            Instruction::Call { dest, callee, args } => {
                let mut evaluated = Vec::with_capacity(args.len());
                for arg in args {
                    evaluated.push(self.eval_call_arg(frame_idx, *arg, span)?);
                }
                let ret = match callee {
                    Callee::User(target_fn) => self.exec_function(*target_fn, evaluated, span)?,
                    Callee::Builtin(b) => {
                        self.exec_builtin(*b, evaluated, cfg, *dest, span)?
                    }
                };
                self.frames[frame_idx].slots[dest.0 as usize].set(ret);
            }

            Instruction::Free {
                target,
                conditional,
            } => {
                let slot = &mut self.frames[frame_idx].slots[target.0 as usize];
                if !slot.initialized {
                    if *conditional {
                        // Drop flag is false -> value was moved along this runtime path.
                        return Ok(());
                    }
                    return Err(Diagnostic::new(
                        ErrorKind::InternalCompilerError,
                        format!(
                            "ICE: unconditional `free` executed on uninitialized/moved variable '{}'",
                            cfg.var_name(*target)
                        ),
                        span,
                    )
                    .with_code("ICE002"));
                }
                let val = slot.take();
                if let Value::HeapRef(addr) = val {
                    self.heap.free(addr, span)?;
                }
            }

            Instruction::StorageDead { target } => {
                // Zero-cost marker; ensure slot cannot be read afterwards.
                let slot = &mut self.frames[frame_idx].slots[target.0 as usize];
                slot.initialized = false;
                slot.value = Value::Uninit;
            }
        }
        Ok(())
    }

    fn resolve_to_heap_addr(&self, val: Value, span: Option<Span>) -> Result<Address, Diagnostic> {
        match val {
            Value::HeapRef(addr) => Ok(addr),
            Value::Ref(sa) => {
                let inner = self.read_slot(sa.frame_idx, sa.var, span)?;
                self.resolve_to_heap_addr(inner, span)
            }
            _ => Err(Diagnostic::new(
                ErrorKind::InternalCompilerError,
                "ICE: expected heap reference",
                span,
            )),
        }
    }

    fn format_value(&mut self, val: &Value, span: Option<Span>) -> Result<String, Diagnostic> {
        match val {
            Value::Int(n) => Ok(n.to_string()),
            Value::Bool(b) => Ok(b.to_string()),
            Value::Void => Ok("()".to_string()),
            Value::Uninit => Err(Diagnostic::new(
                ErrorKind::InternalCompilerError,
                "ICE: attempted to print uninitialized value",
                span,
            )
            .with_code("ICE001")),
            Value::HeapRef(addr) => {
                let hv = self.heap.read(*addr, span)?.clone();
                match hv {
                    HeapValue::Buffer { capacity, content } => {
                        Ok(format!("Buffer(cap={}, {:?})", capacity, content))
                    }
                    HeapValue::Str(s) => Ok(s),
                    HeapValue::Struct { name, fields } => {
                        let mut parts = Vec::new();
                        for (k, v) in &fields {
                            let fs = self.format_value(v, span)?;
                            parts.push(format!("{}: {}", k, fs));
                        }
                        Ok(format!("{} {{ {} }}", name, parts.join(", ")))
                    }
                }
            }
            Value::Ref(sa) => {
                let inner = self.read_slot(sa.frame_idx, sa.var, span)?;
                self.format_value(&inner, span)
            }
        }
    }

    fn exec_builtin(
        &mut self,
        builtin: BuiltinFn,
        args: Vec<Value>,
        cfg: &ControlFlowGraph,
        dest: VarId,
        span: Option<Span>,
    ) -> Result<Value, Diagnostic> {
        match builtin {
            BuiltinFn::CreateBuffer => {
                let cap = match args[0] {
                    Value::Int(n) if n >= 0 => n as usize,
                    Value::Int(n) => {
                        return Err(Diagnostic::new(
                            ErrorKind::InternalCompilerError,
                            format!("runtime error: negative buffer capacity {}", n),
                            span,
                        ));
                    }
                    _ => unreachable!(),
                };
                let addr = self.heap.alloc(
                    HeapValue::Buffer {
                        capacity: cap,
                        content: String::new(),
                    },
                    format!("{}::{}", cfg.name, cfg.var_name(dest)),
                    span,
                );
                Ok(Value::HeapRef(addr))
            }
            BuiltinFn::Print => {
                let text = self.format_value(&args[0], span)?;
                if self.print_stdout {
                    println!("{}", text);
                }
                self.stdout.push(text);
                Ok(Value::Void)
            }
            BuiltinFn::Read => match args[0] {
                Value::Ref(sa) => self.read_slot(sa.frame_idx, sa.var, span),
                _ => Err(Diagnostic::new(
                    ErrorKind::InternalCompilerError,
                    "ICE: read() called on non-reference",
                    span,
                )),
            },
            BuiltinFn::Len => {
                let addr = self.resolve_to_heap_addr(args[0].clone(), span)?;
                let len = match self.heap.read(addr, span)? {
                    HeapValue::Buffer { content, .. } => content.len() as i64,
                    HeapValue::Str(s) => s.len() as i64,
                    _ => {
                        return Err(Diagnostic::new(
                            ErrorKind::InternalCompilerError,
                            "ICE: len() called on unsupported value",
                            span,
                        ));
                    }
                };
                Ok(Value::Int(len))
            }
            BuiltinFn::Assert => match args[0] {
                Value::Bool(true) => Ok(Value::Void),
                Value::Bool(false) => Err(Diagnostic::new(
                    ErrorKind::InternalCompilerError,
                    "assertion failed",
                    span,
                )),
                _ => unreachable!(),
            },
            BuiltinFn::Write | BuiltinFn::Set => Err(Diagnostic::new(
                ErrorKind::InternalCompilerError,
                "ICE: write/set should lower to Instruction::Mutate",
                span,
            )),
        }
    }
}
