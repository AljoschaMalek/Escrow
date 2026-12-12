//! Stage 1c: Recursive-descent parser — turns tokens into an `AstProgram`.
//! Active from: Slice 1.

use crate::diag::Diagnostic;
use crate::frontend::ast::AstProgram;
use crate::frontend::lexer::Token;

pub fn parse_program(tokens: &[Token]) -> Result<AstProgram, Diagnostic> {
    // PSEUDOCODE:
    //   struct Parser { tokens, pos: usize, next_id: u32 }
    //
    //   helper next_node_id() -> NodeId { id = next_id; next_id += 1; NodeId(id) }
    //   helper peek(), advance(), expect(TokenKind)
    //
    //   parse_program():
    //     functions = []
    //     while peek() != Eof:
    //       functions.push(parse_fn_decl()?)
    //     return Ok(AstProgram { functions })
    //
    //   parse_fn_decl():  `fn <ident>(<params>) [-> <type>] <block>`
    //   parse_block():    `{ <stmt>* }`
    //   parse_stmt():     `let`, `if`, `while`, `return`, assignment, or expression statement
    //   parse_expr():     precedence climbing or layered helpers:
    //                       comparison (==, !=, <, <=, >, >=)
    //                       -> additive (+, -)
    //                       -> multiplicative (*, /)
    //                       -> unary (-, !)
    //                       -> primary (literals, vars, calls `f(a, b)`, parenthesized `(e)`)
    todo!("Slice 1: implement parser::parse_program")
}
