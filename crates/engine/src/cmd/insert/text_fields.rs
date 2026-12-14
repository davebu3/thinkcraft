use super::{
    ColorRef, Fill, Result, RunKind, SchemeSlot, Session, ShapeKind, TextBody, Value, Xfrm, add_shape, bad, bool_or, bool_param, json, new_text_box,
    ok, str_param, usize_param,
};
use crate::TextSel;
use deckcraft_model::text::Run;

const THINKCRAFT_TEXT_LINK_TAG: &str = "thinkcraft.textLink.v1";

pub(super) fn thinkcraft_text_field_bind(s: &mut Session, p: &Value) -> Result<Value> {
    let value = str_param(p, "value").ok_or_else(|| bad("thinkcraft.textFieldBind", "missing `value`"))?.to_owned();
    let field_id = str_param(p, "fieldId")
        .filter(|id| !id.is_empty() && id.len() <= 128 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        .ok_or_else(|| bad("thinkcraft.textFieldBind", "`fieldId` must use letters, numbers, or hyphens"))?
        .to_owned();
    let binding = p.get("binding").cloned().filter(Value::is_object).ok_or_else(|| bad("thinkcraft.textFieldBind", "missing binding metadata"))?;
    let id = p
        .get("id")
        .and_then(Value::as_u64)
        .map(|id| deckcraft_model::ShapeId(id as u32))
        .or_else(|| s.doc().ok()?.selection.text.as_ref().filter(|selection| !selection.notes).map(|selection| selection.shape))
        .ok_or_else(|| bad("thinkcraft.textFieldBind", "select text in a text box"))?;
    let (start, end) = s
        .doc()?
        .selection
        .text
        .as_ref()
        .filter(|selection| !selection.notes && selection.shape == id && selection.is_range())
        .map(TextSel::ordered)
        .ok_or_else(|| bad("thinkcraft.textFieldBind", "select the text to bind before applying"))?;
    s.edit(|doc, selection| {
        let slide = doc.slides.get_mut(selection.slide).ok_or_else(|| bad("thinkcraft.textFieldBind", "no active slide"))?;
        let shape = deckcraft_model::find_shape_mut(&mut std::sync::Arc::make_mut(slide).shapes, id)
            .ok_or_else(|| bad("thinkcraft.textFieldBind", "selected text box no longer exists"))?;
        if !matches!(shape.kind, ShapeKind::Shape | ShapeKind::Connector { .. }) {
            return Err(bad("thinkcraft.textFieldBind", "linked fields require a text box or text shape"));
        }
        let body = shape.text.as_mut().ok_or_else(|| bad("thinkcraft.textFieldBind", "selected shape has no text"))?;
        let mut record = shape
            .tags
            .iter()
            .find(|(name, _)| name == THINKCRAFT_TEXT_LINK_TAG)
            .map(|(_, raw)| {
                serde_json::from_str::<Value>(raw).map_err(|error| bad("thinkcraft.textFieldBind", &format!("saved text link is invalid: {error}")))
            })
            .transpose()?
            .unwrap_or_else(|| json!({"schemaVersion":1,"bindings":[]}));
        let bindings = record
            .get_mut("bindings")
            .and_then(Value::as_array_mut)
            .ok_or_else(|| bad("thinkcraft.textFieldBind", "saved text link bindings are invalid"))?;
        if bindings.iter().any(|entry| entry["fieldId"].as_str() == Some(field_id.as_str())) {
            return Err(bad("thinkcraft.textFieldBind", "field ID is already used in this text box"));
        }
        let at = deckcraft_model::edit::delete(body, start, end);
        let props = deckcraft_model::edit::props_at(body, at);
        let field_body = TextBody {
            paragraphs: vec![deckcraft_model::text::Paragraph {
                runs: vec![Run { text: value.clone(), props, kind: RunKind::Field { field: field_id.clone() } }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let caret = deckcraft_model::edit::insert_body(body, at, &field_body);
        bindings.push(json!({"fieldId":field_id,"lastValue":value,"literalOverride":false,"candidateValue":Value::Null,"binding":binding}));
        shape.tags.retain(|(name, _)| name != THINKCRAFT_TEXT_LINK_TAG);
        shape.tags.push((
            THINKCRAFT_TEXT_LINK_TAG.into(),
            serde_json::to_string(&record).map_err(|error| bad("thinkcraft.textFieldBind", &error.to_string()))?,
        ));
        selection.shapes = vec![id];
        selection.text = Some(TextSel { shape: id, anchor: caret, caret, ..Default::default() });
        selection.cells = None;
        Ok(())
    })?;
    Ok(json!({"id":id.0,"fieldId":field_id}))
}

pub(super) fn thinkcraft_text_field_refresh(s: &mut Session, p: &Value) -> Result<Value> {
    let id = p.get("id").and_then(Value::as_u64).ok_or_else(|| bad("thinkcraft.textFieldRefresh", "missing shape id"))? as u32;
    let updates = p.get("updates").and_then(Value::as_array).ok_or_else(|| bad("thinkcraft.textFieldRefresh", "missing field updates"))?;
    let mut values = std::collections::HashMap::new();
    let mut links = std::collections::HashMap::new();
    for item in updates {
        let field = item
            .get("fieldId")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .ok_or_else(|| bad("thinkcraft.textFieldRefresh", "an update has no field ID"))?;
        let value =
            item.get("value").and_then(Value::as_str).ok_or_else(|| bad("thinkcraft.textFieldRefresh", "an updated field value is not text"))?;
        if values.insert(field.to_owned(), value.to_owned()).is_some() {
            return Err(bad("thinkcraft.textFieldRefresh", "duplicate field update"));
        }
        let link = item
            .get("link")
            .cloned()
            .filter(Value::is_object)
            .ok_or_else(|| bad("thinkcraft.textFieldRefresh", "an updated field has no source metadata"))?;
        links.insert(field.to_owned(), link);
    }
    s.edit(|doc, selection| {
        let slide = doc.slides.get_mut(selection.slide).ok_or_else(|| bad("thinkcraft.textFieldRefresh", "no active slide"))?;
        let shape = deckcraft_model::find_shape_mut(&mut std::sync::Arc::make_mut(slide).shapes, deckcraft_model::ShapeId(id))
            .ok_or_else(|| bad("thinkcraft.textFieldRefresh", "linked text box no longer exists"))?;
        apply_text_field_values(shape, &values, &links, "thinkcraft.textFieldRefresh")
    })?;
    Ok(json!({"id":id,"updated":values.len()}))
}

pub(super) fn thinkcraft_text_field_reset(s: &mut Session, p: &Value) -> Result<Value> {
    let id = p.get("id").and_then(Value::as_u64).ok_or_else(|| bad("thinkcraft.textFieldReset", "missing shape id"))? as u32;
    let field_id =
        str_param(p, "fieldId").filter(|field| !field.is_empty()).ok_or_else(|| bad("thinkcraft.textFieldReset", "missing field ID"))?.to_owned();
    s.edit(|doc, _| {
        let shape = doc
            .slides
            .iter_mut()
            .find_map(|slide| deckcraft_model::find_shape_mut(&mut std::sync::Arc::make_mut(slide).shapes, deckcraft_model::ShapeId(id)))
            .ok_or_else(|| bad("thinkcraft.textFieldReset", "linked text box no longer exists"))?;
        let (_, raw) = shape
            .tags
            .iter_mut()
            .find(|(name, _)| name == THINKCRAFT_TEXT_LINK_TAG)
            .ok_or_else(|| bad("thinkcraft.textFieldReset", "text box has no saved workbook link"))?;
        let mut record: Value =
            serde_json::from_str(raw).map_err(|error| bad("thinkcraft.textFieldReset", &format!("saved text link is invalid: {error}")))?;
        let binding = record
            .get_mut("bindings")
            .and_then(Value::as_array_mut)
            .and_then(|bindings| bindings.iter_mut().find(|binding| binding["fieldId"].as_str() == Some(field_id.as_str())))
            .ok_or_else(|| bad("thinkcraft.textFieldReset", "field binding was not found"))?;
        if binding["literalOverride"] != true || binding["needsReview"] == true {
            return Err(bad("thinkcraft.textFieldReset", "field has no safe current source value to restore"));
        }
        let candidate = binding["candidateValue"]
            .as_str()
            .ok_or_else(|| bad("thinkcraft.textFieldReset", "field has no current source value to restore"))?
            .to_owned();
        let body = shape.text.as_mut().ok_or_else(|| bad("thinkcraft.textFieldReset", "linked text box has no text"))?;
        let run = body
            .paragraphs
            .iter_mut()
            .flat_map(|paragraph| paragraph.runs.iter_mut())
            .find(|run| matches!(&run.kind, RunKind::Field { field } if field == &field_id))
            .ok_or_else(|| bad("thinkcraft.textFieldReset", "linked field marker was removed; repair it before resetting"))?;
        run.text = candidate.clone();
        binding["lastValue"] = json!(candidate);
        binding["literalOverride"] = json!(false);
        binding["candidateValue"] = Value::Null;
        binding["needsReview"] = Value::Null;
        *raw = serde_json::to_string(&record).map_err(|error| bad("thinkcraft.textFieldReset", &error.to_string()))?;
        Ok(())
    })?;
    Ok(json!({"id":id,"fieldId":field_id}))
}

/// Shared mutation helper for standalone text refresh and chart+text atomic batch refreshes.
pub(super) fn apply_text_field_values(
    shape: &mut deckcraft_model::Shape,
    values: &std::collections::HashMap<String, String>,
    links: &std::collections::HashMap<String, Value>,
    cmd: &str,
) -> Result<()> {
    let (_, raw) =
        shape.tags.iter_mut().find(|(name, _)| name == THINKCRAFT_TEXT_LINK_TAG).ok_or_else(|| bad(cmd, "text box has no saved workbook link"))?;
    let mut record: Value = serde_json::from_str(raw).map_err(|error| bad(cmd, &format!("saved text link is invalid: {error}")))?;
    let bindings = record.get_mut("bindings").and_then(Value::as_array_mut).ok_or_else(|| bad(cmd, "saved text link bindings are invalid"))?;
    let body = shape.text.as_mut().ok_or_else(|| bad(cmd, "linked text box has no text"))?;
    for binding in bindings.iter_mut() {
        let Some(field_id) = binding.get("fieldId").and_then(Value::as_str).map(str::to_owned) else { continue };
        let Some(candidate) = values.get(&field_id) else { continue };
        if let Some(link) = links.get(&field_id) {
            binding["binding"] = link.clone();
        }
        let mut found = false;
        for run in body.paragraphs.iter_mut().flat_map(|paragraph| paragraph.runs.iter_mut()) {
            if matches!(&run.kind, RunKind::Field { field } if field == &field_id) {
                found = true;
                if run.text == binding["lastValue"].as_str().unwrap_or_default() {
                    run.text = candidate.clone();
                    binding["lastValue"] = json!(candidate);
                    binding["literalOverride"] = json!(false);
                    binding["candidateValue"] = Value::Null;
                    binding["needsReview"] = Value::Null;
                } else {
                    binding["literalOverride"] = json!(true);
                    binding["candidateValue"] = json!(candidate);
                }
                break;
            }
        }
        if !found {
            binding["needsReview"] = json!(true);
            binding["candidateValue"] = json!(candidate);
        }
    }
    *raw = serde_json::to_string(&record).map_err(|error| bad(cmd, &error.to_string()))?;
    Ok(())
}

pub(super) fn word_art(s: &mut Session, p: &Value) -> Result<Value> {
    let text = str_param(p, "text").unwrap_or("Your text here");
    let size = s.doc()?.doc.slide_size;
    let style = usize_param(p, "style").unwrap_or(0);
    let mut shape = new_text_box(Xfrm::new(size.width * 0.2, size.height * 0.4, size.width * 0.6, 80.0), text);
    if let Some(t) = shape.text.as_mut() {
        for para in &mut t.paragraphs {
            para.props.align = Some(deckcraft_model::text::Align::Center);
            for r in &mut para.runs {
                r.props.size = Some(54.0);
                r.props.bold = Some(style % 2 == 1);
                r.props.fill = Some(Fill::solid(ColorRef::scheme(match style % 4 {
                    0 => SchemeSlot::Tx1,
                    1 => SchemeSlot::Accent1,
                    2 => SchemeSlot::Accent2,
                    _ => SchemeSlot::Accent4,
                })));
                if style % 3 == 2 {
                    r.props.outline = Some(deckcraft_model::Line::solid(ColorRef::scheme(SchemeSlot::Bg1), 1.0));
                }
            }
        }
    }
    let id = add_shape(s, "insert.wordArt", shape, true)?;
    crate::cmd::text::fit_text_box(s, id)?;
    Ok(json!({"id": id}))
}

fn field_run(s: &mut Session, field: &str, text: &str) -> Result<Value> {
    if s.doc()?.selection.text.is_some() {
        return crate::cmd::text::insert_field(s, field, text);
    }
    // Not editing: turn on the footer field for the slide (Header & Footer).
    let key = if field == "slidenum" { "slideNumber" } else { "date" };
    s.execute("design.headerFooter", &json!({key: true}))
}

pub(super) fn slide_number(s: &mut Session, _p: &Value) -> Result<Value> {
    field_run(s, "slidenum", "‹#›")
}

const DATE_FORMATS: [&str; 13] = [
    "datetime1",
    "datetime2",
    "datetime3",
    "datetime4",
    "datetime5",
    "datetime6",
    "datetime7",
    "datetime8",
    "datetime9",
    "datetime10",
    "datetime11",
    "datetime12",
    "datetime13",
];

struct DateOpts {
    format: String,
    update: bool,
    /// BCP 47 tag when the caller set `language`; absent keeps the surrounding run's language.
    lang: Option<String>,
    sample: String,
}

/// `true` when the call carries a format, update flag or language (apply it). Empty params open
/// the dialog instead.
fn date_time_apply(p: &Value) -> bool {
    p.as_object().is_some_and(|o| o.contains_key("format") || o.contains_key("update") || o.contains_key("language"))
}

fn canon_lang(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().replace('_', "-").as_str() {
        "en" | "en-us" => Some("en-US"),
        "en-gb" => Some("en-GB"),
        "fr" | "fr-fr" => Some("fr-FR"),
        "ja" | "ja-jp" => Some("ja-JP"),
        "sv" | "sv-se" => Some("sv-SE"),
        _ => None,
    }
}

fn date_opts(p: &Value) -> Result<DateOpts> {
    if p.get("format").is_some() {
        let f = str_param(p, "format").filter(|f| DATE_FORMATS.contains(f));
        if f.is_none() {
            return Err(bad("insert.dateTime", "`format` must be datetime1..datetime13"));
        }
    }
    if p.get("update").is_some() && bool_param(p, "update").is_none() {
        return Err(bad("insert.dateTime", "`update` must be true or false"));
    }
    let lang = if p.get("language").is_some() {
        let raw = str_param(p, "language").filter(|l| !l.trim().is_empty());
        let Some(raw) = raw else {
            return Err(bad("insert.dateTime", "`language` must be en-US, en-GB, fr-FR, ja-JP or sv-SE"));
        };
        Some(canon_lang(raw).ok_or_else(|| bad("insert.dateTime", "`language` must be en-US, en-GB, fr-FR, ja-JP or sv-SE"))?.to_string())
    } else {
        None
    };
    let format = str_param(p, "format").unwrap_or("datetime1").to_string();
    let sample = date_sample(&format, lang.as_deref())?;
    Ok(DateOpts { format, update: bool_or(p, "update", true), lang, sample })
}

/// The text `format` shows now in `lang`. Errors when that language has no names for the format
/// (month names and AM/PM are English only). An empty string where there is no clock (wasm).
fn date_sample(format: &str, lang: Option<&str>) -> Result<String> {
    use deckcraft_text::datetime::{DateTime, field_text};
    let probe = DateTime::new(2026, 10, 9, 20, 5, 7);
    if field_text(format, lang, probe).is_none() {
        return Err(bad("insert.dateTime", "this format isn't available in that language"));
    }
    Ok(DateTime::now_local().and_then(|now| field_text(format, lang, now)).unwrap_or_default())
}

pub(super) fn date_time(s: &mut Session, p: &Value) -> Result<Value> {
    if !date_time_apply(p) {
        s.ui_requests.push(crate::UiRequest::Dialog { id: "dateTime".into(), params: json!({}) });
        return ok();
    }
    let opts = date_opts(p)?;
    let (doc, sel) = {
        let st = s.doc()?;
        (st.doc.clone(), st.selection.clone())
    };
    let r = apply_date(s, &opts);
    if r.is_err()
        && let Some(st) = s.active_mut()
    {
        st.doc = doc;
        st.selection = sel;
    }
    r
}

fn apply_date(s: &mut Session, o: &DateOpts) -> Result<Value> {
    if s.doc()?.selection.text.is_some() {
        if o.update {
            crate::cmd::text::insert_field(s, &o.format, &o.sample)?;
            if let Some(lang) = &o.lang {
                stamp_caret_lang(s, lang)?;
            }
        } else {
            insert_plain(s, &o.sample, o.lang.as_deref())?;
        }
        return Ok(json!({"where": "caret", "format": o.format, "update": o.update, "text": o.sample}));
    }
    // Handout or Notes Master view: the master's date placeholder (the selected one, else the
    // master's own), which every handout or notes page then shows.
    if s.doc()?.selection.target.is_page_master() {
        return write_master_date(s, o);
    }
    // Not editing: the slide's date placeholder (this slide only). A layout with no date
    // placeholder gets a text box instead, so the chosen format is still inserted.
    s.execute("design.headerFooter", &json!({"date": true, "all": false}))?;
    if !write_date_placeholder(s, o)? {
        return insert_date_box(s, o);
    }
    Ok(json!({"where": "footer", "format": o.format, "update": o.update, "text": o.sample}))
}

/// Put the date in the date placeholder of the handout or notes master being edited.
fn write_master_date(s: &mut Session, o: &DateOpts) -> Result<Value> {
    let (format, sample, lang, update) = (o.format.clone(), o.sample.clone(), o.lang.clone(), o.update);
    let has_date = {
        let st = s.doc()?;
        crate::page_master(&st.doc, st.selection.target).is_some_and(|m| m.shapes.iter().any(|x| x.ph_type() == Some(deckcraft_model::PhType::Date)))
    };
    if !has_date {
        return Err(bad(
            "insert.dateTime",
            "this master has no date placeholder; show it with handout.placeholders or notes.placeholders {date: true}",
        ));
    }
    // The text the master holds afterwards, which the answer reports (it can differ from the
    // caller's sample when the placeholder's own language formats a fixed date).
    let mut written = o.sample.clone();
    s.edit(|doc, sel| {
        let Some(m) = crate::page_master_mut(doc, sel.target) else { return Ok(false) };
        let m = std::sync::Arc::make_mut(m);
        let date = |x: &deckcraft_model::Shape| x.ph_type() == Some(deckcraft_model::PhType::Date);
        let chosen = sel.shapes.iter().find_map(|id| m.shapes.iter().position(|x| x.id == *id && date(x)));
        let Some(i) = chosen.or_else(|| m.shapes.iter().position(date)) else { return Ok(false) };
        let Some(sh) = m.shapes.get_mut(i) else { return Ok(false) };
        let mut props = sh.text.as_ref().and_then(|t| t.paragraphs.first()).and_then(|p| p.runs.first()).map(|r| r.props.clone()).unwrap_or_default();
        // A fixed date reads in the placeholder's own language when the caller named none.
        let text = match (&lang, &props.lang) {
            (None, Some(l)) if !update => date_sample(&format, Some(l)).unwrap_or_else(|_| sample.clone()),
            _ => sample.clone(),
        };
        if let Some(lang) = lang {
            props.lang = Some(lang);
        }
        let kind = if update { RunKind::Field { field: format } } else { RunKind::Text };
        let body = sh.text.clone().unwrap_or_default();
        let mut para = body.paragraphs.first().cloned().unwrap_or_default();
        written.clone_from(&text);
        para.runs = vec![deckcraft_model::Run { text, props, kind }];
        sh.text = Some(TextBody { paragraphs: vec![para], ..body });
        Ok(true)
    })?;
    Ok(json!({"where": "master", "format": o.format, "update": o.update, "text": written}))
}

/// Point the current slide's date placeholder at this format (a field, or the sample as plain text).
fn write_date_placeholder(s: &mut Session, o: &DateOpts) -> Result<bool> {
    let format = o.format.clone();
    let sample = o.sample.clone();
    let lang = o.lang.clone();
    let update = o.update;
    s.edit(|doc, sel| {
        let Some(sl) = doc.slides.get_mut(sel.slide) else { return Ok(false) };
        let sl = std::sync::Arc::make_mut(sl);
        let Some(sh) = sl.shapes.iter_mut().find(|x| x.ph_type() == Some(deckcraft_model::PhType::Date)) else {
            return Ok(false);
        };
        let mut props = sh.text.as_ref().and_then(|t| t.paragraphs.first()).and_then(|p| p.runs.first()).map(|r| r.props.clone()).unwrap_or_default();
        if let Some(lang) = lang {
            props.lang = Some(lang);
        }
        let kind = if update { RunKind::Field { field: format } } else { RunKind::Text };
        let para = deckcraft_model::Paragraph { runs: vec![deckcraft_model::Run { text: sample, props, kind }], ..Default::default() };
        let body = sh.text.clone().unwrap_or_default();
        sh.text = Some(TextBody { paragraphs: vec![para], ..body });
        Ok(true)
    })
}

fn insert_date_box(s: &mut Session, o: &DateOpts) -> Result<Value> {
    let size = s.doc()?.doc.slide_size;
    let y = (size.height - 48.0).max(0.0);
    s.execute("insert.textBox", &json!({"rect": [36.0, y, 360.0, 28.0], "text": ""}))?;
    if o.update {
        crate::cmd::text::insert_field(s, &o.format, &o.sample)?;
    } else {
        crate::cmd::text::insert_text(s, &o.sample, None)?;
    }
    if let Some(lang) = &o.lang {
        stamp_caret_lang(s, lang)?;
    }
    Ok(json!({"where": "textBox", "format": o.format, "update": o.update, "text": o.sample}))
}

/// Insert `text` at the caret. `lang`, when set, is on that run before runs with equal props merge,
/// so the date stays its own run next to the surrounding text.
fn insert_plain(s: &mut Session, text: &str, lang: Option<&str>) -> Result<()> {
    let text = text.to_string();
    let lang = lang.map(str::to_string);
    crate::cmd::text::edit_text(s, move |body, t| {
        let (a, b) = t.ordered();
        let at = deckcraft_model::edit::delete(body, a, b);
        let mut props = deckcraft_model::edit::props_at(body, at);
        if let Some(lang) = lang.clone() {
            props.lang = Some(lang);
        }
        let c = deckcraft_model::edit::insert(body, at, &text, Some(props));
        t.anchor = c;
        t.caret = c;
    })?;
    Ok(())
}

/// Tag the run that ends at the caret with `lang`, so a date field keeps that language when it updates.
fn stamp_caret_lang(s: &mut Session, lang: &str) -> Result<()> {
    let lang = lang.to_string();
    crate::cmd::text::edit_text(s, move |body, t| {
        let Some(p) = body.paragraphs.get_mut(t.caret.0) else { return };
        let mut at = 0usize;
        for r in &mut p.runs {
            let n = r.char_len();
            if n > 0 && at < t.caret.1 && t.caret.1 <= at + n {
                r.props.lang = Some(lang);
                return;
            }
            at += n;
        }
    })?;
    Ok(())
}

pub(super) fn symbol(s: &mut Session, p: &Value) -> Result<Value> {
    let t = str_param(p, "text").ok_or_else(|| bad("insert.symbol", "missing `text`"))?.to_string();
    if s.doc()?.selection.text.is_none() {
        return Err(bad("insert.symbol", "place the insertion point in text first"));
    }
    crate::cmd::text::insert_text(s, &t, None)
}
