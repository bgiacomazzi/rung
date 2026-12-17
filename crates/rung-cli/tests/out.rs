//! The files `rung` writes for a person to keep: the change report, a
//! routine to print, and the tag tables; and the file facts `rung open`
//! prints. The made-up model of `rung_roles::sample` stands in for the
//! trained one.

mod support;

use std::path::{Path, PathBuf};
use support::{fixture, rung, rung_with_env, sample_project, temp_dir, write_project};

fn minimal() -> String {
    fixture("handwritten/rockwell_minimal.L5X")
        .to_str()
        .unwrap()
        .to_string()
}

fn example(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name)
        .to_str()
        .unwrap()
        .to_string()
}

/// The sample weights in a file in `dir`, with their settings beside them.
fn weights(dir: &Path) -> String {
    let file = dir.join("tag-roles.safetensors");
    std::fs::write(&file, rung_roles::sample::weights()).unwrap();
    std::fs::write(
        rung_roles::settings::beside(&file),
        rung_roles::sample::settings(),
    )
    .unwrap();
    file.to_str().unwrap().to_string()
}

fn path(dir: &Path, name: &str) -> (PathBuf, String) {
    let path = dir.join(name);
    let text = path.to_str().unwrap().to_string();
    (path, text)
}

fn is_pdf(path: &Path) -> bool {
    std::fs::read(path).unwrap().starts_with(b"%PDF-1.")
}

