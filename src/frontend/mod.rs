//! Stage 1 — Frontend entry point and AST inspector (`--dump-ast`).
//!
//! Reads source code (single file or module import graph) and produces an immutable
//! [`AstProgram`] alongside its [`SourceMap`].

pub mod ast;
pub mod lexer;
pub mod parser;

use std::fmt::Write as _;
use std::path::Path;

use crate::diag::{Diagnostic, SourceMap};
use crate::frontend::ast::*;

pub fn parse(source: &str) -> Result<(AstProgram, SourceMap), Diagnostic> {
    parser::parse_source("<input>", source)
}

pub fn parse_named(name: &str, source: &str) -> Result<(AstProgram, SourceMap), Diagnostic> {
    parser::parse_source(name, source)
}

pub fn parse_file(path: &Path) -> Result<(AstProgram, SourceMap), Diagnostic> {
    parser::parse_file(path)
}

/// Format an [`AstProgram`] as an indented, readable tree showing every [`NodeId`].
pub fn format_ast(program: &AstProgram) -> String {
    let mut out = String::new();
    writeln!(out, "=== Stage 1: Immutable AST ===").ok();
    for module in &program.modules {
        writeln!(out, "Module #{} '{}'", module.id.0, module.name).ok();
        for imp in &module.imports {
            writeln!(out, "  Import #{} '{}'", imp.id.0, imp.path).ok();
        }
        for item in &module.items {
            match item {
                Item::Struct(s) => {
                    writeln!(out, "  Struct #{} {}", s.id.0, s.name).ok();
                    for f in &s.fields {
                        writeln!(
                            out,
                            "    Field #{} {}: {}",
                            f.id.0,
                            f.name,
                            fmt_type_expr(&f.ty)
                        )
                        .ok();
                    }
                }
                Item::Function(f) => {
                    let params: Vec<String> = f
                        .params
                        .iter()
                        .map(|p| format!("{}: {}", p.name, fmt_type_expr(&p.ty)))
                        .collect();
                    let ret = f
                        .return_type
                        .as_ref()
                        .map(fmt_type_expr)
                        .unwrap_or_else(|| "void".to_string());
                    writeln!(
                        out,
                        "  Fn #{} {}({}) -> {}",
                        f.id.0,
                        f.name,
                        params.join(", "),
                        ret
                    )
                    .ok();
                    fmt_block(&mut out, &f.body, 4);
                }
            }
        }
    }
    out
}

fn fmt_type_expr(ty: &TypeExpr) -> String {
    match &ty.kind {
        TypeExprKind::Int => "int".into(),
        TypeExprKind::Bool => "bool".into(),
        TypeExprKind::Void => "void".into(),
        TypeExprKind::String => "string".into(),
        TypeExprKind::Buffer => "Buffer".into(),
        TypeExprKind::Named(n) => n.clone(),
        TypeExprKind::View(inner) => format!("View<{}>", fmt_type_expr(inner)),
        TypeExprKind::Edit(inner) => format!("Edit<{}>", fmt_type_expr(inner)),
    }
}

fn fmt_block(out: &mut String, block: &Block, indent: usize) {
    let pad = " ".repeat(indent);
    writeln!(out, "{}Block #{}", pad, block.id.0).ok();
    for stmt in &block.stmts {
        fmt_stmt(out, stmt, indent + 2);
    }
}

