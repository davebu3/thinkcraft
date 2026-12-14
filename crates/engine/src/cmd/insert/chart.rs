use super::{
    Chart, ChartType, Result, RunKind, Session, Shape, ShapeKind, Value, Xfrm, add_shape, bad, bool_param, color_value, edit_shapes, json,
    rect_param, str_param,
};
use deckcraft_model::chart::{ChartElement, ChartElementStyle};

const WORKBOOK_LINK_TAG: &str = "thinkcraft.workbookLink.v1";

pub fn chart_type(name: &str) -> ChartType {
    match name.to_ascii_lowercase().replace(['-', '_', ' '], "").as_str() {
        "bar" | "clusteredbar" => ChartType::Bar,
        "stackedbar" => ChartType::StackedBar,
        "percentbar" => ChartType::PercentBar,
        "line" => ChartType::Line,
        "linemarkers" | "linewithmarkers" => ChartType::LineMarkers,
        "stackedline" => ChartType::StackedLine,
        "area" => ChartType::Area,
        "stackedarea" => ChartType::StackedArea,
        "percentarea" | "percentstackedarea" => ChartType::PercentArea,
        "percentmekko" | "mekko" | "marimekko" => ChartType::PercentMekko,
        "barmekko" => ChartType::BarMekko,
        "pie" => ChartType::Pie,
        "doughnut" | "donut" => ChartType::Doughnut,
        "scatter" | "xy" => ChartType::Scatter,
        "bubble" => ChartType::Bubble,
        "radar" => ChartType::Radar,
        "filledradar" => ChartType::FilledRadar,
        "stackedcolumn" => ChartType::StackedColumn,
        "percentcolumn" => ChartType::PercentColumn,
        "waterfall" => ChartType::Waterfall,
        "funnel" => ChartType::Funnel,
        "histogram" => ChartType::Histogram,
        "pareto" => ChartType::Pareto,
        "treemap" => ChartType::Treemap,
        "sunburst" => ChartType::Sunburst,
        "boxwhisker" | "box" => ChartType::BoxWhisker,
        "stock" => ChartType::Stock,
        "surface" => ChartType::Surface,
        "combo" => ChartType::Combo,
        _ => ChartType::Column,
    }
}

pub(super) fn chart(s: &mut Session, p: &Value) -> Result<Value> {
    let kind = chart_type(str_param(p, "type").unwrap_or("column"));
    let mut c = Chart::sample(kind);
    if let Some(cats) = p.get("categories").and_then(Value::as_array) {
        c.categories = cats.iter().map(|v| v.as_str().map(String::from).unwrap_or_else(|| v.to_string())).collect();
    }
    if let Some(series) = p.get("series").and_then(Value::as_array) {
        c.series = series
            .iter()
            .map(|sv| deckcraft_model::chart::Series {
                name: sv.get("name").and_then(Value::as_str).unwrap_or("Series").to_string(),
                values: sv.get("values").and_then(Value::as_array).map(|a| a.iter().map(Value::as_f64).collect()).unwrap_or_default(),
                ..Default::default()
            })
            .collect();
    }
    if let Some(widths) = parse_category_widths(p.get("categoryWidths"), "insert.chart")? {
        c.category_widths = widths;
    }
    if let Some(t) = p.get("title") {
        c.title = t.as_str().map(String::from);
    }
    validate_percent_area(kind, &c.series, "insert.chart")?;
    if matches!(kind, ChartType::PercentMekko | ChartType::BarMekko) && p.get("series").is_some() {
        validate_mekko_chart(&c, "insert.chart")?;
    }
    let size = s.doc()?.doc.slide_size;
    let rect = rect_param(p, "rect").unwrap_or(Xfrm::new(size.width * 0.15, size.height * 0.15, size.width * 0.7, size.height * 0.7));
    let id = add_shape(s, "insert.chart", Shape { xfrm: Some(rect), kind: ShapeKind::Chart(Box::new(c)), ..Default::default() }, true)?;
    Ok(json!({"id": id}))
}

#[allow(dead_code)]
fn _kinds() -> RunKind {
    RunKind::Text
}

fn with_chart(s: &mut Session, p: &Value, cmd: &str, f: impl Fn(&mut Chart) -> Result<()>) -> Result<Value> {
    edit_shapes(s, p, cmd, |sh| match &mut sh.kind {
        ShapeKind::Chart(c) => f(c),
        _ => Err(bad(cmd, "not a chart")),
    })
}

pub(super) fn chart_annotations(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "chart.annotations";
    let source = p.get("annotations").ok_or_else(|| bad(CMD, "annotations are required"))?;
    let annotations: deckcraft_model::chart::ChartAnnotations =
        serde_json::from_value(source.clone()).map_err(|error| bad(CMD, &error.to_string()))?;
    with_chart(s, p, CMD, |chart| {
        annotations.validate(chart).map_err(|message| bad(CMD, message))?;
        if chart.annotations.marks.len() != annotations.marks.len() || annotations.axis_break.is_none() {
            let previous = &chart.annotations.marks;
            let remap = |index: usize| {
                let original = previous.get(index)?;
                let mut matches = annotations.marks.iter().enumerate().filter(|(_, mark)| *mark == original);
                let result = matches.next()?.0;
                matches.next().is_none().then_some(result)
            };
            let same_count = previous.len() == annotations.marks.len();
            chart.element_styles.remap(|element| match element {
                ChartElement::Annotation { index } if !same_count => remap(index).map(|index| ChartElement::Annotation { index }),
                ChartElement::AnnotationLabel { index } if !same_count => remap(index).map(|index| ChartElement::AnnotationLabel { index }),
                ChartElement::AxisBreak if annotations.axis_break.is_none() => None,
                _ => Some(element),
            });
        }
        chart.annotations = annotations.clone();
        Ok(())
    })
}

