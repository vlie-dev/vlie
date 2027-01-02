// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API unit and property tests for fixture splitting, module graphs,
//! verdict eligibility, and `module-info.java` discovery (`fixture.rs`).

use proptest::prelude::*;
use vlie_core::Language;
use vlie_fixtures::{
    FixtureFile, SOURCE_PATH_DIR, build_modules, carries_javac_verdict, declared_module,
    split_multi_file_fixture,
};

#[test]
fn split_single_file_without_markers_preserves_content_and_default_language() {
    for (src, lang) in [
        ("class Foo {}", Language::Java),
        ("fun main() {}\n", Language::Kotlin),
        ("val x = 1\n", Language::KotlinScript),
        ("", Language::Java),
    ] {
        let files = split_multi_file_fixture(src, lang);
        assert_eq!(files.len(), 1, "input: {src:?}");
        assert_eq!(
            files[0],
            FixtureFile {
                name: None,
                language: lang,
                content: src.to_string(),
                module_id: None,
                module_deps: None,
                first_line: 0,
            },
            "input: {src:?}"
        );
    }
}

#[test]
fn split_multi_file_same_and_mixed_languages_tracks_names_and_first_lines() {
    let src = "\
// ===== file: A.java =====
class A {}
// ===== file: B.kt =====
class B
// ===== file: script.kts =====
val x = 1
// ===== file: data.txt =====
plain text
";
    let files = split_multi_file_fixture(src, Language::Java);
    assert_eq!(files.len(), 4);
    let summary: Vec<(Option<&str>, Language, &str, usize)> = files
        .iter()
        .map(|f| {
            (
                f.name.as_deref(),
                f.language,
                f.content.as_str(),
                f.first_line,
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (Some("A.java"), Language::Java, "class A {}\n", 1),
            (Some("B.kt"), Language::Kotlin, "class B\n", 3),
            (Some("script.kts"), Language::KotlinScript, "val x = 1\n", 5),
            (Some("data.txt"), Language::Java, "plain text\n", 7),
        ]
    );
}

#[test]
fn split_unknown_extension_and_extensionless_name_fall_back_to_default() {
    let src = "\
// ===== file: README =====
hello
// ===== file: config.properties =====
k=v
// ===== file: dir.java/notes.md =====
doc
";
    for default_lang in [Language::Java, Language::Kotlin, Language::KotlinScript] {
        let files = split_multi_file_fixture(src, default_lang);
        assert_eq!(files.len(), 3, "default: {default_lang:?}");
        for file in &files {
            assert_eq!(file.language, default_lang, "file: {:?}", file.name);
        }
    }
}

#[test]
fn split_reads_kts_file_as_kotlin_script_regardless_of_fixture_default() {
    let src = "// ===== file: A.kt =====\nclass A\n// ===== file: build.kts =====\nval a = A()\n";
    let files = split_multi_file_fixture(src, Language::Kotlin);
    assert_eq!(files[0].language, Language::Kotlin);
    assert_eq!(files[1].language, Language::KotlinScript);

    let from_java = split_multi_file_fixture(
        "// ===== file: retry.kts =====\nval retries = 3\n",
        Language::Java,
    );
    assert_eq!(from_java[0].language, Language::KotlinScript);
    assert!(!from_java[0].is_project_file());
    assert!(!carries_javac_verdict(&from_java, false));
}

#[test]
fn header_and_blank_lines_before_first_marker_are_dropped_not_emitted_as_file() {
    let src = "\
//! expect: none
//! release: 21

// ===== file: A.java =====
class A {}
";
    let files = split_multi_file_fixture(src, Language::Java);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name.as_deref(), Some("A.java"));
    assert_eq!(files[0].content, "class A {}\n");
    assert_eq!(files[0].first_line, 4);
}

#[test]
fn non_header_preamble_before_first_marker_is_preserved_as_unnamed_file() {
    let src = "\
// ordinary comment before first marker
class Preamble {}
// ===== file: A.java =====
class A {}
";
    let files = split_multi_file_fixture(src, Language::Java);
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].name, None);
    assert_eq!(files[0].first_line, 0);
    assert_eq!(
        files[0].content,
        "// ordinary comment before first marker\nclass Preamble {}\n"
    );
    assert_eq!(files[1].name.as_deref(), Some("A.java"));
    assert_eq!(files[1].first_line, 3);
    assert_eq!(files[1].content, "class A {}\n");
}

