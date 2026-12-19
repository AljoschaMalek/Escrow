//! Integration, acceptance, and red-team test suite for Escrow (Stages 1–5).

use std::path::Path;

use escrow::diag::{Diagnostic, ErrorKind};
use escrow::{
    borrowck, cfg, compile_and_run_detailed, compile_and_run_file, frontend, sema, CompileOptions,
    CompileResult,
};

fn quiet_opts() -> CompileOptions {
    CompileOptions {
        quiet_output: true,
        ..CompileOptions::default()
    }
}

fn run_fixture(name: &str) -> Result<CompileResult, Diagnostic> {
    let path = format!("tests/fixtures/{}", name);
    compile_and_run_file(Path::new(&path), &quiet_opts())
}

fn run_inline(src: &str) -> Result<CompileResult, Diagnostic> {
    compile_and_run_detailed("<test>", src, &quiet_opts())
}

// ============================================================================
// Minimum Acceptance Suite from `escrow.md`
// ============================================================================

#[test]
fn slice1_loops_and_functions() {
    let res = run_fixture("slice1_loops.esc").expect("slice1_loops should pass");
    let run = res.run_report.expect("should execute");
    assert_eq!(run.stdout, vec!["15"]);
    assert_eq!(run.heap_stats.live_at_exit, 0);
}

#[test]
fn slice2_rejects_use_after_move() {
    let err = run_fixture("slice2_use_after_move.esc").unwrap_err();
    assert_eq!(err.kind, ErrorKind::Ownership);
    assert_eq!(err.code, Some("E0401"));
}

#[test]
fn slice2_rejects_conditional_move() {
    let err = run_fixture("slice2_conditional_move.esc").unwrap_err();
    assert_eq!(err.kind, ErrorKind::Ownership);
    assert_eq!(err.code, Some("E0401"));
}

#[test]
fn slice2_deterministic_cleanup_on_early_return() {
    let res = run_fixture("slice2_deterministic_cleanup.esc")
        .expect("early return cleanup should pass");
    let run = res.run_report.expect("should execute");
    // All 3 heap-backed buffers must be allocated and freed exactly once before exit!
    assert_eq!(run.heap_stats.total_allocs, 3);
    assert_eq!(run.heap_stats.total_frees, 3);
    assert_eq!(run.heap_stats.live_at_exit, 0);
}

#[test]
fn slice3_rejects_shared_and_exclusive_conflict() {
    let err = run_fixture("slice3_borrow_conflict.esc").unwrap_err();
    assert_eq!(err.kind, ErrorKind::Borrow);
    assert_eq!(err.code, Some("E0501"));
}

#[test]
fn slice3_accepts_non_lexical_lifetime() {
    let res = run_fixture("slice3_nll_accept.esc").expect("NLL should accept");
    let run = res.run_report.expect("should execute");
    assert_eq!(run.heap_stats.live_at_exit, 0);
    assert_eq!(run.heap_stats.total_allocs, run.heap_stats.total_frees);
}

#[test]
fn demo_program_end_to_end() {
    let res = compile_and_run_file(Path::new("examples/demo.esc"), &quiet_opts())
        .expect("examples/demo.esc should pass");
    let run = res.run_report.expect("should execute");
    assert_eq!(
        run.stdout,
        vec![
            "Buffer(cap=64, \"\")",
            "Buffer(cap=64, \"\")",
            "Buffer(cap=64, \"hello\")",
        ]
    );
    assert_eq!(run.heap_stats.total_allocs, 2);
    assert_eq!(run.heap_stats.total_frees, 2);
    assert_eq!(run.heap_stats.live_at_exit, 0);
}

// ============================================================================
// Ownership, Drop Elaboration & Loop Move Tests
// ============================================================================

#[test]
fn slice2_rejects_move_inside_loop() {
    let err = run_fixture("slice2_move_in_loop.esc").unwrap_err();
    assert_eq!(err.kind, ErrorKind::Ownership);
    assert_eq!(err.code, Some("E0401"));
}

#[test]
fn slice2_accepts_move_in_loop_when_reinitialized() {
    let src = r#"
        fn consume(b: Buffer) { print(b); }
        fn main() {
            let buf = create_buffer(16);
            let i = 0;
            while i < 2 {
                consume(buf);
                buf = create_buffer(16);
                i += 1;
            }
        }
    "#;
    let res = run_inline(src).expect("reinit inside loop should accept");
    let run = res.run_report.unwrap();
    assert_eq!(run.heap_stats.total_allocs, 3);
    assert_eq!(run.heap_stats.total_frees, 3);
    assert_eq!(run.heap_stats.live_at_exit, 0);
}

