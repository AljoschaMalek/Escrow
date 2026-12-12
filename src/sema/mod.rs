//! Stage 2 — Semantic analysis entry point and inspection dumpers (`--dump-core`, `--dump-types`).

pub mod core_tree;
pub mod typecheck;

use std::fmt::Write as _;

use crate::diag::{Diagnostic, SourceMap};
use crate::frontend::ast::AstProgram;
use crate::sema::core_tree::*;

pub fn analyze(ast: &AstProgram, source_map: &SourceMap) -> Result<CheckedProgram, Diagnostic> {
    typecheck::analyze(ast, source_map)
}

/// Format the desugared [`CheckedProgram`] (`CoreTree`) for `--dump-core`.
pub fn format_core(program: &CheckedProgram) -> String {
    let mut out = String::new();
    writeln!(out, "=== Stage 2: Desugared CoreTree ===").ok();
    for s in &program.structs {
        writeln!(out, "struct {} (StructId #{}) [isCopyable=false]", s.name, s.id.0).ok();
        for (fname, fty) in &s.fields {
            writeln!(out, "  {}: {} [copy={}]", fname, fty, fty.is_copyable()).ok();
        }
    }
    for f in &program.functions {
        let params: Vec<String> = f
            .params
            .iter()
            .map(|&v| {
                let d = &f.locals[v.0 as usize];
                format!("v{}({}): {}", d.id.0, d.name, d.ty)
            })
            .collect();
        writeln!(
            out,
            "fn {} (FnId #{})({}) -> {}",
            f.name,
            f.id.0,
            params.join(", "),
            f.return_type
        )
        .ok();
        fmt_core_block(&mut out, f, &f.body, 2);
    }
    out
}

/// Format the `TypeMap` side table (plus copyability / drop flags) for `--dump-types`.
pub fn format_types(program: &CheckedProgram) -> String {
    let mut out = String::new();
    writeln!(out, "=== Stage 2: TypeMap Side Table ===").ok();
    writeln!(out, "{:<10} | {:<20} | {:<10} | {:<10}", "NodeId", "Type", "isCopyable", "needsDrop").ok();
    writeln!(out, "{:-<10}-+-{:-<20}-+-{:-<10}-+-{:-<10}", "", "", "", "").ok();
    for (node_id, ty) in &program.type_map {
        writeln!(
            out,
            "#{:<9} | {:<20} | {:<10} | {:<10}",
            node_id.0,
            ty.to_string(),
            ty.is_copyable(),
            ty.needs_drop()
        )
        .ok();
    }
    out
}

fn fmt_core_block(out: &mut String, f: &CoreFunction, block: &CoreBlock, indent: usize) {
    let pad = " ".repeat(indent);
    for stmt in &block.stmts {
        match &stmt.kind {
            CoreStmtKind::Let { var, init } => {
                let d = &f.locals[var.0 as usize];
                match init {
                    Some(e) => writeln!(
                        out,
                        "{}let v{}({}): {} = {};",
                        pad,
                        d.id.0,
                        d.name,
                        d.ty,
                        fmt_core_expr(f, e)
                    )
                    .ok(),
                    None => writeln!(out, "{}let v{}({}): {};", pad, d.id.0, d.name, d.ty).ok(),
                };
            }
            CoreStmtKind::AssignVar { var, value } => {
                let d = &f.locals[var.0 as usize];
                writeln!(
                    out,
                    "{}v{}({}) = {};",
                    pad,
                    d.id.0,
                    d.name,
                    fmt_core_expr(f, value)
                )
                .ok();
            }
            CoreStmtKind::AssignField {
                base,
                field,
                value,
                through_ref,
            } => {
                let d = &f.locals[base.0 as usize];
                let star = if *through_ref { "*" } else { "" };
                writeln!(
                    out,
                    "{}{}v{}({}).{} = {};",
                    pad,
                    star,
                    d.id.0,
                    d.name,
                    field,
                    fmt_core_expr(f, value)
                )
                .ok();
            }
            CoreStmtKind::If {
                cond,
                then_block,
                else_block,
            } => {
                writeln!(out, "{}if {} {{", pad, fmt_core_expr(f, cond)).ok();
                fmt_core_block(out, f, then_block, indent + 2);
                if let Some(eb) = else_block {
                    writeln!(out, "{}}} else {{", pad).ok();
                    fmt_core_block(out, f, eb, indent + 2);
                }
                writeln!(out, "{}}}", pad).ok();
            }
            CoreStmtKind::While { cond, body } => {
                writeln!(out, "{}while {} {{", pad, fmt_core_expr(f, cond)).ok();
                fmt_core_block(out, f, body, indent + 2);
                writeln!(out, "{}}}", pad).ok();
            }
            CoreStmtKind::Return(val) => {
                match val {
                    Some(e) => writeln!(out, "{}return {};", pad, fmt_core_expr(f, e)).ok(),
                    None => writeln!(out, "{}return;", pad).ok(),
                };
            }
            CoreStmtKind::Break => {
                writeln!(out, "{}break;", pad).ok();
            }
            CoreStmtKind::Continue => {
                writeln!(out, "{}continue;", pad).ok();
            }
            CoreStmtKind::Block(b) => {
                writeln!(out, "{}{{", pad).ok();
                fmt_core_block(out, f, b, indent + 2);
                writeln!(out, "{}}}", pad).ok();
            }
            CoreStmtKind::Expr(e) => {
                writeln!(out, "{}{};", pad, fmt_core_expr(f, e)).ok();
            }
        }
    }
}

fn fmt_core_expr(f: &CoreFunction, e: &CoreExpr) -> String {
    match &e.kind {
        CoreExprKind::IntLit(v) => v.to_string(),
        CoreExprKind::BoolLit(v) => v.to_string(),
        CoreExprKind::StringLit(s) => format!("{:?}", s),
        CoreExprKind::Var(v) => {
            let d = &f.locals[v.0 as usize];
            format!("v{}({})", d.id.0, d.name)
        }
        CoreExprKind::Unary { op, expr } => format!("({:?} {})", op, fmt_core_expr(f, expr)),
        CoreExprKind::Binary { op, lhs, rhs } => {
            format!("({} {:?} {})", fmt_core_expr(f, lhs), op, fmt_core_expr(f, rhs))
        }
        CoreExprKind::Call { callee, args } => {
            let cname = match callee {
                Callee::Builtin(b) => b.name().to_string(),
                Callee::User(id) => format!("fn#{}", id.0),
            };
            let arg_s: Vec<String> = args.iter().map(|a| fmt_core_expr(f, a)).collect();
            format!("{}({})", cname, arg_s.join(", "))
        }
        CoreExprKind::StructLit { struct_id, fields } => {
            let fs: Vec<String> = fields
                .iter()
                .map(|(n, v)| format!("{}: {}", n, fmt_core_expr(f, v)))
                .collect();
            format!("Struct#{} {{ {} }}", struct_id.0, fs.join(", "))
        }
        CoreExprKind::FieldAccess { base, field } => {
            format!("{}.{}", fmt_core_expr(f, base), field)
        }
        CoreExprKind::BorrowRead(v) => {
            let d = &f.locals[v.0 as usize];
            format!("view(v{}({}))", d.id.0, d.name)
        }
        CoreExprKind::BorrowWrite(v) => {
            let d = &f.locals[v.0 as usize];
            format!("edit(v{}({}))", d.id.0, d.name)
        }
    }
}
