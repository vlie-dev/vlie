// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `overrides.rs`, `overrides/candidates.rs`, and
//! `overrides/position.rs`: `override_insertion` with tabs/non-leading-indent/
//! non-override items, Kotlin `var`/`val` property overrides, local/anonymous
//! class property overrides, incomplete `override fun foo`, Java enum body
//! before/after `;`, modifier rejections (`static`/`private`/`abstract`/
//! `native`), `@SuppressWarnings("unchecked")`, and Kotlin soft-keyword
//! expressions.

use rowan::TextSize;
use vlie_core::Language::{self, Java, Kotlin};
use vlie_formatter::{FormatOptions, IndentStyle};
use vlie_ide_completion::completion::{
    CompletionItem, CompletionKind, Completions, completion, override_insertion,
};
use vlie_salsa::{SourceFile, TestDb};

fn at_cursor(language: Language, others: &[&str], text: &str) -> (TestDb, SourceFile, Completions) {
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    db.add_java(
        "package java.lang;\n\
         public class Object {\n\
             public String toString() { return null; }\n\
             public int hashCode() { return 0; }\n\
             public boolean equals(Object other) { return false; }\n\
         }",
    );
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

fn stub_labels(found: &Completions) -> Vec<&str> {
    let mut out: Vec<&str> = stubs(found).iter().map(|i| i.label.as_str()).collect();
    out.sort_unstable();
    out
}

#[test]
fn override_insertion_uses_tabs_when_configured_with_indent_style_tabs() {
    let base = "abstract class Base { abstract void work(); }";
    let child = "class Child extends Base {\n\t|\n}\n";
    let (db, file, found) = at_cursor(Java, &[base], child);
    let item = stubs(&found)
        .into_iter()
        .find(|i| i.label == "work")
        .expect("override stub for work");
    let options = FormatOptions {
        indent_style: IndentStyle::Tabs,
        ..FormatOptions::default()
    };
    let insertion = override_insertion(db.db(), file, found.replace, item, &options)
        .expect("override_insertion must succeed");
    assert!(
        insertion.text.contains('\t'),
        "tab indent style must indent body with tab: {:?}",
        insertion.text
    );
    assert!(
        insertion.snippet.contains("$0") || insertion.snippet.contains("${0:"),
        "snippet must contain final tab stop: {:?}",
        insertion.snippet
    );
}

#[test]
fn override_insertion_handles_non_leading_indent_start_on_same_line_as_brace() {
    let base = "abstract class Base { abstract int compute(); }";
    let child = "class Child extends Base { | }\n";
    let (db, file, found) = at_cursor(Java, &[base], child);
    let item = stubs(&found)
        .into_iter()
        .find(|i| i.label == "compute")
        .expect("override stub for compute");
    let insertion = override_insertion(
        db.db(),
        file,
        found.replace,
        item,
        &FormatOptions::default(),
    )
    .expect("override_insertion on same line as `{` must succeed");
    assert!(insertion.text.contains("@Override"), "{:?}", insertion.text);
    assert!(
        insertion.text.contains("int compute()"),
        "{:?}",
        insertion.text
    );
}

#[test]
fn override_insertion_returns_none_for_non_override_item() {
    let base = "abstract class Base { abstract void work(); }";
    let child = "class Child extends Base {\n    void f() { ret| }\n}";
    let (db, file, found) = at_cursor(Java, &[base], child);
    let keyword = found
        .items
        .iter()
        .find(|i| i.label == "return")
        .expect("keyword item");
    assert!(keyword.stub.is_none());
    assert_eq!(
        override_insertion(
            db.db(),
            file,
            found.replace,
            keyword,
            &FormatOptions::default()
        ),
        None
    );
}

#[test]
fn kotlin_override_var_accepts_val_and_var_while_override_val_rejects_var() {
    let base = "open class Base {\n\
        open val readOnly: Int = 1\n\
        open var mutableProp: Int = 2\n\
    }";

    let as_var = "class Child : Base() {\n    override var |\n}";
    let (_, _, found_var) = at_cursor(Kotlin, &[base], as_var);
    assert_eq!(
        stub_labels(&found_var),
        ["mutableProp", "readOnly"],
        "override var must offer both val and var properties"
    );

    let as_val = "class Child : Base() {\n    override val |\n}";
    let (_, _, found_val) = at_cursor(Kotlin, &[base], as_val);
    assert_eq!(
        stub_labels(&found_val),
        ["readOnly"],
        "override val must reject var properties"
    );

    let as_fun = "class Child : Base() {\n    override fun |\n}";
    let (_, _, found_fun) = at_cursor(Kotlin, &[base], as_fun);
    assert!(
        !stub_labels(&found_fun).contains(&"readOnly"),
        "override fun must not offer properties"
    );
    assert!(!stub_labels(&found_fun).contains(&"mutableProp"));
}

#[test]
fn java_excludes_final_static_and_private_supertype_methods() {
    let base = "class Base {\n\
        public void overridable() {}\n\
        public final void finalMethod() {}\n\
        public static void staticMethod() {}\n\
        private void privateMethod() {}\n\
    }";
    let child = "class Child extends Base {\n    |\n}";
    let (_, _, found) = at_cursor(Java, &[base], child);
    let names = stub_labels(&found);
    assert!(names.contains(&"overridable"), "{names:?}");
    assert!(!names.contains(&"finalMethod"), "{names:?}");
    assert!(!names.contains(&"staticMethod"), "{names:?}");
    assert!(!names.contains(&"privateMethod"), "{names:?}");
}

#[test]
fn kotlin_local_and_anonymous_classes_override_supertype_properties_and_methods() {
    let base = "interface Contract {\n\
        val title: String\n\
        var count: Int\n\
        fun execute()\n\
    }";

    let local_class = "fun run() {\n\
        class Local : Contract {\n\
            override |\n\
        }\n\
    }";
    let (_, _, found_local) = at_cursor(Kotlin, &[base], local_class);
    let local_names = stub_labels(&found_local);
    assert!(local_names.contains(&"title"), "{local_names:?}");
    assert!(local_names.contains(&"count"), "{local_names:?}");
    assert!(local_names.contains(&"execute"), "{local_names:?}");

    let anon_object = "fun run() {\n\
        val obj = object : Contract {\n\
            override val |\n\
        }\n\
    }";
    let (_, _, found_anon) = at_cursor(Kotlin, &[base], anon_object);
    let anon_names = stub_labels(&found_anon);
    assert!(anon_names.contains(&"title"), "{anon_names:?}");
    assert!(
        !anon_names.contains(&"count"),
        "override val in anonymous object must still reject var property: {anon_names:?}"
    );
}

#[test]
fn kotlin_incomplete_half_written_override_fun_and_val_are_still_offered() {
    let base = "open class Base {\n\
        open fun renderView() {}\n\
        open val displayName: String = \"\"\n\
    }";
    let half_fun = "class Child : Base() {\n    override fun render|\n}";
    let (_, _, found_fun) = at_cursor(Kotlin, &[base], half_fun);
    assert_eq!(
        stub_labels(&found_fun),
        ["renderView"],
        "half-written `override fun render|` must still offer renderView"
    );

    let half_exact = "class Child : Base() {\n    override fun renderView|\n}";
    let (_, _, found_exact) = at_cursor(Kotlin, &[base], half_exact);
    assert_eq!(
        stub_labels(&found_exact),
        ["renderView"],
        "half-written `override fun renderView|` without `()` must still offer renderView"
    );

    let half_val = "class Child : Base() {\n    override val displayName|\n}";
    let (_, _, found_val) = at_cursor(Kotlin, &[base], half_val);
    assert_eq!(
        stub_labels(&found_val),
        ["displayName"],
        "half-written `override val displayName|` without `:` or `=` must still offer displayName"
    );
}

#[test]
fn java_enum_body_rejects_overrides_before_semicolon_and_accepts_after_semicolon() {
    let iface = "interface Runner { void run(); }";

    let before_semi = "enum Mode implements Runner {\n    FAST,\n    |\n}";
    let (_, _, found_before) = at_cursor(Java, &[iface], before_semi);
    assert!(
        stubs(&found_before).is_empty(),
        "enum body before `;` must not offer override stubs: {:?}",
        stub_labels(&found_before)
    );

    let after_semi = "enum Mode implements Runner {\n    FAST;\n    |\n}";
    let (_, _, found_after) = at_cursor(Java, &[iface], after_semi);
    assert!(
        stub_labels(&found_after).contains(&"run"),
        "enum body after `;` must offer override stubs: {:?}",
        stub_labels(&found_after)
    );
}

#[test]
fn java_static_private_abstract_and_native_modifiers_reject_override_position() {
    let base = "abstract class Base { abstract void action(); }";
    for modifier in ["static", "private", "abstract", "native"] {
        let child = format!("class Child extends Base {{\n    {modifier} |\n}}");
        let (_, _, found) = at_cursor(Java, &[base], &child);
        assert!(
            stubs(&found).is_empty(),
            "Java `{modifier} |` must reject override position: {:?}",
            stub_labels(&found)
        );
    }
}

#[test]
fn java_suppress_warnings_annotation_before_override_is_accepted_and_adds_override_annotation() {
    let base = "abstract class Base { abstract void handle(); }";
    let child = "class Child extends Base {\n    @SuppressWarnings(\"unchecked\")\n    |\n}";
    let (db, file, found) = at_cursor(Java, &[base], child);
    let item = stubs(&found)
        .into_iter()
        .find(|i| i.label == "handle")
        .expect("@SuppressWarnings(\"unchecked\") must still allow override completion");
    let insertion = override_insertion(
        db.db(),
        file,
        found.replace,
        item,
        &FormatOptions::default(),
    )
    .expect("override_insertion");
    assert!(
        insertion.text.contains("@Override"),
        "non-Override annotation must still emit @Override: {:?}",
        insertion.text
    );

    // Already annotated with @Override must NOT duplicate @Override.
    let with_override = "class Child extends Base {\n    @Override\n    |\n}";
    let (db2, file2, found2) = at_cursor(Java, &[base], with_override);
    let item2 = stubs(&found2)
        .into_iter()
        .find(|i| i.label == "handle")
        .expect("@Override must allow override completion");
    let insertion2 = override_insertion(
        db2.db(),
        file2,
        found2.replace,
        item2,
        &FormatOptions::default(),
    )
    .expect("override_insertion");
    assert!(
        !insertion2.text.contains("@Override"),
        "already-present @Override must not be duplicated: {:?}",
        insertion2.text
    );
}

#[test]
fn kotlin_identifier_named_open_or_inline_in_property_expression_is_not_override_modifier() {
    let base = "open class Base { open fun act() {} }";
    let text = "class Child : Base() {\n\
        val open = 1\n\
        val inline = 2\n\
        val a = open\n\
        val b = inline\n\
        |\n\
    }";
    let (_, _, found) = at_cursor(Kotlin, &[base], text);
    assert!(
        stubs(&found).is_empty(),
        "property values named `open`/`inline` must not trigger override position: {:?}",
        stub_labels(&found)
    );
}

#[test]
fn java_and_kotlin_interfaces_exclude_object_and_any_methods() {
    let java_iface = "interface MyInterface {\n    |\n}";
    let (_, _, found_java) = at_cursor(Java, &[], java_iface);
    let java_names = stub_labels(&found_java);
    assert!(!java_names.contains(&"toString"), "{java_names:?}");
    assert!(!java_names.contains(&"hashCode"), "{java_names:?}");
    assert!(!java_names.contains(&"equals"), "{java_names:?}");

    let kt_any = "package kotlin\nopen class Any { open fun toString(): String = \"\" }";
    let kt_iface = "interface MyKotlinInterface {\n    override |\n}";
    let (_, _, found_kt) = at_cursor(Kotlin, &[kt_any], kt_iface);
    let kt_names = stub_labels(&found_kt);
    assert!(!kt_names.contains(&"toString"), "{kt_names:?}");
}

#[test]
fn kotlin_override_position_without_declaration_keyword_also_offers_fun_val_var_keywords() {
    let base = "open class Base { open fun act() {} }";
    let child = "class Child : Base() {\n    override |\n}";
    let (_, _, found) = at_cursor(Kotlin, &[base], child);
    let kw: Vec<&str> = found
        .items
        .iter()
        .filter(|i| i.kind == CompletionKind::Keyword)
        .map(|i| i.label.as_str())
        .collect();
    assert!(kw.contains(&"fun"), "{kw:?}");
    assert!(kw.contains(&"val"), "{kw:?}");
    assert!(kw.contains(&"var"), "{kw:?}");
}

#[test]
fn override_completion_symbol_id_tracks_requesting_compilation_view() {
    use std::collections::BTreeMap;
    use vlie_salsa::{Compilation, CompilationId, FileCompilations};

    let mut db = TestDb::new();
    let base_a = "package p; public class Base { public void act(int x) {} }";
    let base_b = "package p; public class Base { public void act(long x) {} }";
    let sub_src = "package p; class Sub extends Base {\n    |\n}";
    let offset = TextSize::of(&sub_src[..sub_src.find('|').unwrap()]);
    let cleaned = sub_src.replacen('|', "", 1);

    let (_ba_file, ba_id) = db.add_file_at("modA/p/Base.java", base_a, Java);
    let (_bb_file, bb_id) = db.add_file_at("modB/p/Base.java", base_b, Java);
    let (sa_file, sa_id) = db.add_file_at("modA/p/Sub.java", &cleaned, Java);
    let (sb_file, sb_id) = db.add_file_at("modB/p/Sub.java", &cleaned, Java);

    let comp_a = CompilationId {
        module: "modA".into(),
        name: "main".into(),
    };
    let comp_b = CompilationId {
        module: "modB".into(),
        name: "main".into(),
    };
    let by_file = BTreeMap::from([
        (ba_id, comp_a.clone()),
        (sa_id, comp_a.clone()),
        (bb_id, comp_b.clone()),
        (sb_id, comp_b.clone()),
    ]);
    let meta = BTreeMap::from([
        (comp_a, Compilation::default()),
        (comp_b, Compilation::default()),
    ]);
    let table = FileCompilations::new(db.db(), by_file, meta);
    db.db_mut().set_file_compilations(table);
    db.seal_workspace();

    let found_a = completion(db.db(), sa_file, offset);
    let found_b = completion(db.db(), sb_file, offset);
    let stub_a = found_a
        .items
        .iter()
        .find(|i| i.label == "act" && i.stub.is_some())
        .expect("override stub in modA");
    let stub_b = found_b
        .items
        .iter()
        .find(|i| i.label == "act" && i.stub.is_some())
        .expect("override stub in modB");
    let sym_a = stub_a.symbol.as_ref().expect("symbol in modA");
    let sym_b = stub_b.symbol.as_ref().expect("symbol in modB");
    assert_eq!(stub_a.target.as_ref().map(|t| t.file), Some(ba_id));
    assert_eq!(stub_b.target.as_ref().map(|t| t.file), Some(bb_id));
    assert_ne!(
        sym_a, sym_b,
        "override SymbolId must distinguish copies from distinct compilation views"
    );
}
