//! ThinkCraft's right-hand editor for chart data and appearance.

use deckcraft_model::{ShapeKind, chart::ChartType};
use egui::Ui;
use serde_json::{Value, json};

use crate::SlideApp;

mod annotations_editor;
mod workbook_browser;
use workbook_browser::{Selection, range_field, source_fields};

const TABS: [&str; 6] = ["Data", "Chart", "Labels", "Style", "Link", "Annotations"];
const CHART_GROUPS: &[(&str, &[ChartType])] = &[
    (
        "Columns and bars",
        &[
            ChartType::Column,
            ChartType::StackedColumn,
            ChartType::PercentColumn,
            ChartType::Bar,
            ChartType::StackedBar,
            ChartType::PercentBar,
            ChartType::PercentMekko,
            ChartType::BarMekko,
        ],
    ),
    (
        "Lines and areas",
        &[ChartType::Line, ChartType::LineMarkers, ChartType::StackedLine, ChartType::Area, ChartType::StackedArea, ChartType::PercentArea],
    ),
    ("Pie and hierarchy", &[ChartType::Pie, ChartType::Doughnut, ChartType::Treemap, ChartType::Sunburst]),
    ("Scatter and radar", &[ChartType::Scatter, ChartType::Bubble, ChartType::Radar, ChartType::FilledRadar]),
    ("Statistical", &[ChartType::Histogram, ChartType::Pareto, ChartType::BoxWhisker]),
    ("Waterfall and specialty", &[ChartType::Waterfall, ChartType::Funnel, ChartType::Combo, ChartType::Stock, ChartType::Surface]),
];
const COMBO_SERIES_TYPES: [ChartType; 5] =
    [ChartType::Column, ChartType::StackedColumn, ChartType::PercentColumn, ChartType::Line, ChartType::LineMarkers];
const MAX_PASTED_BYTES: usize = 1_048_576;
const MAX_PASTED_ROWS: usize = 10_000;
const MAX_PASTED_COLUMNS: usize = 256;
const MAX_PASTED_CELLS: usize = 100_000;
const WORKBOOK_LINK_TAG: &str = "thinkcraft.workbookLink.v1";
const MAX_WORKBOOK_LINK_CELLS: u64 = 100_000;

#[derive(Clone, Debug)]
struct WorkbookPreview {
    categories: Vec<String>,
    series: Vec<Value>,
    category_widths: Option<Vec<Value>>,
    category_keys: Vec<String>,
    series_keys: Vec<String>,
    link: Value,
}

#[derive(Clone, Debug)]
struct WorkbookBatchPreview {
    entries: Vec<(u32, WorkbookPreview)>,
    text_entries: Vec<(u32, Vec<Value>)>,
    exceptions: Vec<String>,
    target_ids: Vec<u32>,
}

#[derive(Clone, Debug)]
struct TextFieldPreview {
    value: String,
    link: Value,
}

pub(super) fn show(app: &mut SlideApp, ui: &mut Ui) {
    ui.horizontal_wrapped(|ui| {
        for tab in TABS {
            if ui.selectable_label(app.ui.thinkcraft_tab == tab, tab).clicked() {
                let _ = app.run("thinkcraft.open", json!({ "tab": tab }));
            }
        }
    });
    ui.separator();
    match app.ui.thinkcraft_tab.as_str() {
        "Data" => data(app, ui),
        "Chart" => chart(app, ui),
        "Labels" => labels(app, ui),
        "Style" => style(app, ui),
        "Link" => link(app, ui),
        "Annotations" => {
            if let Some((id, chart)) = selected_chart(app) {
                annotations_editor::show(app, ui, id, &chart);
            } else {
                ui.label("Select a chart to edit annotations.");
            }
        }
        _ => data(app, ui),
    }
}

fn selected_chart(app: &SlideApp) -> Option<(u32, deckcraft_model::Chart)> {
    let active = app.session.active()?;
    active.selection.shapes.iter().find_map(|id| {
        let shape = active.shape(*id)?;
        let ShapeKind::Chart(chart) = &shape.kind else { return None };
        Some((id.0, (**chart).clone()))
    })
}

pub(crate) fn show_new_chart_menu(app: &mut SlideApp, button: &egui::Response) {
    egui::Popup::menu(button).show(|ui| {
        ui.strong("Choose a chart type");
        if let Some(kind) = chart_type_menu(ui, None)
            && app.run("insert.chart", json!({"type": kind})).is_ok()
        {
            let _ = app.run("thinkcraft.open", json!({"tab": "Data"}));
        }
    });
}

fn chart_type_menu(ui: &mut Ui, current: Option<ChartType>) -> Option<ChartType> {
    let mut choice = None;
    for &(group, kinds) in CHART_GROUPS {
        ui.menu_button(group, |ui| {
            for &kind in kinds {
                if ui.selectable_label(current == Some(kind), kind.label()).clicked() {
                    choice = Some(kind);
                    ui.close();
                }
            }
        });
    }
    choice
}

fn data(app: &mut SlideApp, ui: &mut Ui) {
    ui.heading("Chart data");
    let (chart_id, chart) = match selected_chart(app) {
        Some(selected) => selected,
        None => {
            ui.label("Select a chart to edit its data.");
            let button = ui.add_enabled(app.session.active().is_some(), egui::Button::new("Insert a chart…"));
            show_new_chart_menu(app, &button);
            return;
        }
    };
    ui.label("Enter or paste a tab-separated table: headers in the first row, categories in the first column.");
    let mekko = matches!(chart.kind, ChartType::PercentMekko | ChartType::BarMekko);
    let point_chart = matches!(chart.kind, ChartType::Scatter | ChartType::Bubble);
    if mekko {
        ui.label("For variable widths, add a numeric Width column. Bar Mekko requires one for every category.");
    }
    if point_chart {
        ui.label("Use one Point column and explicit series columns named Series [X], Series [Y], and (for Bubble) Series [Size]. Blank coordinates omit that point.");
    }
    let id = ui.scope_id().with(("thinkcraft-data-input", chart_id));
    let mut text = ui.data_mut(|d| d.get_persisted::<String>(id).unwrap_or_else(|| chart_as_tsv(&chart)));
    let hint = if point_chart { "Point\tRevenue [X]\tRevenue [Y]\tRevenue [Size]\nQ1\t2\t12\t8" } else { "\tRevenue\nQ1\t12\nQ2\t18" };
    ui.add(egui::TextEdit::multiline(&mut text).desired_rows(9).desired_width(f32::INFINITY).hint_text(hint));
    ui.data_mut(|d| d.insert_persisted(id, text.clone()));
    if ui.button("Apply data to selected chart").clicked() {
        let parsed = if point_chart { parse_xy_tsv(&text, chart.kind == ChartType::Bubble) } else { parse_tsv_with_width(&text, mekko) };
        match parsed {
            Ok((categories, series, category_widths)) => {
                let mut params = json!({ "id": chart_id, "categories": categories, "series": series });
                if mekko {
                    params["categoryWidths"] = json!(category_widths.unwrap_or_default());
                }
                match app.run("chart.data", params) {
                    Ok(_) => {
                        ui.data_mut(|d| d.insert_persisted(id, text));
                        ui.data_mut(|d| d.remove::<String>(id.with("error")));
                    }
                    Err(message) => {
                        ui.data_mut(|d| d.insert_temp(id.with("error"), message));
                    }
                }
            }
            Err(message) => {
                ui.data_mut(|d| d.insert_temp(id.with("error"), message));
            }
        }
    }
    if let Some(error) = ui.data(|d| d.get_temp::<String>(id.with("error"))) {
        ui.colored_label(ui.visuals().error_fg_color, error);
    }
    ui.add_space(8.0);
    ui.label(format!("Selected chart: {} series · {} categories", chart.series.len(), chart.categories.len()));
}

fn chart(app: &mut SlideApp, ui: &mut Ui) {
    ui.heading("Chart type");
    let Some((id, selected)) = selected_chart(app) else {
        ui.label("Select a chart to edit its type.");
        return;
    };
    let kind = egui::ComboBox::from_label("Type")
        .selected_text(selected.kind.label())
        .show_ui(ui, |ui| chart_type_menu(ui, Some(selected.kind)))
        .inner
        .flatten();
    if let Some(kind) = kind.filter(|kind| *kind != selected.kind)
        && let Err(message) = app.run("chart.type", json!({ "id": id, "type": kind }))
    {
        ui.colored_label(ui.visuals().error_fg_color, message);
    }
    if selected.kind == ChartType::Combo {
        ui.separator();
        ui.heading("Series roles");
        let mut pending_role = None;
        for (index, series) in selected.series.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(&series.name);
                let mut series_kind = selected.series_kind(series);
                egui::ComboBox::from_label(format!("Series {} type", index + 1)).selected_text(series_kind.label()).show_ui(ui, |ui| {
                    for candidate in COMBO_SERIES_TYPES {
                        ui.selectable_value(&mut series_kind, candidate, candidate.label());
                    }
                });
                let mut secondary_axis = series.secondary_axis;
                ui.checkbox(&mut secondary_axis, format!("Series {} on secondary axis", index + 1));
                if series_kind != selected.series_kind(series) || secondary_axis != series.secondary_axis {
                    pending_role = serde_json::to_value(series_kind)
                        .ok()
                        .and_then(|value| value.as_str().map(str::to_owned))
                        .map(|type_name| json!({"id": id, "seriesRoles": [{"index": index, "kind": type_name, "secondaryAxis": secondary_axis}]}));
                }
            });
        }
        if let Some(params) = pending_role {
            let _ = app.run("chart.options", params);
        }
        ui.small("Combo charts support column and line series with an optional secondary value axis.");
    }
    if selected.kind == ChartType::Waterfall {
        ui.separator();
        ui.heading("Waterfall totals");
        ui.small("Totals start at the axis. Other bars show changes from the running total.");
        if selected.series.len() > 1 {
            ui.small("The waterfall uses the first data series.");
        }
        let mut toggled = None;
        let count = selected.series.first().map_or(0, |series| series.values.len());
        egui::ScrollArea::vertical().id_salt("waterfall-totals").max_height(180.0).show_rows(ui, ui.spacing().interact_size.y, count, |ui, rows| {
            for index in rows {
                let mut total = selected.subtotals.contains(&index);
                let name = selected.categories.get(index).cloned().unwrap_or_else(|| format!("Bar {}", index + 1));
                if ui.checkbox(&mut total, name).changed() {
                    toggled = Some((index, total));
                }
            }
        });
        if let Some((index, total)) = toggled {
            let mut subtotals = selected.subtotals.clone();
            subtotals.retain(|bar| *bar != index);
            if total {
                subtotals.push(index);
            }
            let _ = app.run("chart.options", json!({"id": id, "subtotals": subtotals}));
        }
    }
    ui.small("Stored categories and series stay with the selected chart. Specialized chart roles still require explicit mapping.");
}

fn labels(app: &mut SlideApp, ui: &mut Ui) {
    ui.heading("Labels");
    let Some((id, chart)) = selected_chart(app) else {
        ui.label("Select a chart to edit data labels.");
        return;
    };
    let mut on = chart.data_labels;
    if ui.checkbox(&mut on, "Show value labels").changed() {
        let _ = app.run("chart.options", json!({ "id": id, "dataLabels": on }));
    }
    ui.separator();
    let format_id = ui.scope_id().with(("thinkcraft-label-number-format", id));
    let initial = chart.series.first().and_then(|series| series.number_format.clone()).unwrap_or_default();
    let mut format = ui.data_mut(|data| data.get_persisted::<String>(format_id).unwrap_or(initial));
    ui.label("Number format for data labels (Excel format code)");
    ui.text_edit_singleline(&mut format);
    ui.data_mut(|data| data.insert_persisted(format_id, format.clone()));
    if ui.button("Apply label number format").clicked() {
        let _ = app.run("chart.options", json!({ "id": id, "numberFormat": if format.is_empty() { Value::Null } else { json!(format) } }));
    }
    ui.small("Leave blank to use each series' source format.");
    let axis_id = ui.scope_id().with(("thinkcraft-axis-number-format", id));
    let mut axis_format = ui.data_mut(|data| data.get_persisted::<String>(axis_id).unwrap_or_else(|| chart.y_format.clone().unwrap_or_default()));
    ui.separator();
    ui.label("Value axis number format");
    ui.text_edit_singleline(&mut axis_format);
    ui.data_mut(|data| data.insert_persisted(axis_id, axis_format.clone()));
    if ui.button("Apply value axis format").clicked() {
        let _ = app.run("chart.options", json!({ "id": id, "yFormat": if axis_format.is_empty() { Value::Null } else { json!(axis_format) } }));
    }
    if chart.kind == ChartType::Combo && chart.series.iter().any(|series| chart.on_secondary(series)) {
        let secondary_axis_id = ui.scope_id().with(("thinkcraft-secondary-axis-number-format", id));
        let mut secondary_axis_format =
            ui.data_mut(|data| data.get_persisted::<String>(secondary_axis_id).unwrap_or_else(|| chart.y2_format.clone().unwrap_or_default()));
        ui.separator();
        ui.label("Secondary value axis number format");
        ui.text_edit_singleline(&mut secondary_axis_format);
        ui.data_mut(|data| data.insert_persisted(secondary_axis_id, secondary_axis_format.clone()));
        if ui.button("Apply secondary value axis format").clicked() {
            let _ = app.run(
                "chart.options",
                json!({
                    "id": id,
                    "y2Format": if secondary_axis_format.is_empty() { Value::Null } else { json!(secondary_axis_format) }
                }),
            );
        }
    }
}

fn style(app: &mut SlideApp, ui: &mut Ui) {
    ui.heading("Chart style");
    let Some((chart_id, chart)) = selected_chart(app) else {
        ui.label("Select a chart to edit its title and style.");
        return;
    };
    let title_id = ui.scope_id().with(("thinkcraft-title", chart_id));
    let mut title = ui.data_mut(|d| d.get_persisted::<String>(title_id).unwrap_or_else(|| chart.title.clone().unwrap_or_default()));
    ui.label("Title");
    ui.text_edit_singleline(&mut title);
    ui.data_mut(|d| d.insert_persisted(title_id, title.clone()));
    if ui.button("Apply title").clicked() {
        let _ = app.run("chart.options", json!({ "id": chart_id, "title": title }));
    }
    ui.separator();
    let theme_color_id = ui.scope_id().with(("thinkcraft-chart-theme-text-color", chart_id));
    let mut theme_color = ui.data_mut(|data| data.get_persisted::<String>(theme_color_id).unwrap_or_else(|| "tx1".into()));
    egui::ComboBox::from_label("Theme text color").selected_text(&theme_color).show_ui(ui, |ui| {
        for color in ["tx1", "tx2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6"] {
            ui.selectable_value(&mut theme_color, color.into(), color);
        }
    });
    ui.data_mut(|data| data.insert_persisted(theme_color_id, theme_color.clone()));
    let custom_color_id = ui.scope_id().with(("thinkcraft-chart-custom-text-color", chart_id));
    let mut custom_color = ui.data_mut(|data| data.get_persisted::<String>(custom_color_id).unwrap_or_default());
    ui.label("Custom text color (hex)");
    ui.text_edit_singleline(&mut custom_color);
    ui.data_mut(|data| data.insert_persisted(custom_color_id, custom_color.clone()));
    if ui.button("Apply chart text color").clicked() {
        let color = if custom_color.trim().is_empty() { theme_color } else { custom_color.trim().to_owned() };
        let _ = app.run("chart.options", json!({ "id": chart_id, "textColor": color }));
    }
    ui.small("Chart title, axes, legend, and labels use this theme reference or custom color.");
}

