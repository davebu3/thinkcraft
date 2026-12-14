//! ThinkCraft's chart types at the shared DrawingML model boundary.

use craft_drawingml::chart as drawingml;
use craft_xml::{El, Local};
use deckcraft_model::chart::{Chart, ChartType};

const MEKKO_URI: &str = "urn:thinkcraft:chart-metadata:mekko:v1";

pub(crate) fn write_extension(chart: &Chart, drawing: &mut drawingml::Chart) {
    let mekko_type = match chart.kind {
        ChartType::PercentMekko => Some("percentMekko"),
        ChartType::BarMekko => Some("barMekko"),
        ChartType::PercentArea => None,
        _ => return,
    };
    // Let the shared writer handle the chart, axis, and relationship rules before adding the
    // small feature-specific change. The package writer will serialize this finished part.
    let (bytes, retains_relationships) = drawingml::write::chart_xml(drawing);
    let Ok(mut root) = craft_drawingml::xmlx::parse(&bytes) else { return };
    if let Some(kind) = mekko_type {
        write_mekko(&mut root, kind, &chart.category_widths);
    } else {
        write_percent_area(&mut root);
    }
    if !retains_relationships {
        drawing.kept = Default::default();
    }
    drawing.raw = Some(root.to_xml());
    drawing.verbatim = true;
}

fn write_percent_area(root: &mut El) {
    let Some(plot) = root.child_mut(Local("chart")).and_then(|chart| chart.child_mut(Local("plotArea"))) else { return };
    if let Some(grouping) =
        plot.elements_mut().find(|element| matches!(element.local(), "areaChart" | "area3DChart")).and_then(|area| area.child_mut(Local("grouping")))
    {
        grouping.set_attr("val", "percentStacked");
    }
    if let Some(format) = plot.child_mut(Local("valAx")).and_then(|axis| axis.child_mut(Local("numFmt")))
        && format.attr_local("sourceLinked") == Some("1")
        && format.attr_local("formatCode") == Some("General")
    {
        format.set_attr("formatCode", "0%");
    }
}

fn write_mekko(root: &mut El, kind: &str, widths: &[f64]) {
    let mut metadata = El::new("tc:mekko").with_attr("xmlns:tc", MEKKO_URI).with_attr("schemaVersion", 1).with_attr("type", kind);
    for (index, width) in widths.iter().enumerate() {
        metadata.push(El::new("tc:width").with_attr("idx", index).with_attr("val", width));
    }
    let extension = El::new(chart_name(root, "ext")).with_attr("uri", MEKKO_URI).with_child(metadata);
    let list_name = chart_name(root, "extLst");
    if let Some(list) = root.child_mut(Local("extLst")) {
        if let Some(previous) = list.elements_mut().find(|child| child.is(Local("ext")) && child.attr_local("uri") == Some(MEKKO_URI)) {
            *previous = extension;
        } else {
            list.push(extension);
        }
    } else {
        root.push(El::new(list_name).with_child(extension));
    }
}

fn chart_name(root: &El, name: &str) -> String {
    let prefix = root.prefix();
    if prefix.is_empty() { name.to_owned() } else { format!("{prefix}:{name}") }
}

pub(crate) fn read_extension(raw: &str, fallback: ChartType, categories: usize) -> Option<(ChartType, Vec<f64>)> {
    if !matches!(fallback, ChartType::StackedArea | ChartType::PercentColumn | ChartType::StackedColumn) {
        return None;
    }
    let mut root = craft_drawingml::xmlx::parse(raw.as_bytes()).ok()?;
    craft_drawingml::xmlx::resolve_mc(&mut root);
    if fallback == ChartType::StackedArea {
        let plot = root.path(&[Local("chart"), Local("plotArea")])?;
        let area = plot.child(Local("areaChart")).or_else(|| plot.child(Local("area3DChart")))?;
        return (area.child(Local("grouping"))?.attr_local("val")? == "percentStacked").then_some((ChartType::PercentArea, Vec::new()));
    }
    let metadata = root
        .child(Local("extLst"))?
        .children(Local("ext"))
        .find(|extension| extension.attr_local("uri") == Some(MEKKO_URI))?
        .child(Local("mekko"))?;
    if metadata.attr_local("schemaVersion") != Some("1") {
        return None;
    }
    let kind = match (fallback, metadata.attr_local("type")) {
        (ChartType::PercentColumn, Some("percentMekko")) => ChartType::PercentMekko,
        (ChartType::StackedColumn, Some("barMekko")) => ChartType::BarMekko,
        _ => return None,
    };
    let mut widths = vec![None; categories];
    for entry in metadata.children(Local("width")) {
        let index = entry.attr_local("idx")?.parse::<usize>().ok()?;
        let width = entry.attr_local("val")?.parse::<f64>().ok()?;
        if !width.is_finite() || width <= 0.0 || widths.get_mut(index)?.replace(width).is_some() {
            return None;
        }
    }
    let widths: Vec<_> = widths.into_iter().flatten().collect();
    if widths.len() == categories || (widths.is_empty() && kind == ChartType::PercentMekko) { Some((kind, widths)) } else { None }
}
