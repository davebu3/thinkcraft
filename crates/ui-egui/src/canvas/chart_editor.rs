//! Selecting and formatting the chart's own elements on the slide.

use std::sync::Arc;

use deckcraft_engine::DocState;
use deckcraft_geom::{Affine, Point, Rect as ChartRect};
use deckcraft_model::chart::{
    AnnotationLabelPosition, AnnotationPoint, AxisBreak, Chart, ChartAnnotation, ChartElement, ChartElementStyle, ChartType,
};
use deckcraft_model::{Shape, ShapeId, ShapeKind};
use deckcraft_render::ChartEditLayout;
use egui::{Id, Pos2, Rect, Ui, pos2, vec2};
use serde_json::{Value, json};

use super::{Hit, SlideApp, Target, Tokens, ToolKind, Xf};

mod snap;

const WORKBOOK_LINK: &str = "thinkcraft.workbookLink.v1";

#[derive(Clone, Copy, PartialEq, Eq)]
struct TargetChart {
    document: u64,
    slide: usize,
    shape: ShapeId,
}

#[derive(Clone, Default)]
struct Editor {
    chart: Option<TargetChart>,
    revision: u64,
    layout: Option<Arc<ChartEditLayout>>,
    selected: Option<ChartElement>,
    region: Option<usize>,
    draft: Option<Draft>,
    drag: Option<Grab>,
    filter: String,
    error: Option<String>,
}

#[derive(Clone, Copy)]
struct Grab {
    start: Point,
    screen: Pos2,
    region: Option<usize>,
    snap: Option<snap::Drag>,
}

#[derive(Clone, Default)]
struct Draft {
    style: ChartElementStyle,
    value: Option<f64>,
    text: Option<String>,
    mark: Option<ChartAnnotation>,
    axis_break: Option<AxisBreak>,
}

impl Draft {
    fn new(chart: &Chart, target: ChartElement) -> Self {
        use ChartElement::*;
        let mut draft = Self { style: chart.element_style(target).cloned().unwrap_or_default(), ..Default::default() };
        match target {
            Title => draft.text = chart.title.clone(),
            AxisTitle { vertical } => draft.text = if vertical { chart.axis_titles.1.clone() } else { chart.axis_titles.0.clone() },
            Point { series, point } => draft.value = chart.series.get(series).and_then(|line| line.values.get(point)).copied().flatten(),
            Annotation { index } | AnnotationLabel { index } => draft.mark = chart.annotations.marks.get(index).cloned(),
            AxisBreak => draft.axis_break = chart.annotations.axis_break,
            _ => {}
        }
        draft
    }
}

#[derive(Clone)]
struct Edit {
    command: &'static str,
    params: Value,
}

impl Edit {
    fn style(id: ShapeId, element: ChartElement, style: &ChartElementStyle) -> Self {
        Self { command: "chart.elementStyle", params: json!({"id": id.0, "element": element, "style": style}) }
    }

    fn value(id: ShapeId, element: ChartElement, value: f64) -> Self {
        Self { command: "chart.elementValue", params: json!({"id": id.0, "element": element, "value": value}) }
    }

    fn mark(id: ShapeId, chart: &Chart, index: usize, mark: ChartAnnotation) -> Option<Self> {
        let mut annotations = chart.annotations.clone();
        *annotations.marks.get_mut(index)? = mark;
        Some(Self { command: "chart.annotations", params: json!({"id": id.0, "annotations": annotations}) })
    }
}

fn chart_transform(st: &DocState, shapes: &[Shape], id: ShapeId, parent: Affine, depth: usize) -> Option<(Affine, ChartRect)> {
    if depth > 32 {
        return None;
    }
    for shape in shapes {
        if shape.hidden || shape.locked {
            continue;
        }
        let x = deckcraft_engine::cmd::xfrm_of(&st.doc, &st.selection, shape);
        if shape.id == id {
            let m = parent * x.affine();
            return (x.w > 0.0 && x.h > 0.0 && x.is_finite() && m.determinant().abs() > 1e-9).then_some((m, ChartRect::new(0.0, 0.0, x.w, x.h)));
        }
        if let ShapeKind::Group { children, child } = &shape.kind {
            let ch = ChartRect::new(child.x, child.y, child.x + child.w, child.y + child.h);
            let group = parent * deckcraft_geom::group_child_affine(&x, ch);
            if let Some(found) = chart_transform(st, children, id, group, depth + 1) {
                return Some(found);
            }
        }
    }
    None
}

/// An already selected group can be opened on a visible chart member with a double click.
fn group_chart_at(st: &DocState, shapes: &[Shape], p: Point, depth: usize) -> Option<ShapeId> {
    if depth > 32 {
        return None;
    }
    for shape in shapes.iter().rev().filter(|shape| !shape.hidden && !shape.locked) {
        let x = deckcraft_engine::cmd::xfrm_of(&st.doc, &st.selection, shape);
        if let ShapeKind::Group { children, child } = &shape.kind {
            let ch = ChartRect::new(child.x, child.y, child.x + child.w, child.y + child.h);
            let local = deckcraft_geom::group_child_affine(&x, ch).inverse() * p;
            if let Some(found) = group_chart_at(st, children, local, depth + 1) {
                return Some(found);
            }
        }
        let local = x.affine().inverse() * p;
        if local.x >= 0.0 && local.y >= 0.0 && local.x <= x.w && local.y <= x.h {
            return matches!(&shape.kind, ShapeKind::Chart(chart) if !chart.verbatim).then_some(shape.id);
        }
    }
    None
}

