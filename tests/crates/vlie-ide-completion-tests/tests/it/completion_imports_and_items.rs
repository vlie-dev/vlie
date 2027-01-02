// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `imports.rs` and `items.rs`: Java star imports, workspace
//! member types vs package modules, unnamed vs named packages, Kotlin
//! backtick-escaped FQN offers, `method_snippet` special-character escaping,
//! Kotlin file facade function vs property kinds, and Java `array_members`
//! expected-type scoring.

use rowan::TextSize;
use vlie_core::Language::{self, Java, Kotlin};
use vlie_ide_completion::completion::{CompletionItem, CompletionKind, Completions, completion};
use vlie_salsa::TestDb;

fn labels(found: &Completions) -> Vec<&str> {
    found.items.iter().map(|i| i.label.as_str()).collect()
}

fn at_cursor(language: Language, others: &[(Language, &str)], text: &str) -> Completions {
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
fn java_star_import_brings_package_types_in_scope_without_reimport() {
    let target = "package q;\npublic class Alpha {}\npublic class Beta {}";
    let with_star = at_cursor(
        Java,
        &[(Java, target)],
        "package p;\nimport q.*;\nclass Host { Alp| x; }",
    );
    let alpha = item_named(&with_star, "Alpha");
    assert_eq!(alpha.import, None);
    assert_eq!(alpha.insert, None);

    let without_star = at_cursor(
        Java,
        &[(Java, target)],
        "package p;\nclass Host { Alp| x; }",
    );
    let alpha_remote = item_named(&without_star, "Alpha");
    assert_eq!(alpha_remote.import.as_deref(), Some("q.Alpha"));
    assert!(
        alpha.score > alpha_remote.score,
        "star-imported type must outscore unimported type"
    );
}

#[test]
fn import_offers_workspace_member_types_separately_from_package_modules() {
    let nested = "package p;\npublic class Outer { public static class Inner {} }";
    let subpkg = "package p.sub;\npublic class Leaf {}";

    let under_p = at_cursor(Java, &[(Java, nested), (Java, subpkg)], "import p.|");
    let outer = item_named(&under_p, "Outer");
    assert_eq!(outer.kind, CompletionKind::Class);
    let sub = item_named(&under_p, "sub");
    assert_eq!(sub.kind, CompletionKind::Module);
    assert!(
        !labels(&under_p).contains(&"Inner"),
        "nested type must not appear directly under package p.: {:?}",
        labels(&under_p)
    );

    let under_outer = at_cursor(Java, &[(Java, nested), (Java, subpkg)], "import p.Outer.|");
    let inner = item_named(&under_outer, "Inner");
    assert_eq!(inner.kind, CompletionKind::Class);
    assert_eq!(inner.detail.as_deref(), Some("p.Outer.Inner"));
}

#[test]
fn unnamed_package_vs_named_package_clashing_type_offers() {
    // Named package cannot import a top-level class from the unnamed package.
    let unnamed = "public class RootWidget {}";
    let from_named = at_cursor(
        Java,
        &[(Java, unnamed)],
        "package app;\nclass Host { RootWid| x; }",
    );
    assert!(
        !labels(&from_named).contains(&"RootWidget"),
        "named Java package must not offer unnamed-package type: {:?}",
        labels(&from_named)
    );

    // Another file in the unnamed package sees RootWidget directly without import.
    let from_unnamed = at_cursor(Java, &[(Java, unnamed)], "class Host { RootWid| x; }");
    let widget = item_named(&from_unnamed, "RootWidget");
    assert_eq!(widget.import, None);
    assert_eq!(widget.insert, None);

    // In Kotlin, a named package CAN import an unnamed-package type.
    let from_kotlin_named = at_cursor(
        Kotlin,
        &[(Java, unnamed)],
        "package app\nfun f(x: RootWid|) {}",
    );
    let kt_widget = item_named(&from_kotlin_named, "RootWidget");
    assert_eq!(kt_widget.import.as_deref(), Some("RootWidget"));
}

#[test]
fn kotlin_imports_offer_backtick_escapes_keyword_package_and_class_segments() {
    let java_in_kw_pkg = "package in.is;\npublic class Widget {}";
    let kotlin = "package app\nfun f(x: Widg|) {}";
    let found = at_cursor(Kotlin, &[(Java, java_in_kw_pkg)], kotlin);
    let widget = item_named(&found, "Widget");
    assert_eq!(widget.import.as_deref(), Some("`in`.`is`.Widget"));

    // Clashing name in keyword package falls back to backtick-escaped qualified insert.
    let clash = "package other\nclass Widget";
    let kotlin_clash = "package app\nimport other.Widget\nfun f(x: Widg|) {}";
    let found_clash = at_cursor(
        Kotlin,
        &[(Java, java_in_kw_pkg), (Kotlin, clash)],
        kotlin_clash,
    );
    let clashing = found_clash
        .items
        .iter()
        .find(|i| i.detail.as_deref() == Some("in.is.Widget"))
        .expect("clashing Widget from in.is package");
    assert_eq!(clashing.import, None);
    assert_eq!(clashing.insert.as_deref(), Some("`in`.`is`.Widget"));
}

#[test]
fn kotlin_aliased_type_import_uses_alias_without_import_edit() {
    let decl = "package q\nclass LongServiceName";
    let user = "package p\nimport q.LongServiceName as Svc\nfun f(x: Sv|) {}";
    let found = at_cursor(Kotlin, &[(Kotlin, decl)], user);
    let svc = item_named(&found, "Svc");
    assert_eq!(svc.import, None);
    assert_eq!(svc.insert, None);
    assert_eq!(svc.detail.as_deref(), Some("q.LongServiceName"));
    assert!(
        !labels(&found).contains(&"LongServiceName"),
        "aliased type must not duplicate under original simple name"
    );
}

#[test]
fn method_snippet_escapes_dollar_closing_brace_and_backslash_in_parameter_names() {
    // Java allows `$` in parameter names.
    let java = "class Api {\n\
        void send(int a$b, String $c) {}\n\
        void f() { this.sen| }\n\
    }";
    let found_java = at_cursor(Java, &[], java);
    let send = item_named(&found_java, "send");
    assert_eq!(send.snippet.as_deref(), Some("send(${1:ab}, ${2:c})$0"));

    // Kotlin backtick-quoted parameters can contain `$`, `}`, and `\`.
    let kotlin = "class Api {\n\
        fun push(`a$b`: Int, `c}d`: Int, `e\\f`: Int) {}\n\
        fun f() { this.pus| }\n\
    }";
    let found_kt = at_cursor(Kotlin, &[], kotlin);
    let push = item_named(&found_kt, "push");
    assert_eq!(
        push.snippet.as_deref(),
        Some("push(${1:ab}, ${2:cd}, ${3:ef})$0")
    );
}

#[test]
fn method_snippet_zero_arg_has_no_tab_stops_and_multi_arg_has_trailing_zero_stop() {
    let java = "class Api {\n\
        void ping() {}\n\
        void combine(int left, String right) {}\n\
        void f() { this.| }\n\
    }";
    let found = at_cursor(Java, &[], java);
    assert_eq!(
        item_named(&found, "ping").snippet.as_deref(),
        Some("ping()")
    );
    assert_eq!(
        item_named(&found, "combine").snippet.as_deref(),
        Some("combine(${1:left}, ${2:right})$0")
    );
}

#[test]
fn kotlin_file_facade_distinguishes_top_level_function_from_property() {
    let decls = "package util\n\
        fun computeValue(x: Int): Int = x\n\
        val computedConst: Int = 7";
    let user = "package util\n\
        fun main() {\n\
            comput|\n\
        }";
    let found = at_cursor(Kotlin, &[(Kotlin, decls)], user);
    let func = item_named(&found, "computeValue");
    assert_eq!(func.kind, CompletionKind::Function);
    assert_eq!(func.detail.as_deref(), Some("(x: Int): Int (util)"));
    assert_eq!(func.snippet.as_deref(), Some("computeValue(${1:x})$0"));

    let prop = item_named(&found, "computedConst");
    assert_eq!(prop.kind, CompletionKind::Property);
    assert_eq!(prop.detail.as_deref(), Some("Int (util)"));
    assert_eq!(prop.snippet, None);
}

#[test]
fn java_array_members_boost_length_when_int_is_expected() {
    let object = "package java.lang;\n\
        public class Object {\n\
            public String toString() { return null; }\n\
            public int hashCode() { return 0; }\n\
            protected Object clone() { return null; }\n\
        }";
    let expect_int = "class A {\n\
        void f(String[] arr) {\n\
            int n = arr.|;\n\
        }\n\
    }";
    let found_int = at_cursor(Java, &[(Java, object)], expect_int);
    let length = item_named(&found_int, "length");
    let clone = item_named(&found_int, "clone");
    let to_string = item_named(&found_int, "toString");
    assert_eq!(length.kind, CompletionKind::Field);
    assert_eq!(length.detail.as_deref(), Some("int"));
    assert_eq!(clone.kind, CompletionKind::Method);
    assert_eq!(clone.snippet.as_deref(), Some("clone()"));
    // `length` gets +100 for `int` expected type (40 + 100 = 140), while `clone` stays at 40.
    assert_eq!(
        length.score - clone.score,
        100,
        "length ({}) must get +100 expected-type boost over clone ({})",
        length.score,
        clone.score
    );
    assert!(
        length.score > to_string.score,
        "length must outrank Object.toString"
    );
    // Array's own `clone()` replaces `Object.clone()`, so `clone` appears only once.
    assert_eq!(
        labels(&found_int).iter().filter(|&&l| l == "clone").count(),
        1
    );

    // Without `int` expected type, `length` and `clone` have the same base score (40).
    let expect_string = "class A {\n\
        void f(String[] arr) {\n\
            String s = arr.|;\n\
        }\n\
    }";
    let found_str = at_cursor(Java, &[(Java, object)], expect_string);
    assert_eq!(
        item_named(&found_str, "length").score,
        item_named(&found_str, "clone").score
    );
}

#[test]
fn deprecated_annotation_sets_flag_and_applies_score_penalty() {
    let java = "class A {\n\
        @Deprecated\n\
        public void oldApi() {}\n\
        public void newApi() {}\n\
        void f() { this.| }\n\
    }";
    let found = at_cursor(Java, &[], java);
    let old_api = item_named(&found, "oldApi");
    let new_api = item_named(&found, "newApi");
    assert!(old_api.deprecated);
    assert!(!new_api.deprecated);
    assert_eq!(new_api.score - old_api.score, 50);
}