pub(super) fn chart_element_style(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "chart.elementStyle";
    let element = element_param(p, CMD)?;
    let source = p.get("style").ok_or_else(|| bad(CMD, "style is required"))?;
    let mut source = source.clone();
    // Interactive controls send the same hex or theme strings as the other color commands.
    if let Some(raw) = source.get("color").and_then(Value::as_str) {
        let color = color_value(&Value::String(raw.to_owned())).ok_or_else(|| bad(CMD, "invalid color"))?;
        source["color"] = json!(color);
    }
    let style: ChartElementStyle = serde_json::from_value(source).map_err(|error| bad(CMD, &error.to_string()))?;
    edit_shapes(s, p, CMD, |shape| {
        if shape.locked {
            return Err(bad(CMD, "Unlock the chart before editing its elements."));
        }
        let ShapeKind::Chart(chart) = &mut shape.kind else { return Err(bad(CMD, "not a chart")) };
        if chart.verbatim {
            return Err(bad(CMD, "Chart elements are unavailable in a preserved Office chart."));
        }
        let present = match element {
            ChartElement::Point { series, point } | ChartElement::DataLabel { series, point } => {
                chart.series.get(series).is_some_and(|series| point < series.values.len())
            }
            ChartElement::Series { series } => series < chart.series.len(),
            ChartElement::CategoryLabel { index } => index < chart.categories.len(),
            ChartElement::LegendEntry { index } => index < chart.series.len().max(chart.categories.len()).max(3),
            ChartElement::Annotation { index } | ChartElement::AnnotationLabel { index } => index < chart.annotations.marks.len(),
            ChartElement::AxisBreak => chart.annotations.axis_break.is_some(),
            _ => true,
        };
        if !present && !style.is_empty() {
            return Err(bad(CMD, "The chart element is no longer available."));
        }
        chart.element_styles.set(element, style.clone()).map_err(|message| bad(CMD, message))
    })
}

pub(super) fn chart_element_value(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "chart.elementValue";
    let ChartElement::Point { series, point } = element_param(p, CMD)? else { return Err(bad(CMD, "Choose a plotted data point.")) };
    let value = p.get("value").and_then(Value::as_f64).filter(|value| value.is_finite()).ok_or_else(|| bad(CMD, "Enter a finite point value."))?;
    edit_shapes(s, p, CMD, |shape| {
        if shape.locked {
            return Err(bad(CMD, "Unlock the chart before editing its data."));
        }
        if shape.tags.iter().any(|(tag, _)| tag.eq_ignore_ascii_case(WORKBOOK_LINK_TAG)) {
            return Err(bad(CMD, "Edit this value in the linked workbook, then refresh the chart."));
        }
        let ShapeKind::Chart(chart) = &mut shape.kind else { return Err(bad(CMD, "not a chart")) };
        if !chart.supports_element_values() {
            return Err(bad(CMD, "Edit the source data to update this chart's calculated values."));
        }
        if chart.kind == ChartType::Waterfall && series != 0 {
            return Err(bad(CMD, "Waterfalls use the first series."));
        }
        let point = chart
            .series
            .get_mut(series)
            .and_then(|series| series.values.get_mut(point))
            .ok_or_else(|| bad(CMD, "The chart point is no longer available."))?;
        *point = Some(value);
        validate_percent_area(chart.kind, &chart.series, CMD)?;
        if matches!(chart.kind, ChartType::PercentMekko | ChartType::BarMekko) {
            validate_mekko_chart(chart, CMD)?;
        }
        chart.raw = None;
        Ok(())
    })
}

fn element_param(p: &Value, cmd: &str) -> Result<ChartElement> {
    let source = p.get("element").ok_or_else(|| bad(cmd, "element is required"))?;
    serde_json::from_value(source.clone()).map_err(|error| bad(cmd, &error.to_string()))
}

pub(super) fn chart_type_cmd(s: &mut Session, p: &Value) -> Result<Value> {
    let k = chart_type(str_param(p, "type").unwrap_or("column"));
    with_chart(s, p, "chart.type", |c| {
        validate_percent_area(k, &c.series, "chart.type")?;
        let mut candidate = c.clone();
        candidate.kind = k;
        if matches!(k, ChartType::PercentMekko | ChartType::BarMekko) {
            let width_role_pending =
                k == ChartType::BarMekko && matches!(candidate.mekko_layout(), Err(deckcraft_model::chart::MekkoLayoutError::WidthsRequired));
            if !width_role_pending {
                validate_mekko_chart(&candidate, "chart.type")?;
            }
        }
        c.kind = k;
        c.vary_colors =
            matches!(k, ChartType::Pie | ChartType::Doughnut | ChartType::Funnel | ChartType::Treemap | ChartType::Sunburst | ChartType::Waterfall)
                || c.series.len() == 1 && c.vary_colors;
        if matches!(k, ChartType::Waterfall | ChartType::Histogram | ChartType::Pareto | ChartType::BoxWhisker) {
            c.gridlines = true;
        }
        c.raw = None;
        Ok(())
    })
}

pub(super) fn chart_data(s: &mut Session, p: &Value) -> Result<Value> {
    let update = parse_chart_data_update(p, "chart.data")?;
    edit_shapes(s, p, "chart.data", |shape| {
        validate_chart_data_update(shape, &update, "chart.data")?;
        apply_chart_data_update(shape, &update, "chart.data")
    })
}

