//! Stage 4, Pass 3 — Forward Dataflow Borrow & Access Audit (Non-Lexical Lifetimes).
//!
//! Combines Pass 2's liveness sets with active loan tracking to enforce Rust's Aliasing XOR
//! Mutability law and prevent dangling references:
//! - A borrow is active from `BorrowRead`/`BorrowWrite` only while its holder (or any
//!   rebound alias copied/moved from it) remains in `live_before[point]`.
//! - Rejects `BorrowWrite` if *any* borrow of `target` is active.
//! - Rejects `BorrowRead` or direct read of `target` if an `Exclusive` borrow of `target` is active.
//! - Rejects moving, directly mutating, freeing, or ending the scope (`StorageDead`) of `target`
//!   while *any* borrow of `target` is active.
//! - Permits reading/writing *through* an active `Edit<T>` reference.
//!
//! # Real Rust Counterpart
//! Corresponds to `rustc_borrowck::consumers` / NLL region inference & borrow check
//! (and Polonius's `loan_live_at` + `origin_contains_loan_on_entry`).

use std::collections::{BTreeSet, VecDeque};
use std::fmt;

use crate::borrowck::liveness::LivenessResult;
use crate::cfg::ir::*;
use crate::diag::{Diagnostic, ErrorKind, Span};
use crate::sema::core_tree::VarId;

/// Shared (`view`) vs. Exclusive (`edit`) borrow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BorrowKind {
    Shared,
    Exclusive,
}

impl fmt::Display for BorrowKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BorrowKind::Shared => write!(f, "view"),
            BorrowKind::Exclusive => write!(f, "edit"),
        }
    }
}

/// An active loan tracked by Pass 3: `holder` currently borrows `target` with `kind`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ActiveBorrow {
    pub holder: VarId,
    pub target: VarId,
    pub kind: BorrowKind,
    pub created_at: Option<Span>,
}

/// Per-point active borrow sets recorded by Pass 3 for `--trace-audit`.
#[derive(Debug, Clone)]
pub struct AuditPassResult {
    pub borrows_before: Vec<Vec<BTreeSet<ActiveBorrow>>>,
    pub borrows_after: Vec<Vec<BTreeSet<ActiveBorrow>>>,
    /// Exact CFG point where the first borrow conflict was detected, if any.
    pub error_point: Option<BlockPoint>,
}

