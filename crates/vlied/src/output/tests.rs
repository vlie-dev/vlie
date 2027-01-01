// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie_common::{Diagnostic, DiagnosticKind, Severity};

use super::*;

mod ci_formats;

fn diag_with_severity(
    path: &str,
    source: &str,
    kind: DiagnosticKind,
    range: (u32, u32),
    severity: Severity,
) -> FileDiagnostic {
    FileDiagnostic {
        fixes: Vec::new(),
        path: PathBuf::from(path),
        source: Arc::from(source),
        language: vlie_common::Language::Java,
        severity,
        lint: kind.javac_lint(),
        related: Vec::new(),
        compilations: Vec::new(),
        partial: false,
        module: None,
        diagnostic: Diagnostic::new(kind, rowan::TextRange::new(range.0.into(), range.1.into())),
    }
}

fn diag(path: &str, source: &str, kind: DiagnosticKind, range: (u32, u32)) -> FileDiagnostic {
    diag_with_severity(path, source, kind, range, kind.default_severity())
}

fn compilation_diag(path: &str, module: &str, kind: DiagnosticKind) -> FileDiagnostic {
    FileDiagnostic {
        fixes: Vec::new(),
        path: PathBuf::from(path),
        source: Arc::from(""),
        language: vlie_common::Language::Java,
        severity: kind.default_severity(),
        lint: kind.javac_lint(),
        related: Vec::new(),
        compilations: Vec::new(),
        partial: false,
        module: Some(module.to_string()),
        diagnostic: Diagnostic::of_compilation(kind, []),
    }
}

fn sorted_keys(value: &serde_json::Value) -> Vec<String> {
    let mut keys: Vec<String> = value
        .as_object()
        .expect("expected JSON object")
        .keys()
        .cloned()
        .collect();
    keys.sort();
    keys
}

#[test]
fn text_format_reports_one_indexed_line_and_col() {
    let d = diag(
        "src/Foo.java",
        "class Foo {\n  bad\n}\n",
        DiagnosticKind::DuplicateClass,
        (14, 17),
    );
    let out = format_text(std::slice::from_ref(&d), false);
    assert_eq!(
        out,
        "src/Foo.java:2:3: error[J05001]: Duplicate class. A public type must be the only top-level type with that name; rename the type or move it to its own file.\n"
    );
    assert_eq!(text_of_json(&json_objects(&[d])[0]), out.trim_end());
}

/// REQ-3214: `compact` prints one 1-indexed line with no ANSI sequences as
/// `file:startLine:startCol:endLine:endCol: severity: code: message`.
#[test]
fn compact_format_emits_one_indexed_eight_field_lines_with_no_ansi() {
    let source = "class Foo {\n  bad\n}\n";
    let d = diag(
        "src\\Foo.java",
        source,
        DiagnosticKind::DuplicateClass,
        (14, 17),
    );
    let out = format_compact(std::slice::from_ref(&d));
    assert!(!out.contains('\x1b'), "compact must contain no ANSI: {out}");
    assert_eq!(
        out,
        "src/Foo.java:2:3:2:6: error: J05001: Duplicate class. A public type must be the only top-level type with that name; rename the type or move it to its own file.\n"
    );
}

/// REQ-3214, REQ-9996: compilation-level diagnostics in `compact` preserve the
/// 8-field line shape and append `[module <name>]`.
#[test]
fn compact_format_preserves_shape_for_compilation_diagnostics() {
    let mut d = diag("pom.xml", "", DiagnosticKind::WarningsWithWerror, (0, 1));
    d.diagnostic = Diagnostic::of_compilation(DiagnosticKind::WarningsWithWerror, []);
    d.module = Some(":app".to_string());
    let out = format_compact(std::slice::from_ref(&d));
    assert!(!out.contains('\x1b'));
    assert!(
        out.starts_with("pom.xml:1:1:1:1: error: J33002: ") && out.ends_with(" [module :app]\n"),
        "{out}"
    );
}

/// REQ-9996: a compilation-level diagnostic prints against its module's
/// descriptor with no line, and its JSON names the module.
#[test]
fn a_compilation_diagnostic_prints_its_module_and_no_line() {
    let mut d = diag("pom.xml", "", DiagnosticKind::WarningsWithWerror, (0, 1));
    d.diagnostic = Diagnostic::of_compilation(DiagnosticKind::WarningsWithWerror, []);
    d.module = Some(":app".to_string());
    let text = format_text(std::slice::from_ref(&d), false);
    assert!(
        text.starts_with("pom.xml: error[J33002]: ") && text.ends_with(" [module :app]\n"),
        "{text}"
    );
    let object = &json_objects(std::slice::from_ref(&d))[0];
    assert_eq!(text_of_json(object), text.trim_end());
    let json: serde_json::Value =
        serde_json::from_str(format_json(std::slice::from_ref(&d)).trim()).unwrap();
    assert_eq!(json["module"], ":app");
    assert_eq!(json["range"]["start"]["line"], 0);
}

/// REQ-3424: `json` spells the third level `"information"`, the Language
/// Server Protocol's word, which `.vlie.toml` and `--min-severity` accept.
#[test]
fn json_format_spells_information_severity_as_information() {
    let d = diag_with_severity(
        "src/Foo.java",
        "class Foo {\n  bad\n}\n",
        DiagnosticKind::UnresolvedName,
        (14, 17),
        Severity::Information,
    );
    let out = format_json(std::slice::from_ref(&d));
    let value: serde_json::Value =
        serde_json::from_str(out.lines().next().unwrap()).expect("valid JSON");
    assert_eq!(value["severity"], "information");
}

/// The four severities spell the same word everywhere `compact`, `json`,
/// and `agent` report severity — `error`, `warning`, `information`, `hint`.
#[test]
fn severity_plain_label_covers_every_severity() {
    assert_eq!(severity_plain_label(Severity::Error), "error");
    assert_eq!(severity_plain_label(Severity::Warning), "warning");
    assert_eq!(severity_plain_label(Severity::Information), "information");
    assert_eq!(severity_plain_label(Severity::Hint), "hint");
}

#[test]
fn json_format_emits_one_valid_object_per_line_with_zero_indexed_range() {
    let d = diag(
        "src/Foo.java",
        "class Foo {\n  bad\n}\n",
        DiagnosticKind::UnresolvedName,
        (14, 17),
    );
    let out = format_json(std::slice::from_ref(&d));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 1);
    let value: serde_json::Value = serde_json::from_str(lines[0]).expect("valid JSON");
    assert_eq!(value["file"], "src/Foo.java");
    assert_eq!(value["range"]["start"]["line"], 1);
    assert_eq!(value["range"]["start"]["character"], 2);
    assert_eq!(value["severity"], "error");
    assert_eq!(value["code"], "J06004");
    assert_eq!(value["rule"], serde_json::Value::Null);
    assert_eq!(value["fixes"], serde_json::json!([]));
    assert_eq!(value["tags"], serde_json::json!([]));
}

