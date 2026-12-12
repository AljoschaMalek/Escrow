//! Escrow compiler library — wires Stages 1 through 5 together.

// Keep compiler warnings quiet while modules are still pseudocode stubs.
// We can remove this once Slice 1 is implemented.
#![allow(dead_code, unused_variables)]

pub mod borrowck;
pub mod cfg;
pub mod diag;
pub mod frontend;
pub mod interp;
pub mod sema;

use diag::Diagnostic;

/// Options controlling inspection hooks and runtime behavior.
#[derive(Debug, Default, Clone)]
pub struct CompileOptions {
    pub dump_cfg: bool,
    pub dump_dot: bool,
    pub trace_audit: bool,
}

/// Runs the full 5-stage Escrow pipeline on a source string.
pub fn compile_and_run(source: &str, options: &CompileOptions) -> Result<(), Diagnostic> {
    // PSEUDOCODE (full pipeline):
    //   Stage 1: ast       = frontend::parse(source)?
    //   Stage 2: (core, types) = sema::analyze(&ast)?
    //   Stage 3: cfgs      = cfg::build(&core, &types)?
    //            if options.dump_cfg -> print cfg::dump::format_text(&cfgs)
    //            if options.dump_dot -> print cfg::dump::format_dot(&cfgs)
    //   Stage 4: borrowck::check(&cfgs, options.trace_audit)?
    //   Stage 5: interp::run(&cfgs)?

    let ast = frontend::parse(source)?;
    let checked = sema::analyze(&ast)?;
    let cfgs = cfg::build(&checked)?;

    if options.dump_cfg {
        println!("{}", cfg::dump::format_text(&cfgs));
    }
    if options.dump_dot {
        println!("{}", cfg::dump::format_dot(&cfgs));
    }

    borrowck::check(&cfgs, options.trace_audit)?;
    interp::run(&cfgs)?;

    Ok(())
}
