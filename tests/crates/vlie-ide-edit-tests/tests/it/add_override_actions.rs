// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_ide_edit::add_override::AddOverride`.

use std::collections::BTreeMap;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::{JavaVersion, Language, TargetVersions};
use vlie_ide_edit::add_override::AddOverride;
use vlie_ide_edit::code_action_api::{
    CodeActionData, CodeActionKind, CodeActionProvider, LanguageLevel,
};
use vlie_ide_edit::formatting::FormatOptions;
use vlie_ide_edit::transaction::{TransactionError, apply};
use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_salsa::{LanguageVersions, SourceFile, TestDb};

const OBJECT_STUB: &str = "\
package java.lang;
public class Object {
    public String toString() { return \"\"; }
    public boolean equals(Object o) { return false; }
    public int hashCode() { return 0; }
}
";

const OVERRIDE_STUB: &str = "\
package java.lang;
public @interface Override {}
";

const STRING_STUB: &str = "\
package java.lang;
public final class String {}
";

fn java_db_with_stdlib() -> TestDb {
    let mut db = TestDb::new();
    db.add_file_at("java/lang/Object.java", OBJECT_STUB, Language::Java);
    db.add_file_at("java/lang/Override.java", OVERRIDE_STUB, Language::Java);
    db.add_file_at("java/lang/String.java", STRING_STUB, Language::Java);
    db
}

fn span_of(source: &str, needle: &str) -> TextRange {
    let start = source
        .find(needle)
        .unwrap_or_else(|| panic!("missing {needle:?} in:\n{source}"));
    TextRange::at(TextSize::from(start as u32), TextSize::of(needle))
}

fn cursor_at(source: &str, needle: &str) -> TextRange {
    TextRange::empty(span_of(source, needle).start())
}

fn apply_override(db: &TestDb, file: SourceFile, range: TextRange) -> String {
    let offered = AddOverride.offer_range(db.db(), file, range);
    assert_eq!(offered.len(), 1, "expected one offer, got {offered:?}");
    let (title, data) = &offered[0];
    assert_eq!(title, "Add '@Override'");
    assert_eq!(AddOverride.id(data), "add-override");
    let tx = AddOverride
        .compute(&[], db.db(), file, data, &FormatOptions::default())
        .expect("AddOverride handles its own data")
        .expect("AddOverride transaction should validate");
    let source = file.content(db.db());
    assert_eq!(tx.file_edits.len(), 1);
    apply(source, &tx.file_edits[0].edits)
}

#[test]
fn add_override_provider_metadata_is_java_rewrite_from_java_5() {
    let dummy = CodeActionData::AddOverride {
        method: SymbolId {
            key: SmolStr::new_static("p/C#m:()V"),
            archive: None,
            usage: None,
        },
    };
    assert_eq!(AddOverride.kind(), CodeActionKind::Rewrite);
    assert_eq!(AddOverride.languages(), &[Language::Java]);
    assert_eq!(
        AddOverride.min_level(),
        Some(LanguageLevel::Java(JavaVersion(5)))
    );
    assert_eq!(AddOverride.max_level(), None);
    assert_eq!(AddOverride.id(&dummy), "add-override");
    assert!(AddOverride.codes().is_empty());
    assert!(!AddOverride.handles_diagnostic_code_action(&dummy));
}

#[test]
fn class_overriding_superclass_method_receives_override_annotation() {
    let mut db = java_db_with_stdlib();
    db.add_file_at(
        "p/Base.java",
        "package p;\npublic class Base {\n    public void work() {}\n}\n",
        Language::Java,
    );
    let source = "\
package p;
public class Sub extends Base {
    public void work() {}
}
";
    let (file, _) = db.add_file_at("p/Sub.java", source, Language::Java);
    db.seal_workspace();

    let updated = apply_override(&db, file, cursor_at(source, "work()"));
    assert!(updated.contains("@Override"), "{updated}");
    assert!(updated.contains("public void work()"), "{updated}");
    assert!(
        updated.find("@Override").unwrap() < updated.find("public void work()").unwrap(),
        "{updated}"
    );
}

#[test]
fn class_overriding_interface_method_receives_override_annotation() {
    let mut db = java_db_with_stdlib();
    db.add_file_at(
        "p/Runner.java",
        "package p;\npublic interface Runner {\n    void run();\n}\n",
        Language::Java,
    );
    let source = "\
package p;
public class Task implements Runner {
    public void run() {}
}
";
    let (file, _) = db.add_file_at("p/Task.java", source, Language::Java);
    db.seal_workspace();

    let updated = apply_override(&db, file, span_of(source, "public void run()"));
    assert!(updated.contains("@Override"), "{updated}");
    assert!(updated.contains("public void run()"), "{updated}");
}

#[test]
fn class_overriding_object_methods_receives_override_annotation() {
    let mut db = java_db_with_stdlib();
    let source = "\
package p;
public class Box {
    public String toString() { return \"Box\"; }
    public int hashCode() { return 42; }
    public boolean equals(Object o) { return this == o; }
}
";
    let (file, _) = db.add_file_at("p/Box.java", source, Language::Java);
    db.seal_workspace();

    for method in ["toString", "hashCode", "equals"] {
        let updated = apply_override(&db, file, cursor_at(source, method));
        assert!(updated.contains("@Override"), "{method}: {updated}");
    }
}

#[test]
fn enum_declaration_overriding_method_receives_override_annotation() {
    let mut db = java_db_with_stdlib();
    db.add_file_at(
        "p/Labeled.java",
        "package p;\npublic interface Labeled {\n    String label();\n}\n",
        Language::Java,
    );
    let source = "\
package p;
public enum Color implements Labeled {
    RED, GREEN;
    public String label() { return \"c\"; }
    public String toString() { return \"Color\"; }
}
";
    let (file, _) = db.add_file_at("p/Color.java", source, Language::Java);
    db.seal_workspace();

    let label_out = apply_override(&db, file, cursor_at(source, "label()"));
    assert!(label_out.contains("@Override"), "{label_out}");

    let tostring_out = apply_override(&db, file, cursor_at(source, "toString()"));
    assert!(tostring_out.contains("@Override"), "{tostring_out}");
}

#[test]
fn record_skips_component_accessor_but_offers_non_component_override() {
    let mut db = java_db_with_stdlib();
    db.add_file_at(
        "p/Named.java",
        "package p;\npublic interface Named {\n    String name();\n    String describe();\n}\n",
        Language::Java,
    );
    let source = "\
package p;
public record Person(String name) implements Named {
    public String name() { return name; }
    public String describe() { return name; }
    public String toString() { return name; }
}
";
    let (file, _) = db.add_file_at("p/Person.java", source, Language::Java);
    db.seal_workspace();

    // Zero-arg method matching a record component name is skipped.
    let accessor_at = source.rfind("name()").unwrap();
    let accessor_range = TextRange::empty(TextSize::from(accessor_at as u32));
    assert!(
        AddOverride
            .offer_range(db.db(), file, accessor_range)
            .is_empty(),
        "record component accessor should not be offered @Override"
    );

    // Non-component interface method and Object.toString are offered.
    let describe_out = apply_override(&db, file, cursor_at(source, "describe()"));
    assert!(describe_out.contains("@Override"), "{describe_out}");

    let tostring_out = apply_override(&db, file, cursor_at(source, "toString()"));
    assert!(tostring_out.contains("@Override"), "{tostring_out}");
}

#[test]
fn record_overloaded_method_with_params_is_not_treated_as_component_accessor() {
    let mut db = java_db_with_stdlib();
    db.add_file_at(
        "p/Formatter.java",
        "package p;\npublic interface Formatter {\n    String name(int width);\n}\n",
        Language::Java,
    );
    let source = "\
package p;
public record Item(String name) implements Formatter {
    public String name(int width) { return name; }
}
";
    let (file, _) = db.add_file_at("p/Item.java", source, Language::Java);
    db.seal_workspace();

    let updated = apply_override(&db, file, cursor_at(source, "name(int width)"));
    assert!(updated.contains("@Override"), "{updated}");
}

#[test]
fn interface_decl_overriding_superinterface_method_receives_override() {
    let mut db = java_db_with_stdlib();
    db.add_file_at(
        "p/A.java",
        "package p;\npublic interface A {\n    void ping();\n}\n",
        Language::Java,
    );
    let source = "\
package p;
public interface B extends A {
    void ping();
}
";
    let (file, _) = db.add_file_at("p/B.java", source, Language::Java);
    db.seal_workspace();

    let updated = apply_override(&db, file, cursor_at(source, "ping()"));
    assert!(updated.contains("@Override"), "{updated}");
    assert!(updated.contains("void ping();"), "{updated}");
}

#[test]
fn anonymous_class_body_method_is_skipped() {
    let mut db = java_db_with_stdlib();
    db.add_file_at(
        "p/Base.java",
        "package p;\npublic class Base {\n    public void work() {}\n}\n",
        Language::Java,
    );
    let source = "\
package p;
public class Host {
    Base b = new Base() {
        public void work() {}
    };
}
";
    let (file, _) = db.add_file_at("p/Host.java", source, Language::Java);
    db.seal_workspace();

    assert!(
        AddOverride
            .offer_range(db.db(), file, cursor_at(source, "work()"))
            .is_empty(),
        "anonymous class body is not CLASS_DECL/INTERFACE_DECL/ENUM_DECL/RECORD_DECL"
    );
}

#[test]
fn existing_java_lang_override_is_skipped_in_simple_and_qualified_forms() {
    let mut db = java_db_with_stdlib();
    db.add_file_at(
        "p/Base.java",
        "package p;\npublic class Base {\n    public void a() {}\n    public void b() {}\n}\n",
        Language::Java,
    );
    let source = "\
package p;
public class Sub extends Base {
    @Override
    public void a() {}
    @java.lang.Override
    public void b() {}
}
";
    let (file, _) = db.add_file_at("p/Sub.java", source, Language::Java);
    db.seal_workspace();

    assert!(
        AddOverride
            .offer_range(db.db(), file, cursor_at(source, "a()"))
            .is_empty()
    );
    assert!(
        AddOverride
            .offer_range(db.db(), file, cursor_at(source, "b()"))
            .is_empty()
    );
}

#[test]
fn shadowed_custom_override_adds_qualified_java_lang_override() {
    let mut db = java_db_with_stdlib();
    db.add_file_at(
        "p/Override.java",
        "package p;\npublic @interface Override {}\n",
        Language::Java,
    );
    db.add_file_at(
        "p/Base.java",
        "package p;\npublic class Base {\n    public void a() {}\n    public void b() {}\n}\n",
        Language::Java,
    );
    let source = "\
package p;
public class Sub extends Base {
    public void a() {}
    @Override
    public void b() {}
}
";
    let (file, _) = db.add_file_at("p/Sub.java", source, Language::Java);
    db.seal_workspace();

    // Without any annotation, shadowed Override requires @java.lang.Override.
    let out_a = apply_override(&db, file, cursor_at(source, "a()"));
    assert!(out_a.contains("@java.lang.Override"), "{out_a}");

    // Even with custom @Override already present, @java.lang.Override is still offered.
    let out_b = apply_override(&db, file, cursor_at(source, "b()"));
    assert!(out_b.contains("@java.lang.Override"), "{out_b}");
}

#[test]
fn package_private_method_with_empty_modifier_list_receives_override() {
    let mut db = java_db_with_stdlib();
    db.add_file_at(
        "p/Base.java",
        "package p;\nclass Base {\n    void helper() {}\n}\n",
        Language::Java,
    );
    let source = "\
package p;
class Sub extends Base {
    void helper() {}
}
";
    let (file, _) = db.add_file_at("p/Sub.java", source, Language::Java);
    db.seal_workspace();

    let updated = apply_override(&db, file, cursor_at(source, "helper()"));
    assert!(updated.contains("@Override"), "{updated}");
    assert!(updated.contains("void helper()"), "{updated}");
}

#[test]
fn static_private_and_non_overriding_methods_are_skipped() {
    let mut db = java_db_with_stdlib();
    db.add_file_at(
        "p/Base.java",
        "package p;\npublic class Base {\n    public static void stat() {}\n    private void priv() {}\n}\n",
        Language::Java,
    );
    let source = "\
package p;
public class Sub extends Base {
    public static void stat() {}
    private void priv() {}
    public void fresh() {}
}
";
    let (file, _) = db.add_file_at("p/Sub.java", source, Language::Java);
    db.seal_workspace();

    for method in ["stat()", "priv()", "fresh()"] {
        assert!(
            AddOverride
                .offer_range(db.db(), file, cursor_at(source, method))
                .is_empty(),
            "{method} should not be offered @Override"
        );
    }
}

#[test]
fn header_range_bounds_and_out_of_bounds_ranges_are_checked() {
    let mut db = java_db_with_stdlib();
    db.add_file_at(
        "p/Base.java",
        "package p;\npublic class Base {\n    public int compute(int x) { return x; }\n}\n",
        Language::Java,
    );
    let source = "\
package p;
public class Sub extends Base {
    public int compute(int x) {
        return x + 1;
    }
}
";
    let (file, _) = db.add_file_at("p/Sub.java", source, Language::Java);
    db.seal_workspace();

    // Cursor inside body is outside header -> no offer.
    assert!(
        AddOverride
            .offer_range(db.db(), file, cursor_at(source, "return x + 1;"))
            .is_empty()
    );

    // Range spanning from header into body -> no offer.
    let header_start = span_of(source, "public int").start();
    let body_end = span_of(source, "return x + 1;").end();
    assert!(
        AddOverride
            .offer_range(db.db(), file, TextRange::new(header_start, body_end))
            .is_empty()
    );

    // Out-of-bounds range beyond file end -> no offer, no panic.
    let oob = TextRange::new(
        TextSize::from(source.len() as u32 + 5),
        TextSize::from(source.len() as u32 + 10),
    );
    assert!(AddOverride.offer_range(db.db(), file, oob).is_empty());

    // Selection strictly inside header succeeds.
    assert_eq!(
        AddOverride
            .offer_range(db.db(), file, span_of(source, "compute(int x)"))
            .len(),
        1
    );
}

#[test]
fn java_5_permits_superclass_override_but_skips_interface_only_override() {
    let mut db = java_db_with_stdlib();
    db.add_file_at(
        "p/Base.java",
        "package p;\npublic class Base {\n    public void fromClass() {}\n}\n",
        Language::Java,
    );
    db.add_file_at(
        "p/Iface.java",
        "package p;\npublic interface Iface {\n    void fromIface();\n}\n",
        Language::Java,
    );
    let source = "\
package p;
public class Impl extends Base implements Iface {
    public void fromClass() {}
    public void fromIface() {}
}
";
    let (file, _) = db.add_file_at("p/Impl.java", source, Language::Java);
    db.seal_workspace();

    let java5 = LanguageVersions::new(
        db.db(),
        BTreeMap::new(),
        TargetVersions {
            java: JavaVersion(5),
            ..TargetVersions::default()
        },
    );
    db.db_mut().set_language_versions(java5);

    assert_eq!(
        AddOverride
            .offer_range(db.db(), file, cursor_at(source, "fromClass()"))
            .len(),
        1
    );
    assert!(
        AddOverride
            .offer_range(db.db(), file, cursor_at(source, "fromIface()"))
            .is_empty(),
        "Java 5 does not allow @Override on interface-only implementation"
    );

    for release in [6, 8, 17] {
        let versions = LanguageVersions::new(
            db.db(),
            BTreeMap::new(),
            TargetVersions {
                java: JavaVersion(release),
                ..TargetVersions::default()
            },
        );
        db.db_mut().set_language_versions(versions);

        assert_eq!(
            AddOverride
                .offer_range(db.db(), file, cursor_at(source, "fromClass()"))
                .len(),
            1,
            "Java {release} superclass override"
        );
        assert_eq!(
            AddOverride
                .offer_range(db.db(), file, cursor_at(source, "fromIface()"))
                .len(),
            1,
            "Java {release} interface override"
        );
    }
}

#[test]
fn kotlin_file_is_ignored_by_add_override() {
    let mut db = java_db_with_stdlib();
    let source = "open class Base { open fun f() {} }\nclass Sub : Base() { fun f() {} }\n";
    let (file, _) = db.add_file_at("p/Sub.kt", source, Language::Kotlin);
    db.seal_workspace();

    assert!(
        AddOverride
            .offer_range(db.db(), file, cursor_at(source, "fun f()"))
            .is_empty()
    );
}

#[test]
fn compute_returns_none_for_non_add_override_data() {
    let mut db = java_db_with_stdlib();
    let (file, _) = db.add_file_at("p/A.java", "package p;\nclass A {}\n", Language::Java);
    db.seal_workspace();

    let other_data = [
        CodeActionData::AddImport {
            fqn: SmolStr::new_static("java.util.List"),
        },
        CodeActionData::RemoveImport { start: 0, end: 5 },
        CodeActionData::ExpandOnDemandImport { start: 0, end: 5 },
    ];
    for data in &other_data {
        assert!(
            AddOverride
                .compute(&[], db.db(), file, data, &FormatOptions::default())
                .is_none()
        );
    }
}

#[test]
fn compute_refuses_stale_symbol_from_another_file_or_after_edit() {
    let mut db = java_db_with_stdlib();
    db.add_file_at(
        "p/Base.java",
        "package p;\npublic class Base {\n    public void work() {}\n}\n",
        Language::Java,
    );
    let source_a = "package p;\npublic class SubA extends Base {\n    public void work() {}\n}\n";
    let source_b = "package p;\npublic class SubB extends Base {\n    public void work() {}\n}\n";
    let (file_a, id_a) = db.add_file_at("p/SubA.java", source_a, Language::Java);
    let (file_b, id_b) = db.add_file_at("p/SubB.java", source_b, Language::Java);
    db.seal_workspace();

    let offered = AddOverride.offer_range(db.db(), file_a, cursor_at(source_a, "work()"));
    assert_eq!(offered.len(), 1);
    let data_a = offered[0].1.clone();

    // Computing SubA's SymbolId against SubB fails with StaleContent(id_b).
    let cross_file = AddOverride
        .compute(&[], db.db(), file_b, &data_a, &FormatOptions::default())
        .expect("AddOverride handles AddOverride data");
    assert_eq!(cross_file, Err(TransactionError::StaleContent(id_b)));

    // Unknown SymbolId fails with StaleContent(id_a).
    let unknown = CodeActionData::AddOverride {
        method: SymbolId {
            key: SmolStr::new_static("p/NoSuch#missing:()V"),
            archive: None,
            usage: None,
        },
    };
    let missing_res = AddOverride
        .compute(&[], db.db(), file_a, &unknown, &FormatOptions::default())
        .expect("AddOverride handles AddOverride data");
    assert_eq!(missing_res, Err(TransactionError::StaleContent(id_a)));

    // After SubA is edited to already carry @Override, old data is stale.
    db.set_file_text(
        file_a,
        "package p;\npublic class SubA extends Base {\n    @Override\n    public void work() {}\n}\n",
    );
    let after_edit = AddOverride
        .compute(&[], db.db(), file_a, &data_a, &FormatOptions::default())
        .expect("AddOverride handles AddOverride data");
    assert_eq!(after_edit, Err(TransactionError::StaleContent(id_a)));
}

#[test]
fn overloads_and_nested_classes_stay_distinct_for_add_override() {
    let mut db = java_db_with_stdlib();
    db.add_file_at(
        "p/Base.java",
        "package p;\npublic class Base {\n    public void m(int x) {}\n    public void m(String s) {}\n}\n",
        Language::Java,
    );
    let source = "\
package p;
public class Outer extends Base {
    @Override
    public void m(int x) {}
    public void m(String s) {}
    public static class Inner extends Base {
        public void m(int x) {}
    }
}
";
    let (file, _) = db.add_file_at("p/Outer.java", source, Language::Java);
    db.seal_workspace();

    // First overload on Outer already has @Override.
    let first_m = source.find("m(int x)").unwrap();
    assert!(
        AddOverride
            .offer_range(
                db.db(),
                file,
                TextRange::empty(TextSize::from(first_m as u32))
            )
            .is_empty()
    );

    // Second overload on Outer is offered.
    let out_string = apply_override(&db, file, cursor_at(source, "m(String s)"));
    assert!(out_string.contains("m(String s)"), "{out_string}");
    assert_eq!(out_string.matches("@Override").count(), 2, "{out_string}");

    // Inner's m(int x) is distinct from Outer's and is offered.
    let inner_m = source.rfind("m(int x)").unwrap();
    let out_inner = apply_override(&db, file, TextRange::empty(TextSize::from(inner_m as u32)));
    assert_eq!(out_inner.matches("@Override").count(), 2, "{out_inner}");
}
