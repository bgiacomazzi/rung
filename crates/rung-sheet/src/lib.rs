//! Tables as files a spreadsheet opens: an Excel workbook, and CSV.
//!
//! A [`Sheet`] is a heading row and rows of cells, each a text or a
//! number. [`xlsx`] writes one or more sheets as a workbook: numbers as
//! numbers, the heading row bold and frozen, each column at the width the
//! sheet asks for. The workbook is written here, part by part, and packed
//! with the compression the readers already use: a table of text and
//! numbers needs little of the format, and a library for all of it would
//! bring a second implementation of that compression into every build. [`csv`] writes one sheet as RFC 4180 text in UTF-8 with
//! a byte order mark, which is what makes Excel read it as UTF-8.
//!
//! Text in a cell comes from files nobody has vetted. In a workbook every
//! text is a shared string, which is stored as text and is never taken for
//! a formula. CSV has no types, and a spreadsheet takes a field that
//! starts with `=`, `+`, `-` or `@` for a formula; [`csv`] puts an
//! apostrophe before such a text, also when blanks come before the sign or
//! the sign is a full-width one, which is how a spreadsheet is told that a
//! field is text.
//!
//! Nothing here knows what the tables hold.

mod xlsx;
mod zip;

/// One cell.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    /// Nothing.
    Empty,
    /// Text.
    Text(String),
    /// A number.
    Number(f64),
}

impl Cell {
    /// A text cell; an empty cell for empty text.
    pub fn text(text: impl Into<String>) -> Self {
        let text = text.into();
        if text.is_empty() {
            Cell::Empty
        } else {
            Cell::Text(text)
        }
    }

    /// A cell holding a count.
    pub fn count(count: usize) -> Self {
        Cell::Number(count as f64)
    }
}

/// One column of a sheet.
#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    /// The heading.
    pub title: String,
    /// Width, in characters of the workbook's default font.
    pub width: f64,
}

impl Column {
    /// A column with a heading and a width.
    pub fn new(title: impl Into<String>, width: f64) -> Self {
        Self {
            title: title.into(),
            width,
        }
    }
}

/// A table: a heading row and the rows under it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sheet {
    /// The name on the sheet's tab. Excel allows 31 characters and none of
    /// `[ ] : * ? / \`.
    pub name: String,
    /// The columns.
    pub columns: Vec<Column>,
    /// The rows, each with a cell a column.
    pub rows: Vec<Vec<Cell>>,
}

/// A workbook to write.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Workbook {
    /// The title in the file's own properties.
    pub title: String,
    /// The program that made it, in the file's own properties.
    pub creator: String,
    /// When it was made, in seconds from 1970 in UTC, for the file's own
    /// properties.
    pub created: i64,
    /// The sheets, in tab order.
    pub sheets: Vec<Sheet>,
}

/// Writes the sheets as an Excel workbook (`.xlsx`).
pub fn xlsx(workbook: &Workbook) -> Result<Vec<u8>, String> {
    xlsx::write(workbook)
        .map_err(|problem| format!("The workbook could not be written: {problem}."))
}

/// The byte order mark Excel needs to read a CSV file as UTF-8.
const BOM: &str = "\u{feff}";

/// The characters a spreadsheet takes for the start of a formula, and
/// their full-width forms.
const FORMULA_SIGNS: [char; 8] = [
    '=', '+', '-', '@', '\u{ff1d}', '\u{ff0b}', '\u{ff0d}', '\u{ff20}',
];

/// A character that shows as nothing or as room: white space, and the
/// zero-width characters.
fn is_blank(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}')
}

/// Whether a spreadsheet might take a field holding `text` for a formula.
///
/// OWASP's guidance on CSV injection says no cell may begin with `=`, `+`,
/// `-`, `@`, a tab, a carriage return or a line feed, nor with the
/// full-width forms of the four signs, which some locales read as formulas.
///
/// Going further out of caution: a sign that comes after blanks counts as
/// a start too. An import that trims fields (LibreOffice's "Trim spaces"
/// option) is left with the sign first.
fn formula_like(text: &str) -> bool {
    text.starts_with(['\t', '\r', '\n'])
        || text.trim_start_matches(is_blank).starts_with(FORMULA_SIGNS)
}

