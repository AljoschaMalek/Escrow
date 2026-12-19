//! Native Cranelift Backend Differential Tests (Stage 5a Interpreter vs. Stage 5b Native `.exe`).
//!
//! Each test compiles an Escrow program to a real standalone native executable using
//! Cranelift + the system linker, executes it directly on the host CPU with
//! `ESCROW_DEBUG_HEAP=1` (verifying zero native leaks, zero double-frees, and zero UAFs),
//! and asserts that native `stdout` matches the Stage 5a interpreter byte-for-byte.

use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use escrow::codegen::{self, CodegenOptions, OptLevel};
use escrow::{compile_and_run_detailed, compile_and_run_file, CompileOptions};

static UNIQUE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_exe_path(tag: &str) -> std::path::PathBuf {
    let n = UNIQUE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let ext = if cfg!(windows) { "exe" } else { "out" };
    std::env::temp_dir().join(format!(
        "escrow_native_test_{}_{}_{}.{}",
        tag,
        std::process::id(),
        n,
        ext
    ))
}

fn assert_native_matches_interp_file(tag: &str, path: &str) {
    let interp_opts = CompileOptions {
        quiet_output: true,
        ..CompileOptions::default()
    };
    let interp_res = compile_and_run_file(Path::new(path), &interp_opts)
        .unwrap_or_else(|e| panic!("interpreter failed on {}: {}", path, e));
    let expected_lines = interp_res.run_report.expect("interp ran").stdout;

    let exe = temp_exe_path(tag);
    let artifact = codegen::build_executable(&interp_res.cfgs, &exe, &CodegenOptions::default())
        .unwrap_or_else(|e| panic!("native build failed on {}: {}", path, e));
    assert!(!artifact.object_bytes.is_empty());

    let output = Command::new(&exe)
        .env("ESCROW_DEBUG_HEAP", "1")
        .output()
        .expect("native executable should launch");
    let _ = std::fs::remove_file(&exe);

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "native exe failed for {} (status={}): stderr={}",
        path,
        output.status,
        stderr
    );
    let actual_raw = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
    let actual_lines: Vec<String> = if actual_raw.is_empty() {
        Vec::new()
    } else {
        actual_raw
            .trim_end_matches('\n')
            .split('\n')
            .map(String::from)
            .collect()
    };
    assert_eq!(
        actual_lines, expected_lines,
        "native stdout diverged from interpreter on {}",
        path
    );
}

fn assert_native_matches_interp_inline(tag: &str, source: &str) {
    let interp_opts = CompileOptions {
        quiet_output: true,
        ..CompileOptions::default()
    };
    let interp_res = compile_and_run_detailed(tag, source, &interp_opts)
        .unwrap_or_else(|e| panic!("interpreter failed on {}: {}", tag, e));
    let expected_lines = interp_res.run_report.expect("interp ran").stdout;

    let exe = temp_exe_path(tag);
    codegen::build_executable(&interp_res.cfgs, &exe, &CodegenOptions::default())
        .unwrap_or_else(|e| panic!("native build failed on {}: {}", tag, e));

    let output = Command::new(&exe)
        .env("ESCROW_DEBUG_HEAP", "1")
        .output()
        .expect("native executable should launch");
    let _ = std::fs::remove_file(&exe);

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "native exe failed for {} (status={}): stderr={}",
        tag,
        output.status,
        stderr
    );
    let actual_raw = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
    let actual_lines: Vec<String> = if actual_raw.is_empty() {
        Vec::new()
    } else {
        actual_raw
            .trim_end_matches('\n')
            .split('\n')
            .map(String::from)
            .collect()
    };
    assert_eq!(actual_lines, expected_lines);
}

#[test]
fn native_demo_matches_interpreter() {
    assert_native_matches_interp_file("demo", "examples/demo.esc");
}

#[test]
fn native_slice1_loops_matches_interpreter() {
    assert_native_matches_interp_file("loops", "tests/fixtures/slice1_loops.esc");
}

#[test]
fn native_slice2_deterministic_cleanup_has_zero_leaks() {
    assert_native_matches_interp_file("cleanup", "tests/fixtures/slice2_deterministic_cleanup.esc");
}

