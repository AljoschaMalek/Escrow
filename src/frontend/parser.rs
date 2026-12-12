//! Stage 1c — Recursive-Descent Parser & Module Dependency Resolver.
//!
//! Parses a root `.esc` source (or file with `import` declarations) into an immutable
//! [`AstProgram`] in topological dependency order, detecting cyclic imports early.
//!
//! # Real Rust Counterpart
//! Corresponds to `rustc_parse::parser` + crate/module discovery in `rustc_resolve`.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::diag::{Diagnostic, ErrorKind, FileId, SourceMap, Span};
use crate::frontend::ast::*;
use crate::frontend::lexer::{tokenize, Token, TokenKind};

/// Parse a single in-memory source string (no filesystem imports).
pub fn parse_source(
    name: &str,
    source: &str,
) -> Result<(AstProgram, SourceMap), Diagnostic> {
    let mut source_map = SourceMap::new();
    let file_id = source_map.add_file(name, source);
    let mut id_gen = NodeIdGen::default();

    let module = parse_module(file_id, name, source, &mut id_gen)
        .map_err(|d| d.attach_source_map(&source_map))?;

    if let Some(imp) = module.imports.first() {
        return Err(Diagnostic::new(
            ErrorKind::Parse,
            format!(
                "import '{}' requires compiling from a file path so relative modules can be resolved",
                imp.path
            ),
            Some(imp.span),
        )
        .with_code("E0210")
        .attach_source_map(&source_map));
    }

    Ok((AstProgram { modules: vec![module] }, source_map))
}

/// Parse a root `.esc` file and recursively resolve all `import` declarations as a DAG.
pub fn parse_file(root_path: &Path) -> Result<(AstProgram, SourceMap), Diagnostic> {
    let mut source_map = SourceMap::new();
    let mut id_gen = NodeIdGen::default();
    let mut visited: HashSet<PathBuf> = HashSet::new();
    let mut visiting: Vec<PathBuf> = Vec::new();
    let mut modules: Vec<AstModule> = Vec::new();
    let mut file_cache: HashMap<PathBuf, FileId> = HashMap::new();

    fn load_recursive(
        path: &Path,
        import_span: Option<Span>,
        source_map: &mut SourceMap,
        id_gen: &mut NodeIdGen,
        visited: &mut HashSet<PathBuf>,
        visiting: &mut Vec<PathBuf>,
        modules: &mut Vec<AstModule>,
        file_cache: &mut HashMap<PathBuf, FileId>,
    ) -> Result<(), Diagnostic> {
        let canonical = fs::canonicalize(path).map_err(|err| {
            Diagnostic::new(
                ErrorKind::Parse,
                format!("could not read module '{}': {}", path.display(), err),
                import_span,
            )
            .with_code("E0211")
            .attach_source_map(source_map)
        })?;

        if visited.contains(&canonical) {
            return Ok(());
        }
        if visiting.contains(&canonical) {
            return Err(Diagnostic::new(
                ErrorKind::Parse,
                format!("circular module import involving '{}'", canonical.display()),
                import_span,
            )
            .with_code("E0212")
            .attach_source_map(source_map));
        }

        visiting.push(canonical.clone());

        let source = fs::read_to_string(&canonical).map_err(|err| {
            Diagnostic::new(
                ErrorKind::Parse,
                format!("could not read '{}': {}", canonical.display(), err),
                import_span,
            )
            .with_code("E0211")
            .attach_source_map(source_map)
        })?;

        let display_name = path.display().to_string();
        let file_id = *file_cache
            .entry(canonical.clone())
            .or_insert_with(|| source_map.add_file(display_name.clone(), source.clone()));

        let mod_name = canonical
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("module")
            .to_string();

        let module = parse_module(file_id, &mod_name, &source, id_gen)
            .map_err(|d| d.attach_source_map(source_map))?;

        let parent_dir = canonical.parent().unwrap_or_else(|| Path::new("."));
        for imp in &module.imports {
            let mut target = parent_dir.join(&imp.path);
            if target.extension().is_none() {
                target.set_extension("esc");
            }
            load_recursive(
                &target,
                Some(imp.span),
                source_map,
                id_gen,
                visited,
                visiting,
                modules,
                file_cache,
            )?;
        }

        visiting.pop();
        visited.insert(canonical);
        modules.push(module);
        Ok(())
    }

    load_recursive(
        root_path,
        None,
        &mut source_map,
        &mut id_gen,
        &mut visited,
        &mut visiting,
        &mut modules,
        &mut file_cache,
    )?;

    Ok((AstProgram { modules }, source_map))
}

