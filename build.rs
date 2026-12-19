//! Build script: embeds `assets/icons/escrow_exe.ico` into `escrow.exe` on Windows via `windres`.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/icons/escrow_exe.ico");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico_path = manifest_dir.join("assets").join("icons").join("escrow_exe.ico");
    if !ico_path.exists() {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc_path = out_dir.join("escrow_icon.rc");
    let obj_path = out_dir.join("escrow_icon.o");

    // Use forward slashes in the .rc string literal so windres parses Windows paths cleanly.
    let ico_rc = ico_path.to_string_lossy().replace('\\', "/");
    let rc_content = format!("1 ICON \"{}\"\n", ico_rc);
    if fs::write(&rc_path, rc_content).is_err() {
        return;
    }

    let status = Command::new("windres")
        .arg(&rc_path)
        .arg("-O")
        .arg("coff")
        .arg("-o")
        .arg(&obj_path)
        .status();

    if let Ok(st) = status {
        if st.success() {
            println!("cargo:rustc-link-arg-bin=escrow={}", obj_path.display());
        }
    }
}
