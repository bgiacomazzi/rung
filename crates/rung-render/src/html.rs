//! The self-contained HTML export: one file for a whole project, or for a
//! comparison.
//!
//! The page has no script at all. The side-by-side / in-place switch is two
//! radio buttons and CSS; hover text is the SVG `<title>` of each symbol.
//! The Content-Security-Policy is `rung_safe::escape::CSP_NO_SCRIPT`: nothing
//! is loaded from anywhere and nothing can run. Light and dark follow the
//! reader's system unless a theme is fixed, and print is always light.

use crate::svg::{self, palette, RUNG_CSS};
use crate::words::plural;
use crate::{merge, DiffLayout, HtmlOptions, Theme, FULL_COLS, HALF_COLS};
use rung_diff::{Category, Change, ChangeKind, NodeMark, ProjectDiff, RungPair, RungSide};
use rung_model::{
    Convention, Diagnostic, Language, Project, Routine, RoutineBody, Rung, RungContent, Severity,
    Tag,
};
use rung_safe::escape;
use std::fmt::Write as _;

const PAGE_CSS: &str = "\
*{box-sizing:border-box}\
body{margin:0;background:var(--rung-bg);color:var(--rung-text);font:13px/1.45 -apple-system,BlinkMacSystemFont,\"Segoe UI\",sans-serif}\
.mono,pre{font-family:ui-monospace,\"SF Mono\",Menlo,Consolas,monospace}\
.dim{color:var(--rung-dim)}\
header.top{padding:14px 22px;border-bottom:1px solid var(--rung-line);background:var(--rung-side)}\
header.top h1{margin:0;font-weight:300;font-size:24px;color:var(--rung-bright)}\
header.top p{margin:3px 0 0}\
.page{display:grid;grid-template-columns:270px minmax(0,1fr);align-items:start}\
nav{position:sticky;top:0;max-height:100vh;overflow:auto;background:var(--rung-side);border-right:1px solid var(--rung-line);padding-bottom:20px}\
main{padding:14px 22px 40px;min-width:0}\
.sh{font-size:11px;letter-spacing:.06em;text-transform:uppercase;color:var(--rung-dim);padding:10px 16px 6px}\
nav a{display:block;color:inherit;text-decoration:none;padding:2px 16px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}\
nav a:hover{background:var(--rung-hover)}\
nav .grp{padding:2px 16px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}\
nav .l1{padding-left:30px}nav .l2{padding-left:44px}nav .l3{padding-left:58px}\
nav a.sl{white-space:normal;padding:7px 14px}\
.ex{font:11px ui-monospace,\"SF Mono\",Menlo,Consolas,monospace;color:var(--rung-dim);margin-top:2px}\
.ic{display:inline-block;min-width:18px;height:14px;padding:0 2px;border-radius:2px;font:700 8px/14px ui-monospace,Menlo,Consolas,monospace;text-align:center;color:#fff;margin-right:6px;vertical-align:1px;background:#767676}\
.ic.ld{background:#3b82c4}.ic.st{background:#8f6fd1}\
h2{font-size:15px;font-weight:600;color:var(--rung-bright);margin:26px 0 8px;padding-bottom:4px;border-bottom:1px solid var(--rung-line)}\
main>section:first-child h2{margin-top:4px}\
h3{font-size:13px;font-weight:600;color:var(--rung-bright);margin:16px 0 4px}\
.pill{display:inline-block;font-size:11px;padding:0 8px;border-radius:99px;border:1px solid var(--rung-line);color:var(--rung-dim);line-height:18px;font-weight:400;margin-left:6px}\
.pill.warn{color:var(--rung-chg);border-color:var(--rung-chg)}\
.rung{margin-bottom:6px;break-inside:avoid}\
.rung .tt{font-weight:600;color:var(--rung-bright);margin:4px 0 0 52px}\
.rung .cm{background:var(--rung-cmt);color:var(--rung-cmtt);border:1px solid var(--rung-line);padding:3px 8px;margin:4px 0 0 52px;font-size:12px;display:inline-block;white-space:pre-wrap;overflow-wrap:anywhere;max-width:calc(100% - 52px)}\
.rung .bd{overflow-x:auto;padding:2px 0}\
.rung .no{display:inline-block;width:38px;text-align:right;margin-right:14px}\
.rung .note,.rung pre.st{margin-left:52px}\
pre.st{font-size:12.5px;line-height:1.55;margin:0;overflow-x:auto}\
pre.st div{white-space:pre}\
pre.st .ln{display:inline-block;width:64px;color:var(--rung-dim);text-align:right;padding-right:16px;user-select:none}\
pre.st .a{background:color-mix(in srgb,var(--rung-add) 18%,transparent)}\
pre.st .d{background:color-mix(in srgb,var(--rung-del) 18%,transparent)}\
.chg{border:1px solid var(--rung-line);border-radius:6px;margin-bottom:16px;overflow:hidden}\
.chg .hd{padding:10px 14px;border-bottom:1px solid var(--rung-line);background:var(--rung-side);break-after:avoid}\
.chg .hd b{color:var(--rung-bright);font-size:14px;font-weight:600}\
.chg .ex{padding-left:18px}\
.mk{display:inline-block;width:18px;font:700 13px ui-monospace,Menlo,Consolas,monospace}\
.mk.m-add{color:var(--rung-add)}.mk.m-del{color:var(--rung-del)}.mk.m-chg{color:var(--rung-chg)}\
.two{display:grid;grid-template-columns:1fr 1fr}\
.two>div{padding:8px 10px;min-width:0;overflow-x:auto}\
.two>div+div{border-left:1px solid var(--rung-line)}\
.pair+.pair{border-top:1px solid var(--rung-line)}\
.one{padding:8px 10px;overflow-x:auto}\
.cl{font-size:11px;color:var(--rung-dim);margin-bottom:2px}\
.none{padding:22px 0}\
.bar{display:flex;gap:10px;align-items:center;margin-bottom:14px;flex-wrap:wrap}\
.seg{display:inline-flex;border:1px solid var(--rung-line);border-radius:3px;overflow:hidden}\
.seg label{padding:3px 10px;cursor:pointer}\
.tg{position:absolute;opacity:0;pointer-events:none}\
#rung-side:checked~.page .v-in,#rung-in:checked~.page .v-side{display:none}\
#rung-side:checked~.page label[for=rung-side],#rung-in:checked~.page label[for=rung-in]{background:var(--rung-accent);color:#fff}\
#rung-side:focus-visible~.page label[for=rung-side],#rung-in:focus-visible~.page label[for=rung-in]{outline:2px solid var(--rung-bright);outline-offset:-2px}\
table{border-collapse:collapse;margin:4px 0}\
td,th{padding:3px 18px 3px 0;text-align:left;vertical-align:top}\
th{font-weight:400;color:var(--rung-dim);font-size:11px}\
details{margin:8px 0}\
summary{cursor:pointer;color:var(--rung-bright)}\
.note{border:1px solid var(--rung-line);border-left:3px solid var(--rung-accent);border-radius:4px;padding:8px 14px;margin:0 0 14px}\
.note.warn{border-left-color:var(--rung-chg)}\
.note ul{margin:4px 0;padding-left:18px}\
footer{margin-top:30px;color:var(--rung-dim);font-size:11px}\
@media (max-width:1180px){.two{grid-template-columns:minmax(0,1fr)}.two>div+div{border-left:0;border-top:1px solid var(--rung-line)}}\
@media (max-width:820px){.page{display:block}nav{position:static;max-height:none}}\
@media print{nav,.bar,.tg{display:none!important}.page{display:block}main{padding:0}header.top{background:none;padding:0 0 8px}body{font-size:11px}.rung .bd,.two>div,.one,pre.st{overflow:visible}svg.rung-svg{max-width:100%;height:auto}.chg{overflow:visible}.pair,pre.st div{break-inside:avoid}}";