#[test]
fn text_of_json_handles_the_full_unsigned_position_range() {
    let object = serde_json::json!({
        "file": "A.java",
        "severity": "error",
        "code": "J06004",
        "message": "unresolved name",
        "range": {"start": {"line": u64::MAX, "character": 0}},
    });
    assert_eq!(
        text_of_json(&object),
        "A.java:18446744073709551616:1: error[J06004]: unresolved name"
    );
    assert_eq!(text_of_json(&serde_json::Value::Null), ":1:1: []: ");
}

/// REQ-3212: pins the exact field set of `json` NDJSON objects so any
/// accidental breaking schema change fails CI.
#[test]
fn json_schema_keys_are_pinned() {
    let source = "class Foo {\n  bad\n}\n";
    let base = diag(
        "src/Foo.java",
        source,
        DiagnosticKind::UnresolvedName,
        (14, 17),
    );
    let base_val: serde_json::Value =
        serde_json::from_str(format_json(std::slice::from_ref(&base)).trim()).unwrap();
    assert_eq!(
        sorted_keys(&base_val),
        [
            "code",
            "file",
            "fixes",
            "message",
            "range",
            "relatedInformation",
            "rule",
            "severity",
            "tags",
        ]
    );
    assert_eq!(sorted_keys(&base_val["range"]), ["end", "start"]);
    assert_eq!(
        sorted_keys(&base_val["range"]["start"]),
        ["character", "line"]
    );
    assert_eq!(
        sorted_keys(&base_val["range"]["end"]),
        ["character", "line"]
    );

    let mut full = diag(
        "src/Foo.java",
        source,
        DiagnosticKind::UnresolvedName,
        (14, 17),
    );
    full.diagnostic = full.diagnostic.with_reported_at(16.into());
    full.module = Some(":app".to_string());
    full.related.push(crate::RelatedLocation {
        path: PathBuf::from("src/Other.java"),
        source: Arc::from("class Other {}\n"),
        range: rowan::TextRange::new(6.into(), 11.into()),
        message: "first declared here".to_string(),
    });
    let full_val: serde_json::Value =
        serde_json::from_str(format_json(std::slice::from_ref(&full)).trim()).unwrap();
    assert_eq!(
        sorted_keys(&full_val),
        [
            "code",
            "file",
            "fixes",
            "message",
            "module",
            "range",
            "relatedInformation",
            "reportedAt",
            "rule",
            "severity",
            "tags",
        ]
    );
    assert_eq!(sorted_keys(&full_val["reportedAt"]), ["character", "line"]);
    assert_eq!(
        sorted_keys(&full_val["relatedInformation"][0]),
        ["file", "message", "range"]
    );
}

/// REQ-3228: pins the exact field sets of SARIF 2.1.0 output so any accidental
/// schema change fails CI.
#[test]
fn sarif_schema_keys_are_pinned() {
    let source = "class Foo {\n  bad\n}\n";
    let mut d = diag(
        "src/Foo.java",
        source,
        DiagnosticKind::UnresolvedName,
        (14, 17),
    );
    d.related.push(crate::RelatedLocation {
        path: PathBuf::from("src/Other.java"),
        source: Arc::from("class Other {}\n"),
        range: rowan::TextRange::new(6.into(), 11.into()),
        message: "first declared here".to_string(),
    });
    let doc: serde_json::Value =
        serde_json::from_str(&format_sarif(std::slice::from_ref(&d), "0.0.1-test")).unwrap();

    assert_eq!(sorted_keys(&doc), ["$schema", "runs", "version"]);
    assert_eq!(sorted_keys(&doc["runs"][0]), ["results", "tool"]);
    assert_eq!(sorted_keys(&doc["runs"][0]["tool"]), ["driver"]);
    assert_eq!(
        sorted_keys(&doc["runs"][0]["tool"]["driver"]),
        ["name", "rules", "version"]
    );
    assert_eq!(
        sorted_keys(&doc["runs"][0]["tool"]["driver"]["rules"][0]),
        [
            "defaultConfiguration",
            "helpUri",
            "id",
            "name",
            "shortDescription",
        ]
    );
    let result = &doc["runs"][0]["results"][0];
    assert_eq!(
        sorted_keys(result),
        [
            "level",
            "locations",
            "message",
            "partialFingerprints",
            "properties",
            "relatedLocations",
            "ruleId",
        ]
    );
    assert_eq!(sorted_keys(&result["partialFingerprints"]), ["vlie/v1"]);
    assert_eq!(sorted_keys(&result["properties"]), ["tags"]);
    assert_eq!(sorted_keys(&result["locations"][0]), ["physicalLocation"]);
    assert_eq!(
        sorted_keys(&result["locations"][0]["physicalLocation"]),
        ["artifactLocation", "region"]
    );
    assert_eq!(
        sorted_keys(&result["locations"][0]["physicalLocation"]["region"]),
        ["endColumn", "endLine", "startColumn", "startLine"]
    );
    assert_eq!(
        sorted_keys(&result["relatedLocations"][0]),
        ["id", "message", "physicalLocation"]
    );
}

/// REQ-3421: `json` and `sarif` carry the Unnecessary tag, so an editor
/// or a code-scanning view can fade the code.
#[test]
fn json_and_sarif_carry_the_unnecessary_tag() {
    let d = diag(
        "src/Foo.java",
        "class Foo {\n  bad\n}\n",
        DiagnosticKind::UnreachableStatement,
        (14, 17),
    );
    let json: serde_json::Value =
        serde_json::from_str(format_json(std::slice::from_ref(&d)).trim()).expect("valid JSON");
    assert_eq!(json["tags"], serde_json::json!(["unnecessary"]));
    let sarif: serde_json::Value =
        serde_json::from_str(&format_sarif(std::slice::from_ref(&d), "0.0.0"))
            .expect("valid SARIF");
    assert_eq!(
        sarif["runs"][0]["results"][0]["properties"]["tags"],
        serde_json::json!(["unnecessary"])
    );
}

#[test]
fn sarif_format_produces_valid_json_with_expected_shape() {
    let d1 = diag(
        "src/Foo.java",
        "class Foo {\n  bad\n}\n",
        DiagnosticKind::UnresolvedName,
        (14, 17),
    );
    let d2 = diag(
        "src/Bar.java",
        "class Bar {\n  bad\n}\n",
        DiagnosticKind::UnresolvedName,
        (14, 17),
    );
    let out = format_sarif(&[d1, d2], "0.0.1-test");
    let value: serde_json::Value = serde_json::from_str(&out).expect("valid JSON");
    assert_eq!(value["version"], "2.1.0");
    let rules = value["runs"][0]["tool"]["driver"]["rules"]
        .as_array()
        .unwrap();
    // Two diagnostics, same code -> deduplicated to one rule entry.
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0]["id"], "J06004");
    let results = value["runs"][0]["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["ruleId"], "J06004");
    assert_eq!(results[0]["level"], "error");
    assert_eq!(
        results[0]["locations"][0]["physicalLocation"]["region"]["startLine"],
        2
    );
}

