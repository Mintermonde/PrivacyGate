use anyhow::{Context, Result, ensure};
use axum::{
    http::{StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use std::{env, fs, path::PathBuf, process::Command};

fn hidden(path: PathBuf) -> Command {
    let mut command = Command::new(path);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    command
}

pub async fn asset(uri: Uri) -> Response {
    let path = match uri.path() {
        "/" => "/index.html",
        p => p,
    };
    let (mime, bytes): (&str, &'static [u8]) = include!(concat!(env!("OUT_DIR"), "/assets.rs"));
    ([(header::CONTENT_TYPE, mime)], bytes).into_response()
}

pub fn prepare() -> Result<fs::File> {
    let root = PathBuf::from(env::var_os("LOCALAPPDATA").context("LOCALAPPDATA unavailable")?)
        .join("PrivacyGate");
    ensure!(
        root.is_absolute(),
        "Expected an absolute local profile path"
    );
    fs::create_dir_all(&root)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        for path in [&root, &root.join(".private")] {
            if path.try_exists()? {
                ensure!(
                    path.symlink_metadata()?.file_attributes() & REPARSE_POINT == 0,
                    "Invalid application directory"
                );
            }
        }
    }
    let system = PathBuf::from(env::var_os("SystemRoot").context("SystemRoot unavailable")?)
        .join("System32");
    let user = hidden(system.join("whoami.exe"))
        .args(["/user", "/fo", "csv", "/nh"])
        .output()?;
    let text = String::from_utf8_lossy(&user.stdout);
    let sid = text
        .trim()
        .rsplit(',')
        .next()
        .unwrap_or_default()
        .trim_matches('"');
    ensure!(
        user.status.success()
            && sid.starts_with("S-1-")
            && sid[2..].bytes().all(|b| b.is_ascii_digit() || b == b'-'),
        "Cannot determine Windows account"
    );
    let acl = hidden(system.join("icacls.exe"))
        .arg(&root)
        .args([
            "/inheritance:r",
            "/grant:r",
            &format!("*{sid}:(OI)(CI)F"),
            "*S-1-5-18:(OI)(CI)F",
        ])
        .output()?;
    ensure!(acl.status.success(), "Cannot secure application directory");
    env::set_current_dir(root)?;
    fs::create_dir_all(".private")?;
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(".private/instance.lock")?;
    lock.try_lock()
        .context("PrivacyGate is already running for this user")?;
    Ok(lock)
}
