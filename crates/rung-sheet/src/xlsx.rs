//! A workbook as an `.xlsx` file: the parts Excel needs and no others,
//! packed as a zip file.
//!
//! Every text is a shared string, so a cell holds a number or the number
//! of a string and never anything Excel would work out. The first row of a
//! sheet is its headings: bold, and frozen in place. A text of several
//! lines is shown as several.

use crate::zip::{Stamp, Writer};
use crate::{Cell, Sheet, Workbook};
use rung_safe::escape::markup;
use std::collections::HashMap;
use std::fmt::Write;

/// The longest text of a cell, in UTF-16 units.
pub(crate) const MAX_CELL_UNITS: usize = 32_767;
/// The most rows of a sheet, heading included, and the most columns.
const MAX_ROWS: usize = 1_048_576;
const MAX_COLUMNS: usize = 16_384;
/// The longest name of a sheet, and the characters it may not have.
const MAX_NAME: usize = 31;
const NOT_IN_A_NAME: [char; 7] = ['[', ']', ':', '*', '?', '/', '\\'];

const DECLARATION: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PACKAGE: &str = "http://schemas.openxmlformats.org/package/2006";
const SHEET_TYPES: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml";

/// The cell formats of `styles.xml`, by their place in it.
const BOLD: u32 = 1;
const WRAPPED: u32 = 2;

const STYLES: &str = "<fonts count=\"2\"><font><sz val=\"11\"/><name val=\"Calibri\"/><family val=\"2\"/></font>\
    <font><b/><sz val=\"11\"/><name val=\"Calibri\"/><family val=\"2\"/></font></fonts>\
    <fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill></fills>\
    <borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders>\
    <cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs>\
    <cellXfs count=\"3\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/>\
    <xf numFmtId=\"0\" fontId=\"1\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyFont=\"1\"/>\
    <xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyAlignment=\"1\"><alignment vertical=\"top\" wrapText=\"1\"/></xf></cellXfs>\
    <cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles>";

/// Whether `text` starts with what a workbook reads as one character
/// written by its number: `_x` and four hexadecimal digits and `_`.
fn starts_with_a_numbered_character(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 7
        && bytes[0] == b'_'
        && bytes[1] == b'x'
        && bytes[2..6].iter().all(u8::is_ascii_hexdigit)
        && bytes[6] == b'_'
}

/// What stands for the underscore that starts such a run ([`as_written`]).
const UNDERSCORE_BY_NUMBER: &str = "_x005F_";

/// Text as a cell holds it: line breaks and tabs stay, other control
/// characters and the bidirectional overrides go, and what is longer than
/// a cell holds is cut. The length is counted as the text is written
/// ([`as_written`]), where an underscore may take seven places: a text is
/// then within the limit whether a reader counts it before or after
/// reading the numbered characters back.
pub(crate) fn cell_text(text: &str) -> String {
    let clean = rung_safe::escape::terminal(text);
    let mut units = 0;
    for (at, c) in clean.char_indices() {
        units += if starts_with_a_numbered_character(&clean[at..]) {
            UNDERSCORE_BY_NUMBER.len()
        } else {
            c.len_utf16()
        };
        if units > MAX_CELL_UNITS {
            return clean[..at].to_string();
        }
    }
    clean
}

/// Text that a workbook shows exactly as it is. A workbook reads `_x000D_`
/// in a text as the character with that number; the underscore that
/// starts such a run is itself written by its number, and then the run is
/// shown as written.
fn as_written(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (at, c) in text.char_indices() {
        if starts_with_a_numbered_character(&text[at..]) {
            out.push_str(UNDERSCORE_BY_NUMBER);
        } else {
            out.push(c);
        }
    }
    out
}

/// The texts of a workbook, each kept once, in the order first used.
#[derive(Default)]
struct Strings {
    place: HashMap<String, usize>,
    texts: Vec<String>,
    uses: usize,
}

impl Strings {
    fn number_of(&mut self, text: &str) -> usize {
        self.uses += 1;
        let text = cell_text(text);
        if let Some(place) = self.place.get(&text) {
            return *place;
        }
        self.texts.push(text.clone());
        self.place.insert(text, self.texts.len() - 1);
        self.texts.len() - 1
    }

    fn part(&self) -> String {
        let mut out = format!(
            "{DECLARATION}<sst xmlns=\"{MAIN}\" count=\"{}\" uniqueCount=\"{}\">",
            self.uses,
            self.texts.len()
        );
        for text in &self.texts {
            let _ = write!(
                out,
                "<si><t xml:space=\"preserve\">{}</t></si>",
                markup(&as_written(text))
            );
        }
        out.push_str("</sst>");
        out
    }
}

/// A column as a cell reference names it: `A`, `Z`, `AA`.
fn column_letters(mut index: usize) -> String {
    let mut letters = Vec::new();
    loop {
        letters.push(b'A' + (index % 26) as u8);
        if index < 26 {
            break;
        }
        index = index / 26 - 1;
    }
    letters.reverse();
    String::from_utf8(letters).unwrap_or_default()
}

