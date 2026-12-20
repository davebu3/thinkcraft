//! A visible chart snapshot and a hidden native companion share a shape tag token.

use std::collections::HashMap;
use std::sync::Arc;

use deckcraft_model::chart::{Chart, ChartAnnotations, ChartElementStyles};
use deckcraft_model::style::PictureFill;
use deckcraft_model::{Presentation, Shape, ShapeId, ShapeKind, Slide};

use crate::PptxError;

const ANNOTATIONS: &str = "THINKCRAFT.CHARTANNOTATIONS.V1";
const STYLES: &str = "THINKCRAFT.CHARTELEMENTSTYLES.V1";
const PREVIEW: &str = "THINKCRAFT.CHARTPREVIEW.V1";
const EDITABLE: &str = "THINKCRAFT.CHARTEDITABLE.V1";
// Includes room for each model-limited point name even when JSON escaping expands it.
const MAX_ANNOTATION_BYTES: usize = 384 << 10;
const MAX_STYLE_BYTES: usize = 4 << 20;

pub(crate) type Preview<'a> = dyn Fn(&Presentation, &Slide, &Shape) -> Option<Vec<u8>> + 'a;

pub(crate) fn export_tags(shape: &Shape) -> Vec<(String, String)> {
    let mut tags = shape.tags.clone();
    let ShapeKind::Chart(chart) = &shape.kind else { return tags };
    if !chart.annotations.is_empty()
        && chart.annotations.validate_content().is_ok()
        && let Ok(encoded) = serde_json::to_string(&chart.annotations)
        && encoded.len() <= MAX_ANNOTATION_BYTES
    {
        tags.retain(|(key, _)| key != ANNOTATIONS);
        tags.insert(0, (ANNOTATIONS.into(), encoded));
    }
    if !chart.element_styles.is_empty()
        && let Ok(encoded) = serde_json::to_string(&chart.element_styles)
        && encoded.len() <= MAX_STYLE_BYTES
    {
        tags.retain(|(key, _)| key != STYLES);
        tags.insert(0, (STYLES.into(), encoded));
    }
    tags
}

pub(crate) fn import_chart_edits(shape: &mut Shape) {
    let ShapeKind::Chart(chart) = &mut shape.kind else { return };
    if let Some(encoded) = unique_tag(&shape.tags, ANNOTATIONS).filter(|s| s.len() <= MAX_ANNOTATION_BYTES)
        && let Ok(annotations) = serde_json::from_str::<ChartAnnotations>(encoded)
        && annotations.validate_content().is_ok()
    {
        chart.annotations = annotations;
        shape.tags.retain(|(key, _)| key != ANNOTATIONS);
    }
    if let Some(encoded) = unique_tag(&shape.tags, STYLES).filter(|s| s.len() <= MAX_STYLE_BYTES)
        && let Ok(styles) = serde_json::from_str::<ChartElementStyles>(encoded)
    {
        chart.element_styles = styles;
        shape.tags.retain(|(key, _)| key != STYLES);
    }
}

fn unique_tag<'a>(tags: &'a [(String, String)], key: &str) -> Option<&'a str> {
    let mut values = tags.iter().filter_map(|(name, value)| (name == key).then_some(value.as_str()));
    let value = values.next()?;
    values.next().is_none().then_some(value)
}

fn can_preview(shape: &Shape) -> bool {
    !shape.hidden && shape.xfrm.is_some() && matches!(&shape.kind, ShapeKind::Chart(chart) if has_chart_edits(chart))
}

fn has_chart_edits(chart: &Chart) -> bool {
    !chart.verbatim
        && (!chart.element_styles.is_empty()
            || (chart.supports_annotations() && !chart.annotations.is_empty() && chart.annotations.validate_content().is_ok()))
}

pub(crate) fn with_previews(source: &Presentation, preview: &Preview<'_>) -> Result<Presentation, PptxError> {
    let mut export = source.clone();
    let mut ready = false;
    for (index, slide) in source.slides.iter().enumerate() {
        let mut has_chart_previews = false;
        deckcraft_model::walk(&slide.shapes, &mut |shape, _| has_chart_previews |= can_preview(shape));
        if has_chart_previews {
            if !ready {
                export.fix_next_id();
                ready = true;
            }
            let mut copy = slide.as_ref().clone();
            add_previews(&mut copy.shapes, source, slide, &mut export, preview)?;
            export.slides[index] = Arc::new(copy);
        }
    }
    Ok(export)
}

