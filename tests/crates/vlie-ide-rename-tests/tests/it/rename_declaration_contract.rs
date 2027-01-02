// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Contract tests for `rename_declaration`, `prepare_rename`, `RenameError`,
//! `plugin_declaration`, and reserved method guards in `vlie_ide_rename::rename`.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::{FileId, Language};
use vlie_hir_queries::{DefKind, MemberId};
use vlie_ide_edit::transaction::{RefactoringTransaction, TransactionError, apply};
use vlie_ide_rename::rename::{
    RenameError, plugin_declaration, prepare_rename, rename, rename_declaration,
};
use vlie_ide_symbol_queries::navigation::{named_symbols_at, symbol_at};
use vlie_salsa::{AvailabilityLevel, DeclOrigin, FqName, SourceFile, TestDb, TypeId};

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
fn rename_error_display_formats_every_variant() {
    let no_symbol = RenameError::NoSymbol;
    assert_eq!(no_symbol.to_string(), "nothing to rename here");

    let not_renamable = RenameError::NotRenamable {
        reason: "a program's `main`",
    };
    assert_eq!(not_renamable.to_string(), "can't rename a program's `main`");

    let invalid = RenameError::InvalidName(SmolStr::from("123bad"));
    assert_eq!(invalid.to_string(), "`123bad` isn't a valid name");

    let conflict = RenameError::Conflict {
        conflicting_with: SmolStr::from("existing"),
    };
    assert_eq!(conflict.to_string(), "`existing` is already declared here");

    let edit_missing = RenameError::Edit(TransactionError::MissingFile(FileId::new(7)));
    assert_eq!(
        edit_missing.to_string(),
        "can't rename: a file the edit needs is gone"
    );

    let edit_target = RenameError::Edit(TransactionError::InvalidTarget("src/A.java".to_owned()));
    assert_eq!(
        edit_target.to_string(),
        "can't rename: invalid edit target src/A.java"
    );

    let edit_overlap = RenameError::Edit(TransactionError::Overlap {
        file: FileId::new(1),
        first: TextRange::new(0.into(), 4.into()),
        second: TextRange::new(2.into(), 6.into()),
    });
    assert!(edit_overlap.to_string().starts_with("can't rename: "));

    let edit_stale = RenameError::Edit(TransactionError::StaleContent(FileId::new(2)));
    assert!(edit_stale.to_string().starts_with("can't rename: "));
}

#[test]
fn rename_declaration_renames_java_type_and_constructors() {
    let src = "package p;\npublic class Box {\n    public Box() {}\n    public Box(int n) {}\n    Box copy() { return new Box(); }\n}\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Box.java", src, Language::Java);
    db.seal_workspace();

    let ty = symbol_at(db.db(), file, at(src, "Box", 0)).unwrap();
    assert!(matches!(ty, DefKind::Type(_)));
    let tx = rename_declaration(db.db(), ty, "Crate").unwrap();
    assert_eq!(
        applied(&db, file, &tx),
        "package p;\npublic class Crate {\n    public Crate() {}\n    public Crate(int n) {}\n    Crate copy() { return new Crate(); }\n}\n"
    );
    assert_eq!(tx.moves.len(), 1);
    assert_eq!(tx.moves[0].1, "Crate.java");
}

#[test]
fn rename_declaration_normalizes_java_constructor_to_owning_type() {
    let src = "package p;\npublic class Box {\n    public Box(int x) {}\n    Box make() { return new Box(1); }\n}\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Box.java", src, Language::Java);
    db.seal_workspace();

    let ctor = symbol_at(db.db(), file, at(src, "Box", 1)).unwrap();
    assert!(matches!(ctor, DefKind::Constructor(_)));
    let tx = rename_declaration(db.db(), ctor, "Parcel").unwrap();
    assert_eq!(
        applied(&db, file, &tx),
        "package p;\npublic class Parcel {\n    public Parcel(int x) {}\n    Parcel make() { return new Parcel(1); }\n}\n"
    );
}

