//! Chart annotations and primary value-axis breaks.

use std::collections::HashMap;

use deckcraft_model::chart::{AnnotationPoint, AxisBreak, Chart, ChartAnnotation, ChartAnnotations};
use egui::{Id, Ui};
use serde_json::json;

use crate::SlideApp;

pub(super) fn show(app: &mut SlideApp, ui: &mut Ui, chart_id: u32, chart: &Chart) {
    let id = ui.scope_id().with(("chart-annotations", app.session.active().map(|document| document.uid), chart_id));
    if chart.supports_annotations() {
        axis_editor(app, ui, id, chart_id, chart);
        ui.separator();
        mark_editor(app, ui, id, chart_id, chart);
    } else {
        ui.label("Annotations are available on column, bar, line, area, combo, and waterfall charts.");
        if !chart.annotations.is_empty() && ui.button("Clear annotations").clicked() {
            save(app, ui, id, chart_id, &ChartAnnotations::default());
        }
    }
    if let Some(error) = ui.data(|data| data.get_temp::<String>(id.with("error"))) {
        ui.colored_label(ui.visuals().error_fg_color, error);
    }
}

fn save(app: &mut SlideApp, ui: &mut Ui, id: Id, chart_id: u32, annotations: &ChartAnnotations) -> bool {
    let result = app.run("chart.annotations", json!({"id": chart_id, "annotations": annotations}));
    ui.data_mut(|data| {
        let key = id.with("error");
        match &result {
            Ok(_) => data.remove::<String>(key),
            Err(error) => {
                data.insert_temp(key, error.clone());
            }
        }
    });
    result.is_ok()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BreakMode {
    None,
    Bottom,
    Interval,
}

impl BreakMode {
    fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Bottom => "Trim bottom",
            Self::Interval => "Skip interval",
        }
    }
}

#[derive(Clone, Copy)]
struct BreakDraft {
    saved: Option<AxisBreak>,
    mode: BreakMode,
    first: f64,
    second: f64,
}

impl BreakDraft {
    fn from_chart(chart: &Chart) -> Self {
        let saved = chart.annotations.axis_break;
        let (min, max, _) = chart.axis_scale(false, 10).unwrap_or((0.0, 1.0, 0.1));
        let span = max - min;
        let (mode, first, second) = match saved {
            Some(AxisBreak::Trim { minimum }) => (BreakMode::Bottom, minimum, min + span * 0.6),
            Some(AxisBreak::Skip { from, to }) => (BreakMode::Interval, from, to),
            None => (BreakMode::None, min + span * 0.25, min + span * 0.6),
        };
        Self { saved, mode, first, second }
    }

    fn value(self) -> Option<AxisBreak> {
        match self.mode {
            BreakMode::None => None,
            BreakMode::Bottom => Some(AxisBreak::Trim { minimum: self.first }),
            BreakMode::Interval => Some(AxisBreak::Skip { from: self.first, to: self.second }),
        }
    }
}

fn axis_editor(app: &mut SlideApp, ui: &mut Ui, id: Id, chart_id: u32, chart: &Chart) {
    ui.heading("Axis break");
    if !chart.supports_axis_break() {
        ui.small("Axis breaks use a linear primary axis without a secondary axis.");
        if chart.annotations.axis_break.is_some() && ui.button("Remove axis break").clicked() {
            let mut next = chart.annotations.clone();
            next.axis_break = None;
            save(app, ui, id, chart_id, &next);
        }
        return;
    }
    let key = id.with("break-draft");
    let mut draft = ui
        .data(|data| data.get_temp::<BreakDraft>(key))
        .filter(|draft| draft.saved == chart.annotations.axis_break)
        .unwrap_or_else(|| BreakDraft::from_chart(chart));
    egui::ComboBox::new(id.with("break-mode"), "Mode").selected_text(draft.mode.label()).show_ui(ui, |ui| {
        for mode in [BreakMode::None, BreakMode::Bottom, BreakMode::Interval] {
            ui.selectable_value(&mut draft.mode, mode, mode.label());
        }
    });
    match draft.mode {
        BreakMode::None => {}
        BreakMode::Bottom => number_field(ui, "New minimum", &mut draft.first),
        BreakMode::Interval => {
            number_field(ui, "Skip from", &mut draft.first);
            number_field(ui, "Skip to", &mut draft.second);
        }
    }
    let next = draft.value();
    if ui.add_enabled(next != draft.saved, egui::Button::new("Apply axis break")).clicked() {
        let mut annotations = chart.annotations.clone();
        annotations.axis_break = next;
        if save(app, ui, id, chart_id, &annotations) {
            draft.saved = next;
        }
    }
    ui.data_mut(|data| data.insert_temp(key, draft));
}

