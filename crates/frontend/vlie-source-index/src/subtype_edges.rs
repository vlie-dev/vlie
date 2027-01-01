// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The subtype edges: the direct supertypes each file's types spell, and the
//! names that link the file to the files it can resolve against (SPC-0270).
//!
//! A file's edges depend on its content alone, so a warm start reads them
//! from the store without a parse. They spell names and resolve none, which
//! takes in every type a name can mean: a reader that needs the exact edge
//! resolves the few files the names select, and the declaration graph built
//! from them can invalidate too much but never too little.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use smol_str::{SmolStr, format_smolstr};
use vlie_item_tree::persist::PerFileIndex;
use vlie_item_tree::{ClassItem, ImportItem, Item, ItemTree, MemberItem, TypeRef};
use vlie_salsa::{Db, SourceFile};
use vlie_store::Table;
use vlie_syntax_kind::SyntaxKind;

use vlie_name_resolution::ConventionName;

/// A name as the edges store and compare it: 32 bits of its hash. Two names
/// that share a key only link a file to one declaration too many.
#[derive(
    Copy,
    Clone,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct NameKey(u32);

impl NameKey {
    /// The key of `name`, spelled without backticks.
    pub fn of(name: &str) -> Self {
        // The low half of a 64-bit hash.
        NameKey(xxhash_rust::xxh3::xxh3_64(name.as_bytes()) as u32)
    }

    /// The key every `componentN` function shares, since a destructuring
    /// declaration calls as many of them as it has entries.
    fn component() -> Self {
        Self::of("component")
    }

    /// The key's bits, for a fingerprint.
    pub fn bits(self) -> u32 {
        self.0
    }
}

/// What a subtype edge starts from.
#[derive(Clone, Debug, PartialEq, Eq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
pub enum Subtype {
    /// A named type, by its binary name, `p/Outer$Inner`.
    Class(SmolStr),
    /// A Kotlin type alias, by its binary name. Its one edge leads to the
    /// type it names.
    Alias(SmolStr),
}

/// One type and the direct supertypes it spells.
#[derive(Clone, Debug, PartialEq, Eq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
pub struct TypeEdges {
    /// The type the edges start from.
    pub subtype: Subtype,
    /// The simple name of each supertype it spells, none for a type with an
    /// implicit supertype alone. One spelled through an
    /// import alias is listed by both names.
    pub supertypes: Box<[SmolStr]>,
}

/// The names that link one file's declarations to other files, each list
/// sorted.
#[derive(
    Clone, Debug, Default, PartialEq, Eq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize,
)]
pub struct DeclarationLinks {
    /// The simple names of the types and type aliases it declares, nested
    /// ones included, and of its Kotlin facade.
    pub types: Box<[NameKey]>,
    /// The Kotlin top-level functions and properties it declares.
    pub callables: Box<[NameKey]>,
    /// The names its declarations spell outside bodies.
    pub uses: Box<[NameKey]>,
    /// Whether other files resolve against it without spelling a name it
    /// declares: a package or module declaration, or a package whose types
    /// the languages themselves refer to.
    pub implicit: bool,
}

/// The edges out of one file.
#[derive(Debug, PartialEq, Eq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
pub struct SubtypeEdges {
    /// Each named type and type alias the file declares, with its edges. An
    /// anonymous class has none, because only a full parse finds it, which
    /// indexing a closed file must not run (REQ-1007).
    pub types: Box<[TypeEdges]>,
    /// The names that link its declarations.
    pub links: DeclarationLinks,
    /// Every name the file spells, sorted.
    pub spelled: Box<[NameKey]>,
}

/// The subtype edges as a per-file index in the workspace store.
pub struct SubtypeEdgesIndex;

impl PerFileIndex for SubtypeEdgesIndex {
    const TABLE: Table = Table::SubtypeEdges;
    const FORMAT_VERSION: u32 = 1;
    type Value = SubtypeEdges;

    fn current(db: &dyn Db, file: SourceFile) -> Arc<SubtypeEdges> {
        Arc::new(SubtypeEdges {
            types: file_type_edges(db, file).iter().cloned().collect(),
            links: file_links(db, file).as_ref().clone(),
            spelled: spelled_names(db, file),
        })
    }
}

