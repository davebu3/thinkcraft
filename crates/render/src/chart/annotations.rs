//! Axis discontinuities and editable data annotations, positioned with the chart's series.

use std::collections::HashMap;

use deckcraft_model::chart::{AnnotationLabelPosition, AnnotationPoint, AxisBreak, ChartAnnotation, ChartElement};

use super::edit::{ChartAnnotationLayout, ChartDataAnchor, Edit, ValueScale};
use super::{Affine, Align, Anchor, BezPath, Chart, Ctx, Label, LabelStyle, Point, Rect, RenderContext, Rgba, axis_scale, clamp_soft, color};
use kurbo::Shape as _;

#[derive(Clone, Copy)]
pub(crate) struct BrokenAxis {
    kind: AxisBreak,
    min: f64,
    max: f64,
}

impl BrokenAxis {
    pub(super) fn new(chart: &Chart, min: f64, max: f64) -> Option<Self> {
        let kind = chart.annotations.axis_break?;
        (chart.supports_axis_break() && kind.fits(min, max)).then_some(Self { kind, min, max })
    }

    fn minimum(self) -> f64 {
        match self.kind {
            AxisBreak::Trim { minimum } => minimum,
            AxisBreak::Skip { .. } => self.min,
        }
    }

    pub(super) fn tick_step(self, chart: &Chart, intervals: usize) -> f64 {
        let total = match self.kind {
            AxisBreak::Trim { minimum } => self.max - minimum,
            AxisBreak::Skip { from, to } => (from - self.min) + (self.max - to),
        };
        axis_scale(0.0, total, Some(0.0), Some(total), chart.y_major, intervals, false).2
    }

    pub(super) fn tick_values(self, major: f64, minor: bool) -> Vec<f64> {
        let origin = self.minimum();
        let divisions = if minor { 5 } else { 1 };
        let step = major / f64::from(divisions);
        let intervals = match self.kind {
            AxisBreak::Trim { .. } => [(origin, self.max), (0.0, -1.0)],
            AxisBreak::Skip { from, to } => [(origin, from), (to, self.max)],
        };
        let mut values = Vec::new();
        for (lo, hi) in intervals.into_iter().filter(|(lo, hi)| lo <= hi) {
            let first = ((lo - origin) / step).ceil();
            let count = (((hi - origin) / step).floor() - first).clamp(-1.0, f64::from(50 * divisions)) as i32;
            let start = values.len();
            for index in 0..=count {
                let tick = first + f64::from(index);
                if minor && tick % 5.0 == 0.0 {
                    continue;
                }
                let value = origin + tick * step;
                if self.visible(value) {
                    values.push(value);
                }
            }
            if !minor && values.len() == start {
                values.push(hi);
            }
        }
        values
    }

    pub(super) fn visible(self, value: f64) -> bool {
        value.is_finite()
            && value >= self.minimum()
            && value <= self.max
            && !matches!(self.kind, AxisBreak::Skip { from, to } if value > from && value < to)
    }

    fn gap_fraction(length: f64) -> f64 {
        (length * 0.07).clamp(10.0, 24.0).min(length * 0.16) / length
    }

    pub(super) fn fraction(self, value: f64, length: f64) -> f64 {
        let minimum = self.minimum();
        let value = value.clamp(minimum, self.max);
        if value == self.max {
            return 1.0;
        }
        if let AxisBreak::Skip { from, to } = self.kind
            && length > 0.0
        {
            let gap = Self::gap_fraction(length);
            let unit = (1.0 - gap) / ((from - self.min) + (self.max - to));
            let lower = (from - self.min) * unit;
            if value <= from {
                return (value - self.min) * unit;
            }
            if value >= to {
                return lower + gap + (value - to) * unit;
            }
            return lower + gap * ((value - from) / (to - from));
        }
        (value - minimum) / (self.max - minimum)
    }