fn corners(bounds: ChartRect, transform: Affine, xf: Xf) -> [Pos2; 4] {
    [Point::new(bounds.x0, bounds.y0), Point::new(bounds.x1, bounds.y0), Point::new(bounds.x1, bounds.y1), Point::new(bounds.x0, bounds.y1)]
        .map(|p| xf.to_screen(transform * p))
}

/// A double click on group `id` selects the chart inside it under the pointer, so that chart's
/// elements can be edited next. Returns whether it did.
fn select_group_chart(app: &mut SlideApp, response: &egui::Response, xf: Xf, id: ShapeId) -> bool {
    let Some(st) = app.session.active() else { return false };
    let Some(shape) = st.shape(id).filter(|shape| matches!(shape.kind, ShapeKind::Group { .. })) else { return false };
    let child = if response.double_clicked()
        && let Some(p) = response.interact_pointer_pos().map(|p| xf.to_slide(p))
        && matches!(app.session.hit_test(p, 4.0 / f64::from(xf.scale)), Some(Hit::Shape { id: hit, .. }) if hit == id)
    {
        group_chart_at(st, std::slice::from_ref(shape), p, 0)
    } else {
        None
    };
    let Some(child) = child else { return false };
    app.session.set_tool(ToolKind::Select);
    let _ = app.run("edit.select", json!({"ids": [child.0]}));
    true
}

/// Whether chart elements can be edited now: the select tool is on and no painter, modal dialog or
/// command palette is in the way.
fn editing_available(app: &SlideApp) -> bool {
    matches!(app.session.tool.kind, ToolKind::Select)
        && app.session.painter.is_none()
        && app.session.anim_painter.is_none()
        && app.dialog.as_ref().is_none_or(|dialog| !dialog.modal())
        && app.palette.is_none()
}

impl Editor {
    /// The editor state for `chart` at document `revision`: a fresh state for another chart, and
    /// this one without its layout, hit region, draft and drag once the document has changed.
    fn for_chart(self, chart: TargetChart, revision: u64) -> Self {
        let mut state = if self.chart == Some(chart) { self } else { Editor { chart: Some(chart), ..Default::default() } };
        if state.revision != revision {
            state.revision = revision;
            state.layout = None;
            state.region = None;
            state.draft = None;
            state.drag = None;
        }
        state
    }
}

fn allow_value_edits(shape: &Shape, chart: &Chart) -> bool {
    chart.supports_element_values() && !shape.tags.iter().any(|(tag, _)| tag.eq_ignore_ascii_case(WORKBOOK_LINK))
}

