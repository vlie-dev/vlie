// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public source-conformance reports from small, local fixture scans.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};
use vlie_source_conformance_corpus::corpus::{CorpusAction, CorpusArgs, run};

const CHILD: &str = "VLIE_PUBLIC_SOURCE_CHECK_PATH";
const RESULT: &str = "VLIE_PUBLIC_SOURCE_CHECK_RESULT=";
const EMPTY_ALLOWLIST: &str = r#"{"schema_version":1,"entries":[]}"#;
const INVALID_JAVA: &str = "class A { int x = 1 \u{fffd} 2; int y = ; }";

fn public_child() -> bool {
    let Some(path) = std::env::var_os(CHILD) else {
        return false;
    };
    // Only the explicit scratch fixture, never the default real corpus.
    let result = run(CorpusArgs {
        action: CorpusAction::Check {
            path: Some(PathBuf::from(path)),
            json_out: PathBuf::from("report.json"),
            failures_dir: PathBuf::from("failures"),
        },
    });
    if let Err(error) = &result {
        writeln!(std::io::stderr(), "{error:#}").unwrap();
    }
    writeln!(std::io::stdout(), "\n{RESULT}{}", result.is_ok()).unwrap();
    true
}

struct Scratch {
    dir: tempfile::TempDir,
}

struct CheckOutput {
    success: bool,
    stderr: String,
    report: Option<Value>,
}

impl CheckOutput {
    fn report(&self) -> &Value {
        self.report
            .as_ref()
            .unwrap_or_else(|| panic!("no report: {}", self.stderr))
    }

    fn project(&self) -> &Value {
        let projects = self.report()["projects"].as_array().unwrap();
        assert_eq!(projects.len(), 1);
        &projects[0]
    }

    fn unit(&self) -> &Value {
        let units = self.project()["units"].as_array().unwrap();
        assert_eq!(units.len(), 1);
        &units[0]
    }
}

impl Scratch {
    fn new() -> Self {
        let scratch = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        crate::support::copy_javac_manifest(scratch.dir.path());
        scratch.allowlist(EMPTY_ALLOWLIST);
        scratch
    }

    fn file(&self, name: &str, content: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    fn allowlist(&self, content: &str) {
        self.file("tests/corpus-allowlist.json", content);
    }

    fn source(&self, path: &str, content: &str) -> PathBuf {
        self.file(&format!("tests/.cache/{path}"), content)
    }

    fn run(&self, path: &Path) -> CheckOutput {
        let name = std::thread::current().name().unwrap().to_string();
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &name, "--nocapture"])
            .env(CHILD, path)
            .current_dir(self.dir.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let success = stdout
            .lines()
            .find_map(|line| line.strip_prefix(RESULT))
            .expect("the child must run the public source checker")
            .parse()
            .unwrap();
        let report = fs::read(self.dir.path().join("report.json"))
            .ok()
            .map(|bytes| serde_json::from_slice(&bytes).unwrap());
        CheckOutput {
            success,
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            report,
        }
    }
}

#[test]
fn load_reads_a_valid_allowlist() {
    if public_child() {
        return;
    }
    let scratch = Scratch::new();
    scratch.allowlist(
        r#"{"schema_version": 1, "entries": [
        {"match": "kotlin/foo.kt", "suppress": ["diagnostics"], "reason": "intentionally invalid"}
    ]}"#,
    );
    let source = scratch.source("kotlin/foo.kt", "fun f() = return 1");
    let output = scratch.run(&source);
    assert!(output.unit()["diagnostics"].as_array().unwrap().is_empty());
    assert!(output.unit()["diagnostics_suppressed"].as_u64().unwrap() > 0);
}

#[test]
fn load_rejects_non_cache_paths_in_both_match_forms() {
    if public_child() {
        return;
    }
    let scratch = Scratch::new();
    let scan = Path::new("missing.java");
    for path in [
        "j",
        "java",
        "kotlinx/a.kt",
        "/java/a.java",
        "C:/java/a.java",
        "java/a\\b",
        "java/../a",
        "kotlin/a/./b",
        "java//a",
        "java/a/..",
    ] {
        for matcher in [serde_json::json!(path), serde_json::json!({"prefix": path})] {
            let json = serde_json::json!({
                "schema_version": 1,
                "entries": [{"match": matcher, "suppress": ["diagnostics:K00001"], "reason": "test"}]
            });
            scratch.allowlist(&json.to_string());
            let result = scratch.run(scan);
            assert!(
                !result.success && result.stderr.contains("invalid allowlist"),
                "{json}: {}",
                result.stderr
            );
        }
    }
}