fn number_field(ui: &mut Ui, text: &str, value: &mut f64) {
    ui.horizontal(|ui| {
        let label = ui.label(text);
        ui.add(egui::DragValue::new(value).max_decimals(6)).labelled_by(label.id);
    });
}

#[derive(Clone)]
struct MarkDraft {
    index: Option<usize>,
    original: Option<ChartAnnotation>,
    mark: ChartAnnotation,
}

fn mark_name(mark: &ChartAnnotation) -> &'static str {
    match mark {
        ChartAnnotation::ValueLine { .. } => "Value line",
        ChartAnnotation::Difference { .. } => "Difference arrow",
        ChartAnnotation::Cagr { .. } => "CAGR arrow",
    }
}

fn mark_editor(app: &mut SlideApp, ui: &mut Ui, id: Id, chart_id: u32, chart: &Chart) {
    ui.heading("Chart annotations");
    let key = id.with("mark-draft");
    let mut pending = ui.data(|data| data.get_temp::<MarkDraft>(key));
    let mut remove = None;
    for (index, mark) in chart.annotations.marks.iter().enumerate() {
        ui.push_id(index, |ui| {
            ui.horizontal_wrapped(|ui| {
                let description = describe_mark(mark, chart);
                ui.label(&description);
                let edit = ui.button("Edit");
                edit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Edit {description}")));
                if edit.clicked() {
                    pending = Some(MarkDraft { index: Some(index), original: Some(mark.clone()), mark: mark.clone() });
                }
                let button = ui.button("Remove");
                button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Remove {description}")));
                if button.clicked() {
                    remove = Some(index);
                }
            });
        });
    }
    if let Some(index) = remove {
        let mut next = chart.annotations.clone();
        next.marks.remove(index);
        if save(app, ui, id, chart_id, &next) {
            ui.data_mut(|data| data.remove::<MarkDraft>(key));
        }
        return;
    }
    if pending.is_none() {
        ui.menu_button("Add annotation", |ui| {
            let (from, to) = default_points(chart);
            for mark in [
                ChartAnnotation::ValueLine {
                    value: chart.axis_range(false).map_or(0.0, |(min, max)| f64::midpoint(min, max)),
                    label: String::new(),
                    anchor: None,
                },
                ChartAnnotation::Difference { from: from.clone(), to: to.clone() },
                ChartAnnotation::Cagr { from, to, years: 1.0 },
            ] {
                if ui.button(mark_name(&mark)).clicked() {
                    pending = Some(MarkDraft { index: None, original: None, mark });
                    ui.close();
                }
            }
        });
    }
    let Some(mut draft) = pending else { return };
    if draft.index.is_some_and(|index| chart.annotations.marks.get(index) != draft.original.as_ref()) {
        ui.data_mut(|data| data.remove::<MarkDraft>(key));
        return;
    }
    ui.separator();
    ui.strong(mark_name(&draft.mark));
    edit_mark(ui, key, chart, &mut draft.mark);
    let mut done = ui.button("Cancel").clicked();
    let input_error = point_error(&draft.mark, chart);
    if let Some(message) = input_error {
        ui.small(message);
    }
    if ui.add_enabled(input_error.is_none(), egui::Button::new(if draft.index.is_some() { "Save annotation" } else { "Add to chart" })).clicked() {
        let mut next = chart.annotations.clone();
        if let Some(index) = draft.index {
            if let Some(mark) = next.marks.get_mut(index) {
                *mark = draft.mark.clone();
            }
        } else {
            next.marks.push(draft.mark.clone());
        }
        done |= save(app, ui, id, chart_id, &next);
    }
    ui.data_mut(|data| {
        if done {
            data.remove::<MarkDraft>(key);
        } else {
            data.insert_temp(key, draft);
        }
    });
}

