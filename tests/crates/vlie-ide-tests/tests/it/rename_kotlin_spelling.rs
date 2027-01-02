// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Rename and find references across named argument labels, backticked names
//! and aliased imports.

use vlie_test_mocks::TestDb;

use rowan::TextSize;
use vlie_core::Language;
use vlie_ide_edit::transaction::RefactoringTransaction;
use vlie_ide_rename::rename::*;
use vlie_salsa::SourceFile;

/// The database of the Kotlin files `sources`, each at its path, and the
/// files in order.
fn kotlin(sources: &[(&str, &str)]) -> (TestDb, Vec<SourceFile>) {
    let mut db = TestDb::new();
    let files = sources
        .iter()
        .map(|(path, text)| db.add_file_at(path, text, Language::Kotlin).0)
        .collect();
    db.seal_workspace();
    (db, files)
}

fn at(text: &str, needle: &str, nth: usize) -> TextSize {
    TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
}

/// The text of `file` after `edit`.
fn applied(db: &TestDb, file: SourceFile, edit: &RefactoringTransaction) -> String {
    let mut text = file.content(db.db()).to_string();
    let id = file.file_id(db.db());
    if let Some(edits) = edit.file_edits.iter().find(|f| f.file == id) {
        let mut sorted: Vec<_> = edits.edits.iter().collect();
        sorted.sort_by_key(|e| std::cmp::Reverse(e.range.start()));
        for e in sorted {
            text.replace_range(std::ops::Range::<usize>::from(e.range), &e.new_text);
        }
    }
    text
}

/// Rename at `needle` of `files[0]` to `new_name` and give every file's text.
fn renamed(
    db: &TestDb,
    files: &[SourceFile],
    file: usize,
    needle: &str,
    new_name: &str,
) -> Vec<String> {
    let offset = at(files[file].content(db.db()), needle, 0);
    let edit = rename(db.db(), files[file], offset, new_name)
        .unwrap_or_else(|e| panic!("{needle} -> {new_name}: {e}"));
    files.iter().map(|&f| applied(db, f, &edit)).collect()
}

#[test]
fn a_parameter_renames_its_labels_in_every_caller() {
    let lib = "package p\nfun f(old: Int, other: Int = 0) = old\n";
    let user = "package q\nimport p.f\nfun g() { f(old = 1); f(other = 2, old = 3) }\n";
    let (db, files) = kotlin(&[("src/p/L.kt", lib), ("src/q/U.kt", user)]);
    let expected = [lib.replace("old", "new"), user.replace("old", "new")];
    assert_eq!(renamed(&db, &files, 0, "old", "new"), expected);
    // A rename starts at a label too.
    assert_eq!(renamed(&db, &files, 1, "old", "new"), expected);

    let offset = at(lib, "old", 0);
    let symbol = vlie_ide_symbol_queries::symbol_at(db.db(), files[0], offset).unwrap();
    let labels: Vec<TextSize> = vlie_ide_symbol_queries::find_references(db.db(), &symbol, false)
        .into_iter()
        .filter(|r| r.file == files[1].file_id(db.db()))
        .map(|r| r.range.start())
        .collect();
    assert_eq!(labels, [at(user, "old", 0), at(user, "old", 1)]);
}

#[test]
fn labels_follow_every_kind_of_callee() {
    let text = "package p
annotation class Tag(val old: Int)
open class Base(old: Int) { val kept = old }
class Sub : Base(old = 1)
class Made(old: Int) { val kept = old; constructor() : this(old = 2) }
class Member { fun m(old: Int) = old }
fun safe(k: Member?) = k?.m(old = 3)
fun make() = Made(old = 4)
@Tag(old = 5) class Tagged
fun local() {
    fun inner(old: Int) = old;
    inner(old = 6)
}
fun lambda(old: Int, block: () -> Unit) = old
fun trailing() = lambda(old = 7) {}
enum class E(old: Int) { A(old = 8); val kept = old }
abstract class Api { abstract fun call(old: Int) }
fun use(a: Api) = a.call(old = 9)
";
    let (db, files) = kotlin(&[("src/p/L.kt", text)]);
    for (needle, changed) in [
        (
            "old: Int) { val",
            &["old: Int) { val", "old }\nclass Sub", "old = 1"][..],
        ),
        (
            "old: Int) { val kept = old;",
            &[
                "old: Int) { val kept = old;",
                "old; constructor",
                "old = 2",
                "old = 4",
            ],
        ),
        (
            "old: Int) = old }",
            &["old: Int) = old }", "old }\nfun safe", "old = 3"],
        ),
        ("old: Int)\nopen", &["old: Int)\nopen", "old = 5"]),
        (
            "old: Int) = old;\n    inner",
            &["old: Int) = old;\n    inner", "old;\n    inner(", "old = 6"],
        ),
        (
            "old: Int, block",
            &["old: Int, block", "old\nfun trailing", "old = 7"],
        ),
        (
            "old: Int) { A",
            &["old: Int) { A", "old = 8", "old }\nabstract"],
        ),
        ("old: Int) }\nfun use", &["old: Int) }\nfun use", "old = 9"]),
    ] {
        let mut expected = text.to_owned();
        let mut ranges: Vec<usize> = changed
            .iter()
            .map(|part| text.find(part).unwrap() + part.find("old").unwrap())
            .collect();
        ranges.sort_unstable();
        for start in ranges.into_iter().rev() {
            expected.replace_range(start..start + 3, "new");
        }
        assert_eq!(
            renamed(&db, &files, 0, needle, "new"),
            [expected],
            "{needle}"
        );
    }
}

