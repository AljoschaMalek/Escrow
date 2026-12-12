//! Stage 2b — Desugaring, Scope Resolution, and Type Checking.
//!
//! Converts an immutable [`AstProgram`] into a validated [`CheckedProgram`] (`CoreTree` + `TypeMap`):
//! 1. Registers all `struct` definitions and `fn` signatures across all modules.
//! 2. Resolves lexical scopes and variable shadowing into unique [`VarId`]s per function.
//! 3. Expands surface conveniences (`for i in a..b`, `+=`/`-=`/`*=`/`/=`, `x.method(...)`).
//! 4. Checks every expression, statement, return, and borrow target, populating `TypeMap`.
//!
//! # Real Rust Counterpart
//! Corresponds to `rustc_ast_lowering` (AST -> HIR) + `rustc_resolve` + `rustc_hir_typeck`.

use std::collections::HashMap;

use crate::diag::{Diagnostic, ErrorKind, SourceMap, Span};
use crate::frontend::ast::*;
use crate::sema::core_tree::*;

struct FnSig {
    params: Vec<Type>,
    return_type: Type,
    span: Span,
}

struct GlobalEnv {
    structs: Vec<CoreStruct>,
    struct_by_name: HashMap<String, StructId>,
    fn_sigs: Vec<FnSig>,
    fn_by_name: HashMap<String, FnId>,
}

/// Analyze an [`AstProgram`] and return the desugared, type-checked [`CheckedProgram`].
pub fn analyze(ast: &AstProgram, source_map: &SourceMap) -> Result<CheckedProgram, Diagnostic> {
    analyze_inner(ast).map_err(|d| d.attach_source_map(source_map))
}

fn analyze_inner(ast: &AstProgram) -> Result<CheckedProgram, Diagnostic> {
    let mut env = GlobalEnv {
        structs: Vec::new(),
        struct_by_name: HashMap::new(),
        fn_sigs: Vec::new(),
        fn_by_name: HashMap::new(),
    };

    // Pass 1a: Collect struct names first so fields can reference any struct in any order.
    let mut raw_structs: Vec<&StructDef> = Vec::new();
    let mut raw_fns: Vec<&FnDef> = Vec::new();
    for module in &ast.modules {
        for item in &module.items {
            match item {
                Item::Struct(s) => {
                    if let Some(&existing_id) = env.struct_by_name.get(&s.name) {
                        return Err(Diagnostic::new(
                            ErrorKind::Type,
                            format!("duplicate struct definition '{}'", s.name),
                            Some(s.span),
                        )
                        .with_code("E0301")
                        .with_secondary_label(
                            env.structs[existing_id.0 as usize].span,
                            "previously defined here",
                        ));
                    }
                    let id = StructId(env.structs.len() as u32);
                    env.struct_by_name.insert(s.name.clone(), id);
                    env.structs.push(CoreStruct {
                        id,
                        node_id: s.id,
                        name: s.name.clone(),
                        fields: Vec::new(),
                        span: s.span,
                    });
                    raw_structs.push(s);
                }
                Item::Function(f) => raw_fns.push(f),
            }
        }
    }

    let mut type_map = TypeMap::new();

    // Pass 1b: Resolve struct field types.
    for (idx, s) in raw_structs.iter().enumerate() {
        let mut seen_fields: HashMap<&str, Span> = HashMap::new();
        let mut fields = Vec::new();
        for f in &s.fields {
            if let Some(&prev_span) = seen_fields.get(f.name.as_str()) {
                return Err(Diagnostic::new(
                    ErrorKind::Type,
                    format!("duplicate field '{}' in struct '{}'", f.name, s.name),
                    Some(f.span),
                )
                .with_code("E0302")
                .with_secondary_label(prev_span, "field previously declared here"));
            }
            seen_fields.insert(&f.name, f.span);
            let ty = resolve_type(&f.ty, &env, &mut type_map)?;
            if ty.is_reference() {
                return Err(Diagnostic::new(
                    ErrorKind::Type,
                    format!(
                        "struct field '{}.{}' cannot hold a reference type '{}' (Escrow structs own their fields)",
                        s.name, f.name, ty
                    ),
                    Some(f.span),
                )
                .with_code("E0303")
                .with_note("Storing references inside structs requires explicit lifetime parameters ('a) in Rust."));
            }
            type_map.insert(f.id, ty.clone());
            fields.push((f.name.clone(), ty));
        }
        let sid = StructId(idx as u32);
        type_map.insert(s.id, Type::Struct(sid, s.name.clone()));
        env.structs[idx].fields = fields;
    }

    // Pass 1c: Register all function signatures.
    for f in &raw_fns {
        if BuiltinFn::from_name(&f.name).is_some() {
            return Err(Diagnostic::new(
                ErrorKind::Type,
                format!("cannot redefine built-in function '{}'", f.name),
                Some(f.span),
            )
            .with_code("E0304"));
        }
        if let Some(&existing_id) = env.fn_by_name.get(&f.name) {
            return Err(Diagnostic::new(
                ErrorKind::Type,
                format!("duplicate function definition '{}'", f.name),
                Some(f.span),
            )
            .with_code("E0304")
            .with_secondary_label(
                env.fn_sigs[existing_id.0 as usize].span,
                "previously defined here",
            ));
        }

        let mut param_tys = Vec::new();
        for p in &f.params {
            let ty = resolve_type(&p.ty, &env, &mut type_map)?;
            type_map.insert(p.id, ty.clone());
            param_tys.push(ty);
        }
        let ret_ty = match &f.return_type {
            Some(t) => resolve_type(t, &env, &mut type_map)?,
            None => Type::Void,
        };
        type_map.insert(f.id, ret_ty.clone());

        let id = FnId(env.fn_sigs.len() as u32);
        env.fn_by_name.insert(f.name.clone(), id);
        env.fn_sigs.push(FnSig {
            params: param_tys,
            return_type: ret_ty,
            span: f.span,
        });
    }

    let main_fn = *env.fn_by_name.get("main").ok_or_else(|| {
        Diagnostic::new(
            ErrorKind::Type,
            "program has no `main` function",
            None,
        )
        .with_code("E0305")
    })?;
    if !env.fn_sigs[main_fn.0 as usize].params.is_empty() {
        return Err(Diagnostic::new(
            ErrorKind::Type,
            "`main` function must take no parameters",
            Some(env.fn_sigs[main_fn.0 as usize].span),
        )
        .with_code("E0305"));
    }

    // Pass 2: Desugar & type-check every function body.
    let mut functions = Vec::new();
    for (idx, f) in raw_fns.iter().enumerate() {
        let fn_id = FnId(idx as u32);
        let core_fn = check_function(fn_id, f, &env, &mut type_map)?;
        functions.push(core_fn);
    }

    Ok(CheckedProgram {
        structs: env.structs,
        functions,
        main_fn,
        type_map,
    })
}