#[test]
fn slice2_conditional_move_uses_drop_flag_cleanly() {
    let res = run_fixture("slice2_drop_flag_conditional.esc")
        .expect("conditional move without later use should pass via drop flag");
    let run = res.run_report.unwrap();
    assert_eq!(run.heap_stats.total_allocs, 2);
    assert_eq!(run.heap_stats.total_frees, 2);
    assert_eq!(run.heap_stats.live_at_exit, 0);
    // Verify Drop Elaboration marked at least one drop flag on `maybe_consume`!
    let maybe_fn = res
        .cfgs
        .functions
        .iter()
        .find(|f| f.name == "maybe_consume")
        .unwrap();
    assert!(maybe_fn.vars.iter().any(|v| v.has_drop_flag));
}

#[test]
fn slice2_overwrite_and_reinit_after_move_has_no_leaks_or_double_frees() {
    let src = r#"
        fn consume(b: Buffer) { print(b); }
        fn main() {
            let b = create_buffer(8);
            b = create_buffer(16);   // old cap-8 must be freed
            consume(b);              // cap-16 moved & freed inside consume
            b = create_buffer(32);   // reinit after move (must NOT double-free cap-16)
            print(b);
        }
    "#;
    let res = run_inline(src).expect("overwrite & reinit should succeed");
    let run = res.run_report.unwrap();
    assert_eq!(run.heap_stats.total_allocs, 3);
    assert_eq!(run.heap_stats.total_frees, 3);
    assert_eq!(run.heap_stats.live_at_exit, 0);
}

#[test]
fn slice2_rejects_double_move_in_single_call() {
    let src = r#"
        fn pair(a: Buffer, b: Buffer) {
            print(a);
            print(b);
        }
        fn main() {
            let buf = create_buffer(16);
            pair(buf, buf);
        }
    "#;
    let err = run_inline(src).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Ownership);
    assert_eq!(err.code, Some("E0401"));
}

#[test]
fn slice2_rejects_uninitialized_read() {
    let src = r#"
        fn main() {
            let b: Buffer;
            print(b);
        }
    "#;
    let err = run_inline(src).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Ownership);
    assert_eq!(err.code, Some("E0402"));
}

// ============================================================================
// Borrowing, NLL, Provenance & Red-Team Tests
// ============================================================================

#[test]
fn slice3_rejects_dangling_ref_escaping_block() {
    let err = run_fixture("slice3_dangling_block.esc").unwrap_err();
    assert_eq!(err.kind, ErrorKind::Borrow);
    assert_eq!(err.code, Some("E0503"));
}

#[test]
fn slice3_rejects_dangling_stack_int_ref_escaping_block() {
    let src = r#"
        fn main() {
            let r: View<int>;
            {
                let x = 42;
                r = view(x);
            }
            print(r);
        }
    "#;
    let err = run_inline(src).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Borrow);
    assert_eq!(err.code, Some("E0503"));
}

#[test]
fn slice3_rejects_returning_ref_to_local() {
    let src = r#"
        fn bad() -> View<Buffer> {
            let b = create_buffer(16);
            return view(b);
        }
        fn main() {
            let r = bad();
            print(r);
        }
    "#;
    let err = run_inline(src).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Borrow);
    assert_eq!(err.code, Some("E0503"));
}

#[test]
fn slice3_rejects_provenance_alias_conflict() {
    let err = run_fixture("slice3_alias_provenance_conflict.esc").unwrap_err();
    assert_eq!(err.kind, ErrorKind::Borrow);
    assert_eq!(err.code, Some("E0501"));
}

#[test]
fn slice3_rejects_move_while_borrowed() {
    let src = r#"
        fn consume(b: Buffer) { print(b); }
        fn main() {
            let buf = create_buffer(64);
            let r = view(buf);
            consume(buf);
            print(r);
        }
    "#;
    let err = run_inline(src).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Ownership);
    assert_eq!(err.code, Some("E0403"));
}

#[test]
fn slice3_rejects_direct_mutate_while_borrowed() {
    let src = r#"
        fn main() {
            let x = 10;
            let r = view(x);
            x = 20;
            print(read(r));
        }
    "#;
    let err = run_inline(src).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Borrow);
    assert_eq!(err.code, Some("E0502"));
}

#[test]
fn slice3_rejects_direct_read_while_exclusively_borrowed() {
    let src = r#"
        fn main() {
            let buf = create_buffer(32);
            let w = edit(buf);
            print(buf);
            write(w, "hi");
        }
    "#;
    let err = run_inline(src).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Borrow);
    assert_eq!(err.code, Some("E0501"));
}