#[test]
fn comment_line_with_marker_prefix_but_wrong_suffix_is_regular_source() {
    let src = "\
// ===== file: A.java =====
// ===== file: not-a-marker ====
class A {}
";
    let files = split_multi_file_fixture(src, Language::Java);
    assert_eq!(files.len(), 1);
    assert!(
        files[0]
            .content
            .contains("// ===== file: not-a-marker ====")
    );
}

#[test]
fn marked_file_without_trailing_newline_receives_one() {
    let src = "// ===== file: A.java =====\nclass A {}";
    let files = split_multi_file_fixture(src, Language::Java);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].content, "class A {}\n");
}

#[test]
fn empty_embedded_file_at_end_or_between_markers_has_empty_content() {
    let src = "// ===== file: Empty1.java =====\n// ===== file: Empty2.java =====\n";
    let files = split_multi_file_fixture(src, Language::Java);
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].name.as_deref(), Some("Empty1.java"));
    assert_eq!(files[0].content, "");
    assert_eq!(files[0].first_line, 1);
    assert_eq!(files[1].name.as_deref(), Some("Empty2.java"));
    assert_eq!(files[1].content, "");
    assert_eq!(files[1].first_line, 2);
}

#[test]
fn marked_files_preserve_crlf_and_lf_line_endings_and_module_tags() {
    let source = "//! expect: none\r\n// ===== file: A.java =====\r\n\
                  // MODULE: :a -> :b\r\nclass A {\r\n}\n\
                  // ===== file: B.java =====\nclass B {}\n\r\n";
    let files = split_multi_file_fixture(source, Language::Java);
    let read: Vec<(Option<&str>, &str, usize)> = files
        .iter()
        .map(|file| (file.name.as_deref(), file.content.as_str(), file.first_line))
        .collect();
    assert_eq!(
        read,
        [
            (Some("A.java"), "class A {\r\n}\n", 3),
            (Some("B.java"), "class B {}\n\r\n", 6),
        ]
    );
    assert_eq!(files[0].module_id.as_deref(), Some(":a"));
    assert_eq!(files[0].module_deps, Some(vec![":b".to_owned()]));
    assert_eq!(files[1].module_id, None);
    assert_eq!(files[1].module_deps, None);
}

#[test]
fn split_reads_module_tags_with_unstated_empty_and_multiple_dependencies() {
    let src = "\
// ===== file: A.kt =====
// MODULE: lib
class A
// ===== file: B.kt =====
// MODULE: core ->
class B
// ===== file: C.kt =====
// MODULE: app ->  core , , lib ,
class C
// ===== file: D.kt =====
class D
// MODULE: not-at-file-start
";
    let files = split_multi_file_fixture(src, Language::Kotlin);
    assert_eq!(files.len(), 4);
    assert_eq!(files[0].module_id.as_deref(), Some("lib"));
    assert_eq!(files[0].module_deps, None);
    assert_eq!(files[0].first_line, 2);

    assert_eq!(files[1].module_id.as_deref(), Some("core"));
    assert_eq!(files[1].module_deps, Some(Vec::new()));
    assert_eq!(files[1].first_line, 5);

    assert_eq!(files[2].module_id.as_deref(), Some("app"));
    assert_eq!(
        files[2].module_deps,
        Some(vec!["core".to_string(), "lib".to_string()])
    );
    assert_eq!(files[2].first_line, 8);

    // A `// MODULE:` line after code is ordinary source, not a module tag.
    assert_eq!(files[3].module_id, None);
    assert!(files[3].content.contains("// MODULE: not-at-file-start"));
}

#[test]
#[should_panic(expected = "malformed `// MODULE` marker")]
fn split_rejects_module_tag_missing_colon() {
    split_multi_file_fixture(
        "// ===== file: A.kt =====\n// MODULE lib\nclass A\n",
        Language::Kotlin,
    );
}

#[test]
#[should_panic(expected = "malformed `// MODULE:` marker (empty module id)")]
fn split_rejects_module_tag_with_whitespace_only_id() {
    split_multi_file_fixture(
        "// ===== file: A.kt =====\n// MODULE:    \nclass A\n",
        Language::Kotlin,
    );
}