/// Run fixed-point Pass 3 Borrow & Access Audit on `cfg` using `liveness`.
pub fn audit_borrows(
    cfg: &ControlFlowGraph,
    liveness: &LivenessResult,
) -> (AuditPassResult, Option<Diagnostic>) {
    let num_blocks = cfg.blocks.len();
    let preds = cfg.predecessors();

    let mut block_in: Vec<Option<BTreeSet<ActiveBorrow>>> = vec![None; num_blocks];
    let mut block_out: Vec<Option<BTreeSet<ActiveBorrow>>> = vec![None; num_blocks];

    let mut worklist = VecDeque::new();
    block_in[cfg.entry.0 as usize] = Some(BTreeSet::new());
    worklist.push_back(cfg.entry);

    // Forward fixed-point propagation of active loans (pruned by NLL liveness at every step).
    while let Some(bb_id) = worklist.pop_front() {
        let mut active = match &block_in[bb_id.0 as usize] {
            Some(s) => s.clone(),
            None => continue,
        };
        let bb = cfg.block(bb_id);
        let bi = bb_id.0 as usize;

        for (i, inst) in bb.instructions.iter().enumerate() {
            prune_dead(&mut active, &liveness.live_before[bi][i]);
            apply_borrow_transfer(&mut active, &inst.kind, inst.span);
            prune_dead(&mut active, &liveness.live_after[bi][i]);
        }

        let term_idx = bb.instructions.len();
        prune_dead(&mut active, &liveness.live_before[bi][term_idx]);
        prune_dead(&mut active, &liveness.live_after[bi][term_idx]);

        let changed = match &block_out[bi] {
            Some(prev) => prev != &active,
            None => true,
        };
        if changed {
            block_out[bi] = Some(active);
            for succ in bb.terminator.successors() {
                let si = succ.0 as usize;
                let mut union_set = BTreeSet::new();
                for &p in &preds[si] {
                    if let Some(p_out) = &block_out[p.0 as usize] {
                        union_set.extend(p_out.iter().cloned());
                    }
                }
                prune_dead(&mut union_set, &liveness.live_before[si][0]);
                let in_changed = match &block_in[si] {
                    Some(old) => old != &union_set,
                    None => true,
                };
                if in_changed {
                    block_in[si] = Some(union_set);
                    worklist.push_back(succ);
                }
            }
        }
    }

    // Validation & trace snapshot pass over every block.
    let mut borrows_before = Vec::with_capacity(num_blocks);
    let mut borrows_after = Vec::with_capacity(num_blocks);
    let mut first_error: Option<Diagnostic> = None;
    let mut error_point: Option<BlockPoint> = None;

    for bb in &cfg.blocks {
        let bi = bb.id.0 as usize;
        let reachable = block_in[bi].is_some();
        let mut active = block_in[bi].clone().unwrap_or_default();

        let mut b_before = Vec::with_capacity(bb.instructions.len() + 1);
        let mut b_after = Vec::with_capacity(bb.instructions.len() + 1);

        for (i, inst) in bb.instructions.iter().enumerate() {
            prune_dead(&mut active, &liveness.live_before[bi][i]);
            b_before.push(active.clone());

            if reachable && first_error.is_none() {
                if let Err(err) = check_inst_access(&active, &inst.kind, inst.span, cfg) {
                    first_error = Some(err);
                    error_point = Some(BlockPoint {
                        block: bb.id,
                        stmt_index: i,
                    });
                }
            }

            apply_borrow_transfer(&mut active, &inst.kind, inst.span);
            prune_dead(&mut active, &liveness.live_after[bi][i]);
            b_after.push(active.clone());
        }

        let term_idx = bb.instructions.len();
        prune_dead(&mut active, &liveness.live_before[bi][term_idx]);
        b_before.push(active.clone());

        if reachable && first_error.is_none() {
            if let Err(err) = check_term_access(&active, &bb.terminator, bb.term_span, cfg) {
                first_error = Some(err);
                error_point = Some(BlockPoint {
                    block: bb.id,
                    stmt_index: term_idx,
                });
            }
        }

        prune_dead(&mut active, &liveness.live_after[bi][term_idx]);
        b_after.push(active);

        borrows_before.push(b_before);
        borrows_after.push(b_after);
    }

    (
        AuditPassResult {
            borrows_before,
            borrows_after,
            error_point,
        },
        first_error,
    )
}

/// Drop any borrows whose holder variable is no longer live (Non-Lexical Lifetimes).
fn prune_dead(active: &mut BTreeSet<ActiveBorrow>, live: &BTreeSet<VarId>) {
    active.retain(|b| live.contains(&b.holder));
}

fn find_any_borrow(active: &BTreeSet<ActiveBorrow>, target: VarId) -> Option<&ActiveBorrow> {
    active.iter().find(|b| b.target == target)
}

fn find_exclusive_borrow(active: &BTreeSet<ActiveBorrow>, target: VarId) -> Option<&ActiveBorrow> {
    active
        .iter()
        .find(|b| b.target == target && b.kind == BorrowKind::Exclusive)
}

fn check_read_owner(
    active: &BTreeSet<ActiveBorrow>,
    var: VarId,
    span: Option<Span>,
    cfg: &ControlFlowGraph,
) -> Result<(), Diagnostic> {
    if let Some(conflict) = find_exclusive_borrow(active, var) {
        let target_name = cfg.var_name(var);
        let holder_name = cfg.var_name(conflict.holder);
        let mut diag = Diagnostic::new(
            ErrorKind::Borrow,
            format!(
                "cannot read '{}' because it is exclusively borrowed by '{}'",
                target_name, holder_name
            ),
            span,
        )
        .with_code("E0501")
        .with_note(format!(
            "Exclusive reference '{}' is still live after this point (aliasing XOR mutability).",
            holder_name
        ));
        if let Some(s) = span {
            diag = diag.with_primary_label(s, format!("read of '{}' attempted here", target_name));
        }
        if let Some(cs) = conflict.created_at {
            diag = diag.with_secondary_label(
                cs,
                format!("exclusive borrow '{}' created here", holder_name),
            );
        }
        return Err(diag);
    }
    Ok(())
}