fn variables(theme: Theme) -> String {
    let scheme = if theme == Theme::Light {
        "light"
    } else {
        "dark"
    };
    let mut out = format!("color-scheme:{scheme};");
    for (name, value) in palette(theme) {
        let _ = write!(out, "--rung-{name}:{value};");
    }
    out
}

/// The `:root` rules that set the colour variables: a fixed theme, or light
/// and dark following the reader's system. Print is always light.
fn theme_css(theme: Option<Theme>) -> String {
    let light = variables(Theme::Light);
    let screen = match theme {
        Some(theme) => format!(":root{{{}}}", variables(theme)),
        None => format!(
            ":root{{{light}}}@media (prefers-color-scheme:dark){{:root{{{}}}}}@media (prefers-color-scheme:dark) and (prefers-contrast:more){{:root{{{}}}}}",
            variables(Theme::Dark),
            variables(Theme::HighContrast)
        ),
    };
    format!("{screen}@media print{{:root{{{light}}}}}")
}

fn page(title: &str, theme: Option<Theme>, body: &str) -> String {
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta http-equiv=\"Content-Security-Policy\" content=\"{}\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<meta name=\"generator\" content=\"Rung {}\">\n<title>{}</title>\n<style>{}{}{}</style>\n</head>\n<body>\n{}<footer>Made with Rung {}. This file is complete on its own: it has no scripts and loads nothing from the network.</footer>\n</main>\n</div>\n</body>\n</html>\n",
        escape::CSP_NO_SCRIPT,
        env!("CARGO_PKG_VERSION"),
        text(title),
        theme_css(theme),
        PAGE_CSS,
        RUNG_CSS,
        body,
        env!("CARGO_PKG_VERSION"),
    )
}

