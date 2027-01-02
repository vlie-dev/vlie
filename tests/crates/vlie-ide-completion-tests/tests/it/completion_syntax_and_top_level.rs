// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `syntax.rs` and `top_level.rs`: syntax-only completion at
//! `OpenFilesParsed`/`FullyParsed` (Kotlin `Import`/`Qualified`,
//! `KT_CLASS_PARAM`, `KT_LAMBDA_PARAM`, `KT_FOR_STMT`, `CATCH_CLAUSE`, local
//! class/function visibility, Kotlin `annotation class`), and top-level
//! Kotlin completion (multiple overloads `(+N overloads)` & `written($0)`,
//! unnamed package, aliased extension on lambda receiver, clashing extension
//! rejection).

use rowan::TextSize;
use vlie_core::Language::{self, Java, Kotlin};
use vlie_ide_completion::completion::{CompletionItem, CompletionKind, Completions, completion};
use vlie_salsa::AvailabilityLevel::{FullSemantic, FullyParsed, OpenFilesParsed};
use vlie_salsa::{AvailabilityLevel, TestDb};

fn labels(found: &Completions) -> Vec<&str> {
    found.items.iter().map(|i| i.label.as_str()).collect()
}

fn at_level(level: AvailabilityLevel, language: Language, text: &str) -> Completions {
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::at_availability(level);
    let file = db.add_file_lang(&cleaned, language).0;
    db.seal_workspace();
    completion(db.db(), file, offset)
}

fn at_full(language: Language, others: &[(Language, &str)], text: &str) -> Completions {
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    for &(lang, src) in others {
        db.add_file_lang(src, lang);
    }
    let file = db.add_file_lang(&cleaned, language).0;
    db.seal_workspace();
    completion(db.db(), file, offset)
}

fn item_named<'a>(found: &'a Completions, label: &str) -> &'a CompletionItem {
    found
        .items
        .iter()
        .find(|i| i.label == label)
        .unwrap_or_else(|| panic!("expected {label:?} in {:?}", labels(found)))
}

#[test]
fn syntax_completion_returns_empty_incomplete_in_import_and_qualified_positions() {
    for level in [OpenFilesParsed, FullyParsed] {
        for (language, text) in [
            (Kotlin, "import foo.|"),
            (Kotlin, "fun f(x: Int) { x.| }"),
            (Kotlin, "fun f(x: Int?) { x?.| }"),
            (Kotlin, "fun f(x: Int) { x::| }"),
            (Java, "import foo.|"),
            (Java, "class A { void f(Object x) { x.| } }"),
            (Java, "class A { void f(Object x) { Object r = x::|; } }"),
        ] {
            let found = at_level(level, language, text);
            assert!(
                found.items.is_empty(),
                "{level:?} {language:?} {text}: {:?}",
                labels(&found)
            );
            assert!(found.incomplete, "{level:?} {language:?} {text}");
        }
    }
}

#[test]
fn syntax_completion_offers_kotlin_class_param_lambda_param_for_and_catch() {
    for level in [OpenFilesParsed, FullyParsed] {
        // KT_CLASS_PARAM as Property.
        let class_param = "class User(val userName: String) {\n    fun f() { userN| }\n}";
        let found_cp = at_level(level, Kotlin, class_param);
        assert!(found_cp.incomplete);
        let prop = item_named(&found_cp, "userName");
        assert_eq!(prop.kind, CompletionKind::Property);

        // KT_LAMBDA_PARAM as Parameter.
        let lambda_param = "fun f() {\n    val fn = { elemItem: Int -> elemI| }\n}";
        let found_lp = at_level(level, Kotlin, lambda_param);
        assert!(found_lp.incomplete);
        let lp = item_named(&found_lp, "elemItem");
        assert_eq!(lp.kind, CompletionKind::Parameter);

        // KT_FOR_STMT loop variable.
        let kt_for = "fun f(items: List<Int>) {\n    for (loopElem in items) { loopE| }\n}";
        let found_for = at_level(level, Kotlin, kt_for);
        assert!(found_for.incomplete);
        assert!(
            labels(&found_for).contains(&"loopElem"),
            "{level:?}: {:?}",
            labels(&found_for)
        );

        // Java CATCH_CLAUSE parameter.
        let java_catch = "class A { void f() { try {} catch (Exception caughtErr) { caughtE| } } }";
        let found_jc = at_level(level, Java, java_catch);
        assert!(found_jc.incomplete);
        let caught = item_named(&found_jc, "caughtErr");
        assert_eq!(caught.kind, CompletionKind::Parameter);

        // Java FOR_STMT and FOR_EACH_STMT variables.
        let java_for = "class A { void f(int[] xs) { for (int eachVal : xs) { eachV| } } }";
        let found_jf = at_level(level, Java, java_for);
        assert!(labels(&found_jf).contains(&"eachVal"));
    }
}

