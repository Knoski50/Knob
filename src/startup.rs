use std::{os::windows::process::CommandExt, path::PathBuf, process::Command};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

pub fn task(mode: &str) -> Result<bool, String> {
    let windows = std::env::var_os("SystemRoot").ok_or("Windows directory unavailable")?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let output = Command::new(
        PathBuf::from(windows).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
    )
    .args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        include_str!("../scripts/startup.ps1"),
    ])
    .env("KNOB_STARTUP_MODE", mode)
    .env("KNOB_STARTUP_EXE", exe)
    .creation_flags(CREATE_NO_WINDOW)
    .output()
    .map_err(|e| e.to_string())?;

    match (mode, output.status.code()) {
        ("status", Some(2)) | ("disable", Some(0)) => Ok(false),
        (_, Some(0)) => Ok(true),
        _ => {
            let error = String::from_utf8_lossy(&output.stderr);
            Err(if error.trim().is_empty() {
                format!("Task Scheduler exited with {}", output.status)
            } else {
                error.trim().to_owned()
            })
        }
    }
}
