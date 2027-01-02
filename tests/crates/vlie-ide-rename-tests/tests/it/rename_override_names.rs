// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `rename/override_names.rs` and mixed Java/Kotlin accessor override families.

use rowan::TextSize;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_ide_edit::transaction::{RefactoringTransaction, apply};
use vlie_ide_rename::rename::{RenameError, rename};
use vlie_salsa::{SourceFile, TestDb};

fn at(text: &str, needle: &str, nth: usize) -> TextSize {
    TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
}

fn applied(db: &TestDb, file: SourceFile, tx: &RefactoringTransaction) -> String {
    let id = file.file_id(db.db());
    let text = file.content(db.db());
    match tx.file_edits.iter().find(|e| e.file == id) {
        Some(edit) => apply(text, &edit.edits),
        None => text.to_string(),
    }
}

#[test]
fn mixed_is_property_renames_from_java_getter_java_setter_and_kotlin_property() {
    let kt = "package p\ninterface Toggle {\n    var isOpen: Boolean\n}\nfun flip(t: Toggle): Boolean {\n    t.isOpen = !t.isOpen\n    return t.isOpen\n}\n";
    let java = "package p;\npublic class Switch implements Toggle {\n    private boolean state;\n    @Override public boolean isOpen() { return state; }\n    @Override public void setOpen(boolean v) { state = v; }\n    void reset() { setOpen(false); boolean b = isOpen(); }\n}\n";
    let mut db = TestDb::new();
    let (kt_file, _) = db.add_file_at("src/p/Toggle.kt", kt, Language::Kotlin);
    let (java_file, _) = db.add_file_at("src/p/Switch.java", java, Language::Java);
    db.seal_workspace();

    // Rename from Java getter `isOpen` -> `isReady`.
    let from_getter = rename(db.db(), java_file, at(java, "isOpen", 0), "isReady").unwrap();
    let kt_after_getter = applied(&db, kt_file, &from_getter);
    let java_after_getter = applied(&db, java_file, &from_getter);
    assert!(kt_after_getter.contains("var isReady: Boolean"));
    assert!(kt_after_getter.contains("t.isReady = !t.isReady"));
    assert!(java_after_getter.contains("public boolean isReady()"));
    assert!(java_after_getter.contains("public void setReady(boolean v)"));
    assert!(java_after_getter.contains("setReady(false); boolean b = isReady();"));

    // Rename from Java setter `setOpen` -> `setActive`.
    let from_setter = rename(db.db(), java_file, at(java, "setOpen", 0), "setActive").unwrap();
    let kt_after_setter = applied(&db, kt_file, &from_setter);
    let java_after_setter = applied(&db, java_file, &from_setter);
    assert!(kt_after_setter.contains("var isActive: Boolean"));
    assert!(java_after_setter.contains("public boolean isActive()"));
    assert!(java_after_setter.contains("public void setActive(boolean v)"));

    // Rename from Kotlin property `isOpen` -> `isClosed`.
    let from_prop = rename(db.db(), kt_file, at(kt, "isOpen", 0), "isClosed").unwrap();
    let kt_after_prop = applied(&db, kt_file, &from_prop);
    let java_after_prop = applied(&db, java_file, &from_prop);
    assert!(kt_after_prop.contains("var isClosed: Boolean"));
    assert!(java_after_prop.contains("public boolean isClosed()"));
    assert!(java_after_prop.contains("public void setClosed(boolean v)"));
}

#[test]
fn mixed_regular_property_renames_from_java_getter_setter_and_kotlin_property() {
    let kt = "package p\ninterface Named {\n    var title: String\n}\nfun show(n: Named): String {\n    n.title = \"x\"\n    return n.title\n}\n";
    let java = "package p;\npublic class Book implements Named {\n    private String value;\n    @Override public String getTitle() { return value; }\n    @Override public void setTitle(String v) { value = v; }\n    String read() { setTitle(\"y\"); return getTitle(); }\n}\n";
    let mut db = TestDb::new();
    let (kt_file, _) = db.add_file_at("src/p/Named.kt", kt, Language::Kotlin);
    let (java_file, _) = db.add_file_at("src/p/Book.java", java, Language::Java);
    db.seal_workspace();

    let from_getter = rename(db.db(), java_file, at(java, "getTitle", 0), "getHeading").unwrap();
    assert!(applied(&db, kt_file, &from_getter).contains("var heading: String"));
    assert!(applied(&db, java_file, &from_getter).contains("public String getHeading()"));
    assert!(applied(&db, java_file, &from_getter).contains("public void setHeading(String v)"));

    let from_setter = rename(db.db(), java_file, at(java, "setTitle", 0), "setCaption").unwrap();
    assert!(applied(&db, kt_file, &from_setter).contains("var caption: String"));
    assert!(applied(&db, java_file, &from_setter).contains("public String getCaption()"));
    assert!(applied(&db, java_file, &from_setter).contains("public void setCaption(String v)"));

    let from_prop = rename(db.db(), kt_file, at(kt, "title", 0), "label").unwrap();
    assert!(applied(&db, kt_file, &from_prop).contains("var label: String"));
    assert!(applied(&db, java_file, &from_prop).contains("public String getLabel()"));
    assert!(applied(&db, java_file, &from_prop).contains("public void setLabel(String v)"));
}

