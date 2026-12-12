//! Stage 3 — Control-Flow Graph module entry point.

pub mod builder;
pub mod dump;
pub mod ir;

use crate::diag::{Diagnostic, SourceMap};
use crate::sema::core_tree::CheckedProgram;

pub fn build(checked: &CheckedProgram, source_map: &SourceMap) -> Result<ir::CfgProgram, Diagnostic> {
    builder::build(checked, source_map)
}