/// The edges of the named types and type aliases `file` declares, nested
/// ones included, from the store while the file's content is unchanged, and
/// else from its item tree. No body is read.
#[salsa::tracked(returns(clone))]
pub fn file_type_edges(db: &dyn Db, file: SourceFile) -> Arc<[TypeEdges]> {
    if let Some(edges) =
        vlie_item_tree::persist::with_archived::<SubtypeEdgesIndex, _>(db, file, |v| {
            v.types
                .iter()
                .map(rkyv::deserialize::<TypeEdges, rkyv::rancor::Error>)
                .collect::<Result<Vec<_>, _>>()
                .ok()
        })
        .flatten()
    {
        return edges.into();
    }
    named_edges(vlie_item_tree::queries::item_tree(db, file)).into()
}

/// The names that link `file`'s declarations, from the store while the
/// file's content is unchanged, and else from its declarations. An edit
/// inside a body leaves them equal.
#[salsa::tracked(returns(clone))]
pub fn file_links(db: &dyn Db, file: SourceFile) -> Arc<DeclarationLinks> {
    if let Some(links) =
        vlie_item_tree::persist::with_archived::<SubtypeEdgesIndex, _>(db, file, |v| {
            rkyv::deserialize::<DeclarationLinks, rkyv::rancor::Error>(&v.links).ok()
        })
        .flatten()
    {
        return Arc::new(links);
    }
    Arc::new(declaration_links(db, file))
}

/// Every name `file` spells, sorted, from the store while the file's content
/// is unchanged, and else from its lexer.
pub fn spelled_names(db: &dyn Db, file: SourceFile) -> Box<[NameKey]> {
    if let Some(names) =
        vlie_item_tree::persist::with_archived::<SubtypeEdgesIndex, _>(db, file, |v| {
            v.spelled
                .iter()
                .map(|name| NameKey(name.0.to_native()))
                .collect()
        })
    {
        return names;
    }
    let language = file.language(db);
    let mut names = Vec::new();
    crate::word_filter::for_each_token(file.content(db), language, |kind, text| {
        token_names(kind, text, language, &mut names);
    });
    sorted(names)
}

/// The simple name at the end of a binary name's class path.
pub fn simple_name(binary: &str) -> &str {
    let class = binary.rsplit_once('/').map_or(binary, |(_, class)| class);
    class.rsplit_once('$').map_or(class, |(_, name)| name)
}

fn sorted(mut names: Vec<NameKey>) -> Box<[NameKey]> {
    names.sort_unstable();
    names.dedup();
    names.into()
}

/// The declared simple name each import alias of `tree` stands for.
fn import_aliases(tree: &ItemTree) -> FxHashMap<&str, &str> {
    tree.imports
        .iter()
        .filter_map(|import| match import {
            ImportItem::Named {
                path,
                alias: Some(alias),
            } => Some((alias.as_str(), path.last()?.as_str())),
            _ => None,
        })
        .collect()
}

/// `name`, and the name it stands for when it is an import alias.
fn with_aliased(aliases: &FxHashMap<&str, &str>, name: &str, out: &mut Vec<SmolStr>) {
    out.push(name.into());
    if let Some(aliased) = aliases.get(name) {
        out.push((*aliased).into());
    }
}