/// Apply per-object source refreshes in one edit/undo transaction. Every update is parsed before
/// the document clone is committed, so a bad target or payload leaves all charts untouched.
pub(super) fn chart_data_batch(s: &mut Session, p: &Value) -> Result<Value> {
    let entries = p.get("updates").and_then(Value::as_array).cloned().unwrap_or_default();
    let text_entries = p.get("textUpdates").and_then(Value::as_array).cloned().unwrap_or_default();
    if entries.is_empty() && text_entries.is_empty() || entries.len() + text_entries.len() > 500 {
        return Err(bad("chart.dataBatch", "updates must contain between 1 and 500 linked objects"));
    }
    let mut updates = std::collections::BTreeMap::new();
    for entry in entries {
        let id = entry
            .get("id")
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
            .ok_or_else(|| bad("chart.dataBatch", "every update needs a valid chart id"))?;
        if updates.contains_key(&id) {
            return Err(bad("chart.dataBatch", "chart ids must be unique"));
        }
        let update = parse_chart_data_update(&entry, "chart.dataBatch")?;
        updates.insert(id, update);
    }
    let mut text_updates = std::collections::BTreeMap::new();
    for entry in text_entries {
        let id = entry
            .get("id")
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
            .ok_or_else(|| bad("chart.dataBatch", "every text update needs a valid shape id"))?;
        if updates.contains_key(&id) || text_updates.contains_key(&id) {
            return Err(bad("chart.dataBatch", "linked object ids must be unique"));
        }
        let fields = entry.get("updates").and_then(Value::as_array).ok_or_else(|| bad("chart.dataBatch", "every text target needs field updates"))?;
        let mut values = std::collections::HashMap::new();
        let mut links = std::collections::HashMap::new();
        for field in fields {
            let field_id = field
                .get("fieldId")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| bad("chart.dataBatch", "every text update needs a field ID"))?;
            let value = field.get("value").and_then(Value::as_str).ok_or_else(|| bad("chart.dataBatch", "every text update needs a text value"))?;
            if values.insert(field_id.to_owned(), value.to_owned()).is_some() {
                return Err(bad("chart.dataBatch", "text field IDs must be unique per shape"));
            }
            let link = field
                .get("link")
                .cloned()
                .filter(Value::is_object)
                .ok_or_else(|| bad("chart.dataBatch", "every text update needs source metadata"))?;
            serde_json::to_string(&link).map_err(|error| bad("chart.dataBatch", &format!("could not save workbook link: {error}")))?;
            links.insert(field_id.to_owned(), link);
        }
        if values.is_empty() {
            return Err(bad("chart.dataBatch", "text field updates must not be empty"));
        }
        text_updates.insert(id, (values, links));
    }
    s.edit(|doc, _selection| {
        let mut found = std::collections::BTreeSet::new();
        for slide in &doc.slides {
            for shape in &slide.shapes {
                if let Some(update) = updates.get(&shape.id.0) {
                    if !matches!(&shape.kind, ShapeKind::Chart(_)) {
                        return Err(bad("chart.dataBatch", "every target must be a chart"));
                    }
                    validate_chart_data_update(shape, update, "chart.dataBatch")?;
                    found.insert(shape.id.0);
                    // Serialize while still in the validation phase; the mutation below cannot
                    // discover malformed provenance after partially changing an earlier chart.
                    if let Some(link) = &update.link {
                        serde_json::to_string(link).map_err(|error| bad("chart.dataBatch", &format!("could not save workbook link: {error}")))?;
                    }
                } else if let Some((values, _)) = text_updates.get(&shape.id.0) {
                    let raw = shape
                        .tags
                        .iter()
                        .find(|(name, _)| name == "thinkcraft.textLink.v1")
                        .ok_or_else(|| bad("chart.dataBatch", "text target has no saved workbook link"))?;
                    let record: Value =
                        serde_json::from_str(&raw.1).map_err(|error| bad("chart.dataBatch", &format!("saved text link is invalid: {error}")))?;
                    let bindings =
                        record.get("bindings").and_then(Value::as_array).ok_or_else(|| bad("chart.dataBatch", "saved text bindings are invalid"))?;
                    if values.keys().any(|field_id| !bindings.iter().any(|binding| binding["fieldId"].as_str() == Some(field_id))) {
                        return Err(bad("chart.dataBatch", "text update references an unknown field ID"));
                    }
                    found.insert(shape.id.0);
                }
            }
        }
        if found.len() != updates.len() + text_updates.len() {
            return Err(bad("chart.dataBatch", "one or more linked objects are missing from this presentation"));
        }
        for slide in &mut doc.slides {
            for shape in &mut std::sync::Arc::make_mut(slide).shapes {
                if let Some(update) = updates.get(&shape.id.0) {
                    apply_chart_data_update(shape, update, "chart.dataBatch")?;
                } else if let Some((values, links)) = text_updates.get(&shape.id.0) {
                    super::text_fields::apply_text_field_values(shape, values, links, "chart.dataBatch")?;
                }
            }
        }
        Ok(Value::from(updates.len() + text_updates.len()))
    })
}

fn validate_chart_data_update(shape: &Shape, update: &ChartDataUpdate, cmd: &str) -> Result<()> {
    let ShapeKind::Chart(chart) = &shape.kind else { return Err(bad(cmd, "target is not a chart")) };
    if matches!(chart.kind, ChartType::Scatter | ChartType::Bubble) {
        validate_xy_chart(chart, update, cmd)?;
    }
    if chart.kind == ChartType::PercentArea {
        validate_percent_area(chart.kind, update.series.as_deref().unwrap_or(&chart.series), cmd)?;
    }
    let data_changed = update.categories.is_some() || update.series.is_some();
    if chart.kind == ChartType::BarMekko && data_changed && update.category_widths.is_none() {
        return Err(bad(cmd, "Bar Mekko data requires an explicitly mapped Width value for every category"));
    }
    if matches!(chart.kind, ChartType::PercentMekko | ChartType::BarMekko) {
        let mut candidate = chart.as_ref().clone();
        if let Some(categories) = &update.categories {
            candidate.categories = categories.clone();
        }
        if let Some(series) = &update.series {
            candidate.series = series.clone();
        }
        if let Some(widths) = &update.category_widths {
            candidate.category_widths = widths.clone();
        } else if chart.kind == ChartType::PercentMekko && data_changed {
            candidate.category_widths.clear();
        }
        validate_mekko_chart(&candidate, cmd)?;
    }
    Ok(())
}

