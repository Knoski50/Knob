#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#[cfg(windows)]
mod endpoints;
mod model;
#[cfg(windows)]
mod remote;
#[cfg(windows)]
mod render;
#[cfg(windows)]
mod startup;
#[cfg(windows)]
mod ui;
#[cfg(windows)]
fn main() {
    let mode = match std::env::args_os()
        .nth(1)
        .as_deref()
        .and_then(std::ffi::OsStr::to_str)
    {
        Some("--enable-startup") => "enable",
        Some("--disable-startup") => "disable",
        Some("--startup-status") => "status",
        _ => {
            ui::run();
            return;
        }
    };
    match startup::task(mode) {
        Ok(false) if mode == "status" => std::process::exit(2),
        Ok(_) => {}
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}
#[cfg(not(windows))]
fn main() {
    eprintln!("Knob runs on Windows. Use cargo test to test the routing policy.");
}
