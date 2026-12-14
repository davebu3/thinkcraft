//! End-to-end UI harness checks for the additive ThinkCraft ribbon and pane route.

use deckcraft_engine::Session;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::json;

use crate::{Services, SlideApp};

fn harness() -> Harness<'static, SlideApp> {
    harness_for(Session::with_new(), None)
}

fn harness_for(session: Session, initial_tab: Option<&str>) -> Harness<'static, SlideApp> {
    let mut app = SlideApp::new(session, Services::default());
    if let Some(tab) = initial_tab {
        app.ui.pane = Some("thinkcraft".into());
        app.ui.thinkcraft_tab = tab.into();
    }
    let mut h = Harness::builder().with_context_setup(crate::framework::install_headless).with_size(egui::vec2(1500.0, 900.0)).build_ui_state(
        |ui, app: &mut SlideApp| {
            app.logic(ui.ctx());
            app.ui(ui);
        },
        app,
    );
    h.run_steps(3);
    h
}

#[test]
fn thinkcraft_ribbon_link_button_opens_the_right_pane_on_link_tab() {
    let mut h = harness();
    h.get_by_label("ThinkCraft").click();
    h.run_steps(2);

    assert_eq!(h.state().ui.tab, "ThinkCraft");
    h.get_by_label("Link").click();
    h.run_steps(3);

    assert_eq!(h.state().ui.pane.as_deref(), Some("thinkcraft"));
    assert_eq!(h.state().ui.thinkcraft_tab, "Link");
}

#[test]
fn thinkcraft_new_chart_waits_for_a_type_before_inserting() {
    let mut h = harness();
    h.get_by_label("ThinkCraft").click();
    h.run_steps(2);
    h.get_by_label("New Chart").click();
    h.run_steps(2);

    let has_chart = |app: &SlideApp| {
        app.session
            .active()
            .unwrap()
            .doc
            .slides
            .iter()
            .any(|slide| slide.shapes.iter().any(|shape| matches!(shape.kind, deckcraft_model::ShapeKind::Chart(_))))
    };
    assert!(!has_chart(h.state()));
    h.get_by_label("Pie and hierarchy").click();
    h.run_steps(2);
    h.get_by_label("Pie").click();
    h.run_steps(3);

    let selected = h.state().session.active().unwrap().selection.shapes[0];
    assert_eq!(selected_chart(&h.state().session, u64::from(selected.0)).kind, deckcraft_model::chart::ChartType::Pie);
    assert_eq!(h.state().ui.thinkcraft_tab, "Data");
}

#[test]
fn thinkcraft_link_pane_resets_a_literal_field_override_to_latest_source() {
    let mut session = Session::with_new();
    let id = session.execute("insert.textBox", &json!({"text":"Revenue: 10"})).expect("insert text box")["id"].as_u64().unwrap();
    session.execute("text.edit", &json!({"id":id})).expect("edit text");
    session.execute("text.select", &json!({"anchor":[0,9],"caret":[0,11]})).expect("select value");
    session
        .execute(
            "thinkcraft.textFieldBind",
            &json!({
                "id":id,"fieldId":"tc-reset-1","value":"10",
                "binding":{"canonicalPath":"C:\\Data\\week.xlsx","workbookIdentity":"week-id","sheet":"Summary","range":"B4","revision":"old"}
            }),
        )
        .expect("bind source");
    session
        .edit(|doc, _| {
            let shape = doc
                .slides
                .iter_mut()
                .find_map(|slide| deckcraft_model::find_shape_mut(&mut std::sync::Arc::make_mut(slide).shapes, deckcraft_model::ShapeId(id as u32)))
                .unwrap();
            let run = shape
                .text
                .as_mut()
                .unwrap()
                .paragraphs
                .iter_mut()
                .flat_map(|paragraph| paragraph.runs.iter_mut())
                .find(|run| matches!(&run.kind, deckcraft_model::text::RunKind::Field { field } if field == "tc-reset-1"))
                .unwrap();
            run.text = "about 13".into();
            Ok(())
        })
        .unwrap();
    session
        .execute(
            "thinkcraft.textFieldRefresh",
            &json!({"id":id,"updates":[{
                "fieldId":"tc-reset-1","value":"15",
                "link":{"canonicalPath":"C:\\Data\\week.xlsx","workbookIdentity":"week-id","sheet":"Summary","range":"B4","revision":"new"}
            }]}),
        )
        .expect("refresh candidate");
    let mut h = harness_for(session, Some("Link"));

    h.get_by_label("Reset tc-reset-1 text to source").click();
    h.run_steps(3);

    let shape = h.state().session.active().unwrap().doc.slides.iter().flat_map(|slide| &slide.shapes).find(|shape| shape.id.0 == id as u32).unwrap();
    assert_eq!(shape.text.as_ref().unwrap().text(), "Revenue: 15");
}