/// Returns true while chart-element editing owns the pointer, so the regular selection and
/// slide-transform tools cannot move the whole chart in the same gesture.
pub(super) fn show(app: &mut SlideApp, ui: &mut Ui, response: &egui::Response, painter: &egui::Painter, xf: Xf, tokens: &Tokens) -> bool {
    let state_id = ui.scope_id().with("chart-editor");
    let enabled = editing_available(app);
    let Some(st) = app.session.active().filter(|st| enabled && st.selection.target == Target::Slides && st.selection.text.is_none()) else {
        ui.data_mut(|data| data.remove::<Editor>(state_id));
        return false;
    };
    let [id] = st.selection.shapes.as_slice() else {
        ui.data_mut(|data| data.remove::<Editor>(state_id));
        return false;
    };
    let id = *id;
    let Some(shape) = st.shape(id).filter(|shape| !shape.locked && !shape.hidden) else { return false };
    let mods = super::mods(ui);
    let plain = !mods.shift && !mods.alt && !mods.cmd && app.eyedropper.is_none();
    if !matches!(shape.kind, ShapeKind::Chart(_)) {
        ui.data_mut(|data| data.remove::<Editor>(state_id));
        return plain && select_group_chart(app, response, xf, id);
    }
    let ShapeKind::Chart(chart) = &shape.kind else { return false };
    if chart.verbatim {
        return false;
    }
    let Some((transform, frame)) = chart_transform(st, st.shapes(), id, Affine::IDENTITY, 0) else { return false };
    let chart_bounds = Rect::from_points(&corners(frame, transform, xf));
    let chart_id = TargetChart { document: st.uid, slide: st.selection.slide, shape: id };
    let state = ui.data(|data| data.get_temp::<Editor>(state_id)).unwrap_or_default();
    let mut state = state.for_chart(chart_id, st.revision);
    let before = state.selected;
    let canvas = response.rect.intersect(ui.clip_rect());
    let office = app.session.tool.dragging();
    let input = pointer_state(ui);
    let enter = before.is_none() && response.has_focus() && !office && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let open = before.is_none() && !office && plain && (edit_button(ui, canvas, chart_bounds) || enter);
    let press = response.hovered()
        && plain
        && !office
        && input.pressed
        && input.position.is_some_and(|p| !app.ui.ruler || (p.x >= canvas.left() + 16.0 && p.y >= canvas.top() + 16.0));
    if (open || press || state.selected.is_some()) && state.layout.is_none() {
        state.layout = st.doc.slides.get(chart_id.slide).and_then(|slide| deckcraft_render::chart_edit_layout(&st.doc, slide, shape)).map(Arc::new);
    }
    let Some(layout) = state.layout.as_ref().cloned() else {
        ui.data_mut(|data| data.insert_temp(state_id, state));
        return false;
    };
    let mut edit = None;
    let mut focus = open;
    let mut handled = open;
    let mut ghost = None;
    let mut preview_value = None;
    let mut snap_preview = None;
    let view = snap::View { transform, xf };
    let unlinked = allow_value_edits(shape, chart);
    if plain
        && (state.selected.is_some() || state.drag.is_some())
        && !egui::Popup::is_any_open(ui.ctx())
        && crate::framework::escape_pressed(ui.ctx())
    {
        let dragging = state.drag.take().is_some();
        if !dragging {
            select(&mut state, None, None);
        }
        crate::framework::focus_document(ui.ctx());
        handled = true;
    } else if let Some(grab) = state.drag {
        handled = true;
        if let Some(pos) = input.position.filter(|p| canvas.contains(*p) && p.distance(grab.screen) >= 4.0) {
            let delta = transform.inverse() * xf.to_slide(pos) - grab.start;
            if let Some(mode) = grab.snap {
                let target = mode.drop_at(chart, id, &layout, pos, view);
                if input.down {
                    snap_preview = target.map(|target| target.at);
                } else {
                    edit = target.and_then(|target| target.edit);
                }
            } else if let Some(region) = grab.region.and_then(|index| layout.elements.get(index))
                && (region.element != ChartElement::AxisBreak || snap::near_value_axis(&layout, pos, view))
            {
                if !input.down {
                    edit = drag_edit(chart, id, region, delta, unlinked);
                } else if drag_available(region, unlinked) {
                    ghost = Some(delta);
                    preview_value = region.value_delta(delta.x, delta.y);
                }
            }
            if input.down {
                ui.ctx().request_repaint();
            }
        }
        if !input.down {
            state.drag = None;
        }
    } else if open {
        select(&mut state, Some(ChartElement::ChartArea), None);
    } else if press && let Some(pos) = input.position {
        let p = xf.to_slide(pos);
        let tolerance = 4.0 / f64::from(xf.scale);
        let local = transform.inverse() * p;
        let local_tol = (transform.inverse() * (p + deckcraft_geom::Vec2::new(tolerance, 0.0)) - local)
            .hypot()
            .max((transform.inverse() * (p + deckcraft_geom::Vec2::new(0.0, tolerance)) - local).hypot());
        let visible = chart_visible_at(&app.session, st, id, p, tolerance);
        if visible && let Some((index, mode)) = before.and_then(|element| snap::handle(&layout, element, pos, view)) {
            select(&mut state, Some(ChartElement::Annotation { index }), None);
            state.drag = Some(Grab { start: local, screen: pos, region: None, snap: Some(mode) });
            focus = true;
            handled = true;
        } else if visible
            && let Some(region) = layout.hit(local, local_tol)
            && (before.is_some() || !matches!(region.element, ChartElement::ChartArea | ChartElement::PlotArea))
        {
            let index = layout.elements.iter().position(|candidate| std::ptr::eq(candidate, region));
            select(&mut state, Some(region.element), index);
            state.drag =
                Some(Grab { start: local, screen: pos, region: index, snap: snap::Drag::from_element(chart, &layout, region.element, pos, view) });
            focus = true;
            handled = true;
        } else if before.is_some() {
            select(&mut state, None, None);
        }
    }
    if let Some(selected) = state.selected {
        if let (Some(value), Some(pointer)) = (preview_value, input.position) {
            let at = pointer + vec2(12.0, 18.0);
            let font = crate::theme::font(13.0);
            let text = format!("{value:.3}");
            let galley = painter.layout_no_wrap(text, font, tokens.text);
            painter.rect_filled(Rect::from_min_size(at, galley.size()).expand(4.0), 4.0, tokens.card);
            painter.galley(at, galley, tokens.text);
        }
        let bounds = state
            .region
            .and_then(|index| layout.elements.get(index))
            .or_else(|| layout.elements.iter().find(|r| r.element == selected))
            .map_or(frame, |r| r.bounds);
        draw_outline(painter, xf, tokens, transform, bounds, ghost);
        if let Some(mark) = snap::annotation_index(selected).and_then(|index| layout.annotations.get(&index)) {
            if let Some(endpoints) = mark.endpoints {
                for anchor in endpoints {
                    painter.circle(view.screen(anchor), 4.5, tokens.handle_fill, egui::Stroke::new(1.8, tokens.contextual));
                }
            }
            if matches!(state.drag.and_then(|grab| grab.snap), Some(snap::Drag::Label { .. })) {
                for slot in mark.label_slots {
                    painter.circle(view.screen(slot), 4.0, tokens.handle_fill, egui::Stroke::new(1.5, tokens.contextual));
                }
            }
        }
        if let Some(target) = snap_preview {
            painter.circle(view.screen(target), 8.0, tokens.handle_fill, egui::Stroke::new(2.2, tokens.contextual));
            painter.circle_filled(view.screen(target), 2.5, tokens.contextual);
        }
        let panel = Panel { app, anchor: chart_bounds, canvas, id, chart, unlinked, layout: &layout };
        let response = panel.show(ui, state_id, &mut state, focus);
        edit = edit.or(response);
    }
    if let Some(edit) = edit {
        state.error = app.run(edit.command, edit.params).err();
    }
    ui.data_mut(|data| data.insert_temp(state_id, state));
    handled
}

