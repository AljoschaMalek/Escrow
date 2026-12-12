//! Stage 2b: Scope resolution and type checking (`TypeMap` + `is_copyable`).
//! Active from: Slice 1 (int/bool/void) -> Slice 2 (Buffer/string) -> Slice 3 (View<T>/Edit<T>).

use std::collections::HashMap;

use crate::diag::Diagnostic;
use crate::frontend::ast::NodeId;
use crate::sema::core_tree::CoreProgram;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    Int,
    Bool,
    Void,
    // Slice 2:
    Str,
    Buffer,
    // Slice 3:
    View(Box<Type>),
    Edit(Box<Type>),
}

impl Type {
    /// Core ownership property from `escrow.md`:
    /// - Primitives (`int`, `bool`, `void`) are copyable (`true`).
    /// - Heap-owned values (`string`, `Buffer`) are move-only (`false`).
    /// - References (`View<T>`, `Edit<T>`) will be finalized in Slice 3.
    pub fn is_copyable(&self) -> bool {
        match self {
            Type::Int | Type::Bool | Type::Void => true,
            Type::Str | Type::Buffer => false,
            Type::View(_) => true,
            Type::Edit(_) => false,
        }
    }
}

pub fn check(core: &CoreProgram) -> Result<HashMap<NodeId, Type>, Diagnostic> {
    // PSEUDOCODE:
    //   1. Collect all function signatures (plus built-ins: print, create_buffer, write, view, edit)
    //   2. Maintain a stack of variable scopes: Vec<HashMap<String, Type>>
    //   3. For each function:
    //        - Push param scope
    //        - Walk statements & expressions, verifying types match
    //        - Record each expression's Type in `type_map[node.id] = ty`
    //        - Verify `if` / `while` conditions have type `Bool`
    //        - Verify `return` expressions match the function's return type
    //   4. Return `Ok(type_map)`
    todo!("Slice 1: implement typecheck::check")
}
