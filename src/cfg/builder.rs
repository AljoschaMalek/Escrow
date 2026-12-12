//! Stage 3b: CfgBuilder — lowers `CoreProgram` + `TypeMap` into BasicBlocks.
//! Active from: Slice 1 (branches & loops) -> Slice 2 (Copy/Move/Free) -> Slice 3 (Borrows).

use crate::cfg::ir::ProgramCfg;
use crate::diag::Diagnostic;
use crate::sema::CheckedProgram;

pub fn build_program(checked: &CheckedProgram) -> Result<ProgramCfg, Diagnostic> {
    // PSEUDOCODE:
    //   For each function in `checked.core`:
    //     1. Create entry BasicBlock (bb0) and make it `current_block`
    //     2. Track a scope stack of owned locals so we know what to `Free` on scope exit (Slice 2)
    //     3. Lower each statement:
    //        - `let x = expr`:
    //            tmp = lower_expr(expr)
    //            emit Copy(x, tmp) if ty.is_copyable() else Move(x, tmp)
    //        - `if cond { then } else { else }`:
    //            cond_var = lower_expr(cond)
    //            create then_bb, else_bb, join_bb
    //            terminate current_block with Branch(cond_var, then_bb, else_bb)
    //            lower then_bb -> terminate with Goto(join_bb)
    //            lower else_bb -> terminate with Goto(join_bb)
    //            current_block = join_bb
    //        - `while cond { body }`:
    //            create header_bb, body_bb, exit_bb
    //            terminate current_block with Goto(header_bb)
    //            in header_bb: cond_var = lower_expr(cond); terminate with Branch(cond_var, body_bb, exit_bb)
    //            in body_bb: lower body -> terminate with Goto(header_bb)
    //            current_block = exit_bb
    //        - `return expr`:
    //            val = lower_expr(expr)
    //            emit Free for still-owned locals in active scopes (Slice 2)
    //            terminate current_block with Return(val)
    //     4. Ensure final block terminates cleanly with Return(None)
    todo!("Slice 1: implement cfg::builder::build_program")
}
