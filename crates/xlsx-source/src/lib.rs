#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};
    use std::time::{SystemTime, UNIX_EPOCH};

    use serde_json::json;
    use zip::CompressionMethod;
    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use super::read_xlsx_range;

    #[test]
    fn sha256_content_fingerprint_matches_the_standard_vector() {
        assert_eq!(super::content_fingerprint(b"abc"), "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn rejects_oversized_workbook_before_reading_or_allocating() {
        let result = super::read_bounded_file(Cursor::new(Vec::<u8>::new()), super::MAX_WORKBOOK_BYTES + 1);
        assert!(matches!(result, Err(super::Error::EntryLimit(_))));
    }

    #[test]
    fn rejects_oversized_decompressed_zip_entry_before_reading_it() {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        writer.start_file("xl/sharedStrings.xml", options).unwrap();
        let chunk = vec![b'x'; 1024 * 1024];
        for _ in 0..64 {
            writer.write_all(&chunk).unwrap();
        }
        writer.write_all(b"x").unwrap();
        let package = writer.finish().unwrap().into_inner();
        let mut archive = zip::ZipArchive::new(Cursor::new(package)).unwrap();

        assert!(matches!(super::read_optional_entry(&mut archive, "xl/sharedStrings.xml"), Err(super::Error::EntryLimit(_))));
    }

    fn workbook_fixture() -> std::path::PathBuf {
        workbook_fixture_with_options(12, true)
    }

    fn workbook_fixture_with_value(value: u32) -> std::path::PathBuf {
        workbook_fixture_with_options(value, true)
    }

    fn workbook_fixture_with_dimensions(value_rows: usize) -> std::path::PathBuf {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).expect("clock").as_nanos();
        let path = std::env::temp_dir().join(format!("deckcraft-xlsx-source-bench-{nonce}.xlsx"));
        let file = std::fs::File::create(&path).expect("create benchmark workbook");
        let mut archive = ZipWriter::new(file);
        let options = SimpleFileOptions::default();
        for (name, contents) in [
            (
                "xl/workbook.xml",
                r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Summary" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
            ),
        ] {
            archive.start_file(name, options).expect("start benchmark workbook entry");
            archive.write_all(contents.as_bytes()).expect("write benchmark workbook entry");
        }
        let mut worksheet = String::from(
            r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Category</t></is></c><c r="B1" t="inlineStr"><is><t>Value</t></is></c></row>"#,
        );
        for row in 1..=value_rows {
            let row_number = row + 1;
            worksheet.push_str(&format!(
                "<row r=\"{row_number}\"><c r=\"A{row_number}\" t=\"inlineStr\"><is><t>Point {row}</t></is></c><c r=\"B{row_number}\"><v>{row}</v></c></row>"
            ));
        }
        worksheet.push_str("</sheetData></worksheet>");
        archive.start_file("xl/worksheets/sheet1.xml", options).expect("start benchmark worksheet");
        archive.write_all(worksheet.as_bytes()).expect("write benchmark worksheet");
        archive.finish().expect("finish benchmark workbook");
        path
    }

    fn workbook_fixture_with_options(value: u32, formula_cache: bool) -> std::path::PathBuf {
        workbook_fixture_with_sheet_id(value, formula_cache, "1")
    }

    fn workbook_fixture_with_sheet_id(value: u32, formula_cache: bool, sheet_id: &str) -> std::path::PathBuf {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).expect("clock").as_nanos();
        let path = std::env::temp_dir().join(format!("deckcraft-xlsx-source-{nonce}.xlsx"));
        let file = std::fs::File::create(&path).expect("create fixture workbook");
        let mut archive = ZipWriter::new(file);
        let options = SimpleFileOptions::default();
        let formula_cache = if formula_cache { "<v>20</v>" } else { "" };
        let worksheet = format!(
            r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cols><col min="2" max="2" hidden="1"/></cols><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row><row r="2" hidden="1"><c r="A2" t="s"><v>2</v></c><c r="B2"><v>{value}</v></c></row><row r="3"><c r="A3" t="s"><v>3</v></c><c r="B3"><f>15+5</f>{formula_cache}</c></row></sheetData></worksheet>"#
        );
        let workbook_xml = format!(
            r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Summary" sheetId="{sheet_id}" r:id="rId1"/></sheets><definedNames><definedName name="SummaryRange">Summary!$A$1:$B$3</definedName></definedNames></workbook>"#
        );
        for (name, xml) in [
            ("xl/workbook.xml", workbook_xml.as_str()),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
            ),
            (
                "xl/worksheets/_rels/sheet1.xml.rels",
                r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table1.xml"/></Relationships>"#,
            ),
            (
                "xl/tables/table1.xml",
                r#"<?xml version="1.0"?><table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="SalesTable" displayName="SalesTable" ref="A1:B3" totalsRowCount="1"><autoFilter ref="A1:B3"/></table>"#,
            ),
            (
                "xl/sharedStrings.xml",
                r#"<?xml version="1.0"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><si><t>Period &amp; FY</t></si><si><t>Sales</t></si><si><t>Q1</t></si><si><t>Q2</t></si></sst>"#,
            ),
        ] {
            archive.start_file(name, options).expect("start fixture entry");
            archive.write_all(xml.as_bytes()).expect("write fixture entry");
        }
        archive.start_file("xl/worksheets/sheet1.xml", options).expect("start worksheet fixture");
        archive.write_all(worksheet.as_bytes()).expect("write worksheet fixture");
        archive.finish().expect("finish fixture workbook");
        path
    }

    fn workbook_fixture_with_sheet_xml(sheet_xml: &str) -> std::path::PathBuf {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).expect("clock").as_nanos();
        let path = std::env::temp_dir().join(format!("deckcraft-xlsx-source-cells-{nonce}.xlsx"));
        let file = std::fs::File::create(&path).expect("create fixture workbook");
        let mut archive = ZipWriter::new(file);
        let options = SimpleFileOptions::default();
        for (name, xml) in [
            (
                "xl/workbook.xml",
                r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Values" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
            ),
        ] {
            archive.start_file(name, options).expect("start fixture entry");
            archive.write_all(xml.as_bytes()).expect("write fixture entry");
        }
        archive.start_file("xl/worksheets/sheet1.xml", options).expect("start worksheet fixture");
        archive.write_all(sheet_xml.as_bytes()).expect("write worksheet fixture");
        archive.finish().expect("finish fixture workbook");
        path
    }

    #[test]
    fn discovers_worksheets_and_suggests_a_table_without_its_totals_row() {
        let path = workbook_fixture();
        assert_eq!(super::workbook_sheets(&path).unwrap(), ["Summary"]);
        let layout = super::read_worksheet_layout(&path, "Summary").unwrap();
        assert_eq!(layout.first_cell.address(), "A1");
        assert_eq!(layout.table_range.as_deref(), Some("A1:B2"));
        let non_workbook = path.with_extension("pptx");
        std::fs::rename(&path, &non_workbook).unwrap();
        assert!(matches!(super::workbook_sheets(&non_workbook), Err(super::Error::WorkbookFormat)));
        std::fs::remove_file(non_workbook).unwrap();
    }

    #[test]
    fn sheet_picker_shows_saved_cells_and_errors_without_relaxing_link_reads() {
        let path = workbook_fixture_with_sheet_xml(
            r#"<worksheet><dimension ref="P31:P33"/><sheetData><row r="31"><c r="P31" t="inlineStr"><is><t>Period &amp; FY</t></is></c></row><row r="32"><c r="P32" t="e"><v>#N/A</v></c></row><row r="33"><c r="P33"><f>1+1</f></c></row></sheetData></worksheet>"#,
        );
        let layout = super::read_worksheet_layout(&path, "Values").unwrap();
        let page = super::read_sheet_page(&path, "Values", layout.first_cell).unwrap();
        assert_eq!(page.start.address(), "P31");
        assert_eq!(page.rows[0][0], "Period & FY");
        assert_eq!(page.rows[1][0], "#N/A");
        assert_eq!(page.rows[2][0], "No saved value");
        assert!(matches!(read_xlsx_range(&path, "Values", "P31:P33", 16), Err(super::Error::UnsupportedValue(_, _))));
        let other_corner = super::WorksheetCell::parse("K8").unwrap();
        assert_eq!(page.start.range_to(other_corner), "K8:P31");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn reads_inline_strings_booleans_blanks_and_numbers_and_rejects_error_cells() {
        let path = workbook_fixture_with_sheet_xml(
            r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Inline &amp; text</t></is></c><c r="B1" t="b"><v>1</v></c><c r="C1"/><c r="D1"><v>123.5</v></c><c r="E1" t="e"><v>#N/A</v></c></row></sheetData></worksheet>"#,
        );

        let values = read_xlsx_range(&path, "Values", "A1:D1", 10).expect("read supported cell values");
        assert_eq!(
            values["snapshot"]["cells"][0],
            json!([
                {"kind":"text","value":"Inline & text"},
                {"kind":"boolean","value":true},
                null,
                {"kind":"number","value":123.5}
            ])
        );
        assert!(
            matches!(read_xlsx_range(&path, "Values", "E1", 10), Err(super::Error::UnsupportedValue(cell, value)) if cell == "E1" && value == "#N/A")
        );

        std::fs::remove_file(path).expect("remove fixture workbook");
    }

    #[test]
    fn identifies_files_that_may_require_remote_recall() {
        assert!(!super::has_remote_storage_flags(0));
        assert!(!super::has_remote_storage_flags(0x0000_0020));
        assert!(super::has_remote_storage_flags(super::FILE_ATTRIBUTE_OFFLINE));
        assert!(super::has_remote_storage_flags(super::FILE_ATTRIBUTE_RECALL_ON_OPEN));
        assert!(super::has_remote_storage_flags(super::FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS));
    }

    #[test]
    fn reads_saved_values_and_formula_cache_from_an_explicit_local_range() {
        let path = workbook_fixture();
        let before = std::fs::read(&path).expect("read fixture before parse");

        let snapshot = read_xlsx_range(&path, "Summary", "A1:B3", 100).expect("read local workbook range");

        assert_eq!(snapshot["sheet"], "Summary");
        assert_eq!(snapshot["range"], "A1:B3");
        assert_eq!(snapshot["snapshot"]["rows"], 3);
        assert_eq!(snapshot["snapshot"]["columns"], 2);
        assert_eq!(snapshot["snapshot"]["cells"][0][0]["value"], "Period & FY");
        assert_eq!(snapshot["snapshot"]["cells"][1][1], json!({"kind":"number","value":12.0}));
        assert_eq!(snapshot["snapshot"]["cells"][2][1]["value"], 20.0);
        assert_eq!(snapshot["snapshot"]["cells"][2][1]["formula"], "15+5");
        assert_eq!(std::fs::read(&path).expect("read fixture after parse"), before, "source workbook bytes must be unchanged");

        std::fs::remove_file(path).expect("remove fixture workbook");
    }

    #[test]
    fn macro_enabled_workbook_external_link_is_passive_and_source_is_unchanged() {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).expect("clock").as_nanos();
        let path = std::env::temp_dir().join(format!("deckcraft-xlsx-source-passive-{nonce}.xlsm"));
        let file = std::fs::File::create(&path).expect("create fixture workbook");
        let mut archive = ZipWriter::new(file);
        let options = SimpleFileOptions::default();
        for (name, contents) in [
            (
                "xl/workbook.xml",
                r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Values" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLink" Target="externalLinks/externalLink1.xml"/></Relationships>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><f>[1]Sheet1!A1</f><v>42</v></c></row></sheetData></worksheet>"#,
            ),
            (
                "xl/externalLinks/externalLink1.xml",
                r#"<?xml version="1.0"?><externalLink xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><externalBook r:id="rId1"/></externalLink>"#,
            ),
            (
                "xl/externalLinks/_rels/externalLink1.xml.rels",
                r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLinkPath" Target="https://example.invalid/untrusted.xlsx" TargetMode="External"/></Relationships>"#,
            ),
        ] {
            archive.start_file(name, options).expect("start fixture entry");
            archive.write_all(contents.as_bytes()).expect("write fixture entry");
        }
        archive.start_file("xl/vbaProject.bin", options).expect("start macro payload");
        archive.write_all(b"macro payload must remain inert").expect("write inert macro payload");
        archive.finish().expect("finish macro-enabled fixture");
        let before = std::fs::read(&path).expect("read fixture before parse");

        let snapshot = read_xlsx_range(&path, "Values", "A1", 10).expect("read only the saved local formula cache");

        assert_eq!(snapshot["snapshot"]["cells"][0][0], json!({"kind":"number","value":42.0,"formula":"[1]Sheet1!A1"}));
        assert_eq!(std::fs::read(&path).expect("read fixture after parse"), before, "link refresh must not alter the workbook package");
        std::fs::remove_file(path).expect("remove fixture workbook");
    }

    #[test]
    fn reads_a_local_reference_batch_with_stable_file_provenance() {
        let path = workbook_fixture();
        let response = super::read_xlsx_references(
            &path,
            &[
                json!({"requestId":"chart-1","sheet":"Summary","range":"A1:B3"}),
                json!({"requestId":"check-1","sheet":"Summary","range":"B1"}),
                json!({"requestId":"named-1","name":"SummaryRange"}),
                json!({"requestId":"table-1","sheet":"Summary","name":"SalesTable"}),
            ],
            100,
        )
        .expect("read local reference batch");

        assert_eq!(response["status"], "ok");
        assert_eq!(response["items"][0]["requestId"], "chart-1");
        assert_eq!(response["items"][0]["reference"]["selectedRange"], "A1:B3");
        assert_eq!(response["items"][1]["snapshot"]["cells"][0][0]["value"], "Sales");
        assert_eq!(response["items"][2]["reference"]["selectedRange"], "$A$1:$B$3");
        assert_eq!(response["items"][2]["reference"]["sheet"]["name"], "Summary");
        assert_eq!(response["items"][3]["reference"]["kind"], "table");
        assert_eq!(response["items"][3]["reference"]["selectedRange"], "A1:B3");
        assert_eq!(response["items"][0]["snapshot"]["rowVisibility"][1]["hidden"], true);
        assert_eq!(response["items"][0]["snapshot"]["rowVisibility"][1]["hiddenOrigin"], "unknown");
        assert!(response["items"][0]["snapshot"]["rowVisibility"][1]["filtered"].is_null());
        assert_eq!(response["items"][0]["snapshot"]["columnVisibility"][1]["manuallyHidden"], true);
        assert_eq!(response["items"][3]["snapshot"]["rowVisibility"][2]["tableTotal"], true);
        assert_eq!(response["source"]["kind"], "localWorkbookFile");
        assert!(response["source"]["canonicalPath"].as_str().is_some());
        assert_eq!(response["source"]["revision"], response["items"][0]["source"]["revision"]);

        std::fs::remove_file(path).expect("remove fixture workbook");
    }

    #[test]
    fn refreshes_new_saved_values_from_the_same_file_path() {
        let path = workbook_fixture();
        let replacement_bytes = workbook_fixture_with_value(42);
        let refs = [json!({"requestId":"chart","sheet":"Summary","range":"B2"})];
        let old = super::read_xlsx_references(&path, &refs, 10).expect("read original saved workbook");

        std::fs::copy(&replacement_bytes, &path).expect("replace saved workbook contents at the same path");
        let updated = super::read_xlsx_references(&path, &refs, 10).expect("refresh same workbook path");

        assert_eq!(old["source"]["canonicalPath"], updated["source"]["canonicalPath"]);
        assert_ne!(old["source"]["revision"], updated["source"]["revision"]);
        assert_eq!(old["items"][0]["snapshot"]["cells"][0][0]["value"], 12.0);
        assert_eq!(updated["items"][0]["snapshot"]["cells"][0][0]["value"], 42.0);

        std::fs::remove_file(path).expect("remove primary fixture workbook");
        std::fs::remove_file(replacement_bytes).expect("remove replacement fixture workbook");
    }

    #[test]
    #[ignore = "manual offline performance gate; run with --ignored --nocapture"]
    fn saved_workbook_reader_reference_workloads() {
        use std::time::Instant;

        let workloads = [("single-chart-200-values", 200usize, 1usize), ("25-charts-100-values-each", 100usize, 25usize)];
        for (name, value_rows, chart_count) in workloads {
            let path = workbook_fixture_with_dimensions(value_rows);
            let end_row = value_rows + 1;
            let range = format!("A1:B{end_row}");
            let references =
                (0..chart_count).map(|index| json!({"requestId":format!("chart-{index}"),"sheet":"Summary","range":range})).collect::<Vec<_>>();

            let mut timings_ms = Vec::with_capacity(5);
            for run in 0..6 {
                let started = Instant::now();
                let response = super::read_xlsx_references(&path, &references, 100_000).expect("read reference workload");
                let elapsed = started.elapsed();
                let items = response["items"].as_array().expect("reference results");
                assert_eq!(items.len(), chart_count);
                assert!(items.iter().all(|item| item["snapshot"]["rows"].as_u64() == Some(end_row as u64)));
                assert!(items.iter().all(|item| item["snapshot"]["columns"].as_u64() == Some(2)));
                if run > 0 {
                    timings_ms.push(elapsed.as_secs_f64() * 1_000.0);
                }
            }

            let maximum_ms = if chart_count == 1 { 3_000.0 } else { 30_000.0 };
            assert!(timings_ms.iter().all(|duration| *duration < maximum_ms), "{name} reader exceeded its end-to-end ceiling: {timings_ms:?} ms");
            eprintln!("OFFLINEVIZ_BENCH workload={name} warm_runs_ms={timings_ms:?} max_ms={maximum_ms}");
            std::fs::remove_file(path).expect("remove benchmark workbook");
        }
    }

    #[test]
    fn replacement_file_keeps_sheet_and_range_mapping_when_internal_sheet_id_changes() {
        let original_path = workbook_fixture_with_sheet_id(12, true, "1");
        let replacement_path = workbook_fixture_with_sheet_id(42, true, "7");
        let references = [json!({"requestId":"chart","sheet":"Summary","range":"B2"})];

        let original = super::read_xlsx_references(&original_path, &references, 10).expect("read original file");
        let replacement = super::read_xlsx_references(&replacement_path, &references, 10).expect("read replacement file");

        assert_ne!(original["source"]["workbookIdentity"], replacement["source"]["workbookIdentity"]);
        assert_eq!(replacement["items"][0]["reference"]["sheet"]["name"], "Summary");
        assert_eq!(replacement["items"][0]["reference"]["selectedRange"], "B2");
        assert_eq!(original["items"][0]["snapshot"]["cells"][0][0]["value"], 12.0);
        assert_eq!(replacement["items"][0]["snapshot"]["cells"][0][0]["value"], 42.0);

        std::fs::remove_file(original_path).expect("remove original fixture workbook");
        std::fs::remove_file(replacement_path).expect("remove replacement fixture workbook");
    }

    #[test]
    fn rejects_ranges_outside_the_xlsx_grid() {
        assert!(matches!(super::parse_range("XFE1"), Err(super::Error::InvalidRange(_))));
        assert!(matches!(super::parse_range("A1048577"), Err(super::Error::InvalidRange(_))));
        let path = workbook_fixture();
        assert!(matches!(super::read_xlsx_range(&path, "Summary", "A1:B1048576", 100), Err(super::Error::InvalidRange(_))));
        std::fs::remove_file(path).expect("remove fixture workbook");
    }

    #[test]
    fn reports_missing_cached_formula_results_without_calculating_them() {
        let path = workbook_fixture_with_options(12, false);
        assert!(matches!(
            super::read_xlsx_range(&path, "Summary", "A3:B3", 10),
            Err(super::Error::MissingFormulaCache(cell)) if cell == "B3"
        ));
        std::fs::remove_file(path).expect("remove fixture workbook");
    }

    #[test]
    fn rejects_malformed_packages_and_legacy_xls_files() {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).expect("clock").as_nanos();
        let malformed = std::env::temp_dir().join(format!("deckcraft-xlsx-source-malformed-{nonce}.xlsx"));
        std::fs::write(&malformed, b"not a zip workbook").expect("write malformed fixture");
        let refs = [json!({"requestId":"x","sheet":"Summary","range":"A1:B2"})];
        assert!(matches!(super::read_xlsx_references(&malformed, &refs, 100), Err(super::Error::Zip(_))));
        std::fs::remove_file(malformed).expect("remove malformed fixture");

        let legacy = std::env::temp_dir().join(format!("deckcraft-xlsx-source-legacy-{nonce}.xls"));
        std::fs::write(&legacy, b"legacy workbook format is not supported").expect("write legacy fixture");
        assert!(matches!(super::read_xlsx_references(&legacy, &refs, 100), Err(super::Error::WorkbookFormat)));
        std::fs::remove_file(legacy).expect("remove legacy fixture");
    }

    #[test]
    fn rejects_unc_and_network_namespace_paths_before_opening_them() {
        let refs = [json!({"requestId":"x","sheet":"Summary","range":"A1:B2"})];
        for path in [r"\\server\share\weekly.xlsx", r"\\?\UNC\server\share\weekly.xlsx", r"//server/share/weekly.xlsx"] {
            assert!(matches!(super::read_xlsx_references(std::path::Path::new(path), &refs, 100), Err(super::Error::NetworkPathUnsupported)));
        }
    }

    #[cfg(windows)]
    #[test]
    fn rejects_a_classified_mapped_drive_before_path_canonicalization() {
        let mut inspected_root = None;
        let result = super::reject_remote_drive_with(std::path::Path::new(r"Z:\weekly.xlsx"), |root| {
            inspected_root = Some(root.to_path_buf());
            Ok(true)
        });

        assert!(matches!(result, Err(super::Error::NetworkPathUnsupported)));
        assert_eq!(inspected_root.as_deref(), Some(std::path::Path::new(r"Z:\")));
    }

    #[cfg(windows)]
    #[test]
    fn accepts_the_current_local_drive_using_the_native_drive_classifier() {
        let current_dir = std::env::current_dir().expect("current local workspace");
        super::reject_remote_drive(&current_dir).expect("current workspace drive is local");
    }

    #[test]
    fn bounds_the_total_cells_across_a_read_batch() {
        assert_eq!(super::add_range_cells(0, "A1:B2", 8).unwrap(), 4);
        assert!(matches!(super::add_range_cells(4, "A1:B2", 7), Err(super::Error::InvalidRange(_))));
    }
}
// Read-only, offline XLSX/XLSM range loading for persistent DeckCraft links.
//
// This module reads the saved package values in a workbook. It does not evaluate
// formulas, execute macros, resolve external links, or open a network connection.

use std::{
    collections::BTreeMap,
    io::{Cursor, Read, Seek},
    path::Path,
};

use quick_xml::{
    Reader,
    events::{BytesRef, Event},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use zip::ZipArchive;

mod browse;
pub use browse::{SheetPage, WorksheetCell, WorksheetLayout, read_sheet_page, read_worksheet_layout, workbook_sheets};

const MAX_ENTRY_BYTES: u64 = 64 * 1024 * 1024;
const MAX_TOTAL_CELLS: u64 = 1_000_000;
const MAX_WORKBOOK_BYTES: u64 = 512 * 1024 * 1024;
const MAX_XLSX_COL: u64 = 16_384;
const MAX_XLSX_ROW: u64 = 1_048_576;
// Windows file attributes and flags for files kept online by a sync client such as a cloud drive.
// Only Windows reads them; the tests check the attribute test on every platform.
#[cfg(any(windows, test))]
const FILE_ATTRIBUTE_OFFLINE: u32 = 0x0000_1000;
#[cfg(any(windows, test))]
const FILE_ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x0004_0000;
#[cfg(any(windows, test))]
const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
#[cfg(windows)]
const FILE_FLAG_OPEN_NO_RECALL: u32 = 0x0010_0000;

#[cfg(any(windows, test))]
fn has_remote_storage_flags(attributes: u32) -> bool {
    attributes & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS) != 0
}

fn read_bounded_file(file: impl Read, file_size: u64) -> Result<Vec<u8>, Error> {
    if file_size > MAX_WORKBOOK_BYTES {
        return Err(Error::EntryLimit(format!("workbook exceeds the {MAX_WORKBOOK_BYTES}-byte local-read limit")));
    }
    let capacity = usize::try_from(file_size).map_err(|_| Error::EntryLimit("workbook is too large for this process".into()))?;
    let mut bytes = Vec::with_capacity(capacity);
    file.take(MAX_WORKBOOK_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_WORKBOOK_BYTES {
        return Err(Error::EntryLimit(format!("workbook exceeds the {MAX_WORKBOOK_BYTES}-byte local-read limit")));
    }
    Ok(bytes)
}

#[cfg(windows)]
fn read_local_file(path: &Path) -> Result<Vec<u8>, Error> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};

    if has_remote_storage_flags(std::fs::metadata(path)?.file_attributes()) {
        return Err(Error::OnlineOnlyFileUnsupported);
    }
    let file = std::fs::OpenOptions::new().read(true).custom_flags(FILE_FLAG_OPEN_NO_RECALL).open(path)?;
    let metadata = file.metadata()?;
    if has_remote_storage_flags(metadata.file_attributes()) {
        return Err(Error::OnlineOnlyFileUnsupported);
    }
    read_bounded_file(file, metadata.len())
}

#[cfg(not(windows))]
fn read_local_file(path: &Path) -> Result<Vec<u8>, Error> {
    let file = std::fs::File::open(path)?;
    let file_size = file.metadata()?.len();
    read_bounded_file(file, file_size)
}

fn is_network_path(path: &Path) -> bool {
    let path = path.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
    if let Some(rest) = path.strip_prefix("\\\\?\\") {
        return rest.as_bytes().get(1) != Some(&b':');
    }
    path.starts_with("\\\\")
}

fn reject_remote_drive(path: &Path) -> Result<(), Error> {
    #[cfg(windows)]
    {
        reject_remote_drive_with(path, |root| {
            // inspect_path classifies only the drive root here. Do not call its
            // status probe: that performs filesystem metadata I/O and is
            // unnecessary to tell a mapped drive from a local drive.
            let info = inspect_path::inspect_path(root).map_err(|_| Error::LocalDriveTypeUnknown)?;
            if !info.is_remote() && !info.is_fixed() && !info.is_removable() && !info.is_cdrom() && !info.is_ramdisk() {
                return Err(Error::LocalDriveTypeUnknown);
            }
            Ok(info.is_remote())
        })?;
    }
    #[cfg(not(windows))]
    let _ = path;

    Ok(())
}

#[cfg(windows)]
fn reject_remote_drive_with(path: &Path, classify_remote: impl FnOnce(&Path) -> Result<bool, Error>) -> Result<(), Error> {
    use std::path::{Component, Prefix};

    let absolute = if path.is_absolute() { path.to_path_buf() } else { std::env::current_dir()?.join(path) };
    let Some(Component::Prefix(prefix)) = absolute.components().next() else {
        return Err(Error::LocalDriveTypeUnknown);
    };
    let letter = match prefix.kind() {
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => char::from(letter),
        _ => return Err(Error::LocalDriveTypeUnknown),
    };
    let root = format!("{letter}:\\");
    if classify_remote(Path::new(&root))? {
        return Err(Error::NetworkPathUnsupported);
    }
    Ok(())
}

fn add_range_cells(total: u64, range: &str, max_cells: u64) -> Result<u64, Error> {
    let (start_col, start_row, end_col, end_row) = parse_range(range)?;
    let rows = end_row - start_row + 1;
    let columns = end_col - start_col + 1;
    let count = rows.checked_mul(columns).ok_or_else(|| Error::InvalidRange(range.into()))?;
    let total = total.checked_add(count).ok_or_else(|| Error::InvalidRange("workbook batch cell limit exceeded".into()))?;
    if total > max_cells || total > MAX_TOTAL_CELLS {
        return Err(Error::InvalidRange("workbook batch cell limit exceeded".into()));
    }
    Ok(total)
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Could not open workbook: {0}")]
    Io(#[from] std::io::Error),
    #[error("Choose a saved Excel workbook (.xlsx or .xlsm).")]
    WorkbookFormat,
    #[error("Invalid workbook package: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("Workbook XML is invalid: {0}")]
    Xml(String),
    #[error("Worksheet `{0}` was not found in the workbook.")]
    SheetNotFound(String),
    #[error("Invalid or oversized range `{0}`.")]
    InvalidRange(String),
    #[error("Network workbook paths are not supported; choose a file on a local drive.")]
    NetworkPathUnsupported,
    #[error("Could not verify that the workbook is on a local drive; choose a standard local drive path.")]
    LocalDriveTypeUnknown,
    #[error("This workbook is an online-only or remotely recalled file; make it available on this device before refreshing.")]
    OnlineOnlyFileUnsupported,
    #[error("Workbook entry `{0}` was not found.")]
    MissingEntry(String),
    #[error("Workbook entry `{0}` is missing or exceeds the 64 MiB safety limit.")]
    EntryLimit(String),
    #[error("Cell {0} contains a formula without a saved result. Recalculate and save the workbook in a spreadsheet app, then refresh.")]
    MissingFormulaCache(String),
    #[error("Unsupported workbook value in cell {0}: {1}")]
    UnsupportedValue(String, String),
}

#[derive(Clone, Debug)]
struct Cell {
    value: Value,
    formula: Option<String>,
}

/// Read a fixed A1 range from an explicitly named local worksheet.
/// Values are taken from the saved workbook package, including formula caches.
pub fn read_xlsx_range(path: &Path, sheet_name: &str, range: &str, max_cells: u64) -> Result<Value, Error> {
    let (_, bytes) = read_workbook_file(path)?;
    let mut archive = ZipArchive::new(Cursor::new(bytes))?;
    read_xlsx_range_from_archive(&mut archive, sheet_name, range, max_cells, 0)
}

fn read_workbook_file(path: &Path) -> Result<(std::path::PathBuf, Vec<u8>), Error> {
    if is_network_path(path) {
        return Err(Error::NetworkPathUnsupported);
    }
    reject_remote_drive(path)?;
    let canonical_path = path.canonicalize()?;
    if is_network_path(&canonical_path) {
        return Err(Error::NetworkPathUnsupported);
    }
    reject_remote_drive(&canonical_path)?;
    let extension = canonical_path.extension().and_then(|value| value.to_str()).unwrap_or_default();
    if !extension.eq_ignore_ascii_case("xlsx") && !extension.eq_ignore_ascii_case("xlsm") {
        return Err(Error::WorkbookFormat);
    }
    let bytes = read_local_file(&canonical_path)?;
    Ok((canonical_path, bytes))
}

fn read_xlsx_range_from_archive<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    sheet_name: &str,
    range: &str,
    max_cells: u64,
    table_total_rows: u64,
) -> Result<Value, Error> {
    if sheet_name.trim().is_empty() || sheet_name.len() > 255 {
        return Err(Error::SheetNotFound(sheet_name.into()));
    }
    let (start_col, start_row, end_col, end_row) = parse_range(range)?;
    let rows = end_row - start_row + 1;
    let columns = end_col - start_col + 1;
    let count = rows.checked_mul(columns).ok_or_else(|| Error::InvalidRange(range.into()))?;
    if max_cells == 0 || count > max_cells || count > MAX_TOTAL_CELLS {
        return Err(Error::InvalidRange(range.into()));
    }

    let sheet_path = worksheet_path(archive, sheet_name)?;
    let sheet_bytes = read_entry(archive, &sheet_path)?;
    let shared = match read_optional_entry(archive, "xl/sharedStrings.xml")? {
        Some(bytes) => parse_shared_strings(&bytes)?,
        None => Vec::new(),
    };
    let cells = parse_sheet_cells(&sheet_bytes, &shared, (start_col, start_row, end_col, end_row), true)?;
    let (mut row_visibility, column_visibility) = parse_visibility(&sheet_bytes, (start_col, start_row, end_col, end_row))?;
    for offset in 0..table_total_rows.min(rows) {
        let index = (rows - offset - 1) as usize;
        if let Some(flags) = row_visibility.get_mut(index).and_then(Value::as_object_mut) {
            flags.insert("tableTotal".into(), json!(true));
        }
    }
    let mut output = Vec::with_capacity(rows as usize);
    for row in start_row..=end_row {
        let mut values = Vec::with_capacity(columns as usize);
        for col in start_col..=end_col {
            let address = format!("{}{}", column_name(col), row);
            let cell = cells.get(&address);
            let mut item = cell.map(|cell| cell.value.clone()).unwrap_or(Value::Null);
            if let Some(formula) = cell.and_then(|cell| cell.formula.clone()) {
                if item.is_null() {
                    return Err(Error::MissingFormulaCache(address));
                }
                if let Some(object) = item.as_object_mut() {
                    object.insert("formula".into(), Value::String(formula));
                }
            }
            values.push(item);
        }
        output.push(Value::Array(values));
    }
    Ok(
        json!({"sheet":sheet_name,"range":range,"snapshot":{"rows":rows,"columns":columns,"cells":output,"rowVisibility":row_visibility,"columnVisibility":column_visibility}}),
    )
}

/// Read a batch of explicit worksheet ranges from the same selected local workbook.
/// Every requested range succeeds or the batch is rejected before the caller applies it.
pub fn read_xlsx_references(path: &Path, references: &[Value], max_cells: u64) -> Result<Value, Error> {
    if references.is_empty() || references.len() > 256 {
        return Err(Error::InvalidRange("reference batch must contain 1 to 256 ranges".into()));
    }
    let (canonical_path, bytes) = read_workbook_file(path)?;
    // This digest detects changed saved bytes; it is not a publisher-authenticity proof.
    let signature = content_fingerprint(&bytes);
    let canonical_path_text = canonical_path.to_string_lossy();
    let source = json!({
        "kind":"localWorkbookFile",
        "canonicalPath":canonical_path_text,
        "workbookIdentity":canonical_path_text,
        "revision":signature,
        "contentFingerprint":signature,
        "fileName":canonical_path.file_name().and_then(|name| name.to_str()).unwrap_or("workbook")
    });
    let mut archive = ZipArchive::new(Cursor::new(bytes.as_slice()))?;
    let mut items = Vec::with_capacity(references.len());
    let mut batch_cells = 0;
    for reference in references {
        let request_id = reference.get("requestId").and_then(Value::as_str).unwrap_or_default();
        let requested_sheet = reference.get("sheet").and_then(Value::as_str).unwrap_or_default();
        let requested_range = reference.get("range").and_then(Value::as_str).unwrap_or_default();
        let (sheet, range, resolved_kind, table_total_rows) = if !requested_range.trim().is_empty() {
            (requested_sheet.to_owned(), requested_range.to_owned(), "range", 0)
        } else if let Some(name) = reference.get("name").and_then(Value::as_str) {
            let workbook = read_entry(&mut archive, "xl/workbook.xml")?;
            match resolve_defined_name(&workbook, name, requested_sheet) {
                Ok((sheet, range)) => (sheet, range, "definedName", 0),
                Err(name_error) => match resolve_table(&mut archive, name, requested_sheet) {
                    Ok((range, total_rows)) => (requested_sheet.to_owned(), range, "table", total_rows),
                    Err(_) => return Err(name_error),
                },
            }
        } else {
            return Err(Error::InvalidRange("reference must contain an A1 range or a defined name".into()));
        };
        batch_cells = add_range_cells(batch_cells, &range, max_cells)?;
        let snapshot = read_xlsx_range_from_archive(&mut archive, &sheet, &range, max_cells, table_total_rows)?;
        items.push(json!({
            "requestId":request_id,
            "status":"ok",
            "source":source,
            "reference":{"sheet":{"name":sheet},"selectedRange":range,"kind":resolved_kind,"name":reference.get("name")},
            "snapshot":snapshot["snapshot"]
        }));
    }
    Ok(json!({"status":"ok","source":source,"items":items}))
}

fn content_fingerprint(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(bytes);
    let mut fingerprint = String::with_capacity(7 + digest.len() * 2);
    fingerprint.push_str("sha256:");
    for byte in digest {
        fingerprint.push(HEX[usize::from(byte >> 4)] as char);
        fingerprint.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    fingerprint
}

fn read_optional_entry<R: Read + Seek>(archive: &mut ZipArchive<R>, name: &str) -> Result<Option<Vec<u8>>, Error> {
    let entry = match archive.by_name(name) {
        Ok(entry) => entry,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if entry.size() > MAX_ENTRY_BYTES {
        return Err(Error::EntryLimit(name.into()));
    }
    let mut bytes = Vec::with_capacity(entry.size() as usize);
    entry.take(MAX_ENTRY_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_ENTRY_BYTES {
        return Err(Error::EntryLimit(name.into()));
    }
    Ok(Some(bytes))
}

fn read_entry<R: Read + Seek>(archive: &mut ZipArchive<R>, name: &str) -> Result<Vec<u8>, Error> {
    read_optional_entry(archive, name)?.ok_or_else(|| Error::MissingEntry(name.into()))
}

fn attr<'a>(event: &'a quick_xml::events::BytesStart<'a>, key: &[u8]) -> Option<String> {
    event
        .attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == key)
        .and_then(|a| a.decoded_and_normalized_value(quick_xml::XmlVersion::Implicit1_0, event.decoder()).ok())
        .map(|s| s.into_owned())
}

fn decode_reference(reference: &BytesRef<'_>) -> Result<String, Error> {
    if let Some(character) = reference.resolve_char_ref().map_err(|e| Error::Xml(e.to_string()))? {
        return Ok(character.to_string());
    }
    let name = reference.decode().map_err(|e| Error::Xml(e.to_string()))?;
    quick_xml::escape::resolve_predefined_entity(&name).map(str::to_owned).ok_or_else(|| Error::Xml(format!("unsupported XML entity `&{name};`")))
}

fn parse_sheet_names(bytes: &[u8]) -> Result<Vec<(String, String)>, Error> {
    let mut reader = Reader::from_reader(bytes);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut sheets = Vec::new();
    loop {
        match reader.read_event_into(&mut buf).map_err(|e| Error::Xml(e.to_string()))? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == b"sheet" => {
                if let (Some(name), Some(id)) = (attr(&e, b"name"), attr(&e, b"id")) {
                    sheets.push((name, id));
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(sheets)
}

fn worksheet_path<R: Read + Seek>(archive: &mut ZipArchive<R>, sheet_name: &str) -> Result<String, Error> {
    let workbook = read_entry(archive, "xl/workbook.xml")?;
    let rels = read_entry(archive, "xl/_rels/workbook.xml.rels")?;
    let targets = parse_relationships(&rels)?;
    parse_sheet_names(&workbook)?
        .into_iter()
        .find(|(name, _)| name == sheet_name)
        .and_then(|(_, id)| targets.get(&id))
        .map(|target| normalize_target(target))
        .ok_or_else(|| Error::SheetNotFound(sheet_name.into()))
}

fn resolve_defined_name(bytes: &[u8], requested_name: &str, requested_sheet: &str) -> Result<(String, String), Error> {
    let mut reader = Reader::from_reader(bytes);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut sheets = Vec::new();
    let mut candidate: Option<(String, Option<usize>, String)> = None;
    let mut matches = Vec::new();
    loop {
        match reader.read_event_into(&mut buf).map_err(|e| Error::Xml(e.to_string()))? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == b"sheet" => {
                if let Some(name) = attr(&e, b"name") {
                    sheets.push(name);
                }
            }
            Event::Start(e) if e.local_name().as_ref() == b"definedName" => {
                let name = attr(&e, b"name").unwrap_or_default();
                let local_sheet = attr(&e, b"localSheetId").and_then(|value| value.parse::<usize>().ok());
                candidate = Some((name, local_sheet, String::new()));
            }
            Event::Text(e) => {
                if let Some((_, _, formula)) = candidate.as_mut() {
                    formula.push_str(&e.decode().map_err(|e| Error::Xml(e.to_string()))?);
                }
            }
            Event::GeneralRef(e) => {
                if let Some((_, _, formula)) = candidate.as_mut() {
                    formula.push_str(&decode_reference(&e)?);
                }
            }
            Event::End(e) if e.local_name().as_ref() == b"definedName" => {
                if let Some(found) = candidate.take()
                    && found.0.eq_ignore_ascii_case(requested_name)
                {
                    matches.push(found);
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }

    let scoped = matches
        .iter()
        .find(|(_, scope, _)| scope.is_some_and(|index| sheets.get(index).is_some_and(|name| name.eq_ignore_ascii_case(requested_sheet))));
    let selected = scoped
        .or_else(|| matches.iter().find(|(_, scope, _)| scope.is_none()))
        .ok_or_else(|| Error::UnsupportedValue(requested_name.into(), "defined name was not found for the requested worksheet".into()))?;
    let formula = selected.2.trim().trim_start_matches('=');
    let (sheet, range) = match formula.split_once('!') {
        Some((sheet, range)) => (unquote_sheet(sheet)?, range.trim().to_owned()),
        None if selected.1.is_some() => (requested_sheet.to_owned(), formula.to_owned()),
        None => return Err(Error::UnsupportedValue(requested_name.into(), "defined name must resolve to one worksheet range".into())),
    };
    parse_range(&range).map_err(|_| Error::UnsupportedValue(requested_name.into(), "defined name must resolve to one contiguous A1 range".into()))?;
    Ok((sheet, range))
}

fn unquote_sheet(value: &str) -> Result<String, Error> {
    let value = value.trim();
    if let Some(inner) = value.strip_prefix('\'').and_then(|value| value.strip_suffix('\'')) {
        Ok(inner.replace("''", "'"))
    } else if !value.is_empty() && !value.contains('[') && !value.contains(']') {
        Ok(value.to_owned())
    } else {
        Err(Error::UnsupportedValue(value.into(), "external or malformed worksheet references are not supported".into()))
    }
}

fn resolve_table<R: Read + Seek>(archive: &mut ZipArchive<R>, table_name: &str, sheet_name: &str) -> Result<(String, u64), Error> {
    let sheet_path = worksheet_path(archive, sheet_name)?;
    let (folder, targets) = worksheet_table_links(archive, &sheet_path)?;
    for target in targets {
        if let Some(table) = read_table_part(archive, folder, &target)?
            && table.name.eq_ignore_ascii_case(table_name)
        {
            parse_range(&table.range).map_err(|_| Error::InvalidRange(table.range.clone()))?;
            return Ok((table.range, table.total_rows));
        }
    }
    Err(Error::UnsupportedValue(table_name.into(), format!("Table was not found on worksheet `{sheet_name}`")))
}

fn worksheet_table_links<'a, R: Read + Seek>(archive: &mut ZipArchive<R>, sheet_path: &'a str) -> Result<(&'a str, Vec<String>), Error> {
    let Some((folder, file)) = sheet_path.rsplit_once('/') else {
        return Err(Error::Xml("invalid worksheet path".into()));
    };
    let rels_path = format!("{folder}/_rels/{file}.rels");
    let Some(rels) = read_optional_entry(archive, &rels_path)? else { return Ok((folder, Vec::new())) };
    Ok((folder, parse_table_relationships(&rels)?))
}

fn read_table_part<R: Read + Seek>(archive: &mut ZipArchive<R>, folder: &str, target: &str) -> Result<Option<WorksheetTable>, Error> {
    let path = normalize_package_target(folder, target)?;
    parse_table(&read_entry(archive, &path)?)
}

fn parse_table_relationships(bytes: &[u8]) -> Result<Vec<String>, Error> {
    let mut reader = Reader::from_reader(bytes);
    let mut buf = Vec::new();
    let mut links = Vec::new();
    loop {
        match reader.read_event_into(&mut buf).map_err(|e| Error::Xml(e.to_string()))? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == b"Relationship" => {
                let target = attr(&e, b"Target");
                let kind = attr(&e, b"Type").unwrap_or_default();
                let mode = attr(&e, b"TargetMode").unwrap_or_default();
                if kind.ends_with("/table")
                    && mode != "External"
                    && let Some(target) = target
                {
                    links.push(target);
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(links)
}

fn normalize_package_target(base: &str, target: &str) -> Result<String, Error> {
    if target.is_empty() || target.starts_with('/') || target.contains('\\') || target.contains(':') {
        return Err(Error::Xml("unsupported package relationship target".into()));
    }
    let mut parts = base.split('/').map(str::to_owned).collect::<Vec<_>>();
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(Error::Xml("package relationship target escapes the archive".into()));
                }
            }
            part => parts.push(part.to_owned()),
        }
    }
    let path = parts.join("/");
    if path.starts_with("xl/tables/") { Ok(path) } else { Err(Error::Xml("unsupported Table relationship target".into())) }
}

struct WorksheetTable {
    name: String,
    range: String,
    total_rows: u64,
    has_headers: bool,
}

fn parse_table(bytes: &[u8]) -> Result<Option<WorksheetTable>, Error> {
    let mut reader = Reader::from_reader(bytes);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf).map_err(|e| Error::Xml(e.to_string()))? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == b"table" => {
                if let (Some(name), Some(range)) = (attr(&e, b"displayName").or_else(|| attr(&e, b"name")), attr(&e, b"ref")) {
                    let total_rows = attr(&e, b"totalsRowCount").and_then(|value| value.parse::<u64>().ok()).unwrap_or(0);
                    return Ok(Some(WorksheetTable { name, range, total_rows, has_headers: attr(&e, b"headerRowCount").as_deref() != Some("0") }));
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(None)
}

fn parse_relationships(bytes: &[u8]) -> Result<BTreeMap<String, String>, Error> {
    let mut reader = Reader::from_reader(bytes);
    let mut buf = Vec::new();
    let mut map = BTreeMap::new();
    loop {
        match reader.read_event_into(&mut buf).map_err(|e| Error::Xml(e.to_string()))? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == b"Relationship" => {
                if let (Some(id), Some(target), Some(kind)) = (attr(&e, b"Id"), attr(&e, b"Target"), attr(&e, b"Type"))
                    && kind.ends_with("/worksheet")
                    && attr(&e, b"TargetMode").as_deref() != Some("External")
                {
                    map.insert(id, target);
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(map)
}

fn normalize_target(target: &str) -> String {
    let clean = target.trim_start_matches('/');
    if clean.starts_with("xl/worksheets/") {
        clean.to_owned()
    } else if clean.starts_with("worksheets/") && !clean.contains("..") && !clean.contains('\\') {
        format!("xl/{clean}")
    } else {
        "__unsupported_workbook_relationship_target__".into()
    }
}

fn parse_shared_strings(bytes: &[u8]) -> Result<Vec<String>, Error> {
    let mut reader = Reader::from_reader(bytes);
    let mut buf = Vec::new();
    let mut values = Vec::new();
    let mut in_si = false;
    let mut in_text = false;
    let mut current = String::new();
    loop {
        match reader.read_event_into(&mut buf).map_err(|e| Error::Xml(e.to_string()))? {
            Event::Start(e) if e.local_name().as_ref() == b"si" => {
                in_si = true;
                current.clear();
            }
            Event::End(e) if e.local_name().as_ref() == b"si" => {
                values.push(current.clone());
                in_si = false;
            }
            Event::Start(e) if e.local_name().as_ref() == b"t" => in_text = true,
            Event::End(e) if e.local_name().as_ref() == b"t" => in_text = false,
            Event::Text(e) if in_si && in_text => {
                let decoded = e.decode().map_err(|e| Error::Xml(e.to_string()))?;
                current.push_str(&decoded);
            }
            Event::GeneralRef(e) if in_si && in_text => current.push_str(&decode_reference(&e)?),
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(values)
}

fn parse_visibility(bytes: &[u8], bounds: (u64, u64, u64, u64)) -> Result<(Vec<Value>, Vec<Value>), Error> {
    let (start_col, start_row, end_col, end_row) = bounds;
    let mut rows = vec![json!({"hidden":false,"filtered":false,"tableTotal":false}); (end_row - start_row + 1) as usize];
    let mut columns = vec![json!({"manuallyHidden":false}); (end_col - start_col + 1) as usize];
    let mut reader = Reader::from_reader(bytes);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf).map_err(|e| Error::Xml(e.to_string()))? {
            Event::Start(event) | Event::Empty(event) if event.local_name().as_ref() == b"row" => {
                let Some(index) = attr(&event, b"r").and_then(|value| value.parse::<u64>().ok()).filter(|row| (start_row..=end_row).contains(row))
                else {
                    buf.clear();
                    continue;
                };
                if attr(&event, b"hidden").is_some_and(|value| matches!(value.as_str(), "1" | "true"))
                    && let Some(flags) = rows.get_mut((index - start_row) as usize).and_then(Value::as_object_mut)
                {
                    flags.insert("hidden".into(), json!(true));
                    flags.insert("hiddenOrigin".into(), json!("unknown"));
                    flags.insert("filtered".into(), Value::Null);
                }
            }
            Event::Start(event) | Event::Empty(event) if event.local_name().as_ref() == b"col" => {
                let min = attr(&event, b"min").and_then(|value| value.parse::<u64>().ok()).unwrap_or(0);
                let max = attr(&event, b"max").and_then(|value| value.parse::<u64>().ok()).unwrap_or(0);
                if min > 0 && max >= min && attr(&event, b"hidden").is_some_and(|value| matches!(value.as_str(), "1" | "true")) {
                    let first = min.max(start_col);
                    let last = max.min(end_col);
                    for col in first..=last {
                        if let Some(flags) = columns.get_mut((col - start_col) as usize).and_then(Value::as_object_mut) {
                            flags.insert("manuallyHidden".into(), json!(true));
                        }
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok((rows, columns))
}

fn parse_sheet_cells(bytes: &[u8], shared: &[String], bounds: (u64, u64, u64, u64), strict: bool) -> Result<BTreeMap<String, Cell>, Error> {
    let mut reader = Reader::from_reader(bytes);
    let mut buf = Vec::new();
    let mut cells = BTreeMap::new();
    let mut current: Option<(String, String, String, String)> = None;
    let mut in_formula = false;
    let mut in_value = false;
    let mut in_inline_text = false;
    loop {
        match reader.read_event_into(&mut buf).map_err(|e| Error::Xml(e.to_string()))? {
            Event::Start(e) if e.local_name().as_ref() == b"c" => {
                let address = attr(&e, b"r").unwrap_or_default();
                current = address_in_range(&address, bounds).then(|| (address, attr(&e, b"t").unwrap_or_default(), String::new(), String::new()));
            }
            Event::Empty(e) if e.local_name().as_ref() == b"c" => {
                if let Some(address) = attr(&e, b"r").filter(|address| address_in_range(address, bounds)) {
                    cells.insert(address, Cell { value: Value::Null, formula: None });
                }
            }
            Event::Start(e) if e.local_name().as_ref() == b"f" => in_formula = true,
            Event::End(e) if e.local_name().as_ref() == b"f" => in_formula = false,
            Event::Start(e) if e.local_name().as_ref() == b"v" => in_value = true,
            Event::End(e) if e.local_name().as_ref() == b"v" => in_value = false,
            Event::Start(e) if e.local_name().as_ref() == b"t" => in_inline_text = true,
            Event::End(e) if e.local_name().as_ref() == b"t" => in_inline_text = false,
            Event::Text(e) => {
                if let Some(c) = current.as_mut() {
                    let decoded = e.decode().map_err(|e| Error::Xml(e.to_string()))?;
                    let text = decoded;
                    if in_formula {
                        c.2.push_str(&text);
                    }
                    if in_value || in_inline_text && c.1 == "inlineStr" {
                        c.3.push_str(&text);
                    }
                }
            }
            Event::GeneralRef(e) => {
                if let Some(c) = current.as_mut() {
                    let text = decode_reference(&e)?;
                    if in_formula {
                        c.2.push_str(&text);
                    }
                    if in_value || in_inline_text && c.1 == "inlineStr" {
                        c.3.push_str(&text);
                    }
                }
            }
            Event::End(e) if e.local_name().as_ref() == b"c" => {
                if let Some((address, kind, formula, value_raw)) = current.take() {
                    let value = match kind.as_str() {
                        "s" => shared
                            .get(value_raw.parse::<usize>().unwrap_or(usize::MAX))
                            .map(|s| json!({"kind":"text","value":s}))
                            .unwrap_or(Value::Null),
                        "inlineStr" => json!({"kind":"text","value":value_raw}),
                        "b" => json!({"kind":"boolean","value":value_raw == "1"}),
                        "e" if strict => return Err(Error::UnsupportedValue(address, value_raw)),
                        "e" => json!({"kind":"error","value":value_raw}),
                        "str" => json!({"kind":"text","value":value_raw}),
                        _ if value_raw.is_empty() => Value::Null,
                        _ => match value_raw.parse::<f64>() {
                            Ok(n) if n.is_finite() => json!({"kind":"number","value":n}),
                            _ if strict => return Err(Error::UnsupportedValue(address, value_raw)),
                            _ => json!({"kind":"error","value":value_raw}),
                        },
                    };
                    cells.insert(address, Cell { value, formula: (!formula.is_empty()).then_some(formula) });
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(cells)
}

fn parse_range(range: &str) -> Result<(u64, u64, u64, u64), Error> {
    let mut pair = range.split(':');
    let first = pair.next().ok_or_else(|| Error::InvalidRange(range.into()))?;
    let (sc, sr) = parse_cell_address(first).ok_or_else(|| Error::InvalidRange(range.into()))?;
    let (ec, er) = match pair.next() {
        Some(s) => parse_cell_address(s).ok_or_else(|| Error::InvalidRange(range.into()))?,
        None => (sc, sr),
    };
    if pair.next().is_some() || ec < sc || er < sr || ec > MAX_XLSX_COL || er > MAX_XLSX_ROW {
        return Err(Error::InvalidRange(range.into()));
    }
    Ok((sc, sr, ec, er))
}

fn parse_cell_address(address: &str) -> Option<(u64, u64)> {
    let address = address.replace('$', "");
    let split = address.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = address.split_at(split);
    if letters.is_empty() || digits.is_empty() || !letters.bytes().all(|b| b.is_ascii_alphabetic()) || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut col = 0u64;
    for byte in letters.bytes() {
        col = col.checked_mul(26)?.checked_add((byte.to_ascii_uppercase() - b'A' + 1) as u64)?;
    }
    let row = digits.parse::<u64>().ok()?;
    (row > 0 && col > 0 && col <= MAX_XLSX_COL && row <= MAX_XLSX_ROW).then_some((col, row))
}

fn address_in_range(address: &str, bounds: (u64, u64, u64, u64)) -> bool {
    let Some((col, row)) = parse_cell_address(address) else { return false };
    let (start_col, start_row, end_col, end_row) = bounds;
    (start_col..=end_col).contains(&col) && (start_row..=end_row).contains(&row)
}

fn column_name(mut col: u64) -> String {
    let mut out = Vec::new();
    while col > 0 {
        col -= 1;
        out.push((b'A' + (col % 26) as u8) as char);
        col /= 26;
    }
    out.iter().rev().collect()
}
