//! Resolve annotation drags against the positions produced by the renderer.

use deckcraft_geom::{Affine, Point};
use deckcraft_model::ShapeId;
use deckcraft_model::chart::{AnnotationLabelPosition, AnnotationPoint, Chart, ChartAnnotation, ChartElement};
use deckcraft_render::{ChartDataAnchor, ChartEditLayout};
use egui::Pos2;

use super::{Edit, Xf};

const SNAP_RADIUS: f32 = 22.0;
const HANDLE_RADIUS: f32 = 8.0;

#[derive(Clone, Copy)]
pub(super) enum Drag {
    Endpoint { index: usize, endpoint: usize },
    Reference { index: usize },
    Label { index: usize },
}

impl Drag {
    pub(super) fn from_element(chart: &Chart, layout: &ChartEditLayout, element: ChartElement, point: Pos2, view: View) -> Option<Self> {
        match element {
            ChartElement::Annotation { index } => match chart.annotations.marks.get(index)? {
                ChartAnnotation::ValueLine { .. } => Some(Self::Reference { index }),
                _ => {
                    let anchors = layout.annotations.get(&index)?.endpoints?;
                    let endpoint = usize::from(view.screen(anchors[1]).distance(point) < view.screen(anchors[0]).distance(point));
                    Some(Self::Endpoint { index, endpoint })
                }
            },
            ChartElement::AnnotationLabel { index } => Some(Self::Label { index }),
            _ => None,
        }
    }

    pub(super) fn drop_at(self, chart: &Chart, id: ShapeId, layout: &ChartEditLayout, position: Pos2, view: View) -> Option<Drop> {
        match self {
            Self::Endpoint { index, endpoint } => {
                let mut mark = chart.annotations.marks.get(index)?.clone();
                let (from, to, years) = match &mut mark {
                    ChartAnnotation::Difference { from, to } => (from, to, None),
                    ChartAnnotation::Cagr { from, to, years } => (from, to, Some(*years)),
                    ChartAnnotation::ValueLine { .. } => return None,
                };
                let (selected, other) = if endpoint == 0 { (from, to) } else { (to, from) };
                let (series, category, _) = chart.annotation_point(other)?;
                let other = layout.data_anchors.iter().find(|p| (p.series, p.category) == (series, category))?;
                let valid = |point: &ChartDataAnchor| {
                    if (point.series, point.category) == (other.series, other.category) || point.secondary != other.secondary {
                        return false;
                    }
                    let (start, end) = if endpoint == 0 { (point.value, other.value) } else { (other.value, point.value) };
                    years.is_none_or(|years| ChartAnnotation::annual_growth(start, end, years).is_some())
                };
                let (candidate, reference) = data_target(chart, layout, position, view, valid)?;
                *selected = reference;
                Some(Drop { at: candidate.position, edit: changed_mark(chart, id, index, mark) })
            }
            Self::Reference { index } => {
                let ChartAnnotation::ValueLine { label, .. } = chart.annotations.marks.get(index)? else { return None };
                let axis = layout.value_axis.as_ref()?;
                let data = data_target(chart, layout, position, view, |point| {
                    !point.secondary && (axis.bounds.0..=axis.bounds.1).contains(&point.axis_value)
                });
                let (value, anchor, at) = if let Some((point, reference)) = data {
                    (point.axis_value, Some(reference), point.position)
                } else {
                    let (value, tick) = nearest(axis.ticks.iter().copied(), position, view, |entry| entry.1, SNAP_RADIUS)?;
                    (value, None, tick)
                };
                let mark = ChartAnnotation::ValueLine { value, label: label.clone(), anchor };
                Some(Drop { at, edit: changed_mark(chart, id, index, mark) })
            }
            Self::Label { index } => {
                let slots = layout.annotations.get(&index)?.label_slots;
                let (position_name, at) = nearest(AnnotationLabelPosition::ALL.into_iter().zip(slots), position, view, |slot| slot.1, SNAP_RADIUS)?;
                let element = ChartElement::AnnotationLabel { index };
                let mut style = chart.element_style(element).cloned().unwrap_or_default();
                let changed = style.annotation_label_position != Some(position_name) || style.offset.is_some();
                style.annotation_label_position = Some(position_name);
                style.offset = None;
                Some(Drop { at, edit: changed.then(|| Edit::style(id, element, &style)) })
            }
        }
    }
}