/// File text as HTML on one line.
fn text(value: &str) -> String {
    escape::html(&escape::terminal_line(value))
}

/// File text as HTML with its line breaks kept.
fn block_text(value: &str) -> String {
    escape::html(&escape::terminal(value))
}

/// The badge of a routine's language and the class that colours it.
fn language_badge(language: &Language, convention: Convention) -> (&'static str, String) {
    let class = match language {
        Language::Ladder => "ld",
        Language::StructuredText => "st",
        _ => "",
    };
    (class, crate::words::language_badge(language, convention))
}

fn numbered_lines(out: &mut String, lines: &[String]) {
    out.push_str("<pre class=\"st\">");
    for (index, line) in lines.iter().enumerate() {
        // No line break between the rows: inside a `pre` it would show.
        let _ = write!(
            out,
            "<div><span class=\"ln\">{}</span>{}</div>",
            index + 1,
            text(line)
        );
    }
    out.push_str("</pre>\n");
}

fn opaque(out: &mut String, block: &rung_model::OpaqueBlock) {
    let _ = writeln!(
        out,
        "<div class=\"note warn\">{}</div>",
        text(&svg::opaque_notice(block))
    );
    if !block.text.is_empty() {
        let lines: Vec<String> = block.text.lines().map(str::to_string).collect();
        numbered_lines(out, &lines);
    }
}

/// One rung: heading and comment as text, the ladder as SVG.
fn rung(
    out: &mut String,
    rung: &Rung,
    marks: &[NodeMark],
    convention: Convention,
    min_cols: usize,
    id: Option<&str>,
) {
    let id = id.map(|id| format!(" id=\"{id}\"")).unwrap_or_default();
    let _ = writeln!(
        out,
        "<div class=\"rung\"{id} data-rung=\"{}\">",
        rung.number
    );
    for line in svg::heading_lines(rung, convention) {
        let _ = writeln!(out, "<div class=\"tt\">{}</div>", text(&line));
    }
    if let Some(comment) = rung.comment.as_deref().filter(|c| !c.trim().is_empty()) {
        let _ = writeln!(out, "<div class=\"cm\">{}</div>", block_text(comment));
    }
    match &rung.content {
        RungContent::Ladder(_) => match svg::numbered_ladder(rung, marks, convention, min_cols) {
            Some(block) => {
                let label = crate::rung_heading(rung, convention);
                let _ = writeln!(
                    out,
                    "<div class=\"bd\">{}</div>",
                    svg::document(&block, None, &label, "")
                );
            }
            None => {
                let notice = svg::undrawn(rung).unwrap_or(svg::TOO_DEEP);
                let _ = writeln!(out, "<div class=\"note warn\">{notice}</div>");
                if notice == svg::TOO_LARGE {
                    numbered_lines(out, &[rung.canonical_line()]);
                }
            }
        },
        RungContent::Text { language, lines } => {
            let _ = writeln!(
                out,
                "<div class=\"dim\"><span class=\"no mono\">{}</span>{}</div>",
                rung.number,
                text(&language.to_string())
            );
            numbered_lines(out, lines);
        }
        RungContent::Opaque(block) => {
            let _ = writeln!(
                out,
                "<div class=\"dim\"><span class=\"no mono\">{}</span>{}</div>",
                rung.number,
                text(&block.kind)
            );
            opaque(out, block);
        }
    }
    out.push_str("</div>\n");
}

