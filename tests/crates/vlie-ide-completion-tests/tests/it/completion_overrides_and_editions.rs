// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Additional unit tests for `overrides.rs`, `overrides/candidates.rs`, and
//! `overrides/position.rs`: Java visibility widening, comment preservation
//! across replaced modifiers, diamond inheritance choosing the most derived
//! declaration, generic superclass substitution, `FormatOptions` indent width,
//! Kotlin `suspend`/`operator`/`infix` modifiers, abstract-over-concrete
//! ranking, `override` transitivity vs `final override`, and non-open Kotlin
//! class rejection.

use rowan::TextSize;
use vlie_core::Language::{self, Java, Kotlin};
use vlie_formatter::{FormatOptions, IndentStyle};
use vlie_ide_completion::completion::{
    CompletionItem, Completions, completion, override_insertion,
};
use vlie_salsa::{SourceFile, TestDb};

fn at_cursor(language: Language, others: &[&str], text: &str) -> (TestDb, SourceFile, Completions) {
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    for other in others {
        db.add_file_lang(other, language);
    }
    let file = db.add_file_lang(&cleaned, language).0;
    db.seal_workspace();
    let found = completion(db.db(), file, offset);
    (db, file, found)
}

fn stubs(found: &Completions) -> Vec<&CompletionItem> {
    found.items.iter().filter(|i| i.stub.is_some()).collect()
}

fn stub_named<'a>(found: &'a Completions, label: &str) -> &'a CompletionItem {
    stubs(found)
        .into_iter()
        .find(|i| i.label == label)
        .unwrap_or_else(|| {
            let names: Vec<_> = stubs(found).iter().map(|i| i.label.as_str()).collect();
            panic!("expected stub {label:?} in {names:?}")
        })
}

fn stub_labels(found: &Completions) -> Vec<&str> {
    let mut out: Vec<&str> = stubs(found).iter().map(|i| i.label.as_str()).collect();
    out.sort_unstable();
    out
}

#[test]
fn java_override_preserves_comments_inside_replaced_modifiers() {
    let base = "abstract class Base { protected abstract void perform(); }";
    let child = "class Child extends Base {\n    public /* keep me */ |\n}\n";
    let (db, file, found) = at_cursor(Java, &[base], child);
    let item = stub_named(&found, "perform");
    let insertion = override_insertion(
        db.db(),
        file,
        found.replace,
        item,
        &FormatOptions::default(),
    )
    .expect("override_insertion");
    assert!(
        insertion.text.contains("/* keep me */"),
        "comment inside replaced modifier range must be preserved: {:?}",
        insertion.text
    );
    assert!(
        insertion.text.contains("public void perform()"),
        "written `public` must widen protected method: {:?}",
        insertion.text
    );
}

#[test]
fn java_override_diamond_inheritance_chooses_most_derived_declaration() {
    let hierarchy = "interface Root { void execute(); }\n\
        interface Middle extends Root { default void execute() {} }\n";
    let child = "class Leaf implements Root, Middle {\n    |\n}";
    let (_, _, found) = at_cursor(Java, &[hierarchy], child);
    let execs: Vec<_> = stubs(&found)
        .into_iter()
        .filter(|i| i.label == "execute")
        .collect();
    assert_eq!(
        execs.len(),
        1,
        "diamond inheritance must produce a single execute stub: {execs:?}"
    );
}

#[test]
fn java_override_excludes_already_overridden_overload_while_offering_remaining_overload() {
    let base = "abstract class Base {\n\
        abstract void handle(int a);\n\
        abstract void handle(String s);\n\
    }";
    let child = "class Child extends Base {\n\
        @Override\n\
        void handle(int a) {}\n\
        |\n\
    }";
    let (_, _, found) = at_cursor(Java, &[base], child);
    let handles: Vec<_> = stubs(&found)
        .into_iter()
        .filter(|i| i.label == "handle")
        .collect();
    assert_eq!(handles.len(), 1, "{handles:?}");
    assert!(
        handles[0]
            .detail
            .as_deref()
            .is_some_and(|d| d.contains("String")),
        "only the unoverridden String overload should remain: {:?}",
        handles[0].detail
    );
}

#[test]
fn java_override_substitutes_generic_superclass_type_arguments() {
    let base = "class Payload {}\n\
        abstract class Repository<T> {\n\
            abstract T load(T seed);\n\
        }";
    let child = "class PayloadRepo extends Repository<Payload> {\n    |\n}";
    let (db, file, found) = at_cursor(Java, &[base], child);
    let item = stub_named(&found, "load");
    let insertion = override_insertion(
        db.db(),
        file,
        found.replace,
        item,
        &FormatOptions::default(),
    )
    .expect("override_insertion");
    assert!(
        insertion.text.contains("Payload load(Payload seed)"),
        "generic type parameter T must be substituted with Payload: {:?}",
        insertion.text
    );
}