fn resolve_type(
    ty: &TypeExpr,
    env: &GlobalEnv,
    type_map: &mut TypeMap,
) -> Result<Type, Diagnostic> {
    let resolved = match &ty.kind {
        TypeExprKind::Int => Type::Int,
        TypeExprKind::Bool => Type::Bool,
        TypeExprKind::Void => Type::Void,
        TypeExprKind::String => Type::String,
        TypeExprKind::Buffer => Type::Buffer,
        TypeExprKind::Named(name) => {
            let sid = *env.struct_by_name.get(name).ok_or_else(|| {
                Diagnostic::new(
                    ErrorKind::Type,
                    format!("unknown type '{}'", name),
                    Some(ty.span),
                )
                .with_code("E0306")
            })?;
            Type::Struct(sid, name.clone())
        }
        TypeExprKind::View(inner) => {
            let inner_ty = resolve_type(inner, env, type_map)?;
            if inner_ty.is_reference() {
                return Err(Diagnostic::new(
                    ErrorKind::Type,
                    format!("nested reference type 'View<{}>' is not supported", inner_ty),
                    Some(ty.span),
                )
                .with_code("E0307"));
            }
            Type::View(Box::new(inner_ty))
        }
        TypeExprKind::Edit(inner) => {
            let inner_ty = resolve_type(inner, env, type_map)?;
            if inner_ty.is_reference() {
                return Err(Diagnostic::new(
                    ErrorKind::Type,
                    format!("nested reference type 'Edit<{}>' is not supported", inner_ty),
                    Some(ty.span),
                )
                .with_code("E0307"));
            }
            Type::Edit(Box::new(inner_ty))
        }
    };
    type_map.insert(ty.id, resolved.clone());
    Ok(resolved)
}

struct FnChecker<'a> {
    env: &'a GlobalEnv,
    type_map: &'a mut TypeMap,
    return_type: Type,
    locals: Vec<LocalDecl>,
    scopes: Vec<HashMap<String, VarId>>,
    loop_depth: usize,
    synth_counter: u32,
}

fn check_function(
    fn_id: FnId,
    f: &FnDef,
    env: &GlobalEnv,
    type_map: &mut TypeMap,
) -> Result<CoreFunction, Diagnostic> {
    let sig = &env.fn_sigs[fn_id.0 as usize];
    let mut checker = FnChecker {
        env,
        type_map,
        return_type: sig.return_type.clone(),
        locals: Vec::new(),
        scopes: vec![HashMap::new()],
        loop_depth: 0,
        synth_counter: 0,
    };

    let mut param_ids = Vec::new();
    for (p, ty) in f.params.iter().zip(sig.params.iter()) {
        if checker.scopes[0].contains_key(&p.name) {
            return Err(Diagnostic::new(
                ErrorKind::Type,
                format!("duplicate parameter '{}' in function '{}'", p.name, f.name),
                Some(p.span),
            )
            .with_code("E0308"));
        }
        let vid = checker.alloc_local(p.name.clone(), ty.clone(), p.span, true, false);
        checker.scopes[0].insert(p.name.clone(), vid);
        param_ids.push(vid);
    }

    let body = checker.check_block(&f.body)?;

    Ok(CoreFunction {
        id: fn_id,
        node_id: f.id,
        name: f.name.clone(),
        params: param_ids,
        return_type: sig.return_type.clone(),
        locals: checker.locals,
        body,
        span: f.span,
    })
}

impl<'a> FnChecker<'a> {
    fn alloc_local(
        &mut self,
        name: String,
        ty: Type,
        decl_span: Span,
        is_param: bool,
        is_synthetic: bool,
    ) -> VarId {
        let id = VarId(self.locals.len() as u32);
        self.locals.push(LocalDecl {
            id,
            name,
            ty,
            decl_span,
            is_param,
            is_synthetic,
        });
        id
    }

    fn fresh_synth_name(&mut self, prefix: &str) -> String {
        let n = self.synth_counter;
        self.synth_counter += 1;
        format!("__{}_{}", prefix, n)
    }

    fn lookup_var(&self, name: &str) -> Option<VarId> {
        for scope in self.scopes.iter().rev() {
            if let Some(&id) = scope.get(name) {
                return Some(id);
            }
        }
        None
    }

    fn var_type(&self, id: VarId) -> &Type {
        &self.locals[id.0 as usize].ty
    }

    fn check_block(&mut self, block: &Block) -> Result<CoreBlock, Diagnostic> {
        self.scopes.push(HashMap::new());
        let mut stmts = Vec::new();
        for stmt in &block.stmts {
            stmts.push(self.check_stmt(stmt)?);
        }
        self.scopes.pop();
        Ok(CoreBlock {
            stmts,
            span: block.span,
        })
    }

