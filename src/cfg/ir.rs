//! Stage 3a — Control-Flow Graph (CFG) Intermediate Representation.
//!
//! Flat basic blocks of explicit ownership/borrowing instructions (`Copy`, `Move`,
//! `BorrowRead`, `BorrowWrite`, `Mutate`, `Call`, `Free`, `StorageDead`) ending in a
//! single [`Terminator`]. All of Stage 4 (borrow checking) and Stage 5 (interpretation)
//! operate solely on this representation.
//!
//! # Real Rust Counterpart
//! Corresponds to `rustc_middle::mir` (`Body`, `BasicBlockData`, `Statement`, `Terminator`,
//! `Operand::Copy` / `Operand::Move`, `StorageDead`, `Drop`).

use std::fmt;

use crate::diag::Span;
use crate::frontend::ast::{BinOp, UnaryOp};
use crate::sema::core_tree::{Callee, CoreStruct, FnId, StructId, Type, VarId};

/// Unique ID of a [`BasicBlock`] within a [`ControlFlowGraph`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockId(pub u32);

impl fmt::Display for BlockId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "bb{}", self.0)
    }
}

/// Pinpoints a specific program location inside a function's CFG:
/// `stmt_index < block.instructions.len()` refers to an instruction;
/// `stmt_index == block.instructions.len()` refers to the block's [`Terminator`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockPoint {
    pub block: BlockId,
    pub stmt_index: usize,
}

impl fmt::Display for BlockPoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "bb{}[{}]", self.block.0, self.stmt_index)
    }
}

/// Compile-time constant literal in the CFG.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Literal {
    Int(i64),
    Bool(bool),
    String(String),
    Void,
}

impl fmt::Display for Literal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Literal::Int(v) => write!(f, "{}", v),
            Literal::Bool(v) => write!(f, "{}", v),
            Literal::String(s) => write!(f, "{:?}", s),
            Literal::Void => write!(f, "()"),
        }
    }
}

/// How an argument is passed into a [`Instruction::Call`] (mirrors Rust MIR `Operand`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallArg {
    /// Duplicate a copyable value (`isCopyable == true`).
    Copy(VarId),
    /// Transfer ownership of a non-copyable value (`isCopyable == false`).
    Move(VarId),
    /// Non-consuming read-only inspect (used by built-ins like `print` and `len`).
    Read(VarId),
}

impl CallArg {
    pub fn var(self) -> VarId {
        match self {
            CallArg::Copy(v) | CallArg::Move(v) | CallArg::Read(v) => v,
        }
    }
}

/// A single straight-line instruction in a [`BasicBlock`].
#[derive(Debug, Clone)]
pub enum Instruction {
    /// `dest = const <literal>`
    AssignConst { dest: VarId, value: Literal },
    /// `dest = copy src`
    Copy { dest: VarId, src: VarId },
    /// `dest = move src`
    Move { dest: VarId, src: VarId },
    /// `dest = view(target)` (shared borrow)
    BorrowRead { dest: VarId, target: VarId },
    /// `dest = edit(target)` (exclusive borrow)
    BorrowWrite { dest: VarId, target: VarId },
    /// `target = value` (direct) or `*target = value` (`through_ref = true`, via `Edit<T>`)
    Mutate {
        target: VarId,
        value: VarId,
        through_ref: bool,
        /// True when `value` transfers ownership into `*target` (e.g. `set(w, new_buf)`),
        /// false when `value` is only read (e.g. `write(w, str_data)`).
        move_value: bool,
    },
    /// Primitive binary operation: `dest = op(lhs, rhs)`
    BinaryOp {
        dest: VarId,
        op: BinOp,
        lhs: VarId,
        rhs: VarId,
    },
    /// Primitive unary operation: `dest = op(operand)`
    UnaryOp {
        dest: VarId,
        op: UnaryOp,
        operand: VarId,
    },
    /// Construct a heap-backed struct value.
    MakeStruct {
        dest: VarId,
        struct_id: StructId,
        fields: Vec<(String, CallArg)>,
    },
    /// Read a field from a struct (directly or through `View<S>` / `Edit<S>`).
    FieldRead {
        dest: VarId,
        base: VarId,
        field: String,
    },
    /// Mutate a field of a struct (directly or through `Edit<S>`).
    FieldWrite {
        base: VarId,
        field: String,
        value: CallArg,
        through_ref: bool,
    },
    /// Invoke a user function or built-in: `dest = call callee(args...)`.
    Call {
        dest: VarId,
        callee: Callee,
        args: Vec<CallArg>,
    },
    /// Compiler-inserted deterministic heap cleanup.
    ///
    /// When `conditional` is `true`, Stage 4 Drop Elaboration determined that `target`
    /// may have been moved on one incoming path and kept alive on another, so Stage 5
    /// guards the free with a runtime drop flag (just like real Rust MIR).
    Free { target: VarId, conditional: bool },
    /// Lexical end-of-scope marker (zero runtime cost; lets Pass 3 catch dangling references).
    StorageDead { target: VarId },
}

