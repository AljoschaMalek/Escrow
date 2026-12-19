//! Stage 5b (Linker) — Links a Cranelift `.obj` + `escrow_rt.c` into a standalone executable.
//!
//! Auto-detects an installed system C compiler/linker (`gcc`, `clang`, or `cc`), compiles
//! the embedded `escrow_rt.c` runtime, and links it with the Cranelift object file into a
//! native executable (`.exe` on Windows, ELF on Linux, Mach-O on macOS).

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::codegen::runtime::RUNTIME_C_SOURCE;
use crate::diag::{Diagnostic, ErrorKind};

/// Embedded Windows `.ico` icon compiled into every native Escrow executable on Windows.
#[cfg(windows)]
const EXE_ICON_BYTES: &[u8] = include_bytes!("../../assets/icons/escrow_exe.ico");

/// Link `object_bytes` (a COFF/ELF/Mach-O object file) with `escrow_rt.c` into `output_exe`.
pub fn link_executable(object_bytes: &[u8], output_exe: &Path) -> Result<(), Diagnostic> {
    let compiler = find_c_linker()?;

    // Use a unique temporary directory per invocation so parallel tests never race on temp files.
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    let temp_dir = std::env::temp_dir().join(format!("escrow_link_{}_{}", pid, stamp));
    fs::create_dir_all(&temp_dir).map_err(|e| {
        Diagnostic::new(
            ErrorKind::InternalCompilerError,
            format!("failed to create temp link dir: {}", e),
            None,
        )
    })?;

    let obj_ext = if cfg!(windows) { "obj" } else { "o" };
    let prog_obj = temp_dir.join(format!("program.{}", obj_ext));
    let rt_c = temp_dir.join("escrow_rt.c");

    let link_result = (|| -> Result<(), Diagnostic> {
        fs::write(&prog_obj, object_bytes).map_err(|e| {
            Diagnostic::new(
                ErrorKind::InternalCompilerError,
                format!("failed to write object file '{}': {}", prog_obj.display(), e),
                None,
            )
        })?;
        fs::write(&rt_c, RUNTIME_C_SOURCE).map_err(|e| {
            Diagnostic::new(
                ErrorKind::InternalCompilerError,
                format!("failed to write runtime C source: {}", e),
                None,
            )
        })?;

        if let Some(parent) = output_exe.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|e| {
                    Diagnostic::new(
                        ErrorKind::InternalCompilerError,
                        format!(
                            "failed to create output directory '{}': {}",
                            parent.display(),
                            e
                        ),
                        None,
                    )
                })?;
            }
        }

        let mut cmd = Command::new(&compiler);
        cmd.arg("-O2").arg(&prog_obj).arg(&rt_c);

        // On Windows, embed Escrow's native `.ico` resource into the output `.exe` if `windres` is available.
        #[cfg(windows)]
        if let Some(icon_obj) = compile_windows_icon_resource(&temp_dir) {
            cmd.arg(icon_obj);
        }

        let output = cmd
            .arg("-o")
            .arg(output_exe)
            .output()
            .map_err(|e| {
                Diagnostic::new(
                    ErrorKind::InternalCompilerError,
                    format!("failed to invoke linker '{}': {}", compiler, e),
                    None,
                )
            })?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            return Err(Diagnostic::new(
                ErrorKind::InternalCompilerError,
                format!(
                    "native link failed ({}):\n{}\n{}",
                    compiler,
                    stdout.trim(),
                    stderr.trim()
                ),
                None,
            ));
        }

        Ok(())
    })();

    // Clean up temporary build directory regardless of link outcome.
    let _ = fs::remove_dir_all(&temp_dir);
    link_result
}

fn find_c_linker() -> Result<String, Diagnostic> {
    let candidates = if cfg!(windows) {
        &["gcc", "clang", "cc"][..]
    } else {
        &["cc", "clang", "gcc"][..]
    };

    for cand in candidates {
        if let Ok(out) = Command::new(cand).arg("--version").output() {
            if out.status.success() {
                return Ok((*cand).to_string());
            }
        }
    }

    Err(Diagnostic::new(
        ErrorKind::InternalCompilerError,
        "no C linker (`gcc`, `clang`, or `cc`) found on PATH; use `--emit-obj` to output the raw object file",
        None,
    ))
}

#[cfg(windows)]
fn compile_windows_icon_resource(temp_dir: &Path) -> Option<std::path::PathBuf> {
    let ico_path = temp_dir.join("escrow_exe.ico");
    let rc_path = temp_dir.join("escrow_icon.rc");
    let res_obj = temp_dir.join("escrow_icon.o");

    fs::write(&ico_path, EXE_ICON_BYTES).ok()?;
    let ico_rc = ico_path.to_string_lossy().replace('\\', "/");
    fs::write(&rc_path, format!("1 ICON \"{}\"\n", ico_rc)).ok()?;

    let status = Command::new("windres")
        .arg(&rc_path)
        .arg("-O")
        .arg("coff")
        .arg("-o")
        .arg(&res_obj)
        .status()
        .ok()?;

    if status.success() && res_obj.exists() {
        Some(res_obj)
    } else {
        None
    }
}
