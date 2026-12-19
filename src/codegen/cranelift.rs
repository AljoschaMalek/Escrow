//! Stage 5b (Cranelift) — Direct `CfgProgram` -> CLIF IR -> Native `.obj` Code Generator.
//!
//! Lowers every verified [`ControlFlowGraph`] directly into Cranelift IR (CLIF) and
//! compiles it into a native COFF/ELF/Mach-O object file via `cranelift-object`:
//! - Each CFG `BasicBlock` maps 1-to-1 to a Cranelift `Block`.
//! - Locals live in typed `StackSlot`s so `view(x)` / `edit(x)` compile to a single
//!   `stack_addr` (`lea`) instruction, and Cranelift promotes unborrowed slots to registers.
//! - Conditional drops (`Free { conditional: true }`) lower to a real 1-byte drop-flag
//!   stack slot + branch (`brif`) guarding the destructor call.
//! - Generates native drop glue (`__escrow_drop_<Struct>`) and print glue
//!   (`__escrow_print_<Struct>`) for every user-defined `struct`.
//! - Captures both readable CLIF IR (`--dump-clif`) and disassembled native assembly
//!   (`--dump-asm`) straight from Cranelift.
//!
//! # Real Rust Counterpart
//! Corresponds directly to `rustc_codegen_cranelift` (`cg_clif`).

use std::collections::HashMap;
use std::fmt::Write as _;

use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{
    types, AbiParam, Block, InstBuilder, MemFlags, StackSlot, StackSlotData, StackSlotKind,
    TrapCode, Value,
};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{DataDescription, DataId, FuncId, Linkage, Module};
use cranelift_object::{ObjectBuilder, ObjectModule};

use crate::cfg::ir::*;
use crate::codegen::layout::LayoutEngine;
use crate::codegen::runtime::RuntimeFuncs;
use crate::codegen::{CodegenArtifact, CodegenBackend, CodegenOptions, OptLevel};
use crate::diag::{Diagnostic, ErrorKind};
use crate::frontend::ast::{BinOp, UnaryOp};
use crate::sema::core_tree::{BuiltinFn, Callee, StructId, Type, VarId};

/// Cranelift native ahead-of-time backend.
pub struct CraneliftBackend;

impl CodegenBackend for CraneliftBackend {
    fn name(&self) -> &'static str {
        "cranelift"
    }

    fn compile(
        &self,
        program: &CfgProgram,
        options: &CodegenOptions,
    ) -> Result<CodegenArtifact, Diagnostic> {
        compile_program(program, options)
    }
}

struct ModuleState {
    module: ObjectModule,
    layout: LayoutEngine,
    rt: RuntimeFuncs,
    user_fns: Vec<FuncId>,
    struct_drop_fns: Vec<FuncId>,
    struct_print_fns: Vec<FuncId>,
    rodata_cache: HashMap<Vec<u8>, DataId>,
    clif_dump: String,
    asm_dump: String,
    capture_clif: bool,
    capture_asm: bool,
}

fn compile_program(
    program: &CfgProgram,
    options: &CodegenOptions,
) -> Result<CodegenArtifact, Diagnostic> {
    let mut flag_builder = settings::builder();
    let opt_str = match options.opt_level {
        OptLevel::None => "none",
        OptLevel::Speed => "speed",
    };
    flag_builder.set("opt_level", opt_str).map_err(ice)?;

    let isa_builder = cranelift_native::builder().map_err(|msg| {
        Diagnostic::new(
            ErrorKind::InternalCompilerError,
            format!("host target unsupported by Cranelift: {}", msg),
            None,
        )
    })?;
    let isa = isa_builder
        .finish(settings::Flags::new(flag_builder))
        .map_err(ice)?;
    let target_triple = isa.triple().to_string();

    let obj_builder = ObjectBuilder::new(
        isa,
        "escrow_module",
        cranelift_module::default_libcall_names(),
    )
    .map_err(ice)?;
    let mut module = ObjectModule::new(obj_builder);

    let ptr_ty = module.target_config().pointer_type();
    let layout = LayoutEngine::new(ptr_ty, &program.structs);
    let rt = RuntimeFuncs::declare_all(&mut module)?;

    // Declare all user functions (prefixed with `__escrow_fn_` to avoid C symbol collisions).
    let mut user_fns = Vec::with_capacity(program.functions.len());
    for cfg in &program.functions {
        let mut sig = module.make_signature();
        for &p in &cfg.params {
            if let Some(cty) = layout.clif_type(&cfg.var_info(p).ty) {
                sig.params.push(AbiParam::new(cty));
            }
        }
        if let Some(rty) = layout.clif_type(&cfg.return_type) {
            sig.returns.push(AbiParam::new(rty));
        }
        let sym = format!("__escrow_fn_{}", cfg.name);
        let fid = module
            .declare_function(&sym, Linkage::Local, &sig)
            .map_err(ice)?;
        user_fns.push(fid);
    }

    // Declare generated drop glue (`__escrow_drop_<Struct>`) and print glue (`__escrow_print_<Struct>`).
    let mut struct_drop_fns = Vec::with_capacity(program.structs.len());
    let mut struct_print_fns = Vec::with_capacity(program.structs.len());
    for s in &program.structs {
        let mut sig = module.make_signature();
        sig.params.push(AbiParam::new(ptr_ty));
        let drop_id = module
            .declare_function(&format!("__escrow_drop_{}", s.name), Linkage::Local, &sig)
            .map_err(ice)?;
        let print_id = module
            .declare_function(&format!("__escrow_print_{}", s.name), Linkage::Local, &sig)
            .map_err(ice)?;
        struct_drop_fns.push(drop_id);
        struct_print_fns.push(print_id);
    }

    let mut state = ModuleState {
        module,
        layout,
        rt,
        user_fns,
        struct_drop_fns,
        struct_print_fns,
        rodata_cache: HashMap::new(),
        clif_dump: String::new(),
        asm_dump: String::new(),
        capture_clif: options.capture_clif,
        capture_asm: options.capture_asm,
    };

    if state.capture_clif {
        writeln!(
            state.clif_dump,
            "=== Stage 5b: Cranelift IR (CLIF) [target={}, opt={}] ===",
            target_triple, opt_str
        )
        .ok();
    }
    if state.capture_asm {
        writeln!(
            state.asm_dump,
            "=== Stage 5b: Native Machine Assembly [target={}, opt={}] ===",
            target_triple, opt_str
        )
        .ok();
    }

    // 1. Compile generated struct drop & print glue.
    for idx in 0..program.structs.len() {
        let sid = StructId(idx as u32);
        state.compile_struct_drop_glue(sid)?;
        state.compile_struct_print_glue(sid)?;
    }

    // 2. Compile every user function CFG.
    for cfg in &program.functions {
        state.compile_user_function(cfg, program)?;
    }

    // 3. Emit the exported C-ABI `int main(void)` entry shim.
    state.compile_c_main_shim(program)?;

    let obj_product = state.module.finish();
    let object_bytes = obj_product.emit().map_err(ice)?;

    Ok(CodegenArtifact {
        target_triple,
        object_bytes,
        ir_text: state.clif_dump,
        asm_text: state.asm_dump,
    })
}

