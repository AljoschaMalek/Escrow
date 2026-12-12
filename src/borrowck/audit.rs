//! Stage 4, Pass 3: Forward Access Audit (the Borrow Checker proper).
//! Tracks `ActiveBorrows` per target variable using Pass 2's `LivenessMap`
//! so borrows end right after their reference's last use (non-lexical lifetimes).
//! Active from: Slice 3.

use crate::borrowck::liveness::LivenessMap;
use crate::cfg::ir::{ControlFlowGraph, VarId};
use crate::diag::Diagnostic;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BorrowKind {
    Shared,    // view(x) -> View<T>
    Exclusive, // edit(x) -> Edit<T>
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ActiveBorrow {
    pub ref_var: VarId,
    pub target: VarId,
    pub kind: BorrowKind,
}

pub fn check_borrows(
    cfg: &ControlFlowGraph,
    liveness: &LivenessMap,
    trace: bool,
) -> Result<(), Diagnostic> {
    // PSEUDOCODE (Forward dataflow to fixpoint):
    //   1. Track `active_borrows: HashSet<ActiveBorrow>` at every point
    //   2. For each instruction at point P = (block.id, i):
    //        - First, kill any borrow whose `ref_var` is NO LONGER in `liveness[P]`!
    //          (This is what makes non-lexical lifetimes work.)
    //        - Check instruction against remaining active borrows:
    //            BorrowRead { dest, target }:
    //              if any Exclusive borrow on `target` is active -> ERROR
    //              insert ActiveBorrow { ref_var: dest, target, kind: Shared }
    //            BorrowWrite { dest, target }:
    //              if ANY borrow (Shared or Exclusive) on `target` is active -> ERROR
    //              insert ActiveBorrow { ref_var: dest, target, kind: Exclusive }
    //            Move { src, .. } | Mutate { target: src, .. } | Free { target: src }:
    //              if ANY borrow on `src` is active -> ERROR
    //              (Note: writing *through* an active Exclusive reference is allowed!)
    //        - If `trace` is true, print instruction + active_borrows
    //   3. Return Ok(()) or the first borrow Diagnostic
    todo!("Slice 3: implement borrowck::audit::check_borrows")
}
