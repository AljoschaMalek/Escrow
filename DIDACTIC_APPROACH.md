# Didactic Approach (`didactic` branch)

> Learning workflow for the `didactic` branch of Escrow.
> Companion to `escrow.md` (language & compiler specification) and `AGENTS.md` (engineering & collaboration rules).

---

## 1. Branch Strategy

- **`main`** — Clean scaffold and neutral launch point (`Initial Escrow project scaffold`). Kept untouched so we can branch off into different directions at any time.
- **`didactic`** (this branch) — The **guided learning build**. Built piecemeal, slice by slice, using the workflow below. The goal here is deep understanding of how Rust's ownership, moves, deterministic cleanup, and non-lexical borrow checking work—not practicing manual Rust typing.
- **`full-implementation`** — The "blast-through" branch. Used to build the complete working compiler/interpreter quickly as a runnable reference and playground.

---

## 2. Role Split: Architect & Adversary vs. Translator

Manual coding is not the goal; **understanding code and compiler reasoning** is.

- **Learner (You):** Compiler architect, design decision-maker, predictor, and red-team tester. You own the mental model, invariants, and edge cases.
- **AI Agent:** Translator and sparring partner. Surfaces real design tradeoffs, turns agreed pseudocode into readable "easy-mode Rust", and runs experiments/visualizations.

---

## 3. The Core Loop (Design → Predict → Break → Compare)

For every interesting stage or pass on `didactic`, follow this 4-beat loop:

1. **Design (Pseudocode & Tradeoffs):**
   - Review the module's pseudocode before writing any Rust.
   - Explicitly resolve 1–2 real compiler design seams (for example: *"If `buf` is moved inside an `if` with no `else`, where does `Free` go?"* or *"Should `Call` operands carry `Copy`/`Move` directly or materialize temps?"*).
2. **Predict Before Running:**
   - Before executing a test fixture (`.esc`), predict what `--dump-cfg` or `--trace-audit` should show—or whether a program should be accepted or rejected, and at **which exact instruction**.
3. **Break Our Own Compiler (Red-Teaming):**
   - Stage 5's interpreter tracks `isFreed` on simulated heap allocations and raises an **ICE (Internal Compiler Error)** on any use-after-free or double-free.
   - After a pass works, actively try to craft sneaky `.esc` programs that slip past Stage 4 (Borrow Checker) and trigger an ICE in Stage 5. Every exploit exposes a real edge case that `rustc` had to solve.
4. **Compare ("Escrow vs. Real Rust"):**
   - At the end of each slice, compare what Escrow reproduced faithfully (MIR basic blocks, move tracking, drop elaboration, NLL backward liveness) against what real `rustc` adds (function-boundary lifetimes, partial struct moves, interior mutability, Polonius).
   - Read a real Rust snippet + `rustc` error message to verify the mental model transfers directly to reading real Rust.

---

## 4. Pacing by Slice

Spend brainpower where Rust's unique ideas live, not on generic compiler plumbing:

- **Slice 1 (Execution — `frontend/`, minimal `sema/`, `cfg/`, stack `interp/`):**
  - **Fast-track the plumbing** (lexer, parser, basic stack VM): agree on the AST/CFG contracts quickly and get a runnable pipeline early.
  - **Slow down at `cfg/builder.rs` and `--dump-cfg`** so control-flow lowering (flattening expressions, basic blocks, branches, loops) is crystal clear before Slice 2.
- **Slice 2 (Ownership — Heap, `Copy` vs. `Move`, `borrowck/moves.rs`, `Free`):**
  - Go slow and deep. Focus on forward dataflow to fixpoint across branches/loops, conditional moves, drop elaboration (`Free`), and heap `isFreed` ICE verification.
- **Slice 3 (Borrowing — `View<T>`, `Edit<T>`, `borrowck/liveness.rs`, `borrowck/audit.rs`):**
  - Go slow and deep. Focus on backward liveness propagation (why NLL is backward), active borrow sets, last-use ending a borrow, and reference aliasing/escaping.

---

## 5. Inspection & Visualization First

The compiler's explanations are the primary output on `didactic`:

- Use `--dump-cfg` (readable text) and `--dump-dot` (Graphviz) to inspect lowered flowcharts.
- Use `--trace-audit` to watch variable states (`Uninit` / `Alive` / `Moved`) and `ActiveBorrows` evolve instruction by instruction.
- Complement terminal traces with visual diagrams/tables whenever tracking multi-block dataflow (especially loops and backward liveness).

---

## 6. Reading Rust as Annotated Pseudocode

- Stick to "easy-mode Rust" (`enum`, `struct`, `match`, `Vec`, `HashMap`, `Option`, `Result`, integer IDs, `.clone()`).
- Treat the Rust code as a clean translation of the pseudocode rather than a syntax drill.
- Only pause to explain a Rust-specific feature when it is new or when it mirrors a concept Escrow itself is implementing.
