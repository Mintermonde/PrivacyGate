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
    if env::var("TARGET").unwrap() == "x86_64-pc-windows-gnu" {
        println!("cargo:rerun-if-changed=windows.rc");
        fs::write(out.join("gate.ico"), icon()).unwrap();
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

// 32-bit Windows DIB, three arches from frontend/public/shield.svg.
fn icon() -> Vec<u8> {
    let mut bytes = vec![0, 0, 1, 0, 1, 0, 64, 64, 0, 0, 1, 0, 32, 0];
    for word in [
        40u32 + 64 * 64 * 4 + 64 * 8,
        22,
        40,
        64,
        128,
        0x200001,
        0,
        0,
        0,
        0,
        0,
        0,
    ] {
        bytes.extend(word.to_le_bytes());
    }
    for y in (0..64i32).rev() {
        for x in 0..64i32 {
            let dx = (x - 32).abs();
            let dy = (29 - y).max(0);
            let arch = [(25i32, 46), (14, 53), (4, 58)].iter().any(|&(r, h)| {
                y <= h && ((r - 2).pow(2)..=(r + 2).pow(2)).contains(&(dx * dx + dy * dy))
            });
            bytes.extend(if arch {
                [255, 214 - x as u8, 224 - x as u8, 255]
            } else {
                [34, 21, 24, 255]
            });
        }
    }
    bytes.resize(bytes.len() + 512, 0);
    bytes
}
