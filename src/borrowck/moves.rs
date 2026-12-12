//! Stage 4, Pass 1 — Forward Dataflow Move Analysis & Drop Elaboration.
//!
//! Tracks each variable's initialization / ownership state through every path of the CFG
//! using a 5-state join semilattice:
//!
//!   Uninit | Alive | Moved(span) | MaybeUninit | MaybeMoved(span)
//!
//! After fixed-point convergence:
//! 1. Rejects any read, borrow, or move of a variable that is not definitely `Alive`.
//! 2. Runs **Drop Elaboration** on `Instruction::Free`:
//!    - Definitely `Alive` -> keep unconditional `free x`
//!    - `MaybeMoved` / `MaybeUninit` -> mark conditional `free? x` (guarded by runtime drop flag)
//!    - `Uninit` / `Moved` -> remove `free x` completely
//!
//! # Real Rust Counterpart
//! Corresponds to `rustc_mir_dataflow::impls::MaybeUninitializedPlaces` +
//! `rustc_mir_transform::elaborate_drops`.

use std::collections::VecDeque;
use std::fmt;

use crate::cfg::ir::*;
use crate::diag::{Diagnostic, ErrorKind, Span};
use crate::sema::core_tree::VarId;

/// Ownership / initialization state of a single variable at a CFG point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarState {
    Uninit,
    Alive,
    Moved(Option<Span>),
    MaybeUninit,
    MaybeMoved(Option<Span>),
}

impl VarState {
    /// Join two incoming path states at a CFG merge point (or loop header).
    pub fn join(self, other: VarState) -> VarState {
        use VarState::*;
        if self == other {
            return self;
        }
        match (self, other) {
            (MaybeMoved(s), _) | (_, MaybeMoved(s)) => MaybeMoved(s),
            (Alive, Moved(s)) | (Moved(s), Alive) => MaybeMoved(s),
            (MaybeUninit, Moved(s)) | (Moved(s), MaybeUninit) => MaybeMoved(s),
            (Alive, Uninit)
            | (Uninit, Alive)
            | (MaybeUninit, Alive)
            | (Alive, MaybeUninit)
            | (MaybeUninit, Uninit)
            | (Uninit, MaybeUninit) => MaybeUninit,
            (Moved(s), Uninit) | (Uninit, Moved(s)) => Moved(s),
            (Moved(s1), Moved(_)) => Moved(s1),
            _ => self,
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            VarState::Uninit => "Uninit",
            VarState::Alive => "Alive",
            VarState::Moved(_) => "Moved",
            VarState::MaybeUninit => "MaybeUninit",
            VarState::MaybeMoved(_) => "MaybeMoved",
        }
    }
}

impl fmt::Display for VarState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.short_label())
    }
}

/// Per-point snapshots produced by Pass 1 for tracing and Drop Elaboration.
#[derive(Debug, Clone)]
pub struct MoveAnalysisResult {
    /// `before[bb][i]` is the state vector immediately *before* instruction `i`
    /// (with `i == block.instructions.len()` representing the terminator).
    pub before: Vec<Vec<Vec<VarState>>>,
    /// `after[bb][i]` is the state vector immediately *after* instruction `i`
    /// (length equals `block.instructions.len() + 1`).
    pub after: Vec<Vec<Vec<VarState>>>,
    /// Number of `Free` instructions eliminated or converted to conditional drop flags.
    pub drops_eliminated: usize,
    pub drops_made_conditional: usize,
    /// Exact CFG point where the first move error was detected, if any.
    pub error_point: Option<BlockPoint>,
}