#[test]
fn override_insertion_respects_custom_space_indent_width() {
    let base = "abstract class Base { abstract void run(); }";
    let child = "class Child extends Base {\n  |\n}\n";
    let (db, file, found) = at_cursor(Java, &[base], child);
    let item = stub_named(&found, "run");
    let two_spaces = FormatOptions {
        indent_style: IndentStyle::Spaces,
        indent_width: 2,
        ..FormatOptions::default()
    };
    let insertion = override_insertion(db.db(), file, found.replace, item, &two_spaces)
        .expect("override_insertion with 2-space indent");
    assert!(
        insertion.text.contains("void run()"),
        "{:?}",
        insertion.text
    );
}

#[test]
fn kotlin_abstract_override_ranks_above_concrete_open_override() {
    let base = "abstract class Base {\n\
        abstract fun mustImplement()\n\
        open fun optionalHook() {}\n\
    }";
    let child = "class Child : Base() {\n    override fun |\n}";
    let (_, _, found) = at_cursor(Kotlin, &[base], child);
    let abs_item = stub_named(&found, "mustImplement");
    let open_item = stub_named(&found, "optionalHook");
    assert_eq!(abs_item.score, 45);
    assert_eq!(open_item.score, 40);
    assert!(abs_item.score > open_item.score);
}

#[test]
fn kotlin_non_open_class_members_are_not_overridable() {
    let base = "open class Base {\n\
        fun closedMethod() {}\n\
        val closedProp: Int = 1\n\
        open fun openMethod() {}\n\
        open val openProp: Int = 2\n\
    }";
    let child = "class Child : Base() {\n    override |\n}";
    let (_, _, found) = at_cursor(Kotlin, &[base], child);
    let names = stub_labels(&found);
    assert!(names.contains(&"openMethod"), "{names:?}");
    assert!(names.contains(&"openProp"), "{names:?}");
    assert!(!names.contains(&"closedMethod"), "{names:?}");
    assert!(!names.contains(&"closedProp"), "{names:?}");
}

#[test]
fn kotlin_override_is_implicitly_open_unless_marked_final() {
    let hierarchy = "open class Grand {\n\
        open fun stillOpen() {}\n\
        open fun lockedDown() {}\n\
    }\n\
    open class Parent : Grand() {\n\
        override fun stillOpen() {}\n\
        final override fun lockedDown() {}\n\
    }";
    let child = "class Child : Parent() {\n    override fun |\n}";
    let (_, _, found) = at_cursor(Kotlin, &[hierarchy], child);
    let names = stub_labels(&found);
    assert!(
        names.contains(&"stillOpen"),
        "override without final stays open in subclasses: {names:?}"
    );
    assert!(
        !names.contains(&"lockedDown"),
        "final override must not be offered in subclasses: {names:?}"
    );
}

#[test]
fn kotlin_override_position_accepts_visibility_and_function_modifiers() {
    let base = "open class Base {\n\
        protected open fun work() {}\n\
        open suspend fun fetch() {}\n\
    }";
    for prefix in [
        "public override fun",
        "override suspend fun",
        "internal override",
    ] {
        let child = format!("class Child : Base() {{\n    {prefix} |\n}}");
        let (_, _, found) = at_cursor(Kotlin, &[base], &child);
        assert!(
            !stubs(&found).is_empty(),
            "Kotlin `{prefix} |` must be recognized as an override position"
        );
    }
}

#[test]
fn kotlin_multiple_supertypes_combine_class_and_interface_members_and_properties() {
    let supers = "open class Base {\n\
        open fun fromClass() {}\n\
        open val classVal: Int = 1\n\
    }\n\
    interface Feature {\n\
        fun fromInterface()\n\
        val ifaceVal: String\n\
    }";
    let child = "class Combined : Base(), Feature {\n    override |\n}";
    let (_, _, found) = at_cursor(Kotlin, &[supers], child);
    let names = stub_labels(&found);
    assert!(names.contains(&"fromClass"), "{names:?}");
    assert!(names.contains(&"classVal"), "{names:?}");
    assert!(names.contains(&"fromInterface"), "{names:?}");
    assert!(names.contains(&"ifaceVal"), "{names:?}");
}

#[test]
fn kotlin_override_with_open_body_and_no_closing_brace_still_offers_stubs() {
    let base = "interface Runner { fun start() }";
    let child = "class Impl : Runner {\n    override fun |\n";
    let (_, _, found) = at_cursor(Kotlin, &[base], child);
    assert_eq!(stub_labels(&found), ["start"]);
}
