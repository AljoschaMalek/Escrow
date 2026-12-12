//! Stage 3c: Inspection hook `--dump-cfg` and `--dump-dot`.
//! Prints the flowchart as human-readable text or Graphviz `.dot` format.
//! Active from: Slice 1.

use crate::cfg::ir::ProgramCfg;

/// Format all functions' CFGs as readable text blocks.
pub fn format_text(program: &ProgramCfg) -> String {
    // PSEUDOCODE:
    //   For each function in program.functions:
    //     print "fn <name>(<params>):"
    //     for each block in fn.blocks:
    //       print "  bb<id>:"
    //       for each inst in block.instructions:
    //         print "    <inst>"
    //       print "    <terminator>"
    todo!("Slice 1: implement cfg::dump::format_text")
}

/// Format all functions' CFGs as a Graphviz `.dot` directed graph.
pub fn format_dot(program: &ProgramCfg) -> String {
    // PSEUDOCODE:
    //   Emit `digraph escrow { ... }`
    //   One box node per BasicBlock listing its instructions
    //   Directed edges for Goto and Branch (labeled "true" / "false")
    todo!("Slice 1: implement cfg::dump::format_dot")
}