impl ModuleState {
    fn intern_bytes(&mut self, bytes: &[u8]) -> Result<DataId, Diagnostic> {
        // COFF linkers dislike 0-byte data sections; store a single NUL byte when empty.
        let key = if bytes.is_empty() {
            vec![0u8]
        } else {
            bytes.to_vec()
        };
        if let Some(&id) = self.rodata_cache.get(&key) {
            return Ok(id);
        }
        let mut desc = DataDescription::new();
        desc.define(key.clone().into_boxed_slice());
        let id = self
            .module
            .declare_anonymous_data(false, false)
            .map_err(ice)?;
        self.module.define_data(id, &desc).map_err(ice)?;
        self.rodata_cache.insert(key, id);
        Ok(id)
    }

    fn intern_cstr(&mut self, s: &str) -> Result<DataId, Diagnostic> {
        let mut bytes = s.as_bytes().to_vec();
        bytes.push(0);
        self.intern_bytes(&bytes)
    }

    fn finalize_and_define(
        &mut self,
        label: &str,
        func_id: FuncId,
        mut ctx: Context,
    ) -> Result<(), Diagnostic> {
        if self.capture_clif {
            writeln!(self.clif_dump, "\n// {}\n{}", label, ctx.func.display()).ok();
        }
        if self.capture_asm {
            ctx.set_disasm(true);
        }
        self.module
            .define_function(func_id, &mut ctx)
            .map_err(|e| {
                Diagnostic::new(
                    ErrorKind::InternalCompilerError,
                    format!("Cranelift compilation of '{}' failed: {:?}", label, e),
                    None,
                )
            })?;
        if self.capture_asm {
            if let Some(code) = ctx.compiled_code() {
                writeln!(
                    self.asm_dump,
                    "\n--- {} ({} bytes) ---",
                    label,
                    code.code_buffer().len()
                )
                .ok();
                if let Some(vcode) = &code.vcode {
                    self.asm_dump.push_str(vcode);
                }
            }
        }
        Ok(())
    }

    /// Generate `__escrow_drop_<Struct>(ptr)`: recursively drop owned fields, then `escrow_free(ptr)`.
    fn compile_struct_drop_glue(&mut self, sid: StructId) -> Result<(), Diagnostic> {
        let slayout = self.layout.struct_layout(sid).clone();
        let func_id = self.struct_drop_fns[sid.0 as usize];
        let ptr_ty = self.layout.ptr_type;

        let mut ctx = self.module.make_context();
        ctx.func.signature.params.push(AbiParam::new(ptr_ty));

        let mut fb_ctx = FunctionBuilderContext::new();
        {
            let mut builder = FunctionBuilder::new(&mut ctx.func, &mut fb_ctx);
            let entry = builder.create_block();
            builder.append_block_params_for_function_params(entry);
            builder.switch_to_block(entry);
            builder.seal_block(entry);

            let struct_ptr = builder.block_params(entry)[0];
            for field in &slayout.fields {
                if field.ty.needs_drop() {
                    let fptr = builder.ins().load(
                        ptr_ty,
                        MemFlags::trusted(),
                        struct_ptr,
                        field.offset as i32,
                    );
                    self.emit_drop_value(&mut builder, &field.ty, fptr)?;
                }
            }

            let free_ref = self
                .module
                .declare_func_in_func(self.rt.free, builder.func);
            builder.ins().call(free_ref, &[struct_ptr]);
            builder.ins().return_(&[]);
            builder.finalize();
        }

        self.finalize_and_define(&format!("__escrow_drop_{}", slayout.name), func_id, ctx)
    }

