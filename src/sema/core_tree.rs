//! Stage 2a: CoreTree — simplified, desugared syntax tree.
//! Expands conveniences (e.g., `for` loops, `+=`, method calls) into core forms.
//! Active from: Slice 1 (mostly a 1-to-1 pass-through initially).

use crate::diag::Diagnostic;
use crate::frontend::ast::AstProgram;

#[derive(Debug, Clone)]
pub struct CoreProgram {
    // PSEUDOCODE:
    //   functions: Vec<CoreFn>
    //   In Slice 1, CoreTree can mirror the minimal AST closely,
    //   while still keeping the stage boundary clean for later desugaring.
}

pub fn desugar(ast: &AstProgram) -> Result<CoreProgram, Diagnostic> {
    // PSEUDOCODE:
    //   Walk each function in `ast`:
    //     - Lower `for` -> `while` (when added)
    //     - Lower `x += e` -> `x = x + e` (when added)
    //     - Assign fresh NodeIds to any synthetic nodes if needed
    //   Return CoreProgram
    todo!("Slice 1: implement core_tree::desugar")
}