fn clear_chart_previews(ui: &mut Ui, id: egui::Id) {
    ui.data_mut(|data| {
        data.remove::<WorkbookPreview>(id.with("preview"));
        data.remove::<WorkbookBatchPreview>(id.with("batch-preview"));
        data.remove::<String>(id.with("error"));
    });
}

fn link(app: &mut SlideApp, ui: &mut Ui) {
    ui.heading("Workbook links");
    let Some((chart_id, chart)) = selected_chart(app) else {
        if let Some(shape_id) = selected_text_shape(app) {
            link_text_field(app, ui, shape_id);
            return;
        }
        ui.label("Select a chart to create or refresh a workbook link.");
        return;
    };
    ui.label("Link a saved worksheet range to this chart.");
    let id = ui.scope_id().with(("thinkcraft-workbook-link", app.session.active().map(|doc| doc.uid), chart_id));
    let existing_link = selected_workbook_link(app, chart_id);
    let mut path = ui.data_mut(|data| {
        data.get_persisted::<String>(id.with("path"))
            .unwrap_or_else(|| existing_link.as_ref().and_then(|link| link["canonicalPath"].as_str()).unwrap_or_default().to_owned())
    });
    let mut sheet = ui.data_mut(|data| {
        data.get_persisted::<String>(id.with("sheet"))
            .unwrap_or_else(|| existing_link.as_ref().and_then(|link| link["sheet"].as_str()).unwrap_or_default().to_owned())
    });
    let mut range = ui.data_mut(|data| {
        data.get_persisted::<String>(id.with("range"))
            .unwrap_or_else(|| existing_link.as_ref().and_then(|link| link["range"].as_str()).unwrap_or_default().to_owned())
    });
    let mut period_cell = ui.data_mut(|data| {
        data.get_persisted::<String>(id.with("period-cell")).unwrap_or_else(|| {
            existing_link.as_ref().and_then(|link| link["checks"]["reportingPeriod"]["cell"].as_str()).unwrap_or_default().to_owned()
        })
    });
    let mut unit_cell = ui.data_mut(|data| {
        data.get_persisted::<String>(id.with("unit-cell"))
            .unwrap_or_else(|| existing_link.as_ref().and_then(|link| link["checks"]["unit"]["cell"].as_str()).unwrap_or_default().to_owned())
    });
    let mut category_keys_range = ui.data_mut(|data| {
        data.get_persisted::<String>(id.with("category-keys-range"))
            .unwrap_or_else(|| existing_link.as_ref().and_then(|link| link["categoryKeysRange"].as_str()).unwrap_or_default().to_owned())
    });
    let mut series_keys_range = ui.data_mut(|data| {
        data.get_persisted::<String>(id.with("series-keys-range"))
            .unwrap_or_else(|| existing_link.as_ref().and_then(|link| link["seriesKeysRange"].as_str()).unwrap_or_default().to_owned())
    });
    let source = source_fields(app, ui, id, &mut path, &mut sheet);
    if source.sheet_changed || source.path_changed && existing_link.is_none() {
        range.clear();
        period_cell.clear();
        unit_cell.clear();
        category_keys_range.clear();
        series_keys_range.clear();
    }
    let mut mapping_changed = source.path_changed || source.sheet_changed;
    if source.layout_changed
        && range.is_empty()
        && let Some(suggestion) = source.table_range()
    {
        range = suggestion.to_owned();
        mapping_changed = true;
    }
    mapping_changed |= range_field(ui, id, &source, "Data range", &mut range, Selection::Range);
    if let Some(suggestion) = source.table_range()
        && range != suggestion
        && ui.button(format!("Use table range {suggestion}")).clicked()
    {
        range = suggestion.to_owned();
        mapping_changed = true;
    }
    ui.small(if matches!(chart.kind, ChartType::Scatter | ChartType::Bubble) {
        "Use a point column and series headers with [X], [Y], and [Size] roles."
    } else {
        "Include the header row and the category column."
    });
    ui.collapsing("Optional link settings", |ui| {
        ui.small("Add IDs only if source labels may change. Add check cells to flag a changed reporting period or unit.");
        mapping_changed |= range_field(ui, id, &source, "Category IDs", &mut category_keys_range, Selection::Range);
        mapping_changed |= range_field(ui, id, &source, "Series IDs", &mut series_keys_range, Selection::Range);
        mapping_changed |= range_field(ui, id, &source, "Period check", &mut period_cell, Selection::Cell);
        mapping_changed |= range_field(ui, id, &source, "Unit check", &mut unit_cell, Selection::Cell);
    });
    let can_preview = source.ready && !range.trim().is_empty();
    ui.data_mut(|data| {
        data.insert_persisted(id.with("path"), path.clone());
        data.insert_persisted(id.with("sheet"), sheet.clone());
        data.insert_persisted(id.with("range"), range.clone());
        data.insert_persisted(id.with("period-cell"), period_cell.clone());
        data.insert_persisted(id.with("unit-cell"), unit_cell.clone());
        data.insert_persisted(id.with("category-keys-range"), category_keys_range.clone());
        data.insert_persisted(id.with("series-keys-range"), series_keys_range.clone());
    });
    if mapping_changed {
        clear_chart_previews(ui, id);
    }
    if ui.add_enabled(can_preview, egui::Button::new("Preview saved values")).clicked() {
        clear_chart_previews(ui, id);
        let chart_kind = chart_for_id(app, chart_id).map_or(ChartType::Column, |chart| chart.kind);
        match read_workbook_preview(
            &path,
            WorkbookCells {
                sheet: &sheet,
                range: &range,
                period_cell: &period_cell,
                unit_cell: &unit_cell,
                category_keys_range: &category_keys_range,
                series_keys_range: &series_keys_range,
            },
            chart_kind,
        ) {
            Ok(preview) => {
                ui.data_mut(|data| data.insert_temp(id.with("preview"), preview));
            }
            Err(error) => {
                ui.data_mut(|data| data.insert_temp(id.with("error"), error));
            }
        }
    }
    if let Some(error) = ui.data(|data| data.get_temp::<String>(id.with("error"))) {
        ui.colored_label(ui.visuals().error_fg_color, error);
    }
    if let Some(preview) = ui.data(|data| data.get_temp::<WorkbookPreview>(id.with("preview"))) {
        ui.label(format!("Preview: {} categories, {} series", preview.categories.len(), preview.series.len()));
        if let Some((_, chart)) = selected_chart(app) {
            for line in workbook_change_summary(&chart, &preview, existing_link.as_ref()) {
                ui.small(line);
            }
            if chart.kind == ChartType::BarMekko && preview.category_widths.is_none() {
                ui.colored_label(ui.visuals().warn_fg_color, "Bar Mekko requires a numeric Width column in the linked range.");
            }
        }
        if let Some(existing) = &existing_link {
            for key in ["reportingPeriod", "unit"] {
                let old = &existing["checks"][key]["value"];
                let new = &preview.link["checks"][key]["value"];
                if !old.is_null() && !new.is_null() && old != new {
                    ui.colored_label(ui.visuals().warn_fg_color, format!("{key} check changed: {old} → {new}. Review before applying."));
                }
            }
        }
        let can_apply = selected_chart(app).is_some_and(|(_, chart)| chart.kind != ChartType::BarMekko || preview.category_widths.is_some());
        if ui.add_enabled(can_apply, egui::Button::new("Apply to selected chart")).clicked() {
            clear_chart_previews(ui, id);
            apply_workbook_preview(app, chart_id, &preview);
        }
    }
    if let Some(preview) = ui.data(|data| data.get_temp::<WorkbookBatchPreview>(id.with("batch-preview"))) {
        show_workbook_batch_preview(app, ui, &preview);
    }
    if let Some(record) = selected_workbook_link(app, chart_id) {
        ui.separator();
        ui.label(format!(
            "Linked to {} · {}!{}",
            record["fileName"].as_str().unwrap_or("workbook"),
            record["sheet"].as_str().unwrap_or("?"),
            record["range"].as_str().unwrap_or("?")
        ));
        let history_count = record["refreshHistory"].as_array().map_or(0, Vec::len);
        ui.label(format!("Saved source revisions: {history_count}")).on_hover_text(record["revision"].as_str().unwrap_or_default());
        if let Some(attempt) = record.get("lastAttempt") {
            ui.label(format!(
                "Most recent attempt: {}{}",
                attempt["status"].as_str().unwrap_or("unknown"),
                attempt["reason"].as_str().map(|reason| format!(" · {reason}")).unwrap_or_default()
            ));
        }
        if ui.button("Refresh from linked workbook").clicked() {
            clear_chart_previews(ui, id);
            let stored_path = record["canonicalPath"].as_str().unwrap_or_default();
            let stored_sheet = record["sheet"].as_str().unwrap_or_default();
            let stored_range = record["range"].as_str().unwrap_or_default();
            let stored_period = record["checks"]["reportingPeriod"]["cell"].as_str().unwrap_or_default();
            let stored_unit = record["checks"]["unit"]["cell"].as_str().unwrap_or_default();
            let category_keys = record["categoryKeysRange"].as_str().unwrap_or_default();
            let series_keys = record["seriesKeysRange"].as_str().unwrap_or_default();
            let chart_kind = chart_for_id(app, chart_id).map_or(ChartType::Column, |chart| chart.kind);
            match read_workbook_preview(
                stored_path,
                WorkbookCells {
                    sheet: stored_sheet,
                    range: stored_range,
                    period_cell: stored_period,
                    unit_cell: stored_unit,
                    category_keys_range: category_keys,
                    series_keys_range: series_keys,
                },
                chart_kind,
            ) {
                Ok(preview) => apply_workbook_preview(app, chart_id, &preview),
                Err(error) => {
                    let _ = app.run("chart.linkAttempt", json!({"id": chart_id, "attempt": {"status": "failed", "reason": error}}));
                    ui.data_mut(|data| {
                        data.insert_temp(id.with("error"), format!("Refresh failed; the last successful chart output is unchanged. {error}"))
                    });
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Preview selected linked objects").clicked() {
                let selected_ids = selected_linked_object_ids(app);
                start_workbook_batch_preview(app, ui, &path, record["workbookIdentity"].as_str().unwrap_or_default(), Some(&selected_ids), id);
            }
            if ui.button("Preview all linked objects").clicked() {
                start_workbook_batch_preview(app, ui, &path, record["workbookIdentity"].as_str().unwrap_or_default(), None, id);
            }
        });
    }
}

fn selected_workbook_link(app: &SlideApp, chart_id: u32) -> Option<Value> {
    let active = app.session.active()?;
    let shape = active.doc.slides.iter().flat_map(|slide| &slide.shapes).find(|shape| shape.id.0 == chart_id)?;
    let (_, raw) = shape.tags.iter().find(|(name, _)| name == WORKBOOK_LINK_TAG)?;
    serde_json::from_str(raw).ok()
}

fn selected_text_shape(app: &SlideApp) -> Option<u32> {
    let active = app.session.active()?;
    if let Some(text_selection) = active.selection.text.as_ref()
        && !text_selection.notes
        && text_selection.is_range()
    {
        let shape = active.shape(text_selection.shape)?;
        if shape.text.is_some() && matches!(shape.kind, ShapeKind::Shape | ShapeKind::Connector { .. }) {
            return Some(shape.id.0);
        }
    }
    active.selection.shapes.iter().find_map(|id| {
        let shape = active.shape(*id)?;
        (shape.text.is_some() && matches!(shape.kind, ShapeKind::Shape | ShapeKind::Connector { .. })).then_some(id.0)
    })
}

fn selected_text_link(app: &SlideApp, shape_id: u32) -> Option<Value> {
    let active = app.session.active()?;
    let shape = active.doc.slides.iter().flat_map(|slide| &slide.shapes).find(|shape| shape.id.0 == shape_id)?;
    let (_, raw) = shape.tags.iter().find(|(name, _)| name == "thinkcraft.textLink.v1")?;
    serde_json::from_str(raw).ok()
}