#[test]
fn load_rejects_a_missing_file() {
    if public_child() {
        return;
    }
    let scratch = Scratch::new();
    let path = Path::new("missing.java");
    fs::remove_file(scratch.dir.path().join("tests/corpus-allowlist.json")).unwrap();
    let result = scratch.run(path);
    assert!(!result.success && result.stderr.contains("failed to read allowlist"));
}

#[test]
fn load_rejects_malformed_json() {
    if public_child() {
        return;
    }
    let scratch = Scratch::new();
    let path = Path::new("missing.java");
    scratch.allowlist("{ not json");
    let result = scratch.run(path);
    assert!(!result.success && result.stderr.contains("malformed allowlist JSON"));
}

#[test]
fn load_rejects_an_entry_without_reason() {
    if public_child() {
        return;
    }
    let scratch = Scratch::new();
    let path = Path::new("missing.java");
    scratch.allowlist(
        r#"{"schema_version": 1, "entries": [
        {"match": "kotlin/foo.kt", "suppress": ["diagnostics"]}
    ]}"#,
    );
    let result = scratch.run(path);
    assert!(!result.success && result.stderr.contains("reason"));
}

#[test]
fn load_rejects_an_entry_with_blank_reason() {
    if public_child() {
        return;
    }
    let scratch = Scratch::new();
    let path = Path::new("missing.java");
    for reason in ["", "   ", r" \t\n "] {
        let json = format!(
            r#"{{"schema_version": 1, "entries": [
                {{"match": {{"prefix": "kotlin/"}}, "suppress": ["diagnostics:K00001"], "reason": "{reason}"}}
            ]}}"#
        );
        scratch.allowlist(&json);
        let result = scratch.run(path);
        assert!(!result.success);
        let message = result.stderr;
        assert!(message.contains("empty `reason`"), "{message}");
        assert!(message.contains("prefix:kotlin/"), "{message}");
    }
}

#[test]
fn load_rejects_unknown_fields_missing_entries_bad_version_and_invalid_suppressions() {
    if public_child() {
        return;
    }
    let scratch = Scratch::new();
    let path = Path::new("missing.java");
    let cases = [
        (
            "typo in entries field",
            r#"{"schema_version": 1, "entires": []}"#,
        ),
        ("missing entries", r#"{"schema_version": 1}"#),
        ("missing schema_version", r#"{"entries": []}"#),
        (
            "wrong schema_version",
            r#"{"schema_version": 2, "entries": []}"#,
        ),
        (
            "unknown field on entry",
            r#"{"schema_version": 1, "entries": [
                {"match": "kotlin/a.kt", "suppress": ["diagnostics"], "reason": "ok", "extra": true}
            ]}"#,
        ),
        (
            "unknown field on prefix match",
            r#"{"schema_version": 1, "entries": [
                {"match": {"prefix": "kotlin/", "extra": 1}, "suppress": ["diagnostics"], "reason": "ok"}
            ]}"#,
        ),
        (
            "empty suppress list",
            r#"{"schema_version": 1, "entries": [
                {"match": "kotlin/a.kt", "suppress": [], "reason": "ok"}
            ]}"#,
        ),
        (
            "invalid suppression name",
            r#"{"schema_version": 1, "entries": [
                {"match": "kotlin/a.kt", "suppress": ["diag"], "reason": "ok"}
            ]}"#,
        ),
        (
            "invalid code suppression",
            r#"{"schema_version": 1, "entries": [
                {"match": "kotlin/a.kt", "suppress": ["diagnostics:X999"], "reason": "ok"}
            ]}"#,
        ),
        (
            "empty match path",
            r#"{"schema_version": 1, "entries": [
                {"match": "", "suppress": ["diagnostics"], "reason": "ok"}
            ]}"#,
        ),
    ];
    for (label, json) in cases {
        scratch.allowlist(json);
        let result = scratch.run(path);
        assert!(
            !result.success && result.stderr.contains("invalid allowlist"),
            "expected Err for {label}: {json}: {}",
            result.stderr
        );
    }
}

