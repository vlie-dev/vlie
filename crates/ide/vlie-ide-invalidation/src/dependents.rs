// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The dependent search: the workspace files whose diagnostics a set of
//! changed files can alter (REQ-0734).
//!
//! The search compares the declarations of each changed file before and after
//! the change, collects every name that another file can spell a changed
//! declaration by, widens those names through the workspace, and asks the
//! word filter for the files that spell one. The name matches are
//! conservative, so the search can name a file too many.

use std::fmt;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_core::{FileId, Language};
use vlie_item_tree::{ItemTree, Name};
use vlie_salsa::{Db, SourceFile};

pub use crate::declarations::each::ImplicitUse;
use crate::declarations::each::{Declared, SpellingContext, declared, hash_each_with_headers};
use crate::declarations::{DeclarationHash, declaration_hashes};

mod widening;

/// One file of a change set, with its text on both sides of the change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedFile {
    /// The file's path, spelled as [`SourceFile::path`] spells it. A renamed
    /// file is two changes, a deletion and an addition.
    pub path: SmolStr,
    /// The text before the change, or `None` for an added file.
    pub before: Option<Arc<str>>,
    /// The text after the change, or `None` for a deleted file. It need not
    /// be the text the database holds.
    pub after: Option<Arc<str>>,
}

/// Why the word filter can't bound the files a change reaches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WholeWorkspaceReason {
    /// A changed declaration is reached through syntax that doesn't spell it.
    ImplicitUse {
        /// The changed file that declares it.
        path: SmolStr,
        /// The declaration's simple name.
        name: SmolStr,
        /// The syntax that reaches it.
        by: ImplicitUse,
    },
    /// Every file can resolve against the changed file without spelling a
    /// name: it describes a package or a module, or is in a package the
    /// languages themselves refer to.
    ImplicitFile {
        /// The changed file.
        path: SmolStr,
    },
    /// A removed Kotlin file has internal member spellings whose owning
    /// compilation is no longer available.
    UnknownKotlinModule {
        /// The removed file.
        path: SmolStr,
    },
}

impl fmt::Display for WholeWorkspaceReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WholeWorkspaceReason::ImplicitUse { path, name, by } => {
                let by = match by {
                    ImplicitUse::KotlinOperator => "a Kotlin operator",
                    ImplicitUse::EnhancedFor => "a Java enhanced for statement",
                    ImplicitUse::TryWithResources => "a Java try-with-resources statement",
                };
                write!(f, "{by} can call `{name}`, which changed in {path}")
            }
            WholeWorkspaceReason::ImplicitFile { path } => {
                write!(f, "other files depend on {path} without naming it")
            }
            WholeWorkspaceReason::UnknownKotlinModule { path } => {
                write!(
                    f,
                    "the Kotlin module name of removed file {path} is unknown"
                )
            }
        }
    }
}

/// The files a change set reaches.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dependents {
    /// The workspace files reached by changed declarations, in workspace order,
    /// without the changed files themselves.
    pub files: Vec<FileId>,
    /// Why [`Self::files`] can miss a dependent, so that the caller has to
    /// take the whole workspace. `None` when it can't.
    pub whole_workspace_reason: Option<WholeWorkspaceReason>,
}

