//! Stage 5a: Simulated Heap with `is_freed` Sanity-Check Mode.
//! If a program accepted by Stage 4 ever reads freed memory or double-frees,
//! this raises an Internal Compiler Error (exposing a bug in our compiler!).
//! Active from: Slice 2.

use std::collections::HashMap;

use crate::diag::{Diagnostic, ErrorKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Address(pub u64);

#[derive(Debug, Clone)]
pub enum HeapValue {
    Str(String),
    Buffer(Vec<u8>),
}

#[derive(Debug, Clone)]
struct Slot {
    value: HeapValue,
    is_freed: bool,
}

#[derive(Debug, Default)]
pub struct Heap {
    next_addr: u64,
    slots: HashMap<Address, Slot>,
}

impl Heap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn alloc(&mut self, value: HeapValue) -> Address {
        // PSEUDOCODE:
        //   addr = Address(self.next_addr); self.next_addr += 1
        //   self.slots.insert(addr, Slot { value, is_freed: false })
        //   return addr
        todo!("Slice 2: implement Heap::alloc")
    }

    pub fn read(&self, addr: Address) -> Result<&HeapValue, Diagnostic> {
        // PSEUDOCODE:
        //   Look up slot[addr].
        //   If missing or slot.is_freed == true:
        //     return Err(Diagnostic::new(ErrorKind::InternalCompilerError, "use-after-free!", None))
        //   return Ok(&slot.value)
        let _ = ErrorKind::InternalCompilerError;
        todo!("Slice 2: implement Heap::read")
    }

    pub fn free(&mut self, addr: Address) -> Result<(), Diagnostic> {
        // PSEUDOCODE:
        //   Look up slot[addr].
        //   If missing or slot.is_freed == true:
        //     return Err(Diagnostic::new(ErrorKind::InternalCompilerError, "double-free!", None))
        //   slot.is_freed = true
        //   return Ok(())
        todo!("Slice 2: implement Heap::free")
    }

    /// Used by acceptance tests to assert every allocation was cleaned up.
    pub fn live_allocation_count(&self) -> usize {
        self.slots.values().filter(|s| !s.is_freed).count()
    }
}
