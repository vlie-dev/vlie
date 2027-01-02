// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cross-language Java/Kotlin rename tests and `physical_transaction`
//! validation contract tests.

use rowan::{TextRange, TextSize};
use vlie_core::{FileId, Language};
use vlie_ide_edit::transaction::{RefactoringTransaction, TransactionError, apply};
use vlie_ide_rename::{
    file_moves::{PhysicalEdits, physical_transaction},
    rename::{RenameError, rename},
};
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
fn physical_transaction_handles_empty_edits_and_orders_files_by_id() {
    let mut db = TestDb::new();
    let (a, a_id) = db.add_file_at("src/p/A.java", "package p;\nclass A {}\n", Language::Java);
    let (b, b_id) = db.add_file_at("src/p/B.java", "package p;\nclass B {}\n", Language::Java);
    db.seal_workspace();

    let empty = physical_transaction(db.db(), PhysicalEdits::default()).unwrap();
    assert!(empty.file_edits.is_empty());
    assert!(empty.moves.is_empty());

    let mut edits = PhysicalEdits::default();
    edits.insert(
        b_id,
        vec![(
            TextRange::at(at("package p;\nclass B {}\n", "B", 0), 1.into()),
            "Beta".to_owned(),
        )],
    );
    edits.insert(
        a_id,
        vec![(
            TextRange::at(at("package p;\nclass A {}\n", "A", 0), 1.into()),
            "Alpha".to_owned(),
        )],
    );
    let tx = physical_transaction(db.db(), edits).unwrap();
    assert_eq!(tx.file_edits.len(), 2);
    assert_eq!(tx.file_edits[0].file, a_id);
    assert_eq!(tx.file_edits[1].file, b_id);
    assert_eq!(applied(&db, a, &tx), "package p;\nclass Alpha {}\n");
    assert_eq!(applied(&db, b, &tx), "package p;\nclass Beta {}\n");
}

#[test]
fn physical_transaction_rejects_missing_file_and_syntax_breaking_edits() {
    let mut db = TestDb::new();
    let (_, a_id) = db.add_file_at("src/p/A.java", "package p;\nclass A {}\n", Language::Java);
    db.seal_workspace();

    let missing_id = FileId::new(42);
    let mut missing_edits = PhysicalEdits::default();
    missing_edits.insert(
        missing_id,
        vec![(TextRange::new(0.into(), 1.into()), "x".to_owned())],
    );
    assert_eq!(
        physical_transaction(db.db(), missing_edits),
        Err(RenameError::Edit(TransactionError::MissingFile(missing_id)))
    );

    let mut broken = PhysicalEdits::default();
    broken.insert(
        a_id,
        vec![(
            TextRange::at(at("package p;\nclass A {}\n", "class", 0), 5.into()),
            "@@@".to_owned(),
        )],
    );
    assert!(matches!(
        physical_transaction(db.db(), broken),
        Err(RenameError::Edit(TransactionError::BreaksSyntax(id))) if id == a_id
    ));
}

#[test]
fn kotlin_jvm_field_property_renames_from_kotlin_and_java_field_access() {
    let kt = "package p\nclass Holder {\n    @JvmField var count: Int = 1\n    fun read(): Int = count\n}\n";
    let java = "package q;\nimport p.Holder;\nclass User {\n    int f(Holder h) { h.count = 2; return h.count; }\n}\n";
    let mut db = TestDb::new();
    let (kt_file, _) = db.add_file_at("src/p/Holder.kt", kt, Language::Kotlin);
    let (java_file, _) = db.add_file_at("src/q/User.java", java, Language::Java);
    db.seal_workspace();

    let from_kt = rename(db.db(), kt_file, at(kt, "count", 0), "total").unwrap();
    assert!(applied(&db, kt_file, &from_kt).contains("@JvmField var total: Int = 1"));
    assert!(applied(&db, kt_file, &from_kt).contains("fun read(): Int = total"));
    assert!(applied(&db, java_file, &from_kt).contains("h.total = 2; return h.total;"));

    let from_java = rename(db.db(), java_file, at(java, "count", 0), "amount").unwrap();
    assert!(applied(&db, kt_file, &from_java).contains("@JvmField var amount: Int = 1"));
    assert!(applied(&db, java_file, &from_java).contains("h.amount = 2; return h.amount;"));
}

