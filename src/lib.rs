//! Escrow compiler library — wires Stages 1 through 5 together with full inspectability.
//!
//! Pipeline:
//!   Stage 1 (`frontend`): Lex + Parse + Module DAG -> immutable `AstProgram` (`NodeId`)
//!   Stage 2 (`sema`):     Desugar + Scope Resolve + Typecheck -> `CoreTree` + `TypeMap`
//!   Stage 3 (`cfg`):      Lower to flat `BasicBlock` CFG + `--dump-cfg` / `--dump-dot`
//!   Stage 4 (`borrowck`): Pass 1 Move Analysis -> Drop Elaboration -> Pass 2 Liveness -> Pass 3 Access Audit
//!   Stage 5 (`interp`):   Execute verified CFG against `SimulatedHeap` with `isFreed` ICE checks

pub mod borrowck;
pub mod cfg;
pub mod diag;
pub mod frontend;
pub mod interp;
pub mod sema;

use std::path::Path;

use borrowck::AuditReport;
use cfg::ir::CfgProgram;
use diag::{Diagnostic, SourceMap};
use frontend::ast::AstProgram;
use interp::vm::RunReport;
use sema::core_tree::CheckedProgram;

/// Options controlling inspection hooks, output format, and execution.
#[derive(Debug, Default, Clone)]
pub struct CompileOptions {
    pub dump_ast: bool,
    pub dump_core: bool,
    pub dump_types: bool,
    pub dump_cfg: bool,
    pub dump_dot: bool,
    pub trace_audit: bool,
    pub trace_heap: bool,
    pub dump_all: bool,
    pub dump_json: bool,
    pub check_only: bool,
    pub quiet_output: bool,
}

/// Complete artifacts produced by a successful run through the Escrow pipeline.
#[derive(Debug, Clone)]
pub struct CompileResult {
    pub source_map: SourceMap,
    pub ast: AstProgram,
    pub checked: CheckedProgram,
    pub cfgs: CfgProgram,
    pub audit_report: AuditReport,
    pub run_report: Option<RunReport>,
}

/// Convenience entry point matching the scaffold API: compile, check, and run an in-memory source string.
pub fn compile_and_run(source: &str, options: &CompileOptions) -> Result<(), Diagnostic> {
    compile_and_run_detailed("<input>", source, options).map(|_| ())
}

/// Compile, check, and run an in-memory source string, returning every stage's artifacts for inspection/tests.
pub fn compile_and_run_detailed(
    name: &str,
    source: &str,
    options: &CompileOptions,
) -> Result<CompileResult, Diagnostic> {
    let (ast, source_map) = frontend::parse_named(name, source)?;
    run_pipeline(ast, source_map, options)
}

/// Compile, check, and run a root `.esc` file (with full `import` dependency graph resolution).
pub fn compile_and_run_file(
    path: &Path,
    options: &CompileOptions,
) -> Result<CompileResult, Diagnostic> {
    let (ast, source_map) = frontend::parse_file(path)?;
    run_pipeline(ast, source_map, options)
}

fn run_pipeline(
    ast: AstProgram,
    source_map: SourceMap,
    options: &CompileOptions,
) -> Result<CompileResult, Diagnostic> {
    let dump_ast = options.dump_ast || options.dump_all;
    let dump_core = options.dump_core || options.dump_all;
    let dump_types = options.dump_types || options.dump_all;
    let dump_cfg = options.dump_cfg || options.dump_all;
    let trace_audit = options.trace_audit || options.dump_all;
    let trace_heap = options.trace_heap || options.dump_all;

    if dump_ast && !options.dump_json {
        println!("{}", frontend::format_ast(&ast));
    }

    // Stage 2: Simplify & Type-check
    let checked = sema::analyze(&ast, &source_map)?;
    if dump_core && !options.dump_json {
        println!("{}", sema::format_core(&checked));
    }
    if dump_types && !options.dump_json {
        println!("{}", sema::format_types(&checked));
    }

    // Stage 3: Build Control-Flow Graph
    let mut cfgs = cfg::build(&checked, &source_map)?;

    // Stage 4: Borrow Checker (Pass 1 -> Drop Elaboration -> Pass 2 -> Pass 3)
    let (audit_report, check_res) = borrowck::check(&mut cfgs, &source_map);

    // Dump CFG *after* Drop Elaboration so eliminated `free`s and conditional `free?` drop flags are visible!
    if dump_cfg && !options.dump_json {
        println!("{}", cfg::dump::format_text(&cfgs));
    }
    if options.dump_dot && !options.dump_json {
        println!("{}", cfg::dump::format_dot(&cfgs));
    }
    if trace_audit && !options.dump_json {
        println!("{}", borrowck::format_trace(&audit_report, &cfgs));
    }

    if let Err(err) = check_res {
        if options.dump_json {
            print_json_bundle(&cfgs, &audit_report, None, Some(&err));
        }
        return Err(err);
    }

    // Stage 5: Interpret verified CFG against SimulatedHeap
    let run_report = if options.check_only {
        None
    } else {
        let print_stdout = !options.quiet_output && !options.dump_json;
        let report = interp::run(&cfgs, &source_map, print_stdout)?;
        if trace_heap && !options.dump_json {
            println!("{}", report.heap_trace_text);
        }
        Some(report)
    };

    if options.dump_json {
        print_json_bundle(&cfgs, &audit_report, run_report.as_ref(), None);
    }

    Ok(CompileResult {
        source_map,
        ast,
        checked,
        cfgs,
        audit_report,
        run_report,
    })
}

fn print_json_bundle(
    cfgs: &CfgProgram,
    audit: &AuditReport,
    run: Option<&RunReport>,
    error: Option<&Diagnostic>,
) {
    let cfg_json = cfg::dump::format_json(cfgs);
    let audit_json = borrowck::format_trace_json(audit, cfgs);
    let heap_json = run
        .map(|r| r.heap_trace_json.clone())
        .unwrap_or_else(|| "null".to_string());
    let stdout_json = run
        .map(|r| {
            let items: Vec<String> = r
                .stdout
                .iter()
                .map(|s| format!("\"{}\"", cfg::dump::json_escape(s)))
                .collect();
            format!("[{}]", items.join(", "))
        })
        .unwrap_or_else(|| "[]".to_string());
    let err_json = match error {
        Some(d) => format!(
            "{{\"kind\": \"{}\", \"code\": {}, \"message\": \"{}\"}}",
            d.kind,
            d.code
                .map(|c| format!("\"{}\"", c))
                .unwrap_or_else(|| "null".into()),
            cfg::dump::json_escape(&d.message)
        ),
        None => "null".to_string(),
    };

    println!(
        "{{\n  \"status\": \"{}\",\n  \"error\": {},\n  \"stdout\": {},\n  \"cfg\": {},\n  \"audit\": {},\n  \"heap\": {}\n}}",
        if error.is_some() { "error" } else { "ok" },
        err_json,
        stdout_json,
        cfg_json,
        audit_json,
        heap_json
    );
}
