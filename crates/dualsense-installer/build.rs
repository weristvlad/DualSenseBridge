use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=installer.manifest");
    println!("cargo:rerun-if-changed=installer.rc");
    println!("cargo:rerun-if-changed=../dualsense-win/assets/app.ico");
    println!("cargo:rerun-if-changed=../../dist/installer-stage/DualSenseBridge.exe");
    println!("cargo:rerun-if-changed=../../dist/installer-stage/opus.dll");
    println!("cargo:rerun-if-changed=../../dist/installer-stage/USBip-x64.exe");
    println!("cargo:rerun-if-changed=../../dist/installer-stage/HidHide-x64.exe");

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());

    if target_env == "msvc" {
        let manifest = manifest_dir.join("installer.manifest");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifest.display()
        );
    } else if target_env == "gnu" {
        let windres_candidates = [
            "x86_64-w64-mingw32-windres",
            "/opt/homebrew/bin/x86_64-w64-mingw32-windres",
            "windres",
        ];
        if let Some(windres) = windres_candidates.iter().find(|cmd| {
            Command::new(cmd)
                .arg("--version")
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        }) {
            let res_obj = out_dir.join("installer_res.o");
            let rc_path = manifest_dir.join("installer.rc");
            if let Ok(s) = Command::new(windres)
                .current_dir(&manifest_dir)
                .arg(&rc_path)
                .arg("-O")
                .arg("coff")
                .arg("-o")
                .arg(&res_obj)
                .status()
            {
                if s.success() {
                    println!("cargo:rustc-link-arg-bins={}", res_obj.display());
                }
            }
        }
    }
}
