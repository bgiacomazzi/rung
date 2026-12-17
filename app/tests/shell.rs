//! The shell around the command layer: what the page is allowed to reach,
//! and that the files which say so agree with each other.
//!
//! The first half reads the configuration and the page's own files as text.
//! The second half calls commands the way the page does, through Tauri's
//! permission check, on Tauri's mock runtime: no window is shown.

#[path = "../../web/tests/support/stored_zip.rs"]
mod stored_zip;

use rung_app::command_names::COMMANDS;
use rung_app::commands::SavePlace;
use rung_app::{builder, launch::Launch, Options};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{get_ipc_response, mock_builder, MockRuntime, INVOKE_KEY};
use tauri::webview::InvokeRequest;
use tauri::{Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

fn app_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn text(relative: &str) -> String {
    let path = app_dir().join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn json_file(relative: &str) -> Value {
    serde_json::from_str(&text(relative)).unwrap_or_else(|error| panic!("{relative}: {error}"))
}

fn ui_files() -> Vec<(String, String)> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(app_dir().join("ui")).unwrap() {
        let path = entry.unwrap().path();
        assert!(
            path.is_file(),
            "the page is one flat folder: {}",
            path.display()
        );
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        files.push((name.clone(), text(&format!("ui/{name}"))));
    }
    files.sort();
    files
}

/// The words between `open` and `close` after each `marker`.
fn quoted_after<'a>(source: &'a str, marker: &str, close: char) -> Vec<&'a str> {
    source
        .match_indices(marker)
        .filter_map(|(at, _)| {
            let rest = &source[at + marker.len()..];
            rest.find(close).map(|end| &rest[..end])
        })
        .collect()
}

#[test]
fn the_handler_the_build_and_the_capability_name_the_same_commands() {
    let listed: BTreeSet<&str> = COMMANDS.iter().copied().collect();
    assert_eq!(listed.len(), COMMANDS.len(), "a command is listed twice");

    let lib = text("src/lib.rs");
    let handled: BTreeSet<&str> = quoted_after(&lib, "commands::", ',')
        .into_iter()
        .filter(|name| name.chars().all(|c| c.is_ascii_lowercase() || c == '_'))
        .collect();
    assert_eq!(handled, listed, "generate_handler! and COMMANDS differ");

    let capability = json_file("capabilities/main.json");
    assert_eq!(capability["windows"], json!(["main"]));
    assert!(
        capability.get("remote").is_none(),
        "no remote page may call commands"
    );
    assert!(capability.get("webviews").is_none());
    let granted: BTreeSet<String> = capability["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_str().unwrap().to_string())
        .collect();
    let mut expected: BTreeSet<String> = COMMANDS
        .iter()
        .map(|name| format!("allow-{}", name.replace('_', "-")))
        .collect();
    expected.insert("core:event:allow-listen".to_string());
    expected.insert("core:event:allow-unlisten".to_string());
    assert_eq!(
        granted, expected,
        "the capability grants exactly Rung's commands and listening for events"
    );

    let capabilities: Vec<_> = std::fs::read_dir(app_dir().join("capabilities"))
        .unwrap()
        .collect();
    assert_eq!(capabilities.len(), 1, "one capability file");
}

#[test]
fn the_configuration_keeps_the_page_shut_in() {
    let conf = json_file("tauri.conf.json");
    let app = &conf["app"];
    assert_eq!(app["security"]["capabilities"], json!(["main"]));
    assert_eq!(app["security"]["freezePrototype"], json!(true));
    assert!(app["security"].get("assetProtocol").is_none());
    assert!(app["security"]
        .get("dangerousDisableAssetCspModification")
        .is_none());
    assert!(conf.get("plugins").is_none(), "no plugin is given a scope");
    assert_eq!(conf["build"]["frontendDist"], json!("ui"));
    assert!(conf["build"].get("devUrl").is_none());
    assert!(
        conf["build"].get("beforeBuildCommand").is_none(),
        "nothing runs before the build: no npm, no bundler"
    );

    // The app does not start without the WebView2 runtime, so the Windows
    // installer never leaves a computer without it: it carries Microsoft's
    // small setup program for the runtime, and runs it only where the
    // runtime is missing. The installer for computers with no connection
    // carries the runtime itself (README, "Windows").
    assert_eq!(
        conf["bundle"]["windows"]["webviewInstallMode"],
        json!({ "type": "embedBootstrapper" })
    );
    let offline = json_file("tauri.offline.conf.json");
    assert_eq!(
        offline,
        json!({ "bundle": { "windows": { "webviewInstallMode": { "type": "offlineInstaller" } } } })
    );
    assert!(
        conf["bundle"].get("createUpdaterArtifacts").is_none(),
        "no updater"
    );

    let windows = app["windows"].as_array().unwrap();
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0]["label"], json!(rung_app::window::MAIN));
    // The app opens it itself, where the person left it (`window::open`).
    assert_eq!(windows[0]["create"], json!(false));
    assert!(
        windows[0].get("url").is_none(),
        "the window shows the bundled page"
    );
    // A hidden window keeps the system's behaviour; only the self-check
    // asks for its page to run on, and asks for nothing else.
    assert!(windows[0].get("backgroundThrottling").is_none());
    let before: tauri::Config =
        serde_json::from_value(conf.clone()).expect("the configuration is valid");
    let mut checked = before.clone();
    rung_app::keep_the_check_running(&mut checked);
    assert_eq!(
        checked.app.windows[0].background_throttling,
        Some(tauri::utils::config::BackgroundThrottlingPolicy::Disabled)
    );
    checked.app.windows[0].background_throttling = None;
    assert_eq!(checked, before);

    let csp = app["security"]["csp"].as_str().unwrap();
    let directives: Vec<(&str, Vec<&str>)> = csp
        .split(';')
        .map(|directive| {
            let mut words = directive.split_whitespace();
            (words.next().unwrap(), words.collect())
        })
        .collect();
    let sources = |name: &str| -> &[&str] {
        directives
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, s)| s.as_slice())
            .unwrap_or_else(|| panic!("no {name}"))
    };
    assert_eq!(sources("default-src"), ["'none'"]);
    assert_eq!(sources("script-src"), ["'self'"]);
    assert_eq!(sources("style-src"), ["'self'"]);
    assert_eq!(sources("img-src"), ["'self'"]);
    assert_eq!(sources("connect-src"), ["ipc:", "http://ipc.localhost"]);
    assert_eq!(sources("object-src"), ["'none'"]);
    assert_eq!(sources("base-uri"), ["'none'"]);
    assert_eq!(sources("form-action"), ["'none'"]);
    for (name, sources) in &directives {
        for source in sources {
            assert!(
                ["'none'", "'self'", "ipc:", "http://ipc.localhost"].contains(source),
                "{name} allows {source}"
            );
        }
    }
}

