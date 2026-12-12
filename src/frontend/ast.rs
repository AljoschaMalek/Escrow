//! Stage 1b: Immutable Abstract Syntax Tree (AST).
//! Every node carries a unique `NodeId(u32)` so later passes can store info in side tables.
//! Active from: Slice 1.

use crate::diag::Span;

/// Unique identifier for every syntax node in the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId(pub u32);

/// Root of a parsed Escrow program.
#[derive(Debug, Clone)]
pub struct AstProgram {
    // PSEUDOCODE:
    //   functions: Vec<FnDecl>
    //   (Later: modules / imports, struct declarations)
}

// PSEUDOCODE — Slice 1 AST shapes to add:
//
// struct FnDecl {
//     id: NodeId,
//     name: String,
//     params: Vec<Param>,          // (name, type_annotation)
//     return_type: Option<TypeRef>,
//     body: Block,
//     span: Span,
// }
//
// struct Block { id: NodeId, stmts: Vec<Stmt>, span: Span }
//
// enum Stmt {
//     Let { id: NodeId, name: String, ty: Option<TypeRef>, value: Expr, span: Span },
//     Assign { id: NodeId, target: String, value: Expr, span: Span },
//     If { id: NodeId, cond: Expr, then_branch: Block, else_branch: Option<Block>, span: Span },
//     While { id: NodeId, cond: Expr, body: Block, span: Span },
//     Return { id: NodeId, value: Option<Expr>, span: Span },
//     ExprStmt { id: NodeId, expr: Expr, span: Span },
// }
//
// enum Expr {
//     IntLit { id: NodeId, value: i64, span: Span },
//     BoolLit { id: NodeId, value: bool, span: Span },
//     StrLit { id: NodeId, value: String, span: Span },      // Slice 2
//     Var { id: NodeId, name: String, span: Span },
//     Unary { id: NodeId, op: UnaryOp, operand: Box<Expr>, span: Span },
//     Binary { id: NodeId, op: BinaryOp, lhs: Box<Expr>, rhs: Box<Expr>, span: Span },
//     Call { id: NodeId, callee: String, args: Vec<Expr>, span: Span },
// }

#[allow(dead_code)]
fn _keep_span_imported(_: Span) {}