fn routine_section(
    out: &mut String,
    owner: &str,
    routine: &Routine,
    convention: Convention,
    id: usize,
) {
    let (class, badge) = language_badge(&routine.language, convention);
    let _ = write!(
        out,
        "<section id=\"rung-r{id}\">\n<h2><span class=\"ic {class}\">{badge}</span>{} / {}<span class=\"pill\">{}</span>",
        text(owner),
        text(&routine.name),
        text(&routine.language.to_string())
    );
    if routine.safety {
        out.push_str("<span class=\"pill warn\">safety</span>");
    }
    if routine.is_protected() {
        out.push_str("<span class=\"pill warn\">protected</span>");
    }
    if routine.pending_edits {
        out.push_str("<span class=\"pill warn\">online edits not assembled</span>");
    }
    out.push_str("</h2>\n");
    if let Some(description) = routine
        .description
        .as_deref()
        .filter(|d| !d.trim().is_empty())
    {
        let _ = writeln!(out, "<p class=\"dim\">{}</p>", block_text(description));
    }
    match &routine.body {
        RoutineBody::Empty => out.push_str("<p class=\"dim\">No logic.</p>\n"),
        RoutineBody::Rungs(rungs) => {
            if rungs.is_empty() {
                out.push_str("<p class=\"dim\">No rungs.</p>\n");
            }
            for (index, item) in rungs.iter().enumerate() {
                let anchor = format!("rung-r{id}-{index}");
                rung(out, item, &[], convention, FULL_COLS, Some(&anchor));
            }
        }
        RoutineBody::Text(lines) => numbered_lines(out, lines),
        RoutineBody::Opaque(block) => opaque(out, block),
    }
    out.push_str("</section>\n");
}

fn tag_rows(out: &mut String, tags: &[Tag], depth: usize) {
    for tag in tags {
        let mut kind = tag.data_type.clone();
        if let Some(dimensions) = &tag.dimensions {
            let _ = write!(kind, "[{dimensions}]");
        }
        let _ = writeln!(
            out,
            "<tr><td class=\"mono\" data-tag=\"{}\">{}{}</td><td class=\"mono\">{}</td><td>{}</td></tr>",
            text(&tag.name),
            "&#160;&#160;".repeat(depth.min(8)),
            text(&tag.name),
            text(&kind),
            text(tag.description.as_deref().unwrap_or(""))
        );
        if depth < 8 {
            tag_rows(out, &tag.members, depth + 1);
        }
    }
}

fn tag_table(out: &mut String, summary: &str, tags: &[Tag]) {
    if tags.is_empty() {
        return;
    }
    let _ = writeln!(
        out,
        "<details><summary>{} <span class=\"dim\">{}</span></summary>\n<table><tr><th>Name</th><th>Data type</th><th>Description</th></tr>",
        text(summary),
        tags.len()
    );
    tag_rows(out, tags, 0);
    out.push_str("</table></details>\n");
}