#[test]
fn syntax_completion_scopes_local_class_and_local_function_to_their_block() {
    for level in [OpenFilesParsed, FullyParsed] {
        let kotlin_in = "fun f() {\n\
            class LocalBox\n\
            fun localHelper() {}\n\
            local|\n\
        }";
        let found_in = at_level(level, Kotlin, kotlin_in);
        let in_names = labels(&found_in);
        assert!(in_names.contains(&"LocalBox"), "{level:?}: {in_names:?}");
        assert!(in_names.contains(&"localHelper"), "{level:?}: {in_names:?}");

        let kotlin_out = "fun f() {\n\
            if (true) {\n\
                class ScopedBox\n\
                fun scopedHelper() {}\n\
            }\n\
            scope|\n\
        }";
        let found_out = at_level(level, Kotlin, kotlin_out);
        let out_names = labels(&found_out);
        assert!(
            !out_names.contains(&"ScopedBox"),
            "local class must not leak outside its block: {out_names:?}"
        );
        assert!(
            !out_names.contains(&"scopedHelper"),
            "local function must not leak outside its block: {out_names:?}"
        );

        let kotlin_before = "fun f() {\n\
            late|\n\
            class LateBox\n\
        }";
        let found_before = at_level(level, Kotlin, kotlin_before);
        assert!(
            !labels(&found_before).contains(&"LateBox"),
            "local class declared after cursor must not be offered"
        );
    }
}

#[test]
fn syntax_completion_filters_annotations_for_kotlin_annotation_class_and_java_at_interface() {
    for level in [OpenFilesParsed, FullyParsed] {
        let kt = "annotation class CustomMark\n\
            class PlainClass\n\
            @|\n\
            class Target";
        let found_kt = at_level(level, Kotlin, kt);
        let kt_names = labels(&found_kt);
        assert!(kt_names.contains(&"CustomMark"), "{level:?}: {kt_names:?}");
        assert!(
            !kt_names.contains(&"PlainClass"),
            "regular Kotlin class must not appear after `@`: {kt_names:?}"
        );

        let java = "@interface JavaMark {}\n\
            class PlainJava {}\n\
            @|\n\
            class Target {}";
        let found_java = at_level(level, Java, java);
        let java_names = labels(&found_java);
        assert!(
            java_names.contains(&"JavaMark"),
            "{level:?}: {java_names:?}"
        );
        assert!(
            !java_names.contains(&"PlainJava"),
            "regular Java class must not appear after `@`: {java_names:?}"
        );
    }
}

#[test]
fn syntax_completion_type_position_offers_only_types_not_locals_or_keywords() {
    let kt = "class MyModel\n\
        fun myHelper() {}\n\
        fun f(x: my|) {}";
    let found = at_level(FullyParsed, Kotlin, kt);
    let names = labels(&found);
    assert!(names.contains(&"MyModel"), "{names:?}");
    assert!(!names.contains(&"myHelper"), "{names:?}");
    assert!(!names.contains(&"return"), "{names:?}");
}

