//! Stage 3c — CFG Inspection Dumpers (`--dump-cfg`, `--dump-dot`, JSON export).
//!
//! Renders every function's [`ControlFlowGraph`] in three formats:
//! 1. Human-readable MIR-style text (`format_text`).
//! 2. Styled Graphviz `.dot` (`format_dot`) ready for `dot -Tsvg` / `dot -Tpng` in a PDF guide.
//! 3. Structured JSON (`format_json`) with zero external dependencies for automated tooling.

use std::fmt::Write as _;

use crate::cfg::ir::*;
use crate::sema::core_tree::Callee;

/// Format a single instruction nicely using variable names from `cfg`.
pub fn format_instruction(inst: &Instruction, cfg: &ControlFlowGraph, prog: &CfgProgram) -> String {
    match inst {
        Instruction::AssignConst { dest, value } => {
            format!("{} = const {}", cfg.var_name(*dest), value)
        }
        Instruction::Copy { dest, src } => {
            format!("{} = copy {}", cfg.var_name(*dest), cfg.var_name(*src))
        }
        Instruction::Move { dest, src } => {
            format!("{} = move {}", cfg.var_name(*dest), cfg.var_name(*src))
        }
        Instruction::BorrowRead { dest, target } => {
            format!("{} = view({})", cfg.var_name(*dest), cfg.var_name(*target))
        }
        Instruction::BorrowWrite { dest, target } => {
            format!("{} = edit({})", cfg.var_name(*dest), cfg.var_name(*target))
        }
        Instruction::Mutate {
            target,
            value,
            through_ref,
            move_value,
        } => {
            let prefix = if *through_ref { "*" } else { "" };
            let mode = if *move_value { "move " } else { "" };
            format!(
                "{}{} = {}{}",
                prefix,
                cfg.var_name(*target),
                mode,
                cfg.var_name(*value)
            )
        }
        Instruction::BinaryOp { dest, op, lhs, rhs } => {
            format!(
                "{} = {} {:?} {}",
                cfg.var_name(*dest),
                cfg.var_name(*lhs),
                op,
                cfg.var_name(*rhs)
            )
        }
        Instruction::UnaryOp { dest, op, operand } => {
            format!(
                "{} = {:?} {}",
                cfg.var_name(*dest),
                op,
                cfg.var_name(*operand)
            )
        }
        Instruction::MakeStruct {
            dest,
            struct_id,
            fields,
        } => {
            let sname = &prog.get_struct(*struct_id).name;
            let fs: Vec<String> = fields
                .iter()
                .map(|(n, a)| format!("{}: {}", n, format_call_arg(*a, cfg)))
                .collect();
            format!("{} = {} {{ {} }}", cfg.var_name(*dest), sname, fs.join(", "))
        }
        Instruction::FieldRead { dest, base, field } => {
            format!(
                "{} = {}.{}",
                cfg.var_name(*dest),
                cfg.var_name(*base),
                field
            )
        }
        Instruction::FieldWrite {
            base,
            field,
            value,
            through_ref,
        } => {
            let prefix = if *through_ref { "*" } else { "" };
            format!(
                "{}{}.{} = {}",
                prefix,
                cfg.var_name(*base),
                field,
                format_call_arg(*value, cfg)
            )
        }
        Instruction::Call { dest, callee, args } => {
            let cname = match callee {
                Callee::Builtin(b) => b.name().to_string(),
                Callee::User(id) => prog.get_fn(*id).name.clone(),
            };
            let arg_s: Vec<String> = args.iter().map(|a| format_call_arg(*a, cfg)).collect();
            format!(
                "{} = call {}({})",
                cfg.var_name(*dest),
                cname,
                arg_s.join(", ")
            )
        }
        Instruction::Free {
            target,
            conditional,
        } => {
            if *conditional {
                format!("free? {}   // guarded by drop flag", cfg.var_name(*target))
            } else {
                format!("free {}", cfg.var_name(*target))
            }
        }
        Instruction::StorageDead { target } => {
            format!("storage_dead {}", cfg.var_name(*target))
        }
    }
}