#[test]
fn kotlin_top_level_function_with_jvm_name_keeps_pinned_java_call_untouched() {
    let kt = "package p\n@JvmName(\"legacyCall\")\nfun compute(x: Int): Int = x + 1\nfun use(): Int = compute(2)\n";
    let java = "package q;\nimport p.OpsKt;\nclass User {\n    int f() { return OpsKt.legacyCall(3); }\n}\n";
    let mut db = TestDb::new();
    let (kt_file, _) = db.add_file_at("src/p/Ops.kt", kt, Language::Kotlin);
    let (java_file, _) = db.add_file_at("src/q/User.java", java, Language::Java);
    db.seal_workspace();

    let tx = rename(db.db(), kt_file, at(kt, "compute", 0), "evaluate").unwrap();
    let kt_out = applied(&db, kt_file, &tx);
    assert!(kt_out.contains("fun evaluate(x: Int): Int = x + 1"));
    assert!(kt_out.contains("fun use(): Int = evaluate(2)"));
    // `@JvmName("legacyCall")` pins the JVM name, so Java keeps calling `legacyCall`.
    assert_eq!(applied(&db, java_file, &tx), java);
}

#[test]
fn kotlin_object_const_val_renames_with_java_static_field_reference() {
    let kt = "package p\nobject Limits {\n    const val MAX_ITEMS: Int = 100\n    fun check(n: Int): Boolean = n <= MAX_ITEMS\n}\n";
    let java = "package q;\nimport p.Limits;\nclass User {\n    int top() { return Limits.MAX_ITEMS; }\n}\n";
    let mut db = TestDb::new();
    let (kt_file, _) = db.add_file_at("src/p/Limits.kt", kt, Language::Kotlin);
    let (java_file, _) = db.add_file_at("src/q/User.java", java, Language::Java);
    db.seal_workspace();

    let tx = rename(db.db(), kt_file, at(kt, "MAX_ITEMS", 0), "UPPER_BOUND").unwrap();
    let kt_out = applied(&db, kt_file, &tx);
    let java_out = applied(&db, java_file, &tx);
    assert!(kt_out.contains("const val UPPER_BOUND: Int = 100"));
    assert!(kt_out.contains("n <= UPPER_BOUND"));
    assert!(java_out.contains("return Limits.UPPER_BOUND;"));
}

#[test]
fn java_enum_constant_rename_updates_kotlin_when_expression_and_import() {
    let java = "package p;\npublic enum Color {\n    RED,\n    BLUE;\n}\n";
    let kt = "package q\nimport p.Color\nimport p.Color.RED\nfun code(c: Color): Int = when (c) {\n    RED -> 1\n    Color.BLUE -> 2\n}\n";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_file_at("src/p/Color.java", java, Language::Java);
    let (kt_file, _) = db.add_file_at("src/q/Code.kt", kt, Language::Kotlin);
    db.seal_workspace();

    let tx = rename(db.db(), java_file, at(java, "RED", 0), "CRIMSON").unwrap();
    assert!(applied(&db, java_file, &tx).contains("CRIMSON,"));
    let kt_out = applied(&db, kt_file, &tx);
    assert!(kt_out.contains("import p.Color.CRIMSON"));
    assert!(kt_out.contains("CRIMSON -> 1"));
}

#[test]
fn java_static_method_rename_updates_kotlin_qualified_and_imported_calls() {
    let java = "package p;\npublic class MathUtil {\n    public static int doubleIt(int x) { return x * 2; }\n}\n";
    let kt = "package q\nimport p.MathUtil\nimport p.MathUtil.doubleIt\nfun calc(n: Int): Int = doubleIt(n) + MathUtil.doubleIt(n)\n";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_file_at("src/p/MathUtil.java", java, Language::Java);
    let (kt_file, _) = db.add_file_at("src/q/Calc.kt", kt, Language::Kotlin);
    db.seal_workspace();

    let tx = rename(db.db(), java_file, at(java, "doubleIt", 0), "twice").unwrap();
    assert!(applied(&db, java_file, &tx).contains("public static int twice(int x)"));
    let kt_out = applied(&db, kt_file, &tx);
    assert!(kt_out.contains("import p.MathUtil.twice"));
    assert!(kt_out.contains("twice(n) + MathUtil.twice(n)"));
}

