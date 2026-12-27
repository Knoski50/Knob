#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#[cfg(windows)]
mod endpoints;
mod model;
#[cfg(windows)]
mod remote;
#[cfg(windows)]
mod ui;
#[cfg(windows)]
fn main() {
    ui::run();
}
#[cfg(not(windows))]
fn main() {
    eprintln!("Knob runs on Windows. Use cargo test to test the routing policy.");
}
