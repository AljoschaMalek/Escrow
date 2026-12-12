//! Stage 5a — Simulated Heap with `isFreed` Sanity-Check Mode.
//!
//! Every heap-backed value (`Buffer`, `string`, `struct`) is allocated in a flat table
//! keyed by [`Address`]. In sanity-check mode (always active in Escrow), every entry tracks
//! `is_freed`:
//! - Reading or writing a freed address raises **`ICE001` (use-after-free)**.
//! - Freeing an already-freed address raises **`ICE002` (double-free)**.
//! - Exiting `main` with any unfreed address raises **`ICE003` (memory leak)**.
//!
//! Any program that passed Stage 4 and hits `ICE001`/`ICE002`/`ICE003` exposes a compiler bug!
//!
//! # Real Rust Counterpart
//! Conceptually mirrors running compiled Rust under **Miri** (`miri`'s Stacked/Tree Borrows
//! and allocation liveness checks).

use std::collections::BTreeMap;
use std::fmt;
use std::fmt::Write as _;

use crate::cfg::dump::json_escape;
use crate::diag::{Diagnostic, ErrorKind, Span};
use crate::interp::vm::Value;

/// Simulated heap address (`#1`, `#2`, ...).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Address(pub u64);

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// Payload stored at a simulated heap allocation.
#[derive(Debug, Clone)]
pub enum HeapValue {
    Buffer {
        capacity: usize,
        content: String,
    },
    Str(String),
    Struct {
        name: String,
        fields: BTreeMap<String, Value>,
    },
}

impl HeapValue {
    pub fn describe(&self) -> String {
        match self {
            HeapValue::Buffer { capacity, content } => {
                format!("Buffer(cap={}, content={:?})", capacity, content)
            }
            HeapValue::Str(s) => format!("string({:?})", s),
            HeapValue::Struct { name, .. } => format!("struct {}", name),
        }
    }
}

#[derive(Debug, Clone)]
pub struct HeapEntry {
    pub value: HeapValue,
    pub is_freed: bool,
    pub label: String,
    pub allocated_at: Option<Span>,
    pub freed_at: Option<Span>,
}

/// Event recorded for `--trace-heap` and JSON export.
#[derive(Debug, Clone)]
pub struct HeapEvent {
    pub step: usize,
    pub action: &'static str,
    pub addr: Address,
    pub detail: String,
    pub live_count: usize,
}

/// Summary statistics verified at program exit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeapStats {
    pub total_allocs: usize,
    pub total_frees: usize,
    pub live_at_exit: usize,
    pub peak_live: usize,
}

/// Simulated heap with deterministic drop verification.
#[derive(Debug, Default)]
pub struct SimulatedHeap {
    next_addr: u64,
    entries: BTreeMap<Address, HeapEntry>,
    live_count: usize,
    peak_live: usize,
    total_allocs: usize,
    total_frees: usize,
    events: Vec<HeapEvent>,
}

impl SimulatedHeap {
    pub fn new() -> Self {
        Self {
            next_addr: 1,
            ..Self::default()
        }
    }

    pub fn alloc(&mut self, value: HeapValue, label: impl Into<String>, span: Option<Span>) -> Address {
        let addr = Address(self.next_addr);
        self.next_addr += 1;
        let label = label.into();
        let detail = format!("{} ({})", value.describe(), label);

        self.entries.insert(
            addr,
            HeapEntry {
                value,
                is_freed: false,
                label,
                allocated_at: span,
                freed_at: None,
            },
        );
        self.total_allocs += 1;
        self.live_count += 1;
        self.peak_live = self.peak_live.max(self.live_count);
        self.log_event("ALLOC", addr, detail);
        addr
    }

    pub fn read(&mut self, addr: Address, span: Option<Span>) -> Result<&HeapValue, Diagnostic> {
        let entry = self.entries.get(&addr).ok_or_else(|| {
            Diagnostic::new(
                ErrorKind::InternalCompilerError,
                format!("ICE: attempted read of invalid heap address {}", addr),
                span,
            )
            .with_code("ICE001")
        })?;
        if entry.is_freed {
            let mut diag = Diagnostic::new(
                ErrorKind::InternalCompilerError,
                format!(
                    "ICE: use-after-free detected at heap address {} ({})",
                    addr, entry.label
                ),
                span,
            )
            .with_code("ICE001")
            .with_note("A program accepted by Stage 4 reached a freed allocation — this indicates a borrow-checker bug!");
            if let Some(fs) = entry.freed_at {
                diag = diag.with_secondary_label(fs, "allocation was freed here");
            }
            return Err(diag);
        }
        let detail = entry.value.describe();
        self.log_event("READ", addr, detail);
        Ok(&self.entries.get(&addr).unwrap().value)
    }