/// One text field. A text a spreadsheet might take for a formula is
/// written as OWASP's guidance says: in double quotes, after an
/// apostrophe, every double quote doubled. Quoting also keeps a comma, a
/// quote or a line break in the text from starting a field of its own.
fn csv_field(text: &str, out: &mut String) {
    let text = rung_safe::escape::terminal(text);
    let formula_like = formula_like(&text);
    let quoted = formula_like
        || text.contains([',', '"', '\n'])
        || text.starts_with(' ')
        || text.ends_with(' ');
    if !quoted {
        out.push_str(&text);
        return;
    }
    out.push('"');
    if formula_like {
        out.push('\'');
    }
    out.push_str(&text.replace('"', "\"\""));
    out.push('"');
}

fn csv_number(number: f64, out: &mut String) {
    if number.is_finite() {
        out.push_str(&number.to_string());
    }
}

/// Writes one sheet as CSV (RFC 4180): comma separated, lines ending in
/// CR LF, a field quoted when it holds a comma, a quote or a line break,
/// in UTF-8 with a byte order mark.
pub fn csv(sheet: &Sheet) -> Vec<u8> {
    let mut out = String::from(BOM);
    let mut line = |cells: &mut dyn Iterator<Item = &Cell>| {
        for (index, cell) in cells.enumerate() {
            if index > 0 {
                out.push(',');
            }
            match cell {
                Cell::Empty => {}
                Cell::Text(text) => csv_field(text, &mut out),
                Cell::Number(number) => csv_number(*number, &mut out),
            }
        }
        out.push_str("\r\n");
    };
    let titles: Vec<Cell> = sheet
        .columns
        .iter()
        .map(|column| Cell::Text(column.title.clone()))
        .collect();
    line(&mut titles.iter());
    let empty = Cell::Empty;
    for row in &sheet.rows {
        // Every line has a field a column, whatever the row holds.
        line(&mut (0..sheet.columns.len()).map(|index| row.get(index).unwrap_or(&empty)));
    }
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rung_safe::zip::{Archive, ZipLimits};

    const AWKWARD: &str = "Guard, \"east\" side\nline two \u{2014} \u{e9}\u{4e2d}";

    fn sheet() -> Sheet {
        Sheet {
            name: "Tags".into(),
            columns: vec![
                Column::new("Tag", 28.0),
                Column::new("Uses", 8.0),
                Column::new("Description", 60.0),
            ],
            rows: vec![
                vec![Cell::text("Guard_OK"), Cell::count(12), Cell::text(AWKWARD)],
                vec![
                    Cell::text("=cmd|' /C calc'!A0"),
                    Cell::Number(0.5),
                    Cell::text(""),
                ],
                vec![Cell::text("Short")],
            ],
        }
    }

    #[test]
    fn csv_quotes_what_needs_it_and_starts_with_the_mark() {
        let bytes = csv(&sheet());
        assert_eq!(&bytes[..3], &[0xef, 0xbb, 0xbf]);
        let text = String::from_utf8(bytes).unwrap();
        let expected = "\u{feff}Tag,Uses,Description\r\n\
            Guard_OK,12,\"Guard, \"\"east\"\" side\nline two \u{2014} \u{e9}\u{4e2d}\"\r\n\
            \"'=cmd|' /C calc'!A0\",0.5,\r\n\
            Short,,\r\n";
        assert_eq!(text, expected);
    }

    #[test]
    fn csv_marks_every_field_a_spreadsheet_would_run() {
        for start in ['=', '+', '-', '@'] {
            let mut out = String::new();
            csv_field(&format!("{start}1+1"), &mut out);
            assert_eq!(out, format!("\"'{start}1+1\""));
        }
        let mut out = String::new();
        csv_field("a-b=c", &mut out);
        assert_eq!(out, "a-b=c");
    }

    fn part(archive: &mut Archive<'_>, name: &str) -> String {
        let index = (0..archive.len())
            .find(|index| archive.name(*index) == Some(name))
            .unwrap_or_else(|| panic!("no {name}"));
        String::from_utf8(archive.read(index).unwrap()).unwrap()
    }

    #[test]
    fn the_workbook_has_typed_cells_a_frozen_heading_and_set_widths() {
        let workbook = Workbook {
            title: "Tags".into(),
            creator: "Rung".into(),
            created: 1_700_000_000,
            sheets: vec![
                sheet(),
                Sheet {
                    name: "File".into(),
                    ..sheet()
                },
            ],
        };
        let bytes = xlsx(&workbook).unwrap();
        let mut archive = Archive::open(&bytes, &ZipLimits::default()).unwrap();
        let book = part(&mut archive, "xl/workbook.xml");
        assert!(book.contains("name=\"Tags\"") && book.contains("name=\"File\""));
        let page = part(&mut archive, "xl/worksheets/sheet1.xml");
        // The heading row is frozen.
        assert!(
            page.contains("<pane ySplit=\"1\"") && page.contains("state=\"frozen\""),
            "{page}"
        );
        // Three columns with their own widths.
        assert_eq!(page.matches("customWidth=\"1\"").count(), 3, "{page}");
        // A count is a number cell, a tag a shared string.
        assert!(page.contains("<c r=\"B2\"><v>12</v></c>"), "{page}");
        assert!(page.contains("<c r=\"A2\" t=\"s\">"), "{page}");
        // The text that looks like a formula is text.
        assert!(!page.contains("<f>"));
        let strings = part(&mut archive, "xl/sharedStrings.xml");
        assert!(
            strings.replace("&#39;", "'").contains("=cmd|' /C calc'!A0"),
            "{strings}"
        );
        assert!(strings.contains("line two \u{2014} \u{e9}\u{4e2d}"));
        let core = part(&mut archive, "docProps/core.xml");
        assert!(core.contains("2023-11-14T22:13:20Z"), "{core}");
    }

    #[test]
    fn the_same_workbook_gives_the_same_bytes() {
        let workbook = Workbook {
            created: 1_700_000_000,
            sheets: vec![sheet()],
            ..Workbook::default()
        };
        assert_eq!(xlsx(&workbook).unwrap(), xlsx(&workbook).unwrap());
    }

    #[test]
    fn a_sheet_name_excel_refuses_is_an_error_and_not_a_panic() {
        let workbook = Workbook {
            sheets: vec![Sheet {
                name: "a/b".into(),
                ..sheet()
            }],
            ..Workbook::default()
        };
        assert!(xlsx(&workbook).is_err());
    }

    #[test]
    fn csv_marks_a_field_whose_sign_comes_after_blanks_or_is_full_width() {
        for text in [
            " =1+1",
            "  \t=1+1",
            "\n=HYPERLINK(\"x\")",
            "\r\n@SUM(1)",
            "\u{a0}+1",
            "\u{3000}-1",
            "\u{feff}=1",
            "\u{200b}=1",
            "\u{ff1d}1+1",
            "\u{ff0b}1",
            "\u{ff0d}1",
            "\u{ff20}A1",
            "\tnote",
            "\nnote",
        ] {
            let mut out = String::new();
            csv_field(text, &mut out);
            assert!(out.starts_with("\"'"), "{text:?} was written as {out:?}");
        }
        for text in ["a =1", " note", "x\n=1", "Guard_OK"] {
            let mut out = String::new();
            csv_field(text, &mut out);
            assert!(!out.contains('\''), "{text:?} was written as {out:?}");
        }
    }

    #[test]
    fn a_cell_of_numbered_characters_is_cut_to_what_a_cell_holds_as_written() {
        let hostile = "_x000D_".repeat(6_000);
        let mut strings_part = String::new();
        let workbook = Workbook {
            created: 0,
            sheets: vec![Sheet {
                rows: vec![vec![Cell::text(hostile)]],
                ..sheet()
            }],
            ..Workbook::default()
        };
        let bytes = xlsx(&workbook).unwrap();
        let mut archive = Archive::open(&bytes, &ZipLimits::default()).unwrap();
        strings_part.push_str(&part(&mut archive, "xl/sharedStrings.xml"));
        let longest = strings_part
            .split("<t xml:space=\"preserve\">")
            .skip(1)
            .map(|text| {
                text.split("</t>")
                    .next()
                    .unwrap_or_default()
                    .encode_utf16()
                    .count()
            })
            .max()
            .unwrap();
        assert!(
            longest <= xlsx::MAX_CELL_UNITS,
            "a text of {longest} units was written"
        );
        assert!(
            longest > xlsx::MAX_CELL_UNITS - 16,
            "as much as a cell holds is kept: {longest}"
        );
    }

    #[test]
    fn text_longer_than_a_cell_holds_is_cut() {
        assert_eq!(
            xlsx::cell_text(&"x".repeat(40_000)).len(),
            xlsx::MAX_CELL_UNITS
        );
        assert_eq!(xlsx::cell_text("a\u{1b}b\nc\u{202e}d"), "ab\ncd");
    }
}