#[test]
fn sarif_rule_entry_for_j14006_reports_record_instance_field_name() {
    let source = "record R(int x) { final int y = 1; }\n";
    let start = source.find('y').unwrap() as u32;
    let d = diag(
        "recfield/R.java",
        source,
        DiagnosticKind::RecordInstanceField,
        (start, start + 1),
    );
    let out = format_sarif(std::slice::from_ref(&d), "0.0.1-test");
    let value: serde_json::Value = serde_json::from_str(&out).expect("valid JSON");
    let rules = value["runs"][0]["tool"]["driver"]["rules"]
        .as_array()
        .unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0]["id"], "J14006");
    assert_eq!(rules[0]["name"], "RecordInstanceField");
    assert_eq!(rules[0]["shortDescription"]["text"], "RecordInstanceField");
}

/// REQ-3228, REQ-9996: a compilation-level SARIF result names its module, and
/// no result carries the non-standard `resultId`.
#[test]
fn sarif_compilation_result_names_its_module() {
    let d = compilation_diag("pom.xml", ":app", DiagnosticKind::WarningsWithWerror);
    let sarif: serde_json::Value =
        serde_json::from_str(&format_sarif(std::slice::from_ref(&d), "0.0.1-test"))
            .expect("valid SARIF");
    let result = &sarif["runs"][0]["results"][0];
    assert_eq!(result["properties"]["module"], ":app");
    assert!(result.get("resultId").is_none(), "{result}");
    assert!(result["partialFingerprints"]["vlie/v1"].is_string());
}

/// REQ-3216: the SARIF `partialFingerprints["vlie/v1"]` value is computed with xxHash3 over canonical
/// `/`-normalized path bytes, little-endian bounds, and code bytes so it stays
/// identical across Rust releases and operating systems.
#[test]
fn sarif_fingerprint_is_version_and_os_stable() {
    let d_unix = diag(
        "src/Foo.java",
        "class Foo {\n  bad\n}\n",
        DiagnosticKind::UnresolvedName,
        (14, 17),
    );
    let d_windows = diag(
        "src\\Foo.java",
        "class Foo {\n  bad\n}\n",
        DiagnosticKind::UnresolvedName,
        (14, 17),
    );
    let d_other = diag(
        "src/Bar.java",
        "class Bar {\n  bad\n}\n",
        DiagnosticKind::UnresolvedName,
        (14, 17),
    );

    let id_unix = serde_json::from_str::<serde_json::Value>(&format_sarif(
        std::slice::from_ref(&d_unix),
        "0.0.1-test",
    ))
    .unwrap()["runs"][0]["results"][0]["partialFingerprints"]["vlie/v1"]
        .as_str()
        .unwrap()
        .to_owned();
    let id_windows = serde_json::from_str::<serde_json::Value>(&format_sarif(
        std::slice::from_ref(&d_windows),
        "0.0.1-test",
    ))
    .unwrap()["runs"][0]["results"][0]["partialFingerprints"]["vlie/v1"]
        .as_str()
        .unwrap()
        .to_owned();
    let id_other = serde_json::from_str::<serde_json::Value>(&format_sarif(
        std::slice::from_ref(&d_other),
        "0.0.1-test",
    ))
    .unwrap()["runs"][0]["results"][0]["partialFingerprints"]["vlie/v1"]
        .as_str()
        .unwrap()
        .to_owned();

    assert_eq!(id_unix.len(), 16, "expected 16 hex digits: {id_unix}");
    assert!(
        id_unix
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "expected lowercase hex: {id_unix}"
    );
    assert_eq!(
        id_unix, id_windows,
        "Windows and Unix paths must hash to the same fingerprint"
    );
    assert_ne!(id_unix, id_other);

    // Pin the exact xxHash3 digest for ("src/Foo.java", 1, 2, 1, 5, "J06004")
    // as a literal hex string so any accidental hash-framing or crate-version
    // change fails immediately.
    assert_eq!(id_unix, "153e8d044d6ce681");
}

/// REQ-3213, REQ-3214: columns are measured in UTF-16 code units (0-indexed in
/// `json`, 1-indexed in `text`, `compact`, and `sarif`), including across
/// multi-byte BMP characters (`é`) and surrogate-pair emoji (`😀`), as well as
/// `reportedAt` and `relatedInformation`.
#[test]
fn non_ascii_columns_use_utf16_code_units() {
    // Line 0: `String s = "é😀"; bad;`
    // UTF-8 byte offsets:
    //   `String s = "` -> 12 bytes (12 UTF-16 units)
    //   `é`            -> 2 bytes  (1 UTF-16 unit)   => offset 14, utf16 13
    //   `😀`           -> 4 bytes  (2 UTF-16 units)  => offset 18, utf16 15
    //   `"; `          -> 3 bytes  (3 UTF-16 units)  => offset 21, utf16 18
    //   `bad`          -> 3 bytes  (3 UTF-16 units)  => offset 24, utf16 21
    let source = "String s = \"é😀\"; bad;\n";
    let start = source.find("bad").unwrap() as u32;
    let end = start + 3;
    let reported_offset = source.find(';').unwrap() as u32; // after `"` -> byte 19, utf16 16

    let mut d = diag(
        "src/Unicode.java",
        source,
        DiagnosticKind::UnresolvedName,
        (start, end),
    );
    d.diagnostic = d.diagnostic.with_reported_at(reported_offset.into());
    d.related.push(crate::RelatedLocation {
        path: PathBuf::from("src/Unicode.java"),
        source: Arc::from(source),
        range: rowan::TextRange::new(start.into(), end.into()),
        message: "related".to_string(),
    });

    // json: 0-indexed UTF-16 columns (18..21, reportedAt 16)
    let json: serde_json::Value =
        serde_json::from_str(format_json(std::slice::from_ref(&d)).trim()).unwrap();
    assert_eq!(json["range"]["start"]["line"], 0);
    assert_eq!(json["range"]["start"]["character"], 18);
    assert_eq!(json["range"]["end"]["character"], 21);
    assert_eq!(json["reportedAt"]["character"], 16);
    assert_eq!(
        json["relatedInformation"][0]["range"]["start"]["character"],
        18
    );
    assert_eq!(
        json["relatedInformation"][0]["range"]["end"]["character"],
        21
    );

    // compact: 1-indexed UTF-16 columns (1:19:1:22)
    let compact = format_compact(std::slice::from_ref(&d));
    assert!(
        compact.starts_with("src/Unicode.java:1:19:1:22: error: J06004: "),
        "{compact}"
    );

    // text: 1-indexed UTF-16 start column (1:19)
    let text = format_text(std::slice::from_ref(&d), false);
    assert!(
        text.starts_with("src/Unicode.java:1:19: error[J06004]: "),
        "{text}"
    );

    // sarif: 1-indexed UTF-16 columns (19..22)
    let sarif: serde_json::Value =
        serde_json::from_str(&format_sarif(std::slice::from_ref(&d), "0.0.1-test")).unwrap();
    let region = &sarif["runs"][0]["results"][0]["locations"][0]["physicalLocation"]["region"];
    assert_eq!(region["startColumn"], 19);
    assert_eq!(region["endColumn"], 22);
    let rel_region =
        &sarif["runs"][0]["results"][0]["relatedLocations"][0]["physicalLocation"]["region"];
    assert_eq!(rel_region["startColumn"], 19);
    assert_eq!(rel_region["endColumn"], 22);

    // github: 1-indexed UTF-16 columns (col=19,endColumn=22)
    let github = format_github(std::slice::from_ref(&d));
    assert!(
        github.starts_with(
            "::error file=src/Unicode.java,line=1,endLine=1,col=19,endColumn=22,title=J06004::"
        ),
        "{github}"
    );

    // gitlab: 1-indexed start line
    let gitlab: serde_json::Value =
        serde_json::from_str(&format_gitlab(std::slice::from_ref(&d))).unwrap();
    assert_eq!(gitlab[0]["location"]["lines"]["begin"], 1);
}