fn validate_xy_chart(chart: &Chart, update: &ChartDataUpdate, cmd: &str) -> Result<()> {
    let categories = update.categories.as_deref().unwrap_or(&chart.categories);
    let mut series = update.series.clone().unwrap_or_else(|| chart.series.clone());
    if update.series.is_some() {
        for (index, next) in series.iter_mut().enumerate() {
            let matches = chart.series.iter().filter(|current| current.name == next.name).collect::<Vec<_>>();
            let previous = if matches.len() == 1 { matches.first().copied() } else { chart.series.get(index) };
            if next.x_values.is_empty() {
                if let Some(previous) = previous {
                    next.x_values = previous.x_values.clone();
                }
            }
            if next.sizes.is_empty() {
                if let Some(previous) = previous {
                    next.sizes = previous.sizes.clone();
                }
            }
        }
    }
    if categories.is_empty() || series.is_empty() {
        return Err(bad(cmd, "scatter/bubble charts need point labels and at least one mapped series"));
    }
    for (index, item) in series.iter().enumerate() {
        if item.values.len() != categories.len() || item.x_values.len() != categories.len() {
            return Err(bad(cmd, &format!("scatter/bubble series {} needs one X and Y value for every point", index + 1)));
        }
        if item.x_values.iter().chain(&item.values).flatten().any(|value| !value.is_finite()) {
            return Err(bad(cmd, "scatter/bubble coordinates must be finite numbers or blank"));
        }
        if chart.kind == ChartType::Bubble {
            if item.sizes.len() != categories.len() {
                return Err(bad(cmd, &format!("bubble series {} needs one Size value for every point", index + 1)));
            }
            if item.sizes.iter().flatten().any(|size| !size.is_finite() || *size < 0.0) {
                return Err(bad(cmd, "bubble sizes must be finite and non-negative"));
            }
        }
    }
    Ok(())
}

fn validate_mekko_chart(chart: &Chart, cmd: &str) -> Result<()> {
    use deckcraft_model::chart::MekkoLayoutError;
    chart.mekko_layout().map(|_| ()).map_err(|error| {
        let message = match error {
            MekkoLayoutError::NotMekko => "chart is not a Mekko chart",
            MekkoLayoutError::EmptyCategories | MekkoLayoutError::EmptySeries => "Mekko requires categories and at least one series",
            MekkoLayoutError::WidthCountMismatch => "Mekko requires one width for each category",
            MekkoLayoutError::WidthsRequired => "Bar Mekko requires an explicitly mapped width for each category",
            MekkoLayoutError::InvalidWidth => "Mekko widths must be finite positive numbers",
            MekkoLayoutError::MissingValue => "Mekko requires complete numeric values",
            MekkoLayoutError::InvalidValue => "Mekko values must be finite and non-negative",
            MekkoLayoutError::NonPositiveCategoryTotal => "Percentage Mekko requires positive category totals",
        };
        bad(cmd, message)
    })
}

fn validate_percent_area(kind: ChartType, series: &[deckcraft_model::chart::Series], cmd: &str) -> Result<()> {
    if kind != ChartType::PercentArea {
        return Ok(());
    }
    if series.is_empty() {
        return Err(bad(cmd, "100% stacked area requires at least one series"));
    }
    let category_count = series.first().map_or(0, |item| item.values.len());
    if series.iter().any(|item| item.values.len() != category_count) {
        return Err(bad(cmd, "100% stacked area requires equal-length, complete series"));
    }
    for (series_index, item) in series.iter().enumerate() {
        for (category_index, value) in item.values.iter().enumerate() {
            match value {
                Some(value) if value.is_finite() && *value >= 0.0 => {}
                Some(_) => return Err(bad(cmd, "100% stacked area requires finite, non-negative values")),
                None => {
                    return Err(bad(
                        cmd,
                        &format!("100% stacked area requires complete values (series {}, category {})", series_index + 1, category_index + 1),
                    ));
                }
            }
        }
    }
    Ok(())
}

struct ChartDataUpdate {
    categories: Option<Vec<String>>,
    series: Option<Vec<deckcraft_model::chart::Series>>,
    category_widths: Option<Vec<f64>>,
    levels: Option<Vec<Vec<String>>>,
    link: Option<Value>,
}