struct PointerState {
    position: Option<Pos2>,
    pressed: bool,
    down: bool,
}

fn pointer_state(ui: &Ui) -> PointerState {
    ui.input(|i| PointerState { position: i.pointer.interact_pos(), pressed: i.pointer.primary_pressed(), down: i.pointer.primary_down() })
}

fn select(state: &mut Editor, selected: Option<ChartElement>, region: Option<usize>) {
    if state.selected != selected {
        state.selected = selected;
        state.draft = None;
        state.error = None;
    }
    state.region = region;
}

fn chart_visible_at(session: &deckcraft_engine::Session, st: &DocState, id: ShapeId, p: Point, tolerance: f64) -> bool {
    match session.hit_test(p, tolerance) {
        Some(Hit::Shape { id: hit, .. }) if hit == id => true,
        Some(Hit::Shape { id: hit, .. }) => st
            .shape(hit)
            .is_some_and(|shape| matches!(shape.kind, ShapeKind::Group { .. }) && group_chart_at(st, std::slice::from_ref(shape), p, 0) == Some(id)),
        _ => false,
    }
}

fn edit_button(ui: &mut Ui, canvas: Rect, chart: Rect) -> bool {
    let width = 130.0_f32.min(canvas.width());
    if width < 72.0 || canvas.height() < 40.0 || !canvas.intersects(chart.expand(30.0)) {
        return false;
    }
    let x = (chart.right() - width).clamp(canvas.left(), canvas.right() - width);
    let y = (chart.top() - 30.0).clamp(canvas.top() + 5.0, canvas.bottom() - 27.0);
    let button = egui::Button::new("Edit elements").frame(true).stroke(egui::Stroke::new(1.0, ui.visuals().weak_text_color()));
    ui.put(Rect::from_min_size(pos2(x, y), vec2(width, 23.0)), button).on_hover_text("Edit chart elements (Enter)").clicked()
}

fn draw_outline(painter: &egui::Painter, xf: Xf, tokens: &Tokens, transform: Affine, bounds: ChartRect, ghost: Option<deckcraft_geom::Vec2>) {
    let offset = ghost.map_or(Affine::IDENTITY, Affine::translate);
    let points = corners(bounds.inflate(1.0, 1.0), transform * offset, xf);
    for i in 0..4 {
        let edge = [points[i], points[(i + 1) % 4]];
        painter.line_segment(edge, egui::Stroke::new(3.5, tokens.handle_fill));
        painter.line_segment(edge, egui::Stroke::new(1.6, tokens.contextual));
    }
}

fn drag_edit(chart: &Chart, id: ShapeId, region: &deckcraft_render::ChartRegion, delta: deckcraft_geom::Vec2, unlinked: bool) -> Option<Edit> {
    let element = region.element;
    match element {
        ChartElement::Point { .. } => {
            let value = region.value_delta(delta.x, delta.y)?;
            unlinked.then(|| Edit::value(id, element, value))
        }
        ChartElement::AxisBreak => {
            let value = region.value_delta(delta.x, delta.y)?;
            let mut annotations = chart.annotations.clone();
            annotations.axis_break = Some(match annotations.axis_break? {
                AxisBreak::Trim { .. } => AxisBreak::Trim { minimum: value },
                AxisBreak::Skip { from, to } => {
                    let change = value - from.midpoint(to);
                    AxisBreak::Skip { from: from + change, to: to + change }
                }
            });
            Some(Edit { command: "chart.annotations", params: json!({"id": id.0, "annotations": annotations}) })
        }
        _ if movable(element) => {
            let mut style = chart.element_style(element).cloned().unwrap_or_default();
            let [x, y] = style.offset.unwrap_or_default();
            style.offset = Some([(x + delta.x).clamp(-4096.0, 4096.0), (y + delta.y).clamp(-4096.0, 4096.0)]);
            Some(Edit::style(id, element, &style))
        }
        _ => None,
    }
}

fn drag_available(region: &deckcraft_render::ChartRegion, unlinked: bool) -> bool {
    match region.element {
        ChartElement::Point { .. } => unlinked && region.value_delta(0.0, 0.0).is_some(),
        ChartElement::AxisBreak => region.value_delta(0.0, 0.0).is_some(),
        element => movable(element),
    }
}