    fn check_stmt(&mut self, stmt: &Stmt) -> Result<CoreStmt, Diagnostic> {
        match &stmt.kind {
            StmtKind::Let {
                name,
                name_span,
                ty,
                init,
            } => {
                let annotated = match ty {
                    Some(t) => Some(resolve_type(t, self.env, self.type_map)?),
                    None => None,
                };
                let checked_init = match init {
                    Some(expr) => Some(self.check_expr(expr)?),
                    None => None,
                };

                let final_ty = match (annotated, &checked_init) {
                    (Some(ann), Some(expr)) => {
                        if ann != expr.ty {
                            return Err(Diagnostic::new(
                                ErrorKind::Type,
                                format!(
                                    "type mismatch in `let {}`: expected '{}', found '{}'",
                                    name, ann, expr.ty
                                ),
                                Some(expr.span),
                            )
                            .with_code("E0310"));
                        }
                        ann
                    }
                    (Some(ann), None) => ann,
                    (None, Some(expr)) => {
                        if expr.ty == Type::Void {
                            return Err(Diagnostic::new(
                                ErrorKind::Type,
                                format!("cannot bind variable '{}' to a `void` expression", name),
                                Some(expr.span),
                            )
                            .with_code("E0311"));
                        }
                        expr.ty.clone()
                    }
                    (None, None) => {
                        return Err(Diagnostic::new(
                            ErrorKind::Type,
                            format!(
                                "uninitialized variable '{}' requires an explicit type annotation",
                                name
                            ),
                            Some(*name_span),
                        )
                        .with_code("E0312"));
                    }
                };

                self.type_map.insert(stmt.id, final_ty.clone());
                let var = self.alloc_local(name.clone(), final_ty, *name_span, false, false);
                self.scopes.last_mut().unwrap().insert(name.clone(), var);

                Ok(CoreStmt {
                    kind: CoreStmtKind::Let {
                        var,
                        init: checked_init,
                    },
                    span: stmt.span,
                })
            }

            StmtKind::Assign { target, op, value } => {
                let rhs = self.check_expr(value)?;
                match target {
                    AssignTarget::Var(name, var_span) => {
                        let var = self.lookup_var(name).ok_or_else(|| {
                            Diagnostic::new(
                                ErrorKind::Type,
                                format!("cannot assign to undefined variable '{}'", name),
                                Some(*var_span),
                            )
                            .with_code("E0313")
                        })?;
                        let lhs_ty = self.var_type(var).clone();

                        // Desugar compound assignments (`x += e` -> `x = x + e`)
                        let final_rhs = self.desugar_assign_op(
                            op,
                            CoreExpr {
                                node_id: None,
                                ty: lhs_ty.clone(),
                                kind: CoreExprKind::Var(var),
                                span: *var_span,
                            },
                            rhs,
                            stmt.span,
                        )?;

                        if lhs_ty != final_rhs.ty {
                            return Err(Diagnostic::new(
                                ErrorKind::Type,
                                format!(
                                    "type mismatch in assignment to '{}': expected '{}', found '{}'",
                                    name, lhs_ty, final_rhs.ty
                                ),
                                Some(final_rhs.span),
                            )
                            .with_code("E0310"));
                        }
                        self.type_map.insert(stmt.id, lhs_ty);
                        Ok(CoreStmt {
                            kind: CoreStmtKind::AssignVar {
                                var,
                                value: final_rhs,
                            },
                            span: stmt.span,
                        })
                    }

                    AssignTarget::Field {
                        base,
                        field,
                        field_span,
                    } => {
                        let base_var = match &base.kind {
                            ExprKind::Var(name) => self.lookup_var(name).ok_or_else(|| {
                                Diagnostic::new(
                                    ErrorKind::Type,
                                    format!("undefined variable '{}'", name),
                                    Some(base.span),
                                )
                                .with_code("E0313")
                            })?,
                            _ => {
                                return Err(Diagnostic::new(
                                    ErrorKind::Type,
                                    "field assignment base must be a local variable",
                                    Some(base.span),
                                )
                                .with_code("E0314"));
                            }
                        };
                        let base_ty = self.var_type(base_var).clone();
                        let (struct_id, through_ref) = match &base_ty {
                            Type::Struct(sid, _) => (*sid, false),
                            Type::Edit(inner) => match inner.as_ref() {
                                Type::Struct(sid, _) => (*sid, true),
                                _ => {
                                    return Err(Diagnostic::new(
                                        ErrorKind::Type,
                                        format!("type '{}' has no field '{}'", base_ty, field),
                                        Some(*field_span),
                                    )
                                    .with_code("E0315"));
                                }
                            },
                            Type::View(_) => {
                                return Err(Diagnostic::new(
                                    ErrorKind::Type,
                                    format!(
                                        "cannot mutate field '{}' through shared reference '{}'",
                                        field, base_ty
                                    ),
                                    Some(*field_span),
                                )
                                .with_code("E0316")
                                .with_note("Shared references (`View<T>`) are read-only; use `edit(x)` for exclusive write access."));
                            }
                            _ => {
                                return Err(Diagnostic::new(
                                    ErrorKind::Type,
                                    format!("type '{}' has no field '{}'", base_ty, field),
                                    Some(*field_span),
                                )
                                .with_code("E0315"));
                            }
                        };

                        let field_ty = self
                            .find_field_type(struct_id, field, *field_span)?;

                        let final_rhs = self.desugar_assign_op(
                            op,
                            CoreExpr {
                                node_id: None,
                                ty: field_ty.clone(),
                                kind: CoreExprKind::FieldAccess {
                                    base: Box::new(CoreExpr {
                                        node_id: Some(base.id),
                                        ty: base_ty,
                                        kind: CoreExprKind::Var(base_var),
                                        span: base.span,
                                    }),
                                    field: field.clone(),
                                },
                                span: *field_span,
                            },
                            rhs,
                            stmt.span,
                        )?;

                        if field_ty != final_rhs.ty {
                            return Err(Diagnostic::new(
                                ErrorKind::Type,
                                format!(
                                    "type mismatch assigning field '{}': expected '{}', found '{}'",
                                    field, field_ty, final_rhs.ty
                                ),
                                Some(final_rhs.span),
                            )
                            .with_code("E0310"));
                        }

                        self.type_map.insert(stmt.id, field_ty);
                        Ok(CoreStmt {
                            kind: CoreStmtKind::AssignField {
                                base: base_var,
                                field: field.clone(),
                                value: final_rhs,
                                through_ref,
                            },
                            span: stmt.span,
                        })
                    }
                }
            }

            StmtKind::If {
                cond,
                then_block,
                else_block,
            } => {
                let cond = self.check_expr(cond)?;
                if cond.ty != Type::Bool {
                    return Err(Diagnostic::new(
                        ErrorKind::Type,
                        format!("`if` condition must be `bool`, found '{}'", cond.ty),
                        Some(cond.span),
                    )
                    .with_code("E0317"));
                }
                let then_block = self.check_block(then_block)?;
                let else_block = match else_block {
                    Some(eb) => Some(self.check_block(eb)?),
                    None => None,
                };
                Ok(CoreStmt {
                    kind: CoreStmtKind::If {
                        cond,
                        then_block,
                        else_block,
                    },
                    span: stmt.span,
                })
            }

            StmtKind::While { cond, body } => {
                let cond = self.check_expr(cond)?;
                if cond.ty != Type::Bool {
                    return Err(Diagnostic::new(
                        ErrorKind::Type,
                        format!("`while` condition must be `bool`, found '{}'", cond.ty),
                        Some(cond.span),
                    )
                    .with_code("E0317"));
                }
                self.loop_depth += 1;
                let body = self.check_block(body)?;
                self.loop_depth -= 1;
                Ok(CoreStmt {
                    kind: CoreStmtKind::While { cond, body },
                    span: stmt.span,
                })
            }

            // Desugar `for var in start..end { body }` into a `while` loop that
            // handles `continue` cleanly via a `__for_first` guard.
            StmtKind::For {
                var,
                var_span,
                start,
                end,
                body,
            } => {
                let start_expr = self.check_expr(start)?;
                let end_expr = self.check_expr(end)?;
                if start_expr.ty != Type::Int || end_expr.ty != Type::Int {
                    return Err(Diagnostic::new(
                        ErrorKind::Type,
                        format!(
                            "`for` range bounds must be `int`, found '{}' and '{}'",
                            start_expr.ty, end_expr.ty
                        ),
                        Some(stmt.span),
                    )
                    .with_code("E0318"));
                }

                self.scopes.push(HashMap::new());
                let iter_var = self.alloc_local(var.clone(), Type::Int, *var_span, false, false);
                self.scopes.last_mut().unwrap().insert(var.clone(), iter_var);

                let end_name = self.fresh_synth_name("for_end");
                let end_var = self.alloc_local(end_name, Type::Int, end_expr.span, false, true);

                let first_name = self.fresh_synth_name("for_first");
                let first_var = self.alloc_local(first_name, Type::Bool, stmt.span, false, true);

                self.loop_depth += 1;
                let user_body = self.check_block(body)?;
                self.loop_depth -= 1;
                self.scopes.pop();

                let span = stmt.span;
                let mut loop_stmts = Vec::new();
                // if __for_first { __for_first = false; } else { i = i + 1; }
                loop_stmts.push(CoreStmt {
                    kind: CoreStmtKind::If {
                        cond: CoreExpr {
                            node_id: None,
                            ty: Type::Bool,
                            kind: CoreExprKind::Var(first_var),
                            span,
                        },
                        then_block: CoreBlock {
                            stmts: vec![CoreStmt {
                                kind: CoreStmtKind::AssignVar {
                                    var: first_var,
                                    value: CoreExpr {
                                        node_id: None,
                                        ty: Type::Bool,
                                        kind: CoreExprKind::BoolLit(false),
                                        span,
                                    },
                                },
                                span,
                            }],
                            span,
                        },
                        else_block: Some(CoreBlock {
                            stmts: vec![CoreStmt {
                                kind: CoreStmtKind::AssignVar {
                                    var: iter_var,
                                    value: CoreExpr {
                                        node_id: None,
                                        ty: Type::Int,
                                        kind: CoreExprKind::Binary {
                                            op: BinOp::Add,
                                            lhs: Box::new(CoreExpr {
                                                node_id: None,
                                                ty: Type::Int,
                                                kind: CoreExprKind::Var(iter_var),
                                                span,
                                            }),
                                            rhs: Box::new(CoreExpr {
                                                node_id: None,
                                                ty: Type::Int,
                                                kind: CoreExprKind::IntLit(1),
                                                span,
                                            }),
                                        },
                                        span,
                                    },
                                },
                                span,
                            }],
                            span,
                        }),
                    },
                    span,
                });

                // if i >= __for_end { break; }
                loop_stmts.push(CoreStmt {
                    kind: CoreStmtKind::If {
                        cond: CoreExpr {
                            node_id: None,
                            ty: Type::Bool,
                            kind: CoreExprKind::Binary {
                                op: BinOp::Ge,
                                lhs: Box::new(CoreExpr {
                                    node_id: None,
                                    ty: Type::Int,
                                    kind: CoreExprKind::Var(iter_var),
                                    span,
                                }),
                                rhs: Box::new(CoreExpr {
                                    node_id: None,
                                    ty: Type::Int,
                                    kind: CoreExprKind::Var(end_var),
                                    span,
                                }),
                            },
                            span,
                        },
                        then_block: CoreBlock {
                            stmts: vec![CoreStmt {
                                kind: CoreStmtKind::Break,
                                span,
                            }],
                            span,
                        },
                        else_block: None,
                    },
                    span,
                });

                // Run user body inside its own block so per-iteration locals drop on each iteration!
                loop_stmts.push(CoreStmt {
                    kind: CoreStmtKind::Block(user_body),
                    span: body.span,
                });

                let outer_block = CoreBlock {
                    stmts: vec![
                        CoreStmt {
                            kind: CoreStmtKind::Let {
                                var: iter_var,
                                init: Some(start_expr),
                            },
                            span,
                        },
                        CoreStmt {
                            kind: CoreStmtKind::Let {
                                var: end_var,
                                init: Some(end_expr),
                            },
                            span,
                        },
                        CoreStmt {
                            kind: CoreStmtKind::Let {
                                var: first_var,
                                init: Some(CoreExpr {
                                    node_id: None,
                                    ty: Type::Bool,
                                    kind: CoreExprKind::BoolLit(true),
                                    span,
                                }),
                            },
                            span,
                        },
                        CoreStmt {
                            kind: CoreStmtKind::While {
                                cond: CoreExpr {
                                    node_id: None,
                                    ty: Type::Bool,
                                    kind: CoreExprKind::BoolLit(true),
                                    span,
                                },
                                body: CoreBlock {
                                    stmts: loop_stmts,
                                    span,
                                },
                            },
                            span,
                        },
                    ],
                    span,
                };

                Ok(CoreStmt {
                    kind: CoreStmtKind::Block(outer_block),
                    span,
                })
            }

            StmtKind::Return(opt_val) => {
                let checked = match opt_val {
                    Some(e) => Some(self.check_expr(e)?),
                    None => None,
                };
                match (&self.return_type, &checked) {
                    (Type::Void, None) => {}
                    (Type::Void, Some(e)) => {
                        return Err(Diagnostic::new(
                            ErrorKind::Type,
                            format!("cannot return value of type '{}' from `void` function", e.ty),
                            Some(e.span),
                        )
                        .with_code("E0319"));
                    }
                    (expected, None) => {
                        return Err(Diagnostic::new(
                            ErrorKind::Type,
                            format!("expected return value of type '{}'", expected),
                            Some(stmt.span),
                        )
                        .with_code("E0319"));
                    }
                    (expected, Some(e)) if expected != &e.ty => {
                        return Err(Diagnostic::new(
                            ErrorKind::Type,
                            format!(
                                "return type mismatch: expected '{}', found '{}'",
                                expected, e.ty
                            ),
                            Some(e.span),
                        )
                        .with_code("E0319"));
                    }
                    _ => {}
                }
                Ok(CoreStmt {
                    kind: CoreStmtKind::Return(checked),
                    span: stmt.span,
                })
            }

            StmtKind::Break => {
                if self.loop_depth == 0 {
                    return Err(Diagnostic::new(
                        ErrorKind::Type,
                        "`break` used outside of a loop",
                        Some(stmt.span),
                    )
                    .with_code("E0320"));
                }
                Ok(CoreStmt {
                    kind: CoreStmtKind::Break,
                    span: stmt.span,
                })
            }

            StmtKind::Continue => {
                if self.loop_depth == 0 {
                    return Err(Diagnostic::new(
                        ErrorKind::Type,
                        "`continue` used outside of a loop",
                        Some(stmt.span),
                    )
                    .with_code("E0320"));
                }
                Ok(CoreStmt {
                    kind: CoreStmtKind::Continue,
                    span: stmt.span,
                })
            }

            StmtKind::Block(b) => {
                let core_b = self.check_block(b)?;
                Ok(CoreStmt {
                    kind: CoreStmtKind::Block(core_b),
                    span: stmt.span,
                })
            }

            StmtKind::Expr(e) => {
                let core_e = self.check_expr(e)?;
                self.type_map.insert(stmt.id, core_e.ty.clone());
                Ok(CoreStmt {
                    kind: CoreStmtKind::Expr(core_e),
                    span: stmt.span,
                })
            }
        }
    }