fn parse_chart_data_update(p: &Value, cmd: &str) -> Result<ChartDataUpdate> {
    let categories = p
        .get("categories")
        .and_then(Value::as_array)
        .map(|values| values.iter().map(|value| value.as_str().map(String::from).unwrap_or_else(|| value.to_string())).collect());
    let series = p.get("series").and_then(Value::as_array).map(|values| {
        values
            .iter()
            .map(|value| deckcraft_model::chart::Series {
                name: value.get("name").and_then(Value::as_str).unwrap_or("Series").to_owned(),
                values: value.get("values").and_then(Value::as_array).map(|values| values.iter().map(Value::as_f64).collect()).unwrap_or_default(),
                x_values: value.get("xValues").and_then(Value::as_array).map(|values| values.iter().map(Value::as_f64).collect()).unwrap_or_default(),
                sizes: value.get("sizes").and_then(Value::as_array).map(|values| values.iter().map(Value::as_f64).collect()).unwrap_or_default(),
                ..Default::default()
            })
            .collect()
    });
    let category_widths = parse_category_widths(p.get("categoryWidths"), cmd)?;
    let levels = p.get("levels").and_then(Value::as_array).map(|values| {
        values
            .iter()
            .take(deckcraft_model::chart::MAX_LEVELS)
            .map(|level| {
                level
                    .as_array()
                    .map(|items| items.iter().map(|value| value.as_str().map(String::from).unwrap_or_else(|| value.to_string())).collect())
                    .unwrap_or_default()
            })
            .collect()
    });
    if categories.is_none() && series.is_none() && category_widths.is_none() && levels.is_none() && p.get("offlinevizLink").is_none() {
        return Err(bad(cmd, "an update must contain data or workbook link metadata"));
    }
    Ok(ChartDataUpdate { categories, series, category_widths, levels, link: p.get("offlinevizLink").cloned() })
}

fn parse_category_widths(value: Option<&Value>, cmd: &str) -> Result<Option<Vec<f64>>> {
    let Some(value) = value else { return Ok(None) };
    let values = value.as_array().ok_or_else(|| bad(cmd, "categoryWidths must be an array of finite positive numbers"))?;
    let widths = values
        .iter()
        .map(|value| {
            value
                .as_f64()
                .filter(|width| width.is_finite() && *width > 0.0)
                .ok_or_else(|| bad(cmd, "categoryWidths must contain only finite positive numbers"))
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Some(widths))
}

fn apply_chart_data_update(shape: &mut Shape, update: &ChartDataUpdate, cmd: &str) -> Result<()> {
    let ShapeKind::Chart(chart) = &mut shape.kind else { return Err(bad(cmd, "target is not a chart")) };
    let old_categories = chart.categories.clone();
    let old_link = shape.tags.iter().find(|(name, _)| name == WORKBOOK_LINK_TAG).and_then(|(_, raw)| serde_json::from_str::<Value>(raw).ok());
    let old_category_keys = old_link.as_ref().and_then(|link| aligned_unique_keys(link.get("categoryKeys"), old_categories.len()));
    let old_series_keys = old_link.as_ref().and_then(|link| aligned_unique_keys(link.get("seriesKeys"), chart.series.len()));
    let new_category_keys = update
        .link
        .as_ref()
        .and_then(|link| aligned_unique_keys(link.get("categoryKeys"), update.categories.as_ref().unwrap_or(&chart.categories).len()));
    let new_series_keys =
        update.link.as_ref().and_then(|link| aligned_unique_keys(link.get("seriesKeys"), update.series.as_ref().unwrap_or(&chart.series).len()));
    if !chart.element_styles.is_empty() && (update.categories.is_some() || update.series.is_some()) {
        let next_categories = update.categories.as_ref().unwrap_or(&chart.categories);
        let next_series = update.series.as_ref().unwrap_or(&chart.series);
        let category_map = chart_style_indices(
            old_categories.iter().map(String::as_str),
            next_categories.iter().map(String::as_str),
            old_category_keys.as_deref().zip(new_category_keys.as_deref()),
        );
        let series_map = chart_style_indices(
            chart.series.iter().map(|series| series.name.as_str()),
            next_series.iter().map(|series| series.name.as_str()),
            old_series_keys.as_deref().zip(new_series_keys.as_deref()),
        );
        chart.element_styles.remap(|element| {
            let category = |index| category_map.get(index).copied().flatten();
            let series_index = |index| series_map.get(index).copied().flatten();
            let data_point = |series: usize, point: usize| {
                let series = series_index(series)?;
                let point = if matches!(chart.kind, ChartType::Scatter | ChartType::Bubble) || point >= old_categories.len() {
                    point
                } else {
                    category(point)?
                };
                next_series.get(series).filter(|item| point < item.values.len()).map(|_| (series, point))
            };
            match element {
                ChartElement::Series { series } => series_index(series).map(|series| ChartElement::Series { series }),
                ChartElement::Point { series, point } => data_point(series, point).map(|(series, point)| ChartElement::Point { series, point }),
                ChartElement::DataLabel { series, point } => {
                    data_point(series, point).map(|(series, point)| ChartElement::DataLabel { series, point })
                }
                ChartElement::CategoryLabel { index } => category(index).map(|index| ChartElement::CategoryLabel { index }),
                ChartElement::LegendEntry { index } if matches!(chart.kind, ChartType::Pie | ChartType::Doughnut) => {
                    category(index).map(|index| ChartElement::LegendEntry { index })
                }
                ChartElement::LegendEntry { index } if chart.kind != ChartType::Waterfall => {
                    series_index(index).map(|index| ChartElement::LegendEntry { index })
                }
                _ => Some(element),
            }
        });
    }
    if !chart.annotations.marks.is_empty() {
        let category_renames = linked_annotation_renames(
            old_categories.iter().map(String::as_str),
            update.categories.as_ref().unwrap_or(&chart.categories).iter().map(String::as_str),
            old_category_keys.as_deref(),
            new_category_keys.as_deref(),
        );
        let series_renames = linked_annotation_renames(
            chart.series.iter().map(|series| series.name.as_str()),
            update.series.as_ref().unwrap_or(&chart.series).iter().map(|series| series.name.as_str()),
            old_series_keys.as_deref(),
            new_series_keys.as_deref(),
        );
        use deckcraft_model::chart::ChartAnnotation;
        for mark in &mut chart.annotations.marks {
            let points = match mark {
                ChartAnnotation::ValueLine { anchor, .. } => [anchor.as_mut(), None],
                ChartAnnotation::Difference { from, to } | ChartAnnotation::Cagr { from, to, .. } => [Some(from), Some(to)],
            };
            for point in points.into_iter().flatten() {
                if let Some(&name) = category_renames.get(point.category.as_str()) {
                    point.category = name.to_owned();
                }
                if let Some(&name) = series_renames.get(point.series.as_str()) {
                    point.series = name.to_owned();
                }
            }
        }
    }
    if let Some(categories) = &update.categories {
        chart.categories = categories.clone();
    }
    if let Some(widths) = &update.category_widths {
        chart.category_widths = widths.clone();
    } else if chart.kind == ChartType::PercentMekko && (update.categories.is_some() || update.series.is_some()) {
        chart.category_widths.clear();
    }
    if let Some(levels) = &update.levels {
        chart.category_levels = levels.clone();
    }
    if let Some(series) = &update.series {
        // Match unique names first so workbook column reordering preserves series formatting.
        let old = std::mem::take(&mut chart.series);
        let new_categories = chart.categories.clone();
        let id_positions = match (&old_series_keys, &new_series_keys) {
            (Some(old_keys), Some(_)) => {
                Some(old_keys.iter().enumerate().map(|(index, key)| (key.as_str(), index)).collect::<std::collections::HashMap<_, _>>())
            }
            _ => None,
        };
        chart.series = series
            .iter()
            .enumerate()
            .map(|(index, next)| {
                let by_id = new_series_keys
                    .as_ref()
                    .and_then(|keys| keys.get(index))
                    .and_then(|key| id_positions.as_ref()?.get(key.as_str()))
                    .and_then(|old_index| old.get(*old_index));
                let name_matches = old.iter().filter(|current| current.name == next.name).collect::<Vec<_>>();
                let mut current = by_id
                    .cloned()
                    .or_else(|| (name_matches.len() == 1).then(|| name_matches[0].clone()))
                    .unwrap_or_else(|| old.get(index).cloned().unwrap_or_default());
                current.name = next.name.clone();
                current.values = next.values.clone();
                if !next.x_values.is_empty() {
                    current.x_values = next.x_values.clone();
                }
                if !next.sizes.is_empty() {
                    current.sizes = next.sizes.clone();
                }
                if update.categories.is_some() {
                    current.point_fills = match (&old_category_keys, &new_category_keys) {
                        (Some(old_keys), Some(new_keys)) => remap_point_fills_by_keys(old_keys, new_keys, &current.point_fills),
                        _ => remap_point_fills(&old_categories, &new_categories, &current.point_fills),
                    };
                }
                current
            })
            .collect();
    }
    chart.raw = None;
    if let Some(link) = &update.link {
        let serialized = serde_json::to_string(link).map_err(|error| bad(cmd, &format!("could not save workbook link: {error}")))?;
        shape.tags.retain(|(name, _)| name != WORKBOOK_LINK_TAG);
        shape.tags.push((WORKBOOK_LINK_TAG.into(), serialized));
    }
    Ok(())
}

fn chart_style_indices<'a>(
    old: impl Iterator<Item = &'a str>,
    new: impl Iterator<Item = &'a str>,
    keys: Option<(&[String], &[String])>,
) -> Vec<Option<usize>> {
    use std::collections::HashMap;
    if let Some((old_keys, new_keys)) = keys {
        let positions: HashMap<_, _> = new_keys.iter().enumerate().map(|(index, key)| (key, index)).collect();
        return old_keys.iter().map(|key| positions.get(key).copied()).collect();
    }
    let old: Vec<_> = old.collect();
    let new: Vec<_> = new.collect();
    if old == new {
        return (0..old.len()).map(Some).collect();
    }
    let mut counts = HashMap::new();
    for name in &old {
        *counts.entry(*name).or_insert(0usize) += 1;
    }
    let mut positions = HashMap::new();
    for (index, name) in new.into_iter().enumerate() {
        positions.entry(name).and_modify(|unique| *unique = None).or_insert(Some(index));
    }
    old.into_iter().map(|name| (counts.get(name) == Some(&1)).then_some(name).and_then(|name| positions.get(name).copied().flatten())).collect()
}

