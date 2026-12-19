# Escrow Compiler Architecture & Guide Blueprint

> **Purpose:** This document maps every stage, data structure, dataflow equation, diagnostic code, and inspection hook in the `full-implementation` reference build of **Escrow**—designed so you can read the compiler like a textbook or feed its live `--dump-dot` / `--trace-audit` / `--dump-json` outputs straight into a PDF guide.

---

## 1. End-to-End 5-Stage Pipeline

```
  .esc source file(s)
         │
         ▼
┌─────────────────────────────────────────────────────────────────────────┐
│ Stage 1 — Frontend (`src/frontend/`)                                    │
│   lexer.rs   : UTF-8 source -> Tokens with byte Spans                   │
│   parser.rs  : Recursive-descent + module import DAG (cycle detection)  │
│   ast.rs     : Immutable AstProgram where every node has NodeId(u32)    │
│   Inspect    : --dump-ast                                               │
└─────────────────────────────────────────────────────────────────────────┘
         │
         ▼
┌─────────────────────────────────────────────────────────────────────────┐
│ Stage 2 — Simplify & Type-Check (`src/sema/`)                           │
│   core_tree.rs : Simplified CoreTree + Type + isCopyable + needsDrop    │
│   typecheck.rs : Desugar (`for`, `+=`, `x.m()`), resolve scopes -> VarId│
│                  Populate TypeMap: BTreeMap<NodeId, Type>               │
│   Inspect      : --dump-core, --dump-types                              │
└─────────────────────────────────────────────────────────────────────────┘
         │
         ▼
┌─────────────────────────────────────────────────────────────────────────┐
│ Stage 3 — Control-Flow Graph (`src/cfg/`)                               │
│   ir.rs      : Flat BasicBlocks, MIR-style CallArg(Copy|Move|Read),     │
│                Free + StorageDead markers, Terminators                  │
│   builder.rs : Flatten expressions -> temps, short-circuit &&/||,       │
│                LIFO scope-exit unwinds on return/break/continue         │
│   dump.rs    : --dump-cfg (text), --dump-dot (Graphviz), --dump-json    │
└─────────────────────────────────────────────────────────────────────────┘
         │
         ▼
┌─────────────────────────────────────────────────────────────────────────┐
│ Stage 4 — Borrow Checker (`src/borrowck/`)                              │
│   Pass 1   (moves.rs)    : Forward 5-state move/init dataflow           │
│   Pass 1.5 (moves.rs)    : Drop Elaboration (prune `free`, flag `free?`)│
│   Pass 2   (liveness.rs) : Backward NLL liveness (`live_before/after`)  │
│   Pass 3   (audit.rs)    : Forward access audit + loan provenance       │
│   Inspect                : --trace-audit, --dump-json                   │
└─────────────────────────────────────────────────────────────────────────┘
         │
         ▼
┌─────────────────────────────────────────────────────────────────────────┐
│ Stage 5a — Interpreter & Simulated Heap (`src/interp/`)                 │
│   vm.rs    : Execute verified BasicBlocks; stack slots hold drop flags  │
│   heap.rs  : SimulatedHeap with `is_freed` checks + recursive struct    │
│              drops + exit leak check (ICE001 / ICE002 / ICE003)         │
│   Inspect  : --trace-heap, --dump-json                                  │
├─────────────────────────────────────────────────────────────────────────┤
│ Stage 5b — Native Cranelift Backend (`src/codegen/`)                    │
│   layout.rs    : C-ABI sizeof/alignof/field offsets + CLIF types        │
│   cranelift.rs : CFG -> CLIF IR -> native x86-64/ARM64 `.obj` + glue    │
│   runtime.rs   : Embedded `escrow_rt.c` + optional ESCROW_DEBUG_HEAP=1  │
│   linker.rs    : Links `.obj` + `escrow_rt.c` -> standalone `.exe`      │
│   Inspect      : --dump-clif, --dump-asm, --emit-obj, --build,          │
│                  --run-native, --debug-heap, --opt none|speed           │
└─────────────────────────────────────────────────────────────────────────┘
```

---

