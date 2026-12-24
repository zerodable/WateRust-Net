use std::env;
use std::path::PathBuf;

fn collect_c_files(dir: &PathBuf, out: &mut Vec<PathBuf>, exclude_names: &[&str]) {
    if !dir.exists() {
        return;
    }
    let entries = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) => {
            println!("cargo:warning=Gagal membaca direktori {}: {e}", dir.display());
            return;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) == Some("c") {
            let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if exclude_names.iter().any(|ex| ex.eq_ignore_ascii_case(fname)) {
                continue;
            }
            out.push(path);
        }
    }
}

fn main() {
    println!("cargo::rustc-check-cfg=cfg(epanet_stub)");

    let target_os_env = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    if target_os_env == "windows" && target_env == "msvc" {
        println!("cargo:rustc-link-arg-bin=waterust-net=/EXPORT:NvOptimusEnablement,DATA");
        println!("cargo:rustc-link-arg-bin=waterust-net=/EXPORT:AmdPowerXpressRequestHighPerformance,DATA");

        // Embed icon.ico into waterust-net.exe so Windows Explorer, Taskbar & Alt-Tab show the app icon
        let ico_path = manifest_dir.join("icon.ico");
        println!("cargo:rerun-if-changed=icon.ico");
        if ico_path.exists() {
            let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
            let rc_path = out_dir.join("waterust_icon.rc");
            let res_path = out_dir.join("waterust_icon.res");
            let ico_escaped = ico_path.to_string_lossy().replace('\\', "\\\\");
            let rc_content = format!("1 ICON \"{}\"\r\n", ico_escaped);
            if std::fs::write(&rc_path, rc_content).is_ok() {
                let mut rc_bin = PathBuf::from("rc.exe");
                if std::process::Command::new(&rc_bin).arg("/?").output().is_err() {
                    if let Ok(kits) = std::fs::read_dir(r"C:\Program Files (x86)\Windows Kits\10\bin") {
                        let mut vers: Vec<PathBuf> = kits
                            .flatten()
                            .map(|e| e.path().join("x64").join("rc.exe"))
                            .filter(|p| p.exists())
                            .collect();
                        vers.sort();
                        if let Some(latest) = vers.pop() {
                            rc_bin = latest;
                        }
                    }
                }
                if let Ok(st) = std::process::Command::new(&rc_bin)
                    .args(["/nologo", "/fo"])
                    .arg(&res_path)
                    .arg(&rc_path)
                    .status()
                {
                    if st.success() && res_path.exists() {
                        println!("cargo:rustc-link-arg-bin=waterust-net={}", res_path.display());
                    }
                }
            }
        }
    }

    let epanet_dir = manifest_dir.join("native/epanet");
    let include_dir = epanet_dir.join("include");
    let src_dir = epanet_dir.join("src");
    let util_dir = src_dir.join("util");
    let outfile_dir = epanet_dir.join("outfile");

    println!("cargo:rerun-if-changed=native/epanet/include");
    println!("cargo:rerun-if-changed=native/epanet/src");
    println!("cargo:rerun-if-changed=native/epanet/src/util");
    println!("cargo:rerun-if-env-changed=EPANET_USE_LEGACY_C");

    let use_legacy_c = env::var("EPANET_USE_LEGACY_C").is_ok();
    let exclude_src: &[&str] = if use_legacy_c {
        &["epanet.c"]
    } else {
        &["epanet2.c"]
    };

    let mut c_files: Vec<PathBuf> = Vec::new();
    collect_c_files(&src_dir, &mut c_files, exclude_src);
    collect_c_files(&util_dir, &mut c_files, &[]);

    let header_22 = include_dir.join("epanet2_2.h");
    let header_main = if header_22.exists() {
        header_22
    } else {
        include_dir.join("epanet2.h")
    };

    if !header_main.exists() || c_files.is_empty() {
        println!(
            "cargo:warning=Source OWA-EPANET belum ada di native/epanet/. Mengaktifkan epanet_stub."
        );
        println!("cargo:rustc-cfg=epanet_stub");
        return;
    }

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();

    let mut build = cc::Build::new();
    build
        .include(&include_dir)
        .include(&src_dir)
        .include(&util_dir)
        .warnings(false)
        .define("_CRT_SECURE_NO_DEPRECATE", None)
        .define("epanet2_EXPORTS", None);

    if outfile_dir.join("include").exists() {
        build.include(outfile_dir.join("include"));
    }

    if target_os == "windows" {
        build.define("DLLEXPORT", Some(""));
        if target_env == "msvc" {
            build.static_crt(true);
        }
    }

    for f in &c_files {
        build.file(f);
    }
    build.compile("epanet2");

    let mut bindgen_builder = bindgen::Builder::default()
        .header(header_main.to_string_lossy())
        .clang_arg(format!("-I{}", include_dir.display()))
        .clang_arg(format!("-I{}", src_dir.display()))
        .clang_arg(format!("-I{}", util_dir.display()))
        .allowlist_function("EN_.*")
        .allowlist_function("EN[a-zA-Z0-9_]*")
        .allowlist_type("EN_.*")
        .allowlist_var("EN_.*")
        .parse_callbacks(Box::new(bindgen::CargoCallbacks::new()));

    if target_os == "windows" {
        bindgen_builder = bindgen_builder.clang_arg("-DDLLEXPORT=");
    } else if target_os == "android" {
        println!("cargo:rustc-link-lib=m");
        bindgen_builder = bindgen_builder
            .clang_arg("-DDLLEXPORT=")
            .clang_arg("--target=aarch64-linux-android");
        if let Ok(ndk) = env::var("ANDROID_NDK_HOME").or_else(|_| env::var("ANDROID_NDK_ROOT")) {
            let sysroot = PathBuf::from(&ndk)
                .join("toolchains")
                .join("llvm")
                .join("prebuilt")
                .join("windows-x86_64")
                .join("sysroot");
            if sysroot.exists() {
                bindgen_builder = bindgen_builder
                    .clang_arg(format!("--sysroot={}", sysroot.display()))
                    .clang_arg(format!("-I{}", sysroot.join("usr/include").display()))
                    .clang_arg(format!("-I{}", sysroot.join("usr/include/aarch64-linux-android").display()));
            }
        }
    }

    let bindings = bindgen_builder.generate().unwrap_or_else(|e| {
        panic!(
            "Gagal generate FFI bindings EPANET via bindgen ({e}).              Pastikan LLVM / libclang sudah terinstal dan LIBCLANG_PATH mengarah ke folder bin LLVM."
        )
    });

    let out_dir = env::var("OUT_DIR").expect("OUT_DIR tidak diset oleh Cargo");
    let out_path = PathBuf::from(out_dir);
    bindings
        .write_to_file(out_path.join("bindings.rs"))
        .expect("Gagal menulis file bindings.rs ke OUT_DIR");
}