fn link_text_field(app: &mut SlideApp, ui: &mut Ui, shape_id: u32) {
    let existing = selected_text_link(app, shape_id);
    let selected_text = app.session.active().and_then(|active| {
        let text_selection =
            active.selection.text.as_ref().filter(|selection| !selection.notes && selection.shape.0 == shape_id && selection.is_range())?;
        let shape = active.shape(text_selection.shape)?;
        let body = shape.text.as_ref()?;
        Some(deckcraft_model::edit::text_range(body, text_selection.anchor, text_selection.caret))
    });
    ui.label("Select text inside a text box, then bind that selection to a saved workbook cell.");
    if let Some(selected_text) = &selected_text {
        ui.small(format!("Selected text: {selected_text}"));
    }
    let id = ui.scope_id().with(("thinkcraft-text-link", app.session.active().map(|doc| doc.uid), shape_id));
    let binding =
        existing.as_ref().and_then(|record| record["bindings"].as_array()).and_then(|bindings| bindings.first()).map(|entry| &entry["binding"]);
    let mut path = ui.data_mut(|data| {
        data.get_persisted::<String>(id.with("path"))
            .or_else(|| binding.and_then(|entry| entry["canonicalPath"].as_str()).map(str::to_owned))
            .unwrap_or_default()
    });
    let mut sheet = ui.data_mut(|data| {
        data.get_persisted::<String>(id.with("sheet"))
            .or_else(|| binding.and_then(|entry| entry["sheet"].as_str()).map(str::to_owned))
            .unwrap_or_default()
    });
    let mut cell = ui.data_mut(|data| {
        data.get_persisted::<String>(id.with("cell"))
            .or_else(|| binding.and_then(|entry| entry["range"].as_str()).map(str::to_owned))
            .unwrap_or_default()
    });
    let source = source_fields(app, ui, id, &mut path, &mut sheet);
    if source.sheet_changed || source.path_changed {
        cell.clear();
    }
    let cell_changed = range_field(ui, id, &source, "Cell", &mut cell, Selection::Cell);
    if source.path_changed || source.sheet_changed || cell_changed {
        ui.data_mut(|data| {
            data.remove::<TextFieldPreview>(id.with("text-preview"));
            data.remove::<String>(id.with("text-error"));
        });
    }
    let can_preview = source.ready && !cell.trim().is_empty();
    ui.data_mut(|data| {
        data.insert_persisted(id.with("path"), path.clone());
        data.insert_persisted(id.with("sheet"), sheet.clone());
        data.insert_persisted(id.with("cell"), cell.clone());
    });
    if ui.add_enabled(can_preview, egui::Button::new("Preview workbook value")).clicked() {
        ui.data_mut(|data| {
            data.remove::<TextFieldPreview>(id.with("text-preview"));
            data.remove::<String>(id.with("text-error"));
        });
        match read_workbook_text_value(&path, &sheet, &cell) {
            Ok(preview) => ui.data_mut(|data| data.insert_temp(id.with("text-preview"), preview)),
            Err(error) => ui.data_mut(|data| data.insert_temp(id.with("text-error"), error)),
        };
    }
    if let Some(error) = ui.data(|data| data.get_temp::<String>(id.with("text-error"))) {
        ui.colored_label(ui.visuals().error_fg_color, error);
    }
    if let Some(preview) = ui.data(|data| data.get_temp::<TextFieldPreview>(id.with("text-preview"))) {
        ui.label(format!("Workbook value: {}", preview.value));
        if selected_text.is_none() {
            ui.label("Select a text range on the slide to bind this value.");
        } else if ui.button("Bind selected text").clicked() {
            let bindings_len = existing.as_ref().and_then(|record| record["bindings"].as_array()).map_or(0, Vec::len);
            let field_id = format!("tc-{shape_id}-{}", bindings_len + 1);
            if let Err(error) = app.run(
                "thinkcraft.textFieldBind",
                json!({
                    "id":shape_id,"fieldId":field_id,"value":preview.value,"binding":preview.link
                }),
            ) {
                ui.data_mut(|data| data.insert_temp(id.with("text-error"), error.to_string()));
            }
        }
    }
    if let Some(record) = selected_text_link(app, shape_id) {
        ui.separator();
        ui.label("Linked inline fields");
        let bindings = record["bindings"].as_array().cloned().unwrap_or_default();
        for binding in &bindings {
            let label = binding["binding"]["fileName"].as_str().unwrap_or("workbook");
            let location = format!("{}!{}", binding["binding"]["sheet"].as_str().unwrap_or("?"), binding["binding"]["range"].as_str().unwrap_or("?"));
            ui.small(format!("{} · {} · {}", binding["fieldId"].as_str().unwrap_or("field"), label, location));
            if binding["literalOverride"] == true {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("Literal text override retained; current source value: {}", binding["candidateValue"].as_str().unwrap_or("unknown")),
                );
                let field_id = binding["fieldId"].as_str().unwrap_or_default();
                if ui.button(format!("Reset {field_id} text to source")).clicked()
                    && let Err(error) = app.run("thinkcraft.textFieldReset", json!({"id":shape_id,"fieldId":field_id}))
                {
                    ui.data_mut(|data| data.insert_temp(id.with("text-error"), error.to_string()));
                }
            }
            if binding["needsReview"] == true {
                ui.colored_label(ui.visuals().warn_fg_color, "Field marker was removed; existing text is kept for repair.");
            }
        }
        if ui.button("Refresh linked text fields").clicked() {
            let mut updates = Vec::new();
            let mut error = None;
            for binding in &bindings {
                let field_id = binding["fieldId"].as_str().unwrap_or_default();
                let source = &binding["binding"];
                match read_workbook_text_value(
                    source["canonicalPath"].as_str().unwrap_or_default(),
                    source["sheet"].as_str().unwrap_or_default(),
                    source["range"].as_str().unwrap_or_default(),
                ) {
                    Ok(preview) => updates.push(json!({"fieldId":field_id,"value":preview.value,"link":preview.link})),
                    Err(reason) => {
                        error = Some(reason);
                        break;
                    }
                }
            }
            if let Some(reason) = error {
                let _ = app.run("chart.linkAttempt", json!({"id":shape_id,"attempt":{"status":"failed","reason":reason}}));
                ui.data_mut(|data| data.insert_temp(id.with("text-error"), format!("Refresh failed; linked text remains unchanged. {reason}")));
            } else if let Err(reason) = app.run("thinkcraft.textFieldRefresh", json!({"id":shape_id,"updates":updates})) {
                let message = reason.to_string();
                let _ = app.run("chart.linkAttempt", json!({"id":shape_id,"attempt":{"status":"failed","reason":message}}));
                ui.data_mut(|data| data.insert_temp(id.with("text-error"), format!("Refresh failed; linked text remains unchanged. {message}")));
            }
        }
        let workbook_identity = bindings.iter().find_map(|binding| binding["binding"]["workbookIdentity"].as_str()).map(str::to_owned);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Preview selected linked objects").clicked() {
                let selected_ids = selected_linked_object_ids(app);
                if let Some(identity) = workbook_identity.as_deref() {
                    start_workbook_batch_preview(app, ui, &path, identity, Some(&selected_ids), id);
                } else {
                    ui.data_mut(|data| data.insert_temp(id.with("text-error"), "Linked text has no workbook identity.".to_owned()));
                }
            }
            if ui.button("Preview all linked objects").clicked() {
                if let Some(identity) = workbook_identity.as_deref() {
                    start_workbook_batch_preview(app, ui, &path, identity, None, id);
                } else {
                    ui.data_mut(|data| data.insert_temp(id.with("text-error"), "Linked text has no workbook identity.".to_owned()));
                }
            }
        });
        if let Some(preview) = ui.data(|data| data.get_temp::<WorkbookBatchPreview>(id.with("batch-preview"))) {
            show_workbook_batch_preview(app, ui, &preview);
        }
    }
}

fn show_workbook_batch_preview(app: &mut SlideApp, ui: &mut Ui, preview: &WorkbookBatchPreview) {
    ui.separator();
    ui.label(format!("Batch preview: {} compatible charts, {} linked text objects", preview.entries.len(), preview.text_entries.len()));
    for (target_id, target_preview) in &preview.entries {
        let title = chart_title_for_id(app, *target_id).unwrap_or_else(|| format!("Chart {target_id}"));
        ui.small(format!(
            "{title}: {} categories · {} series · {}",
            target_preview.categories.len(),
            target_preview.series.len(),
            target_preview.link["revision"].as_str().unwrap_or("unknown")
        ));
        if let Some(chart) = chart_for_id(app, *target_id) {
            let old_link = selected_workbook_link(app, *target_id);
            for change in workbook_change_summary(&chart, target_preview, old_link.as_ref()) {
                ui.small(format!("  {change}"));
            }
        }
    }
    for (shape_id, fields) in &preview.text_entries {
        ui.small(format!("Text object {shape_id}: {} linked field(s) will refresh.", fields.len()));
        for field in fields {
            ui.small(format!("  {} → {}", field["fieldId"].as_str().unwrap_or("field"), field["value"].as_str().unwrap_or("")));
        }
    }
    for exception in &preview.exceptions {
        ui.colored_label(ui.visuals().error_fg_color, format!("Exception: {exception}"));
    }
    if preview.exceptions.is_empty()
        && (!preview.entries.is_empty() || !preview.text_entries.is_empty())
        && ui.button("Apply batch preview atomically").clicked()
    {
        apply_workbook_batch_preview(app, preview);
    }
}

fn read_workbook_text_value(path: &str, sheet: &str, cell: &str) -> Result<TextFieldPreview, String> {
    if path.trim().is_empty() || sheet.trim().is_empty() || cell.trim().is_empty() {
        return Err("Choose a workbook, worksheet, and single cell.".into());
    }
    let response = deckcraft_xlsx_source::read_xlsx_references(
        std::path::Path::new(path),
        &[json!({"requestId":"thinkcraft-text-field","sheet":sheet.trim(),"range":cell.trim()})],
        1,
    )
    .map_err(|error| error.to_string())?;
    text_field_preview_from_response(&response, sheet, cell)
}

fn text_field_preview_from_response(response: &Value, sheet: &str, cell: &str) -> Result<TextFieldPreview, String> {
    let source = response.get("source").cloned().ok_or("workbook reader omitted file provenance")?;
    let item = response.get("items").and_then(Value::as_array).and_then(|items| items.first()).ok_or("workbook reader returned no cell")?;
    let cells =
        item.get("snapshot").and_then(|snapshot| snapshot.get("cells")).and_then(Value::as_array).ok_or("workbook reader returned no cell data")?;
    if cells.len() != 1 || cells[0].as_array().is_none_or(|row| row.len() != 1) {
        return Err("Text binding reference must resolve to exactly one cell.".into());
    }
    let value = cell_text(&cells[0][0])?;
    let link = json!({
        "schemaVersion":1,"canonicalPath":source["canonicalPath"],"workbookIdentity":source["workbookIdentity"],
        "fileName":source["fileName"],"revision":source["revision"],"sheet":sheet.trim(),"range":cell.trim(),
        "ownership":{"values":"workbook","appearance":"deckcraft"}
    });
    Ok(TextFieldPreview { value, link })
}

fn apply_workbook_preview(app: &mut SlideApp, chart_id: u32, preview: &WorkbookPreview) {
    let link = workbook_link_with_history(app, chart_id, &preview.link);
    let mut update = json!({
        "id": chart_id,
        "categories": preview.categories,
        "series": preview.series,
        "offlinevizLink": link,
    });
    if chart_for_id(app, chart_id).is_some_and(|chart| matches!(chart.kind, ChartType::PercentMekko | ChartType::BarMekko)) {
        update["categoryWidths"] = json!(preview.category_widths.clone().unwrap_or_default());
    }
    if let Err(error) = app.run("chart.data", update) {
        let _ = app.run("chart.linkAttempt", json!({"id":chart_id,"attempt":{"status":"failed","reason":error}}));
    }
}

fn workbook_link_with_history(app: &SlideApp, chart_id: u32, source_link: &Value) -> Value {
    workbook_link_with_history_from(selected_workbook_link(app, chart_id), source_link)
}

fn workbook_link_with_history_from(existing: Option<Value>, source_link: &Value) -> Value {
    let mut link = source_link.clone();
    let mut history = existing.and_then(|record| record.get("refreshHistory").and_then(Value::as_array).cloned()).unwrap_or_default();
    let revision = link["revision"].as_str().unwrap_or_default().to_owned();
    let identity = link["workbookIdentity"].as_str().unwrap_or_default().to_owned();
    let same_revision = history
        .last()
        .is_some_and(|entry| entry["revision"].as_str() == Some(revision.as_str()) && entry["workbookIdentity"].as_str() == Some(identity.as_str()));
    if !same_revision {
        history.push(json!({"workbookIdentity":identity,"revision":revision}));
    }
    if history.len() > 10 {
        history.drain(0..history.len() - 10);
    }
    if let Some(record) = link.as_object_mut() {
        record.insert("refreshHistory".into(), Value::Array(history));
    }
    link
}

fn selected_linked_object_ids(app: &SlideApp) -> std::collections::BTreeSet<u32> {
    let Some(active) = app.session.active() else { return std::collections::BTreeSet::new() };
    let mut ids = active.selection.shapes.iter().map(|id| id.0).collect::<std::collections::BTreeSet<_>>();
    if let Some(text_selection) = active.selection.text.as_ref().filter(|selection| !selection.notes) {
        ids.insert(text_selection.shape.0);
    }
    ids
}

fn start_workbook_batch_preview(
    app: &mut SlideApp,
    ui: &mut Ui,
    replacement_path: &str,
    workbook_identity: &str,
    selected_ids: Option<&std::collections::BTreeSet<u32>>,
    ui_id: egui::Id,
) {
    match read_workbook_batch_preview(app, replacement_path, workbook_identity, selected_ids) {
        Ok(preview) => {
            if !preview.exceptions.is_empty() {
                record_failed_batch_attempt(app, &preview, &preview.exceptions.join("; "));
            }
            ui.data_mut(|data| {
                data.insert_temp(ui_id.with("batch-preview"), preview);
                data.remove::<String>(ui_id.with("error"));
            });
        }
        Err(error) => {
            if let Some(shape_id) = selected_ids.and_then(|ids| ids.iter().next()) {
                let _ = app.run("chart.linkAttempt", json!({"id": shape_id, "attempt": {"status": "failed", "reason": error}}));
            }
            ui.data_mut(|data| {
                data.insert_temp(ui_id.with("error"), format!("Batch preview failed; the last successful output is unchanged. {error}"))
            });
        }
    }
}

