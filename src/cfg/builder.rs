//! Stage 3b — CFG Builder (`CoreTree` -> `ControlFlowGraph`).
//!
//! Lowers nested expressions into flat temporary steps (`t0`, `t1`, ...), splits control
//! flow (`if`/`else`, `while`, `&&`, `||`) into basic blocks, emits `Copy` vs. `Move`
//! according to `Type::is_copyable()`, and inserts `Free` + `StorageDead` at every scope
//! exit (normal block exit, early `return`, `break`, `continue`) in LIFO order.
//!
//! # Real Rust Counterpart
//! Corresponds to `rustc_mir_build::build` (HIR -> unelaborated MIR).

use crate::cfg::ir::*;
use crate::diag::{Diagnostic, ErrorKind, SourceMap, Span};
use crate::frontend::ast::BinOp;
use crate::sema::core_tree::*;

/// Lower every function in `checked` into a [`ControlFlowGraph`].
pub fn build(checked: &CheckedProgram, source_map: &SourceMap) -> Result<CfgProgram, Diagnostic> {
    let mut functions = Vec::with_capacity(checked.functions.len());
    for f in &checked.functions {
        let cfg = build_function(f, source_map)?;
        functions.push(cfg);
    }
    Ok(CfgProgram {
        structs: checked.structs.clone(),
        functions,
        main_fn: checked.main_fn,
    })
}

struct ScopeFrame {
    /// Locals declared in this lexical scope, in declaration order.
    locals: Vec<VarId>,
}

struct LoopContext {
    header_block: BlockId,
    exit_block: BlockId,
    /// Scope stack depth *outside* the loop body; `break`/`continue` unwind scopes above this.
    scope_depth: usize,
}

struct FnBuilder {
    fn_id: FnId,
    name: String,
    params: Vec<VarId>,
    return_type: Type,
    vars: Vec<VarInfo>,
    blocks: Vec<BasicBlock>,
    current: BlockId,
    terminated: bool,
    scopes: Vec<ScopeFrame>,
    loops: Vec<LoopContext>,
    temp_counter: u32,
    /// Heap-backed temporaries allocated during the current statement; freed when the statement ends.
    stmt_temps: Vec<(VarId, Option<Span>)>,
}

fn build_function(
    f: &CoreFunction,
    source_map: &SourceMap,
) -> Result<ControlFlowGraph, Diagnostic> {
    let vars: Vec<VarInfo> = f
        .locals
        .iter()
        .map(|l| VarInfo {
            id: l.id,
            name: l.name.clone(),
            ty: l.ty.clone(),
            decl_span: Some(l.decl_span),
            is_param: l.is_param,
            is_temp: false,
            has_drop_flag: false,
        })
        .collect();

    let mut builder = FnBuilder {
        fn_id: f.id,
        name: f.name.clone(),
        params: f.params.clone(),
        return_type: f.return_type.clone(),
        vars,
        blocks: Vec::new(),
        current: BlockId(0),
        terminated: false,
        scopes: vec![ScopeFrame {
            locals: f.params.clone(),
        }],
        loops: Vec::new(),
        temp_counter: 0,
        stmt_temps: Vec::new(),
    };

    let entry = builder.new_block("entry");
    builder.current = entry;

    builder.lower_block(&f.body);

    // If control can fall off the end of the function:
    if !builder.terminated {
        if builder.return_type != Type::Void {
            return Err(Diagnostic::new(
                ErrorKind::Type,
                format!(
                    "function '{}' expects return type '{}', but not all control paths return a value",
                    f.name, builder.return_type
                ),
                Some(f.span),
            )
            .with_code("E0332")
            .attach_source_map(source_map));
        }
        builder.emit_unwind_to_depth(0, Some(f.span));
        builder.terminate(Terminator::Return(None), Some(f.span));
    }

    Ok(ControlFlowGraph {
        fn_id: builder.fn_id,
        name: builder.name,
        params: builder.params,
        return_type: builder.return_type,
        vars: builder.vars,
        blocks: builder.blocks,
        entry,
        span: f.span,
    })
}