fn linked_annotation_renames<'a>(
    old_names: impl Iterator<Item = &'a str>,
    new_names: impl Iterator<Item = &'a str>,
    old_keys: Option<&[String]>,
    new_keys: Option<&[String]>,
) -> std::collections::HashMap<&'a str, &'a str> {
    use std::collections::HashMap;
    let (Some(old_keys), Some(new_keys)) = (old_keys, new_keys) else { return HashMap::new() };
    let old_names: Vec<_> = old_names.collect();
    let new_names: Vec<_> = new_names.collect();
    let by_key: HashMap<_, _> = new_keys.iter().zip(&new_names).collect();
    let unique_names = |names: &[&'a str]| {
        let mut counts = HashMap::new();
        for &name in names {
            *counts.entry(name).or_insert(0usize) += 1;
        }
        counts
    };
    let old_counts = unique_names(&old_names);
    let new_counts = unique_names(&new_names);
    old_keys
        .iter()
        .zip(old_names)
        .filter_map(|(key, previous)| {
            let &&next = by_key.get(key)?;
            (previous != next && old_counts.get(previous) == Some(&1) && new_counts.get(next) == Some(&1)).then_some((previous, next))
        })
        .collect()
}

fn aligned_unique_keys(value: Option<&Value>, expected: usize) -> Option<Vec<String>> {
    let keys = value?.as_array()?.iter().map(Value::as_str).collect::<Option<Vec<_>>>()?;
    if keys.len() != expected || keys.is_empty() || keys.iter().any(|key| key.trim().is_empty()) {
        return None;
    }
    let mut seen = std::collections::HashSet::with_capacity(keys.len());
    if keys.iter().any(|key| !seen.insert(*key)) {
        return None;
    }
    Some(keys.into_iter().map(str::to_owned).collect())
}