fn read_workbook_batch_preview(
    app: &SlideApp,
    replacement_path: &str,
    workbook_identity: &str,
    selected_ids: Option<&std::collections::BTreeSet<u32>>,
) -> Result<WorkbookBatchPreview, String> {
    let active = app.session.active().ok_or("No active presentation.")?;
    let mut entries = Vec::new();
    let mut text_entries = Vec::new();
    let mut exceptions = Vec::new();
    let mut target_ids = Vec::new();
    for slide in &active.doc.slides {
        for shape in &slide.shapes {
            if selected_ids.is_some_and(|ids| !ids.contains(&shape.id.0)) {
                continue;
            }
            let Some((_, raw_link)) = shape.tags.iter().find(|(name, _)| name == WORKBOOK_LINK_TAG) else { continue };
            let record: Value = match serde_json::from_str(raw_link) {
                Ok(record) => record,
                Err(error) => {
                    exceptions.push(format!("Chart {} has invalid workbook link metadata: {error}", shape.id.0));
                    continue;
                }
            };
            if record["workbookIdentity"].as_str().is_none_or(|identity| !identity.eq_ignore_ascii_case(workbook_identity)) {
                continue;
            }
            target_ids.push(shape.id.0);
            if !matches!(&shape.kind, ShapeKind::Chart(_)) {
                exceptions.push(format!("Object {} has workbook link metadata but is not a chart.", shape.id.0));
                continue;
            }
            let Some(sheet) = record["sheet"].as_str() else {
                exceptions.push(format!("Chart {} has no saved sheet mapping.", shape.id.0));
                continue;
            };
            let Some(range) = record["range"].as_str() else {
                exceptions.push(format!("Chart {} has no saved range mapping.", shape.id.0));
                continue;
            };
            let period = record["checks"]["reportingPeriod"]["cell"].as_str().unwrap_or_default();
            let unit = record["checks"]["unit"]["cell"].as_str().unwrap_or_default();
            let category_keys = record["categoryKeysRange"].as_str().unwrap_or_default();
            let series_keys = record["seriesKeysRange"].as_str().unwrap_or_default();
            let chart_kind = match &shape.kind {
                ShapeKind::Chart(chart) => chart.kind,
                _ => ChartType::Column,
            };
            match read_workbook_preview(
                replacement_path,
                WorkbookCells {
                    sheet,
                    range,
                    period_cell: period,
                    unit_cell: unit,
                    category_keys_range: category_keys,
                    series_keys_range: series_keys,
                },
                chart_kind,
            ) {
                Ok(preview)
                    if matches!(&shape.kind, ShapeKind::Chart(chart) if chart.kind == ChartType::BarMekko) && preview.category_widths.is_none() =>
                {
                    exceptions.push(format!("Chart {} ({sheet}!{range}): Bar Mekko requires a numeric Width column.", shape.id.0));
                }
                Ok(preview) => entries.push((shape.id.0, preview)),
                Err(error) => exceptions.push(format!("Chart {} ({sheet}!{range}): {error}", shape.id.0)),
            }
        }
    }
    for slide in &active.doc.slides {
        for shape in &slide.shapes {
            if selected_ids.is_some_and(|ids| !ids.contains(&shape.id.0)) {
                continue;
            }
            let Some((_, raw_link)) = shape.tags.iter().find(|(name, _)| name == "thinkcraft.textLink.v1") else { continue };
            let record: Value = match serde_json::from_str(raw_link) {
                Ok(record) => record,
                Err(error) => {
                    exceptions.push(format!("Text object {} has invalid workbook link metadata: {error}", shape.id.0));
                    continue;
                }
            };
            let Some(bindings) = record["bindings"].as_array() else {
                exceptions.push(format!("Text object {} has invalid field mappings.", shape.id.0));
                continue;
            };
            let mut matched = Vec::new();
            let mut updates = Vec::new();
            let mut failed = false;
            for binding in bindings {
                let source = &binding["binding"];
                if source["workbookIdentity"].as_str().is_none_or(|identity| !identity.eq_ignore_ascii_case(workbook_identity)) {
                    continue;
                }
                matched.push(());
                let field_id = binding["fieldId"].as_str().unwrap_or_default();
                let sheet_name = source["sheet"].as_str().unwrap_or_default();
                let cell = source["range"].as_str().unwrap_or_default();
                match read_workbook_text_value(replacement_path, sheet_name, cell) {
                    Ok(preview) => updates.push(json!({
                        "fieldId":field_id,"value":preview.value,
                        "link":workbook_link_with_history_from(Some(source.clone()), &preview.link)
                    })),
                    Err(error) => {
                        exceptions.push(format!("Text object {} field {} ({}!{}): {error}", shape.id.0, field_id, sheet_name, cell));
                        failed = true;
                    }
                }
            }
            if matched.is_empty() {
                continue;
            }
            if !target_ids.contains(&shape.id.0) {
                target_ids.push(shape.id.0);
            }
            if !failed {
                text_entries.push((shape.id.0, updates));
            }
        }
    }
    if entries.is_empty() && text_entries.is_empty() && exceptions.is_empty() {
        return Err("No chart or inline text bindings in this presentation use the selected workbook.".into());
    }
    Ok(WorkbookBatchPreview { entries, text_entries, exceptions, target_ids })
}

fn apply_workbook_batch_preview(app: &mut SlideApp, preview: &WorkbookBatchPreview) {
    let updates = preview
        .entries
        .iter()
        .map(|(chart_id, data)| {
            let mut update = json!({
                "id": chart_id,
                "categories": data.categories,
                "series": data.series,
                "offlinevizLink": workbook_link_with_history(app, *chart_id, &data.link),
            });
            if chart_for_id(app, *chart_id).is_some_and(|chart| matches!(chart.kind, ChartType::PercentMekko | ChartType::BarMekko)) {
                update["categoryWidths"] = json!(data.category_widths.clone().unwrap_or_default());
            }
            update
        })
        .collect::<Vec<_>>();
    let text_updates = preview
        .text_entries
        .iter()
        .map(|(shape_id, fields)| {
            let existing = selected_text_link(app, *shape_id);
            let updates = fields
                .iter()
                .map(|field| {
                    let mut update = field.clone();
                    let field_id = field["fieldId"].as_str().unwrap_or_default();
                    let old_link = existing
                        .as_ref()
                        .and_then(|record| record["bindings"].as_array())
                        .and_then(|bindings| bindings.iter().find(|binding| binding["fieldId"].as_str() == Some(field_id)))
                        .map(|binding| binding["binding"].clone());
                    if let Some(old_link) = old_link {
                        update["link"] = workbook_link_with_history_from(Some(old_link), &field["link"]);
                    }
                    update
                })
                .collect::<Vec<_>>();
            json!({"id":shape_id,"updates":updates})
        })
        .collect::<Vec<_>>();
    if let Err(error) = app.run("chart.dataBatch", json!({"updates": updates, "textUpdates": text_updates})) {
        let reason = error.to_string();
        for shape_id in &preview.target_ids {
            let _ = app.run("chart.linkAttempt", json!({"id": shape_id, "attempt": {"status": "failed", "reason": reason}}));
        }
    }
}

fn record_failed_batch_attempt(app: &mut SlideApp, preview: &WorkbookBatchPreview, reason: &str) {
    for chart_id in &preview.target_ids {
        let _ = app.run("chart.linkAttempt", json!({"id": chart_id, "attempt": {"status": "failed", "reason": reason}}));
    }
}

fn chart_title_for_id(app: &SlideApp, chart_id: u32) -> Option<String> {
    let chart = chart_for_id(app, chart_id)?;
    chart.title
}

fn chart_for_id(app: &SlideApp, chart_id: u32) -> Option<deckcraft_model::Chart> {
    let active = app.session.active()?;
    let shape = active.doc.slides.iter().flat_map(|slide| &slide.shapes).find(|shape| shape.id.0 == chart_id)?;
    match &shape.kind {
        ShapeKind::Chart(chart) => Some((**chart).clone()),
        _ => None,
    }
}

fn workbook_change_summary(chart: &deckcraft_model::Chart, preview: &WorkbookPreview, old_link: Option<&Value>) -> Vec<String> {
    let old_series_names = chart.series.iter().map(|series| series.name.clone()).collect::<Vec<_>>();
    let new_series_names = preview
        .series
        .iter()
        .enumerate()
        .map(|(index, series)| series.get("name").and_then(Value::as_str).map(str::to_owned).unwrap_or_else(|| format!("Series {}", index + 1)))
        .collect::<Vec<_>>();
    let old_category_keys = old_link.map(|link| read_stored_keys(link, "categoryKeys")).unwrap_or_default();
    let old_series_keys = old_link.map(|link| read_stored_keys(link, "seriesKeys")).unwrap_or_default();
    let category_matches = match_labels_or_ids(&chart.categories, &preview.categories, &old_category_keys, &preview.category_keys);
    let series_matches = match_labels_or_ids(&old_series_names, &new_series_names, &old_series_keys, &preview.series_keys);
    let mut summary = vec![if category_matches.used_positions || series_matches.used_positions {
        "Duplicate labels found; those rows or series are compared by position.".to_owned()
    } else if !old_category_keys.is_empty() || !old_series_keys.is_empty() {
        "Stable IDs are used where both workbooks provide complete matching ID ranges; otherwise unique labels are used.".to_owned()
    } else {
        "Rows and series are matched by unique category and series labels.".to_owned()
    }];
    summary.push(if category_matches.used_positions {
        format!(
            "Categories by position: {} label(s) changed, {} added, {} removed.",
            category_matches.position_changes, category_matches.added, category_matches.removed
        )
    } else {
        format!("Categories: {} added, {} removed, {} moved.", category_matches.added, category_matches.removed, category_matches.moved)
    });
    summary.push(if series_matches.used_positions {
        format!(
            "Series by position: {} label(s) changed, {} added, {} removed.",
            series_matches.position_changes, series_matches.added, series_matches.removed
        )
    } else {
        format!("Series: {} added, {} removed, {} moved.", series_matches.added, series_matches.removed, series_matches.moved)
    });
    let category_renames = category_matches.pairs.iter().filter(|(old, new)| chart.categories.get(*old) != preview.categories.get(*new)).count();
    let series_renames = series_matches.pairs.iter().filter(|(old, new)| old_series_names.get(*old) != new_series_names.get(*new)).count();
    if category_renames > 0 {
        summary.push(format!("{category_renames} matched category label(s) changed; stable IDs preserve their identity."));
    }
    if series_renames > 0 {
        summary.push(format!("{series_renames} matched series name(s) changed; stable IDs preserve their identity."));
    }
    let mut value_changes = 0;
    let mut coordinate_changes = 0;
    let mut examples = Vec::new();
    let mut width_changes = 0;
    if matches!(chart.kind, ChartType::PercentMekko | ChartType::BarMekko) {
        for (old_category, new_category) in &category_matches.pairs {
            let old_width = chart.category_widths.get(*old_category).copied().or_else(|| {
                if chart.kind != ChartType::PercentMekko {
                    return None;
                }
                let mut total = 0.0;
                for series in &chart.series {
                    total += series.values.get(*old_category).copied().flatten()?;
                }
                Some(total)
            });
            let new_width = preview.category_widths.as_ref().and_then(|widths| widths.get(*new_category).and_then(Value::as_f64)).or_else(|| {
                if chart.kind != ChartType::PercentMekko {
                    return None;
                }
                let mut total = 0.0;
                for series in &preview.series {
                    total += series.get("values").and_then(Value::as_array)?.get(*new_category)?.as_f64()?;
                }
                Some(total)
            });
            if old_width != new_width {
                width_changes += 1;
                if examples.len() < 20 {
                    let category = preview.categories.get(*new_category).map(String::as_str).unwrap_or("(missing category)");
                    examples.push(format!(
                        "Width · {category}: {} → {}",
                        old_width.map_or_else(|| "blank".into(), |value| value.to_string()),
                        new_width.map_or_else(|| "missing".into(), |value| value.to_string())
                    ));
                }
            }
        }
        summary.push(format!("{width_changes} matched category width(s) change."));
        if preview.category_widths.is_none() && chart.kind == ChartType::PercentMekko {
            summary.push("No Width column is mapped; category totals determine horizontal widths.".into());
        }
    }
    for (old_series_index, new_series_index) in &series_matches.pairs {
        let Some(old) = chart.series.get(*old_series_index) else { continue };
        let Some(next_series) = preview.series.get(*new_series_index) else { continue };
        let next_values = next_series.get("values").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        for (old_point, new_point) in &category_matches.pairs {
            let old_value = old.values.get(*old_point).copied().flatten();
            let new_value = next_values.get(*new_point).and_then(Value::as_f64);
            if old_value != new_value {
                value_changes += 1;
                if examples.len() < 20 {
                    let series_name = next_series.get("name").and_then(Value::as_str).unwrap_or("Series");
                    let old_category = chart.categories.get(*old_point).map(String::as_str).unwrap_or("(missing category)");
                    let new_category = preview.categories.get(*new_point).map(String::as_str).unwrap_or("(missing category)");
                    let category_id = preview.category_keys.get(*new_point).map(|key| format!(" [{key}]")).unwrap_or_default();
                    let series_id = preview.series_keys.get(*new_series_index).map(|key| format!(" [{key}]")).unwrap_or_default();
                    examples.push(format!(
                        "{series_name}{series_id} · {new_category}{category_id} (was {old_category}): {} → {}",
                        old_value.map_or_else(|| "blank".into(), |value| value.to_string()),
                        new_value.map_or_else(|| "blank".into(), |value| value.to_string())
                    ));
                }
            }
        }
        if matches!(chart.kind, ChartType::Scatter | ChartType::Bubble) {
            for (role, old_values, field) in [("X", old.x_values.as_slice(), "xValues"), ("Size", old.sizes.as_slice(), "sizes")] {
                let Some(next_values) = next_series.get(field).and_then(Value::as_array) else { continue };
                for (old_point, new_point) in &category_matches.pairs {
                    let old_value = old_values.get(*old_point).copied().flatten();
                    let new_value = next_values.get(*new_point).and_then(Value::as_f64);
                    if old_value != new_value {
                        coordinate_changes += 1;
                        if examples.len() < 20 {
                            let series_name = next_series.get("name").and_then(Value::as_str).unwrap_or("Series");
                            let category = preview.categories.get(*new_point).map(String::as_str).unwrap_or("(missing point)");
                            examples.push(format!(
                                "{role} · {series_name} · {category}: {} → {}",
                                old_value.map_or_else(|| "blank".into(), |value| value.to_string()),
                                new_value.map_or_else(|| "blank".into(), |value| value.to_string())
                            ));
                        }
                    }
                }
            }
        }
    }
    summary.push(format!("{value_changes} matched value(s) change."));
    if coordinate_changes > 0 {
        summary.push(format!("{coordinate_changes} matched X/Size role value(s) change."));
    }
    let total_changes = value_changes + coordinate_changes + width_changes;
    if total_changes > examples.len() {
        summary.push(format!("{} additional changed item(s) omitted from the detail list (20 shown at most).", total_changes - examples.len()));
    }
    summary.extend(examples);
    summary
}