/// REQ-3217: `<stdin>` is preserved verbatim across all formats.
#[test]
fn stdin_path_is_preserved_across_all_formats() {
    let d = diag(
        "<stdin>",
        "class Foo {\n  bad\n}\n",
        DiagnosticKind::UnresolvedName,
        (14, 17),
    );
    let slice = std::slice::from_ref(&d);

    assert!(format_text(slice, false).starts_with("<stdin>:2:3: "));
    assert!(format_compact(slice).starts_with("<stdin>:2:3:2:6: "));

    let json: serde_json::Value = serde_json::from_str(format_json(slice).trim()).unwrap();
    assert_eq!(json["file"], "<stdin>");

    let sarif: serde_json::Value =
        serde_json::from_str(&format_sarif(slice, "0.0.1-test")).unwrap();
    assert_eq!(
        sarif["runs"][0]["results"][0]["locations"][0]["physicalLocation"]["artifactLocation"]["uri"],
        "<stdin>"
    );

    let agent: serde_json::Value =
        serde_json::from_str(crate::agent::format_agent(slice).trim()).unwrap();
    assert_eq!(agent["file"], "<stdin>");

    assert!(
        format_github(slice)
            .starts_with("::error file=<stdin>,line=2,endLine=2,col=3,endColumn=6,")
    );

    let gitlab: serde_json::Value = serde_json::from_str(&format_gitlab(slice)).unwrap();
    assert_eq!(gitlab[0]["location"]["path"], "<stdin>");
}

/// REQ-3216: two runs over shuffled diagnostics produce byte-identical output
/// in every format (`text`, `compact`, `json`, `sarif`, `agent`).
#[test]
fn all_formats_are_deterministic_regardless_of_input_order() {
    let d1 = diag(
        "src/B.java",
        "class B {\n  bad\n}\n",
        DiagnosticKind::UnresolvedName,
        (13, 16),
    );
    let d2 = diag(
        "src/A.java",
        "class A {\n  bad\n  worse\n}\n",
        DiagnosticKind::DuplicateClass,
        (13, 16),
    );
    let d3 = diag(
        "src/A.java",
        "class A {\n  bad\n  worse\n}\n",
        DiagnosticKind::UnresolvedName,
        (13, 16),
    );
    let d4 = diag(
        "src/A.java",
        "class A {\n  bad\n  worse\n}\n",
        DiagnosticKind::UnresolvedName,
        (19, 24),
    );
    let d5 = diag(
        "src/A.java",
        "class A {\n  bad\n  worse\n}\n",
        DiagnosticKind::UnresolvedName,
        (13, 17),
    );

    let order_a = vec![
        compilation_diag(
            ".vlie/project.json",
            ":b",
            DiagnosticKind::WarningsWithWerror,
        ),
        diag("src/B.java", &d1.source, d1.diagnostic.kind, (13, 16)),
        diag("src/A.java", &d5.source, d5.diagnostic.kind, (13, 17)),
        diag("src/A.java", &d4.source, d4.diagnostic.kind, (19, 24)),
        compilation_diag(
            ".vlie/project.json",
            ":a",
            DiagnosticKind::WarningsWithWerror,
        ),
        diag("src/A.java", &d3.source, d3.diagnostic.kind, (13, 16)),
        diag("src/A.java", &d2.source, d2.diagnostic.kind, (13, 16)),
    ];
    let order_b = vec![
        compilation_diag(
            ".vlie/project.json",
            ":a",
            DiagnosticKind::WarningsWithWerror,
        ),
        d2,
        d3,
        d5,
        d4,
        compilation_diag(
            ".vlie/project.json",
            ":b",
            DiagnosticKind::WarningsWithWerror,
        ),
        d1,
    ];

    for fmt in [
        OutputFormat::Text,
        OutputFormat::Compact,
        OutputFormat::Json,
        OutputFormat::Sarif,
        OutputFormat::Agent,
        OutputFormat::Github,
        OutputFormat::Gitlab,
    ] {
        let out_a = render(fmt, &order_a, false, "0.0.1-test");
        let out_b = render(fmt, &order_b, false, "0.0.1-test");
        assert_eq!(out_a, out_b, "format {fmt:?} must be byte-identical");
        if fmt != OutputFormat::Sarif {
            let pos_a = out_a
                .find(":a")
                .expect("rendered output must mention module :a");
            let pos_b = out_a
                .find(":b")
                .expect("rendered output must mention module :b");
            assert!(
                pos_a < pos_b,
                "format {fmt:?} must sort module :a before :b:\n{out_a}"
            );
        }
    }
}

#[test]
fn formatters_sort_diagnostics_deterministically_by_file_then_position() {
    let earlier = diag(
        "src/B.java",
        "class B {\n  bad\n}\n",
        DiagnosticKind::UnresolvedName,
        (13, 16),
    );
    let later = diag(
        "src/A.java",
        "class A {\n  bad\n}\n",
        DiagnosticKind::UnresolvedName,
        (13, 16),
    );
    // Passed in reverse-of-sorted order; output must come back sorted by file.
    let out = format_json(&[earlier, later]);
    let lines: Vec<&str> = out.lines().collect();
    let first: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
    let second: serde_json::Value = serde_json::from_str(lines[1]).unwrap();
    assert_eq!(first["file"], "src/A.java");
    assert_eq!(second["file"], "src/B.java");
}

#[test]
fn output_format_render_dispatches_to_the_matching_formatter() {
    let d = diag(
        "src/Foo.java",
        "class Foo {\n  bad\n}\n",
        DiagnosticKind::UnresolvedName,
        (14, 17),
    );
    let diagnostics = std::slice::from_ref(&d);

    assert_eq!(
        render(OutputFormat::Text, diagnostics, false, "0.0.1-test"),
        format_text(diagnostics, false)
    );
    assert_eq!(
        render(OutputFormat::Compact, diagnostics, false, "0.0.1-test"),
        format_compact(diagnostics)
    );
    assert_eq!(
        render(OutputFormat::Json, diagnostics, false, "0.0.1-test"),
        format_json(diagnostics)
    );
    assert_eq!(
        render(OutputFormat::Sarif, diagnostics, false, "0.0.1-test"),
        format_sarif(diagnostics, "0.0.1-test")
    );
    assert_eq!(
        render(OutputFormat::Agent, diagnostics, false, "0.0.1-test"),
        crate::agent::format_agent(diagnostics)
    );
    assert_eq!(
        render(OutputFormat::Github, diagnostics, false, "0.0.1-test"),
        format_github(diagnostics)
    );
    assert_eq!(
        render(OutputFormat::Gitlab, diagnostics, false, "0.0.1-test"),
        format_gitlab(diagnostics)
    );
}

