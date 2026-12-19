//! CLI entry point for Escrow (`escrow`).
//!
//! Behaves like `gcc` / `rustc` by default:
//!   escrow primes.esc                  Compile to native `primes.exe` (or `primes` on Unix)
//!   escrow primes.esc -o out.exe       Compile to native `out.exe`
//!   escrow primes.esc --run            Compile natively and run directly on CPU
//!   escrow primes.esc --interp         Run on the Stage 5a simulated-heap interpreter
//!   escrow primes.esc --check          Type-check & borrow-check only (no output binary)
//!
//! Inspection flags:
//!   --dump-ast        Print Stage 1 immutable AST with NodeIds
//!   --dump-core       Print Stage 2 desugared CoreTree
//!   --dump-types      Print Stage 2 TypeMap side table (with isCopyable & needsDrop)
//!   --dump-cfg        Print Stage 3 Control-Flow Graph (after Drop Elaboration)
//!   --dump-dot        Print Stage 3 CFG as Graphviz .dot (for SVG/PNG diagrams)
//!   --trace-audit     Print Stage 4 per-instruction Pass 1/2/3 borrow-checker table
//!   --trace-heap      Print Stage 5a simulated heap events & isFreed summary
//!   --dump-clif       Print Stage 5b Cranelift IR (CLIF)
//!   --dump-asm        Print Stage 5b disassembled native x86-64/ARM64 assembly
//!   --dump-all        Enable all human-readable Stages 1-5a inspection dumps
//!   --dump-json       Emit a single structured JSON bundle of CFG, Audit, and Heap

use std::env;
use std::path::{Path, PathBuf};
use std::process;

use escrow::codegen::OptLevel;
use escrow::{compile_and_run_file, CompileOptions};

fn print_usage() {
    eprintln!("Escrow — Ownership & Borrow-Checked Native Compiler\n");
    eprintln!("Usage:");
    eprintln!("  escrow <file.esc>                  Compile to native <file>.exe (gcc/rustc style)");
    eprintln!("  escrow <file.esc> -o <out.exe>     Compile to native executable at <out.exe>");
    eprintln!("  escrow <file.esc> --run            Compile natively and execute on CPU");
    eprintln!("  escrow <file.esc> --interp         Run on Stage 5a simulated-heap interpreter");
    eprintln!("  escrow <file.esc> --check          Type-check and borrow-check only\n");
    eprintln!("Native compilation options:");
    eprintln!("  -o, --build <path> Output path for the standalone native executable");
    eprintln!("  --emit-obj <path>  Emit raw native COFF/ELF object file (.obj/.o)");
    eprintln!("  --run, --run-native Compile to a native binary and execute it immediately");
    eprintln!("  --debug-heap       Enable native ESCROW_DEBUG_HEAP=1 leak/UAF checks (--run)");
    eprintln!("  --opt <none|speed> Cranelift optimization level (default: speed)\n");
    eprintln!("Inspection options:");
    eprintln!("  --dump-ast         Print Stage 1 immutable AST with NodeIds");
    eprintln!("  --dump-core        Print Stage 2 desugared CoreTree");
    eprintln!("  --dump-types       Print Stage 2 TypeMap (isCopyable & needsDrop)");
    eprintln!("  --dump-cfg         Print Stage 3 Control-Flow Graph as text");
    eprintln!("  --dump-dot         Print Stage 3 Control-Flow Graph as Graphviz .dot");
    eprintln!("  --trace-audit      Print Stage 4 borrow-checker state after every instruction");
    eprintln!("  --trace-heap       Print Stage 5a simulated heap trace & isFreed verification");
    eprintln!("  --dump-clif        Print Stage 5b Cranelift IR (CLIF)");
    eprintln!("  --dump-asm         Print Stage 5b native disassembled machine code");
    eprintln!("  --dump-all         Print all Stages 1-5a inspection dumps");
    eprintln!("  --dump-json        Emit structured JSON bundle for documentation/PDF tooling");
    eprintln!("  -V, --version      Print compiler version");
    eprintln!("  -h, --help         Show this help message");
}

