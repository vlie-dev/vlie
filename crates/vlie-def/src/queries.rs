// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa tracked query for ItemTree extraction.
//!
//! Provides [`item_tree`] and the [`DefDb`] trait for ergonomic access.

use std::sync::Arc;

use vlie_parser::queries::{ParseDb, expanded_cst};
use vlie_salsa::{Db, SourceFile};

use crate::{FileHeader, ImportSpan, ItemTree, compact_unit, extract_import_spans};

/// The package `file` declares, or `None` for the unnamed package.
///
/// A projection of [`item_tree`] that carries the package alone: an edit to
/// any other declaration or import changes the tree but leaves this value
/// equal, so Salsa backdates the query and its readers, the workspace module
/// graph among them, stay memoized.
#[salsa::tracked(returns(ref))]
pub fn file_package(db: &dyn Db, file: SourceFile) -> Option<crate::PackageName> {
    item_tree(db, file).package.clone()
}

/// Salsa tracked query that extracts the ItemTree from a source file.
///
/// Returns a reference into Salsa's memo storage (`returns(ref)`) to avoid
/// cloning the `Arc<ItemTree>` on every call. Callers needing ownership call `.clone()`.
///
/// This serves as the invalidation barrier: body edits leave the ItemTree
/// unchanged, preventing unnecessary downstream re-computation.
///
/// A tree the persistent store held for the file's current content hash is
/// returned as it is, without parsing the file (REQ-9895). Any other content
/// misses it and extracts the tree from the parse.
#[salsa::tracked(returns(ref))]
pub fn item_tree(db: &dyn Db, file: SourceFile) -> Arc<ItemTree> {
    let _stage = vlie_common::stage_spans::stage_span("item_tree", "item_tree", || {
        (file.trace_path(db), None)
    });
    let tree = unversioned_item_tree(db, file);
    if file.language(db) == vlie_common::Language::Java {
        if !has_any_permits(&tree.items)
            || vlie_common::JavaFeature::SealedClasses
                .parsed_in(&vlie_salsa::resolve_target_versions(db, file.file_id(db)))
        {
            return Arc::clone(tree);
        }
        let mut tree = tree.as_ref().clone();
        clear_permits(&mut tree.items);
        crate::collector::java::fill_implicit_permits(&mut tree.items);
        return Arc::new(tree);
    }
    if vlie_salsa::resolve_target_versions(db, file.file_id(db)).kotlin
        >= vlie_common::KotlinVersion::V1_9
    {
        return Arc::clone(tree);
    }
    let mut tree = tree.as_ref().clone();
    let mut classes: Vec<_> = tree
        .items
        .iter_mut()
        .filter_map(|item| match item {
            crate::Item::Class(class) => Some(class),
            _ => None,
        })
        .collect();
    while let Some(class) = classes.pop() {
        let class = Arc::make_mut(class);
        if class.kind == crate::ClassKind::Enum {
            let mut members = std::mem::take(&mut class.members).into_vec();
            members.retain(|member| {
                !(member.is_generated() && matches!(member, crate::MemberItem::Property(_)))
            });
            class.members = members.into_boxed_slice();
        }
        classes.extend(class.members.iter_mut().filter_map(|member| match member {
            crate::MemberItem::Nested(class) => Some(class),
            _ => None,
        }));
    }
    Arc::new(tree)
}

fn has_any_permits(items: &[crate::Item]) -> bool {
    let mut classes: Vec<&crate::ClassItem> = items
        .iter()
        .filter_map(|item| match item {
            crate::Item::Class(class) => Some(class.as_ref()),
            _ => None,
        })
        .collect();
    while let Some(class) = classes.pop() {
        if !class.permits.is_empty() {
            return true;
        }
        classes.extend(class.members.iter().filter_map(|member| match member {
            crate::MemberItem::Nested(class) => Some(class.as_ref()),
            _ => None,
        }));
    }
    false
}

fn clear_permits(items: &mut [crate::Item]) {
    let mut classes: Vec<&mut Arc<crate::ClassItem>> = items
        .iter_mut()
        .filter_map(|item| match item {
            crate::Item::Class(class) => Some(class),
            _ => None,
        })
        .collect();
    while let Some(class) = classes.pop() {
        let class = Arc::make_mut(class);
        class.permits = Box::default();
        classes.extend(class.members.iter_mut().filter_map(|member| match member {
            crate::MemberItem::Nested(class) => Some(class),
            _ => None,
        }));
    }
}

/// The content-addressed store is shared by all language levels.
#[salsa::tracked(returns(ref))]
pub(crate) fn unversioned_item_tree(db: &dyn Db, file: SourceFile) -> Arc<ItemTree> {
    use vlie_common::counters::AnalysisPhase;
    let hash = file.content_hash(db);
    let language = file.language(db);
    let shared = file
        .shared(db)
        .and_then(|shared| shared.matching(hash, language).cloned());
    if let Some(artifacts) = &shared
        && let Some(tree) = artifacts
            .item_tree()
            .and_then(|any| any.downcast::<ItemTree>().ok())
    {
        // Track `persisted` on the shared-cache hit path as well: an earlier
        // execution may have missed the OnceLock, read `persisted`, and
        // populated the cache. Re-execution after `persisted` updates must not
        // drop that dependency and backdate to an older revision.
        let _ = file.persisted(db);
        return adopt_shared_item_tree(tree, file.file_id(db), language, file.path(db).as_str());
    }
    if let Some(tree) = crate::persist::stored::<crate::persist::ItemTreeIndex>(db, file) {
        if let Some(artifacts) = &shared {
            artifacts.set_item_tree(Arc::clone(&tree) as Arc<dyn std::any::Any + Send + Sync>);
        }
        return tree;
    }
    let tree =
        vlie_common::alloc_stats::measure_allocs(vlie_common::alloc_stats::Phase::ItemTree, || {
            vlie_common::phase_spans::phase_span(AnalysisPhase::ItemTree, || {
                let mut tree = compact_unit::path_free_item_tree(db, file);
                compact_unit::name_implicit_class(&mut tree, file.path(db));
                crate::counters::ITEM_TREES.incr();
                crate::counters::TOP_LEVEL_ITEMS.add(tree.items.len() as u64);
                crate::counters::IMPORTS.add(tree.imports.len() as u64);
                Arc::new(tree)
            })
        });
    if let Some(artifacts) = &shared {
        artifacts.set_item_tree(Arc::clone(&tree) as Arc<dyn std::any::Any + Send + Sync>);
    }
    tree
}

