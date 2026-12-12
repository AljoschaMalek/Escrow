//! Stage 4, Pass 1: Forward Move Analysis.
//! Tracks each variable as `Uninit`, `Alive`, or `Moved` along every CFG path.
//! Active from: Slice 2.

use crate::cfg::ir::ControlFlowGraph;
use crate::diag::Diagnostic;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarState {
    Uninit,
    Alive,
    Moved,
}

pub fn check_moves(cfg: &ControlFlowGraph, trace: bool) -> Result<(), Diagnostic> {
    // PSEUDOCODE (Forward dataflow to fixpoint):
    //   1. Initialize entry block input state:
    //        params -> Alive, all other locals -> Uninit
    //   2. Repeat until no block's state changes (handles loops!):
    //        For each block:
    //          - Merge incoming predecessor exit states:
    //              if Moved on ANY incoming path  -> Moved
    //              else if Uninit on ANY path     -> Uninit
    //              else                           -> Alive
    //          - Step through each instruction in the block:
    //              AssignConst(dest, _)  -> state[dest] = Alive
    //              Copy(dest, src)       -> require src == Alive; state[dest] = Alive
    //              Move(dest, src)       -> require src == Alive; state[src] = Moved; state[dest] = Alive
    //              BorrowRead/Write(_, t)-> require t == Alive
    //              Free(target)          -> if target == Alive { state[target] = Moved }
    //              Call(dest, _, args)   -> check args according to Copy/Move rule; state[dest] = Alive
    //          - If `trace` is true, log variable states after each instruction
    //   3. Return Ok(()) or the first ownership Diagnostic
    todo!("Slice 2: implement borrowck::moves::check_moves")
}
