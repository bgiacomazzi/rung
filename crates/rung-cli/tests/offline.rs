//! Rung does not use the network. This is the test for that rule
//! (`docs/ARCHITECTURE.md`, security table, row 7).
//!
//! It reads the source: no file of ours may name the standard library's
//! network module or a socket type, and the command line's lock file may
//! not hold a crate whose job is to make connections. The desktop app's
//! lock file does hold such crates (Tauri serves the page to the web view
//! through a custom scheme); what is checked there is that none of them is
//! a direct dependency and that our own code names none of them.
//!
//! The web build is held to the same rule: its Rust code and its lock file
//! as the command line's are, and the page's scripts (`app/ui`, `web/page`)
//! against the words a script needs to reach anything but the folder it
//! was served from. A script there may `fetch` a file of its own folder;
//! `web/tests/page.rs` holds every such address to that folder.

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The files below `folder` whose names end in one of `endings`.
fn files_ending(folder: &Path, endings: &[&str], out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "target" && name != "gen" && !name.starts_with('.') {
                files_ending(&path, endings, out);
            }
        } else if endings.iter().any(|ending| name.ends_with(ending))
            && !path.ends_with("rung-cli/tests/offline.rs")
        {
            // This file spells the words it looks for.
            out.push(path);
        }
    }
}

fn rust_files(folder: &Path, out: &mut Vec<PathBuf>) {
    files_ending(folder, &[".rs"], out);
}

/// Every use of one of `words` in `files`, as a line to print.
fn uses(files: &[PathBuf], words: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        for word in words {
            if text.contains(word.as_str()) {
                found.push(format!("{} names {word}", file.display()));
            }
        }
    }
    found
}

/// Words that only code which talks to a network needs. Each is written in
/// two halves so that this file does not contain them.
fn network_words() -> Vec<String> {
    [
        ("std::", "net"),
        ("Tcp", "Stream"),
        ("Tcp", "Listener"),
        ("Udp", "Socket"),
        ("Unix", "Stream"),
        ("Unix", "Listener"),
        ("To", "SocketAddrs"),
        ("req", "west"),
        ("hyper", "::"),
        ("ure", "q::"),
        ("tokio", "::net"),
        ("async_", "std::net"),
        ("tauri_plugin_", "http"),
        ("tauri_plugin_", "updater"),
        ("tauri_plugin_", "shell"),
    ]
    .iter()
    .map(|(a, b)| format!("{a}{b}"))
    .collect()
}

#[test]
fn no_source_file_names_a_socket_or_a_network_library() {
    let mut files = Vec::new();
    for folder in [
        "crates",
        "app/src",
        "app/tests",
        "app/build.rs",
        "tools",
        "web/src",
        "web/tests",
    ] {
        let path = root().join(folder);
        if path.is_file() {
            files.push(path);
        } else {
            rust_files(&path, &mut files);
        }
    }
    assert!(
        files.len() > 100,
        "only {} source files were found; the walk is wrong",
        files.len()
    );
    for of_the_web_build in ["web/src/lib.rs", "web/tests/page.rs"] {
        assert!(
            files.iter().any(|file| file.ends_with(of_the_web_build)),
            "{of_the_web_build} was not read"
        );
    }
    let found = uses(&files, &network_words());
    assert!(
        found.is_empty(),
        "network code in the source:\n{}",
        found.join("\n")
    );
}

/// Words a page's script, style sheet or markup needs to reach anything
/// but its own folder: an address with a scheme, and the browser's ways of
/// opening a connection other than `fetch`. In two halves, as above.
fn page_network_words() -> Vec<String> {
    [
        ("http", "://"),
        ("https", "://"),
        ("ws", "://"),
        ("wss", "://"),
        ("XMLHttp", "Request"),
        ("Web", "Socket"),
        ("Event", "Source"),
        ("send", "Beacon"),
        ("RTCPeer", "Connection"),
        ("Web", "Transport"),
        ("import", "Scripts"),
    ]
    .iter()
    .map(|(a, b)| format!("{a}{b}"))
    .collect()
}

