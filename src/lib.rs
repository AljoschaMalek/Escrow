//! Escrow compiler library — wires Stages 1 through 5 (Interpreter + Native Cranelift Backend).
//!
//! Pipeline:
//!   Stage 1 (`frontend`): Lex + Parse + Module DAG -> immutable `AstProgram` (`NodeId`)
//!   Stage 2 (`sema`):     Desugar + Scope Resolve + Typecheck -> `CoreTree` + `TypeMap`
//!   Stage 3 (`cfg`):      Lower to flat `BasicBlock` CFG + `--dump-cfg` / `--dump-dot`
//!   Stage 4 (`borrowck`): Pass 1 Move Analysis -> Drop Elaboration -> Pass 2 Liveness -> Pass 3 Access Audit
//!   Stage 5a (`interp`):  Execute verified CFG against `SimulatedHeap` with `isFreed` ICE checks
//!   Stage 5b (`codegen`): Compile verified CFG via Cranelift -> CLIF IR -> `.obj` -> standalone `.exe`

pub mod borrowck;
pub mod cfg;
pub mod codegen;
pub mod diag;
pub mod frontend;
pub mod interp;
pub mod sema;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use borrowck::AuditReport;
use cfg::ir::CfgProgram;
use codegen::{CodegenArtifact, CodegenOptions, OptLevel};
use diag::{Diagnostic, ErrorKind, SourceMap};
use frontend::ast::AstProgram;
use interp::vm::RunReport;
use sema::core_tree::CheckedProgram;

/// Options controlling inspection hooks, native code generation, and execution.
#[derive(Debug, Default, Clone)]
pub struct CompileOptions {
    pub dump_ast: bool,
    pub dump_core: bool,
    pub dump_types: bool,
    pub dump_cfg: bool,
    pub dump_dot: bool,
    pub trace_audit: bool,
    pub trace_heap: bool,
    pub dump_clif: bool,
    pub dump_asm: bool,
    pub dump_all: bool,
    pub dump_json: bool,
    pub check_only: bool,
    pub quiet_output: bool,
    /// Emit a standalone native executable at this path (Stage 5b).
    pub build_exe: Option<PathBuf>,
    /// Emit a raw native `.obj`/`.o` object file at this path (Stage 5b).
    pub emit_obj: Option<PathBuf>,
    /// Compile to a temporary native executable and execute it directly on the CPU.
    pub run_native: bool,
    /// Enable `ESCROW_DEBUG_HEAP=1` when executing via `--run-native`.
    pub debug_native_heap: bool,
    /// Cranelift optimization level (`none` or `speed`).
    pub opt_level: OptLevel,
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
    pub codegen_artifact: Option<CodegenArtifact>,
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

    // Stage 5b: Native Cranelift Codegen (if any native flag was requested)
    let wants_native = options.build_exe.is_some()
        || options.emit_obj.is_some()
        || options.run_native
        || options.dump_clif
        || options.dump_asm;

    let codegen_artifact = if wants_native {
        let cg_opts = CodegenOptions {
            opt_level: options.opt_level,
            capture_clif: options.dump_clif,
            capture_asm: options.dump_asm,
        };
        let artifact = codegen::compile_native(&cfgs, &cg_opts)?;

        if options.dump_clif && !options.dump_json {
            println!("{}", artifact.ir_text);
        }
        if options.dump_asm && !options.dump_json {
            println!("{}", artifact.asm_text);
        }
        if let Some(obj_path) = &options.emit_obj {
            codegen::write_object(&artifact, obj_path)?;
        }
        if let Some(exe_path) = &options.build_exe {
            codegen::linker::link_executable(&artifact.object_bytes, exe_path)?;
        }
        if options.run_native {
            run_native_temp(&artifact, options.debug_native_heap)?;
        }
        Some(artifact)
    } else {
        None
    };

    // Stage 5a: Interpret verified CFG against SimulatedHeap
    // Skip interpreter if `--check` or if native build/emit/run took over execution.
    let native_replaced_interp =
        options.build_exe.is_some() || options.emit_obj.is_some() || options.run_native;
    let run_report = if options.check_only || native_replaced_interp {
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
        codegen_artifact,
    })
}

fn run_native_temp(artifact: &CodegenArtifact, debug_heap: bool) -> Result<(), Diagnostic> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let ext = if cfg!(windows) { "exe" } else { "out" };
    let exe_path = std::env::temp_dir().join(format!(
        "escrow_run_{}_{}.{}",
        std::process::id(),
        stamp,
        ext
    ));

    codegen::linker::link_executable(&artifact.object_bytes, &exe_path)?;

    let mut cmd = Command::new(&exe_path);
    if debug_heap {
        cmd.env("ESCROW_DEBUG_HEAP", "1");
    }
    let status = cmd.status().map_err(|e| {
        Diagnostic::new(
            ErrorKind::InternalCompilerError,
            format!("failed to execute native binary '{}': {}", exe_path.display(), e),
            None,
        )
    });
    let _ = std::fs::remove_file(&exe_path);

    let status = status?;
    if !status.success() {
        return Err(Diagnostic::new(
            ErrorKind::InternalCompilerError,
            format!("native executable exited with status {}", status),
            None,
        ));
    }
    Ok(())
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