    /// Generate `__escrow_print_<Struct>(ptr)`: formats `Struct { a: ..., b: ... }` matching Stage 5.
    fn compile_struct_print_glue(&mut self, sid: StructId) -> Result<(), Diagnostic> {
        let slayout = self.layout.struct_layout(sid).clone();
        let func_id = self.struct_print_fns[sid.0 as usize];
        let ptr_ty = self.layout.ptr_type;

        // Sort fields alphabetically by name so stdout matches Stage 5's `BTreeMap` order!
        let mut sorted_fields = slayout.fields.clone();
        sorted_fields.sort_by(|a, b| a.name.cmp(&b.name));

        // Pre-intern all formatting C strings.
        let open_id = self.intern_cstr(&format!("{} {{ ", slayout.name))?;
        let sep_id = self.intern_cstr(", ")?;
        let close_id = self.intern_cstr(" }")?;
        let mut field_labels = Vec::with_capacity(sorted_fields.len());
        for f in &sorted_fields {
            field_labels.push(self.intern_cstr(&format!("{}: ", f.name))?);
        }

        let mut ctx = self.module.make_context();
        ctx.func.signature.params.push(AbiParam::new(ptr_ty));

        let mut fb_ctx = FunctionBuilderContext::new();
        {
            let mut builder = FunctionBuilder::new(&mut ctx.func, &mut fb_ctx);
            let entry = builder.create_block();
            builder.append_block_params_for_function_params(entry);
            builder.switch_to_block(entry);
            builder.seal_block(entry);

            let struct_ptr = builder.block_params(entry)[0];
            let print_cstr = self
                .module
                .declare_func_in_func(self.rt.print_inline_cstr, builder.func);

            let open_gv = self.module.declare_data_in_func(open_id, builder.func);
            let open_ptr = builder.ins().global_value(ptr_ty, open_gv);
            builder.ins().call(print_cstr, &[open_ptr]);

            for (idx, field) in sorted_fields.iter().enumerate() {
                if idx > 0 {
                    let sep_gv = self.module.declare_data_in_func(sep_id, builder.func);
                    let sep_ptr = builder.ins().global_value(ptr_ty, sep_gv);
                    builder.ins().call(print_cstr, &[sep_ptr]);
                }
                let lbl_gv = self
                    .module
                    .declare_data_in_func(field_labels[idx], builder.func);
                let lbl_ptr = builder.ins().global_value(ptr_ty, lbl_gv);
                builder.ins().call(print_cstr, &[lbl_ptr]);

                if let Some(cty) = self.layout.clif_type(&field.ty) {
                    let val = builder.ins().load(
                        cty,
                        MemFlags::trusted(),
                        struct_ptr,
                        field.offset as i32,
                    );
                    self.emit_print_inline(&mut builder, &field.ty, val)?;
                }
            }

            let close_gv = self.module.declare_data_in_func(close_id, builder.func);
            let close_ptr = builder.ins().global_value(ptr_ty, close_gv);
            builder.ins().call(print_cstr, &[close_ptr]);
            builder.ins().return_(&[]);
            builder.finalize();
        }

        self.finalize_and_define(&format!("__escrow_print_{}", slayout.name), func_id, ctx)
    }

    /// Emit the exported C-ABI `int main(void)` that invokes `__escrow_fn_main`,
    /// drops any returned heap value, runs `escrow_rt_finish()`, and returns `0`.
    fn compile_c_main_shim(&mut self, program: &CfgProgram) -> Result<(), Diagnostic> {
        let mut sig = self.module.make_signature();
        sig.returns.push(AbiParam::new(types::I32));
        let main_id = self
            .module
            .declare_function("main", Linkage::Export, &sig)
            .map_err(ice)?;

        let mut ctx = self.module.make_context();
        ctx.func.signature = sig;

        let escrow_main_cfg = program.get_fn(program.main_fn);
        let escrow_main_fid = self.user_fns[program.main_fn.0 as usize];

        let mut fb_ctx = FunctionBuilderContext::new();
        {
            let mut builder = FunctionBuilder::new(&mut ctx.func, &mut fb_ctx);
            let entry = builder.create_block();
            builder.switch_to_block(entry);
            builder.seal_block(entry);

            let user_main_ref = self
                .module
                .declare_func_in_func(escrow_main_fid, builder.func);
            let call = builder.ins().call(user_main_ref, &[]);
            if escrow_main_cfg.return_type.needs_drop() {
                let ret_val = builder.inst_results(call)[0];
                self.emit_drop_value(&mut builder, &escrow_main_cfg.return_type, ret_val)?;
            }

            let finish_ref = self
                .module
                .declare_func_in_func(self.rt.rt_finish, builder.func);
            builder.ins().call(finish_ref, &[]);

            let zero = builder.ins().iconst(types::I32, 0);
            builder.ins().return_(&[zero]);
            builder.finalize();
        }

        self.finalize_and_define("main (C entry shim)", main_id, ctx)
    }