#[test]
fn output_format_value_enum_parses_lowercase_names() {
    use clap::ValueEnum;
    assert_eq!(
        OutputFormat::from_str("text", false),
        Ok(OutputFormat::Text)
    );
    assert_eq!(
        OutputFormat::from_str("compact", false),
        Ok(OutputFormat::Compact)
    );
    assert_eq!(
        OutputFormat::from_str("json", false),
        Ok(OutputFormat::Json)
    );
    assert_eq!(
        OutputFormat::from_str("sarif", false),
        Ok(OutputFormat::Sarif)
    );
    assert_eq!(
        OutputFormat::from_str("agent", false),
        Ok(OutputFormat::Agent)
    );
    assert_eq!(
        OutputFormat::from_str("github", false),
        Ok(OutputFormat::Github)
    );
    assert_eq!(
        OutputFormat::from_str("gitlab", false),
        Ok(OutputFormat::Gitlab)
    );
    assert!(OutputFormat::from_str("bogus", false).is_err());
}

#[test]
fn cli_formats_surface_partial_analysis() {
    let source = "class A {}";
    let mut diagnostic = diag("A.java", source, DiagnosticKind::JInternalError, (0, 10));
    diagnostic.partial = true;
    for format in [
        OutputFormat::Text,
        OutputFormat::Compact,
        OutputFormat::Json,
        OutputFormat::Sarif,
        OutputFormat::Agent,
        OutputFormat::Github,
        OutputFormat::Gitlab,
    ] {
        let rendered = render(format, std::slice::from_ref(&diagnostic), false, "0.0.0");
        assert!(rendered.contains("[partial analysis]"), "{rendered}");
        if matches!(format, OutputFormat::Agent) {
            let item: serde_json::Value = serde_json::from_str(&rendered).unwrap();
            assert!(item["partial_ast"].is_null());
        }
    }
}

/// REQ-0767: all output formats carry ordered provenance, including clean files.
#[test]
fn check_provenance_covers_clean_files_in_every_format() {
    use vlie_lsp::session::TextSource;
    let diagnostic = diag(
        "src/A.java",
        "class A {}",
        DiagnosticKind::DuplicateClass,
        (0, 5),
    );
    let sources = [
        (PathBuf::from("src/Z.kt"), TextSource::Disk),
        (PathBuf::from("src/A.java"), TextSource::Overlay),
    ];
    for format in [
        OutputFormat::Text,
        OutputFormat::Compact,
        OutputFormat::Github,
    ] {
        let rendered = render_check(
            format,
            std::slice::from_ref(&diagnostic),
            false,
            "test",
            &[],
            &sources,
        );
        assert!(
            rendered.ends_with("src/A.java: text_source=overlay\nsrc/Z.kt: text_source=disk\n"),
            "{rendered}"
        );
    }
    for format in [OutputFormat::Json, OutputFormat::Agent] {
        let rendered = render_check(
            format,
            std::slice::from_ref(&diagnostic),
            false,
            "test",
            &[],
            &sources,
        );
        let records = rendered
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .collect::<Vec<_>>();
        let last = &records[records.len() - 2..];
        assert_eq!(
            last[0],
            serde_json::json!({"file":"src/A.java","text_source":"overlay"})
        );
        assert_eq!(
            last[1],
            serde_json::json!({"file":"src/Z.kt","text_source":"disk"})
        );
    }
    let rendered = render_check(
        OutputFormat::Sarif,
        std::slice::from_ref(&diagnostic),
        false,
        "test",
        &[],
        &sources,
    );
    assert!(
        rendered.lines().count() > 1,
        "single-pass SARIF stays pretty"
    );
    let log: serde_json::Value = serde_json::from_str(&rendered).unwrap();
    assert_eq!(
        log["runs"][0]["properties"]["textSources"],
        serde_json::json!([
            {"file":"src/A.java","text_source":"overlay"},
            {"file":"src/Z.kt","text_source":"disk"},
        ])
    );
}

/// REQ-9501: SARIF formatting depends on the destination, preserving the
/// same data even when editor provenance is present in a watch batch.
#[test]
fn watch_sarif_framing_preserves_provenance() {
    use vlie_lsp::session::TextSource;
    let sources = [(PathBuf::from("src/A.java"), TextSource::Disk)];
    let mut options = WatchOptions {
        strict: false,
        baseline: None,
        daemon_process: None,
        stale_build_files: &[],
        config_path: None,
        format: OutputFormat::Sarif,
        color: false,
        output_path: None,
        quiet: true,
        jobs: None,
        scope: crate::WatchScope::All,
        synced: false,
        min_severity: None,
        limit: None,
    };
    let stream = render_watch_check(&options, &[], &[], &sources);
    assert_eq!(stream.lines().count(), 1);
    assert!(stream.ends_with('\n'));
    let log: serde_json::Value = serde_json::from_str(&stream).unwrap();
    assert_eq!(log["version"], "2.1.0");
    assert_eq!(log["runs"][0]["results"], serde_json::json!([]));
    assert_eq!(
        log["runs"][0]["properties"]["textSources"],
        serde_json::json!([{"file": "src/A.java", "text_source": "disk"}])
    );

    options.output_path = Some(Path::new("report.sarif"));
    let report = render_watch_check(&options, &[], &[], &sources);
    assert!(report.lines().count() > 1);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&report).unwrap(),
        log
    );
}