fn text_cell(reference: &str, text: &str, format: u32, strings: &mut Strings, out: &mut String) {
    let format = if format == 0 && text.contains('\n') {
        WRAPPED
    } else {
        format
    };
    let _ = write!(out, "<c r=\"{reference}\" t=\"s\"");
    if format != 0 {
        let _ = write!(out, " s=\"{format}\"");
    }
    let _ = write!(out, "><v>{}</v></c>", strings.number_of(text));
}

fn sheet_part(sheet: &Sheet, strings: &mut Strings) -> String {
    let columns = sheet.columns.len().min(MAX_COLUMNS);
    let mut out = format!(
        "{DECLARATION}<worksheet xmlns=\"{MAIN}\"><sheetViews><sheetView workbookViewId=\"0\">\
         <pane ySplit=\"1\" topLeftCell=\"A2\" activePane=\"bottomLeft\" state=\"frozen\"/></sheetView></sheetViews>\
         <sheetFormatPr defaultRowHeight=\"15\"/>"
    );
    if columns > 0 {
        out.push_str("<cols>");
        for (index, column) in sheet.columns.iter().take(columns).enumerate() {
            let width = if column.width.is_finite() {
                column.width.clamp(1.0, 255.0)
            } else {
                10.0
            };
            let _ = write!(
                out,
                "<col min=\"{0}\" max=\"{0}\" width=\"{width}\" customWidth=\"1\"/>",
                index + 1
            );
        }
        out.push_str("</cols>");
    }
    out.push_str("<sheetData><row r=\"1\">");
    for (index, column) in sheet.columns.iter().take(columns).enumerate() {
        text_cell(
            &format!("{}1", column_letters(index)),
            &column.title,
            BOLD,
            strings,
            &mut out,
        );
    }
    out.push_str("</row>");
    for (index, row) in sheet.rows.iter().take(MAX_ROWS - 1).enumerate() {
        let number = index + 2;
        let _ = write!(out, "<row r=\"{number}\">");
        for (column, cell) in row.iter().take(columns).enumerate() {
            let reference = format!("{}{number}", column_letters(column));
            match cell {
                Cell::Text(text) if !text.is_empty() => {
                    text_cell(&reference, text, 0, strings, &mut out)
                }
                Cell::Number(value) if value.is_finite() => {
                    let _ = write!(out, "<c r=\"{reference}\"><v>{value}</v></c>");
                }
                Cell::Empty | Cell::Text(_) | Cell::Number(_) => {}
            }
        }
        out.push_str("</row>");
    }
    out.push_str("</sheetData></worksheet>");
    out
}

/// Whether Excel takes `name` for a sheet beside the sheets `others`.
fn name_is_usable(name: &str, others: &[&str]) -> bool {
    !name.is_empty()
        && name.encode_utf16().count() <= MAX_NAME
        && !name.contains(NOT_IN_A_NAME)
        && !name.starts_with('\'')
        && !name.ends_with('\'')
        && !name.chars().any(char::is_control)
        && !others
            .iter()
            .any(|other| other.to_lowercase() == name.to_lowercase())
}

fn relationship(number: usize, kind: &str, target: &str) -> String {
    format!("<Relationship Id=\"rId{number}\" Type=\"{kind}\" Target=\"{target}\"/>")
}