    pub(super) fn value_at_fraction(self, fraction: f64, length: f64) -> f64 {
        if let AxisBreak::Skip { from, to } = self.kind
            && length > 0.0
        {
            let gap = Self::gap_fraction(length);
            let unit = (1.0 - gap) / ((from - self.min) + (self.max - to));
            let lower = (from - self.min) * unit;
            if fraction <= lower {
                return self.min + fraction / unit;
            }
            if fraction >= lower + gap {
                return to + (fraction - lower - gap) / unit;
            }
            // The omitted interval has no visible locations. Snap to its closer edge.
            return if fraction - lower < gap * 0.5 { from } else { to };
        }
        let minimum = self.minimum();
        minimum + fraction * (self.max - minimum)
    }

    fn gap(self, plot: Rect, horiz: bool) -> Option<(f64, f64)> {
        let AxisBreak::Skip { from, to } = self.kind else { return None };
        if horiz {
            Some((plot.x0 + self.fraction(from, plot.width()) * plot.width(), plot.x0 + self.fraction(to, plot.width()) * plot.width()))
        } else {
            Some((plot.y1 - self.fraction(to, plot.height()) * plot.height(), plot.y1 - self.fraction(from, plot.height()) * plot.height()))
        }
    }

    pub(super) fn visible_rects(self, plot: Rect, frame: Rect, horiz: bool) -> [Rect; 2] {
        match (self.gap(plot, horiz), horiz) {
            (Some((lo, hi)), true) => {
                [Rect::new(frame.x0, frame.y0, lo, frame.y1), Rect::new(hi, frame.y0, frame.x1, frame.y1)].map(|r| r.intersect(frame))
            }
            (Some((lo, hi)), false) => {
                [Rect::new(frame.x0, frame.y0, frame.x1, lo), Rect::new(frame.x0, hi, frame.x1, frame.y1)].map(|r| r.intersect(frame))
            }
            (None, true) => [Rect::new(plot.x0, frame.y0, frame.x1, frame.y1).intersect(frame), Rect::ZERO],
            (None, false) => [Rect::new(frame.x0, frame.y0, frame.x1, plot.y1).intersect(frame), Rect::ZERO],
        }
    }

    pub(super) fn clip(self, plot: Rect, frame: Rect, horiz: bool) -> BezPath {
        let mut path = BezPath::new();
        match (self.gap(plot, horiz), horiz) {
            (Some((lo, hi)), true) => {
                path.extend(Rect::new(frame.x0, frame.y0, lo, frame.y1).path_elements(0.1));
                path.extend(Rect::new(hi, frame.y0, frame.x1, frame.y1).path_elements(0.1));
            }
            (Some((lo, hi)), false) => {
                path.extend(Rect::new(frame.x0, frame.y0, frame.x1, lo).path_elements(0.1));
                path.extend(Rect::new(frame.x0, hi, frame.x1, frame.y1).path_elements(0.1));
            }
            (None, true) => path.extend(Rect::new(plot.x0, frame.y0, frame.x1, frame.y1).path_elements(0.1)),
            (None, false) => path.extend(Rect::new(frame.x0, frame.y0, frame.x1, plot.y1).path_elements(0.1)),
        }
        path
    }

    /// Insert any cut boundary the segment crosses at its original category interpolation.
    /// This keeps the slope consistent on each visible portion of a broken linear scale.
    pub(super) fn add_line_point(
        self,
        points: &mut Vec<Point>,
        previous: Option<(f64, f64)>,
        current: (f64, f64),
        plot: Rect,
        to_axis: &dyn Fn(bool, f64) -> f64,
    ) {
        let (x, value) = current;
        if let Some((prior_x, prior_value)) = previous {
            let bounds = match self.kind {
                AxisBreak::Trim { minimum } => [Some(minimum), None],
                AxisBreak::Skip { from, to } if value >= prior_value => [Some(from), Some(to)],
                AxisBreak::Skip { from, to } => [Some(to), Some(from)],
            };
            for boundary in bounds.into_iter().flatten() {
                if boundary > value.min(prior_value) && boundary < value.max(prior_value) {
                    let weight = (boundary - prior_value) / (value - prior_value);
                    points.push(Point::new(prior_x + (x - prior_x) * weight, to_axis(false, boundary)));
                }
            }
        }
        let y = if matches!(self.kind, AxisBreak::Trim { minimum } if value < minimum) { plot.y1 + 2.0 } else { to_axis(false, value) };
        points.push(Point::new(x, y));
    }