#[test]
fn thinkcraft_chart_type_picker_keeps_existing_data_and_undoes() {
    let mut session = Session::with_new();
    session.execute("slide.new", &json!({"layout": "blank"})).expect("create slide");
    let chart_id = session.execute("insert.chart", &json!({"type": "column"})).expect("insert chart")["id"].as_u64().expect("chart id");
    session
        .execute(
            "chart.data",
            &json!({
                "id": chart_id,
                "categories": ["Q1", "Q2"],
                "series": [{"name": "Revenue", "values": [12.0, 18.0]}]
            }),
        )
        .expect("set chart data");
    let mut h = harness_for(session, Some("Chart"));

    h.get_by_label("Type").click();
    h.run_steps(2);
    h.get_by_label("Lines and areas").click();
    h.run_steps(2);
    h.get_by_label("Line with Markers").click();
    h.run_steps(3);

    let chart = selected_chart(&h.state().session, chart_id);
    assert_eq!(chart.kind, deckcraft_model::chart::ChartType::LineMarkers);
    assert_eq!(chart.categories, ["Q1", "Q2"]);
    assert_eq!(chart.series[0].name, "Revenue");
    assert_eq!(chart.series[0].values, [Some(12.0), Some(18.0)]);

    h.state_mut().run("edit.undo", json!({})).expect("undo chart type change");
    let chart = selected_chart(&h.state().session, chart_id);
    assert_eq!(chart.kind, deckcraft_model::chart::ChartType::Column);
    assert_eq!(chart.series[0].values, [Some(12.0), Some(18.0)]);
}

#[test]
fn thinkcraft_picker_offers_percent_stacked_area_for_complete_nonnegative_data() {
    let mut session = Session::with_new();
    session.execute("slide.new", &json!({"layout":"blank"})).expect("create slide");
    let chart_id = session
        .execute(
            "insert.chart",
            &json!({"type":"area","categories":["Q1","Q2"],"series":[
                {"name":"North","values":[2.0,0.0]}, {"name":"South","values":[3.0,0.0]}
            ]}),
        )
        .expect("insert chart")["id"]
        .as_u64()
        .expect("chart id");
    let mut h = harness_for(session, Some("Chart"));

    h.get_by_label("Type").click();
    h.run_steps(2);
    h.get_by_label("Lines and areas").click();
    h.run_steps(2);
    h.get_by_label("100% Stacked Area").click();
    h.run_steps(3);

    let chart = selected_chart(&h.state().session, chart_id);
    assert_eq!(chart.kind, deckcraft_model::chart::ChartType::PercentArea);
    assert_eq!(chart.categories, ["Q1", "Q2"]);
    assert_eq!(chart.series[0].values, [Some(2.0), Some(0.0)], "the editor retains raw values");
}

#[test]
fn thinkcraft_combo_chart_exposes_per_series_type_and_secondary_axis() {
    let mut session = Session::with_new();
    session.execute("slide.new", &json!({"layout":"blank"})).expect("create slide");
    let chart_id = session.execute("insert.chart", &json!({"type":"column"})).expect("insert chart")["id"].as_u64().expect("chart id");
    session
        .execute(
            "chart.data",
            &json!({
                "id":chart_id,
                "categories":["Q1","Q2"],
                "series":[{"name":"Revenue","values":[10.0,12.0]},{"name":"Margin","values":[0.2,0.25]}]
            }),
        )
        .expect("set chart data");
    let mut h = harness_for(session, Some("Chart"));

    h.get_by_label("Type").click();
    h.run_steps(2);
    h.get_by_label("Waterfall and specialty").click();
    h.run_steps(2);
    h.get_by_label("Combo").click();
    h.run_steps(3);
    h.get_by_label("Series 2 type").click();
    h.run_steps(2);
    h.get_by_label("Line with Markers").click();
    h.run_steps(3);
    h.get_by_label("Series 2 on secondary axis").click();
    h.run_steps(3);

    let chart = selected_chart(&h.state().session, chart_id);
    assert_eq!(chart.kind, deckcraft_model::chart::ChartType::Combo);
    assert_eq!(chart.series[1].kind, Some(deckcraft_model::chart::ChartType::LineMarkers));
    assert!(chart.series[1].secondary_axis);
    assert_eq!(chart.series[1].values, [Some(0.2), Some(0.25)]);
}

#[test]
fn thinkcraft_chart_annotations_can_be_added_and_removed_from_the_pane() {
    let mut session = Session::with_new();
    let chart_id = session.execute("insert.chart", &json!({"type":"column"})).expect("insert chart")["id"].as_u64().expect("chart id");
    let mut h = harness_for(session, Some("Annotations"));

    h.get_by_label("Add annotation").click();
    h.run_steps(2);
    h.get_by_label("Value line").click();
    h.run_steps(2);
    h.get_by_label("Add to chart").click();
    h.run_steps(3);

    use deckcraft_model::chart::ChartAnnotation;
    let chart = selected_chart(&h.state().session, chart_id);
    let [ChartAnnotation::ValueLine { value, .. }] = chart.annotations.marks.as_slice() else { panic!("expected a value line") };
    h.get_by_label(&format!("Remove Value line · {}", chart.axis_label(false, *value))).click();
    h.run_steps(3);
    assert!(selected_chart(&h.state().session, chart_id).annotations.is_empty());
}

