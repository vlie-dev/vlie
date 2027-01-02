// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API unit tests for `parse_kotlin_testdata`, `KotlinTestBundle`,
//! `KotlinTestModule`, `KotlinTestFile`, path sanitization, module header
//! groups, and multiplatform fragment classification (`kotlin_testdata.rs`).

use vlie_core::Language;
use vlie_fixtures::{KotlinTestBundle, parse_kotlin_testdata};

#[test]
fn single_file_testdata_creates_main_module_and_skips_kts() {
    let kt = parse_kotlin_testdata("fun f() = <!ERR!>1<!>\n", "sample.kt");
    assert!(!kt.is_empty());
    assert!(kt.has_kotlin());
    assert!(!kt.has_java());
    assert!(!kt.is_mixed());
    assert!(kt.modules.iter().all(|m| m.refines.is_empty()));
    assert!(!kt.has_non_jvm_platform_fragment());
    assert_eq!(kt.modules.len(), 1);
    assert_eq!(kt.modules[0].name, "main");
    assert_eq!(kt.modules[0].files.len(), 1);
    assert_eq!(kt.modules[0].files[0].name, "sample.kt");
    assert_eq!(kt.modules[0].files[0].language, Language::Kotlin);
    assert_eq!(kt.modules[0].files[0].content, "fun f() = 1\n");

    let kts = parse_kotlin_testdata("val x = 1\n", "script.kts");
    assert!(kts.is_empty());
    assert!(!kts.has_kotlin());
    assert!(!kts.has_java());
    assert!(kts.modules.is_empty());
}

#[test]
fn mixed_multifile_testdata_strips_kotlin_markers_and_preserves_java_verbatim() {
    let raw = "\
// FILE: JavaInterface.java
public interface JavaInterface {
    // <!NOT_STRIPPED!> kept in Java
    default String test() { return \"<!OK!>\"; }
}
// FILE: Main.kt
interface K : JavaInterface {
    fun f() { <!UNRESOLVED_REFERENCE!>missing<!>() }
}
// FILE: ignored.kts
val script = 1
// FILE: ignored.txt
plain text
";
    let bundle = parse_kotlin_testdata(raw, "test.kt");
    assert!(bundle.has_java());
    assert!(bundle.has_kotlin());
    assert!(bundle.is_mixed());
    assert!(!bundle.is_empty());
    assert_eq!(bundle.modules.len(), 1);
    assert_eq!(bundle.modules[0].name, "main");
    assert_eq!(bundle.modules[0].files.len(), 2);
    assert_eq!(bundle.modules[0].files[0].name, "JavaInterface.java");
    assert_eq!(bundle.modules[0].files[0].language, Language::Java);
    assert!(
        bundle.modules[0].files[0]
            .content
            .contains("<!NOT_STRIPPED!>")
    );
    assert_eq!(bundle.modules[0].files[1].name, "Main.kt");
    assert_eq!(bundle.modules[0].files[1].language, Language::Kotlin);
    assert!(!bundle.modules[0].files[1].content.contains("<!"));
}

#[test]
fn file_names_are_sanitized_against_backslashes_traversal_and_leading_slashes() {
    let raw = "\
// FILE: ..\\pkg\\.\\sub\\A.kt
class A
// FILE: /../../dir//B.java
class B {}
";
    let bundle = parse_kotlin_testdata(raw, "test.kt");
    assert_eq!(bundle.modules[0].files[0].name, "pkg/sub/A.kt");
    assert_eq!(bundle.modules[0].files[1].name, "dir/B.java");
}

#[test]
fn module_body_code_creates_synthetic_file_while_comment_only_body_does_not() {
    let raw = "\
// MODULE: emptyMod
// just a comment

// MODULE: codeMod
// leading comment
val x = <!ERR!>1<!>
// MODULE: fileMod
// comment before file
// FILE: Explicit.kt
class Explicit
";
    let bundle = parse_kotlin_testdata(raw, "test.kt");
    // `emptyMod` has neither files nor refines relationships so it is pruned.
    let names: Vec<&str> = bundle.modules.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, vec!["codeMod", "fileMod"]);

    assert_eq!(bundle.modules[0].files.len(), 1);
    assert_eq!(bundle.modules[0].files[0].name, "codeMod.kt");
    assert_eq!(bundle.modules[0].files[0].language, Language::Kotlin);
    assert!(bundle.modules[0].files[0].content.contains("val x = 1"));
    assert!(!bundle.modules[0].files[0].content.contains("<!"));

    assert_eq!(bundle.modules[1].files.len(), 1);
    assert_eq!(bundle.modules[1].files[0].name, "Explicit.kt");
}