fn parse_module(
    file: FileId,
    name: &str,
    source: &str,
    id_gen: &mut NodeIdGen,
) -> Result<AstModule, Diagnostic> {
    let tokens = tokenize(file, source)?;
    let mut parser = Parser {
        file,
        tokens,
        pos: 0,
        id_gen,
    };
    parser.parse_module_inner(name)
}

struct Parser<'a> {
    file: FileId,
    tokens: Vec<Token>,
    pos: usize,
    id_gen: &'a mut NodeIdGen,
}

impl<'a> Parser<'a> {
    fn next_id(&mut self) -> NodeId {
        self.id_gen.next_id()
    }

    fn peek(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    fn peek_at(&self, offset: usize) -> &Token {
        let idx = (self.pos + offset).min(self.tokens.len() - 1);
        &self.tokens[idx]
    }

    fn advance(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn check(&self, kind: &TokenKind) -> bool {
        &self.peek().kind == kind
    }

    fn eat(&mut self, kind: &TokenKind) -> Option<Token> {
        if self.check(kind) {
            Some(self.advance())
        } else {
            None
        }
    }

    fn expect(&mut self, expected: &TokenKind, label: &str) -> Result<Token, Diagnostic> {
        if self.check(expected) {
            Ok(self.advance())
        } else {
            let tok = self.peek();
            Err(Diagnostic::new(
                ErrorKind::Parse,
                format!("expected {}, found {:?}", label, tok.kind),
                Some(tok.span),
            )
            .with_code("E0201"))
        }
    }

    fn expect_ident(&mut self, what: &str) -> Result<(String, Span), Diagnostic> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Ident(s) => {
                self.advance();
                Ok((s, tok.span))
            }
            _ => Err(Diagnostic::new(
                ErrorKind::Parse,
                format!("expected {} identifier, found {:?}", what, tok.kind),
                Some(tok.span),
            )
            .with_code("E0202")),
        }
    }

    fn parse_module_inner(&mut self, name: &str) -> Result<AstModule, Diagnostic> {
        let mod_id = self.next_id();
        let mut imports = Vec::new();
        let mut items = Vec::new();

        while !self.check(&TokenKind::Eof) {
            match self.peek().kind {
                TokenKind::Import => imports.push(self.parse_import()?),
                TokenKind::Struct => items.push(Item::Struct(self.parse_struct()?)),
                TokenKind::Fn => items.push(Item::Function(self.parse_fn()?)),
                _ => {
                    let tok = self.peek();
                    return Err(Diagnostic::new(
                        ErrorKind::Parse,
                        format!(
                            "expected top-level `import`, `struct`, or `fn`, found {:?}",
                            tok.kind
                        ),
                        Some(tok.span),
                    )
                    .with_code("E0203"));
                }
            }
        }

        Ok(AstModule {
            id: mod_id,
            name: name.to_string(),
            file: self.file,
            imports,
            items,
        })
    }

    fn parse_import(&mut self) -> Result<ImportDecl, Diagnostic> {
        let kw = self.expect(&TokenKind::Import, "`import`")?;
        let tok = self.advance();
        let path = match tok.kind {
            TokenKind::Ident(name) => name,
            TokenKind::StringLit(s) => s,
            other => {
                return Err(Diagnostic::new(
                    ErrorKind::Parse,
                    format!("expected module name or path after `import`, found {:?}", other),
                    Some(tok.span),
                )
                .with_code("E0204"));
            }
        };
        let semi = self.expect(&TokenKind::Semi, "`;`")?;
        Ok(ImportDecl {
            id: self.next_id(),
            path,
            span: kw.span.merge(semi.span),
        })
    }

