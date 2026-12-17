//! Everything a person can take out of the app as a file, made here once
//! for the desktop app, the web build and the command line.
//!
//! [`save`] gives the bytes and a name to suggest. Where they go is the
//! host's business: a save dialog, a download, a path on a command line.
//! [`file_name`] gives the name alone, without making the file, for a host
//! that asks where to save before the work is done.

use crate::compare::Comparison;
use crate::document::Document;
use crate::facts::Clock;
use crate::paper::Paper;
use crate::print::{self, Which};
use crate::report;
use crate::session::{self, guarded, Shared};
use rung_render::{DiffLayout, HtmlOptions};
use serde::Deserialize;
use std::path::Path;

/// The file format of a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TableFormat {
    /// An Excel workbook: the table and a sheet of the file's facts.
    Xlsx,
    /// Comma-separated text: the table alone.
    Csv,
}

/// A table of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TableKind {
    /// The tags a model points out.
    Protection,
    /// Every tag.
    Tags,
}

/// What to save, as the page asks for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Save {
    /// A whole file as a self-contained HTML page.
    Document {
        /// Document number.
        id: u32,
    },
    /// A comparison as a self-contained HTML page.
    #[serde(rename_all = "camelCase")]
    Comparison {
        /// Comparison number.
        id: u32,
        /// Show old and new in one rung first, rather than side by side.
        in_place: bool,
        /// List the changes of two different programs too.
        #[serde(default)]
        anyway: bool,
    },
    /// A comparison as a change report (PDF).
    #[serde(rename_all = "camelCase")]
    Report {
        /// Comparison number.
        id: u32,
        /// Show old and new in one rung, rather than side by side.
        in_place: bool,
        /// List the changes of two different programs too.
        #[serde(default)]
        anyway: bool,
        /// The paper.
        paper: Paper,
    },
    /// One routine to print (PDF).
    Routine {
        /// Document number.
        id: u32,
        /// Routine number.
        routine: u32,
        /// Follow each rung with where its tags are used.
        uses: bool,
        /// The paper.
        paper: Paper,
    },
    /// Every routine of a file to print (PDF).
    Program {
        /// Document number.
        id: u32,
        /// Follow each rung with where its tags are used.
        uses: bool,
        /// The paper.
        paper: Paper,
    },
    /// A table of a file as a workbook or as CSV.
    Table {
        /// Document number.
        id: u32,
        /// Which table.
        table: TableKind,
        /// Which file format.
        format: TableFormat,
    },
}

/// A file ready to be written, with a name to suggest for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    /// File name to suggest, safe on every file system.
    pub file_name: String,
    /// The file.
    pub bytes: Vec<u8>,
}

fn stem(path: &Path) -> String {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    rung_safe::slug::slug(&stem)
}

/// How a comparison is shown in a file made of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Shown {
    /// Old and new in one rung, rather than side by side.
    pub in_place: bool,
    /// The changes of two different programs are listed too, as after
    /// `Compare anyway`.
    pub anyway: bool,
}

impl Shown {
    fn layout(self) -> DiffLayout {
        if self.in_place {
            DiffLayout::InPlace
        } else {
            DiffLayout::SideBySide
        }
    }
}

/// A file as a self-contained HTML page. The page follows the reader's
/// system theme and carries no script.
pub fn document_html(document: &Document) -> Saved {
    let html = rung_render::project_html(&document.project, &HtmlOptions::default());
    Saved {
        file_name: document_html_name(document),
        bytes: html.into_bytes(),
    }
}

/// A comparison as a self-contained HTML page.
pub fn comparison_html(comparison: &Comparison, shown: Shown) -> Saved {
    let options = HtmlOptions {
        layout: shown.layout(),
        anyway: shown.anyway,
        ..HtmlOptions::default()
    };
    let html = rung_render::diff_html(
        &comparison.old.project,
        &comparison.new.project,
        &comparison.diff,
        &options,
    );
    Saved {
        file_name: comparison_name(comparison, "html"),
        bytes: html.into_bytes(),
    }
}

/// A comparison as a change report.
pub fn report_pdf(
    comparison: &Comparison,
    shown: Shown,
    paper: Paper,
    clock: &Clock,
) -> Result<Saved, String> {
    let report = report::document(comparison, shown.layout(), shown.anyway, paper, clock)?;
    Ok(Saved {
        file_name: comparison_name(comparison, "pdf"),
        bytes: rung_pdf::render(report),
    })
}