## 2. Type System & Ownership Rules (`src/sema/core_tree.rs`)

| Type | `isCopyable` | `needsDrop` | Assignment / Argument Semantics |
|---|:---:|:---:|---|
| `int`, `bool`, `void` | `true` | `false` | Duplicated (`copy x`). Lives on stack. |
| `View<T>` | `true` | `false` | Shared read-only reference. Copying propagates loan provenance to the copy. |
| `Edit<T>` | `false` | `false` | Exclusive read/write reference. Moving transfers loan provenance to the destination. |
| `string`, `Buffer` | `false` | `true` | Heap-allocated owned value. Assignment/passing emits `move x`; scope exit emits `free x`. |
| `struct Name { ... }` | `false` | `true` | Heap-allocated owned record. `free` recursively drops any owned heap-backed fields. |

### Surface Sugar Desugared in Stage 2 (`src/sema/typecheck.rs`)
1. **Compound assignments:** `x += e` → `x = x + e` (likewise `-=`, `*=`, `/=`; works on locals and struct fields).
2. **Method calls:** `w.write("hi")` → `write(w, "hi")`, `r.len()` → `len(r)`, `c.bump(1)` → `bump(c, 1)`.
3. **Range `for` loops:** `for i in start..end { body }` → a `while true` loop guarded by a synthetic `__for_first` flag so `continue;` still increments `i` without skipping the step or looping forever.

---

## 3. Control-Flow Graph IR (`src/cfg/ir.rs`)

Every function lowers to a list of `BasicBlock`s (`bb0`, `bb1`, …), each containing flat `Instruction`s and one `Terminator`:

| Instruction | Text Form (`--dump-cfg`) | Ownership / Borrow Effect |
|---|---|---|
| `AssignConst` | `x = const 64` | Initializes `x` (`Alive`). Allocates heap entry for string literals. |
| `Copy` | `y = copy x` | Requires `x: Alive` and no active `Edit` on `x`. Propagates borrows if `x: View<T>`. |
| `Move` | `y = move x` | Requires `x: Alive` and **no** active borrows on `x`. Marks `x: Moved`. Transfers borrows if `x: Edit<T>`. |
| `BorrowRead` | `r = view(x)` | Requires `x: Alive` and no active `Edit` on `x`. Activates `r -> view(x)`. |
| `BorrowWrite` | `w = edit(x)` | Requires `x: Alive` and **no** active borrows on `x`. Activates `w -> edit(x)`. |
| `Mutate` | `*w = s` / `*w = move b` | Writing through an active `Edit<T>` is permitted (`through_ref = true`). Direct writes reject any active borrow on `target`. |
| `Call` | `d = call f(move a, copy b, read c)` | Explicit MIR-style `CallArg` modes checked left-to-right (catches `pair(buf, buf)` double-move!). |
| `Free` | `free x` / `free? x` | Compiler-inserted cleanup. `free?` uses a runtime drop flag when Pass 1 saw `MaybeMoved`. |
| `StorageDead` | `storage_dead x` | Zero-cost scope-exit marker. Rejects any still-live borrow of `x` (`E0503` dangling ref!). |

---

## 4. Inside Stage 4: The Three Borrow-Checker Passes

### Pass 1 — Forward Move & Initialization Analysis (`src/borrowck/moves.rs`)
Iterates a forward worklist to fixed point over the 5-state join semilattice:

```
              ┌──────────────┐
              │  MaybeMoved  │◄───────────────┐
              └──────▲───────┘                │
                     │                        │
        ┌────────────┴────────────┐     ┌─────┴──────┐
        │                         │     │ MaybeUninit│
   ┌────┴────┐               ┌────┴──┐  └─────▲──────┘
   │  Alive  │               │ Moved │        │
   └────┬────┘               └────┬──┘   ┌────┴───┐
        └─────────────────────────┴─────►│ Uninit │
                                         └────────┘
```

- **Why fixed-point matters:** Moving `buf` inside a `while` loop joins `Moved` (back-edge) with `Alive` (loop entry) → `MaybeMoved` at the loop header, rejecting the second iteration (`E0401`). If the loop body re-initializes `buf = create_buffer(...)` before the back-edge, the back-edge carries `Alive` and the loop is accepted!