    pub(super) fn draw_mark(self, ctx: &mut RenderContext, rctx: &Ctx, edit: Edit<'_>, plot: Rect, horiz: bool, ink: Rgba) {
        let (start, end, cross) = if horiz { (plot.x0, plot.x1, plot.y1) } else { (plot.y0, plot.y1, plot.x0) };
        let (lo, hi) = self.gap(plot, horiz).unwrap_or_else(|| if horiz { (start, (start + 9.0).min(end)) } else { ((end - 9.0).max(start), end) });
        let point = |along, across| if horiz { Point::new(along, across) } else { Point::new(across, along) };
        let mut axis = BezPath::new();
        for (a, b) in [(start, lo), (hi, end)] {
            axis.move_to(point(a, cross));
            axis.line_to(point(b, cross));
        }
        ctx.set_paint(color(ink, 0.65));
        ctx.set_stroke(kurbo::Stroke::new(0.75));
        ctx.stroke_path(&axis);
        edit.stroke(ChartElement::ValueAxis { secondary: false }, &axis, 0.75, None);
        let mut slashes = BezPath::new();
        for portion in [0.33, 0.67] {
            let along = lo + (hi - lo) * portion;
            slashes.move_to(point(along - 1.8, cross - 3.0));
            slashes.line_to(point(along + 1.8, cross + 3.0));
        }
        let element = ChartElement::AxisBreak;
        let width = edit.size(element, 1.15).clamp(0.25, 20.0);
        ctx.set_paint(color(edit.ink(rctx, element, ink), 1.0));
        ctx.set_stroke(kurbo::Stroke::new(width));
        ctx.stroke_path(&slashes);
        let value = match self.kind {
            AxisBreak::Trim { minimum } => minimum,
            AxisBreak::Skip { from, to } => from.midpoint(to),
        };
        let scale = ValueScale { min: self.min, max: self.max, log: None, broken: None, length: end - start, horizontal: horiz };
        edit.stroke(element, &slashes, width, scale.drag(value, value));
    }
}

#[derive(Default)]
pub(super) struct PlottedPoints(HashMap<(usize, usize), Option<ChartDataAnchor>>);

impl PlottedPoints {
    pub(super) fn new(chart: &Chart) -> Self {
        let mut points = Self::default();
        if chart.supports_annotations() {
            for annotation in chart.annotations.marks.iter().take(24) {
                let anchors = match annotation {
                    ChartAnnotation::ValueLine { anchor, .. } => [anchor.as_ref(), None],
                    ChartAnnotation::Difference { from, to } | ChartAnnotation::Cagr { from, to, .. } => [Some(from), Some(to)],
                };
                for point in anchors.into_iter().flatten() {
                    if let Some((series, category, _)) = chart.annotation_point(point) {
                        points.0.entry((series, category)).or_default();
                    }
                }
            }
        }
        points
    }

    pub(super) fn record(&mut self, edit: Edit<'_>, anchor: ChartDataAnchor) {
        if let Some(point) = self.0.get_mut(&(anchor.series, anchor.category)) {
            *point = Some(anchor);
        }
        if let Some(capture) = edit.capture
            && edit.chart.supports_annotations()
            && anchor.position.is_finite()
            && anchor.axis_value.is_finite()
        {
            capture.borrow_mut().data_anchors.push(anchor);
        }
    }

    fn get(&self, chart: &Chart, point: &AnnotationPoint) -> Option<ChartDataAnchor> {
        let (series, category, _) = chart.annotation_point(point)?;
        self.0.get(&(series, category)).copied().flatten()
    }
}

pub(super) struct MarkLabel {
    index: usize,
    text: String,
    endpoints: Option<[Point; 2]>,
    shaft: [Point; 2],
    side: kurbo::Vec2,
    default: AnnotationLabelPosition,
}

pub(super) struct MarkDrawing<'a> {
    pub chart: &'a Chart,
    pub rctx: &'a Ctx<'a>,
    pub plot: Rect,
    pub horiz: bool,
    pub to_v: &'a dyn Fn(f64) -> f64,
    pub visible_value: &'a dyn Fn(f64) -> bool,
    pub transform: Affine,
    pub base: f64,
    pub ink: Rgba,
    pub edit: Edit<'a>,
    pub axis_break: Option<BrokenAxis>,
}