fn diagnostics(out: &mut String, title: &str, items: &[Diagnostic]) {
    if items.is_empty() {
        return;
    }
    let open = if items.len() <= 12 { " open" } else { "" };
    let _ = writeln!(
        out,
        "<details class=\"note warn\"{open}><summary>{} <span class=\"dim\">{}</span></summary><ul>",
        text(title),
        plural(items.len(), "note", "notes")
    );
    for item in items {
        let severity = match item.severity {
            Severity::Info => "Note",
            Severity::Warning => "Best effort",
            Severity::Error => "Not read",
        };
        let _ = writeln!(
            out,
            "<li><b>{severity}</b> <span class=\"dim\">{}</span> {}</li>",
            text(&item.location.to_string()),
            text(&item.message)
        );
    }
    out.push_str("</ul></details>\n");
}

fn source_line(project: &Project) -> String {
    let source = &project.source;
    let mut parts = Vec::new();
    if let Some(name) = &source.file_name {
        parts.push(text(name));
    }
    parts.push(text(&source.format.to_string()));
    let stated = [
        crate::words::software(
            source.software.as_deref(),
            source.software_version.as_deref(),
        ),
        crate::words::processor(
            project.controller.processor.as_deref(),
            project.controller.revision.as_deref(),
        ),
    ];
    parts.extend(stated.into_iter().flatten().map(|words| text(&words)));
    parts.join(" \u{b7} ")
}

fn display_title(options: &HtmlOptions, project: &Project, fallback: &str) -> String {
    options
        .title
        .clone()
        .filter(|title| !title.trim().is_empty())
        .or_else(|| Some(project.controller.name.clone()).filter(|name| !name.trim().is_empty()))
        .or_else(|| project.source.file_name.clone())
        .unwrap_or_else(|| fallback.to_string())
}