fn point_error(mark: &ChartAnnotation, chart: &Chart) -> Option<&'static str> {
    let (from, to) = match mark {
        ChartAnnotation::Difference { from, to } | ChartAnnotation::Cagr { from, to, .. } => (from, to),
        ChartAnnotation::ValueLine { .. } => return None,
    };
    if from == to {
        return Some("Choose two different chart points.");
    }
    let (Some((from_series, _, start)), Some((to_series, _, end))) = (chart.annotation_point(from), chart.annotation_point(to)) else {
        return Some("Choose two points with values.");
    };
    if chart.kind == deckcraft_model::chart::ChartType::Waterfall && (from_series != 0 || to_series != 0) {
        return Some("Choose points from the first waterfall series.");
    }
    if chart.on_secondary(&chart.series[from_series]) != chart.on_secondary(&chart.series[to_series]) {
        return Some("Choose points on the same value axis.");
    }
    if let ChartAnnotation::Cagr { years, .. } = mark {
        if *years <= 0.0 || !years.is_finite() {
            return Some("Enter a positive number of years.");
        }
        if ChartAnnotation::annual_growth(start, end, *years).is_none() {
            return Some("CAGR needs two positive values and a finite growth rate.");
        }
    }
    None
}

fn describe_mark(mark: &ChartAnnotation, chart: &Chart) -> String {
    let name = mark_name(mark);
    match mark {
        ChartAnnotation::ValueLine { value, label, anchor } => {
            let label = if let Some(point) = anchor {
                if chart.annotation_point(point).is_some() {
                    format!("{} · {}", point.series, point.category)
                } else {
                    "source point unavailable".into()
                }
            } else if label.is_empty() {
                chart.axis_label(false, *value)
            } else {
                label.clone()
            };
            format!("{name} · {label}")
        }
        ChartAnnotation::Difference { from, to } | ChartAnnotation::Cagr { from, to, .. } => {
            let missing = chart.annotation_point(from).is_none() || chart.annotation_point(to).is_none();
            if missing { format!("{name} · source point unavailable") } else { format!("{name} · {} → {}", from.category, to.category) }
        }
    }
}

fn edit_mark(ui: &mut Ui, id: Id, chart: &Chart, mark: &mut ChartAnnotation) {
    match mark {
        ChartAnnotation::ValueLine { value, label, anchor } => {
            if let Some(point) = anchor.as_ref() {
                ui.label(format!("Attached to {} · {}", point.series, point.category));
                if ui.button("Use fixed value").clicked() {
                    *anchor = None;
                }
            } else {
                number_field(ui, "Value", value);
            }
            let field = ui.label("Label");
            ui.add(egui::TextEdit::singleline(label).hint_text("Optional").char_limit(120)).labelled_by(field.id);
        }
        ChartAnnotation::Difference { from, to } | ChartAnnotation::Cagr { from, to, .. } => {
            let series = unique_names(chart.series.iter().map(|series| series.name.as_str()));
            let categories = unique_names(chart.categories.iter().map(String::as_str));
            for (title, point) in [("From", from), ("To", to)] {
                ui.label(title);
                selector(ui, id.with((title, "series")), "Series", &mut point.series, &series);
                selector(ui, id.with((title, "category")), "Category", &mut point.category, &categories);
            }
            if let ChartAnnotation::Cagr { years, .. } = mark {
                number_field(ui, "Years between points", years);
            }
        }
    }
}

fn default_points(chart: &Chart) -> (AnnotationPoint, AnnotationPoint) {
    let series = chart.series.first().map_or_else(String::new, |series| series.name.clone());
    let first = chart.categories.first().cloned().unwrap_or_default();
    let last = chart.categories.last().cloned().unwrap_or_default();
    (AnnotationPoint { series: series.clone(), category: first }, AnnotationPoint { series, category: last })
}

fn unique_names<'a>(names: impl Iterator<Item = &'a str> + Clone) -> Vec<&'a str> {
    let mut counts = HashMap::new();
    for name in names.clone() {
        *counts.entry(name).or_insert(0usize) += 1;
    }
    names.filter(|name| !name.is_empty() && counts.get(name) == Some(&1)).collect()
}

fn selector(ui: &mut Ui, id: Id, name: &str, selected: &mut String, choices: &[&str]) {
    egui::ComboBox::new(id, name)
        .selected_text(if selected.is_empty() { "Choose…" } else { selected.as_str() })
        .truncate()
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            let key = id.with("filter");
            let mut filter = ui.data(|data| data.get_temp::<String>(key)).unwrap_or_default();
            ui.add(egui::TextEdit::singleline(&mut filter).hint_text("Filter choices"));
            let needle = filter.to_lowercase();
            ui.data_mut(|data| data.insert_temp(key, filter));
            let mut matching = choices.iter().filter(|option| needle.is_empty() || option.to_lowercase().contains(&needle));
            for &option in matching.by_ref().take(200) {
                if ui.selectable_label(selected == option, option).clicked() {
                    *selected = option.to_owned();
                    ui.close();
                }
            }
            if matching.next().is_some() {
                ui.label("Filter to see more choices.");
            }
        });
}