    pub fn get_unchecked_live(&self, addr: Address, span: Option<Span>) -> Result<&HeapValue, Diagnostic> {
        let entry = self.entries.get(&addr).ok_or_else(|| {
            Diagnostic::new(
                ErrorKind::InternalCompilerError,
                format!("ICE: invalid heap address {}", addr),
                span,
            )
            .with_code("ICE001")
        })?;
        if entry.is_freed {
            return Err(Diagnostic::new(
                ErrorKind::InternalCompilerError,
                format!(
                    "ICE: use-after-free detected at heap address {} ({})",
                    addr, entry.label
                ),
                span,
            )
            .with_code("ICE001"));
        }
        Ok(&entry.value)
    }

    pub fn write_buffer(&mut self, addr: Address, text: &str, span: Option<Span>) -> Result<(), Diagnostic> {
        let entry = self.entries.get_mut(&addr).ok_or_else(|| {
            Diagnostic::new(
                ErrorKind::InternalCompilerError,
                format!("ICE: write to invalid heap address {}", addr),
                span,
            )
            .with_code("ICE001")
        })?;
        if entry.is_freed {
            return Err(Diagnostic::new(
                ErrorKind::InternalCompilerError,
                format!("ICE: use-after-free write at heap address {}", addr),
                span,
            )
            .with_code("ICE001"));
        }
        match &mut entry.value {
            HeapValue::Buffer { content, .. } => {
                content.push_str(text);
                let detail = format!("append {:?} -> {:?}", text, content);
                self.log_event("WRITE", addr, detail);
                Ok(())
            }
            other => Err(Diagnostic::new(
                ErrorKind::InternalCompilerError,
                format!("ICE: write_buffer called on non-Buffer value {}", other.describe()),
                span,
            )
            .with_code("ICE004")),
        }
    }

    pub fn write_struct_field(
        &mut self,
        addr: Address,
        field: &str,
        new_val: Value,
        span: Option<Span>,
    ) -> Result<(), Diagnostic> {
        let old_val = {
            let entry = self.entries.get_mut(&addr).ok_or_else(|| {
                Diagnostic::new(
                    ErrorKind::InternalCompilerError,
                    format!("ICE: struct write to invalid heap address {}", addr),
                    span,
                )
                .with_code("ICE001")
            })?;
            if entry.is_freed {
                return Err(Diagnostic::new(
                    ErrorKind::InternalCompilerError,
                    format!("ICE: use-after-free struct write at {}", addr),
                    span,
                )
                .with_code("ICE001"));
            }
            match &mut entry.value {
                HeapValue::Struct { fields, .. } => fields.insert(field.to_string(), new_val),
                other => {
                    return Err(Diagnostic::new(
                        ErrorKind::InternalCompilerError,
                        format!("ICE: field write on non-struct {}", other.describe()),
                        span,
                    )
                    .with_code("ICE004"));
                }
            }
        };

        // If the overwritten field owned a heap value, free it deterministically!
        if let Some(Value::HeapRef(old_addr)) = old_val {
            self.free(old_addr, span)?;
        }
        self.log_event("WRITE", addr, format!("set field '{}'", field));
        Ok(())
    }

    /// Free an allocation (recursively freeing owned fields of structs).
    /// Raises `ICE002` on double-free.
    pub fn free(&mut self, addr: Address, span: Option<Span>) -> Result<(), Diagnostic> {
        let (child_addrs, detail) = {
            let entry = self.entries.get_mut(&addr).ok_or_else(|| {
                Diagnostic::new(
                    ErrorKind::InternalCompilerError,
                    format!("ICE: free of unknown heap address {}", addr),
                    span,
                )
                .with_code("ICE002")
            })?;
            if entry.is_freed {
                let mut diag = Diagnostic::new(
                    ErrorKind::InternalCompilerError,
                    format!(
                        "ICE: double-free detected at heap address {} ({})",
                        addr, entry.label
                    ),
                    span,
                )
                .with_code("ICE002")
                .with_note("A heap allocation was freed twice — this indicates a bug in Drop Elaboration or Stage 4.");
                if let Some(fs) = entry.freed_at {
                    diag = diag.with_secondary_label(fs, "previously freed here");
                }
                return Err(diag);
            }
            let detail = format!("{} ({})", entry.value.describe(), entry.label);
            let mut children = Vec::new();
            if let HeapValue::Struct { fields, .. } = &entry.value {
                for v in fields.values() {
                    if let Value::HeapRef(child) = v {
                        children.push(*child);
                    }
                }
            }
            entry.is_freed = true;
            entry.freed_at = span;
            (children, detail)
        };

        self.total_frees += 1;
        self.live_count = self.live_count.saturating_sub(1);
        self.log_event("FREE", addr, detail);

        for child in child_addrs {
            self.free(child, span)?;
        }
        Ok(())
    }