#[test]
fn the_page_loads_nothing_from_outside_and_parses_markup_in_one_place() {
    let files = ui_files();
    let names: BTreeSet<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
    let mut markup_parsed = Vec::new();
    for (name, source) in &files {
        let extension = Path::new(name)
            .extension()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert!(
            ["html", "css", "js"].contains(&extension.as_str()),
            "{name}: only HTML, CSS and JS"
        );
        for banned in [
            "http://",
            "https://",
            "//cdn",
            "@import",
            "url(",
            "eval(",
            "new Function",
            "document.write",
            "innerHTML",
            "insertAdjacentHTML",
            "outerHTML",
            "createContextualFragment",
            "srcdoc",
            "javascript:",
            "fetch(",
            "XMLHttpRequest",
            "WebSocket",
            "importScripts",
            "document.cookie",
        ] {
            assert!(!source.contains(banned), "{name} contains {banned}");
        }
        if source.contains("DOMParser") {
            markup_parsed.push((name.as_str(), source.matches("DOMParser").count()));
        }
        if extension == "js" {
            for module in quoted_after(source, "from './", '\'') {
                assert!(
                    names.contains(module),
                    "{name} imports {module}, which is not there"
                );
            }
            for module in quoted_after(source, "import(", ')') {
                let module = module
                    .strip_prefix("'./")
                    .and_then(|m| m.strip_suffix('\''))
                    .unwrap_or_else(|| panic!("{name} imports {module}"));
                assert!(
                    names.contains(module),
                    "{name} imports {module}, which is not there"
                );
            }
            if name != "api.js" {
                assert!(!source.contains("__TAURI__"), "{name} reaches past api.js");
            }
        }
    }
    // Markup is never written into the page. A drawing is parsed apart
    // from it, in one place, and checked before it is placed.
    assert_eq!(
        markup_parsed,
        [("dom.js", 1)],
        "markup is parsed only in dom.js, once"
    );
    let dom = &files
        .iter()
        .find(|(name, _)| name == "dom.js")
        .expect("dom.js")
        .1;
    let (check, place) = (
        dom.find("function checkedDrawing").expect("the check"),
        dom.find("box.append(root)").expect("the placing"),
    );
    assert!(
        check < place
            && dom[check..place].contains("SVG_ELEMENTS.has(")
            && dom[check..place].contains("attributeIsKnown(")
    );
    for attribute in [
        "'style'",
        "'href'",
        "'xlink:href'",
        "'onload'",
        "'fill'",
        "'filter'",
        "'mask'",
        "'clip-path'",
    ] {
        let listed = dom
            .split_once("const SVG_ATTRIBUTES")
            .expect("the list of attributes")
            .1
            .split_once("]);")
            .expect("its end")
            .0;
        assert!(
            !listed.contains(attribute),
            "a drawing may carry {attribute}"
        );
    }

    let page = text("ui/index.html");
    assert!(!page.contains("<style"), "no inline style sheet");
    assert!(!page.contains(" style="), "no inline style");
    for (at, _) in page.match_indices(" on") {
        let name: String = page[at + 3..]
            .chars()
            .take_while(char::is_ascii_lowercase)
            .collect();
        assert!(
            !page[at + 3 + name.len()..].starts_with('='),
            "inline handler on{name}"
        );
    }
    assert_eq!(page.matches("<script").count(), 1);
    assert!(page.contains(r#"<script type="module" src="main.js"></script>"#));
    for reference in quoted_after(&page, "href=\"", '"')
        .into_iter()
        .chain(quoted_after(&page, "src=\"", '"'))
    {
        assert!(
            names.contains(reference),
            "index.html refers to {reference}, which is not there"
        );
    }
    assert!(
        !page.contains("<iframe")
            && !page.contains("<object")
            && !page.contains("<embed")
            && !page.contains("<form")
    );
}

#[test]
fn the_page_calls_only_commands_that_exist() {
    let listed: BTreeSet<&str> = COMMANDS.iter().copied().collect();
    let mut called = BTreeSet::new();
    for (name, source) in ui_files() {
        if !name.ends_with(".js") {
            continue;
        }
        if name != "api.js" {
            assert!(
                !source.contains("invoke("),
                "{name} calls the Rust side without api.js"
            );
        }
        for opener in ["call('", "openWith('"] {
            for command in quoted_after(&source, opener, '\'') {
                assert!(
                    listed.contains(command),
                    "{name} calls {command}, which is not a command"
                );
            }
        }
        for command in COMMANDS {
            if source.contains(&format!("'{command}'")) {
                called.insert(command.to_string());
            }
        }
    }
    let unused: Vec<&&str> = listed
        .iter()
        .filter(|name| !called.contains(**name))
        .collect();
    assert!(
        unused.is_empty(),
        "commands the page never calls: {unused:?}"
    );
}

/// The names the page keeps a choice under (`prefs.js`) are the names the
/// Rust side keeps, and the page keeps nothing anywhere else.
#[test]
fn the_page_keeps_its_choices_under_the_names_the_app_keeps() {
    let mut named = BTreeSet::new();
    for (name, source) in ui_files() {
        assert!(
            !source.contains("localStorage")
                && !source.contains("sessionStorage")
                && !source.contains("indexedDB"),
            "{name} keeps something itself"
        );
        for kind in ["oneOf('", "onOrOff('", "numberWithin('"] {
            named.extend(
                quoted_after(&source, kind, '\'')
                    .into_iter()
                    .map(str::to_string),
            );
        }
    }
    let kept: BTreeSet<String> = rung_app::preferences::NAMES
        .iter()
        .map(|name| name.to_string())
        .collect();
    assert_eq!(named, kept);
}

#[test]
fn rungs_are_styled_by_the_renderers_own_style_sheet() {
    assert_eq!(
        text("ui/rung.css").trim_end(),
        rung_render::RUNG_CSS,
        "ui/rung.css is a copy of rung_render::RUNG_CSS"
    );
}

#[test]
fn the_direct_dependencies_are_the_ones_written_down() {
    let manifest = text("Cargo.toml");
    let section = |name: &str| -> BTreeSet<String> {
        let start = manifest
            .find(&format!("\n[{name}]\n"))
            .unwrap_or_else(|| panic!("no [{name}]"));
        manifest[start + name.len() + 4..]
            .lines()
            .take_while(|line| !line.starts_with('['))
            .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
            .map(|line| line.split('=').next().unwrap().trim().to_string())
            .collect()
    };
    let names =
        |list: &[&str]| -> BTreeSet<String> { list.iter().map(|name| name.to_string()).collect() };
    assert_eq!(
        section("dependencies"),
        names(&[
            "rung-formats",
            "rung-model",
            "rung-roles",
            "rung-safe",
            "rung-session",
            "serde",
            "serde_json",
            "tauri",
            "tauri-plugin-dialog",
        ])
    );
    // Not on macOS, where the system keeps to one copy of an app itself.
    assert_eq!(
        section("target.'cfg(not(target_os = \"macos\"))'.dependencies"),
        names(&["tauri-plugin-single-instance"])
    );
    assert_eq!(section("build-dependencies"), names(&["tauri-build"]));
    assert_eq!(
        section("dev-dependencies"),
        names(&["rung-render", "rung-roles", "tauri"])
    );
    let roles_line = manifest
        .lines()
        .find(|line| line.starts_with("rung-roles = "))
        .unwrap();
    assert!(
        !roles_line.contains("sample"),
        "the made-up model is for tests only"
    );
    let tauri_line = manifest
        .lines()
        .find(|line| line.starts_with("tauri = "))
        .unwrap();
    for feature in [
        "protocol-asset",
        "devtools",
        "unstable",
        "tray-icon",
        "macos-private-api",
    ] {
        assert!(!tauri_line.contains(feature), "tauri feature {feature}");
    }
}

// ---------------------------------------------------------------------------
// Opening a program file from the system's file manager.

/// The installers offer Rung for the types in `OFFERED_EXTENSIONS`, each in
/// its own form, and for no other.
#[test]
fn the_installers_offer_rung_for_the_listed_types_and_take_none() {
    let offered: Vec<String> = rung_formats::OFFERED_EXTENSIONS
        .iter()
        .map(|extension| extension.to_string())
        .collect();

    // macOS: a viewer and never the first choice, so the vendor's own
    // program, where there is one, keeps the double-click.
    let mac = json_file("tauri.macos.conf.json");
    let mut listed = Vec::new();
    for association in mac["bundle"]["fileAssociations"].as_array().unwrap() {
        assert_eq!(association["rank"], json!("Alternate"), "{association}");
        assert_eq!(association["role"], json!("Viewer"), "{association}");
        assert!(
            association.get("exportedType").is_none(),
            "the types are other companies', not Rung's to declare"
        );
        listed.extend(
            association["ext"]
                .as_array()
                .unwrap()
                .iter()
                .map(|extension| extension.as_str().unwrap().to_string()),
        );
    }
    assert_eq!(listed, offered, "tauri.macos.conf.json");

    // Windows: Tauri's own association makes the app the default for a
    // type, so it is not used; the installer's hook lists the app under
    // "Open with" and writes nothing under a type's own key.
    let conf = json_file("tauri.conf.json");
    assert!(
        conf["bundle"].get("fileAssociations").is_none(),
        "bundle.fileAssociations would reach the Windows installer"
    );
    assert_eq!(
        conf["bundle"]["windows"]["nsis"]["installerHooks"],
        json!("windows/hooks.nsh")
    );
    let hooks = text("windows/hooks.nsh");
    let listed: Vec<String> = hooks
        .lines()
        .filter_map(|line| line.trim().strip_prefix("!insertmacro RUNG_SUPPORTS \""))
        .map(|rest| rest.trim_end_matches('"').to_string())
        .collect();
    assert_eq!(listed, offered, "windows/hooks.nsh");
    let code: Vec<&str> = hooks
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with(';') && !line.is_empty())
        .collect();
    for line in &code {
        assert!(
            !line.contains("Classes\\."),
            "a type's own key is written: {line}"
        );
        if line.contains("RegStr") || line.contains("RegKey") {
            assert!(
                line.contains("SHCTX \"${RUNG_APPLICATION_KEY}"),
                "the registry is touched outside the app's own key: {line}"
            );
        }
    }
    let uninstall = hooks
        .split_once("!macro NSIS_HOOK_POSTUNINSTALL")
        .expect("the uninstaller's hook")
        .1;
    assert!(
        uninstall.contains("DeleteRegKey SHCTX \"${RUNG_APPLICATION_KEY}\""),
        "the uninstaller takes the key away"
    );
}

/// What the page is told was opened, by an event.
fn told(app: &tauri::App<MockRuntime>) -> std::sync::mpsc::Receiver<(String, Value)> {
    use tauri::Listener;
    let (sender, receiver) = std::sync::mpsc::channel();
    for event in ["rung:opened", "rung:failed"] {
        let sender = sender.clone();
        app.listen(event, move |message| {
            let _ = sender.send((
                event.to_string(),
                serde_json::from_str(message.payload()).unwrap(),
            ));
        });
    }
    receiver
}

const A_WHILE: std::time::Duration = std::time::Duration::from_secs(30);

#[test]
fn a_file_handed_over_before_the_page_asks_is_what_the_page_starts_with() {
    let (app, window) = started("handed-early", "main", vec![]);
    rung_app::outside::arrived(app.handle(), vec![fixture()]);
    let start = call(&window, "start", json!({})).expect("start");
    assert_eq!(start["problem"], Value::Null);
    assert_eq!(
        start["opened"]["document"]["fileName"],
        json!("motor_before.L5X")
    );
}

#[test]
fn a_second_file_handed_over_early_makes_a_comparison() {
    let (app, window) = started("handed-two-early", "main", vec![fixture()]);
    rung_app::outside::arrived(
        app.handle(),
        vec![fixture().with_file_name("motor_after.L5X")],
    );
    let start = call(&window, "start", json!({})).expect("start");
    assert_eq!(start["opened"]["kind"], json!("comparison"), "{start}");
}

#[test]
fn a_file_handed_over_while_the_app_runs_opens_in_its_window() {
    let (app, window) = started("handed-late", "main", vec![]);
    let events = told(&app);
    call(&window, "start", json!({})).expect("start");

    // A name with a space and letters outside ASCII, as a folder on a
    // person's computer has.
    let folder = temp_file("handed-late-files").with_file_name("Línea 4 änderung");
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("Förderband línea 4.L5X");
    std::fs::copy(fixture(), &file).unwrap();

    rung_app::outside::arrived(app.handle(), vec![file.clone()]);
    let (event, opened) = events.recv_timeout(A_WHILE).expect("the page is told");
    assert_eq!(event, "rung:opened", "{opened}");
    assert_eq!(
        opened["document"]["fileName"],
        json!("Förderband línea 4.L5X")
    );

    // Two files selected together come one after the other on Windows.
    rung_app::outside::arrived(app.handle(), vec![fixture()]);
    rung_app::outside::arrived(
        app.handle(),
        vec![fixture().with_file_name("motor_after.L5X")],
    );
    rung_app::outside::arrived(app.handle(), vec![fixture()]);
    let (event, opened) = events.recv_timeout(A_WHILE).expect("the page is told");
    assert_eq!(event, "rung:opened", "{opened}");
    assert_eq!(
        opened["kind"],
        json!("comparison"),
        "two files a moment apart are compared, and one named twice is one"
    );
    assert!(
        events.recv_timeout(rung_app::outside::GATHER * 4).is_err(),
        "and the page is told once"
    );

    // Three are not guessed at.
    rung_app::outside::arrived(
        app.handle(),
        vec![fixture(), fixture().with_file_name("motor_after.L5X"), file],
    );
    let (event, problem) = events.recv_timeout(A_WHILE).expect("the page is told");
    assert_eq!(event, "rung:failed", "{problem}");

    // A second copy started with nothing to open only asks for the window.
    rung_app::outside::started_again(app.handle(), Launch::default());
    assert!(events.recv_timeout(rung_app::outside::GATHER * 4).is_err());
}

// ---------------------------------------------------------------------------
// Calling commands the way the page does.

fn fixture() -> PathBuf {
    app_dir().join("../examples/motor_before.L5X")
}

/// A fresh folder for the app's settings.
fn settings_folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rung-app-shell-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A file in a fresh folder.
fn temp_file(tag: &str) -> PathBuf {
    settings_folder(tag).join("recent.json")
}

/// The made-up tag-role model of `rung_roles::sample`, in a file with its
/// settings beside it: it points out a tag whose name spells a protective
/// kind.
fn sample_weights(tag: &str) -> PathBuf {
    write_weights(&format!("{tag}-roles"), &rung_roles::sample::weights())
}

fn write_weights(tag: &str, bytes: &[u8]) -> PathBuf {
    let file = temp_file(tag).with_file_name("tag-roles.safetensors");
    std::fs::write(&file, bytes).unwrap();
    std::fs::write(
        rung_roles::settings::beside(&file),
        rung_roles::sample::settings(),
    )
    .unwrap();
    file
}

/// Asks for a file's roles the way the page does, until its tags are
/// labelled: each answer is held back a moment while they are not.
fn roles_when_ready(window: &WebviewWindow<MockRuntime>, doc: u64) -> Value {
    for _ in 0..20 {
        let roles = call(window, "roles", json!({ "doc": doc, "wait": true })).expect("roles");
        if roles["state"] != json!("working") {
            return roles;
        }
    }
    panic!("the tags were not labelled within 30 s");
}

/// The app on the mock runtime with these options and one window under
/// `label`. The one place the app's context is made: on macOS the macro
/// embeds the property list, and a second use in one program does not link.
fn started_with(
    label: &str,
    options: Options,
) -> (tauri::App<MockRuntime>, WebviewWindow<MockRuntime>) {
    let app = builder(mock_builder(), options)
        .build(tauri::generate_context!())
        .expect("the app builds");
    let window = WebviewWindowBuilder::new(&app, label, WebviewUrl::default())
        .build()
        .expect("a window");
    (app, window)
}

/// The app started as if `paths` had been given on the command line, with
/// the made-up tag-role model.
fn started(
    tag: &str,
    label: &str,
    paths: Vec<PathBuf>,
) -> (tauri::App<MockRuntime>, WebviewWindow<MockRuntime>) {
    let options = Options {
        launch: Launch {
            paths,
            ..Launch::default()
        },
        settings_folder: Some(settings_folder(tag)),
        roles_file: Some(sample_weights(tag)),
        save_place: None,
        open_window: false,
    };
    started_with(label, options)
}

/// The app started on `paths` in its main window, with `place` asked
/// where each file is saved in place of the system's dialog.
fn started_saving(
    tag: &str,
    paths: Vec<PathBuf>,
    place: SavePlace,
) -> (tauri::App<MockRuntime>, WebviewWindow<MockRuntime>) {
    let options = Options {
        launch: Launch {
            paths,
            ..Launch::default()
        },
        settings_folder: Some(settings_folder(tag)),
        roles_file: Some(sample_weights(tag)),
        save_place: Some(place),
        open_window: false,
    };
    started_with("main", options)
}

/// A fresh folder to save into.
fn save_folder(tag: &str) -> PathBuf {
    let folder = temp_file(&format!("{tag}-saved")).with_file_name("saved");
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn call(window: &WebviewWindow<MockRuntime>, command: &str, args: Value) -> Result<Value, Value> {
    let request = InvokeRequest {
        cmd: command.to_string(),
        callback: CallbackFn(0),
        error: CallbackFn(1),
        // The address a page of the app itself has: Windows serves it over
        // `http://tauri.localhost`, the other systems over `tauri://localhost`.
        url: if cfg!(windows) {
            "http://tauri.localhost"
        } else {
            "tauri://localhost"
        }
        .parse()
        .unwrap(),
        body: InvokeBody::Json(args),
        headers: Default::default(),
        invoke_key: INVOKE_KEY.to_string(),
    };
    get_ipc_response(window, request)
        .map(|body| body.deserialize::<Value>().expect("a JSON answer"))
}

#[test]
fn the_page_can_open_what_the_command_line_named_and_draw_it() {
    let (_app, window) = started("draw", "main", vec![fixture()]);

    let start = call(&window, "start", json!({})).expect("start");
    assert_eq!(start["problem"], Value::Null);
    assert_eq!(start["check"], json!(false));
    let document = &start["opened"]["document"];
    assert_eq!(start["opened"]["kind"], json!("document"));
    let doc = document["id"].as_u64().expect("a document number");
    let routine = document["first"]
        .as_u64()
        .unwrap_or_else(|| panic!("a first routine: {document}"));

    // The page is never told where the file is.
    let folder = fixture().parent().unwrap().canonicalize().unwrap();
    let whole = start.to_string();
    assert!(
        !whole.contains(folder.to_string_lossy().as_ref()),
        "the answer carries the folder path"
    );

    let view = call(
        &window,
        "routine",
        json!({ "doc": doc, "routine": routine }),
    )
    .expect("routine");
    assert_eq!(view["body"], json!("rungs"));
    assert!(view["count"].as_u64().expect("a rung count") > 0);
    let rungs = call(
        &window,
        "rungs",
        json!({ "doc": doc, "routine": routine, "start": 0, "count": 5 }),
    )
    .expect("rungs");
    let rungs = rungs.as_array().unwrap();
    assert!(!rungs.is_empty());
    let svg = rungs[0]["svg"].as_str().unwrap();
    assert!(svg.starts_with("<svg"), "{svg:.80}");
    assert!(!svg.contains("<style") && !svg.contains("<script"));

    let hits = call(
        &window,
        "search",
        json!({ "doc": doc, "query": "motor", "limit": 20 }),
    )
    .expect("search");
    assert!(!hits.as_array().unwrap().is_empty());

    // The file went onto the list of recent files, in the test's own folder.
    let recent = call(&window, "recent", json!({})).expect("recent");
    assert_eq!(recent.as_array().unwrap().len(), 1);
    assert_eq!(
        call(&window, "clear_recent", json!({})).expect("clear"),
        json!([])
    );

    // A number that is not open, and arguments of the wrong kind, are errors.
    assert!(call(
        &window,
        "routine",
        json!({ "doc": doc + 100, "routine": routine })
    )
    .is_err());
    assert!(call(
        &window,
        "routine",
        json!({ "doc": "../../etc/passwd", "routine": 0 })
    )
    .is_err());
    assert!(call(&window, "open_recent", json!({ "index": 40 })).is_err());
    assert!(call(&window, "open_listed", json!({ "listing": 1, "index": 0 })).is_err());
}

/// An archive that holds more than one program is a list to choose from,
/// and the one chosen opens, then and again from the list of recent files.
#[test]
fn an_archive_of_several_programs_is_listed_and_the_one_chosen_opens() {
    let before = std::fs::read(fixture()).unwrap();
    let after = std::fs::read(app_dir().join("../examples/motor_after.L5X")).unwrap();
    let archive = temp_file("archive").with_file_name("backups.zip");
    std::fs::write(
        &archive,
        stored_zip::archive(&[
            ("line/motor_before.L5X", &before),
            ("line/motor_after.L5X", &after),
        ]),
    )
    .unwrap();
    let (_app, window) = started("archive-settings", "main", vec![archive.clone()]);
    let start = call(&window, "start", json!({})).expect("start");
    let listing = &start["opened"]["listing"];
    assert_eq!(listing["folder"], json!("backups.zip"), "{start}");
    assert_eq!(
        listing["files"],
        json!([
            { "name": "line/motor_after.L5X", "format": "Rockwell L5X" },
            { "name": "line/motor_before.L5X", "format": "Rockwell L5X" },
        ])
    );
    let opened = call(
        &window,
        "open_listed",
        json!({ "listing": listing["id"], "index": 1 }),
    )
    .expect("the chosen program opens");
    assert_eq!(
        opened["document"]["fileName"],
        json!("motor_before.L5X"),
        "{opened}"
    );

    // It is on the list of recent files, above the archive, and opens from there as long as the archive is there.
    let recent = call(&window, "recent", json!({})).expect("recent");
    assert_eq!(recent[0]["name"], json!("motor_before.L5X"), "{recent}");
    assert_eq!(
        (&recent[1]["name"], &recent[1]["detail"]),
        (&json!("backups.zip"), &json!("Archive")),
        "{recent}"
    );
    let again =
        call(&window, "open_recent", json!({ "index": 0 })).expect("it opens from the list");
    assert_eq!(again["document"]["fileName"], json!("motor_before.L5X"));
    std::fs::remove_file(&archive).unwrap();
    let gone = call(&window, "open_recent", json!({ "index": 0 })).unwrap_err();
    assert!(gone.as_str().unwrap().contains("is no longer in"), "{gone}");
}

#[test]
fn two_paths_on_the_command_line_are_compared() {
    let after = app_dir().join("../examples/motor_after.L5X");
    let (_app, window) = started("compare", "main", vec![fixture(), after]);
    let start = call(&window, "start", json!({})).expect("start");
    assert_eq!(start["opened"]["kind"], json!("comparison"), "{start}");
    let comparison = start["opened"]["comparison"]["id"].as_u64().unwrap();
    for in_place in [false, true] {
        let detail = call(
            &window,
            "change",
            json!({ "comparison": comparison, "index": 0, "inPlace": in_place }),
        )
        .expect("change");
        assert!(detail.is_object());
    }
    let swapped = call(&window, "swap_sides", json!({ "comparison": comparison })).expect("swap");
    assert_ne!(swapped["comparison"]["id"].as_u64().unwrap(), comparison);
    assert!(call(
        &window,
        "change",
        json!({ "comparison": comparison, "index": 0, "inPlace": false })
    )
    .is_err());
}

#[test]
fn nothing_but_rungs_own_commands_can_be_called() {
    let (_app, window) = started("refused", "main", vec![]);
    assert!(call(&window, "start", json!({})).is_ok());
    for (command, args) in [
        // The dialog plugin is used from Rust only; the page has no permission for it.
        ("plugin:dialog|open", json!({ "options": {} })),
        ("plugin:dialog|save", json!({ "options": {} })),
        ("plugin:dialog|message", json!({ "message": "x" })),
        // Compiled in as a dependency of the dialog plugin, never registered.
        ("plugin:fs|read_text_file", json!({ "path": "/etc/hosts" })),
        (
            "plugin:shell|execute",
            json!({ "program": "sh", "args": [] }),
        ),
        // Parts of Tauri itself that the capability does not grant.
        ("plugin:path|resolve_directory", json!({ "directory": 1 })),
        ("plugin:window|close", json!({})),
        (
            "plugin:webview|create_webview_window",
            json!({ "options": { "label": "x" } }),
        ),
        ("plugin:app|version", json!({})),
        (
            "plugin:event|emit",
            json!({ "event": "rung:opened", "payload": {} }),
        ),
        ("open_path", json!({ "path": "/etc/hosts" })),
        ("read", json!({ "path": "/etc/hosts" })),
    ] {
        let answer = call(&window, command, args);
        assert!(answer.is_err(), "{command} was answered: {answer:?}");
    }
}

#[test]
fn a_window_that_is_not_the_main_one_can_call_nothing() {
    let (_app, window) = started("other", "other", vec![fixture()]);
    for command in COMMANDS {
        // The dialog commands would never get as far as a dialog: they are
        // refused before they run, which is the point.
        let answer = call(&window, command, json!({}));
        let refusal = answer.expect_err(command).to_string();
        assert!(refusal.contains("not allowed"), "{command}: {refusal}");
    }
}

/// A file with bidirectional overrides and terminal controls in a tag name,
/// a comment and a structured text line. Whatever the page asks for, no
/// answer carries one of those characters: the terminal and the HTML export
/// strip them, and so does the app.
#[test]
fn no_answer_carries_a_bidirectional_override_or_a_control_character() {
    use rung_model::{Convention, Instruction, Node, Program, Project, Routine, Rung, Tag};
    const TRICK: &str = "Valve\u{202e}nepO\u{2066}_\u{1b}[2J\u{9b}";
    let mut project = Project::default();
    project.source.convention = Convention::Rockwell;
    project.controller.name = TRICK.to_string();
    let mut program = Program::new("Main");
    program
        .tags
        .push(Tag::new(TRICK, "BOOL").with_description(TRICK));
    let rung = Rung::ladder(
        0,
        Node::series(vec![Instruction::new("XIC").operand(TRICK).into()]),
    )
    .with_comment(TRICK);
    program.routines.push(Routine::ladder("Ladder", vec![rung]));
    program.routines.push(Routine::structured_text(
        "Text",
        &format!("IF a THEN (* {TRICK} *)\n  b := 1;\nEND_IF;"),
    ));
    project.controller.programs.push(program);
    let file = temp_file("bidi").with_file_name("trick.json");
    std::fs::write(&file, serde_json::to_vec(&project).unwrap()).unwrap();

    let (_app, window) = started("bidi-recent", "main", vec![file]);
    let dirty = |value: &Value| {
        value.to_string().chars().any(|c| {
            matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{7f}'..='\u{9f}')
                || (c < ' ' && c != '\n' && c != '\t')
        })
    };
    // `to_string` writes controls below U+0020 as escapes, so look for those too.
    let escaped = |value: &Value| {
        value.to_string().contains("\\u001b") || value.to_string().contains("\\u202e")
    };
    let check = |what: &str, value: &Value| {
        assert!(
            !dirty(value) && !escaped(value),
            "{what} carries a control character: {value}"
        )
    };

    let start = call(&window, "start", json!({})).expect("start");
    check("start", &start);
    let doc = start["opened"]["document"]["id"]
        .as_u64()
        .expect("a document number");
    assert_eq!(start["opened"]["document"]["title"], json!("ValvenepO_[2J"));
    for routine in 0..2 {
        check(
            "routine",
            &call(
                &window,
                "routine",
                json!({ "doc": doc, "routine": routine }),
            )
            .expect("routine"),
        );
        check(
            "rungs",
            &call(
                &window,
                "rungs",
                json!({ "doc": doc, "routine": routine, "start": 0, "count": 5 }),
            )
            .expect("rungs"),
        );
        let lines = call(
            &window,
            "lines",
            json!({ "doc": doc, "routine": routine, "start": 0, "count": 50 }),
        )
        .expect("lines");
        check("lines", &lines);
        if routine == 1 {
            assert_eq!(lines[0], json!("IF a THEN (* ValvenepO_[2J *)"));
        }
    }
    let tags = call(
        &window,
        "tags",
        json!({ "doc": doc, "scope": { "kind": "program", "index": 0 }, "start": 0, "count": 50 }),
    )
    .expect("tags");
    assert!(tags.to_string().contains("ValvenepO_[2J"), "{tags}");
    check("tags", &tags);
    check(
        "search",
        &call(
            &window,
            "search",
            json!({ "doc": doc, "query": "valve", "limit": 20 }),
        )
        .expect("search"),
    );
    check(
        "xref",
        &call(
            &window,
            "xref",
            json!({ "doc": doc, "routine": 0, "tag": TRICK }),
        )
        .expect("xref"),
    );
    check(
        "hover",
        &call(
            &window,
            "hover",
            json!({ "doc": doc, "routine": 0, "kind": "tag", "text": TRICK }),
        )
        .expect("hover"),
    );
    check(
        "recent",
        &call(&window, "recent", json!({})).expect("recent"),
    );
    // An error is a sentence, and it is cleaned as well.
    let error = call(
        &window,
        "routine",
        json!({ "doc": doc + 100, "routine": 0 }),
    )
    .expect_err("no such document");
    check("error", &error);
}

/// What the person chose is kept through the one command for it, is in the
/// settings folder afterwards, and is what the next start gives its page.
/// What the settings folder's file of choices holds; `None` while there is
/// no file.
fn kept_in(folder: &std::path::Path) -> Option<Value> {
    let bytes = std::fs::read(folder.join(rung_app::settings::PREFERENCES_FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

#[test]
fn a_window_that_moved_is_written_down_without_the_app_being_told_it_ends() {
    let folder = settings_folder("moved");
    let (app, _window) = started_with(
        "main",
        Options {
            launch: Launch::default(),
            settings_folder: Some(folder.clone()),
            roles_file: None,
            save_place: None,
            open_window: false,
        },
    );
    assert_eq!(kept_in(&folder), None, "nothing is written at the start");
    // A drag: many changes close together, and one write after the last.
    for _ in 0..20 {
        rung_app::window::changed(app.handle());
    }
    assert_eq!(kept_in(&folder), None, "not while the window is moving");
    let from = std::time::Instant::now();
    while kept_in(&folder).is_none() && from.elapsed() < rung_app::window::SETTLED * 20 {
        std::thread::sleep(rung_app::window::SETTLED / 4);
    }
    let kept = kept_in(&folder).expect("the place is written once the window is still");
    assert!(kept["window"]["width"].is_u64(), "{kept}");
    assert!(kept["window"]["x"].is_i64(), "{kept}");
}

#[test]
fn the_window_is_written_down_when_the_app_ends_whether_or_not_it_is_still_there() {
    let folder = settings_folder("ended");
    let (app, window) = started_with(
        "main",
        Options {
            launch: Launch::default(),
            settings_folder: Some(folder.clone()),
            roles_file: None,
            save_place: None,
            open_window: false,
        },
    );
    rung_app::window::remember(app.handle());
    let kept = kept_in(&folder).expect("written at once, with no wait");
    assert!(kept["window"].is_object(), "{kept}");
    // The window goes, and the app ends after it: what was written stays.
    window.destroy().expect("the window closes");
    rung_app::window::remember(app.handle());
    assert_eq!(kept_in(&folder), Some(kept));
}

#[test]
fn a_choice_the_page_keeps_is_there_at_the_next_start() {
    let folder = settings_folder("kept");
    let options = || Options {
        launch: Launch::default(),
        settings_folder: Some(folder.clone()),
        roles_file: None,
        save_place: None,
        open_window: false,
    };
    let script = |app: &tauri::App<MockRuntime>| {
        app.state::<rung_app::commands::AppState>()
            .preferences
            .lock()
            .unwrap()
            .script()
    };
    {
        let (app, window) = started_with("main", options());
        assert!(
            script(&app).contains("Object.freeze({})"),
            "nothing is kept at first: {}",
            script(&app)
        );
        call(
            &window,
            "keep_preference",
            json!({ "name": "theme", "word": "dark" }),
        )
        .expect("a theme is kept");
        call(
            &window,
            "keep_preference",
            json!({ "name": "roles", "word": "off" }),
        )
        .expect("the labels are kept");
        for (name, word) in [("theme", "</script>"), ("path", "x"), ("theme", "")] {
            assert!(
                call(
                    &window,
                    "keep_preference",
                    json!({ "name": name, "word": word })
                )
                .is_err(),
                "{name}={word} was kept"
            );
        }
    }
    let written = std::fs::read_to_string(folder.join(rung_app::settings::PREFERENCES_FILE))
        .expect("the choices are in the settings folder");
    assert!(
        written.contains("\"dark\"") && !written.contains("script"),
        "{written}"
    );
    let (app, _window) = started_with("other", options());
    assert!(
        script(&app).contains(r#"Object.freeze({"roles":"off","theme":"dark"})"#),
        "{}",
        script(&app)
    );
    // The app's own window opens with them, and closing it writes nothing odd.
    let main = rung_app::window::open(app.handle()).expect("the window opens");
    assert_eq!(main.label(), rung_app::window::MAIN);
    rung_app::window::remember(app.handle());
    let after = std::fs::read_to_string(folder.join(rung_app::settings::PREFERENCES_FILE)).unwrap();
    assert!(
        after.contains("\"dark\"") && after.contains("\"off\""),
        "{after}"
    );
}

/// The welcome screen is headings and the things to click: no line says
/// how to use the page.
#[test]
fn the_welcome_screen_carries_labels_and_no_hints() {
    let welcome = text("ui/welcome.js");
    assert!(welcome.contains("'Recent'") && welcome.contains("'Start'"));
    for hint in ["New to", "Hover", "Click to", "Tip"] {
        assert!(!welcome.contains(hint), "the welcome screen says {hint:?}");
    }
}

// ---------------------------------------------------------------------------
// Tag roles. The made-up model stands in for the trained one.

fn role_of<'a>(marks: &'a Value, tag: &str) -> Option<&'a Value> {
    marks
        .as_array()
        .unwrap()
        .iter()
        .find(|mark| mark["tag"] == json!(tag))
}

#[test]
fn a_file_is_open_before_its_roles_and_they_fill_in_after() {
    let (_app, window) = started("roles", "main", vec![fixture()]);
    let start = call(&window, "start", json!({})).expect("start");
    let document = &start["opened"]["document"];
    let doc = document["id"].as_u64().expect("a document number");
    // The answer to `start` holds the whole file and nothing about roles.
    assert!(!start.to_string().contains("bypass\""), "{start}");

    let roles = roles_when_ready(&window, doc);
    assert_eq!(roles["state"], json!("ready"));
    assert_eq!(roles["model"], json!("sample"));
    assert_eq!(roles["note"], Value::Null);
    assert_eq!(
        roles["counts"],
        json!({ "trip": 1, "condition": 0, "bypass": 1 })
    );
    assert_eq!(
        roles["kinds"],
        json!([
            { "kind": "trip", "heading": "Trips", "count": 1 },
            { "kind": "condition", "heading": "Interlocks", "count": 0 },
            { "kind": "bypass", "heading": "Bypasses", "count": 1 },
        ])
    );
    let rows = roles["rows"].as_array().unwrap();
    let listed: Vec<(&str, &str, &str)> = rows
        .iter()
        .map(|row| {
            (
                row["name"].as_str().unwrap(),
                row["kind"].as_str().unwrap(),
                row["label"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            ("Motor1_OL_Trip", "trip", "Trip"),
            ("Guard_Bypass_Key", "bypass", "Bypass")
        ],
        "trips first, and no other tag"
    );
    assert!(
        rows.iter().all(|row| row["uses"].as_u64().unwrap() > 0),
        "{rows:?}"
    );
    assert!(
        (roles["labelled"].as_u64().unwrap() as usize) > rows.len(),
        "most tags are read and not pointed out"
    );

    // On the rungs: the tags drawn in each routine that are pointed out.
    let mut drawn = Vec::new();
    for routine in 0..document["routines"].as_u64().unwrap() {
        let marks = call(
            &window,
            "routine_roles",
            json!({ "doc": doc, "routine": routine }),
        )
        .expect("routine_roles");
        if let Some(mark) = role_of(&marks, "Guard_Bypass_Key") {
            assert_eq!(
                (&mark["kind"], &mark["label"]),
                (&json!("bypass"), &json!("Bypass"))
            );
            let rungs = call(
                &window,
                "rungs",
                json!({ "doc": doc, "routine": routine, "start": 0, "count": 60 }),
            )
            .expect("rungs");
            assert!(
                rungs
                    .to_string()
                    .contains("data-tag=\\\"Guard_Bypass_Key\\\""),
                "the mark is under the text the drawing carries"
            );
            let card = call(&window, "hover", json!({ "doc": doc, "routine": routine, "kind": "tag", "text": "Guard_Bypass_Key" })).expect("hover");
            assert_eq!(card["role"]["kind"], json!("bypass"));
            // A tag the model does not point out gets nothing.
            let plain = call(
                &window,
                "hover",
                json!({ "doc": doc, "routine": routine, "kind": "tag", "text": "Start_PB" }),
            )
            .expect("hover");
            assert_eq!(plain["role"], Value::Null);
            assert_eq!(role_of(&marks, "Start_PB"), None);
        }
        drawn.extend(
            marks
                .as_array()
                .unwrap()
                .iter()
                .map(|mark| mark["tag"].as_str().unwrap().to_string()),
        );
    }
    assert!(
        drawn.iter().any(|tag| tag == "Guard_Bypass_Key")
            && drawn.iter().any(|tag| tag.starts_with("Motor1_OL_Trip")),
        "{drawn:?}"
    );

    // The row's reference finds the tag in the cross-reference.
    let xref = call(
        &window,
        "xref",
        json!({ "doc": doc, "routine": null, "tag": rows[1]["reference"] }),
    )
    .expect("xref");
    assert_eq!(xref["name"], json!("Guard_Bypass_Key"));
    assert!(call(&window, "roles", json!({ "doc": doc + 100 })).is_err());
    assert!(call(
        &window,
        "routine_roles",
        json!({ "doc": doc, "routine": 9_999 })
    )
    .is_err());
}

#[test]
fn a_change_that_touches_protective_logic_is_marked() {
    let after = app_dir().join("../examples/motor_after.L5X");
    let (_app, window) = started("roles-compare", "main", vec![fixture(), after]);
    let start = call(&window, "start", json!({})).expect("start");
    let comparison = &start["opened"]["comparison"];
    let id = comparison["id"].as_u64().unwrap();
    for side in ["old", "new"] {
        roles_when_ready(&window, comparison[side]["doc"].as_u64().unwrap());
    }
    let roles = call(&window, "compare_roles", json!({ "comparison": id })).expect("compare_roles");
    assert_eq!(roles["state"], json!("ready"));
    let touching = roles["changes"].as_array().unwrap();
    let changes = comparison["changes"].as_array().unwrap();
    assert!(
        !touching.is_empty() && touching.len() < changes.len(),
        "{} of {} changes",
        touching.len(),
        changes.len()
    );
    for change in touching {
        let row = &changes[change["index"].as_u64().unwrap() as usize];
        assert_eq!(
            row["category"],
            json!("logic"),
            "only a logic change is marked: {row}"
        );
        assert!(!change["marks"].as_array().unwrap().is_empty());
    }
    // The new bypass in the newer file is found on the change that brings it.
    let all = touching
        .iter()
        .flat_map(|change| change["marks"].as_array().unwrap())
        .collect::<Vec<_>>();
    assert!(
        all.iter()
            .any(|mark| mark["tag"] == json!("Maint_Bypass") && mark["kind"] == json!("bypass")),
        "{all:?}"
    );
    // A tag that is not pointed out marks no change.
    assert!(
        all.iter()
            .all(|mark| ["trip", "condition", "bypass"].contains(&mark["kind"].as_str().unwrap())),
        "{all:?}"
    );
    assert!(call(&window, "compare_roles", json!({ "comparison": id + 100 })).is_err());
}

#[test]
fn without_weights_or_with_damaged_ones_the_app_works_and_shows_no_roles() {
    let missing = temp_file("roles-missing").with_file_name("nothing-here.safetensors");
    let mut bytes = rung_roles::sample::weights();
    bytes.truncate(bytes.len() / 3);
    let damaged = write_weights("roles-damaged", &bytes);
    let no_settings = temp_file("roles-no-settings").with_file_name("tag-roles.safetensors");
    std::fs::write(&no_settings, rung_roles::sample::weights()).unwrap();
    for (tag, file) in [
        ("no-weights", missing),
        ("bad-weights", damaged),
        ("no-settings", no_settings),
    ] {
        let options = Options {
            launch: Launch {
                paths: vec![fixture()],
                ..Launch::default()
            },
            settings_folder: Some(settings_folder(tag)),
            roles_file: Some(file),
            save_place: None,
            open_window: false,
        };
        let (_app, window) = started_with("main", options);
        let start = call(&window, "start", json!({})).expect("start");
        let doc = start["opened"]["document"]["id"]
            .as_u64()
            .expect("the file opens");
        let roles = roles_when_ready(&window, doc);
        assert_eq!(roles["state"], json!("none"), "{tag}");
        assert_eq!(roles["rows"], json!([]));
        assert_eq!(
            call(
                &window,
                "routine_roles",
                json!({ "doc": doc, "routine": 0 })
            )
            .expect("routine_roles"),
            json!([])
        );
        let card = call(
            &window,
            "hover",
            json!({ "doc": doc, "routine": 1, "kind": "tag", "text": "Start_PB" }),
        )
        .expect("hover");
        assert_eq!(card["role"], Value::Null);
    }
}

#[test]
fn a_model_trained_on_other_card_text_says_so_in_the_view() {
    let file = write_weights("roles-older", &rung_roles::sample::weights_for_cards(1));
    let options = Options {
        launch: Launch {
            paths: vec![fixture()],
            ..Launch::default()
        },
        settings_folder: Some(settings_folder("older")),
        roles_file: Some(file),
        save_place: None,
        open_window: false,
    };
    let (_app, window) = started_with("main", options);
    let start = call(&window, "start", json!({})).expect("start");
    let roles = roles_when_ready(&window, start["opened"]["document"]["id"].as_u64().unwrap());
    assert!(
        roles["note"].as_str().unwrap().contains("version 1"),
        "{roles}"
    );
}

/// The names of the kinds are written in `rung-roles` and come to the page
/// with the answers. No script of the page, the desktop's or the web
/// build's, writes one.
#[test]
fn the_page_writes_no_kind_name_of_its_own() {
    let mut scripts: Vec<(String, String)> = ui_files()
        .into_iter()
        .filter(|(name, _)| name.ends_with(".js") || name.ends_with(".html"))
        .collect();
    let web = app_dir().join("../web/page");
    for entry in std::fs::read_dir(&web).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|extension| extension == "js") {
            scripts.push((
                path.display().to_string(),
                std::fs::read_to_string(&path).unwrap(),
            ));
        }
    }
    for (name, source) in scripts {
        // A label can be the same word as its key (`trip`), which a script
        // may write, so the headings are what is looked for.
        let lower = source.to_lowercase();
        for kind in rung_roles::Kind::ALL {
            let heading = kind.heading().to_lowercase();
            let written = ['\'', '"', '`']
                .iter()
                .any(|quote| lower.contains(&format!("{quote}{heading}{quote}")));
            assert!(!written, "{name} writes the heading {:?}", kind.heading());
        }
        assert!(
            !lower.contains("interlock") && !lower.contains("safety condition"),
            "{name} writes a kind name"
        );
    }
}

/// Every tag a model points out is shown as one. The page builds such a
/// mark in one place, and that place puts the badge on it and no sentence.
#[test]
fn every_mark_on_the_page_carries_the_ai_badge_and_nothing_else() {
    let roles = text("ui/roles.js");
    assert!(
        roles.contains("class: 'ai', role: 'img', 'aria-label': 'AI'")
            && roles.contains("h('span', null, 'AI')"),
        "the badge, named AI, with the letters in it"
    );
    assert!(
        !roles.contains("title:"),
        "a mark carries its kind and the badge, and no sentence"
    );
    assert!(!roles.contains("%"), "the model's own number is not shown");
    for (name, source) in ui_files() {
        assert!(
            !source.to_lowercase().contains("intellisense"),
            "{name} uses another company's trademark"
        );
        if name.ends_with(".js") && name != "roles.js" {
            assert!(
                !source.contains("'rc rc-") && !source.contains("class: 'ai'"),
                "{name} draws a mark without roles.js"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Saving, through the command the page calls. Only the question "where?"
// is answered here and not by the system's dialog.

const CLOCK: fn() -> Value = || json!({ "nowMs": 1_796_000_000_000_u64, "offsetMinutes": 60 });

/// How many pages a PDF file says it has.
fn pdf_pages(bytes: &[u8]) -> usize {
    assert!(bytes.starts_with(b"%PDF-1."), "a PDF file");
    assert!(
        bytes.trim_ascii_end().ends_with(b"%%EOF"),
        "a whole PDF file"
    );
    let count = |needle: &[u8]| {
        bytes
            .windows(needle.len())
            .filter(|window| *window == needle)
            .count()
    };
    count(b"/Type /Page") - count(b"/Type /Pages")
}

fn files_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_routine_and_a_whole_file_are_saved_as_pdf_and_the_tables_and_the_page_beside_them() {
    let folder = save_folder("save-file");
    let (_app, window) = started_saving(
        "save-file",
        vec![fixture()],
        SavePlace::folder(folder.clone()),
    );
    let start = call(&window, "start", json!({})).expect("start");
    let doc = start["opened"]["document"]["id"]
        .as_u64()
        .expect("a document number");
    let routine = start["opened"]["document"]["first"]
        .as_u64()
        .expect("a first routine");
    roles_when_ready(&window, doc);
    let save = |what: Value| -> String {
        let answer = call(&window, "save", json!({ "what": what, "clock": CLOCK() }))
            .unwrap_or_else(|problem| panic!("{what}: {problem}"));
        let name = answer
            .as_str()
            .unwrap_or_else(|| panic!("{what}: a name, not {answer}"))
            .to_string();
        assert!(
            !name.contains(['/', '\\']),
            "the page is told a name, not a path: {name}"
        );
        name
    };

    // Save PDF: one routine, then the whole file with cross-references.
    let name = save(
        json!({ "kind": "routine", "id": doc, "routine": routine, "uses": false, "paper": "a4" }),
    );
    let one = std::fs::read(folder.join(&name)).unwrap();
    assert!(pdf_pages(&one) >= 1, "{name}");
    let name = save(json!({ "kind": "program", "id": doc, "uses": true, "paper": "letter" }));
    let all = std::fs::read(folder.join(&name)).unwrap();
    assert!(pdf_pages(&all) >= pdf_pages(&one), "{name}");
    assert!(all.len() > one.len());
    assert!(
        all.windows(12).any(|window| window == b"0 0 792 612]"),
        "US Letter on its side"
    );

    // The tables, as a workbook (a zip) and as CSV, and the page.
    for table in ["protection", "tags"] {
        let name = save(json!({ "kind": "table", "id": doc, "table": table, "format": "xlsx" }));
        assert!(
            std::fs::read(folder.join(&name))
                .unwrap()
                .starts_with(b"PK\x03\x04"),
            "{name}"
        );
        let name = save(json!({ "kind": "table", "id": doc, "table": table, "format": "csv" }));
        let csv = std::fs::read_to_string(folder.join(&name)).unwrap();
        assert!(
            csv.trim_start_matches('\u{feff}').starts_with("Tag,"),
            "{name}: {csv:.80}"
        );
    }
    let name = save(json!({ "kind": "document", "id": doc }));
    assert!(
        std::fs::read_to_string(folder.join(&name))
            .unwrap()
            .to_lowercase()
            .starts_with("<!doctype html>"),
        "{name}"
    );

    assert_eq!(files_in(&folder).len(), 7, "{:?}", files_in(&folder));
    // What is not open cannot be saved, and nothing is written for it.
    assert!(call(&window, "save", json!({ "what": { "kind": "program", "id": doc + 100, "uses": false, "paper": "a4" }, "clock": CLOCK() })).is_err());
    assert_eq!(files_in(&folder).len(), 7);
}

#[test]
fn a_comparison_is_saved_as_a_change_report_and_as_a_page() {
    let folder = save_folder("save-report");
    let after = app_dir().join("../examples/motor_after.L5X");
    let (_app, window) = started_saving(
        "save-report",
        vec![fixture(), after],
        SavePlace::folder(folder.clone()),
    );
    let start = call(&window, "start", json!({})).expect("start");
    let comparison = start["opened"]["comparison"]["id"]
        .as_u64()
        .expect("a comparison number");

    // Save report.
    let what = json!({ "kind": "report", "id": comparison, "inPlace": false, "anyway": false, "paper": "a4" });
    let name =
        call(&window, "save", json!({ "what": what, "clock": CLOCK() })).expect("save report");
    let name = name.as_str().expect("a name");
    assert!(name.ends_with(".pdf"), "{name}");
    let report = std::fs::read(folder.join(name)).unwrap();
    assert!(pdf_pages(&report) >= 1);
    assert!(
        report
            .windows(18)
            .any(|window| window == b"0 0 841.89 595.28]"),
        "A4 on its side"
    );

    let what = json!({ "kind": "comparison", "id": comparison, "inPlace": true, "anyway": false });
    let name = call(&window, "save", json!({ "what": what, "clock": CLOCK() })).expect("save page");
    let page = std::fs::read_to_string(folder.join(name.as_str().unwrap())).unwrap();
    assert!(page.to_lowercase().starts_with("<!doctype html>") && page.contains("Start_PB"));
    assert_eq!(files_in(&folder).len(), 2);
}

#[test]
fn a_save_that_is_not_given_a_place_writes_nothing_and_one_that_cannot_be_written_says_so() {
    let folder = save_folder("save-none");
    let what = || json!({ "kind": "program", "id": 1, "uses": false, "paper": "a4" });

    // The dialog was closed.
    let (_app, window) = started_saving("save-none", vec![fixture()], SavePlace::new(|_| None));
    let start = call(&window, "start", json!({})).expect("start");
    assert_eq!(start["opened"]["document"]["id"], json!(1));
    assert_eq!(
        call(&window, "save", json!({ "what": what(), "clock": CLOCK() })).expect("save"),
        Value::Null
    );
    assert_eq!(files_in(&folder), Vec::<String>::new());

    // A folder that is not there.
    let missing = folder.join("not-here");
    let (_app, window) = started_saving(
        "save-missing",
        vec![fixture()],
        SavePlace::folder(missing.clone()),
    );
    let start = call(&window, "start", json!({})).expect("start");
    let doc = start["opened"]["document"]["id"].as_u64().unwrap();
    let problem = call(&window, "save", json!({ "what": { "kind": "program", "id": doc, "uses": false, "paper": "a4" }, "clock": CLOCK() })).expect_err("nowhere to write");
    let problem = problem.to_string();
    assert!(problem.contains("Cannot save "), "{problem}");
    assert!(
        !problem.contains(folder.to_string_lossy().as_ref()),
        "the page is not told the folder: {problem}"
    );
    assert!(!missing.exists());
}

#[test]
fn a_save_does_not_write_over_the_file_that_is_open() {
    let folder = save_folder("save-over");
    let open = folder.join("motor.L5X");
    std::fs::copy(fixture(), &open).unwrap();
    let before = std::fs::read(&open).unwrap();
    let what = |doc: u64| json!({ "what": { "kind": "table", "id": doc, "table": "tags", "format": "csv" }, "clock": CLOCK() });
    let refused = |place: PathBuf, tag: &str| {
        let (_app, window) = started_saving(
            tag,
            vec![open.clone()],
            SavePlace::new(move |_| Some(place.clone())),
        );
        let start = call(&window, "start", json!({})).expect("start");
        let doc = start["opened"]["document"]["id"].as_u64().unwrap();
        call(&window, "save", what(doc))
            .expect_err("the open file is not written over")
            .to_string()
    };

    // The dialog was answered with the open file itself.
    let problem = refused(open.clone(), "save-over");
    assert!(
        problem.contains("motor.L5X is open here and is not written over."),
        "{problem}"
    );
    assert!(
        !problem.contains(folder.to_string_lossy().as_ref()),
        "the page is not told the folder: {problem}"
    );

    // And with another name for it.
    #[cfg(unix)]
    {
        let link = folder.join("tags.csv");
        std::os::unix::fs::symlink(&open, &link).unwrap();
        let problem = refused(link.clone(), "save-over-link");
        assert!(
            problem.contains("tags.csv is open here and is not written over."),
            "{problem}"
        );
        std::fs::remove_file(link).unwrap();
    }
    assert_eq!(std::fs::read(&open).unwrap(), before);
    assert_eq!(files_in(&folder), ["motor.L5X"]);

    // A name beside it is saved as before.
    let beside = folder.join("tags.csv");
    let (_app, window) = started_saving(
        "save-beside",
        vec![open.clone()],
        SavePlace::new(move |_| Some(beside.clone())),
    );
    let start = call(&window, "start", json!({})).expect("start");
    let doc = start["opened"]["document"]["id"].as_u64().unwrap();
    assert_eq!(
        call(&window, "save", what(doc)).expect("save"),
        json!("tags.csv")
    );
    assert_eq!(files_in(&folder), ["motor.L5X", "tags.csv"]);
}

#[test]
fn the_page_cannot_say_where_a_file_is_saved() {
    let folder = save_folder("save-page");
    let elsewhere = save_folder("save-page-elsewhere");
    let (_app, window) = started_saving(
        "save-page",
        vec![fixture()],
        SavePlace::folder(folder.clone()),
    );
    let start = call(&window, "start", json!({})).expect("start");
    let doc = start["opened"]["document"]["id"].as_u64().unwrap();
    let target = elsewhere.join("chosen.pdf");
    let target = target.to_string_lossy();
    // Whatever the page adds to its request, the file goes where the app
    // was told, under the name the app gives it.
    let what = json!({ "kind": "program", "id": doc, "uses": false, "paper": "a4", "path": target, "fileName": target });
    let args = json!({ "what": what, "clock": CLOCK(), "path": target, "savePlace": target, "folder": elsewhere.to_string_lossy() });
    let name = call(&window, "save", args).expect("save");
    assert_eq!(files_in(&folder), [name.as_str().unwrap().to_string()]);
    assert_eq!(files_in(&elsewhere), Vec::<String>::new());
}