pub fn format_call_arg(arg: CallArg, cfg: &ControlFlowGraph) -> String {
    match arg {
        CallArg::Copy(v) => format!("copy {}", cfg.var_name(v)),
        CallArg::Move(v) => format!("move {}", cfg.var_name(v)),
        CallArg::Read(v) => format!("read {}", cfg.var_name(v)),
    }
}

pub fn format_terminator(term: &Terminator, cfg: &ControlFlowGraph) -> String {
    match term {
        Terminator::Goto(target) => format!("goto {}", target),
        Terminator::Branch {
            cond,
            then_block,
            else_block,
        } => format!(
            "branch {} -> then: {}, else: {}",
            cfg.var_name(*cond),
            then_block,
            else_block
        ),
        Terminator::Return(Some(v)) => format!("return {}", cfg.var_name(*v)),
        Terminator::Return(None) => "return".to_string(),
        Terminator::Unreachable => "unreachable".to_string(),
    }
}

/// Format all CFGs as readable MIR-like text (`--dump-cfg`).
pub fn format_text(program: &CfgProgram) -> String {
    let mut out = String::new();
    writeln!(out, "=== Stage 3: Control-Flow Graph (CFG) ===").ok();
    for cfg in &program.functions {
        let params: Vec<String> = cfg
            .params
            .iter()
            .map(|&v| {
                let info = cfg.var_info(v);
                format!("{}: {}", info.name, info.ty)
            })
            .collect();
        writeln!(
            out,
            "\nfn {}({}) -> {} {{",
            cfg.name,
            params.join(", "),
            cfg.return_type
        )
        .ok();

        writeln!(out, "  // locals:").ok();
        for v in &cfg.vars {
            let tag = if v.is_param {
                "param"
            } else if v.is_temp {
                "temp"
            } else {
                "local"
            };
            let flag = if v.has_drop_flag { ", drop_flag" } else { "" };
            writeln!(
                out,
                "  //   {:<10}: {:<16} ({}, copy={}{})",
                v.name,
                v.ty.to_string(),
                tag,
                v.ty.is_copyable(),
                flag
            )
            .ok();
        }

        for bb in &cfg.blocks {
            writeln!(out, "\n  {}:  // {}", bb.id, bb.label).ok();
            for (idx, inst) in bb.instructions.iter().enumerate() {
                writeln!(
                    out,
                    "    [{:>2}] {}",
                    idx,
                    format_instruction(&inst.kind, cfg, program)
                )
                .ok();
            }
            writeln!(
                out,
                "    [T ] {}",
                format_terminator(&bb.terminator, cfg)
            )
            .ok();
        }
        writeln!(out, "}}").ok();
    }
    out
}

/// Format all CFGs as a Graphviz `.dot` graph (`--dump-dot`).
pub fn format_dot(program: &CfgProgram) -> String {
    let mut out = String::new();
    writeln!(out, "digraph EscrowCFG {{").ok();
    writeln!(out, "  rankdir=TB;").ok();
    writeln!(
        out,
        "  node [shape=record, fontname=\"Courier New\", fontsize=10, style=filled, fillcolor=\"#f8fafc\"];"
    )
    .ok();
    writeln!(out, "  edge [fontname=\"Helvetica\", fontsize=9];").ok();

    for cfg in &program.functions {
        writeln!(out, "\n  subgraph cluster_fn_{} {{", cfg.fn_id.0).ok();
        writeln!(
            out,
            "    label=\"fn {} -> {}\";",
            dot_escape(&cfg.name),
            dot_escape(&cfg.return_type.to_string())
        )
        .ok();
        writeln!(out, "    style=rounded; color=\"#64748b\";").ok();

        for bb in &cfg.blocks {
            let node_id = format!("fn{}_bb{}", cfg.fn_id.0, bb.id.0);
            let mut body = String::new();
            for (idx, inst) in bb.instructions.iter().enumerate() {
                let text = format_instruction(&inst.kind, cfg, program);
                body.push_str(&format!("[{}] {}\\l", idx, dot_escape(&text)));
            }
            let term = format_terminator(&bb.terminator, cfg);
            let label = format!(
                "{{{} ({})|{}|{}}}",
                bb.id,
                dot_escape(&bb.label),
                body,
                dot_escape(&term)
            );
            writeln!(out, "    {} [label=\"{}\"];", node_id, label).ok();

            match &bb.terminator {
                Terminator::Goto(t) => {
                    writeln!(
                        out,
                        "    {} -> fn{}_bb{};",
                        node_id, cfg.fn_id.0, t.0
                    )
                    .ok();
                }
                Terminator::Branch {
                    then_block,
                    else_block,
                    ..
                } => {
                    writeln!(
                        out,
                        "    {} -> fn{}_bb{} [label=\"true\", color=\"#16a34a\"];",
                        node_id, cfg.fn_id.0, then_block.0
                    )
                    .ok();
                    writeln!(
                        out,
                        "    {} -> fn{}_bb{} [label=\"false\", color=\"#dc2626\"];",
                        node_id, cfg.fn_id.0, else_block.0
                    )
                    .ok();
                }
                Terminator::Return(_) | Terminator::Unreachable => {}
            }
        }
        writeln!(out, "  }}").ok();
    }

    writeln!(out, "}}").ok();
    out
}

