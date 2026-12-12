//! Stage 4 — Borrow Checker Orchestrator & `--trace-audit` Formatter.
//!
//! Runs the full ownership and Non-Lexical Lifetimes (NLL) verification pipeline on each
//! function's CFG:
//!   1. Pass 1 (`moves`): Forward move & initialization analysis
//!   2. Pass 1.5 (`elaborate_drops`): Prune moved `Free`s and insert conditional drop flags
//!   3. Pass 2 (`liveness`): Backward liveness analysis
//!   4. Pass 3 (`audit`): Forward access audit with loan provenance propagation
//!
//! Produces a structured [`AuditReport`] that renders as clean aligned tables (`--trace-audit`)
//! or JSON (`--dump-json`) even when compilation stops on an ownership/borrow error.

pub mod audit;
pub mod liveness;
pub mod moves;

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::borrowck::audit::{ActiveBorrow, AuditPassResult};
use crate::borrowck::liveness::LivenessResult;
use crate::borrowck::moves::{MoveAnalysisResult, VarState};
use crate::cfg::dump::{format_instruction, format_terminator, json_escape};
use crate::cfg::ir::{BlockPoint, CfgProgram, ControlFlowGraph};
use crate::diag::{Diagnostic, SourceMap};
use crate::sema::core_tree::{FnId, VarId};

/// Complete trace data collected for one function across all borrow-checker passes.
#[derive(Debug, Clone)]
pub struct FnAuditTrace {
    pub fn_id: FnId,
    pub fn_name: String,
    pub moves: MoveAnalysisResult,
    pub liveness: Option<LivenessResult>,
    pub audit: Option<AuditPassResult>,
    pub error_point: Option<BlockPoint>,
    pub error_code: Option<&'static str>,
}

/// Complete Stage 4 report across all functions in the program.
#[derive(Debug, Clone, Default)]
pub struct AuditReport {
    pub functions: Vec<FnAuditTrace>,
}

/// Run Stage 4 (Pass 1 -> Drop Elaboration -> Pass 2 -> Pass 3) across every function.
///
/// Always returns the [`AuditReport`] collected up to the point of completion (or first error),
/// so `--trace-audit` can illuminate the exact state right where the checker rejected a program.
pub fn check(
    program: &mut CfgProgram,
    source_map: &SourceMap,
) -> (AuditReport, Result<(), Diagnostic>) {
    let mut report = AuditReport::default();

    for idx in 0..program.functions.len() {
        let fn_id = program.functions[idx].fn_id;
        let fn_name = program.functions[idx].name.clone();

        // Pass 1: Move & Initialization Analysis
        let (move_res, move_err) = moves::analyze_moves(&program.functions[idx]);
        if let Some(err) = move_err {
            let err_pt = move_res.error_point;
            let err_code = err.code;
            report.functions.push(FnAuditTrace {
                fn_id,
                fn_name,
                moves: move_res,
                liveness: None,
                audit: None,
                error_point: err_pt,
                error_code: err_code,
            });
            return (report, Err(err.attach_source_map(source_map)));
        }

        // Pass 1.5: Drop Elaboration (prune dead `Free`s, flag conditional `Free?`s)
        let move_res = moves::elaborate_drops(&mut program.functions[idx], &move_res);

        // Pass 2: Backward Liveness Analysis
        let live_res = liveness::analyze_liveness(&program.functions[idx]);

        // Pass 3: Forward Access Audit (NLL)
        let (audit_res, audit_err) = audit::audit_borrows(&program.functions[idx], &live_res);
        let err_pt = audit_res.error_point;
        let err_code = audit_err.as_ref().and_then(|e| e.code);

        report.functions.push(FnAuditTrace {
            fn_id,
            fn_name,
            moves: move_res,
            liveness: Some(live_res),
            audit: Some(audit_res),
            error_point: err_pt,
            error_code: err_code,
        });

        if let Some(err) = audit_err {
            return (report, Err(err.attach_source_map(source_map)));
        }
    }

    (report, Ok(()))
}

