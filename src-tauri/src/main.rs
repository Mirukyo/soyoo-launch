// Prevents console window on Windows in both debug and release runs (keeps cargo test intact)
#![cfg_attr(not(test), windows_subsystem = "windows")]

fn main() {
    moon_launch_lib::run()
}