    fn desugar_assign_op(
        &self,
        op: &AssignOp,
        lhs_read: CoreExpr,
        rhs: CoreExpr,
        span: Span,
    ) -> Result<CoreExpr, Diagnostic> {
        let bin_op = match op {
            AssignOp::Assign => return Ok(rhs),
            AssignOp::AddAssign => BinOp::Add,
            AssignOp::SubAssign => BinOp::Sub,
            AssignOp::MulAssign => BinOp::Mul,
            AssignOp::DivAssign => BinOp::Div,
        };
        if lhs_read.ty != Type::Int || rhs.ty != Type::Int {
            return Err(Diagnostic::new(
                ErrorKind::Type,
                format!(
                    "compound arithmetic assignment requires `int` operands, found '{}' and '{}'",
                    lhs_read.ty, rhs.ty
                ),
                Some(span),
            )
            .with_code("E0321"));
        }
        Ok(CoreExpr {
            node_id: None,
            ty: Type::Int,
            kind: CoreExprKind::Binary {
                op: bin_op,
                lhs: Box::new(lhs_read),
                rhs: Box::new(rhs),
            },
            span,
        })
    }

    fn find_field_type(
        &self,
        struct_id: StructId,
        field: &str,
        span: Span,
    ) -> Result<Type, Diagnostic> {
        let s = &self.env.structs[struct_id.0 as usize];
        for (fname, fty) in &s.fields {
            if fname == field {
                return Ok(fty.clone());
            }
        }
        Err(Diagnostic::new(
            ErrorKind::Type,
            format!("struct '{}' has no field '{}'", s.name, field),
            Some(span),
        )
        .with_code("E0315"))
    }

