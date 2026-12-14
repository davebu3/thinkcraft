//! Bounded, read-only worksheet navigation for choosing saved workbook cells.

use std::path::Path;

use super::{
    Cursor, Error, Event, MAX_TOTAL_CELLS, MAX_XLSX_COL, MAX_XLSX_ROW, Reader, ZipArchive, attr, column_name, parse_cell_address, parse_range,
    parse_relationships, parse_shared_strings, parse_sheet_cells, parse_sheet_names, read_entry, read_optional_entry, read_table_part,
    read_workbook_file, worksheet_path, worksheet_table_links,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorksheetCell {
    column: u64,
    row: u64,
}

impl WorksheetCell {
    pub const FIRST: Self = Self { column: 1, row: 1 };

    pub fn parse(address: &str) -> Option<Self> {
        let (column, row) = parse_cell_address(address.trim())?;
        Some(Self { column, row })
    }

    pub fn offset(self, columns: i64, rows: i64) -> Self {
        Self {
            column: self.column.saturating_add_signed(columns).clamp(1, MAX_XLSX_COL),
            row: self.row.saturating_add_signed(rows).clamp(1, MAX_XLSX_ROW),
        }
    }

    pub fn column_label(self) -> String {
        column_name(self.column)
    }

    pub fn row(self) -> u64 {
        self.row
    }

    pub fn address(self) -> String {
        format!("{}{}", self.column_label(), self.row)
    }

    pub fn range_to(self, other: Self) -> String {
        let start = Self { column: self.column.min(other.column), row: self.row.min(other.row) };
        let end = Self { column: self.column.max(other.column), row: self.row.max(other.row) };
        if start == end { start.address() } else { format!("{}:{}", start.address(), end.address()) }
    }

    pub fn in_range(self, first: Self, last: Self) -> bool {
        (first.column.min(last.column)..=first.column.max(last.column)).contains(&self.column)
            && (first.row.min(last.row)..=first.row.max(last.row)).contains(&self.row)
    }
}

pub struct WorksheetLayout {
    pub first_cell: WorksheetCell,
    pub table_range: Option<String>,
}

pub struct SheetPage {
    pub start: WorksheetCell,
    pub rows: Vec<Vec<String>>,
}

/// Names in workbook order, including hidden worksheets and excluding chart sheets.
pub fn workbook_sheets(path: &Path) -> Result<Vec<String>, Error> {
    let (_, bytes) = read_workbook_file(path)?;
    let mut archive = ZipArchive::new(Cursor::new(bytes))?;
    let sheets = read_entry(&mut archive, "xl/workbook.xml")?;
    let rels = read_entry(&mut archive, "xl/_rels/workbook.xml.rels")?;
    let targets = parse_relationships(&rels)?;
    Ok(parse_sheet_names(&sheets)?.into_iter().filter_map(|(name, id)| targets.contains_key(&id).then_some(name)).collect())
}

/// Use a single structured table's checked data rectangle as a suggestion, without its totals row.
pub fn read_worksheet_layout(path: &Path, sheet: &str) -> Result<WorksheetLayout, Error> {
    let (_, bytes) = read_workbook_file(path)?;
    let mut archive = ZipArchive::new(Cursor::new(bytes))?;
    let entry = worksheet_path(&mut archive, sheet)?;
    let worksheet = read_entry(&mut archive, &entry)?;
    let first_cell = first_worksheet_cell(&worksheet)?;
    // An unreadable table part should not prevent browsing the saved worksheet cells.
    let table_range = worksheet_table_links(&mut archive, &entry).ok().and_then(|(folder, targets)| {
        let [target] = targets.as_slice() else { return None };
        let table = read_table_part(&mut archive, folder, target).ok()??;
        table.has_headers.then(|| table_data_range(&table.range, table.total_rows)).flatten()
    });
    Ok(WorksheetLayout { first_cell, table_range })
}

fn table_data_range(range: &str, totals: u64) -> Option<String> {
    let (sc, sr, ec, er) = parse_range(range).ok()?;
    let er = er.checked_sub(totals)?;
    if ec <= sc || er <= sr || (ec - sc + 1) * (er - sr + 1) > MAX_TOTAL_CELLS {
        return None;
    }
    Some(WorksheetCell { column: sc, row: sr }.range_to(WorksheetCell { column: ec, row: er }))
}

fn first_worksheet_cell(worksheet: &[u8]) -> Result<WorksheetCell, Error> {
    let mut reader = Reader::from_reader(worksheet);
    loop {
        match reader.read_event().map_err(|error| Error::Xml(error.to_string()))? {
            Event::Start(event) | Event::Empty(event) if event.local_name().as_ref() == b"dimension" => {
                if let Some(range) = attr(&event, b"ref")
                    && let Ok((column, row, _, _)) = parse_range(&range)
                {
                    return Ok(WorksheetCell { column, row });
                }
            }
            Event::Start(event) | Event::Empty(event) if event.local_name().as_ref() == b"c" => {
                if let Some(address) = attr(&event, b"r").and_then(|value| WorksheetCell::parse(&value)) {
                    return Ok(address);
                }
            }
            Event::Eof => return Ok(WorksheetCell::FIRST),
            _ => {}
        }
    }
}

/// Return a 16-row by 8-column window. Display errors without relaxing link preview validation.
pub fn read_sheet_page(path: &Path, sheet: &str, start: WorksheetCell) -> Result<SheetPage, Error> {
    let (_, bytes) = read_workbook_file(path)?;
    let mut archive = ZipArchive::new(Cursor::new(bytes))?;
    let entry = worksheet_path(&mut archive, sheet)?;
    let worksheet = read_entry(&mut archive, &entry)?;
    let shared = match read_optional_entry(&mut archive, "xl/sharedStrings.xml")? {
        Some(bytes) => parse_shared_strings(&bytes)?,
        None => Vec::new(),
    };
    let end = start.offset(7, 15);
    let cells = parse_sheet_cells(&worksheet, &shared, (start.column, start.row, end.column, end.row), false)?;
    let rows = (start.row..=end.row)
        .map(|row| {
            (start.column..=end.column)
                .map(|column| {
                    let address = WorksheetCell { column, row }.address();
                    let Some(cell) = cells.get(&address) else { return String::new() };
                    match &cell.value["value"] {
                        serde_json::Value::String(value) => value.chars().take(80).collect(),
                        value if value.is_number() || value.is_boolean() => value.to_string(),
                        _ if cell.formula.is_some() => "No saved value".into(),
                        _ => String::new(),
                    }
                })
                .collect()
        })
        .collect();
    Ok(SheetPage { start, rows })
}
