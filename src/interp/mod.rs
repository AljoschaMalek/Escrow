//! Stage 5: Reference Interpreter + Sanity-Check Simulated Heap.
//! Active from: Slice 1 (stack values) -> Slice 2 (heap + isFreed ICE checks).

pub mod heap;
pub mod vm;

use crate::cfg::ir::ProgramCfg;
use crate::diag::Diagnostic;

pub fn run(program: &ProgramCfg) -> Result<(), Diagnostic> {
    vm::execute(program)
}