#[test]
fn java_getter_and_setter_override_renamed_to_non_accessor_name_are_refused() {
    let kt = "package p\ninterface Meter {\n    var count: Int\n}\n";
    let java = "package p;\npublic class SimpleMeter implements Meter {\n    @Override public int getCount() { return 0; }\n    @Override public void setCount(int v) {}\n}\n";
    let mut db = TestDb::new();
    db.add_file_at("src/p/Meter.kt", kt, Language::Kotlin);
    let (java_file, _) = db.add_file_at("src/p/SimpleMeter.java", java, Language::Java);
    db.seal_workspace();

    let expected = RenameError::NotRenamable {
        reason: "an accessor override to a non-accessor name",
    };

    for bad_getter in ["fetch", "readCount", "get", "setTotal"] {
        assert_eq!(
            rename(db.db(), java_file, at(java, "getCount", 0), bad_getter),
            Err(expected.clone()),
            "getter renamed to `{bad_getter}` must be refused"
        );
    }

    for bad_setter in ["put", "updateCount", "set", "getTotal"] {
        assert_eq!(
            rename(db.db(), java_file, at(java, "setCount", 0), bad_setter),
            Err(expected.clone()),
            "setter renamed to `{bad_setter}` must be refused"
        );
    }
}

#[test]
fn java_accessor_override_round_trip_mismatch_is_refused() {
    let kt = "package p\ninterface Holder {\n    var size: Int\n    var isReady: Boolean\n}\n";
    let java = "package p;\npublic class Impl implements Holder {\n    @Override public int getSize() { return 0; }\n    @Override public void setSize(int v) {}\n    @Override public boolean isReady() { return true; }\n    @Override public void setReady(boolean v) {}\n}\n";
    let mut db = TestDb::new();
    db.add_file_at("src/p/Holder.kt", kt, Language::Kotlin);
    let (java_file, _) = db.add_file_at("src/p/Impl.java", java, Language::Java);
    db.seal_workspace();

    let expected = RenameError::NotRenamable {
        reason: "an accessor override to a non-accessor name",
    };

    // `geta` / `seta` / `isready` do not round-trip through `getter_name` / `setter_name`.
    assert_eq!(
        rename(db.db(), java_file, at(java, "getSize", 0), "geta"),
        Err(expected.clone())
    );
    assert_eq!(
        rename(db.db(), java_file, at(java, "setSize", 0), "seta"),
        Err(expected.clone())
    );
    assert_eq!(
        rename(db.db(), java_file, at(java, "isReady", 0), "isready"),
        Err(expected.clone())
    );
    assert_eq!(
        rename(db.db(), java_file, at(java, "setReady", 0), "setready"),
        Err(expected)
    );
}

#[test]
fn kotlin_property_override_with_name_producing_invalid_java_accessor_is_refused() {
    let kt = "package p\ninterface Spec {\n    val item: String\n}\n";
    let java = "package p;\npublic class SpecImpl implements Spec {\n    @Override public String getItem() { return \"\"; }\n}\n";
    let mut db = TestDb::new();
    let (kt_file, _) = db.add_file_at("src/p/Spec.kt", kt, Language::Kotlin);
    db.add_file_at("src/p/SpecImpl.java", java, Language::Java);
    db.seal_workspace();

    // A backticked Kotlin name containing a space produces `getwith space`, which is invalid in Java.
    let err = rename(db.db(), kt_file, at(kt, "item", 0), "`with space`").unwrap_err();
    assert!(
        matches!(err, RenameError::InvalidName(_)),
        "expected InvalidName for invalid derived Java accessor, got {err:?}"
    );
}

