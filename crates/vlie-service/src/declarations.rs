// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The declaration hash and the workspace declaration fingerprint
//! (ADR-0452).
//!
//! A file's declaration hash changes when anything another file can resolve
//! against changes, and stays when only a method, constructor or initializer
//! body does. The workspace declaration fingerprint joins every module's
//! hashes with the classpath's archive hashes, so a stored usage resolved
//! under one fingerprint is fresh exactly while the fingerprint holds.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use vlie_common::SyntaxKind;
use vlie_def::persist::PerFileIndex;
use vlie_def::{SymbolUnit, symbol_units, unit_files};
use vlie_parser::SyntaxNode;
use vlie_salsa::{Db, SourceFile};
use vlie_store::Table;
use xxhash_rust::xxh3::Xxh3;

/// A file's declaration hash.
#[derive(
    Copy,
    Clone,
    Debug,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct DeclarationHash(pub u64);

/// The declaration hash of `file`: the stored one while the file's content
/// is unchanged, and else the hash of its significant tokens, each body
/// block replaced by a marker, and a marker for each doc comment outside a
/// body that carries the `@deprecated` tag, which deprecates the
/// declaration it documents for every file that uses it.
///
/// A Kotlin expression body and a property initializer stay in, because the
/// type a declaration has can be inferred from them.
#[salsa::tracked(returns(clone))]
pub fn file_declaration_hash(db: &dyn Db, file: SourceFile) -> DeclarationHash {
    if let Some(hash) =
        vlie_def::persist::with_archived::<DeclarationHashIndex, _>(db, file, |hash| {
            DeclarationHash(hash.0.to_native())
        })
    {
        return hash;
    }
    let parse = vlie_parser::queries::diet_cst(db, file);
    hash_declarations(&SyntaxNode::new_root(parse.green().clone()))
}

/// The declaration hash of `text` of the file at `path` read as `language`, parsed outside any
/// database, as [`file_declaration_hash`] gives it for a file holding the
/// text: for comparing a file's saved text with the buffer an editor holds.
pub fn declaration_hash_of_text(
    path: &str,
    text: &str,
    language: vlie_common::Language,
) -> DeclarationHash {
    use vlie_common::Language;
    if language != Language::Java && !language.is_kotlin() {
        return DeclarationHash(Xxh3::new().digest());
    }
    let parsed = vlie_parser::parse_text(path, text, language, vlie_parser::ParseMode::Diet);
    hash_declarations(&parsed.cst())
}

/// Hash the significant tokens under `root`, each body block replaced by a
/// marker.
fn hash_declarations(root: &SyntaxNode) -> DeclarationHash {
    let mut hasher = Xxh3::new();
    let mut walk = root.preorder_with_tokens();
    let mut pending = Vec::new();
    loop {
        let Some(event) = walk.next() else {
            let Some(previous) = pending.pop() else {
                break;
            };
            walk = previous;
            continue;
        };
        let rowan::WalkEvent::Enter(element) = event else {
            continue;
        };
        match element {
            rowan::NodeOrToken::Node(node) => {
                if is_body(&node) {
                    hasher.update(b"\0{}\0");
                    walk.skip_subtree();
                } else if let Some(fragment) =
                    vlie_parser::parser::expand_kotlin_declaration_stub(&node)
                {
                    walk.skip_subtree();
                    pending.push(walk);
                    walk = fragment.preorder_with_tokens();
                }
            }
            rowan::NodeOrToken::Token(token) => {
                if !token.kind().is_trivia() {
                    hasher.update(token.text().as_bytes());
                    hasher.update(b"\0");
                } else if token.kind() == SyntaxKind::DOC_COMMENT
                    && vlie_parser::doc_comment::has_deprecated_tag(token.text())
                {
                    // A Javadoc `@deprecated` tag deprecates the declaration
                    // it documents, which every caller sees.
                    hasher.update(b"\0@deprecated\0");
                }
            }
        }
    }
    DeclarationHash(hasher.digest())
}

