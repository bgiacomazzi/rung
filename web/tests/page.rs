//! The web build's scripts against the page they serve and the commands
//! behind them: every command the page calls is answered in a browser or
//! is hidden there, the scripts ask the core only for commands it has, and
//! nothing they load comes from outside the folder the page is in.

use rung_session::commands::{FOR_THE_LABELLING, FOR_THE_PAGE};
use rung_web::OWN_COMMANDS;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The commands of the entry points that take files or give one back,
/// which the worker calls by name (`page/core-worker.js`).
const WITH_FILES: [&str; 3] = ["open_files", "open_folder", "save"];
/// The desktop's commands for its list of recent files, which a browser
/// does not keep: the page must not call them when `HOST.recent` is false.
const RECENT_ONLY: [&str; 3] = ["recent", "clear_recent", "open_recent"];

fn web_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn scripts(folder: &Path) -> Vec<(String, String)> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|extension| extension == "js") {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            files.push((name, std::fs::read_to_string(&path).unwrap()));
        }
    }
    files.sort();
    files
}

fn page_scripts() -> Vec<(String, String)> {
    scripts(&web_dir().join("page"))
}

fn ui_scripts() -> Vec<(String, String)> {
    scripts(&web_dir().join("../app/ui"))
}

/// The words between each `marker` and the next `close`.
fn quoted_after<'a>(source: &'a str, marker: &str, close: char) -> Vec<&'a str> {
    source
        .match_indices(marker)
        .filter_map(|(at, _)| {
            let rest = &source[at + marker.len()..];
            rest.find(close).map(|end| &rest[..end])
        })
        .collect()
}

fn text_of<'a>(files: &'a [(String, String)], name: &str) -> &'a str {
    &files
        .iter()
        .find(|(found, _)| found == name)
        .unwrap_or_else(|| panic!("no {name}"))
        .1
}

/// The commands `page/api.js` does its own way, from its `OWN` table.
fn done_by_the_adapter(api: &str) -> BTreeSet<&str> {
    let table = api
        .split_once("const OWN = {")
        .expect("the OWN table")
        .1
        .split_once("\n};")
        .unwrap()
        .0;
    table
        .lines()
        .filter_map(|line| line.trim().split_once(':'))
        .map(|(name, _)| name.trim())
        .filter(|name| !name.starts_with("//"))
        .collect()
}

#[test]
fn every_command_the_page_calls_is_answered_in_a_browser_or_hidden_there() {
    let page = page_scripts();
    let api = text_of(&page, "api.js");
    let mut answered: BTreeSet<&str> = FOR_THE_PAGE.iter().chain(OWN_COMMANDS).copied().collect();
    answered.extend(done_by_the_adapter(api));
    let ui = ui_scripts();
    let mut called = BTreeSet::new();
    for (name, source) in &ui {
        // The desktop's self-check is not part of the web build.
        if name == "api.js" || name == "check.js" {
            continue;
        }
        for opener in ["call('", "openWith('"] {
            called.extend(quoted_after(source, opener, '\''));
        }
    }
    assert!(called.len() > 15, "{called:?}");
    let unanswered: BTreeSet<&str> = called.difference(&answered).copied().collect();
    assert_eq!(
        unanswered,
        RECENT_ONLY.into_iter().collect(),
        "only the list of recent files is left out"
    );
    assert!(api.contains("export const HOST = { recent: false, browser: browserShell, kept };"));
    // The page reaches those three only where it has checked the host.
    assert!(text_of(&ui, "main.js")
        .contains("if (!HOST.recent) return Promise.resolve();\n  return call('recent')"));
    assert!(text_of(&ui, "welcome.js").contains("HOST.recent ? h('div'"));
}

#[test]
fn the_adapter_exports_what_the_desktops_does() {
    let exports = |source: &str| -> BTreeSet<String> {
        ["export function ", "export const "]
            .iter()
            .flat_map(|marker| quoted_after(source, marker, ' '))
            .map(|name| {
                name.trim_end_matches('(')
                    .split('(')
                    .next()
                    .unwrap()
                    .to_string()
            })
            .collect()
    };
    let page = page_scripts();
    let ui = ui_scripts();
    assert_eq!(
        exports(text_of(&page, "api.js")),
        exports(text_of(&ui, "api.js"))
    );
}

