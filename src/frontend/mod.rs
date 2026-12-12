//! Stage 1: Frontend (Lexer + AST + Parser).
//! Active from: Slice 1.

pub mod ast;
pub mod lexer;
pub mod parser;

use crate::diag::Diagnostic;
use ast::AstProgram;

/// Tokenize and parse source text into an immutable `AstProgram`.
pub fn parse(source: &str) -> Result<AstProgram, Diagnostic> {
    // PSEUDOCODE:
    //   1. tokens = lexer::tokenize(source)?
    //   2. ast    = parser::parse_program(&tokens)?
    //   3. return Ok(ast)
    let tokens = lexer::tokenize(source)?;
    parser::parse_program(&tokens)
}