/// REQ-9501: a GitLab watch emits one array per line and file reports retain
/// their full pretty-printed array, including diagnostic and clean-file provenance.
#[test]
fn watch_gitlab_framing_preserves_provenance() {
    use vlie_lsp::session::TextSource;
    let diagnostic = diag(
        "src/A.java",
        "class A {}",
        DiagnosticKind::DuplicateClass,
        (0, 5),
    );
    let diagnostics = std::slice::from_ref(&diagnostic);
    let sources = [
        (PathBuf::from("src/Z.kt"), TextSource::Disk),
        (PathBuf::from("src/A.java"), TextSource::Overlay),
    ];
    let mut options = WatchOptions {
        strict: false,
        baseline: None,
        daemon_process: None,
        stale_build_files: &[],
        config_path: None,
        format: OutputFormat::Gitlab,
        color: false,
        output_path: None,
        quiet: true,
        jobs: None,
        scope: crate::WatchScope::All,
        synced: false,
        min_severity: None,
        limit: None,
    };
    let stream = render_watch_check(&options, diagnostics, &[], &sources);
    assert_eq!(stream.lines().count(), 1);
    assert!(stream.ends_with('\n'));
    let items: Vec<serde_json::Value> = serde_json::from_str(&stream).unwrap();
    assert_eq!(items.len(), 3);
    let original: Vec<serde_json::Value> =
        serde_json::from_str(&format_gitlab(diagnostics)).unwrap();
    assert_eq!(items[0]["fingerprint"], original[0]["fingerprint"]);
    assert_eq!(items[0]["location"]["path"], "src/A.java");
    assert_eq!(items[0]["text_source"], "overlay");
    for (item, path, source) in [
        (&items[1], "src/A.java", "overlay"),
        (&items[2], "src/Z.kt", "disk"),
    ] {
        assert_eq!(item["check_name"], "text_source");
        assert_eq!(item["description"], format!("text_source={source}"));
        assert_eq!(item["severity"], "info");
        assert_eq!(item["location"]["path"], path);
        assert_eq!(item["location"]["lines"]["begin"], 1);
        assert_eq!(item["text_source"], source);
        assert_eq!(item["fingerprint"].as_str().unwrap().len(), 16);
    }
    assert_eq!(render_watch_check(&options, &[], &[], &[]), "[]\n");

    options.output_path = Some(Path::new("report.json"));
    let report = render_watch_check(&options, diagnostics, &[], &sources);
    assert!(report.lines().count() > 1);
    assert_eq!(
        serde_json::from_str::<Vec<serde_json::Value>>(&report).unwrap(),
        items
    );
}

/// REQ-0733, REQ-3214: `text` prints at most three shell-safe `fix:` lines per
/// diagnostic followed by an overflow line, single-quotes paths with
/// shell-special characters, and `compact` prints no fix lines.
#[test]
fn text_format_prints_fix_lines_with_overflow_and_shell_quoting_while_compact_omits_them() {
    let source = "class Foo {\n  List x;\n}\n";
    let mut plain = diag(
        "src/Foo.java",
        source,
        DiagnosticKind::UnresolvedTypeRef,
        (14, 18),
    );
    plain.fixes = vec![serde_json::json!({
        "id": "add-import:java.util.List",
        "title": "Import 'java.util.List'",
        "edit": {}
    })];
    let out = format_text(std::slice::from_ref(&plain), false);
    assert!(
        out.contains("\n fix: vlie fix src/Foo.java:2:3 --fix add-import:java.util.List\n"),
        "expected unquoted fix line, got:\n{out}"
    );
    assert!(
        !format_compact(std::slice::from_ref(&plain)).contains("fix:"),
        "compact must omit fix lines"
    );

    let mut spaced = diag(
        "src/my dir/Foo.java",
        source,
        DiagnosticKind::UnresolvedTypeRef,
        (14, 18),
    );
    spaced.fixes = vec![
        serde_json::json!({"id": "add-import:a.List", "title": "Import a.List", "edit": {}}),
        serde_json::json!({"id": "add-import:b.List", "title": "Import b.List", "edit": {}}),
        serde_json::json!({"id": "add-import:c.List", "title": "Import c.List", "edit": {}}),
        serde_json::json!({"id": "add-import:d.List", "title": "Import d.List", "edit": {}}),
        serde_json::json!({"id": "add-import:e.List", "title": "Import e.List", "edit": {}}),
    ];
    let out = format_text(std::slice::from_ref(&spaced), false);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 5, "diagnostic + 3 fixes + overflow:\n{out}");
    assert_eq!(
        lines[1],
        " fix: vlie fix 'src/my dir/Foo.java:2:3' --fix add-import:a.List"
    );
    assert_eq!(
        lines[2],
        " fix: vlie fix 'src/my dir/Foo.java:2:3' --fix add-import:b.List"
    );
    assert_eq!(
        lines[3],
        " fix: vlie fix 'src/my dir/Foo.java:2:3' --fix add-import:c.List"
    );
    assert_eq!(lines[4], " (2 more fixes: --format json lists them)");
    assert!(
        !format_compact(std::slice::from_ref(&spaced)).contains("fix:"),
        "compact must omit fix lines"
    );

    // Singular overflow wording for 4 fixes.
    spaced.fixes.pop();
    let out = format_text(std::slice::from_ref(&spaced), false);
    assert!(
        out.ends_with(" (1 more fix: --format json lists them)\n"),
        "expected singular overflow, got:\n{out}"
    );

    // Single quotes in path and `$` in fix id are escaped for POSIX shells and fish.
    assert_eq!(
        fix_lines::shell_quote("src/a'b/Foo.java:1:1"),
        "'src/a'\\''b/Foo.java:1:1'"
    );
    assert_eq!(
        fix_lines::shell_quote("add-import:pkg.Outer$Inner"),
        "'add-import:pkg.Outer$Inner'"
    );

    // Leading-hyphen relative paths are prefixed with `./` so clap parses them
    // as positional targets, and non-default project directories are preserved.
    let mut hyphen = diag(
        "-weird/Foo.java",
        source,
        DiagnosticKind::UnresolvedTypeRef,
        (14, 18),
    );
    hyphen.fixes = vec![serde_json::json!({
        "id": "add-import:java.util.List",
        "title": "Import 'java.util.List'",
        "edit": {}
    })];
    let out = format_text_in_project(
        std::slice::from_ref(&hyphen),
        false,
        Some(Path::new("../other project")),
    );
    assert!(
        out.contains(
            "\n fix: vlie fix --project-dir '../other project' ./-weird/Foo.java:2:3 --fix add-import:java.util.List\n"
        ),
        "expected --project-dir and ./- prefix, got:\n{out}"
    );
}

#[test]
fn text_format_with_color_emits_ansi_for_all_severities_and_compilation_diagnostics() {
    let source = "class Foo {\n  bad\n}\n";
    let cases = [
        (Severity::Error, "\x1b[1;31merror\x1b[0m"),
        (Severity::Warning, "\x1b[1;33mwarning\x1b[0m"),
        (Severity::Information, "\x1b[1;36minformation\x1b[0m"),
        (Severity::Hint, "\x1b[1;34mhint\x1b[0m"),
    ];
    for (severity, expected_label) in cases {
        let d = diag_with_severity(
            "src/Foo.java",
            source,
            DiagnosticKind::UnresolvedName,
            (14, 17),
            severity,
        );
        let out = format_text(std::slice::from_ref(&d), true);
        assert!(
            out.starts_with(&format!(
                "src/Foo.java:2:3: {expected_label}[\x1b[1mJ06004\x1b[0m]: "
            )),
            "severity {severity:?}: {out:?}"
        );
    }
    let comp = compilation_diag("pom.xml", ":app", DiagnosticKind::WarningsWithWerror);
    let comp_out = format_text(std::slice::from_ref(&comp), true);
    assert!(
        comp_out.starts_with("pom.xml: \x1b[1;31merror\x1b[0m[\x1b[1mJ33002\x1b[0m]: ")
            && comp_out.ends_with(" [module :app]\n"),
        "{comp_out:?}"
    );
}