/// The project page.
pub(crate) fn project(project: &Project, options: &HtmlOptions) -> String {
    let convention = project.source.convention;
    let controller = &project.controller;
    let title = display_title(options, project, "Controller program");

    // Routine anchors are numbers, never names from the file.
    let mut next = 0;
    let mut number = |count: usize| -> Vec<usize> {
        let ids: Vec<usize> = (next..next + count).collect();
        next += count;
        ids
    };
    let program_ids: Vec<Vec<usize>> = controller
        .programs
        .iter()
        .map(|p| number(p.routines.len()))
        .collect();
    let add_on_ids: Vec<Vec<usize>> = controller
        .add_ons
        .iter()
        .map(|a| number(a.routines.len()))
        .collect();

    let mut nav = String::new();
    let routine_link = |nav: &mut String, routine: &Routine, id: usize, level: &str| {
        let (class, badge) = language_badge(&routine.language, convention);
        let _ = writeln!(
            nav,
            "<a class=\"{level}\" href=\"#rung-r{id}\"><span class=\"ic {class}\">{badge}</span>{}</a>",
            text(&routine.name)
        );
    };
    let program_links = |nav: &mut String, index: usize, level: [&str; 2]| {
        let program = &controller.programs[index];
        let safety = if program.safety {
            " <span class=\"dim\">safety</span>"
        } else {
            ""
        };
        let _ = writeln!(
            nav,
            "<div class=\"grp {}\">{}{safety}</div>",
            level[0],
            text(&program.name)
        );
        for (routine, id) in program.routines.iter().zip(&program_ids[index]) {
            routine_link(nav, routine, *id, level[1]);
        }
    };
    if convention == Convention::Rockwell {
        let _ = writeln!(
            nav,
            "<div class=\"sh\">Controller Organizer</div>\n<div class=\"grp\">Controller {}</div>",
            text(&controller.name)
        );
        if !controller.tags.is_empty() {
            let _ = writeln!(nav, "<a class=\"l1\" href=\"#rung-tags\">Controller Tags <span class=\"dim\">{}</span></a>", controller.tags.len());
        }
        let mut scheduled = vec![false; controller.programs.len()];
        if !controller.tasks.is_empty() {
            nav.push_str("<div class=\"grp\">Tasks</div>\n");
        }
        for task in &controller.tasks {
            let _ = writeln!(nav, "<div class=\"grp l1\">{}</div>", text(&task.name));
            for name in &task.programs {
                if let Some(index) = controller.programs.iter().position(|p| &p.name == name) {
                    if !scheduled[index] {
                        scheduled[index] = true;
                        program_links(&mut nav, index, ["l2", "l3"]);
                    }
                }
            }
        }
        if scheduled.iter().any(|s| !s) {
            let heading = if controller.tasks.is_empty() {
                "Programs"
            } else {
                "Unscheduled"
            };
            let _ = writeln!(nav, "<div class=\"grp\">{heading}</div>");
            for index in (0..scheduled.len()).filter(|i| !scheduled[*i]) {
                program_links(&mut nav, index, ["l1", "l2"]);
            }
        }
        if !controller.add_ons.is_empty() {
            nav.push_str("<div class=\"grp\">Add-On Instructions</div>\n");
            for (add_on, ids) in controller.add_ons.iter().zip(&add_on_ids) {
                let _ = writeln!(nav, "<div class=\"grp l1\">{}</div>", text(&add_on.name));
                for (routine, id) in add_on.routines.iter().zip(ids) {
                    routine_link(&mut nav, routine, *id, "l2");
                }
            }
        }
        if !controller.data_types.is_empty() {
            let _ = writeln!(
                nav,
                "<a href=\"#rung-types\">Data Types <span class=\"dim\">{}</span></a>",
                controller.data_types.len()
            );
        }
    } else {
        let _ = writeln!(
            nav,
            "<div class=\"sh\">Project</div>\n<div class=\"grp\">{}</div>",
            text(&controller.name)
        );
        for index in 0..controller.programs.len() {
            program_links(&mut nav, index, ["l1", "l2"]);
        }
        if !controller.tags.is_empty() {
            let _ = writeln!(
                nav,
                "<a href=\"#rung-tags\">Tags <span class=\"dim\">{}</span></a>",
                controller.tags.len()
            );
        }
        if !controller.data_types.is_empty() {
            let _ = writeln!(
                nav,
                "<a href=\"#rung-types\">Data types <span class=\"dim\">{}</span></a>",
                controller.data_types.len()
            );
        }
    }

    let mut main = String::new();
    diagnostics(
        &mut main,
        "What the reader could not fully read",
        &project.diagnostics,
    );
    for (program, ids) in controller.programs.iter().zip(&program_ids) {
        for (routine, id) in program.routines.iter().zip(ids) {
            routine_section(&mut main, &program.name, routine, convention, *id);
        }
    }
    for (add_on, ids) in controller.add_ons.iter().zip(&add_on_ids) {
        for (routine, id) in add_on.routines.iter().zip(ids) {
            routine_section(&mut main, &add_on.name, routine, convention, *id);
        }
    }
    let has_tags =
        !controller.tags.is_empty() || controller.programs.iter().any(|p| !p.tags.is_empty());
    if has_tags || !controller.add_ons.is_empty() {
        main.push_str("<section id=\"rung-tags\">\n<h2>Tags</h2>\n");
        let name = if convention == Convention::Rockwell {
            "Controller tags"
        } else {
            "Global tags"
        };
        tag_table(&mut main, name, &controller.tags);
        for program in &controller.programs {
            tag_table(&mut main, &program.name, &program.tags);
        }
        for add_on in &controller.add_ons {
            tag_table(
                &mut main,
                &format!("{} parameters", add_on.name),
                &add_on.parameters,
            );
            tag_table(
                &mut main,
                &format!("{} local tags", add_on.name),
                &add_on.local_tags,
            );
        }
        main.push_str("</section>\n");
    }
    if !controller.data_types.is_empty() {
        main.push_str("<section id=\"rung-types\">\n<h2>Data types</h2>\n");
        for data_type in &controller.data_types {
            if data_type.members.is_empty() {
                let _ = writeln!(main, "<div class=\"mono\">{}</div>", text(&data_type.name));
            } else {
                tag_table(&mut main, &data_type.name, &data_type.members);
            }
        }
        main.push_str("</section>\n");
    }

    let routines = project.routines().len();
    let mut body = format!(
        "<header class=\"top\">\n<h1>{}</h1>\n<p class=\"dim\">{}</p>\n<p class=\"dim\">{}, {}, {}. Logic fingerprint <span class=\"mono\">{}</span></p>\n</header>\n",
        text(&title),
        source_line(project),
        plural(controller.programs.len(), "program", "programs"),
        plural(routines, "routine", "routines"),
        plural(project.rung_count(), "rung", "rungs"),
        text(&project.fingerprint().to_string()),
    );
    let _ = write!(
        body,
        "<div class=\"page\">\n<nav>\n{nav}</nav>\n<main>\n{main}"
    );
    page(&title, options.theme, &body)
}

