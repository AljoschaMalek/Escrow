//! Stage 3: Control-Flow Graph (CFG / Flowchart) representation, builder, and dumper.
//! Active from: Slice 1.

pub mod builder;
pub mod dump;
pub mod ir;

use crate::diag::Diagnostic;
use crate::sema::CheckedProgram;
use ir::ProgramCfg;

pub fn build(checked: &CheckedProgram) -> Result<ProgramCfg, Diagnostic> {
    builder::build_program(checked)
}