/// One routine, or every routine, to print.
pub fn routines_pdf(
    document: &Document,
    which: Which,
    uses: bool,
    paper: Paper,
    clock: &Clock,
) -> Result<Saved, String> {
    let printed = print::document(document, which, uses, paper, clock)?;
    Ok(Saved {
        file_name: routines_pdf_name(document, which),
        bytes: rung_pdf::render(printed),
    })
}

/// A table of a file.
pub fn table(
    document: &Document,
    table: TableKind,
    format: TableFormat,
    clock: &Clock,
) -> Result<Saved, String> {
    let sheet = match table {
        TableKind::Protection => document.protection_sheet(),
        TableKind::Tags => document.tags_sheet(),
    };
    let bytes = match format {
        TableFormat::Csv => rung_sheet::csv(&sheet),
        TableFormat::Xlsx => rung_sheet::xlsx(&document.workbook(sheet, clock))?,
    };
    Ok(Saved {
        file_name: table_name(document, table, format),
        bytes,
    })
}

fn document_html_name(document: &Document) -> String {
    format!("{}.html", stem(&document.path))
}

fn comparison_name(comparison: &Comparison, extension: &str) -> String {
    format!("{}_changes.{extension}", stem(&comparison.new.path))
}

fn routines_pdf_name(document: &Document, which: Which) -> String {
    let routine = match which {
        Which::One(number) => document
            .project
            .routines()
            .get(number as usize)
            .map(|item| rung_safe::slug::slug(&item.routine.name)),
        Which::All => None,
    };
    match routine {
        Some(routine) => format!("{}_{routine}.pdf", stem(&document.path)),
        None => format!("{}.pdf", stem(&document.path)),
    }
}

fn table_name(document: &Document, table: TableKind, format: TableFormat) -> String {
    let word = match table {
        TableKind::Protection => "protection",
        TableKind::Tags => "tags",
    };
    let extension = match format {
        TableFormat::Csv => "csv",
        TableFormat::Xlsx => "xlsx",
    };
    format!("{}_{word}.{extension}", stem(&document.path))
}

/// The name [`save`] suggests for the file the page asks for, without
/// making the file. An error when what it is to be made from is not open.
pub fn file_name(shared: &Shared, what: Save) -> Result<String, String> {
    Ok(match what {
        Save::Document { id } => document_html_name(&*session::document(shared, id)?),
        Save::Comparison { id, .. } => comparison_name(&*session::comparison(shared, id)?, "html"),
        Save::Report { id, .. } => comparison_name(&*session::comparison(shared, id)?, "pdf"),
        Save::Routine { id, routine, .. } => {
            routines_pdf_name(&*session::document(shared, id)?, Which::One(routine))
        }
        Save::Program { id, .. } => routines_pdf_name(&*session::document(shared, id)?, Which::All),
        Save::Table { id, table, format } => {
            table_name(&*session::document(shared, id)?, table, format)
        }
    })
}

/// Makes the file the page asks for from what is open.
pub fn save(shared: &Shared, what: Save, clock: &Clock) -> Result<Saved, String> {
    guarded("making the file", || match what {
        Save::Document { id } => Ok(document_html(&*session::document(shared, id)?)),
        Save::Comparison {
            id,
            in_place,
            anyway,
        } => Ok(comparison_html(
            &*session::comparison(shared, id)?,
            Shown { in_place, anyway },
        )),
        Save::Report {
            id,
            in_place,
            anyway,
            paper,
        } => report_pdf(
            &*session::comparison(shared, id)?,
            Shown { in_place, anyway },
            paper,
            clock,
        ),
        Save::Routine {
            id,
            routine,
            uses,
            paper,
        } => routines_pdf(
            &*session::document(shared, id)?,
            Which::One(routine),
            uses,
            paper,
            clock,
        ),
        Save::Program { id, uses, paper } => routines_pdf(
            &*session::document(shared, id)?,
            Which::All,
            uses,
            paper,
            clock,
        ),
        Save::Table {
            id,
            table: kind,
            format,
        } => table(&*session::document(shared, id)?, kind, format, clock),
    })
}