/// Run fixed-point Pass 1 Move Analysis on `cfg` without mutating it.
pub fn analyze_moves(cfg: &ControlFlowGraph) -> (MoveAnalysisResult, Option<Diagnostic>) {
    let num_blocks = cfg.blocks.len();
    let num_vars = cfg.vars.len();
    let preds = cfg.predecessors();

    // Entry state: parameters start Alive, all other locals/temps start Uninit.
    let mut entry_state = vec![VarState::Uninit; num_vars];
    for &p in &cfg.params {
        entry_state[p.0 as usize] = VarState::Alive;
    }

    let mut block_in: Vec<Option<Vec<VarState>>> = vec![None; num_blocks];
    let mut block_out: Vec<Option<Vec<VarState>>> = vec![None; num_blocks];

    let mut worklist = VecDeque::new();
    block_in[cfg.entry.0 as usize] = Some(entry_state.clone());
    worklist.push_back(cfg.entry);

    // Forward fixed-point worklist algorithm.
    while let Some(bb_id) = worklist.pop_front() {
        let state = match &block_in[bb_id.0 as usize] {
            Some(s) => s.clone(),
            None => continue,
        };
        let mut cur = state;
        let bb = cfg.block(bb_id);
        for inst in &bb.instructions {
            apply_instruction(&mut cur, &inst.kind, inst.span, cfg);
        }
        apply_terminator(&mut cur, &bb.terminator, bb.term_span, cfg);

        let changed = match &block_out[bb_id.0 as usize] {
            Some(prev) => prev != &cur,
            None => true,
        };
        if changed {
            block_out[bb_id.0 as usize] = Some(cur);
            for succ in bb.terminator.successors() {
                let mut joined: Option<Vec<VarState>> = if succ == cfg.entry {
                    Some(entry_state.clone())
                } else {
                    None
                };
                for &p in &preds[succ.0 as usize] {
                    if let Some(p_out) = &block_out[p.0 as usize] {
                        joined = Some(match joined {
                            None => p_out.clone(),
                            Some(acc) => acc
                                .into_iter()
                                .zip(p_out.iter())
                                .map(|(a, &b)| a.join(b))
                                .collect(),
                        });
                    }
                }
                if let Some(new_in) = joined {
                    let in_changed = match &block_in[succ.0 as usize] {
                        Some(old) => old != &new_in,
                        None => true,
                    };
                    if in_changed {
                        block_in[succ.0 as usize] = Some(new_in);
                        worklist.push_back(succ);
                    }
                }
            }
        }
    }

    // Collect full per-instruction snapshots and check every use on reachable blocks.
    let mut before = Vec::with_capacity(num_blocks);
    let mut after = Vec::with_capacity(num_blocks);
    let mut first_error: Option<Diagnostic> = None;
    let mut error_point: Option<BlockPoint> = None;

    for bb in &cfg.blocks {
        let mut b_before = Vec::with_capacity(bb.instructions.len() + 1);
        let mut b_after = Vec::with_capacity(bb.instructions.len() + 1);

        let reachable = block_in[bb.id.0 as usize].is_some();
        let mut cur = block_in[bb.id.0 as usize]
            .clone()
            .unwrap_or_else(|| vec![VarState::Uninit; num_vars]);

        for (i, inst) in bb.instructions.iter().enumerate() {
            b_before.push(cur.clone());
            if reachable && first_error.is_none() {
                if let Err(err) = check_instruction(&cur, &inst.kind, inst.span, cfg) {
                    first_error = Some(err);
                    error_point = Some(BlockPoint {
                        block: bb.id,
                        stmt_index: i,
                    });
                }
            }
            apply_instruction(&mut cur, &inst.kind, inst.span, cfg);
            b_after.push(cur.clone());
        }

        b_before.push(cur.clone());
        if reachable && first_error.is_none() {
            if let Err(err) = check_terminator(&cur, &bb.terminator, bb.term_span, cfg) {
                first_error = Some(err);
                error_point = Some(BlockPoint {
                    block: bb.id,
                    stmt_index: bb.instructions.len(),
                });
            }
        }
        apply_terminator(&mut cur, &bb.terminator, bb.term_span, cfg);
        b_after.push(cur);

        before.push(b_before);
        after.push(b_after);
    }

    (
        MoveAnalysisResult {
            before,
            after,
            drops_eliminated: 0,
            drops_made_conditional: 0,
            error_point,
        },
        first_error,
    )
}

/// Pass 1.5 — Drop Elaboration.
///
/// Refines every `Instruction::Free` in `cfg` using Pass 1's converged move states:
/// - `Alive` -> keep unconditional `Free { conditional: false }`
/// - `MaybeMoved` / `MaybeUninit` -> rewrite to `Free { conditional: true }` and set `has_drop_flag`
/// - `Uninit` / `Moved` -> remove `Free` completely
///
/// Then recomputes the move snapshots on the elaborated CFG so `BlockPoint` indices match Pass 2 & 3.
pub fn elaborate_drops(
    cfg: &mut ControlFlowGraph,
    moves: &MoveAnalysisResult,
) -> MoveAnalysisResult {
    let mut eliminated = 0usize;
    let mut made_conditional = 0usize;

    for bb_idx in 0..cfg.blocks.len() {
        let old_insts = std::mem::take(&mut cfg.blocks[bb_idx].instructions);
        let mut new_insts = Vec::with_capacity(old_insts.len());

        for (i, mut inst) in old_insts.into_iter().enumerate() {
            if let Instruction::Free {
                target,
                conditional,
            } = &mut inst.kind
            {
                let state = moves.before[bb_idx][i][target.0 as usize];
                match state {
                    VarState::Alive => {
                        *conditional = false;
                        new_insts.push(inst);
                    }
                    VarState::MaybeMoved(_) | VarState::MaybeUninit => {
                        *conditional = true;
                        cfg.vars[target.0 as usize].has_drop_flag = true;
                        made_conditional += 1;
                        new_insts.push(inst);
                    }
                    VarState::Uninit | VarState::Moved(_) => {
                        eliminated += 1;
                    }
                }
            } else {
                new_insts.push(inst);
            }
        }
        cfg.blocks[bb_idx].instructions = new_insts;
    }

    let (mut refreshed, _) = analyze_moves(cfg);
    refreshed.drops_eliminated = eliminated;
    refreshed.drops_made_conditional = made_conditional;
    refreshed
}

