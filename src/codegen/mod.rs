//! Stage 5b — Native Machine-Code Backend Architecture (`src/codegen/`).
//!
//! Sits cleanly alongside Stage 5a ([`crate::interp`]): both consume the exact same
//! verified, drop-elaborated [`CfgProgram`].
//!
//! # Extendability
//! All native backends implement [`CodegenBackend`], keeping target lowering, object
//! emission, and linking cleanly decoupled from Stages 1–4. Adding a future LLVM, C,
//! or WebAssembly backend requires zero changes to the frontend, sema, CFG, or borrowck.

pub mod cranelift;
pub mod layout;
pub mod linker;
pub mod runtime;

use std::fs;
use std::path::Path;

use crate::cfg::ir::CfgProgram;
use crate::diag::{Diagnostic, ErrorKind};

/// Optimization level passed to the native backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OptLevel {
    None,
    #[default]
    Speed,
}

/// Configuration for native compilation.
#[derive(Debug, Clone, Default)]
pub struct CodegenOptions {
    pub opt_level: OptLevel,
    pub capture_clif: bool,
    pub capture_asm: bool,
}

/// Artifacts produced by a native [`CodegenBackend`].
#[derive(Debug, Clone)]
pub struct CodegenArtifact {
    pub target_triple: String,
    pub object_bytes: Vec<u8>,
    pub ir_text: String,
    pub asm_text: String,
}

/// Pluggable interface for native compilation backends (Cranelift today; LLVM/WASM/C tomorrow).
pub trait CodegenBackend {
    fn name(&self) -> &'static str;
    fn compile(
        &self,
        program: &CfgProgram,
        options: &CodegenOptions,
    ) -> Result<CodegenArtifact, Diagnostic>;
}

/// Compile `program` with the default Cranelift native backend.
pub fn compile_native(
    program: &CfgProgram,
    options: &CodegenOptions,
) -> Result<CodegenArtifact, Diagnostic> {
    let backend = cranelift::CraneliftBackend;
    backend.compile(program, options)
}

/// Write a compiled `.obj` / `.o` artifact to disk.
pub fn write_object(artifact: &CodegenArtifact, path: &Path) -> Result<(), Diagnostic> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| {
                Diagnostic::new(
                    ErrorKind::InternalCompilerError,
                    format!("failed to create directory '{}': {}", parent.display(), e),
                    None,
                )
            })?;
        }
    }
    fs::write(path, &artifact.object_bytes).map_err(|e| {
        Diagnostic::new(
            ErrorKind::InternalCompilerError,
            format!("failed to write object file '{}': {}", path.display(), e),
            None,
        )
    })
}

/// Compile `program` to a standalone native executable at `output_exe`.
pub fn build_executable(
    program: &CfgProgram,
    output_exe: &Path,
    options: &CodegenOptions,
) -> Result<CodegenArtifact, Diagnostic> {
    let artifact = compile_native(program, options)?;
    linker::link_executable(&artifact.object_bytes, output_exe)?;
    Ok(artifact)
}