#[test]
fn repository_allowlist_loads() {
    if public_child() {
        return;
    }
    let scratch = Scratch::new();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/corpus-allowlist.json");
    scratch.allowlist(&fs::read_to_string(path).unwrap());
    let source = scratch.file("Standalone.java", "class Standalone {}");
    let output = scratch.run(&source);
    assert!(output.success, "{}", output.stderr);
}

#[test]
fn one_allowlist_file_exists() {
    let tests_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests");
    let mut allowlists: Vec<String> = std::fs::read_dir(&tests_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("corpus-allowlist"))
        .collect();
    allowlists.sort();
    assert_eq!(allowlists, ["corpus-allowlist.json"]);
}

#[test]
fn mixed_bundle_dispatches_diagnostics_and_hir_by_unit_language() {
    if public_child() {
        return;
    }
    let scratch = Scratch::new();
    let file = scratch.file(
        "bundle.java",
        "// FILE: A.java\nclass A { void m() {} int x = ; }\n\
            // FILE: B.kt\nfun f() = return 1\nfun g() {}\n",
    );
    let output = scratch.run(&file);
    let report = output.project();
    let units = report["units"].as_array().unwrap();
    assert_eq!(units.len(), 2);
    assert!(
        units[0]["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"].as_str().unwrap().starts_with('J'))
    );
    assert!(
        units[1]["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "K20002")
    );
    assert_eq!(report["hir_functions"], 3);
}

#[test]
fn a_tree_that_keeps_every_byte_round_trips_for_each_language() {
    if public_child() {
        return;
    }
    for (name, source) in [
        ("A.kt", "fun a(x: Int) = x >> 2 // end\n"),
        ("A.java", "class A { int x = 1 >> 2; /* c */ }"),
    ] {
        let scratch = Scratch::new();
        let file = scratch.file(name, source);
        assert!(
            scratch.run(&file).unit()["roundtrip_failure"].is_null(),
            "{name}"
        );
    }
}

#[test]
fn diagnostics_are_tagged_by_pass() {
    if public_child() {
        return;
    }
    let scratch = Scratch::new();
    let file = scratch.file("A.java", INVALID_JAVA);
    let output = scratch.run(&file);
    let stages: Vec<_> = output.unit()["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["stage"].clone())
        .collect();
    assert!(stages.contains(&json!("lexer")), "{stages:?}");
    assert!(stages.contains(&json!("parser")), "{stages:?}");
}

const SUPPRESSION: &str = r#"{"schema_version": 1, "entries": [
    {"match": "java/a.java", "suppress": ["diagnostics"], "reason": "invalid on purpose"}
]}"#;