/// The workspace files whose diagnostics `changes` can alter through
/// declaration names or subtype relationships, including anonymous subtypes.
/// A change to block bodies alone has none.
///
/// The before texts, and each after text the database doesn't hold, are
/// parsed outside the database.
pub fn dependent_files(db: &dyn Db, changes: &[ChangedFile]) -> Dependents {
    let workspace: Vec<(FileId, SourceFile)> = db
        .workspace()
        .iter()
        .flat_map(|workspace| workspace.files(db).iter())
        .filter_map(|&id| Some((id, db.lookup_file(id)?)))
        .collect();
    let changed_paths: FxHashSet<&str> = changes.iter().map(|c| c.path.as_str()).collect();
    let mut held: FxHashMap<&str, SourceFile> = FxHashMap::default();
    for &(_, file) in &workspace {
        if let Some(&path) = changed_paths.get(file.path(db).as_str()) {
            held.entry(path).or_insert(file);
        }
    }

    let mut seeds = Seeds::default();
    for change in changes {
        db.unwind_if_revision_cancelled();
        seeds.add_change(db, change, held.get(change.path.as_str()).copied());
    }
    let subtype_files = widening::widen(db, &workspace, &mut seeds);
    let mut names: Vec<SmolStr> = seeds.names.into_iter().collect();
    names.sort_unstable();
    let files = workspace
        .into_iter()
        .filter(|(id, file)| {
            db.unwind_if_revision_cancelled();
            !changed_paths.contains(file.path(db).as_str())
                && (subtype_files.contains(id)
                    || (!names.is_empty()
                        && vlie_source_index::word_filter::may_spell(db, *file, &names)))
        })
        .map(|(id, _)| id)
        .collect();
    Dependents {
        files,
        whole_workspace_reason: seeds.reason,
    }
}

/// A file's declarations on one side of a change.
struct Version {
    tree: Arc<ItemTree>,
    /// The hash of each of the tree's [`declared`], in order.
    hashes: Arc<[(Name, DeclarationHash)]>,
    /// The header hash of each type or type alias in [`declared`], in order.
    headers: Arc<[Option<DeclarationHash>]>,
}

impl Version {
    /// The declarations of `text`, parsed outside the database.
    fn detached(path: &str, text: &str, language: Language) -> Self {
        let mode = vlie_parse_queries::ParseMode::Diet;
        let root = vlie_parse_queries::parse_text(path, text, language, mode).cst();
        let tree = vlie_item_tree::item_tree_of_text(path, &root, language);
        let hashed = hash_each_with_headers(&root, &tree, language);
        Version {
            hashes: hashed.hashes,
            headers: hashed.headers,
            tree: Arc::new(tree),
        }
    }

    /// The declarations of `text`, from the database when `held` has it.
    fn of(
        db: &dyn Db,
        path: &str,
        text: &str,
        language: Language,
        held: Option<SourceFile>,
    ) -> Self {
        match held {
            Some(file) if file.language(db) == language && **file.content(db) == *text => {
                let hashed = declaration_hashes(db, file);
                Version {
                    tree: Arc::clone(vlie_item_tree::queries::item_tree(db, file)),
                    hashes: hashed.hashes,
                    headers: hashed.headers,
                }
            }
            _ => Self::detached(path, text, language),
        }
    }
}

/// The JVM class name of a Kotlin source file, when it has a facade.
fn facade_name(tree: &ItemTree, language: Language, path: &str) -> Option<SmolStr> {
    if language != Language::Kotlin {
        return None;
    }
    let file_name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    vlie_item_tree::jvm_names::facade_class(tree, file_name).map(|facade| facade.name)
}

/// The normalized module name of a held Kotlin file's compilation.
fn module_name(db: &dyn Db, file: SourceFile) -> Option<SmolStr> {
    if !file.language(db).is_kotlin() {
        return None;
    }
    vlie_declarations_kotlin::jvm_projection::jvm_projection(db, file)
        .module_name
        .clone()
}

/// What the changed declarations of a change set are reached by.
#[derive(Default)]
struct Seeds {
    names: FxHashSet<SmolStr>,
    /// Names that can denote an interface on either side of the change.
    interfaces: FxHashSet<SmolStr>,
    /// Names of types whose headers changed (appeared, disappeared, or
    /// changed modifiers, type parameters, or supertypes), plus their
    /// subtypes and aliases.
    type_headers: FxHashSet<SmolStr>,
    /// Candidate sealed supertype names whose direct subtypes must be
    /// added to `names`.
    sealed_supertypes: FxHashSet<SmolStr>,
    /// The first reason found among changed declarations, then widened ones.
    reason: Option<WholeWorkspaceReason>,
}

