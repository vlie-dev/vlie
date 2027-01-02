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
use vlie_item_tree::persist::PerFileIndex;
use vlie_item_tree::{SymbolUnit, symbol_units, unit_files};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, ModulePlacement, SourceFile};
use vlie_source_index::{DeclarationPart, walk_declarations};
use vlie_store::Table;
use vlie_syntax_kind::SyntaxKind;
use xxhash_rust::xxh3::Xxh3;

use crate::portable::portable;

pub mod each;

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
        vlie_item_tree::persist::with_archived::<DeclarationHashIndex, _>(db, file, |hash| {
            DeclarationHash(hash.0.to_native())
        })
    {
        return hash;
    }
    let parse = vlie_parse_queries::queries::diet_cst(db, file);
    DeclarationHash::of_tree(&SyntaxNode::new_root(parse.green().clone()))
}

/// The hash of each declaration of `file`, by its simple name, by the token
/// rule of [`file_declaration_hash`], and last the hash of what belongs to no
/// declaration, under the name [`each::FILE_SCOPE`]. The list changes exactly when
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
///
/// Each type has the hash of its header alone as well. The dependent search
/// reads both.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn declaration_hashes(db: &dyn Db, file: SourceFile) -> each::HashedDeclarations {
    let root = vlie_parse_queries::queries::diet_cst(db, file).cst();
    let tree = vlie_item_tree::queries::item_tree(db, file);
    each::hash_each_with_headers(&root, tree, file.language(db))
}

/// Keep at most `cap` files' [`declaration_hashes`].
pub(super) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    declaration_hashes::set_lru_capacity(db, cap);
}

/// The declaration hash of `text` of the file at `path` read as `language`,
/// parsed outside any database, as [`file_declaration_hash`] gives it for a
/// file holding the text: for comparing a file's saved text with the buffer
/// an editor holds.
pub fn declaration_hash_of_text(
    path: &str,
    text: &str,
    language: vlie_core::Language,
) -> DeclarationHash {
    use vlie_core::Language;
    if language != Language::Java && !language.is_kotlin() {
        return DeclarationHash(Xxh3::new().digest());
    }
    let parsed =
        vlie_parse_queries::parse_text(path, text, language, vlie_parse_queries::ParseMode::Diet);
    DeclarationHash::of_tree(&parsed.cst())
}

/// What stands for a block body in a hash.
const BODY_MARKER: &[u8] = b"\0{}\0";

/// What stands for a doc comment with a `@deprecated` tag in a hash. The tag
/// deprecates the declaration it documents, which every caller sees.
const DEPRECATED_MARKER: &[u8] = b"\0@deprecated\0";

/// What `part` adds to a declaration hash, in up to two pieces, or `None`
/// for trivia and the bounds of a node.
fn hashed<'t>(part: &DeclarationPart<'t>) -> Option<[&'t [u8]; 2]> {
    match part {
        DeclarationPart::Enter(_) | DeclarationPart::Leave(_) => None,
        DeclarationPart::Body => Some([BODY_MARKER, b""]),
        DeclarationPart::Token(token) if !token.kind().is_trivia() => {
            Some([token.text().as_bytes(), b"\0"])
        }
        DeclarationPart::Token(token) => (token.kind() == SyntaxKind::DOC_COMMENT
            && vlie_parse_queries::doc_comment::has_deprecated_tag(token.text()))
        .then_some([DEPRECATED_MARKER, b""]),
    }
}

/// Hash the significant tokens under `root`, each body block replaced by a
/// marker.
impl DeclarationHash {
    /// Hash the significant declaration tokens of either a full or diet syntax tree.
    pub fn of_tree(root: &SyntaxNode) -> Self {
        let mut hasher = Xxh3::new();
        walk_declarations(
            root,
            |_| false,
            |part| {
                for piece in hashed(&part).into_iter().flatten() {
                    hasher.update(piece);
                }
            },
        );
        Self(hasher.digest())
    }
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
    #[cfg(feature = "test-utils")]
    join_probe::JOINED.with(|j| j.borrow_mut().push(unit.module(db).clone()));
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
pub(super) fn hash_compiled_declarations(db: &dyn Db, file: SourceFile, hasher: &mut Xxh3) {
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
/// its own declarations: the compilations and their classpaths, test
/// compilation membership, the build modules' edges, names and generated
/// roots, Java module placements, each archive's content hash and
/// declaration view, and the extensions and configuration that add
/// members to a declaration. A path counts from its workspace root.
#[salsa::tracked(returns(clone))]
pub fn environment_fingerprint(db: &dyn Db) -> u64 {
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
        add(&compilations
            .tests(db)
            .iter()
            .map(|id| portable.id(id))
            .collect::<BTreeSet<_>>());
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
    if let Some(placements) = db.module_placements() {
        // A patch placement can change the readability of every source in
        // its compilation, even one that never spells the patched file.
        // Keep physical paths and compilation views rather than local VFS ids.
        let mut placements: Vec<_> = placements
            .by_file(db)
            .iter()
            .map(|(&file, placement)| {
                let path = db
                    .lookup_file(file)
                    .map(|file| portable.name(file.path(db)));
                let compilation = db
                    .file_compilations()
                    .and_then(|table| table.compilation_of(db, file))
                    .map(|id| portable.id(&id));
                let module = db
                    .module_assignments()
                    .and_then(|table| table.module_of(db, file))
                    .map(|module| portable.name(&module));
                let (name, root) = match placement {
                    ModulePlacement::SourcePath { name, root } => (name, Some(portable.name(root))),
                    ModulePlacement::Patch { name } => (name, None),
                };
                (path, compilation, module, name, root)
            })
            .collect();
        placements.sort_unstable();
        add(&placements);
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
            add(&(
                portable.path(&jar.path),
                jar.hash,
                vlie_library_index::queries::observed_archive_identity(db, jar.jar_id(db)),
                jar.release,
                jar.jdk_platform,
                &jar.source_set,
            ));
        }
    }
    hasher.digest()
}

#[cfg(feature = "test-utils")]
pub mod join_probe {
    //! Records the modules whose declaration hashes are joined on this thread.
    use smol_str::SmolStr;
    use std::cell::RefCell;
    thread_local! { pub(super) static JOINED: RefCell<Vec<SmolStr>> = const { RefCell::new(Vec::new()) }; }
    /// Return the accumulated module names and clear the record.
    pub fn take() -> Vec<SmolStr> {
        JOINED.with(|joined| std::mem::take(&mut *joined.borrow_mut()))
    }
}
