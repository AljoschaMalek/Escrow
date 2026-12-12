//! Stage 3a: Flowchart IR — BasicBlocks, Instructions, and Terminators.
//! Directly mirrors the instruction format in `escrow.md`.
//! Active from: Slice 1.

use std::collections::HashMap;

use crate::sema::typecheck::Type;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FnId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VarId(pub u32);

/// All function flowcharts in a compiled program.
#[derive(Debug, Clone)]
pub struct ProgramCfg {
    pub functions: HashMap<FnId, ControlFlowGraph>,
    pub entry: Option<FnId>,
}

/// One function represented as a flat list of basic blocks.
#[derive(Debug, Clone)]
pub struct ControlFlowGraph {
    pub fn_id: FnId,
    pub name: String,
    pub params: Vec<VarId>,
    pub locals: HashMap<VarId, LocalInfo>,
    pub blocks: Vec<BasicBlock>,
    pub entry_block: BlockId,
}

#[derive(Debug, Clone)]
pub struct LocalInfo {
    pub name: String,
    pub ty: Type,
}

#[derive(Debug, Clone)]
pub struct BasicBlock {
    pub id: BlockId,
    pub instructions: Vec<Instruction>,
    pub terminator: Terminator,
}

#[derive(Debug, Clone)]
pub enum Literal {
    Int(i64),
    Bool(bool),
    Str(String),
    Void,
}

#[derive(Debug, Clone)]
pub enum Instruction {
    AssignConst { dest: VarId, value: Literal },
    Copy { dest: VarId, src: VarId },
    Move { dest: VarId, src: VarId },
    BorrowRead { dest: VarId, target: VarId },
    BorrowWrite { dest: VarId, target: VarId },
    Mutate { target: VarId, value: VarId },
    Call { dest: VarId, callee: String, args: Vec<VarId> },
    Free { target: VarId },
    // Note for Slice 1: we can either add BinaryOp/UnaryOp here
    // or lower operators like `+`, `<`, `==` to built-in `Call`s.
}

#[derive(Debug, Clone)]
pub enum Terminator {
    Goto(BlockId),
    Branch {
        cond: VarId,
        then_block: BlockId,
        else_block: BlockId,
    },
    Return(Option<VarId>),
}