### Pass 1.5 — Drop Elaboration (`src/borrowck/moves.rs`)
Inspects every `Free` emitted by `CfgBuilder` using Pass 1's converged state:
- `Alive` → keep unconditional `free x`.
- `Moved` or `Uninit` → **delete** `free x` (e.g., `buf` was moved into `consume(buf)`).
- `MaybeMoved` or `MaybeUninit` → rewrite to conditional `free? x` and mark `has_drop_flag = true` on `x` (e.g., `if flag { consume(buf); }`).

### Pass 2 — Backward Liveness Analysis (`src/borrowck/liveness.rs`)
Computes `live_before[bb][i]` and `live_after[bb][i]` backward to fixed point:

$$\text{live\_out}[B] = \bigcup_{S \in \text{succ}(B)} \text{live\_in}[S], \qquad \text{live\_before}[i] = (\text{live\_after}[i] \setminus \text{def}(i)) \cup \text{use}(i)$$

This pinpoints the exact **last use** of every reference—the core mechanism behind **Non-Lexical Lifetimes (NLL)**.

### Pass 3 — Forward Access Audit (`src/borrowck/audit.rs`)
Tracks active loans `{ holder -> kind(target) }` forward to fixed point, taking set union at merge points and **pruning** any loan whose `holder` is not in `live_before[point]`.

- **Loan provenance propagation:** On `r2 = copy r1` or `w2 = move w1`, every loan held by `r1`/`w1` is propagated to `r2`/`w2`. Even if `r1` dies immediately, `r2` keeps the loan alive until `r2`'s last use.
- **Dangling reference detection:** Because `CfgBuilder` emits `free x` + `storage_dead x` at every block/function exit, any borrow of `x` whose holder is still in `live_before` at `free x` or `storage_dead x` is immediately rejected with `E0503` (works for both heap `Buffer`s and stack `int`s!).

---

## 5. Worked Trace Example (NLL in Action)

Running `escrow examples/demo.esc --trace-audit` produces:

```text
  Pt    | Instruction                       | States (P1)                        | Live (P2)     | Active Borrows (P3)
  ------+-----------------------------------+------------------------------------+---------------+-------------------------------
   [ 1] | buf = call create_buffer(copy t0) | buf:Alive                          | {buf}         | {}
   [ 2] | r1 = view(buf)                    | buf:Alive, r1:Alive                | {buf, r1}     | {r1:view(buf)}
   [ 3] | r2 = view(buf)                    | buf:Alive, r1:Alive, r2:Alive      | {buf, r1, r2} | {r1:view(buf), r2:view(buf)}
   [ 4] | t1 = call print(read r1)          | buf:Alive, r1:Alive, r2:Alive      | {buf, r2}     | {r2:view(buf)}
   [ 5] | t2 = call print(read r2)          | buf:Alive, r1:Alive, r2:Alive      | {buf}         | {}
   [ 6] | w = edit(buf)                     | buf:Alive, r1:Alive, r2:Alive, w:A | {buf, w}      | {w:edit(buf)}
   [ 8] | *w = t3                           | buf:Alive, r1:Alive, r2:Alive, w:A | {buf, t3}     | {}
   [11] | t4 = call consume(move buf)       | buf:Moved, r1:Alive, r2:Alive, w:A | {}            | {}
```

Notice instruction `[5]` (`print(r2)`): `r2` drops out of `LiveAfter`, so `ActiveBorrows` becomes `{}`—allowing `[6] w = edit(buf)` in the exact same lexical block. Meanwhile, `[11]` moves `buf` into `consume`, so Drop Elaboration deletes `free buf` from `main` (`drops eliminated: 1`).

---

## 6. Diagnostic Code Catalog (`src/diag.rs`)