fn kind_class(kind: ChangeKind) -> &'static str {
    match kind {
        ChangeKind::Added => "m-add",
        ChangeKind::Removed => "m-del",
        ChangeKind::Changed | ChangeKind::Renamed | ChangeKind::Moved => "m-chg",
    }
}

fn kind_sign(kind: ChangeKind) -> String {
    match kind {
        ChangeKind::Removed => "\u{2212}".to_string(),
        other => escape::html(&other.sign().to_string()),
    }
}

fn side(out: &mut String, title: &str, side: Option<&RungSide>, convention: Convention) {
    let _ = writeln!(out, "<div><div class=\"cl\">{title}</div>");
    match side {
        Some(side) => rung(out, &side.rung, &side.marks, convention, HALF_COLS, None),
        None => out.push_str("<div class=\"dim none\">No rung here</div>\n"),
    }
    out.push_str("</div>\n");
}

fn pair(out: &mut String, pair: &RungPair, convention: Convention) {
    let merged = merge::merge(pair);
    let class = if merged.is_some() { " v-side" } else { "" };
    let _ = writeln!(out, "<div class=\"pair two{class}\">");
    side(out, "Before", pair.old.as_ref(), convention);
    side(out, "After", pair.new.as_ref(), convention);
    out.push_str("</div>\n");
    if let Some(merged) = merged {
        out.push_str("<div class=\"pair one v-in\">\n");
        rung(
            out,
            &merged.rung,
            &merged.marks,
            convention,
            FULL_COLS,
            None,
        );
        out.push_str("</div>\n");
    }
}

fn line_diff(out: &mut String, change: &Change) {
    if change.lines.is_empty() {
        return;
    }
    out.push_str("<pre class=\"st\">");
    let mut row = |class: &str, sign: &str, number: u32, line: &str| {
        let _ = write!(
            out,
            "<div{class}><span class=\"ln\">{sign} {number}</span>{}</div>",
            text(line)
        );
    };
    for pair in &change.lines {
        match (&pair.old, &pair.new) {
            (Some(old), Some(new)) if old.text == new.text => row("", "", new.number, &new.text),
            (old, new) => {
                if let Some(old) = old {
                    row(" class=\"d\"", "\u{2212}", old.number, &old.text);
                }
                if let Some(new) = new {
                    row(" class=\"a\"", "+", new.number, &new.text);
                }
            }
        }
    }
    out.push_str("</pre>\n");
}

fn change_detail(change: &Change) -> String {
    let mut detail = vec![text(&change.location.to_string())];
    if change.occurrences > 1 {
        detail.push(format!("{} places", change.occurrences));
    }
    // Where the lines themselves are shown below, the terms would repeat them.
    if change.lines.is_empty() {
        detail.extend(change.terms.iter().map(|term| text(term)));
    }
    detail.join(" \u{b7} ")
}

fn change_card(out: &mut String, change: &Change, convention: Convention) {
    let _ = write!(
        out,
        "<article class=\"chg\" id=\"{}\">\n<div class=\"hd\"><span class=\"mk {}\">{}</span><b>{}</b>",
        text(&change.id),
        kind_class(change.kind),
        kind_sign(change.kind),
        text(&change.sentence)
    );
    if change.safety {
        out.push_str("<span class=\"pill warn\">safety</span>");
    }
    if change.category == Category::Documentation {
        out.push_str("<span class=\"pill\">documentation</span>");
    }
    let _ = writeln!(
        out,
        "<div class=\"ex\">{}</div></div>",
        change_detail(change)
    );
    for item in &change.rungs {
        pair(out, item, convention);
    }
    line_diff(out, change);
    out.push_str("</article>\n");
}

