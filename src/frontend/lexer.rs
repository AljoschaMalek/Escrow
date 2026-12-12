//! Stage 1a: Lexer — turns raw source text into a flat list of tokens.
//! Active from: Slice 1.

use crate::diag::{Diagnostic, Span};

/// A single token with its source location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenKind {
    // PSEUDOCODE — Slice 1 tokens to add:
    //   Keywords:   Fn, Let, If, Else, While, Return, True, False
    //   Literals:   Int(i64), Str(String) (Slice 2), Ident(String)
    //   Punct:      LParen, RParen, LBrace, RBrace, Comma, Semi, Colon, Arrow
    //   Operators:  Eq, EqEq, BangEq, Lt, LtEq, Gt, GtEq, Plus, Minus, Star, Slash, Bang
    //   End:        Eof
    Eof,
}

pub fn tokenize(source: &str) -> Result<Vec<Token>, Diagnostic> {
    // PSEUDOCODE:
    //   cursor = 0
    //   tokens = []
    //   while cursor < source.len():
    //     1. Skip whitespace and `// ...` line comments
    //     2. Record start = cursor
    //     3. Match current character:
    //        - letter or '_' -> read identifier, map keywords (fn, let, if, else, while, return, true, false)
    //        - digit         -> read integer literal
    //        - '"'           -> read string literal (Slice 2)
    //        - 2-char ops    -> ==, !=, <=, >=, ->
    //        - 1-char punct  -> (, ), {, }, ,, ;, :, =, +, -, *, /, <, >, !
    //        - anything else -> return Err(Diagnostic::new(ErrorKind::Lex, ...))
    //     4. Push Token { kind, span: Span { start, end: cursor } }
    //   push Token { kind: Eof, span }
    //   return Ok(tokens)
    todo!("Slice 1: implement lexer::tokenize")
}
