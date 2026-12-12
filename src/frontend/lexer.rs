//! Stage 1a — Lexer (Tokenizer).
//!
//! Turns raw UTF-8 source text into a flat stream of [`Token`]s with exact byte [`Span`]s.
//!
//! # Real Rust Counterpart
//! Corresponds to `rustc_lexer` + `rustc_parse::lexer`.

use crate::diag::{Diagnostic, ErrorKind, FileId, Span};

/// Token kinds recognized by Escrow's surface grammar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenKind {
    // Keywords
    Fn,
    Let,
    Struct,
    Import,
    If,
    Else,
    While,
    For,
    In,
    Return,
    Break,
    Continue,
    True,
    False,
    View,
    Edit,

    // Identifiers & Literals
    Ident(String),
    IntLit(i64),
    StringLit(String),

    // Operators & Punctuation
    Plus,       // +
    Minus,      // -
    Star,       // *
    Slash,      // /
    Percent,    // %
    Eq,         // =
    PlusEq,     // +=
    MinusEq,    // -=
    StarEq,     // *=
    SlashEq,    // /=
    EqEq,       // ==
    NotEq,      // !=
    Lt,         // <
    LtEq,       // <=
    Gt,         // >
    GtEq,       // >=
    AndAnd,     // &&
    OrOr,       // ||
    Bang,       // !
    Arrow,      // ->
    DotDot,     // ..
    Dot,        // .
    Comma,      // ,
    Colon,      // :
    Semi,       // ;
    LParen,     // (
    RParen,     // )
    LBrace,     // {
    RBrace,     // }

    Eof,
}

/// A single token together with its byte [`Span`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

