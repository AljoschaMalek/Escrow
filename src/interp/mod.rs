//! Stage 5 — Interpreter module entry point.

pub mod heap;
pub mod vm;

use crate::cfg::ir::CfgProgram;
use crate::diag::{Diagnostic, SourceMap};

pub fn run(
    program: &CfgProgram,
    source_map: &SourceMap,
    print_stdout: bool,
) -> Result<vm::RunReport, Diagnostic> {
    vm::run(program, source_map, print_stdout)
}
