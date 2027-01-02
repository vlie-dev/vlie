// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API contract tests for `vlied_output` formatters, SARIF documents,
//! GitLab provenance, baseline suppression, fix-line quoting, limit formatting,
//! path translation, agent parsing, and file output error paths.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rowan::TextRange;
use serde_json::{Value, json};
use vlie::cli::OutputFormat;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_lsp_protocol::text_source::TextSource;
use vlie_parse_queries::LineIndex;
use vlie_sync_dispatch::path_map::PathMap;
use vlied_output::agent::{format_agent, parse_root};
use vlied_output::output::fix_lines::{MAX_TEXT_FIX_LINES, shell_quote, write_text_fix_lines};
use vlied_output::output::limit::{Omitted, report_order, result_limit};
use vlied_output::output::path_translation::{PathTranslator, translate, translate_json};
use vlied_output::output::{
    format_gitlab, line_col_utf16, path_to_json_string, render_check_in_project,
    render_watch_check, render_with_skipped_extensions, sarif_document, suppress_baseline,
    write_report,
};
use vlied_output::streams::report;
use vlied_output::{FileDiagnostic, RelatedLocation};

fn fd(
    path: &str,
    source: &str,
    language: Language,
    range: (u32, u32),
    kind: DiagnosticKind,
    severity: Severity,
) -> FileDiagnostic {
    FileDiagnostic {
        path: PathBuf::from(path),
        source: Arc::from(source),
        language,
        severity,
        lint: kind.javac_lint(),
        related: Vec::new(),
        fixes: Vec::new(),
        compilations: Vec::new(),
        partial: false,
        module: None,
        diagnostic: Diagnostic::new(kind, TextRange::new(range.0.into(), range.1.into())),
    }
}

#[test]
fn sarif_document_sorts_rules_maps_all_severities_and_records_text_sources() {
    let source = "class A { int x = missing; }\n";
    let mut d_err = fd(
        "src/A.java",
        source,
        Language::Java,
        (18, 25),
        DiagnosticKind::UnresolvedName,
        Severity::Error,
    );
    d_err.related = vec![
        RelatedLocation {
            path: PathBuf::from("src/B.java"),
            source: Arc::from("class B {}\n"),
            range: TextRange::new(6.into(), 7.into()),
            message: "first note".to_owned(),
        },
        RelatedLocation {
            path: PathBuf::from("src/C.java"),
            source: Arc::from("class C {}\n"),
            range: TextRange::new(6.into(), 7.into()),
            message: "second note".to_owned(),
        },
    ];
    let d_warn = fd(
        "src/A.java",
        source,
        Language::Java,
        (0, 5),
        DiagnosticKind::UnusedImport,
        Severity::Warning,
    );
    let d_info = fd(
        "src/A.java",
        source,
        Language::Java,
        (0, 5),
        DiagnosticKind::ProjectModelStale,
        Severity::Information,
    );
    let d_hint = fd(
        "src/A.java",
        source,
        Language::Java,
        (0, 5),
        DiagnosticKind::RedundantCast,
        Severity::Hint,
    );

    let diags = vec![d_hint, d_err, d_info, d_warn];

    // Empty text_sources omits runs[0].properties.
    let doc_plain = sarif_document(&diags, "0.9.1-test", &[]);
    let run_plain = &doc_plain["runs"][0];
    assert_eq!(run_plain["tool"]["driver"]["version"], "0.9.1-test");
    assert!(run_plain.get("properties").is_none());

    // Rules are sorted lexicographically by rule code and carry exact helpUri + level.
    let rules = run_plain["tool"]["driver"]["rules"]
        .as_array()
        .expect("rules array");
    let rule_ids: Vec<&str> = rules
        .iter()
        .map(|r| r["id"].as_str().expect("rule id"))
        .collect();
    let mut sorted_ids = rule_ids.clone();
    sorted_ids.sort();
    assert_eq!(rule_ids, sorted_ids);
    assert_eq!(rule_ids.len(), 4);
    for rule in rules {
        let id = rule["id"].as_str().unwrap();
        assert_eq!(
            rule["helpUri"].as_str().unwrap(),
            format!("https://vlie.dev/diagnostics/{id}")
        );
        let level = rule["defaultConfiguration"]["level"].as_str().unwrap();
        assert!(matches!(level, "error" | "warning" | "note"), "{rule}");
    }

    // Related locations carry sequential 0-based IDs and 1-indexed regions.
    let results = run_plain["results"].as_array().expect("results");
    let with_related = results
        .iter()
        .find(|r| !r["relatedLocations"].as_array().unwrap().is_empty())
        .expect("result with relatedLocations");
    let rels = with_related["relatedLocations"].as_array().unwrap();
    assert_eq!(rels.len(), 2);
    assert_eq!(rels[0]["id"], 0);
    assert_eq!(rels[0]["physicalLocation"]["region"]["startLine"], 1);
    assert_eq!(rels[0]["physicalLocation"]["region"]["startColumn"], 7);
    assert_eq!(rels[1]["id"], 1);

    // Non-empty text_sources are normalized, deduplicated (last wins), and sorted.
    let sources = vec![
        (PathBuf::from("src\\Z.java"), TextSource::Overlay),
        (PathBuf::from("src/A.java"), TextSource::Disk),
        (PathBuf::from("src/Z.java"), TextSource::Disk),
    ];
    let doc_prov = sarif_document(&diags, "0.9.1-test", &sources);
    let recorded = doc_prov["runs"][0]["properties"]["textSources"]
        .as_array()
        .expect("textSources");
    assert_eq!(
        recorded,
        &vec![
            json!({ "file": "src/A.java", "text_source": "disk" }),
            json!({ "file": "src/Z.java", "text_source": "disk" }),
        ]
    );
}

