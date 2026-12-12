//! Diagnostics: source map, byte spans, secondary labels, and Rust-style error rendering.
//!
//! # Real Rust Counterpart
//! Corresponds to `rustc_span` (`SourceMap`, `Span`) and `rustc_errors` (`Diag`, multi-span
//! primary/secondary labels, error codes like `E0382`, and teaching notes).

use std::fmt;

/// Identifier for a source file loaded into [`SourceMap`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct FileId(pub u32);

/// Byte range `[start, end)` inside a specific source file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Span {
    pub file: FileId,
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(file: FileId, start: usize, end: usize) -> Self {
        Self { file, start, end }
    }

    /// Merge two spans in the same file into a covering span.
    pub fn merge(self, other: Span) -> Span {
        debug_assert_eq!(self.file, other.file);
        Span {
            file: self.file,
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }
}

/// A single loaded source file with precomputed line start byte offsets.
#[derive(Debug, Clone)]
pub struct SourceFile {
    pub id: FileId,
    pub name: String,
    pub source: String,
    line_starts: Vec<usize>,
}

impl SourceFile {
    pub fn new(id: FileId, name: impl Into<String>, source: impl Into<String>) -> Self {
        let source = source.into();
        let mut line_starts = vec![0usize];
        for (idx, b) in source.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(idx + 1);
            }
        }
        Self {
            id,
            name: name.into(),
            source,
            line_starts,
        }
    }

    /// Convert a byte offset into 1-based `(line, column)`.
    pub fn line_col(&self, offset: usize) -> (usize, usize) {
        let clamped = offset.min(self.source.len());
        let line_idx = match self.line_starts.binary_search(&clamped) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let line_start = self.line_starts[line_idx];
        let col = self.source[line_start..clamped].chars().count() + 1;
        (line_idx + 1, col)
    }

    /// Fetch the text of a 1-based line number (without trailing `\r`/`\n`).
    pub fn line_text(&self, line_num: usize) -> &str {
        if line_num == 0 || line_num > self.line_starts.len() {
            return "";
        }
        let start = self.line_starts[line_num - 1];
        let end = if line_num < self.line_starts.len() {
            self.line_starts[line_num]
        } else {
            self.source.len()
        };
        self.source[start..end].trim_end_matches(&['\r', '\n'][..])
    }
}

/// Holds every source file compiled in the current session (root file + imports).
#[derive(Debug, Clone, Default)]
pub struct SourceMap {
    files: Vec<SourceFile>,
}

impl SourceMap {
    pub fn new() -> Self {
        Self { files: Vec::new() }
    }

    pub fn add_file(&mut self, name: impl Into<String>, source: impl Into<String>) -> FileId {
        let id = FileId(self.files.len() as u32);
        self.files.push(SourceFile::new(id, name, source));
        id
    }

    pub fn get(&self, id: FileId) -> Option<&SourceFile> {
        self.files.get(id.0 as usize)
    }

    pub fn files(&self) -> &[SourceFile] {
        &self.files
    }

    /// Format a span as `file.esc:line:col`.
    pub fn format_location(&self, span: Span) -> String {
        if let Some(file) = self.get(span.file) {
            let (line, col) = file.line_col(span.start);
            format!("{}:{}:{}", file.name, line, col)
        } else {
            format!("<unknown>:{}..{}", span.start, span.end)
        }
    }
}

/// Which stage produced an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    Lex,
    Parse,
    Type,
    Ownership,
    Borrow,
    InternalCompilerError,
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ErrorKind::Lex => write!(f, "Lex"),
            ErrorKind::Parse => write!(f, "Parse"),
            ErrorKind::Type => write!(f, "Type"),
            ErrorKind::Ownership => write!(f, "Ownership"),
            ErrorKind::Borrow => write!(f, "Borrow"),
            ErrorKind::InternalCompilerError => write!(f, "ICE"),
        }
    }
}

/// A highlighted span attached to a [`Diagnostic`].
#[derive(Debug, Clone)]
pub struct Label {
    pub span: Span,
    pub message: String,
    pub is_primary: bool,
}

/// A structured compiler diagnostic with optional error code, secondary spans, and teaching note.
#[derive(Debug, Clone)]
pub struct Diagnostic {
    pub kind: ErrorKind,
    pub code: Option<&'static str>,
    pub message: String,
    pub span: Option<Span>,
    pub labels: Vec<Label>,
    pub note: Option<String>,
    /// Pre-rendered snippet populated when a [`SourceMap`] is available.
    pub rendered: Option<String>,
}

