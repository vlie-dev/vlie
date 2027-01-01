// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};

use super::{compilation_diag, diag, diag_with_severity, sorted_keys};
use vlie::cli::OutputFormat;
use vlied_output::output::{format_github, format_gitlab, format_sarif, render_check};

/// REQ-8857: `github` maps every severity (`Error` → `error`, `Warning` →
/// `warning`, `Information | Hint` → `notice`) and emits 1-indexed lines and
/// UTF-16 columns with `/` path separators.
#[test]
fn github_format_maps_all_severities_and_positions() {
    let source = "class Foo {\n  bad\n}\n";
    let cases = [
        (Severity::Error, "error"),
        (Severity::Warning, "warning"),
        (Severity::Information, "notice"),
        (Severity::Hint, "notice"),
    ];
    for (severity, expected_level) in cases {
        let d = diag_with_severity(
            "src\\Foo.java",
            source,
            DiagnosticKind::DuplicateClass,
            (14, 17),
            severity,
        );
        let out = format_github(std::slice::from_ref(&d));
        assert_eq!(
            out,
            format!(
                "::{expected_level} file=src/Foo.java,line=2,endLine=2,col=3,endColumn=6,title=J05001::Duplicate class. A public type must be the only top-level type with that name; rename the type or move it to its own file.\n"
            ),
            "severity {severity:?}"
        );
    }
}

/// REQ-8857: `github` escapes `%`, `\r`, `\n`, `:`, `,` in property values and
/// `%`, `\r`, `\n` in the message so paths and multiline messages (including
/// `::`) cannot inject workflow commands.
#[test]
fn github_format_escapes_properties_and_multiline_messages() {
    let source = "class Foo {\n  bad\n}\n";
    let mut d = diag(
        "src/a%b:c,d\r\n/Foo.java",
        source,
        DiagnosticKind::UnresolvedName,
        (14, 17),
    );
    d.diagnostic = Diagnostic::with_args(
        DiagnosticKind::UnresolvedName,
        rowan::TextRange::new(14.into(), 17.into()),
        ["50%\r\n::error::injected".into()],
    );
    let out = format_github(std::slice::from_ref(&d));
    assert_eq!(
        out.lines().count(),
        1,
        "escaped workflow command must stay on one line: {out:?}"
    );
    assert!(
        out.starts_with(
            "::error file=src/a%25b%3Ac%2Cd%0D%0A/Foo.java,line=2,endLine=2,col=3,endColumn=6,title=J06004::"
        ),
        "{out}"
    );
    let (_, message) = out
        .trim_end_matches('\n')
        .split_once("title=J06004::")
        .unwrap();
    assert!(
        message.contains("50%25%0D%0A::error::injected"),
        "expected escaped percent and CRLF with intact message payload: {message}"
    );
}

/// REQ-8857, REQ-9996: compilation-level diagnostics in `github` emit `file=`
/// and `title=` without line/column properties and keep `[module <name>]` in
/// the message.
#[test]
fn github_format_handles_compilation_diagnostics() {
    let d = compilation_diag("pom.xml", ":app", DiagnosticKind::WarningsWithWerror);
    let out = format_github(std::slice::from_ref(&d));
    assert!(
        out.starts_with("::error file=pom.xml,title=J33002::") && out.ends_with(" [module :app]\n"),
        "{out}"
    );
    assert!(!out.contains("line="), "{out}");
    assert!(!out.contains("col="), "{out}");
}

/// REQ-8857, REQ-3212, REQ-8860: pins the exact GitLab Code Quality JSON field
/// set, severity mapping, 1-indexed `begin`, compilation-level `begin: 1`, and
/// empty array output.
#[test]
fn gitlab_format_schema_keys_severities_and_compilation_diagnostics_are_pinned() {
    let empty: serde_json::Value = serde_json::from_str(&format_gitlab(&[])).unwrap();
    assert_eq!(empty, serde_json::json!([]));

    let source = "class Foo {\n  bad\n}\n";
    let cases = [
        (Severity::Error, "major"),
        (Severity::Warning, "minor"),
        (Severity::Information, "info"),
        (Severity::Hint, "info"),
    ];
    for (severity, expected_severity) in cases {
        let d = diag_with_severity(
            "src\\Foo.java",
            source,
            DiagnosticKind::UnresolvedName,
            (14, 17),
            severity,
        );
        let items: Vec<serde_json::Value> =
            serde_json::from_str(&format_gitlab(std::slice::from_ref(&d))).unwrap();
        assert_eq!(items.len(), 1);
        let item = &items[0];
        assert_eq!(
            sorted_keys(item),
            [
                "check_name",
                "description",
                "fingerprint",
                "location",
                "severity",
            ]
        );
        assert_eq!(sorted_keys(&item["location"]), ["lines", "path"]);
        assert_eq!(sorted_keys(&item["location"]["lines"]), ["begin"]);
        assert_eq!(item["check_name"], "J06004");
        assert_eq!(item["severity"], expected_severity);
        assert_eq!(item["location"]["path"], "src/Foo.java");
        assert_eq!(item["location"]["lines"]["begin"], 2);
    }

    let comp = compilation_diag("pom.xml", ":app", DiagnosticKind::WarningsWithWerror);
    let comp_items: Vec<serde_json::Value> =
        serde_json::from_str(&format_gitlab(std::slice::from_ref(&comp))).unwrap();
    assert_eq!(comp_items.len(), 1);
    assert_eq!(comp_items[0]["check_name"], "J33002");
    assert_eq!(comp_items[0]["severity"], "major");
    assert_eq!(comp_items[0]["location"]["path"], "pom.xml");
    assert_eq!(comp_items[0]["location"]["lines"]["begin"], 1);
    assert!(
        comp_items[0]["description"]
            .as_str()
            .unwrap()
            .ends_with(" [module :app]")
    );
}

