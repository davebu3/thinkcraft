//! Editable chart annotations. Point references use series and category names so value changes
//! and row/column reordering do not change which points an arrow measures.

use serde::{Deserialize, Serialize};

use super::{Chart, ChartType};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ChartAnnotations {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub axis_break: Option<AxisBreak>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<ChartAnnotation>,
}

impl ChartAnnotations {
    pub fn is_empty(&self) -> bool {
        self.axis_break.is_none() && self.marks.is_empty()
    }

    pub fn validate(&self, chart: &Chart) -> Result<(), &'static str> {
        self.validate_content()?;
        if !self.is_empty() && !chart.supports_annotations() {
            return Err("This chart type does not support these annotations.");
        }
        if let Some(axis_break) = self.axis_break {
            if !chart.supports_axis_break() {
                return Err("An axis break needs a linear primary value axis without a secondary axis.");
            }
            let Some((min, max, _)) = chart.axis_scale(false, 10) else { return Err("The value axis has no scale.") };
            if !axis_break.fits(min, max) {
                return Err("Choose break limits inside the chart's current value axis.");
            }
        }
        Ok(())
    }

    pub fn validate_content(&self) -> Result<(), &'static str> {
        if !match self.axis_break {
            Some(AxisBreak::Trim { minimum }) => minimum.is_finite(),
            Some(AxisBreak::Skip { from, to }) => from.is_finite() && to.is_finite() && from < to,
            None => true,
        } {
            return Err("Enter finite break limits in ascending order.");
        }
        if self.marks.len() > 24 {
            return Err("A chart can have up to 24 annotations.");
        }
        self.marks.iter().try_for_each(ChartAnnotation::validate)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AxisBreak {
    Trim { minimum: f64 },
    Skip { from: f64, to: f64 },
}

impl AxisBreak {
    pub fn fits(self, min: f64, max: f64) -> bool {
        match self {
            Self::Trim { minimum } => minimum.is_finite() && min < minimum && minimum < max,
            Self::Skip { from, to } => from.is_finite() && to.is_finite() && min < from && from < to && to < max,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnnotationPoint {
    pub series: String,
    pub category: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ChartAnnotation {
    ValueLine {
        value: f64,
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        anchor: Option<AnnotationPoint>,
    },
    Difference {
        from: AnnotationPoint,
        to: AnnotationPoint,
    },
    Cagr {
        from: AnnotationPoint,
        to: AnnotationPoint,
        years: f64,
    },
}

impl ChartAnnotation {
    fn validate(&self) -> Result<(), &'static str> {
        match self {
            Self::ValueLine { value, label, .. } if !value.is_finite() || label.chars().count() > 120 => {
                Err("Enter a finite value and a label of at most 120 characters.")
            }
            Self::Cagr { years, .. } if !years.is_finite() || *years <= 0.0 => Err("Enter a positive number of years for CAGR."),
            Self::Difference { from, to } | Self::Cagr { from, to, .. } if from == to => Err("Select two different chart points."),
            Self::Difference { from, to } | Self::Cagr { from, to, .. } if [from, to].iter().any(|point| point_name_too_long(point)) => {
                Err("Use a series and category name of at most 512 bytes for each annotation point.")
            }
            Self::ValueLine { anchor: Some(point), .. } if point_name_too_long(point) => {
                Err("Use a series and category name of at most 512 bytes for each annotation point.")
            }
            _ => Ok(()),
        }
    }

    pub fn annual_growth(start: f64, end: f64, years: f64) -> Option<f64> {
        if start <= 0.0 || end <= 0.0 || years <= 0.0 || !years.is_finite() {
            return None;
        }
        let growth = ((end.ln() - start.ln()) / years).exp_m1();
        growth.is_finite().then_some(growth)
    }
}

fn point_name_too_long(point: &AnnotationPoint) -> bool {
    point.series.len() > 512 || point.category.len() > 512
}

impl Chart {
    pub fn supports_annotations(&self) -> bool {
        !self.verbatim
            && matches!(
                self.kind,
                ChartType::Column
                    | ChartType::StackedColumn
                    | ChartType::Bar
                    | ChartType::StackedBar
                    | ChartType::Line
                    | ChartType::LineMarkers
                    | ChartType::StackedLine
                    | ChartType::Area
                    | ChartType::StackedArea
                    | ChartType::Combo
                    | ChartType::Waterfall
            )
    }

    pub fn supports_axis_break(&self) -> bool {
        self.supports_annotations() && self.y_log_base.is_none() && self.axis_range(true).is_none()
    }

    /// Find a unique named series and category with a finite point value.
    pub fn annotation_point(&self, point: &AnnotationPoint) -> Option<(usize, usize, f64)> {
        let mut series = self.series.iter().enumerate().filter(|(_, series)| series.name == point.series);
        let (series_index, selected) = series.next()?;
        let mut categories = self.categories.iter().enumerate().filter(|(_, category)| *category == &point.category);
        let (category_index, _) = categories.next()?;
        if series.next().is_some() || categories.next().is_some() {
            return None;
        }
        let value = selected.values.get(category_index).copied().flatten()?;
        value.is_finite().then_some((series_index, category_index, value))
    }
}