#[test]
fn top_level_multiple_overloads_format_overload_count_and_generic_snippet() {
    let decls = "package math\n\
        fun clamp(x: Int): Int = x\n\
        fun clamp(x: Long): Long = x\n\
        fun clamp(x: Double): Double = x";
    let user = "package app\nfun f() { clam| }";
    let found = at_full(Kotlin, &[(Kotlin, decls)], user);
    let clamp = item_named(&found, "clamp");
    assert_eq!(clamp.kind, CompletionKind::Function);
    assert_eq!(clamp.import.as_deref(), Some("math.clamp"));
    assert_eq!(clamp.snippet.as_deref(), Some("clamp($0)"));
    let detail = clamp.detail.as_deref().expect("clamp detail");
    assert!(
        detail.contains("(+2 overloads)"),
        "3 overloads must show `(+2 overloads)`: {detail:?}"
    );
    assert!(
        detail.ends_with("(math)"),
        "packaged top-level detail must end with `(math)`: {detail:?}"
    );

    // Clashing overloaded function uses its qualified written name in snippet `written($0)`.
    let other_pkg = "package other\nfun clamp(x: Int): Int = x";
    let clash_user = "package app\nimport other.clamp\nfun f() { clam| }";
    let found_clash = at_full(Kotlin, &[(Kotlin, decls), (Kotlin, other_pkg)], clash_user);
    let qualified_clamp = found_clash
        .items
        .iter()
        .find(|i| i.insert.as_deref() == Some("math.clamp"))
        .expect("clashing math.clamp should insert qualified name");
    assert_eq!(qualified_clamp.snippet.as_deref(), Some("math.clamp($0)"));
}

#[test]
fn top_level_in_unnamed_package_omits_package_parentheses_in_detail() {
    let decls = "fun rootHelper(n: Int): Int = n\nval rootFlag: Boolean = true";
    let user = "fun main() { root| }";
    let found = at_full(Kotlin, &[(Kotlin, decls)], user);
    let helper = item_named(&found, "rootHelper");
    assert_eq!(helper.detail.as_deref(), Some("(n: Int): Int"));
    assert_eq!(helper.import, None);
    let flag = item_named(&found, "rootFlag");
    assert_eq!(flag.detail.as_deref(), Some("Boolean"));
    assert_eq!(flag.import, None);
}

#[test]
fn top_level_aliased_extension_is_offered_on_implicit_lambda_receiver() {
    let ext = "package ext\n\
        class Box\n\
        fun Box.decorate(): Int = 1";
    let user = "package app\n\
        import ext.Box\n\
        import ext.decorate as paint\n\
        fun scope(block: Box.() -> Unit) {}\n\
        fun main() {\n\
            scope {\n\
                pain|\n\
            }\n\
        }";
    let found = at_full(Kotlin, &[(Kotlin, ext)], user);
    let paint = item_named(&found, "paint");
    assert_eq!(paint.kind, CompletionKind::Function);
    assert_eq!(paint.import, None);
    assert_eq!(paint.snippet.as_deref(), Some("paint()"));
    assert!(
        !labels(&found).contains(&"decorate"),
        "aliased extension must appear under its alias, not original name"
    );
}

#[test]
fn top_level_clashing_extension_on_lambda_receiver_is_rejected() {
    // An extension cannot be written by its qualified name, so when another
    // import already holds its simple name, `top_level::Scope::reference` returns None.
    let ext_a = "package a\nclass Box\nfun Box.transform(): Int = 1";
    let ext_b = "package b\nfun transform(): Int = 2";
    let user = "package app\n\
        import a.Box\n\
        import b.transform\n\
        fun scope(block: Box.() -> Unit) {}\n\
        fun main() {\n\
            scope {\n\
                transfor|\n\
            }\n\
        }";
    let found = at_full(Kotlin, &[(Kotlin, ext_a), (Kotlin, ext_b)], user);
    // Only `b.transform` (the imported top-level function) should appear, NOT `a.transform` extension.
    let transforms: Vec<_> = found
        .items
        .iter()
        .filter(|i| i.label == "transform")
        .collect();
    assert_eq!(
        transforms.len(),
        1,
        "clashing extension a.transform must be rejected: {transforms:?}"
    );
    assert!(
        transforms[0]
            .detail
            .as_deref()
            .is_some_and(|d| d.contains("(b)")),
        "only imported b.transform should be offered: {:?}",
        transforms[0]
    );
}

#[test]
fn full_semantic_marks_non_truncated_result_as_complete() {
    let found = at_level(
        FullSemantic,
        Kotlin,
        "fun f() { val uniqueLocal = 1\n uniqueL| }",
    );
    assert!(!found.incomplete);
    assert_eq!(labels(&found), ["uniqueLocal"]);
}
