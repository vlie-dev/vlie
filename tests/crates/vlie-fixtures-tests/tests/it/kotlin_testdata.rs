// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API unit and property tests for `strip_kotlin_diagnostic_markers`,
//! `split_kotlin_testdata_sections`, and `KotlinTestDirectives`
//! (`kotlin_testdata.rs`).

use proptest::prelude::*;
use vlie_fixtures::{
    KotlinTestDirectives, KotlinTestSection, KotlinTestSectionKind, parse_kotlin_testdata,
    split_kotlin_testdata_sections, strip_kotlin_diagnostic_markers,
};

#[test]
fn strip_kotlin_diagnostic_markers_handles_opening_closing_args_nested_and_unmatched() {
    let src = "fun f() {\n    val x: Int = <!INITIALIZER_TYPE_MISMATCH!>\"a\"<!>\n}\n";
    assert_eq!(
        strip_kotlin_diagnostic_markers(src),
        "fun f() {\n    val x: Int = \"a\"\n}\n"
    );

    // Diagnostic arguments and colons inside opening marker.
    let with_args = r#"val y = <!TYPE_MISMATCH("Int", "String")!>s<!> + <!DEBUG_INFO: Int!>1<!>"#;
    assert_eq!(strip_kotlin_diagnostic_markers(with_args), "val y = s + 1");

    // Adjacent and nested markers.
    let nested = "<!A!><!B!>expr<!><!>";
    assert_eq!(strip_kotlin_diagnostic_markers(nested), "expr");

    // Unmatched `<!` is preserved verbatim.
    assert_eq!(strip_kotlin_diagnostic_markers("a <!B"), "a <!B");
    assert_eq!(strip_kotlin_diagnostic_markers("<!"), "<!");
    assert_eq!(strip_kotlin_diagnostic_markers("plain text"), "plain text");
    assert_eq!(strip_kotlin_diagnostic_markers(""), "");

    // Multibyte Unicode around markers preserves exact characters.
    let unicode = "val 名前 = <!ERR!>\"😀\"<!>";
    assert_eq!(
        strip_kotlin_diagnostic_markers(unicode),
        "val 名前 = \"😀\""
    );
}

#[test]
fn split_kotlin_testdata_sections_handles_file_and_module_headers_and_discards_preamble() {
    assert!(split_kotlin_testdata_sections("fun plain() {}").is_empty());

    let raw = "\
// Preamble comment discarded
// LANGUAGE: +Foo
// FILE: MODULE:A.kt
class A
//FILE: B.kt
class B
  // MODULE: m(lib)  
val m = 1
// file: lowercase_not_a_header.kt
val still_in_m = 2
";
    let sections = split_kotlin_testdata_sections(raw);
    assert_eq!(
        sections,
        vec![
            KotlinTestSection {
                kind: KotlinTestSectionKind::File,
                name: "MODULE:A.kt".into(),
                body: "class A".into(),
            },
            KotlinTestSection {
                kind: KotlinTestSectionKind::File,
                name: "B.kt".into(),
                body: "class B".into(),
            },
            KotlinTestSection {
                kind: KotlinTestSectionKind::Module,
                name: "m(lib)".into(),
                body: "val m = 1\n// file: lowercase_not_a_header.kt\nval still_in_m = 2".into(),
            },
        ]
    );
}

