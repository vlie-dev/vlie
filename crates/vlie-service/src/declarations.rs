// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The declaration hash and the workspace declaration fingerprint
//! (ADR-0452).
//!
//! A file's declaration hash changes when anything another file can resolve
//! against changes, and stays when only a method, constructor or initializer
//! body does. The workspace declaration fingerprint joins every module's
//! hashes with the fingerprint of what the files are compiled with. It
//! stamps a stored usage list whose dependencies the declaration graph can't
//! bound.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use vlie_common::SyntaxKind;
use vlie_def::persist::PerFileIndex;
use vlie_def::{Name, SymbolUnit, symbol_units, unit_files};
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile};
use vlie_store::Table;
use xxhash_rust::xxh3::Xxh3;

use crate::portable::portable;

pub(crate) mod each;

pub use each::FILE_SCOPE;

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

/// The hash of each declaration of `file`, by its simple name, by the token
/// rule of [`file_declaration_hash`], and last the hash of what belongs to no
/// declaration, under the name [`FILE_SCOPE`]. The list changes exactly when
/// the file's hash does.
///
/// - A type's hash covers its members' declarations, because an implementor
///   spells the interface and not the abstract method it gained.
/// - A member's covers the header of each type around it, because a
///   narrower access or an annotation on the type changes the member too.
/// - A name hashes with the named import that binds it. The package, the
///   other imports and the file annotations count for every declaration.
///
/// A constructor has the name of its class, and an unnamed companion object
/// `Companion`. A declaration recovered without a name has an empty one.
/// The per-declaration hashes and per-type header hashes of `file`, cached in
/// a bounded LRU memo for the dependent search.
#[salsa::tracked(lru = 128, returns(clone))]
pub(crate) fn declaration_hashes_with_headers(
    db: &dyn Db,
    file: SourceFile,
) -> each::HashedDeclarations {
    let root = vlie_parser::queries::diet_cst(db, file).cst();
    let tree = vlie_def::queries::item_tree(db, file);
    each::hash_each_with_headers(&root, tree, file.language(db))
}

#[salsa::tracked(lru = 128, returns(clone))]
pub fn declaration_hashes(db: &dyn Db, file: SourceFile) -> Arc<[(Name, DeclarationHash)]> {
    declaration_hashes_with_headers(db, file).hashes
}

/// Keep at most `cap` files' [`declaration_hashes`] and header hashes.
pub(crate) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    declaration_hashes::set_lru_capacity(db, cap);
    declaration_hashes_with_headers::set_lru_capacity(db, cap);
}

