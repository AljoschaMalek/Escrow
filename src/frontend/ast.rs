//! Stage 1b — Immutable Abstract Syntax Tree (AST).
//!
//! Every syntax node carries a unique [`NodeId`] (`u32`) and a source [`Span`].
//! The AST is never mutated after parsing; later compiler passes store derived
//! facts (types, resolutions, CFG lowering) in separate side tables keyed by ID.
//!
//! # Real Rust Counterpart
//! Corresponds to `rustc_ast::ast` (with `NodeId`).

use crate::diag::{FileId, Span};

/// Unique integer ID assigned to every syntax node in an [`AstProgram`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(pub u32);

/// Allocates monotonically increasing [`NodeId`]s across all modules of a program.
#[derive(Debug, Default)]
pub struct NodeIdGen {
    next: u32,
}

impl NodeIdGen {
    pub fn next_id(&mut self) -> NodeId {
        let id = NodeId(self.next);
        self.next += 1;
        id
    }
}

/// Complete parsed program: root module plus transitively imported modules in topological order.
#[derive(Debug, Clone)]
pub struct AstProgram {
    pub modules: Vec<AstModule>,
}

/// A single source file / module.
#[derive(Debug, Clone)]
pub struct AstModule {
    pub id: NodeId,
    pub name: String,
    pub file: FileId,
    pub imports: Vec<ImportDecl>,
    pub items: Vec<Item>,
}

/// `import foo;` or `import "path/to/foo.esc";`
#[derive(Debug, Clone)]
pub struct ImportDecl {
    pub id: NodeId,
    pub path: String,
    pub span: Span,
}

/// Top-level declaration inside a module.
#[derive(Debug, Clone)]
pub enum Item {
    Struct(StructDef),
    Function(FnDef),
}

/// `struct Point { x: int, y: int }`
#[derive(Debug, Clone)]
pub struct StructDef {
    pub id: NodeId,
    pub name: String,
    pub fields: Vec<FieldDef>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct FieldDef {
    pub id: NodeId,
    pub name: String,
    pub ty: TypeExpr,
    pub span: Span,
}

/// `fn name(a: int, b: Buffer) -> int { ... }`
#[derive(Debug, Clone)]
pub struct FnDef {
    pub id: NodeId,
    pub name: String,
    pub params: Vec<Param>,
    pub return_type: Option<TypeExpr>,
    pub body: Block,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct Param {
    pub id: NodeId,
    pub name: String,
    pub ty: TypeExpr,
    pub span: Span,
}

/// Surface type syntax.
#[derive(Debug, Clone)]
pub struct TypeExpr {
    pub id: NodeId,
    pub kind: TypeExprKind,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum TypeExprKind {
    Int,
    Bool,
    Void,
    String,
    Buffer,
    Named(String),
    View(Box<TypeExpr>),
    Edit(Box<TypeExpr>),
}

/// Lexical block `{ stmt1; stmt2; ... }`.
#[derive(Debug, Clone)]
pub struct Block {
    pub id: NodeId,
    pub stmts: Vec<Stmt>,
    pub span: Span,
}

/// Statements in the surface language (before desugaring).
#[derive(Debug, Clone)]
pub struct Stmt {
    pub id: NodeId,
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum AssignOp {
    Assign,
    AddAssign,
    SubAssign,
    MulAssign,
    DivAssign,
}

#[derive(Debug, Clone)]
pub enum AssignTarget {
    Var(String, Span),
    Field {
        base: Box<Expr>,
        field: String,
        field_span: Span,
    },
}

#[derive(Debug, Clone)]
pub enum StmtKind {
    Let {
        name: String,
        name_span: Span,
        ty: Option<TypeExpr>,
        init: Option<Expr>,
    },
    Assign {
        target: AssignTarget,
        op: AssignOp,
        value: Expr,
    },
    If {
        cond: Expr,
        then_block: Block,
        else_block: Option<Block>,
    },
    While {
        cond: Expr,
        body: Block,
    },
    /// Sugar: `for i in start..end { body }`, lowered in Stage 2 to a `while` loop.
    For {
        var: String,
        var_span: Span,
        start: Expr,
        end: Expr,
        body: Block,
    },
    Return(Option<Expr>),
    Break,
    Continue,
    Block(Block),
    Expr(Expr),
}

/// Expressions in the surface language.
#[derive(Debug, Clone)]
pub struct Expr {
    pub id: NodeId,
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Debug, Clone)]
pub enum ExprKind {
    IntLit(i64),
    BoolLit(bool),
    StringLit(String),
    Var(String),
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Binary {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Call {
        callee: String,
        args: Vec<Expr>,
    },
    /// Sugar: `receiver.method(args...)`, lowered in Stage 2 to `method(receiver, args...)`.
    MethodCall {
        receiver: Box<Expr>,
        method: String,
        args: Vec<Expr>,
    },
    StructLit {
        name: String,
        fields: Vec<(String, Expr, Span)>,
    },
    FieldAccess {
        base: Box<Expr>,
        field: String,
    },
    /// `view(x)` — creates a shared borrow `View<T>`.
    BorrowRead(Box<Expr>),
    /// `edit(x)` — creates an exclusive borrow `Edit<T>`.
    BorrowWrite(Box<Expr>),
}
