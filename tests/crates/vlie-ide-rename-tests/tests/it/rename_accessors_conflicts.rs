// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `rename/accessors.rs` and `rename/conflicts.rs`.

use rowan::TextSize;
use smol_str::SmolStr;
use vlie_core::{Language, config_defaults::RenameOptions};
use vlie_hir_queries::DefKind;
use vlie_ide_edit::transaction::{RefactoringTransaction, apply};
use vlie_ide_rename::rename::{RenameError, accessors::field_accessors, rename};
use vlie_ide_symbol_queries::navigation::symbol_at;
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

fn enable_accessors(db: &mut TestDb) {
    db.db_mut().set_rename_options(RenameOptions {
        rename_accessors: true,
        rename_in_strings_and_comments: false,
    });
}

#[test]
fn local_and_anonymous_class_field_accessors_rename_with_field() {
    let java = r#"package p;
class Host {
    static class Nested {
        private int score;
        int getScore() { return score; }
        void setScore(int score) { this.score = score; }
    }
    class Inner {
        private boolean active;
        boolean isActive() { return this.active; }
        void setActive(boolean v) { active = v; }
    }
    void f() {
        Nested l = new Nested();
        l.setScore(l.getScore());
    }
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Host.java", java, Language::Java);
    db.seal_workspace();
    enable_accessors(&mut db);

    let DefKind::Field(local_field) = symbol_at(db.db(), file, at(java, "score", 0)).unwrap()
    else {
        panic!("expected local class field");
    };
    let local_acc = field_accessors(db.db(), local_field, "points");
    assert_eq!(local_acc.len(), 2);

    let tx_local = rename(db.db(), file, at(java, "score", 0), "points").unwrap();
    let out_local = applied(&db, file, &tx_local);
    assert!(out_local.contains("private int points;"));
    assert!(out_local.contains("int getPoints() { return points; }"));
    assert!(out_local.contains("void setPoints(int score) { this.points = score; }"));
    assert!(out_local.contains("l.setPoints(l.getPoints());"));

    let DefKind::Field(anon_field) = symbol_at(db.db(), file, at(java, "active", 0)).unwrap()
    else {
        panic!("expected anonymous class field");
    };
    let anon_acc = field_accessors(db.db(), anon_field, "ready");
    assert_eq!(anon_acc.len(), 2);

    let tx_anon = rename(db.db(), file, at(java, "active", 0), "ready").unwrap();
    let out_anon = applied(&db, file, &tx_anon);
    assert!(out_anon.contains("private boolean ready;"));
    assert!(out_anon.contains("boolean isReady() { return this.ready; }"));
    assert!(out_anon.contains("void setReady(boolean v) { ready = v; }"));
}

#[test]
fn non_trivial_getter_and_setter_bodies_are_ignored_by_field_accessors() {
    let java = r#"package p;
class Box {
    int count;
    int other;
    Box peer;
    boolean flag;
    int getCount() {
        int tmp = count;
        return tmp;
    }
    void setCount(int v) {
        if (v < 0) return;
        this.count = v;
    }
    int getOther() { return count; }
    void setOther(int v) { this.count = v; }
    Box getPeer() { return peer.peer; }
    Boolean isFlag() { return flag; }
}
class IntIs {
    int ready;
    int isReady() { return ready; }
}
class ConstantSetter {
    int level;
    void setLevel(int v) { this.level = 42; }
    int getLevel(int extra) { return level; }
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Box.java", java, Language::Java);
    db.seal_workspace();

    for (needle, new_name) in [
        ("count", "total"),
        ("other", "second"),
        ("peer", "mate"),
        ("flag", "enabled"),
        ("ready", "prepared"),
        ("level", "rank"),
    ] {
        let DefKind::Field(field) = symbol_at(db.db(), file, at(java, needle, 0)).unwrap() else {
            panic!("expected field `{needle}`");
        };
        let found = field_accessors(db.db(), field, new_name);
        assert!(
            found.is_empty(),
            "non-trivial accessors for `{needle}` must be ignored, got {} items",
            found.len()
        );
    }
}

#[test]
fn abstract_and_interface_methods_without_bodies_are_ignored_by_field_accessors() {
    let java = r#"package p;
abstract class Base {
    int size;
    abstract int getSize();
    abstract void setSize(int s);
}
interface HasValue {
    int value = 1;
    int getValue();
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Base.java", java, Language::Java);
    db.seal_workspace();
    enable_accessors(&mut db);

    let DefKind::Field(size) = symbol_at(db.db(), file, at(java, "size", 0)).unwrap() else {
        panic!("expected field `size`");
    };
    assert!(field_accessors(db.db(), size, "length").is_empty());

    let DefKind::Field(value) = symbol_at(db.db(), file, at(java, "value", 0)).unwrap() else {
        panic!("expected field `value`");
    };
    assert!(field_accessors(db.db(), value, "amount").is_empty());
}

#[test]
fn static_field_accessors_match_class_qualified_this_and_bare_access() {
    let java = r#"package p;
class Config {
    static int limit;
    static int getLimit() { return Config.limit; }
    static void setLimit(int v) { Config.limit = v; }
}
class BareStatic {
    static int rate;
    static int getRate() { return rate; }
    static void setRate(int v) { rate = v; }
}
class ThisStatic {
    static int cap;
    int getCap() { return this.cap; }
    void setCap(int v) { this.cap = v; }
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Config.java", java, Language::Java);
    db.seal_workspace();
    enable_accessors(&mut db);

    let tx_limit = rename(db.db(), file, at(java, "limit", 0), "quota").unwrap();
    let out_limit = applied(&db, file, &tx_limit);
    assert!(out_limit.contains("static int getQuota() { return Config.quota; }"));
    assert!(out_limit.contains("static void setQuota(int v) { Config.quota = v; }"));

    let tx_rate = rename(db.db(), file, at(java, "rate", 0), "pace").unwrap();
    let out_rate = applied(&db, file, &tx_rate);
    assert!(out_rate.contains("static int getPace() { return pace; }"));
    assert!(out_rate.contains("static void setPace(int v) { pace = v; }"));

    let tx_cap = rename(db.db(), file, at(java, "cap", 0), "bound").unwrap();
    let out_cap = applied(&db, file, &tx_cap);
    assert!(out_cap.contains("int getBound() { return this.bound; }"));
    assert!(out_cap.contains("void setBound(int v) { this.bound = v; }"));
}

#[test]
fn field_rename_with_unchanged_capitalized_accessor_name_skips_accessor_rename() {
    let java = "package p;\nclass Box {\n    int foo;\n    int getFoo() { return foo; }\n    void setFoo(int v) { this.foo = v; }\n}\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Box.java", java, Language::Java);
    db.seal_workspace();
    enable_accessors(&mut db);

    let DefKind::Field(foo) = symbol_at(db.db(), file, at(java, "foo", 0)).unwrap() else {
        panic!("expected field");
    };
    assert!(field_accessors(db.db(), foo, "Foo").is_empty());

    let tx = rename(db.db(), file, at(java, "foo", 0), "Foo").unwrap();
    assert_eq!(
        applied(&db, file, &tx),
        "package p;\nclass Box {\n    int Foo;\n    int getFoo() { return Foo; }\n    void setFoo(int v) { this.Foo = v; }\n}\n"
    );
}

#[test]
fn disabled_accessor_option_leaves_trivial_accessors_untouched() {
    let java = "package p;\nclass Box {\n    int size;\n    int getSize() { return size; }\n    void setSize(int v) { size = v; }\n}\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Box.java", java, Language::Java);
    db.seal_workspace();
    db.db_mut().set_rename_options(RenameOptions {
        rename_accessors: false,
        rename_in_strings_and_comments: false,
    });

    let tx = rename(db.db(), file, at(java, "size", 0), "count").unwrap();
    assert_eq!(
        applied(&db, file, &tx),
        "package p;\nclass Box {\n    int count;\n    int getSize() { return count; }\n    void setSize(int v) { count = v; }\n}\n"
    );
}

#[test]
fn nested_type_rename_detects_sibling_conflict_in_java_and_kotlin() {
    let java = "package p;\nclass Outer {\n    static class Alpha {}\n    static class Beta {}\n}\nclass Other {\n    static class Beta {}\n}\n";
    let kt = "package p\nclass KOuter {\n    class One\n    class Two\n}\nclass KOther {\n    class Two\n}\n";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_file_at("src/p/Outer.java", java, Language::Java);
    let (kt_file, _) = db.add_file_at("src/p/KOuter.kt", kt, Language::Kotlin);
    db.seal_workspace();

    // Conflict within the same enclosing class.
    assert_eq!(
        rename(db.db(), java_file, at(java, "Alpha", 0), "Beta"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("Beta"),
        })
    );
    // No conflict with a nested class of another outer class.
    let ok_java = rename(db.db(), java_file, at(java, "Alpha", 0), "Gamma").unwrap();
    assert!(applied(&db, java_file, &ok_java).contains("static class Gamma {}"));

    assert_eq!(
        rename(db.db(), kt_file, at(kt, "One", 0), "Two"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("Two"),
        })
    );
    let ok_kt = rename(db.db(), kt_file, at(kt, "One", 0), "Three").unwrap();
    assert!(applied(&db, kt_file, &ok_kt).contains("class Three"));
}