fn named_edges(tree: &ItemTree) -> Vec<TypeEdges> {
    enum Step<'t> {
        Class(&'t ClassItem, SmolStr),
        Alias(&'t vlie_item_tree::TypeAliasItem, SmolStr),
    }
    let aliases = import_aliases(tree);
    let edges = |subtype, refs: &mut dyn Iterator<Item = &TypeRef>| {
        let mut supertypes = Vec::new();
        for ty in refs {
            if let TypeRef::Named { name, .. } = ty.unannotated() {
                with_aliased(&aliases, name.as_str(), &mut supertypes);
            }
        }
        TypeEdges {
            subtype,
            supertypes: supertypes.into(),
        }
    };
    let mut prefix = String::new();
    if let Some(package) = &tree.package {
        for segment in package.segments() {
            prefix.push_str(segment.as_str());
            prefix.push('/');
        }
    }
    let mut steps: Vec<Step<'_>> = tree
        .items
        .iter()
        .rev()
        .filter_map(|item| match item {
            Item::Class(class) => {
                let name = format_smolstr!("{prefix}{}", class.name.as_ref()?.as_str());
                Some(Step::Class(class, name))
            }
            Item::TypeAlias(alias) => {
                let name = format_smolstr!("{prefix}{}", alias.name.as_str());
                Some(Step::Alias(alias, name))
            }
            _ => None,
        })
        .collect();
    let mut out = Vec::new();
    while let Some(step) = steps.pop() {
        match step {
            Step::Alias(alias, name) => out.push(edges(
                Subtype::Alias(name),
                &mut std::iter::once(&alias.aliased_type),
            )),
            Step::Class(class, name) => {
                steps.extend(
                    class
                        .members
                        .iter()
                        .rev()
                        .filter_map(|member| match member {
                            MemberItem::Nested(nested) => {
                                let nested_name = nested.name.as_ref()?.as_str();
                                Some(Step::Class(nested, format_smolstr!("{name}${nested_name}")))
                            }
                            MemberItem::TypeAlias(alias) => Some(Step::Alias(
                                alias,
                                format_smolstr!("{name}${}", alias.name.as_str()),
                            )),
                            _ => None,
                        }),
                );
                out.push(edges(
                    Subtype::Class(name),
                    &mut class.superclass.iter().chain(class.interfaces.iter()),
                ));
            }
        }
    }
    out
}

/// Add the names the token `text` refers to: the one it spells, and in
/// Kotlin the functions its operator calls by convention, as `a + b` calls
/// `plus` without spelling it.
fn token_names(
    kind: SyntaxKind,
    text: &str,
    language: vlie_salsa::Language,
    names: &mut Vec<NameKey>,
) {
    names.extend(crate::word_filter::spelled_name(kind, text).map(NameKey::of));
    if !language.is_kotlin() {
        return;
    }
    names.extend(
        conventions(text)
            .iter()
            .map(|convention| NameKey::of(convention.as_str())),
    );
    if matches!(text, "(" | "[") {
        names.push(NameKey::component());
    }
}

/// The functions a Kotlin construct with the token `token` can call by
/// convention.
fn conventions(token: &str) -> &'static [ConventionName] {
    use ConventionName as C;
    match token {
        "+" => &[C::Plus, C::UnaryPlus],
        "-" => &[C::Minus, C::UnaryMinus],
        "*" => &[C::Times],
        "/" => &[C::Div],
        "%" => &[C::Rem, C::Mod],
        "+=" => &[C::PlusAssign, C::Plus],
        "-=" => &[C::MinusAssign, C::Minus],
        "*=" => &[C::TimesAssign, C::Times],
        "/=" => &[C::DivAssign, C::Div],
        "%=" => &[C::RemAssign, C::ModAssign, C::Rem, C::Mod],
        "++" => &[C::Inc],
        "--" => &[C::Dec],
        "!" => &[C::Not],
        ".." => &[C::RangeTo],
        "..<" => &[C::RangeUntil],
        "<" | ">" | "<=" | ">=" => &[C::CompareTo],
        // A `for` loop, and the containment test.
        "in" | "!in" => &[C::Contains, C::Iterator, C::HasNext, C::Next],
        "[" => &[C::Get, C::Set],
        // A call of a value, with a trailing lambda alone too.
        "(" | "{" => &[C::Invoke],
        "by" => &[C::GetValue, C::SetValue, C::ProvideDelegate],
        _ => &[],
    }
}

/// Whether a language construct can call a function named `name` by
/// convention, without spelling the name.
fn is_convention(name: &str) -> bool {
    ConventionName::from_name(name).is_some() || vlie_name_resolution::is_component_name(name)
}

/// Whether other files resolve against the file at `path` declaring `tree`
/// without spelling a name it declares: a package or module declaration, or
/// a package whose types the languages themselves refer to.
pub fn is_implicit(tree: &ItemTree, path: &str) -> bool {
    matches!(
        path.rsplit(['/', '\\']).next(),
        Some("package-info.java" | "module-info.java")
    ) || tree
        .items
        .iter()
        .any(|item| matches!(item, Item::Module(_)))
        // `java.lang.String` and `kotlin.Unit` stand behind literals and
        // desugared constructs, which spell neither.
        || tree
            .package
            .as_ref()
            .and_then(|package| package.segments().first())
            .is_some_and(|first| matches!(first.as_str(), "java" | "kotlin"))
}