#[test]
#[should_panic(expected = "malformed `// MODULE:` marker (empty module id)")]
fn split_rejects_module_tag_with_empty_id_before_arrow() {
    split_multi_file_fixture(
        "// ===== file: A.kt =====\n// MODULE:   -> :dep\nclass A\n",
        Language::Kotlin,
    );
}

#[test]
fn carries_javac_verdict_covers_pure_java_mixed_and_kotlin_boundaries() {
    let java =
        split_multi_file_fixture("// ===== file: A.java =====\nclass A {}\n", Language::Java);
    let kotlin = split_multi_file_fixture("class K\n", Language::Kotlin);
    let mixed_ending_java = split_multi_file_fixture(
        "// ===== file: k/K.kt =====\nclass K\n// ===== file: A.java =====\nclass A {}\n",
        Language::Java,
    );
    let mixed_ending_kotlin = split_multi_file_fixture(
        "// ===== file: A.java =====\nclass A {}\n// ===== file: k/K.kt =====\nclass K\n",
        Language::Java,
    );
    let mixed_with_script = split_multi_file_fixture(
        "// ===== file: s.kts =====\nval x = 1\n// ===== file: A.java =====\nclass A {}\n",
        Language::Java,
    );

    assert!(carries_javac_verdict(&java, false));
    assert!(carries_javac_verdict(&java, true));
    assert!(carries_javac_verdict(&[], false));

    assert!(!carries_javac_verdict(&kotlin, false));
    assert!(!carries_javac_verdict(&kotlin, true));

    assert!(!carries_javac_verdict(&mixed_ending_java, false));
    assert!(carries_javac_verdict(&mixed_ending_java, true));

    assert!(!carries_javac_verdict(&mixed_ending_kotlin, false));
    assert!(!carries_javac_verdict(&mixed_ending_kotlin, true));

    assert!(!carries_javac_verdict(&mixed_with_script, false));
    assert!(!carries_javac_verdict(&mixed_with_script, true));
}

#[test]
fn build_modules_topologically_orders_diamond_and_deduplicates_module_files() {
    let src = "\
// ===== file: D1.java =====
// MODULE: :d -> :b, :c
class D1 {}
// ===== file: D2.java =====
// MODULE: :d -> :b, :c
class D2 {}
// ===== file: C.java =====
// MODULE: :c -> :a
class C {}
// ===== file: B.java =====
// MODULE: :b -> :a
class B {}
// ===== file: A.java =====
// MODULE: :a ->
class A {}
";
    let files = split_multi_file_fixture(src, Language::Java);
    let ordered = build_modules(&files).expect("valid DAG");
    let names: Vec<&str> = ordered.iter().map(|(id, _)| *id).collect();
    assert_eq!(names, vec![":a", ":c", ":b", ":d"]);
    assert_eq!(ordered[0].1, Vec::<&str>::new());
    assert_eq!(ordered[3].1, vec![":b", ":c"]);
}

#[test]
fn build_modules_returns_none_for_missing_deps_unstated_edges_or_cycles() {
    let order = |source: &str| {
        let files = split_multi_file_fixture(source, Language::Java);
        build_modules(&files).map(|order| {
            order
                .into_iter()
                .map(|(module, _)| module.to_string())
                .collect::<Vec<_>>()
        })
    };
    let b = "// ===== file: B.java =====\n// MODULE: :b -> :a\nclass B {}\n";
    let a = "// ===== file: A.java =====\n// MODULE: :a ->\nclass A {}\n";
    assert_eq!(
        order(&format!("{b}{a}")),
        Some(vec![":a".to_string(), ":b".to_string()])
    );
    for (case, other) in [
        ("missing dependency", ""),
        (
            "file with no module",
            "// ===== file: A.java =====\nclass A {}\n",
        ),
        (
            "unstated dependency list",
            "// ===== file: A.java =====\n// MODULE: :a\nclass A {}\n",
        ),
        (
            "two-node cycle",
            "// ===== file: A.java =====\n// MODULE: :a -> :b\nclass A {}\n",
        ),
        (
            "self-cycle",
            "// ===== file: A.java =====\n// MODULE: :a -> :a\nclass A {}\n",
        ),
    ] {
        assert_eq!(order(&format!("{b}{other}")), None, "case: {case}");
    }
    // An empty file list has an empty valid module graph.
    assert_eq!(build_modules(&[]), Some(Vec::new()));
}