#[test]
fn gitlab_provenance_omits_text_source_on_unmatched_file_and_pins_compilation_line() {
    let source = "line1\nline2\nline3\n";
    let mut comp_diag = fd(
        "src/A.java",
        source,
        Language::Java,
        (12, 17),
        DiagnosticKind::WarningsWithWerror,
        Severity::Error,
    );
    comp_diag.module = Some(":app".to_owned());

    let other_diag = fd(
        "src/Other.java",
        "class Other {}\n",
        Language::Java,
        (6, 11),
        DiagnosticKind::UnusedImport,
        Severity::Warning,
    );

    // Compilation diagnostic line is pinned to 1 even when range starts on line 3.
    let plain_items: Vec<Value> =
        serde_json::from_str(&format_gitlab(&[comp_diag])).expect("gitlab json");
    assert_eq!(plain_items.len(), 1);
    assert_eq!(plain_items[0]["location"]["lines"]["begin"], 1);

    // With text_sources containing only src/A.java, Other.java gets no `text_source`
    // field while provenance records are still appended.
    let rendered = render_check_in_project(
        OutputFormat::Gitlab,
        &[other_diag],
        false,
        "0.0.1",
        &[],
        &[
            (PathBuf::from("src/A.java"), TextSource::Disk),
            (PathBuf::from("src/B.java"), TextSource::Overlay),
        ],
        None,
    );
    let items: Vec<Value> = serde_json::from_str(&rendered).expect("gitlab with sources");
    assert_eq!(items.len(), 3);
    assert!(items[0].get("text_source").is_none());
    assert_eq!(items[1]["location"]["path"], "src/A.java");
    assert_eq!(items[1]["text_source"], "disk");
    assert_eq!(items[2]["location"]["path"], "src/B.java");
    assert_eq!(items[2]["text_source"], "overlay");
}