/// Visit the kind and text of each token of `file`'s declarations, out of
/// the ones [`file_declaration_hash`] hashes, so files of equal hash refer to
/// the same names. The package directive, the imports and the name each
/// declaration gives itself refer to nothing and are left out. A local of a
/// Kotlin expression that declares no function or class isn't told from a use,
/// so its name is visited too.
pub(crate) fn for_each_declaration_token(
    db: &dyn Db,
    file: SourceFile,
    mut visit: impl FnMut(SyntaxKind, &str),
) {
    let parse = vlie_parser::queries::diet_cst(db, file);
    let refers_to_nothing = |kind| {
        matches!(
            kind,
            SyntaxKind::PACKAGE_DECL
                | SyntaxKind::KT_PACKAGE_DIRECTIVE
                | SyntaxKind::IMPORT_DECL
                | SyntaxKind::KT_IMPORT_DIRECTIVE
                | SyntaxKind::NAME
                | SyntaxKind::KT_NAME
        )
    };
    let root = SyntaxNode::new_root(parse.green().clone());
    walk_declarations(&root, refers_to_nothing, |part| {
        if let DeclarationPart::Token(token) = part
            && !token.kind().is_trivia()
        {
            visit(token.kind(), token.text());
        }
    });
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

/// A part of a file's declarations.
enum DeclarationPart<'t> {
    /// The start of a node outside every body, or of an expanded stub's
    /// fragment.
    Enter(&'t SyntaxNode),
    /// The end of a node, one [`DeclarationPart::Enter`] didn't announce
    /// included.
    Leave(&'t SyntaxNode),
    /// A block body, in place of all it holds.
    Body,
    /// A token outside every body, trivia included.
    Token(&'t SyntaxToken),
}

/// What stands for a block body in a hash.
const BODY_MARKER: &[u8] = b"\0{}\0";

/// What stands for a doc comment with a `@deprecated` tag in a hash. The tag
/// deprecates the declaration it documents, which every caller sees.
const DEPRECATED_MARKER: &[u8] = b"\0@deprecated\0";

impl DeclarationPart<'_> {
    /// What the part adds to a declaration hash, in up to two pieces, or
    /// `None` for trivia and the bounds of a node.
    fn hashed(&self) -> Option<[&[u8]; 2]> {
        match self {
            DeclarationPart::Enter(_) | DeclarationPart::Leave(_) => None,
            DeclarationPart::Body => Some([BODY_MARKER, b""]),
            DeclarationPart::Token(token) if !token.kind().is_trivia() => {
                Some([token.text().as_bytes(), b"\0"])
            }
            DeclarationPart::Token(token) => (token.kind() == SyntaxKind::DOC_COMMENT
                && vlie_parser::doc_comment::has_deprecated_tag(token.text()))
            .then_some([DEPRECATED_MARKER, b""]),
        }
    }
}

/// Visit the declarations under `root`, the root of a diet tree, in source
/// order, without the nodes of a kind `left_out` accepts. A Kotlin stub that
/// can hold declarations is parsed on its own, so the bodies inside it are
/// told from the rest.
fn walk_declarations(
    root: &SyntaxNode,
    left_out: impl Fn(SyntaxKind) -> bool,
    mut visit: impl FnMut(DeclarationPart<'_>),
) {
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
        let element = match event {
            rowan::WalkEvent::Enter(element) => element,
            rowan::WalkEvent::Leave(element) => {
                if let rowan::NodeOrToken::Node(node) = &element {
                    visit(DeclarationPart::Leave(node));
                }
                continue;
            }
        };
        match element {
            rowan::NodeOrToken::Node(node) => {
                if left_out(node.kind()) {
                    walk.skip_subtree();
                } else if is_body(&node) {
                    visit(DeclarationPart::Body);
                    walk.skip_subtree();
                } else if let Some(fragment) =
                    vlie_parser::parser::expand_kotlin_declaration_stub(&node)
                {
                    walk.skip_subtree();
                    pending.push(walk);
                    walk = fragment.preorder_with_tokens();
                } else {
                    visit(DeclarationPart::Enter(&node));
                }
            }
            rowan::NodeOrToken::Token(token) => visit(DeclarationPart::Token(&token)),
        }
    }
}

/// Hash the significant tokens under `root`, each body block replaced by a
/// marker.
fn hash_declarations(root: &SyntaxNode) -> DeclarationHash {
    let mut hasher = Xxh3::new();
    walk_declarations(
        root,
        |_| false,
        |part| {
            for piece in part.hashed().into_iter().flatten() {
                hasher.update(piece);
            }
        },
    );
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
        hash_compiled_declarations(db, source, &mut hasher);
    }
    hasher.digest()
}

/// Add to `hasher` what another file resolves against in `file`: its path
/// below the workspace root, its declarations, and its build module, compilation and language
/// versions, which decide what its declarations resolve to and which files
/// see them.
pub(crate) fn hash_compiled_declarations(db: &dyn Db, file: SourceFile, hasher: &mut Xxh3) {
    let id = file.file_id(db);
    let portable = portable(db);
    hasher.update(portable.text(file.path(db)).as_bytes());
    hasher.update(&file_declaration_hash(db, file).0.to_le_bytes());
    let compilation = db
        .file_compilations()
        .and_then(|c| c.compilation_of(db, id))
        .map(|compilation| portable.id(&compilation));
    let module = db
        .module_assignments()
        .and_then(|assignments| assignments.module_of(db, id))
        .map(|module| portable.name(&module));
    let versions = vlie_salsa::resolve_target_versions(db, id);
    hasher.update(format!("{module:?}{compilation:?}{versions:?}").as_bytes());
}

/// The workspace declaration fingerprint: every module's declaration hash
/// with the fingerprint of what they are compiled with. A resolution depends
/// on nothing else a file doesn't hold itself, so a value resolved under one
/// fingerprint is current while the fingerprint is unchanged.
#[salsa::tracked(returns(clone))]
pub fn workspace_declaration_fingerprint(db: &dyn Db) -> u64 {
    let mut hasher = Xxh3::new();
    for &unit in symbol_units(db).iter() {
        hasher.update(portable(db).text(unit.module(db)).as_bytes());
        hasher.update(&unit_declaration_hash(db, unit).to_le_bytes());
    }
    hasher.update(&environment_fingerprint(db).to_le_bytes());
    hasher.digest()
}

/// The fingerprint of what the whole workspace is compiled with, apart from
/// its own declarations: the compilations and their classpaths, the build
/// modules' edges, names and generated roots, every classpath archive's
/// content hash, and the extensions with their configuration, which add
/// members to a declaration. A path in it counts from its workspace root.
#[salsa::tracked(returns(clone))]
pub(crate) fn environment_fingerprint(db: &dyn Db) -> u64 {
    let mut hasher = Xxh3::new();
    let portable = portable(db);
    let mut add = |value: &dyn std::fmt::Debug| hasher.update(format!("{value:?}").as_bytes());
    if let Some(compilations) = db.file_compilations() {
        let by_id = compilations.compilations(db).iter();
        add(&by_id
            .map(|(id, compilation)| (portable.id(id), portable.compilation(compilation)))
            .collect::<BTreeMap<_, _>>());
        let releases = compilations.jar_releases(db).iter();
        add(&releases
            .map(|(id, release)| (portable.id(id), *release))
            .collect::<BTreeMap<_, _>>());
    }
    if let Some(assignments) = db.module_assignments() {
        let dependencies = assignments.dependencies(db).iter();
        // The order of a module's edges decides which declaration it sees.
        add(&dependencies
            .map(|(module, edges)| (portable.name(module), portable.names::<Vec<_>>(edges)))
            .collect::<BTreeMap<_, _>>());
        let declared = assignments.declared_modules(db).iter();
        add(&declared
            .map(|(module, name)| (portable.name(module), name.clone()))
            .collect::<BTreeMap<_, _>>());
        add(&portable.names::<BTreeSet<_>>(assignments.generated_roots(db)));
    }
    add(db.active_extensions());
    if let Some(files) = db.extension_config_files() {
        add(&portable.name(files.root(db)));
        for files in [files.files(db), files.imported(db)] {
            let files = files.iter().map(|file| portable.config_file(file));
            add(&files.collect::<Vec<_>>());
        }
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
    use vlie_starlark::{ExtensionOrigin, ExtensionSource, StarlarkHost};

    use super::*;

    thread_local! {
        pub(super) static JOINED: RefCell<Vec<SmolStr>> = const { RefCell::new(Vec::new()) };
    }

    /// The fingerprint of a workspace of one file at `root`, whose module is
    /// named by its directory, as one found by convention is.
    fn fingerprint_at(root: &str, text: &str) -> u64 {
        use salsa::Setter as _;
        let mut fixture = TestDb::new();
        let path = format!("{root}/app/src/A.java");
        let (_, file) = fixture.add_file_at(&path, text, vlie_salsa::Language::Java);
        fixture.seal_workspace();
        let db = fixture.db_mut();
        let module = SmolStr::new(format!("{root}/app").as_str());
        let assignments = vlie_salsa::ModuleAssignments::new(
            db,
            [(file, module.clone())].into(),
            [(module, vec![SmolStr::new(format!("{root}/lib").as_str())])].into(),
        );
        assignments
            .set_workspace_roots(db)
            .to([SmolStr::new(root)].into());
        db.set_module_assignments(assignments);
        workspace_declaration_fingerprint(db)
    }

    /// REQ-6223: two worktrees with one content have one fingerprint, so a
    /// list stored by either is current in the other.
    #[test]
    fn the_fingerprint_does_not_depend_on_where_the_worktree_is() {
        let text = "package p; class A {}";
        let main = fingerprint_at("/w/main", text);
        assert_eq!(main, fingerprint_at("/w/sibling-worktree", text));
        assert_ne!(main, fingerprint_at("/w/main", "package p; class B {}"));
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

    fn test_host(comment: &str) -> Arc<StarlarkHost> {
        let manifest = r#"
[extension]
id = "test"
version = "0.1.0"
api = ">=1.0, <2.0"
kinds = ["plugin"]

[plugin]
entry = "test.star"

[enable]
processor = "p.ManifestType"
"#;
        let entry = format!(
            "# {comment}\nPLUGIN = plugin(annotations = [\"p.Gen\"], members = lambda cls: [])"
        );
        Arc::new(
            StarlarkHost::from_sources(&[ExtensionSource {
                origin: ExtensionOrigin::Bundled,
                manifest: manifest.into(),
                entry: entry.into(),
            }])
            .unwrap(),
        )
    }

    /// Loading, changing, enabling or disabling an extension makes usages
    /// resolved against the previous declarations stale.
    #[test]
    fn an_extension_changes_the_fingerprint() {
        let (mut db, _) = TestDb::single_java("class A {}");
        let before = workspace_declaration_fingerprint(db.db());
        let mut switch = |comment: &str, enabled: &[&str], disabled: &[&str]| {
            let enable = enabled.iter().copied().map(SmolStr::new).collect();
            let disable = disabled.iter().copied().map(SmolStr::new).collect();
            db.db_mut()
                .set_extension_host(test_host(comment), enable, disable);
            workspace_declaration_fingerprint(db.db())
        };
        let off = switch("one", &[], &[]);
        assert_ne!(off, before);
        let on = switch("one", &["test"], &[]);
        assert_ne!(on, off);
        assert_eq!(switch("one", &["test"], &[]), on);
        assert_ne!(switch("two", &["test"], &[]), on);
        assert_ne!(switch("one", &["test"], &["test"]), on);
        assert_eq!(switch("one", &[], &[]), off);
    }

    /// Extension sources and configuration can name types without the user
    /// spelling them, so their declaration changes reach every usage stamp.
    #[test]
    fn extension_named_declarations_are_implicit_dependencies() {
        let mut db = TestDb::new();
        let (reader, _) = db.add_java("package reader; class Reader {}");
        let names = ["ManifestType", "ScriptType", "ConfigType", "ImportedType"];
        let named: Vec<_> = names
            .iter()
            .map(|name| db.add_java(&format!("package p; class {name} {{}}")).0)
            .collect();
        let (unrelated, _) = db.add_java("package p; class Unrelated {}");
        db.seal_workspace();
        db.db_mut().set_extension_host(
            test_host("p.ScriptType.member"),
            Default::default(),
            Default::default(),
        );
        let config_file = |name: &str, text: &str| vlie_salsa::ExtensionConfigFile {
            dir: "".into(),
            name: name.into(),
            text: Arc::from(text),
            imports: Box::default(),
        };
        let config = vlie_salsa::ExtensionConfigFiles::new(
            db.db(),
            "".into(),
            Arc::from([config_file("test.config", "p.ConfigType")]),
            Arc::from([config_file("imported.config", "p.ImportedType")]),
        );
        db.db_mut().set_extension_config_files(config);
        let fingerprint = |db: &TestDb| crate::dependencies::closure_fingerprint(db.db(), reader);
        let mut before = fingerprint(&db);
        for (file, name) in named.into_iter().zip(names) {
            db.set_file_text(file, &format!("package p; class {name} {{ int field; }}"));
            let after = fingerprint(&db);
            assert_ne!(after, before, "{name}");
            before = after;
        }
        db.set_file_text(unrelated, "package p; class Unrelated { int field; }");
        assert_eq!(fingerprint(&db), before);
    }
}