fn default_exe_path(input: &Path) -> PathBuf {
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("a");
    if cfg!(windows) {
        PathBuf::from(format!("{}.exe", stem))
    } else {
        PathBuf::from(stem)
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 || args.iter().any(|a| a == "-h" || a == "--help") {
        print_usage();
        process::exit(if args.len() < 2 { 2 } else { 0 });
    }
    if args.iter().any(|a| a == "-V" || a == "--version") {
        println!("escrow {} (Cranelift native backend)", env!("CARGO_PKG_VERSION"));
        return;
    }

    let mut file_path: Option<String> = None;
    let mut options = CompileOptions::default();
    let mut explicit_interp = false;

    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "--dump-ast" => options.dump_ast = true,
            "--dump-core" => options.dump_core = true,
            "--dump-types" => options.dump_types = true,
            "--dump-cfg" => options.dump_cfg = true,
            "--dump-dot" => options.dump_dot = true,
            "--trace-audit" => options.trace_audit = true,
            "--trace-heap" => options.trace_heap = true,
            "--dump-clif" => options.dump_clif = true,
            "--dump-asm" => options.dump_asm = true,
            "--dump-all" => options.dump_all = true,
            "--dump-json" => options.dump_json = true,
            "--check" => options.check_only = true,
            "--interp" => explicit_interp = true,
            "--run" | "--run-native" => options.run_native = true,
            "--debug-heap" => options.debug_native_heap = true,
            "-o" | "--build" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("`{}` requires an output executable path", args[i - 1]);
                    process::exit(2);
                }
                options.build_exe = Some(PathBuf::from(&args[i]));
            }
            "--emit-obj" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("`--emit-obj` requires an output object file path");
                    process::exit(2);
                }
                options.emit_obj = Some(PathBuf::from(&args[i]));
            }
            "--opt" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("`--opt` requires `none` or `speed`");
                    process::exit(2);
                }
                options.opt_level = match args[i].as_str() {
                    "none" => OptLevel::None,
                    "speed" => OptLevel::Speed,
                    other => {
                        eprintln!(
                            "Unknown `--opt` level '{}'; expected `none` or `speed`",
                            other
                        );
                        process::exit(2);
                    }
                };
            }
            other if other.starts_with('-') => {
                eprintln!("Unknown option '{}'", other);
                print_usage();
                process::exit(2);
            }
            path => {
                if file_path.is_some() {
                    eprintln!("Unexpected extra positional argument '{}'", path);
                    process::exit(2);
                }
                file_path = Some(path.to_string());
            }
        }
        i += 1;
    }

    let Some(path) = file_path else {
        eprintln!("Missing input .esc file");
        print_usage();
        process::exit(2);
    };

    let input_path = Path::new(&path);

    // Decide default mode when no explicit action flag (`-o`, `--build`, `--emit-obj`, `--run`,
    // `--interp`, `--check`) was given:
    // - If heap/full-pipeline inspection flags (`--trace-heap`, `--dump-all`, `--dump-json`) are
    //   present, run the Stage 5a interpreter so those inspection traces work out of the box.
    // - If static dump flags (`--dump-ast/core/types/cfg/dot/clif/asm` or `--trace-audit`) are
    //   present without `-o`/`--build`/`--run`, run in check/dump mode (no stray `.exe` on disk).
    // - Otherwise (`escrow primes.esc`), compile natively to `<stem>.exe` like `gcc`/`rustc`!
    let has_explicit_action = options.build_exe.is_some()
        || options.emit_obj.is_some()
        || options.run_native
        || options.check_only
        || explicit_interp;

    if !has_explicit_action {
        let wants_interp_trace = options.trace_heap || options.dump_all || options.dump_json;
        let wants_static_dump = options.dump_ast
            || options.dump_core
            || options.dump_types
            || options.dump_cfg
            || options.dump_dot
            || options.trace_audit
            || options.dump_clif
            || options.dump_asm;

        if wants_interp_trace {
            // Leave build_exe = None & check_only = false -> runs Stage 5a interpreter.
        } else if wants_static_dump {
            options.check_only = true;
        } else {
            options.build_exe = Some(default_exe_path(input_path));
        }
    }

    if let Err(err) = compile_and_run_file(input_path, &options) {
        if !options.dump_json {
            eprintln!("{}", err);
        }
        process::exit(1);
    }
}
