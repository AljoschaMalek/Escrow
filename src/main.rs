//! CLI entry point for Escrow.
//!
//! Usage:
//!   escrow <file.esc> [OPTIONS]
//!
//! Inspection & execution flags:
//!   --dump-ast     Print Stage 1 immutable AST with NodeIds
//!   --dump-core    Print Stage 2 desugared CoreTree
//!   --dump-types   Print Stage 2 TypeMap side table (with isCopyable & needsDrop)
//!   --dump-cfg     Print Stage 3 Control-Flow Graph (after Drop Elaboration)
//!   --dump-dot     Print Stage 3 CFG as Graphviz .dot (for SVG/PNG diagrams)
//!   --trace-audit  Print Stage 4 per-instruction Pass 1/2/3 borrow-checker table
//!   --trace-heap   Print Stage 5 simulated heap events & isFreed summary
//!   --dump-all     Enable all human-readable inspection dumps
//!   --dump-json    Emit a single structured JSON bundle of CFG, Audit, and Heap
//!   --check        Run Stages 1-4 only (skip Stage 5 execution)

use std::env;
use std::path::Path;
use std::process;

use escrow::{compile_and_run_file, CompileOptions};

fn print_usage() {
    eprintln!("Usage: escrow <file.esc> [OPTIONS]\n");
    eprintln!("Options:");
    eprintln!("  --dump-ast      Print Stage 1 immutable AST with NodeIds");
    eprintln!("  --dump-core     Print Stage 2 desugared CoreTree");
    eprintln!("  --dump-types    Print Stage 2 TypeMap (isCopyable & needsDrop)");
    eprintln!("  --dump-cfg      Print Stage 3 Control-Flow Graph as text");
    eprintln!("  --dump-dot      Print Stage 3 Control-Flow Graph as Graphviz .dot");
    eprintln!("  --trace-audit   Print Stage 4 borrow-checker state after every instruction");
    eprintln!("  --trace-heap    Print Stage 5 simulated heap trace & isFreed verification");
    eprintln!("  --dump-all      Print all stage dumps (AST, Core, Types, CFG, Audit, Heap)");
    eprintln!("  --dump-json     Emit structured JSON bundle for documentation/PDF tooling");
    eprintln!("  --check         Type-check and borrow-check only (do not run interpreter)");
    eprintln!("  -h, --help      Show this help message");
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 || args.iter().any(|a| a == "-h" || a == "--help") {
        print_usage();
        process::exit(if args.len() < 2 { 2 } else { 0 });
    }

    let mut file_path: Option<String> = None;
    let mut options = CompileOptions::default();

    for arg in &args[1..] {
        match arg.as_str() {
            "--dump-ast" => options.dump_ast = true,
            "--dump-core" => options.dump_core = true,
            "--dump-types" => options.dump_types = true,
            "--dump-cfg" => options.dump_cfg = true,
            "--dump-dot" => options.dump_dot = true,
            "--trace-audit" => options.trace_audit = true,
            "--trace-heap" => options.trace_heap = true,
            "--dump-all" => options.dump_all = true,
            "--dump-json" => options.dump_json = true,
            "--check" => options.check_only = true,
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
