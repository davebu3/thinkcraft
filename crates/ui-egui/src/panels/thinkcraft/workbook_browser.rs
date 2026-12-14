//! Workbook lookup and a paged, read-only cell picker for links.

use std::{path::Path, sync::Arc};

use deckcraft_xlsx_source::{SheetPage, WorksheetCell, WorksheetLayout, read_sheet_page, read_worksheet_layout, workbook_sheets};
use egui::{Id, Ui};

use crate::SlideApp;

#[derive(Clone)]
struct Catalog {
    path: String,
    sheets: Result<Arc<[String]>, String>,
}

#[derive(Clone)]
struct Layout {
    path: String,
    sheet: String,
    info: Option<Arc<WorksheetLayout>>,
}

pub(super) struct Source<'a> {
    path: &'a str,
    sheet: &'a str,
    pub ready: bool,
    pub path_changed: bool,
    pub sheet_changed: bool,
    pub layout_changed: bool,
    layout: Option<Arc<WorksheetLayout>>,
}

impl Source<'_> {
    pub fn table_range(&self) -> Option<&str> {
        self.layout.as_ref()?.table_range.as_deref()
    }
}

pub(super) fn source_fields<'a>(app: &mut SlideApp, ui: &mut Ui, id: Id, path: &'a mut String, sheet: &'a mut String) -> Source<'a> {
    let label = ui.label("Workbook");
    let path_field = ui
        .add(egui::TextEdit::singleline(path).hint_text("Path to a saved .xlsx or .xlsm file").desired_width(ui.available_width()))
        .labelled_by(label.id);
    let mut path_changed = path_field.changed();
    let mut browse = false;
    if ui.add_enabled(app.services.pick_open.is_some(), egui::Button::new("Choose workbook…")).clicked()
        && let Some(pick) = app.services.pick_open.as_mut()
        && let Some(selected) = pick("workbook")
    {
        path_changed |= *path != selected;
        *path = selected;
        browse = true;
    }

    let catalog_id = id.with("workbook-catalog");
    let mut catalog = ui.data(|data| data.get_temp::<Catalog>(catalog_id));
    if path.trim().is_empty() {
        if catalog.take().is_some() {
            ui.data_mut(|data| data.remove::<Catalog>(catalog_id));
        }
    } else if browse || !path_field.has_focus() && catalog.as_ref().is_none_or(|catalog| catalog.path != *path) {
        let sheets = workbook_sheets(Path::new(path.trim())).map(Arc::from).map_err(|error| error.to_string());
        let loaded = Catalog { path: path.clone(), sheets };
        ui.data_mut(|data| data.insert_temp(catalog_id, loaded.clone()));
        catalog = Some(loaded);
    }

    let previous_sheet = sheet.clone();
    let mut ready = false;
    if let Some(catalog) = catalog.as_ref().filter(|catalog| catalog.path == *path) {
        match &catalog.sheets {
            Ok(sheets) if !sheets.is_empty() => {
                if !sheets.contains(sheet)
                    && let Some(first) = sheets.first()
                {
                    sheet.clone_from(first);
                }
                egui::ComboBox::new(id.with("sheet-selector"), "Sheet").truncate().selected_text(sheet.as_str()).show_ui(ui, |ui| {
                    for name in sheets.iter() {
                        ui.selectable_value(sheet, name.clone(), name);
                    }
                });
                ready = true;
            }
            Ok(_) => {
                ui.label("This workbook has no worksheets.");
            }
            Err(message) => {
                ui.colored_label(ui.visuals().error_fg_color, message);
            }
        }
    }

    let layout_id = id.with("worksheet-layout");
    let mut layout = ui.data(|data| data.get_temp::<Layout>(layout_id));
    let layout_changed = ready && (browse || layout.as_ref().is_none_or(|layout| layout.path != *path || layout.sheet != *sheet));
    if layout_changed {
        let info = read_worksheet_layout(Path::new(path.trim()), sheet).ok().map(Arc::new);
        let loaded = Layout { path: path.clone(), sheet: sheet.clone(), info };
        ui.data_mut(|data| data.insert_temp(layout_id, loaded.clone()));
        layout = Some(loaded);
    }
    Source {
        ready,
        path_changed,
        sheet_changed: previous_sheet != *sheet,
        layout_changed,
        layout: layout.filter(|layout| ready && layout.path == *path && layout.sheet == *sheet).and_then(|layout| layout.info),
        path: path.trim(),
        sheet,
    }
}

#[derive(Clone, Copy)]
pub(super) enum Selection {
    Cell,
    Range,
}

pub(super) fn range_field(ui: &mut Ui, id: Id, source: &Source<'_>, name: &str, value: &mut String, selection: Selection) -> bool {
    let picker_id = id.with(("cell-picker", name));
    let (mut changed, open) = ui
        .horizontal(|ui| {
            let label = ui.label(name);
            let field = ui.add(egui::TextEdit::singleline(value).desired_width(56.0)).labelled_by(label.id);
            let pick_label = match selection {
                Selection::Cell => "Pick cell",
                Selection::Range => "Pick range",
            };
            let border = if source.ready { ui.visuals().widgets.inactive.fg_stroke.color } else { ui.visuals().weak_text_color() };
            let button = ui.add_enabled(source.ready, egui::Button::new(pick_label).frame(true).stroke(egui::Stroke::new(1.0, border)));
            button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, source.ready, format!("{pick_label} {name}")));
            (field.changed(), button.clicked())
        })
        .inner;
    let mut picker = ui.data(|data| data.get_temp::<Picker>(picker_id));
    if open {
        let first = value
            .split(':')
            .next()
            .and_then(WorksheetCell::parse)
            .or_else(|| source.layout.as_ref().map(|layout| layout.first_cell))
            .unwrap_or(WorksheetCell::FIRST);
        picker = Some(Picker::new(source, first));
    }
    if let Some(mut picker) = picker {
        let response = egui::Modal::new(picker_id).show(ui.ctx(), |ui| picker.show(ui, source, name, selection));
        let dismissed = response.should_close();
        let (cancel, result) = response.inner;
        let accepted = result.is_some();
        if let Some(address) = result {
            changed |= *value != address;
            *value = address;
        }
        if cancel || accepted || dismissed {
            ui.data_mut(|data| data.remove::<Picker>(picker_id));
        } else {
            ui.data_mut(|data| data.insert_temp(picker_id, picker));
        }
    }
    changed
}

