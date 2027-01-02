// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for deep member access edge cases across `members.rs`,
//! `receiver.rs`, `items.rs`, `types.rs`, and `unlowered.rs`: multi-hop
//! chains, static inheritance, interface constants, enum constants/members,
//! Kotlin `data class`, `sealed class`, nested `object`, and inner classes.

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
fn multi_hop_field_and_method_chains_resolve_in_java_and_kotlin() {
    let java = "class D { void done() {} }\n\
        class C { D dField; }\n\
        class B { C getC() { return null; } }\n\
        class A { B bField; }\n\
        class Host { void f(A a) { a.bField.getC().dField.| } }";
    assert!(labels(&at_cursor(Java, &[], java)).contains(&"done"));

    let kotlin = "class D { fun done() {} }\n\
        class C(val dField: D)\n\
        class B { fun getC(): C = TODO() }\n\
        class A(val bField: B)\n\
        fun f(a: A) { a.bField.getC().dField.| }";
    assert!(labels(&at_cursor(Kotlin, &[], kotlin)).contains(&"done"));
}

#[test]
fn java_static_members_inherited_from_superclass_and_interface_constants() {
    let text = "interface Constants { int MAX_LIMIT = 100; }\n\
        class Base {\n\
            static int BASE_ID = 1;\n\
            static void baseStatic() {}\n\
            void baseInstance() {}\n\
        }\n\
        class Sub extends Base implements Constants {\n\
            static void subStatic() {}\n\
        }\n\
        class User { void f() { Sub.| } }";
    let found = at_cursor(Java, &[], text);
    let names = labels(&found);
    assert!(names.contains(&"subStatic"), "{names:?}");
    assert!(names.contains(&"baseStatic"), "{names:?}");
    assert!(names.contains(&"BASE_ID"), "{names:?}");
    assert!(names.contains(&"MAX_LIMIT"), "{names:?}");
    assert!(
        !names.contains(&"baseInstance"),
        "type receiver must not offer instance methods: {names:?}"
    );
}

#[test]
fn java_and_kotlin_enum_type_vs_instance_member_access() {
    let java_type = "enum Status {\n\
        OPEN, CLOSED;\n\
        int code;\n\
        int getCode() { return code; }\n\
        static Status defaultStatus() { return OPEN; }\n\
    }\n\
    class User { void f() { Status.| } }";
    let found_jt = at_cursor(Java, &[], java_type);
    assert_eq!(
        item_named(&found_jt, "OPEN").kind,
        CompletionKind::EnumMember
    );
    assert_eq!(
        item_named(&found_jt, "CLOSED").kind,
        CompletionKind::EnumMember
    );
    assert!(labels(&found_jt).contains(&"defaultStatus"));
    assert!(!labels(&found_jt).contains(&"getCode"));

    let java_inst = java_type.replace("Status.|", "Status.OPEN.|");
    let found_ji = at_cursor(Java, &[], &java_inst);
    assert!(labels(&found_ji).contains(&"getCode"));
    assert!(labels(&found_ji).contains(&"code"));
    assert!(!labels(&found_ji).contains(&"OPEN"));

    let kt_type = "enum class Status(val code: Int) {\n\
        OPEN(1), CLOSED(2);\n\
        fun isOpen(): Boolean = this == OPEN\n\
    }\n\
    fun f() { Status.| }";
    let found_kt = at_cursor(Kotlin, &[], kt_type);
    assert_eq!(
        item_named(&found_kt, "OPEN").kind,
        CompletionKind::EnumMember
    );
    assert_eq!(
        item_named(&found_kt, "CLOSED").kind,
        CompletionKind::EnumMember
    );

    let kt_inst = kt_type.replace("Status.|", "Status.OPEN.|");
    let found_ki = at_cursor(Kotlin, &[], &kt_inst);
    assert!(labels(&found_ki).contains(&"code"));
    assert!(labels(&found_ki).contains(&"isOpen"));
}

