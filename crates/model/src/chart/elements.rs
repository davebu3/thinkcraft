//! Persisted appearance overrides for individually editable chart elements.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::{Chart, ChartType, ColorRef};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ChartElement {
    ChartArea,
    PlotArea,
    Title,
    Legend,
    LegendEntry { index: usize },
    CategoryAxis,
    ValueAxis { secondary: bool },
    AxisTitle { vertical: bool },
    CategoryLabel { index: usize },
    Gridlines,
    Series { series: usize },
    Point { series: usize, point: usize },
    DataLabel { series: usize, point: usize },
    Annotation { index: usize },
    AnnotationLabel { index: usize },
    AxisBreak,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AnnotationLabelPosition {
    Start,
    Center,
    End,
}

impl AnnotationLabelPosition {
    pub const ALL: [Self; 3] = [Self::Start, Self::Center, Self::End];
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ChartElementStyle {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<ColorRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    /// Literal replacement for a displayed data label. Other labels remain sourced from their
    /// chart title, category, series name, axis or annotation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub annotation_label_position: Option<AnnotationLabelPosition>,
    /// Offset from the calculated placement in chart-local points.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<[f64; 2]>,
}

impl ChartElementStyle {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    fn validate(&self) -> Result<(), &'static str> {
        if self.color.as_ref().is_some_and(|color| color.mods.len() > 16) {
            return Err("A chart element color can have up to 16 adjustments.");
        }
        if self.font.as_ref().is_some_and(|font| font.trim().is_empty() || font.len() > 128 || font.chars().any(char::is_control)) {
            return Err("Choose a font name of up to 128 bytes.");
        }
        if self.size.is_some_and(|size| !(0.25..=200.0).contains(&size)) {
            return Err("Choose a size between 0.25 and 200 points.");
        }
        if self.text.as_ref().is_some_and(|text| text.chars().count() > 120 || text.chars().any(char::is_control)) {
            return Err("Enter a single line of up to 120 characters.");
        }
        if self.offset.is_some_and(|offset| offset.iter().any(|value| !(-4096.0..=4096.0).contains(value))) {
            return Err("Choose an offset between −4096 and 4096 points.");
        }
        Ok(())
    }
}

pub const MAX_ELEMENT_STYLES: usize = 2048;

/// This uses an ordered map for rendering lookups and stable serialization. A sequence on disk
/// supports element keys with indices in native files and PPTX without string-encoded keys.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChartElementStyles(BTreeMap<ChartElement, ChartElementStyle>);

impl ChartElementStyles {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn set(&mut self, element: ChartElement, style: ChartElementStyle) -> Result<(), &'static str> {
        style.validate()?;
        if style.text.is_some() && !matches!(element, ChartElement::DataLabel { .. }) {
            return Err("Literal label text is available for data labels.");
        }
        if style.annotation_label_position.is_some() && !matches!(element, ChartElement::AnnotationLabel { .. }) {
            return Err("Label placement is available for annotation labels.");
        }
        if style.is_empty() {
            self.0.remove(&element);
        } else {
            if self.0.len() >= MAX_ELEMENT_STYLES && !self.0.contains_key(&element) {
                return Err("This chart has reached the limit for individually formatted elements.");
            }
            self.0.insert(element, style);
        }
        Ok(())
    }

    pub fn remap(&mut self, mut destination: impl FnMut(ChartElement) -> Option<ChartElement>) {
        self.0 = std::mem::take(&mut self.0).into_iter().filter_map(|(element, style)| destination(element).map(|mapped| (mapped, style))).collect();
    }
}

impl Serialize for ChartElementStyles {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter())
    }
}

impl<'de> Deserialize<'de> for ChartElementStyles {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::{Error, SeqAccess, Visitor};

        struct Elements;
        impl<'de> Visitor<'de> for Elements {
            type Value = ChartElementStyles;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a list of chart element and style pairs")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut entries: A) -> Result<Self::Value, A::Error> {
                let mut styles = ChartElementStyles::default();
                let mut count = 0;
                while let Some((element, style)) = entries.next_element::<(ChartElement, ChartElementStyle)>()? {
                    count += 1;
                    if count > MAX_ELEMENT_STYLES || styles.0.contains_key(&element) {
                        return Err(A::Error::custom("too many or duplicate chart element overrides"));
                    }
                    styles.set(element, style).map_err(A::Error::custom)?;
                }
                Ok(styles)
            }
        }

        deserializer.deserialize_seq(Elements)
    }
}

impl Chart {
    pub fn element_style(&self, element: ChartElement) -> Option<&ChartElementStyle> {
        self.element_styles.0.get(&element)
    }

    /// Computed histograms, Pareto bins and quartiles have no editable source point at the
    /// displayed coordinates. Native Office charts retained as opaque XML are also excluded.
    pub fn supports_element_values(&self) -> bool {
        !self.verbatim && !matches!(self.kind, ChartType::Histogram | ChartType::Pareto | ChartType::BoxWhisker | ChartType::RegionMap)
    }
}