fn check_move_owner(
    active: &BTreeSet<ActiveBorrow>,
    var: VarId,
    span: Option<Span>,
    cfg: &ControlFlowGraph,
) -> Result<(), Diagnostic> {
    if let Some(conflict) = find_any_borrow(active, var) {
        let target_name = cfg.var_name(var);
        let holder_name = cfg.var_name(conflict.holder);
        let mut diag = Diagnostic::new(
            ErrorKind::Ownership,
            format!(
                "cannot move out of '{}' because it is borrowed by '{}'",
                target_name, holder_name
            ),
            span,
        )
        .with_code("E0403")
        .with_note(format!(
            "Moving '{}' would invalidate the still-live {} reference '{}'.",
            target_name, conflict.kind, holder_name
        ));
        if let Some(s) = span {
            diag = diag.with_primary_label(s, format!("move out of '{}' occurs here", target_name));
        }
        if let Some(cs) = conflict.created_at {
            diag = diag.with_secondary_label(
                cs,
                format!("borrow '{}' created here", holder_name),
            );
        }
        return Err(diag);
    }
    Ok(())
}

fn check_mutate_owner(
    active: &BTreeSet<ActiveBorrow>,
    var: VarId,
    span: Option<Span>,
    cfg: &ControlFlowGraph,
) -> Result<(), Diagnostic> {
    if let Some(conflict) = find_any_borrow(active, var) {
        let target_name = cfg.var_name(var);
        let holder_name = cfg.var_name(conflict.holder);
        let mut diag = Diagnostic::new(
            ErrorKind::Borrow,
            format!(
                "cannot mutate '{}' because it is borrowed by '{}'",
                target_name, holder_name
            ),
            span,
        )
        .with_code("E0502")
        .with_note(format!(
            "Direct mutation of '{}' is forbidden while {} borrow '{}' remains live.",
            target_name, conflict.kind, holder_name
        ));
        if let Some(s) = span {
            diag = diag.with_primary_label(s, format!("direct mutation of '{}' here", target_name));
        }
        if let Some(cs) = conflict.created_at {
            diag = diag.with_secondary_label(
                cs,
                format!("borrow '{}' created here", holder_name),
            );
        }
        return Err(diag);
    }
    Ok(())
}

fn check_drop_owner(
    active: &BTreeSet<ActiveBorrow>,
    var: VarId,
    span: Option<Span>,
    cfg: &ControlFlowGraph,
) -> Result<(), Diagnostic> {
    if let Some(conflict) = find_any_borrow(active, var) {
        let target_name = cfg.var_name(var);
        let holder_name = cfg.var_name(conflict.holder);
        let mut diag = Diagnostic::new(
            ErrorKind::Borrow,
            format!(
                "'{}' does not live long enough (dropped while still borrowed by '{}')",
                target_name, holder_name
            ),
            span,
        )
        .with_code("E0503")
        .with_note(format!(
            "Reference '{}' is still used after '{}' leaves scope, which would create a dangling reference.",
            holder_name, target_name
        ));
        if let Some(s) = span {
            diag = diag.with_primary_label(
                s,
                format!("'{}' dropped / leaves scope here while still borrowed", target_name),
            );
        }
        if let Some(cs) = conflict.created_at {
            diag = diag.with_secondary_label(
                cs,
                format!("borrow '{}' created here", holder_name),
            );
        }
        return Err(diag);
    }
    Ok(())
}

fn check_call_arg_access(
    active: &BTreeSet<ActiveBorrow>,
    arg: CallArg,
    span: Option<Span>,
    cfg: &ControlFlowGraph,
) -> Result<(), Diagnostic> {
    match arg {
        CallArg::Copy(v) | CallArg::Read(v) => check_read_owner(active, v, span, cfg),
        CallArg::Move(v) => check_move_owner(active, v, span, cfg),
    }
}

