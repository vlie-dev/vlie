// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for scoping, depth penalties, shadowing, enclosing/inherited
//! member types, Java records, and syntax-mode scope visibility across
//! `names.rs`, `implicit.rs`, `types.rs`, and `syntax.rs`.

use rowan::TextSize;
use vlie_core::Language::{self, Java, Kotlin};
use vlie_ide_completion::completion::{CompletionItem, CompletionKind, Completions, completion};
use vlie_salsa::AvailabilityLevel::{FullyParsed, OpenFilesParsed};
use vlie_salsa::{AvailabilityLevel, TestDb};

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

fn at_level(level: AvailabilityLevel, language: Language, text: &str) -> Completions {
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::at_availability(level);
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
fn nested_enclosing_classes_apply_depth_penalty_to_outer_members_and_member_types() {
    let java = "class Outer {\n\
        static class OuterNested {}\n\
        int outerVal;\n\
        class Inner {\n\
            static class InnerNested {}\n\
            int innerVal;\n\
            void f() {\n\
                |\n\
            }\n\
        }\n\
    }";
    let found = at_cursor(Java, &[], java);
    let inner_val = item_named(&found, "innerVal");
    let outer_val = item_named(&found, "outerVal");
    assert_eq!(
        inner_val.score - outer_val.score,
        5,
        "outer enclosing class member must take -5 depth penalty"
    );

    let inner_nested = item_named(&found, "InnerNested");
    let outer_nested = item_named(&found, "OuterNested");
    assert_eq!(inner_nested.import, None);
    assert_eq!(outer_nested.import, None);
    assert_eq!(
        inner_nested.score - outer_nested.score,
        5,
        "outer enclosing member type must take -5 depth penalty"
    );
}

#[test]
fn local_variable_shadows_enclosing_field_and_ranks_in_scope_locality() {
    let java = "class Host {\n\
        int shared;\n\
        int fieldOnly;\n\
        void f() {\n\
            int shared = 1;\n\
            |\n\
        }\n\
    }";
    let found = at_cursor(Java, &[], java);
    let local = item_named(&found, "shared");
    let field = item_named(&found, "fieldOnly");
    assert_eq!(local.kind, CompletionKind::Variable);
    assert!(
        local.score > field.score,
        "local ({}) must rank in Scope above Member field ({})",
        local.score,
        field.score
    );
}

#[test]
fn nested_kotlin_lambdas_apply_depth_penalty_to_outer_implicit_receiver() {
    let text = "class OuterRecv { fun outerAct() {} }\n\
        class InnerRecv { fun innerAct() {} }\n\
        fun withOuter(block: OuterRecv.() -> Unit) {}\n\
        fun withInner(block: InnerRecv.() -> Unit) {}\n\
        fun run() {\n\
            withOuter {\n\
                withInner {\n\
                    |\n\
                }\n\
            }\n\
        }";
    let found = at_cursor(Kotlin, &[], text);
    let inner = item_named(&found, "innerAct");
    let outer = item_named(&found, "outerAct");
    assert_eq!(
        inner.score - outer.score,
        5,
        "outer lambda receiver member must take -5 depth penalty"
    );
}

#[test]
fn local_variable_shadows_implicit_lambda_receiver_property_but_keeps_methods() {
    let text = "class Recv {\n\
            val tag: String = \"\"\n\
            fun emit() {}\n\
        }\n\
        fun scope(block: Recv.() -> Unit) {}\n\
        fun run() {\n\
            val tag = 99\n\
            scope {\n\
                |\n\
            }\n\
        }";
    let found = at_cursor(Kotlin, &[], text);
    let tags: Vec<_> = found.items.iter().filter(|i| i.label == "tag").collect();
    assert_eq!(
        tags.len(),
        1,
        "local `tag` must shadow receiver property `tag`: {tags:?}"
    );
    assert_eq!(tags[0].kind, CompletionKind::Variable);
    assert!(labels(&found).contains(&"emit"));
}

#[test]
fn enclosing_and_inherited_member_types_are_in_scope_without_import() {
    let base = "package lib;\n\
        public class Base {\n\
            public static class BaseInner {}\n\
            private static class SecretInner {}\n\
        }";
    let sub = "package app;\n\
        import lib.Base;\n\
        class Sub extends Base {\n\
            void f() {\n\
                BaseIn|\n\
            }\n\
        }";
    let found = at_cursor(Java, &[(Java, base)], sub);
    let inner = item_named(&found, "BaseInner");
    assert_eq!(inner.import, None);
    assert_eq!(inner.detail.as_deref(), Some("lib.Base.BaseInner"));

    let secret = sub.replace("BaseIn|", "Secret|");
    let found_secret = at_cursor(Java, &[(Java, base)], &secret);
    assert!(
        !labels(&found_secret).contains(&"SecretInner"),
        "private member type of superclass must not be visible in subclass"
    );
}

#[test]
fn private_and_package_private_member_types_respect_visibility_boundaries() {
    let decl = "package p;\n\
        public class Outer {\n\
            public static class PubInner {}\n\
            static class PkgInner {}\n\
            private static class PrivInner {}\n\
            void inside() { Outer.| x; }\n\
        }";
    // Inside Outer itself: all three member types visible.
    let inside = at_cursor(Java, &[], decl);
    let in_names = labels(&inside);
    assert!(in_names.contains(&"PubInner"), "{in_names:?}");
    assert!(in_names.contains(&"PkgInner"), "{in_names:?}");
    assert!(in_names.contains(&"PrivInner"), "{in_names:?}");

    // Same package, different class: PubInner and PkgInner visible, PrivInner hidden.
    let same_pkg = at_cursor(
        Java,
        &[(Java, &decl.replace("void inside() { Outer.| x; }", ""))],
        "package p;\nclass Peer { Outer.| x; }",
    );
    let same_names = labels(&same_pkg);
    assert!(same_names.contains(&"PubInner"), "{same_names:?}");
    assert!(same_names.contains(&"PkgInner"), "{same_names:?}");
    assert!(!same_names.contains(&"PrivInner"), "{same_names:?}");

    // Different package: only PubInner visible.
    let other_pkg = at_cursor(
        Java,
        &[(Java, &decl.replace("void inside() { Outer.| x; }", ""))],
        "package q;\nimport p.Outer;\nclass Foreign { Outer.| x; }",
    );
    let other_names = labels(&other_pkg);
    assert!(other_names.contains(&"PubInner"), "{other_names:?}");
    assert!(!other_names.contains(&"PkgInner"), "{other_names:?}");
    assert!(!other_names.contains(&"PrivInner"), "{other_names:?}");
}

#[test]
fn java_record_components_complete_as_parameters_and_members() {
    let compact = "record Point(int coordX, int coordY) {\n\
        Point {\n\
            int sum = coord|\n\
        }\n\
    }";
    let found_compact = at_cursor(Java, &[], compact);
    let cx = item_named(&found_compact, "coordX");
    assert_eq!(cx.kind, CompletionKind::Parameter);
    assert!(labels(&found_compact).contains(&"coordY"));

    let member = "record Point(int coordX, int coordY) {}\n\
        class User { void f(Point p) { p.coord| } }";
    let found_member = at_cursor(Java, &[], member);
    assert!(labels(&found_member).contains(&"coordX"));
    assert!(labels(&found_member).contains(&"coordY"));
}

#[test]
fn syntax_mode_distinguishes_fields_locals_properties_and_constructor_params() {
    for level in [OpenFilesParsed, FullyParsed] {
        let java = "class Host {\n\
            int fieldAlpha;\n\
            Host(int ctorAlpha) {\n\
                int localAlpha = 1;\n\
                |\n\
            }\n\
        }";
        let found_java = at_level(level, Java, java);
        assert_eq!(
            item_named(&found_java, "fieldAlpha").kind,
            CompletionKind::Field
        );
        assert_eq!(
            item_named(&found_java, "ctorAlpha").kind,
            CompletionKind::Parameter
        );
        assert_eq!(
            item_named(&found_java, "localAlpha").kind,
            CompletionKind::Variable
        );

        let kotlin = "val topAlpha = 1\n\
            class Host {\n\
                val memberAlpha = 2\n\
                fun f() {\n\
                    val blockAlpha = 3\n\
                    |\n\
                }\n\
            }";
        let found_kt = at_level(level, Kotlin, kotlin);
        assert_eq!(
            item_named(&found_kt, "topAlpha").kind,
            CompletionKind::Property
        );
        assert_eq!(
            item_named(&found_kt, "memberAlpha").kind,
            CompletionKind::Property
        );
        assert_eq!(
            item_named(&found_kt, "blockAlpha").kind,
            CompletionKind::Variable
        );
    }
}

#[test]
fn syntax_mode_excludes_self_in_initializer_and_respects_lambda_scope() {
    for level in [OpenFilesParsed, FullyParsed] {
        let java_init = "class A { void f() { int selfVar = self|; } }";
        assert!(
            !labels(&at_level(level, Java, java_init)).contains(&"selfVar"),
            "syntax mode must not offer variable in its own initializer"
        );

        let java_lambda = "interface Fn { void run(int argVal); }\n\
            class A { void f() { Fn r = (int argVal) -> { int y = argV|; }; } }";
        let found_lam = at_level(level, Java, java_lambda);
        assert!(labels(&found_lam).contains(&"argVal"));
    }
}

#[test]
fn syntax_mode_offers_members_of_enclosing_anonymous_class() {
    let java = "interface Task { void go(); }\n\
        class Host {\n\
            void f() {\n\
                Task t = new Task() {\n\
                    int anonCount;\n\
                    public void go() { anonC| }\n\
                };\n\
            }\n\
        }";
    let found = at_level(FullyParsed, Java, java);
    assert!(
        labels(&found).contains(&"anonCount"),
        "syntax mode must offer enclosing anonymous class members: {:?}",
        labels(&found)
    );
}
