//! Selection geometry gathered from the same chart commands that draw the slide.

use std::cell::RefCell;
use std::collections::BTreeMap;

use deckcraft_model::chart::{ChartElement, ChartElementStyle};
use kurbo::{Affine, BezPath, PathEl, Point, Rect, Shape as _, Vec2};

use super::annotations::BrokenAxis;
use super::{Chart, Ctx, Label, LabelStyle, RenderContext, Rgba, Selection};

/// Chart-local geometry, in points. Elements with several pieces can have several regions.
#[derive(Default)]
pub struct ChartEditLayout {
    pub elements: Vec<ChartRegion>,
    pub data_anchors: Vec<ChartDataAnchor>,
    pub annotations: BTreeMap<usize, ChartAnnotationLayout>,
    pub value_axis: Option<ChartAnnotationAxis>,
}

#[derive(Clone, Copy, Debug)]
pub struct ChartDataAnchor {
    pub series: usize,
    pub category: usize,
    pub position: Point,
    /// Value measured by a difference or CAGR arrow.
    pub value: f64,
    /// Position as a number on the plotted value axis, including stacked or waterfall totals.
    pub axis_value: f64,
    pub secondary: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct ChartAnnotationLayout {
    pub endpoints: Option<[Point; 2]>,
    pub label_slots: [Point; 3],
}

pub struct ChartAnnotationAxis {
    pub plot: Rect,
    pub horizontal: bool,
    pub bounds: (f64, f64),
    pub ticks: Vec<(f64, Point)>,
}

pub struct ChartRegion {
    pub element: ChartElement,
    pub bounds: Rect,
    geometry: Geometry,
    drag: Option<ValueDrag>,
}

enum Geometry {
    Rect,
    Fill(BezPath),
    Stroke(Vec<(Point, Point)>, f64),
}

impl ChartEditLayout {
    pub fn point_at(&self, point: Point) -> Option<ChartElement> {
        self.elements.iter().rev().find_map(|region| {
            (matches!(region.element, ChartElement::Point { .. }) && region.distance(point, 0.0).is_some()).then_some(region.element)
        })
    }

    pub fn hit(&self, point: Point, tolerance: f64) -> Option<&ChartRegion> {
        let tolerance = tolerance.clamp(0.0, 30.0);
        self.elements
            .iter()
            .rev()
            .filter_map(|region| {
                let distance = region.distance(point, tolerance)?;
                let rank = match region.element {
                    ChartElement::Annotation { .. } | ChartElement::AnnotationLabel { .. } | ChartElement::AxisBreak => 5,
                    ChartElement::Title | ChartElement::AxisTitle { .. } | ChartElement::DataLabel { .. } | ChartElement::LegendEntry { .. } => 4,
                    ChartElement::Point { .. } | ChartElement::CategoryLabel { .. } => 3,
                    ChartElement::Series { .. } | ChartElement::ValueAxis { .. } | ChartElement::CategoryAxis | ChartElement::Legend => 2,
                    ChartElement::Gridlines => 1,
                    ChartElement::PlotArea => 0,
                    ChartElement::ChartArea => -1,
                };
                Some((rank, distance, region))
            })
            .max_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.total_cmp(&a.1)))
            .map(|(_, _, region)| region)
    }
}

impl ChartRegion {
    /// Absolute raw value to use after a chart-local drag from the selected element.
    pub fn value_delta(&self, dx: f64, dy: f64) -> Option<f64> {
        self.drag?.value(dx, dy)
    }