#[test]
fn directives_parse_all_supported_keys_and_stop_at_first_section_header() {
    let raw = "\
// LANGUAGE: +AllowSuperCallToJavaInterface, -ContextReceivers ignored_without_sign
// LANGUAGE_VERSION: 2.1
// API_VERSION: 2.0
// JVM_TARGET: 17
// OPT_IN: kotlin.ExperimentalStdlibApi, pkg.CustomOptIn
// TARGET_BACKEND: jvm_ir
// IGNORE_BACKEND_K2: js_ir
// UNKNOWN_DIRECTIVE: value
// comment without colon
// LANGUAGE_VERSION:
// FILE: Main.kt
// LANGUAGE: +AfterHeaderIgnored
// JVM_TARGET: 21
fun main() {}
";
    let bundle = parse_kotlin_testdata(raw, "test.kt");
    let d = &bundle.directives;
    assert_eq!(
        d.language_features,
        vec!["+AllowSuperCallToJavaInterface", "-ContextReceivers"]
    );
    assert_eq!(d.language_version.as_deref(), Some("2.1"));
    assert_eq!(d.api_version.as_deref(), Some("2.0"));
    assert_eq!(d.jvm_target.as_deref(), Some("17"));
    assert_eq!(
        d.opt_in,
        vec!["kotlin.ExperimentalStdlibApi", "pkg.CustomOptIn"]
    );
    assert_eq!(d.target_backends, vec!["JVM_IR"]);
    assert_eq!(d.ignored_backends, vec!["JS_IR"]);
    assert!(d.is_jvm_compatible());
    assert_eq!(
        d.kotlinc_args(),
        vec![
            "-language-version",
            "2.1",
            "-api-version",
            "2.0",
            "-jvm-target",
            "17",
            "-XXLanguage:+AllowSuperCallToJavaInterface",
            "-XXLanguage:-ContextReceivers",
            "-opt-in=kotlin.ExperimentalStdlibApi",
            "-opt-in=pkg.CustomOptIn",
        ]
    );
}

#[test]
fn directives_is_jvm_compatible_covers_all_target_and_ignore_combinations() {
    let default = KotlinTestDirectives::default();
    assert!(default.is_jvm_compatible());
    assert!(default.kotlinc_args().is_empty());

    // Compatible target backends.
    for target in ["JVM", "JVM_IR", "ANY", "JS, JVM_IR"] {
        let raw = format!("// TARGET_BACKEND: {target}\nfun f() {{}}\n");
        assert!(
            parse_kotlin_testdata(&raw, "a.kt")
                .directives
                .is_jvm_compatible(),
            "target: {target}"
        );
    }

    // Incompatible target backends.
    for target in ["JS", "JS_IR", "NATIVE", "WASM", "JS, NATIVE"] {
        let raw = format!("// TARGET_BACKEND: {target}\nfun f() {{}}\n");
        assert!(
            !parse_kotlin_testdata(&raw, "a.kt")
                .directives
                .is_jvm_compatible(),
            "target: {target}"
        );
    }

    // Ignore directives excluding JVM override even an explicit JVM target.
    for ignore_key in [
        "IGNORE_BACKEND",
        "IGNORE_BACKEND_K2",
        "DONT_TARGET_EXACT_BACKEND",
    ] {
        for backend in ["JVM", "JVM_IR", "ANY"] {
            let raw =
                format!("// TARGET_BACKEND: JVM_IR\n// {ignore_key}: {backend}\nfun f() {{}}\n");
            assert!(
                !parse_kotlin_testdata(&raw, "a.kt")
                    .directives
                    .is_jvm_compatible(),
                "{ignore_key}: {backend}"
            );
        }
        // Ignoring a non-JVM backend leaves JVM compatible.
        let raw = format!("// {ignore_key}: JS_IR, NATIVE\nfun f() {{}}\n");
        assert!(
            parse_kotlin_testdata(&raw, "a.kt")
                .directives
                .is_jvm_compatible(),
            "{ignore_key}: non-JVM"
        );
    }
}

proptest! {
    #[test]
    fn stripping_single_line_markers_never_changes_line_count(
        lines in prop::collection::vec(
            ("[a-zA-Z0-9_ =()]{0,20}", prop::option::of("[A-Z_]{1,12}"), "[a-zA-Z0-9_]{0,15}"),
            1..=8,
        )
    ) {
        let mut marked = String::new();
        let mut expected = String::new();
        for (prefix, marker, inner) in &lines {
            marked.push_str(prefix);
            expected.push_str(prefix);
            if let Some(name) = marker {
                marked.push_str("<!");
                marked.push_str(name);
                marked.push_str("!>");
                marked.push_str(inner);
                marked.push_str("<!>");
            } else {
                marked.push_str(inner);
            }
            expected.push_str(inner);
            marked.push('\n');
            expected.push('\n');
        }
        let stripped = strip_kotlin_diagnostic_markers(&marked);
        prop_assert_eq!(stripped.lines().count(), marked.lines().count());
        prop_assert_eq!(stripped, expected);
    }
}
