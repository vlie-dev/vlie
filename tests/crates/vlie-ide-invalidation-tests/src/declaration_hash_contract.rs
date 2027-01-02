// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_salsa::TestDb;

use std::collections::BTreeMap;
use vlie_ide_invalidation::declarations::{
    DeclarationHash, declaration_hash_of_text, file_declaration_hash, join_probe,
    workspace_declaration_fingerprint,
};
use vlie_parse_queries::SyntaxNode;

/// A Java file's diet tree, which skips its bodies, hashes as its full
/// tree does, lambdas and anonymous classes in initializers included.
#[test]
fn a_java_diet_tree_hashes_as_its_full_tree() {
    let text = "class A {\n  static { init(); }\n  { count++; }\n  int count = 1;\n  \
                Runnable r = () -> { run(); };\n  Object o = new Object() { int g() { return 1; } };\n  \
                A() { this.count = 2; }\n  int f(int x) { return x + 1; }\n  \
                enum E { X { void h() {} }; void h() {} }\n}\n";
    let (db, file) = TestDb::single_java(text);
    let full = vlie_parse_queries::queries::full_cst(db.db(), file);
    let diet = vlie_parse_queries::queries::diet_cst(db.db(), file);
    assert_eq!(
        DeclarationHash::of_tree(&SyntaxNode::new_root(full.green().clone())),
        DeclarationHash::of_tree(&SyntaxNode::new_root(diet.green().clone()))
    );
    assert_eq!(
        file_declaration_hash(db.db(), file),
        DeclarationHash::of_tree(&SyntaxNode::new_root(full.green().clone()))
    );
}

/// REQ-1831: Kotlin diet stubs retain the tokens needed by the declaration hash.
#[test]
fn a_kotlin_diet_tree_hashes_as_its_full_tree() {
    let text = r#"
        class A {
            /** @deprecated use next */
            fun old() = 1 + 2
            fun next(): Int { return 3 }
            var count = 1
                get() = field + 1
                set(value) { field = value }
            val name: String
                get() { return "name" }
            init { count++ }
            constructor() { count = 2 }
            val listener = object : Listener {
                init { initialize() }
                override fun on() { /** @deprecated */ work() }
            }
            fun create(): Listener = object : Listener {
                init { initialize() }
                override fun on() { work() }
            }
            val delegated by lazy {
                object : Listener {
                    init { initialize() }
                    override fun on() { work() }
                }
            }
            val custom: Int
                get() {
                    class Local { constructor() { construct() } }
                    fun local() { work() }
                    local()
                    return 1
                }
            var customSetter: Int = 0
                set(value) {
                    fun local() { work() }
                    local()
                    field = value
                }
        }
    "#;
    let (mut db, file) = TestDb::single_kotlin(text);
    let full = vlie_parse_queries::queries::full_cst(db.db(), file);
    let diet = vlie_parse_queries::queries::diet_cst(db.db(), file);
    assert_eq!(
        DeclarationHash::of_tree(&full.cst()),
        DeclarationHash::of_tree(&diet.cst())
    );
    let hash = file_declaration_hash(db.db(), file);
    assert_eq!(hash, DeclarationHash::of_tree(&full.cst()));
    assert_eq!(
        hash,
        declaration_hash_of_text(file.path(db.db()), text, file.language(db.db()))
    );
    for (old, new) in [
        ("work()", "changedWork()"),
        ("initialize()", "changedInitialization()"),
        ("construct()", "changedConstruction()"),
        ("/** @deprecated */ work()", "work()"),
    ] {
        let edited = text.replace(old, new);
        db.set_file_text(file, &edited);
        assert_eq!(file_declaration_hash(db.db(), file), hash, "{old}");
        assert_eq!(
            declaration_hash_of_text(file.path(db.db()), &edited, file.language(db.db())),
            hash,
            "{old}"
        );
    }
    for (old, new) in [
        ("1 + 2", "1 + 3"),
        ("count = 1", "count = 2"),
        ("@deprecated use next", "Old"),
        ("override fun on()", "override fun other()"),
    ] {
        let edited = text.replace(old, new);
        assert_ne!(
            hash,
            declaration_hash_of_text(file.path(db.db()), &edited, file.language(db.db()))
        );
    }
}

/// ADR-0452: a body edit leaves the file's hash equal, so it backdates
/// and no module rejoins; a declaration edit rejoins only its own
/// module and changes the fingerprint.
#[test]
fn an_edit_rejoins_only_its_module() {
    let mut db = TestDb::new();
    let (a, a_id) = db.add_java("package a; class A { int f() { return 1; } }");
    let (_, b_id) = db.add_java("package b; class B {}");
    db.seal_workspace();
    let by_file = BTreeMap::from([(a_id, SmolStr::new(":a")), (b_id, SmolStr::new(":b"))]);
    let assignments = vlie_salsa::ModuleAssignments::new(db.db(), by_file, BTreeMap::new());
    db.db_mut().set_module_assignments(assignments);

    let before = workspace_declaration_fingerprint(db.db());
    join_probe::take();
    db.set_file_text(a, "package a; class A { int f() { return 2; } }");
    assert_eq!(workspace_declaration_fingerprint(db.db()), before);
    assert!(join_probe::take().is_empty());

    db.set_file_text(a, "package a; class A { int g() { return 2; } }");
    assert_ne!(workspace_declaration_fingerprint(db.db()), before);
    assert_eq!(join_probe::take(), [SmolStr::new(":a")]);
}

#[test]
fn detached_hashes_for_unsupported_languages_ignore_source_text() {
    use vlie_salsa::Language;
    let before = declaration_hash_of_text("A.txt", "", Language::Unknown);
    for language in [
        Language::Unknown,
        Language::Groovy,
        Language::Scala,
        Language::Clojure,
    ] {
        assert_eq!(
            declaration_hash_of_text("A.txt", "class A {}", language),
            before
        );
        assert_eq!(
            declaration_hash_of_text("B.txt", "different contents", language),
            before
        );
    }
    assert_ne!(
        declaration_hash_of_text("A.java", "class A {}", Language::Java),
        before
    );
}

#[test]
fn detached_kotlin_script_hashes_track_expression_and_initializer_edits() {
    use vlie_salsa::Language;
    let hash = |source| declaration_hash_of_text("build.kts", source, Language::KotlinScript);
    let before = hash("fun f() { work() }\nval option = 1");
    assert_eq!(hash("fun f() { changed() }\nval option = 1"), before);
    assert_ne!(hash("fun f() { work() }\nval option = 2"), before);
    assert_ne!(hash("fun f() = work()\nval option = 1"), before);
}

#[test]
fn significant_token_boundaries_do_not_alias() {
    use vlie_salsa::Language;
    let hash = |source| declaration_hash_of_text("A.java", source, Language::Java);
    assert_ne!(hash("class A { int ab; }"), hash("class A { int a b; }"));
    assert_ne!(
        hash("class A { int a; int bc; }"),
        hash("class A { int ab; int c; }")
    );
    assert_eq!(
        hash("class A { int a; }"),
        hash("class A { /* trivia */ int a; }")
    );
}
