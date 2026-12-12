//! Integration tests corresponding to the Minimum Acceptance Suite in `escrow.md`.
//! Each test starts `#[ignore]`d and gets enabled as we finish its slice.

use escrow::{compile_and_run, CompileOptions};

fn run_fixture(name: &str) -> Result<(), escrow::diag::Diagnostic> {
    let path = format!("tests/fixtures/{}", name);
    let source = std::fs::read_to_string(&path).expect("fixture file should exist");
    compile_and_run(&source, &CompileOptions::default())
}

#[test]
#[ignore = "Slice 1 not implemented yet"]
fn slice1_loops_and_functions() {
    assert!(run_fixture("slice1_loops.esc").is_ok());
}

#[test]
#[ignore = "Slice 2 not implemented yet"]
fn slice2_rejects_use_after_move() {
    assert!(run_fixture("slice2_use_after_move.esc").is_err());
}

#[test]
#[ignore = "Slice 2 not implemented yet"]
fn slice2_rejects_conditional_move() {
    assert!(run_fixture("slice2_conditional_move.esc").is_err());
}

#[test]
#[ignore = "Slice 2 not implemented yet"]
fn slice2_deterministic_cleanup_on_early_return() {
    assert!(run_fixture("slice2_deterministic_cleanup.esc").is_ok());
}

#[test]
#[ignore = "Slice 3 not implemented yet"]
fn slice3_rejects_shared_and_exclusive_conflict() {
    assert!(run_fixture("slice3_borrow_conflict.esc").is_err());
}

#[test]
#[ignore = "Slice 3 not implemented yet"]
fn slice3_accepts_non_lexical_lifetime() {
    assert!(run_fixture("slice3_nll_accept.esc").is_ok());
}
