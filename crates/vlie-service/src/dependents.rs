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
use vlie_common::{FileId, Language};
use vlie_def::{ItemTree, Name};
use vlie_salsa::{Db, SourceFile};

pub use crate::declarations::each::ImplicitUse;
use crate::declarations::each::{Declared, declared, hash_each_with_headers};
use crate::declarations::{DeclarationHash, declaration_hashes_with_headers};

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
            !changed_paths.contains(file.path(db).as_str())
                && (subtype_files.contains(id)
                    || (!names.is_empty() && crate::may_spell(db, *file, &names)))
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
        let mode = vlie_parser::ParseMode::Diet;
        let root = vlie_parser::parse_text(path, text, language, mode).cst();
        let tree = vlie_def::item_tree_of_text(path, &root, language);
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
                let hashed = declaration_hashes_with_headers(db, file);
                Version {
                    tree: Arc::clone(vlie_def::queries::item_tree(db, file)),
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
    vlie_def::jvm_names::facade_class(tree, file_name).map(|facade| facade.name)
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
        for version in [&before, &after].into_iter().flatten() {
            if vlie_resolve::subtype_edges::is_implicit(&version.tree, path) {
                self.reason
                    .get_or_insert_with(|| WholeWorkspaceReason::ImplicitFile {
                        path: change.path.clone(),
                    });
            }
            let facade = facade_name(&version.tree, language, path);
            let aliases = widening::import_aliases(&version.tree);
            for (declaration, ((name, hash), header)) in declared(&version.tree)
                .iter()
                .zip(version.hashes.iter().zip(version.headers.iter()))
            {
                if balance.contains_key(&(name.as_str(), *hash)) {
                    self.add_declaration(&change.path, declaration, language, facade.as_ref());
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
        language: Language,
        facade: Option<&SmolStr>,
    ) {
        // A declaration recovered without a name has nothing to spell.
        if declaration.may_be_interface() && !declaration.name.as_str().is_empty() {
            self.interfaces.insert(declaration.name.as_str().into());
        }
        let spellings = declaration.spellings(language, facade);
        self.names
            .extend(spellings.into_iter().filter(|name| !name.is_empty()));
        if self.reason.is_none()
            && let Some(by) = declaration.implicit_use(language)
        {
            self.reason = Some(WholeWorkspaceReason::ImplicitUse {
                path: path.clone(),
                name: declaration.name.as_str().into(),
                by,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    mod widening;

    /// A workspace of `files` after `changes`, each a path with its before
    /// and after text, and the paths and the reason the search answers.
    fn search(
        changes: &[(&str, Option<&str>, Option<&str>)],
        files: &[(&str, &str)],
    ) -> (Vec<String>, Option<WholeWorkspaceReason>) {
        let mut db = TestDb::new();
        let after = changes
            .iter()
            .filter_map(|&(path, _, after)| Some((path, after?)));
        for (path, text) in after.chain(files.iter().copied()) {
            let extension = path.rsplit_once('.').unwrap().1;
            db.add_file_at(path, text, Language::from_extension(extension));
        }
        db.seal_workspace();
        let changes: Vec<ChangedFile> = changes
            .iter()
            .map(|&(path, before, after)| ChangedFile {
                path: path.into(),
                before: before.map(Arc::from),
                after: after.map(Arc::from),
            })
            .collect();
        let found = dependent_files(db.db(), &changes);
        let paths = found
            .files
            .iter()
            .map(|&id| db.db().lookup_file(id).unwrap().path(db.db()).to_string())
            .collect();
        (paths, found.whole_workspace_reason)
    }

    fn edit(path: &str, before: &str, after: &str, files: &[(&str, &str)]) -> Vec<String> {
        let (paths, reason) = search(&[(path, Some(before), Some(after))], files);
        assert_eq!(reason, None, "{before} -> {after}");
        paths
    }

    const OTHER: (&str, &str) = ("p/Other.java", "package p; class Other { int unrelated; }");

    /// REQ-0734: a caller depends on the signature it calls, and nothing on a
    /// block body.
    #[test]
    fn a_caller_depends_on_a_signature_and_not_on_a_body() {
        let files = [
            ("p/B.java", "package p; class B { void g(A a) { a.f(); } }"),
            ("p/C.kt", "package p\nfun h(b: B) = b.a().f()"),
            OTHER,
        ];
        let before = "package p; class A { int f() { return 1; } }";
        let signature = "package p; class A { long f() { return 1; } }";
        let body = "package p; import q.B; class A { int f() { return new B().hashCode(); } }";
        assert_eq!(
            edit("p/A.java", before, signature, &files),
            ["p/B.java", "p/C.kt"]
        );
        assert!(edit("p/A.java", before, body, &files).is_empty());
    }

    /// REQ-0734: each changed declaration is found by every name another
    /// file spells it by, though the file doesn't spell its type.
    #[test]
    fn a_declaration_is_found_by_each_of_its_spellings() {
        let cases = [
            // A Kotlin property, its accessors and its file's facade.
            (
                "p/U.kt",
                "class U { var name = 1 }",
                "class U { var name = \"\" }",
                (
                    "p/B.java",
                    "class B { Object g(X x) { return x.u().getName(); } }",
                ),
            ),
            (
                "p/U.kt",
                "class U { var name = 1 }",
                "class U { val name = 1 }",
                ("p/B.java", "class B { void g(X x) { x.u().setName(1); } }"),
            ),
            (
                "p/users.kt",
                "fun find() = 1",
                "fun find() = 2L",
                ("p/B.java", "import static p.UsersKt.*; class B {}"),
            ),
            (
                "p/U.kt",
                "class U { @JvmName(\"run\") fun go() {} }",
                "class U { @JvmName(\"run\") fun go(x: Int) {} }",
                ("p/B.java", "class B { void g(X x) { x.u().run(); } }"),
            ),
            // A Java accessor Kotlin reads as a property.
            (
                "p/U.java",
                "class U { int getName() { return 1; } }",
                "class U { long getName() { return 1; } }",
                ("p/b.kt", "fun g(x: X) = x.u().name"),
            ),
            // An accessor an extension generates.
            (
                "p/U.java",
                "@Data class U { private int name; }",
                "@Data class U { private long name; }",
                (
                    "p/B.java",
                    "class B { Object g(X x) { return x.u().getName(); } }",
                ),
            ),
            (
                "p/U.java",
                "class U { @Getter Boolean isOpen; }",
                "class U { @Getter String isOpen; }",
                (
                    "p/B.java",
                    "class B { Object g(X x) { return x.u().getIsOpen(); } }",
                ),
            ),
            (
                "p/U.java",
                "class U { @Setter boolean isOpen; }",
                "class U { @Setter int isOpen; }",
                (
                    "p/B.java",
                    "class B { void g(X x) { x.u().setOpen(true); } }",
                ),
            ),
            (
                "p/U.java",
                "class U { @With int size; }",
                "class U { @With long size; }",
                (
                    "p/B.java",
                    "class B { U g(X x) { return x.u().withSize(1); } }",
                ),
            ),
            // The members of a data class and of a record.
            (
                "p/U.kt",
                "data class U(val a: Int, val b: Long)",
                "data class U(val b: Long, val a: Int)",
                ("p/b.kt", "fun g(x: X) { val (c, d) = x.u() }"),
            ),
            (
                "p/U.kt",
                "data class U(val a: Int)",
                "data class U(val a: Long)",
                ("p/b.kt", "fun g(x: X) = x.u().copy(1)"),
            ),
            (
                "p/U.java",
                "record U(int a) {}",
                "record U(long a) {}",
                ("p/B.java", "class B { int g(X x) { return x.u().a(); } }"),
            ),
            // An exhaustive switch spells the constants beside the new one.
            (
                "p/U.java",
                "enum U { ONE, TWO }",
                "enum U { ONE, TWO, THREE }",
                (
                    "p/B.java",
                    "class B { int g(X x) { return switch (x.u()) { case ONE -> 1; case TWO -> 2; }; } }",
                ),
            ),
            // An implementor spells the interface alone.
            (
                "p/U.java",
                "interface U { default void f() {} }",
                "interface U { void f(); }",
                ("p/B.java", "class B implements U {}"),
            ),
            // A constructor.
            (
                "p/U.java",
                "class U { U() {} }",
                "class U { U(int x) {} }",
                ("p/B.java", "class B { Object o = new U(); }"),
            ),
            // An override of an operator, which spells no `operator`.
            (
                "p/U.kt",
                "class U : L { override fun get(i: Int) = 1 }",
                "class U : L { override fun get(i: Int) = 2L }",
                ("p/b.kt", "fun g(x: X) = x.u()[0]"),
            ),
        ];
        for (path, before, after, user) in cases {
            assert_eq!(
                edit(path, before, after, &[user, OTHER]),
                [user.0],
                "{before} -> {after}"
            );
        }
    }

    /// REQ-0734: every declaration of an added file appears and of a deleted
    /// file disappears.
    #[test]
    fn an_added_or_deleted_file_changes_all_it_declares() {
        let files = [("q/B.java", "package q; class B { p.A a; }"), OTHER];
        let text = Some("package p; class A {}");
        for (before, after) in [(text, None), (None, text)] {
            let (paths, reason) = search(&[("p/A.java", before, after)], &files);
            assert_eq!(paths, ["q/B.java"], "{before:?} -> {after:?}");
            assert_eq!(reason, None);
        }
        // A file moved to another name moves its facade.
        let kotlin = Some("package p\nfun f() {}");
        let moved = [("p/Old.kt", kotlin, None), ("p/New.kt", None, kotlin)];
        let java = [("p/B.java", "import static p.OldKt.*; class B {}"), OTHER];
        assert_eq!(search(&moved, &java).0, ["p/B.java"]);
    }

    /// REQ-0734: a changed file is no dependent of another one.
    #[test]
    fn a_changed_file_is_no_dependent() {
        let a = ("p/A.java", Some("class A {}"), Some("class A { int x; }"));
        let b = (
            "p/B.java",
            Some("class B { A a; }"),
            Some("class B { A b; }"),
        );
        let user = ("p/C.java", "class C extends A {}");
        assert_eq!(search(&[a, b], &[user, OTHER]).0, ["p/C.java"]);
    }

    /// REQ-0734: the after text of a change need not be the one the database
    /// holds, as for text that is only proposed.
    #[test]
    fn a_proposed_text_is_compared_and_not_the_held_one() {
        let mut db = TestDb::new();
        let held = "class A { int f() { return 1; } }";
        db.add_file_at("A.java", held, Language::Java);
        let (_, user) = db.add_file_at(
            "B.java",
            "class B { int g() { return h().f(); } }",
            Language::Java,
        );
        db.seal_workspace();
        let proposed = |after: &str| ChangedFile {
            path: "A.java".into(),
            before: Some(held.into()),
            after: Some(after.into()),
        };
        let found = dependent_files(db.db(), &[proposed("class A { long f() { return 1; } }")]);
        assert_eq!(found.files, [user]);
        let found = dependent_files(db.db(), &[proposed("class A { int f() { return 2; } }")]);
        assert_eq!(found, Dependents::default());
    }

    /// REQ-0734: a changed declaration that syntax reaches without a word the
    /// index holds asks for the whole workspace, and a change to its body or
    /// to its neighbor doesn't.
    #[test]
    fn a_declaration_reached_by_syntax_takes_the_whole_workspace() {
        let used = |by| {
            move |path: &str, name: &str| WholeWorkspaceReason::ImplicitUse {
                path: path.into(),
                name: name.into(),
                by,
            }
        };
        let operator = used(ImplicitUse::KotlinOperator);
        let for_each = used(ImplicitUse::EnhancedFor);
        let resource = used(ImplicitUse::TryWithResources);
        let implicit = |path: &str| WholeWorkspaceReason::ImplicitFile { path: path.into() };
        let cases = [
            (
                "a.kt",
                "operator fun A.plus(o: A) = 1",
                "operator fun A.plus(o: A) = 2L",
                Some(operator("a.kt", "plus")),
            ),
            (
                "a.kt",
                "class A { fun get(i: Int): Int { return 1 } }",
                "class A { operator fun get(i: Int): Int { return 1 } }",
                Some(operator("a.kt", "get")),
            ),
            (
                "a.kt",
                "class A { operator fun not(): Int { return 1 }\n fun f() = 1 }",
                "class A { operator fun not(): Int { return 2 }\n fun f() = 2 }",
                None,
            ),
            (
                "A.java",
                "class A { Iterator<B> iterator() { return b; } }",
                "class A { Iterator<C> iterator() { return b; } }",
                Some(for_each("A.java", "iterator")),
            ),
            (
                "A.java",
                "class A { void close() {} }",
                "class A { void close() throws E {} }",
                Some(resource("A.java", "close")),
            ),
            (
                "a.kt",
                "class A : AutoCloseable { override fun close() {} }",
                "class A : AutoCloseable { }",
                Some(resource("a.kt", "close")),
            ),
            (
                "A.java",
                "class A { static void close() {} void close(int x) {} }",
                "class A { static int close() {} void close(long x) {} }",
                None,
            ),
            (
                "p/package-info.java",
                "package p;",
                "@NullMarked package p;",
                Some(implicit("p/package-info.java")),
            ),
            (
                "module-info.java",
                "module m { exports p; }",
                "module m { }",
                Some(implicit("module-info.java")),
            ),
            (
                "java/lang/A.java",
                "package java.lang; class A { int x; }",
                "package java.lang; class A { long x; }",
                Some(implicit("java/lang/A.java")),
            ),
        ];
        for (path, before, after, reason) in cases {
            let found = search(&[(path, Some(before), Some(after))], &[OTHER]).1;
            assert_eq!(found, reason, "{before} -> {after}");
        }
    }

    /// REQ-0734: a type that appears, disappears, or changes its supertypes
    /// adds the direct subtypes of each sealed supertype on either side of
    /// the change, so an exhaustive `when` over that sealed type is found
    /// even when it spells neither the sealed type nor the changed subtype.
    #[test]
    fn a_sealed_subtype_change_reaches_an_exhaustive_when() {
        let files = [
            ("p/S.kt", "package p\nsealed interface S"),
            ("p/A.kt", "package p\nclass A : S"),
            ("p/B.kt", "package p\nclass B : S"),
            (
                "p/Provider.kt",
                "package p\ninterface Provider { fun s(): S }",
            ),
            (
                "p/Use.kt",
                "package p\nfun f(p: Provider) = when (p.s()) { is A -> 1; is B -> 2 }",
            ),
            OTHER,
        ];
        let c = Some("package p\nclass C : S");
        // Added subtype in another file.
        let (paths, reason) = search(&[("p/C.kt", None, c)], &files);
        assert_eq!(reason, None);
        assert_eq!(paths, ["p/A.kt", "p/B.kt", "p/Use.kt"]);
        // Deleted subtype in another file.
        let (paths, reason) = search(&[("p/C.kt", c, None)], &files);
        assert_eq!(reason, None);
        assert_eq!(paths, ["p/A.kt", "p/B.kt", "p/Use.kt"]);
        // Supertype added or dropped.
        assert_eq!(
            edit(
                "p/C.kt",
                "package p\nclass C",
                "package p\nclass C : S",
                &files
            ),
            ["p/A.kt", "p/B.kt", "p/Use.kt"]
        );
        assert_eq!(
            edit(
                "p/C.kt",
                "package p\nclass C : S",
                "package p\nclass C",
                &files
            ),
            ["p/A.kt", "p/B.kt", "p/Use.kt"]
        );
        // A member-only edit on a sealed subtype does not add its siblings.
        assert!(
            edit(
                "p/C.kt",
                "package p\nclass C : S { fun m() = 1 }",
                "package p\nclass C : S { fun m() = 2L }",
                &files,
            )
            .is_empty()
        );
    }

    /// REQ-0734: a type whose header changes reaches users of workspace
    /// members whose declared type spells it, while a member-only edit on
    /// that type does not.
    #[test]
    fn a_type_header_change_reaches_users_of_members_typed_with_it() {
        let files = [
            ("p/X.java", "package p; interface X {}"),
            (
                "p/Table.java",
                "package p; class Table { Rows rows() { return null; } }",
            ),
            (
                "p/User.java",
                "package p; class User { void f(Table t) { X x = t.rows(); } }",
            ),
            OTHER,
        ];
        assert_eq!(
            edit(
                "p/Rows.java",
                "package p; class Rows implements X {}",
                "package p; class Rows {}",
                &files,
            ),
            ["p/Table.java", "p/User.java"]
        );
        assert_eq!(
            edit(
                "p/Rows.java",
                "package p; class Rows implements X { int a; }",
                "package p; class Rows implements X { long a; }",
                &files,
            ),
            ["p/Table.java"]
        );
    }

    /// REQ-0734: a held after text reuses the bounded Salsa memo for both
    /// declaration and header hashes without re-hashing on repeated calls.
    #[test]
    fn held_after_text_reuses_memoized_declaration_and_header_hashes() {
        let logs = Arc::new(parking_lot::Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        let before = "package p; class Rows implements X {}";
        let after = "package p; class Rows {}";
        db.add_file_at("p/Rows.java", after, Language::Java);
        db.add_file_at(
            "p/Table.java",
            "package p; class Table { Rows rows() { return null; } }",
            Language::Java,
        );
        let (_, user) = db.add_file_at(
            "p/User.java",
            "package p; class User { void f(Table t) { X x = t.rows(); } }",
            Language::Java,
        );
        db.seal_workspace();
        let change = ChangedFile {
            path: "p/Rows.java".into(),
            before: Some(before.into()),
            after: Some(after.into()),
        };
        let first = dependent_files(db.db(), std::slice::from_ref(&change));
        assert!(first.files.contains(&user));
        *logs.lock() = Some(Vec::new());
        let second = dependent_files(db.db(), std::slice::from_ref(&change));
        assert_eq!(second, first);
        let queries = logs.lock().take().unwrap().join("\n");
        assert!(
            !queries.contains("declaration_hashes_with_headers("),
            "held after text should reuse cached hashes: {queries}"
        );
    }
}