fn check_inst_access(
    active: &BTreeSet<ActiveBorrow>,
    inst: &Instruction,
    span: Option<Span>,
    cfg: &ControlFlowGraph,
) -> Result<(), Diagnostic> {
    match inst {
        Instruction::AssignConst { dest, .. } => check_mutate_owner(active, *dest, span, cfg),
        Instruction::Copy { dest, src } => {
            check_read_owner(active, *src, span, cfg)?;
            check_mutate_owner(active, *dest, span, cfg)
        }
        Instruction::Move { dest, src } => {
            check_move_owner(active, *src, span, cfg)?;
            check_mutate_owner(active, *dest, span, cfg)
        }
        Instruction::BorrowRead { dest, target } => {
            if let Some(conflict) = find_exclusive_borrow(active, *target) {
                let target_name = cfg.var_name(*target);
                let holder_name = cfg.var_name(conflict.holder);
                let mut diag = Diagnostic::new(
                    ErrorKind::Borrow,
                    format!(
                        "cannot borrow '{}' as shared (`view`) because it is already borrowed as exclusive (`edit`) by '{}'",
                        target_name, holder_name
                    ),
                    span,
                )
                .with_code("E0501")
                .with_note("Shared and exclusive borrows cannot overlap while both references remain live.");
                if let Some(s) = span {
                    diag = diag.with_primary_label(s, "shared borrow occurs here");
                }
                if let Some(cs) = conflict.created_at {
                    diag = diag.with_secondary_label(
                        cs,
                        format!("exclusive borrow '{}' created here", holder_name),
                    );
                }
                return Err(diag);
            }
            check_mutate_owner(active, *dest, span, cfg)
        }
        Instruction::BorrowWrite { dest, target } => {
            if let Some(conflict) = find_any_borrow(active, *target) {
                let target_name = cfg.var_name(*target);
                let holder_name = cfg.var_name(conflict.holder);
                let kind_word = match conflict.kind {
                    BorrowKind::Shared => "shared (`view`)",
                    BorrowKind::Exclusive => "exclusive (`edit`)",
                };
                let mut diag = Diagnostic::new(
                    ErrorKind::Borrow,
                    format!(
                        "cannot borrow '{}' as exclusive (`edit`) because it is already borrowed as {} by '{}'",
                        target_name, kind_word, holder_name
                    ),
                    span,
                )
                .with_code("E0501")
                .with_note(format!(
                    "Reference '{}' is still live at this point; move its last use before `edit({})`.",
                    holder_name, target_name
                ));
                if let Some(s) = span {
                    diag = diag.with_primary_label(s, "exclusive borrow occurs here");
                }
                if let Some(cs) = conflict.created_at {
                    diag = diag.with_secondary_label(
                        cs,
                        format!("previous {} borrow '{}' created here", kind_word, holder_name),
                    );
                }
                return Err(diag);
            }
            check_mutate_owner(active, *dest, span, cfg)
        }
        Instruction::Mutate {
            target,
            value,
            through_ref,
            move_value,
        } => {
            if *move_value {
                check_move_owner(active, *value, span, cfg)?;
            } else {
                check_read_owner(active, *value, span, cfg)?;
            }
            if !*through_ref {
                check_mutate_owner(active, *target, span, cfg)?;
            }
            // If `through_ref == true`, writing through the active `Edit<T>` is explicitly allowed!
            Ok(())
        }
        Instruction::BinaryOp { dest, lhs, rhs, .. } => {
            check_read_owner(active, *lhs, span, cfg)?;
            check_read_owner(active, *rhs, span, cfg)?;
            check_mutate_owner(active, *dest, span, cfg)
        }
        Instruction::UnaryOp { dest, operand, .. } => {
            check_read_owner(active, *operand, span, cfg)?;
            check_mutate_owner(active, *dest, span, cfg)
        }
        Instruction::MakeStruct { dest, fields, .. } => {
            for (_, arg) in fields {
                check_call_arg_access(active, *arg, span, cfg)?;
            }
            check_mutate_owner(active, *dest, span, cfg)
        }
        Instruction::FieldRead { dest, base, .. } => {
            check_read_owner(active, *base, span, cfg)?;
            check_mutate_owner(active, *dest, span, cfg)
        }
        Instruction::FieldWrite {
            base,
            value,
            through_ref,
            ..
        } => {
            check_call_arg_access(active, *value, span, cfg)?;
            if !*through_ref {
                check_mutate_owner(active, *base, span, cfg)?;
            }
            Ok(())
        }
        Instruction::Call { dest, args, .. } => {
            for arg in args {
                check_call_arg_access(active, *arg, span, cfg)?;
            }
            check_mutate_owner(active, *dest, span, cfg)
        }
        Instruction::Free { target, .. } | Instruction::StorageDead { target } => {
            check_drop_owner(active, *target, span, cfg)
        }
    }
}