    fn check_expr(&mut self, expr: &Expr) -> Result<CoreExpr, Diagnostic> {
        let result = match &expr.kind {
            ExprKind::IntLit(v) => CoreExpr {
                node_id: Some(expr.id),
                ty: Type::Int,
                kind: CoreExprKind::IntLit(*v),
                span: expr.span,
            },
            ExprKind::BoolLit(v) => CoreExpr {
                node_id: Some(expr.id),
                ty: Type::Bool,
                kind: CoreExprKind::BoolLit(*v),
                span: expr.span,
            },
            ExprKind::StringLit(s) => CoreExpr {
                node_id: Some(expr.id),
                ty: Type::String,
                kind: CoreExprKind::StringLit(s.clone()),
                span: expr.span,
            },
            ExprKind::Var(name) => {
                let var = self.lookup_var(name).ok_or_else(|| {
                    Diagnostic::new(
                        ErrorKind::Type,
                        format!("undefined variable '{}'", name),
                        Some(expr.span),
                    )
                    .with_code("E0313")
                })?;
                CoreExpr {
                    node_id: Some(expr.id),
                    ty: self.var_type(var).clone(),
                    kind: CoreExprKind::Var(var),
                    span: expr.span,
                }
            }
            ExprKind::Unary { op, expr: inner } => {
                let inner_c = self.check_expr(inner)?;
                let ty = match op {
                    UnaryOp::Neg => {
                        if inner_c.ty != Type::Int {
                            return Err(Diagnostic::new(
                                ErrorKind::Type,
                                format!("unary `-` expects `int`, found '{}'", inner_c.ty),
                                Some(inner_c.span),
                            )
                            .with_code("E0322"));
                        }
                        Type::Int
                    }
                    UnaryOp::Not => {
                        if inner_c.ty != Type::Bool {
                            return Err(Diagnostic::new(
                                ErrorKind::Type,
                                format!("unary `!` expects `bool`, found '{}'", inner_c.ty),
                                Some(inner_c.span),
                            )
                            .with_code("E0322"));
                        }
                        Type::Bool
                    }
                };
                CoreExpr {
                    node_id: Some(expr.id),
                    ty,
                    kind: CoreExprKind::Unary {
                        op: *op,
                        expr: Box::new(inner_c),
                    },
                    span: expr.span,
                }
            }
            ExprKind::Binary { op, lhs, rhs } => {
                let lhs_c = self.check_expr(lhs)?;
                let rhs_c = self.check_expr(rhs)?;
                let ty = match op {
                    BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod => {
                        if lhs_c.ty != Type::Int || rhs_c.ty != Type::Int {
                            return Err(Diagnostic::new(
                                ErrorKind::Type,
                                format!(
                                    "arithmetic operator {:?} requires `int` operands, found '{}' and '{}'",
                                    op, lhs_c.ty, rhs_c.ty
                                ),
                                Some(expr.span),
                            )
                            .with_code("E0323"));
                        }
                        Type::Int
                    }
                    BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        if lhs_c.ty != Type::Int || rhs_c.ty != Type::Int {
                            return Err(Diagnostic::new(
                                ErrorKind::Type,
                                format!(
                                    "comparison {:?} requires `int` operands, found '{}' and '{}'",
                                    op, lhs_c.ty, rhs_c.ty
                                ),
                                Some(expr.span),
                            )
                            .with_code("E0323"));
                        }
                        Type::Bool
                    }
                    BinOp::Eq | BinOp::Ne => {
                        if lhs_c.ty != rhs_c.ty
                            || !matches!(lhs_c.ty, Type::Int | Type::Bool | Type::String)
                        {
                            return Err(Diagnostic::new(
                                ErrorKind::Type,
                                format!(
                                    "equality {:?} requires matching `int`, `bool`, or `string` operands, found '{}' and '{}'",
                                    op, lhs_c.ty, rhs_c.ty
                                ),
                                Some(expr.span),
                            )
                            .with_code("E0323"));
                        }
                        Type::Bool
                    }
                    BinOp::And | BinOp::Or => {
                        if lhs_c.ty != Type::Bool || rhs_c.ty != Type::Bool {
                            return Err(Diagnostic::new(
                                ErrorKind::Type,
                                format!(
                                    "logical operator {:?} requires `bool` operands, found '{}' and '{}'",
                                    op, lhs_c.ty, rhs_c.ty
                                ),
                                Some(expr.span),
                            )
                            .with_code("E0323"));
                        }
                        Type::Bool
                    }
                };
                CoreExpr {
                    node_id: Some(expr.id),
                    ty,
                    kind: CoreExprKind::Binary {
                        op: *op,
                        lhs: Box::new(lhs_c),
                        rhs: Box::new(rhs_c),
                    },
                    span: expr.span,
                }
            }
            ExprKind::Call { callee, args } => self.check_call(expr.id, callee, args, expr.span)?,
            // Desugar `receiver.method(a, b)` -> `method(receiver, a, b)`
            ExprKind::MethodCall {
                receiver,
                method,
                args,
            } => {
                let mut desugared_args = Vec::with_capacity(args.len() + 1);
                desugared_args.push((**receiver).clone());
                desugared_args.extend(args.iter().cloned());
                self.check_call(expr.id, method, &desugared_args, expr.span)?
            }
            ExprKind::StructLit { name, fields } => {
                let sid = *self.env.struct_by_name.get(name).ok_or_else(|| {
                    Diagnostic::new(
                        ErrorKind::Type,
                        format!("unknown struct '{}'", name),
                        Some(expr.span),
                    )
                    .with_code("E0306")
                })?;
                let sdef = &self.env.structs[sid.0 as usize];
                let mut provided: HashMap<String, CoreExpr> = HashMap::new();
                for (fname, fval, fspan) in fields {
                    if provided.contains_key(fname) {
                        return Err(Diagnostic::new(
                            ErrorKind::Type,
                            format!("duplicate field '{}' in '{}' literal", fname, name),
                            Some(*fspan),
                        )
                        .with_code("E0324"));
                    }
                    let expected_ty = self.find_field_type(sid, fname, *fspan)?;
                    let checked_val = self.check_expr(fval)?;
                    if checked_val.ty != expected_ty {
                        return Err(Diagnostic::new(
                            ErrorKind::Type,
                            format!(
                                "field '{}.{}' expects '{}', found '{}'",
                                name, fname, expected_ty, checked_val.ty
                            ),
                            Some(checked_val.span),
                        )
                        .with_code("E0310"));
                    }
                    provided.insert(fname.clone(), checked_val);
                }

                let mut ordered_fields = Vec::new();
                for (fname, _) in &sdef.fields {
                    let val = provided.remove(fname).ok_or_else(|| {
                        Diagnostic::new(
                            ErrorKind::Type,
                            format!("missing field '{}' in '{}' literal", fname, name),
                            Some(expr.span),
                        )
                        .with_code("E0325")
                    })?;
                    ordered_fields.push((fname.clone(), val));
                }

                CoreExpr {
                    node_id: Some(expr.id),
                    ty: Type::Struct(sid, name.clone()),
                    kind: CoreExprKind::StructLit {
                        struct_id: sid,
                        fields: ordered_fields,
                    },
                    span: expr.span,
                }
            }
            ExprKind::FieldAccess { base, field } => {
                let base_c = self.check_expr(base)?;
                let (sid, is_borrowed) = match &base_c.ty {
                    Type::Struct(sid, _) => (*sid, false),
                    Type::View(inner) | Type::Edit(inner) => match inner.as_ref() {
                        Type::Struct(sid, _) => (*sid, true),
                        _ => {
                            return Err(Diagnostic::new(
                                ErrorKind::Type,
                                format!("type '{}' has no field '{}'", base_c.ty, field),
                                Some(expr.span),
                            )
                            .with_code("E0315"));
                        }
                    },
                    _ => {
                        return Err(Diagnostic::new(
                            ErrorKind::Type,
                            format!("type '{}' has no field '{}'", base_c.ty, field),
                            Some(expr.span),
                        )
                        .with_code("E0315"));
                    }
                };
                let field_ty = self.find_field_type(sid, field, expr.span)?;
                if !field_ty.is_copyable() {
                    let msg = if is_borrowed {
                        format!(
                            "cannot move non-copyable field '{}' (type '{}') out of a borrowed struct",
                            field, field_ty
                        )
                    } else {
                        format!(
                            "cannot move non-copyable field '{}' (type '{}') out of struct (partial struct moves are not supported)",
                            field, field_ty
                        )
                    };
                    return Err(Diagnostic::new(ErrorKind::Type, msg, Some(expr.span))
                        .with_code("E0326")
                        .with_note(
                            "Escrow tracks ownership at whole-variable granularity; real Rust allows partial moves via MIR projections (and rejects moves out of references with E0507).",
                        ));
                }
                CoreExpr {
                    node_id: Some(expr.id),
                    ty: field_ty,
                    kind: CoreExprKind::FieldAccess {
                        base: Box::new(base_c),
                        field: field.clone(),
                    },
                    span: expr.span,
                }
            }
            ExprKind::BorrowRead(inner) => {
                let target = self.check_borrow_target(inner, "view")?;
                let inner_ty = self.var_type(target).clone();
                if inner_ty.is_reference() {
                    return Err(Diagnostic::new(
                        ErrorKind::Type,
                        format!("cannot create `view(...)` of reference type '{}'", inner_ty),
                        Some(expr.span),
                    )
                    .with_code("E0327")
                    .with_note("Shared references (`View<T>`) are copyable: bind `let r2 = r1;` directly."));
                }
                CoreExpr {
                    node_id: Some(expr.id),
                    ty: Type::View(Box::new(inner_ty)),
                    kind: CoreExprKind::BorrowRead(target),
                    span: expr.span,
                }
            }
            ExprKind::BorrowWrite(inner) => {
                let target = self.check_borrow_target(inner, "edit")?;
                let inner_ty = self.var_type(target).clone();
                if inner_ty.is_reference() {
                    return Err(Diagnostic::new(
                        ErrorKind::Type,
                        format!("cannot create `edit(...)` of reference type '{}'", inner_ty),
                        Some(expr.span),
                    )
                    .with_code("E0327"));
                }
                CoreExpr {
                    node_id: Some(expr.id),
                    ty: Type::Edit(Box::new(inner_ty)),
                    kind: CoreExprKind::BorrowWrite(target),
                    span: expr.span,
                }
            }
        };