#[test]
fn module_headers_parse_deps_friends_refines_dedup_and_edge_shapes() {
    let raw = "\
// MODULE: m0
// FILE: m0.kt
class M0
// MODULE: m1(m0, m0)
// FILE: m1.kt
class M1
// MODULE: m2()(m0, m1, m0)
// FILE: m2.kt
class M2
// MODULE: m3()()(m0, m1)
// FILE: m3.kt
class M3
// MODULE: m4(m0)(m1)()
// FILE: m4.kt
class M4
// MODULE: m5(m0)()(m1)
// FILE: m5.kt
class M5
// MODULE: m6()(m0)(m1)
// FILE: m6.kt
class M6
// MODULE: m7(m0 m1)(m2)(m3, m4)
// FILE: m7.kt
class M7
// MODULE: m8()()()
// FILE: m8.kt
class M8
// MODULE: (m0)
// FILE: anon.kt
class Anon
// MODULE: unclosed(m0
// FILE: unclosed.kt
class Unclosed
";
    let bundle = parse_kotlin_testdata(raw, "groups.kt");
    assert!(bundle.modules.iter().any(|m| !m.refines.is_empty()));
    assert!(!bundle.has_non_jvm_platform_fragment());
    assert_eq!(bundle.modules.len(), 11);

    let check = |idx: usize, name: &str, deps: &[&str], friends: &[&str], refines: &[&str]| {
        let m = &bundle.modules[idx];
        assert_eq!(m.name, name, "idx {idx}");
        assert_eq!(m.deps, deps, "idx {idx} deps");
        assert_eq!(m.friends, friends, "idx {idx} friends");
        assert_eq!(m.refines, refines, "idx {idx} refines");
    };
    check(0, "m0", &[], &[], &[]);
    check(1, "m1", &["m0"], &[], &[]);
    check(2, "m2", &[], &["m0", "m1"], &[]);
    check(3, "m3", &[], &[], &["m0", "m1"]);
    check(4, "m4", &["m0"], &["m1"], &[]);
    check(5, "m5", &["m0"], &[], &["m1"]);
    check(6, "m6", &[], &["m0"], &["m1"]);
    check(7, "m7", &["m0", "m1"], &["m2"], &["m3", "m4"]);
    check(8, "m8", &[], &[], &[]);
    // Empty name before `(` defaults to `"main"`.
    check(9, "main", &["m0"], &[], &[]);
    // Unclosed `(` yields empty deps without panicking.
    check(10, "unclosed", &[], &[], &[]);
}

#[test]
fn empty_kmp_fragments_are_retained_on_both_sides_of_refines_edges() {
    let raw = "\
// MODULE: emptyCommon
// MODULE: platform()()(emptyCommon)
// MODULE: emptyPlatform()()(platform)
";
    let bundle = parse_kotlin_testdata(raw, "kmp.kt");
    assert!(bundle.modules.iter().any(|m| !m.refines.is_empty()));
    assert!(bundle.is_empty());
    let names: Vec<&str> = bundle.modules.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, vec!["emptyCommon", "platform", "emptyPlatform"]);
    assert_eq!(bundle.modules[1].refines, vec!["emptyCommon"]);
    assert_eq!(bundle.modules[2].refines, vec!["platform"]);
}

#[test]
fn has_non_jvm_platform_fragment_recognizes_every_non_jvm_token_and_boundary() {
    // Non-JVM platform names without `refines` do NOT trigger `has_non_jvm_platform_fragment`.
    let non_kmp = "// MODULE: m2-js\n// FILE: a.kt\nclass A\n";
    assert!(!parse_kotlin_testdata(non_kmp, "a.kt").has_non_jvm_platform_fragment());

    for fragment in [
        "m2-js",
        "m2_js",
        "commonJS",
        "js",
        "m2-native",
        "m2-wasm",
        "wasmJs",
        "wasmWasi",
        "iosMain",
        "m2_macos",
        "linuxX64",
        "mingwX64",
        "tvosArm64",
        "watchosX64",
    ] {
        let raw = format!(
            "// MODULE: common\nexpect class A\n// MODULE: {fragment}()()(common)\nactual class A\n"
        );
        let bundle = parse_kotlin_testdata(&raw, "kmp.kt");
        assert!(
            bundle.has_non_jvm_platform_fragment(),
            "expected non-JVM fragment for {fragment:?}"
        );
    }

    for jvm_fragment in ["m2-jvm", "jvmMain", "intermediate", "androidJvm", "json"] {
        let raw = format!(
            "// MODULE: common\nexpect class A\n// MODULE: {jvm_fragment}()()(common)\nactual class A\n"
        );
        let bundle = parse_kotlin_testdata(&raw, "kmp.kt");
        assert!(
            !bundle.has_non_jvm_platform_fragment(),
            "unexpected non-JVM classification for {jvm_fragment:?}"
        );
    }

    // Default bundle is empty and not mixed.
    let empty = KotlinTestBundle::default();
    assert!(empty.is_empty());
    assert!(!empty.is_mixed());
    assert!(empty.modules.iter().all(|m| m.refines.is_empty()));
    assert!(!empty.has_non_jvm_platform_fragment());
}