impl FnBuilder {
    fn new_block(&mut self, label: impl Into<String>) -> BlockId {
        let id = BlockId(self.blocks.len() as u32);
        self.blocks.push(BasicBlock {
            id,
            label: label.into(),
            instructions: Vec::new(),
            terminator: Terminator::Unreachable,
            term_span: None,
        });
        id
    }

    fn switch_to(&mut self, block: BlockId) {
        self.current = block;
        self.terminated = false;
    }

    fn emit(&mut self, kind: Instruction, span: Option<Span>) {
        if !self.terminated {
            self.blocks[self.current.0 as usize]
                .instructions
                .push(InstNode { kind, span });
        }
    }

    fn terminate(&mut self, term: Terminator, span: Option<Span>) {
        if !self.terminated {
            let bb = &mut self.blocks[self.current.0 as usize];
            bb.terminator = term;
            bb.term_span = span;
            self.terminated = true;
        }
    }

    fn new_temp(&mut self, ty: Type, span: Option<Span>, track_drop: bool) -> VarId {
        let id = VarId(self.vars.len() as u32);
        let name = format!("t{}", self.temp_counter);
        self.temp_counter += 1;
        let needs_drop = ty.needs_drop();
        self.vars.push(VarInfo {
            id,
            name,
            ty,
            decl_span: span,
            is_param: false,
            is_temp: true,
            has_drop_flag: false,
        });
        if track_drop && needs_drop {
            self.stmt_temps.push((id, span));
        }
        id
    }

    /// Emit `Free` + `StorageDead` for any statement-scoped temporaries allocated so far.
    fn cleanup_stmt_temps(&mut self) {
        let temps: Vec<(VarId, Option<Span>)> = self.stmt_temps.drain(..).collect();
        for (tmp, span) in temps.into_iter().rev() {
            if self.vars[tmp.0 as usize].ty.needs_drop() {
                self.emit(
                    Instruction::Free {
                        target: tmp,
                        conditional: false,
                    },
                    span,
                );
            }
            self.emit(Instruction::StorageDead { target: tmp }, span);
        }
    }

    /// Emit LIFO `Free` + `StorageDead` for every scope from top of stack down to `target_depth` (inclusive).
    fn emit_unwind_to_depth(&mut self, target_depth: usize, span: Option<Span>) {
        let vars_to_drop: Vec<VarId> = self.scopes[target_depth..]
            .iter()
            .rev()
            .flat_map(|frame| frame.locals.iter().rev().copied())
            .collect();

        for var in vars_to_drop {
            let needs_drop = self.vars[var.0 as usize].ty.needs_drop();
            if needs_drop {
                self.emit(
                    Instruction::Free {
                        target: var,
                        conditional: false,
                    },
                    span,
                );
            }
            self.emit(Instruction::StorageDead { target: var }, span);
        }
    }

    fn lower_block(&mut self, block: &CoreBlock) {
        let depth = self.scopes.len();
        self.scopes.push(ScopeFrame { locals: Vec::new() });

        for stmt in &block.stmts {
            if self.terminated {
                break;
            }
            self.lower_stmt(stmt);
        }

        if !self.terminated {
            // Point block-exit drops at the closing `}` of the block (just like rustc E0597).
            let end_span = Span::new(
                block.span.file,
                block.span.end.saturating_sub(1),
                block.span.end,
            );
            self.emit_unwind_to_depth(depth, Some(end_span));
        }
        self.scopes.pop();
    }