fn declaration_links(db: &dyn Db, file: SourceFile) -> DeclarationLinks {
    let language = file.language(db);
    if language != vlie_salsa::Language::Java && !language.is_kotlin() {
        return DeclarationLinks::default();
    }
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let mut types: Vec<NameKey> = file_type_edges(db, file)
        .iter()
        .map(|edges| match &edges.subtype {
            Subtype::Class(name) | Subtype::Alias(name) => NameKey::of(simple_name(name)),
        })
        .collect();
    let mut callables = Vec::new();
    for item in tree.items.iter() {
        match item {
            Item::Class(_) | Item::TypeAlias(_) | Item::Module(_) => {}
            Item::Function(function) => {
                callables.push(NameKey::of(function.name.as_str()));
                if vlie_name_resolution::is_component_name(function.name.as_str()) {
                    callables.push(NameKey::component());
                }
            }
            Item::Property(property) => callables.push(NameKey::of(property.name.as_str())),
        }
    }
    if language == vlie_salsa::Language::Kotlin {
        types.extend(
            vlie_declaration_index::source_facade_name(db, file)
                .as_deref()
                .map(NameKey::of),
        );
    }

    let mut uses = Vec::new();
    crate::for_each_declaration_token(db, file, |kind, text| {
        token_names(kind, text, language, &mut uses);
    });
    uses.sort_unstable();
    // An import only a body uses links no declaration.
    let mut imported = Vec::new();
    for import in tree.imports.iter() {
        let (path, binds) = match import {
            ImportItem::Named { path, alias } => (path, alias.as_ref().or(path.last())),
            ImportItem::StaticNamed {
                path,
                member,
                alias,
            } => (path, alias.as_ref().or(Some(member))),
            ImportItem::Star { path } | ImportItem::StaticStar { path } => (path, None),
            ImportItem::Module { .. } => continue,
        };
        let used = binds.is_none_or(|name| {
            is_convention(name.as_str()) || uses.binary_search(&NameKey::of(name.as_str())).is_ok()
        });
        if used {
            imported.extend(path.iter().map(|segment| NameKey::of(segment.as_str())));
        }
    }
    uses.extend(imported);
    DeclarationLinks {
        types: sorted(types),
        callables: sorted(callables),
        uses: sorted(uses),
        implicit: is_implicit(tree, file.path(db)),
    }
}

#[cfg(test)]
mod tests {
    use vlie_salsa::{Language, TestDb};

    use super::*;

    fn edges(path: &str, text: &str, language: Language) -> Arc<SubtypeEdges> {
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at(path, text, language);
        db.seal_workspace();
        SubtypeEdgesIndex::current(db.db(), file)
    }

    fn spelled(edges: &SubtypeEdges) -> Vec<String> {
        edges
            .types
            .iter()
            .map(|e| format!("{:?} {}", e.subtype, e.supertypes.join(",")))
            .collect()
    }

    fn has(names: &[NameKey], name: &str) -> bool {
        names.binary_search(&NameKey::of(name)).is_ok()
    }

    #[test]
    fn java_edges_name_each_type_and_its_spelled_supertypes() {
        let text = "package p.q;\nclass A extends b.Base<Arg> implements I, J {\n  \
                    static class N extends A {}\n  \
                    Object o() { return new Outer.Anon<Arg>() { }; }\n  \
                    Object plain() { return new Plain(); }\n  \
                    enum E { ONE { } }\n}\nclass None {}\n";
        let found = edges("p/q/A.java", text, Language::Java);
        assert_eq!(
            spelled(&found),
            [
                "Class(\"p/q/A\") Base,I,J",
                "Class(\"p/q/A$N\") A",
                "Class(\"p/q/A$E\") ",
                "Class(\"p/q/None\") ",
            ]
        );
    }

