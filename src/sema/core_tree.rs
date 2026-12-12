//! Stage 2a — Desugared CoreTree, Type System, and Side Tables.
//!
//! `CoreTree` is the simplified, name-resolved, type-checked intermediate tree produced
//! from the immutable [`AstProgram`](crate::frontend::ast::AstProgram). Surface sugar
//! (`for` loops, `+=` compound assignments, `x.method(...)`) is already expanded away.
//!
//! # Real Rust Counterpart
//! Corresponds to `rustc_hir` (HIR) + `rustc_middle::ty` (`Ty`, `TypeckResults`, `Copy` trait).

use std::collections::BTreeMap;
use std::fmt;

use crate::diag::Span;
use crate::frontend::ast::{BinOp, NodeId, UnaryOp};

/// Unique ID for a user-defined struct.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StructId(pub u32);

/// Unique ID for a user-defined function.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FnId(pub u32);

/// Unique ID for a local variable or parameter within a single function.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VarId(pub u32);

/// Resolved Escrow types.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    Int,
    Bool,
    Void,
    String,
    Buffer,
    Struct(StructId, String),
    View(Box<Type>),
    Edit(Box<Type>),
}

impl Type {
    /// Whether assigning or passing this type duplicates the value instead of transferring ownership.
    ///
    /// - Primitives (`int`, `bool`, `void`) and shared references (`View<T>`) are copyable.
    /// - Heap-backed values (`string`, `Buffer`, `struct`) and exclusive references (`Edit<T>`) move.
    pub fn is_copyable(&self) -> bool {
        matches!(self, Type::Int | Type::Bool | Type::Void | Type::View(_))
    }

    /// Whether values of this type own a heap allocation that requires deterministic `Free` on drop.
    pub fn needs_drop(&self) -> bool {
        matches!(self, Type::String | Type::Buffer | Type::Struct(_, _))
    }

    /// Whether this type is a reference (`View<T>` or `Edit<T>`).
    pub fn is_reference(&self) -> bool {
        matches!(self, Type::View(_) | Type::Edit(_))
    }

    /// If this is `View<T>` or `Edit<T>`, return `&T`.
    pub fn deref_type(&self) -> Option<&Type> {
        match self {
            Type::View(inner) | Type::Edit(inner) => Some(inner),
            _ => None,
        }
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Type::Int => write!(f, "int"),
            Type::Bool => write!(f, "bool"),
            Type::Void => write!(f, "void"),
            Type::String => write!(f, "string"),
            Type::Buffer => write!(f, "Buffer"),
            Type::Struct(_, name) => write!(f, "{}", name),
            Type::View(inner) => write!(f, "View<{}>", inner),
            Type::Edit(inner) => write!(f, "Edit<{}>", inner),
        }
    }
}

/// Built-in runtime operations known to the compiler.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuiltinFn {
    /// `create_buffer(capacity: int) -> Buffer`
    CreateBuffer,
    /// `print(x: Any) -> void` (non-consuming read/inspect)
    Print,
    /// `write(w: Edit<Buffer>, data: string) -> void` (mutates through `Edit<Buffer>`)
    Write,
    /// `set(w: Edit<T>, value: T) -> void` (mutates any target through `Edit<T>`)
    Set,
    /// `read(r: View<T>) -> T` (reads copyable value through `View<T>`)
    Read,
    /// `len(x: Buffer | View<Buffer> | Edit<Buffer> | string | View<string> | Edit<string>) -> int`
    Len,
    /// `assert(cond: bool) -> void`
    Assert,
}

impl BuiltinFn {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "create_buffer" => Some(BuiltinFn::CreateBuffer),
            "print" => Some(BuiltinFn::Print),
            "write" => Some(BuiltinFn::Write),
            "set" => Some(BuiltinFn::Set),
            "read" => Some(BuiltinFn::Read),
            "len" => Some(BuiltinFn::Len),
            "assert" => Some(BuiltinFn::Assert),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            BuiltinFn::CreateBuffer => "create_buffer",
            BuiltinFn::Print => "print",
            BuiltinFn::Write => "write",
            BuiltinFn::Set => "set",
            BuiltinFn::Read => "read",
            BuiltinFn::Len => "len",
            BuiltinFn::Assert => "assert",
        }
    }
}