fn side_facts(label: &str, side: &rung_diff::Side) -> String {
    format!(
        "<tr><th>{label}</th><td>{}</td><td>{}</td><td>{}</td><td class=\"mono\">{}</td></tr>\n",
        text(side.file_name.as_deref().unwrap_or("")),
        text(&side.name),
        text(&side.format),
        text(&side.fingerprint.to_string())
    )
}

/// The comparison page.
pub(crate) fn diff(
    old: &Project,
    new: &Project,
    diff: &ProjectDiff,
    options: &HtmlOptions,
) -> String {
    let convention = new.source.convention;
    let title = options
        .title
        .clone()
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| {
            format!(
                "{}: what changed",
                display_title(&HtmlOptions::default(), new, "Controller program")
            )
        });

    // Two different programs are named as such; their changes are listed
    // only when asked for.
    let held_back = diff.held_back_line(options.anyway);
    let changes: &[Change] = if held_back.is_some() {
        &[]
    } else {
        &diff.changes
    };
    let mut nav = match &held_back {
        Some(line) => format!("<div class=\"grp dim\">{}</div>\n", text(line)),
        None => format!(
            "<div class=\"sh\">{}</div>\n",
            plural(changes.len(), "change", "changes")
        ),
    };
    for change in changes {
        let _ = writeln!(
            nav,
            "<a class=\"sl\" href=\"#{}\"><span class=\"mk {}\">{}</span>{}<div class=\"ex\">{}</div></a>",
            text(&change.id),
            kind_class(change.kind),
            kind_sign(change.kind),
            text(&change.sentence),
            text(&change.location.to_string())
        );
    }
    if let Some(line) = diff.left_out_line() {
        let _ = writeln!(
            nav,
            "<div class=\"sh\">Not compared</div>\n<div class=\"grp dim\">{}</div>",
            text(&line)
        );
    }

    let mut main = String::new();
    diagnostics(
        &mut main,
        "What the reader could not fully read in the old file",
        &old.diagnostics,
    );
    diagnostics(
        &mut main,
        "What the reader could not fully read in the new file",
        &new.diagnostics,
    );
    if changes.iter().any(|change| !change.rungs.is_empty()) {
        main.push_str("<div class=\"bar\"><div class=\"seg\"><label for=\"rung-side\">Side by side</label><label for=\"rung-in\">In place</label></div></div>\n");
    }
    for change in changes {
        change_card(&mut main, change, convention);
    }

    let (side_checked, in_checked) = match options.layout {
        DiffLayout::SideBySide => (" checked", ""),
        DiffLayout::InPlace => ("", " checked"),
    };
    let mut body = format!(
        "<input class=\"tg\" type=\"radio\" name=\"rung-layout\" id=\"rung-side\" aria-label=\"Side by side\"{side_checked}>\n<input class=\"tg\" type=\"radio\" name=\"rung-layout\" id=\"rung-in\" aria-label=\"In place\"{in_checked}>\n"
    );
    let _ = write!(
        body,
        "<header class=\"top\">\n<h1>{}</h1>\n<p>{}</p>\n<table>\n<tr><th></th><th>File</th><th>Controller</th><th>Format</th><th>Logic fingerprint (SHA-256)</th></tr>\n{}{}</table>\n",
        text(&title),
        text(&if held_back.is_some() { String::new() } else { crate::words::diff_summary(diff, new.source.convention) }),
        side_facts("Before", &diff.old),
        side_facts("After", &diff.new),
    );
    // What the files are to each other, and which is the older.
    for line in diff.identity_lines().iter().chain(&held_back) {
        let _ = writeln!(body, "<p>{}</p>", text(line));
    }
    // The note comes first: it says how the rest is to be read.
    if let Some(note) = diff.mixed_formats_note() {
        let _ = writeln!(body, "<p>{}</p>", text(&note));
    }
    if let Some(line) = diff.left_out_line() {
        let _ = writeln!(body, "<p class=\"dim\">{}</p>", text(&line));
    }
    let _ = write!(
        body,
        "</header>\n<div class=\"page\">\n<nav>\n{nav}</nav>\n<main>\n{main}"
    );
    page(&title, options.theme, &body)
}