pub(super) fn draw_marks(ctx: &mut RenderContext, draw: &MarkDrawing<'_>, points: &PlottedPoints, value_bounds: (f64, f64)) -> Vec<MarkLabel> {
    let mut labels = Vec::new();
    let chart = draw.chart;
    if !chart.supports_annotations() || chart.annotations.marks.is_empty() {
        return labels;
    }
    ctx.set_transform(draw.transform);
    ctx.set_paint(color(draw.ink, 1.0));
    let plot = draw.plot;
    let offset = draw.base * 0.85;
    for (index, mark) in chart.annotations.marks.iter().take(24).enumerate() {
        let mut path = BezPath::new();
        let element = ChartElement::Annotation { index };
        let stroke = match mark {
            ChartAnnotation::ValueLine { value, label, anchor } => {
                let value = if let Some(anchor) = anchor {
                    let Some(point) = points.get(chart, anchor).filter(|point| !point.secondary) else { continue };
                    point.axis_value
                } else {
                    *value
                };
                if !value.is_finite() || value < value_bounds.0 || value > value_bounds.1 || !(draw.visible_value)(value) {
                    continue;
                }
                let axis = (draw.to_v)(value);
                let (shaft, side, default) = if draw.horiz {
                    ([Point::new(axis, plot.y0), Point::new(axis, plot.y1)], kurbo::Vec2::new(1.0, 0.0), AnnotationLabelPosition::Start)
                } else {
                    ([Point::new(plot.x0, axis), Point::new(plot.x1, axis)], kurbo::Vec2::new(0.0, -1.0), AnnotationLabelPosition::End)
                };
                segment(&mut path, shaft[0], shaft[1]);
                let number = chart.axis_label(false, value);
                let text = if label.trim().is_empty() { number } else { format!("{} {number}", label.trim()) };
                labels.push(MarkLabel { index, text, endpoints: None, shaft, side, default });
                kurbo::Stroke::new(draw.edit.size(element, 1.15).clamp(0.25, 20.0)).with_dashes(0.0, [4.0, 3.0])
            }
            ChartAnnotation::Difference { from, to } | ChartAnnotation::Cagr { from, to, .. } => {
                let (Some(from), Some(to)) = (points.get(chart, from), points.get(chart, to)) else { continue };
                if from.secondary != to.secondary || !from.position.is_finite() || !to.position.is_finite() {
                    continue;
                }
                let a = from.position;
                let b = to.position;
                let (text, shaft, side) = if let ChartAnnotation::Cagr { years, .. } = mark {
                    let Some(growth) = ChartAnnotation::annual_growth(from.value, to.value, *years) else { continue };
                    let percent = growth * 100.0;
                    if !percent.is_finite() {
                        continue;
                    }
                    let whisker = if draw.horiz {
                        ((plot.x1 - a.x.max(b.x) - offset).clamp(-offset, offset), 0.0)
                    } else {
                        (0.0, (plot.y0 - a.y.min(b.y) + offset).clamp(-offset, offset))
                    };
                    let start = a + kurbo::Vec2::from(whisker);
                    let end = b + kurbo::Vec2::from(whisker);
                    let text = format!("CAGR {percent:+.1}% ({years} yr)");
                    (text, [start, end], kurbo::Vec2::new(0.0, -1.0))
                } else {
                    let delta = to.value - from.value;
                    if !delta.is_finite() {
                        continue;
                    }
                    let magnitude = chart.axis_label(from.secondary, delta.abs());
                    let text = if delta < 0.0 {
                        format!("−{magnitude}")
                    } else if delta > 0.0 {
                        format!("+{magnitude}")
                    } else {
                        magnitude
                    };
                    let (shaft, side) = if draw.horiz {
                        let row = (a.y.min(b.y) - offset).max(plot.y0 + offset);
                        ([Point::new(a.x, row), Point::new(b.x, row)], kurbo::Vec2::new(0.0, -1.0))
                    } else {
                        let col = (a.x.max(b.x) + offset).min(plot.x1 - offset);
                        ([Point::new(col, a.y), Point::new(col, b.y)], kurbo::Vec2::new(1.0, 0.0))
                    };
                    (text, shaft, side)
                };
                segment(&mut path, a, shaft[0]);
                segment(&mut path, b, shaft[1]);
                arrow(&mut path, shaft[0], shaft[1]);
                labels.push(MarkLabel { index, text, endpoints: Some([a, b]), shaft, side, default: AnnotationLabelPosition::Center });
                kurbo::Stroke::new(draw.edit.size(element, 1.3).clamp(0.25, 20.0)).with_caps(kurbo::Cap::Round).with_join(kurbo::Join::Round)
            }
        };
        let clips = draw.axis_break.map(|axis| axis.visible_rects(plot, plot.inflate(draw.base, draw.base), draw.horiz));
        draw.edit.clipped_stroke(element, &path, stroke.width, None, clips);
        ctx.set_paint(color(draw.edit.ink(draw.rctx, element, draw.ink), 1.0));
        ctx.set_stroke(stroke);
        ctx.stroke_path(&path);
    }
    labels
}

