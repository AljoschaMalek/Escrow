# Learning Rust by building Escrow

I want to understand how Rust decides whether a program may use, lend, transfer, or clean up a value. My way into that question is to build a small, working compiler one feature at a time. Its syntax can look familiar to a Python or TypeScript programmer. The part I want to reproduce faithfully is the reasoning behind an ownership error, down to the instruction where the compiler can explain its decision.

## The idea behind the project

The conversation began with Rust and C/C++ compilation. Two differences shape this project. The compiler follows module imports from a root file, much as Rust compiles a crate. It also lowers code into a simpler representation before checking ownership. Rust calls its mid-level representation MIR. Escrow uses a smaller equivalent that reads like a flowchart.

Consider a buffer lent to a reader. If the reader prints it and is finished, a writer can borrow the same buffer on the very next line. If the reader will print it *after* the writer borrows it, the two borrows conflict. The declarations can be identical in both programs. What changes the answer is which uses still lie ahead along the possible paths through the function. Building the flowchart, checker, and interpreter makes that decision visible.

## Build it in runnable slices

| Slice | Implement | What I can observe |
|---|---|---|
| 1. Execution | Integers, variables, functions, conditionals, and loops. Parse a program, lower it to basic blocks, and interpret it. | I can follow a branch or loop from source code to the instructions that run. |
| 2. Ownership | Heap-backed values, copy versus move, and automatic cleanup. | Passing a buffer by value transfers ownership. A later read fails, and only the owner cleans it up. |
| 3. Borrowing | Shared and exclusive references, last-use analysis, and access checks. | Moving a single use of a reference changes whether the checker accepts the program. |

The earlier roadmap leaves room for generics and basic traits, with a specialized copy of a generic function for each concrete type. Native code generation through Cranelift or C emission can follow the interpreter. The specification below defines the first three slices.

## Escrow specification

### 1. Core invariants

- Each owned value has one current owner. The compiler inserts cleanup at scope exits, and that cleanup runs when execution reaches the exit. Escrow needs neither a garbage collector nor a programmer-written free operation.
- Surface syntax is a teaching choice. Ownership and borrowing belong to the compiler's dle stages.
- Every syntax node has a unique integer ID. The syntax tree stays immutable, and later passes record information in separate tables keyed by node ID.
- All ownership and borrow checks run on a flat **control-flow graph** (CFG). A graph point identifies a particular step on a possible path through a function.

### 2. Surface language and types
 Escrow is a small, expression-oriented language. The following program illustrates the target behavior.

```text
fn main() {
    let buf = create_buffer(64);

    let r1 = view(buf);
    let r2 = view(buf);       // Two readers can share the buffer.
    print(r1);                // Last use of r1.
    print(r2);                // Last use of r2.

    let w = edit(buf);        // Both readers are finished.
    write(w, "hello");        // Last use of w.

    consume(buf);             // Ownership passes to the callee.
    // print(buf);            // Uncommenting this causes a use-after-move error.
}
```

| Type family | Rule |
|---|---|
| Primitives: `int`, `bool`, `void` | `isCopyable = true`. Assignment duplicates the value. |
| Owned values: `string`, `Buffer`, structs | `isCopyable = false` in Escrow. Assignment transfers ownership, as does passing the value to a consuming function. |
| References: `View<T>`, `Edit<T>` | Both refer to an existing value without taking ownership. `view(x)` grants shared read access. `edit(x)` grants exclusive read/write access. |

### 3. Compiler pipeline and contracts

#### Stage 1. Parse the program

Read the root source file and its imports. Resolve modules as a dependency graph. Produce an immutable `AstProgram` (abstract syntax tree) in which every node has a unique `NodeId: u32`.

#### Stage 2. Simplify and type-check

Turn `AstProgram` into a smaller `CoreTree` and a side table, `TypeMap: Map<NodeId, Type>`. Expand conveniences such as `for` loops, compound assignments like `+=`, and method calls into simpler constructs such as `while`, `if`, assignments, and ordinary calls. Resolve variable scopes, infer or check types, and attach an `isCopyable` flag to each type.