fn check_term_access(
    active: &BTreeSet<ActiveBorrow>,
    term: &Terminator,
    span: Option<Span>,
    cfg: &ControlFlowGraph,
) -> Result<(), Diagnostic> {
    match term {
        Terminator::Branch { cond, .. } => check_read_owner(active, *cond, span, cfg),
        Terminator::Return(Some(val)) => {
            // Check if returning a reference to any local variable of this function!
            for b in active {
                if b.holder == *val {
                    let target_name = cfg.var_name(b.target);
                    let mut diag = Diagnostic::new(
                        ErrorKind::Borrow,
                        format!(
                            "cannot return reference to local variable '{}' owned by '{}'",
                            target_name, cfg.name
                        ),
                        span,
                    )
                    .with_code("E0503")
                    .with_note("Local variables are destroyed when the function returns.");
                    if let Some(s) = span {
                        diag = diag.with_primary_label(s, "returns dangling reference here");
                    }
                    if let Some(cs) = b.created_at {
                        diag = diag.with_secondary_label(
                            cs,
                            format!("borrow of '{}' created here", target_name),
                        );
                    }
                    return Err(diag);
                }
            }
            check_read_owner(active, *val, span, cfg)
        }
        Terminator::Goto(_) | Terminator::Return(None) | Terminator::Unreachable => Ok(()),
    }
}

/// Update `active` loans after executing `inst` (including provenance propagation on Copy/Move!).
fn apply_borrow_transfer(
    active: &mut BTreeSet<ActiveBorrow>,
    inst: &Instruction,
    span: Option<Span>,
) {
    match inst {
        Instruction::BorrowRead { dest, target } => {
            active.retain(|b| b.holder != *dest);
            active.insert(ActiveBorrow {
                holder: *dest,
                target: *target,
                kind: BorrowKind::Shared,
                created_at: span,
            });
        }
        Instruction::BorrowWrite { dest, target } => {
            active.retain(|b| b.holder != *dest);
            active.insert(ActiveBorrow {
                holder: *dest,
                target: *target,
                kind: BorrowKind::Exclusive,
                created_at: span,
            });
        }
        // Provenance propagation: copying or moving a reference transfers/shares its loans to `dest`!
        Instruction::Copy { dest, src } => {
            let propagated: Vec<ActiveBorrow> = active
                .iter()
                .filter(|b| b.holder == *src)
                .map(|b| ActiveBorrow {
                    holder: *dest,
                    target: b.target,
                    kind: b.kind,
                    created_at: b.created_at,
                })
                .collect();
            active.retain(|b| b.holder != *dest);
            active.extend(propagated);
        }
        Instruction::Move { dest, src } => {
            let propagated: Vec<ActiveBorrow> = active
                .iter()
                .filter(|b| b.holder == *src)
                .map(|b| ActiveBorrow {
                    holder: *dest,
                    target: b.target,
                    kind: b.kind,
                    created_at: b.created_at,
                })
                .collect();
            active.retain(|b| b.holder != *dest && b.holder != *src);
            active.extend(propagated);
        }
        // Any other overwrite kills loans previously held by `dest`.
        Instruction::AssignConst { dest, .. }
        | Instruction::BinaryOp { dest, .. }
        | Instruction::UnaryOp { dest, .. }
        | Instruction::MakeStruct { dest, .. }
        | Instruction::FieldRead { dest, .. }
        | Instruction::Call { dest, .. } => {
            active.retain(|b| b.holder != *dest);
        }
        Instruction::StorageDead { target } => {
            active.retain(|b| b.holder != *target);
        }
        Instruction::Mutate { .. }
        | Instruction::FieldWrite { .. }
        | Instruction::Free { .. } => {}
    }
}