fn read_stored_keys(link: &Value, field: &str) -> Vec<String> {
    link[field].as_array().map(|values| values.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default()
}

struct LabelMatches {
    pairs: Vec<(usize, usize)>,
    added: usize,
    removed: usize,
    moved: usize,
    position_changes: usize,
    used_positions: bool,
}

fn match_labels(old: &[String], new: &[String]) -> LabelMatches {
    let old_positions = unique_label_positions(old);
    let new_positions = unique_label_positions(new);
    if let (Some(_), Some(new_positions)) = (old_positions, new_positions) {
        let pairs = old
            .iter()
            .enumerate()
            .filter_map(|(old_index, label)| new_positions.get(label.as_str()).map(|new_index| (old_index, *new_index)))
            .collect::<Vec<_>>();
        let moved = pairs.iter().filter(|(old_index, new_index)| old_index != new_index).count();
        return LabelMatches {
            added: new.len().saturating_sub(pairs.len()),
            removed: old.len().saturating_sub(pairs.len()),
            pairs,
            moved,
            position_changes: 0,
            used_positions: false,
        };
    }

    let matched = old.len().min(new.len());
    LabelMatches {
        pairs: (0..matched).map(|index| (index, index)).collect(),
        added: new.len().saturating_sub(matched),
        removed: old.len().saturating_sub(matched),
        moved: 0,
        position_changes: old.iter().take(matched).zip(new).filter(|(old, new)| old != new).count(),
        used_positions: true,
    }
}

fn match_labels_or_ids(old: &[String], new: &[String], old_ids: &[String], new_ids: &[String]) -> LabelMatches {
    if old_ids.len() == old.len()
        && new_ids.len() == new.len()
        && !old_ids.is_empty()
        && let (Some(old_positions), Some(new_positions)) = (unique_label_positions(old_ids), unique_label_positions(new_ids))
    {
        let pairs = old_ids
            .iter()
            .enumerate()
            .filter_map(|(old_index, id)| new_positions.get(id.as_str()).map(|new_index| (old_index, *new_index)))
            .collect::<Vec<_>>();
        let moved = pairs.iter().filter(|(old_index, new_index)| old_index != new_index).count();
        let _ = old_positions;
        return LabelMatches {
            added: new.len().saturating_sub(pairs.len()),
            removed: old.len().saturating_sub(pairs.len()),
            pairs,
            moved,
            position_changes: 0,
            used_positions: false,
        };
    }
    match_labels(old, new)
}

fn unique_label_positions(labels: &[String]) -> Option<std::collections::HashMap<&str, usize>> {
    let mut positions = std::collections::HashMap::with_capacity(labels.len());
    for (index, label) in labels.iter().enumerate() {
        if positions.insert(label.as_str(), index).is_some() {
            return None;
        }
    }
    Some(positions)
}

/// Where a linked chart's data sits in its workbook: the sheet and data range, and the optional
/// cells and ranges holding the reporting period, the unit, and the category and series keys (an
/// empty string when there is none).
#[derive(Clone, Copy)]
struct WorkbookCells<'a> {
    sheet: &'a str,
    range: &'a str,
    period_cell: &'a str,
    unit_cell: &'a str,
    category_keys_range: &'a str,
    series_keys_range: &'a str,
}

fn read_workbook_preview(path: &str, cells: WorkbookCells<'_>, chart_kind: ChartType) -> Result<WorkbookPreview, String> {
    let WorkbookCells { sheet, range, period_cell, unit_cell, category_keys_range, series_keys_range } = cells;
    if path.trim().is_empty() || sheet.trim().is_empty() || range.trim().is_empty() {
        return Err("Choose a workbook and enter its sheet name and cell range.".into());
    }
    let mut references = vec![json!({"requestId":"thinkcraft-chart","sheet":sheet.trim(),"range":range.trim()})];
    if !period_cell.trim().is_empty() {
        references.push(json!({"requestId":"reporting-period","sheet":sheet.trim(),"range":period_cell.trim()}));
    }
    if !unit_cell.trim().is_empty() {
        references.push(json!({"requestId":"unit","sheet":sheet.trim(),"range":unit_cell.trim()}));
    }
    if !category_keys_range.trim().is_empty() {
        references.push(json!({"requestId":"category-keys","sheet":sheet.trim(),"range":category_keys_range.trim()}));
    }
    if !series_keys_range.trim().is_empty() {
        references.push(json!({"requestId":"series-keys","sheet":sheet.trim(),"range":series_keys_range.trim()}));
    }
    let response = deckcraft_xlsx_source::read_xlsx_references(std::path::Path::new(path), &references, MAX_WORKBOOK_LINK_CELLS)
        .map_err(|error| error.to_string())?;
    workbook_preview_from_response_for_kind(&response, cells, chart_kind)
}

#[cfg(test)]
fn workbook_preview_from_response(
    response: &Value,
    sheet: &str,
    range: &str,
    period_cell: &str,
    unit_cell: &str,
    category_keys_range: &str,
    series_keys_range: &str,
) -> Result<WorkbookPreview, String> {
    workbook_preview_from_response_for_kind(
        response,
        WorkbookCells { sheet, range, period_cell, unit_cell, category_keys_range, series_keys_range },
        ChartType::Column,
    )
}

#[cfg(test)]
fn workbook_preview_from_response_with_width(response: &Value, cells: WorkbookCells<'_>, map_width: bool) -> Result<WorkbookPreview, String> {
    workbook_preview_from_response_for_kind(response, cells, if map_width { ChartType::BarMekko } else { ChartType::Column })
}

fn workbook_preview_from_response_for_kind(response: &Value, cells: WorkbookCells<'_>, chart_kind: ChartType) -> Result<WorkbookPreview, String> {
    let WorkbookCells { sheet, range, period_cell, unit_cell, category_keys_range, series_keys_range } = cells;
    if matches!(chart_kind, ChartType::Scatter | ChartType::Bubble) {
        return workbook_preview_xy_from_response(response, cells, chart_kind);
    }
    let source = response.get("source").cloned().ok_or("workbook reader omitted file provenance")?;
    let item = response.get("items").and_then(Value::as_array).and_then(|items| items.first()).ok_or("workbook reader returned no range")?;
    let cells =
        item.get("snapshot").and_then(|snapshot| snapshot.get("cells")).and_then(Value::as_array).ok_or("workbook reader returned no cells")?;
    let header = cells.first().and_then(Value::as_array).ok_or("range is empty")?;
    let map_width = matches!(chart_kind, ChartType::PercentMekko | ChartType::BarMekko);
    if cells.len() < 2 {
        return Err("Range needs at least one category row after its header.".into());
    }
    if header.len() < 2 {
        return Err("Range needs a category column and at least one series column.".into());
    }
    let headers = header.iter().skip(1).map(cell_text).collect::<Result<Vec<_>, _>>()?;
    let width_columns = if map_width {
        headers.iter().enumerate().filter(|(_, name)| name.trim().eq_ignore_ascii_case("width")).map(|(index, _)| index).collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    if width_columns.len() > 1 {
        return Err("Workbook range has more than one Width column.".into());
    }
    let width_column = width_columns.first().copied();
    let series_columns = (0..headers.len()).filter(|index| Some(*index) != width_column).collect::<Vec<_>>();
    if series_columns.is_empty() {
        return Err("Workbook range needs at least one series column in addition to Width.".into());
    }
    let mut categories = Vec::with_capacity(cells.len().saturating_sub(1));
    let mut values = vec![Vec::<Value>::with_capacity(cells.len().saturating_sub(1)); series_columns.len()];
    let mut category_widths = width_column.map(|_| Vec::<Value>::with_capacity(cells.len().saturating_sub(1)));
    for (row_index, row) in cells.iter().enumerate().skip(1) {
        let row = row.as_array().ok_or_else(|| format!("Row {} is malformed.", row_index + 1))?;
        if row.len() != header.len() {
            return Err(format!("Row {} has an unexpected number of cells.", row_index + 1));
        }
        let category = cell_text(row.first().ok_or("category cell is missing")?)?;
        if category.trim().is_empty() {
            return Err(format!("Row {} has no category label.", row_index + 1));
        }
        categories.push(category);
        for (column, cell) in row.iter().skip(1).enumerate() {
            let raw = cell.get("value").cloned().unwrap_or(Value::Null);
            if Some(column) == width_column {
                let width = raw
                    .as_f64()
                    .filter(|width| width.is_finite() && *width > 0.0)
                    .ok_or_else(|| format!("Row {}, Width must contain a finite positive number.", row_index + 1))?;
                if let Some(widths) = category_widths.as_mut() {
                    widths.push(json!(width));
                }
                continue;
            }
            if !raw.is_null() && raw.as_f64().is_none() {
                return Err(format!("Row {}, series {} must contain only numbers or blanks.", row_index + 1, column + 1));
            }
            if let Some(series_index) = series_columns.iter().position(|series_column| *series_column == column)
                && let Some(series_values) = values.get_mut(series_index)
            {
                series_values.push(raw);
            }
        }
    }
    let series = series_columns
        .iter()
        .enumerate()
        .map(|(index, column)| {
            let name = headers.get(*column).cloned().unwrap_or_default();
            json!({
                "name": if name.trim().is_empty() { format!("Series {}", index + 1) } else { name },
                "values": values.get(index).cloned().unwrap_or_default(),
            })
        })
        .collect::<Vec<_>>();
    let category_keys = read_key_vector(response, "category-keys", categories.len(), category_keys_range)?;
    let series_keys = read_key_vector(response, "series-keys", series.len(), series_keys_range)?;
    let checks = json!({
        "reportingPeriod": read_check_value(response, "reporting-period", period_cell)?,
        "unit": read_check_value(response, "unit", unit_cell)?
    });
    let link = json!({
        "schemaVersion": 1,
        "canonicalPath": source["canonicalPath"],
        "workbookIdentity": source["workbookIdentity"],
        "fileName": source["fileName"],
        "revision": source["revision"],
        "sheet": sheet.trim(),
        "range": range.trim(),
        "categoryKeysRange": category_keys_range.trim(),
        "seriesKeysRange": series_keys_range.trim(),
        "widthColumn": width_column,
        "categoryKeys": category_keys,
        "seriesKeys": series_keys,
        "checks": checks,
        "ownership": {"values": "workbook", "appearance": "deckcraft"},
    });
    Ok(WorkbookPreview { categories, series, category_widths, category_keys, series_keys, link })
}

#[derive(Clone, Debug)]
struct XyColumns {
    name: String,
    x: usize,
    y: usize,
    size: Option<usize>,
}

fn parse_xy_columns(headers: &[String], require_size: bool) -> Result<Vec<XyColumns>, String> {
    let mut columns = Vec::<XyColumns>::new();
    for (column, label) in headers.iter().enumerate() {
        let label = label.trim();
        let (name, role) = [("[X]", 0), ("[Y]", 1), ("[Size]", 2)]
            .into_iter()
            .find_map(|(suffix, role)| {
                label
                    .get(..label.len().saturating_sub(suffix.len()))
                    .filter(|_| label.get(label.len().saturating_sub(suffix.len())..).is_some_and(|tail| tail.eq_ignore_ascii_case(suffix)))
                    .map(|name| (name.trim(), role))
            })
            .ok_or_else(|| format!("Column {} must end in [X], [Y], or [Size].", column + 2))?;
        if name.is_empty() {
            return Err(format!("Column {} needs a series name before its role.", column + 2));
        }
        let index = columns.iter().position(|current| current.name.eq_ignore_ascii_case(name)).unwrap_or_else(|| {
            columns.push(XyColumns { name: name.to_owned(), x: usize::MAX, y: usize::MAX, size: None });
            columns.len() - 1
        });
        let current = &mut columns[index];
        let slot = match role {
            0 => &mut current.x,
            1 => &mut current.y,
            _ => {
                if current.size.replace(column).is_some() {
                    return Err(format!("Series {} maps Size more than once.", current.name));
                }
                continue;
            }
        };
        if *slot != usize::MAX {
            return Err(format!("Series {} maps the same coordinate role more than once.", current.name));
        }
        *slot = column;
    }
    if columns.is_empty() {
        return Err("Map at least one series with [X] and [Y] columns.".into());
    }
    for column in &columns {
        if column.x == usize::MAX || column.y == usize::MAX {
            return Err(format!("Series {} needs one [X] and one [Y] column.", column.name));
        }
        if require_size && column.size.is_none() {
            return Err(format!("Bubble series {} needs one [Size] column.", column.name));
        }
    }
    Ok(columns)
}

fn workbook_preview_xy_from_response(response: &Value, cells: WorkbookCells<'_>, chart_kind: ChartType) -> Result<WorkbookPreview, String> {
    let WorkbookCells { sheet, range, period_cell, unit_cell, category_keys_range, series_keys_range } = cells;
    let source = response.get("source").cloned().ok_or("workbook reader omitted file provenance")?;
    let item = response.get("items").and_then(Value::as_array).and_then(|items| items.first()).ok_or("workbook reader returned no range")?;
    let cells =
        item.get("snapshot").and_then(|snapshot| snapshot.get("cells")).and_then(Value::as_array).ok_or("workbook reader returned no cells")?;
    let header = cells.first().and_then(Value::as_array).ok_or("range is empty")?;
    if cells.len() < 2 {
        return Err("Range needs at least one point row after its header.".into());
    }
    if header.len() < 3 {
        return Err("Range needs a Point column and explicit X/Y role columns.".into());
    }
    let headers = header.iter().skip(1).map(cell_text).collect::<Result<Vec<_>, _>>()?;
    let columns = parse_xy_columns(&headers, chart_kind == ChartType::Bubble)?;
    let mut categories = Vec::with_capacity(cells.len() - 1);
    let mut series = columns
        .iter()
        .map(|column| {
            let mut value = json!({"name":column.name,"xValues":[],"values":[]});
            if column.size.is_some() {
                value["sizes"] = json!([]);
            }
            value
        })
        .collect::<Vec<_>>();
    for (row_index, row) in cells.iter().enumerate().skip(1) {
        let row = row.as_array().ok_or_else(|| format!("Row {} is malformed.", row_index + 1))?;
        if row.len() != header.len() {
            return Err(format!("Row {} has an unexpected number of cells.", row_index + 1));
        }
        let point = cell_text(row.first().ok_or("point cell is missing")?)?;
        categories.push(if point.trim().is_empty() { format!("Point {row_index}") } else { point });
        for (series_index, column) in columns.iter().enumerate() {
            for (field, role_column) in [("xValues", Some(column.x)), ("values", Some(column.y)), ("sizes", column.size)] {
                let Some(role_column) = role_column else { continue };
                let raw = row.get(role_column + 1).and_then(|cell| cell.get("value")).cloned().unwrap_or(Value::Null);
                if let Some(value) = raw.as_f64() {
                    if !value.is_finite() {
                        return Err(format!("Row {}, column {} must be finite.", row_index + 1, role_column + 2));
                    }
                    if field == "sizes" && value < 0.0 {
                        return Err(format!("Row {}, column {} must have a nonnegative bubble size.", row_index + 1, role_column + 2));
                    }
                } else if !raw.is_null() {
                    return Err(format!("Row {}, column {} must contain a number or blank.", row_index + 1, role_column + 2));
                }
                series[series_index][field].as_array_mut().ok_or("the parser lost a series value list")?.push(raw);
            }
        }
    }
    let category_keys = read_key_vector(response, "category-keys", categories.len(), category_keys_range)?;
    let series_keys = read_key_vector(response, "series-keys", series.len(), series_keys_range)?;
    let checks = json!({
        "reportingPeriod": read_check_value(response, "reporting-period", period_cell)?,
        "unit": read_check_value(response, "unit", unit_cell)?
    });
    let xy_role_columns = columns
        .iter()
        .map(|column| json!({"series":column.name,"xColumn":column.x + 1,"yColumn":column.y + 1,"sizeColumn":column.size.map(|value| value + 1)}))
        .collect::<Vec<_>>();
    let link = json!({
        "schemaVersion": 1,
        "canonicalPath": source["canonicalPath"],
        "workbookIdentity": source["workbookIdentity"],
        "fileName": source["fileName"],
        "revision": source["revision"],
        "sheet": sheet.trim(),
        "range": range.trim(),
        "categoryKeysRange": category_keys_range.trim(),
        "seriesKeysRange": series_keys_range.trim(),
        "xyRoleColumns": xy_role_columns,
        "categoryKeys": category_keys,
        "seriesKeys": series_keys,
        "checks": checks,
        "ownership": {"values": "workbook", "appearance": "deckcraft"},
    });
    Ok(WorkbookPreview { categories, series, category_widths: None, category_keys, series_keys, link })
}

fn read_key_vector(response: &Value, request_id: &str, expected: usize, range: &str) -> Result<Vec<String>, String> {
    if range.trim().is_empty() {
        return Ok(Vec::new());
    }
    let item = response
        .get("items")
        .and_then(Value::as_array)
        .and_then(|items| items.iter().find(|item| item.get("requestId").and_then(Value::as_str) == Some(request_id)))
        .ok_or_else(|| format!("Workbook reader omitted the {request_id} range."))?;
    let cells = item.get("snapshot").and_then(|snapshot| snapshot.get("cells")).and_then(Value::as_array).ok_or("key range returned no cells")?;
    let flat = if cells.iter().all(Value::is_array) {
        let rows = cells.iter().map(|row| row.as_array().map(Vec::as_slice).unwrap_or_default()).collect::<Vec<_>>();
        let width = rows.first().map_or(0, |row| row.len());
        if rows.iter().any(|row| row.len() != width) || (width != 1 && rows.len() != 1) {
            return Err(format!("{request_id} must be a single row or column."));
        }
        rows.into_iter().flatten().cloned().collect::<Vec<_>>()
    } else {
        return Err(format!("{request_id} range is malformed."));
    };
    if flat.len() != expected {
        return Err(format!("{request_id} has {} IDs; expected {expected} to match the mapped data.", flat.len()));
    }
    let keys = flat.iter().map(cell_text).collect::<Result<Vec<_>, _>>()?;
    if keys.iter().any(|key| key.trim().is_empty()) {
        return Err(format!("{request_id} contains a blank ID."));
    }
    if unique_label_positions(&keys).is_none() {
        return Err(format!("{request_id} contains duplicate IDs."));
    }
    Ok(keys)
}

fn read_check_value(response: &Value, request_id: &str, cell: &str) -> Result<Value, String> {
    if cell.trim().is_empty() {
        return Ok(Value::Null);
    }
    let item = response
        .get("items")
        .and_then(Value::as_array)
        .and_then(|items| items.iter().find(|item| item["requestId"].as_str() == Some(request_id)))
        .ok_or_else(|| format!("Workbook reader omitted the {request_id} check cell."))?;
    let cells = item.get("snapshot").and_then(|snapshot| snapshot.get("cells")).and_then(Value::as_array).ok_or("check cell has no snapshot")?;
    if cells.len() != 1 || cells.first().and_then(Value::as_array).is_none_or(|row| row.len() != 1) {
        return Err(format!("The {request_id} check must reference exactly one cell."));
    }
    let value = cells.first().and_then(Value::as_array).and_then(|row| row.first()).cloned().unwrap_or(Value::Null);
    Ok(json!({"cell":cell.trim(),"kind":value["kind"],"value":value["value"]}))
}

fn cell_text(cell: &Value) -> Result<String, String> {
    match cell.get("kind").and_then(Value::as_str) {
        Some("text") => Ok(cell.get("value").and_then(Value::as_str).unwrap_or_default().to_owned()),
        Some("number") => Ok(cell.get("value").map_or_else(String::new, Value::to_string)),
        Some("boolean") => Ok(cell.get("value").map_or_else(String::new, Value::to_string)),
        None => Ok(String::new()),
        Some(kind) => Err(format!("Unsupported workbook cell kind: {kind}.")),
    }
}

fn chart_as_tsv(chart: &deckcraft_model::Chart) -> String {
    if matches!(chart.kind, ChartType::Scatter | ChartType::Bubble) {
        let mut rows = vec![
            std::iter::once("Point".to_owned())
                .chain(chart.series.iter().flat_map(|series| {
                    let mut columns = vec![format!("{} [X]", series.name), format!("{} [Y]", series.name)];
                    if chart.kind == ChartType::Bubble || series.sizes.len() == chart.categories.len() {
                        columns.push(format!("{} [Size]", series.name));
                    }
                    columns
                }))
                .collect::<Vec<_>>()
                .join("\t"),
        ];
        for (index, point) in chart.categories.iter().enumerate() {
            let mut row = vec![point.clone()];
            for series in &chart.series {
                row.push(series.x_values.get(index).and_then(|value| *value).map_or_else(String::new, |value| value.to_string()));
                row.push(series.values.get(index).and_then(|value| *value).map_or_else(String::new, |value| value.to_string()));
                if chart.kind == ChartType::Bubble || series.sizes.len() == chart.categories.len() {
                    row.push(series.sizes.get(index).and_then(|value| *value).map_or_else(String::new, |value| value.to_string()));
                }
            }
            rows.push(row.join("\t"));
        }
        return rows.join("\n");
    }
    let mut rows = Vec::with_capacity(chart.categories.len() + 1);
    let mut header = vec![String::new()];
    header.extend(chart.series.iter().map(|s| s.name.clone()));
    let include_widths = matches!(chart.kind, ChartType::PercentMekko | ChartType::BarMekko) && chart.category_widths.len() == chart.categories.len();
    if include_widths {
        header.push("Width".into());
    }
    rows.push(header.join("\t"));
    for (index, category) in chart.categories.iter().enumerate() {
        let mut row = vec![category.clone()];
        row.extend(chart.series.iter().map(|s| s.values.get(index).and_then(|v| *v).map_or_else(String::new, |v| v.to_string())));
        if include_widths {
            row.push(chart.category_widths.get(index).map_or_else(String::new, ToString::to_string));
        }
        rows.push(row.join("\t"));
    }
    rows.join("\n")
}

#[cfg(test)]
fn parse_tsv(text: &str) -> Result<(Vec<String>, Vec<Value>), String> {
    let (categories, series, _) = parse_tsv_with_width(text, false)?;
    Ok((categories, series))
}

fn parse_xy_tsv(text: &str, require_size: bool) -> Result<(Vec<String>, Vec<Value>, Option<Vec<Value>>), String> {
    if text.len() > MAX_PASTED_BYTES {
        return Err("Pasted data exceeds the 1 MiB limit.".into());
    }
    let rows = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.trim_end_matches('\r').split('\t').collect::<Vec<_>>())
        .collect::<Vec<_>>();
    let Some(header) = rows.first() else { return Err("Enter a header row and at least one point.".into()) };
    if header.len() < 3 {
        return Err("Add a Point column and at least one series with explicit [X] and [Y] columns.".into());
    }
    if header.len() > MAX_PASTED_COLUMNS {
        return Err(format!("Pasted data exceeds the {MAX_PASTED_COLUMNS}-column limit."));
    }
    if rows.len() < 2 {
        return Err("Enter at least one point row.".into());
    }
    if rows.len() > MAX_PASTED_ROWS + 1 || rows.len().checked_mul(header.len()).is_none_or(|cells| cells > MAX_PASTED_CELLS) {
        return Err("Pasted data exceeds the row or cell limit.".into());
    }
    #[derive(Default)]
    struct Roles {
        x: Option<usize>,
        y: Option<usize>,
        size: Option<usize>,
    }
    let mut names = Vec::<String>::new();
    let mut roles = Vec::<Roles>::new();
    for (column, label) in header.iter().enumerate().skip(1) {
        let label = label.trim();
        let (name, role) = [("[X]", 0), ("[Y]", 1), ("[Size]", 2)]
            .into_iter()
            .find_map(|(suffix, role)| {
                label.get(..label.len().saturating_sub(suffix.len())).filter(|_| label.ends_with(suffix)).map(|name| (name.trim(), role))
            })
            .ok_or_else(|| format!("Column {} must end in [X], [Y], or [Size].", column + 1))?;
        if name.is_empty() {
            return Err(format!("Column {} needs a series name before its role.", column + 1));
        }
        let index = names.iter().position(|existing| existing == name).unwrap_or_else(|| {
            names.push(name.to_owned());
            roles.push(Roles::default());
            names.len() - 1
        });
        let target = match role {
            0 => &mut roles[index].x,
            1 => &mut roles[index].y,
            _ => &mut roles[index].size,
        };
        if target.replace(column).is_some() {
            return Err(format!("Series {name} maps the same role more than once."));
        }
    }
    if names.is_empty() {
        return Err("Map at least one series with [X] and [Y] columns.".into());
    }
    for (name, role) in names.iter().zip(&roles) {
        if role.x.is_none() || role.y.is_none() {
            return Err(format!("Series {name} needs one [X] and one [Y] column."));
        }
        if require_size && role.size.is_none() {
            return Err(format!("Bubble series {name} needs one [Size] column."));
        }
    }
    let mut categories = Vec::with_capacity(rows.len() - 1);
    let mut series = names
        .iter()
        .zip(&roles)
        .map(|(name, role)| {
            let mut item = json!({"name":name,"xValues":[],"values":[]});
            if role.size.is_some() {
                item["sizes"] = json!([]);
            }
            item
        })
        .collect::<Vec<_>>();
    for (row_index, row) in rows.iter().enumerate().skip(1) {
        if row.len() != header.len() {
            return Err(format!("Row {} has {} cells; expected {}.", row_index + 1, row.len(), header.len()));
        }
        let point = row.first().map(|value| value.trim()).unwrap_or_default();
        categories.push(if point.is_empty() { format!("Point {}", row_index) } else { point.to_owned() });
        for (series_index, role) in roles.iter().enumerate() {
            for (field, column) in [("xValues", role.x), ("values", role.y), ("sizes", role.size)] {
                let Some(column) = column else { continue };
                let raw = row[column].trim();
                let value = if raw.is_empty() {
                    Value::Null
                } else {
                    let number = raw.parse::<f64>().map_err(|_| format!("Row {}, column {} is not a number.", row_index + 1, column + 1))?;
                    if !number.is_finite() {
                        return Err(format!("Row {}, column {} must be a finite number.", row_index + 1, column + 1));
                    }
                    if field == "sizes" && number < 0.0 {
                        return Err(format!("Row {}, column {} must have a nonnegative bubble size.", row_index + 1, column + 1));
                    }
                    json!(number)
                };
                series[series_index][field].as_array_mut().ok_or("the parser lost a series value list")?.push(value);
            }
        }
    }
    Ok((categories, series, None))
}

