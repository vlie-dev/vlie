// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `rename/hiding.rs` and `rename/shadowing.rs`.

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
fn field_rename_refused_when_subtype_nearer_field_captures_use() {
    let java = r#"package p;
class Base {
    int alpha = 1;
}
class Sub extends Base {
    int beta = 2;
    int read() { return alpha + beta; }
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Base.java", java, Language::Java);
    db.seal_workspace();

    // Renaming `Base.alpha` to `beta` would cause `Sub.read()` to resolve to `Sub.beta`.
    assert_eq!(
        rename(db.db(), file, at(java, "alpha", 0), "beta"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("beta"),
        })
    );
}

#[test]
fn field_rename_refused_when_qualified_use_through_subtype_would_be_captured() {
    let java = r#"package p;
class Base {
    public int alpha = 1;
}
class Sub extends Base {
    public int beta = 2;
}
class User {
    int f(Sub s) { return s.alpha; }
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/User.java", java, Language::Java);
    db.seal_workspace();

    // `s.alpha` goes through `Sub`, which already declares `beta`.
    assert_eq!(
        rename(db.db(), file, at(java, "alpha", 0), "beta"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("beta"),
        })
    );
}

#[test]
fn field_rename_allowed_when_qualified_use_goes_through_base_only() {
    let java = r#"package p;
class Base {
    public int alpha = 1;
}
class Sub extends Base {
    public int beta = 2;
}
class User {
    int f(Base b) { return b.alpha; }
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/User.java", java, Language::Java);
    db.seal_workspace();

    let tx = rename(db.db(), file, at(java, "alpha", 0), "beta").unwrap();
    let out = applied(&db, file, &tx);
    assert!(out.contains("public int beta = 1;"));
    assert!(out.contains("return b.beta;"));
}

#[test]
fn field_rename_refused_when_kotlin_subtype_property_captures_use() {
    let java = "package p;\npublic class Base {\n    public int alpha = 1;\n}\n";
    let kt = "package p\nclass Sub : Base() {\n    val beta: Int = 2\n    fun read(): Int = alpha + beta\n}\n";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_file_at("src/p/Base.java", java, Language::Java);
    db.add_file_at("src/p/Sub.kt", kt, Language::Kotlin);
    db.seal_workspace();

    assert_eq!(
        rename(db.db(), java_file, at(java, "alpha", 0), "beta"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("beta"),
        })
    );
}

#[test]
fn field_rename_refused_when_hiding_enclosing_local_in_anonymous_or_local_class() {
    let java_anon = r#"package p;
class Outer {
    int f() {
        final int target = 10;
        Object r = new Object() {
            int other = 1;
            int read() { return target + other; }
        };
        return target;
    }
}
"#;
    let java_local = r#"package p;
class Outer2 {
    int f() {
        final int target = 10;
        class Local {
            int other = 1;
            int read() { return target + other; }
        }
        return new Local().read();
    }
}
"#;
    let mut db = TestDb::new();
    let (anon_file, _) = db.add_file_at("src/p/Outer.java", java_anon, Language::Java);
    let (local_file, _) = db.add_file_at("src/p/Outer2.java", java_local, Language::Java);
    db.seal_workspace();

    assert_eq!(
        rename(db.db(), anon_file, at(java_anon, "other", 0), "target"),
        Err(RenameError::NotRenamable {
            reason: "a library declaration or its override",
        })
    );
    assert_eq!(
        rename(db.db(), local_file, at(java_local, "other", 0), "target"),
        Err(RenameError::NotRenamable {
            reason: "a library declaration or its override",
        })
    );
}

