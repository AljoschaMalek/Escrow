//! CLI entry point for Escrow.
//!
//! Usage:
//!   escrow <file.esc> [OPTIONS]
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
//!
//! Execution & native build flags:
//!   --check           Run Stages 1-4 only (skip Stage 5 execution)
//!   --build <path>    Compile via Cranelift and link a standalone native executable
//!   --emit-obj <path> Compile via Cranelift and write a raw .obj/.o object file
//!   --run-native      Compile to a native executable and run it directly on the CPU
//!   --debug-heap      Enable ESCROW_DEBUG_HEAP=1 sanity checks during --run-native
//!   --opt <lvl>       Cranelift optimization level: `none` or `speed` (default: speed)

use std::env;
use std::path::{Path, PathBuf};
use std::process;

use escrow::codegen::OptLevel;
use escrow::{compile_and_run_file, CompileOptions};

fn print_usage() {
    eprintln!("Usage: escrow <file.esc> [OPTIONS]\n");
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
    eprintln!("  --dump-all         Print all stage dumps (AST, Core, Types, CFG, Audit, Heap)");
    eprintln!("  --dump-json        Emit structured JSON bundle for documentation/PDF tooling");
    eprintln!("\nExecution & native compilation options:");
    eprintln!("  --check            Type-check and borrow-check only (do not run interpreter)");
    eprintln!("  --build <out.exe>  Compile via Cranelift and link a standalone native executable");
    eprintln!("  --emit-obj <out>   Compile via Cranelift and emit a raw native object file");
    eprintln!("  --run-native       Compile to a native binary and execute it directly on CPU");
    eprintln!("  --debug-heap       Enable native ESCROW_DEBUG_HEAP=1 leak/UAF checks (--run-native)");
    eprintln!("  --opt <none|speed> Set Cranelift optimization level (default: speed)");
    eprintln!("  -h, --help         Show this help message");
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 || args.iter().any(|a| a == "-h" || a == "--help") {
        print_usage();
        process::exit(if args.len() < 2 { 2 } else { 0 });
    }

    let mut file_path: Option<String> = None;
    let mut options = CompileOptions::default();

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
            "--run-native" => options.run_native = true,
            "--debug-heap" => options.debug_native_heap = true,
            "--build" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("`--build` requires an output executable path");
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
                        eprintln!("Unknown `--opt` level '{}'; expected `none` or `speed`", other);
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

    if let Err(err) = compile_and_run_file(Path::new(&path), &options) {
        if !options.dump_json {
            eprintln!("{}", err);
        }
        process::exit(1);
    }
}