/// Format an [`AuditReport`] as a Markdown-friendly aligned trace table (`--trace-audit`).
pub fn format_trace(report: &AuditReport, program: &CfgProgram) -> String {
    let mut out = String::new();
    writeln!(out, "=== Stage 4: Borrow-Checker Audit Trace ===").ok();

    for trace in &report.functions {
        let cfg = program.get_fn(trace.fn_id);
        writeln!(
            out,
            "\n--- fn {} (drops eliminated: {}, drop-flagged: {}) ---",
            trace.fn_name,
            trace.moves.drops_eliminated,
            trace.moves.drops_made_conditional
        )
        .ok();

        for bb in &cfg.blocks {
            let bi = bb.id.0 as usize;
            writeln!(out, "\n  {}: // {}", bb.id, bb.label).ok();

            let mut rows: Vec<(String, String, String, String, String)> =
                Vec::with_capacity(bb.instructions.len() + 1);
            for (i, inst) in bb.instructions.iter().enumerate() {
                let is_err = trace.error_point == Some(BlockPoint { block: bb.id, stmt_index: i });
                let pt = if is_err {
                    format!("![{:>2}]", i)
                } else {
                    format!(" [{:>2}]", i)
                };
                let inst_str = format_instruction(&inst.kind, cfg, program);
                let states_str = fmt_var_states(&trace.moves.after[bi][i], cfg);
                let live_str = trace
                    .liveness
                    .as_ref()
                    .map(|l| fmt_live_set(&l.live_after[bi][i], cfg))
                    .unwrap_or_else(|| "-".into());
                let mut borrows_str = trace
                    .audit
                    .as_ref()
                    .map(|a| fmt_borrows(&a.borrows_after[bi][i], cfg))
                    .unwrap_or_else(|| "-".into());
                if is_err {
                    let code = trace.error_code.unwrap_or("ERR");
                    borrows_str.push_str(&format!("  << {}", code));
                }
                rows.push((pt, inst_str, states_str, live_str, borrows_str));
            }
            let ti = bb.instructions.len();
            let is_term_err = trace.error_point == Some(BlockPoint { block: bb.id, stmt_index: ti });
            let mut term_borrows = trace
                .audit
                .as_ref()
                .map(|a| fmt_borrows(&a.borrows_after[bi][ti], cfg))
                .unwrap_or_else(|| "-".into());
            if is_term_err {
                let code = trace.error_code.unwrap_or("ERR");
                term_borrows.push_str(&format!("  << {}", code));
            }
            rows.push((
                if is_term_err { "![T ]".into() } else { " [T ]".into() },
                format_terminator(&bb.terminator, cfg),
                fmt_var_states(&trace.moves.after[bi][ti], cfg),
                trace
                    .liveness
                    .as_ref()
                    .map(|l| fmt_live_set(&l.live_after[bi][ti], cfg))
                    .unwrap_or_else(|| "-".into()),
                term_borrows,
            ));

            let w_inst = rows.iter().map(|r| r.1.len()).max().unwrap_or(11).max(11);
            let w_state = rows.iter().map(|r| r.2.len()).max().unwrap_or(11).max(11);
            let w_live = rows.iter().map(|r| r.3.len()).max().unwrap_or(9).max(9);

            writeln!(
                out,
                "  {:<5} | {:<w_inst$} | {:<w_state$} | {:<w_live$} | {}",
                "Pt",
                "Instruction",
                "States (P1)",
                "Live (P2)",
                "Active Borrows (P3)"
            )
            .ok();
            writeln!(
                out,
                "  {:-<5}-+-{:-<w_inst$}-+-{:-<w_state$}-+-{:-<w_live$}-+-{:-<22}",
                "", "", "", "", ""
            )
            .ok();
            for (pt, inst_s, state_s, live_s, borrow_s) in rows {
                writeln!(
                    out,
                    "  {:<5} | {:<w_inst$} | {:<w_state$} | {:<w_live$} | {}",
                    pt, inst_s, state_s, live_s, borrow_s
                )
                .ok();
            }
        }
    }

    out
}