| Code | Stage | Meaning | Real Rust Equivalent |
|---|---|---|---|
| `E0101`–`E0105` | Lex | Unterminated comment/string, bad escape, invalid token | Lexer error |
| `E0201`–`E0212` | Parse | Syntax error, missing/cyclic module `import` | Parser / module resolution |
| `E0301`–`E0332` | Sema | Type mismatch, unknown symbol, mutate through `View<T>`, partial struct move (`E0326`) | `E0308`, `E0594`, `E0507` |
| `E0401` | Borrowck P1 | Use of moved or possibly-moved value | `E0382` |
| `E0402` | Borrowck P1 | Use of uninitialized or possibly-uninitialized variable | `E0381` |
| `E0403` | Borrowck P3 | Cannot move out of variable while borrowed | `E0505` |
| `E0501` | Borrowck P3 | Shared/exclusive borrow overlap or read while exclusively borrowed | `E0502` / `E0499` |
| `E0502` | Borrowck P3 | Direct mutation of owner while borrowed | `E0506` |
| `E0503` | Borrowck P3 | Value dropped / leaves scope while still borrowed (dangling reference) | `E0597` / `E0515` |
| `ICE001`–`ICE003` | Interp | Runtime use-after-free, double-free, or exit memory leak (always a compiler bug) | Miri UB error |

---

## 7. Escrow vs. Real Rust (`rustc`)

| Concept | Escrow | Real Rust (`rustc`) |
|---|---|---|
| Mid-level IR | Flat `BasicBlock` CFG (`src/cfg/ir.rs`) | MIR (`rustc_middle::mir`) |
| Copy vs. Move | `Type::is_copyable()` flag in `TypeMap` | Marker trait `Copy` |
| Conditional Cleanup | Pass 1.5 Drop Elaboration → `free?` + slot `initialized` flag | `elaborate_drops` MIR pass → stack drop flags |
| Borrow Lifetimes | Backward liveness (`liveness.rs`) + forward loan audit (`audit.rs`) | NLL constraint solver / Polonius (`loan_live_at`) |
| Struct Field Granularity | Whole-variable ownership (partial moves rejected with `E0326`) | Per-field MIR place projections (`_1.0`, `_1.1`) |
| References in Structs / Returns | Disallowed (no explicit lifetime annotations) | Explicit lifetime parameters (`'a`, elision rules) |
| Runtime Verification | `SimulatedHeap` + native `ESCROW_DEBUG_HEAP=1` (`ICE001`–`ICE003`) | Miri (Stacked/Tree Borrows) / ASan |
| Native Codegen | Cranelift backend (`src/codegen/cranelift.rs` → `.obj` → `.exe`) | `rustc_codegen_cranelift` / `rustc_codegen_llvm` |

---

## 8. Generating Artifacts for a PDF Guide

Every figure and trace table needed for a PDF guide can be generated straight from the CLI—zero manual transcription:

```bash
# 1. Render a function's CFG straight to SVG/PNG with Graphviz:
escrow tests/fixtures/slice2_drop_flag_conditional.esc --dump-dot > drop_flag.dot
dot -Tsvg drop_flag.dot -o drop_flag.svg

# 2. Capture aligned Markdown-ready borrow-checker tables + heap logs:
escrow examples/demo.esc --dump-all

# 3. Export a single structured JSON bundle (CFG + Audit + Heap + Stdout/Error)
#    for a Python/Typst/LaTeX PDF generator:
escrow examples/demo.esc --dump-json > demo_bundle.json
```

---

## 9. Clean Extension Points

Because every stage communicates exclusively via flat integer IDs (`NodeId`, `VarId`, `BlockId`, `FnId`, `StructId`) and immutable/clean IR boundaries:

1. **Generics & Traits (Monomorphization):** Add a type-parameter substitution pass between Stage 2 and Stage 3 that instantiates concrete `CoreFunction`s per concrete type tuple—Stages 3, 4, and 5 require zero changes.
2. **Per-Field Partial Moves & Disjoint Borrows:** Replace `VarId` in Pass 1 and Pass 3 with `Place { root: VarId, fields: Vec<String> }`.
3. **Additional Native Backends (`CodegenBackend` trait):** Cranelift native codegen (`src/codegen/cranelift.rs`) is already live—implement `CodegenBackend` to plug in LLVM, WebAssembly, or a C backend alongside it with zero changes to Stages 1–4.