#[test]
fn diff_writes_the_change_report() {
    let dir = temp_dir("out-report");
    let (report, report_text) = path(&dir, "changes.pdf");
    let run = rung(&[
        "diff",
        &example("motor_before.L5X"),
        &example("motor_after.L5X"),
        "--report",
        &report_text,
        "--paper",
        "letter",
    ]);
    assert_eq!(run.code, 1, "{}", run.stderr);
    assert!(
        run.stdout.contains(&format!("Saved {report_text}")),
        "{}",
        run.stdout
    );
    assert!(is_pdf(&report));
    // US Letter on its side.
    let bytes = std::fs::read(&report).unwrap();
    assert!(
        bytes.windows(12).any(|window| window == b"0 0 792 612]"),
        "the page is 792 by 612 points"
    );

    let json = rung(&[
        "diff",
        &example("motor_before.L5X"),
        &example("motor_after.L5X"),
        "--report",
        &report_text,
        "--json",
    ]);
    assert_eq!(json.json()["report"], serde_json::json!(report_text));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn print_writes_one_routine_or_all_of_them() {
    let dir = temp_dir("out-print");
    let (one, one_text) = path(&dir, "one.pdf");
    let run = rung(&[
        "print",
        &minimal(),
        "--routine",
        "Motor_Control",
        "--pdf",
        &one_text,
        "--xref",
    ]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(
        run.stdout.starts_with(&format!("Saved {one_text} (")),
        "{}",
        run.stdout
    );
    let (all, all_text) = path(&dir, "all.pdf");
    let run = rung(&["print", &minimal(), "--pdf", &all_text, "--json"]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(run.json()["saved"][0]["path"], serde_json::json!(all_text));
    assert!(is_pdf(&one) && is_pdf(&all));
    assert!(std::fs::metadata(&all).unwrap().len() > 2_000);

    let missing = rung(&[
        "print",
        &minimal(),
        "--routine",
        "No_Such_Routine",
        "--pdf",
        &one_text,
    ]);
    assert_eq!(missing.code, 2);
    assert!(
        missing.stderr.contains("no routine named No_Such_Routine"),
        "{}",
        missing.stderr
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// Splits CSV text into records of fields, as RFC 4180 has it.
fn csv_records(text: &str) -> Vec<Vec<String>> {
    let mut records = vec![vec![String::new()]];
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let record = records.last_mut().unwrap();
        let field = record.last_mut().unwrap();
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            ('"', _) => quoted = !quoted,
            (',', false) => record.push(String::new()),
            ('\r', false) => {}
            ('\n', false) => records.push(vec![String::new()]),
            (other, _) => field.push(other),
        }
    }
    records.pop();
    records
}

#[test]
fn tags_writes_every_tag_as_csv_and_as_a_workbook() {
    let dir = temp_dir("out-tags");
    let mut project = sample_project("Out");
    let awkward = "He said \"stop\", then\nwaited \u{2014} f\u{fc}r \u{d6}lpumpe";
    let mut tag = rung_model::Tag::new("Awkward", "BOOL");
    tag.description = Some(awkward.to_string());
    let mut formula = rung_model::Tag::new("Formula", "DINT");
    formula.description = Some("=1+1".to_string());
    project.controller.tags.extend([tag, formula]);
    let file = write_project(&dir, "plant.json", &project);
    let (csv, csv_text) = path(&dir, "tags.csv");
    let (xlsx, xlsx_text) = path(&dir, "tags.xlsx");
    let run = rung(&["tags", &file, "--csv", &csv_text, "--xlsx", &xlsx_text]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(
        run.stdout
            .lines()
            .filter(|line| line.starts_with("Saved "))
            .count(),
        2,
        "{}",
        run.stdout
    );

    let text = String::from_utf8(std::fs::read(&csv).unwrap()).unwrap();
    let text = text.strip_prefix('\u{feff}').expect("a byte order mark");
    let records = csv_records(text);
    assert_eq!(
        records[0][..5],
        ["Tag", "Data type", "Declared in", "Description", "Uses"]
    );
    assert!(
        records
            .iter()
            .all(|record| record.len() == records[0].len()),
        "every record has a field a column"
    );
    let row = |name: &str| {
        records
            .iter()
            .find(|record| record[0] == name)
            .unwrap_or_else(|| panic!("{name} is listed"))
    };
    assert_eq!(row("Awkward")[3], awkward);
    assert_eq!(
        row("Formula")[3],
        "'=1+1",
        "a description is never read as a formula"
    );
    assert_eq!(row("Out")[4], "1");
    assert!(std::fs::read(&xlsx).unwrap().starts_with(b"PK"));

    let neither = rung(&["tags", &file]);
    assert_eq!(neither.code, 2);
    assert!(
        neither.stderr.contains("--xlsx out.xlsx"),
        "{}",
        neither.stderr
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn roles_writes_the_tags_pointed_out_with_where_they_are_used() {
    let dir = temp_dir("out-roles");
    let (csv, csv_text) = path(&dir, "protection.csv");
    let run = rung_with_env(
        &["roles", &minimal(), "--csv", &csv_text],
        &[("RUNG_ROLES", &weights(&dir))],
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    let text = String::from_utf8(std::fs::read(&csv).unwrap()).unwrap();
    let records = csv_records(text.strip_prefix('\u{feff}').unwrap());
    assert_eq!(records[0][0], "Tag");
    let used_in = records[0]
        .iter()
        .position(|title| title == "Used in")
        .unwrap();
    let bypass = records
        .iter()
        .find(|record| record[0] == "Guard_Bypass_Key")
        .expect("the bypass key is listed");
    // The kind is written in the words the list on screen has for it.
    assert_eq!(bypass[1], rung_roles::Kind::Bypass.label());
    assert!(
        bypass[used_in].contains("Motor_Control: rung"),
        "{bypass:?}"
    );
    assert!(
        !records.iter().any(|record| record[0] == "Start_PB"),
        "a tag that is not pointed out is not listed"
    );

    let without = rung_with_env(
        &["roles", &minimal(), "--csv", &csv_text],
        &[("RUNG_ROLES", "/no/such/file")],
    );
    assert_eq!(without.code, 2);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn open_says_what_the_file_states_about_itself_and_what_the_disk_says() {
    let run = rung(&["open", "--no-app", &example("motor_before.L5X")]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let line = |label: &str| {
        run.stdout
            .lines()
            .find(|line| line.trim_start().starts_with(label))
            .unwrap_or_else(|| panic!("{label} in\n{}", run.stdout))
    };
    assert!(
        line("Exported (in the file)").ends_with("2026-11-30 15:20"),
        "{}",
        run.stdout
    );
    assert!(line("Created (in the file)").ends_with("2026-11-30 14:00"));
    assert!(line("Last modified (on disk)").ends_with(" UTC"));

    let json = rung(&["open", "--json", &example("motor_before.L5X")]).json();
    let facts = json["facts"].as_array().unwrap();
    let fact = |label: &str, origin: &str| {
        facts
            .iter()
            .find(|fact| fact["label"] == label && fact["origin"] == origin)
            .unwrap_or_else(|| panic!("{label} ({origin})"))
    };
    assert_eq!(fact("Exported", "in the file")["value"], "2026-11-30 15:20");
    assert_eq!(
        fact("Exported", "in the file")["source"],
        "RSLogix5000Content ExportDate"
    );
    assert!(fact("Last modified", "on disk")["value"]
        .as_str()
        .unwrap()
        .ends_with(" UTC"));
    assert_eq!(
        json["project"]["source"]["dates"].as_array().unwrap().len(),
        3
    );
}

/// Standard output that stops taking what is written to it.
struct Stopped(std::io::ErrorKind);

impl std::io::Write for Stopped {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(self.0.into())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn run_into(out: &mut dyn std::io::Write, args: &[&str]) -> (i32, String) {
    let args: Vec<std::ffi::OsString> = args.iter().map(Into::into).collect();
    let mut err = Vec::new();
    let code = rung_cli::run(&args, &rung_cli::term::Env::plain(), out, &mut err);
    (code, String::from_utf8(err).unwrap())
}

#[test]
fn output_that_cannot_be_written_is_an_error_and_a_closed_pipe_is_not() {
    let file = example("motor_before.L5X");
    let (code, said) = run_into(
        &mut Stopped(std::io::ErrorKind::StorageFull),
        &["open", &file],
    );
    assert_eq!(code, rung_cli::EXIT_ERROR);
    assert!(
        said.starts_with("rung: cannot write the output: "),
        "{said}"
    );
    // `rung open f | head`: the reader has what it wanted.
    let (code, said) = run_into(
        &mut Stopped(std::io::ErrorKind::BrokenPipe),
        &["open", &file],
    );
    assert_eq!((code, said.as_str()), (rung_cli::EXIT_OK, ""));
}

#[test]
fn a_file_that_was_read_is_not_written_over_and_a_link_is_not_written_through() {
    let dir = temp_dir("whole");
    std::fs::create_dir_all(&dir).unwrap();
    let input = dir.join("motor.L5X");
    std::fs::copy(example("motor_before.L5X"), &input).unwrap();
    let before = std::fs::read(&input).unwrap();
    let input_text = input.to_str().unwrap();

    let run = rung(&["export", input_text, "--html", input_text]);
    assert_eq!(run.code, 2, "{}", run.stderr);
    assert!(
        run.stderr
            .contains("was read by this command and is not written over"),
        "{}",
        run.stderr
    );
    assert_eq!(std::fs::read(&input).unwrap(), before);

    #[cfg(unix)]
    {
        // A link to the file that was read is that file.
        let link = dir.join("page.html");
        std::os::unix::fs::symlink(&input, &link).unwrap();
        let run = rung(&["export", input_text, "--html", link.to_str().unwrap()]);
        assert_eq!(run.code, 2, "{}", run.stderr);
        assert_eq!(std::fs::read(&input).unwrap(), before);
        // A link to another file is replaced by the page; the other file stays.
        let other = dir.join("other.txt");
        std::fs::write(&other, "kept").unwrap();
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&other, &link).unwrap();
        let run = rung(&["export", input_text, "--html", link.to_str().unwrap()]);
        assert_eq!(run.code, 0, "{}", run.stderr);
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "kept");
        assert!(link.symlink_metadata().unwrap().is_file());
        assert!(
            std::fs::read_to_string(&link)
                .unwrap()
                .starts_with("<!DOCTYPE html>")
                || std::fs::read_to_string(&link)
                    .unwrap()
                    .starts_with("<!doctype html>")
        );
    }
    // Nothing is left beside what was written.
    let left: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(left.iter().all(|name| !name.ends_with(".part")), "{left:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A copy of the TwinCAT fixture folder in `dir`.
fn project_folder(dir: &Path) -> PathBuf {
    let folder = dir.join("plc");
    std::fs::create_dir_all(&folder).unwrap();
    for entry in std::fs::read_dir(fixture("handwritten/twincat_minimal")).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), folder.join(entry.file_name())).unwrap();
    }
    folder
}

fn files_of(folder: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap())
        .map(|entry| {
            (
                entry.file_name().to_string_lossy().into_owned(),
                std::fs::read(entry.path()).unwrap_or_default(),
            )
        })
        .collect();
    files.sort();
    files
}

#[test]
fn nothing_is_written_into_a_folder_that_was_read() {
    let dir = temp_dir("whole-folder");
    let folder = project_folder(&dir);
    let folder_text = folder.to_str().unwrap();
    let before = files_of(&folder);

    // Over a file of the project, and at a new name in it.
    for name in ["MAIN.TcPOU", "page.html"] {
        let target = folder.join(name);
        let run = rung(&["export", folder_text, "--html", target.to_str().unwrap()]);
        assert_eq!(run.code, 2, "{name}: {}", run.stderr);
        assert!(
            run.stderr
                .contains("which was read by this command, and is not written"),
            "{}",
            run.stderr
        );
    }
    let tags = folder.join("tags.csv");
    let run = rung(&["tags", folder_text, "--csv", tags.to_str().unwrap()]);
    assert_eq!(run.code, 2, "{}", run.stderr);
    let print = folder.join("all.pdf");
    let run = rung(&["print", folder_text, "--pdf", print.to_str().unwrap()]);
    assert_eq!(run.code, 2, "{}", run.stderr);
    let report = folder.join("MotorLadder.TcPOU");
    let run = rung(&[
        "diff",
        folder_text,
        folder_text,
        "--report",
        report.to_str().unwrap(),
    ]);
    assert_eq!(run.code, 2, "{}", run.stderr);

    #[cfg(unix)]
    {
        // A link outside the folder to a file in it, and a path through a
        // link to the folder, are places in the folder.
        let link = dir.join("page.html");
        std::os::unix::fs::symlink(folder.join("MAIN.TcPOU"), &link).unwrap();
        let run = rung(&["export", folder_text, "--html", link.to_str().unwrap()]);
        assert_eq!(run.code, 2, "{}", run.stderr);
        std::fs::remove_file(&link).unwrap();
        let door = dir.join("door");
        std::os::unix::fs::symlink(&folder, &door).unwrap();
        let run = rung(&[
            "export",
            folder_text,
            "--html",
            door.join("new.html").to_str().unwrap(),
        ]);
        assert_eq!(run.code, 2, "{}", run.stderr);
        std::fs::remove_file(&door).unwrap();
    }
    assert_eq!(files_of(&folder), before);

    // Beside the folder is another place.
    let (page, page_text) = path(&dir, "page.html");
    let run = rung(&["export", folder_text, "--html", &page_text]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(page.is_file());
    // A folder whose name only starts the same is another place too.
    let twin = dir.join("plc-out");
    std::fs::create_dir_all(&twin).unwrap();
    let run = rung(&[
        "export",
        folder_text,
        "--html",
        twin.join("page.html").to_str().unwrap(),
    ]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(files_of(&folder), before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_that_stands_for_its_folder_keeps_the_folder_from_being_written_into() {
    let dir = temp_dir("whole-list");
    let folder = project_folder(&dir);
    let list = folder.join("plc.plcproj");
    std::fs::write(&list, "<Project><ItemGroup><Compile Include=\"MAIN.TcPOU\"/><Compile Include=\"MotorLadder.TcPOU\"/><Compile Include=\"StopInverted_NWL.TcPOU\"/></ItemGroup></Project>").unwrap();
    let list_text = list.to_str().unwrap();
    let run = rung(&[
        "export",
        list_text,
        "--html",
        folder.join("MAIN.TcPOU").to_str().unwrap(),
    ]);
    assert_eq!(run.code, 2, "{}", run.stderr);
    assert!(
        run.stderr
            .contains("which was read by this command, and is not written"),
        "{}",
        run.stderr
    );
    let (page, page_text) = path(&dir, "page.html");
    let run = rung(&["export", list_text, "--html", &page_text]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(page.is_file());
    let _ = std::fs::remove_dir_all(&dir);
}