/// Export [`AuditReport`] as JSON for automated documentation / PDF generators.
pub fn format_trace_json(report: &AuditReport, program: &CfgProgram) -> String {
    let mut out = String::new();
    out.push_str("{\n  \"functions\": [\n");
    for (fi, trace) in report.functions.iter().enumerate() {
        let cfg = program.get_fn(trace.fn_id);
        out.push_str("    {\n");
        writeln!(out, "      \"name\": \"{}\",", json_escape(&trace.fn_name)).ok();
        writeln!(
            out,
            "      \"drops_eliminated\": {},",
            trace.moves.drops_eliminated
        )
        .ok();
        writeln!(
            out,
            "      \"drops_made_conditional\": {},",
            trace.moves.drops_made_conditional
        )
        .ok();
        out.push_str("      \"blocks\": [\n");
        for (bi, bb) in cfg.blocks.iter().enumerate() {
            out.push_str("        {\n");
            writeln!(out, "          \"block\": \"{}\",", bb.id).ok();
            writeln!(out, "          \"label\": \"{}\",", json_escape(&bb.label)).ok();
            out.push_str("          \"points\": [\n");
            let total = bb.instructions.len() + 1;
            for i in 0..total {
                let is_term = i == bb.instructions.len();
                let text = if is_term {
                    format_terminator(&bb.terminator, cfg)
                } else {
                    format_instruction(&bb.instructions[i].kind, cfg, program)
                };
                let states = fmt_var_states(&trace.moves.after[bi][i], cfg);
                let live = trace
                    .liveness
                    .as_ref()
                    .map(|l| fmt_live_set(&l.live_after[bi][i], cfg))
                    .unwrap_or_default();
                let borrows = trace
                    .audit
                    .as_ref()
                    .map(|a| fmt_borrows(&a.borrows_after[bi][i], cfg))
                    .unwrap_or_default();
                let is_error = trace.error_point
                    == Some(BlockPoint {
                        block: bb.id,
                        stmt_index: i,
                    });
                let comma = if i + 1 < total { "," } else { "" };
                writeln!(
                    out,
                    "            {{\"index\": {}, \"is_terminator\": {}, \"is_error\": {}, \"op\": \"{}\", \"states_after\": \"{}\", \"live_after\": \"{}\", \"borrows_after\": \"{}\"}}{}",
                    i,
                    is_term,
                    is_error,
                    json_escape(&text),
                    json_escape(&states),
                    json_escape(&live),
                    json_escape(&borrows),
                    comma
                )
                .ok();
            }
            out.push_str("          ]\n");
            let bcomma = if bi + 1 < cfg.blocks.len() { "," } else { "" };
            writeln!(out, "        }}{}", bcomma).ok();
        }
        out.push_str("      ]\n");
        let fcomma = if fi + 1 < report.functions.len() { "," } else { "" };
        writeln!(out, "    }}{}", fcomma).ok();
    }
    out.push_str("  ]\n}");
    out
}

fn fmt_var_states(states: &[VarState], cfg: &ControlFlowGraph) -> String {
    let mut parts = Vec::new();
    for (idx, st) in states.iter().enumerate() {
        let info = &cfg.vars[idx];
        // Focus on programmer variables and hide Uninit noise so tables stay compact (<115 cols).
        if *st == VarState::Uninit || info.is_temp {
            continue;
        }
        parts.push(format!("{}:{}", info.name, st.short_label()));
    }
    if parts.is_empty() {
        "-".to_string()
    } else {
        parts.join(", ")
    }
}

fn fmt_live_set(live: &BTreeSet<VarId>, cfg: &ControlFlowGraph) -> String {
    if live.is_empty() {
        "{}".to_string()
    } else {
        let names: Vec<&str> = live.iter().map(|&v| cfg.var_name(v)).collect();
        format!("{{{}}}", names.join(", "))
    }
}

fn fmt_borrows(borrows: &BTreeSet<ActiveBorrow>, cfg: &ControlFlowGraph) -> String {
    if borrows.is_empty() {
        "{}".to_string()
    } else {
        let items: Vec<String> = borrows
            .iter()
            .map(|b| {
                format!(
                    "{}:{}({})",
                    cfg.var_name(b.holder),
                    b.kind,
                    cfg.var_name(b.target)
                )
            })
            .collect();
        format!("{{{}}}", items.join(", "))
    }
}
