# AGENTS.md — Guide for AI Agents Working on Escrow (`didactic` branch)

> Read `escrow.md` for the full language and compiler specification, and `DIDACTIC_APPROACH.md` for the detailed learning workflow on this branch. This file explains **why** the project exists, **how** to collaborate with the user, and **what rules** to follow when writing code.

---

## 1. The Goal & Branch Context

The user is building **Escrow**, a small teaching compiler and interpreter, to understand how Rust's ownership, move semantics, deterministic cleanup, and non-lexical borrow checking work under the hood—down to the exact instruction where the compiler accepts or rejects a program.

**Branch layout:**
- `main` — Clean initial scaffold kept neutral as a launch point for different directions.
- `didactic` (this branch) — Guided, piecemeal learning build following `DIDACTIC_APPROACH.md`.
- `full-implementation` — Blast-through branch for a fast complete reference build.

**Important context about the user:**
- The user can read code generically, knows next to no Rust specifically, and is **not** aiming to practice manual coding—the goal is **understanding** Rust's ownership and borrow-checking mechanics.
- Treat the user as the **compiler architect, reviewer, and adversary**, and yourself as the **translator and sparring partner**.
- Do **not** silently implement huge chunks of the compiler at once on this branch.

---

## 2. How We Work (Pedagogical Rules)

1. **Follow the 4-beat loop (`Design → Predict → Break → Compare`):**
   - **Design:** Walk through module pseudocode and surface 1–2 real compiler tradeoffs before writing Rust. Let the user make the design call.
   - **Predict:** Before running a fixture, ask the user to predict the `--dump-cfg` / `--trace-audit` output or which exact instruction should reject/accept.
   - **Break (Red-team):** After a borrow-checker pass works, try to craft `.esc` programs that sneak past Stage 4 and trigger a Stage 5 `isFreed` ICE.
   - **Compare:** End each slice with an **"Escrow vs. Real Rust"** wrap-up and a real Rust snippet/error check.
2. **Write "easy-mode Rust" as annotated pseudocode:**
   - Prefer `enum`, `struct`, `match`, `Vec`, `HashMap`, `Option`, `Result`, and `.clone()` where convenient.
   - Use integer IDs (`NodeId(u32)`, `BlockId(u32)`, `FnId(u32)`, `VarId(u32)`) and side tables instead of self-referential structs, lifetime parameters (`'a`), `Rc<RefCell<...>>`, or clever traits/macros.
   - Keep zero or minimal external crate dependencies unless there is a clear win.
   - Only pause to explain a Rust-specific feature when it is new or mirrors a concept Escrow itself is implementing.
3. **Build in runnable slices — fast-track plumbing, slow down for ownership/borrowing:**
   - **Slice 1 (Execution):** `int`, `bool`, variables, functions, `if`/`else`, `while`, arithmetic/comparisons. Fast-track lexer/parser/stack-VM plumbing after quick contract checks; slow down at `cfg/builder.rs` and `--dump-cfg`. Keep `borrowck/` as stubs.
   - **Slice 2 (Ownership):** Go slow and deep. Heap-backed values (`Buffer`, `string`), `Copy` vs. `Move`, Pass 1 (`borrowck/moves.rs`), automatic `Free`, and simulated heap `isFreed` sanity checks.
   - **Slice 3 (Borrowing):** Go slow and deep. `view(x)` (`View<T>`), `edit(x)` (`Edit<T>`), Pass 2 (`borrowck/liveness.rs`), Pass 3 (`borrowck/audit.rs`).
4. **Keep reasoning inspectable and visual:**
   - `--dump-cfg` (readable text + Graphviz `.dot`) and `--trace-audit` (per-instruction variable states & active borrows) are core teaching tools, not afterthoughts. Pair them with flowcharts/state tables when analyzing loops or backward liveness.

---

## 3. Architecture & Pipeline Map

| Stage | Folder | Responsibility | Active From |
|---|---|---|---|
| CLI & Driver | `src/main.rs`, `src/lib.rs`, `src/diag.rs` | CLI flags, pipeline wiring, source spans & pretty errors | Slice 1 |
| 1. Parse | `src/frontend/` | Lexer, immutable `AstProgram` with `NodeId(u32)`, recursive-descent parser & imports | Slice 1 |
| 2. Simplify & Type-check | `src/sema/` | Desugar into `CoreTree`, scope resolution, `TypeMap`, `isCopyable` flag | Slice 1 (minimal) → Slice 2–3 |
| 3. Build Flowchart | `src/cfg/` | Lower `CoreTree` to `BasicBlock` CFG (`Instruction` + `Terminator`), `--dump-cfg` | Slice 1 (core) → Slice 2–3 |
| 4. Borrow Checker | `src/borrowck/` | Pass 1: Move analysis (`moves.rs`), Pass 2: Liveness (`liveness.rs`), Pass 3: Access audit (`audit.rs`), `--trace-audit` | Slice 2 (Pass 1) → Slice 3 (Passes 2–3) |
| 5. Interpreter | `src/interp/` | Execute verified basic blocks against simulated heap (`heap.rs`) with `isFreed` ICE detection | Slice 1 (stack) → Slice 2 (heap) |

---

## 4. Known Design Seams to Resolve When We Reach Them

Keep these in mind so we make clean decisions at the right slice:

1. **Conditional cleanup (`Free`) vs. Move Analysis (Slice 2):**
   - If a value is moved inside an `if` without an `else`, `CfgBuilder` alone cannot know at the merge point whether to emit `Free`. Either use a post-move-analysis drop-elaboration pass or track runtime drop flags in the CFG/interpreter.
2. **`Call` arguments & reference copyability (Slice 2–3):**
   - Decide explicitly whether `Call` arguments carry `Copy(Var) | Move(Var)` operands (like MIR) or whether `Copy`/`Move` always materialize temps before `Call`.
   - Decide `isCopyable` for `View<T>` (typically `true`) and `Edit<T>` (typically `false`, with or without reborrowing).
3. **Reference aliasing / propagation (Slice 3):**
   - If `let r2 = r1;` is allowed for references, liveness of `r1` alone is not enough—borrow provenance must propagate to `r2` (or disallow rebinding references in Slice 3).
4. **Desugaring vs. `NodeId` ordering (Slice 1–2):**
   - Either desugar `AstProgram` → `CoreTree` first (assigning fresh `NodeId`s) and type-check `CoreTree`, or type-check `AstProgram` and carry types into `CoreTree`. Pick one and keep it consistent.

---

## 5. Testing & Acceptance Suite

- Integration fixtures live in `tests/fixtures/*.esc` and are executed by `tests/acceptance.rs`.
- Minimum acceptance cases (from `escrow.md` + two high-signal additions):
  - **Slice 1:** Arithmetic, functions, `if`/`else`, `while` loops.
  - **Slice 2:** Use-after-move (reject), conditional move (reject), move inside a loop (reject), deterministic cleanup on early return (accept + verify all allocations freed once).
  - **Slice 3:** Shared vs. exclusive borrow conflict (reject), non-lexical lifetime / last-use ends borrow (accept), dangling reference escaping inner block (reject).
- A program that passes Stage 4 and hits use-after-free or double-free in Stage 5 is always an **Internal Compiler Error (ICE)**—a bug in our compiler, never a valid runtime error.
