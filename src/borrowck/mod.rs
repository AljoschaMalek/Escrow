//! Stage 4: Borrow Checker — runs 3 dataflow passes over each function's CFG.
//! Active from: Slice 2 (Pass 1: moves) -> Slice 3 (Pass 2: liveness, Pass 3: audit).

pub mod audit;
pub mod liveness;
pub mod moves;

use crate::cfg::ir::ProgramCfg;
use crate::diag::Diagnostic;

/// Runs ownership and borrow checks on every function in the program.
/// In Slice 1, this is a no-op so we can execute basic programs first.
pub fn check(program: &ProgramCfg, trace_audit: bool) -> Result<(), Diagnostic> {
    // PSEUDOCODE (Slices 2 & 3):
    //   For each cfg in program.functions.values():
    //     Pass 1 (Slice 2): moves::check_moves(cfg, trace_audit)?
    //     Pass 2 (Slice 3): live_map = liveness::compute_liveness(cfg)
    //     Pass 3 (Slice 3): audit::check_borrows(cfg, &live_map, trace_audit)?
    //   return Ok(())
    let _ = (program, trace_audit);
    Ok(())
}