/// Tokenize `source` belonging to `file` into a vector of [`Token`]s ending with `TokenKind::Eof`.
pub fn tokenize(file: FileId, source: &str) -> Result<Vec<Token>, Diagnostic> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut tokens = Vec::new();

    while i < len {
        let b = bytes[i];

        // Skip whitespace
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }

        // Line comment: // ...
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }

        // Block comment: /* ... */
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            let start = i;
            i += 2;
            let mut closed = false;
            while i + 1 < len {
                if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    i += 2;
                    closed = true;
                    break;
                }
                i += 1;
            }
            if !closed {
                return Err(Diagnostic::new(
                    ErrorKind::Lex,
                    "unterminated block comment",
                    Some(Span::new(file, start, len)),
                )
                .with_code("E0101"));
            }
            continue;
        }

        let start = i;

        // String literal
        if b == b'"' {
            i += 1;
            let mut value = String::new();
            let mut terminated = false;
            while i < len {
                let ch = source[i..].chars().next().unwrap();
                if ch == '"' {
                    i += 1;
                    terminated = true;
                    break;
                } else if ch == '\\' {
                    i += 1;
                    if i >= len {
                        break;
                    }
                    let esc = source[i..].chars().next().unwrap();
                    i += esc.len_utf8();
                    match esc {
                        'n' => value.push('\n'),
                        'r' => value.push('\r'),
                        't' => value.push('\t'),
                        '"' => value.push('"'),
                        '\\' => value.push('\\'),
                        other => {
                            return Err(Diagnostic::new(
                                ErrorKind::Lex,
                                format!("unknown escape sequence '\\{}'", other),
                                Some(Span::new(file, i - esc.len_utf8() - 1, i)),
                            )
                            .with_code("E0102"));
                        }
                    }
                } else {
                    value.push(ch);
                    i += ch.len_utf8();
                }
            }
            if !terminated {
                return Err(Diagnostic::new(
                    ErrorKind::Lex,
                    "unterminated string literal",
                    Some(Span::new(file, start, len)),
                )
                .with_code("E0103"));
            }
            tokens.push(Token {
                kind: TokenKind::StringLit(value),
                span: Span::new(file, start, i),
            });
            continue;
        }

        // Integer literal
        if b.is_ascii_digit() {
            while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                i += 1;
            }
            let raw: String = source[start..i].chars().filter(|&c| c != '_').collect();
            let val = raw.parse::<i64>().map_err(|_| {
                Diagnostic::new(
                    ErrorKind::Lex,
                    format!("integer literal '{}' out of 64-bit range", &source[start..i]),
                    Some(Span::new(file, start, i)),
                )
                .with_code("E0104")
            })?;
            tokens.push(Token {
                kind: TokenKind::IntLit(val),
                span: Span::new(file, start, i),
            });
            continue;
        }

        // Identifier or keyword
        if b.is_ascii_alphabetic() || b == b'_' {
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let ident = &source[start..i];
            let kind = match ident {
                "fn" => TokenKind::Fn,
                "let" => TokenKind::Let,
                "struct" => TokenKind::Struct,
                "import" => TokenKind::Import,
                "if" => TokenKind::If,
                "else" => TokenKind::Else,
                "while" => TokenKind::While,
                "for" => TokenKind::For,
                "in" => TokenKind::In,
                "return" => TokenKind::Return,
                "break" => TokenKind::Break,
                "continue" => TokenKind::Continue,
                "true" => TokenKind::True,
                "false" => TokenKind::False,
                "view" => TokenKind::View,
                "edit" => TokenKind::Edit,
                _ => TokenKind::Ident(ident.to_string()),
            };
            tokens.push(Token {
                kind,
                span: Span::new(file, start, i),
            });
            continue;
        }

        // Two-character operators
        let next = if i + 1 < len { Some(bytes[i + 1]) } else { None };
        let two_char = match (b, next) {
            (b'+', Some(b'=')) => Some(TokenKind::PlusEq),
            (b'-', Some(b'=')) => Some(TokenKind::MinusEq),
            (b'*', Some(b'=')) => Some(TokenKind::StarEq),
            (b'/', Some(b'=')) => Some(TokenKind::SlashEq),
            (b'=', Some(b'=')) => Some(TokenKind::EqEq),
            (b'!', Some(b'=')) => Some(TokenKind::NotEq),
            (b'<', Some(b'=')) => Some(TokenKind::LtEq),
            (b'>', Some(b'=')) => Some(TokenKind::GtEq),
            (b'&', Some(b'&')) => Some(TokenKind::AndAnd),
            (b'|', Some(b'|')) => Some(TokenKind::OrOr),
            (b'-', Some(b'>')) => Some(TokenKind::Arrow),
            (b'.', Some(b'.')) => Some(TokenKind::DotDot),
            _ => None,
        };
        if let Some(kind) = two_char {
            i += 2;
            tokens.push(Token {
                kind,
                span: Span::new(file, start, i),
            });
            continue;
        }

        // Single-character operators and punctuation
        let one_char = match b {
            b'+' => Some(TokenKind::Plus),
            b'-' => Some(TokenKind::Minus),
            b'*' => Some(TokenKind::Star),
            b'/' => Some(TokenKind::Slash),
            b'%' => Some(TokenKind::Percent),
            b'=' => Some(TokenKind::Eq),
            b'<' => Some(TokenKind::Lt),
            b'>' => Some(TokenKind::Gt),
            b'!' => Some(TokenKind::Bang),
            b'.' => Some(TokenKind::Dot),
            b',' => Some(TokenKind::Comma),
            b':' => Some(TokenKind::Colon),
            b';' => Some(TokenKind::Semi),
            b'(' => Some(TokenKind::LParen),
            b')' => Some(TokenKind::RParen),
            b'{' => Some(TokenKind::LBrace),
            b'}' => Some(TokenKind::RBrace),
            _ => None,
        };
        if let Some(kind) = one_char {
            i += 1;
            tokens.push(Token {
                kind,
                span: Span::new(file, start, i),
            });
            continue;
        }

        let bad_char = source[i..].chars().next().unwrap();
        let end = i + bad_char.len_utf8();
        return Err(Diagnostic::new(
            ErrorKind::Lex,
            format!("unexpected character '{}'", bad_char),
            Some(Span::new(file, start, end)),
        )
        .with_code("E0105"));
    }

    tokens.push(Token {
        kind: TokenKind::Eof,
        span: Span::new(file, len, len),
    });
    Ok(tokens)
}