    fn lower_stmt(&mut self, stmt: &CoreStmt) {
        match &stmt.kind {
            CoreStmtKind::Let { var, init } => {
                // Evaluate initializer before registering `var` in scope (for clean unwinds).
                if let Some(expr) = init {
                    self.lower_expr_into(expr, *var);
                    self.cleanup_stmt_temps();
                }
                self.scopes.last_mut().unwrap().locals.push(*var);
            }

            CoreStmtKind::AssignVar { var, value } => {
                let target_ty = self.vars[var.0 as usize].ty.clone();
                // Evaluate RHS first so `b = transform(b)` works without freeing `b` early!
                let rhs_tmp = self.new_temp(target_ty.clone(), Some(value.span), true);
                self.lower_expr_into(value, rhs_tmp);

                // If `var` holds a heap-backed value, drop the old value before overwriting.
                // (Stage 4 Drop Elaboration will remove this `Free` if `var` was Uninit/Moved,
                //  or guard it with a drop flag if `var` was MaybeMoved.)
                if target_ty.needs_drop() {
                    self.emit(
                        Instruction::Free {
                            target: *var,
                            conditional: false,
                        },
                        Some(stmt.span),
                    );
                }

                if target_ty.is_copyable() {
                    self.emit(
                        Instruction::Copy {
                            dest: *var,
                            src: rhs_tmp,
                        },
                        Some(stmt.span),
                    );
                } else {
                    self.emit(
                        Instruction::Move {
                            dest: *var,
                            src: rhs_tmp,
                        },
                        Some(stmt.span),
                    );
                }
                self.cleanup_stmt_temps();
            }

            CoreStmtKind::AssignField {
                base,
                field,
                value,
                through_ref,
            } => {
                let val_arg = self.lower_arg(value, false);
                self.emit(
                    Instruction::FieldWrite {
                        base: *base,
                        field: field.clone(),
                        value: val_arg,
                        through_ref: *through_ref,
                    },
                    Some(stmt.span),
                );
                self.cleanup_stmt_temps();
            }

            CoreStmtKind::If {
                cond,
                then_block,
                else_block,
            } => {
                let cond_var = self.lower_expr_val(cond);
                self.cleanup_stmt_temps();

                let then_bb = self.new_block("if_then");
                let else_bb = self.new_block("if_else");
                let merge_bb = self.new_block("if_merge");

                self.terminate(
                    Terminator::Branch {
                        cond: cond_var,
                        then_block: then_bb,
                        else_block: else_bb,
                    },
                    Some(cond.span),
                );

                // Then branch
                self.switch_to(then_bb);
                self.lower_block(then_block);
                let then_falls_through = !self.terminated;
                if then_falls_through {
                    self.terminate(Terminator::Goto(merge_bb), Some(then_block.span));
                }

                // Else branch
                self.switch_to(else_bb);
                if let Some(eb) = else_block {
                    self.lower_block(eb);
                }
                let else_falls_through = !self.terminated;
                if else_falls_through {
                    self.terminate(Terminator::Goto(merge_bb), Some(stmt.span));
                }

                if then_falls_through || else_falls_through {
                    self.switch_to(merge_bb);
                } else {
                    // Both branches returned/broke; execution cannot reach merge_bb.
                    self.current = merge_bb;
                    self.terminated = true;
                }
            }

            CoreStmtKind::While { cond, body } => {
                let header_bb = self.new_block("while_cond");
                let body_bb = self.new_block("while_body");
                let exit_bb = self.new_block("while_exit");

                self.terminate(Terminator::Goto(header_bb), Some(stmt.span));

                self.switch_to(header_bb);
                let cond_var = self.lower_expr_val(cond);
                self.cleanup_stmt_temps();
                self.terminate(
                    Terminator::Branch {
                        cond: cond_var,
                        then_block: body_bb,
                        else_block: exit_bb,
                    },
                    Some(cond.span),
                );

                let loop_scope_depth = self.scopes.len();
                self.loops.push(LoopContext {
                    header_block: header_bb,
                    exit_block: exit_bb,
                    scope_depth: loop_scope_depth,
                });

                self.switch_to(body_bb);
                self.lower_block(body);
                if !self.terminated {
                    self.terminate(Terminator::Goto(header_bb), Some(body.span));
                }

                self.loops.pop();
                self.switch_to(exit_bb);
            }

            CoreStmtKind::Return(opt_expr) => {
                let ret_var = opt_expr.as_ref().map(|e| {
                    // Materialize return value into an untracked temporary so scope unwinds
                    // won't free the returned value (ownership transfers to caller).
                    let tmp = self.new_temp(e.ty.clone(), Some(e.span), false);
                    self.lower_expr_into(e, tmp);
                    tmp
                });
                self.cleanup_stmt_temps();
                self.emit_unwind_to_depth(0, Some(stmt.span));
                self.terminate(Terminator::Return(ret_var), Some(stmt.span));
            }

            CoreStmtKind::Break => {
                let ctx = self.loops.last().expect("break checked in sema");
                let exit_bb = ctx.exit_block;
                let depth = ctx.scope_depth;
                self.cleanup_stmt_temps();
                self.emit_unwind_to_depth(depth, Some(stmt.span));
                self.terminate(Terminator::Goto(exit_bb), Some(stmt.span));
            }

            CoreStmtKind::Continue => {
                let ctx = self.loops.last().expect("continue checked in sema");
                let header_bb = ctx.header_block;
                let depth = ctx.scope_depth;
                self.cleanup_stmt_temps();
                self.emit_unwind_to_depth(depth, Some(stmt.span));
                self.terminate(Terminator::Goto(header_bb), Some(stmt.span));
            }

            CoreStmtKind::Block(b) => {
                self.lower_block(b);
            }

            CoreStmtKind::Expr(e) => {
                // Special-case `write(w, s)` and `set(w, val)` -> `Instruction::Mutate`.
                if let CoreExprKind::Call {
                    callee: Callee::Builtin(BuiltinFn::Write),
                    args,
                } = &e.kind
                {
                    let target = self.lower_expr_val(&args[0]);
                    let val = self.lower_expr_val(&args[1]);
                    self.emit(
                        Instruction::Mutate {
                            target,
                            value: val,
                            through_ref: true,
                            move_value: false,
                        },
                        Some(e.span),
                    );
                    self.cleanup_stmt_temps();
                    return;
                }
                if let CoreExprKind::Call {
                    callee: Callee::Builtin(BuiltinFn::Set),
                    args,
                } = &e.kind
                {
                    let target = self.lower_expr_val(&args[0]);
                    let val_needs_move = !args[1].ty.is_copyable();
                    let val = if val_needs_move {
                        // Prepare owned value so `Mutate` transfers ownership into `*target`.
                        let tmp = self.new_temp(args[1].ty.clone(), Some(args[1].span), true);
                        self.lower_expr_into(&args[1], tmp);
                        tmp
                    } else {
                        self.lower_expr_val(&args[1])
                    };
                    self.emit(
                        Instruction::Mutate {
                            target,
                            value: val,
                            through_ref: true,
                            move_value: val_needs_move,
                        },
                        Some(e.span),
                    );
                    self.cleanup_stmt_temps();
                    return;
                }

                let _ = self.lower_expr_val(e);
                self.cleanup_stmt_temps();
            }
        }
    }

