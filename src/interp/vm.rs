//! Stage 5b: Virtual Machine — executes verified `BasicBlock`s step-by-step.
//! Active from: Slice 1.

use crate::cfg::ir::ProgramCfg;
use crate::diag::Diagnostic;
use crate::interp::heap::Address;

#[derive(Debug, Clone)]
pub enum RuntimeValue {
    Int(i64),
    Bool(bool),
    Void,
    // Slice 2:
    HeapRef(Address),
    // Slice 3:
    Borrow(Address),
}

pub fn execute(program: &ProgramCfg) -> Result<(), Diagnostic> {
    // PSEUDOCODE:
    //   1. Create `heap = Heap::new()`
    //   2. Find `main` function (program.entry)
    //   3. Call `exec_fn(main, args=[], &mut heap)`:
    //        - Create local frame: `vars: HashMap<VarId, RuntimeValue>`
    //        - Bind params into `vars`
    //        - `current_block = cfg.entry_block`
    //        - Loop:
    //            Execute each instruction in `cfg.blocks[current_block]`:
    //              AssignConst -> vars[dest] = literal
    //              Copy        -> vars[dest] = vars[src].clone()
    //              Move        -> vars[dest] = vars.remove(src)
    //              BorrowRead/Write -> vars[dest] = Borrow(addr_of(target))
    //              Mutate      -> update value
    //              Call        -> dispatch built-ins (print, create_buffer, write) or recurse exec_fn
    //              Free        -> heap.free(addr)?
    //            Follow terminator:
    //              Goto(next)            -> current_block = next
    //              Branch(c, then, else) -> current_block = if vars[c] == true { then } else { else }
    //              Return(val)           -> return val
    //   4. (Optional check in Slice 2) assert heap.live_allocation_count() == 0
    todo!("Slice 1: implement interp::vm::execute")
}
