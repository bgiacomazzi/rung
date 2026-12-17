//! The `rung-app` binary. Everything lives in the library so tests can call it.

// No console window beside the app on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    rung_app::run()
}
