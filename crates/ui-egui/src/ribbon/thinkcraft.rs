//! ThinkCraft's additive ribbon entry point for offline visualizations.

use super::{Icon, SlideApp, Ui, big_button, enabled, group, json};

fn open(app: &mut SlideApp, tab: &str) {
    let _ = app.run("thinkcraft.open", json!({"tab": tab}));
}

pub(super) fn thinkcraft(app: &mut SlideApp, ui: &mut Ui) {
    group(ui, |ui| {
        let can_insert = enabled(app, "insert.chart");
        let button = big_button(ui, Icon::Chart, "New\nChart", can_insert).on_hover_text("Choose a chart type");
        crate::panels::thinkcraft::show_new_chart_menu(app, &button);
    });
    group(ui, |ui| {
        if big_button(ui, Icon::Table, "Data", true).on_hover_text("Open ThinkCraft data editing").clicked() {
            open(app, "Data");
        }
        if big_button(ui, Icon::ChartElements, "Chart", true).on_hover_text("Open ThinkCraft chart controls").clicked() {
            open(app, "Chart");
        }
        if big_button(ui, Icon::ChartStyles, "Labels and\nStyle", true).on_hover_text("Open ThinkCraft labels and style controls").clicked() {
            open(app, "Labels");
        }
        if big_button(ui, Icon::ChartElements, "Annotations", true).on_hover_text("Add axis breaks, arrows and value lines").clicked() {
            open(app, "Annotations");
        }
    });
    group(ui, |ui| {
        if big_button(ui, Icon::Link, "Link", true).on_hover_text("Open ThinkCraft workbook links").clicked() {
            open(app, "Link");
        }
    });
}