#[test]
fn local_and_anonymous_class_member_conflicts_are_detected_in_java() {
    let java = r#"package p;
class Host {
    static class Nested {
        int first;
        int second;
        void alpha(int x) {}
        void beta(int y) {}
        void gamma(String s) {}
    }
    class Inner {
        int a;
        int b;
        void m(int x) {}
        void n(int y) {}
        void k(String s) {}
    }
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Host.java", java, Language::Java);
    db.seal_workspace();

    // Local class field conflict.
    assert_eq!(
        rename(db.db(), file, at(java, "first", 0), "second"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("second"),
        })
    );
    // Local class method same-erasure conflict.
    assert_eq!(
        rename(db.db(), file, at(java, "alpha", 0), "beta"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("beta"),
        })
    );
    // Local class method distinct-erasure overload is allowed.
    let ok_local = rename(db.db(), file, at(java, "alpha", 0), "gamma").unwrap();
    assert!(applied(&db, file, &ok_local).contains("void gamma(int x) {}"));

    // Anonymous class field conflict.
    assert_eq!(
        rename(
            db.db(),
            file,
            at(java, "int a;", 0) + TextSize::from(4),
            "b"
        ),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("b"),
        })
    );
    // Anonymous class method same-erasure conflict.
    assert_eq!(
        rename(
            db.db(),
            file,
            at(java, "void m(", 0) + TextSize::from(5),
            "n"
        ),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("n"),
        })
    );
    // Anonymous class method distinct-erasure overload is allowed.
    let ok_anon = rename(
        db.db(),
        file,
        at(java, "void m(", 0) + TextSize::from(5),
        "k",
    )
    .unwrap();
    assert!(applied(&db, file, &ok_anon).contains("void k(int x) {}"));
}