#[test]
fn declared_module_ignores_line_and_block_comments_and_handles_modifiers() {
    let source = "// ===== file: module-info.java =====\n// MODULE: :app\n\
                  // a module fake.line\n/** The module fake.doc\n * many. */\n\
                  open /* module fake.block */ module a.b{ }\n";
    let files = split_multi_file_fixture(source, Language::Java);
    assert_eq!(declared_module(&files, ":app"), Some("a.b"));

    // Unterminated block comment hides everything after it.
    let unterminated = "// ===== file: module-info.java =====\n// MODULE: :app\n/* module c";
    let files = split_multi_file_fixture(unterminated, Language::Java);
    assert_eq!(declared_module(&files, ":app"), None);

    // Line comment at EOF with no trailing newline hides nothing before it and hides itself.
    let eof_comment = "// ===== file: module-info.java =====\n// MODULE: :app\n// module eof";
    let files = split_multi_file_fixture(eof_comment, Language::Java);
    assert_eq!(declared_module(&files, ":app"), None);

    // `/*` inside a line comment does not start a block comment, and `//` inside a
    // block comment does not swallow the closing `*/`.
    let nested_delims = "\
// ===== file: src/module-info.java =====
// MODULE: :m
// /* not a block comment
/* // still a block comment */
module real.mod {
}
";
    let files = split_multi_file_fixture(nested_delims, Language::Java);
    assert_eq!(declared_module(&files, ":m"), Some("real.mod"));
}

#[test]
fn declared_module_requires_exact_module_info_filename_and_matching_module_id() {
    let source = "\
// The test root repeats the module name of the main one.
// ===== file: a/module-info.java =====
// MODULE: :main ->
module a.b { exports p; } // the module every test reads
// ===== file: fake-module-info.java =====
// MODULE: :fake ->
module should.not.match {}
// ===== file: b/module-info.java =====
// MODULE: :empty ->
module
";
    let files = split_multi_file_fixture(source, Language::Java);
    assert_eq!(declared_module(&files, ":main"), Some("a.b"));
    assert_eq!(declared_module(&files, ":test"), None);
    assert_eq!(declared_module(&files, ":fake"), None);
    assert_eq!(declared_module(&files, ":empty"), None);
}

#[test]
fn source_path_dir_constant_matches_on_source_path_predicate() {
    assert_eq!(SOURCE_PATH_DIR, "sourcepath/");
    let src = format!(
        "// ===== file: {SOURCE_PATH_DIR}p/Dep.java =====\npackage p; class Dep {{}}\n\
         // ===== file: sourcepath_other/A.java =====\nclass A {{}}\n"
    );
    let files = split_multi_file_fixture(&src, Language::Java);
    assert!(files[0].on_source_path());
    assert!(!files[1].on_source_path());
    assert!(!split_multi_file_fixture("class Plain {}", Language::Java)[0].on_source_path());
}

proptest! {
    #[test]
    fn split_multi_file_preserves_every_file_name_and_line_count(
        entries in prop::collection::vec(
            (
                "[a-zA-Z0-9_]{1,8}\\.(java|kt|kts)",
                prop::collection::vec("[a-zA-Z0-9_ ;{}()]{0,30}", 1..=5),
            ),
            1..=5,
        )
    ) {
        let mut fixture = String::from("//! expect: none\n");
        for (name, lines) in &entries {
            fixture.push_str("// ===== file: ");
            fixture.push_str(name);
            fixture.push_str(" =====\n");
            for line in lines {
                fixture.push_str(line);
                fixture.push('\n');
            }
        }
        let split = split_multi_file_fixture(&fixture, Language::Java);
        prop_assert_eq!(split.len(), entries.len());
        let mut expected_line = 2usize; // 1 header line + 1 marker line
        for (file, (name, lines)) in split.iter().zip(&entries) {
            prop_assert_eq!(file.name.as_deref(), Some(name.as_str()));
            prop_assert_eq!(file.first_line, expected_line);
            let expected_content: String = lines.iter().map(|l| format!("{l}\n")).collect();
            prop_assert_eq!(&file.content, &expected_content);
            expected_line += lines.len() + 1;
        }
    }
}