    fn distance(&self, point: Point, tolerance: f64) -> Option<f64> {
        if !self.bounds.inflate(tolerance, tolerance).contains(point) {
            return None;
        }
        match &self.geometry {
            Geometry::Rect => {
                let dx = (self.bounds.x0 - point.x).max(point.x - self.bounds.x1).max(0.0);
                let dy = (self.bounds.y0 - point.y).max(point.y - self.bounds.y1).max(0.0);
                Some(dx.hypot(dy))
            }
            Geometry::Fill(path) => (path.winding(point) != 0).then_some(0.0),
            Geometry::Stroke(segments, width) => {
                let closest = segments
                    .iter()
                    .map(|&(a, b)| {
                        let ab = b - a;
                        let length = ab.hypot2();
                        let t = if length > 0.0 { ((point - a).dot(ab) / length).clamp(0.0, 1.0) } else { 0.0 };
                        (point - (a + ab * t)).hypot()
                    })
                    .fold(f64::INFINITY, f64::min);
                (closest <= tolerance + width * 0.5).then_some(closest)
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ValueScale {
    pub min: f64,
    pub max: f64,
    pub log: Option<f64>,
    pub broken: Option<BrokenAxis>,
    pub length: f64,
    pub horizontal: bool,
}

impl ValueScale {
    pub fn drag(self, raw: f64, plotted: f64) -> Option<ValueDrag> {
        (self.length > 0.0 && self.max > self.min && plotted.is_finite() && raw.is_finite()).then_some(ValueDrag {
            scale: self,
            raw,
            plotted,
            direction: if self.horizontal { Vec2::new(1.0, 0.0) } else { Vec2::new(0.0, -1.0) },
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ValueDrag {
    scale: ValueScale,
    raw: f64,
    plotted: f64,
    direction: Vec2,
}

impl ValueDrag {
    pub(crate) fn along(mut self, direction: Vec2) -> Self {
        let length = direction.hypot();
        if length.is_finite() && length > 0.0 {
            self.direction = direction / length;
        }
        self
    }

    fn value(self, dx: f64, dy: f64) -> Option<f64> {
        let ValueScale { min, max, log, broken, length, .. } = self.scale;
        let delta = self.direction.dot(Vec2::new(dx, dy)) / length;
        let target = if let Some(axis) = broken {
            let fraction = axis.fraction(self.plotted, length);
            axis.value_at_fraction(fraction + delta, length)
        } else if let Some(base) = log {
            let e = self.plotted.max(f64::MIN_POSITIVE).log(base);
            base.powf(e + delta * (max - min))
        } else {
            self.plotted + delta * (max - min)
        };
        // Keep the precision the pointer can express. Typed values use the exact supplied number.
        let change = target - self.plotted;
        let units_per_point = if let Some(base) = log { (target * base.ln() * (max - min) / length).abs() } else { (max - min) / length };
        let quantum = 10.0_f64.powf(units_per_point.log10().floor());
        let rounded = (change / quantum).round() * quantum;
        let value = self.raw + if rounded.is_finite() { rounded } else { change };
        value.is_finite().then_some(value)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Edit<'a> {
    pub chart: &'a Chart,
    pub capture: Option<&'a RefCell<ChartEditLayout>>,
    pub transform: Affine,
}

impl Edit<'_> {
    pub fn style(&self, element: ChartElement) -> Option<&ChartElementStyle> {
        self.chart.element_style(element)
    }

    pub fn ink(&self, rctx: &Ctx, element: ChartElement, default: Rgba) -> Rgba {
        self.style(element).and_then(|style| style.color.as_ref()).map_or(default, |color| rctx.color(color, None))
    }

    pub fn size(&self, element: ChartElement, default: f64) -> f64 {
        self.style(element).and_then(|style| style.size).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(default)
    }

    pub fn offset(&self, element: ChartElement) -> Vec2 {
        if matches!(element, ChartElement::Annotation { .. } | ChartElement::AnnotationLabel { .. }) {
            return Vec2::ZERO;
        }
        self.style(element)
            .and_then(|style| style.offset)
            .filter(|values| values.iter().all(|v| v.is_finite()))
            .map_or(Vec2::ZERO, |[x, y]| Vec2::new(x, y))
    }

    pub fn moved(&self, transform: Affine, offset: Vec2) -> Affine {
        let delta = self.transform * offset.to_point() - self.transform * Point::ORIGIN;
        Affine::translate(delta) * transform
    }

    pub fn label(&self, ctx: &mut RenderContext, rctx: &Ctx, transform: Affine, element: ChartElement, label: Label<'_>) {
        self.label_with_parent(ctx, rctx, transform, element, None, label);
    }

    pub fn label_with_parent(
        &self,
        ctx: &mut RenderContext,
        rctx: &Ctx,
        transform: Affine,
        element: ChartElement,
        parent: Option<ChartElement>,
        label: Label<'_>,
    ) {
        let Label { text, rect, style } = label;
        let inherited = parent.and_then(|parent| self.style(parent));
        let own = self.style(element);
        let style = LabelStyle {
            size: self.size(element, parent.map_or(style.size, |parent| self.size(parent, style.size))),
            col: self.ink(rctx, element, parent.map_or(style.col, |parent| self.ink(rctx, parent, style.col))),
            bold: own.and_then(|style| style.bold).or_else(|| inherited.and_then(|style| style.bold)).unwrap_or(style.bold),
            ..style
        };
        let font = own.and_then(|style| style.font.as_deref()).or_else(|| inherited.and_then(|style| style.font.as_deref()));
        let text = own.and_then(|style| style.text.as_deref()).unwrap_or(text);
        let selection = Selection { edit: *self, element, font };
        super::styled_label(ctx, rctx, self.moved(transform, self.offset(element)), Label { text, rect, style }, Some(selection));
    }

    pub fn rect(&self, element: ChartElement, bounds: Rect, drag: Option<ValueDrag>) {
        self.add(element, bounds, Geometry::Rect, drag);
    }

    pub fn fill(&self, element: ChartElement, path: &BezPath, drag: Option<ValueDrag>) {
        if self.capture.is_some() {
            self.add(element, path.bounding_box(), Geometry::Fill(path.clone()), drag);
        }
    }

    pub fn stroke(&self, element: ChartElement, path: &BezPath, width: f64, drag: Option<ValueDrag>) {
        self.clipped_stroke(element, path, width, drag, None);
    }

    pub fn clipped_stroke(&self, element: ChartElement, path: &BezPath, width: f64, drag: Option<ValueDrag>, clips: Option<[Rect; 2]>) {
        if self.capture.is_none() {
            return;
        }
        let mut segments = Vec::new();
        let mut first = Point::ORIGIN;
        let mut previous = Point::ORIGIN;
        let mut segment = |a, b| {
            if let Some(clips) = clips {
                segments.extend(clips.iter().filter_map(|rect| super::clip_seg(a, b, *rect)));
            } else {
                segments.push((a, b));
            }
        };
        kurbo::flatten(path.iter(), 0.5, |element| match element {
            PathEl::MoveTo(to) => {
                first = to;
                previous = to;
            }
            PathEl::LineTo(to) => {
                segment(previous, to);
                previous = to;
            }
            PathEl::ClosePath => {
                segment(previous, first);
                previous = first;
            }
            _ => {}
        });
        if !segments.is_empty() {
            self.add(element, path.bounding_box().inflate(width * 0.5, width * 0.5), Geometry::Stroke(segments, width), drag);
        }
    }

    fn add(&self, element: ChartElement, bounds: Rect, geometry: Geometry, drag: Option<ValueDrag>) {
        if let Some(capture) = self.capture.filter(|_| bounds.is_finite()) {
            capture.borrow_mut().elements.push(ChartRegion { element, bounds, geometry, drag });
        }
    }
}