/// Whether `node` is the block body of a method, constructor or
/// initializer, which no other file can see into.
fn is_body(node: &SyntaxNode) -> bool {
    if !matches!(
        node.kind(),
        SyntaxKind::BLOCK | SyntaxKind::BLOCK_STUB | SyntaxKind::KT_BLOCK
    ) {
        return false;
    }
    node.parent().is_some_and(|parent| {
        matches!(
            parent.kind(),
            SyntaxKind::METHOD_DECL
                | SyntaxKind::CONSTRUCTOR_DECL
                | SyntaxKind::INITIALIZER_BLOCK
                | SyntaxKind::KT_FUN_DECL
                | SyntaxKind::KT_INIT_BLOCK
                | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
        )
    })
}

/// The declaration hash as a per-file index in the workspace store.
pub struct DeclarationHashIndex;

impl PerFileIndex for DeclarationHashIndex {
    const TABLE: Table = Table::DeclarationHash;
    const FORMAT_VERSION: u32 = 4;
    type Value = DeclarationHash;

    fn current(db: &dyn Db, file: SourceFile) -> Arc<DeclarationHash> {
        Arc::new(file_declaration_hash(db, file))
    }
}

/// One module's declaration hash, joined from its files' hashes in order,
/// so an edit rejoins only its own module.
#[salsa::tracked(returns(clone))]
fn unit_declaration_hash<'db>(db: &'db dyn Db, unit: SymbolUnit<'db>) -> u64 {
    #[cfg(test)]
    tests::JOINED.with(|j| j.borrow_mut().push(unit.module(db).clone()));
    let mut hasher = Xxh3::new();
    for &file in unit_files(db, unit).iter() {
        let Some(source) = db.lookup_file(file) else {
            continue;
        };
        hasher.update(source.path(db).as_bytes());
        hasher.update(&file_declaration_hash(db, source).0.to_le_bytes());
        // What the file is compiled as decides its resolutions too.
        let compilation = db
            .file_compilations()
            .and_then(|c| c.compilation_of(db, file));
        let versions = vlie_salsa::resolve_target_versions(db, file);
        hasher.update(format!("{compilation:?}{versions:?}").as_bytes());
    }
    hasher.digest()
}