    fn parse_struct(&mut self) -> Result<StructDef, Diagnostic> {
        let kw = self.expect(&TokenKind::Struct, "`struct`")?;
        let (name, _) = self.expect_ident("struct name")?;
        self.expect(&TokenKind::LBrace, "`{`")?;
        let mut fields = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
            let (fname, fspan) = self.expect_ident("field name")?;
            self.expect(&TokenKind::Colon, "`:`")?;
            let ty = self.parse_type()?;
            let span = fspan.merge(ty.span);
            fields.push(FieldDef {
                id: self.next_id(),
                name: fname,
                ty,
                span,
            });
            if self.eat(&TokenKind::Comma).is_none() {
                break;
            }
        }
        let rbrace = self.expect(&TokenKind::RBrace, "`}`")?;
        Ok(StructDef {
            id: self.next_id(),
            name,
            fields,
            span: kw.span.merge(rbrace.span),
        })
    }

    fn parse_fn(&mut self) -> Result<FnDef, Diagnostic> {
        let kw = self.expect(&TokenKind::Fn, "`fn`")?;
        let (name, _) = self.expect_ident("function name")?;
        self.expect(&TokenKind::LParen, "`(`")?;
        let mut params = Vec::new();
        while !self.check(&TokenKind::RParen) && !self.check(&TokenKind::Eof) {
            let (pname, pspan) = self.expect_ident("parameter name")?;
            self.expect(&TokenKind::Colon, "`:`")?;
            let ty = self.parse_type()?;
            let span = pspan.merge(ty.span);
            params.push(Param {
                id: self.next_id(),
                name: pname,
                ty,
                span,
            });
            if self.eat(&TokenKind::Comma).is_none() {
                break;
            }
        }
        self.expect(&TokenKind::RParen, "`)`")?;
        let return_type = if self.eat(&TokenKind::Arrow).is_some() {
            Some(self.parse_type()?)
        } else {
            None
        };
        let body = self.parse_block()?;
        let span = kw.span.merge(body.span);
        Ok(FnDef {
            id: self.next_id(),
            name,
            params,
            return_type,
            body,
            span,
        })
    }

    fn parse_type(&mut self) -> Result<TypeExpr, Diagnostic> {
        let (name, start_span) = self.expect_ident("type")?;
        match name.as_str() {
            "int" => Ok(TypeExpr {
                id: self.next_id(),
                kind: TypeExprKind::Int,
                span: start_span,
            }),
            "bool" => Ok(TypeExpr {
                id: self.next_id(),
                kind: TypeExprKind::Bool,
                span: start_span,
            }),
            "void" => Ok(TypeExpr {
                id: self.next_id(),
                kind: TypeExprKind::Void,
                span: start_span,
            }),
            "string" => Ok(TypeExpr {
                id: self.next_id(),
                kind: TypeExprKind::String,
                span: start_span,
            }),
            "Buffer" => Ok(TypeExpr {
                id: self.next_id(),
                kind: TypeExprKind::Buffer,
                span: start_span,
            }),
            "View" => {
                self.expect(&TokenKind::Lt, "`<` after `View`")?;
                let inner = self.parse_type()?;
                let gt = self.expect(&TokenKind::Gt, "`>` closing `View<...>`")?;
                Ok(TypeExpr {
                    id: self.next_id(),
                    kind: TypeExprKind::View(Box::new(inner)),
                    span: start_span.merge(gt.span),
                })
            }
            "Edit" => {
                self.expect(&TokenKind::Lt, "`<` after `Edit`")?;
                let inner = self.parse_type()?;
                let gt = self.expect(&TokenKind::Gt, "`>` closing `Edit<...>`")?;
                Ok(TypeExpr {
                    id: self.next_id(),
                    kind: TypeExprKind::Edit(Box::new(inner)),
                    span: start_span.merge(gt.span),
                })
            }
            _ => Ok(TypeExpr {
                id: self.next_id(),
                kind: TypeExprKind::Named(name),
                span: start_span,
            }),
        }
    }

    fn parse_block(&mut self) -> Result<Block, Diagnostic> {
        let lbrace = self.expect(&TokenKind::LBrace, "`{`")?;
        let mut stmts = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
            stmts.push(self.parse_stmt()?);
        }
        let rbrace = self.expect(&TokenKind::RBrace, "`}`")?;
        Ok(Block {
            id: self.next_id(),
            stmts,
            span: lbrace.span.merge(rbrace.span),
        })
    }

    fn parse_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        match self.peek().kind {
            TokenKind::Let => self.parse_let_stmt(),
            TokenKind::If => self.parse_if_stmt(),
            TokenKind::While => self.parse_while_stmt(),
            TokenKind::For => self.parse_for_stmt(),
            TokenKind::Return => self.parse_return_stmt(),
            TokenKind::Break => {
                let kw = self.advance();
                let semi = self.expect(&TokenKind::Semi, "`;` after `break`")?;
                Ok(Stmt {
                    id: self.next_id(),
                    kind: StmtKind::Break,
                    span: kw.span.merge(semi.span),
                })
            }
            TokenKind::Continue => {
                let kw = self.advance();
                let semi = self.expect(&TokenKind::Semi, "`;` after `continue`")?;
                Ok(Stmt {
                    id: self.next_id(),
                    kind: StmtKind::Continue,
                    span: kw.span.merge(semi.span),
                })
            }
            TokenKind::LBrace => {
                let blk = self.parse_block()?;
                let span = blk.span;
                Ok(Stmt {
                    id: self.next_id(),
                    kind: StmtKind::Block(blk),
                    span,
                })
            }
            _ => self.parse_expr_or_assign_stmt(),
        }
    }

    fn parse_let_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let kw = self.expect(&TokenKind::Let, "`let`")?;
        let (name, name_span) = self.expect_ident("variable name")?;
        let ty = if self.eat(&TokenKind::Colon).is_some() {
            Some(self.parse_type()?)
        } else {
            None
        };
        let init = if self.eat(&TokenKind::Eq).is_some() {
            Some(self.parse_expr(true)?)
        } else {
            None
        };
        let semi = self.expect(&TokenKind::Semi, "`;`")?;
        Ok(Stmt {
            id: self.next_id(),
            kind: StmtKind::Let {
                name,
                name_span,
                ty,
                init,
            },
            span: kw.span.merge(semi.span),
        })
    }

    fn parse_if_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let kw = self.expect(&TokenKind::If, "`if`")?;
        let cond = self.parse_expr(false)?;
        let then_block = self.parse_block()?;
        let else_block = if self.eat(&TokenKind::Else).is_some() {
            if self.check(&TokenKind::If) {
                let nested_if = self.parse_if_stmt()?;
                let span = nested_if.span;
                Some(Block {
                    id: self.next_id(),
                    stmts: vec![nested_if],
                    span,
                })
            } else {
                Some(self.parse_block()?)
            }
        } else {
            None
        };
        let end_span = else_block
            .as_ref()
            .map(|b| b.span)
            .unwrap_or(then_block.span);
        Ok(Stmt {
            id: self.next_id(),
            kind: StmtKind::If {
                cond,
                then_block,
                else_block,
            },
            span: kw.span.merge(end_span),
        })
    }

    fn parse_while_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let kw = self.expect(&TokenKind::While, "`while`")?;
        let cond = self.parse_expr(false)?;
        let body = self.parse_block()?;
        let span = kw.span.merge(body.span);
        Ok(Stmt {
            id: self.next_id(),
            kind: StmtKind::While { cond, body },
            span,
        })
    }

    fn parse_for_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let kw = self.expect(&TokenKind::For, "`for`")?;
        let (var, var_span) = self.expect_ident("loop variable")?;
        self.expect(&TokenKind::In, "`in`")?;
        let start = self.parse_expr(false)?;
        self.expect(&TokenKind::DotDot, "`..` range operator")?;
        let end = self.parse_expr(false)?;
        let body = self.parse_block()?;
        let span = kw.span.merge(body.span);
        Ok(Stmt {
            id: self.next_id(),
            kind: StmtKind::For {
                var,
                var_span,
                start,
                end,
                body,
            },
            span,
        })
    }

    fn parse_return_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let kw = self.expect(&TokenKind::Return, "`return`")?;
        let value = if self.check(&TokenKind::Semi) {
            None
        } else {
            Some(self.parse_expr(true)?)
        };
        let semi = self.expect(&TokenKind::Semi, "`;`")?;
        Ok(Stmt {
            id: self.next_id(),
            kind: StmtKind::Return(value),
            span: kw.span.merge(semi.span),
        })
    }

    fn parse_expr_or_assign_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let expr = self.parse_expr(true)?;
        let assign_op = match self.peek().kind {
            TokenKind::Eq => Some(AssignOp::Assign),
            TokenKind::PlusEq => Some(AssignOp::AddAssign),
            TokenKind::MinusEq => Some(AssignOp::SubAssign),
            TokenKind::StarEq => Some(AssignOp::MulAssign),
            TokenKind::SlashEq => Some(AssignOp::DivAssign),
            _ => None,
        };

        if let Some(op) = assign_op {
            self.advance();
            let value = self.parse_expr(true)?;
            let semi = self.expect(&TokenKind::Semi, "`;`")?;
            let expr_span = expr.span;
            let target = match expr.kind {
                ExprKind::Var(name) => AssignTarget::Var(name, expr_span),
                ExprKind::FieldAccess { base, field } => AssignTarget::Field {
                    base,
                    field,
                    field_span: expr_span,
                },
                _ => {
                    return Err(Diagnostic::new(
                        ErrorKind::Parse,
                        "invalid assignment target (must be a variable or struct field)",
                        Some(expr_span),
                    )
                    .with_code("E0205"));
                }
            };
            Ok(Stmt {
                id: self.next_id(),
                kind: StmtKind::Assign { target, op, value },
                span: expr_span.merge(semi.span),
            })
        } else {
            let semi = self.expect(&TokenKind::Semi, "`;`")?;
            let span = expr.span.merge(semi.span);
            Ok(Stmt {
                id: self.next_id(),
                kind: StmtKind::Expr(expr),
                span,
            })
        }
    }

    // --- Precedence-climbing expression parser ---
    // `allow_struct_lit` is `false` inside `if <cond> { ... }` / `while <cond> { ... }`
    // to prevent `if flag { ... }` from parsing `flag { ... }` as a struct literal.

    fn parse_expr(&mut self, allow_struct_lit: bool) -> Result<Expr, Diagnostic> {
        self.parse_or(allow_struct_lit)
    }

    fn parse_or(&mut self, allow_struct_lit: bool) -> Result<Expr, Diagnostic> {
        let mut lhs = self.parse_and(allow_struct_lit)?;
        while self.eat(&TokenKind::OrOr).is_some() {
            let rhs = self.parse_and(allow_struct_lit)?;
            let span = lhs.span.merge(rhs.span);
            lhs = Expr {
                id: self.next_id(),
                kind: ExprKind::Binary {
                    op: BinOp::Or,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span,
            };
        }
        Ok(lhs)
    }

    fn parse_and(&mut self, allow_struct_lit: bool) -> Result<Expr, Diagnostic> {
        let mut lhs = self.parse_equality(allow_struct_lit)?;
        while self.eat(&TokenKind::AndAnd).is_some() {
            let rhs = self.parse_equality(allow_struct_lit)?;
            let span = lhs.span.merge(rhs.span);
            lhs = Expr {
                id: self.next_id(),
                kind: ExprKind::Binary {
                    op: BinOp::And,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span,
            };
        }
        Ok(lhs)
    }

    fn parse_equality(&mut self, allow_struct_lit: bool) -> Result<Expr, Diagnostic> {
        let mut lhs = self.parse_comparison(allow_struct_lit)?;
        loop {
            let op = match self.peek().kind {
                TokenKind::EqEq => BinOp::Eq,
                TokenKind::NotEq => BinOp::Ne,
                _ => break,
            };
            self.advance();
            let rhs = self.parse_comparison(allow_struct_lit)?;
            let span = lhs.span.merge(rhs.span);
            lhs = Expr {
                id: self.next_id(),
                kind: ExprKind::Binary {
                    op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span,
            };
        }
        Ok(lhs)
    }

    fn parse_comparison(&mut self, allow_struct_lit: bool) -> Result<Expr, Diagnostic> {
        let mut lhs = self.parse_term(allow_struct_lit)?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Lt => BinOp::Lt,
                TokenKind::LtEq => BinOp::Le,
                TokenKind::Gt => BinOp::Gt,
                TokenKind::GtEq => BinOp::Ge,
                _ => break,
            };
            self.advance();
            let rhs = self.parse_term(allow_struct_lit)?;
            let span = lhs.span.merge(rhs.span);
            lhs = Expr {
                id: self.next_id(),
                kind: ExprKind::Binary {
                    op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span,
            };
        }
        Ok(lhs)
    }

    fn parse_term(&mut self, allow_struct_lit: bool) -> Result<Expr, Diagnostic> {
        let mut lhs = self.parse_factor(allow_struct_lit)?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Plus => BinOp::Add,
                TokenKind::Minus => BinOp::Sub,
                _ => break,
            };
            self.advance();
            let rhs = self.parse_factor(allow_struct_lit)?;
            let span = lhs.span.merge(rhs.span);
            lhs = Expr {
                id: self.next_id(),
                kind: ExprKind::Binary {
                    op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span,
            };
        }
        Ok(lhs)
    }

    fn parse_factor(&mut self, allow_struct_lit: bool) -> Result<Expr, Diagnostic> {
        let mut lhs = self.parse_unary(allow_struct_lit)?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Star => BinOp::Mul,
                TokenKind::Slash => BinOp::Div,
                TokenKind::Percent => BinOp::Mod,
                _ => break,
            };
            self.advance();
            let rhs = self.parse_unary(allow_struct_lit)?;
            let span = lhs.span.merge(rhs.span);
            lhs = Expr {
                id: self.next_id(),
                kind: ExprKind::Binary {
                    op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span,
            };
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self, allow_struct_lit: bool) -> Result<Expr, Diagnostic> {
        match self.peek().kind {
            TokenKind::Minus => {
                let op_tok = self.advance();
                let expr = self.parse_unary(allow_struct_lit)?;
                let span = op_tok.span.merge(expr.span);
                Ok(Expr {
                    id: self.next_id(),
                    kind: ExprKind::Unary {
                        op: UnaryOp::Neg,
                        expr: Box::new(expr),
                    },
                    span,
                })
            }
            TokenKind::Bang => {
                let op_tok = self.advance();
                let expr = self.parse_unary(allow_struct_lit)?;
                let span = op_tok.span.merge(expr.span);
                Ok(Expr {
                    id: self.next_id(),
                    kind: ExprKind::Unary {
                        op: UnaryOp::Not,
                        expr: Box::new(expr),
                    },
                    span,
                })
            }
            _ => self.parse_postfix(allow_struct_lit),
        }
    }

    fn parse_postfix(&mut self, allow_struct_lit: bool) -> Result<Expr, Diagnostic> {
        let mut expr = self.parse_primary(allow_struct_lit)?;
        loop {
            if self.eat(&TokenKind::Dot).is_some() {
                let (member, member_span) = self.expect_ident("field or method name")?;
                if self.eat(&TokenKind::LParen).is_some() {
                    let args = self.parse_arg_list()?;
                    let rparen = self.expect(&TokenKind::RParen, "`)`")?;
                    let span = expr.span.merge(rparen.span);
                    expr = Expr {
                        id: self.next_id(),
                        kind: ExprKind::MethodCall {
                            receiver: Box::new(expr),
                            method: member,
                            args,
                        },
                        span,
                    };
                } else {
                    let span = expr.span.merge(member_span);
                    expr = Expr {
                        id: self.next_id(),
                        kind: ExprKind::FieldAccess {
                            base: Box::new(expr),
                            field: member,
                        },
                        span,
                    };
                }
            } else {
                break;
            }
        }
        Ok(expr)
    }

    fn parse_primary(&mut self, allow_struct_lit: bool) -> Result<Expr, Diagnostic> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::IntLit(v) => {
                self.advance();
                Ok(Expr {
                    id: self.next_id(),
                    kind: ExprKind::IntLit(v),
                    span: tok.span,
                })
            }
            TokenKind::True => {
                self.advance();
                Ok(Expr {
                    id: self.next_id(),
                    kind: ExprKind::BoolLit(true),
                    span: tok.span,
                })
            }
            TokenKind::False => {
                self.advance();
                Ok(Expr {
                    id: self.next_id(),
                    kind: ExprKind::BoolLit(false),
                    span: tok.span,
                })
            }
            TokenKind::StringLit(s) => {
                self.advance();
                Ok(Expr {
                    id: self.next_id(),
                    kind: ExprKind::StringLit(s),
                    span: tok.span,
                })
            }
            TokenKind::View => {
                self.advance();
                self.expect(&TokenKind::LParen, "`(` after `view`")?;
                let inner = self.parse_expr(true)?;
                let rparen = self.expect(&TokenKind::RParen, "`)`")?;
                Ok(Expr {
                    id: self.next_id(),
                    kind: ExprKind::BorrowRead(Box::new(inner)),
                    span: tok.span.merge(rparen.span),
                })
            }
            TokenKind::Edit => {
                self.advance();
                self.expect(&TokenKind::LParen, "`(` after `edit`")?;
                let inner = self.parse_expr(true)?;
                let rparen = self.expect(&TokenKind::RParen, "`)`")?;
                Ok(Expr {
                    id: self.next_id(),
                    kind: ExprKind::BorrowWrite(Box::new(inner)),
                    span: tok.span.merge(rparen.span),
                })
            }
            TokenKind::LParen => {
                self.advance();
                let inner = self.parse_expr(true)?;
                self.expect(&TokenKind::RParen, "`)`")?;
                Ok(inner)
            }
            TokenKind::Ident(name) => {
                self.advance();
                if self.eat(&TokenKind::LParen).is_some() {
                    let args = self.parse_arg_list()?;
                    let rparen = self.expect(&TokenKind::RParen, "`)`")?;
                    Ok(Expr {
                        id: self.next_id(),
                        kind: ExprKind::Call { callee: name, args },
                        span: tok.span.merge(rparen.span),
                    })
                } else if allow_struct_lit
                    && self.check(&TokenKind::LBrace)
                    && self.looks_like_struct_lit()
                {
                    self.advance(); // consume `{`
                    let mut fields = Vec::new();
                    while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
                        let (fname, fspan) = self.expect_ident("field name")?;
                        self.expect(&TokenKind::Colon, "`:`")?;
                        let val = self.parse_expr(true)?;
                        let entry_span = fspan.merge(val.span);
                        fields.push((fname, val, entry_span));
                        if self.eat(&TokenKind::Comma).is_none() {
                            break;
                        }
                    }
                    let rbrace = self.expect(&TokenKind::RBrace, "`}`")?;
                    Ok(Expr {
                        id: self.next_id(),
                        kind: ExprKind::StructLit { name, fields },
                        span: tok.span.merge(rbrace.span),
                    })
                } else {
                    Ok(Expr {
                        id: self.next_id(),
                        kind: ExprKind::Var(name),
                        span: tok.span,
                    })
                }
            }
            other => Err(Diagnostic::new(
                ErrorKind::Parse,
                format!("expected expression, found {:?}", other),
                Some(tok.span),
            )
            .with_code("E0206")),
        }
    }

    /// Disambiguate `Name { field: val }` from `Name { stmt; }`:
    /// empty `{}` or `{ ident : ... }` counts as a struct literal.
    fn looks_like_struct_lit(&self) -> bool {
        matches!(self.peek_at(1).kind, TokenKind::RBrace)
            || (matches!(self.peek_at(1).kind, TokenKind::Ident(_))
                && matches!(self.peek_at(2).kind, TokenKind::Colon))
    }

    fn parse_arg_list(&mut self) -> Result<Vec<Expr>, Diagnostic> {
        let mut args = Vec::new();
        while !self.check(&TokenKind::RParen) && !self.check(&TokenKind::Eof) {
            args.push(self.parse_expr(true)?);
            if self.eat(&TokenKind::Comma).is_none() {
                break;
            }
        }
        Ok(args)
    }
}