fn remap_point_fills_by_keys(
    old_keys: &[String],
    new_keys: &[String],
    point_fills: &[(usize, deckcraft_model::Fill)],
) -> Vec<(usize, deckcraft_model::Fill)> {
    let new_positions = new_keys.iter().enumerate().map(|(index, key)| (key.as_str(), index)).collect::<std::collections::HashMap<_, _>>();
    point_fills
        .iter()
        .filter_map(|(old_index, fill)| new_positions.get(old_keys.get(*old_index)?.as_str()).map(|new_index| (*new_index, fill.clone())))
        .collect()
}

fn remap_point_fills(
    old_categories: &[String],
    new_categories: &[String],
    point_fills: &[(usize, deckcraft_model::Fill)],
) -> Vec<(usize, deckcraft_model::Fill)> {
    let old_unique = unique_category_positions(old_categories);
    let new_unique = unique_category_positions(new_categories);
    match (old_unique, new_unique) {
        (Some(old_positions), Some(new_positions)) => point_fills
            .iter()
            .filter_map(|(old_index, fill)| {
                let name = old_categories.get(*old_index)?;
                let new_index = new_positions.get(name.as_str())?;
                old_positions.get(name.as_str()).map(|_| (*new_index, fill.clone()))
            })
            .collect(),
        _ => point_fills.iter().filter(|(index, _)| *index < new_categories.len()).cloned().collect(),
    }
}

fn unique_category_positions(categories: &[String]) -> Option<std::collections::HashMap<&str, usize>> {
    let mut positions = std::collections::HashMap::with_capacity(categories.len());
    for (index, category) in categories.iter().enumerate() {
        if positions.insert(category.as_str(), index).is_some() {
            return None;
        }
    }
    Some(positions)
}

pub(super) fn chart_link_attempt(s: &mut Session, p: &Value) -> Result<Value> {
    let input = p.get("attempt").ok_or_else(|| bad("chart.linkAttempt", "missing attempt"))?;
    let status = input.get("status").and_then(Value::as_str).unwrap_or_default();
    if !matches!(status, "failed" | "cancelled") {
        return Err(bad("chart.linkAttempt", "attempt status must be failed or cancelled"));
    }
    let reason = input.get("reason").and_then(Value::as_str).unwrap_or_default();
    if reason.len() > 4096 {
        return Err(bad("chart.linkAttempt", "attempt reason must not exceed 4096 bytes"));
    }
    let attempt = json!({"status":status,"reason":reason});
    edit_shapes(s, p, "chart.linkAttempt", |shape| {
        let Some((_, raw)) = shape.tags.iter_mut().find(|(name, _)| matches!(name.as_str(), "thinkcraft.workbookLink.v1" | "thinkcraft.textLink.v1"))
        else {
            return Err(bad("chart.linkAttempt", "object has no saved workbook link"));
        };
        let mut record: Value =
            serde_json::from_str(raw).map_err(|error| bad("chart.linkAttempt", &format!("saved workbook link is invalid: {error}")))?;
        if let Some(object) = record.as_object_mut() {
            object.insert("lastAttempt".into(), attempt.clone());
            *raw = serde_json::to_string(&record).map_err(|error| bad("chart.linkAttempt", &format!("could not save link attempt: {error}")))?;
            Ok(())
        } else {
            Err(bad("chart.linkAttempt", "saved workbook link is invalid"))
        }
    })
}

fn apply_bin_options(c: &mut deckcraft_model::chart::Chart, bin_count: Option<Option<u32>>, bin_size: Option<Option<f64>>) {
    if let Some(n) = bin_count {
        c.bin_count = n;
        if n.is_some() {
            c.bin_size = None;
        }
    }
    if let Some(w) = bin_size {
        c.bin_size = w;
        if w.is_some() {
            c.bin_count = None;
        }
    }
}

fn apply_subtotals_and_bars(c: &mut deckcraft_model::chart::Chart, p: &Value, subtotals: Option<&[usize]>) {
    if let Some(t) = subtotals {
        let n = c.series.first().map_or(0, |s| s.values.len());
        let mut t: Vec<usize> = t.iter().copied().filter(|i| *i < n).collect();
        t.sort_unstable();
        t.dedup();
        c.subtotals = t;
    }
    if let Some(b) = p.get("upDownBars").and_then(Value::as_bool) {
        c.up_down_bars = b;
        c.raw = None;
    }
    if let Some(q) = p.get("quartiles").and_then(Value::as_str) {
        c.inclusive_quartiles = q.eq_ignore_ascii_case("inclusive");
        c.raw = None;
    }
}