#[test]
fn slice3_rejects_conditional_borrow_merge_conflict() {
    let src = r#"
        fn main() {
            let a = create_buffer(16);
            let b = create_buffer(32);
            let r = view(a);
            if false {
                r = view(b);
            }
            let w = edit(a);
            write(w, "oops");
            print(r);
        }
    "#;
    let err = run_inline(src).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Borrow);
    assert_eq!(err.code, Some("E0501"));
}

#[test]
fn slice3_set_through_edit_replaces_owned_buffer_without_leak() {
    let src = r#"
        fn main() {
            let a = create_buffer(8);
            let b = create_buffer(16);
            let w = edit(a);
            set(w, b);
            print(a);
        }
    "#;
    let res = run_inline(src).expect("set through Edit<Buffer> should succeed");
    let run = res.run_report.unwrap();
    assert_eq!(run.stdout, vec!["Buffer(cap=16, \"\")"]);
    assert_eq!(run.heap_stats.total_allocs, 2);
    assert_eq!(run.heap_stats.total_frees, 2);
    assert_eq!(run.heap_stats.live_at_exit, 0);
}

#[test]
fn slice3_structs_for_loops_and_method_sugar() {
    let res = run_fixture("slice3_structs_and_sugar.esc")
        .expect("structs, for loops, and method sugar should pass");
    let run = res.run_report.unwrap();
    assert_eq!(run.stdout, vec!["15"]);
    assert_eq!(run.heap_stats.live_at_exit, 0);
    assert_eq!(run.heap_stats.total_allocs, run.heap_stats.total_frees);
}

#[test]
fn slice3_rejects_partial_move_of_non_copyable_struct_field() {
    let src = r#"
        struct Holder { buf: Buffer }
        fn main() {
            let h = Holder { buf: create_buffer(8) };
            let b = h.buf;
            print(b);
        }
    "#;
    let err = run_inline(src).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Type);
    assert_eq!(err.code, Some("E0326"));
}

#[test]
fn slice3_rejects_mutating_field_through_shared_view() {
    let src = r#"
        struct Point { x: int, y: int }
        fn main() {
            let p = Point { x: 1, y: 2 };
            let r = view(p);
            r.x = 10;
        }
    "#;
    let err = run_inline(src).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Type);
    assert_eq!(err.code, Some("E0316"));
}

// ============================================================================
// Module Imports & Inspection Hooks Tests
// ============================================================================

#[test]
fn multi_file_import_resolution() {
    let res = run_fixture("modules_root.esc").expect("multi-file import should pass");
    let run = res.run_report.unwrap();
    assert_eq!(run.stdout, vec!["Buffer(cap=64, \"from_module\")"]);
    assert_eq!(run.heap_stats.live_at_exit, 0);
}

#[test]
fn primes_first_100_interpreter() {
    let res = run_fixture("primes_100.esc").expect("primes_100 should pass");
    let run = res.run_report.expect("should execute");
    assert_eq!(run.stdout.len(), 100);
    assert_eq!(run.stdout[0], "2");
    assert_eq!(run.stdout[9], "29");
    assert_eq!(run.stdout[24], "97");
    assert_eq!(run.stdout[99], "541");
    assert_eq!(run.heap_stats.live_at_exit, 0);
}

#[test]
fn all_inspection_dumpers_produce_structured_output() {
    let res = compile_and_run_file(Path::new("examples/demo.esc"), &quiet_opts()).unwrap();
    let ast_txt = frontend::format_ast(&res.ast);
    let core_txt = sema::format_core(&res.checked);
    let types_txt = sema::format_types(&res.checked);
    let cfg_txt = cfg::dump::format_text(&res.cfgs);
    let dot_txt = cfg::dump::format_dot(&res.cfgs);
    let cfg_json = cfg::dump::format_json(&res.cfgs);
    let audit_txt = borrowck::format_trace(&res.audit_report, &res.cfgs);
    let audit_json = borrowck::format_trace_json(&res.audit_report, &res.cfgs);
    let run = res.run_report.unwrap();

    assert!(ast_txt.contains("Fn #"));
    assert!(core_txt.contains("fn main"));
    assert!(types_txt.contains("isCopyable"));
    assert!(cfg_txt.contains("call consume(move buf)"));
    assert!(dot_txt.starts_with("digraph EscrowCFG {"));
    assert!(cfg_json.contains("\"functions\":"));
    assert!(audit_txt.contains("Active Borrows (P3)"));
    assert!(audit_json.contains("\"drops_eliminated\": 1"));
    assert!(run.heap_trace_text.contains("isFreed verified: OK"));
}
