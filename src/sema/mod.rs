//! Stage 2: Semantic analysis — desugaring (`CoreTree`) and type checking (`TypeMap`).
//! Active from: Slice 1 (minimal) -> expanded in Slices 2 & 3.

pub mod core_tree;
pub mod typecheck;

use std::collections::HashMap;

use crate::diag::Diagnostic;
use crate::frontend::ast::{AstProgram, NodeId};
use core_tree::CoreProgram;
use typecheck::Type;

/// Output of Stage 2: simplified tree + side table of types keyed by `NodeId`.
#[derive(Debug, Clone)]
pub struct CheckedProgram {
    pub core: CoreProgram,
    pub types: HashMap<NodeId, Type>,
}

pub fn analyze(ast: &AstProgram) -> Result<CheckedProgram, Diagnostic> {
    // PSEUDOCODE:
    //   1. core  = core_tree::desugar(ast)?
    //   2. types = typecheck::check(&core)?
    //   3. return Ok(CheckedProgram { core, types })
    let core = core_tree::desugar(ast)?;
    let types = typecheck::check(&core)?;
    Ok(CheckedProgram { core, types })
}