#[test]
fn kotlin_property_with_custom_accessors_renames_with_java_and_kotlin_callers() {
    let kt = r#"package p
class Gauge {
    private var raw: Int = 0
    var level: Int
        get() = raw
        set(value) { raw = value }
}
fun bump(g: Gauge): Int {
    g.level = g.level + 1
    return g.level
}
"#;
    let java = "package q;\nimport p.Gauge;\nclass User {\n    int f(Gauge g) { g.setLevel(5); return g.getLevel(); }\n}\n";
    let mut db = TestDb::new();
    let (kt_file, _) = db.add_file_at("src/p/Gauge.kt", kt, Language::Kotlin);
    let (java_file, _) = db.add_file_at("src/q/User.java", java, Language::Java);
    db.seal_workspace();

    let tx = rename(db.db(), kt_file, at(kt, "level", 0), "reading").unwrap();
    let kt_out = applied(&db, kt_file, &tx);
    let java_out = applied(&db, java_file, &tx);
    assert!(kt_out.contains("var reading: Int"));
    assert!(kt_out.contains("g.reading = g.reading + 1"));
    assert!(kt_out.contains("return g.reading"));
    assert!(java_out.contains("g.setReading(5); return g.getReading();"));
}

#[test]
fn kotlin_data_class_property_rename_updates_named_arguments_and_copy_call() {
    let kt = r#"package p
data class Point(val x: Int, val y: Int)
fun shift(p: Point): Point {
    val q = Point(x = p.x + 1, y = p.y)
    return q.copy(x = q.x + 2)
}
"#;
    let java = "package q;\nimport p.Point;\nclass User {\n    int read(Point p) { return p.getX(); }\n}\n";
    let mut db = TestDb::new();
    let (kt_file, _) = db.add_file_at("src/p/Point.kt", kt, Language::Kotlin);
    let (java_file, _) = db.add_file_at("src/q/User.java", java, Language::Java);
    db.seal_workspace();

    let tx = rename(
        db.db(),
        kt_file,
        at(kt, "val x:", 0) + TextSize::from(4),
        "col",
    )
    .unwrap();
    let kt_out = applied(&db, kt_file, &tx);
    let java_out = applied(&db, java_file, &tx);
    assert!(kt_out.contains("data class Point(val col: Int, val y: Int)"));
    assert!(kt_out.contains("val q = Point(col = p.col + 1, y = p.y)"));
    assert!(kt_out.contains("return q.copy(col = q.col + 2)"));
    assert!(java_out.contains("return p.getCol();"));
}

#[test]
fn kotlin_extension_property_and_function_rename_across_files_and_receivers() {
    let decl = "package p\nval String.firstChar: Char get() = this[0]\nfun String.head(): Char = firstChar\n";
    let user = "package q\nimport p.firstChar\nimport p.head\nfun inspect(s: String): Boolean = s.firstChar == s.head()\n";
    let mut db = TestDb::new();
    let (decl_file, _) = db.add_file_at("src/p/Strings.kt", decl, Language::Kotlin);
    let (user_file, _) = db.add_file_at("src/q/Inspect.kt", user, Language::Kotlin);
    db.seal_workspace();

    let tx_prop = rename(db.db(), decl_file, at(decl, "firstChar", 0), "leadingChar").unwrap();
    assert!(applied(&db, decl_file, &tx_prop).contains("val String.leadingChar: Char"));
    assert!(applied(&db, decl_file, &tx_prop).contains("fun String.head(): Char = leadingChar"));
    assert!(applied(&db, user_file, &tx_prop).contains("import p.leadingChar"));
    assert!(applied(&db, user_file, &tx_prop).contains("s.leadingChar == s.head()"));

    let tx_fun = rename(db.db(), decl_file, at(decl, "head", 0), "peek").unwrap();
    assert!(applied(&db, decl_file, &tx_fun).contains("fun String.peek(): Char = firstChar"));
    assert!(applied(&db, user_file, &tx_fun).contains("import p.peek"));
    assert!(applied(&db, user_file, &tx_fun).contains("s.firstChar == s.peek()"));
}