/// Writes the sheets as an Excel workbook.
pub(crate) fn write(workbook: &Workbook) -> Result<Vec<u8>, String> {
    let names: Vec<&str> = workbook
        .sheets
        .iter()
        .map(|sheet| sheet.name.as_str())
        .collect();
    if names.is_empty() {
        return Err("a workbook needs a sheet".to_string());
    }
    if let Some(index) =
        (0..names.len()).find(|index| !name_is_usable(names[*index], &names[..*index]))
    {
        return Err(format!(
            "a sheet cannot be called \"{}\"",
            names[index].escape_default()
        ));
    }
    let stamp = Stamp::at(workbook.created);
    let made = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        stamp.year.clamp(0, 9_999),
        stamp.month,
        stamp.day,
        stamp.hour,
        stamp.minute,
        stamp.second
    );
    let count = workbook.sheets.len();

    let mut strings = Strings::default();
    let sheets: Vec<String> = workbook
        .sheets
        .iter()
        .map(|sheet| sheet_part(sheet, &mut strings))
        .collect();

    let mut types = format!(
        "{DECLARATION}<Types xmlns=\"{PACKAGE}/content-types\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Override PartName=\"/xl/workbook.xml\" ContentType=\"{SHEET_TYPES}.sheet.main+xml\"/>"
    );
    let mut book = format!("{DECLARATION}<workbook xmlns=\"{MAIN}\" xmlns:r=\"{RELATIONSHIPS}\"><bookViews><workbookView/></bookViews><sheets>");
    let mut book_rels = format!("{DECLARATION}<Relationships xmlns=\"{PACKAGE}/relationships\">");
    for (index, name) in names.iter().enumerate() {
        let number = index + 1;
        let _ = write!(types, "<Override PartName=\"/xl/worksheets/sheet{number}.xml\" ContentType=\"{SHEET_TYPES}.worksheet+xml\"/>");
        let _ = write!(
            book,
            "<sheet name=\"{}\" sheetId=\"{number}\" r:id=\"rId{number}\"/>",
            markup(name)
        );
        book_rels.push_str(&relationship(
            number,
            &format!("{RELATIONSHIPS}/worksheet"),
            &format!("worksheets/sheet{number}.xml"),
        ));
    }
    let _ = write!(
        types,
        "<Override PartName=\"/xl/styles.xml\" ContentType=\"{SHEET_TYPES}.styles+xml\"/>\
         <Override PartName=\"/xl/sharedStrings.xml\" ContentType=\"{SHEET_TYPES}.sharedStrings+xml\"/>\
         <Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>\
         <Override PartName=\"/docProps/app.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.extended-properties+xml\"/></Types>"
    );
    book.push_str("</sheets></workbook>");
    book_rels.push_str(&relationship(
        count + 1,
        &format!("{RELATIONSHIPS}/styles"),
        "styles.xml",
    ));
    book_rels.push_str(&relationship(
        count + 2,
        &format!("{RELATIONSHIPS}/sharedStrings"),
        "sharedStrings.xml",
    ));
    book_rels.push_str("</Relationships>");

    let rels = format!(
        "{DECLARATION}<Relationships xmlns=\"{PACKAGE}/relationships\">{}{}{}</Relationships>",
        relationship(
            1,
            &format!("{RELATIONSHIPS}/officeDocument"),
            "xl/workbook.xml"
        ),
        relationship(
            2,
            &format!("{PACKAGE}/relationships/metadata/core-properties"),
            "docProps/core.xml"
        ),
        relationship(
            3,
            &format!("{RELATIONSHIPS}/extended-properties"),
            "docProps/app.xml"
        ),
    );
    let core = format!(
        "{DECLARATION}<cp:coreProperties xmlns:cp=\"{PACKAGE}/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\
         <dc:title>{}</dc:title><dc:creator>{}</dc:creator>\
         <dcterms:created xsi:type=\"dcterms:W3CDTF\">{made}</dcterms:created>\
         <dcterms:modified xsi:type=\"dcterms:W3CDTF\">{made}</dcterms:modified></cp:coreProperties>",
        markup(&cell_text(&workbook.title)),
        markup(&cell_text(&workbook.creator)),
    );
    let app = format!(
        "{DECLARATION}<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\">\
         <Application>{}</Application></Properties>",
        markup(&cell_text(&workbook.creator)),
    );
    let styles = format!("{DECLARATION}<styleSheet xmlns=\"{MAIN}\">{STYLES}</styleSheet>");

    let mut zip = Writer::new(stamp);
    zip.add("[Content_Types].xml", types.as_bytes())?;
    zip.add("_rels/.rels", rels.as_bytes())?;
    zip.add("docProps/app.xml", app.as_bytes())?;
    zip.add("docProps/core.xml", core.as_bytes())?;
    zip.add("xl/workbook.xml", book.as_bytes())?;
    zip.add("xl/_rels/workbook.xml.rels", book_rels.as_bytes())?;
    for (index, sheet) in sheets.iter().enumerate() {
        zip.add(
            &format!("xl/worksheets/sheet{}.xml", index + 1),
            sheet.as_bytes(),
        )?;
    }
    zip.add("xl/styles.xml", styles.as_bytes())?;
    zip.add("xl/sharedStrings.xml", strings.part().as_bytes())?;
    zip.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_are_lettered_as_excel_letters_them() {
        let letters: Vec<String> = [0, 25, 26, 27, 51, 52, 701, 702, 16_383]
            .into_iter()
            .map(column_letters)
            .collect();
        assert_eq!(
            letters,
            ["A", "Z", "AA", "AB", "AZ", "BA", "ZZ", "AAA", "XFD"]
        );
    }

    #[test]
    fn a_sheet_name_is_checked_as_excel_checks_it() {
        assert!(name_is_usable("Tags", &["File"]));
        for bad in [
            "",
            "a/b",
            "a:b",
            "'quoted'",
            "0123456789012345678901234567890x",
        ] {
            assert!(!name_is_usable(bad, &[]), "{bad}");
        }
        assert!(
            !name_is_usable("tags", &["Tags"]),
            "two sheets may not differ only in case"
        );
    }

    #[test]
    fn a_text_that_looks_like_a_numbered_character_is_shown_as_written() {
        assert_eq!(as_written("Valve_x000D_Open"), "Valve_x005F_x000D_Open");
        assert_eq!(as_written("_x0041__x0042_"), "_x005F_x0041__x005F_x0042_");
        for plain in [
            "",
            "_x",
            "Valve_x1_Open",
            "_x00G1_",
            "a_b_c",
            "\u{4e2d}_x12\u{e9}4_",
        ] {
            assert_eq!(as_written(plain), plain);
        }
    }

    #[test]
    fn a_text_is_kept_once() {
        let mut strings = Strings::default();
        assert_eq!(
            [
                strings.number_of("a"),
                strings.number_of("b"),
                strings.number_of("a")
            ],
            [0, 1, 0]
        );
        assert!(strings.part().contains("count=\"3\" uniqueCount=\"2\""));
    }
}