/// Format all CFGs as structured JSON (zero external crates).
pub fn format_json(program: &CfgProgram) -> String {
    let mut out = String::new();
    out.push_str("{\n  \"functions\": [\n");
    for (fi, cfg) in program.functions.iter().enumerate() {
        out.push_str("    {\n");
        writeln!(out, "      \"id\": {},", cfg.fn_id.0).ok();
        writeln!(out, "      \"name\": \"{}\",", json_escape(&cfg.name)).ok();
        writeln!(
            out,
            "      \"return_type\": \"{}\",",
            json_escape(&cfg.return_type.to_string())
        )
        .ok();
        out.push_str("      \"vars\": [\n");
        for (vi, v) in cfg.vars.iter().enumerate() {
            let comma = if vi + 1 < cfg.vars.len() { "," } else { "" };
            writeln!(
                out,
                "        {{\"id\": {}, \"name\": \"{}\", \"type\": \"{}\", \"is_copyable\": {}, \"is_param\": {}, \"is_temp\": {}, \"has_drop_flag\": {}}}{}",
                v.id.0,
                json_escape(&v.name),
                json_escape(&v.ty.to_string()),
                v.ty.is_copyable(),
                v.is_param,
                v.is_temp,
                v.has_drop_flag,
                comma
            )
            .ok();
        }
        out.push_str("      ],\n");
        out.push_str("      \"blocks\": [\n");
        for (bi, bb) in cfg.blocks.iter().enumerate() {
            out.push_str("        {\n");
            writeln!(out, "          \"id\": {},", bb.id.0).ok();
            writeln!(out, "          \"label\": \"{}\",", json_escape(&bb.label)).ok();
            out.push_str("          \"instructions\": [");
            for (ii, inst) in bb.instructions.iter().enumerate() {
                if ii > 0 {
                    out.push_str(", ");
                }
                let text = format_instruction(&inst.kind, cfg, program);
                write!(out, "\"{}\"", json_escape(&text)).ok();
            }
            out.push_str("],\n");
            let term_s = format_terminator(&bb.terminator, cfg);
            writeln!(out, "          \"terminator\": \"{}\",", json_escape(&term_s)).ok();
            let succs: Vec<String> = bb
                .terminator
                .successors()
                .into_iter()
                .map(|s| s.0.to_string())
                .collect();
            writeln!(out, "          \"successors\": [{}]", succs.join(", ")).ok();
            let bcomma = if bi + 1 < cfg.blocks.len() { "," } else { "" };
            writeln!(out, "        }}{}", bcomma).ok();
        }
        out.push_str("      ]\n");
        let fcomma = if fi + 1 < program.functions.len() { "," } else { "" };
        writeln!(out, "    }}{}", fcomma).ok();
    }
    out.push_str("  ]\n}");
    out
}

fn dot_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('<', "\\<")
        .replace('>', "\\>")
        .replace('{', "\\{")
        .replace('}', "\\}")
        .replace('|', "\\|")
}

pub fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                write!(out, "\\u{:04x}", c as u32).ok();
            }
            c => out.push(c),
        }
    }
    out
}
