// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::TestDb;

use super::*;

fn at(text: &str, needle: &str, nth: usize) -> TextSize {
    TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
}

fn starts(edit: &RefactoringTransaction, file: FileId) -> Vec<TextSize> {
    edit.file_edits
        .iter()
        .find(|f| f.file == file)
        .map(|f| f.edits.iter().map(|e| e.range.start()).collect())
        .unwrap_or_default()
}

/// The edits in `file`, as the text each range spelled and the text it
/// gets.
fn texts(edit: &RefactoringTransaction, file: FileId, text: &str) -> Vec<(String, String)> {
    edit.file_edits
        .iter()
        .find(|f| f.file == file)
        .map(|f| {
            f.edits
                .iter()
                .map(|e| (text[e.range].to_owned(), e.new_text.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

/// REQ-9916, ADR-0439: renaming a Kotlin property edits the Java calls
/// of its accessors to the new accessors, and leaves a name
/// `@get:JvmName` pins.
#[test]
fn a_kotlin_property_renames_with_its_java_accessor_calls() {
    let kt = "package p\nclass Box {\n var size: Int = 0\n var isOpen: Boolean = false\n @get:JvmName(\"total\") val sum: Int = 0\n}";
    let java = "package q;\nimport p.Box;\nclass User { int f(Box b) { b.setSize(2); b.setOpen(b.isOpen()); return b.getSize() + b.total(); } }";
    let mut db = TestDb::new();
    let (kt_file, _) = db.add_file_at("src/p/Box.kt", kt, Language::Kotlin);
    let (_, java_id) = db.add_file_at("src/q/User.java", java, Language::Java);
    db.seal_workspace();
    let size = rename(db.db(), kt_file, at(kt, "size", 0), "count").unwrap();
    assert_eq!(
        texts(&size, java_id, java),
        [("setSize", "setCount"), ("getSize", "getCount")]
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
    );
    let open = rename(db.db(), kt_file, at(kt, "isOpen", 0), "isShut").unwrap();
    assert_eq!(
        texts(&open, java_id, java),
        [("setOpen", "setShut"), ("isOpen", "isShut")].map(|(a, b)| (a.to_owned(), b.to_owned()))
    );
    let sum = rename(db.db(), kt_file, at(kt, "sum", 0), "whole").unwrap();
    assert!(texts(&sum, java_id, java).is_empty(), "{sum:?}");
}

/// REQ-9905 and REQ-9916: Java sees internal functions and accessors under
/// their compiler module name. Definition, references and rename agree.
#[test]
fn kotlin_internal_module_names_in_definition_references_and_rename() {
    use std::{collections::BTreeMap, sync::Arc};
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};

    let kt = "package p\nclass Box { internal var size: Int = 0; internal fun echo(): Int = size }";
    let java = "package p; class User { int f(Box b) { b.setSize$core_lib(2); return b.getSize$core_lib() + b.echo$core_lib(); } }";
    let mut db = TestDb::new();
    let (kt_file, kt_id) = db.add_file_at("src/p/Box.kt", kt, Language::Kotlin);
    let (java_file, java_id) = db.add_file_at("src/p/User.java", java, Language::Java);
    db.seal_workspace();
    let id = CompilationId {
        module: "core".into(),
        name: "main".into(),
    };
    let table = FileCompilations::builder(
        BTreeMap::from([(kt_id, id.clone()), (java_id, id.clone())]),
        BTreeMap::from([(
            id,
            Compilation {
                kotlinc: Some(Arc::new(KotlincOptions::parse(&[
                    "-module-name=core-lib".to_string()
                ]))),
                ..Default::default()
            },
        )]),
    )
    .new(db.db());
    db.db_mut().set_file_compilations(table);
    let db = db.db();
    for (name, calls, renamed) in [
        ("echo", &["echo$core_lib"][..], &["repeat$core_lib"][..]),
        (
            "size",
            &["setSize$core_lib", "getSize$core_lib"][..],
            &["setRepeat$core_lib", "getRepeat$core_lib"][..],
        ),
    ] {
        let source = at(kt, name, 0);
        let symbol = vlie_ide_core::symbol_at(db, kt_file, source).unwrap();
        let refs = vlie_ide_core::find_references(db, &symbol, false);
        for call in calls {
            let offset = at(java, call, 0);
            let targets = vlie_ide_view::definition(db, java_file, offset);
            assert!(targets.iter().any(|target| matches!(target, vlie_ide_core::Destination::Workspace(t) if t.file == kt_id && t.focus_range.start() == source)), "{call}: {targets:?}");
            assert!(
                refs.iter()
                    .any(|r| r.file == java_id
                        && r.range == TextRange::at(offset, TextSize::of(*call))),
                "{call}: {refs:?}"
            );
        }
        let edit = rename(db, kt_file, source, "repeat").unwrap();
        assert_eq!(
            texts(&edit, java_id, java),
            calls
                .iter()
                .zip(renamed)
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect::<Vec<_>>()
        );
        let from_java = rename(db, java_file, at(java, calls[0], 0), "repeat").unwrap();
        assert_eq!(
            texts(&from_java, java_id, java),
            texts(&edit, java_id, java)
        );
    }
}

/// ADR-0679: a rename started at a Java call of a Kotlin setter, which
/// kotlinc appends after the class's members, renames the property, its
/// Java accessor calls and its Kotlin uses.
#[test]
fn a_kotlin_property_renames_from_its_java_setter_call() {
    let kt = "package p\nclass Box {\n var size: Int = 0\n fun grow() { size += 1 }\n}";
    let java = "package q;\nimport p.Box;\nclass User { int f(Box b) { b.setSize(2); return b.getSize(); } }";
    let mut db = TestDb::new();
    let (_, kt_id) = db.add_file_at("src/p/Box.kt", kt, Language::Kotlin);
    let (java_file, java_id) = db.add_file_at("src/q/User.java", java, Language::Java);
    db.seal_workspace();
    let edit = rename(db.db(), java_file, at(java, "setSize", 0), "count").unwrap();
    assert_eq!(
        texts(&edit, java_id, java),
        [("setSize", "setCount"), ("getSize", "getCount")]
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
    );
    // The declaration, and the Kotlin use as Kotlin resolves it.
    assert!(
        starts(&edit, kt_id).contains(&at(kt, "size", 0)),
        "{edit:?}"
    );
    assert!(
        texts(&edit, kt_id, kt)
            .iter()
            .all(|(old, new)| old == "size" && new == "count"),
        "{edit:?}"
    );
}

/// ADR-0679: renaming a Kotlin object keeps the name of its `INSTANCE`
/// field, which a Java use resolves to the object.
#[test]
fn a_kotlin_object_renames_without_its_instance_field() {
    let kt = "package p\nobject Reg { fun ping(): Int = 1 }";
    let java = "package q;\nimport p.Reg;\nclass User { int f() { return Reg.INSTANCE.ping(); } }";
    let mut db = TestDb::new();
    let (kt_file, _) = db.add_file_at("src/p/Reg.kt", kt, Language::Kotlin);
    let (_, java_id) = db.add_file_at("src/q/User.java", java, Language::Java);
    db.seal_workspace();
    let edit = rename(db.db(), kt_file, at(kt, "Reg", 0), "Registry").unwrap();
    let edits = texts(&edit, java_id, java);
    assert!(edits.iter().all(|(old, _)| old != "INSTANCE"), "{edits:?}");
    assert!(
        edits.contains(&("Reg".to_owned(), "Registry".to_owned())),
        "{edits:?}"
    );
}

/// REQ-9916: renaming a Java getter Kotlin reads as a property edits
/// the Kotlin read to the new getter's property, and a new name that
/// isn't a getter is refused.
#[test]
fn a_java_getter_renames_with_its_kotlin_property_reads() {
    let java = "package p;\npublic class J { public String getName() { return \"\"; } }";
    let kt = "package q\nimport p.J\nfun f(j: J): String = j.name";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_file_at("src/p/J.java", java, Language::Java);
    let (kt_file, kt_id) = db.add_file_at("src/q/F.kt", kt, Language::Kotlin);
    db.seal_workspace();
    assert!(
        vlie_inference_bodies::type_diagnostics(db.db(), kt_file).is_empty(),
        "Kotlin reads the Java getter as a property"
    );
    let renamed = rename(db.db(), java_file, at(java, "getName", 0), "getTitle").unwrap();
    assert_eq!(
        texts(&renamed, kt_id, kt),
        [("name".to_owned(), "title".to_owned())]
    );
    assert!(matches!(
        rename(db.db(), java_file, at(java, "getName", 0), "fetch"),
        Err(RenameError::NotRenamable { .. })
    ));
}

/// REQ-9971: renaming a Java setter edits each Kotlin write through it to
/// the new setter's property, through a receiver, a safe call, an implicit
/// receiver and a write that reads the property first, and no read. A new
/// name that isn't a setter is refused.
#[test]
fn a_java_setter_renames_with_its_kotlin_writes() {
    let java = "package p;\npublic class J { private int size; public int getSize() { return size; } public J setSize(int s) { size = s; return this; } void grow() { setSize(1); } }";
    let kt = "package q\nimport p.J\nfun on(j: J, block: J.() -> Unit) {}\nfun f(j: J, k: J?): Int {\n j.size = 1\n k?.size = 2\n on(j) { size = 3 }\n j.size += 4\n j.size++\n j.setSize(5)\n return j.size\n}";
    let mut db = TestDb::new();
    let (java_file, java_id) = db.add_file_at("src/p/J.java", java, Language::Java);
    let (kt_file, kt_id) = db.add_file_at("src/q/F.kt", kt, Language::Kotlin);
    db.seal_workspace();
    let reported = vlie_inference_bodies::type_diagnostics(db.db(), kt_file);
    assert!(reported.is_empty(), "{reported:?}");
    let renamed = rename(db.db(), java_file, at(java, "setSize", 0), "setCount").unwrap();
    let writes: Vec<TextSize> = (0..5).map(|n| at(kt, "size", n)).collect();
    let call = at(kt, "setSize", 0);
    assert_eq!(starts(&renamed, kt_id), [&writes[..], &[call]].concat());
    let mut expected = vec![("size".to_owned(), "count".to_owned()); 5];
    expected.push(("setSize".to_owned(), "setCount".to_owned()));
    assert_eq!(texts(&renamed, kt_id, kt), expected);
    assert_eq!(starts(&renamed, java_id).len(), 2);
    // The rename starts at a write, too.
    let from_write = rename(db.db(), kt_file, writes[0], "setCount").unwrap();
    assert_eq!(starts(&from_write, kt_id), starts(&renamed, kt_id));
    for not_a_setter in ["count", "getCount"] {
        assert!(matches!(
            rename(db.db(), java_file, at(java, "setSize", 0), not_a_setter),
            Err(RenameError::NotRenamable { .. })
        ));
    }
}

/// REQ-9917: a call of the value a Java getter returns names the property,
/// so renaming the getter renames it there to the new property.
#[test]
fn a_java_getter_renames_the_calls_of_its_value() {
    let java = "package p;\npublic class J { public interface Hook { int run(); } private Hook onOpen; public Hook getOnOpen() { return onOpen; } }";
    let kt = "package q\nimport p.J\noperator fun J.Hook.invoke(a: Int): Int = a\nfun f(j: J): Int = j.onOpen(1) + j.getOnOpen()(2)";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_file_at("src/p/J.java", java, Language::Java);
    let (_, kt_id) = db.add_file_at("src/q/F.kt", kt, Language::Kotlin);
    db.seal_workspace();
    let renamed = rename(db.db(), java_file, at(java, "getOnOpen", 0), "getOnShut").unwrap();
    assert_eq!(
        texts(&renamed, kt_id, kt),
        [
            ("onOpen".to_owned(), "onShut".to_owned()),
            ("getOnOpen".to_owned(), "getOnShut".to_owned())
        ]
    );
}

/// REQ-9971: a rename that starts at a compound write renames the getter
/// and the setter, which the write needs both, and every use of either. The
/// new name is the getter's, and one that isn't a getter is refused.
#[test]
fn a_compound_write_renames_both_accessors() {
    let java = "package p;\npublic class J { private boolean on; public int getSize() { return 0; } public void setSize(int s) {} public boolean isOn() { return on; } public void setOn(boolean b) {} void grow() { setSize(getSize()); } }";
    let kt = "package q\nimport p.J\nfun f(j: J) {\n j.size++\n j.size += 1\n j.size = j.size\n j.setSize(2)\n j.isOn = !j.isOn\n}\nfun g(j: J) { j.isOn = j.isOn and true }";
    let mut db = TestDb::new();
    let (_, java_id) = db.add_file_at("src/p/J.java", java, Language::Java);
    let (kt_file, kt_id) = db.add_file_at("src/q/F.kt", kt, Language::Kotlin);
    db.seal_workspace();
    let pair = |old: &str, new: &str| (old.to_owned(), new.to_owned());
    for update in ["size++", "size +="] {
        let offset = at(kt, update, 0);
        let (_, placeholder) = prepare_rename(db.db(), kt_file, offset).unwrap();
        assert_eq!(placeholder, "getSize");
        let renamed = rename(db.db(), kt_file, offset, "getCount").unwrap();
        let mut in_kotlin = vec![pair("size", "count"); 4];
        in_kotlin.push(pair("setSize", "setCount"));
        assert_eq!(texts(&renamed, kt_id, kt), in_kotlin);
        assert_eq!(
            texts(&renamed, java_id, java),
            [
                pair("getSize", "getCount"),
                pair("setSize", "setCount"),
                pair("setSize", "setCount"),
                pair("getSize", "getCount"),
            ]
        );
        for not_a_getter in ["count", "setCount"] {
            assert!(matches!(
                rename(db.db(), kt_file, offset, not_a_getter),
                Err(RenameError::NotRenamable { .. })
            ));
        }
    }
}

/// REQ-9971: the getter names the property of both accessors, so a compound
/// write renamed from an `is` getter to a `get` one gives a plain write the
/// new getter's property too.
#[test]
fn a_compound_write_of_an_is_property_follows_the_getter() {
    let java = "package p;\npublic class J { public N isN() { return null; } public void setN(N n) {} public static class N {} }";
    let kt = "package q\nimport p.J\noperator fun J.N.plus(i: Int): J.N = this\nfun f(j: J, n: J.N) {\n j.isN += 1\n j.isN = n\n}";
    let mut db = TestDb::new();
    db.add_file_at("src/p/J.java", java, Language::Java);
    let (kt_file, kt_id) = db.add_file_at("src/q/F.kt", kt, Language::Kotlin);
    db.seal_workspace();
    let from = at(kt, "isN +=", 0);
    for (new_name, property) in [("getTop", "top"), ("isTop", "isTop")] {
        let renamed = rename(db.db(), kt_file, from, new_name).unwrap();
        assert_eq!(
            texts(&renamed, kt_id, kt),
            vec![("isN".to_owned(), property.to_owned()); 2]
        );
    }
}

/// REQ-9916: `isCallback` is the getter and its property alike. A call of
/// the property's value takes the new property's name and a call of the
/// getter the new getter's.
#[test]
fn a_java_is_getter_renames_the_calls_of_its_value_as_the_property() {
    let java = "package p;\npublic class J { public interface Hook { int run(); } public Hook isCallback() { return null; } }";
    let kt = "package q\nimport p.J\noperator fun J.Hook.invoke(a: Int): Int = a\nfun f(j: J, k: J?): Int {\n j.isCallback(1)\n k?.isCallback(2)\n with(j) { isCallback(3) }\n j.isCallback()\n return j.isCallback()(4)\n}\nclass S : J() { fun g(): Int = isCallback(5) }\nfun <T, R> with(t: T, b: T.() -> R): R = t.b()";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_file_at("src/p/J.java", java, Language::Java);
    let (_, kt_id) = db.add_file_at("src/q/F.kt", kt, Language::Kotlin);
    db.seal_workspace();
    let of = |new_name: &str| {
        let from = at(java, "isCallback", 0);
        let renamed = rename(db.db(), java_file, from, new_name).unwrap();
        texts(&renamed, kt_id, kt)
            .into_iter()
            .map(|(old, new)| {
                assert_eq!(old, "isCallback");
                new
            })
            .collect::<Vec<_>>()
    };
    let (value, getter) = ("handler", "getHandler");
    assert_eq!(
        of("getHandler"),
        [value, value, value, getter, getter, value]
    );
    assert_eq!(of("isReady"), vec!["isReady"; 6]);
    // The value's call has no name to take where the getter is none.
    assert!(matches!(
        rename(db.db(), java_file, at(java, "isCallback", 0), "fetch"),
        Err(RenameError::NotRenamable { .. })
    ));
}

/// REQ-9971: the setter of an `is` property is written by the getter's
/// name.
#[test]
fn a_java_setter_renames_the_writes_of_an_is_property() {
    let java = "package p;\npublic class J { private boolean isOpen; public boolean isOpen() { return isOpen; } public void setOpen(boolean b) { isOpen = b; } }";
    let kt = "package q\nimport p.J\nfun f(j: J) { j.isOpen = !j.isOpen }";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_file_at("src/p/J.java", java, Language::Java);
    let (_, kt_id) = db.add_file_at("src/q/F.kt", kt, Language::Kotlin);
    db.seal_workspace();
    let renamed = rename(db.db(), java_file, at(java, "setOpen", 0), "setShut").unwrap();
    assert_eq!(starts(&renamed, kt_id), [at(kt, "isOpen", 0)]);
    assert_eq!(
        texts(&renamed, kt_id, kt),
        [("isOpen".to_owned(), "isShut".to_owned())]
    );
}

/// REQ-9971: a Kotlin class that overrides the Java accessors keeps the
/// property, whose uses are renamed with the accessor it overrides.
#[test]
fn a_java_accessor_renames_the_property_of_its_kotlin_override() {
    let java = "package p;\npublic interface J { String getName(); void setName(String n); }";
    let kt = "package q\nimport p.J\nclass K : J {\n override fun getName(): String = \"\"\n override fun setName(n: String) {}\n}\nfun f(k: K): String { k.name = \"a\"; return k.name }";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_file_at("src/p/J.java", java, Language::Java);
    let (_, kt_id) = db.add_file_at("src/q/F.kt", kt, Language::Kotlin);
    db.seal_workspace();
    let of = |method: &str, new: &str| {
        texts(
            &rename(db.db(), java_file, at(java, method, 0), new).unwrap(),
            kt_id,
            kt,
        )
    };
    let edits = |method: &str, new: &str| {
        [
            (method.to_owned(), new.to_owned()),
            ("name".to_owned(), "title".to_owned()),
        ]
    };
    assert_eq!(of("setName", "setTitle"), edits("setName", "setTitle"));
    assert_eq!(of("getName", "getTitle"), edits("getName", "getTitle"));
}

/// REQ-9916: an `is` property's own name is also its getter, so the
/// language of each use decides which it spells: Java's `isOpen()`
/// becomes the getter kotlinc gives `shut`, and Kotlin's read the name.
#[test]
fn a_kotlin_is_property_renames_its_java_getter_by_the_new_name() {
    let kt = "package p\nclass Box {\n var isOpen: Boolean = false\n}\nfun k(b: Box): Boolean = b.isOpen";
    let java = "package q;\nimport p.Box;\nclass User { boolean f(Box b) { b.setOpen(true); return b.isOpen(); } }";
    let mut db = TestDb::new();
    let (kt_file, kt_id) = db.add_file_at("src/p/Box.kt", kt, Language::Kotlin);
    let (_, java_id) = db.add_file_at("src/q/User.java", java, Language::Java);
    db.seal_workspace();
    let shut = rename(db.db(), kt_file, at(kt, "isOpen", 0), "shut").unwrap();
    assert_eq!(
        texts(&shut, java_id, java),
        [("setOpen", "setShut"), ("isOpen", "getShut")].map(|(a, b)| (a.to_owned(), b.to_owned()))
    );
    assert_eq!(
        texts(&shut, kt_id, kt),
        [("isOpen", "shut"), ("isOpen", "shut")].map(|(a, b)| (a.to_owned(), b.to_owned()))
    );
}

/// REQ-9916: a Java `is` getter's name is also the property Kotlin
/// reads it as, so a Kotlin read takes the new getter's property and a
/// Kotlin call the new name, and a new name that isn't a getter is
/// refused for the read.
#[test]
fn a_java_is_getter_renames_its_kotlin_reads_and_calls() {
    let java = "package p;\npublic class J { public boolean isOpen() { return true; } }";
    let kt = "package q\nimport p.J\nfun f(j: J): Boolean = j.isOpen && j.isOpen()";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_file_at("src/p/J.java", java, Language::Java);
    let (_, kt_id) = db.add_file_at("src/q/F.kt", kt, Language::Kotlin);
    db.seal_workspace();
    let renamed = rename(db.db(), java_file, at(java, "isOpen", 0), "getState").unwrap();
    assert_eq!(
        texts(&renamed, kt_id, kt),
        [("isOpen", "state"), ("isOpen", "getState")].map(|(a, b)| (a.to_owned(), b.to_owned()))
    );
    assert!(matches!(
        rename(db.db(), java_file, at(java, "isOpen", 0), "fetch"),
        Err(RenameError::NotRenamable { .. })
    ));
}

/// REQ-9917: Kotlin reads `getURL()` as `url`, lowercasing the whole
/// leading capital run, so the read is found and renamed with it.
#[test]
fn a_java_acronym_getter_renames_its_kotlin_property_reads() {
    let java = "package p;\npublic class J { public String getURL() { return \"\"; } }";
    let kt = "package q\nimport p.J\nfun f(j: J): String = j.url";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_file_at("src/p/J.java", java, Language::Java);
    let (_, kt_id) = db.add_file_at("src/q/F.kt", kt, Language::Kotlin);
    db.seal_workspace();
    let renamed = rename(db.db(), java_file, at(java, "getURL", 0), "getHTMLText").unwrap();
    assert_eq!(
        texts(&renamed, kt_id, kt),
        [("url".to_owned(), "htmlText".to_owned())]
    );
}

/// REQ-1334, ADR-0766: a rename edits a name where an annotation's
/// element value uses it, so `@A(x = C.class)` names the new class.
#[test]
fn a_rename_edits_names_in_element_values() {
    let text = crate::navigation::tests::ELEMENT_VALUES;
    let mut db = TestDb::new();
    let (file, id) = db.add_file_at("src/q/U.java", text, Language::Java);
    db.seal_workspace();
    for (from, uses, to) in [
        ("C {}", vec![at(text, "C.class", 0)], "D"),
        ("K = 1", vec![at(text, "K)", 0), at(text, "K)", 1)], "L"),
        ("W }", vec![at(text, "W)", 0)], "X"),
        ("V, W", vec![at(text, "V; }", 0)], "Y"),
    ] {
        let edit = rename(db.db(), file, at(text, from, 0), to).unwrap();
        let edited = starts(&edit, id);
        for site in uses {
            assert!(edited.contains(&site), "{from}: {edited:?}");
        }
    }
}

#[test]
fn a_class_renames_with_its_constructors_uses_and_file() {
    let text = "class Box { Box() {} Box(int n) {} Box copy() { return new Box(); } }";
    let mut db = TestDb::new();
    let (file, id) = db.add_file_at("src/Box.java", text, Language::Java);
    db.seal_workspace();
    let edit = rename(db.db(), file, at(text, "Box", 0), "Crate").unwrap();
    let expected: Vec<TextSize> = (0..5).map(|n| at(text, "Box", n)).collect();
    assert_eq!(starts(&edit, id), expected);
    assert_eq!(edit.moves, [(id, "Crate.java".to_owned())]);
}

#[test]
fn a_record_renames_from_its_header_and_from_a_use() {
    let text = "record Pt(int x, int y) { Pt { } static Pt origin() { return new Pt(0, 0); } }";
    let mut db = TestDb::new();
    let (file, id) = db.add_file_at("src/Pt.java", text, Language::Java);
    db.seal_workspace();
    let expected: Vec<TextSize> = (0..4).map(|n| at(text, "Pt", n)).collect();
    for site in [at(text, "Pt", 0), at(text, "Pt(0", 0)] {
        let edit = rename(db.db(), file, site, "Point").unwrap();
        assert_eq!(starts(&edit, id), expected, "{:?}", texts(&edit, id, text));
        assert_eq!(edit.moves, [(id, "Point.java".to_owned())]);
    }
}

#[test]
fn a_record_component_renames_from_its_header_and_from_a_use() {
    let text = "record Pt(int x) { Pt { x = x; } int twice() { return x + x(); } }";
    let mut db = TestDb::new();
    let (file, id) = db.add_file_at("src/Pt.java", text, Language::Java);
    db.seal_workspace();
    let expected: Vec<TextSize> = (0..5).map(|n| at(text, "x", n)).collect();
    // The compact constructor reads `x` as its parameter (JLS 8.10.4.2),
    // which is the component all the same.
    for site in [at(text, "x", 0), at(text, "x = x", 0), at(text, "x()", 0)] {
        let edit = rename(db.db(), file, site, "y").unwrap();
        assert_eq!(starts(&edit, id), expected, "{:?}", texts(&edit, id, text));
    }
}

/// JLS 8.10.4.2: a compact constructor's body reads a component as its
/// parameter, and every other body as the record's field. Both name the
/// component, in a record a method declares too.
#[test]
fn a_compact_constructor_names_the_component_its_parameter_is() {
    for text in [
        "record Pt(int x) { Pt { x = 1; } int get() { return x; } }",
        "class A { void f() { record Pt(int x) { Pt { x = 1; } int get() { return x; } } } }",
    ] {
        let mut db = TestDb::new();
        let (file, _) = db.add_java(text);
        db.seal_workspace();
        let symbols = |site| named_symbols_at(db.db(), file, at(text, site, 0));
        let read = symbols("x; }");
        assert!(matches!(read[..], [DefKind::Field(_)]), "{text}");
        assert!(symbols("x = 1") == read, "{text}");
    }
}

/// A Kotlin primary constructor without a keyword has no identifier of
/// its own. Class rename edits the class name, its type references and
/// constructor calls.
#[test]
fn a_kotlin_class_renames_without_its_primary_constructor_parameters() {
    let kt = "class P(val size: Int) {\n}\nfun g(p: P) = p.size\nfun create() = P(1)";
    let mut db = TestDb::new();
    let (file, id) = db.add_file_at("src/P.kt", kt, Language::Kotlin);
    db.seal_workspace();
    for site in [at(kt, "P", 0), at(kt, "P(1)", 0)] {
        let edit = rename(db.db(), file, site, "Q").unwrap();
        assert_eq!(
            texts(&edit, id, kt),
            [("P", "Q"), ("P", "Q"), ("P", "Q")].map(|(a, b)| (a.to_owned(), b.to_owned()))
        );
        assert_eq!(edit.moves, [(id, "Q.kt".to_owned())]);
    }
}

#[test]
fn kotlin_implicit_constructions_rename_with_their_classes() {
    let kt = "class Bare\nclass Holder { class Nested }\nfun bare() = Bare()\nfun nested() = Holder.Nested()";
    let mut db = TestDb::new();
    let (file, id) = db.add_file_at("src/Bare.kt", kt, Language::Kotlin);
    db.seal_workspace();
    for (name, replacement) in [("Bare", "Empty"), ("Nested", "Inside")] {
        let expected = [at(kt, name, 0), at(kt, name, 1)];
        for site in expected {
            let edit = rename(db.db(), file, site, replacement).unwrap();
            assert_eq!(starts(&edit, id), expected, "{name}");
        }
    }
}

/// A `val` parameter of a primary constructor declares a property that
/// renames from its header and uses in bodies.
#[test]
fn a_kotlin_constructor_property_renames_from_its_header_and_from_a_use() {
    let kt = "class P(val size: Int, step: Int) {\n fun f() = size\n}\n\
              fun g(p: P) = p.size + p.f()";
    let mut db = TestDb::new();
    let (file, id) = db.add_file_at("src/P.kt", kt, Language::Kotlin);
    db.seal_workspace();
    let expected: Vec<TextSize> = (0..3).map(|n| at(kt, "size", n)).collect();
    for site in [at(kt, "size", 0), at(kt, "size", 2)] {
        let edit = rename(db.db(), file, site, "length").unwrap();
        assert_eq!(starts(&edit, id), expected, "{:?}", texts(&edit, id, kt));
    }
}

/// JLS 8.10.4: a canonical constructor's parameters carry the names of
/// the components, and an explicit accessor is the component's own.
#[test]
fn a_record_component_renames_with_its_explicit_accessor_and_canonical_parameter() {
    let text = "record Pt(int x) { Pt(int x) { this.x = x; } public int x() { return x; } }\n\
                class U { int f(Pt p) { return p.x(); } }";
    let mut db = TestDb::new();
    let (file, id) = db.add_file_at("src/Pt.java", text, Language::Java);
    db.seal_workspace();
    let expected: Vec<TextSize> = (0..7).map(|n| at(text, "x", n)).collect();
    for site in [at(text, "x", 0), at(text, "x()", 1), at(text, "x =", 0)] {
        let edit = rename(db.db(), file, site, "y").unwrap();
        assert_eq!(starts(&edit, id), expected, "{:?}", texts(&edit, id, text));
    }
}

/// An overload of an accessor's name is a method of its own, so its
/// rename leaves the component alone.
#[test]
fn an_overload_of_an_accessor_renames_alone() {
    let text = "record Pt(int x) { void x(int a) {} int g() { return x(); } }";
    let mut db = TestDb::new();
    let (file, id) = db.add_file_at("src/Pt.java", text, Language::Java);
    db.seal_workspace();
    let edit = rename(db.db(), file, at(text, "x(int", 0), "y").unwrap();
    assert_eq!(starts(&edit, id), [at(text, "x(int", 0)]);
}

/// REQ-8754, ADR-0439: renaming the Kotlin class a file is named after
/// renames the file, and the Java that names the file's facade class
/// follows the facade's new name, unless `@file:JvmName` pins it.
#[test]
fn a_kotlin_class_renames_with_its_file_facade() {
    let kt = "package p\n\nclass Box\n\nfun helper() = 1\n";
    let java = "package q;\n\nimport p.BoxKt;\n\nclass U { int f() { return BoxKt.helper(); } }";
    let mut db = TestDb::new();
    let (kt_file, kt_id) = db.add_file_at("src/p/Box.kt", kt, Language::Kotlin);
    let (_, java_id) = db.add_file_at("src/q/U.java", java, Language::Java);
    db.seal_workspace();
    let renamed = rename(db.db(), kt_file, at(kt, "Box", 0), "Crate").unwrap();
    assert_eq!(renamed.moves, [(kt_id, "Crate.kt".to_owned())]);
    assert_eq!(
        texts(&renamed, java_id, java),
        ["BoxKt"; 2].map(|old| (old.to_owned(), "CrateKt".to_owned()))
    );
    let pinned = "@file:JvmName(\"BoxKt\")\npackage p\n\nclass Box\n\nfun helper() = 1\n";
    let mut db = TestDb::new();
    let (kt_file, _) = db.add_file_at("src/p/Box.kt", pinned, Language::Kotlin);
    let (_, java_id) = db.add_file_at("src/q/U.java", java, Language::Java);
    db.seal_workspace();
    let renamed = rename(db.db(), kt_file, at(pinned, "Box\n", 0), "Crate").unwrap();
    assert!(texts(&renamed, java_id, java).is_empty(), "{renamed:?}");
}

#[test]
fn a_method_renames_with_its_overrides() {
    let text = "class Base { void run() {} }\nclass Sub extends Base { void run() { run(); } }";
    let mut db = TestDb::new();
    let (file, id) = db.add_java(text);
    db.seal_workspace();
    let edit = rename(db.db(), file, at(text, "run", 0), "go").unwrap();
    let expected: Vec<TextSize> = (0..3).map(|n| at(text, "run", n)).collect();
    assert_eq!(starts(&edit, id), expected);
}

/// The bodies of enum constants override the methods of their enum.
#[test]
fn a_method_renames_with_the_bodies_of_enum_constants() {
    let java = "enum E { A { void run() {} }; abstract void run(); void f() { run(); } }";
    let kotlin =
        "enum class E { A { override fun run() {} }; abstract fun run()\n fun f() = run() }";
    for (text, language) in [(java, Language::Java), (kotlin, Language::Kotlin)] {
        for declaration in [0, 1] {
            let mut db = TestDb::new();
            let (file, id) = db.add_file_lang(text, language);
            db.seal_workspace();
            let edit = rename(db.db(), file, at(text, "run", declaration), "go").unwrap();
            let expected: Vec<TextSize> = (0..3).map(|n| at(text, "run", n)).collect();
            assert_eq!(starts(&edit, id), expected, "{text} #{declaration}");
        }
    }
}

#[test]
fn a_rename_is_refused_for_what_it_must_not_change() {
    let text = "class A { int a; int b; public String toString() { return \"\"; } \
                public static void main(String[] args) {} void f() { int x = a; } }";
    let mut db = TestDb::new();
    let (file, _) = db.add_java(text);
    db.seal_workspace();
    assert_eq!(
        rename(db.db(), file, at(text, "a;", 0), "b"),
        Err(RenameError::Conflict {
            conflicting_with: "b".into()
        })
    );
    assert_eq!(
        rename(db.db(), file, at(text, "a;", 0), "class"),
        Err(RenameError::InvalidName("class".into()))
    );
    assert!(matches!(
        rename(db.db(), file, at(text, "toString", 0), "show"),
        Err(RenameError::NotRenamable { .. })
    ));
    assert!(matches!(
        prepare_rename(db.db(), file, at(text, "main", 0)),
        Err(RenameError::NotRenamable { .. })
    ));
    let (range, name) = prepare_rename(db.db(), file, at(text, "x =", 0)).unwrap();
    assert_eq!((range.start(), name.as_str()), (at(text, "x =", 0), "x"));
}

/// JLS 8.4.2: a method clashes with one of its new name only when their
/// parameters erase alike, so a rename into a different overload goes
/// ahead and one into the same signature is refused.
#[test]
fn a_method_renames_into_another_overload_but_not_its_signature() {
    let text = "class A {\n  static String pad(String s, int w) { return s; }\n  \
                static <T> String join(Iterable<T> items, String sep) { return sep; }\n  \
                static String trim(String s, int w) { return s; }\n}";
    let mut db = TestDb::new();
    let (file, _) = db.add_java(text);
    db.seal_workspace();
    assert!(rename(db.db(), file, at(text, "join", 0), "pad").is_ok());
    assert_eq!(
        rename(db.db(), file, at(text, "trim", 0), "pad"),
        Err(RenameError::Conflict {
            conflicting_with: "pad".into()
        })
    );
    // A type variable erases to its bound, `Object` without one, so a
    // generic method clashes with one taking what it erases to.
    let generic = "class Base {}\nclass B {\n  <T> void f(T x) {}\n  <U> void h(U x) {}\n  \
                   <N extends Base> void k(N x) {}\n  void m(Base x) {}\n  \
                   void g(String x) {}\n}";
    let mut db = TestDb::new();
    let (file, _) = db.add_java(generic);
    db.seal_workspace();
    for (from, to) in [("h(", "f"), ("k(", "m")] {
        assert!(
            matches!(
                rename(db.db(), file, at(generic, from, 0), to),
                Err(RenameError::Conflict { .. })
            ),
            "{from} into {to}"
        );
    }
    assert!(rename(db.db(), file, at(generic, "k(", 0), "g").is_ok());
}

/// REQ-1452: a rename whose new name would hide another declaration
/// from a reference, or be hidden from one of its own, changes what the
/// code means, so it's refused. A use before the local's declaration,
/// and a qualified use, see the field either way.
#[test]
fn a_rename_that_shadows_or_is_shadowed_is_refused() {
    let text = "class A {\n  String name = \"n\";\n  String early() { return name; }\n  \
                String f() { String before = name; int sum = 1; return this.name + name + sum; }\n}";
    let mut db = TestDb::new();
    let (file, _) = db.add_java(text);
    db.seal_workspace();
    let conflict = |at_offset, new_name: &str| {
        matches!(
            rename(db.db(), file, at_offset, new_name),
            Err(RenameError::Conflict { .. })
        )
    };
    assert!(
        conflict(at(text, "sum", 0), "name"),
        "a local hides a field"
    );
    assert!(
        conflict(at(text, "name", 0), "sum"),
        "a local hides the field"
    );
    assert!(!conflict(at(text, "sum", 0), "total"));
    let lone = "class B {\n  String name = \"n\";\n  String f() { return this.name; }\n  \
                int g() { int sum = 1; return sum; }\n}";
    let mut db = TestDb::new();
    let (file, _) = db.add_java(lone);
    db.seal_workspace();
    assert!(
        rename(db.db(), file, at(lone, "name", 0), "sum").is_ok(),
        "no use of the field sees the local"
    );
}

#[test]
fn identifiers_follow_the_language() {
    assert!(is_identifier("$value", Language::Java));
    assert!(is_identifier("val", Language::Java));
    assert!(!is_identifier("1st", Language::Java));
    assert!(!is_identifier("a b", Language::Java));
    // Kotlin writes any of these in backticks.
    for name in ["$value", "val", "1st", "a b"] {
        assert!(is_identifier(name, Language::Kotlin), "{name}");
    }
    for name in ["", "a.b", "a`b", "a/b", "<init>"] {
        assert!(!is_identifier(name, Language::Kotlin), "{name}");
    }
}

/// JLS 3.8 gives a Java identifier the characters `Character` classifies: a
/// currency sign and a connector are among them, a circled letter isn't.
#[test]
fn a_java_name_takes_the_characters_java_classifies() {
    for name in ["price\u{20ac}", "a\u{203f}b", "\u{20ac}uro"] {
        assert!(is_identifier(name, Language::Java), "{name}");
    }
    assert!(!is_identifier("\u{24b6}", Language::Java));
    for keyword in ["class", "goto", "strictfp", "true", "null", "_"] {
        assert!(!is_identifier(keyword, Language::Java), "{keyword}");
    }
    let text = "class A { int price = 1; int f() { return price; } }";
    let mut db = TestDb::new();
    let (file, id) = db.add_java(text);
    db.seal_workspace();
    let edit = rename(db.db(), file, at(text, "price", 0), "price\u{20ac}").expect("a rename");
    assert_eq!(starts(&edit, id).len(), 2);
}

#[test]
fn generated_serializer_is_read_only() {
    let mut db = TestDb::new();
    db.add_file_at(
        "src/kotlinx/serialization/Serialization.kt",
        "package kotlinx.serialization\nannotation class Serializable\ninterface KSerializer<T>",
        Language::Kotlin,
    );
    let text = "import kotlinx.serialization.Serializable\nimport kotlinx.serialization.KSerializer\n@Serializable class R<T>\nfun f(s: KSerializer<Int>) = R.serializer(s)";
    let (file, _) = db.add_file_at("src/R.kt", text, Language::Kotlin);
    db.seal_workspace();
    assert!(matches!(
        prepare_rename(db.db(), file, at(text, "serializer", 0)),
        Err(RenameError::NotRenamable {
            reason: "a generated declaration"
        })
    ));
    assert!(matches!(
        rename(db.db(), file, at(text, "serializer", 0), "other"),
        Err(RenameError::NotRenamable {
            reason: "a generated declaration"
        })
    ));
}

#[test]
fn generated_declarations_and_locals_are_read_only() {
    let text = "class Made { void f() { int value = 0; } }";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/generated/Made.java", text, Language::Java);
    db.seal_workspace();
    let modules = vlie_salsa::ModuleAssignments::builder(Default::default(), Default::default())
        .generated_roots(["src/generated".into()].into())
        .new(db.db());
    db.db_mut().set_module_assignments(modules);
    for needle in ["Made", "value"] {
        assert!(
            matches!(
                prepare_rename(db.db(), file, at(text, needle, 0)),
                Err(RenameError::NotRenamable { .. })
            ),
            "{needle}"
        );
    }
}

#[test]
fn declarations_in_a_conventional_generated_directory_are_read_only() {
    let text = "class Made { void f() {} }";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at(
        "target/generated-sources/annotations/Made.java",
        text,
        Language::Java,
    );
    db.seal_workspace();
    assert!(matches!(
        prepare_rename(db.db(), file, at(text, "Made", 0)),
        Err(RenameError::NotRenamable { .. })
    ));
}

#[test]
fn disjoint_blocks_do_not_conflict_or_hide_references() {
    let text =
        "class A { int field; int f() { { int left = 0; } { int right = 0; } return field; } }";
    let mut db = TestDb::new();
    let (file, _) = db.add_java(text);
    db.seal_workspace();
    for (old, new) in [("left", "right"), ("left", "field"), ("field", "left")] {
        assert!(
            rename(db.db(), file, at(text, old, 0), new).is_ok(),
            "{old} -> {new}"
        );
    }
}

#[test]
fn an_unrelated_module_can_use_the_new_class_name() {
    let mut db = TestDb::new();
    let (file, a) = db.add_java("class A {}");
    let (_, b) = db.add_java("class B {}");
    db.seal_workspace();
    let modules = vlie_salsa::ModuleAssignments::new(
        db.db(),
        [(a, "a".into()), (b, "b".into())].into(),
        [("a".into(), vec![]), ("b".into(), vec![])].into(),
    );
    db.db_mut().set_module_assignments(modules);
    assert!(rename(db.db(), file, 6u32.into(), "B").is_ok());
}

#[test]
fn sibling_override_conflicts_are_checked() {
    let text = "class A { void run() {} } class B extends A { void run() {} } class C extends A { void run() {} void stop() {} }";
    let mut db = TestDb::new();
    let (file, _) = db.add_java(text);
    db.seal_workspace();
    assert!(matches!(
        rename(db.db(), file, at(text, "run", 1), "stop"),
        Err(RenameError::Conflict { .. })
    ));
}

#[test]
fn string_escapes_are_not_names_and_escaped_backslashes_end_the_escape() {
    for name in ["n", "r", "t", "b", "f", "u0041", "uu0041"] {
        let text =
            format!(r#"class A {{ int {name}; String s = "hello\{name} \\{name} {name}"; }}"#);
        let mut db = TestDb::new();
        db.db_mut()
            .set_rename_options(vlie_core::config_defaults::RenameOptions {
                rename_in_strings_and_comments: true,
                ..Default::default()
            });
        let (file, id) = db.add_java(&text);
        db.seal_workspace();
        let start = TextSize::of("class A { int ");
        let tx = rename(db.db(), file, start, "word").unwrap();
        let end = TextSize::of(text.as_str()) - TextSize::of("\"; }") - TextSize::of(name);
        assert_eq!(
            starts(&tx, id),
            [start, end - TextSize::of(name) - TextSize::of(" "), end],
            "{text}"
        );
    }
}

#[test]
fn documentation_tags_keep_their_names_when_their_arguments_change() {
    let text = "/** {@link link} {@code link} */ class link {}";
    let mut db = TestDb::new();
    db.db_mut()
        .set_rename_options(vlie_core::config_defaults::RenameOptions {
            rename_in_strings_and_comments: true,
            ..Default::default()
        });
    let (file, id) = db.add_java(text);
    db.seal_workspace();
    let tx = rename(db.db(), file, at(text, "link", 3), "Node").unwrap();
    assert_eq!(starts(&tx, id), [1, 2, 3].map(|i| at(text, "link", i)));
}

#[test]
fn only_the_declaring_callables_documentation_names_its_parameter() {
    for (language, text) in [
        (
            Language::Java,
            "class A { /** @param param info */ void f(int param) {} /** @param param other */ void g(int param) {} }",
        ),
        (
            Language::Kotlin,
            "/** @param [param] info */\nfun f(param: Int) {}\n/** [param] */\nfun g(param: Int) {}",
        ),
    ] {
        let mut db = TestDb::new();
        db.db_mut()
            .set_rename_options(vlie_core::config_defaults::RenameOptions {
                rename_in_strings_and_comments: true,
                ..Default::default()
            });
        let (file, id) = db.add_file_at(
            if language == Language::Java {
                "A.java"
            } else {
                "A.kt"
            },
            text,
            language,
        );
        db.seal_workspace();
        let tx = rename(db.db(), file, at(text, "param", 2), "value").unwrap();
        assert_eq!(
            starts(&tx, id),
            [1, 2].map(|i| at(text, "param", i)),
            "{text}"
        );
    }
}

#[test]
fn rename_updates_whole_words_in_doc_comments_and_strings() {
    let text = "/** {@link Box} */ class Box { String s = \"Box Boxed\"; }";
    let mut db = TestDb::new();
    db.db_mut()
        .set_rename_options(vlie_core::config_defaults::RenameOptions {
            rename_in_strings_and_comments: true,
            ..Default::default()
        });
    let (file, id) = db.add_java(text);
    db.seal_workspace();
    let tx = rename(db.db(), file, at(text, "Box", 1), "Bag").unwrap();
    assert_eq!(starts(&tx, id), [0, 1, 2].map(|i| at(text, "Box", i)));
}

#[test]
fn a_method_rename_updates_javadoc_references_in_both_comment_styles() {
    let text = "class A {\n  void old(int a) {}\n  /** {@link #old(int)} {@link A<String>#old} */\n  int x;\n  /// [#old] and [text][A#old(int)]\n  int y;\n}";
    let mut db = TestDb::new();
    db.db_mut()
        .set_rename_options(vlie_core::config_defaults::RenameOptions {
            rename_in_strings_and_comments: true,
            ..Default::default()
        });
    let (file, id) = db.add_java(text);
    db.seal_workspace();
    let tx = rename(db.db(), file, at(text, "old", 0), "fresh").unwrap();
    assert_eq!(starts(&tx, id), [0, 1, 2, 3, 4].map(|i| at(text, "old", i)));
}

/// REQ-9929, REQ-9861, REQ-6047: an operator finds its function by its name,
/// so a rename of one an operator calls is refused, for an extension and an
/// override of the function too, and changes nothing. An editor learns so
/// before it asks for a name, at each name of the function and at the
/// operator.
#[test]
fn a_function_an_operator_calls_keeps_its_name() {
    let kt = "open class Money { open operator fun plus(o: Money): Money = o\n\
              operator fun minus(o: Money): Money = o }\n\
              class Coin : Money() { override operator fun plus(o: Money): Money = o }\n\
              operator fun Money.get(i: Int): Money = this\n\
              class H(val plus: Money)\n\
              fun f(a: Money, h: H) { a + h.plus\n a.plus(a)\n a.minus(a)\n a[1] }";
    let mut db = TestDb::new();
    let (file, id) = db.add_file_at("src/Money.kt", kt, Language::Kotlin);
    db.seal_workspace();
    for function in [
        "plus(o",
        "plus(o: Money): Money = o }",
        "plus(a)",
        "get(i",
        "+ h.plus",
        "1] }",
    ] {
        let offset = at(kt, function, 0);
        let refused = rename(db.db(), file, offset, "add").unwrap_err();
        assert!(
            matches!(refused, RenameError::NotRenamable { reason } if reason.contains("operator")),
            "{function}: {refused}"
        );
        assert_eq!(
            prepare_rename(db.db(), file, offset),
            Err(refused),
            "{function}"
        );
    }
    // One no operator calls is renamed at each call that spells it.
    let edit = rename(db.db(), file, at(kt, "minus", 0), "less").unwrap();
    assert_eq!(starts(&edit, id), [0, 1].map(|i| at(kt, "minus", i)));
    let (_, name) = prepare_rename(db.db(), file, at(kt, "minus", 1)).unwrap();
    assert_eq!(name, "minus");
    // An operand that spells another declaration of the name follows that.
    let edit = rename(db.db(), file, at(kt, "plus: Money", 0), "more").unwrap();
    assert_eq!(
        starts(&edit, id),
        [at(kt, "plus: Money", 0), at(kt, "plus\n", 0)]
    );
}

/// REQ-9861, REQ-9929: a name keeps its rename where an operator touches it:
/// an editor that selects `a` in `a+b` or `a[1]` asks at the end of `a`.
#[test]
fn a_name_that_touches_an_operator_is_renamed() {
    let kt = "class V { operator fun plus(o: V) = o\n operator fun get(i: Int) = this }\n\
              fun f(left: V, right: V) { left+right\n left[1] }";
    let mut db = TestDb::new();
    let (file, id) = db.add_file_at("src/V.kt", kt, Language::Kotlin);
    db.seal_workspace();
    for touching in ["+right", "[1]"] {
        let end = at(kt, touching, 0);
        let (range, name) = prepare_rename(db.db(), file, end).unwrap();
        assert_eq!((range.end(), name.as_str()), (end, "left"));
        let edit = rename(db.db(), file, end, "first").unwrap();
        assert_eq!(starts(&edit, id), [0, 1, 2].map(|i| at(kt, "left", i)));
    }
}

#[test]
fn property_override_rename_includes_interface_and_child() {
    let kt = "interface Named { val name: String }\nclass User(override val name: String) : Named\nfun show(n: Named) = n.name\nfun showUser(u: User) = u.name";
    let mut db = TestDb::new();
    let (file, id) = db.add_kotlin(kt);
    db.seal_workspace();
    for declaration in [0, 1] {
        let edit = rename(db.db(), file, at(kt, "name", declaration), "title").unwrap();
        assert_eq!(
            texts(&edit, id, kt),
            vec![("name".to_owned(), "title".to_owned()); 4]
        );
    }
}

#[test]
fn property_override_rename_includes_java_accessors() {
    let java = "package p; public interface Named { String getName(); void setName(String value); default String copy() { setName(getName()); return getName(); } }";
    let kt = "package p\ninterface Other { var name: String }\nclass User(override var name: String) : Named, Other { fun label() = \"$name\" }\nfun a(n: Other) = n.name\nfun b(n: User) = n.name";
    let mut db = TestDb::new();
    let (java_file, java_id) = db.add_java(java);
    let (file, id) = db.add_kotlin(kt);
    db.seal_workspace();
    for (source, offset, new_name) in [
        (file, at(kt, "name", 1), "title"),
        (java_file, at(java, "getName", 0), "getTitle"),
        (java_file, at(java, "setName", 0), "setTitle"),
    ] {
        let edit = rename(db.db(), source, offset, new_name).unwrap();
        assert_eq!(
            texts(&edit, id, kt),
            vec![("name".to_owned(), "title".to_owned()); 5]
        );
        assert_eq!(
            texts(&edit, java_id, java),
            [
                ("getName", "getTitle"),
                ("setName", "setTitle"),
                ("setName", "setTitle"),
                ("getName", "getTitle"),
                ("getName", "getTitle")
            ]
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
        );
    }
}

#[test]
fn property_override_rename_anonymous_and_accessors() {
    let kt = "package p\ninterface Named { val name: String }\nclass User(override var name: String) : Named\nfun make() = object : Named { override val name = \"x\"; fun read() = name }";
    let java = "package p; class J { Named make() { return new Named() { public String getName() { return \"x\"; } }; } void use(User u) { u.setName(\"x\"); } }";
    let mut db = TestDb::new();
    let (file, id) = db.add_kotlin(kt);
    let (java_file, java_id) = db.add_java(java);
    db.seal_workspace();
    for (source, offset, new_name) in [
        (file, at(kt, "name", 0), "title"),
        (file, at(kt, "name", 2), "title"),
        (java_file, at(java, "getName", 0), "getTitle"),
    ] {
        let edit = rename(db.db(), source, offset, new_name).unwrap();
        assert_eq!(
            texts(&edit, id, kt),
            vec![("name".to_owned(), "title".to_owned()); 4]
        );
        assert_eq!(
            texts(&edit, java_id, java),
            [("getName", "getTitle"), ("setName", "setTitle")]
                .map(|(a, b)| (a.to_owned(), b.to_owned()))
        );
    }
}

#[test]
fn property_override_rename_exact_accessors_and_receiver() {
    let kt = "package p\ninterface Named { val iOSVersion: String; var name: String; val url: String }\nclass User(override val iOSVersion: String, override var name: String, override val url: String) : Named { val String.name: String get() = this }";
    let java = "package p; class J implements Named { public String getIOSVersion() { return \"\"; } public String getName() { return \"\"; } public void setName(String v) {} public void setName(CharSequence v) {} public String getUrl() { return \"\"; } public String getURL() { return \"\"; } }";
    let mut db = TestDb::new();
    let (file, id) = db.add_kotlin(kt);
    let (java_file, java_id) = db.add_java(java);
    db.seal_workspace();
    let edit = rename(db.db(), file, at(kt, "name", 0), "title").unwrap();
    assert_eq!(
        texts(&edit, id, kt),
        vec![("name".to_owned(), "title".to_owned()); 2]
    );
    assert_eq!(
        texts(&edit, java_id, java),
        [("getName", "getTitle"), ("setName", "setTitle")]
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
    );
    for (old, new) in [("iOSVersion", "version"), ("url", "link")] {
        let edit = rename(db.db(), file, at(kt, old, 0), new).unwrap();
        assert_eq!(
            texts(&edit, java_id, java),
            [(
                vlie_item_tree::jvm_names::getter_name(old),
                vlie_item_tree::jvm_names::getter_name(new)
            )]
        );
    }
    let edit = rename(
        db.db(),
        java_file,
        at(java, "getIOSVersion", 0),
        "getVersion",
    )
    .unwrap();
    assert_eq!(
        texts(&edit, id, kt),
        vec![("iOSVersion".to_owned(), "version".to_owned()); 2]
    );
    let edit = rename(db.db(), java_file, at(java, "getURL", 0), "fetch").unwrap();
    assert!(texts(&edit, id, kt).is_empty());
    assert_eq!(
        texts(&edit, java_id, java),
        [("getURL".into(), "fetch".into())]
    );
    for (old, new) in [
        ("getName", "getURL"),
        ("setName", "setURL"),
        ("getName", "fetch"),
        ("setName", "store"),
    ] {
        assert!(
            matches!(
                rename(db.db(), java_file, at(java, old, 0), new),
                Err(RenameError::NotRenamable { .. })
            ),
            "{old} -> {new}"
        );
    }
}

#[test]
fn property_override_rename_validates_derived_names_and_ignores_java_local() {
    let kt = "package p\ninterface Named { var isOpen: Boolean }";
    let java = "package p; class J implements Named { public boolean isOpen() { return true; } public void setOpen(boolean value) {} public void setTaken(boolean value) {} void copy(boolean isShut) { setOpen(isShut); } }";
    let mut db = TestDb::new();
    let (file, id) = db.add_kotlin(kt);
    let (java_file, java_id) = db.add_java(java);
    db.seal_workspace();
    let edit = rename(db.db(), java_file, at(java, "setOpen", 0), "setShut").unwrap();
    assert_eq!(texts(&edit, id, kt), [("isOpen".into(), "isShut".into())]);
    assert_eq!(
        texts(&edit, java_id, java),
        [
            ("isOpen", "isShut"),
            ("setOpen", "setShut"),
            ("setOpen", "setShut")
        ]
        .map(|(a, b)| (a.to_owned(), b.to_owned()))
    );
    assert!(matches!(
        rename(db.db(), file, at(kt, "isOpen", 0), "isTaken"),
        Err(RenameError::Conflict { .. })
    ));
    assert!(matches!(
        rename(db.db(), java_file, at(java, "isOpen", 0), "getClass"),
        Err(RenameError::InvalidName(_))
    ));
}

#[test]
fn property_override_rename_val_to_var_uses_setter_spelling() {
    let kt = "package p\ninterface Named { val name: String }\nclass User(override var name: String) : Named";
    let java = "package p; class J { void use(User u) { u.setName(\"x\"); } }";
    let mut db = TestDb::new();
    let (file, id) = db.add_kotlin(kt);
    let (_, java_id) = db.add_java(java);
    db.seal_workspace();
    let edit = rename(db.db(), file, at(kt, "name", 0), "title").unwrap();
    assert_eq!(
        texts(&edit, id, kt),
        vec![("name".to_owned(), "title".to_owned()); 2]
    );
    assert_eq!(
        texts(&edit, java_id, java),
        [("setName".into(), "setTitle".into())]
    );
}

#[test]
fn property_override_rename_refuses_library_accessor() {
    let Some(image) = vlie_binary_archives::detect_jdk().path().map(|p| p.to_path_buf()) else {
        assert!(std::env::var_os("CI").is_none(), "JDK unavailable");
        return;
    };
    let Some(ct_sym) = vlie_library_index::jdk_release_view(&image, 17) else {
        assert!(
            std::env::var_os("CI").is_none(),
            "JDK release view unavailable"
        );
        return;
    };
    let mut db = TestDb::new();
    let kt = "class User(override val name: String) : java.io.File(\"\")";
    let (file, _) = db.add_kotlin(kt);
    let classpath = vlie_salsa::ClasspathInput::new(
        db.db(),
        vec![vlie_salsa::JarEntry::at_release(ct_sym, [7; 16], 17)].into(),
    );
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    assert!(matches!(
        rename(db.db(), file, at(kt, "name", 0), "title"),
        Err(RenameError::NotRenamable {
            reason: "a library declaration or its override"
        })
    ));
}

#[test]
fn property_override_rename_matches_inferred_and_array_setters() {
    let kt = "package p\nopen class Base { open var name = \"x\"; open var labels: Array<String> = arrayOf(\"x\") }";
    let java = "package p; class J extends Base { public void setName(String v) {} public void setName(int v) {} public void setLabels(String[] v) {} public void setLabels(int[] v) {} }";
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(kt);
    let (_, java_id) = db.add_java(java);
    db.seal_workspace();
    for (old, new, setter, replacement) in [
        ("name", "title", "setName", "setTitle"),
        ("labels", "tags", "setLabels", "setTags"),
    ] {
        let edit = rename(db.db(), file, at(kt, old, 0), new).unwrap();
        assert_eq!(
            texts(&edit, java_id, java),
            [(setter.into(), replacement.into())]
        );
    }
}

/// REQ-8604, REQ-9971: a Kotlin property that overrides both Java accessors
/// gives them one property name, so a write through the Java type takes the
/// name its read takes, also where an `is` property becomes a `get` one.
#[test]
fn a_kotlin_override_renames_the_writes_through_its_java_setter() {
    let java = "package p; public interface J { boolean isOpen(); void setOpen(boolean b); }";
    let kt = "package p\ninterface K : J { override var isOpen: Boolean }\nfun f(j: J) { j.isOpen = !j.isOpen }";
    let mut db = TestDb::new();
    let (_, java_id) = db.add_java(java);
    let (file, id) = db.add_kotlin(kt);
    db.seal_workspace();
    for (new_name, getter) in [("shut", "getShut"), ("isShut", "isShut")] {
        let edit = rename(db.db(), file, at(kt, "isOpen", 0), new_name).unwrap();
        assert_eq!(
            texts(&edit, id, kt),
            vec![("isOpen".to_owned(), new_name.to_owned()); 3]
        );
        assert_eq!(
            texts(&edit, java_id, java),
            [("isOpen", getter), ("setOpen", "setShut")].map(|(a, b)| (a.to_owned(), b.to_owned()))
        );
    }
}

/// REQ-8604, REQ-9971: a compound write names two accessors that one Kotlin
/// property overrides, and the rename edits their shared family once.
#[test]
fn a_compound_write_renames_the_property_that_overrides_both_accessors() {
    let java = "package p; public interface J { int getSize(); void setSize(int s); }";
    let kt = "package p\ninterface K : J { override var size: Int }\nfun f(j: J) { j.size += 1; j.size = 2 }";
    let mut db = TestDb::new();
    let (_, java_id) = db.add_java(java);
    let (file, id) = db.add_kotlin(kt);
    db.seal_workspace();
    let update = at(kt, "size +=", 0);
    let edit = rename(db.db(), file, update, "getCount").unwrap();
    assert_eq!(
        texts(&edit, id, kt),
        vec![("size".to_owned(), "count".to_owned()); 3]
    );
    assert_eq!(
        texts(&edit, java_id, java),
        [("getSize", "getCount"), ("setSize", "setCount")]
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
    );
    // Go to implementation of either accessor leads to the one property.
    let targets = crate::implementation(db.db(), file, update);
    assert_eq!(targets.len(), 1, "{targets:?}");
    assert_eq!(targets[0].focus_range.start(), at(kt, "size", 0));
}

#[test]
fn java_field_rename_includes_trivial_accessors_and_callers() {
    let java = "class Box { int count; int getCount() { return count; } void setCount(int v) { this.count = v; } int getCount(int v) { return v; } }";
    let caller = "class User { int f(Box b) { b.setCount(1); return b.getCount(); } }";
    let mut db = TestDb::new();
    let (file, id) = db.add_file_at("Box.java", java, Language::Java);
    let (_, caller_id) = db.add_file_at("User.java", caller, Language::Java);
    db.seal_workspace();
    let edit = rename(db.db(), file, at(java, "count", 0), "total").unwrap();
    assert_eq!(
        texts(&edit, id, java),
        [
            ("count", "total"),
            ("getCount", "getTotal"),
            ("count", "total"),
            ("setCount", "setTotal"),
            ("count", "total")
        ]
        .map(|(a, b)| (a.to_owned(), b.to_owned()))
    );
    assert_eq!(
        texts(&edit, caller_id, caller),
        [("setCount", "setTotal"), ("getCount", "getTotal")]
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
    );
}

#[test]
fn java_field_rename_refuses_accessor_conflicts() {
    let java =
        "class Box { int count; int getCount() { return count; } int getTotal() { return 0; } }";
    let mut db = TestDb::new();
    let (file, _) = db.add_java(java);
    db.seal_workspace();
    assert!(matches!(
        rename(db.db(), file, at(java, "count", 0), "total"),
        Err(RenameError::Conflict { .. })
    ));
}

#[test]
fn java_field_rename_options_gate_accessors_strings_and_comments() {
    let java = "class Box { int count; int getCount() { return count; } String text = \"count counter\"; /* count */ // count\n }";
    let referencing =
        "class User { int read(Box b) { return b.count; } String text = \"count\"; // count\n }";
    let unrelated = "class Other { String text = \"count\"; }";
    let mut db = TestDb::new();
    let (file, id) = db.add_file_at("Box.java", java, Language::Java);
    let (_, reference_id) = db.add_file_at("User.java", referencing, Language::Java);
    let (_, other_id) = db.add_file_at("Other.java", unrelated, Language::Java);
    db.seal_workspace();
    let default = rename(db.db(), file, at(java, "count", 0), "total").unwrap();
    assert_eq!(
        starts(&default, id),
        [
            at(java, "count", 0),
            at(java, "getCount", 0),
            at(java, "count", 1)
        ]
    );
    assert_eq!(
        starts(&default, reference_id),
        [at(referencing, "count", 0)]
    );
    db.db_mut()
        .set_rename_options(vlie_core::config_defaults::RenameOptions {
            rename_accessors: false,
            rename_in_strings_and_comments: true,
        });
    let edit = rename(db.db(), file, at(java, "count", 0), "total").unwrap();
    assert_eq!(
        starts(&edit, id),
        [0, 1, 2, 4, 5].map(|i| at(java, "count", i))
    );
    assert_eq!(
        starts(&edit, reference_id),
        [0, 1, 2].map(|i| at(referencing, "count", i))
    );
    assert!(starts(&edit, other_id).is_empty());
}

/// Overloaded trivial setters share text occurrences, which must each be edited once.
#[test]
fn java_field_rename_deduplicates_overloaded_setter_text() {
    let java = "class Box { int count; void setCount(int v) { this.count = v; } void setCount(short v) { this.count = v; } String text = \"setCount count\"; // setCount count\n }";
    let mut db = TestDb::new();
    let (file, id) = db.add_java(java);
    db.seal_workspace();
    db.db_mut()
        .set_rename_options(vlie_core::config_defaults::RenameOptions {
            rename_accessors: true,
            rename_in_strings_and_comments: true,
        });
    let DefKind::Field(field) = symbol_at(db.db(), file, at(java, "count", 0)).unwrap() else {
        panic!("expected a field");
    };
    let setters = accessors::field_accessors(db.db(), field, "total");
    assert_eq!(setters.len(), 2);
    let mut textual = RefactoringTransaction::new("Rename setters");
    let mut edited = FxHashSet::default();
    for (setter, new_name) in setters {
        text_occurrences(
            db.db(),
            file,
            &setter,
            "setCount",
            &new_name,
            &mut edited,
            &mut textual,
        )
        .unwrap();
    }
    assert_eq!(
        starts(&textual, id),
        [at(java, "setCount", 2), at(java, "setCount", 3)]
    );
    let edit = rename(db.db(), file, at(java, "count", 0), "total").unwrap();
    assert_eq!(
        texts(&edit, id, java),
        [
            ("count", "total"),
            ("setCount", "setTotal"),
            ("count", "total"),
            ("setCount", "setTotal"),
            ("count", "total"),
            ("setCount", "setTotal"),
            ("count", "total"),
            ("setCount", "setTotal"),
            ("count", "total"),
        ]
        .map(|(old, new)| (old.to_owned(), new.to_owned()))
    );
}

#[test]
fn java_field_rename_boolean_accessors_follow_overrides_and_kotlin_callers() {
    let java = "public class Box { boolean open; public boolean isOpen() { return this.open; } public void setOpen(boolean open) { this.open = open; } public boolean getOpen() { return !open; } } class Sub extends Box { @Override public boolean isOpen() { return super.isOpen(); } }";
    let kotlin = "fun use(b: Box) { b.setOpen(true); b.isOpen() }";
    let mut db = TestDb::new();
    let (source, id) = db.add_file_at("Box.java", java, Language::Java);
    let (_, kt_id) = db.add_file_at("Use.kt", kotlin, Language::Kotlin);
    db.seal_workspace();
    let edit = rename(db.db(), source, at(java, "open", 0), "closed").unwrap();
    let changes = texts(&edit, id, java);
    assert_eq!(
        changes
            .iter()
            .filter(|(old, new)| old == "isOpen" && new == "isClosed")
            .count(),
        3
    );
    assert!(changes.contains(&("setOpen".into(), "setClosed".into())));
    assert!(!changes.iter().any(|(old, _)| old == "getOpen"));
    assert_eq!(
        texts(&edit, kt_id, kotlin),
        [("setOpen", "setClosed"), ("isOpen", "isClosed")]
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
    );
}

#[test]
fn java_field_rename_follows_qualified_static_accessor_bodies() {
    let java = "class Box { static int count; static int getCount() { return Box.count; } static void setCount(int v) { Box.count = v; } }";
    let mut db = TestDb::new();
    let (source, id) = db.add_java(java);
    db.seal_workspace();
    let edit = rename(db.db(), source, at(java, "count", 0), "total").unwrap();
    assert_eq!(
        texts(&edit, id, java),
        [
            ("count", "total"),
            ("getCount", "getTotal"),
            ("count", "total"),
            ("setCount", "setTotal"),
            ("count", "total")
        ]
        .map(|(a, b)| (a.to_owned(), b.to_owned()))
    );
}

#[test]
fn invalid_name_rejected_before_accessor_override_check() {
    let dir = tempfile::tempdir().unwrap();
    let jar = vlie_service_tests::library_jar::library_jar(
        dir.path(),
        "lib/Base",
        &[("getCount", "()I")],
    );
    let java = "import lib.Base;\n\
                class Sub extends Base {\n\
                  int count;\n\
                  @Override public int getCount() { return count; }\n\
                }";
    let mut db = TestDb::new();
    let source = db.add_java(java).0;
    db.seal_workspace();
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![jar].into());
    db.db_mut().set_classpath(classpath);
    let err = rename(db.db(), source, at(java, "count", 0), "123bad").unwrap_err();
    assert!(
        matches!(err, RenameError::InvalidName { .. }),
        "expected InvalidName before library-accessor check, got {err:?}"
    );
}

#[test]
fn class_file_rename_handles_windows_separator() {
    let java = "package p; class Box {}";
    let mut db = TestDb::new();
    let (source, id) = db.add_file_at("src\\p\\Box.java", java, Language::Java);
    db.seal_workspace();
    let edit = rename(db.db(), source, at(java, "Box", 0), "Crate").unwrap();
    assert_eq!(edit.moves, [(id, "Crate.java".to_owned())]);
}

#[test]
fn rename_shadowing_respects_nested_and_sibling_scopes() {
    let java = "class Box {\n\
                  int count;\n\
                  int safe() { { int other = 1; } return count; }\n\
                  int shadowed() { int target = 1; { return count; } }\n\
                }";
    let mut db = TestDb::new();
    let source = db.add_java(java).0;
    db.seal_workspace();
    assert!(rename(db.db(), source, at(java, "count", 0), "other").is_ok());
    assert!(matches!(
        rename(db.db(), source, at(java, "count", 0), "target"),
        Err(RenameError::Conflict { .. })
    ));
}

/// A class is renamed where a module declaration names it as a service or a
/// provider, from there too.
#[test]
fn a_class_rename_follows_module_directives() {
    let text = "package p;\npublic class A {}\n";
    let module = "module m {\n    uses p.A;\n    provides p.A with p.A;\n}\n";
    let mut db = TestDb::new();
    let (class, class_id) = db.add_file_at("p/A.java", text, Language::Java);
    let (directives, module_id) = db.add_file_at("module-info.java", module, Language::Java);
    db.seal_workspace();
    for (file, offset) in [(class, at(text, "A", 0)), (directives, at(module, "A", 1))] {
        let renamed = rename(db.db(), file, offset, "Bee").unwrap();
        let uses = |count| vec![("A".to_owned(), "Bee".to_owned()); count];
        assert_eq!(texts(&renamed, class_id, text), uses(1));
        assert_eq!(texts(&renamed, module_id, module), uses(3));
    }
}

/// Whether renaming the first `old` of the first of `files` to `new` is
/// refused as a conflict; any other refusal fails the test.
fn conflicts(files: &[(&str, Language)], old: &str, new: &str) -> bool {
    let mut db = TestDb::new();
    let sources: Vec<_> = files
        .iter()
        .map(|(text, language)| db.add_file_lang(text, *language).0)
        .collect();
    db.seal_workspace();
    match rename(db.db(), sources[0], at(files[0].0, old, 0), new) {
        Ok(_) => false,
        Err(RenameError::Conflict { conflicting_with }) => {
            assert_eq!(conflicting_with, new);
            true
        }
        Err(other) => panic!("{old} to {new} in {files:?}: {other:?}"),
    }
}

/// REQ-1452: a method takes no name under which it would override, implement
/// or hide a method of a related class, or be overridden by one, as its calls
/// would then reach another method (JLS 8.4.8).
#[test]
fn a_method_takes_no_name_it_would_override_by() {
    for text in [
        "class A { void bar() {} } class B extends A { void foo() {} }",
        "class A { void foo() {} } class B extends A { void bar() {} }",
        "class A { void bar() {} } class M extends A {} class B extends M { void foo() {} }",
        "interface I { void bar(); } abstract class B implements I { public void foo() {} }",
        "interface I { void bar(); } class A { public void foo() {} } \
         abstract class C extends A implements I {}",
        "interface I { void foo(); } class A { public void bar() {} } \
         class B extends A implements I { public void foo() {} }",
        "class P {} class A<T> { void bar(T t) {} } class B extends A<P> { void foo(P p) {} }",
        "class A { static void bar() {} } class B extends A { static void foo() {} }",
        "class A { static void foo() {} } class B extends A { static void bar() {} }",
        "class A { void bar() {} } class B extends A { private void foo() {} }",
        "class A { void bar() {} void f() { new A() { void foo() {} }; } }",
        "enum E { X { void foo() {} }; void bar() {} }",
    ] {
        assert!(conflicts(&[(text, Language::Java)], "foo", "bar"), "{text}");
    }
    for text in [
        // A private method isn't inherited, nor is one of an interface that
        // is static.
        "class A { private void bar() {} } class B extends A { void foo() {} }",
        "class A { private void foo() {} } class B extends A { void bar() {} }",
        "interface I { static void bar() {} } class B implements I { void foo() {} }",
        // Other parameters make an overload.
        "class A { void bar(int i) {} } class B extends A { void foo() {} }",
        "class P {} class Q {} class A<T> { void bar(T t) {} } \
         class B extends A<P> { void foo(Q q) {} }",
        // The family takes the name as a whole.
        "class A { void foo() {} } class B extends A { void foo() {} }",
        "class A { void bar() {} } class B { void foo() {} }",
        "class A { int bar; } class B extends A { void foo() {} }",
    ] {
        assert!(
            !conflicts(&[(text, Language::Java)], "foo", "bar"),
            "{text}"
        );
    }
    // A method of package access isn't inherited in another package.
    let above = "package p; public class A { void bar() {} }";
    let below = "package q; public class B extends p.A { void foo() {} }";
    let java = Language::Java;
    assert!(!conflicts(&[(below, java), (above, java)], "foo", "bar"));
    let public = above.replace("void bar", "public void bar");
    assert!(conflicts(&[(below, java), (&public, java)], "foo", "bar"));
}

/// REQ-1452: a Kotlin function or property takes no name that a supertype or a
/// workspace subtype declares it with, nor does the accessor of a property
/// take that of a Java method.
#[test]
fn a_kotlin_member_takes_no_name_it_would_override_by() {
    for text in [
        "open class A { open fun bar() {} }\nclass B : A() { fun foo() {} }",
        "open class A { fun foo() {} }\nclass B : A() { fun bar() {} }",
        "interface I { fun bar() }\nabstract class B : I { fun foo() {} }",
        "open class A { open val bar = 1 }\nclass B : A() { val foo = 2 }",
        "open class A { open val foo = 1 }\nclass B : A() { var bar = 2 }",
        "open class A { open val bar = 1 }\nclass B(val foo: Int) : A()",
        "open class A { open val bar = 1 }\nclass B : A() { private val foo = 2 }",
        "open class A { open val Int.bar get() = 1 }\nclass B : A() { val Int.foo get() = 2 }",
    ] {
        assert!(
            conflicts(&[(text, Language::Kotlin)], "foo", "bar"),
            "{text}"
        );
    }
    for text in [
        "open class A { private fun bar() {} }\nclass B : A() { fun foo() {} }",
        "open class A { open fun bar(i: Int) {} }\nclass B : A() { fun foo() {} }",
        "open class A { open fun Int.bar() {} }\nclass B : A() { fun foo() {} }",
        "open class A { private val bar = 1 }\nclass B : A() { val foo = 2 }",
        "open class A { open val Int.bar get() = 1 }\nclass B : A() { val foo = 2 }",
        "open class A { open val foo = 1 }\nclass B : A() { override val foo = 2 }",
        "open class A { open val bar = 1 }\nclass B { val foo = 2 }",
    ] {
        assert!(
            !conflicts(&[(text, Language::Kotlin)], "foo", "bar"),
            "{text}"
        );
    }
    let any = "class B { fun same(other: Any?) = true }";
    let interface = "interface I { fun same(): Int }";
    assert!(conflicts(&[(any, Language::Kotlin)], "same", "equals"));
    assert!(conflicts(
        &[(interface, Language::Kotlin)],
        "same",
        "hashCode"
    ));
    let kotlin = "open class K { open var bar: Int = 1; open val sum: Int = 1 }";
    let getter = "class J extends K { public int foo() { return 1; } }";
    let setter = "class J extends K { public void foo(int v) {} }";
    let over = |java, new| {
        let files = [(java, Language::Java), (kotlin, Language::Kotlin)];
        conflicts(&files, "foo", new)
    };
    assert!(over(getter, "getBar"));
    assert!(over(setter, "setBar"));
    assert!(!over(setter, "getBar"));
    assert!(!over(setter, "setSum"));
    let java = "public class J { public int getBar() { return 1; } public void setSum(int v) {} }";
    let property = "class K : J() { val foo = 1 }";
    let over = |new| {
        let files = [(property, Language::Kotlin), (java, Language::Java)];
        conflicts(&files, "foo", new)
    };
    assert!(over("bar"));
    assert!(!over("sum"), "a `val` has no setter");
}

/// REQ-1452: `equals` of `Any` takes any value, so one that takes less is
/// another overload.
#[test]
fn a_kotlin_function_takes_the_name_equals_for_other_parameters() {
    let text = "class B { fun one(other: Any?) = true\n fun two(other: String) = true }";
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();
    let stdlib = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/crates/vlie-binary-library-tests/tests/fixtures/stdlib-slice.jar");
    crate::callables::tests::use_archives(&mut db, [stdlib]);
    let renamed = |old| rename(db.db(), file, at(text, old, 0), "equals");
    assert!(matches!(renamed("one"), Err(RenameError::Conflict { .. })));
    assert!(renamed("two").is_ok());
}

/// REQ-1452: a library class declares names a member can't take as well.
#[test]
fn a_member_takes_no_name_it_would_override_a_library_method_by() {
    let dir = tempfile::tempdir().unwrap();
    let jar = vlie_service_tests::library_jar::library_jar(
        dir.path(),
        "lib/Base",
        &[("getCount", "()I")],
    );
    let java = "class J extends lib.Base { public int size() { return 0; } }";
    let kotlin = "class K : lib.Base() { val size = 1 }";
    for (text, language, taken, free) in [
        (java, Language::Java, "getCount", "getTotal"),
        (kotlin, Language::Kotlin, "count", "total"),
    ] {
        let mut db = TestDb::new();
        let (file, _) = db.add_file_lang(text, language);
        db.seal_workspace();
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![jar.clone()].into());
        db.db_mut().set_classpath(classpath);
        let renamed = |new| rename(db.db(), file, at(text, "size", 0), new);
        assert!(
            matches!(renamed(taken), Err(RenameError::Conflict { .. })),
            "{text}"
        );
        assert!(renamed(free).is_ok(), "{text}");
    }
}

/// REQ-1452: a record component gives its accessor its name, and that must
/// not implement another method.
#[test]
fn a_record_component_takes_no_name_its_accessor_would_override_by() {
    for (header, class) in [
        ("record R(int foo) {", ""),
        ("record R(int foo) implements I {}", "interface I { default"),
    ] {
        for (parameters, taken) in [("()", true), ("(int i)", false)] {
            let text = format!("{header} {class} int bar{parameters} {{ return 1; }} }}");
            let java = Language::Java;
            assert_eq!(conflicts(&[(&text, java)], "foo", "bar"), taken, "{text}");
        }
    }
}

/// REQ-1452, JLS 8.3: a field may hide one it inherits under its new name, but
/// a use that then names the other field refuses the rename.
#[test]
fn a_field_hides_an_inherited_one_only_where_no_use_changes() {
    let refused = [
        // A use of the inherited field through the class or a subtype.
        "class A { int bar; } class B extends A { int foo; int g() { return bar; } }",
        "class A { int bar; } class B extends A { int foo; int g() { return this.bar; } }",
        "class A { int bar; } class B extends A { int foo; } \
         class C { int g(B b) { return b.bar; } }",
        "class A { int bar; } class B extends A { int foo; } \
         class C extends B { void g() { bar = 1; } }",
        "class A { static int bar; } class B extends A { static int foo; } \
         class C { int g() { return B.bar; } }",
        "class A { static final int bar = 1; } class B extends A { static int foo; } \
         @interface X { int value(); } @X(B.bar) class C {}",
        "interface A { int bar = 1; } class B implements A { int foo; \
         class N { int g() { return bar; } } }",
        "class A { int bar; } class B extends A { int foo; } \
         class C { Object o = new B() { int g() { return bar; } }; }",
        // A use of the renamed field through a subtype with the other one.
        "class A { int foo; } class B extends A { int bar; int g() { return foo; } }",
        "class A { int foo; } class B extends A { int bar; } \
         class C { int g(B b) { return b.foo; } }",
        "class O { int foo; class N extends X { int g() { return foo; } } } class X { int bar; }",
        // A use of a field of an enclosing class.
        "class O { int bar; class N { int foo; int g() { return bar; } } }",
    ];
    for text in refused {
        assert!(conflicts(&[(text, Language::Java)], "foo", "bar"), "{text}");
    }
    let accepted = [
        "class A { int bar; } class B extends A { int foo; int g() { return foo; } }",
        "class A { int bar; } class B extends A { int foo; int g() { return super.bar; } }",
        "class A { int bar; } class B extends A { int foo; int g(A a) { return a.bar; } }",
        "class A { int bar; int g() { return bar; } } class B extends A { int foo; }",
        "class A { static int bar; } class B extends A { static int foo; } \
         class C { int g() { return A.bar; } }",
        "class A { int foo; int g() { return foo; } } class B extends A { int bar; }",
        "class A { int foo; } class B extends A { int bar; int g() { return super.foo; } }",
        "class A { int bar; } class B extends A { int foo; class N extends A { \
         int g() { return bar; } } }",
        "class O { int bar; class N { int foo; int g() { return O.this.bar; } } }",
    ];
    for text in accepted {
        assert!(
            !conflicts(&[(text, Language::Java)], "foo", "bar"),
            "{text}"
        );
    }
}

/// REQ-1452: an import and a Kotlin use name a Java field through a class too.
#[test]
fn an_import_or_a_kotlin_use_of_a_hidden_field_refuses_the_rename() {
    let fields = "package p; public class B extends A { public static int foo; public int own; }";
    let above = "package p; public class A { public static int bar; public int mine; }";
    let refused = |old, new, user: &str, language| {
        let java = Language::Java;
        conflicts(&[(fields, java), (above, java), (user, language)], old, new)
    };
    let by = |class: &str| format!("import static p.{class}.bar; class C {{ int c = bar; }}");
    assert!(refused("foo", "bar", &by("B"), Language::Java));
    assert!(!refused("foo", "bar", &by("A"), Language::Java));
    let imported = |class: &str| format!("import p.{class}.bar\nval c = bar");
    assert!(refused("foo", "bar", &imported("B"), Language::Kotlin));
    assert!(!refused("foo", "bar", &imported("A"), Language::Kotlin));
    let all = |class: &str| format!("import static p.{class}.*; class C {{ int c = bar; }}");
    assert!(refused("foo", "bar", &all("B"), Language::Java));
    assert!(!refused("foo", "bar", &all("A"), Language::Java));
    let read = |class: &str| format!("fun f(x: p.{class}) = x.mine");
    assert!(refused("own", "mine", &read("B"), Language::Kotlin));
    assert!(!refused("own", "mine", &read("A"), Language::Kotlin));
    let implicit = |class: &str| format!("fun p.{class}.f() = \"$mine\"");
    assert!(refused("own", "mine", &implicit("B"), Language::Kotlin));
    assert!(!refused("own", "mine", &implicit("A"), Language::Kotlin));
}

/// REQ-1455, JLS 7.5.3: an import that names a static through a subclass is
/// renamed with it. It stays beside a copy where the name also imports an
/// overload that keeps it.
#[test]
fn an_inherited_static_renames_with_the_imports_of_a_subclass() {
    let above = "package p; public class A { public static int bar; \
                 public static void run() {} public static class Inner {} }";
    let below = "package p; public class B extends A { public static void run(int i) {} }";
    let java = "import static p.B.bar;\nimport static p.B.run;\nimport static p.B.Inner;\n\
                class C { int c = bar; Object o = new Inner(); void f() { run(); run(1); } }";
    let kotlin = "import p.B.bar\nval c = bar";
    let mut db = TestDb::new();
    let (file, _) = db.add_java(above);
    db.add_java(below);
    let (_, java_id) = db.add_java(java);
    let (_, kotlin_id) = db.add_kotlin(kotlin);
    db.seal_workspace();
    let changed = |old: &str, new: &str| {
        let edit = rename(db.db(), file, at(above, old, 0), new).unwrap();
        (texts(&edit, java_id, java), texts(&edit, kotlin_id, kotlin))
    };
    let edits = |edits: &[(&str, &str)]| -> Vec<(String, String)> {
        let owned = |&(old, new): &(&str, &str)| (old.to_owned(), new.to_owned());
        edits.iter().map(owned).collect()
    };
    let field = edits(&[("bar", "baz"), ("bar", "baz")]);
    assert_eq!(changed("bar", "baz"), (field.clone(), field));
    let class = edits(&[("Inner", "Core"), ("Inner", "Core")]);
    assert_eq!(changed("Inner", "Core"), (class, Vec::new()));
    let method = edits(&[("", "\nimport static p.B.go;"), ("run", "go")]);
    assert_eq!(changed("run", "go"), (method, Vec::new()));
}

/// REQ-1452: a value of a type variable or an intersection has the fields of
/// its bounds.
#[test]
fn a_field_used_through_a_type_variable_is_judged_by_its_bound() {
    let classes = "class A { int bar; } class B extends A { int foo; }";
    for (user, refused) in [
        (
            "class C { <T extends B> int g(T t) { return t.bar; } }",
            true,
        ),
        (
            "class C<T extends B, U extends T> { int g(U u) { return u.bar; } }",
            true,
        ),
        (
            "interface I {} class C { <T extends B & I> int g(T t) { return t.bar; } }",
            true,
        ),
        (
            "class C { <T extends A> int g(T t) { return t.bar; } }",
            false,
        ),
        (
            "class C { <T extends B> int g(T t) { return t.foo; } }",
            false,
        ),
    ] {
        let files = [(classes, Language::Java), (user, Language::Java)];
        let text = format!("{classes} {user}");
        assert_eq!(conflicts(&files, "foo", "bar"), refused, "{text}");
    }
}

/// REQ-1452, JLS 6.4.1: an inherited field hides a field or a local around the
/// class that inherits it, so a use of that one there is judged too.
#[test]
fn a_name_around_a_subtype_is_judged_against_the_field_it_inherits() {
    let field = "class B { int foo; } ";
    for (user, refused) in [
        (
            "class O { int bar; class D extends B { int g() { return bar; } } }",
            true,
        ),
        (
            "class X { int bar; } class O extends X { class D extends B { int g() { return bar; } } }",
            true,
        ),
        (
            "class O { int bar; Object o = new B() { int g() { return bar; } }; }",
            true,
        ),
        (
            "class O { int bar; void f() { class D extends B { int g() { return bar; } } } }",
            true,
        ),
        (
            "class O { void f() { class L { int bar; \
             class D extends B { int g() { return bar; } } } } }",
            true,
        ),
        (
            "class O { Object f(int bar) { return new B() { int g() { return bar; } }; } }",
            true,
        ),
        (
            "class O { void f(int bar) { class D extends B { class E { int g() { return bar; } } } } }",
            true,
        ),
        (
            "class O { int bar; int g() { return bar; } class D extends B {} }",
            false,
        ),
        (
            "class O { int bar; class D extends B { int g() { return O.this.bar; } } }",
            false,
        ),
        (
            "class O { int bar; class D extends B { int g(int bar) { return bar; } } }",
            false,
        ),
        (
            "class O { int bar; class D extends B { int bar; int g() { return bar; } } }",
            false,
        ),
        (
            "class D extends B { int bar; int g() { return bar; } class E extends B {} }",
            false,
        ),
        (
            "class O { Object f(int bar) { return new B() { int g() { return 1; } }.g() + bar; } }",
            false,
        ),
    ] {
        let text = format!("{field}{user}");
        let files = [(text.as_str(), Language::Java)];
        assert_eq!(conflicts(&files, "foo", "bar"), refused, "{text}");
    }
}