#[test]
fn rename_declaration_renames_java_method_and_field() {
    let src = "package p;\nclass Counter {\n    int value;\n    int read() { return value; }\n    int twice() { return read() + read(); }\n}\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Counter.java", src, Language::Java);
    db.seal_workspace();

    let field = symbol_at(db.db(), file, at(src, "value", 0)).unwrap();
    assert!(matches!(field, DefKind::Field(_)));
    let field_tx = rename_declaration(db.db(), field, "total").unwrap();
    assert_eq!(
        applied(&db, file, &field_tx),
        "package p;\nclass Counter {\n    int total;\n    int read() { return total; }\n    int twice() { return read() + read(); }\n}\n"
    );

    let method = symbol_at(db.db(), file, at(src, "read", 0)).unwrap();
    assert!(matches!(method, DefKind::Function(_)));
    let method_tx = rename_declaration(db.db(), method, "fetch").unwrap();
    assert_eq!(
        applied(&db, file, &method_tx),
        "package p;\nclass Counter {\n    int value;\n    int fetch() { return value; }\n    int twice() { return fetch() + fetch(); }\n}\n"
    );
}

#[test]
fn rename_declaration_renames_java_record_component_and_accessor() {
    let src = "package p;\npublic record Point(int x, int y) {\n    public Point(int x, int y) { this.x = x; this.y = y; }\n    int sum() { return x() + this.x + y(); }\n}\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Point.java", src, Language::Java);
    db.seal_workspace();

    let comp = symbol_at(db.db(), file, at(src, "x", 0)).unwrap();
    let tx = rename_declaration(db.db(), comp, "abscissa").unwrap();
    assert_eq!(
        applied(&db, file, &tx),
        "package p;\npublic record Point(int abscissa, int y) {\n    public Point(int abscissa, int y) { this.abscissa = abscissa; this.y = y; }\n    int sum() { return abscissa() + this.abscissa + y(); }\n}\n"
    );
}

#[test]
fn rename_declaration_renames_kotlin_class_property_and_function() {
    let src = "package p\nclass Meter(var count: Int) {\n    fun bump(): Int {\n        count += 1\n        return count\n    }\n}\nfun use(m: Meter): Int = m.bump() + m.count\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Meter.kt", src, Language::Kotlin);
    db.seal_workspace();

    let cls = symbol_at(db.db(), file, at(src, "Meter", 0)).unwrap();
    assert!(matches!(cls, DefKind::Type(_)));
    let cls_tx = rename_declaration(db.db(), cls, "Gauge").unwrap();
    assert!(applied(&db, file, &cls_tx).contains("class Gauge(var count: Int)"));
    assert!(applied(&db, file, &cls_tx).contains("fun use(m: Gauge): Int"));

    let prop = symbol_at(db.db(), file, at(src, "count", 0)).unwrap();
    assert!(matches!(prop, DefKind::Property(_)));
    let prop_tx = rename_declaration(db.db(), prop, "level").unwrap();
    assert!(applied(&db, file, &prop_tx).contains("var level: Int"));
    assert!(applied(&db, file, &prop_tx).contains("m.level"));

    let fun = symbol_at(db.db(), file, at(src, "bump", 0)).unwrap();
    assert!(matches!(fun, DefKind::Function(_)));
    let fun_tx = rename_declaration(db.db(), fun, "advance").unwrap();
    assert!(applied(&db, file, &fun_tx).contains("fun advance(): Int"));
    assert!(applied(&db, file, &fun_tx).contains("m.advance()"));
}

#[test]
fn rename_declaration_rejects_library_and_unlocated_targets() {
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/A.java", "package p;\nclass A {}\n", Language::Java);
    db.seal_workspace();

    let bytecode_type = TypeId::new(
        db.db(),
        DeclOrigin::Bytecode,
        FqName::new("java.lang".into(), Box::from([SmolStr::from("String")])),
    );
    let err = rename_declaration(db.db(), DefKind::Type(bytecode_type), "Text").unwrap_err();
    assert_eq!(
        err,
        RenameError::NotRenamable {
            reason: "a library declaration or a declaration without a source name",
        }
    );

    let missing_file_type = TypeId::new(
        db.db(),
        DeclOrigin::Source(FileId::new(999)),
        FqName::new("p".into(), Box::from([SmolStr::from("Ghost")])),
    );
    let err = rename_declaration(db.db(), DefKind::Type(missing_file_type), "Real").unwrap_err();
    assert!(matches!(err, RenameError::NotRenamable { .. }));

    let pkg = symbol_at(db.db(), file, at("package p;\nclass A {}\n", "p", 1));
    if let Some(pkg) = pkg {
        assert!(matches!(
            rename_declaration(db.db(), pkg, "q"),
            Err(RenameError::NotRenamable { .. } | RenameError::NoSymbol)
        ));
    }
}