#[test]
fn field_rename_in_nested_local_inside_local_and_anonymous_class_checks_surroundings() {
    let java = r#"package p;
class Host {
    void f() {
        final int captured = 7;
        class OuterLocal {
            class InnerLocal {
                int slot = 1;
                int read() { return captured + slot; }
            }
        }
        Object anon = new Object() {
            void g() {
                class InsideAnon {
                    int item = 2;
                    int read() { return captured + item; }
                }
            }
        };
    }
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Host.java", java, Language::Java);
    db.seal_workspace();

    assert_eq!(
        rename(db.db(), file, at(java, "slot", 0), "captured"),
        Err(RenameError::NotRenamable {
            reason: "a library declaration or its override",
        })
    );
    assert_eq!(
        rename(db.db(), file, at(java, "item", 0), "captured"),
        Err(RenameError::NotRenamable {
            reason: "a library declaration or its override",
        })
    );
    assert_eq!(
        rename(db.db(), file, at(java, "slot", 0), "fresh"),
        Err(RenameError::NotRenamable {
            reason: "a library declaration or its override",
        })
    );
}

#[test]
fn field_rename_handles_qualified_access_in_annotations_and_initializers() {
    let java = r#"package p;
@interface Tag {
    int value();
}
class Constants {
    public static final int ALPHA = 1;
    public static final int BETA = 2;
}
class SubConstants extends Constants {
    public static final int GAMMA = 3;
}
@Tag(SubConstants.ALPHA)
class Annotated {
    int init = SubConstants.ALPHA;
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Constants.java", java, Language::Java);
    db.seal_workspace();

    // `SubConstants.ALPHA` in `@Tag(...)` and field initializer would be captured by `SubConstants.GAMMA`.
    assert_eq!(
        rename(db.db(), file, at(java, "ALPHA", 0), "GAMMA"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("GAMMA"),
        })
    );

    // Renaming to a name not declared on `SubConstants` updates both annotation and initializer.
    let tx = rename(db.db(), file, at(java, "ALPHA", 0), "DELTA").unwrap();
    let out = applied(&db, file, &tx);
    assert!(out.contains("@Tag(SubConstants.DELTA)"));
    assert!(out.contains("int init = SubConstants.DELTA;"));
}

#[test]
fn field_rename_detects_hiding_through_kotlin_implicit_receiver_in_lambda_and_extension() {
    let java = "package p;\npublic class Base {\n    public int alpha = 1;\n}\npublic class Sub extends Base {\n    public int beta = 2;\n}\n";
    let kt = r#"package p
fun withSub(s: Sub, block: Sub.() -> Int): Int = s.block()
fun lambdaRead(s: Sub): Int = withSub(s) { alpha }
fun Sub.extRead(): Int = alpha
"#;
    let mut db = TestDb::new();
    let (java_file, _) = db.add_file_at("src/p/Base.java", java, Language::Java);
    db.add_file_at("src/p/Use.kt", kt, Language::Kotlin);
    db.seal_workspace();

    assert_eq!(
        rename(db.db(), java_file, at(java, "alpha", 0), "beta"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("beta"),
        })
    );
}

#[test]
fn field_rename_checks_static_wildcard_import_hiding() {
    let a = "package p;\npublic class Base {\n    public static int ALPHA = 1;\n}\npublic class Sub extends Base {\n    public static int BETA = 2;\n}\n";
    let user =
        "package q;\nimport static p.Sub.*;\nclass User {\n    int f() { return ALPHA; }\n}\n";
    let mut db = TestDb::new();
    let (a_file, _) = db.add_file_at("src/p/Base.java", a, Language::Java);
    db.add_file_at("src/q/User.java", user, Language::Java);
    db.seal_workspace();

    assert_eq!(
        rename(db.db(), a_file, at(a, "ALPHA", 0), "BETA"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("BETA"),
        })
    );
}

#[test]
fn local_rename_to_match_field_refused_after_declaration_but_allowed_before() {
    let java = r#"package p;
class Box {
    int score = 10;
    int afterUse() {
        int local = 1;
        return local + score;
    }
    int beforeUse() {
        int first = score;
        int local = 2;
        return first + local;
    }
    int qualifiedOnly() {
        int local = 3;
        return local + this.score;
    }
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Box.java", java, Language::Java);
    db.seal_workspace();

    // `score` is used as a simple name after `local` -> refused.
    assert_eq!(
        rename(db.db(), file, at(java, "local", 0), "score"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("score"),
        })
    );

    // `score` is only used before `local` is declared -> allowed.
    let before_tx = rename(db.db(), file, at(java, "local", 2), "score").unwrap();
    assert!(applied(&db, file, &before_tx).contains("int score = 2;"));

    // `score` is only used qualified (`this.score`) after `local` -> allowed.
    let qual_tx = rename(db.db(), file, at(java, "local", 4), "score").unwrap();
    assert!(applied(&db, file, &qual_tx).contains("int score = 3;"));
}