#[test]
fn kotlin_property_cannot_be_renamed_to_class_even_with_backticks() {
    let kt = "package p\nclass Box {\n    val kind: Int = 1\n    fun read(): Int = kind\n}\n";
    let mut db = TestDb::new();
    let (kt_file, _) = db.add_file_at("src/p/Box.kt", kt, Language::Kotlin);
    db.seal_workspace();

    // `class` would generate `getClass`, which conflicts with `Object.getClass`.
    assert_eq!(
        rename(db.db(), kt_file, at(kt, "kind", 0), "class"),
        Err(RenameError::InvalidName(SmolStr::from("class")))
    );
    assert_eq!(
        rename(db.db(), kt_file, at(kt, "kind", 0), "`class`"),
        Err(RenameError::InvalidName(SmolStr::from("class")))
    );
}

#[test]
fn java_getter_override_of_kotlin_val_renames_to_is_getter_and_updates_kotlin_property() {
    let kt = "package p\ninterface Check {\n    val ready: Boolean\n}\nfun ask(c: Check): Boolean = c.ready\n";
    let java = "package p;\npublic class CheckImpl implements Check {\n    @Override public boolean getReady() { return true; }\n    boolean test() { return getReady(); }\n}\n";
    let mut db = TestDb::new();
    let (kt_file, _) = db.add_file_at("src/p/Check.kt", kt, Language::Kotlin);
    let (java_file, _) = db.add_file_at("src/p/CheckImpl.java", java, Language::Java);
    db.seal_workspace();

    let tx = rename(db.db(), java_file, at(java, "getReady", 0), "isDone").unwrap();
    let kt_out = applied(&db, kt_file, &tx);
    let java_out = applied(&db, java_file, &tx);
    assert!(kt_out.contains("val isDone: Boolean"));
    assert!(kt_out.contains("fun ask(c: Check): Boolean = c.isDone"));
    assert!(java_out.contains("public boolean isDone()"));
    assert!(java_out.contains("return isDone();"));
}

#[test]
fn mixed_family_conflict_in_java_subtype_is_detected_when_renaming_kotlin_property() {
    let kt = "package p\ninterface Box {\n    val size: Int\n}\n";
    let java = "package p;\npublic class Impl implements Box {\n    @Override public int getSize() { return 0; }\n    public int getCount() { return 1; }\n}\n";
    let mut db = TestDb::new();
    let (kt_file, _) = db.add_file_at("src/p/Box.kt", kt, Language::Kotlin);
    db.add_file_at("src/p/Impl.java", java, Language::Java);
    db.seal_workspace();

    // Renaming `Box.size` to `count` would derive `getCount`, which already exists in `Impl`.
    assert_eq!(
        rename(db.db(), kt_file, at(kt, "size", 0), "count"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("count"),
        })
    );
}

#[test]
fn mixed_family_kotlin_subclass_overriding_java_base_accessors_renames_together() {
    let java = "package p;\npublic class Base {\n    public int getScore() { return 0; }\n    public void setScore(int v) {}\n}\n";
    let kt = "package p\nclass Sub : Base() {\n    private var value = 0\n    override fun getScore(): Int = value\n    override fun setScore(v: Int) { value = v }\n}\nfun read(s: Sub): Int = s.getScore()\n";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_file_at("src/p/Base.java", java, Language::Java);
    let (kt_file, _) = db.add_file_at("src/p/Sub.kt", kt, Language::Kotlin);
    db.seal_workspace();

    // Both Java base and Kotlin override are methods (not a Kotlin property), so any valid name works.
    let tx = rename(db.db(), java_file, at(java, "getScore", 0), "readPoints").unwrap();
    assert!(applied(&db, java_file, &tx).contains("public int readPoints()"));
    assert!(applied(&db, kt_file, &tx).contains("override fun readPoints(): Int = value"));
    assert!(applied(&db, kt_file, &tx).contains("fun read(s: Sub): Int = s.readPoints()"));
}

#[test]
fn java_getter_of_kotlin_property_rejects_empty_and_numeric_names_before_accessor_check() {
    let kt = "package p\ninterface Item {\n    val code: Int\n}\n";
    let java = "package p;\npublic class ItemImpl implements Item {\n    @Override public int getCode() { return 0; }\n}\n";
    let mut db = TestDb::new();
    db.add_file_at("src/p/Item.kt", kt, Language::Kotlin);
    let (java_file, _) = db.add_file_at("src/p/ItemImpl.java", java, Language::Java);
    db.seal_workspace();

    assert_eq!(
        rename(db.db(), java_file, at(java, "getCode", 0), ""),
        Err(RenameError::InvalidName(SmolStr::from("")))
    );
    assert_eq!(
        rename(db.db(), java_file, at(java, "getCode", 0), "123get"),
        Err(RenameError::InvalidName(SmolStr::from("123get")))
    );
}