fn add_previews(
    shapes: &mut Vec<Shape>,
    source: &Presentation,
    slide: &Slide,
    export: &mut Presentation,
    preview: &Preview<'_>,
) -> Result<(), PptxError> {
    let mut output = Vec::with_capacity(shapes.len());
    for mut shape in std::mem::take(shapes) {
        if !shape.hidden
            && let Some(children) = shape.children_mut()
        {
            add_previews(children, source, slide, export, preview)?;
        }
        if can_preview(&shape)
            && let Some(png) = preview(source, slide, &shape)
        {
            // The visible object keeps the animated/clickable shape id and slide z-order.
            let id = ShapeId(export.alloc_id().ok_or_else(|| PptxError::Write("no id available for editable chart".into()))?);
            let token = id.0.to_string();
            let media = export
                .add_media(&format!("thinkcraft-chart-{token}.png"), "image/png", png)
                .ok_or_else(|| PptxError::Write("no id available for chart preview".into()))?;
            output.push(Shape {
                id: shape.id,
                name: shape.name.clone(),
                xfrm: shape.xfrm,
                kind: ShapeKind::Picture { fill: PictureFill { media, ..Default::default() } },
                locked: shape.locked,
                descr: shape.descr.clone(),
                title: shape.title.clone(),
                decorative: shape.decorative,
                click: shape.click.take(),
                hover: shape.hover.take(),
                tags: vec![(PREVIEW.into(), token.clone())],
                ..Default::default()
            });
            shape.id = id;
            shape.hidden = true;
            shape.tags.retain(|(key, _)| key != EDITABLE);
            shape.tags.insert(0, (EDITABLE.into(), token));
        }
        output.push(shape);
    }
    *shapes = output;
    Ok(())
}

#[derive(Default)]
struct Pair {
    previews: Vec<usize>,
    companions: Vec<usize>,
}

pub(crate) fn restore_editable(shapes: &mut Vec<Shape>) {
    for shape in shapes.iter_mut() {
        if let Some(children) = shape.children_mut() {
            restore_editable(children);
        }
    }

    let mut pairs = HashMap::<&str, Pair>::new();
    for (index, shape) in shapes.iter().enumerate() {
        let (key, preview) = match &shape.kind {
            ShapeKind::Picture { .. } if !shape.hidden => (PREVIEW, true),
            ShapeKind::Chart(chart) if shape.hidden && !chart.verbatim && (!chart.element_styles.is_empty() || !chart.annotations.is_empty()) => {
                (EDITABLE, false)
            }
            _ => continue,
        };
        if let Some(token) = unique_tag(&shape.tags, key).filter(|token| token.parse::<u32>().is_ok()) {
            let pair = pairs.entry(token).or_default();
            if preview {
                pair.previews.push(index);
            } else {
                pair.companions.push(index);
            }
        }
    }
    let matched: Vec<(usize, usize)> = pairs
        .into_values()
        .filter_map(|pair| match (pair.previews.as_slice(), pair.companions.as_slice()) {
            ([preview], [companion]) => Some((*preview, *companion)),
            _ => None,
        })
        .collect();
    if matched.is_empty() {
        return;
    }

    let mut items: Vec<Option<Shape>> = std::mem::take(shapes).into_iter().map(Some).collect();
    for (preview, companion) in matched {
        // Each index sits in one pair only, so both are still there; if not, leave the shapes as they were.
        if items[companion].is_none() || items[preview].is_none() {
            continue;
        }
        let (Some(mut chart), Some(picture)) = (items[companion].take(), items[preview].take()) else {
            continue;
        };
        chart.id = picture.id;
        chart.name = picture.name;
        // Office graphic frames cannot store chart rotation or flips, but pictures can.
        chart.xfrm = picture.xfrm;
        chart.hidden = picture.hidden;
        chart.locked = picture.locked;
        chart.descr = picture.descr;
        chart.title = picture.title;
        chart.decorative = picture.decorative;
        chart.click = picture.click;
        chart.hover = picture.hover;
        chart.tags.retain(|(key, _)| key != EDITABLE);
        items[preview] = Some(chart);
    }
    shapes.extend(items.into_iter().flatten());
}

#[cfg(test)]
mod tests {
    use super::*;
    use deckcraft_model::chart::{Chart, ChartAnnotation, ChartType};

    #[test]
    fn chart_previews_require_one_complementary_companion_in_the_same_group() {
        let picture =
            Shape { kind: ShapeKind::Picture { fill: PictureFill::default() }, tags: vec![(PREVIEW.into(), "123".into())], ..Default::default() };
        let mut chart = Chart::sample(ChartType::Column);
        chart.annotations.marks.push(ChartAnnotation::ValueLine { value: 10.5, label: String::new(), anchor: None });
        let companion =
            Shape { kind: ShapeKind::Chart(Box::new(chart)), tags: vec![(EDITABLE.into(), "123".into())], hidden: true, ..Default::default() };
        let group = Shape { kind: ShapeKind::Group { children: vec![companion.clone()], child: Default::default() }, ..Default::default() };
        let mut shapes = vec![picture.clone(), group];
        restore_editable(&mut shapes);
        assert!(matches!(shapes[0].kind, ShapeKind::Picture { .. }));
        assert_eq!(shapes[1].children().len(), 1);
        let mut duplicates = vec![picture.clone(), picture, companion];
        restore_editable(&mut duplicates);
        assert_eq!(duplicates.len(), 3);
    }
}