#[test]
fn local_rename_to_match_outer_local_in_kotlin_refused_when_used_after() {
    let kt = r#"package p
fun compute(outer: Int): Int {
    val f = {
        val local = 1
        local + outer
    }
    return f()
}
fun computeBefore(outer: Int): Int {
    val f = {
        val snap = outer
        val local = 2
        snap + local
    }
    return f()
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Compute.kt", kt, Language::Kotlin);
    db.seal_workspace();

    assert_eq!(
        rename(db.db(), file, at(kt, "local", 0), "outer"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("outer"),
        })
    );

    assert_eq!(
        rename(db.db(), file, at(kt, "local", 2), "outer"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("outer"),
        })
    );
}

#[test]
fn local_rename_to_match_method_name_is_allowed_in_java_and_kotlin() {
    let java = "package p;\nclass Calc {\n    int step() { return 1; }\n    int run() {\n        int v = 2;\n        return v + step();\n    }\n}\n";
    let kt = "package p\nclass KCalc {\n    fun step(): Int = 1\n    fun run(): Int {\n        val v = 2\n        return v + step()\n    }\n}\n";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_file_at("src/p/Calc.java", java, Language::Java);
    let (kt_file, _) = db.add_file_at("src/p/KCalc.kt", kt, Language::Kotlin);
    db.seal_workspace();

    let tx_java = rename(
        db.db(),
        java_file,
        at(java, "int v =", 0) + TextSize::from(4),
        "step",
    )
    .unwrap();
    assert!(applied(&db, java_file, &tx_java).contains("return step + step();"));

    let tx_kt = rename(
        db.db(),
        kt_file,
        at(kt, "val v =", 0) + TextSize::from(4),
        "step",
    )
    .unwrap();
    assert!(applied(&db, kt_file, &tx_kt).contains("return step + step()"));
}

#[test]
fn field_and_property_rename_allows_local_of_same_name_when_all_uses_are_qualified() {
    let java_decl = "package p;\npublic class Holder {\n    public int count = 1;\n}\n";
    let java_user = "package p;\nclass User {\n    int f(Holder h) {\n        int total = 9;\n        return h.count + total;\n    }\n}\n";
    let kt_decl = "package p\nclass KHolder {\n    var count: Int = 1\n}\n";
    let kt_user = "package p\nfun read(h: KHolder?): Int {\n    val total = 9\n    val a = h?.count ?: 0\n    val prop = KHolder::count\n    return a + total + (if (prop != null) 1 else 0)\n}\n";
    let mut db = TestDb::new();
    let (j_decl, _) = db.add_file_at("src/p/Holder.java", java_decl, Language::Java);
    let (j_user, _) = db.add_file_at("src/p/User.java", java_user, Language::Java);
    let (k_decl, _) = db.add_file_at("src/p/KHolder.kt", kt_decl, Language::Kotlin);
    let (k_user, _) = db.add_file_at("src/p/KUser.kt", kt_user, Language::Kotlin);
    db.seal_workspace();

    let tx_j = rename(db.db(), j_decl, at(java_decl, "count", 0), "total").unwrap();
    assert!(applied(&db, j_user, &tx_j).contains("return h.total + total;"));

    let tx_k = rename(db.db(), k_decl, at(kt_decl, "count", 0), "total").unwrap();
    let out_k = applied(&db, k_user, &tx_k);
    assert!(out_k.contains("val a = h?.total ?: 0"));
    assert!(out_k.contains("val prop = KHolder::total"));
}

#[test]
fn field_rename_refused_when_simple_use_in_subclass_is_shadowed_by_local() {
    let base = "package p;\npublic class Base {\n    protected int count = 1;\n}\n";
    let sub = "package p;\nclass Sub extends Base {\n    int f() {\n        int total = 5;\n        return count + total;\n    }\n}\n";
    let mut db = TestDb::new();
    let (base_file, _) = db.add_file_at("src/p/Base.java", base, Language::Java);
    db.add_file_at("src/p/Sub.java", sub, Language::Java);
    db.seal_workspace();

    assert_eq!(
        rename(db.db(), base_file, at(base, "count", 0), "total"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("total"),
        })
    );
}

#[test]
fn property_rename_allowed_when_simple_use_precedes_local_of_new_name() {
    let kt = r#"package p
class Box {
    var count: Int = 1
    fun f(): Int {
        val before = count
        val total = 5
        return before + total
    }
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Box.kt", kt, Language::Kotlin);
    db.seal_workspace();

    let tx = rename(db.db(), file, at(kt, "count", 0), "total").unwrap();
    let out = applied(&db, file, &tx);
    assert!(out.contains("var total: Int = 1"));
    assert!(out.contains("val before = total"));
}