fn fmt_stmt(out: &mut String, stmt: &Stmt, indent: usize) {
    let pad = " ".repeat(indent);
    match &stmt.kind {
        StmtKind::Let { name, ty, init, .. } => {
            let ty_str = ty
                .as_ref()
                .map(|t| format!(": {}", fmt_type_expr(t)))
                .unwrap_or_default();
            writeln!(out, "{}Let #{} {}{}", pad, stmt.id.0, name, ty_str).ok();
            if let Some(expr) = init {
                fmt_expr(out, expr, indent + 2);
            }
        }
        StmtKind::Assign { target, op, value } => {
            let target_str = match target {
                AssignTarget::Var(v, _) => v.clone(),
                AssignTarget::Field { field, .. } => format!("<expr>.{}", field),
            };
            writeln!(out, "{}Assign #{} {} {:?}", pad, stmt.id.0, target_str, op).ok();
            fmt_expr(out, value, indent + 2);
        }
        StmtKind::If {
            cond,
            then_block,
            else_block,
        } => {
            writeln!(out, "{}If #{}", pad, stmt.id.0).ok();
            fmt_expr(out, cond, indent + 2);
            fmt_block(out, then_block, indent + 2);
            if let Some(eb) = else_block {
                writeln!(out, "{}Else", pad).ok();
                fmt_block(out, eb, indent + 2);
            }
        }
        StmtKind::While { cond, body } => {
            writeln!(out, "{}While #{}", pad, stmt.id.0).ok();
            fmt_expr(out, cond, indent + 2);
            fmt_block(out, body, indent + 2);
        }
        StmtKind::For {
            var,
            start,
            end,
            body,
            ..
        } => {
            writeln!(out, "{}For #{} {} in ..", pad, stmt.id.0, var).ok();
            fmt_expr(out, start, indent + 2);
            fmt_expr(out, end, indent + 2);
            fmt_block(out, body, indent + 2);
        }
        StmtKind::Return(val) => {
            writeln!(out, "{}Return #{}", pad, stmt.id.0).ok();
            if let Some(expr) = val {
                fmt_expr(out, expr, indent + 2);
            }
        }
        StmtKind::Break => {
            writeln!(out, "{}Break #{}", pad, stmt.id.0).ok();
        }
        StmtKind::Continue => {
            writeln!(out, "{}Continue #{}", pad, stmt.id.0).ok();
        }
        StmtKind::Block(b) => fmt_block(out, b, indent),
        StmtKind::Expr(e) => {
            writeln!(out, "{}ExprStmt #{}", pad, stmt.id.0).ok();
            fmt_expr(out, e, indent + 2);
        }
    }
}

fn fmt_expr(out: &mut String, expr: &Expr, indent: usize) {
    let pad = " ".repeat(indent);
    match &expr.kind {
        ExprKind::IntLit(v) => writeln!(out, "{}Int #{} {}", pad, expr.id.0, v).ok(),
        ExprKind::BoolLit(v) => writeln!(out, "{}Bool #{} {}", pad, expr.id.0, v).ok(),
        ExprKind::StringLit(s) => writeln!(out, "{}String #{} {:?}", pad, expr.id.0, s).ok(),
        ExprKind::Var(n) => writeln!(out, "{}Var #{} {}", pad, expr.id.0, n).ok(),
        ExprKind::Unary { op, expr: inner } => {
            writeln!(out, "{}Unary #{} {:?}", pad, expr.id.0, op).ok();
            fmt_expr(out, inner, indent + 2);
            Some(())
        }
        ExprKind::Binary { op, lhs, rhs } => {
            writeln!(out, "{}Binary #{} {:?}", pad, expr.id.0, op).ok();
            fmt_expr(out, lhs, indent + 2);
            fmt_expr(out, rhs, indent + 2);
            Some(())
        }
        ExprKind::Call { callee, args } => {
            writeln!(out, "{}Call #{} {}", pad, expr.id.0, callee).ok();
            for a in args {
                fmt_expr(out, a, indent + 2);
            }
            Some(())
        }
        ExprKind::MethodCall {
            receiver,
            method,
            args,
        } => {
            writeln!(out, "{}MethodCall #{} .{}", pad, expr.id.0, method).ok();
            fmt_expr(out, receiver, indent + 2);
            for a in args {
                fmt_expr(out, a, indent + 2);
            }
            Some(())
        }
        ExprKind::StructLit { name, fields } => {
            writeln!(out, "{}StructLit #{} {}", pad, expr.id.0, name).ok();
            for (fname, fval, _) in fields {
                writeln!(out, "{}  {}:", pad, fname).ok();
                fmt_expr(out, fval, indent + 4);
            }
            Some(())
        }
        ExprKind::FieldAccess { base, field } => {
            writeln!(out, "{}FieldAccess #{} .{}", pad, expr.id.0, field).ok();
            fmt_expr(out, base, indent + 2);
            Some(())
        }
        ExprKind::BorrowRead(inner) => {
            writeln!(out, "{}BorrowRead #{} view(...)", pad, expr.id.0).ok();
            fmt_expr(out, inner, indent + 2);
            Some(())
        }
        ExprKind::BorrowWrite(inner) => {
            writeln!(out, "{}BorrowWrite #{} edit(...)", pad, expr.id.0).ok();
            fmt_expr(out, inner, indent + 2);
            Some(())
        }
    };
}