#[test]
fn native_slice2_drop_flag_conditional_matches_interpreter() {
    assert_native_matches_interp_file(
        "drop_flag",
        "tests/fixtures/slice2_drop_flag_conditional.esc",
    );
}

#[test]
fn native_slice3_nll_accept_matches_interpreter() {
    assert_native_matches_interp_file("nll", "tests/fixtures/slice3_nll_accept.esc");
}

#[test]
fn native_slice3_structs_and_sugar_matches_interpreter() {
    assert_native_matches_interp_file("structs", "tests/fixtures/slice3_structs_and_sugar.esc");
}

#[test]
fn native_multi_file_modules_matches_interpreter() {
    assert_native_matches_interp_file("modules", "tests/fixtures/modules_root.esc");
}

#[test]
fn native_set_through_edit_replaces_buffer_and_primitives_cleanly() {
    let src = r#"
        fn main() {
            let x = 10;
            let wx = edit(x);
            set(wx, 42);
            let rx = view(x);
            assert(read(rx) == 42);
            print(read(rx));

            let a = create_buffer(8);
            let b = create_buffer(24);
            let wb = edit(b);
            write(wb, "swapped");
            let wa = edit(a);
            set(wa, b);
            print(a);
            assert(len(a) == 7);
        }
    "#;
    assert_native_matches_interp_inline("set_edit", src);
}

#[test]
fn native_overwrite_reinit_and_loop_reinit_zero_leaks() {
    let src = r#"
        fn consume(b: Buffer) {
            print(b);
        }
        fn main() {
            let buf = create_buffer(8);
            buf = create_buffer(16);
            consume(buf);
            buf = create_buffer(32);

            let i = 0;
            while i < 3 {
                consume(buf);
                buf = create_buffer(32 + i);
                i += 1;
            }
            print(buf);
        }
    "#;
    assert_native_matches_interp_inline("loop_reinit", src);
}

#[test]
fn native_nested_struct_print_and_recursive_drop() {
    let src = r#"
        struct Inner {
            tag: string,
            flag: bool,
        }
        struct Outer {
            id: int,
            inner: Inner,
            buf: Buffer,
        }
        fn main() {
            let b = create_buffer(16);
            let w = edit(b);
            write(w, "hi");
            let o = Outer {
                id: 7,
                inner: Inner { tag: "alpha", flag: true },
                buf: b,
            };
            print(o);
            o.id = 99;
            o.inner = Inner { tag: "beta", flag: false };
            print(o);
        }
    "#;
    assert_native_matches_interp_inline("nested_struct", src);
}

#[test]
fn native_recursion_logic_and_string_equality() {
    let src = r#"
        fn fib(n: int) -> int {
            if n <= 1 {
                return n;
            }
            return fib(n - 1) + fib(n - 2);
        }
        fn main() {
            let f = fib(10);
            print(f);
            assert(f == 55);

            let a = "hello";
            let b = "hello";
            let c = "world";
            assert(a == b && a != c);
            assert(!(a == c) || false);
            print(a == b);
            print(-f);
        }
    "#;
    assert_native_matches_interp_inline("rec_logic", src);
}

#[test]
fn native_primes_100_matches_interpreter() {
    assert_native_matches_interp_file("primes_100", "tests/fixtures/primes_100.esc");
}

#[test]
fn native_clif_and_asm_dumps_work_at_both_opt_levels() {
    let opts = CompileOptions {
        check_only: true,
        dump_clif: true,
        dump_asm: true,
        opt_level: OptLevel::Speed,
        ..CompileOptions::default()
    };
    let res = compile_and_run_file(Path::new("examples/demo.esc"), &opts).unwrap();
    let art = res.codegen_artifact.expect("codegen artifact produced");
    assert!(art.ir_text.contains("function u0:0"));
    assert!(art.ir_text.contains("stack_addr"));
    assert!(art.asm_text.contains("ret"));
    assert!(!art.object_bytes.is_empty());

    // Also verify OptLevel::None compiles cleanly
    let art_none = codegen::compile_native(
        &res.cfgs,
        &CodegenOptions {
            opt_level: OptLevel::None,
            capture_clif: true,
            capture_asm: true,
        },
    )
    .unwrap();
    assert!(!art_none.object_bytes.is_empty());
}