    /// Lower an expression and return a `VarId` holding its value (reusing `Var(v)` without copying/moving).
    fn lower_expr_val(&mut self, expr: &CoreExpr) -> VarId {
        if let CoreExprKind::Var(v) = expr.kind {
            return v;
        }
        let tmp = self.new_temp(expr.ty.clone(), Some(expr.span), true);
        self.lower_expr_into(expr, tmp);
        tmp
    }

    /// Lower an expression as a [`CallArg`] (`Copy`, `Move`, or non-consuming `Read`).
    fn lower_arg(&mut self, expr: &CoreExpr, read_only: bool) -> CallArg {
        let var = self.lower_expr_val(expr);
        if read_only {
            CallArg::Read(var)
        } else if expr.ty.is_copyable() {
            CallArg::Copy(var)
        } else {
            CallArg::Move(var)
        }
    }

    /// Lower `expr` directly into `dest`, minimizing redundant temporaries for clean CFG dumps.
    fn lower_expr_into(&mut self, expr: &CoreExpr, dest: VarId) {
        let span = Some(expr.span);
        match &expr.kind {
            CoreExprKind::IntLit(v) => {
                self.emit(
                    Instruction::AssignConst {
                        dest,
                        value: Literal::Int(*v),
                    },
                    span,
                );
            }
            CoreExprKind::BoolLit(v) => {
                self.emit(
                    Instruction::AssignConst {
                        dest,
                        value: Literal::Bool(*v),
                    },
                    span,
                );
            }
            CoreExprKind::StringLit(s) => {
                self.emit(
                    Instruction::AssignConst {
                        dest,
                        value: Literal::String(s.clone()),
                    },
                    span,
                );
            }
            CoreExprKind::Var(src) => {
                if expr.ty.is_copyable() {
                    self.emit(Instruction::Copy { dest, src: *src }, span);
                } else {
                    self.emit(Instruction::Move { dest, src: *src }, span);
                }
            }
            CoreExprKind::Unary { op, expr: inner } => {
                let operand = self.lower_expr_val(inner);
                self.emit(
                    Instruction::UnaryOp {
                        dest,
                        op: *op,
                        operand,
                    },
                    span,
                );
            }
            CoreExprKind::Binary { op, lhs, rhs } => {
                // Short-circuit `&&` and `||` using proper CFG branches!
                if matches!(op, BinOp::And | BinOp::Or) {
                    let lhs_v = self.lower_expr_val(lhs);
                    let rhs_bb = self.new_block("logic_rhs");
                    let short_bb = self.new_block("logic_short");
                    let join_bb = self.new_block("logic_join");

                    let (then_b, else_b, short_val) = match op {
                        BinOp::And => (rhs_bb, short_bb, false),
                        BinOp::Or => (short_bb, rhs_bb, true),
                        _ => unreachable!(),
                    };
                    self.terminate(
                        Terminator::Branch {
                            cond: lhs_v,
                            then_block: then_b,
                            else_block: else_b,
                        },
                        Some(lhs.span),
                    );

                    self.switch_to(short_bb);
                    self.emit(
                        Instruction::AssignConst {
                            dest,
                            value: Literal::Bool(short_val),
                        },
                        span,
                    );
                    self.terminate(Terminator::Goto(join_bb), span);

                    self.switch_to(rhs_bb);
                    self.lower_expr_into(rhs, dest);
                    self.terminate(Terminator::Goto(join_bb), Some(rhs.span));

                    self.switch_to(join_bb);
                } else {
                    let lhs_v = self.lower_expr_val(lhs);
                    let rhs_v = self.lower_expr_val(rhs);
                    self.emit(
                        Instruction::BinaryOp {
                            dest,
                            op: *op,
                            lhs: lhs_v,
                            rhs: rhs_v,
                        },
                        span,
                    );
                }
            }
            CoreExprKind::Call { callee, args } => {
                let mut lowered_args = Vec::with_capacity(args.len());
                for a in args {
                    let read_only = matches!(
                        callee,
                        Callee::Builtin(BuiltinFn::Print | BuiltinFn::Len | BuiltinFn::Read)
                    );
                    lowered_args.push(self.lower_arg(a, read_only));
                }
                self.emit(
                    Instruction::Call {
                        dest,
                        callee: *callee,
                        args: lowered_args,
                    },
                    span,
                );
            }
            CoreExprKind::StructLit { struct_id, fields } => {
                let mut lowered = Vec::with_capacity(fields.len());
                for (fname, fexpr) in fields {
                    let arg = self.lower_arg(fexpr, false);
                    lowered.push((fname.clone(), arg));
                }
                self.emit(
                    Instruction::MakeStruct {
                        dest,
                        struct_id: *struct_id,
                        fields: lowered,
                    },
                    span,
                );
            }
            CoreExprKind::FieldAccess { base, field } => {
                let base_v = self.lower_expr_val(base);
                self.emit(
                    Instruction::FieldRead {
                        dest,
                        base: base_v,
                        field: field.clone(),
                    },
                    span,
                );
            }
            CoreExprKind::BorrowRead(target) => {
                self.emit(
                    Instruction::BorrowRead {
                        dest,
                        target: *target,
                    },
                    span,
                );
            }
            CoreExprKind::BorrowWrite(target) => {
                self.emit(
                    Instruction::BorrowWrite {
                        dest,
                        target: *target,
                    },
                    span,
                );
            }
        }
    }
}
