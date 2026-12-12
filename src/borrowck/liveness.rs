//! Stage 4, Pass 2 — Backward Dataflow Liveness Analysis (NLL).
//!
//! Computes the set of variables that may still be read along any forward path from every
//! `BlockPoint` (`live_before` and `live_after`). Emits no errors itself; instead, it tells
//! Pass 3 the exact **last use** of every reference so borrows end as soon as their holder
//! is no longer live (Non-Lexical Lifetimes).
//!
//! # Real Rust Counterpart
//! Corresponds to `rustc_mir_dataflow::impls::MaybeLiveLocals` used by NLL (`rustc_borrowck`).

use std::collections::{BTreeSet, VecDeque};

use crate::cfg::ir::*;
use crate::sema::core_tree::VarId;

/// Per-point live variable sets computed by Pass 2.
#[derive(Debug, Clone)]
pub struct LivenessResult {
    /// Variables live immediately *before* instruction `i` (terminator at `len()`).
    pub live_before: Vec<Vec<BTreeSet<VarId>>>,
    /// Variables live immediately *after* instruction `i` (terminator at `len()`).
    pub live_after: Vec<Vec<BTreeSet<VarId>>>,
}

/// Run backward fixed-point liveness analysis over `cfg`.
pub fn analyze_liveness(cfg: &ControlFlowGraph) -> LivenessResult {
    let num_blocks = cfg.blocks.len();
    let preds = cfg.predecessors();

    let mut live_in: Vec<BTreeSet<VarId>> = vec![BTreeSet::new(); num_blocks];
    let mut live_out: Vec<BTreeSet<VarId>> = vec![BTreeSet::new(); num_blocks];

    // Seed worklist with all blocks in reverse order for fast convergence.
    let mut worklist = VecDeque::new();
    for id in (0..num_blocks as u32).rev() {
        worklist.push_back(BlockId(id));
    }

    while let Some(bb_id) = worklist.pop_front() {
        let bb = cfg.block(bb_id);
        let mut out_set = BTreeSet::new();
        for succ in bb.terminator.successors() {
            out_set.extend(&live_in[succ.0 as usize]);
        }
        live_out[bb_id.0 as usize] = out_set.clone();

        // Walk backward: terminator first, then instructions in reverse.
        let mut cur = out_set;
        apply_term_liveness(&mut cur, &bb.terminator);
        for inst in bb.instructions.iter().rev() {
            apply_inst_liveness(&mut cur, &inst.kind);
        }

        if cur != live_in[bb_id.0 as usize] {
            live_in[bb_id.0 as usize] = cur;
            for &pred in &preds[bb_id.0 as usize] {
                worklist.push_back(pred);
            }
        }
    }

    // Materialize exact per-point `live_before` and `live_after` snapshots.
    let mut live_before = Vec::with_capacity(num_blocks);
    let mut live_after = Vec::with_capacity(num_blocks);

    for bb in &cfg.blocks {
        let n = bb.instructions.len();
        let mut b_before = vec![BTreeSet::new(); n + 1];
        let mut b_after = vec![BTreeSet::new(); n + 1];

        let mut cur = live_out[bb.id.0 as usize].clone();
        b_after[n] = cur.clone();
        apply_term_liveness(&mut cur, &bb.terminator);
        b_before[n] = cur.clone();

        for i in (0..n).rev() {
            b_after[i] = cur.clone();
            apply_inst_liveness(&mut cur, &bb.instructions[i].kind);
            b_before[i] = cur.clone();
        }

        live_before.push(b_before);
        live_after.push(b_after);
    }

    LivenessResult {
        live_before,
        live_after,
    }
}

fn apply_term_liveness(live: &mut BTreeSet<VarId>, term: &Terminator) {
    match term {
        Terminator::Branch { cond, .. } => {
            live.insert(*cond);
        }
        Terminator::Return(Some(v)) => {
            live.insert(*v);
        }
        Terminator::Goto(_) | Terminator::Return(None) | Terminator::Unreachable => {}
    }
}

fn apply_inst_liveness(live: &mut BTreeSet<VarId>, inst: &Instruction) {
    match inst {
        Instruction::AssignConst { dest, .. } => {
            live.remove(dest);
        }
        Instruction::Copy { dest, src } | Instruction::Move { dest, src } => {
            live.remove(dest);
            live.insert(*src);
        }
        Instruction::BorrowRead { dest, target } | Instruction::BorrowWrite { dest, target } => {
            live.remove(dest);
            live.insert(*target);
        }
        Instruction::Mutate {
            target,
            value,
            through_ref,
            ..
        } => {
            if *through_ref {
                live.insert(*target);
                live.insert(*value);
            } else {
                live.remove(target);
                live.insert(*value);
            }
        }
        Instruction::BinaryOp { dest, lhs, rhs, .. } => {
            live.remove(dest);
            live.insert(*lhs);
            live.insert(*rhs);
        }
        Instruction::UnaryOp { dest, operand, .. } => {
            live.remove(dest);
            live.insert(*operand);
        }
        Instruction::MakeStruct { dest, fields, .. } => {
            live.remove(dest);
            for (_, arg) in fields {
                live.insert(arg.var());
            }
        }
        Instruction::FieldRead { dest, base, .. } => {
            live.remove(dest);
            live.insert(*base);
        }
        Instruction::FieldWrite { base, value, .. } => {
            live.insert(*base);
            live.insert(value.var());
        }
        Instruction::Call { dest, args, .. } => {
            live.remove(dest);
            for arg in args {
                live.insert(arg.var());
            }
        }
        Instruction::Free { target, .. } => {
            live.insert(*target);
        }
        Instruction::StorageDead { target } => {
            live.remove(target);
        }
    }
}