fn movable(element: ChartElement) -> bool {
    use ChartElement::*;
    matches!(element, Title | Legend | LegendEntry { .. } | AxisTitle { .. } | CategoryLabel { .. } | DataLabel { .. })
}

fn text_style(element: ChartElement) -> bool {
    use ChartElement::*;
    matches!(
        element,
        Title
            | Legend
            | LegendEntry { .. }
            | CategoryAxis
            | ValueAxis { .. }
            | AxisTitle { .. }
            | CategoryLabel { .. }
            | DataLabel { .. }
            | AnnotationLabel { .. }
    )
}

fn size_field(chart: &Chart, element: ChartElement) -> Option<&'static str> {
    use ChartElement::*;
    if text_style(element) {
        return Some("Font size");
    }
    match element {
        AxisBreak | Annotation { .. } | Gridlines => Some("Line width"),
        Series { series } | Point { series, .. } => {
            let kind = chart.series.get(series).map_or(chart.kind, |s| chart.series_kind(s));
            match kind {
                ChartType::Column
                | ChartType::StackedColumn
                | ChartType::PercentColumn
                | ChartType::Bar
                | ChartType::StackedBar
                | ChartType::PercentBar
                | ChartType::Waterfall => Some("Bar width"),
                ChartType::Line
                | ChartType::LineMarkers
                | ChartType::StackedLine
                | ChartType::Area
                | ChartType::StackedArea
                | ChartType::PercentArea
                | ChartType::Scatter
                | ChartType::Bubble
                | ChartType::Radar
                | ChartType::FilledRadar => Some(if matches!(element, Point { .. }) { "Marker size" } else { "Line width" }),
                _ => None,
            }
        }
        _ => None,
    }
}

fn element_name(chart: &Chart, element: ChartElement) -> String {
    use ChartElement::*;
    let category = |i: usize| chart.categories.get(i).filter(|label| !label.is_empty()).cloned().unwrap_or_else(|| format!("Point {}", i + 1));
    let series_name = |i: usize| {
        chart.series.get(i).filter(|series| !series.name.is_empty()).map(|series| series.name.clone()).unwrap_or_else(|| format!("Series {}", i + 1))
    };
    match element {
        ChartArea => "Chart area".into(),
        PlotArea => "Plot area".into(),
        Title => "Chart title".into(),
        Legend => "Legend".into(),
        LegendEntry { index } => {
            let entry = match chart.kind {
                ChartType::Pie | ChartType::Doughnut => category(index),
                ChartType::Waterfall => ["Increase", "Decrease", "Total"].get(index).copied().unwrap_or("Entry").into(),
                _ => series_name(index),
            };
            format!("Legend: {entry}")
        }
        CategoryAxis => "Category axis".into(),
        ValueAxis { secondary: false } => "Value axis".into(),
        ValueAxis { secondary: true } => "Secondary value axis".into(),
        AxisTitle { vertical: true } => "Vertical axis title".into(),
        AxisTitle { vertical: false } => "Horizontal axis title".into(),
        CategoryLabel { index } => format!("Category label: {}", category(index)),
        Gridlines => "Gridlines".into(),
        Series { series } => format!("Series: {}", series_name(series)),
        Point { series, point } => format!("{} · {}", series_name(series), category(point)),
        DataLabel { series, point } => format!("Data label: {} · {}", series_name(series), category(point)),
        Annotation { index } | AnnotationLabel { index } => {
            let kind = match chart.annotations.marks.get(index) {
                Some(ChartAnnotation::ValueLine { .. }) => "Value line",
                Some(ChartAnnotation::Difference { .. }) => "Difference arrow",
                Some(ChartAnnotation::Cagr { .. }) => "CAGR arrow",
                None => "Annotation",
            };
            if matches!(element, AnnotationLabel { .. }) { format!("{kind} label {}", index + 1) } else { format!("{kind} {}", index + 1) }
        }
        AxisBreak => "Axis break".into(),
    }
}

struct Panel<'a> {
    app: &'a SlideApp,
    canvas: Rect,
    anchor: Rect,
    id: ShapeId,
    chart: &'a Chart,
    unlinked: bool,
    layout: &'a ChartEditLayout,
}