        self.type_map.insert(expr.id, result.ty.clone());
        Ok(result)
    }

    fn check_borrow_target(&self, inner: &Expr, kind: &str) -> Result<VarId, Diagnostic> {
        match &inner.kind {
            ExprKind::Var(name) => self.lookup_var(name).ok_or_else(|| {
                Diagnostic::new(
                    ErrorKind::Type,
                    format!("cannot `{}` undefined variable '{}'", kind, name),
                    Some(inner.span),
                )
                .with_code("E0313")
            }),
            _ => Err(Diagnostic::new(
                ErrorKind::Type,
                format!("`{}(...)` requires a local variable as its target", kind),
                Some(inner.span),
            )
            .with_code("E0328")
            .with_note("Bind the value to a `let` variable first so its owner has a concrete lifetime.")),
        }
    }

    fn check_call(
        &mut self,
        node_id: NodeId,
        callee_name: &str,
        args: &[Expr],
        span: Span,
    ) -> Result<CoreExpr, Diagnostic> {
        let mut checked_args = Vec::with_capacity(args.len());
        for a in args {
            checked_args.push(self.check_expr(a)?);
        }

        if let Some(builtin) = BuiltinFn::from_name(callee_name) {
            let ret_ty = self.check_builtin_call(builtin, &checked_args, span)?;
            return Ok(CoreExpr {
                node_id: Some(node_id),
                ty: ret_ty,
                kind: CoreExprKind::Call {
                    callee: Callee::Builtin(builtin),
                    args: checked_args,
                },
                span,
            });
        }

        let fn_id = *self.env.fn_by_name.get(callee_name).ok_or_else(|| {
            Diagnostic::new(
                ErrorKind::Type,
                format!("unknown function '{}'", callee_name),
                Some(span),
            )
            .with_code("E0329")
        })?;

        let sig = &self.env.fn_sigs[fn_id.0 as usize];
        if checked_args.len() != sig.params.len() {
            return Err(Diagnostic::new(
                ErrorKind::Type,
                format!(
                    "function '{}' expects {} argument(s), found {}",
                    callee_name,
                    sig.params.len(),
                    checked_args.len()
                ),
                Some(span),
            )
            .with_code("E0330"));
        }

        for (i, (arg, expected)) in checked_args.iter().zip(sig.params.iter()).enumerate() {
            if &arg.ty != expected {
                return Err(Diagnostic::new(
                    ErrorKind::Type,
                    format!(
                        "argument {} of '{}' expects '{}', found '{}'",
                        i + 1,
                        callee_name,
                        expected,
                        arg.ty
                    ),
                    Some(arg.span),
                )
                .with_code("E0310"));
            }
        }

        Ok(CoreExpr {
            node_id: Some(node_id),
            ty: sig.return_type.clone(),
            kind: CoreExprKind::Call {
                callee: Callee::User(fn_id),
                args: checked_args,
            },
            span,
        })
    }

    fn check_builtin_call(
        &self,
        builtin: BuiltinFn,
        args: &[CoreExpr],
        span: Span,
    ) -> Result<Type, Diagnostic> {
        match builtin {
            BuiltinFn::CreateBuffer => {
                if args.len() != 1 || args[0].ty != Type::Int {
                    return Err(Diagnostic::new(
                        ErrorKind::Type,
                        "`create_buffer` expects 1 argument of type `int`",
                        Some(span),
                    )
                    .with_code("E0331"));
                }
                Ok(Type::Buffer)
            }
            BuiltinFn::Print => {
                if args.len() != 1 || args[0].ty == Type::Void {
                    return Err(Diagnostic::new(
                        ErrorKind::Type,
                        "`print` expects 1 non-void argument",
                        Some(span),
                    )
                    .with_code("E0331"));
                }
                Ok(Type::Void)
            }
            BuiltinFn::Write => {
                if args.len() != 2
                    || args[0].ty != Type::Edit(Box::new(Type::Buffer))
                    || args[1].ty != Type::String
                {
                    return Err(Diagnostic::new(
                        ErrorKind::Type,
                        format!(
                            "`write` expects `(Edit<Buffer>, string)`, found `({})`",
                            args.iter()
                                .map(|a| a.ty.to_string())
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                        Some(span),
                    )
                    .with_code("E0331")
                    .with_note("Create an exclusive borrow with `let w = edit(buf);` before calling `write(w, \"...\")`."));
                }
                Ok(Type::Void)
            }
            BuiltinFn::Set => {
                if args.len() != 2 {
                    return Err(Diagnostic::new(
                        ErrorKind::Type,
                        "`set` expects `(Edit<T>, T)`",
                        Some(span),
                    )
                    .with_code("E0331"));
                }
                match &args[0].ty {
                    Type::Edit(inner) if inner.as_ref() == &args[1].ty => Ok(Type::Void),
                    _ => Err(Diagnostic::new(
                        ErrorKind::Type,
                        format!(
                            "`set` expects `(Edit<T>, T)`, found `({}, {})`",
                            args[0].ty, args[1].ty
                        ),
                        Some(span),
                    )
                    .with_code("E0331")),
                }
            }
            BuiltinFn::Read => {
                if args.len() != 1 {
                    return Err(Diagnostic::new(
                        ErrorKind::Type,
                        "`read` expects 1 argument of type `View<T>` or `Edit<T>`",
                        Some(span),
                    )
                    .with_code("E0331"));
                }
                match &args[0].ty {
                    Type::View(inner) | Type::Edit(inner) if inner.is_copyable() => {
                        Ok(inner.as_ref().clone())
                    }
                    Type::View(inner) | Type::Edit(inner) => Err(Diagnostic::new(
                        ErrorKind::Type,
                        format!(
                            "cannot `read` non-copyable type '{}' out of a reference",
                            inner
                        ),
                        Some(span),
                    )
                    .with_code("E0331")),
                    other => Err(Diagnostic::new(
                        ErrorKind::Type,
                        format!("`read` expects `View<T>` or `Edit<T>`, found '{}'", other),
                        Some(span),
                    )
                    .with_code("E0331")),
                }
            }
            BuiltinFn::Len => {
                if args.len() != 1 {
                    return Err(Diagnostic::new(
                        ErrorKind::Type,
                        "`len` expects 1 argument",
                        Some(span),
                    )
                    .with_code("E0331"));
                }
                let ok = match &args[0].ty {
                    Type::Buffer | Type::String => true,
                    Type::View(inner) | Type::Edit(inner) => {
                        matches!(inner.as_ref(), Type::Buffer | Type::String)
                    }
                    _ => false,
                };
                if !ok {
                    return Err(Diagnostic::new(
                        ErrorKind::Type,
                        format!(
                            "`len` expects `Buffer`, `string`, or a reference to one, found '{}'",
                            args[0].ty
                        ),
                        Some(span),
                    )
                    .with_code("E0331"));
                }
                Ok(Type::Int)
            }
            BuiltinFn::Assert => {
                if args.len() != 1 || args[0].ty != Type::Bool {
                    return Err(Diagnostic::new(
                        ErrorKind::Type,
                        "`assert` expects 1 argument of type `bool`",
                        Some(span),
                    )
                    .with_code("E0331"));
                }
                Ok(Type::Void)
            }
        }
    }
}