/// REQ-8857, REQ-3216: GitLab `fingerprint` reuses the stable xxHash3 helper
/// behind SARIF `partialFingerprints["vlie/v1"]`.
#[test]
fn gitlab_fingerprint_matches_sarif_fingerprint_and_is_stable() {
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
    let fp_unix = serde_json::from_str::<Vec<serde_json::Value>>(&format_gitlab(
        std::slice::from_ref(&d_unix),
    ))
    .unwrap()[0]["fingerprint"]
        .as_str()
        .unwrap()
        .to_owned();
    let fp_windows = serde_json::from_str::<Vec<serde_json::Value>>(&format_gitlab(
        std::slice::from_ref(&d_windows),
    ))
    .unwrap()[0]["fingerprint"]
        .as_str()
        .unwrap()
        .to_owned();
    let sarif_id = serde_json::from_str::<serde_json::Value>(&format_sarif(
        std::slice::from_ref(&d_unix),
        "0.0.1-test",
    ))
    .unwrap()["runs"][0]["results"][0]["partialFingerprints"]["vlie/v1"]
        .as_str()
        .unwrap()
        .to_owned();

    assert_eq!(fp_unix, fp_windows);
    assert_eq!(fp_unix, sarif_id);
    assert_eq!(fp_unix, "153e8d044d6ce681");
}

/// REQ-8857, REQ-3216: two diagnostics with the same code on the same range
/// receive distinct, stable GitLab fingerprints independent of input order,
/// with the first retaining the base `diagnostic_fingerprint` value.
#[test]
fn gitlab_fingerprints_are_unique_and_order_independent_on_same_range_same_code() {
    let source = "class Foo {\n  bad\n}\n";
    let mut d1 = diag(
        "src/Foo.java",
        source,
        DiagnosticKind::UnresolvedName,
        (14, 17),
    );
    d1.diagnostic = Diagnostic::with_args(
        DiagnosticKind::UnresolvedName,
        rowan::TextRange::new(14.into(), 17.into()),
        ["alpha".into()],
    );
    let mut d2 = diag(
        "src/Foo.java",
        source,
        DiagnosticKind::UnresolvedName,
        (14, 17),
    );
    d2.diagnostic = Diagnostic::with_args(
        DiagnosticKind::UnresolvedName,
        rowan::TextRange::new(14.into(), 17.into()),
        ["beta".into()],
    );

    let forward: Vec<serde_json::Value> =
        serde_json::from_str(&format_gitlab(&[d1.clone(), d2.clone()])).unwrap();
    let reversed: Vec<serde_json::Value> = serde_json::from_str(&format_gitlab(&[d2, d1])).unwrap();
    assert_eq!(forward, reversed);
    assert_eq!(forward.len(), 2);

    let fp0 = forward[0]["fingerprint"].as_str().unwrap();
    let fp1 = forward[1]["fingerprint"].as_str().unwrap();
    assert_eq!(fp0, "153e8d044d6ce681");
    assert_ne!(fp0, fp1);
    assert_eq!(fp1.len(), 16);
    assert!(
        fp1.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "expected lowercase hex: {fp1}"
    );
}

/// REQ-0767, REQ-8857: GitLab provenance emits schema-valid `info` elements
/// (preserving `text_source` on matching diagnostics), and GitHub provenance
/// escapes paths so they cannot inject workflow commands.
#[test]
fn github_and_gitlab_provenance_preserve_format_invariants() {
    use vlie_lsp_protocol::text_source::TextSource;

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

    let gitlab_rendered = render_check(
        OutputFormat::Gitlab,
        std::slice::from_ref(&diagnostic),
        false,
        "test",
        &[],
        &sources,
    );
    let items: Vec<serde_json::Value> = serde_json::from_str(&gitlab_rendered).unwrap();
    assert_eq!(items.len(), 3, "{gitlab_rendered}");
    assert_eq!(items[0]["text_source"], "overlay");
    for (item, expected_path, expected_source) in [
        (&items[1], "src/A.java", "overlay"),
        (&items[2], "src/Z.kt", "disk"),
    ] {
        assert_eq!(
            sorted_keys(item),
            [
                "check_name",
                "description",
                "fingerprint",
                "location",
                "severity",
                "text_source",
            ]
        );
        assert_eq!(item["check_name"], "text_source");
        assert_eq!(
            item["description"],
            format!("text_source={expected_source}")
        );
        assert_eq!(item["severity"], "info");
        assert_eq!(item["location"]["path"], expected_path);
        assert_eq!(item["location"]["lines"]["begin"], 1);
        assert_eq!(item["text_source"], expected_source);
        assert_eq!(item["fingerprint"].as_str().unwrap().len(), 16);
    }
    assert_ne!(items[1]["fingerprint"], items[2]["fingerprint"]);

    let injected_sources = [(
        PathBuf::from("::bad%path\r\n::error::injected.java"),
        TextSource::Overlay,
    )];
    let github_rendered = render_check(
        OutputFormat::Github,
        &[],
        false,
        "test",
        &[],
        &injected_sources,
    );
    assert_eq!(
        github_rendered.lines().count(),
        1,
        "provenance line must stay on one line: {github_rendered:?}"
    );
    assert!(
        !github_rendered.starts_with("::"),
        "provenance line must not start with `::`: {github_rendered:?}"
    );
    assert_eq!(
        github_rendered,
        "%3A%3Abad%25path%0D%0A%3A%3Aerror%3A%3Ainjected.java: text_source=overlay\n"
    );
}
