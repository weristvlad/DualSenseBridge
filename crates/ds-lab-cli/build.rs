use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=src/macos_hid.c");

    if cfg!(target_os = "macos") {
        let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
        let obj_path = out_dir.join("macos_hid.o");
        let lib_path = out_dir.join("libmacos_hid.a");

        let cc = env::var("CC").unwrap_or_else(|_| "clang".to_string());
        let status = Command::new(&cc)
            .args([
                "-c",
                "-O2",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-std=c11",
                "src/macos_hid.c",
                "-o",
            ])
            .arg(&obj_path)
            .status()
            .expect("failed to invoke clang to compile src/macos_hid.c");
        if !status.success() {
            panic!("C compiler failed compiling src/macos_hid.c (exit {status})");
        }

        if lib_path.exists() {
            let _ = std::fs::remove_file(&lib_path);
        }

        let ar = env::var("AR").unwrap_or_else(|_| "ar".to_string());
        let status = Command::new(&ar)
            .arg("rcs")
            .arg(&lib_path)
            .arg(&obj_path)
            .status()
            .expect("failed to invoke ar to archive libmacos_hid.a");
        if !status.success() {
            panic!("ar failed creating libmacos_hid.a (exit {status})");
        }

        println!("cargo:rustc-link-search=native={}", out_dir.display());
        println!("cargo:rustc-link-lib=static=macos_hid");
        println!("cargo:rustc-link-lib=framework=IOKit");
        println!("cargo:rustc-link-lib=framework=CoreFoundation");
    }
}