#[test]
fn allowlist_suppression_counts_withheld_diagnostics() {
    if public_child() {
        return;
    }
    let scratch = Scratch::new();
    let file = scratch.source("java/a.java", INVALID_JAVA);
    let open = scratch.run(&file);
    scratch.allowlist(SUPPRESSION);
    let suppressed = scratch.run(&file);
    assert!(
        suppressed.unit()["diagnostics"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        suppressed.unit()["diagnostics_suppressed"],
        open.unit()["diagnostics"].as_array().unwrap().len()
    );
    assert!(
        suppressed.unit()["diagnostics_suppressed"]
            .as_u64()
            .unwrap()
            > 0
    );
}

#[test]
fn the_first_parse_error_survives_allowlist_suppression() {
    if public_child() {
        return;
    }
    let scratch = Scratch::new();
    let file = scratch.source("java/a.java", INVALID_JAVA);
    let open = scratch.run(&file);
    let first = open.unit()["first_parse_error"]
        .as_u64()
        .expect("the source has parse errors");
    assert_eq!(open.unit()["parse_errors_allowlisted"], false);
    scratch.allowlist(SUPPRESSION);
    let listed = scratch.run(&file);
    assert!(listed.unit()["diagnostics"].as_array().unwrap().is_empty());
    assert_eq!(listed.unit()["first_parse_error"], first);
    assert_eq!(listed.unit()["parse_errors_allowlisted"], true);
}

#[test]
fn a_clean_unit_has_no_parse_error() {
    if public_child() {
        return;
    }
    let scratch = Scratch::new();
    let file = scratch.file("A.java", "class A {}");
    let output = scratch.run(&file);
    assert!(output.unit()["first_parse_error"].is_null());
    assert_eq!(output.unit()["parse_errors_allowlisted"], false);
}

#[test]
fn a_unit_with_a_parse_error_counts_its_error_nodes() {
    if public_child() {
        return;
    }
    let scratch = Scratch::new();
    let file = scratch.file("A.java", INVALID_JAVA);
    let report = scratch.run(&file);
    assert!(!report.unit()["first_parse_error"].is_null());
    assert!(
        report.unit()["structural_failures"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let clean = scratch.file("A.java", "class A {}");
    assert_eq!(scratch.run(&clean).unit()["error_nodes"], 0);
}

#[test]
fn a_passing_project_writes_no_failure_artifacts() {
    if public_child() {
        return;
    }
    let scratch = Scratch::new();
    let source = scratch.file("A.java", "class A { void m() {} }");
    let result = scratch.run(&source);
    assert!(result.success, "{}", result.stderr);
    assert!(result.unit()["roundtrip_failure"].is_null());
    assert!(
        result.unit()["structural_failures"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(!scratch.dir.path().join("failures").exists());
}

#[test]
fn real_source_with_a_dangling_doc_comment_counts_as_opt_in() {
    if public_child() {
        return;
    }
    let totals_for = |source: &str| {
        let scratch = Scratch::new();
        let file = scratch.file("A.java", source);
        scratch.run(&file).report()["totals"].clone()
    };
    let opt_in = totals_for("/** one */ /** two */ class Docs {}");
    assert_eq!(opt_in["opt_in_diagnostic_files"], 1);
    assert!(opt_in["opt_in_diagnostics"].as_u64().unwrap() >= 1);
    assert_eq!(opt_in["diagnostic_files"], 0);
    assert_eq!(opt_in["diagnostics"], 0);
    let both = totals_for("/** one */ /** two */ class Docs { int y = ; }");
    assert_eq!(both["opt_in_diagnostic_files"], 1);
    assert_eq!(both["diagnostic_files"], 1);
    assert!(both["diagnostics"].as_u64().unwrap() >= 1);
}

#[test]
fn a_scan_that_checks_no_unit_fails() {
    if public_child() {
        return;
    }
    let scratch = Scratch::new();
    let first = scratch.source("kotlin/a.kts", "println(1)");
    let second = scratch.source("kotlin/b.kt", "// FILE: b.kts\nprintln(1)\n");
    for (path, reason) in [
        (first, "unsupported file extension"),
        (second, "kts-only-bundle"),
    ] {
        let result = scratch.run(&path);
        assert!(
            !result.success && result.stderr.contains(reason),
            "{}",
            result.stderr
        );
    }
}

#[test]
fn a_run_that_stops_early_leaves_no_earlier_report() {
    if public_child() {
        return;
    }
    let scratch = Scratch::new();
    let dir = scratch.dir.path().join("tests/.cache/java");
    fs::create_dir_all(&dir).unwrap();
    let report = scratch.file("report.json", "earlier");
    assert!(!scratch.run(&dir).success);
    assert!(!report.exists());
}

#[test]
fn a_parse_error_on_a_file_javac_accepts_is_a_false_positive() {
    if public_child() {
        return;
    }
    let scratch = Scratch::new();
    let accepted = scratch.source("java/A.java", "class A {}");
    let result = scratch.run(&accepted);
    assert_eq!(result.project()["javac"]["outcome"], "agree");
    let rejected = scratch.source("java/A.java", "class A { int y = ; }");
    let result = scratch.run(&rejected);
    assert_eq!(result.project()["javac"]["outcome"], "false_positive");
}

#[test]
fn an_allowlisted_invalid_file_is_not_a_false_positive() {
    if public_child() {
        return;
    }
    let scratch = Scratch::new();
    scratch.allowlist(
        r#"{"schema_version": 1, "entries": [
        {"match": "java/A.java", "suppress": ["diagnostics"], "reason": "invalid on purpose"}
    ]}"#,
    );
    let file = scratch.source("java/A.java", "class A { int y = ; }");
    let result = scratch.run(&file);
    assert_eq!(
        result.project()["javac"]["outcome"],
        "allowlisted_false_positive"
    );
}

#[test]
fn a_split_bundle_is_not_compared_with_javac() {
    if public_child() {
        return;
    }
    let scratch = Scratch::new();
    let file = scratch.source(
        "java/A.java",
        "// FILE: A.java\nclass A {}\n// FILE: B.java\nclass B {}\n",
    );
    let result = scratch.run(&file);
    assert_eq!(result.project()["units"].as_array().unwrap().len(), 2);
    assert!(result.project()["javac"].is_null());
}