#[test]
fn baseline_suppression_handles_empty_mismatches_backslashes_and_labels() {
    let root = Path::new("/proj");
    let mut empty_diags: Vec<FileDiagnostic> = Vec::new();
    let empty_baseline = vlie_workspace::Baseline::new(root, root);
    suppress_baseline(&mut empty_diags, &empty_baseline).expect("suppress empty");
    assert!(empty_diags.is_empty());

    let mut d_labeled = fd(
        "src\\A.java",
        "class A {}\n",
        Language::Java,
        (0, 5),
        DiagnosticKind::UnusedImport,
        Severity::Warning,
    );
    d_labeled.compilations = vec!["main".to_owned()];
    d_labeled.partial = true;
    let labelled_msg = vlied_output::output::labelled_message(&d_labeled);
    assert!(labelled_msg.contains("[only in main]"));
    assert!(labelled_msg.contains("[partial analysis]"));

    let d_kept = fd(
        "src/Keep.java",
        "class Keep {}\n",
        Language::Java,
        (0, 5),
        DiagnosticKind::UnresolvedName,
        Severity::Error,
    );

    let mut baseline = vlie_workspace::Baseline::new(root, root);
    baseline.record(
        Path::new("src/A.java"),
        d_labeled.diagnostic.code().to_owned(),
        &labelled_msg,
    );

    let mut diags = vec![d_labeled, d_kept];
    suppress_baseline(&mut diags, &baseline).expect("suppress baseline");
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].path, PathBuf::from("src/Keep.java"));
}

#[test]
fn fix_lines_and_shell_quote_cover_empty_leading_dash_and_overflow_boundaries() {
    assert_eq!(MAX_TEXT_FIX_LINES, 3);
    assert_eq!(shell_quote(""), "''");
    assert_eq!(shell_quote("simple-id_1.0"), "simple-id_1.0");
    assert_eq!(shell_quote("a'b"), "'a'\\''b'");

    // Empty fixes writes nothing.
    let mut out = String::new();
    write_text_fix_lines(&mut out, Path::new("src/A.java"), 1, 1, &[], None);
    assert!(out.is_empty());

    // Path `-` gets `./-`, empty fix id gets `''`, and absolute project_dir is NOT prefixed.
    let fixes = vec![
        json!({ "id": "" }),
        json!({ "id": "fix-1" }),
        json!({ "id": "fix-2" }),
        json!({ "id": "fix-3" }),
        json!({ "id": "fix-4" }),
        json!({ "id": "fix-5" }),
    ];
    write_text_fix_lines(
        &mut out,
        Path::new("-"),
        2,
        3,
        &fixes,
        Some(Path::new("/abs/proj")),
    );
    assert!(
        out.contains("vlie fix --project-dir /abs/proj ./-:2:3 --fix ''"),
        "{out}"
    );
    assert!(
        out.contains("(3 more code actions: --format json lists them)\n"),
        "{out}"
    );

    // Relative project_dir starting with `-` gets `./` prefix.
    let mut rel_out = String::new();
    write_text_fix_lines(
        &mut rel_out,
        Path::new("A.java"),
        1,
        1,
        &[json!({ "id": "a" })],
        Some(Path::new("-weird")),
    );
    assert!(
        rel_out.contains("vlie fix --project-dir ./-weird A.java:1:1 --fix a"),
        "{rel_out}"
    );
}