#[test]
fn a_constructor_property_renames_its_labels_and_copy_labels() {
    let text =
        "package p\ndata class Box(val old: Int)\nfun f(b: Box) = Box(old = 1).copy(old = b.old)\n";
    let (db, files) = kotlin(&[("src/p/L.kt", text)]);
    assert_eq!(
        renamed(&db, &files, 0, "old", "new"),
        [text.replace("old", "new")]
    );
}

#[test]
fn a_keyword_is_written_in_backticks_and_renames_back() {
    let lib =
        "package p\nfun take(old: Int) = old\nclass Box { var size = 1 }\nfun show() = \"$size\"\n";
    let user =
        "package q\nimport p.take\nimport p.Box\nfun g(b: Box) { take(old = 1); b.size = 2 }\n";
    let (db, files) = kotlin(&[("src/p/L.kt", lib), ("src/q/U.kt", user)]);
    let out = renamed(&db, &files, 0, "old", "in");
    assert_eq!(out[0], lib.replace("old", "`in`"));
    assert_eq!(out[1], user.replace("old", "`in`"));
    // Backticks typed with the name mean the same.
    assert_eq!(renamed(&db, &files, 0, "old", "`in`"), out);
    let out = renamed(&db, &files, 0, "take", "when it rains");
    assert!(out[1].contains("import p.`when it rains`"), "{}", out[1]);
    assert!(out[1].contains("`when it rains`(old = 1)"), "{}", out[1]);

    let back = "package p\nfun `in`(`a b`: Int) = `a b`\nfun g() = `in`(`a b` = 1)\n";
    let (db, files) = kotlin(&[("src/p/L.kt", back)]);
    assert_eq!(
        renamed(&db, &files, 0, "`in`", "plain"),
        [back.replace("`in`", "plain")]
    );
    assert_eq!(
        renamed(&db, &files, 0, "`a b`", "value"),
        [back.replace("`a b`", "value")]
    );
}

#[test]
fn a_name_backticks_cannot_write_is_refused() {
    let text = "package p\nfun take(old: Int) = old\n";
    let (db, files) = kotlin(&[("src/p/L.kt", text)]);
    for name in ["a.b", "a;b", "a`b", ""] {
        assert!(
            matches!(
                rename(db.db(), files[0], at(text, "take", 0), name),
                Err(RenameError::InvalidName(_))
            ),
            "{name}"
        );
    }
}

#[test]
fn a_name_a_java_use_cannot_spell_is_refused() {
    let kotlin = "package p\nclass Box { fun old() = 1 }\n";
    let java = "package p;\nclass U { int f(Box b) { return b.old(); } }\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Box.kt", kotlin, Language::Kotlin);
    db.add_file_at("src/p/U.java", java, Language::Java);
    db.seal_workspace();
    for name in ["new", "a b"] {
        assert!(
            matches!(
                rename(db.db(), file, at(kotlin, "old", 0), name),
                Err(RenameError::NotRenamable { .. })
            ),
            "{name}"
        );
    }
    assert!(rename(db.db(), file, at(kotlin, "old", 0), "in").is_ok());
}

/// Kotlin declares a class `record`, which a Java type use can't name (JLS
/// 3.9). A class no Java file names takes it.
#[test]
fn a_restricted_type_name_is_refused_for_a_java_use_alone() {
    let kotlin = "package p\nclass Box\nclass Lone\n";
    let java = "package p;\nclass U { Box b; }\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Box.kt", kotlin, Language::Kotlin);
    db.add_file_at("src/p/U.java", java, Language::Java);
    db.seal_workspace();
    assert!(matches!(
        rename(db.db(), file, at(kotlin, "Box", 0), "record"),
        Err(RenameError::NotRenamable { .. })
    ));
    assert!(rename(db.db(), file, at(kotlin, "Lone", 0), "record").is_ok());
}