#### Stage 3. Build the flowchart

`CfgBuilder` takes the core tree and type table and produces `Map<FunctionId, ControlFlowGraph>`. Break nested expressions into steps with named temporaries such as `t0` and `t1`. Group straight-line instructions into **basic blocks**. Each block ends with one **terminator**, which tells the interpreter where execution goes next.

Emit `Copy` or `Move` according to the type. Insert `Free` for still-owned locals on every path that leaves their scope, including early returns and loop breaks. A local moved on one path and retained on another needs cleanup only on the path where it still owns the value.

**Flowchart instruction format**

```text
BasicBlock {
    id: BlockId
    instructions: List<Instruction>
    terminator: Terminator
}

Instruction =
    AssignConst(dest: Var, value: Literal)
  | Copy(dest: Var, src: Var)
  | Move(dest: Var, src: Var)
  | BorrowRead(dest: Var, target: Var)
  | BorrowWrite(dest: Var, target: Var)
  | Mutate(target: Var, value: Var)
  | Call(dest: Var, fn: FnId, args: List<Var>)
  | Free(target: Var)

Terminator =
    Goto(BlockId)
  | Branch(cond: Var, thenBlock: BlockId, elseBlock: BlockId)
  | Return(val: Var?)
```

Here `Free` represents compiler-inserted destruction, and the optional value in `Return` permits a function to return without a result.

#### Stage 4. Check ownership and borrowing

The `BorrowChecker` runs three passes in order over each function's graph. A reported error stops compilation.

| Pass | Direction and state | Rule |
|---|---|---|
| 1. Move analysis | Forward. Track `Uninit`, `Alive`, or `Moved` for each variable. | Reject reading, borrowing, or moving an uninitialized or moved value. Where branches rejoin, a move on either incoming path makes the value unavailable. |
| 2. Liveness analysis | Backward. Compute `Set<LiveVars>` at each `BlockPoint`. | Determine where each reference may still be used. This pass supplies the last-use information for the access check and emits no errors itself. |
| 3. Access audit | Forward. Track `ActiveBorrows` for each target variable. | A borrow lasts from creation while its reference remains live. Reject an exclusive borrow if any borrow is active, and reject a shared borrow if an exclusive borrow is active. Reject moving, directly mutating, or freeing the owner while borrowed. Writing through the active exclusive reference is permitted. |

#### Stage 5. Interpret the verified graph

The reference backend executes verified basic blocks against a simulated heap, `Map<Address, Value>`. In sanity-check mode, it tracks an `isFreed` flag for each allocation. Using a freed allocation or freeing it twice raises an **internal compiler error**. An accepted program reaching either condition exposes a bug in the compiler's safety checks or generated cleanup.

### 4. Inspection hooks

Every stage must produce a representation the learner can serialize and inspect. Two command-line options expose the reasoning most directly.

- `--dump-cfg` prints the flowchart instructions as readable text or a Graphviz `.dot` graph.
- `--trace-audit` prints variable states and active borrows after every instruction the checker examines. This lets the learner locate the move that invalidated a variable or the last use that ended a borrow.

### 5. Minimum acceptance suite

| Test | Program behavior | Expected result |
|---|---|---|
| Use after move | Pass an owned buffer to `consume(buf)`, then read `buf`. | **Reject.** The caller gave up ownership. |
| Conditional move | Move `buf` inside an `if` with no `else`, then read it after the branches rejoin. | **Reject.** One path reaches the read after a move. |
| Shared versus exclusive access | Create `r = view(buf)`, then `w = edit(buf)`, then use `r`. | **Reject.** The shared borrow is still live when the exclusive borrow begins. |
| Non-lexical lifetime | Create `r = view(buf)`, print `r` for the last time, then create `w = edit(buf)` in the same block. | **Accept.** The last use ends the shared borrow before the writer starts. |
| Deterministic cleanup | Return early while the function still owns three heap-backed locals. | **Accept and verify at runtime.** The interpreter observes all three allocations freed exactly once before exit. |