/// Adapt a content-addressed [`ItemTree`] to this file's `file_id` and, for
/// Java compact source files, its file stem. When both already match, returns
/// the shared `Arc<ItemTree>` without cloning.
fn adopt_shared_item_tree(
    tree: Arc<ItemTree>,
    file_id: vlie_common::FileId,
    language: vlie_common::Language,
    path: &str,
) -> Arc<ItemTree> {
    let implicit_stem = (language == vlie_common::Language::Java)
        .then(|| {
            let has_implicit = tree.items.iter().any(|item| {
                matches!(
                    item,
                    crate::Item::Class(class) if class.modifiers.contains(crate::Modifiers::IMPLICIT)
                )
            });
            has_implicit.then(|| java_file_stem(path))
        })
        .flatten();
    let implicit_differs = implicit_stem.is_some_and(|stem| {
        tree.items.iter().any(|item| {
            matches!(
                item,
                crate::Item::Class(class)
                    if class.modifiers.contains(crate::Modifiers::IMPLICIT)
                        && class.name.as_ref().map(crate::Name::as_str) != Some(stem)
            )
        })
    });
    if tree.file == file_id && !implicit_differs {
        return tree;
    }
    let mut adopted = (*tree).clone();
    adopted.file = file_id;
    if let Some(stem) = implicit_stem
        && implicit_differs
    {
        let items = std::mem::take(&mut adopted.items).into_vec();
        let mut updated: Vec<crate::Item> = items
            .into_iter()
            .map(|item| match item {
                crate::Item::Class(mut class)
                    if class.modifiers.contains(crate::Modifiers::IMPLICIT)
                        && class.kind == crate::ClassKind::Class =>
                {
                    let named = Arc::make_mut(&mut class);
                    named.name = Some(crate::Name::new(stem));
                    crate::Item::Class(class)
                }
                other => other,
            })
            .collect();
        crate::collector::java::fill_implicit_permits(&mut updated);
        adopted.items = updated.into_boxed_slice();
    }
    Arc::new(adopted)
}

/// Return the live in-memory shared [`ItemTree`] attached to `file`, adapted
/// to `file`'s `FileId` and Java compact-file stem when needed, without
/// creating `item_tree` or `unversioned_item_tree` Salsa memos for untouched
/// sibling files.
pub(crate) fn shared_item_tree(db: &dyn Db, file: SourceFile) -> Option<Arc<ItemTree>> {
    let hash = file.content_hash(db);
    let language = file.language(db);
    let tree = file
        .shared(db)
        .and_then(|shared| shared.matching(hash, language).cloned())
        .and_then(|artifacts| artifacts.item_tree())
        .and_then(|any| any.downcast::<ItemTree>().ok())?;
    // Track `persisted` on the shared-cache hit path so callers that fall back
    // to `with_archived` never drop their `persisted` dependency on re-execution.
    let _ = file.persisted(db);
    Some(adopt_shared_item_tree(
        tree,
        file.file_id(db),
        language,
        file.path(db).as_str(),
    ))
}

fn java_file_stem(path: &str) -> &str {
    path.rsplit('/')
        .next()
        .and_then(|file| file.strip_suffix(".java"))
        .unwrap_or("Main")
}

/// Where each import of `file` is written, index for index with its
/// [`ItemTree::imports`].
///
/// It reads the parse, so it changes with any edit that moves an import,
/// while [`item_tree`] stays equal; a query that reads it reruns only when
/// an import moves. Read it through [`crate::LazyImportSpans`] where only a
/// reported diagnostic needs a span, so a file whose item tree the
/// persistent store holds stays unparsed (REQ-9895).
#[salsa::tracked(lru = 128, returns(clone))]
pub fn import_spans(db: &dyn Db, file: SourceFile) -> Arc<[ImportSpan]> {
    let expanded = expanded_cst(db, file);
    Arc::from(extract_import_spans(&expanded.cst(), file.language(db)))
}

/// Size this crate's memo capacities for `budget`.
pub fn set_memo_capacity(db: &mut dyn Db, budget: vlie_common::MemoBudget) {
    let Some(cap) = budget.capacity(128, 8) else {
        return;
    };
    import_spans::set_lru_capacity(db, cap);
}

/// The package and imports of `file`, which every declaration of the file
/// resolves its type names through. It compares equal across an edit that
/// leaves them alone, so a declaration holding it backdates (ADR-0862).
#[salsa::tracked(returns(clone))]
pub fn file_header(db: &dyn Db, file: SourceFile) -> Arc<FileHeader> {
    let tree = item_tree(db, file);
    Arc::new(FileHeader {
        file: tree.file,
        package: tree.package.clone(),
        imports: tree.imports.clone(),
    })
}

/// Ergonomic trait extending [`ParseDb`] with name-resolution queries.
///
/// Automatically implemented for any type implementing [`ParseDb`].
pub trait DefDb: ParseDb {
    fn item_tree(&self, file: SourceFile) -> Arc<ItemTree>;
}