pub(super) struct Drop {
    pub at: Point,
    pub edit: Option<Edit>,
}

#[derive(Clone, Copy)]
pub(super) struct View {
    pub transform: Affine,
    pub xf: Xf,
}

impl View {
    pub fn screen(self, point: Point) -> Pos2 {
        self.xf.to_screen(self.transform * point)
    }

    fn local(self, point: Pos2) -> Point {
        self.transform.inverse() * self.xf.to_slide(point)
    }
}

pub(super) fn handle(layout: &ChartEditLayout, selected: ChartElement, position: Pos2, view: View) -> Option<(usize, Drag)> {
    let index = annotation_index(selected)?;
    let anchors = layout.annotations.get(&index)?.endpoints?;
    let (endpoint, _) = nearest(anchors.into_iter().enumerate(), position, view, |entry| entry.1, HANDLE_RADIUS)?;
    Some((index, Drag::Endpoint { index, endpoint }))
}

pub(super) fn annotation_index(element: ChartElement) -> Option<usize> {
    match element {
        ChartElement::Annotation { index } | ChartElement::AnnotationLabel { index } => Some(index),
        _ => None,
    }
}

pub(super) fn near_value_axis(layout: &ChartEditLayout, position: Pos2, view: View) -> bool {
    let Some(axis) = &layout.value_axis else { return false };
    let plot = axis.plot;
    let end = if axis.horizontal { Point::new(plot.x1, plot.y1) } else { Point::new(plot.x0, plot.y0) };
    let a = view.screen(Point::new(plot.x0, plot.y1));
    let b = view.screen(end);
    let line = b - a;
    let progress = ((position - a).dot(line) / line.length_sq().max(1.0)).clamp(0.0, 1.0);
    position.distance(a + line * progress) <= SNAP_RADIUS
}

fn changed_mark(chart: &Chart, id: ShapeId, index: usize, mark: ChartAnnotation) -> Option<Edit> {
    if chart.annotations.marks.get(index)? == &mark { None } else { Edit::mark(id, chart, index, mark) }
}

fn data_target(
    chart: &Chart,
    layout: &ChartEditLayout,
    position: Pos2,
    view: View,
    valid: impl Fn(&ChartDataAnchor) -> bool,
) -> Option<(ChartDataAnchor, AnnotationPoint)> {
    let named = |point: &ChartDataAnchor| {
        let reference =
            AnnotationPoint { series: chart.series.get(point.series)?.name.clone(), category: chart.categories.get(point.category)?.clone() };
        let (series, category, _) = chart.annotation_point(&reference)?;
        (valid(point) && (series, category) == (point.series, point.category)).then_some((*point, reference))
    };
    if let Some(ChartElement::Point { series, point }) = layout.point_at(view.local(position))
        && let Some(candidate) = layout.data_anchors.iter().find(|anchor| (anchor.series, anchor.category) == (series, point)).and_then(named)
    {
        return Some(candidate);
    }
    let nearby = layout.data_anchors.iter().filter(|point| view.screen(point.position).distance(position) <= SNAP_RADIUS).filter_map(named);
    nearest(nearby, position, view, |entry| entry.0.position, SNAP_RADIUS)
}

fn nearest<T>(items: impl Iterator<Item = T>, position: Pos2, view: View, at: impl Fn(&T) -> Point, radius: f32) -> Option<T> {
    items
        .filter_map(|item| {
            let distance = view.screen(at(&item)).distance(position);
            (distance <= radius).then_some((distance, item))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, item)| item)
}
