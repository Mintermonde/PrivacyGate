use std::{env, fs, path::Path, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var_os("CARGO_FEATURE_STANDALONE").is_none() {
        return;
    }
    let dir = env::var("OUT_DIR").unwrap();
    let out = Path::new(&dir);
    let root = Path::new("frontend/dist");
    println!("cargo:rerun-if-changed=frontend/dist");
    assert!(root.join("index.html").is_file(), "Build frontend first");
    let mut arms = Vec::new();
    for folder in [root.to_path_buf(), root.join("assets")] {
        assert!(!folder.is_symlink());
        for entry in fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            if !entry.file_type().unwrap().is_file() {
                continue;
            }
            let file = entry.path();
            let name = file
                .strip_prefix(root)
                .unwrap()
                .to_str()
                .unwrap()
                .replace('\\', "/");
            let mime = match file.extension().and_then(|e| e.to_str()) {
                Some("html") if name == "index.html" => "text/html; charset=utf-8",
                Some("css") => "text/css",
                Some("js") => "text/javascript",
                Some("woff2") => "font/woff2",
                Some("svg") => "image/svg+xml",
                Some("txt") if name.ends_with("-LICENSE.txt") || name.ends_with("-NOTICE.txt") => {
                    "text/plain; charset=utf-8"
                }
                _ => panic!("Unexpected file in frontend build"),
            };
            let url = format!("/{name}");
            let path = file.canonicalize().unwrap();
            arms.push(format!(
                "{url:?} => ({mime:?}, &include_bytes!({path:?})[..]),"
            ));
        }
    }
    arms.sort();
    fs::write(
        out.join("assets.rs"),
        format!(
            "match path {{ {} _ => return StatusCode::NOT_FOUND.into_response() }}",
            arms.join("\n")
        ),
    )
    .unwrap();
    #[cfg(feature = "native")]
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(&["pick_database"])),
    )
    .unwrap();
    if !cfg!(feature = "native") && env::var("TARGET").unwrap() == "x86_64-pc-windows-gnu" {
        println!("cargo:rerun-if-changed=windows.rc");
        println!("cargo:rerun-if-changed=gate.ico");
        let obj = out.join("gate.o");
        assert!(
            Command::new("windres")
                .args(["-i", "windows.rc", "-O", "coff", "-I"])
                .arg(out)
                .arg("-o")
                .arg(&obj)
                .status()
                .unwrap()
                .success()
        );
        println!("cargo:rustc-link-arg-bin=privacygate={}", obj.display());
        println!("cargo:rustc-link-arg-bin=privacygate=-Wl,--no-insert-timestamp");
    }
}
