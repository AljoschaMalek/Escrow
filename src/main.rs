//! CLI entry point for Escrow.
//!
//! Supported flags (planned):
//!   escrow <file.esc>                Compile, check, and run the program
//!   escrow <file.esc> --dump-cfg     Print the flowchart (CFG) as text
//!   escrow <file.esc> --dump-dot     Print the flowchart (CFG) as Graphviz .dot
//!   escrow <file.esc> --trace-audit  Print borrow-checker state after each instruction

use std::env;
use std::fs;
use std::process;

use escrow::{compile_and_run, CompileOptions};

fn main() {
    // PSEUDOCODE:
    // 1. Read CLI arguments: source file path + optional flags (--dump-cfg, --dump-dot, --trace-audit)
    // 2. Read the source file into a String
    // 3. Call escrow::compile_and_run(&source, options)
    // 4. If it returns Err(diagnostics), print them nicely and exit with code 1

    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        eprintln!("Usage: escrow <file.esc> [--dump-cfg] [--dump-dot] [--trace-audit]");
        process::exit(2);
    }

    let path = &args[1];
    let options = CompileOptions {
        dump_cfg: args.iter().any(|a| a == "--dump-cfg"),
        dump_dot: args.iter().any(|a| a == "--dump-dot"),
        trace_audit: args.iter().any(|a| a == "--trace-audit"),
    };

    let source = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Could not read '{}': {}", path, err);
            process::exit(1);
        }
    };

    if let Err(err) = compile_and_run(&source, &options) {
        eprintln!("{}", err);
        process::exit(1);
    }
}