impl<T> DefDb for T
where
    T: ParseDb,
{
    fn item_tree(&self, file: SourceFile) -> Arc<ItemTree> {
        item_tree(self, file).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract_item_tree;
    use salsa::Setter;
    use std::sync::Arc;
    use vlie_common::ContentHash;
    use vlie_salsa::{AvailabilityLevel, Language, SourceFile, VlieDatabase};

    fn setup_db() -> VlieDatabase {
        let mut db = VlieDatabase::new();
        db.set_availability(AvailabilityLevel::FullyParsed);
        db
    }

    /// REQ-3001: the tree locates a declaration by its `FileAstId` alone. A
    /// syntax node can't cross a query boundary, and a source offset moves
    /// with every edit above it, which would break the tree's equality
    /// across a body edit (REQ-3003).
    #[test]
    fn item_tree_names_no_syntax_node_and_no_source_offset() {
        let source = include_str!("item_tree.rs");
        for forbidden in [
            "SyntaxNode",
            "SyntaxToken",
            "TextRange",
            "TextSize",
            "text_size",
            "rowan",
        ] {
            assert!(
                !source.contains(forbidden),
                "the item tree model names `{forbidden}`"
            );
        }
    }

    #[test]
    fn enum_entries_follow_the_compilation_language_version() {
        let mut db = setup_db();
        let file_id = vlie_common::FileId::new(0);
        let source = "enum class Color { RED }";
        let file = SourceFile::new(
            &db,
            file_id,
            vlie_salsa::SourceText::from(source),
            ContentHash::of(source),
            Language::Kotlin,
            smol_str::SmolStr::default(),
        );
        db.insert_file(file_id, file);
        let versions = vlie_salsa::LanguageVersions::new(
            &db,
            Default::default(),
            vlie_common::TargetVersions {
                kotlin: vlie_common::KotlinVersion::V1_8,
                ..Default::default()
            },
        );
        db.set_language_versions(versions);
        let has_entries = |tree: &ItemTree| {
            let crate::Item::Class(class) = &tree.items[0] else {
                panic!("enum")
            };
            class
                .members
                .iter()
                .any(|m| matches!(m,crate::MemberItem::Property(p) if p.name.as_str()=="entries"))
        };
        assert!(!has_entries(item_tree(&db, file)));
        assert!(has_entries(unversioned_item_tree(&db, file)));
    }

    #[test]
    fn item_tree_extracts_declarations() {
        let mut db = setup_db();
        let file_id = vlie_common::FileId::new(5);
        let sf = SourceFile::new(
            &db,
            file_id,
            vlie_salsa::SourceText::from("package com.example; public class Foo {}"),
            ContentHash::of("package com.example; public class Foo {}"),
            Language::Java,
            smol_str::SmolStr::default(),
        );
        db.insert_file(file_id, sf);

        let tree = item_tree(&db, db.lookup_file(file_id).unwrap());
        assert_eq!(tree.file, file_id);
        assert_eq!(tree.items.len(), 1);
    }

    #[test]
    fn java_nullability_three_state_method_field_and_param() {
        use crate::item_tree::{Item, MemberItem, TypeRef};
        use vlie_salsa::TestDb;
        use vlie_types::Nullability::{self, NotNull, Nullable, Unknown};

        let mut db = TestDb::new();
        db.add_java("package androidx.annotation; public @interface Nullable {}");
        db.add_java("package androidx.annotation; public @interface NonNull {}");
        let (file, _) = db.add_java(
            r#"
            package test;
            import androidx.annotation.Nullable;
            import androidx.annotation.NonNull;
            class Box {
                String unannotated;
                @Nullable String nullable;
                @NonNull String nonNull;

                String getUnannotated() { return unannotated; }
                @Nullable String getNullable() { return nullable; }
                @NonNull String getNonNull() { return nonNull; }

                void m(String p, @Nullable String pn, @NonNull String pnn) {}
            }
        "#,
        );
        db.seal_workspace();

        fn nullability_of(t: &TypeRef) -> Nullability {
            match t.unannotated() {
                TypeRef::Named { nullable, .. } => *nullable,
                other => panic!("expected TypeRef::Named, got {other:?}"),
            }
        }

        // The raw tree preserves written annotations without resolving them.
        // The shared declaration view classifies their resolved names.
        for (tree, nullable, non_null) in [
            (item_tree(db.db(), file), Unknown, Unknown),
            (
                crate::extensions::source_declarations(db.db(), file),
                Nullable,
                NotNull,
            ),
        ] {
            let Item::Class(class) = &tree.items[0] else {
                panic!("expected a class item");
            };
            let mut fields = Vec::new();
            let mut returns = Vec::new();
            let mut params = Vec::new();
            for member in &class.members {
                match member {
                    MemberItem::Field(field) => {
                        fields.push((field.name.as_str(), nullability_of(&field.type_ref)));
                    }
                    MemberItem::Method(method) if method.name.as_str() == "m" => {
                        params.extend(
                            method.params.iter().map(|param| {
                                (param.name.as_str(), nullability_of(&param.type_ref))
                            }),
                        );
                    }
                    MemberItem::Method(method) => {
                        returns.push((
                            method.name.as_str(),
                            nullability_of(method.return_type.as_ref().unwrap()),
                        ));
                    }
                    _ => {}
                }
            }
            assert_eq!(
                fields,
                [
                    ("unannotated", Unknown),
                    ("nullable", nullable),
                    ("nonNull", non_null)
                ]
            );
            assert_eq!(
                returns,
                [
                    ("getUnannotated", Unknown),
                    ("getNullable", nullable),
                    ("getNonNull", non_null)
                ]
            );
            assert_eq!(
                params,
                [("p", Unknown), ("pn", nullable), ("pnn", non_null)]
            );
        }
    }

    #[test]
    fn java_method_type_param_list_names_every_param_not_just_the_first() {
        // Regression: a TYPE_PARAM past the first in a list (`<A, B>`'s `B`)
        // carries the separating whitespace as its own NAME node's leading
        // trivia, so naively taking the NAME node's first token (instead of
        // searching it for the IDENT) read `B`'s name as empty — every type
        // parameter after the first in any multi-param method or class list
        // silently lost its name, which then failed to match a bare reference
        // to it and fell through to `Error`.
        use crate::item_tree::{Item, MemberItem};
        let mut db = setup_db();
        let file_id = vlie_common::FileId::new(11);
        let src = r#"
            package test;
            class T {
                <A, B, C> void g(A a, B b, C c) {}
            }
        "#;
        let sf = SourceFile::new(
            &db,
            file_id,
            vlie_salsa::SourceText::from(src),
            ContentHash::of(src),
            Language::Java,
            smol_str::SmolStr::default(),
        );
        db.insert_file(file_id, sf);

        let tree = item_tree(&db, db.lookup_file(file_id).unwrap());
        let Item::Class(class) = &tree.items[0] else {
            panic!("expected a class item");
        };
        let Some(MemberItem::Method(g)) = class.members.first() else {
            panic!("expected method g");
        };
        let names: Vec<&str> = g.type_params.iter().map(|tp| tp.name.as_str()).collect();
        assert_eq!(names, ["A", "B", "C"]);
    }

    #[test]
    fn java_param_type_arguments_are_preserved() {
        // Regression: a generic parameter type `Box<U>` must retain its type
        // arguments through ItemTree extraction. The `TYPE_ARG_LIST`'s children
        // are `TYPE_ARG` wrapper nodes, not bare type nodes, so extraction must
        // descend one level. Without this, `Box<U>` erased to raw `Box`, which
        // starved the inference bound-set solver of invariant constraints.
        use crate::item_tree::{Item, MemberItem, TypeRef};
        let mut db = setup_db();
        let file_id = vlie_common::FileId::new(99);
        let src = r#"
            package test;
            class Box {}
            class A {}
            class C {
                <U> void g(Box<U> x, Box<A> y) {}
            }
        "#;
        let sf = SourceFile::new(
            &db,
            file_id,
            vlie_salsa::SourceText::from(src),
            ContentHash::of(src),
            Language::Java,
            smol_str::SmolStr::default(),
        );
        db.insert_file(file_id, sf);
        let tree = item_tree(&db, db.lookup_file(file_id).unwrap());

        let Item::Class(cls) = tree
            .items
            .iter()
            .find(|it| matches!(it, Item::Class(c) if c.name.as_ref().map(|n| n.as_str()) == Some("C")))
            .expect("class C")
        else {
            unreachable!()
        };
        let MemberItem::Method(g) = cls
            .members
            .iter()
            .find(|m| matches!(m, MemberItem::Method(m) if m.name.as_str() == "g"))
            .expect("method g")
        else {
            unreachable!()
        };

        fn single_arg_name(t: &TypeRef) -> &str {
            let TypeRef::Named { type_args, .. } = t else {
                panic!("expected Named, got {t:?}");
            };
            assert_eq!(type_args.len(), 1, "expected exactly one type argument");
            let TypeRef::Named { name, .. } = &type_args[0] else {
                panic!("expected Named type argument");
            };
            name.as_str()
        }

        assert_eq!(single_arg_name(&g.params[0].type_ref), "U");
        assert_eq!(single_arg_name(&g.params[1].type_ref), "A");
    }

    #[test]
    fn compact_constructor_tracks_components_but_backdates_body_edits() {
        use crate::item_tree::{Item, MemberItem, Modifiers};

        let mut db = setup_db();
        let file = vlie_common::FileId::new(1);
        let source: Arc<str> = "record R(int... xs) { R { int n = 1; } }".into();
        let sf = SourceFile::new(
            &db,
            file,
            vlie_salsa::SourceText::Loaded(source.clone()),
            ContentHash::of(&source),
            Language::Java,
            smol_str::SmolStr::default(),
        );
        db.insert_file(file, sf);

        let check = |tree: &ItemTree| {
            let Item::Class(record) = &tree.items[0] else {
                panic!("expected a record");
            };
            let mut constructors = record.members.iter().filter_map(|member| match member {
                MemberItem::Constructor(ctor) => Some(ctor),
                _ => None,
            });
            let ctor = constructors.next().unwrap();
            assert_ne!(ctor.ast_id, record.ast_id);
            assert_eq!(ctor.params, record.record_components);
            assert!(ctor.params[0].modifiers.contains(Modifiers::VARARG));
            assert!(constructors.next().is_none());
        };
        let original = item_tree(&db, sf).clone();
        check(&original);
        let header = file_header(&db, sf);

        let edited: Arc<str> = source.replace("1;", "2;").into();
        sf.set_text(&mut db)
            .to(vlie_salsa::SourceText::Loaded(edited.clone()));
        sf.set_content_hash(&mut db).to(ContentHash::of(&edited));
        assert_eq!(&original, item_tree(&db, sf));
        // A backdated tree keeps its dependent query's memoized allocation.
        assert!(Arc::ptr_eq(&header, &file_header(&db, sf)));

        let changed: Arc<str> = edited.replace("int...", "long...").into();
        sf.set_text(&mut db)
            .to(vlie_salsa::SourceText::Loaded(changed.clone()));
        sf.set_content_hash(&mut db).to(ContentHash::of(&changed));
        let updated = item_tree(&db, sf);
        assert_ne!(&original, updated);
        check(updated);
    }

    /// REQ-8130: an edit inside a Kotlin property initializer, delegate or accessor
    /// body leaves the item tree equal, so Salsa backdates it and its readers.
    #[test]
    fn kotlin_property_initializer_edits_backdate() {
        let mut db = setup_db();
        let file = vlie_common::FileId::new(1);
        let source: Arc<str> = "class C {\n    val a = compute(1)\n    const val B = 1 + 2\n    val d by lazy { 1 }\n    var e: Int = 0\n        get() = field + 1\n}\n".into();
        let sf = SourceFile::new(
            &db,
            file,
            vlie_salsa::SourceText::Loaded(source.clone()),
            ContentHash::of(&source),
            Language::Kotlin,
            smol_str::SmolStr::default(),
        );
        db.insert_file(file, sf);
        let original = item_tree(&db, sf).clone();
        let header = file_header(&db, sf);

        for (from, to) in [
            ("compute(1)", "compute(2, 3)"),
            ("1 + 2", "40 + 2"),
            ("lazy { 1 }", "lazy {\n        2\n    }"),
            ("field + 1", "field + 2"),
        ] {
            let edited: Arc<str> = source.replace(from, to).into();
            assert_ne!(edited, source, "{from}");
            sf.set_text(&mut db)
                .to(vlie_salsa::SourceText::Loaded(edited.clone()));
            sf.set_content_hash(&mut db).to(ContentHash::of(&edited));
            assert_eq!(&original, item_tree(&db, sf), "{from}");
            assert!(Arc::ptr_eq(&header, &file_header(&db, sf)), "{from}");
        }

        // A declaration edit does change the tree.
        let changed: Arc<str> = source.replace("val a =", "val a: Int =").into();
        sf.set_text(&mut db)
            .to(vlie_salsa::SourceText::Loaded(changed.clone()));
        sf.set_content_hash(&mut db).to(ContentHash::of(&changed));
        assert_ne!(&original, item_tree(&db, sf));
    }

    /// Adds `text` as file `id` of `language` and returns its item tree and
    /// import spans.
    fn add(
        db: &mut VlieDatabase,
        id: u32,
        language: Language,
        text: &str,
    ) -> (Arc<ItemTree>, Arc<[ImportSpan]>) {
        let file_id = vlie_common::FileId::new(id);
        let sf = SourceFile::new(
            &*db,
            file_id,
            vlie_salsa::SourceText::from(text),
            ContentHash::of(text),
            language,
            smol_str::SmolStr::default(),
        );
        db.insert_file(file_id, sf);
        (item_tree(&*db, sf).clone(), import_spans(&*db, sf))
    }

    /// Replaces file `id`'s text with `text` through the input setters, as
    /// an edit does, and returns its item tree and import spans.
    fn edit(db: &mut VlieDatabase, id: u32, text: &str) -> (Arc<ItemTree>, Arc<[ImportSpan]>) {
        let sf = db.lookup_file(vlie_common::FileId::new(id)).unwrap();
        sf.set_text(db).to(vlie_salsa::SourceText::from(text));
        sf.set_content_hash(db).to(ContentHash::of(text));
        (item_tree(&*db, sf).clone(), import_spans(&*db, sf))
    }

    /// A Java file whose first method's body is `body`, ahead of the
    /// annotated members, a defaulted annotation element, enum constants
    /// with arguments and a sibling class whose positions the body shifts.
    fn java_file(header: &str, body: &str) -> String {
        format!(
            "{header}package com.example;\n\
             import java.util.List;\n\
             import static java.lang.Math.max;\n\
             public class Foo {{\n\
             \x20 void first() {{ {body} }}\n\
             \x20 @Deprecated(since = \"9\") int second(@SuppressWarnings(\"x\") int p) {{ return p; }}\n\
             \x20 @SuppressWarnings({{\"a\", \"b\"}}) List<String> names;\n\
             }}\n\
             @interface Ann {{ Mode mode() default Mode.ON; }}\n\
             enum Mode {{ ON(1), OFF(2) {{ void f() {{}} }}; Mode(int v) {{}} void f() {{}} }}\n\
             interface Shape {{ double area(); default double twice() {{ return 2 * area(); }} }}\n"
        )
    }

    #[test]
    fn recovered_declarations_match_in_diet_and_full_parses() {
        // The class is still missing its closing brace in both documents.
        for (language, text) in [
            (
                Language::Java,
                "class C { void f() { int n = 1; } @Deprecated int g() { return 1; }",
            ),
            (
                Language::Kotlin,
                "class C { fun f() { val n = 1 }\n @Deprecated(\"old\") fun g(i: Int = 1) = i",
            ),
        ] {
            let mut db = setup_db();
            let (diet, _) = add(&mut db, 1, language, text);
            let file = db.lookup_file(diet.file).unwrap();
            let full = vlie_parser::queries::full_cst(&db, file);
            assert!(!full.errors.is_empty(), "expected recovery in {text}");
            let tree = extract_item_tree(diet.file, &full.cst(), language);
            assert_eq!(tree, *diet, "{text}");
            let [crate::Item::Class(class)] = &tree.items[..] else {
                panic!("expected a class in {text}");
            };
            assert_eq!(class.members.len(), 2, "{text}");
        }
    }

    #[test]
    fn item_tree_body_edit_no_change() {
        let mut db = setup_db();
        let (tree1, spans1) = add(&mut db, 6, Language::Java, &java_file("", "int x = 1;"));
        // The edit changes the first body's length, so every declaration
        // after it moves.
        let (tree2, spans2) = edit(
            &mut db,
            6,
            &java_file(
                "",
                "int x = 1;\n    String longer = \"a body twice as long\"; x++;",
            ),
        );
        assert_eq!(
            tree1, tree2,
            "a length-changing body edit leaves the item tree equal"
        );
        assert_eq!(spans1, spans2, "imports above the body stay where they are");
    }

    #[test]
    fn item_tree_trivia_edit_before_declarations_no_change() {
        let mut db = setup_db();
        let (tree1, spans1) = add(&mut db, 14, Language::Java, &java_file("", "int x = 1;"));
        // A comment above the package shifts every offset in the file,
        // imports included.
        let (tree2, spans2) = edit(
            &mut db,
            14,
            &java_file("/* a license header */\n\n", "int x = 1;"),
        );
        assert_eq!(tree1, tree2, "a trivia edit leaves the item tree equal");
        assert_ne!(
            spans1, spans2,
            "the imports moved, which only their spans record"
        );
        let shift = text_size::TextSize::of("/* a license header */\n\n");
        for (before, after) in spans1.iter().zip(spans2.iter()) {
            assert_eq!(after.span, before.span + shift);
            assert_eq!(after.selected_at, before.selected_at + shift);
        }
    }

    /// A documented file whose members' comments are `first` and `second`
    /// and whose `g` carries `tag`.
    fn documented(first: &str, second: &str, tag: &str) -> String {
        format!(
            "package p;\n\
             import java.util.List;\n\
             {first}\n\
             public class Foo {{\n\
             \x20 {second}\n\
             \x20 @Deprecated(since = \"9\") int f(@SuppressWarnings(\"x\") int p) {{ return p; }}\n\
             \x20 /** Gets.{tag} */\n\
             \x20 List<String> g() {{ return null; }}\n\
             }}\n"
        )
    }

    #[test]
    fn item_tree_doc_comment_edit_no_change() {
        let mut db = setup_db();
        let (tree1, spans1) = add(&mut db, 17, Language::Java, &documented("", "", ""));
        let file = db.lookup_file(vlie_common::FileId::new(17)).unwrap();
        let header = file_header(&db, file);
        // Doc comments above the class and above its members change the
        // length of the file before every declaration, and the
        // declarations' positions with it.
        let (tree2, spans2) = edit(
            &mut db,
            17,
            &documented(
                "/** The class, with a much longer description. */",
                "/// A markdown line.\n  /// And another.",
                " Longer text.",
            ),
        );
        assert_eq!(
            tree1, tree2,
            "a comment-only edit leaves the item tree equal"
        );
        assert_eq!(spans1, spans2, "the imports sit above every comment");
        assert!(Arc::ptr_eq(&header, &file_header(&db, file)));
    }

    #[test]
    fn item_tree_deprecated_doc_tag_edit_changes() {
        let mut db = setup_db();
        let (tree1, _) = add(&mut db, 18, Language::Java, &documented("", "", ""));
        let (tree2, _) = edit(&mut db, 18, &documented("", "", "\n * @deprecated Use f."));
        assert_ne!(tree1, tree2, "`@deprecated` toggles `DEPRECATED_BY_DOC`");
        let (tree3, _) = edit(&mut db, 18, &documented("", "", ""));
        assert_eq!(tree1, tree3);
    }

    #[test]
    fn import_spans_pair_with_the_item_tree_imports() {
        let mut db = setup_db();
        let text = "package p;\n\
                    import a.b.C;\n\
                    import a.b.*;\n\
                    import foo.;\n\
                    import static a.b.C.m;\n\
                    import static a.b.C.*;\n\
                    import module java.base;\n";
        let (tree, spans) = add(&mut db, 15, Language::Java, text);
        // `import foo.;` names nothing, so neither holds it.
        assert_eq!(tree.imports.len(), 5);
        assert_eq!(spans.len(), tree.imports.len());
        let written: Vec<&str> = spans
            .iter()
            .map(|s| text[usize::from(s.span.start())..usize::from(s.span.end())].trim_start())
            .collect();
        assert_eq!(
            written,
            [
                "import a.b.C;",
                "import a.b.*;",
                "import static a.b.C.m;",
                "import static a.b.C.*;",
                "import module java.base;",
            ]
        );
        // javac reports at the `.` before a single-type import's last name.
        assert_eq!(&text[usize::from(spans[0].selected_at)..][..2], ".C");
        assert_eq!(spans[1].selected_at, spans[1].span.start());

        let kotlin = "package p\nimport a.b.C as D\nimport a.b.*\n";
        let (tree, spans) = add(&mut db, 16, Language::Kotlin, kotlin);
        assert_eq!(spans.len(), tree.imports.len());
        assert_eq!(spans.len(), 2);
        assert_eq!(
            kotlin[usize::from(spans[0].span.start())..usize::from(spans[0].span.end())]
                .trim_start(),
            "import a.b.C as D"
        );
    }

    #[test]
    fn item_tree_structural_edit_changes() {
        let mut db = setup_db();
        let file_id = vlie_common::FileId::new(7);
        let content1: Arc<str> = Arc::from("package com.example; public class Foo { int x; }");

        let sf = SourceFile::new(
            &db,
            file_id,
            vlie_salsa::SourceText::Loaded(content1.clone()),
            ContentHash::of(&content1),
            Language::Java,
            smol_str::SmolStr::default(),
        );
        db.insert_file(file_id, sf);

        let tree1 = item_tree(&db, db.lookup_file(file_id).unwrap()).clone();
        assert_eq!(tree1.items.len(), 1);

        let content2: Arc<str> =
            Arc::from("package com.example; public class Foo { int x; int y; }");
        let sf = db.lookup_file(file_id).unwrap();
        sf.set_text(&mut db)
            .to(vlie_salsa::SourceText::Loaded(content2.clone()));
        sf.set_content_hash(&mut db).to(ContentHash::of(&content2));

        let tree2 = item_tree(&db, db.lookup_file(file_id).unwrap()).clone();

        assert_ne!(tree1, tree2, "ItemTree should differ after structural edit");
    }

    /// A Kotlin file whose first function's body is `body` and whose second
    /// function's expression body is `expression`, ahead of annotated and
    /// defaulted declarations, a delegated and a `const` property, enum
    /// entries with arguments and a sibling class.
    fn kotlin_file(body: &str, expression: &str) -> String {
        format!(
            "package com.example\n\
             import kotlin.math.max\n\
             class Foo(@field:Deprecated(\"old\") val a: Int = 1, var b: String = \"b\") {{\n\
             \x20 fun first() {{ {body} }}\n\
             \x20 fun second() = {expression}\n\
             \x20 @Deprecated(\"use other\") fun third(x: Int = 2, y: Int) {{}}\n\
             \x20 val lazyValue by lazy {{ 1 }}\n\
             }}\n\
             const val LIMIT = 10\n\
             annotation class Ann(val mode: Mode = Mode.ON)\n\
             enum class Mode(val v: Int) {{ ON(1), OFF(2) {{ fun f() {{}} }} }}\n\
             interface Shape {{ fun area(): Double; fun twice() = 2 * area() }}\n"
        )
    }

    #[test]
    fn item_tree_kotlin_body_edit_no_change() {
        let mut db = setup_db();
        let (tree1, spans1) = add(&mut db, 8, Language::Kotlin, &kotlin_file("val x = 1", "1"));
        // Both a block body and an expression body change length, so every
        // declaration after them moves.
        let (tree2, spans2) = edit(
            &mut db,
            8,
            &kotlin_file(
                "val x = 1\n    val longer = \"a body twice as long\"\n    println(x)",
                "listOf(1, 2, 3).sum()",
            ),
        );
        assert_eq!(
            tree1, tree2,
            "a length-changing Kotlin body edit leaves the item tree equal"
        );
        assert_eq!(spans1, spans2, "imports above the body stay where they are");
    }

    #[test]
    fn kotlin_function_context_params_are_collected() {
        use crate::item_tree::Item;

        let mut db = setup_db();
        let file_id = vlie_common::FileId::new(9);
        let src = "context(logger: Logger, other: Registry) fun f() {}";
        let sf = SourceFile::new(
            &db,
            file_id,
            vlie_salsa::SourceText::from(src),
            ContentHash::of(src),
            Language::Kotlin,
            smol_str::SmolStr::default(),
        );
        db.insert_file(file_id, sf);

        let tree = item_tree(&db, db.lookup_file(file_id).unwrap());
        let Item::Function(f) = &tree.items[0] else {
            panic!("expected a function item");
        };
        assert_eq!(f.context_params.len(), 2);
        assert_eq!(f.context_params[0].name.as_str(), "logger");
        assert_eq!(f.context_params[1].name.as_str(), "other");
        assert_eq!(
            f.params.len(),
            0,
            "context params must not leak into params"
        );
    }

    #[test]
    fn kotlin_property_context_params_are_collected() {
        use crate::item_tree::Item;

        let mut db = setup_db();
        let file_id = vlie_common::FileId::new(10);
        let src = "context(logger: Logger) val x: Int = 1";
        let sf = SourceFile::new(
            &db,
            file_id,
            vlie_salsa::SourceText::from(src),
            ContentHash::of(src),
            Language::Kotlin,
            smol_str::SmolStr::default(),
        );
        db.insert_file(file_id, sf);

        let tree = item_tree(&db, db.lookup_file(file_id).unwrap());
        let Item::Property(p) = &tree.items[0] else {
            panic!("expected a property item");
        };
        assert_eq!(p.context_params.len(), 1);
        assert_eq!(p.context_params[0].name.as_str(), "logger");
    }

    #[test]
    fn kotlin_function_without_context_clause_has_no_context_params() {
        use crate::item_tree::Item;

        let mut db = setup_db();
        let file_id = vlie_common::FileId::new(11);
        let src = "fun f(x: Int) {}";
        let sf = SourceFile::new(
            &db,
            file_id,
            vlie_salsa::SourceText::from(src),
            ContentHash::of(src),
            Language::Kotlin,
            smol_str::SmolStr::default(),
        );
        db.insert_file(file_id, sf);

        let tree = item_tree(&db, db.lookup_file(file_id).unwrap());
        let Item::Function(f) = &tree.items[0] else {
            panic!("expected a function item");
        };
        assert!(f.context_params.is_empty());
        assert_eq!(f.params.len(), 1);
    }

    #[test]
    fn kotlin_legacy_unnamed_context_receiver_is_not_collected_as_a_bogus_param() {
        use crate::item_tree::Item;

        // `context(Logger)` (no `name:`) is the legacy, never-stabilized
        // context-receiver syntax, not a stable Kotlin 2.4+ context
        // parameter. It must not be lowered into a `ParamItem` named
        // "Logger" with `TypeRef::Error` — it must be skipped entirely.
        let mut db = setup_db();
        let file_id = vlie_common::FileId::new(12);
        let src = "context(Logger) fun f() {}";
        let sf = SourceFile::new(
            &db,
            file_id,
            vlie_salsa::SourceText::from(src),
            ContentHash::of(src),
            Language::Kotlin,
            smol_str::SmolStr::default(),
        );
        db.insert_file(file_id, sf);

        let tree = item_tree(&db, db.lookup_file(file_id).unwrap());
        let Item::Function(f) = &tree.items[0] else {
            panic!("expected a function item");
        };
        assert!(
            f.context_params.is_empty(),
            "legacy unnamed context receivers must be skipped, not modeled as a bogus param"
        );
    }

    #[test]
    fn kotlin_mixed_legacy_and_stable_context_receivers_keep_only_the_stable_one() {
        use crate::item_tree::Item;

        let mut db = setup_db();
        let file_id = vlie_common::FileId::new(13);
        let src = "context(Logger, other: Registry) fun f() {}";
        let sf = SourceFile::new(
            &db,
            file_id,
            vlie_salsa::SourceText::from(src),
            ContentHash::of(src),
            Language::Kotlin,
            smol_str::SmolStr::default(),
        );
        db.insert_file(file_id, sf);

        let tree = item_tree(&db, db.lookup_file(file_id).unwrap());
        let Item::Function(f) = &tree.items[0] else {
            panic!("expected a function item");
        };
        assert_eq!(f.context_params.len(), 1);
        assert_eq!(f.context_params[0].name.as_str(), "other");
    }

    #[test]
    fn compact_unit_collects_member_types_and_implicit_permits() {
        use crate::item_tree::{Item, MemberItem, TypeRef};

        let mut db = setup_db();
        let file_id = vlie_common::FileId::new(14);
        let src = r#"
            record Point(int x, int y) {}
            sealed interface Shape {}
            final class Circle implements Shape {}
            void main() {}
            class Helper {}
        "#;
        let sf = SourceFile::new(
            &db,
            file_id,
            vlie_salsa::SourceText::from(src),
            ContentHash::of(src),
            Language::Java,
            smol_str::SmolStr::new("/w/Script.java"),
        );
        db.insert_file(file_id, sf);

        let tree = item_tree(&db, db.lookup_file(file_id).unwrap());
        assert_eq!(tree.items.len(), 1, "one implicit class wraps all members");
        let Item::Class(implicit) = &tree.items[0] else {
            panic!("expected implicit Item::Class");
        };
        assert_eq!(implicit.name.as_ref().map(|n| n.as_str()), Some("Script"));

        let nested_names: Vec<&str> = implicit
            .members
            .iter()
            .filter_map(|m| match m {
                MemberItem::Nested(c) => c.name.as_ref().map(|n| n.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(nested_names, ["Point", "Shape", "Circle", "Helper"]);

        let shape = implicit
            .members
            .iter()
            .find_map(|m| match m {
                MemberItem::Nested(c) if c.name.as_ref().map(|n| n.as_str()) == Some("Shape") => {
                    Some(c)
                }
                _ => None,
            })
            .expect("nested Shape");
        assert_eq!(shape.permits.len(), 1);
        let TypeRef::Named {
            qualifier, name, ..
        } = &shape.permits[0]
        else {
            panic!("expected Named permit, got {:?}", shape.permits[0]);
        };
        assert_eq!(
            qualifier.iter().map(|n| n.as_str()).collect::<Vec<_>>(),
            ["Script"]
        );
        assert_eq!(name.as_str(), "Circle");
    }

    #[test]
    fn module_info_collects_all_directives() {
        use crate::item_tree::{Item, Modifiers, PackageName, TypeRef};

        let dot_pkg =
            |p: &PackageName| p.0.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(".");
        let dot_ref = |t: &TypeRef| match t {
            TypeRef::Named {
                qualifier, name, ..
            } => qualifier
                .iter()
                .map(|n| n.as_str())
                .chain(std::iter::once(name.as_str()))
                .collect::<Vec<_>>()
                .join("."),
            other => panic!("expected Named TypeRef, got {other:?}"),
        };

        let mut db = setup_db();
        let file_id = vlie_common::FileId::new(15);
        let src = r#"
            open module com.example.app {
                requires java.sql;
                requires static transitive com.example.api;
                exports com.example.pub;
                exports com.example.internal to com.example.friend, com.example.test;
                opens com.example.model to com.example.orm;
                uses com.example.spi.Service;
                provides com.example.spi.Service with com.example.impl.DefaultService;
            }
        "#;
        let sf = SourceFile::new(
            &db,
            file_id,
            vlie_salsa::SourceText::from(src),
            ContentHash::of(src),
            Language::Java,
            smol_str::SmolStr::new("/w/module-info.java"),
        );
        db.insert_file(file_id, sf);

        let tree = item_tree(&db, db.lookup_file(file_id).unwrap());
        let Item::Module(m) = &tree.items[0] else {
            panic!("expected Item::Module");
        };
        assert_eq!(m.name.as_str(), "com.example.app");
        assert_eq!(m.requires.len(), 2);
        assert_eq!(dot_pkg(&m.requires[0].module_name), "java.sql");
        assert!(!m.requires[0].modifiers.contains(Modifiers::TRANSITIVE));
        assert!(!m.requires[0].modifiers.contains(Modifiers::STATIC));
        assert_eq!(dot_pkg(&m.requires[1].module_name), "com.example.api");
        assert!(m.requires[1].modifiers.contains(Modifiers::TRANSITIVE));
        assert!(m.requires[1].modifiers.contains(Modifiers::STATIC));

        assert_eq!(m.exports.len(), 2);
        assert_eq!(dot_pkg(&m.exports[0].package), "com.example.pub");
        assert!(m.exports[0].to.is_empty());
        assert_eq!(dot_pkg(&m.exports[1].package), "com.example.internal");
        assert_eq!(
            m.exports[1].to.iter().map(dot_pkg).collect::<Vec<_>>(),
            ["com.example.friend", "com.example.test"]
        );

        assert_eq!(m.opens.len(), 1);
        assert_eq!(dot_pkg(&m.opens[0].package), "com.example.model");
        assert_eq!(
            m.opens[0].to.iter().map(dot_pkg).collect::<Vec<_>>(),
            ["com.example.orm"]
        );

        assert_eq!(m.uses.len(), 1);
        assert_eq!(dot_ref(&m.uses[0]), "com.example.spi.Service");

        assert_eq!(m.provides.len(), 1);
        assert_eq!(dot_ref(&m.provides[0].service), "com.example.spi.Service");
        assert_eq!(
            m.provides[0].impls.iter().map(dot_ref).collect::<Vec<_>>(),
            ["com.example.impl.DefaultService"]
        );
    }

    #[test]
    fn adopt_shared_item_tree_rebases_file_id_and_matches_fresh_parse() {
        let src = "package p;\npublic class Alpha { void run() {} }\n";
        let hash = ContentHash::of(src);

        let mut db_a = VlieDatabase::new();
        let file_a = vlie_common::FileId::new(1);
        let sf_a = SourceFile::new(
            &db_a,
            file_a,
            vlie_salsa::SourceText::from(src),
            hash,
            Language::Java,
            smol_str::SmolStr::new("/a/src/p/Alpha.java"),
        );
        db_a.insert_file(file_a, sf_a);
        let tree_a = item_tree(&db_a, sf_a).clone();

        let mut db_b = VlieDatabase::new();
        let file_b = vlie_common::FileId::new(7);
        let sf_b = SourceFile::new(
            &db_b,
            file_b,
            vlie_salsa::SourceText::from(src),
            hash,
            Language::Java,
            smol_str::SmolStr::new("/b/src/p/Alpha.java"),
        );
        db_b.insert_file(file_b, sf_b);
        let fresh_b = item_tree(&db_b, sf_b).clone();

        let adopted = adopt_shared_item_tree(
            Arc::clone(&tree_a),
            file_b,
            Language::Java,
            "/b/src/p/Alpha.java",
        );
        assert!(!Arc::ptr_eq(&tree_a, &adopted));
        assert_eq!(adopted.file, file_b);
        assert_eq!(*adopted, *fresh_b);
    }

    #[test]
    fn adopt_shared_item_tree_renames_java_compact_file_implicit_class_and_matches_fresh_parse() {
        let src = "void main() {}\n";
        let hash = ContentHash::of(src);

        let mut db_a = VlieDatabase::new();
        let file_a = vlie_common::FileId::new(0);
        let sf_a = SourceFile::new(
            &db_a,
            file_a,
            vlie_salsa::SourceText::from(src),
            hash,
            Language::Java,
            smol_str::SmolStr::new("/a/Hello.java"),
        );
        db_a.insert_file(file_a, sf_a);
        let tree_a = item_tree(&db_a, sf_a).clone();

        let mut db_b = VlieDatabase::new();
        let file_b = vlie_common::FileId::new(0);
        let sf_b = SourceFile::new(
            &db_b,
            file_b,
            vlie_salsa::SourceText::from(src),
            hash,
            Language::Java,
            smol_str::SmolStr::new("/b/Greeting.java"),
        );
        db_b.insert_file(file_b, sf_b);
        let fresh_b = item_tree(&db_b, sf_b).clone();

        let adopted = adopt_shared_item_tree(
            Arc::clone(&tree_a),
            file_b,
            Language::Java,
            "/b/Greeting.java",
        );
        assert!(!Arc::ptr_eq(&tree_a, &adopted));
        assert_eq!(*adopted, *fresh_b);
        let crate::Item::Class(class) = &adopted.items[0] else {
            panic!("expected implicit compact-file class");
        };
        assert_eq!(
            class.name.as_ref().map(crate::Name::as_str),
            Some("Greeting")
        );
    }

    #[test]
    fn item_tree_replaces_unread_permits_clause_below_release_17() {
        use std::collections::BTreeMap;
        use vlie_common::{JavaVersion, TargetVersions};

        let src = r#"
sealed class Shape permits Circle {}
final class Circle extends Shape {}
final class Square extends Shape {}
"#;
        let mut db = setup_db();
        let file_id = vlie_common::FileId::new(40);
        let sf = SourceFile::new(
            &db,
            file_id,
            vlie_salsa::SourceText::from(src),
            ContentHash::of(src),
            Language::Java,
            smol_str::SmolStr::new("/w/Shape.java"),
        );
        db.insert_file(file_id, sf);

        let permits_of = |db: &VlieDatabase| -> Vec<String> {
            let tree = item_tree(db, sf);
            let crate::Item::Class(shape) = &tree.items[0] else {
                panic!("expected Shape class");
            };
            shape
                .permits
                .iter()
                .map(|p| match p {
                    crate::TypeRef::Named { name, .. } => name.as_str().to_string(),
                    other => panic!("expected Named permit, got {other:?}"),
                })
                .collect()
        };

        // Release 16 on JDK 25: permits clause isn't parsed, so implied
        // subtypes of the compilation unit replace the written clause.
        let v16_on_25 = vlie_salsa::LanguageVersions::new(
            &db,
            BTreeMap::new(),
            TargetVersions {
                java: JavaVersion::V16,
                java_compiler: JavaVersion::V25,
                ..TargetVersions::default()
            },
        );
        db.set_language_versions(v16_on_25);
        assert_eq!(permits_of(&db), vec!["Circle", "Square"]);

        // Release 16 on JDK 16 (compiler's own preview release): written
        // permits clause is parsed and preserved.
        let v16_on_16 = vlie_salsa::LanguageVersions::new(
            &db,
            BTreeMap::new(),
            TargetVersions {
                java: JavaVersion::V16,
                java_compiler: JavaVersion::V16,
                ..TargetVersions::default()
            },
        );
        db.set_language_versions(v16_on_16);
        assert_eq!(permits_of(&db), vec!["Circle"]);

        // Release 17 on JDK 25: written permits clause is parsed and preserved.
        let v17_on_25 = vlie_salsa::LanguageVersions::new(
            &db,
            BTreeMap::new(),
            TargetVersions {
                java: JavaVersion::V17,
                java_compiler: JavaVersion::V25,
                ..TargetVersions::default()
            },
        );
        db.set_language_versions(v17_on_25);
        assert_eq!(permits_of(&db), vec!["Circle"]);
    }
}