#[test]
fn no_script_of_the_page_names_an_address_or_a_connection() {
    let mut files = Vec::new();
    for folder in ["app/ui", "web/page"] {
        files_ending(
            &root().join(folder),
            &[".js", ".html", ".css", ".webmanifest"],
            &mut files,
        );
    }
    for expected in [
        "app/ui/main.js",
        "app/ui/index.html",
        "web/page/api.js",
        "web/page/sw.js",
        "web/page/labels.js",
    ] {
        assert!(
            files.iter().any(|file| file.ends_with(expected)),
            "{expected} was not read"
        );
    }
    let found = uses(&files, &page_network_words());
    assert!(
        found.is_empty(),
        "the page reaches outside its folder:\n{}",
        found.join("\n")
    );
}

fn locked_packages(lock: &str) -> Vec<String> {
    lock.lines()
        .filter_map(|line| line.strip_prefix("name = \""))
        .map(|name| name.trim_end_matches('"').to_string())
        .collect()
}

/// Crates that exist to open connections. None may be in the command line's
/// lock file under any path.
const NETWORK_CRATES: &[&str] = &[
    "reqwest",
    "hyper",
    "hyper-util",
    "ureq",
    "curl",
    "curl-sys",
    "isahc",
    "surf",
    "attohttpc",
    "minreq",
    "tokio",
    "async-std",
    "mio",
    "socket2",
    "h2",
    "h3",
    "quinn",
    "tungstenite",
    "native-tls",
    "rustls",
    "openssl",
    "openssl-sys",
    "trust-dns-resolver",
    "hickory-resolver",
    "http",
    "url",
    "tiny_http",
    "warp",
    "axum",
    "actix-web",
];

#[test]
fn the_command_line_lock_file_holds_no_network_crate() {
    let lock = std::fs::read_to_string(root().join("Cargo.lock")).expect("Cargo.lock");
    let packages = locked_packages(&lock);
    assert!(
        packages.iter().any(|name| name == "rung-cli"),
        "this is not the workspace lock file"
    );
    let found: Vec<&String> = packages
        .iter()
        .filter(|name| NETWORK_CRATES.contains(&name.as_str()))
        .collect();
    assert!(found.is_empty(), "network crates in Cargo.lock: {found:?}");
}

/// The web build has a lock file of its own, held to the same list.
#[test]
fn the_web_build_lock_file_holds_no_network_crate() {
    let lock = std::fs::read_to_string(root().join("web/Cargo.lock")).expect("web/Cargo.lock");
    let packages = locked_packages(&lock);
    assert!(
        packages.iter().any(|name| name == "rung-web"),
        "this is not the web build's lock file"
    );
    let found: Vec<&String> = packages
        .iter()
        .filter(|name| NETWORK_CRATES.contains(&name.as_str()))
        .collect();
    assert!(
        found.is_empty(),
        "network crates in web/Cargo.lock: {found:?}"
    );
}

/// The app's direct dependencies are a short, written-down list, and none of
/// them makes connections: no HTTP client, no updater, no shell.
#[test]
fn the_app_depends_directly_on_no_network_crate() {
    let manifest = std::fs::read_to_string(root().join("app/Cargo.toml")).expect("app/Cargo.toml");
    for line in manifest.lines() {
        let name = line.split(['=', ' ', '.']).next().unwrap_or("").trim();
        assert!(
            !NETWORK_CRATES.contains(&name),
            "app/Cargo.toml depends on {name}"
        );
        for plugin in ["http", "updater", "shell", "websocket", "upload", "opener"] {
            assert!(
                !line.contains(&format!("tauri-plugin-{plugin}")),
                "app/Cargo.toml names tauri-plugin-{plugin}"
            );
        }
    }
    let lock = std::fs::read_to_string(root().join("app/Cargo.lock")).expect("app/Cargo.lock");
    let packages = locked_packages(&lock);
    // The lock file covers every platform Tauri builds for, and on Android
    // and iOS Tauri itself depends on an HTTP client, so that client is
    // listed there though no desktop build compiles it
    // (`docs/dependencies.md`). What must never appear is a plugin that
    // gives the page or the app a way out.
    for plugin in [
        "tauri-plugin-http",
        "tauri-plugin-updater",
        "tauri-plugin-shell",
        "tauri-plugin-websocket",
        "tauri-plugin-upload",
    ] {
        assert!(
            !packages.iter().any(|name| name == plugin),
            "{plugin} is in app/Cargo.lock"
        );
    }
}
