// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Contract tests for public identifier helpers (`is_identifier`, `kotlin_name`,
//! `kotlin_path`, `fits_java_slot`) and multi-level override/type families.

use rowan::TextSize;
use smol_str::SmolStr;
use vlie_core::{JavaVersion, Language};
use vlie_ide_edit::transaction::{RefactoringTransaction, apply};
use vlie_ide_rename::rename::{RenameError, is_identifier, kotlin_name, kotlin_path, rename};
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
fn is_identifier_enforces_java_and_kotlin_lexical_rules() {
    // Java valid identifiers.
    for valid in [
        "x",
        "_a",
        "$money",
        "CamelCase123",
        "αβγ",
        "var",
        "record",
        "yield",
    ] {
        assert!(
            is_identifier(valid, Language::Java),
            "Java should accept identifier `{valid}`"
        );
    }

    // Java invalid identifiers (keywords, literals, digits, punctuation, empty).
    for invalid in [
        "",
        "class",
        "interface",
        "public",
        "static",
        "void",
        "true",
        "false",
        "null",
        "1abc",
        "a-b",
        "a.b",
        "a b",
        "`foo`",
    ] {
        assert!(
            !is_identifier(invalid, Language::Java),
            "Java should reject identifier `{invalid}`"
        );
    }

    // Kotlin valid identifiers (including hard keywords and spaces allowed via backticks).
    for valid in [
        "x",
        "when",
        "in",
        "is",
        "object",
        "with space",
        "fun",
        "αβγ",
    ] {
        assert!(
            is_identifier(valid, Language::Kotlin),
            "Kotlin should accept identifier `{valid}`"
        );
    }

    // Kotlin invalid identifiers (empty, forbidden backtick characters, control chars).
    for invalid in [
        "", "a.b", "a;b", "a[b", "a]b", "a/b", "a\\b", "a<b", "a>b", "a:b", "a`b",
    ] {
        assert!(
            !is_identifier(invalid, Language::Kotlin),
            "Kotlin should reject identifier `{invalid}`"
        );
    }
}

#[test]
fn kotlin_name_and_kotlin_path_quote_only_segments_that_require_backticks() {
    assert_eq!(kotlin_name("plain"), "plain");
    assert_eq!(kotlin_name("camelCase"), "camelCase");
    assert_eq!(kotlin_name("when"), "`when`");
    assert_eq!(kotlin_name("in"), "`in`");
    assert_eq!(kotlin_name("is"), "`is`");
    assert_eq!(kotlin_name("object"), "`object`");
    assert_eq!(kotlin_name("with space"), "`with space`");

    assert_eq!(kotlin_path("com.example.app"), "com.example.app");
    assert_eq!(kotlin_path("com.in.when.App"), "com.`in`.`when`.App");
    assert_eq!(kotlin_path("object.is.fun"), "`object`.`is`.`fun`");
    assert_eq!(kotlin_path(""), "");
}

#[test]
fn multi_level_java_override_hierarchy_renames_interface_abstract_concrete_and_enum() {
    let iface = "package p;\npublic interface Worker {\n    int step(int n);\n}\n";
    let base = "package p;\npublic abstract class BaseWorker implements Worker {\n    @Override public int step(int n) { return n + 1; }\n}\n";
    let sub = "package p;\npublic class FastWorker extends BaseWorker {\n    @Override public int step(int n) { return super.step(n) * 2; }\n}\n";
    let kind = "package p;\npublic enum Kind implements Worker {\n    ONE {\n        @Override public int step(int n) { return n; }\n    };\n}\n";
    let user = "package p;\nclass Client {\n    int run(Worker w, FastWorker f) { return w.step(1) + f.step(2) + Kind.ONE.step(3); }\n}\n";

    let mut db = TestDb::new();
    let (iface_f, _) = db.add_file_at("src/p/Worker.java", iface, Language::Java);
    let (base_f, _) = db.add_file_at("src/p/BaseWorker.java", base, Language::Java);
    let (sub_f, _) = db.add_file_at("src/p/FastWorker.java", sub, Language::Java);
    let (kind_f, _) = db.add_file_at("src/p/Kind.java", kind, Language::Java);
    let (user_f, _) = db.add_file_at("src/p/Client.java", user, Language::Java);
    db.seal_workspace();

    // Rename starting from the deepest concrete subclass updates every member in the family.
    let tx = rename(db.db(), sub_f, at(sub, "step", 0), "advance").unwrap();
    assert!(applied(&db, iface_f, &tx).contains("int advance(int n);"));
    assert!(applied(&db, base_f, &tx).contains("public int advance(int n)"));
    assert!(applied(&db, sub_f, &tx).contains("super.advance(n) * 2"));
    assert!(applied(&db, kind_f, &tx).contains("public int advance(int n) { return n; }"));
    assert!(
        applied(&db, user_f, &tx).contains("w.advance(1) + f.advance(2) + Kind.ONE.advance(3)")
    );
}

#[test]
fn multi_level_kotlin_override_hierarchy_renames_interface_open_class_and_object() {
    let kt = r#"package p
interface Runner {
    fun execute(x: Int): Int
}
open class BaseRunner : Runner {
    override fun execute(x: Int): Int = x + 1
}
object SoloRunner : BaseRunner() {
    override fun execute(x: Int): Int = super.execute(x) * 3
}
fun call(r: Runner): Int = r.execute(1) + SoloRunner.execute(2)
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Runner.kt", kt, Language::Kotlin);
    db.seal_workspace();

    let tx = rename(db.db(), file, at(kt, "execute", 2), "perform").unwrap();
    let out = applied(&db, file, &tx);
    assert!(!out.contains("execute"));
    assert!(out.contains("fun perform(x: Int): Int"));
    assert!(out.contains("super.perform(x) * 3"));
    assert!(out.contains("r.perform(1) + SoloRunner.perform(2)"));
}