#[derive(Clone)]
struct Picker {
    start: WorksheetCell,
    address: String,
    page: Result<Arc<SheetPage>, String>,
    first: Option<WorksheetCell>,
    last: Option<WorksheetCell>,
    error: Option<&'static str>,
}

impl Picker {
    fn new(source: &Source<'_>, start: WorksheetCell) -> Self {
        let page = read_sheet_page(Path::new(source.path), source.sheet, start).map(Arc::new).map_err(|error| error.to_string());
        Self { start, address: start.address(), page, first: None, last: None, error: None }
    }

    fn go(&mut self, source: &Source<'_>, start: WorksheetCell) {
        let first = self.first;
        let last = self.last;
        *self = Self::new(source, start);
        self.first = first;
        self.last = last;
    }

    fn show(&mut self, ui: &mut Ui, source: &Source<'_>, name: &str, selection: Selection) -> (bool, Option<String>) {
        ui.heading(format!("Select {name}"));
        ui.label(source.sheet);
        ui.small(match selection {
            Selection::Cell => "Choose one cell.",
            Selection::Range => "Choose the first cell, then the opposite corner.",
        });
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Go to cell");
            let jump = ui.add(egui::TextEdit::singleline(&mut self.address).desired_width(64.0)).labelled_by(label.id);
            if ui.button("Go").clicked() || jump.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                if let Some(start) = WorksheetCell::parse(&self.address) {
                    self.go(source, start);
                } else {
                    self.error = Some("Enter a cell address such as B4.");
                }
            }
            for (label, columns, rows) in [("Previous columns", -8, 0), ("Next columns", 8, 0), ("Previous rows", 0, -16), ("Next rows", 0, 16)] {
                let next = self.start.offset(columns, rows);
                if ui.add_enabled(next != self.start, egui::Button::new(label)).clicked() {
                    self.go(source, next);
                }
            }
        });
        if let Some(message) = self.error {
            ui.colored_label(ui.visuals().error_fg_color, message);
        }
        match &self.page {
            Ok(page) => {
                if let Some(cell) = self.draw_cells(ui, page) {
                    if matches!(selection, Selection::Cell) || self.first.is_none() || self.last.is_some() {
                        self.first = Some(cell);
                        self.last = None;
                    } else {
                        self.last = Some(cell);
                    }
                }
            }
            Err(message) => {
                ui.colored_label(ui.visuals().error_fg_color, message);
            }
        }

        let picked = match (selection, self.first, self.last) {
            (Selection::Cell, Some(first), _) => Some(first.address()),
            (Selection::Range, Some(first), Some(last)) => Some(first.range_to(last)),
            _ => None,
        };
        ui.horizontal(|ui| {
            if let Some(address) = picked.as_ref() {
                ui.label(format!("Selected {address}"));
            } else if let Some(first) = self.first {
                ui.label(format!("First cell: {}", first.address()));
            }
            let cancel = ui.button("Cancel").clicked();
            let use_label = match selection {
                Selection::Cell => "Use cell",
                Selection::Range => "Use range",
            };
            let accept = ui.add_enabled(picked.is_some(), egui::Button::new(use_label)).clicked();
            (cancel, picked.filter(|_| accept))
        })
        .inner
    }

    fn draw_cells(&self, ui: &mut Ui, page: &SheetPage) -> Option<WorksheetCell> {
        let mut clicked = None;
        let width = (ui.ctx().content_rect().width() - 64.0).clamp(240.0, 780.0);
        let height = (ui.ctx().content_rect().height() - 260.0).clamp(120.0, 450.0);
        egui::ScrollArea::both().max_width(width).max_height(height).show(ui, |ui| {
            egui::Grid::new("workbook-cells").striped(true).show(ui, |ui| {
                ui.label("");
                for index in 0..page.rows.first().map_or(0, Vec::len) {
                    ui.strong(page.start.offset(index as i64, 0).column_label());
                }
                ui.end_row();
                for (row_index, row) in page.rows.iter().enumerate() {
                    ui.strong(page.start.offset(0, row_index as i64).row().to_string());
                    for (column_index, value) in row.iter().enumerate() {
                        let cell = page.start.offset(column_index as i64, row_index as i64);
                        let selected = self.first.is_some_and(|first| cell.in_range(first, self.last.unwrap_or(first)));
                        let button = ui.add_sized([84.0, 22.0], egui::Button::selectable(selected, value).truncate());
                        let description = if value.is_empty() { cell.address() } else { format!("{}: {value}", cell.address()) };
                        button.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &description));
                        if button.on_hover_text(description).clicked() {
                            clicked = Some(cell);
                        }
                    }
                    ui.end_row();
                }
            });
        });
        clicked
    }
}
