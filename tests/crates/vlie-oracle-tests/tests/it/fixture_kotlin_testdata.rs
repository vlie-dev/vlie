// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod tests {
    use vlie_core::Language;
    use vlie_fixtures::{
        KotlinTestSectionKind, parse_kotlin_testdata, split_kotlin_testdata_sections,
        strip_kotlin_diagnostic_markers,
    };

    #[test]
    fn strips_kotlin_diagnostic_markers_preserving_lines() {
        let src = "fun f() {\n    val x: Int = <!INITIALIZER_TYPE_MISMATCH!>\"a\"<!>\n}\n";
        assert_eq!(
            strip_kotlin_diagnostic_markers(src),
            "fun f() {\n    val x: Int = \"a\"\n}\n"
        );
        assert_eq!(strip_kotlin_diagnostic_markers("a <!B"), "a <!B");
    }

    #[test]
    fn parses_mixed_multifile_test_and_directives() {
        let raw = "\
// LANGUAGE: +AllowSuperCallToJavaInterface, -ContextReceivers
// LANGUAGE_VERSION: 2.1
// JVM_TARGET: 17
// FILE: JavaInterface.java
public interface JavaInterface {
    default String test() { return \"OK\"; }
}
// FILE: Main.kt
interface K : JavaInterface {
    fun f() { <!UNRESOLVED_REFERENCE!>missing<!>() }
}
";
        let bundle = parse_kotlin_testdata(raw, "test.kt");
        assert!(bundle.directives.is_jvm_compatible());
        assert!(bundle.is_mixed());
        assert_eq!(
            bundle.directives.kotlinc_args(),
            vec![
                "-language-version",
                "2.1",
                "-jvm-target",
                "17",
                "-XXLanguage:+AllowSuperCallToJavaInterface",
                "-XXLanguage:-ContextReceivers",
            ]
        );
        assert_eq!(bundle.modules.len(), 1);
        assert_eq!(bundle.modules[0].files.len(), 2);
        assert_eq!(bundle.modules[0].files[0].language, Language::Java);
        assert_eq!(bundle.modules[0].files[1].language, Language::Kotlin);
        assert!(!bundle.modules[0].files[1].content.contains("<!"));
    }

    #[test]
    fn section_kind_comes_from_the_header_not_the_name() {
        let raw =
            "// FILE: MODULE:A.kt\nclass A\n// FILE: B.kt\nclass B\n// MODULE: m(lib)\nval m = 1\n";
        let sections = split_kotlin_testdata_sections(raw);
        let kinds: Vec<(KotlinTestSectionKind, &str, &str)> = sections
            .iter()
            .map(|s| (s.kind, s.name.as_str(), s.body.as_str()))
            .collect();
        assert_eq!(
            kinds,
            vec![
                (KotlinTestSectionKind::File, "MODULE:A.kt", "class A"),
                (KotlinTestSectionKind::File, "B.kt", "class B"),
                (KotlinTestSectionKind::Module, "m(lib)", "val m = 1"),
            ]
        );
        let bundle = parse_kotlin_testdata(raw, "test.kt");
        assert_eq!(bundle.modules[0].name, "main");
        assert_eq!(bundle.modules[0].files.len(), 2);
        assert_eq!(bundle.modules[1].name, "m");
    }

    #[test]
    fn parses_multi_module_friend_and_normal_deps() {
        let raw = "\
// MODULE: m1
// FILE: a.kt
internal class A
// MODULE: m2()(m1)
// FILE: b.kt
fun f(a: A) = a
// MODULE: m3(m1, m2)
// FILE: c.kt
fun g() {}
";
        let bundle = parse_kotlin_testdata(raw, "test.kt");
        assert!(!bundle.is_mixed());
        assert!(!bundle.has_refines());
        assert_eq!(bundle.modules.len(), 3);
        assert_eq!(bundle.modules[0].name, "m1");
        assert!(bundle.modules[0].deps.is_empty());
        assert!(bundle.modules[0].friends.is_empty());
        assert!(bundle.modules[0].refines.is_empty());
        assert_eq!(bundle.modules[1].name, "m2");
        assert!(bundle.modules[1].deps.is_empty());
        assert_eq!(bundle.modules[1].friends, vec!["m1"]);
        assert!(bundle.modules[1].refines.is_empty());
        assert_eq!(bundle.modules[2].name, "m3");
        assert_eq!(bundle.modules[2].deps, vec!["m1", "m2"]);
        assert!(bundle.modules[2].friends.is_empty());
        assert!(bundle.modules[2].refines.is_empty());
    }

    #[test]
    fn parses_module_header_deps_friends_and_refines_groups() {
        let raw = "\
// MODULE: m0
// FILE: m0.kt
class M0
// MODULE: m1(m0)
// FILE: m1.kt
class M1
// MODULE: m2()(m0, m1)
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
// MODULE: m7(m0, m1)(m2)(m3, m4)
// FILE: m7.kt
class M7
// MODULE: m8()()()
// FILE: m8.kt
class M8
";
        let bundle = parse_kotlin_testdata(raw, "groups.kt");
        assert!(bundle.has_refines());
        assert!(!bundle.has_non_jvm_platform_fragment());
        assert_eq!(bundle.modules.len(), 9);
        let check = |idx: usize, name: &str, deps: &[&str], friends: &[&str], refines: &[&str]| {
            let m = &bundle.modules[idx];
            assert_eq!(m.name, name);
            assert_eq!(m.deps, deps);
            assert_eq!(m.friends, friends);
            assert_eq!(m.refines, refines);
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
    }

    #[test]
    fn retains_empty_kmp_fragment_modules_and_detects_non_jvm_fragments() {
        let empty_platform = "\
// MODULE: common
// FILE: common.kt
expect class Missing
// MODULE: platform()()(common)
";
        let bundle = parse_kotlin_testdata(empty_platform, "empty_platform.kt");
        assert!(bundle.has_refines());
        assert!(!bundle.has_non_jvm_platform_fragment());
        assert_eq!(bundle.modules.len(), 2);
        assert_eq!(bundle.modules[0].name, "common");
        assert_eq!(bundle.modules[1].name, "platform");
        assert_eq!(bundle.modules[1].refines, vec!["common"]);
        assert!(bundle.modules[1].files.is_empty());

        for non_jvm in [
            "// MODULE: m1-common\nexpect class A\n// MODULE: m2-js()()(m1-common)\nactual class A\n",
            "// MODULE: common\nexpect class A\n// MODULE: commonJS()()(common)\nactual class A\n",
            "// MODULE: common\nexpect class A\n// MODULE: js()()(common)\nactual class A\n",
            "// MODULE: m1-common\nexpect class A\n// MODULE: m2-native()()(m1-common)\nactual class A\n",
            "// MODULE: m1-common\nexpect class A\n// MODULE: wasmJs()()(m1-common)\nactual class A\n",
        ] {
            let b = parse_kotlin_testdata(non_jvm, "non_jvm.kt");
            assert!(
                b.has_non_jvm_platform_fragment(),
                "expected non-JVM: {non_jvm}"
            );
        }

        let jvm = "\
// MODULE: m1-common
expect class A
// MODULE: intermediate()()(m1-common)
// MODULE: m2-jvm()()(intermediate)
actual class A
";
        let b = parse_kotlin_testdata(jvm, "jvm.kt");
        assert!(b.has_refines());
        assert!(!b.has_non_jvm_platform_fragment());
    }

    #[test]
    fn detects_non_jvm_target_backends() {
        let js_only = "// TARGET_BACKEND: JS_IR\nfun main() {}\n";
        assert!(
            !parse_kotlin_testdata(js_only, "a.kt")
                .directives
                .is_jvm_compatible()
        );

        let jvm = "// TARGET_BACKEND: JVM_IR\nfun main() {}\n";
        assert!(
            parse_kotlin_testdata(jvm, "a.kt")
                .directives
                .is_jvm_compatible()
        );
    }
}