/// Call target in `CoreTree` and CFG.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Callee {
    User(FnId),
    Builtin(BuiltinFn),
}

/// Resolved struct definition.
#[derive(Debug, Clone)]
pub struct CoreStruct {
    pub id: StructId,
    pub node_id: NodeId,
    pub name: String,
    pub fields: Vec<(String, Type)>,
    pub span: Span,
}

/// Metadata for a single local variable or parameter in a [`CoreFunction`].
#[derive(Debug, Clone)]
pub struct LocalDecl {
    pub id: VarId,
    pub name: String,
    pub ty: Type,
    pub decl_span: Span,
    pub is_param: bool,
    pub is_synthetic: bool,
}

/// Resolved, desugared function.
#[derive(Debug, Clone)]
pub struct CoreFunction {
    pub id: FnId,
    pub node_id: NodeId,
    pub name: String,
    pub params: Vec<VarId>,
    pub return_type: Type,
    pub locals: Vec<LocalDecl>,
    pub body: CoreBlock,
    pub span: Span,
}

/// Block of desugared statements.
#[derive(Debug, Clone)]
pub struct CoreBlock {
    pub stmts: Vec<CoreStmt>,
    pub span: Span,
}

/// Desugared statement (no `for`, no `+=`, no method sugar).
#[derive(Debug, Clone)]
pub struct CoreStmt {
    pub kind: CoreStmtKind,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum CoreStmtKind {
    /// Declare local `var` in the current lexical scope, optionally initializing it.
    Let {
        var: VarId,
        init: Option<CoreExpr>,
    },
    /// Direct assignment to a local variable (`x = value`).
    AssignVar {
        var: VarId,
        value: CoreExpr,
    },
    /// Assignment to a field of a struct variable (`s.field = value`, or `w.field = value` through `Edit<S>`).
    AssignField {
        base: VarId,
        field: String,
        value: CoreExpr,
        through_ref: bool,
    },
    If {
        cond: CoreExpr,
        then_block: CoreBlock,
        else_block: Option<CoreBlock>,
    },
    While {
        cond: CoreExpr,
        body: CoreBlock,
    },
    Return(Option<CoreExpr>),
    Break,
    Continue,
    Block(CoreBlock),
    Expr(CoreExpr),
}

/// Desugared, typed expression.
#[derive(Debug, Clone)]
pub struct CoreExpr {
    pub node_id: Option<NodeId>,
    pub ty: Type,
    pub kind: CoreExprKind,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum CoreExprKind {
    IntLit(i64),
    BoolLit(bool),
    StringLit(String),
    Var(VarId),
    Unary {
        op: UnaryOp,
        expr: Box<CoreExpr>,
    },
    Binary {
        op: BinOp,
        lhs: Box<CoreExpr>,
        rhs: Box<CoreExpr>,
    },
    Call {
        callee: Callee,
        args: Vec<CoreExpr>,
    },
    StructLit {
        struct_id: StructId,
        fields: Vec<(String, CoreExpr)>,
    },
    FieldAccess {
        base: Box<CoreExpr>,
        field: String,
    },
    /// `view(var)` — shared borrow of local `var`.
    BorrowRead(VarId),
    /// `edit(var)` — exclusive borrow of local `var`.
    BorrowWrite(VarId),
}

/// Side table mapping AST [`NodeId`] -> resolved [`Type`].
pub type TypeMap = BTreeMap<NodeId, Type>;

/// Output of Stage 2: the desugared [`CoreTree`] plus side tables.
#[derive(Debug, Clone)]
pub struct CheckedProgram {
    pub structs: Vec<CoreStruct>,
    pub functions: Vec<CoreFunction>,
    pub main_fn: FnId,
    pub type_map: TypeMap,
}

impl CheckedProgram {
    pub fn get_struct(&self, id: StructId) -> &CoreStruct {
        &self.structs[id.0 as usize]
    }

    pub fn get_fn(&self, id: FnId) -> &CoreFunction {
        &self.functions[id.0 as usize]
    }
}