impl Diagnostic {
    pub fn new(kind: ErrorKind, message: impl Into<String>, span: Option<Span>) -> Self {
        Self {
            kind,
            code: None,
            message: message.into(),
            span,
            labels: Vec::new(),
            note: None,
            rendered: None,
        }
    }

    pub fn with_code(mut self, code: &'static str) -> Self {
        self.code = Some(code);
        self
    }

    pub fn with_primary_label(mut self, span: Span, message: impl Into<String>) -> Self {
        if self.span.is_none() {
            self.span = Some(span);
        }
        self.labels.push(Label {
            span,
            message: message.into(),
            is_primary: true,
        });
        self
    }

    pub fn with_secondary_label(mut self, span: Span, message: impl Into<String>) -> Self {
        self.labels.push(Label {
            span,
            message: message.into(),
            is_primary: false,
        });
        self
    }

    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }

    /// Attach a pretty multi-span rendering using `source_map`.
    pub fn attach_source_map(mut self, source_map: &SourceMap) -> Self {
        self.rendered = Some(self.render(source_map));
        self
    }

    /// Render a Rust-style diagnostic showing file locations, source lines, carets, and notes.
    pub fn render(&self, source_map: &SourceMap) -> String {
        let mut out = String::new();
        match self.code {
            Some(code) => out.push_str(&format!("error[{}] ({}): {}\n", code, self.kind, self.message)),
            None => out.push_str(&format!("error ({}): {}\n", self.kind, self.message)),
        }

        // Build effective labels list: if no explicit labels exist, synthesize one from `self.span`.
        let mut labels = self.labels.clone();
        if labels.is_empty() {
            if let Some(span) = self.span {
                labels.push(Label {
                    span,
                    message: String::new(),
                    is_primary: true,
                });
            }
        }
        // Sort labels in natural top-to-bottom source order (matching rustc).
        labels.sort_by_key(|l| (l.span.file, l.span.start, l.span.end));

        // Render primary location header first if available.
        let header_span = self.span.or_else(|| labels.first().map(|l| l.span));
        if let Some(span) = header_span {
            out.push_str(&format!("  --> {}\n", source_map.format_location(span)));
        }

        // Compute gutter width from max line number across labels.
        let mut max_line = 1usize;
        for label in &labels {
            if let Some(file) = source_map.get(label.span.file) {
                let (line, _) = file.line_col(label.span.start);
                max_line = max_line.max(line);
            }
        }
        let gutter = max_line.to_string().len().max(2);

        if !labels.is_empty() {
            out.push_str(&format!("{:width$} |\n", "", width = gutter));
        }

        let mut prev_loc: Option<(FileId, usize)> = None;
        for label in &labels {
            if let Some(file) = source_map.get(label.span.file) {
                let (start_line, start_col) = file.line_col(label.span.start);
                let (end_line, end_col) = file.line_col(label.span.end.max(label.span.start));
                if let Some((pf, pl)) = prev_loc {
                    if pf != label.span.file {
                        out.push_str(&format!("  --> {}\n", source_map.format_location(label.span)));
                        out.push_str(&format!("{:width$} |\n", "", width = gutter));
                    } else if start_line > pl + 1 {
                        out.push_str("...\n");
                    }
                }
                prev_loc = Some((label.span.file, start_line));

                let text = file.line_text(start_line);
                out.push_str(&format!(
                    "{:>width$} | {}\n",
                    start_line,
                    text,
                    width = gutter
                ));

                let marker_char = if label.is_primary { '^' } else { '-' };
                let underline_len = if start_line == end_line {
                    end_col.saturating_sub(start_col).max(1)
                } else {
                    text.chars().count().saturating_sub(start_col - 1).max(1)
                };
                let pad = " ".repeat(start_col.saturating_sub(1));
                let carets = marker_char.to_string().repeat(underline_len);
                if label.message.is_empty() {
                    out.push_str(&format!("{:width$} | {}{}\n", "", pad, carets, width = gutter));
                } else {
                    out.push_str(&format!(
                        "{:width$} | {}{} {}\n",
                        "",
                        pad,
                        carets,
                        label.message,
                        width = gutter
                    ));
                }
            }
        }

        if let Some(note) = &self.note {
            out.push_str(&format!("{:width$} |\n", "", width = gutter));
            out.push_str(&format!("{:width$} = note: {}\n", "", note, width = gutter));
        }

        out.trim_end().to_string()
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(rendered) = &self.rendered {
            write!(f, "{}", rendered)
        } else {
            match self.code {
                Some(code) => write!(f, "[{}:{}] {}", self.kind, code, self.message),
                None => write!(f, "[{}] {}", self.kind, self.message),
            }
        }
    }
}