#[test]
fn kotlin_sealed_class_offers_nested_subclasses_via_outer_type_name() {
    let text = "sealed class Result {\n\
        class Ok(val value: Int) : Result()\n\
        object Empty : Result()\n\
    }\n\
    fun f(r: Result.|) {}";
    let found = at_cursor(Kotlin, &[], text);
    let names = labels(&found);
    assert!(names.contains(&"Ok"), "{names:?}");
    assert!(names.contains(&"Empty"), "{names:?}");

    let expr = text.replace("fun f(r: Result.|) {}", "fun f() { val x = Result.| }");
    let found_expr = at_cursor(Kotlin, &[], &expr);
    let expr_names = labels(&found_expr);
    assert!(expr_names.contains(&"Ok"), "{expr_names:?}");
    assert!(expr_names.contains(&"Empty"), "{expr_names:?}");
}

#[test]
fn kotlin_data_class_properties_and_methods_complete_on_instance() {
    let text = "data class Point(val x: Int, val y: Int) {\n\
        fun norm(): Int = x + y\n\
    }\n\
    fun f(p: Point) { p.| }";
    let found = at_cursor(Kotlin, &[], text);
    let x = item_named(&found, "x");
    assert_eq!(x.kind, CompletionKind::Property);
    assert_eq!(x.detail.as_deref(), Some("Int"));
    let y = item_named(&found, "y");
    assert_eq!(y.kind, CompletionKind::Property);
    let norm = item_named(&found, "norm");
    assert_eq!(norm.kind, CompletionKind::Method);
    assert_eq!(norm.detail.as_deref(), Some("(): Int"));
}

#[test]
fn kotlin_nested_object_inside_class_offers_members_when_qualified() {
    let text = "class Outer {\n\
        object Defaults {\n\
            val timeoutMs: Int = 5000\n\
            fun build(): Int = timeoutMs\n\
        }\n\
    }\n\
    fun f() { Outer.Defaults.| }";
    let found = at_cursor(Kotlin, &[], text);
    let names = labels(&found);
    assert!(names.contains(&"timeoutMs"), "{names:?}");
    assert!(names.contains(&"build"), "{names:?}");
}

#[test]
fn java_inner_class_instance_and_static_members_are_distinct() {
    let text = "class Outer {\n\
        static class Inner {\n\
            int instVal;\n\
            static int STAT_VAL = 1;\n\
        }\n\
        void f(Inner i) { Outer.Inner.| }\n\
    }";
    let stat = at_cursor(Java, &[], text);
    let stat_names = labels(&stat);
    assert!(stat_names.contains(&"STAT_VAL"), "{stat_names:?}");
    assert!(!stat_names.contains(&"instVal"), "{stat_names:?}");

    let inst_text = text.replace("Outer.Inner.|", "i.|");
    let inst = at_cursor(Java, &[], &inst_text);
    let inst_names = labels(&inst);
    assert!(inst_names.contains(&"instVal"), "{inst_names:?}");
    assert!(!inst_names.contains(&"STAT_VAL"), "{inst_names:?}");
}

#[test]
fn java_interface_default_and_static_methods_respect_receiver_kind() {
    let text = "interface Codec {\n\
        void encode();\n\
        default void flush() {}\n\
        static Codec create() { return null; }\n\
    }\n\
    class User { void f(Codec c) { c.| } }";
    let inst = at_cursor(Java, &[], text);
    let inst_names = labels(&inst);
    assert!(inst_names.contains(&"encode"), "{inst_names:?}");
    assert!(inst_names.contains(&"flush"), "{inst_names:?}");
    assert!(!inst_names.contains(&"create"), "{inst_names:?}");

    let stat_text = text.replace("c.|", "Codec.|");
    let stat = at_cursor(Java, &[], &stat_text);
    let stat_names = labels(&stat);
    assert!(stat_names.contains(&"create"), "{stat_names:?}");
    assert!(!stat_names.contains(&"encode"), "{stat_names:?}");
    assert!(!stat_names.contains(&"flush"), "{stat_names:?}");
}