impl Panel<'_> {
    fn show(&self, ui: &Ui, id: Id, state: &mut Editor, focus: bool) -> Option<Edit> {
        let width = 235.0_f32.min(self.canvas.width() - 16.0).max(100.0);
        let y = (self.anchor.top() + 2.0).max(self.canvas.top() + 8.0);
        let x = if self.canvas.right() - self.anchor.right() >= width + 25.0 {
            self.anchor.right() + 12.0
        } else if self.anchor.left() - self.canvas.left() >= width + 25.0 {
            self.anchor.left() - width - 24.0
        } else {
            self.canvas.right() - width - 23.0
        };
        let mut edit = None;
        let mut close = false;
        egui::Area::new(id.with("panel")).fixed_pos(pos2(x, y)).constrain_to(self.canvas.shrink(5.0)).order(egui::Order::Foreground).show(
            ui.ctx(),
            |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(width);
                    ui.horizontal(|ui| {
                        ui.strong("Chart element");
                        close = ui.button("Close").clicked();
                    });
                    let Some(mut element) = state.selected else { return };
                    let selector = egui::ComboBox::new(id.with("element"), "")
                        .selected_text(element_name(self.chart, element))
                        .width(width - 4.0)
                        .truncate()
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                        .show_ui(ui, |ui| element_picker(ui, self.chart, self.layout, &mut element, &mut state.filter));
                    selector.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Chart element"));
                    if focus {
                        selector.response.request_focus();
                    }
                    if state.selected != Some(element) {
                        select(state, Some(element), None);
                    }
                    let max_height = (self.canvas.height() - 110.0).clamp(100.0, 340.0);
                    let draft = state.draft.get_or_insert_with(|| Draft::new(self.chart, element));
                    egui::ScrollArea::vertical().id_salt(id.with(element)).min_scrolled_height(max_height).max_height(max_height).show(ui, |ui| {
                        self.format(ui, element, &mut draft.style);
                        self.content(ui, element, draft, &mut edit);
                    });
                    self.format_actions(ui, element, &mut draft.style, &mut edit);
                    if let Some(error) = &state.error {
                        ui.colored_label(ui.visuals().error_fg_color, error);
                    }
                });
            },
        );
        if close {
            select(state, None, None);
            state.drag = None;
            crate::framework::focus_document(ui.ctx());
        }
        edit
    }

    fn format(&self, ui: &mut Ui, element: ChartElement, style: &mut ChartElementStyle) {
        let chart = self.chart;
        let scheme = self
            .app
            .session
            .active()
            .and_then(|st| {
                let slide = st.doc.slides.get(st.selection.slide)?;
                Some(deckcraft_model::resolve::Ctx::for_slide(&st.doc, slide)?.master.scheme())
            })
            .unwrap_or_else(|| deckcraft_model::Theme::default().colors);
        ui.horizontal(|ui| {
            let label =
                if matches!(element, ChartElement::ChartArea | ChartElement::PlotArea | ChartElement::Point { .. }) { "Fill" } else { "Color" };
            let color = crate::widgets::drop_button(ui, label, vec2(73.0, 23.0), true);
            crate::widgets::color_popup(&color).show(|ui| {
                if let Some(chosen) = crate::widgets::color_grid(ui, &scheme, Some("Automatic color")) {
                    style.color = chosen;
                }
            });
            if let Some(current) = &style.color {
                let rgba = current.resolve(&scheme, None);
                let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, 2.0, crate::theme::to_color32(rgba));
            }
        });
        if text_style(element) {
            let font = style.font.clone();
            crate::widgets::dropdown(ui, "Font", font.as_deref().unwrap_or("Theme font"), 160.0, true, |ui| {
                if ui.button("Theme font").clicked() {
                    style.font = None;
                    ui.close();
                }
                for family in crate::ribbon::font_families(self.app) {
                    if ui.selectable_label(style.font.as_ref() == Some(&family), &family).clicked() {
                        style.font = Some(family);
                        ui.close();
                    }
                }
            });
            let mut bold = style.bold.unwrap_or(matches!(element, ChartElement::AnnotationLabel { .. }));
            if ui.checkbox(&mut bold, "Bold").changed() {
                style.bold = Some(bold);
            }
            if matches!(element, ChartElement::DataLabel { .. }) {
                let mut text = style.text.clone().unwrap_or_default();
                let label = ui.label("Data label text");
                let field = egui::TextEdit::singleline(&mut text).char_limit(120).hint_text("From chart data");
                if ui.add(field).labelled_by(label.id).changed() {
                    style.text = (!text.is_empty()).then_some(text);
                }
            }
        }
        if let Some(label) = size_field(chart, element) {
            let mut size = style.size.unwrap_or_else(|| match label {
                "Font size" if element == ChartElement::Title => chart.title_size.or(chart.text_size).unwrap_or(16.0),
                "Font size" => chart.text_size.unwrap_or(11.0),
                "Bar width" => 24.0,
                "Marker size" => 5.0,
                _ => 1.25,
            });
            if number(ui, label, &mut size, 0.25..=200.0) {
                style.size = Some(size);
            }
        }
        if matches!(element, ChartElement::AnnotationLabel { .. }) {
            egui::ComboBox::from_label("Label position")
                .selected_text(style.annotation_label_position.map_or("Automatic", label_position_name))
                .show_ui(ui, |ui| {
                    if ui.selectable_value(&mut style.annotation_label_position, None, "Automatic").clicked() {
                        style.offset = None;
                    }
                    for position in AnnotationLabelPosition::ALL {
                        if ui.selectable_value(&mut style.annotation_label_position, Some(position), label_position_name(position)).clicked() {
                            style.offset = None;
                        }
                    }
                });
            ui.small("Drag the label to an attachment point on its annotation.");
        }
        if movable(element) {
            let [mut x, mut y] = style.offset.unwrap_or_default();
            let changed_x = number(ui, "Horizontal offset", &mut x, -4096.0..=4096.0);
            let changed_y = number(ui, "Vertical offset", &mut y, -4096.0..=4096.0);
            if changed_x || changed_y {
                style.offset = Some([x, y]);
            }
        }
    }

    fn format_actions(&self, ui: &mut Ui, element: ChartElement, style: &mut ChartElementStyle, edit: &mut Option<Edit>) {
        ui.horizontal(|ui| {
            let previous = self.chart.element_style(element).cloned().unwrap_or_default();
            if ui.add_enabled(&previous != style, egui::Button::new("Apply format")).clicked() {
                *edit = Some(Edit::style(self.id, element, style));
            }
            if ui.add_enabled(!style.is_empty() || !previous.is_empty(), egui::Button::new("Reset format")).clicked() {
                *style = ChartElementStyle::default();
                if !previous.is_empty() {
                    *edit = Some(Edit::style(self.id, element, style));
                }
            }
        });
    }

    fn content(&self, ui: &mut Ui, element: ChartElement, draft: &mut Draft, edit: &mut Option<Edit>) {
        use ChartElement::*;
        let chart = self.chart;
        match element {
            Title => {
                if let Some(text) = &mut draft.text {
                    ui.separator();
                    text_field(ui, "Title text", text);
                    if ui.add_enabled(chart.title.as_ref() != Some(text), egui::Button::new("Apply title")).clicked() {
                        *edit = Some(Edit { command: "chart.options", params: json!({"id": self.id.0, "title": text}) });
                    }
                }
            }
            AxisTitle { vertical } => {
                if let Some(text) = &mut draft.text {
                    ui.separator();
                    text_field(ui, "Axis title text", text);
                    let (field, previous) = if vertical { ("axisTitleY", &chart.axis_titles.1) } else { ("axisTitleX", &chart.axis_titles.0) };
                    if ui.add_enabled(previous.as_ref() != Some(text), egui::Button::new("Apply axis title")).clicked() {
                        let mut params = json!({"id": self.id.0});
                        params[field] = json!(text);
                        *edit = Some(Edit { command: "chart.options", params });
                    }
                }
            }
            Point { series, point } => {
                ui.separator();
                if self.unlinked {
                    if let Some(value) = &mut draft.value {
                        number(ui, "Data value", value, f64::MIN..=f64::MAX);
                        if ui.button("Apply value").clicked() {
                            *edit = Some(Edit::value(self.id, element, *value));
                        }
                    }
                } else if chart.supports_element_values() {
                    ui.small("Edit workbook-linked values in the source workbook.");
                }
                if chart.kind == ChartType::Waterfall && series == 0 {
                    let mut total = chart.subtotals.contains(&point);
                    if ui.checkbox(&mut total, "Waterfall total").changed() {
                        let mut subtotals = chart.subtotals.clone();
                        subtotals.retain(|index| *index != point);
                        if total {
                            subtotals.push(point);
                        }
                        *edit = Some(Edit { command: "chart.options", params: json!({"id": self.id.0, "subtotals": subtotals}) });
                    }
                }
            }
            Annotation { index } | AnnotationLabel { index } => {
                if let Some(mark) = draft.mark.as_mut() {
                    ui.separator();
                    mark_controls(ui, chart, mark);
                    let ready = mark_error(chart, mark).is_none();
                    if let Some(message) = mark_error(chart, mark) {
                        ui.small(message);
                    }
                    if ui.add_enabled(ready && chart.annotations.marks.get(index) != Some(mark), egui::Button::new("Apply annotation")).clicked() {
                        *edit = Edit::mark(self.id, chart, index, mark.clone());
                    }
                }
            }
            AxisBreak => {
                ui.separator();
                axis_break_controls(ui, self.id, chart, &mut draft.axis_break, edit);
            }
            _ => {}
        }
    }
}