#[test]
fn limit_formatting_result_limit_and_report_order_cover_all_formats_and_ties() {
    // Omitted pluralization across all (diagnostics, files) combinations.
    assert_eq!(
        Omitted {
            diagnostics: 1,
            files: 1
        }
        .to_string(),
        "vlie: 1 more diagnostic in 1 file not shown; pass --limit 0 or narrow the paths"
    );
    assert_eq!(
        Omitted {
            diagnostics: 2,
            files: 1
        }
        .to_string(),
        "vlie: 2 more diagnostics in 1 file not shown; pass --limit 0 or narrow the paths"
    );
    assert_eq!(
        Omitted {
            diagnostics: 3,
            files: 2
        }
        .to_string(),
        "vlie: 3 more diagnostics in 2 files not shown; pass --limit 0 or narrow the paths"
    );

    // `result_limit` across every OutputFormat.
    for format in [
        OutputFormat::Text,
        OutputFormat::Compact,
        OutputFormat::Agent,
        OutputFormat::Json,
    ] {
        assert_eq!(result_limit(None, format).map(|n| n.get()), Some(50));
        assert_eq!(result_limit(Some(0), format), None);
        assert_eq!(result_limit(Some(7), format).map(|n| n.get()), Some(7));
    }
    for format in [
        OutputFormat::Sarif,
        OutputFormat::Github,
        OutputFormat::Gitlab,
    ] {
        assert_eq!(result_limit(None, format), None);
        assert_eq!(result_limit(Some(0), format), None);
        assert_eq!(result_limit(Some(7), format).map(|n| n.get()), Some(7));
    }

    // `report_order` tie-breaks by labelled_message (partial) and module.
    let mut a = fd(
        "src/A.java",
        "class A {}",
        Language::Java,
        (0, 5),
        DiagnosticKind::UnusedImport,
        Severity::Warning,
    );
    let mut b = a.clone();
    b.partial = true;
    assert!(report_order(&a, &b).is_lt());

    a.module = Some(":a".to_owned());
    let mut c = a.clone();
    c.module = Some(":b".to_owned());
    assert!(report_order(&a, &c).is_lt());
}

#[test]
fn path_translation_handles_json_values_skipped_keys_and_delimiters() {
    // Empty PathTranslator and empty PathMap pass values through unchanged.
    assert!(PathTranslator::default().is_empty());
    let empty_map = PathMap::default();
    let mut untouched = json!({ "file": "/daemon/src/A.java" });
    translate_json(&mut untouched, &empty_map);
    assert_eq!(untouched["file"], "/daemon/src/A.java");

    // Non-empty PathMap translates URIs & paths while skipping `new_text` and `insertText`.
    let daemon_dir = tempfile::tempdir().expect("tempdir");
    let daemon_root = vlie_vfs::Vfs::canonical_path(daemon_dir.path());
    let daemon_str = vlie_core::logical_path(&daemon_root);
    let map = PathMap::new(&[format!("/client/proj:{daemon_str}")]).expect("valid PathMap");
    let translator = PathTranslator::from_map(&map);
    assert!(!translator.is_empty());

    let mut payload = json!({
        "file": format!("{daemon_str}/src/A.java"),
        "uri": format!("file://{daemon_str}/src/A.java"),
        "new_text": format!("{daemon_str}/must/stay"),
        "insertText": format!("{daemon_str}/also/stays"),
        "nested": [format!("{daemon_str}/src/B.java")],
        "relative": "src/A.java"
    });
    translate_json(&mut payload, &map);
    assert_eq!(payload["file"], "/client/proj/src/A.java");
    assert_eq!(payload["uri"], "file:///client/proj/src/A.java");
    assert_eq!(payload["new_text"], format!("{daemon_str}/must/stay"));
    assert_eq!(payload["insertText"], format!("{daemon_str}/also/stays"));
    assert_eq!(payload["nested"][0], "/client/proj/src/B.java");
    assert_eq!(payload["relative"], "src/A.java");

    // Single-line JSON string literal starting with `"`.
    let json_str = format!("\"{daemon_str}/src/A.java\"\n");
    assert_eq!(translate(&json_str, &map), "\"/client/proj/src/A.java\"\n");

    // Multi-line JSON array translates and stays valid JSON.
    let multi_arr =
        format!("[\n  \"{daemon_str}/src/A.java\",\n  \"{daemon_str}/src/B.java\"\n]\n");
    let translated_arr = translate(&multi_arr, &map);
    let parsed: Value = serde_json::from_str(&translated_arr).expect("valid JSON array");
    assert_eq!(
        parsed,
        json!(["/client/proj/src/A.java", "/client/proj/src/B.java"])
    );

    // Multi-line JSON followed by non-whitespace on closing line falls back to text translation.
    let trailing = format!("{{\n  \"file\": \"{daemon_str}/src/A.java\"\n}} trailing\n");
    let translated_trailing = translate(&trailing, &map);
    assert!(translated_trailing.contains("/client/proj/src/A.java"));
    assert!(translated_trailing.contains("trailing"));

    // Arbitrary daemon root spelling via `from_spellings` rewrites its prefix cleanly.
    let custom = PathTranslator::from_spellings([("relative/path", "/client")]);
    assert_eq!(custom.text("relative/path/A.java"), "/client/A.java");

    // Foreign-path boundaries: brackets, parentheses, braces, escapes (\r, \t), malformed CSI.
    let win_tr = PathTranslator::from_spellings([(r"C:\daemon\proj", "/client/proj")]);
    assert_eq!(
        win_tr.text(r"at (C:\daemon\proj\src\A.java) [C:\daemon\proj\B.java]"),
        "at (/client/proj/src/A.java) [/client/proj/B.java]"
    );
    assert_eq!(
        win_tr.text("a\\t/client\\r\x1b[31"),
        "a\\t/client\\r\x1b[31"
    );
    assert_eq!(
        win_tr.text("prefix C:\\daemon\\proj\\A.java\x1b[0m end"),
        "prefix /client/proj/A.java\x1b[0m end"
    );
}