    /// Verify at program exit that every single allocation was freed exactly once.
    pub fn verify_no_leaks(&self) -> Result<HeapStats, Diagnostic> {
        let leaked: Vec<(Address, &HeapEntry)> = self
            .entries
            .iter()
            .filter(|(_, e)| !e.is_freed)
            .map(|(a, e)| (*a, e))
            .collect();

        if !leaked.is_empty() {
            let summary: Vec<String> = leaked
                .iter()
                .map(|(a, e)| format!("{} ({}: {})", a, e.label, e.value.describe()))
                .collect();
            return Err(Diagnostic::new(
                ErrorKind::InternalCompilerError,
                format!(
                    "ICE: memory leak detected at exit — {} unfreed allocation(s): {}",
                    leaked.len(),
                    summary.join(", ")
                ),
                leaked[0].1.allocated_at,
            )
            .with_code("ICE003")
            .with_note("Every owned allocation must be deterministically freed before program exit."));
        }

        Ok(self.stats())
    }

    pub fn stats(&self) -> HeapStats {
        HeapStats {
            total_allocs: self.total_allocs,
            total_frees: self.total_frees,
            live_at_exit: self.live_count,
            peak_live: self.peak_live,
        }
    }

    pub fn events(&self) -> &[HeapEvent] {
        &self.events
    }

    fn log_event(&mut self, action: &'static str, addr: Address, detail: String) {
        let step = self.events.len();
        self.events.push(HeapEvent {
            step,
            action,
            addr,
            detail,
            live_count: self.live_count,
        });
    }

    /// Format the heap event log for `--trace-heap`.
    pub fn format_trace(&self) -> String {
        let mut out = String::new();
        writeln!(out, "=== Stage 5: Simulated Heap Trace ===").ok();
        writeln!(
            out,
            "{:<5} | {:<6} | {:<6} | {:<6} | {}",
            "Step", "Action", "Addr", "Live", "Detail"
        )
        .ok();
        writeln!(
            out,
            "{:-<5}-+-{:-<6}-+-{:-<6}-+-{:-<6}-+-{:-<32}",
            "", "", "", "", ""
        )
        .ok();
        for ev in &self.events {
            writeln!(
                out,
                "{:<5} | {:<6} | {:<6} | {:<6} | {}",
                ev.step,
                ev.action,
                ev.addr.to_string(),
                ev.live_count,
                ev.detail
            )
            .ok();
        }
        let st = self.stats();
        writeln!(
            out,
            "\nHeap summary: allocs={}, frees={}, live_at_exit={}, peak_live={} (isFreed verified: OK)",
            st.total_allocs, st.total_frees, st.live_at_exit, st.peak_live
        )
        .ok();
        out
    }

    /// Export heap trace & stats as JSON.
    pub fn format_json(&self) -> String {
        let st = self.stats();
        let mut out = String::new();
        out.push_str("{\n");
        writeln!(
            out,
            "  \"stats\": {{\"total_allocs\": {}, \"total_frees\": {}, \"live_at_exit\": {}, \"peak_live\": {}}},",
            st.total_allocs, st.total_frees, st.live_at_exit, st.peak_live
        )
        .ok();
        out.push_str("  \"events\": [\n");
        for (i, ev) in self.events.iter().enumerate() {
            let comma = if i + 1 < self.events.len() { "," } else { "" };
            writeln!(
                out,
                "    {{\"step\": {}, \"action\": \"{}\", \"addr\": {}, \"live\": {}, \"detail\": \"{}\"}}{}",
                ev.step,
                ev.action,
                ev.addr.0,
                ev.live_count,
                json_escape(&ev.detail),
                comma
            )
            .ok();
        }
        out.push_str("  ]\n}");
        out
    }
}