fn element_picker(ui: &mut Ui, chart: &Chart, layout: &ChartEditLayout, selected: &mut ChartElement, filter: &mut String) {
    let label = ui.label("Filter chart elements");
    ui.add(egui::TextEdit::singleline(filter)).labelled_by(label.id);
    let needle = filter.to_lowercase();
    let mut seen = std::collections::HashSet::new();
    let mut matches = std::iter::once(ChartElement::ChartArea)
        .chain(layout.elements.iter().map(|region| region.element))
        .filter(|element| seen.insert(*element))
        .map(|element| (element, element_name(chart, element)))
        .filter(|(_, label)| needle.is_empty() || label.to_lowercase().contains(&needle));
    let mut count = 0;
    for (element, label) in matches.by_ref().take(150) {
        count += 1;
        if ui.selectable_label(*selected == element, label).clicked() {
            *selected = element;
            ui.close();
        }
    }
    if count == 0 {
        ui.label("No matching elements");
    } else if matches.next().is_some() {
        ui.small("Filter to see more chart elements.");
    }
}

fn text_field(ui: &mut Ui, label: &str, text: &mut String) {
    let label = ui.label(label);
    ui.add(egui::TextEdit::singleline(text)).labelled_by(label.id);
}

fn number(ui: &mut Ui, label: &str, value: &mut f64, range: std::ops::RangeInclusive<f64>) -> bool {
    ui.horizontal(|ui| {
        let label = ui.label(label);
        ui.add(egui::DragValue::new(value).range(range).max_decimals(6)).labelled_by(label.id).changed()
    })
    .inner
}