#[test]
fn workbook_link_metadata_and_values_are_one_undoable_chart_edit() {
    let mut session = Session::with_new();
    session.execute("slide.new", &json!({"layout": "blank"})).expect("create slide");
    let chart_id = session.execute("insert.chart", &json!({"type": "column"})).expect("insert chart")["id"].as_u64().expect("chart id");
    session
        .execute(
            "chart.data",
            &json!({
                "id": chart_id,
                "categories": ["FY26"],
                "series": [{"name": "Revenue", "values": [42.0]}],
                "offlinevizLink": {
                    "schemaVersion": 1,
                    "canonicalPath": "C:\\Data\\weekly.xlsx",
                    "sheet": "Summary",
                    "range": "A1:B2",
                    "revision": "sha256:test"
                }
            }),
        )
        .expect("apply linked chart data");
    let shape = session.active().and_then(|document| document.shape(deckcraft_model::ShapeId(chart_id as u32))).expect("linked chart shape");
    assert!(shape.tags.iter().any(|(name, value)| name == "thinkcraft.workbookLink.v1" && value.contains("sha256:test")));
    assert_eq!(selected_chart(&session, chart_id).series[0].values, [Some(42.0)]);

    session
        .execute("chart.linkAttempt", &json!({"id": chart_id, "attempt": {"status": "failed", "reason": "source is unavailable"}}))
        .expect("record failed refresh attempt");
    let shape = session.active().and_then(|document| document.shape(deckcraft_model::ShapeId(chart_id as u32))).expect("chart after failed attempt");
    let link = shape.tags.iter().find(|(name, _)| name == "thinkcraft.workbookLink.v1").map(|(_, value)| value).expect("link metadata");
    let link: serde_json::Value = serde_json::from_str(link).expect("parse link metadata");
    assert_eq!(link["revision"], "sha256:test");
    assert_eq!(link["lastAttempt"]["status"], "failed");
    assert_eq!(selected_chart(&session, chart_id).series[0].values, [Some(42.0)]);

    session.execute("edit.undo", &json!({})).expect("undo failed refresh record");
    session.execute("edit.undo", &json!({})).expect("undo linked data");
    let shape = session.active().and_then(|document| document.shape(deckcraft_model::ShapeId(chart_id as u32))).expect("chart after undo");
    assert!(!shape.tags.iter().any(|(name, _)| name == "thinkcraft.workbookLink.v1"));
    assert_ne!(selected_chart(&session, chart_id).series[0].values, [Some(42.0)]);
}

#[test]
fn chart_number_formats_change_display_only_and_undo_together() {
    let mut session = Session::with_new();
    session.execute("slide.new", &json!({"layout": "blank"})).expect("create slide");
    let chart_id = session.execute("insert.chart", &json!({"type": "column"})).expect("insert chart")["id"].as_u64().expect("chart id");
    session
        .execute("chart.data", &json!({"id":chart_id,"categories":["Q1"],"series":[{"name":"Margin","values":[0.256]}]}))
        .expect("set chart values");
    session.execute("chart.options", &json!({"id":chart_id,"numberFormat":"0.0%","yFormat":"$#,##0.00"})).expect("set number formats");

    let chart = selected_chart(&session, chart_id);
    assert_eq!(chart.series[0].number_format.as_deref(), Some("0.0%"));
    assert_eq!(chart.y_format.as_deref(), Some("$#,##0.00"));
    assert_eq!(chart.data_label(&chart.series[0], 0.256), "25.6%");
    assert_eq!(chart.series[0].values, [Some(0.256)], "formatting must not change raw linked values");

    session.execute("edit.undo", &json!({})).expect("undo number format change");
    let chart = selected_chart(&session, chart_id);
    assert_eq!(chart.series[0].number_format, None);
    assert_eq!(chart.y_format, None);
    assert_eq!(chart.series[0].values, [Some(0.256)]);
}

#[test]
fn chart_theme_and_custom_text_colors_are_undoable_style_edits() {
    let mut session = Session::with_new();
    session.execute("slide.new", &json!({"layout": "blank"})).expect("create slide");
    let chart_id = session.execute("insert.chart", &json!({"type": "column"})).expect("insert chart")["id"].as_u64().expect("chart id");
    session.execute("chart.options", &json!({"id":chart_id,"textColor":"accent2"})).expect("apply theme color");
    let chart = selected_chart(&session, chart_id);
    assert!(chart.text_color.is_some());
    session.execute("chart.options", &json!({"id":chart_id,"textColor":"#12AB34"})).expect("apply custom color");
    assert!(selected_chart(&session, chart_id).text_color.is_some());
    session.execute("edit.undo", &json!({})).expect("undo custom color");
    session.execute("edit.undo", &json!({})).expect("undo theme color");
    assert!(selected_chart(&session, chart_id).text_color.is_none());
}

fn selected_chart(session: &Session, id: u64) -> deckcraft_model::Chart {
    let document = session.active().expect("active document");
    let shape = document.shape(deckcraft_model::ShapeId(id as u32)).expect("chart shape");
    let deckcraft_model::ShapeKind::Chart(chart) = &shape.kind else { panic!("selected shape is not a chart") };
    (**chart).clone()
}