pub(super) fn chart_options(s: &mut Session, p: &Value) -> Result<Value> {
    // Histogram bins: a count or a width (setting one clears the other; null for automatic).
    let bin_count = p.get("binCount").map(|v| v.as_u64().map(|n| n.clamp(1, deckcraft_model::chart::MAX_BINS as u64) as u32));
    let bin_size = p.get("binSize").map(|v| v.as_f64().filter(|w| w.is_finite() && *w > 0.0));
    if p.get("binSize").is_some_and(|v| !v.is_null()) && bin_size.flatten().is_none() {
        return Err(bad("chart.options", "binSize must be a positive number"));
    }
    // Waterfall total points.
    let subtotals: Option<Vec<usize>> =
        p.get("subtotals").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_u64).map(|i| i as usize).collect());
    // Colour of the chart's text (title, axes, legend, data labels); null goes back to PowerPoint's
    // default (tx1 at lumMod 65 % / lumOff 35 %).
    let text_color = match p.get("textColor") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(v) => {
            Some(Some(color_value(v).ok_or_else(|| bad("chart.options", "`textColor` is a colour: #RRGGBB, accent1…accent6, tx1…, or null"))?))
        }
    };
    let number_format = chart_number_format(p, "numberFormat")?;
    let y_format = chart_number_format(p, "yFormat")?;
    let y2_format = chart_number_format(p, "y2Format")?;
    let series_roles = parse_combo_series_roles(p)?;
    with_chart(s, p, "chart.options", |c| {
        if !series_roles.is_empty() {
            if c.kind != ChartType::Combo {
                return Err(bad("chart.options", "seriesRoles can only be changed on a combo chart"));
            }
            if series_roles.iter().any(|role| role.index >= c.series.len()) {
                return Err(bad("chart.options", "seriesRoles contains an index outside the chart series"));
            }
            for role in &series_roles {
                if let Some(series) = c.series.get_mut(role.index) {
                    if let Some(kind) = role.kind {
                        series.kind = Some(kind);
                    }
                    if let Some(secondary_axis) = role.secondary_axis {
                        series.secondary_axis = secondary_axis;
                    }
                }
            }
        }
        if let Some(t) = &text_color {
            c.text_color = t.clone();
            c.legend_entries.iter_mut().for_each(|e| e.color = None);
        }
        apply_bin_options(c, bin_count, bin_size);
        apply_subtotals_and_bars(c, p, subtotals.as_deref());
        if bin_count.is_some() || bin_size.is_some() || subtotals.is_some() {
            c.raw = None;
        }
        if let Some(t) = p.get("title") {
            c.title = t.as_str().map(String::from);
        }
        for (field, title) in [("axisTitleX", &mut c.axis_titles.0), ("axisTitleY", &mut c.axis_titles.1)] {
            if let Some(value) = p.get(field) {
                *title = match value {
                    Value::Null => None,
                    Value::String(value) => (!value.trim().is_empty()).then(|| value.clone()),
                    _ => return Err(bad("chart.options", "An axis title must be text or null.")),
                };
            }
        }
        if let Some(l) = p.get("legend") {
            c.legend = l.as_str().map(String::from);
        }
        if let Some(v) = bool_param(p, "dataLabels") {
            c.data_labels = v;
            // A series' own setting would otherwise keep overriding the chart-wide switch.
            for series in &mut c.series {
                series.data_labels = None;
            }
        }
        if let Some(v) = bool_param(p, "gridlines") {
            c.gridlines = v;
        }
        if let Some(v) = str_param(p, "palette") {
            c.palette = v.to_string();
        }
        if let Some(format) = &number_format {
            for series in &mut c.series {
                series.number_format = format.clone();
            }
        }
        if let Some(format) = &y_format {
            c.y_format = format.clone();
        }
        if let Some(format) = &y2_format {
            c.y2_format = format.clone();
        }
        c.raw = None;
        Ok(())
    })
}

#[derive(Clone, Copy)]
struct ComboSeriesRole {
    index: usize,
    kind: Option<ChartType>,
    secondary_axis: Option<bool>,
}

fn parse_combo_series_roles(p: &Value) -> Result<Vec<ComboSeriesRole>> {
    let Some(value) = p.get("seriesRoles") else { return Ok(Vec::new()) };
    let entries = value.as_array().ok_or_else(|| bad("chart.options", "seriesRoles must be an array"))?;
    if entries.is_empty() || entries.len() > 256 {
        return Err(bad("chart.options", "seriesRoles must contain between 1 and 256 entries"));
    }
    let mut seen = std::collections::BTreeSet::new();
    entries
        .iter()
        .map(|entry| {
            let index = entry
                .get("index")
                .and_then(Value::as_u64)
                .and_then(|index| usize::try_from(index).ok())
                .ok_or_else(|| bad("chart.options", "every series role needs a non-negative integer index"))?;
            if !seen.insert(index) {
                return Err(bad("chart.options", "seriesRoles indices must be unique"));
            }
            let kind =
                match entry.get("kind") {
                    None => None,
                    Some(value) => {
                        let name = value.as_str().ok_or_else(|| bad("chart.options", "series role kind must be a supported chart type"))?;
                        Some(combo_series_kind(name).ok_or_else(|| {
                            bad("chart.options", "combo series types are column, stackedColumn, percentColumn, line, or lineMarkers")
                        })?)
                    }
                };
            let secondary_axis = match entry.get("secondaryAxis") {
                None => None,
                Some(value) => Some(value.as_bool().ok_or_else(|| bad("chart.options", "secondaryAxis must be a boolean"))?),
            };
            if kind.is_none() && secondary_axis.is_none() {
                return Err(bad("chart.options", "each series role must set kind or secondaryAxis"));
            }
            Ok(ComboSeriesRole { index, kind, secondary_axis })
        })
        .collect()
}

fn combo_series_kind(name: &str) -> Option<ChartType> {
    Some(match name.to_ascii_lowercase().replace(['-', '_', ' '], "").as_str() {
        "column" | "clusteredcolumn" => ChartType::Column,
        "stackedcolumn" => ChartType::StackedColumn,
        "percentcolumn" => ChartType::PercentColumn,
        "line" => ChartType::Line,
        "linemarkers" | "linewithmarkers" => ChartType::LineMarkers,
        _ => return None,
    })
}

fn chart_number_format(p: &Value, key: &str) -> Result<Option<Option<String>>> {
    match p.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(value) => {
            let format = value.as_str().ok_or_else(|| bad("chart.options", &format!("`{key}` must be a format string or null")))?;
            if format.len() > 255 {
                return Err(bad("chart.options", &format!("`{key}` must not exceed 255 bytes")));
            }
            Ok(Some((!format.is_empty()).then(|| format.to_owned())))
        }
    }
}