#[test]
fn output_helpers_cover_utf16_render_check_skipped_extensions_watch_and_write_error() {
    // `line_col_utf16`: surrogate pair `😀` (4 UTF-8 bytes, 2 UTF-16 code units) + CRLF.
    let text = "a😀b\r\nc";
    let index = LineIndex::new(text);
    assert_eq!(line_col_utf16(&index, text, 0), (0, 0));
    assert_eq!(line_col_utf16(&index, text, 1), (0, 1));
    assert_eq!(line_col_utf16(&index, text, 5), (0, 3)); // after 4-byte emoji = 2 UTF-16 units
    assert_eq!(line_col_utf16(&index, text, 8), (1, 0)); // 'c' after CRLF
    assert_eq!(line_col_utf16(&index, text, text.len() as u32), (1, 1)); // exact EOF

    // `path_to_json_string` normalizes backslashes.
    assert_eq!(path_to_json_string(Path::new(r"a\b\C.java")), "a/b/C.java");
    assert_eq!(path_to_json_string(Path::new("<stdin>")), "<stdin>");
    assert_eq!(path_to_json_string(Path::new("")), "");

    let diag = fd(
        "src/A.java",
        "class A {}\n",
        Language::Java,
        (0, 5),
        DiagnosticKind::UnusedImport,
        Severity::Warning,
    );
    let skipped = vec![PathBuf::from("ext/bad.star")];

    // `render_with_skipped_extensions`: non-Json omits skipped notice; Json with empty omits too.
    let text_skipped = render_with_skipped_extensions(
        OutputFormat::Text,
        std::slice::from_ref(&diag),
        false,
        "0.1",
        &skipped,
    );
    assert!(!text_skipped.contains("skipped_extensions"));
    let json_empty_skipped = render_with_skipped_extensions(
        OutputFormat::Json,
        std::slice::from_ref(&diag),
        false,
        "0.1",
        &[],
    );
    assert!(!json_empty_skipped.contains("skipped_extensions"));

    // `render_check_in_project`: Json with BOTH skipped extensions AND text_sources.
    let json_combined = render_check_in_project(
        OutputFormat::Json,
        std::slice::from_ref(&diag),
        false,
        "0.1",
        &skipped,
        &[(PathBuf::from("src/Other.java"), TextSource::Disk)],
        Some(Path::new("/proj")),
    );
    let lines: Vec<Value> = json_combined
        .lines()
        .map(|l| serde_json::from_str(l).expect("valid json line"))
        .collect();
    assert_eq!(lines.len(), 3);
    assert!(lines[0].get("text_source").is_none());
    assert!(lines[1].get("skipped_extensions").is_some());
    assert_eq!(lines[2]["file"], "src/Other.java");
    assert_eq!(lines[2]["text_source"], "disk");

    // `render_check_in_project`: Text with project_dir + text_sources appends provenance note.
    let mut fix_diag = diag.clone();
    fix_diag.fixes = vec![json!({ "id": "remove-import" })];
    let text_proj = render_check_in_project(
        OutputFormat::Text,
        &[fix_diag],
        false,
        "0.1",
        &[],
        &[(PathBuf::from("src/A.java"), TextSource::Disk)],
        Some(Path::new("/proj")),
    );
    assert!(text_proj.contains("--project-dir /proj"), "{text_proj}");
    assert!(
        text_proj.contains("src/A.java: text_source=disk"),
        "{text_proj}"
    );

    // `render_watch_check`: to_stdout=true with non-document formats delegates to render_check.
    for format in [
        OutputFormat::Text,
        OutputFormat::Compact,
        OutputFormat::Json,
        OutputFormat::Agent,
        OutputFormat::Github,
    ] {
        let watched =
            render_watch_check(format, true, false, std::slice::from_ref(&diag), &[], &[]);
        assert!(!watched.is_empty(), "format={format:?}");
    }

    // `write_report` returns Err when target parent directory does not exist.
    let dir = tempfile::tempdir().expect("tempdir");
    let bad_path = dir.path().join("no_such_dir/report.json");
    assert!(write_report(&bad_path, "{}").is_err());

    // `streams::report` never panics.
    report(format_args!("diagnostic status line"));
}