#[test]
fn empty_diagnostics_render_cleanly_across_all_formats() {
    assert_eq!(render(OutputFormat::Text, &[], false, "0.1.0"), "");
    assert_eq!(render(OutputFormat::Text, &[], true, "0.1.0"), "");
    assert_eq!(render(OutputFormat::Compact, &[], false, "0.1.0"), "");
    assert_eq!(render(OutputFormat::Json, &[], false, "0.1.0"), "");
    assert_eq!(render(OutputFormat::Agent, &[], false, "0.1.0"), "");
    assert_eq!(render(OutputFormat::Github, &[], false, "0.1.0"), "");
    assert_eq!(render(OutputFormat::Gitlab, &[], false, "0.1.0"), "[]");
    let sarif: serde_json::Value =
        serde_json::from_str(&render(OutputFormat::Sarif, &[], false, "0.1.0")).unwrap();
    assert_eq!(
        sarif["runs"][0]["tool"]["driver"]["rules"],
        serde_json::json!([])
    );
    assert_eq!(sarif["runs"][0]["results"], serde_json::json!([]));
}

#[test]
fn all_four_severities_map_correctly_in_text_compact_json_and_sarif() {
    let source = "class Foo {\n  bad\n}\n";
    let cases = [
        (Severity::Error, "error", "error"),
        (Severity::Warning, "warning", "warning"),
        (Severity::Information, "information", "note"),
        (Severity::Hint, "hint", "note"),
    ];
    for (severity, plain_word, sarif_level) in cases {
        let d = diag_with_severity(
            "src/Foo.java",
            source,
            DiagnosticKind::UnresolvedName,
            (14, 17),
            severity,
        );
        let slice = std::slice::from_ref(&d);
        assert!(format_text(slice, false).contains(&format!(": {plain_word}[J06004]: ")));
        assert!(format_compact(slice).contains(&format!(": {plain_word}: J06004: ")));
        let json: serde_json::Value = serde_json::from_str(format_json(slice).trim()).unwrap();
        assert_eq!(json["severity"], plain_word);
        let sarif: serde_json::Value = serde_json::from_str(&format_sarif(slice, "0.1.0")).unwrap();
        assert_eq!(sarif["runs"][0]["results"][0]["level"], sarif_level);
        // Rule defaultConfiguration reflects the rule's own default severity (`Error` for J06004).
        assert_eq!(
            sarif["runs"][0]["tool"]["driver"]["rules"][0]["defaultConfiguration"]["level"],
            "error"
        );
    }
}

/// `rule` is the category in the javac of the finding's own compilation, not
/// the one the newest javac gives the code.
#[test]
fn the_rule_is_the_lint_category_of_the_compilations_javac() {
    let kind = DiagnosticKind::UnknownEnumConstantReason;
    for (compiler, rule) in [
        (vlie_common::JavaVersion::V25, "always"),
        (vlie_common::JavaVersion::V27, "classfile"),
    ] {
        let finding = FileDiagnostic {
            lint: kind.javac_lint_at(compiler),
            ..compilation_diag("pom.xml", ":app", kind)
        };
        let json: serde_json::Value = serde_json::from_str(format_json(&[finding]).trim()).unwrap();
        assert_eq!(json["rule"], rule, "javac {compiler:?}");
    }
}

#[test]
fn deprecated_tag_and_non_null_rule_are_emitted_in_json_and_sarif() {
    let source = "class Foo {\n  old();\n}\n";
    let mut d = diag(
        "src/Foo.java",
        source,
        DiagnosticKind::DeprecatedApiUse,
        (14, 17),
    );
    d.diagnostic = Diagnostic::with_args(
        DiagnosticKind::DeprecatedApiUse,
        rowan::TextRange::new(14.into(), 17.into()),
        ["old".into(), "Foo".into()],
    );
    let json: serde_json::Value =
        serde_json::from_str(format_json(std::slice::from_ref(&d)).trim()).unwrap();
    assert_eq!(json["tags"], serde_json::json!(["deprecated"]));
    assert_eq!(json["rule"], "deprecation");

    let sarif: serde_json::Value =
        serde_json::from_str(&format_sarif(std::slice::from_ref(&d), "0.1.0")).unwrap();
    assert_eq!(
        sarif["runs"][0]["results"][0]["properties"]["tags"],
        serde_json::json!(["deprecated"])
    );
}

#[test]
fn crlf_sources_resolve_accurate_lines_and_columns() {
    let source = "class Foo {\r\n  bad\r\n}\r\n";
    let start = source.find("bad").unwrap() as u32;
    let d = diag(
        "src/Foo.java",
        source,
        DiagnosticKind::UnresolvedName,
        (start, start + 3),
    );
    assert!(
        format_compact(std::slice::from_ref(&d)).starts_with("src/Foo.java:2:3:2:6: "),
        "{}",
        format_compact(std::slice::from_ref(&d))
    );
    assert!(
        format_text(std::slice::from_ref(&d), false).starts_with("src/Foo.java:2:3: "),
        "{}",
        format_text(std::slice::from_ref(&d), false)
    );
}

#[test]
fn compact_sanitizes_multiline_messages_and_pins_compilation_position_to_ones() {
    let source = "class Foo {\n  bad\n}\n";
    let mut multiline = diag(
        "src/Foo.java",
        source,
        DiagnosticKind::UnresolvedName,
        (14, 17),
    );
    multiline.diagnostic = Diagnostic::with_args(
        DiagnosticKind::UnresolvedName,
        rowan::TextRange::new(14.into(), 17.into()),
        ["a\r\nb\rc\nd".into()],
    );
    let compact = format_compact(std::slice::from_ref(&multiline));
    assert_eq!(
        compact.lines().count(),
        1,
        "must stay one line: {compact:?}"
    );
    assert!(!compact.contains('\r'));
    assert!(compact.contains("a b c d"), "{compact:?}");

    // Compilation-level diagnostic with a non-zero range still emits 1:1:1:1.
    let mut comp = diag(
        "pom.xml",
        source,
        DiagnosticKind::WarningsWithWerror,
        (14, 17),
    );
    comp.module = Some(":app".to_string());
    let comp_out = format_compact(std::slice::from_ref(&comp));
    assert!(
        comp_out.starts_with("pom.xml:1:1:1:1: error: J33002: ")
            && comp_out.ends_with(" [module :app]\n"),
        "{comp_out:?}"
    );
}

#[test]
fn multi_compilation_views_label_messages_across_formats() {
    let mut d = diag(
        "src/Shared.java",
        "class Shared {\n  bad\n}\n",
        DiagnosticKind::UnresolvedName,
        (17, 20),
    );
    d.compilations = vec!["android".to_string(), "jvm".to_string()];
    let slice = std::slice::from_ref(&d);
    for fmt in [
        OutputFormat::Text,
        OutputFormat::Compact,
        OutputFormat::Json,
        OutputFormat::Sarif,
        OutputFormat::Agent,
        OutputFormat::Github,
        OutputFormat::Gitlab,
    ] {
        let rendered = render(fmt, slice, false, "0.1.0");
        assert!(
            rendered.contains("[only in android, jvm]"),
            "format {fmt:?} missing compilation label:\n{rendered}"
        );
    }
}