    #[test]
    fn kotlin_edges_see_through_import_aliases_and_list_type_aliases() {
        let text = "package p\nimport q.Base as B\nclass A : B(), I { typealias In = N }\n\
                    typealias T = A\nval o = object : B(), J { }\n";
        let found = edges("p/A.kt", text, Language::Kotlin);
        assert_eq!(
            spelled(&found),
            [
                "Class(\"p/A\") B,Base,I",
                "Alias(\"p/A$In\") N",
                "Alias(\"p/T\") A",
            ]
        );
    }

    /// The links hold what a declaration spells and no name only a body
    /// uses, whether spelled there or imported for it.
    #[test]
    fn links_leave_out_what_only_a_body_uses() {
        let text = "package p;\nimport a.Sig;\nimport b.Body;\nimport c.Outer.Nested;\n\
                    class A { class In {} Sig f(Nested n) { return new Body().g(); } }\n";
        let links = edges("p/A.java", text, Language::Java).links.clone();
        for used in ["Sig", "Nested", "Outer"] {
            assert!(has(&links.uses, used), "{used}");
        }
        for unused in ["Body", "g", "f", "A"] {
            assert!(!has(&links.uses, unused), "{unused}");
        }
        for declared in ["A", "In"] {
            assert!(has(&links.types, declared), "{declared}");
        }
        assert!(!links.implicit);
    }

    /// REQ-1831: the links come from the diet tree, and hold no name of a
    /// body nested in an initializer or an accessor, as the declaration hash
    /// holds none.
    #[test]
    fn links_leave_out_a_body_nested_in_an_initializer() {
        let text = "package p\nimport a.Body\n\
                    val l: L = object : M { override fun on() { work(Body()) } }\n\
                    val n: Int\n    get() { fun local() { hidden() }\n return shown() }\n";
        let logs = Arc::new(parking_lot::Mutex::new(Some(Vec::new())));
        let mut db = TestDb::with_logs(Arc::clone(&logs));
        let (file, _) = db.add_file_at("p/l.kt", text, Language::Kotlin);
        db.seal_workspace();
        let links = file_links(db.db(), file);
        let ran = logs.lock().take().unwrap();
        assert!(!ran.iter().any(|event| event.contains("full_cst(")));
        for used in ["L", "M", "shown"] {
            assert!(has(&links.uses, used), "{used}");
        }
        for unused in ["Body", "work", "hidden"] {
            assert!(!has(&links.uses, unused), "{unused}");
        }
        db.set_file_text(file, &text.replace("work(", "other("));
        assert_eq!(file_links(db.db(), file), links);
    }

    /// A file refers to the functions its operators call, and one that uses
    /// no such operator doesn't.
    #[test]
    fn kotlin_links_hold_the_facade_and_conventions() {
        let text = "package p\noperator fun A.component1() = 1\nval size = 1\n";
        let links = edges("p/util.kt", text, Language::Kotlin).links.clone();
        assert!(has(&links.types, "UtilKt"));
        for declared in ["component1", "component", "size"] {
            assert!(has(&links.callables, declared), "{declared}");
        }
        let text = "package p\nval sum = a + b\nval c by d\nfun f() { val (x, y) = z; m[1]++ }\n";
        let found = edges("p/sum.kt", text, Language::Kotlin);
        for called in ["plus", "getValue"] {
            assert!(has(&found.links.uses, called), "{called}");
        }
        for called in ["component", "get", "set", "inc"] {
            assert!(has(&found.spelled, called), "{called}");
        }
        for absent in ["minus", "iterator"] {
            assert!(!has(&found.spelled, absent), "{absent}");
        }
        assert!(!has(&found.links.uses, "inc"), "only a body calls it");
    }

    /// Some token leads to every convention function.
    #[test]
    fn every_convention_has_a_token() {
        let tokens = [
            "+", "-", "*", "/", "%", "+=", "-=", "*=", "/=", "%=", "++", "--", "!", "..", "..<",
            "<", "in", "[", "(", "by",
        ];
        for convention in ConventionName::ALL {
            assert!(
                tokens.iter().any(|t| conventions(t).contains(convention)),
                "{convention:?}"
            );
        }
    }