#[test]
fn an_aliased_import_keeps_its_alias() {
    let lib = "package a\nclass Foo\nfun make(old: Int = 0) = Foo()\n";
    let user = "package q\nimport a.Foo as Bar\nimport a.make as build\nfun g(x: Bar): Bar = Bar().also { build(old = 1) }\n";
    let (db, files) = kotlin(&[("src/a/Foo.kt", lib), ("src/q/U.kt", user)]);
    let out = renamed(&db, &files, 0, "Foo", "Baz");
    assert_eq!(out[1], user.replace("a.Foo", "a.Baz"));
    let out = renamed(&db, &files, 0, "make", "create");
    assert_eq!(out[1], user.replace("a.make", "a.create"));
    let out = renamed(&db, &files, 0, "old", "new");
    assert_eq!(out[1], user.replace("old", "new"));
}

/// An import names every overload, so one that keeps its name keeps the
/// import and the renamed one gets its own.
#[test]
fn an_import_shared_with_another_overload_stays() {
    let lib = "package a\nfun make(x: Int) = x\nfun make(x: String) = x\n";
    let user = "package q\nimport a.make\nfun g() { make(1); make(\"\") }\n";
    let java = "package q;\nimport static a.J.pad;\nclass U { void f() { pad(1); pad(\"\"); } }\n";
    let j = "package a;\npublic class J { public static void pad(int i) {} public static void pad(String s) {} }\n";
    let mut db = TestDb::new();
    let lib_file = db.add_file_at("src/a/L.kt", lib, Language::Kotlin).0;
    let user_file = db.add_file_at("src/q/U.kt", user, Language::Kotlin).0;
    let j_file = db.add_file_at("src/a/J.java", j, Language::Java).0;
    let java_file = db.add_file_at("src/q/U.java", java, Language::Java).0;
    db.seal_workspace();
    let files = [lib_file, user_file, j_file, java_file];
    let out = renamed(&db, &files, 0, "make", "build");
    assert_eq!(
        out[1],
        user.replace("import a.make", "import a.make\nimport a.build")
            .replace("make(1)", "build(1)")
    );
    let out = renamed(&db, &files, 2, "pad", "fill");
    assert_eq!(
        out[3],
        java.replace("pad;", "pad;\nimport static a.J.fill;")
            .replace("pad(1)", "fill(1)")
    );
}

/// The line of an added import ends as the file's other lines do.
#[test]
fn an_added_import_keeps_the_line_ends() {
    let lib = "package a\nfun make(x: Int) = x\nfun make(x: String) = x\n";
    let user = "package q\r\nimport a.make\r\nfun g() { make(1); make(\"\") }\r\n";
    let (db, files) = kotlin(&[("src/a/L.kt", lib), ("src/q/U.kt", user)]);
    let out = renamed(&db, &files, 0, "make", "build");
    assert_eq!(
        out[1],
        user.replace("import a.make", "import a.make\r\nimport a.build")
            .replace("make(1)", "build(1)")
    );
}

#[test]
fn a_java_annotation_element_and_a_label_navigate() {
    let java = "package a;\npublic @interface Tag { int old(); }\n";
    let user = "package q\nimport a.Tag\n@Tag(old = 1) class C\nfun take(value: Int) = value\nfun g() = take(value = 2)\n";
    let mut db = TestDb::new();
    let java_file = db.add_file_at("src/a/Tag.java", java, Language::Java).0;
    let user_file = db.add_file_at("src/q/U.kt", user, Language::Kotlin).0;
    db.seal_workspace();
    let out = renamed(&db, &[java_file, user_file], 0, "old", "size");
    assert_eq!(out[1], user.replace("old", "size"));
    let parameter = vlie_ide_symbol_queries::symbol_at(db.db(), user_file, at(user, "value", 0));
    let label = vlie_ide_symbol_queries::symbol_at(db.db(), user_file, at(user, "value = 2", 0));
    assert!(parameter.is_some() && parameter == label);
}

/// An alias spelled like the name it renames keeps its uses, while the
/// imported path and each qualified use take the new name.
#[test]
fn an_alias_of_the_same_spelling_keeps_only_its_uses() {
    let lib = "package a\nclass Foo\nfun String.pad() = this\n";
    let user = "package q\nimport a.Foo as Foo\nimport a.pad as pad\nfun g(x: Foo): a.Foo = Foo().also { \"\".pad() }\n";
    let (db, files) = kotlin(&[("src/a/Foo.kt", lib), ("src/q/U.kt", user)]);
    let out = renamed(&db, &files, 0, "Foo", "Baz");
    assert_eq!(
        out[1],
        user.replace("a.Foo as", "a.Baz as")
            .replace("a.Foo =", "a.Baz =")
    );
    let out = renamed(&db, &files, 0, "pad", "fill");
    assert_eq!(out[1], user.replace("a.pad", "a.fill"));
}