/// An instruction paired with the source [`Span`] that generated it.
#[derive(Debug, Clone)]
pub struct InstNode {
    pub kind: Instruction,
    pub span: Option<Span>,
}

/// How execution leaves a [`BasicBlock`].
#[derive(Debug, Clone)]
pub enum Terminator {
    Goto(BlockId),
    Branch {
        cond: VarId,
        then_block: BlockId,
        else_block: BlockId,
    },
    Return(Option<VarId>),
    Unreachable,
}

impl Terminator {
    pub fn successors(&self) -> Vec<BlockId> {
        match *self {
            Terminator::Goto(target) => vec![target],
            Terminator::Branch {
                then_block,
                else_block,
                ..
            } => vec![then_block, else_block],
            Terminator::Return(_) | Terminator::Unreachable => Vec::new(),
        }
    }
}

/// A straight-line sequence of instructions ending in a single [`Terminator`].
#[derive(Debug, Clone)]
pub struct BasicBlock {
    pub id: BlockId,
    pub label: String,
    pub instructions: Vec<InstNode>,
    pub terminator: Terminator,
    pub term_span: Option<Span>,
}

/// Metadata for a variable or compiler temporary in a [`ControlFlowGraph`].
#[derive(Debug, Clone)]
pub struct VarInfo {
    pub id: VarId,
    pub name: String,
    pub ty: Type,
    pub decl_span: Option<Span>,
    pub is_param: bool,
    pub is_temp: bool,
    /// Populated by Stage 4 Drop Elaboration if any `Free` on this variable is conditional.
    pub has_drop_flag: bool,
}

/// Complete CFG for one function.
#[derive(Debug, Clone)]
pub struct ControlFlowGraph {
    pub fn_id: FnId,
    pub name: String,
    pub params: Vec<VarId>,
    pub return_type: Type,
    pub vars: Vec<VarInfo>,
    pub blocks: Vec<BasicBlock>,
    pub entry: BlockId,
    pub span: Span,
}

impl ControlFlowGraph {
    pub fn var_info(&self, id: VarId) -> &VarInfo {
        &self.vars[id.0 as usize]
    }

    pub fn var_name(&self, id: VarId) -> &str {
        &self.vars[id.0 as usize].name
    }

    pub fn block(&self, id: BlockId) -> &BasicBlock {
        &self.blocks[id.0 as usize]
    }

    pub fn block_mut(&mut self, id: BlockId) -> &mut BasicBlock {
        &mut self.blocks[id.0 as usize]
    }

    /// Compute predecessor lists for every basic block.
    pub fn predecessors(&self) -> Vec<Vec<BlockId>> {
        let mut preds = vec![Vec::new(); self.blocks.len()];
        for bb in &self.blocks {
            for succ in bb.terminator.successors() {
                preds[succ.0 as usize].push(bb.id);
            }
        }
        preds
    }

    /// Return the set of reachable blocks from `self.entry` in BFS order.
    pub fn reachable_blocks(&self) -> Vec<BlockId> {
        let mut visited = vec![false; self.blocks.len()];
        let mut order = Vec::new();
        let mut queue = std::collections::VecDeque::new();
        visited[self.entry.0 as usize] = true;
        queue.push_back(self.entry);
        while let Some(bb) = queue.pop_front() {
            order.push(bb);
            for succ in self.block(bb).terminator.successors() {
                if !visited[succ.0 as usize] {
                    visited[succ.0 as usize] = true;
                    queue.push_back(succ);
                }
            }
        }
        order
    }
}

/// All CFGs and struct layouts for an entire program.
#[derive(Debug, Clone)]
pub struct CfgProgram {
    pub structs: Vec<CoreStruct>,
    pub functions: Vec<ControlFlowGraph>,
    pub main_fn: FnId,
}

impl CfgProgram {
    pub fn get_fn(&self, id: FnId) -> &ControlFlowGraph {
        &self.functions[id.0 as usize]
    }

    pub fn get_struct(&self, id: StructId) -> &CoreStruct {
        &self.structs[id.0 as usize]
    }
}