#[test]
fn rename_declaration_rejects_synthetic_member_without_own_written_name() {
    let src = "package p\nfun helper(): Int = 1\n";
    let mut db = TestDb::new();
    let (file, id) = db.add_file_at("src/p/Util.kt", src, Language::Kotlin);
    db.seal_workspace();

    let facade = TypeId::new(
        db.db(),
        DeclOrigin::Source(id),
        FqName::new("p".into(), Box::from([SmolStr::from("UtilKt")])),
    );
    let err = rename_declaration(db.db(), DefKind::Type(facade), "ToolsKt").unwrap_err();
    assert!(matches!(err, RenameError::NotRenamable { .. }));

    // A Kotlin data class synthetic component1 borrows the property span;
    // renaming it through rename_declaration must refuse rather than rename the property.
    let data_src = "package p\ndata class PairBox(val first: Int, val second: Int)\nfun f(b: PairBox) = b.component1()\n";
    let mut db2 = TestDb::new();
    let (data_file, _) = db2.add_file_at("src/p/PairBox.kt", data_src, Language::Kotlin);
    db2.seal_workspace();
    if let Some(comp1) = symbol_at(db2.db(), data_file, at(data_src, "component1", 0)) {
        let err = rename_declaration(db2.db(), comp1, "renamed").unwrap_err();
        assert!(matches!(err, RenameError::NotRenamable { .. }));
    }
    let _ = file;
}

#[test]
fn rename_and_prepare_and_rename_declaration_refuse_below_full_semantic() {
    let src = "package p;\nclass Box { int value; }\n";
    for level in [
        AvailabilityLevel::Lexical,
        AvailabilityLevel::OpenFilesParsed,
        AvailabilityLevel::FullyParsed,
    ] {
        let mut db = TestDb::at_availability(level);
        let (file, id) = db.add_file_at("src/p/Box.java", src, Language::Java);
        db.seal_workspace();

        let expected = RenameError::NotRenamable {
            reason: "before the workspace is analyzed",
        };
        assert_eq!(
            prepare_rename(db.db(), file, at(src, "Box", 0)),
            Err(expected.clone())
        );
        assert_eq!(
            rename(db.db(), file, at(src, "Box", 0), "Crate"),
            Err(expected.clone())
        );
        let tid = TypeId::new(
            db.db(),
            DeclOrigin::Source(id),
            FqName::new("p".into(), Box::from([SmolStr::from("Box")])),
        );
        assert_eq!(
            rename_declaration(db.db(), DefKind::Type(tid), "Crate"),
            Err(expected)
        );
    }
}

#[test]
fn prepare_rename_rejects_kotlin_constructor_keyword_and_package_tokens() {
    let kt = "package com.example\nclass Widget constructor(val x: Int) {\n    constructor() : this(0)\n}\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/com/example/Widget.kt", kt, Language::Kotlin);
    db.seal_workspace();

    // Primary and secondary `constructor` keywords are rejected.
    assert_eq!(
        prepare_rename(db.db(), file, at(kt, "constructor", 0)),
        Err(RenameError::NoSymbol)
    );
    assert_eq!(
        prepare_rename(db.db(), file, at(kt, "constructor", 1)),
        Err(RenameError::NoSymbol)
    );

    // Package segments are not renamable via symbol rename.
    assert_eq!(
        prepare_rename(db.db(), file, at(kt, "example", 0)),
        Err(RenameError::NoSymbol)
    );

    // Whitespace / keyword `class` is not a symbol.
    assert_eq!(
        prepare_rename(db.db(), file, at(kt, "class", 0)),
        Err(RenameError::NoSymbol)
    );

    // Class name itself succeeds and returns its exact range and name.
    let (range, name) = prepare_rename(db.db(), file, at(kt, "Widget", 0)).unwrap();
    assert_eq!(name, "Widget");
    assert_eq!(&kt[range], "Widget");
}