/// The workspace declaration fingerprint: every module's declaration hash,
/// with each file's compilation and language versions, the compilations'
/// classpaths and the module edges, and every classpath archive's content
/// hash. A resolution depends on nothing else a file doesn't hold itself,
/// so a value resolved under one fingerprint is current while the
/// fingerprint is unchanged.
#[salsa::tracked(returns(clone))]
pub fn workspace_declaration_fingerprint(db: &dyn Db) -> u64 {
    let mut hasher = Xxh3::new();
    for &unit in symbol_units(db).iter() {
        hasher.update(unit.module(db).as_bytes());
        hasher.update(&unit_declaration_hash(db, unit).to_le_bytes());
    }
    if let Some(compilations) = db.file_compilations() {
        hasher.update(format!("{:?}", compilations.compilations(db)).as_bytes());
    }
    if let Some(assignments) = db.module_assignments() {
        hasher.update(format!("{:?}", assignments.dependencies(db)).as_bytes());
    }
    if let Some(classpath) = db.classpath() {
        for jar in classpath.jars(db).iter() {
            hasher.update(&jar.hash);
        }
    }
    hasher.digest()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use smol_str::SmolStr;
    use vlie_salsa::TestDb;

    use super::*;

    thread_local! {
        pub(super) static JOINED: RefCell<Vec<SmolStr>> = const { RefCell::new(Vec::new()) };
    }

    #[test]
    fn a_body_edit_keeps_the_hash_and_a_signature_edit_changes_it() {
        let (mut db, file) = TestDb::single_java("class A { int f() { return 1; } }");
        let before = file_declaration_hash(db.db(), file);
        db.set_file_text(file, "class A {\n  int f() { return 2 + 3; }\n}");
        assert_eq!(file_declaration_hash(db.db(), file), before);
        db.set_file_text(file, "class A { long f() { return 1; } }");
        assert_ne!(file_declaration_hash(db.db(), file), before);
    }

    /// A Javadoc `@deprecated` tag deprecates the declaration it documents,
    /// so adding or removing one changes the hash, while editing any other
    /// comment text, or a tag inside a body, doesn't.
    #[test]
    fn a_javadoc_deprecation_is_a_declaration() {
        let plain = "class A {\n  /** Old. */\n  void m() { /** @deprecated */ int x; }\n}";
        let (mut db, file) = TestDb::single_java(plain);
        let before = file_declaration_hash(db.db(), file);
        db.set_file_text(
            file,
            "class A {\n  /** Older, reworded. */\n  void m() { /** @deprecated no */ int x; }\n}",
        );
        assert_eq!(file_declaration_hash(db.db(), file), before);
        db.set_file_text(
            file,
            "class A {\n  /** Old.\n   * @deprecated use n */\n  void m() { int x; }\n}",
        );
        let deprecated = file_declaration_hash(db.db(), file);
        assert_ne!(deprecated, before);
        db.set_file_text(file, plain);
        assert_eq!(file_declaration_hash(db.db(), file), before);
    }

    /// A Java file's diet tree, which skips its bodies, hashes as its full
    /// tree does, lambdas and anonymous classes in initializers included.
    #[test]
    fn a_java_diet_tree_hashes_as_its_full_tree() {
        let text = "class A {\n  static { init(); }\n  { count++; }\n  int count = 1;\n  \
                    Runnable r = () -> { run(); };\n  Object o = new Object() { int g() { return 1; } };\n  \
                    A() { this.count = 2; }\n  int f(int x) { return x + 1; }\n  \
                    enum E { X { void h() {} }; void h() {} }\n}\n";
        let (db, file) = TestDb::single_java(text);
        let full = vlie_parser::queries::full_cst(db.db(), file);
        let diet = vlie_parser::queries::diet_cst(db.db(), file);
        assert_eq!(
            hash_declarations(&SyntaxNode::new_root(full.green().clone())),
            hash_declarations(&SyntaxNode::new_root(diet.green().clone()))
        );
        assert_eq!(
            file_declaration_hash(db.db(), file),
            hash_declarations(&SyntaxNode::new_root(full.green().clone()))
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
        let full = vlie_parser::queries::full_cst(db.db(), file);
        let diet = vlie_parser::queries::diet_cst(db.db(), file);
        assert_eq!(
            hash_declarations(&full.cst()),
            hash_declarations(&diet.cst())
        );
        let hash = file_declaration_hash(db.db(), file);
        assert_eq!(hash, hash_declarations(&full.cst()));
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

    /// A Kotlin function whose type its expression body gives changes its
    /// declarations with the expression.
    #[test]
    fn a_kotlin_expression_body_is_a_declaration() {
        let (mut db, file) = TestDb::single_kotlin("fun f() = 1");
        let before = file_declaration_hash(db.db(), file);
        db.set_file_text(file, "fun f() = \"one\"");
        assert_ne!(file_declaration_hash(db.db(), file), before);
    }

    /// ADR-0452: a body edit leaves the file's hash equal, so it backdates
    /// and no module rejoins; a declaration edit rejoins only its own
    /// module and changes the fingerprint.
    #[test]
    fn an_edit_rejoins_only_its_module() {
        use std::collections::BTreeMap;
        let mut db = TestDb::new();
        let (a, a_id) = db.add_java("package a; class A { int f() { return 1; } }");
        let (_, b_id) = db.add_java("package b; class B {}");
        db.seal_workspace();
        let by_file = BTreeMap::from([(a_id, SmolStr::new(":a")), (b_id, SmolStr::new(":b"))]);
        let assignments = vlie_salsa::ModuleAssignments::new(db.db(), by_file, BTreeMap::new());
        db.db_mut().set_module_assignments(assignments);

        let before = workspace_declaration_fingerprint(db.db());
        JOINED.with(|j| j.borrow_mut().clear());
        db.set_file_text(a, "package a; class A { int f() { return 2; } }");
        assert_eq!(workspace_declaration_fingerprint(db.db()), before);
        JOINED.with(|j| assert!(j.borrow().is_empty(), "joined {:?}", j.borrow()));

        db.set_file_text(a, "package a; class A { int g() { return 2; } }");
        assert_ne!(workspace_declaration_fingerprint(db.db()), before);
        JOINED.with(|j| assert_eq!(*j.borrow(), [SmolStr::new(":a")]));
    }
}