    /// Lower one user [`ControlFlowGraph`] into Cranelift IR and compile to machine code.
    fn compile_user_function(
        &mut self,
        cfg: &ControlFlowGraph,
        program: &CfgProgram,
    ) -> Result<(), Diagnostic> {
        let func_id = self.user_fns[cfg.fn_id.0 as usize];
        let mut ctx = self.module.make_context();

        for &p in &cfg.params {
            if let Some(cty) = self.layout.clif_type(&cfg.var_info(p).ty) {
                ctx.func.signature.params.push(AbiParam::new(cty));
            }
        }
        if let Some(rty) = self.layout.clif_type(&cfg.return_type) {
            ctx.func.signature.returns.push(AbiParam::new(rty));
        }

        // Pre-intern all string literals used in this function before borrowing `builder`.
        let mut string_data: Vec<Option<DataId>> = Vec::new();
        for bb in &cfg.blocks {
            for inst in &bb.instructions {
                if let Instruction::AssignConst {
                    value: Literal::String(s),
                    ..
                } = &inst.kind
                {
                    let did = self.intern_bytes(s.as_bytes())?;
                    string_data.push(Some(did));
                } else {
                    string_data.push(None);
                }
            }
        }

        let reachable: std::collections::HashSet<BlockId> =
            cfg.reachable_blocks().into_iter().collect();

        let mut fb_ctx = FunctionBuilderContext::new();
        {
            let mut builder = FunctionBuilder::new(&mut ctx.func, &mut fb_ctx);

            // 1. Allocate a Cranelift StackSlot for every non-void local/temp,
            //    plus a 1-byte drop-flag StackSlot for any variable with `has_drop_flag`.
            let mut val_slots: Vec<Option<StackSlot>> = vec![None; cfg.vars.len()];
            let mut drop_slots: Vec<Option<StackSlot>> = vec![None; cfg.vars.len()];

            for v in &cfg.vars {
                let idx = v.id.0 as usize;
                if let Some(cty) = self.layout.clif_type(&v.ty) {
                    let align_shift = if cty.bytes() >= 8 { 3 } else { 0 };
                    let slot = builder.create_sized_stack_slot(StackSlotData::new(
                        StackSlotKind::ExplicitSlot,
                        cty.bytes(),
                        align_shift,
                    ));
                    val_slots[idx] = Some(slot);
                }
                if v.has_drop_flag {
                    let dslot = builder.create_sized_stack_slot(StackSlotData::new(
                        StackSlotKind::ExplicitSlot,
                        1,
                        0,
                    ));
                    drop_slots[idx] = Some(dslot);
                }
            }

            // 2. Create one Cranelift Block per reachable CFG BasicBlock.
            let mut clif_blocks: Vec<Option<Block>> = vec![None; cfg.blocks.len()];
            for bb in &cfg.blocks {
                if reachable.contains(&bb.id) {
                    clif_blocks[bb.id.0 as usize] = Some(builder.create_block());
                }
            }

            // 3. Emit entry block prologue: spill parameters into their stack slots & init drop flags.
            let entry_block = clif_blocks[cfg.entry.0 as usize].unwrap();
            builder.append_block_params_for_function_params(entry_block);
            builder.switch_to_block(entry_block);

            // Initialize all drop flags to 0 (uninit) at function entry.
            let zero_i8 = builder.ins().iconst(types::I8, 0);
            let one_i8 = builder.ins().iconst(types::I8, 1);
            for dslot in drop_slots.iter().flatten() {
                builder.ins().stack_store(zero_i8, *dslot, 0);
            }

            let mut param_idx = 0usize;
            for &p in &cfg.params {
                if let Some(slot) = val_slots[p.0 as usize] {
                    let pval = builder.block_params(entry_block)[param_idx];
                    param_idx += 1;
                    builder.ins().stack_store(pval, slot, 0);
                    if let Some(dslot) = drop_slots[p.0 as usize] {
                        builder.ins().stack_store(one_i8, dslot, 0);
                    }
                }
            }

            // 4. Lower every reachable basic block in order.
            let mut inst_cursor = 0usize;
            for bb in &cfg.blocks {
                let n = bb.instructions.len();
                let Some(cblock) = clif_blocks[bb.id.0 as usize] else {
                    inst_cursor += n;
                    continue;
                };
                if bb.id != cfg.entry {
                    builder.switch_to_block(cblock);
                }

                for inst in &bb.instructions {
                    let lit_did = string_data[inst_cursor];
                    inst_cursor += 1;
                    self.lower_instruction(
                        &mut builder,
                        cfg,
                        program,
                        &inst.kind,
                        lit_did,
                        &val_slots,
                        &drop_slots,
                    )?;
                }

                self.lower_terminator(
                    &mut builder,
                    cfg,
                    &bb.terminator,
                    &clif_blocks,
                    &val_slots,
                );
            }

            builder.seal_all_blocks();
            builder.finalize();
        }

        self.finalize_and_define(&format!("fn {}", cfg.name), func_id, ctx)
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_instruction(
        &mut self,
        builder: &mut FunctionBuilder,
        cfg: &ControlFlowGraph,
        program: &CfgProgram,
        inst: &Instruction,
        lit_did: Option<DataId>,
        val_slots: &[Option<StackSlot>],
        drop_slots: &[Option<StackSlot>],
    ) -> Result<(), Diagnostic> {
        let ptr_ty = self.layout.ptr_type;
        let layout_clone = self.layout.clone();

        let load_var = |b: &mut FunctionBuilder, v: VarId| -> Option<Value> {
            let slot = val_slots[v.0 as usize]?;
            let cty = layout_clone.clif_type(&cfg.var_info(v).ty)?;
            Some(b.ins().stack_load(cty, slot, 0))
        };

        let store_var = |b: &mut FunctionBuilder, v: VarId, val: Value| {
            if let Some(slot) = val_slots[v.0 as usize] {
                b.ins().stack_store(val, slot, 0);
            }
            if let Some(dslot) = drop_slots[v.0 as usize] {
                let one = b.ins().iconst(types::I8, 1);
                b.ins().stack_store(one, dslot, 0);
            }
        };

        let clear_drop_flag = |b: &mut FunctionBuilder, v: VarId| {
            if let Some(dslot) = drop_slots[v.0 as usize] {
                let zero = b.ins().iconst(types::I8, 0);
                b.ins().stack_store(zero, dslot, 0);
            }
        };

        match inst {
            Instruction::AssignConst { dest, value } => match value {
                Literal::Int(n) => {
                    let v = builder.ins().iconst(types::I64, *n);
                    store_var(builder, *dest, v);
                }
                Literal::Bool(flag) => {
                    let v = builder.ins().iconst(types::I8, *flag as i64);
                    store_var(builder, *dest, v);
                }
                Literal::String(s) => {
                    let did = lit_did.expect("string literal pre-interned");
                    let gv = self.module.declare_data_in_func(did, builder.func);
                    let data_ptr = builder.ins().global_value(ptr_ty, gv);
                    let len_val = builder.ins().iconst(types::I64, s.len() as i64);
                    let str_new = self
                        .module
                        .declare_func_in_func(self.rt.str_new, builder.func);
                    let call = builder.ins().call(str_new, &[data_ptr, len_val]);
                    let res = builder.inst_results(call)[0];
                    store_var(builder, *dest, res);
                }
                Literal::Void => {}
            },

            Instruction::Copy { dest, src } => {
                if let Some(val) = load_var(builder, *src) {
                    store_var(builder, *dest, val);
                }
            }

            Instruction::Move { dest, src } => {
                if let Some(val) = load_var(builder, *src) {
                    if !cfg.var_info(*src).ty.is_copyable() {
                        clear_drop_flag(builder, *src);
                    }
                    store_var(builder, *dest, val);
                }
            }

            Instruction::BorrowRead { dest, target }
            | Instruction::BorrowWrite { dest, target } => {
                if let Some(target_slot) = val_slots[target.0 as usize] {
                    let addr = builder.ins().stack_addr(ptr_ty, target_slot, 0);
                    store_var(builder, *dest, addr);
                }
            }

            Instruction::Mutate {
                target,
                value,
                through_ref,
                move_value,
            } => {
                if *through_ref {
                    let slot_ptr = load_var(builder, *target).unwrap();
                    let target_ty = &cfg.var_info(*target).ty;
                    let val_ty = &cfg.var_info(*value).ty;

                    // `write(w: Edit<Buffer>, s: string)` -> append string into Buffer.
                    if !*move_value
                        && matches!(target_ty, Type::Edit(inner) if matches!(inner.as_ref(), Type::Buffer))
                        && matches!(val_ty, Type::String)
                    {
                        let buf_ptr =
                            builder
                                .ins()
                                .load(ptr_ty, MemFlags::trusted(), slot_ptr, 0);
                        let str_ptr = load_var(builder, *value).unwrap();
                        let write_ref = self
                            .module
                            .declare_func_in_func(self.rt.buf_write, builder.func);
                        builder.ins().call(write_ref, &[buf_ptr, str_ptr]);
                        return Ok(());
                    }

                    // General `set(w: Edit<T>, val: T)` -> free old `*w` if needed, store new value.
                    let inner_ty = target_ty.deref_type().unwrap().clone();
                    if inner_ty.needs_drop() {
                        let old_ptr =
                            builder
                                .ins()
                                .load(ptr_ty, MemFlags::trusted(), slot_ptr, 0);
                        self.emit_drop_value(builder, &inner_ty, old_ptr)?;
                    }
                    if let Some(new_val) = load_var(builder, *value) {
                        if *move_value && !val_ty.is_copyable() {
                            clear_drop_flag(builder, *value);
                        }
                        builder
                            .ins()
                            .store(MemFlags::trusted(), new_val, slot_ptr, 0);
                    }
                } else if let Some(new_val) = load_var(builder, *value) {
                    if *move_value && !cfg.var_info(*value).ty.is_copyable() {
                        clear_drop_flag(builder, *value);
                    }
                    store_var(builder, *target, new_val);
                }
            }

            Instruction::BinaryOp { dest, op, lhs, rhs } => {
                let lv = load_var(builder, *lhs).unwrap();
                let rv = load_var(builder, *rhs).unwrap();
                let lhs_ty = &cfg.var_info(*lhs).ty;

                let res = if matches!(lhs_ty, Type::String) {
                    let eq_ref = self
                        .module
                        .declare_func_in_func(self.rt.str_eq, builder.func);
                    let call = builder.ins().call(eq_ref, &[lv, rv]);
                    let eq = builder.inst_results(call)[0];
                    match op {
                        BinOp::Eq => eq,
                        BinOp::Ne => builder.ins().bxor_imm(eq, 1),
                        _ => unreachable!(),
                    }
                } else {
                    match op {
                        BinOp::Add => builder.ins().iadd(lv, rv),
                        BinOp::Sub => builder.ins().isub(lv, rv),
                        BinOp::Mul => builder.ins().imul(lv, rv),
                        BinOp::Div => builder.ins().sdiv(lv, rv),
                        BinOp::Mod => builder.ins().srem(lv, rv),
                        BinOp::Eq => builder.ins().icmp(IntCC::Equal, lv, rv),
                        BinOp::Ne => builder.ins().icmp(IntCC::NotEqual, lv, rv),
                        BinOp::Lt => builder.ins().icmp(IntCC::SignedLessThan, lv, rv),
                        BinOp::Le => builder.ins().icmp(IntCC::SignedLessThanOrEqual, lv, rv),
                        BinOp::Gt => builder.ins().icmp(IntCC::SignedGreaterThan, lv, rv),
                        BinOp::Ge => builder.ins().icmp(IntCC::SignedGreaterThanOrEqual, lv, rv),
                        BinOp::And | BinOp::Or => unreachable!("short-circuited in Stage 3"),
                    }
                };
                store_var(builder, *dest, res);
            }

            Instruction::UnaryOp { dest, op, operand } => {
                let v = load_var(builder, *operand).unwrap();
                let res = match op {
                    UnaryOp::Neg => builder.ins().ineg(v),
                    UnaryOp::Not => builder.ins().bxor_imm(v, 1),
                };
                store_var(builder, *dest, res);
            }

            Instruction::MakeStruct {
                dest,
                struct_id,
                fields,
            } => {
                let slayout = self.layout.struct_layout(*struct_id).clone();
                let size_val = builder.ins().iconst(types::I64, slayout.size as i64);
                let alloc_ref = self
                    .module
                    .declare_func_in_func(self.rt.alloc, builder.func);
                let call = builder.ins().call(alloc_ref, &[size_val]);
                let struct_ptr = builder.inst_results(call)[0];

                for (fname, arg) in fields {
                    let fl = slayout.field(fname).expect("field exists in layout");
                    let v = arg.var();
                    if let Some(fval) = load_var(builder, v) {
                        if matches!(arg, CallArg::Move(_)) && !cfg.var_info(v).ty.is_copyable() {
                            clear_drop_flag(builder, v);
                        }
                        builder.ins().store(
                            MemFlags::trusted(),
                            fval,
                            struct_ptr,
                            fl.offset as i32,
                        );
                    }
                }
                store_var(builder, *dest, struct_ptr);
            }

            Instruction::FieldRead { dest, base, field } => {
                let base_ty = &cfg.var_info(*base).ty;
                let (sid, is_ref) = match base_ty {
                    Type::Struct(sid, _) => (*sid, false),
                    Type::View(inner) | Type::Edit(inner) => match inner.as_ref() {
                        Type::Struct(sid, _) => (*sid, true),
                        _ => unreachable!(),
                    },
                    _ => unreachable!(),
                };
                let mut struct_ptr = load_var(builder, *base).unwrap();
                if is_ref {
                    struct_ptr = builder
                        .ins()
                        .load(ptr_ty, MemFlags::trusted(), struct_ptr, 0);
                }
                let fl = self.layout.struct_layout(sid).field(field).unwrap();
                if let Some(cty) = self.layout.clif_type(&fl.ty) {
                    let fval = builder.ins().load(
                        cty,
                        MemFlags::trusted(),
                        struct_ptr,
                        fl.offset as i32,
                    );
                    store_var(builder, *dest, fval);
                }
            }

            Instruction::FieldWrite {
                base,
                field,
                value,
                through_ref,
            } => {
                let base_ty = &cfg.var_info(*base).ty;
                let sid = match base_ty {
                    Type::Struct(sid, _) => *sid,
                    Type::Edit(inner) => match inner.as_ref() {
                        Type::Struct(sid, _) => *sid,
                        _ => unreachable!(),
                    },
                    _ => unreachable!(),
                };
                let mut struct_ptr = load_var(builder, *base).unwrap();
                if *through_ref {
                    struct_ptr = builder
                        .ins()
                        .load(ptr_ty, MemFlags::trusted(), struct_ptr, 0);
                }
                let fl = self.layout.struct_layout(sid).field(field).unwrap().clone();
                if fl.ty.needs_drop() {
                    let old_ptr = builder.ins().load(
                        ptr_ty,
                        MemFlags::trusted(),
                        struct_ptr,
                        fl.offset as i32,
                    );
                    self.emit_drop_value(builder, &fl.ty, old_ptr)?;
                }
                let v = value.var();
                if let Some(new_val) = load_var(builder, v) {
                    if matches!(value, CallArg::Move(_)) && !cfg.var_info(v).ty.is_copyable() {
                        clear_drop_flag(builder, v);
                    }
                    builder.ins().store(
                        MemFlags::trusted(),
                        new_val,
                        struct_ptr,
                        fl.offset as i32,
                    );
                }
            }

            Instruction::Call { dest, callee, args } => match callee {
                Callee::User(target_fn) => {
                    let mut arg_vals = Vec::with_capacity(args.len());
                    for arg in args {
                        let v = arg.var();
                        if let Some(val) = load_var(builder, v) {
                            if matches!(arg, CallArg::Move(_))
                                && !cfg.var_info(v).ty.is_copyable()
                            {
                                clear_drop_flag(builder, v);
                            }
                            arg_vals.push(val);
                        }
                    }
                    let target_fid = self.user_fns[target_fn.0 as usize];
                    let callee_ref = self.module.declare_func_in_func(target_fid, builder.func);
                    let call = builder.ins().call(callee_ref, &arg_vals);
                    if program.get_fn(*target_fn).return_type != Type::Void {
                        let ret_val = builder.inst_results(call)[0];
                        store_var(builder, *dest, ret_val);
                    }
                }
                Callee::Builtin(b) => {
                    self.lower_builtin_call(builder, cfg, *dest, *b, args, val_slots, drop_slots)?;
                }
            },

            Instruction::Free {
                target,
                conditional,
            } => {
                let target_ty = cfg.var_info(*target).ty.clone();
                if !target_ty.needs_drop() {
                    return Ok(());
                }
                if !*conditional {
                    if let Some(ptr) = load_var(builder, *target) {
                        clear_drop_flag(builder, *target);
                        self.emit_drop_value(builder, &target_ty, ptr)?;
                    }
                } else {
                    // Conditional drop guarded by runtime 1-byte drop flag!
                    let dslot = drop_slots[target.0 as usize]
                        .expect("conditional Free must have a drop flag slot");
                    let flag = builder.ins().stack_load(types::I8, dslot, 0);
                    let do_drop_bb = builder.create_block();
                    let after_drop_bb = builder.create_block();
                    builder
                        .ins()
                        .brif(flag, do_drop_bb, &[], after_drop_bb, &[]);

                    builder.switch_to_block(do_drop_bb);
                    clear_drop_flag(builder, *target);
                    if let Some(ptr) = load_var(builder, *target) {
                        self.emit_drop_value(builder, &target_ty, ptr)?;
                    }
                    builder.ins().jump(after_drop_bb, &[]);

                    builder.switch_to_block(after_drop_bb);
                }
            }

            Instruction::StorageDead { .. } => {
                // Zero-cost compile-time lifetime marker.
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_builtin_call(
        &mut self,
        builder: &mut FunctionBuilder,
        cfg: &ControlFlowGraph,
        dest: VarId,
        builtin: BuiltinFn,
        args: &[CallArg],
        val_slots: &[Option<StackSlot>],
        drop_slots: &[Option<StackSlot>],
    ) -> Result<(), Diagnostic> {
        let ptr_ty = self.layout.ptr_type;
        let layout_clone = self.layout.clone();

        let load_var = |b: &mut FunctionBuilder, v: VarId| -> Option<Value> {
            let slot = val_slots[v.0 as usize]?;
            let cty = layout_clone.clif_type(&cfg.var_info(v).ty)?;
            Some(b.ins().stack_load(cty, slot, 0))
        };

        let store_var = |b: &mut FunctionBuilder, v: VarId, val: Value| {
            if let Some(slot) = val_slots[v.0 as usize] {
                b.ins().stack_store(val, slot, 0);
            }
            if let Some(dslot) = drop_slots[v.0 as usize] {
                let one = b.ins().iconst(types::I8, 1);
                b.ins().stack_store(one, dslot, 0);
            }
        };

        match builtin {
            BuiltinFn::CreateBuffer => {
                let cap = load_var(builder, args[0].var()).unwrap();
                let fref = self
                    .module
                    .declare_func_in_func(self.rt.buf_new, builder.func);
                let call = builder.ins().call(fref, &[cap]);
                let ptr = builder.inst_results(call)[0];
                store_var(builder, dest, ptr);
            }
            BuiltinFn::Print => {
                let v = args[0].var();
                let vty = cfg.var_info(v).ty.clone();
                let raw = load_var(builder, v).unwrap();
                let (effective_ty, effective_val) = match &vty {
                    Type::View(inner) | Type::Edit(inner) => {
                        let cty = self.layout.clif_type(inner).unwrap();
                        let loaded = builder.ins().load(cty, MemFlags::trusted(), raw, 0);
                        (inner.as_ref().clone(), loaded)
                    }
                    _ => (vty, raw),
                };
                self.emit_print_line(builder, &effective_ty, effective_val)?;
            }
            BuiltinFn::Read => {
                let v = args[0].var();
                let inner_ty = cfg.var_info(v).ty.deref_type().unwrap().clone();
                let slot_ptr = load_var(builder, v).unwrap();
                if let Some(cty) = self.layout.clif_type(&inner_ty) {
                    let loaded = builder.ins().load(cty, MemFlags::trusted(), slot_ptr, 0);
                    store_var(builder, dest, loaded);
                }
            }
            BuiltinFn::Len => {
                let v = args[0].var();
                let vty = cfg.var_info(v).ty.clone();
                let mut ptr = load_var(builder, v).unwrap();
                let inner_ty = match &vty {
                    Type::View(inner) | Type::Edit(inner) => {
                        ptr = builder.ins().load(ptr_ty, MemFlags::trusted(), ptr, 0);
                        inner.as_ref()
                    }
                    other => other,
                };
                let rt_fn = match inner_ty {
                    Type::Buffer => self.rt.buf_len,
                    Type::String => self.rt.str_len,
                    _ => unreachable!(),
                };
                let fref = self.module.declare_func_in_func(rt_fn, builder.func);
                let call = builder.ins().call(fref, &[ptr]);
                let len_val = builder.inst_results(call)[0];
                store_var(builder, dest, len_val);
            }
            BuiltinFn::Assert => {
                let cond = load_var(builder, args[0].var()).unwrap();
                let fref = self
                    .module
                    .declare_func_in_func(self.rt.assert_fn, builder.func);
                builder.ins().call(fref, &[cond]);
            }
            BuiltinFn::Write | BuiltinFn::Set => {
                unreachable!("write/set lower to Instruction::Mutate")
            }
        }
        Ok(())
    }

    fn lower_terminator(
        &self,
        builder: &mut FunctionBuilder,
        cfg: &ControlFlowGraph,
        term: &Terminator,
        clif_blocks: &[Option<Block>],
        val_slots: &[Option<StackSlot>],
    ) {
        match term {
            Terminator::Goto(target) => {
                let tb = clif_blocks[target.0 as usize].unwrap();
                builder.ins().jump(tb, &[]);
            }
            Terminator::Branch {
                cond,
                then_block,
                else_block,
            } => {
                let slot = val_slots[cond.0 as usize].unwrap();
                let cval = builder.ins().stack_load(types::I8, slot, 0);
                let tb = clif_blocks[then_block.0 as usize].unwrap();
                let eb = clif_blocks[else_block.0 as usize].unwrap();
                builder.ins().brif(cval, tb, &[], eb, &[]);
            }
            Terminator::Return(opt_v) => match opt_v {
                Some(v) => {
                    if let (Some(slot), Some(cty)) = (
                        val_slots[v.0 as usize],
                        self.layout.clif_type(&cfg.var_info(*v).ty),
                    ) {
                        let rval = builder.ins().stack_load(cty, slot, 0);
                        builder.ins().return_(&[rval]);
                    } else {
                        builder.ins().return_(&[]);
                    }
                }
                None => {
                    builder.ins().return_(&[]);
                }
            },
            Terminator::Unreachable => {
                builder.ins().trap(TrapCode::unwrap_user(1));
            }
        }
    }

    fn emit_drop_value(
        &mut self,
        builder: &mut FunctionBuilder,
        ty: &Type,
        ptr: Value,
    ) -> Result<(), Diagnostic> {
        let drop_fid = match ty {
            Type::Buffer => self.rt.buf_free,
            Type::String => self.rt.str_free,
            Type::Struct(sid, _) => self.struct_drop_fns[sid.0 as usize],
            _ => return Ok(()),
        };
        let fref = self.module.declare_func_in_func(drop_fid, builder.func);
        builder.ins().call(fref, &[ptr]);
        Ok(())
    }

    fn emit_print_line(
        &mut self,
        builder: &mut FunctionBuilder,
        ty: &Type,
        val: Value,
    ) -> Result<(), Diagnostic> {
        match ty {
            Type::Int => {
                let f = self
                    .module
                    .declare_func_in_func(self.rt.print_int, builder.func);
                builder.ins().call(f, &[val]);
            }
            Type::Bool => {
                let f = self
                    .module
                    .declare_func_in_func(self.rt.print_bool, builder.func);
                builder.ins().call(f, &[val]);
            }
            Type::String => {
                let f = self
                    .module
                    .declare_func_in_func(self.rt.print_str, builder.func);
                builder.ins().call(f, &[val]);
            }
            Type::Buffer => {
                let f = self
                    .module
                    .declare_func_in_func(self.rt.print_buf, builder.func);
                builder.ins().call(f, &[val]);
            }
            Type::Struct(sid, _) => {
                let pf = self.struct_print_fns[sid.0 as usize];
                let f = self.module.declare_func_in_func(pf, builder.func);
                builder.ins().call(f, &[val]);
                let nl = self
                    .module
                    .declare_func_in_func(self.rt.print_newline, builder.func);
                builder.ins().call(nl, &[]);
            }
            Type::Void | Type::View(_) | Type::Edit(_) => {}
        }
        Ok(())
    }

    fn emit_print_inline(
        &mut self,
        builder: &mut FunctionBuilder,
        ty: &Type,
        val: Value,
    ) -> Result<(), Diagnostic> {
        match ty {
            Type::Int => {
                let f = self
                    .module
                    .declare_func_in_func(self.rt.print_inline_int, builder.func);
                builder.ins().call(f, &[val]);
            }
            Type::Bool => {
                let f = self
                    .module
                    .declare_func_in_func(self.rt.print_inline_bool, builder.func);
                builder.ins().call(f, &[val]);
            }
            Type::String => {
                let f = self
                    .module
                    .declare_func_in_func(self.rt.print_inline_str, builder.func);
                builder.ins().call(f, &[val]);
            }
            Type::Buffer => {
                let f = self
                    .module
                    .declare_func_in_func(self.rt.print_inline_buf, builder.func);
                builder.ins().call(f, &[val]);
            }
            Type::Struct(sid, _) => {
                let pf = self.struct_print_fns[sid.0 as usize];
                let f = self.module.declare_func_in_func(pf, builder.func);
                builder.ins().call(f, &[val]);
            }
            Type::Void | Type::View(_) | Type::Edit(_) => {}
        }
        Ok(())
    }
}

fn ice(err: impl std::fmt::Display) -> Diagnostic {
    Diagnostic::new(
        ErrorKind::InternalCompilerError,
        format!("Cranelift codegen error: {}", err),
        None,
    )
}