#[test]
fn a_property_import_takes_the_new_name_with_and_without_an_alias() {
    let lib = "package a\nvar size = 1\n";
    let plain = "package q\nimport a.size\nfun g() = size\n";
    let aliased = "package r\nimport a.size as extent\nfun g() { extent = 2 }\n";
    let (db, files) = kotlin(&[
        ("src/a/L.kt", lib),
        ("src/q/U.kt", plain),
        ("src/r/V.kt", aliased),
    ]);
    let out = renamed(&db, &files, 0, "size", "count");
    assert_eq!(out[1], plain.replace("size", "count"));
    assert_eq!(out[2], aliased.replace("a.size", "a.count"));
}

/// A constructor's private property is named by the labels of the files that
/// construct its class.
#[test]
fn a_private_constructor_property_renames_its_labels_in_other_files() {
    let lib = "package p\nclass Box(private val old: Int)\n";
    let user = "package q\nimport p.Box\nfun g() = Box(old = 1)\n";
    let (db, files) = kotlin(&[("src/p/Box.kt", lib), ("src/q/U.kt", user)]);
    let expected = [lib.replace("old", "new"), user.replace("old", "new")];
    assert_eq!(renamed(&db, &files, 0, "old", "new"), expected);
    assert_eq!(renamed(&db, &files, 1, "old =", "new"), expected);
    let symbol = vlie_ide_symbol_queries::symbol_at(db.db(), files[0], at(lib, "old", 0)).unwrap();
    let found: Vec<TextSize> = vlie_ide_symbol_queries::find_references(db.db(), &symbol, false)
        .into_iter()
        .map(|r| r.range.start())
        .collect();
    assert_eq!(found, [at(user, "old", 0)]);
}

#[test]
fn delegated_labels_follow_the_selected_overload() {
    let base = "package p
open class Base {
    constructor(old: Int) {}
    constructor(old: String) {}
    constructor(old: Int, other: Int) {}
}
class Sub : Base(old = 1)
class Text : Base(old = \"\")
class Two : Base(old = 2, other = 3)
class Again : Base {
    constructor() : super(old = 4)
}
";
    let (db, files) = kotlin(&[("src/p/L.kt", base)]);
    let edited = |starts: &[usize]| {
        let mut text = base.to_owned();
        for &start in starts.iter().rev() {
            text.replace_range(start..start + 3, "new");
        }
        text
    };
    let nth = |needle: &str| base.find(needle).unwrap() + needle.find("old").unwrap();
    for (needle, starts) in [
        (
            "old: Int) {}",
            vec![nth("old: Int) {}"), nth("old = 1"), nth("old = 4")],
        ),
        ("old: String", vec![nth("old: String"), nth("old = \"")]),
        (
            "old: Int, other",
            vec![nth("old: Int, other"), nth("old = 2")],
        ),
    ] {
        assert_eq!(
            renamed(&db, &files, 0, needle, "new"),
            [edited(&starts)],
            "{needle}"
        );
    }
}

#[test]
fn kotlin_extension_property_renames_beside_different_receiver() {
    let text = "package p\n\
                class A\n\
                class B\n\
                val A.tag: Int get() = 1\n\
                val B.label: Int get() = 2\n\
                val B.other: Int get() = 3\n\
                fun use(b: B) = b.label\n";
    let (db, files) = kotlin(&[("src/p/Ext.kt", text)]);
    assert_eq!(
        renamed(&db, &files, 0, "label: Int", "tag"),
        [text.replace("label", "tag")]
    );
    assert!(matches!(
        rename(db.db(), files[0], at(text, "other: Int", 0), "label"),
        Err(RenameError::Conflict { .. })
    ));
}

#[test]
fn kotlin_generic_extension_property_conflicts_by_erased_receiver() {
    let text = "package p\n\
                open class Foo\n\
                class Bar\n\
                val <T : Foo> T.alpha: Int get() = 1\n\
                val <U : Foo> U.beta: Int get() = 2\n\
                val Foo.gamma: Int get() = 3\n\
                val <V : Bar> V.delta: Int get() = 4\n";
    let (db, files) = kotlin(&[("src/p/GenericExt.kt", text)]);
    assert!(matches!(
        rename(db.db(), files[0], at(text, "alpha", 0), "beta"),
        Err(RenameError::Conflict { .. })
    ));
    assert!(matches!(
        rename(db.db(), files[0], at(text, "alpha", 0), "gamma"),
        Err(RenameError::Conflict { .. })
    ));
    assert_eq!(
        renamed(&db, &files, 0, "alpha", "delta"),
        [text.replace("alpha", "delta")]
    );
}

#[test]
fn kotlin_identifier_rejects_control_characters() {
    assert!(!is_identifier("a\0b", Language::Kotlin));
    assert!(!is_identifier("a\tb", Language::Kotlin));
    assert!(!is_identifier("a\nb", Language::Kotlin));
    assert!(is_identifier("a b", Language::Kotlin));
}