#[test]
fn text_of_json_handles_non_numeric_negative_and_overflow_positions() {
    let non_numeric = serde_json::json!({
        "file": "A.java",
        "severity": "error",
        "code": "J06004",
        "message": "m",
        "range": {"start": {"line": "not-a-number", "character": true}},
    });
    assert_eq!(text_of_json(&non_numeric), "A.java:1:1: error[J06004]: m");

    let negative = serde_json::json!({
        "file": "A.java",
        "severity": "warning",
        "code": "J06004",
        "message": "m",
        "range": {"start": {"line": -1, "character": -5}},
    });
    assert_eq!(text_of_json(&negative), "A.java:1:1: warning[J06004]: m");

    let overflow = serde_json::json!({
        "file": "A.java",
        "severity": "hint",
        "code": "J06004",
        "message": "m",
        "range": {"start": {"line": u64::MAX, "character": u64::MAX}},
    });
    assert_eq!(
        text_of_json(&overflow),
        "A.java:18446744073709551616:18446744073709551616: hint[J06004]: m"
    );
}

#[test]
fn duplicate_and_conflicting_text_sources_are_deduplicated_keeping_last() {
    use vlie_lsp::session::TextSource;

    let d = diag(
        "src/A.java",
        "class A {}",
        DiagnosticKind::DuplicateClass,
        (0, 5),
    );
    let sources = [
        (PathBuf::from("src\\A.java"), TextSource::Disk),
        (PathBuf::from("src/A.java"), TextSource::Overlay),
        (PathBuf::from("src/B.java"), TextSource::Overlay),
        (PathBuf::from("src/B.java"), TextSource::Disk),
    ];

    for fmt in [OutputFormat::Json, OutputFormat::Agent] {
        let rendered = render_check(fmt, std::slice::from_ref(&d), false, "0.1.0", &[], &sources);
        let records: Vec<serde_json::Value> = rendered
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(
            records.len(),
            3,
            "1 diag + 2 deduplicated sources: {rendered}"
        );
        assert_eq!(records[0]["text_source"], "overlay");
        assert_eq!(
            records[1],
            serde_json::json!({"file": "src/A.java", "text_source": "overlay"})
        );
        assert_eq!(
            records[2],
            serde_json::json!({"file": "src/B.java", "text_source": "disk"})
        );
    }

    let sarif: serde_json::Value = serde_json::from_str(&render_check(
        OutputFormat::Sarif,
        std::slice::from_ref(&d),
        false,
        "0.1.0",
        &[],
        &sources,
    ))
    .unwrap();
    assert_eq!(
        sarif["runs"][0]["properties"]["textSources"],
        serde_json::json!([
            {"file": "src/A.java", "text_source": "overlay"},
            {"file": "src/B.java", "text_source": "disk"},
        ])
    );

    let gitlab_raw = render_check(
        OutputFormat::Gitlab,
        std::slice::from_ref(&d),
        false,
        "0.1.0",
        &[],
        &sources,
    );
    assert!(
        !gitlab_raw.ends_with('\n'),
        "pretty-printed GitLab document matches SARIF trailing-newline convention"
    );
    let gitlab: Vec<serde_json::Value> = serde_json::from_str(&gitlab_raw).unwrap();
    assert_eq!(gitlab.len(), 3);
    assert_eq!(gitlab[0]["text_source"], "overlay");
    assert_eq!(gitlab[1]["text_source"], "overlay");
    assert_eq!(gitlab[2]["text_source"], "disk");

    let skipped_json = render_with_skipped_extensions(
        OutputFormat::Json,
        &[],
        false,
        "0.1.0",
        &[PathBuf::from("ext\\plugin.star")],
    );
    let notice: serde_json::Value = serde_json::from_str(skipped_json.trim()).unwrap();
    assert_eq!(
        notice["skipped_extensions"],
        serde_json::json!(["ext/plugin.star"])
    );
}

#[test]
fn github_escaping_property_eliminates_control_and_delimiter_characters() {
    let chars = [
        'a', 'Z', '0', '/', '\\', '%', '\r', '\n', ':', ',', ' ', '\t', ';', '=', 'é',
    ];
    let mut state: u64 = 0xCAFE_BABE_DEAD_BEEF;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for _ in 0..400 {
        let len = (next() % 24) as usize;
        let mut input = String::new();
        for _ in 0..len {
            input.push(chars[(next() as usize) % chars.len()]);
        }
        let prop = escape_github_property(&input);
        assert!(!prop.contains(['\r', '\n', ':', ',']), "prop={prop:?}");
        let mut rest = prop.as_str();
        while let Some(idx) = rest.find('%') {
            let tail = &rest[idx..];
            assert!(
                tail.starts_with("%25")
                    || tail.starts_with("%0D")
                    || tail.starts_with("%0A")
                    || tail.starts_with("%3A")
                    || tail.starts_with("%2C"),
                "unescaped percent in property: {prop:?}"
            );
            rest = &tail[3..];
        }

        let data = escape_github_data(&input);
        assert!(!data.contains(['\r', '\n']), "data={data:?}");
        let mut rest = data.as_str();
        while let Some(idx) = rest.find('%') {
            let tail = &rest[idx..];
            assert!(
                tail.starts_with("%25") || tail.starts_with("%0D") || tail.starts_with("%0A"),
                "unescaped percent in data: {data:?}"
            );
            rest = &tail[3..];
        }
    }
}

#[test]
fn diagnostic_fingerprint_property_is_16_hex_and_separator_invariant() {
    let source = "class A {\n  int a;\n  int b;\n}\n";
    let mut state: u64 = 0x0BAD_F00D_1357_2468;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let kinds = [
        DiagnosticKind::UnresolvedName,
        DiagnosticKind::DuplicateClass,
        DiagnosticKind::UnreachableStatement,
        DiagnosticKind::DeprecatedApiUse,
    ];
    for _ in 0..100 {
        let dir = format!("d{}", next() % 10);
        let file = format!("F{}.java", next() % 10);
        let start = (next() as u32) % (source.len() as u32 - 1);
        let end = start + 1;
        let kind = kinds[(next() as usize) % kinds.len()];
        let d_unix = diag(&format!("{dir}/{file}"), source, kind, (start, end));
        let d_win = diag(&format!("{dir}\\{file}"), source, kind, (start, end));
        let fp_unix = diagnostic_fingerprint(&locate_all(&[d_unix])[0]);
        let fp_win = diagnostic_fingerprint(&locate_all(&[d_win])[0]);
        assert_eq!(fp_unix.len(), 16);
        assert!(
            fp_unix
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
            "not lowercase hex: {fp_unix}"
        );
        assert_eq!(fp_unix, fp_win);
    }
}
