//! Tauri's build step. Naming the commands here makes Tauri write one
//! permission per command (`allow-<command>`), and from then on a window
//! can call only the commands its capability file lists.

// The list is the library's own file, where it is public; here nothing takes it from outside.
#[allow(unreachable_pub)]
#[path = "src/command_names.rs"]
mod command_names;

fn main() {
    let attributes = tauri_build::Attributes::new()
        .app_manifest(tauri_build::AppManifest::new().commands(command_names::COMMANDS));
    tauri_build::try_build(attributes).expect("failed to run tauri-build");
}