#[test]
fn agent_covers_kotlin_script_module_info_scopes_code_actions_and_empty_source() {
    // `parse_root` supports KotlinScript, module-info.java, and rejects Unknown.
    assert!(parse_root("build.gradle.kts", "val x = 1\n", Language::KotlinScript).is_some());
    assert!(parse_root("module-info.java", "module m {}\n", Language::Java).is_some());
    assert!(parse_root("Main.groovy", "class Main {}", Language::Unknown).is_none());

    // Java interface scope + codeActions populated.
    let iface_src = "interface Greeter {\n    void hi();\n}\n";
    let hi_offset = iface_src.find("hi").unwrap() as u32;
    let mut d_iface = fd(
        "Greeter.java",
        iface_src,
        Language::Java,
        (hi_offset, hi_offset + 2),
        DiagnosticKind::UnresolvedName,
        Severity::Error,
    );
    d_iface.fixes = vec![json!({ "id": "quick-fix", "title": "Fix it" })];

    // Named Kotlin object scope.
    let obj_src = "object Singleton {\n    val x = missing\n}\n";
    let miss_offset = obj_src.find("missing").unwrap() as u32;
    let d_obj = fd(
        "Singleton.kt",
        obj_src,
        Language::Kotlin,
        (miss_offset, miss_offset + 7),
        DiagnosticKind::UnresolvedName,
        Severity::Error,
    );

    // Top-level diagnostic outside any enclosing declaration + empty source edge case.
    let d_top = fd(
        "Top.java",
        "package p;\n",
        Language::Java,
        (0, 7),
        DiagnosticKind::UnusedImport,
        Severity::Warning,
    );
    let d_empty = FileDiagnostic {
        path: PathBuf::from("Empty.java"),
        source: Arc::from(""),
        language: Language::Java,
        severity: Severity::Information,
        lint: DiagnosticKind::ProjectModelStale.javac_lint(),
        related: Vec::new(),
        fixes: Vec::new(),
        compilations: Vec::new(),
        partial: false,
        module: None,
        diagnostic: Diagnostic::at_point(DiagnosticKind::ProjectModelStale, 0.into()),
    };

    // Same shared text parsed once as module-info.java and once as A.java.
    let shared: Arc<str> = Arc::from("module m {}\n");
    let mut d_mod = fd(
        "module-info.java",
        "",
        Language::Java,
        (0, 6),
        DiagnosticKind::UnusedImport,
        Severity::Warning,
    );
    d_mod.source = Arc::clone(&shared);
    let mut d_plain = fd(
        "A.java",
        "",
        Language::Java,
        (0, 6),
        DiagnosticKind::UnusedImport,
        Severity::Warning,
    );
    d_plain.source = Arc::clone(&shared);

    let out = format_agent(&[d_iface, d_obj, d_top, d_empty, d_mod, d_plain]);
    let objs: Vec<Value> = out
        .lines()
        .map(|l| serde_json::from_str(l).expect("valid agent NDJSON"))
        .collect();
    assert_eq!(objs.len(), 6);

    let iface_obj = objs.iter().find(|o| o["file"] == "Greeter.java").unwrap();
    assert_eq!(iface_obj["enclosing_scope"]["kind"], "METHOD_DECL");
    assert_eq!(iface_obj["codeActions"].as_array().unwrap().len(), 1);

    let kt_obj = objs.iter().find(|o| o["file"] == "Singleton.kt").unwrap();
    assert!(kt_obj["enclosing_scope"].is_object());

    let top_obj = objs.iter().find(|o| o["file"] == "Top.java").unwrap();
    assert!(top_obj["enclosing_scope"].is_null());

    let empty_obj = objs.iter().find(|o| o["file"] == "Empty.java").unwrap();
    assert!(empty_obj["partial_ast"].is_object() || empty_obj["partial_ast"].is_null());

    // Mixed context + related locations: a syntax-error file with a related
    // location emits `enclosing_scope`, `partial_ast`, and `recovery` in agent
    // output and `relatedInformation` in JSON output.
    let broken_src = "class Broken { @@@ }\n";
    let parsed_broken =
        vlie_parse_queries::parse_java(broken_src, vlie_parse_queries::ParseMode::Full);
    let err_diag = parsed_broken.errors().first().expect("parse error").clone();
    let err_range = (err_diag.range.start().into(), err_diag.range.end().into());
    let mut d_mixed = fd(
        "Broken.java",
        broken_src,
        Language::Java,
        err_range,
        err_diag.kind,
        Severity::Error,
    );
    d_mixed.diagnostic = err_diag;
    let other_src = "class Other {\n    int x;\n}\n";
    let other_off = other_src.find("int x").unwrap() as u32;
    d_mixed.related.push(vlied_output::RelatedLocation {
        path: PathBuf::from("Other.java"),
        source: Arc::from(other_src),
        range: TextRange::new(other_off.into(), (other_off + 5).into()),
        message: "declared here".to_owned(),
    });
    let mixed_out = format_agent(&[d_mixed.clone()]);
    let mixed_obj: Value = serde_json::from_str(mixed_out.trim()).expect("valid mixed agent JSON");
    assert_eq!(mixed_obj["file"], "Broken.java");
    assert_eq!(mixed_obj["enclosing_scope"]["kind"], "CLASS_DECL");
    assert!(mixed_obj["partial_ast"].is_object(), "{mixed_obj}");
    assert!(mixed_obj["recovery"].is_object(), "{mixed_obj}");
    let json_out = vlied_output::output::format_json(&[d_mixed]);
    let json_obj: Value = serde_json::from_str(json_out.trim()).expect("valid mixed JSON");
    let related = json_obj["relatedInformation"]
        .as_array()
        .expect("relatedInformation array");
    assert_eq!(related.len(), 1);
    assert_eq!(related[0]["file"], "Other.java");
    assert_eq!(related[0]["message"], "declared here");
}