fn segment(path: &mut BezPath, start: Point, end: Point) {
    path.move_to(start);
    path.line_to(end);
}

fn arrow(path: &mut BezPath, start: Point, end: Point) {
    segment(path, start, end);
    let delta = end - start;
    let distance = delta.hypot();
    if distance > 0.1 {
        let back = delta * (distance.min(6.0) / distance);
        let side = kurbo::Vec2::new(-back.y, back.x) * 0.45;
        path.move_to(end - back + side);
        path.line_to(end);
        path.line_to(end - back - side);
    }
}

pub(super) fn draw_labels(ctx: &mut RenderContext, rctx: &Ctx, draw: &MarkDrawing<'_>, labels: Vec<MarkLabel>) {
    let plot = draw.plot;
    let mut occupied: Vec<Rect> = Vec::with_capacity(labels.len());
    for MarkLabel { index, text, endpoints, shaft, side, default } in labels {
        let element = ChartElement::AnnotationLabel { index };
        let size = draw.edit.size(element, draw.base * 0.82);
        let ink = draw.edit.ink(rctx, element, draw.ink);
        let backing = if ink.luminance() > 0.42 { Rgba::BLACK } else { Rgba::WHITE };
        let w = (text.chars().count() as f64 * size * 0.55 + 8.0).min(plot.width());
        let h = (size * 1.4).min(plot.height());
        if w <= 0.0 || h <= 0.0 {
            continue;
        }
        let gap = draw.axis_break.and_then(|axis| axis.gap(plot, draw.horiz));
        let anchors = [shaft[0], shaft[0].midpoint(shaft[1]), shaft[1]].map(|point| visible_attachment(point, shaft, gap, draw.horiz));
        let clearance = (if side.x == 0.0 { h } else { w }) * 0.5 + 4.0;
        let place = |center: Point| {
            let x = clamp_soft(center.x - w * 0.5, plot.x0, plot.x1 - w);
            let y = clamp_soft(center.y - h * 0.5, plot.y0, plot.y1 - h);
            Rect::new(x, y, x + w, y + h)
        };
        let slots = anchors.map(|point| {
            let near = point + side * clearance;
            [near, near + side * (h + 2.0), point - side * clearance]
                .into_iter()
                .map(place)
                .find(|rect| occupied.iter().all(|previous| previous.intersect(*rect).area() <= 0.0))
                .unwrap_or_else(|| place(near))
        });
        let default = label_slot(default);
        let style = draw.edit.style(element);
        let active = if let Some(position) = style.and_then(|style| style.annotation_label_position) {
            label_slot(position)
        } else if let Some([dx, dy]) = style.and_then(|style| style.offset) {
            // Old files stored a free offset. Choose the nearest supported placement on the mark.
            let old = slots[default].center() + kurbo::Vec2::new(dx, dy);
            (0..3).min_by(|&a, &b| slots[a].center().distance(old).total_cmp(&slots[b].center().distance(old))).unwrap_or(default)
        } else {
            default
        };
        let rect = slots[active];
        occupied.push(rect);
        if let Some(capture) = draw.edit.capture {
            capture.borrow_mut().annotations.insert(index, ChartAnnotationLayout { endpoints, label_slots: slots.map(|slot| slot.center()) });
        }
        ctx.set_transform(draw.transform);
        let anchor = anchors[active];
        let edge = Point::new(anchor.x.clamp(rect.x0, rect.x1), anchor.y.clamp(rect.y0, rect.y1));
        if anchor.distance(edge) > 1.0 {
            let mut leader = BezPath::new();
            segment(&mut leader, anchor, edge);
            ctx.set_paint(color(ink, 0.8));
            ctx.set_stroke(kurbo::Stroke::new(0.75));
            ctx.stroke_path(&leader);
            draw.edit.stroke(ChartElement::Annotation { index }, &leader, 0.75, None);
        }
        ctx.set_paint(color(backing, 0.88));
        ctx.fill_path(&rect.to_rounded_rect(2.0).to_path(0.1));
        draw.edit.label(
            ctx,
            rctx,
            draw.transform,
            element,
            Label { text: &text, rect, style: LabelStyle { size, align: Align::Center, anchor: Anchor::Middle, col: ink, bold: true } },
        );
    }
}

