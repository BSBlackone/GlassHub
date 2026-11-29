fn main() {
    // MinGW: a C++ futtatókönyvtár (OpenH264) statikusan, hogy egyetlen .exe elég legyen.
    // Az OpenH264 dinamikusan kéri a libstdc++-t, ezért a statikus archívumot ".dll.a" néven tesszük előre a keresési útvonalon.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("static-cxx");
        let _ = std::fs::create_dir_all(&out);
        for (lib, file) in [("stdc++", "libstdc++.a"), ("gcc_s", "libgcc_eh.a")] {
            let gcc = if cfg!(windows) { "g++".to_string() } else { "x86_64-w64-mingw32-g++".to_string() };
            if let Ok(o) = std::process::Command::new(&gcc).arg(format!("-print-file-name={file}")).output() {
                let p = String::from_utf8_lossy(&o.stdout).trim().to_string();
                if std::path::Path::new(&p).is_absolute() && std::path::Path::new(&p).exists() {
                    let _ = std::fs::copy(&p, out.join(format!("lib{lib}.dll.a")));
                }
            }
        }
        println!("cargo:rustc-link-search=native={}", out.display());
        println!("cargo:rustc-link-arg-bins=-static-libgcc");
        println!("cargo:rustc-link-arg-bins=-static-libstdc++");
    }
    // a GlassCam virtuális kamera DLL-ek (előbb a crates/gc-vcam crate-et kell lefordítani; lásd build-windows.sh)
    let root = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../crates/gc-vcam/target");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    for (var, tgt) in [("GLASSCAM_VCAM64", "x86_64-pc-windows-gnu"), ("GLASSCAM_VCAM32", "i686-pc-windows-gnu")] {
        println!("cargo:rerun-if-env-changed={var}");
        // a környezeti változó elsőbbséget kap (pl. GitHub Actions MSVC build)
        let p = std::env::var_os(var).map(std::path::PathBuf::from).filter(|p| p.exists()).unwrap_or_else(|| root.join(tgt).join("release/glasscam_vcam.dll"));
        let p = if p.exists() {
            p
        } else {
            println!("cargo:warning={} hiányzik – üres helyettesítő kerül a programba", p.display());
            let f = out.join(format!("{var}.dll"));
            let _ = std::fs::write(&f, b"");
            f
        };
        println!("cargo:rerun-if-changed={}", p.display());
        println!("cargo:rustc-env={var}={}", p.display());
    }
    tauri_build::build()
}