#[test]
fn java_record_component_rename_updates_compact_constructor_and_keeps_overload_separate() {
    let java = r#"package p;
public record Span(int start, int end) {
    public Span {
        if (start > end) {
            start = end;
        }
    }
    public int start(int offset) { return start + offset; }
    public int len() { return end() - start(); }
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Span.java", java, Language::Java);
    db.seal_workspace();

    let tx = rename(db.db(), file, at(java, "start", 0), "begin").unwrap();
    let out = applied(&db, file, &tx);
    assert!(out.contains("public record Span(int begin, int end)"));
    assert!(out.contains("if (begin > end)"));
    assert!(out.contains("begin = end;"));
    assert!(out.contains("return end() - begin();"));
    // The 1-arg overload `start(int offset)` is NOT the record accessor, so its name stays `start`.
    assert!(out.contains("public int start(int offset) { return begin + offset; }"));
}

#[test]
fn kotlin_sealed_class_and_enum_entry_renames_update_when_branches() {
    let kt = r#"package p
sealed class Result {
    class Success(val v: Int) : Result()
    object Empty : Result()
}
enum class Mode {
    FAST,
    SLOW
}
fun describe(r: Result, m: Mode): Int = when (r) {
    is Result.Success -> r.v
    Result.Empty -> when (m) {
        Mode.FAST -> 1
        Mode.SLOW -> 2
    }
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Result.kt", kt, Language::Kotlin);
    db.seal_workspace();

    let tx_cls = rename(db.db(), file, at(kt, "Success", 0), "Ok").unwrap();
    let out_cls = applied(&db, file, &tx_cls);
    assert!(out_cls.contains("class Ok(val v: Int) : Result()"));
    assert!(out_cls.contains("is Result.Ok -> r.v"));

    let tx_enum = rename(db.db(), file, at(kt, "FAST", 0), "QUICK").unwrap();
    let out_enum = applied(&db, file, &tx_enum);
    assert!(out_enum.contains("QUICK,"));
    assert!(out_enum.contains("Mode.QUICK -> 1"));
}

#[test]
fn renaming_method_into_supertype_method_with_same_signature_is_refused() {
    let java = r#"package p;
class Base {
    void existing(int x) {}
}
class Sub extends Base {
    void fresh(int x) {}
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Sub.java", java, Language::Java);
    db.seal_workspace();

    // Renaming `Sub.fresh(int)` to `existing` would silently override `Base.existing(int)`.
    assert_eq!(
        rename(db.db(), file, at(java, "fresh", 0), "existing"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("existing"),
        })
    );
}

#[test]
fn renaming_method_into_subtype_method_with_same_signature_is_refused() {
    let java = r#"package p;
class Base {
    void baseMethod(int x) {}
}
class Sub extends Base {
    void subMethod(int x) {}
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Sub.java", java, Language::Java);
    db.seal_workspace();

    // Renaming `Base.baseMethod(int)` to `subMethod` would silently be overridden by `Sub.subMethod(int)`.
    assert_eq!(
        rename(db.db(), file, at(java, "baseMethod", 0), "subMethod"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("subMethod"),
        })
    );
}

#[test]
fn renaming_kotlin_companion_object_member_updates_qualified_and_unqualified_uses() {
    let kt = r#"package p
class Factory {
    companion object {
        fun build(): Factory = Factory()
        val DEFAULT_TAG: String = "v1"
    }
    fun again(): Factory = build()
}
fun use(): String {
    val f = Factory.build()
    return Factory.DEFAULT_TAG + f.toString()
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Factory.kt", kt, Language::Kotlin);
    db.seal_workspace();

    let tx_fun = rename(db.db(), file, at(kt, "build", 0), "create").unwrap();
    let out_fun = applied(&db, file, &tx_fun);
    assert!(out_fun.contains("fun create(): Factory = Factory()"));
    assert!(out_fun.contains("fun again(): Factory = create()"));
    assert!(out_fun.contains("val f = Factory.create()"));

    let tx_val = rename(db.db(), file, at(kt, "DEFAULT_TAG", 0), "BASE_TAG").unwrap();
    let out_val = applied(&db, file, &tx_val);
    assert!(out_val.contains("val BASE_TAG: String = \"v1\""));
    assert!(out_val.contains("return Factory.BASE_TAG + f.toString()"));
}

#[test]
fn renaming_top_level_class_in_file_of_different_name_does_not_move_file() {
    let java = "package p;\nclass Helper {}\nclass Main { Helper h; }\n";
    let kt = "package p\nclass Helper\nclass Main(val h: Helper)\n";
    let mut db = TestDb::new();
    let (java_f, _) = db.add_file_at("src/p/Main.java", java, Language::Java);
    let (kt_f, _) = db.add_file_at("src/p/Main.kt", kt, Language::Kotlin);
    db.seal_workspace();

    let tx_j = rename(db.db(), java_f, at(java, "Helper", 0), "Tool").unwrap();
    assert!(tx_j.moves.is_empty());
    assert!(applied(&db, java_f, &tx_j).contains("class Tool {}"));

    let tx_k = rename(db.db(), kt_f, at(kt, "Helper", 0), "Tool").unwrap();
    assert!(tx_k.moves.is_empty());
    assert!(applied(&db, kt_f, &tx_k).contains("class Tool"));

    // Verify JavaVersion constants used in tests remain ordered.
    assert!(JavaVersion::MIN < JavaVersion::V21);
    assert!(JavaVersion::V21 <= JavaVersion::LATEST);
}