fn label_slot(position: AnnotationLabelPosition) -> usize {
    match position {
        AnnotationLabelPosition::Start => 0,
        AnnotationLabelPosition::Center => 1,
        AnnotationLabelPosition::End => 2,
    }
}

fn visible_attachment(point: Point, shaft: [Point; 2], gap: Option<(f64, f64)>, horizontal: bool) -> Point {
    let Some((lo, hi)) = gap else { return point };
    let project = |point: Point| if horizontal { point.x } else { point.y };
    let coordinate = project(point);
    let span = project(shaft[1]) - project(shaft[0]);
    if coordinate <= lo || coordinate >= hi || span.abs() < 1e-9 {
        return point;
    }
    let edge = if coordinate - lo < hi - coordinate { lo } else { hi };
    let fraction = ((edge - project(shaft[0])) / span).clamp(0.0, 1.0);
    shaft[0].lerp(shaft[1], fraction)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trimmed_axis_starts_at_requested_value() {
        let axis = BrokenAxis { kind: AxisBreak::Trim { minimum: 30.0 }, min: 0.0, max: 100.0 };
        assert_eq!(axis.fraction(30.0, 200.0), 0.0);
        assert_eq!(axis.fraction(65.0, 200.0), 0.5);
        assert!(!axis.visible(20.0));
        assert_eq!(axis.tick_values(25.0, false), [30.0, 55.0, 80.0]);
        let plot = Rect::new(0.0, 0.0, 100.0, 100.0);
        let mut points = Vec::new();
        axis.add_line_point(&mut points, Some((0.0, 20.0)), (30.0, 50.0), plot, &|_, y| 100.0 * (1.0 - axis.fraction(y, 100.0)));
        assert_eq!(points[0], Point::new(10.0, 100.0));
    }

    #[test]
    fn skipped_axis_splits_crossing_series_at_the_original_categories() {
        let axis = BrokenAxis { kind: AxisBreak::Skip { from: 20.0, to: 80.0 }, min: 0.0, max: 100.0 };
        let plot = Rect::new(0.0, 0.0, 200.0, 200.0);
        let (lo, hi) = axis.gap(plot, false).unwrap();
        assert!(hi > lo);
        let f = |v| axis.fraction(v, 200.0);
        assert!(((f(20.0) - f(10.0)) - (f(100.0) - f(90.0))).abs() < 1e-10);
        assert_eq!(axis.tick_values(10.0, false), [0.0, 10.0, 20.0, 80.0, 90.0, 100.0]);
        let mut points = Vec::new();
        axis.add_line_point(&mut points, Some((0.0, 0.0)), (100.0, 100.0), plot, &|_, y| plot.y1 - f(y) * plot.height());
        assert_eq!(points, [Point::new(20.0, hi), Point::new(80.0, lo), Point::new(100.0, 0.0)]);
    }

    #[test]
    fn chart_label_attachment_stays_on_the_visible_side_of_the_axis_gap() {
        let start = Point::new(0.0, 20.0);
        let end = Point::new(100.0, 80.0);
        let dock = visible_attachment(start.midpoint(end), [start, end], Some((40.0, 52.0)), false);
        assert_eq!(dock.y, 52.0);
        assert!(dock.x > 50.0);
    }
}