#[test]
fn prepare_rename_handles_backtick_quoted_kotlin_identifiers() {
    let kt = "package p\nclass `when` {\n    val `is`: Int = 1\n    fun `in`(): Int = `is`\n}\nfun use(w: `when`): Int = w.`in`() + w.`is`\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/When.kt", kt, Language::Kotlin);
    db.seal_workspace();

    let (cls_range, cls_name) = prepare_rename(db.db(), file, at(kt, "`when`", 0)).unwrap();
    assert_eq!(cls_name, "when");
    assert_eq!(&kt[cls_range], "`when`");

    let (prop_range, prop_name) = prepare_rename(db.db(), file, at(kt, "`is`", 0)).unwrap();
    assert_eq!(prop_name, "is");
    assert_eq!(&kt[prop_range], "`is`");

    let (fun_range, fun_name) = prepare_rename(db.db(), file, at(kt, "`in`", 0)).unwrap();
    assert_eq!(fun_name, "in");
    assert_eq!(&kt[fun_range], "`in`");

    // Passing backticks in `new_name` unwraps them cleanly for Kotlin targets.
    let tx = rename(db.db(), file, at(kt, "`is`", 0), "`object`").unwrap();
    let out = applied(&db, file, &tx);
    assert!(out.contains("val `object`: Int = 1"));
    assert!(out.contains("w.`object`"));
}

#[test]
fn prepare_rename_refuses_kotlin_operator_function_at_decl_and_operator_token() {
    let kt = "package p\nclass Vec(val x: Int) {\n    operator fun plus(other: Vec): Vec = Vec(x + other.x)\n    operator fun get(i: Int): Int = x + i\n}\nfun add(a: Vec, b: Vec): Int {\n    val c = a + b\n    return c[0]\n}\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Vec.kt", kt, Language::Kotlin);
    db.seal_workspace();

    let expected = RenameError::NotRenamable {
        reason: "a function an operator calls by its name",
    };
    assert_eq!(
        prepare_rename(db.db(), file, at(kt, "plus", 0)),
        Err(expected.clone())
    );
    assert_eq!(
        prepare_rename(db.db(), file, at(kt, "get", 0)),
        Err(expected.clone())
    );
    assert_eq!(
        rename(db.db(), file, at(kt, "plus", 0), "combine"),
        Err(expected.clone())
    );
    // At the `+` operator token in `a + b`:
    let plus_op = at(kt, "a + b", 0) + TextSize::from(2);
    assert_eq!(prepare_rename(db.db(), file, plus_op), Err(expected));
}

#[test]
fn reserved_method_guards_java_and_kotlin_main_and_to_string() {
    let java = "package p;\nclass App {\n    public static void main(String[] args) {}\n    public void run() { main(null); }\n}\nclass InstanceMain {\n    void main(String[] args) {}\n    void call() { main(null); }\n}\nclass Printable {\n    public String toString() { return \"\"; }\n}\n";
    let kt_top = "package p\nfun main() {}\n";
    let kt_member = "package p\nclass Runner {\n    fun main() {}\n    fun start() { main() }\n}\n";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_file_at("src/p/App.java", java, Language::Java);
    let (kt_top_file, _) = db.add_file_at("src/p/Main.kt", kt_top, Language::Kotlin);
    let (kt_member_file, _) = db.add_file_at("src/p/Runner.kt", kt_member, Language::Kotlin);
    db.seal_workspace();

    // Static Java `main` is reserved.
    assert_eq!(
        rename(db.db(), java_file, at(java, "main", 0), "entry"),
        Err(RenameError::NotRenamable {
            reason: "a program's `main`",
        })
    );

    // Non-static Java `main` is NOT reserved and renames cleanly.
    let instance_tx = rename(db.db(), java_file, at(java, "main", 2), "launch").unwrap();
    let instance_out = applied(&db, java_file, &instance_tx);
    assert!(instance_out.contains("void launch(String[] args) {}"));
    assert!(instance_out.contains("void call() { launch(null); }"));

    // `toString` is reserved.
    assert_eq!(
        rename(db.db(), java_file, at(java, "toString", 0), "describe"),
        Err(RenameError::NotRenamable {
            reason: "`toString`, which the standard library calls",
        })
    );

    // Kotlin top-level `main` is reserved.
    assert_eq!(
        rename(db.db(), kt_top_file, at(kt_top, "main", 0), "start"),
        Err(RenameError::NotRenamable {
            reason: "a program's `main`",
        })
    );

    // Kotlin member `main` on a regular class is NOT reserved and renames cleanly.
    let kt_member_tx = rename(db.db(), kt_member_file, at(kt_member, "main", 0), "go").unwrap();
    let kt_member_out = applied(&db, kt_member_file, &kt_member_tx);
    assert!(kt_member_out.contains("fun go() {}"));
    assert!(kt_member_out.contains("fun start() { go() }"));
}