fn require_alive(
    state: &[VarState],
    var: VarId,
    use_span: Option<Span>,
    action: &str,
    cfg: &ControlFlowGraph,
) -> Result<(), Diagnostic> {
    let vinfo = cfg.var_info(var);
    match state[var.0 as usize] {
        VarState::Alive => Ok(()),
        VarState::Uninit => {
            let mut diag = Diagnostic::new(
                ErrorKind::Ownership,
                format!("use of uninitialized variable '{}'", vinfo.name),
                use_span,
            )
            .with_code("E0402")
            .with_note("Every variable must be initialized on all paths before it is used.");
            if let Some(s) = use_span {
                diag = diag.with_primary_label(s, format!("cannot {} uninitialized '{}'", action, vinfo.name));
            }
            if let Some(dspan) = vinfo.decl_span {
                diag = diag.with_secondary_label(dspan, "declared here without initialization");
            }
            Err(diag)
        }
        VarState::MaybeUninit => {
            let mut diag = Diagnostic::new(
                ErrorKind::Ownership,
                format!("use of possibly-uninitialized variable '{}'", vinfo.name),
                use_span,
            )
            .with_code("E0402")
            .with_note("At least one control-flow path reaches this use without initializing the variable.");
            if let Some(s) = use_span {
                diag = diag.with_primary_label(s, format!("cannot {} possibly-uninitialized '{}'", action, vinfo.name));
            }
            if let Some(dspan) = vinfo.decl_span {
                diag = diag.with_secondary_label(dspan, "variable declared here");
            }
            Err(diag)
        }
        VarState::Moved(move_span) => {
            let mut diag = Diagnostic::new(
                ErrorKind::Ownership,
                format!("use of moved value '{}'", vinfo.name),
                use_span,
            )
            .with_code("E0401")
            .with_note(format!(
                "Type '{}' has `isCopyable = false`, so assigning or passing it transfers ownership.",
                vinfo.ty
            ));
            if let Some(s) = use_span {
                diag = diag.with_primary_label(s, format!("value {} here after move", action));
            }
            if let Some(ms) = move_span {
                diag = diag.with_secondary_label(ms, "value moved here");
            }
            Err(diag)
        }
        VarState::MaybeMoved(move_span) => {
            let mut diag = Diagnostic::new(
                ErrorKind::Ownership,
                format!("use of possibly-moved value '{}'", vinfo.name),
                use_span,
            )
            .with_code("E0401")
            .with_note(
                "When control-flow branches rejoin (or a loop repeats), a move along any incoming path invalidates the variable.",
            );
            if let Some(s) = use_span {
                diag = diag.with_primary_label(s, format!("value {} here after possible move", action));
            }
            if let Some(ms) = move_span {
                diag = diag.with_secondary_label(ms, "value moved on a previous branch or loop iteration here");
            }
            Err(diag)
        }
    }
}

fn check_instruction(
    state: &[VarState],
    inst: &Instruction,
    span: Option<Span>,
    cfg: &ControlFlowGraph,
) -> Result<(), Diagnostic> {
    match inst {
        Instruction::AssignConst { .. }
        | Instruction::Free { .. }
        | Instruction::StorageDead { .. } => Ok(()),
        Instruction::Copy { src, .. } => require_alive(state, *src, span, "copy", cfg),
        Instruction::Move { src, .. } => require_alive(state, *src, span, "move", cfg),
        Instruction::BorrowRead { target, .. } => require_alive(state, *target, span, "borrow", cfg),
        Instruction::BorrowWrite { target, .. } => require_alive(state, *target, span, "borrow", cfg),
        Instruction::Mutate {
            target,
            value,
            through_ref,
            move_value,
        } => {
            if *through_ref {
                require_alive(state, *target, span, "write through", cfg)?;
            }
            let act = if *move_value { "move" } else { "read" };
            require_alive(state, *value, span, act, cfg)
        }
        Instruction::BinaryOp { lhs, rhs, .. } => {
            require_alive(state, *lhs, span, "read", cfg)?;
            require_alive(state, *rhs, span, "read", cfg)
        }
        Instruction::UnaryOp { operand, .. } => require_alive(state, *operand, span, "read", cfg),
        Instruction::MakeStruct { fields, .. } => {
            let mut local_state = state.to_vec();
            for (_, arg) in fields {
                check_call_arg(&local_state, *arg, span, cfg)?;
                if let CallArg::Move(v) = arg {
                    if !cfg.var_info(*v).ty.is_copyable() {
                        local_state[v.0 as usize] = VarState::Moved(span);
                    }
                }
            }
            Ok(())
        }
        Instruction::FieldRead { base, .. } => require_alive(state, *base, span, "read", cfg),
        Instruction::FieldWrite { base, value, .. } => {
            let mut local_state = state.to_vec();
            check_call_arg(&local_state, *value, span, cfg)?;
            if let CallArg::Move(v) = value {
                if !cfg.var_info(*v).ty.is_copyable() {
                    local_state[v.0 as usize] = VarState::Moved(span);
                }
            }
            require_alive(&local_state, *base, span, "mutate", cfg)
        }
        Instruction::Call { args, .. } => {
            let mut local_state = state.to_vec();
            for arg in args {
                check_call_arg(&local_state, *arg, span, cfg)?;
                if let CallArg::Move(v) = arg {
                    if !cfg.var_info(*v).ty.is_copyable() {
                        local_state[v.0 as usize] = VarState::Moved(span);
                    }
                }
            }
            Ok(())
        }
    }
}