    #[test]
    fn declarations_reached_without_a_name_are_implicit() {
        for (path, text) in [
            ("p/package-info.java", "@Marked package p;"),
            ("module-info.java", "module m {}"),
            (
                "java/lang/String.java",
                "package java.lang; class String {}",
            ),
        ] {
            assert!(edges(path, text, Language::Java).links.implicit, "{path}");
        }
    }

    /// REQ-1007: indexing a closed file runs no full parse, though its bodies
    /// hold anonymous classes.
    #[test]
    fn the_index_runs_no_full_parse() {
        for (path, text, language) in [
            (
                "p/A.java",
                "package p; class A { Object o() { return new B() {}; } }",
                Language::Java,
            ),
            (
                "p/K.kt",
                "package p\nclass K : B() { fun o() = object : B() {} }",
                Language::Kotlin,
            ),
        ] {
            let logs = Arc::new(parking_lot::Mutex::new(Some(Vec::new())));
            let mut db = TestDb::with_logs(Arc::clone(&logs));
            let (file, _) = db.add_file_at(path, text, language);
            db.seal_workspace();
            let found = SubtypeEdgesIndex::current(db.db(), file);
            assert!(has(&found.spelled, "B"), "{path}");
            let ran = logs.lock().take().unwrap();
            assert!(ran.iter().any(|event| event.contains("diet_cst(")));
            assert!(
                !ran.iter().any(|event| event.contains("full_cst(")),
                "{path}: {ran:?}"
            );
        }
    }

    /// The stored links and edges are the ones the live tree gives.
    #[test]
    fn stored_edges_equal_the_live_ones() {
        let text = "package p\nclass A : B() { fun f() = object : C() {} ; class None { typealias In = A } }\n\
                    typealias T = A\n";
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at("p/A.kt", text, Language::Kotlin);
        db.seal_workspace();
        let live = (
            file_type_edges(db.db(), file),
            file_links(db.db(), file),
            spelled_names(db.db(), file),
        );
        let dir = tempfile::tempdir().unwrap();
        let store = vlie_item_tree::persist::CheckoutStore::new(
            vlie_store::Store::shared(dir.path()).unwrap(),
            dir.path(),
        );
        let indexes = [vlie_item_tree::persist::erased::<SubtypeEdgesIndex>()];
        vlie_item_tree::persist::persist(db.db(), &store, &[file], &indexes).unwrap();
        assert_eq!(
            vlie_item_tree::persist::load(db.db_mut(), &store, &[file], &indexes),
            1
        );
        let stored = (
            file_type_edges(db.db(), file),
            file_links(db.db(), file),
            spelled_names(db.db(), file),
        );
        assert_eq!(stored, live);
    }

    /// REQ-8304: the edges of a Kotlin file name its facade, so two files
    /// with one text store a value each, and each reads its own.
    #[test]
    fn files_with_one_text_store_the_edges_of_their_own_facade() {
        let text = "package p\nfun f() = 1\nclass A : B()\n";
        let session = || {
            let mut db = TestDb::new();
            let files = ["p/First.kt", "p/Second.kt"]
                .map(|path| db.add_file_at(path, text, Language::Kotlin).0);
            db.seal_workspace();
            (db, files)
        };
        let dir = tempfile::tempdir().unwrap();
        let store = vlie_item_tree::persist::CheckoutStore::new(
            vlie_store::Store::shared(dir.path()).unwrap(),
            dir.path(),
        );
        let indexes = [vlie_item_tree::persist::erased::<SubtypeEdgesIndex>()];
        let (cold, files) = session();
        let expected = files.map(|file| SubtypeEdgesIndex::current(cold.db(), file));
        assert_ne!(expected[0], expected[1]);
        let written =
            vlie_item_tree::persist::persist(cold.db(), &store, &files, &indexes).unwrap();
        assert_eq!(written, 2);

        let (mut warm, files) = session();
        let loaded = vlie_item_tree::persist::load(warm.db_mut(), &store, &files, &indexes);
        assert_eq!(loaded, 2);
        let read = files.map(|file| {
            vlie_item_tree::persist::stored::<SubtypeEdgesIndex>(warm.db(), file).unwrap()
        });
        assert_eq!(read, expected);
    }
}