impl Seeds {
    fn add_change(&mut self, db: &dyn Db, change: &ChangedFile, held: Option<SourceFile>) {
        let path = change.path.as_str();
        let extension = path.rsplit_once('.').map_or("", |(_, extension)| extension);
        let language = Language::from_extension(extension);
        if change.before == change.after || (language != Language::Java && !language.is_kotlin()) {
            return;
        }
        let before = change
            .before
            .as_deref()
            .map(|text| Version::detached(path, text, language));
        let after = change
            .after
            .as_deref()
            .map(|text| Version::of(db, path, text, language, held));
        // How many more times the before side holds a hash than the after
        // side, so moving a declaration changes nothing.
        let mut balance: FxHashMap<(&str, DeclarationHash), i32> = FxHashMap::default();
        let mut header_balance: FxHashMap<(&str, DeclarationHash), i32> = FxHashMap::default();
        for (version, step) in [(&before, 1), (&after, -1)] {
            for (name, hash) in version.iter().flat_map(|v| v.hashes.iter()) {
                *balance.entry((name.as_str(), *hash)).or_default() += step;
            }
            for ((name, _), header) in version
                .iter()
                .flat_map(|v| v.hashes.iter().zip(v.headers.iter()))
            {
                if let Some(header) = header {
                    *header_balance.entry((name.as_str(), *header)).or_default() += step;
                }
            }
        }
        balance.retain(|_, count| *count != 0);
        header_balance.retain(|_, count| *count != 0);
        if balance.is_empty() && header_balance.is_empty() {
            return;
        }
        let module = held.and_then(|file| module_name(db, file));
        for version in [&before, &after].into_iter().flatten() {
            if vlie_source_index::subtype_edges::is_implicit(&version.tree, path) {
                self.reason
                    .get_or_insert_with(|| WholeWorkspaceReason::ImplicitFile {
                        path: change.path.clone(),
                    });
            }
            let facade = facade_name(&version.tree, language, path);
            let context = SpellingContext {
                language,
                facade: facade.as_ref(),
                module: module.as_deref(),
            };
            let aliases = widening::import_aliases(&version.tree);
            let mut enums = FxHashSet::default();
            for (declaration, ((name, hash), header)) in declared(&version.tree)
                .iter()
                .zip(version.hashes.iter().zip(version.headers.iter()))
            {
                if balance.contains_key(&(name.as_str(), *hash)) {
                    if held.is_none()
                        && change.after.is_none()
                        && language.is_kotlin()
                        && declaration.may_have_module_suffix()
                    {
                        self.reason.get_or_insert_with(|| {
                            WholeWorkspaceReason::UnknownKotlinModule {
                                path: change.path.clone(),
                            }
                        });
                    }
                    if declaration.constant_of().is_none_or(|id| enums.insert(id)) {
                        self.add_declaration(&change.path, declaration, &context);
                    }
                }
                if let Some(header) = header
                    && header_balance.contains_key(&(name.as_str(), *header))
                {
                    if !declaration.name.as_str().is_empty() {
                        self.type_headers.insert(declaration.name.as_str().into());
                    }
                    widening::add_supertype_names(
                        declaration.supertype_refs(),
                        &aliases,
                        &mut self.sealed_supertypes,
                    );
                }
            }
        }
    }

    fn add_declaration(
        &mut self,
        path: &SmolStr,
        declaration: &Declared<'_>,
        context: &SpellingContext<'_>,
    ) {
        // A declaration recovered without a name has nothing to spell.
        if declaration.may_be_interface() && !declaration.name.as_str().is_empty() {
            self.interfaces.insert(declaration.name.as_str().into());
        }
        let spellings = declaration.spellings(context);
        self.names
            .extend(spellings.into_iter().filter(|name| !name.is_empty()));
        if self.reason.is_none()
            && let Some(by) = declaration.implicit_use(context.language)
        {
            self.reason = Some(WholeWorkspaceReason::ImplicitUse {
                path: path.clone(),
                name: declaration.name.as_str().into(),
                by,
            });
        }
    }
}