#[test]
fn java_nested_enum_and_interface_member_renames_update_implementors() {
    let java = r#"package p;
public class Outer {
    public interface Callback {
        void onDone(int code);
    }
    public static class Handler implements Callback {
        @Override public void onDone(int code) {}
        void trigger() { onDone(0); }
    }
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Outer.java", java, Language::Java);
    db.seal_workspace();

    let tx = rename(db.db(), file, at(java, "onDone", 0), "onFinished").unwrap();
    let out = applied(&db, file, &tx);
    assert!(out.contains("void onFinished(int code);"));
    assert!(out.contains("@Override public void onFinished(int code) {}"));
    assert!(out.contains("void trigger() { onFinished(0); }"));
}

#[test]
fn kotlin_top_level_function_and_property_rename_from_java_facade_call() {
    let kt = "package p\nvar rate: Int = 1\nfun compute(x: Int): Int = x + rate\n";
    let java = "package q;\nimport p.CalcKt;\nclass User {\n    int f() { CalcKt.setRate(3); return CalcKt.getRate() + CalcKt.compute(2); }\n}\n";
    let mut db = TestDb::new();
    let (kt_file, _) = db.add_file_at("src/p/Calc.kt", kt, Language::Kotlin);
    let (java_file, _) = db.add_file_at("src/q/User.java", java, Language::Java);
    db.seal_workspace();

    let tx_prop = rename(db.db(), java_file, at(java, "setRate", 0), "factor").unwrap();
    let kt_after_prop = applied(&db, kt_file, &tx_prop);
    let java_after_prop = applied(&db, java_file, &tx_prop);
    assert!(kt_after_prop.contains("var factor: Int = 1"));
    assert!(kt_after_prop.contains("fun compute(x: Int): Int = x + factor"));
    assert!(java_after_prop.contains("CalcKt.setFactor(3); return CalcKt.getFactor()"));

    let tx_fun = rename(db.db(), java_file, at(java, "compute", 0), "evaluate").unwrap();
    assert!(applied(&db, kt_file, &tx_fun).contains("fun evaluate(x: Int): Int = x + rate"));
    assert!(applied(&db, java_file, &tx_fun).contains("CalcKt.evaluate(2)"));
}

#[test]
fn java_interface_constant_and_method_rename_updates_kotlin_implementor_and_caller() {
    let java =
        "package p;\npublic interface Codec {\n    int VERSION = 1;\n    int encode(int v);\n}\n";
    let kt = "package q\nimport p.Codec\nclass SimpleCodec : Codec {\n    override fun encode(v: Int): Int = v + Codec.VERSION\n}\nfun run(c: Codec): Int = c.encode(Codec.VERSION)\n";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_file_at("src/p/Codec.java", java, Language::Java);
    let (kt_file, _) = db.add_file_at("src/q/SimpleCodec.kt", kt, Language::Kotlin);
    db.seal_workspace();

    let tx_const = rename(db.db(), java_file, at(java, "VERSION", 0), "REVISION").unwrap();
    assert!(applied(&db, java_file, &tx_const).contains("int REVISION = 1;"));
    let kt_const = applied(&db, kt_file, &tx_const);
    assert!(kt_const.contains("v + Codec.REVISION"));
    assert!(kt_const.contains("c.encode(Codec.REVISION)"));

    let tx_method = rename(db.db(), java_file, at(java, "encode", 0), "pack").unwrap();
    assert!(applied(&db, java_file, &tx_method).contains("int pack(int v);"));
    let kt_method = applied(&db, kt_file, &tx_method);
    assert!(kt_method.contains("override fun pack(v: Int): Int"));
    assert!(kt_method.contains("c.pack(Codec.VERSION)"));
}

#[test]
fn kotlin_nested_class_rename_updates_java_qualified_references() {
    let kt = "package p\nclass Outer {\n    class Nested(val n: Int)\n    fun make(): Nested = Nested(1)\n}\n";
    let java = "package q;\nimport p.Outer;\nclass User {\n    Outer.Nested build() { return new Outer.Nested(2); }\n}\n";
    let mut db = TestDb::new();
    let (kt_file, _) = db.add_file_at("src/p/Outer.kt", kt, Language::Kotlin);
    let (java_file, _) = db.add_file_at("src/q/User.java", java, Language::Java);
    db.seal_workspace();

    let tx = rename(db.db(), kt_file, at(kt, "Nested", 0), "Entry").unwrap();
    assert!(tx.moves.is_empty());
    let kt_out = applied(&db, kt_file, &tx);
    let java_out = applied(&db, java_file, &tx);
    assert!(kt_out.contains("class Entry(val n: Int)"));
    assert!(kt_out.contains("fun make(): Entry = Entry(1)"));
    assert!(java_out.contains("Outer.Entry build() { return new Outer.Entry(2); }"));
}