#[test]
fn the_scripts_ask_the_core_only_for_commands_it_has() {
    let known: BTreeSet<&str> = FOR_THE_PAGE
        .iter()
        .chain(FOR_THE_LABELLING)
        .chain(OWN_COMMANDS)
        .chain(&WITH_FILES)
        .copied()
        .collect();
    let mut asked = BTreeSet::new();
    for (name, source) in page_scripts() {
        for command in quoted_after(&source, "ask('", '\'')
            .into_iter()
            .chain(quoted_after(&source, "core.call('", '\''))
        {
            assert!(
                known.contains(command),
                "{name} asks for {command}, which is not a command"
            );
            asked.insert(command.to_string());
        }
    }
    // What the page calls and the adapter does not do its own way goes to the core as it is.
    for (_, source) in ui_scripts() {
        asked.extend(
            quoted_after(&source, "call('", '\'')
                .into_iter()
                .chain(quoted_after(&source, "openWith('", '\''))
                .map(str::to_string),
        );
    }
    for command in FOR_THE_LABELLING
        .iter()
        .chain(OWN_COMMANDS)
        .chain(&WITH_FILES)
    {
        assert!(asked.contains(*command), "nothing asks for {command}");
    }
    // The commands this crate answers itself are the ones its `call` matches on.
    let lib = std::fs::read_to_string(web_dir().join("src/lib.rs")).unwrap();
    let matched: BTreeSet<&str> = quoted_after(&lib, "\n            \"", '"')
        .into_iter()
        .collect();
    assert_eq!(matched, OWN_COMMANDS.iter().copied().collect());
}

#[test]
fn everything_the_scripts_load_is_beside_the_page() {
    let page = page_scripts();
    let ui: BTreeSet<String> = ui_scripts().into_iter().map(|(name, _)| name).collect();
    let own: BTreeSet<&str> = page.iter().map(|(name, _)| name.as_str()).collect();
    // What the build adds to the folder: wasm-bindgen's two files, the weights and the sample.
    let built = [
        "rung_web.js",
        "rung_web_bg.wasm",
        "roles/tag-roles.safetensors",
        "roles/tag-roles.json",
        "sample/Reclaim_Line.L5X",
    ];
    for (name, source) in &page {
        for banned in [
            "http://",
            "https://",
            "//cdn",
            "eval(",
            "new Function",
            "innerHTML",
            "document.write",
            "XMLHttpRequest",
            "WebSocket",
            "importScripts",
            "document.cookie",
            "localStorage",
            "indexedDB",
            "sendBeacon",
        ] {
            // What is kept in the browser is the person's few choices: the adapter keeps them for
            // the page's prefs.js, and early.js reads the theme among them.
            let the_choices = (name == "early.js" || name == "api.js") && banned == "localStorage";
            assert!(
                !source.contains(banned) || the_choices,
                "{name} contains {banned}"
            );
        }
        for module in quoted_after(source, "from './", '\'') {
            assert!(
                own.contains(module) || ui.contains(module) || built.contains(&module),
                "{name} imports {module}, which is not there"
            );
        }
        // Every address is written against the script's own, so the folder works under any path.
        for address in quoted_after(source, "new URL('", '\'') {
            assert!(
                own.contains(address) || built.contains(&address),
                "{name} loads {address}"
            );
        }
        assert_eq!(
            source.matches("new URL(").count(),
            source.matches(", import.meta.url)").count(),
            "{name}: an address not relative to the script"
        );
        for fetched in quoted_after(source, "fetch(", ')') {
            // The offline copy passes on what the page itself asks for, and
            // fetches the files of its own list, which `build.sh` writes.
            let passed_on = name == "sw.js"
                && (fetched == "event.request"
                    || fetched == "event.request, { signal: waiting.signal }"
                    || fetched == "new Request(file, { cache: 'no-cache' }");
            assert!(
                fetched == "url" || fetched.starts_with("new URL('") || passed_on,
                "{name} fetches {fetched}"
            );
        }
    }
}

#[test]
fn the_build_gives_the_page_a_policy_that_allows_only_its_own_folder() {
    let build = std::fs::read_to_string(web_dir().join("build.sh")).unwrap();
    let policy = quoted_after(&build, "policy=\"", '"')[0];
    let parts: Vec<&str> = policy.split("; ").collect();
    assert!(parts.contains(&"default-src 'none'"));
    assert!(parts.contains(&"script-src 'self' 'wasm-unsafe-eval'"));
    assert!(parts.contains(&"connect-src 'self'"));
    for part in &parts {
        let sources: Vec<&str> = part.split(' ').skip(1).collect();
        assert!(
            sources
                .iter()
                .all(|source| ["'none'", "'self'", "'wasm-unsafe-eval'"].contains(source)),
            "{part}"
        );
    }
}