fn check_call_arg(
    state: &[VarState],
    arg: CallArg,
    span: Option<Span>,
    cfg: &ControlFlowGraph,
) -> Result<(), Diagnostic> {
    match arg {
        CallArg::Copy(v) => require_alive(state, v, span, "copy", cfg),
        CallArg::Move(v) => require_alive(state, v, span, "move", cfg),
        CallArg::Read(v) => require_alive(state, v, span, "read", cfg),
    }
}

fn check_terminator(
    state: &[VarState],
    term: &Terminator,
    span: Option<Span>,
    cfg: &ControlFlowGraph,
) -> Result<(), Diagnostic> {
    match term {
        Terminator::Branch { cond, .. } => require_alive(state, *cond, span, "read", cfg),
        Terminator::Return(Some(v)) => require_alive(state, *v, span, "return", cfg),
        Terminator::Goto(_) | Terminator::Return(None) | Terminator::Unreachable => Ok(()),
    }
}

fn apply_instruction(
    state: &mut [VarState],
    inst: &Instruction,
    span: Option<Span>,
    cfg: &ControlFlowGraph,
) {
    match inst {
        Instruction::AssignConst { dest, .. } => {
            state[dest.0 as usize] = VarState::Alive;
        }
        Instruction::Copy { dest, .. } => {
            state[dest.0 as usize] = VarState::Alive;
        }
        Instruction::Move { dest, src } => {
            if !cfg.var_info(*src).ty.is_copyable() {
                state[src.0 as usize] = VarState::Moved(span);
            }
            state[dest.0 as usize] = VarState::Alive;
        }
        Instruction::BorrowRead { dest, .. } | Instruction::BorrowWrite { dest, .. } => {
            state[dest.0 as usize] = VarState::Alive;
        }
        Instruction::Mutate {
            target,
            value,
            through_ref,
            move_value,
        } => {
            if *move_value && !cfg.var_info(*value).ty.is_copyable() {
                state[value.0 as usize] = VarState::Moved(span);
            }
            if !*through_ref {
                state[target.0 as usize] = VarState::Alive;
            }
        }
        Instruction::BinaryOp { dest, .. } | Instruction::UnaryOp { dest, .. } => {
            state[dest.0 as usize] = VarState::Alive;
        }
        Instruction::MakeStruct { dest, fields, .. } => {
            for (_, arg) in fields {
                if let CallArg::Move(v) = arg {
                    if !cfg.var_info(*v).ty.is_copyable() {
                        state[v.0 as usize] = VarState::Moved(span);
                    }
                }
            }
            state[dest.0 as usize] = VarState::Alive;
        }
        Instruction::FieldRead { dest, .. } => {
            state[dest.0 as usize] = VarState::Alive;
        }
        Instruction::FieldWrite { value, .. } => {
            if let CallArg::Move(v) = value {
                if !cfg.var_info(*v).ty.is_copyable() {
                    state[v.0 as usize] = VarState::Moved(span);
                }
            }
        }
        Instruction::Call { dest, args, .. } => {
            for arg in args {
                if let CallArg::Move(v) = arg {
                    if !cfg.var_info(*v).ty.is_copyable() {
                        state[v.0 as usize] = VarState::Moved(span);
                    }
                }
            }
            state[dest.0 as usize] = VarState::Alive;
        }
        Instruction::Free { target, .. } | Instruction::StorageDead { target } => {
            state[target.0 as usize] = VarState::Uninit;
        }
    }
}

fn apply_terminator(
    state: &mut [VarState],
    term: &Terminator,
    span: Option<Span>,
    cfg: &ControlFlowGraph,
) {
    if let Terminator::Return(Some(v)) = term {
        if !cfg.var_info(*v).ty.is_copyable() {
            state[v.0 as usize] = VarState::Moved(span);
        }
    }
}
