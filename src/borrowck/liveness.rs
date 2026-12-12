//! Stage 4, Pass 2: Backward Liveness Analysis.
//! Computes which variables may still be used in the future at every instruction point.
//! Emits no errors itself — supplies last-use info to Pass 3 (`audit.rs`).
//! Active from: Slice 3.

use std::collections::{HashMap, HashSet};

use crate::cfg::ir::{BlockId, ControlFlowGraph, VarId};

/// Exact point in a function's CFG: (which block, which instruction index).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockPoint {
    pub block: BlockId,
    pub inst_index: usize,
}

/// Maps each `BlockPoint` to the set of variables still live *after* that instruction.
pub type LivenessMap = HashMap<BlockPoint, HashSet<VarId>>;

pub fn compute_liveness(cfg: &ControlFlowGraph) -> LivenessMap {
    // PSEUDOCODE (Backward dataflow to fixpoint):
    //   1. Initialize live_in[block] = empty set for all blocks
    //   2. Repeat until no block's live_in changes (handles loops!):
    //        For each block (in reverse order):
    //          - live = union of live_in[succ] for every successor of block's terminator
    //          - Add any variable read by the terminator (e.g., Branch.cond, Return.val)
    //          - Walk instructions from LAST to FIRST:
    //              record live_after[(block.id, i)] = live.clone()
    //              remove variables WRITTEN (def) by instruction i
    //              insert variables READ (use) by instruction i
    //          - live_in[block] = live
    //   3. Return live_after map
    todo!("Slice 3: implement borrowck::liveness::compute_liveness")
}