#[test]
fn local_and_anonymous_kotlin_class_property_and_extension_property_conflicts() {
    let kt = r#"package p
class Host {
    fun f() {
        class Local {
            val first: Int = 1
            val second: Int = 2
            val String.extA: Int get() = length
            val String.extB: Int get() = length
            val Int.extInt: Int get() = this
        }
        val anon = object {
            val x: Int = 1
            val y: Int = 2
            fun runA(n: Int) {}
            fun runB(n: Int) {}
        }
    }
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Host.kt", kt, Language::Kotlin);
    db.seal_workspace();

    assert_eq!(
        rename(db.db(), file, at(kt, "first", 0), "second"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("second"),
        })
    );
    assert_eq!(
        rename(db.db(), file, at(kt, "extA", 0), "extB"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("extB"),
        })
    );
    // Different extension receiver in local class does not conflict.
    let ok_ext = rename(db.db(), file, at(kt, "extA", 0), "extInt").unwrap();
    assert!(applied(&db, file, &ok_ext).contains("val String.extInt: Int"));

    // Anonymous object property and function conflicts.
    assert_eq!(
        rename(db.db(), file, at(kt, "val x:", 0) + TextSize::from(4), "y"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("y"),
        })
    );
    assert_eq!(
        rename(db.db(), file, at(kt, "runA", 0), "runB"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("runB"),
        })
    );
}

#[test]
fn overloaded_methods_conflict_only_on_identical_erasure() {
    let java = r#"package p;
class Box<T> {}
class Service {
    void handle(Box<String> a) {}
    void process(Box<Integer> b) {}
    void dispatch(int n) {}
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Service.java", java, Language::Java);
    db.seal_workspace();

    // `Box<String>` and `Box<Integer>` erase identically to `Box`.
    assert_eq!(
        rename(db.db(), file, at(java, "handle", 0), "process"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("process"),
        })
    );
    // `Box<String>` and `int` erase differently, so overloading is allowed.
    let ok = rename(db.db(), file, at(java, "handle", 0), "dispatch").unwrap();
    assert!(applied(&db, file, &ok).contains("void dispatch(Box<String> a) {}"));
}

#[test]
fn kotlin_suspend_and_non_suspend_with_same_parameters_conflict() {
    let kt = r#"package p
class Loader {
    suspend fun load(id: Int): Int = id
    fun fetch(id: Int): Int = id
    fun fetch(name: String): Int = name.length
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Loader.kt", kt, Language::Kotlin);
    db.seal_workspace();

    assert_eq!(
        rename(db.db(), file, at(kt, "load", 0), "fetch"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("fetch"),
        })
    );
}

#[test]
fn java_method_and_field_do_not_conflict_across_namespaces() {
    let java = "package p;\nclass Dual {\n    int size;\n    int count() { return size; }\n}\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Dual.java", java, Language::Java);
    db.seal_workspace();

    let tx_method = rename(db.db(), file, at(java, "count", 0), "size").unwrap();
    assert!(applied(&db, file, &tx_method).contains("int size() { return size; }"));

    let tx_field = rename(db.db(), file, at(java, "size", 0), "count").unwrap();
    assert!(applied(&db, file, &tx_field).contains("int count;"));
}

#[test]
fn overlapping_local_variables_conflict_while_disjoint_scopes_do_not() {
    let java = r#"package p;
class Scopes {
    int f(boolean cond) {
        int a = 1;
        int b = 2;
        if (cond) {
            int inner = 3;
            a += inner;
        } else {
            int other = 4;
            b += other;
        }
        return a + b;
    }
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Scopes.java", java, Language::Java);
    db.seal_workspace();

    assert_eq!(
        rename(
            db.db(),
            file,
            at(java, "int a =", 0) + TextSize::from(4),
            "b"
        ),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("b"),
        })
    );
    assert_eq!(
        rename(db.db(), file, at(java, "inner", 0), "a"),
        Err(RenameError::Conflict {
            conflicting_with: SmolStr::from("a"),
        })
    );
    // Sibling `if`/`else` branches have disjoint scopes.
    let ok = rename(db.db(), file, at(java, "inner", 0), "other").unwrap();
    assert!(applied(&db, file, &ok).contains("int other = 3;"));
}