/// The sample the start card offers is a program of our own, it is what the
/// card says it is, and the model has something to say about it.
#[test]
fn the_sample_is_what_the_start_card_says_it_is() {
    use rung_session::held::{self, HeldFile};
    use rung_session::session::Shared;
    use rung_session::view::Opened;

    let bytes = std::fs::read(web_dir().join("sample/Reclaim_Line.L5X")).unwrap();
    let text = String::from_utf8(bytes.clone()).unwrap();
    assert!(
        text.contains("Written by hand for this project") && text.contains("Licence: Apache-2.0")
    );
    let page = page_scripts();
    let shell = text_of(&page, "shell.js");
    let said = format!(
        "name: 'Reclaim_Line.L5X', detail: 'Rockwell L5X \u{b7} {} kB'",
        (bytes.len() + 500) / 1000
    );
    assert!(shell.contains(&said), "shell.js does not say {said}");

    let file = HeldFile {
        name: "Reclaim_Line.L5X".to_string(),
        bytes,
        modified: None,
    };
    let Opened::Document { document } = held::open_files(&Shared::default(), &[file]).unwrap()
    else {
        panic!("the sample did not open as a document");
    };
    assert_eq!(document.format, "Rockwell L5X");
    assert_eq!(
        document.summary,
        "1 program \u{b7} 4 routines \u{b7} 23 rungs \u{b7} 9 lines of text \u{b7} 41 tags"
    );
    assert!(
        document.diagnostics.is_empty(),
        "{:?}",
        document.diagnostics
    );
}

/// The page can be installed as an app of its own: the manifest names
/// files the build puts in the folder, and every address in it is relative.
#[test]
fn the_manifest_names_what_the_build_puts_in_the_folder() {
    let manifest: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(web_dir().join("page/manifest.webmanifest")).unwrap(),
    )
    .unwrap();
    assert_eq!(manifest["display"], "standalone");
    assert_eq!(manifest["start_url"], "./");
    assert_eq!(manifest["scope"], "./");
    let build = std::fs::read_to_string(web_dir().join("build.sh")).unwrap();
    for icon in manifest["icons"].as_array().unwrap() {
        let src = icon["src"].as_str().unwrap();
        assert!(
            web_dir().join("page").join(src).exists() || build.contains(&format!("$out/{src}\"")),
            "{src} is not in the build"
        );
    }
    assert!(build.contains("manifest-src 'self'"));
}

/// An installed copy offers itself for the types the desktop app does, and
/// the script that takes the files does nothing where a browser has no
/// launch queue.
#[test]
fn the_manifest_offers_the_page_for_the_listed_types() {
    let manifest: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(web_dir().join("page/manifest.webmanifest")).unwrap(),
    )
    .unwrap();
    let handlers = manifest["file_handlers"].as_array().unwrap();
    assert_eq!(handlers.len(), 1);
    assert_eq!(
        handlers[0]["action"], "./",
        "inside the scope, and relative like every address in the manifest"
    );
    let accept = handlers[0]["accept"].as_object().unwrap();
    assert_eq!(accept.len(), 1);
    let listed: Vec<&str> = accept
        .values()
        .next()
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|extension| extension.as_str().unwrap())
        .collect();
    let offered: Vec<String> = rung_formats::OFFERED_EXTENSIONS
        .iter()
        .map(|extension| format!(".{extension}"))
        .collect();
    assert_eq!(listed, offered);
    assert_eq!(
        manifest["launch_handler"]["client_mode"], "focus-existing",
        "a second file opens in the window that is open"
    );
    let api = std::fs::read_to_string(web_dir().join("page/api.js")).unwrap();
    assert!(
        api.contains("if ('launchQueue' in window"),
        "the launch queue is asked for only where there is one"
    );
}

/// `early.js` reads the theme from where the page keeps it (`prefs.js`,
/// through the adapter's `HOST.kept`), and knows the same themes. Nothing
/// else in the page or beside it touches the browser's storage, and
/// neither touches it outside a `try`.
#[test]
fn the_early_script_reads_the_theme_the_page_keeps() {
    let page = page_scripts();
    let early = text_of(&page, "early.js");
    let api = text_of(&page, "api.js");
    let ui = ui_scripts();
    let theme = text_of(&ui, "theme.js");
    assert!(
        theme.contains("oneOf('theme', ")
            && api.contains("`rung.${name}`")
            && early.contains("localStorage.getItem('rung.theme')")
    );
    for (name, source) in &ui {
        assert!(
            !source.contains("localStorage"),
            "{name} of the page touches the browser's storage itself"
        );
    }
    for (name, source) in &page {
        for line in source.lines().filter(|line| line.contains("localStorage.")) {
            assert!(
                name == "early.js" || name == "api.js",
                "{name} touches the browser's storage"
            );
            assert!(
                line.contains("try { "),
                "{name} touches the browser's storage outside a try: {line}"
            );
        }
    }
    for name in ["dark", "light", "hc", "system"] {
        assert!(
            theme.contains(&format!("['{name}', ")) && early.contains(&format!("'{name}'")),
            "{name}"
        );
    }
    assert!(theme.contains(", 'light');") && early.contains("? choice : 'light');"));
}
