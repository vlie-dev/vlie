// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Edge-case and property tests for Kotlin `testData` directive accumulation,
//! CRLF splitting, multi-module file placement, path sanitization, and
//! multiplatform fragment detection (`kotlin_testdata.rs`).

use proptest::prelude::*;
use vlie_core::Language;
use vlie_fixtures::{KotlinTestSectionKind, parse_kotlin_testdata, split_kotlin_testdata_sections};

#[test]
fn directives_accumulate_across_multiple_lines_and_stop_before_no_space_file_or_module() {
    let raw = "\
// LANGUAGE: +FeatA
// LANGUAGE: -FeatB, +FeatC
// OPT_IN: pkg.Opt1
// OPT_IN: pkg.Opt2 pkg.Opt3
// TARGET_BACKEND: jvm
// TARGET_BACKEND: js_ir
// IGNORE_BACKEND: native
// IGNORE_BACKEND_K2: wasm
// API_VERSION:
// JVM_TARGET:
//FILE: First.kt
// LANGUAGE: +IgnoredAfterNoSpaceFile
fun first() {}
";
    let bundle = parse_kotlin_testdata(raw, "a.kt");
    let d = &bundle.directives;
    assert_eq!(d.language_features, vec!["+FeatA", "-FeatB", "+FeatC"]);
    assert_eq!(d.opt_in, vec!["pkg.Opt1", "pkg.Opt2", "pkg.Opt3"]);
    assert_eq!(d.target_backends, vec!["JVM", "JS_IR"]);
    assert_eq!(d.ignored_backends, vec!["NATIVE", "WASM"]);
    assert_eq!(d.api_version, None);
    assert_eq!(d.jvm_target, None);
    assert!(d.is_jvm_compatible());

    // Directives also stop at `// MODULE:`.
    let with_module = "\
// LANGUAGE_VERSION: 2.2
// MODULE: lib
// LANGUAGE_VERSION: 2.0
// FILE: A.kt
class A
";
    let bundle2 = parse_kotlin_testdata(with_module, "b.kt");
    assert_eq!(bundle2.directives.language_version.as_deref(), Some("2.2"));
}

#[test]
fn split_sections_handles_crlf_empty_sections_and_consecutive_headers() {
    let raw = "// preamble\r\n// FILE: Empty.kt\r\n// FILE: A.kt\r\nclass A\r\n// MODULE: m1\r\n";
    let sections = split_kotlin_testdata_sections(raw);
    assert_eq!(sections.len(), 3);
    assert_eq!(sections[0].kind, KotlinTestSectionKind::File);
    assert_eq!(sections[0].name, "Empty.kt");
    assert_eq!(sections[0].body, "");
    assert_eq!(sections[1].kind, KotlinTestSectionKind::File);
    assert_eq!(sections[1].name, "A.kt");
    assert_eq!(sections[1].body, "class A");
    assert_eq!(sections[2].kind, KotlinTestSectionKind::Module);
    assert_eq!(sections[2].name, "m1");
    assert_eq!(sections[2].body, "");
}

#[test]
fn files_before_first_module_header_land_in_implicit_main_module() {
    let raw = "\
// FILE: Before.kt
class Before
// FILE: Helper.java
class Helper {}
// MODULE: later(main)
// FILE: Later.kt
class Later
";
    let bundle = parse_kotlin_testdata(raw, "test.kt");
    assert!(bundle.is_mixed());
    assert_eq!(bundle.modules.len(), 2);
    assert_eq!(bundle.modules[0].name, "main");
    assert_eq!(bundle.modules[0].files.len(), 2);
    assert_eq!(bundle.modules[0].files[0].name, "Before.kt");
    assert_eq!(bundle.modules[0].files[1].name, "Helper.java");
    assert_eq!(bundle.modules[1].name, "later");
    assert_eq!(bundle.modules[1].deps, vec!["main"]);
    assert_eq!(bundle.modules[1].files.len(), 1);
    assert_eq!(bundle.modules[1].files[0].name, "Later.kt");
}