#[test]
fn plugin_declaration_returns_false_for_ordinary_java_and_kotlin_symbols() {
    let java =
        "package p;\nclass Ordinary {\n    int f;\n    void m(int x) { int y = x + f; }\n}\n";
    let kt = "package p\nclass Plain {\n    val p: Int = 1\n    fun g(a: Int): Int { val b = a + p; return b }\n}\n";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_file_at("src/p/Ordinary.java", java, Language::Java);
    let (kt_file, _) = db.add_file_at("src/p/Plain.kt", kt, Language::Kotlin);
    db.seal_workspace();

    for needle in ["Ordinary", "f", "m", "x", "y"] {
        let sym = symbol_at(db.db(), java_file, at(java, needle, 0)).unwrap();
        assert!(
            !plugin_declaration(db.db(), java_file, &sym),
            "ordinary Java symbol `{needle}` should not be flagged as plugin declaration"
        );
    }
    for (needle, offset) in [
        ("Plain", at(kt, "Plain", 0)),
        ("p", at(kt, "val p:", 0) + TextSize::from(4)),
        ("g", at(kt, "fun g(", 0) + TextSize::from(4)),
        ("a", at(kt, "a: Int", 0)),
        ("b", at(kt, "val b =", 0) + TextSize::from(4)),
    ] {
        let sym = symbol_at(db.db(), kt_file, offset).unwrap();
        assert!(
            !plugin_declaration(db.db(), kt_file, &sym),
            "ordinary Kotlin symbol `{needle}` should not be flagged as plugin declaration"
        );
    }
    // Non-member DefKind (e.g. local) always returns false.
    let local = named_symbols_at(
        db.db(),
        java_file,
        at(java, "int y =", 0) + TextSize::from(4),
    )
    .into_iter()
    .next()
    .unwrap();
    assert!(matches!(local, DefKind::Local { .. }));
    assert!(!plugin_declaration(db.db(), java_file, &local));
}

#[test]
fn rename_declaration_rejects_invalid_and_conflicting_names() {
    let src = "package p;\nclass Box {\n    int alpha;\n    int beta;\n}\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Box.java", src, Language::Java);
    db.seal_workspace();

    let alpha = symbol_at(db.db(), file, at(src, "alpha", 0)).unwrap();
    assert_eq!(
        rename_declaration(db.db(), alpha, "class"),
        Err(RenameError::InvalidName(SmolStr::from("class")))
    );
    assert_eq!(
        rename_declaration(db.db(), alpha, "beta"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("beta"),
        })
    );
}

#[test]
fn rename_declaration_on_nested_type_leaves_file_name_unchanged() {
    let src = "package p;\npublic class Outer {\n    public static class Inner {}\n    Inner make() { return new Inner(); }\n}\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Outer.java", src, Language::Java);
    db.seal_workspace();

    let inner = symbol_at(db.db(), file, at(src, "Inner", 0)).unwrap();
    let tx = rename_declaration(db.db(), inner, "Nested").unwrap();
    assert!(tx.moves.is_empty());
    assert_eq!(
        applied(&db, file, &tx),
        "package p;\npublic class Outer {\n    public static class Nested {}\n    Nested make() { return new Nested(); }\n}\n"
    );
}

#[test]
fn rename_declaration_rejects_member_with_out_of_bounds_index() {
    let src = "package p;\nclass Solo {}\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Solo.java", src, Language::Java);
    db.seal_workspace();

    let DefKind::Type(owner) = symbol_at(db.db(), file, at(src, "Solo", 0)).unwrap() else {
        panic!("expected Type");
    };
    let bogus = DefKind::Function(MemberId::new(owner, 99));
    assert!(matches!(
        rename_declaration(db.db(), bogus, "nope"),
        Err(RenameError::NotRenamable { .. })
    ));
}