fn parse_tsv_with_width(text: &str, map_width: bool) -> Result<(Vec<String>, Vec<Value>, Option<Vec<Value>>), String> {
    if text.len() > MAX_PASTED_BYTES {
        return Err("Pasted data exceeds the 1 MiB limit.".into());
    }
    let rows: Vec<Vec<&str>> =
        text.lines().filter(|line| !line.trim().is_empty()).map(|line| line.trim_end_matches('\r').split('\t').collect()).collect();
    let Some(header) = rows.first() else { return Err("Enter at least one header row and one data row.".into()) };
    if header.len() < 2 {
        return Err("Add at least one series column after the category column.".into());
    }
    if header.len() > MAX_PASTED_COLUMNS {
        return Err(format!("Pasted data exceeds the {MAX_PASTED_COLUMNS}-column limit."));
    }
    if rows.len() < 2 {
        return Err("Enter at least one category row.".into());
    }
    if rows.len() > MAX_PASTED_ROWS + 1 || rows.len().checked_mul(header.len()).is_none_or(|cells| cells > MAX_PASTED_CELLS) {
        return Err("Pasted data exceeds the row or cell limit.".into());
    }
    let width_columns = if map_width {
        header
            .iter()
            .enumerate()
            .filter(|(column, name)| *column > 0 && name.trim().eq_ignore_ascii_case("width"))
            .map(|(column, _)| column)
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    if width_columns.len() > 1 {
        return Err("Use only one Width column.".into());
    }
    let width_column = width_columns.first().copied();
    let series_columns = (1..header.len()).filter(|column| Some(*column) != width_column).collect::<Vec<_>>();
    if series_columns.is_empty() {
        return Err("Add at least one series column in addition to the category and optional Width columns.".into());
    }
    let mut categories = Vec::with_capacity(rows.len() - 1);
    let mut values = vec![Vec::<Value>::with_capacity(rows.len() - 1); series_columns.len()];
    let mut widths = width_column.map(|_| Vec::<Value>::with_capacity(rows.len() - 1));
    for (row_index, row) in rows.iter().enumerate().skip(1) {
        if row.len() != header.len() {
            return Err(format!("Row {} has {} cells; expected {}.", row_index + 1, row.len(), header.len()));
        }
        let category = row.first().map(|s| s.trim()).unwrap_or_default();
        if category.is_empty() {
            return Err(format!("Row {} has no category label.", row_index + 1));
        }
        categories.push(category.to_string());
        for (column, cell) in row.iter().enumerate().skip(1) {
            let cell = cell.trim();
            let value = if cell.is_empty() {
                Value::Null
            } else {
                let parsed = cell.parse::<f64>().map_err(|_| format!("Row {}, column {} is not a number.", row_index + 1, column + 1))?;
                if !parsed.is_finite() {
                    return Err(format!("Row {}, column {} must be a finite number.", row_index + 1, column + 1));
                }
                json!(parsed)
            };
            if Some(column) == width_column {
                let number = value
                    .as_f64()
                    .filter(|number| *number > 0.0)
                    .ok_or_else(|| format!("Row {}, column {} must have a positive Width.", row_index + 1, column + 1))?;
                if let Some(widths) = widths.as_mut() {
                    widths.push(json!(number));
                }
            } else if let Some(series_index) = series_columns.iter().position(|series_column| *series_column == column)
                && let Some(series) = values.get_mut(series_index)
            {
                series.push(value);
            }
        }
    }
    let series = series_columns.iter().enumerate().map(|(i, column)| {
        let name = header.get(*column).copied().unwrap_or_default();
        json!({ "name": if name.trim().is_empty() { format!("Series {}", i + 1) } else { name.trim().to_string() }, "values": values.get(i).cloned().unwrap_or_default() })
    }).collect();
    Ok((categories, series, widths))
}

#[cfg(test)]
mod tests {
    use super::{
        CHART_GROUPS, MAX_PASTED_BYTES, WorkbookCells, chart_as_tsv, parse_tsv, parse_tsv_with_width, parse_xy_tsv, selected_text_shape,
        text_field_preview_from_response, workbook_preview_from_response, workbook_preview_from_response_for_kind,
        workbook_preview_from_response_with_width,
    };
    use crate::{Services, SlideApp};
    use deckcraft_engine::Session;
    use deckcraft_model::{Chart, chart::ChartType};

    /// A sheet's data range with no check cells and no key ranges.
    fn cells<'a>(sheet: &'a str, range: &'a str) -> WorkbookCells<'a> {
        WorkbookCells { sheet, range, period_cell: "", unit_cell: "", category_keys_range: "", series_keys_range: "" }
    }

    #[test]
    fn chart_type_picker_exposes_every_current_offline_chart_family() {
        let kinds: Vec<_> = CHART_GROUPS.iter().flat_map(|(_, kinds)| kinds.iter().copied()).collect();
        assert_eq!(kinds.len(), 30);
        assert!(kinds.iter().enumerate().all(|(index, kind)| !kinds[..index].contains(kind)));
        assert!(kinds.contains(&ChartType::PercentColumn));
        assert!(kinds.contains(&ChartType::PercentBar));
        assert!(kinds.contains(&ChartType::PercentArea));
        assert!(kinds.contains(&ChartType::Waterfall));
        assert!(kinds.contains(&ChartType::Combo));
        assert!(kinds.contains(&ChartType::PercentMekko));
        assert!(kinds.contains(&ChartType::BarMekko));
        assert!(!kinds.contains(&ChartType::RegionMap), "map charts require an online map service");
    }

    #[test]
    fn pasted_tsv_maps_categories_and_series() {
        let (categories, series) = parse_tsv("\tNorth\tSouth\nQ1\t12\t8\nQ2\t14\t").expect("valid tabular data");
        assert_eq!(categories, ["Q1", "Q2"]);
        assert_eq!(series[0]["name"], "North");
        assert_eq!(series[0]["values"][1], 14.0);
        assert!(series[1]["values"][1].is_null());
    }

    #[test]
    fn pasted_tsv_rejects_malformed_rows_and_non_finite_values() {
        assert!(parse_tsv("\tSeries\nQ1\t1\t2").is_err());
        assert!(parse_tsv("\tSeries\nQ1\tNaN").is_err());
        assert!(parse_tsv(&"x".repeat(MAX_PASTED_BYTES + 1)).is_err());
    }

    #[test]
    fn pasted_mekko_tsv_maps_width_as_a_separate_category_role() {
        let (categories, series, widths) =
            parse_tsv_with_width("\tCompany\tCompetitor\tWidth\nEnterprise\t60\t40\t100\nSMB\t10\t30\t40", true).expect("valid Mekko table");
        assert_eq!(categories, ["Enterprise", "SMB"]);
        assert_eq!(series.len(), 2);
        assert_eq!(series[1]["name"], "Competitor");
        assert_eq!(widths, Some(vec![serde_json::json!(100.0), serde_json::json!(40.0)]));
        assert!(parse_tsv_with_width("\tCompany\tWidth\nA\t5\t0", true).is_err());
        assert!(parse_tsv_with_width("\tCompany\tWidth\nA\t5\t", true).is_err());
    }

    #[test]
    fn pasted_scatter_and_bubble_tables_map_explicit_point_roles() {
        let (points, scatter, _) = parse_xy_tsv("Point\tRevenue [Y]\tRevenue [X]\nQ1\t12\t2\nQ2\t\t3", false).expect("explicit X/Y roles");
        assert_eq!(points, ["Q1", "Q2"]);
        assert_eq!(scatter[0]["name"], "Revenue");
        assert_eq!(scatter[0]["xValues"], serde_json::json!([2.0, 3.0]));
        assert_eq!(scatter[0]["values"], serde_json::json!([12.0, null]));

        let (points, bubble, _) =
            parse_xy_tsv("Point\tNorth [X]\tNorth [Y]\tNorth [Size]\nA\t1\t4\t0\nB\t\t2\t", true).expect("bubble size role and incomplete point");
        assert_eq!(points, ["A", "B"]);
        assert_eq!(bubble[0]["sizes"], serde_json::json!([0.0, null]));
        assert!(parse_xy_tsv("Point\tNorth [X]\tNorth [Y]\nA\t1\t2", true).is_err(), "bubble needs Size");
        assert!(parse_xy_tsv("Point\tNorth [X]\tNorth [X]\tNorth [Y]\nA\t1\t2\t3", false).is_err(), "roles cannot be duplicated");
        assert!(parse_xy_tsv("Point\tNorth [X]\tNorth [Y]\tNorth [Size]\nA\t1\t2\t-1", true).is_err(), "bubble size cannot be negative");
    }

    #[test]
    fn scatter_and_bubble_table_export_round_trips_explicit_roles() {
        let mut chart = Chart::default();
        chart.kind = ChartType::Bubble;
        chart.categories = vec!["A".into(), "B".into()];
        chart.series = vec![deckcraft_model::chart::Series {
            name: "North".into(),
            x_values: vec![Some(2.0), Some(3.0)],
            values: vec![Some(12.0), None],
            sizes: vec![Some(8.0), None],
            ..Default::default()
        }];
        let (points, series, _) = parse_xy_tsv(&chart_as_tsv(&chart), true).expect("exported bubble data parses");
        assert_eq!(points, chart.categories);
        assert_eq!(series[0]["xValues"], serde_json::json!([2.0, 3.0]));
        assert_eq!(series[0]["values"], serde_json::json!([12.0, null]));
        assert_eq!(series[0]["sizes"], serde_json::json!([8.0, null]));
    }

    #[test]
    fn chart_tsv_export_preserves_blank_cells() {
        let mut chart = Chart::sample(ChartType::Column);
        chart.series.truncate(1);
        chart.categories.truncate(1);
        if let Some(series) = chart.series.first_mut()
            && let Some(first) = series.values.first_mut()
        {
            *first = None;
        }
        assert!(chart_as_tsv(&chart).lines().nth(1).is_some_and(|row| row.ends_with('\t')));
    }

    #[test]
    fn workbook_preview_maps_categories_values_and_blanks_with_provenance() {
        let response = serde_json::json!({
            "source": {
                "canonicalPath": "C:\\Data\\weekly.xlsx",
                "workbookIdentity": "C:\\Data\\weekly.xlsx",
                "fileName": "weekly.xlsx",
                "revision": "sha256:abc"
            },
            "items": [{
                "snapshot": {"cells": [
                    [null, {"kind":"text","value":"North"}, {"kind":"text","value":"South"}],
                    [{"kind":"text","value":"Q1"}, {"kind":"number","value":12.0}, null],
                    [{"kind":"text","value":"Q2"}, {"kind":"number","value":14.0}, {"kind":"number","value":8.0}]
                ]}
            }]
        });

        let preview = workbook_preview_from_response(&response, "Summary", "A1:C3", "", "", "", "").expect("map workbook range");
        assert_eq!(preview.categories, ["Q1", "Q2"]);
        assert_eq!(preview.series[0]["name"], "North");
        assert_eq!(preview.series[0]["values"], serde_json::json!([12.0, 14.0]));
        assert_eq!(preview.series[1]["values"], serde_json::json!([null, 8.0]));
        assert_eq!(preview.link["canonicalPath"], "C:\\Data\\weekly.xlsx");
        assert_eq!(preview.link["revision"], "sha256:abc");
    }

    #[test]
    fn workbook_preview_maps_reordered_scatter_bubble_roles_and_validates_them() {
        let response = serde_json::json!({
            "source":{"canonicalPath":"C:\\Data\\points.xlsx","workbookIdentity":"C:\\Data\\points.xlsx","fileName":"points.xlsx","revision":"sha256:xy"},
            "items":[{"snapshot":{"cells":[
                [{"kind":"text","value":"Point"},{"kind":"text","value":"North [Y]"},{"kind":"text","value":"North [Size]"},{"kind":"text","value":"North [X]"}],
                [{"kind":"text","value":"A"},{"kind":"number","value":12.0},{"kind":"number","value":0.0},{"kind":"number","value":2.0}],
                [{"kind":"text","value":"B"},{"kind":"number","value":8.0},null,{"kind":"number","value":3.0}]
            ]}}]
        });
        let preview =
            workbook_preview_from_response_for_kind(&response, cells("Summary", "A1:D3"), ChartType::Bubble).expect("map explicit workbook roles");
        assert_eq!(preview.categories, ["A", "B"]);
        assert_eq!(preview.series[0]["xValues"], serde_json::json!([2.0, 3.0]));
        assert_eq!(preview.series[0]["values"], serde_json::json!([12.0, 8.0]));
        assert_eq!(preview.series[0]["sizes"], serde_json::json!([0.0, null]));
        assert_eq!(preview.link["xyRoleColumns"][0]["xColumn"], 3);

        let mut invalid = response.clone();
        invalid["items"][0]["snapshot"]["cells"][0][2]["value"] = serde_json::json!("North [X]");
        assert!(workbook_preview_from_response_for_kind(&invalid, cells("Summary", "A1:D3"), ChartType::Bubble).is_err());
        assert!(workbook_preview_from_response_for_kind(&response, cells("Summary", "A1:D3"), ChartType::Scatter).is_ok());
    }

    #[test]
    fn text_field_preview_reads_one_local_cell_and_rejects_multi_cell_ranges() {
        let response = serde_json::json!({
            "source":{"canonicalPath":"C:\\Data\\weekly.xlsx","workbookIdentity":"C:\\Data\\weekly.xlsx","fileName":"weekly.xlsx","revision":"sha256:abc"},
            "items":[{"snapshot":{"cells":[[{"kind":"number","value":12.5}]]}}]
        });
        let preview = text_field_preview_from_response(&response, "Summary", "B4").unwrap();
        assert_eq!(preview.value, "12.5");
        assert_eq!(preview.link["sheet"], "Summary");
        assert_eq!(preview.link["range"], "B4");

        let multi_cell = serde_json::json!({"source":response["source"],"items":[{"snapshot":{"cells":[
            [{"kind":"number","value":12.5},{"kind":"number","value":13.0}]
        ]}}]});
        assert!(text_field_preview_from_response(&multi_cell, "Summary", "B4:C4").is_err());
    }

    #[test]
    fn selected_text_shape_routes_the_link_pane_to_the_active_text_range() {
        let mut session = Session::with_new();
        let id = session.execute("insert.textBox", &serde_json::json!({"text":"Revenue: 10"})).unwrap()["id"].as_u64().unwrap();
        session.execute("text.edit", &serde_json::json!({"id":id})).unwrap();
        session.execute("text.select", &serde_json::json!({"anchor":[0,9],"caret":[0,11]})).unwrap();
        let app = SlideApp::new(session, Services::default());
        assert_eq!(selected_text_shape(&app), Some(id as u32));
    }

    #[test]
    fn selected_linked_object_scope_includes_multiselected_charts_and_text_boxes() {
        let mut session = Session::with_new();
        let chart_id = session.execute("insert.chart", &serde_json::json!({"type":"column"})).expect("chart")["id"].as_u64().unwrap();
        session
            .execute(
                "chart.data",
                &serde_json::json!({
                    "id":chart_id,"categories":["Q1"],"series":[{"name":"Revenue","values":[10]}],
                    "offlinevizLink":{"canonicalPath":"C:\\Data\\weekly.xlsx","workbookIdentity":"weekly-id"}
                }),
            )
            .expect("link chart");
        let text_id = session.execute("insert.textBox", &serde_json::json!({"text":"Revenue: 10"})).expect("text box")["id"].as_u64().unwrap();
        session.execute("text.edit", &serde_json::json!({"id":text_id})).expect("edit text");
        session.execute("text.select", &serde_json::json!({"anchor":[0,9],"caret":[0,11]})).expect("select value");
        session
            .execute(
                "thinkcraft.textFieldBind",
                &serde_json::json!({
                    "id":text_id,"fieldId":"tc-select-1","value":"10",
                    "binding":{"canonicalPath":"C:\\Data\\weekly.xlsx","workbookIdentity":"weekly-id","sheet":"Summary","range":"B4"}
                }),
            )
            .expect("bind text");
        let selected = vec![deckcraft_model::ShapeId(chart_id as u32), deckcraft_model::ShapeId(text_id as u32)];
        session.active_mut().unwrap().selection.shapes = selected.clone();
        session.active_mut().unwrap().selection.text = None;
        let app = SlideApp::new(session, Services::default());
        assert_eq!(super::selected_linked_object_ids(&app), selected.into_iter().map(|id| id.0).collect());
    }

    #[test]
    fn workbook_preview_reads_complete_unique_category_and_series_ids() {
        let response = serde_json::json!({
            "source":{"canonicalPath":"C:\\Data\\weekly.xlsx","workbookIdentity":"C:\\Data\\weekly.xlsx","fileName":"weekly.xlsx","revision":"sha256:abc"},
            "items":[
                {"requestId":"thinkcraft-chart","snapshot":{"cells":[
                    [null,{"kind":"text","value":"Revenue"}],
                    [{"kind":"text","value":"Q1"},{"kind":"number","value":12}],
                    [{"kind":"text","value":"Q2"},{"kind":"number","value":14}]
                ]}},
                {"requestId":"category-keys","snapshot":{"cells":[[ {"kind":"text","value":"fy26-q1"} ],[ {"kind":"text","value":"fy26-q2"} ]]}},
                {"requestId":"series-keys","snapshot":{"cells":[[ {"kind":"text","value":"net-sales"} ]]}}
            ]
        });
        let preview = workbook_preview_from_response(&response, "Summary", "A1:B3", "", "", "F2:F3", "F1").unwrap();
        assert_eq!(preview.category_keys, ["fy26-q1", "fy26-q2"]);
        assert_eq!(preview.series_keys, ["net-sales"]);
        assert_eq!(preview.link["categoryKeysRange"], "F2:F3");
        assert_eq!(preview.link["seriesKeys"], serde_json::json!(["net-sales"]));

        let duplicate = serde_json::json!({"source":response["source"],"items":[response["items"][0],
            {"requestId":"category-keys","snapshot":{"cells":[[{"kind":"text","value":"same"}],[{"kind":"text","value":"same"}]]}},
            response["items"][2]
        ]});
        let error = workbook_preview_from_response(&duplicate, "Summary", "A1:B3", "", "", "F2:F3", "F1").unwrap_err();
        assert!(error.contains("duplicate IDs"));
    }

    #[test]
    fn workbook_preview_rejects_text_values_without_applying_partial_data() {
        let response = serde_json::json!({
            "source": {"canonicalPath":"C:\\Data\\weekly.xlsx","workbookIdentity":"C:\\Data\\weekly.xlsx","fileName":"weekly.xlsx","revision":"sha256:abc"},
            "items": [{"snapshot": {"cells": [
                [null, {"kind":"text","value":"Sales"}],
                [{"kind":"text","value":"Q1"}, {"kind":"text","value":"not a number"}]
            ]}}]
        });
        assert!(workbook_preview_from_response(&response, "Summary", "A1:B2", "", "", "", "").is_err());
    }

    #[test]
    fn workbook_preview_matches_reordered_categories_and_series_by_unique_labels() {
        let mut chart = Chart::sample(ChartType::Column);
        chart.categories = vec!["Q1".into(), "Q2".into()];
        chart.series.truncate(1);
        if let Some(series) = chart.series.first_mut() {
            series.name = "Revenue".into();
            series.values = vec![Some(12.0), Some(20.0)];
        }
        let preview = super::WorkbookPreview {
            categories: vec!["Q2".into(), "Q1".into()],
            series: vec![serde_json::json!({"name":"Revenue","values":[21.0,12.0]})],
            category_widths: None,
            category_keys: vec![],
            series_keys: vec![],
            link: serde_json::json!({}),
        };

        let summary = super::workbook_change_summary(&chart, &preview, None);
        assert!(summary.iter().any(|line| line.contains("Categories: 0 added, 0 removed, 2 moved.")));
        assert!(summary.iter().any(|line| line.contains("1 matched value(s) change.")));
        assert!(summary.iter().any(|line| line.contains("Revenue") && line.contains("Q2") && line.contains("20") && line.contains("21")));
    }

    #[test]
    fn workbook_preview_counts_all_omitted_scatter_and_bubble_role_changes() {
        let categories = (0..11).map(|index| format!("Point {index}")).collect::<Vec<_>>();
        let mut chart = Chart::sample(ChartType::Bubble);
        chart.categories = categories.clone();
        chart.series.truncate(1);
        chart.series[0].name = "Revenue".into();
        chart.series[0].values = vec![Some(1.0); categories.len()];
        chart.series[0].x_values = vec![Some(2.0); categories.len()];
        chart.series[0].sizes = vec![Some(3.0); categories.len()];
        let preview = super::WorkbookPreview {
            categories,
            series: vec![serde_json::json!({
                "name":"Revenue",
                "xValues":vec![4.0; 11],
                "values":vec![5.0; 11],
                "sizes":vec![6.0; 11]
            })],
            category_widths: None,
            category_keys: vec![],
            series_keys: vec![],
            link: serde_json::json!({}),
        };

        let summary = super::workbook_change_summary(&chart, &preview, None);
        assert!(summary.iter().any(|line| line == "11 matched value(s) change."));
        assert!(summary.iter().any(|line| line == "22 matched X/Size role value(s) change."));
        assert!(summary.iter().any(|line| line == "13 additional changed item(s) omitted from the detail list (20 shown at most)."));
    }

    #[test]
    fn workbook_preview_reports_added_and_removed_labels() {
        let mut chart = Chart::sample(ChartType::Column);
        chart.categories = vec!["Q1".into(), "Q2".into()];
        chart.series.truncate(2);
        chart.series[0].name = "Revenue".into();
        chart.series[0].values = vec![Some(12.0), Some(18.0)];
        chart.series[1].name = "Costs".into();
        chart.series[1].values = vec![Some(5.0), Some(7.0)];
        let preview = super::WorkbookPreview {
            categories: vec!["Q1".into(), "Q3".into()],
            series: vec![serde_json::json!({"name":"Revenue","values":[13.0,22.0]}), serde_json::json!({"name":"Margin","values":[0.5,0.6]})],
            category_widths: None,
            category_keys: vec![],
            series_keys: vec![],
            link: serde_json::json!({}),
        };

        let summary = super::workbook_change_summary(&chart, &preview, None);
        assert!(summary.iter().any(|line| line.contains("Categories: 1 added, 1 removed, 0 moved.")));
        assert!(summary.iter().any(|line| line.contains("Series: 1 added, 1 removed, 0 moved.")));
        assert!(summary.iter().any(|line| line.contains("Revenue") && line.contains("Q1")));
    }

    #[test]
    fn workbook_preview_falls_back_to_positions_when_category_labels_repeat() {
        let mut chart = Chart::sample(ChartType::Column);
        chart.categories = vec!["Q1".into(), "Q1".into()];
        chart.series.truncate(1);
        chart.series[0].name = "Revenue".into();
        chart.series[0].values = vec![Some(12.0), Some(18.0)];
        let preview = super::WorkbookPreview {
            categories: vec!["Q1".into(), "Q2".into()],
            series: vec![serde_json::json!({"name":"Revenue","values":[12.0,19.0]})],
            category_widths: None,
            category_keys: vec![],
            series_keys: vec![],
            link: serde_json::json!({}),
        };

        let summary = super::workbook_change_summary(&chart, &preview, None);
        assert!(summary.first().is_some_and(|line| line.contains("Duplicate labels found")));
        assert!(summary.iter().any(|line| line.contains("1 matched value(s) change.")));
    }

    #[test]
    fn workbook_preview_matches_renamed_reordered_categories_and_series_by_stable_ids() {
        let mut chart = Chart::sample(ChartType::Column);
        chart.categories = vec!["Q1".into(), "Q2".into()];
        chart.series.truncate(1);
        chart.series[0].name = "Revenue".into();
        chart.series[0].values = vec![Some(12.0), Some(20.0)];
        let old_link = serde_json::json!({"categoryKeys":["q1", "q2"], "seriesKeys":["sales"]});
        let preview = super::WorkbookPreview {
            categories: vec!["Quarter 2".into(), "Quarter 1".into()],
            series: vec![serde_json::json!({"name":"Net Sales","values":[21.0,12.0]})],
            category_widths: None,
            category_keys: vec!["q2".into(), "q1".into()],
            series_keys: vec!["sales".into()],
            link: serde_json::json!({}),
        };
        let summary = super::workbook_change_summary(&chart, &preview, Some(&old_link));
        assert!(summary.iter().any(|line| line.contains("Categories: 0 added, 0 removed, 2 moved.")));
        assert!(summary.iter().any(|line| line.contains("Series: 0 added, 0 removed, 0 moved.")));
        assert!(summary.iter().any(|line| line.contains("1 matched value(s) change.")));
        assert!(summary.iter().any(|line| line.contains("Net Sales [sales]") && line.contains("Quarter 2 [q2]") && line.contains("20 → 21")));
    }

    #[test]
    fn workbook_preview_persists_optional_period_and_unit_checks() {
        let response = serde_json::json!({
            "source": {"canonicalPath":"C:\\Data\\weekly.xlsx","workbookIdentity":"C:\\Data\\weekly.xlsx","fileName":"weekly.xlsx","revision":"sha256:abc"},
            "items": [
                {"requestId":"thinkcraft-chart","snapshot":{"cells":[[null,{"kind":"text","value":"Sales"}],[{"kind":"text","value":"Q1"},{"kind":"number","value":12.0}]]}},
                {"requestId":"reporting-period","snapshot":{"cells":[[{"kind":"text","value":"FY26 Q1"}]]}},
                {"requestId":"unit","snapshot":{"cells":[[{"kind":"text","value":"USD millions"}]]}}
            ]
        });
        let preview = workbook_preview_from_response(&response, "Summary", "A1:B2", "F1", "F2", "", "").expect("read optional checks");
        assert_eq!(preview.link["checks"]["reportingPeriod"], serde_json::json!({"cell":"F1","kind":"text","value":"FY26 Q1"}));
        assert_eq!(preview.link["checks"]["unit"], serde_json::json!({"cell":"F2","kind":"text","value":"USD millions"}));
    }

    #[test]
    fn workbook_preview_maps_a_width_header_as_a_distinct_data_role() {
        let response = serde_json::json!({
            "source":{"canonicalPath":"C:\\Data\\mekko.xlsx","workbookIdentity":"C:\\Data\\mekko.xlsx","fileName":"mekko.xlsx","revision":"sha256:mekko"},
            "items":[{"requestId":"thinkcraft-chart","snapshot":{"cells":[
                [{"kind":"text","value":"Category"},{"kind":"text","value":"Company"},{"kind":"text","value":"Competitor"},{"kind":"text","value":"Width"}],
                [{"kind":"text","value":"ENT"},{"kind":"number","value":60.0},{"kind":"number","value":40.0},{"kind":"number","value":100.0}],
                [{"kind":"text","value":"SMB"},{"kind":"number","value":10.0},{"kind":"number","value":30.0},{"kind":"number","value":40.0}]
            ]}}]
        });
        let preview = workbook_preview_from_response_with_width(&response, cells("Mekko", "A1:D3"), true).expect("valid workbook Mekko data");
        assert_eq!(preview.series.len(), 2, "Width is not a plotted data series");
        assert_eq!(preview.series[1]["name"], "Competitor");
        assert_eq!(preview.category_widths, Some(vec![serde_json::json!(100.0), serde_json::json!(40.0)]));
        assert_eq!(preview.link["widthColumn"], 2);
    }

    #[test]
    fn all_linked_chart_refresh_preserves_each_slides_success_history() {
        let mut session = Session::with_new();
        session.execute("slide.new", &serde_json::json!({"layout":"blank"})).expect("create first slide");
        let first_id = session.execute("insert.chart", &serde_json::json!({"type":"column"})).expect("first chart")["id"].as_u64().unwrap();
        session.execute("chart.data", &serde_json::json!({
            "id":first_id,"categories":["Q1"],"series":[{"name":"Revenue","values":[10]}],
            "offlinevizLink":{"canonicalPath":"C:\\Data\\old.xlsx","workbookIdentity":"C:\\Data\\old.xlsx","fileName":"old.xlsx","revision":"sha256:first-old","sheet":"Summary","range":"A1:B2","refreshHistory":[{"revision":"sha256:first-old","workbookIdentity":"C:\\Data\\old.xlsx"}]}
        })).expect("first source link");
        session.execute("slide.new", &serde_json::json!({"layout":"blank"})).expect("create second slide");
        let second_id = session.execute("insert.chart", &serde_json::json!({"type":"column"})).expect("second chart")["id"].as_u64().unwrap();
        session.execute("chart.data", &serde_json::json!({
            "id":second_id,"categories":["Q1"],"series":[{"name":"Revenue","values":[20]}],
            "offlinevizLink":{"canonicalPath":"C:\\Data\\old.xlsx","workbookIdentity":"C:\\Data\\old.xlsx","fileName":"old.xlsx","revision":"sha256:second-old","sheet":"Summary","range":"A1:B2","refreshHistory":[{"revision":"sha256:second-old","workbookIdentity":"C:\\Data\\old.xlsx"}]}
        })).expect("second source link");

        let mut app = SlideApp::new(session, Services::default());
        let replacement = |value| super::WorkbookPreview {
            categories: vec!["Q2".into()],
            series: vec![serde_json::json!({"name":"Revenue","values":[value]})],
            category_widths: None,
            category_keys: vec![],
            series_keys: vec![],
            link: serde_json::json!({"canonicalPath":"C:\\Data\\new.xlsx","workbookIdentity":"C:\\Data\\new.xlsx","fileName":"new.xlsx","revision":"sha256:new","sheet":"Summary","range":"A1:B2","checks":{}}),
        };
        let batch = super::WorkbookBatchPreview {
            entries: vec![(first_id as u32, replacement(11.0)), (second_id as u32, replacement(22.0))],
            text_entries: Vec::new(),
            exceptions: Vec::new(),
            target_ids: vec![first_id as u32, second_id as u32],
        };
        super::apply_workbook_batch_preview(&mut app, &batch);

        for (chart_id, old_revision, expected_value) in [(first_id, "sha256:first-old", 11.0), (second_id, "sha256:second-old", 22.0)] {
            let link = super::selected_workbook_link(&app, chart_id as u32).expect("cross-slide link metadata");
            assert_eq!(link["refreshHistory"].as_array().unwrap().len(), 2);
            assert_eq!(link["refreshHistory"][0]["revision"], old_revision);
            assert_eq!(link["refreshHistory"][1]["revision"], "sha256:new");
            let chart = app
                .session
                .active()
                .unwrap()
                .doc
                .slides
                .iter()
                .flat_map(|slide| &slide.shapes)
                .find(|shape| shape.id.0 == chart_id as u32)
                .and_then(|shape| match &shape.kind {
                    deckcraft_model::ShapeKind::Chart(chart) => Some(chart),
                    _ => None,
                })
                .unwrap();
            assert_eq!(chart.series[0].values, [Some(expected_value)]);
        }
    }

    #[test]
    fn linked_text_workbook_batch_preview_applies_atomically_with_refresh_history() {
        let mut session = Session::with_new();
        session.execute("slide.new", &serde_json::json!({"layout":"blank"})).expect("create slide");
        let text_id = session.execute("insert.textBox", &serde_json::json!({"text":"Revenue: 10"})).expect("text box")["id"].as_u64().unwrap();
        session.execute("text.edit", &serde_json::json!({"id":text_id})).expect("edit text");
        session.execute("text.select", &serde_json::json!({"anchor":[0,9],"caret":[0,11]})).expect("select value");
        session.execute("thinkcraft.textFieldBind", &serde_json::json!({
            "id":text_id,"fieldId":"tc-batch-ui-1","value":"10",
            "binding":{"canonicalPath":"C:\\Data\\old.xlsx","workbookIdentity":"old-id","fileName":"old.xlsx","revision":"old","sheet":"Summary","range":"B4","refreshHistory":[{"revision":"old","workbookIdentity":"old-id"}]}
        })).expect("bind inline value");
        let mut app = SlideApp::new(session, Services::default());
        let preview = super::WorkbookBatchPreview {
            entries: Vec::new(),
            text_entries: vec![(
                text_id as u32,
                vec![serde_json::json!({
                    "fieldId":"tc-batch-ui-1","value":"12",
                    "link":{"canonicalPath":"C:\\Data\\new.xlsx","workbookIdentity":"new-id","fileName":"new.xlsx","revision":"new","sheet":"Summary","range":"B4"}
                })],
            )],
            exceptions: Vec::new(),
            target_ids: vec![text_id as u32],
        };
        super::apply_workbook_batch_preview(&mut app, &preview);
        let shape = app.session.active().unwrap().shape(deckcraft_model::ShapeId(text_id as u32)).unwrap();
        assert_eq!(shape.text.as_ref().unwrap().text(), "Revenue: 12");
        let record: serde_json::Value =
            serde_json::from_str(&shape.tags.iter().find(|(name, _)| name == "thinkcraft.textLink.v1").unwrap().1).unwrap();
        assert_eq!(record["bindings"][0]["binding"]["refreshHistory"].as_array().unwrap().len(), 2);
        assert_eq!(record["bindings"][0]["binding"]["refreshHistory"][1]["revision"], "new");
        app.run("edit.undo", serde_json::json!({})).expect("undo one batch");
        let shape = app.session.active().unwrap().shape(deckcraft_model::ShapeId(text_id as u32)).unwrap();
        assert_eq!(shape.text.as_ref().unwrap().text(), "Revenue: 10");
    }
}