#[test]
fn multi_module_mixed_bundle_filters_kts_and_unknown_extensions_per_module() {
    let raw = "\
// MODULE: onlyScript
// FILE: build.kts
val a = 1
// FILE: notes.md
ignored
// MODULE: javaOnly
// FILE: J.java
public class J {}
// MODULE: mixed(javaOnly)
// FILE: K.kt
class K : J()
// FILE: script.kts
val ignored = 2
";
    let bundle = parse_kotlin_testdata(raw, "test.kt");
    // `onlyScript` had only skipped files and no refines edges, so it is dropped.
    assert_eq!(bundle.modules.len(), 2);
    assert_eq!(bundle.modules[0].name, "javaOnly");
    assert_eq!(bundle.modules[0].files.len(), 1);
    assert_eq!(bundle.modules[0].files[0].language, Language::Java);
    assert_eq!(bundle.modules[1].name, "mixed");
    assert_eq!(bundle.modules[1].files.len(), 1);
    assert_eq!(bundle.modules[1].files[0].language, Language::Kotlin);
    assert!(bundle.is_mixed());
}

#[test]
fn module_header_with_extra_whitespace_or_trailing_tokens_extracts_first_word_name() {
    let raw = "\
// MODULE:   alpha   extra-ignored-token
// FILE: A.kt
class A
// MODULE:   beta  ( alpha )  (  )  (  )  trailing
// FILE: B.kt
class B
";
    let bundle = parse_kotlin_testdata(raw, "test.kt");
    assert_eq!(bundle.modules.len(), 2);
    assert_eq!(bundle.modules[0].name, "alpha");
    assert!(bundle.modules[0].deps.is_empty());
    assert_eq!(bundle.modules[1].name, "beta");
    assert_eq!(bundle.modules[1].deps, vec!["alpha"]);
    assert!(bundle.modules[1].friends.is_empty());
    assert!(bundle.modules[1].refines.is_empty());
}

#[test]
fn non_jvm_fragment_name_splits_camel_case_hyphens_and_underscores_accurately() {
    for (fragment, expected_non_jvm) in [
        ("myIosApp", true),
        ("androidNativeArm64", true),
        ("wasmWasiMain", true),
        ("jsTest", true),
        ("macosArm64", true),
        ("tvosSimulator", true),
        ("watchosDevice", true),
        ("common_linux_x64", true),
        ("win_mingw", true),
        ("appWasm", true),
        // Near-misses that must stay JVM-compatible.
        ("jvmTest", false),
        ("commonMain", false),
        ("appleJvm", false),
        ("linuxish", false),
        ("natively", false),
        ("jsonParser", false),
        ("wasmium", false),
    ] {
        let raw = format!(
            "// MODULE: common\nexpect class A\n// MODULE: {fragment}()()(common)\nactual class A\n"
        );
        let bundle = parse_kotlin_testdata(&raw, "kmp.kt");
        assert_eq!(
            bundle.has_non_jvm_platform_fragment(),
            expected_non_jvm,
            "fragment: {fragment:?}"
        );
    }
}

#[test]
fn pure_java_bundle_reports_has_java_true_and_has_kotlin_false() {
    let raw = "// FILE: OnlyJava.java\npublic class OnlyJava {}\n";
    let bundle = parse_kotlin_testdata(raw, "test.kt");
    assert!(bundle.has_java());
    assert!(!bundle.has_kotlin());
    assert!(!bundle.is_mixed());
    assert!(!bundle.is_empty());
}

#[test]
fn block_comment_in_module_body_counts_as_non_line_comment_code() {
    let raw = "// MODULE: m\n/* block */\nclass M\n";
    let bundle = parse_kotlin_testdata(raw, "test.kt");
    assert_eq!(bundle.modules.len(), 1);
    assert_eq!(bundle.modules[0].files[0].name, "m.kt");
}

proptest! {
    #[test]
    fn split_kotlin_testdata_sections_returns_one_section_per_file_header(
        files in prop::collection::vec(
            ("[A-Za-z][A-Za-z0-9_]{0,8}\\.(kt|java)", "[a-zA-Z0-9_ (){}]{0,30}"),
            1..=5,
        )
    ) {
        let mut raw = String::from("// preamble\n");
        for (name, body) in &files {
            raw.push_str("// FILE: ");
            raw.push_str(name);
            raw.push('\n');
            raw.push_str(body);
            raw.push('\n');
        }
        let sections = split_kotlin_testdata_sections(&raw);
        prop_assert_eq!(sections.len(), files.len());
        for (sec, (name, body)) in sections.iter().zip(&files) {
            prop_assert_eq!(sec.kind, KotlinTestSectionKind::File);
            prop_assert_eq!(&sec.name, name);
            prop_assert_eq!(&sec.body, body);
        }
        let bundle = parse_kotlin_testdata(&raw, "default.kt");
        prop_assert_eq!(bundle.modules.len(), 1);
        prop_assert_eq!(bundle.modules[0].files.len(), files.len());
    }
}