fn mark_controls(ui: &mut Ui, chart: &Chart, mark: &mut ChartAnnotation) {
    match mark {
        ChartAnnotation::ValueLine { value, label, anchor } => {
            if let Some(point) = anchor.as_ref() {
                ui.label(format!("Attached to {} · {}", point.series, point.category));
                if ui.button("Use fixed value").clicked() {
                    *anchor = None;
                }
            } else {
                number(ui, "Reference value", value, f64::MIN..=f64::MAX);
            }
            ui.small("Drag the line onto a data point or value-axis tick.");
            text_field(ui, "Label text", label);
        }
        ChartAnnotation::Difference { from, to } => {
            ui.small("Drag either endpoint onto another data point.");
            chart_point(ui, chart, "From", from);
            chart_point(ui, chart, "To", to);
        }
        ChartAnnotation::Cagr { from, to, years } => {
            ui.small("Drag either endpoint onto another data point.");
            chart_point(ui, chart, "From", from);
            chart_point(ui, chart, "To", to);
            number(ui, "Years between points", years, 0.0001..=f64::MAX);
        }
    }
}

fn label_position_name(position: AnnotationLabelPosition) -> &'static str {
    match position {
        AnnotationLabelPosition::Start => "Start",
        AnnotationLabelPosition::Center => "Center",
        AnnotationLabelPosition::End => "End",
    }
}

fn chart_point(ui: &mut Ui, chart: &Chart, title: &str, point: &mut AnnotationPoint) {
    let series = chart
        .series
        .iter()
        .filter(|series| chart.series_kind(series).is_bar_like() || chart.kind != ChartType::Waterfall)
        .map(|series| series.name.as_str());
    name_selector(ui, &format!("{title} series"), &mut point.series, series);
    name_selector(ui, &format!("{title} category"), &mut point.category, chart.categories.iter().map(String::as_str));
}

fn name_selector<'a>(ui: &mut Ui, label: &str, selected: &mut String, choices: impl Iterator<Item = &'a str>) {
    let id = ui.scope_id().with(label);
    egui::ComboBox::new(id, label).selected_text(selected.as_str()).truncate().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show_ui(
        ui,
        |ui| {
            let filter_id = id.with("filter");
            let mut filter = ui.data(|data| data.get_temp::<String>(filter_id)).unwrap_or_default();
            ui.add(egui::TextEdit::singleline(&mut filter).hint_text("Filter choices"));
            let needle = filter.to_lowercase();
            ui.data_mut(|data| data.insert_temp(filter_id, filter));
            for value in choices.filter(|name| !name.is_empty() && (needle.is_empty() || name.to_lowercase().contains(&needle))).take(150) {
                if ui.selectable_label(*selected == value, value).clicked() {
                    *selected = value.to_owned();
                    ui.close();
                }
            }
        },
    );
}

fn mark_error(chart: &Chart, mark: &ChartAnnotation) -> Option<&'static str> {
    let (from, to) = match mark {
        ChartAnnotation::Difference { from, to } | ChartAnnotation::Cagr { from, to, .. } => (from, to),
        _ => return None,
    };
    if from == to {
        return Some("Choose two different chart points.");
    }
    let (Some((from_series, _, a)), Some((to_series, _, b))) = (chart.annotation_point(from), chart.annotation_point(to)) else {
        return Some("Choose two points with values.");
    };
    if chart.kind == ChartType::Waterfall && (from_series != 0 || to_series != 0) {
        return Some("Choose points from the first waterfall series.");
    }
    if chart.on_secondary(&chart.series[from_series]) != chart.on_secondary(&chart.series[to_series]) {
        return Some("Choose points on the same value axis.");
    }
    if let ChartAnnotation::Cagr { years, .. } = mark
        && ChartAnnotation::annual_growth(a, b, *years).is_none()
    {
        return Some("CAGR needs positive endpoints and a finite growth rate.");
    }
    None
}

fn axis_break_controls(ui: &mut Ui, id: ShapeId, chart: &Chart, draft: &mut Option<AxisBreak>, edit: &mut Option<Edit>) {
    match draft {
        Some(AxisBreak::Trim { minimum }) => {
            number(ui, "New minimum", minimum, f64::MIN..=f64::MAX);
        }
        Some(AxisBreak::Skip { from, to }) => {
            number(ui, "Skip from", from, f64::MIN..=f64::MAX);
            number(ui, "Skip to", to, f64::MIN..=f64::MAX);
        }
        None => return,
    }
    if ui.add_enabled(*draft != chart.annotations.axis_break, egui::Button::new("Apply axis break")).clicked() {
        let mut annotations = chart.annotations.clone();
        annotations.axis_break = *draft;
        *edit = Some(Edit { command: "chart.annotations", params: json!({"id": id.0, "annotations": annotations}) });
    }
}
