//! Stage 5b (Runtime ABI) — Native C Runtime Source & Cranelift Function Imports.
//!
//! Declares every `extern "C"` helper from `escrow_rt.c` inside a Cranelift [`Module`]
//! so generated machine code can allocate buffers/strings/structs, print values, check
//! assertions, and run optional `ESCROW_DEBUG_HEAP=1` leak/double-free checks.

use cranelift_codegen::ir::{types, AbiParam, Signature};
use cranelift_module::{FuncId, Linkage, Module};

use crate::diag::{Diagnostic, ErrorKind};

/// Embedded C source for `escrow_rt.c` so the compiler is 100% self-contained.
pub const RUNTIME_C_SOURCE: &str = include_str!("escrow_rt.c");

/// Cranelift [`FuncId`] handles for every C runtime symbol imported by generated code.
#[derive(Debug, Clone, Copy)]
pub struct RuntimeFuncs {
    pub alloc: FuncId,
    pub free: FuncId,
    pub buf_new: FuncId,
    pub buf_write: FuncId,
    pub buf_len: FuncId,
    pub buf_free: FuncId,
    pub str_new: FuncId,
    pub str_len: FuncId,
    pub str_eq: FuncId,
    pub str_free: FuncId,
    pub print_int: FuncId,
    pub print_bool: FuncId,
    pub print_str: FuncId,
    pub print_buf: FuncId,
    pub print_inline_cstr: FuncId,
    pub print_inline_int: FuncId,
    pub print_inline_bool: FuncId,
    pub print_inline_str: FuncId,
    pub print_inline_buf: FuncId,
    pub print_newline: FuncId,
    pub assert_fn: FuncId,
    pub rt_finish: FuncId,
}

impl RuntimeFuncs {
    pub fn declare_all<M: Module>(module: &mut M) -> Result<Self, Diagnostic> {
        let ptr = module.target_config().pointer_type();

        let decl = |m: &mut M,
                    name: &str,
                    params: &[types::Type],
                    ret: Option<types::Type>|
         -> Result<FuncId, Diagnostic> {
            let mut sig: Signature = m.make_signature();
            for &p in params {
                sig.params.push(AbiParam::new(p));
            }
            if let Some(r) = ret {
                sig.returns.push(AbiParam::new(r));
            }
            m.declare_function(name, Linkage::Import, &sig)
                .map_err(|e| {
                    Diagnostic::new(
                        ErrorKind::InternalCompilerError,
                        format!("Cranelift runtime declare '{}' failed: {}", name, e),
                        None,
                    )
                })
        };

        Ok(Self {
            alloc: decl(module, "escrow_alloc", &[types::I64], Some(ptr))?,
            free: decl(module, "escrow_free", &[ptr], None)?,
            buf_new: decl(module, "escrow_buf_new", &[types::I64], Some(ptr))?,
            buf_write: decl(module, "escrow_buf_write", &[ptr, ptr], None)?,
            buf_len: decl(module, "escrow_buf_len", &[ptr], Some(types::I64))?,
            buf_free: decl(module, "escrow_buf_free", &[ptr], None)?,
            str_new: decl(module, "escrow_str_new", &[ptr, types::I64], Some(ptr))?,
            str_len: decl(module, "escrow_str_len", &[ptr], Some(types::I64))?,
            str_eq: decl(module, "escrow_str_eq", &[ptr, ptr], Some(types::I8))?,
            str_free: decl(module, "escrow_str_free", &[ptr], None)?,
            print_int: decl(module, "escrow_print_int", &[types::I64], None)?,
            print_bool: decl(module, "escrow_print_bool", &[types::I8], None)?,
            print_str: decl(module, "escrow_print_str", &[ptr], None)?,
            print_buf: decl(module, "escrow_print_buf", &[ptr], None)?,
            print_inline_cstr: decl(module, "escrow_print_inline_cstr", &[ptr], None)?,
            print_inline_int: decl(module, "escrow_print_inline_int", &[types::I64], None)?,
            print_inline_bool: decl(module, "escrow_print_inline_bool", &[types::I8], None)?,
            print_inline_str: decl(module, "escrow_print_inline_str", &[ptr], None)?,
            print_inline_buf: decl(module, "escrow_print_inline_buf", &[ptr], None)?,
            print_newline: decl(module, "escrow_print_newline", &[], None)?,
            assert_fn: decl(module, "escrow_assert", &[types::I8], None)?,
            rt_finish: decl(module, "escrow_rt_finish", &[], None)?,
        })
    }
}
