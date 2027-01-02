// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The symbols of a library document by their place in its text.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_hir_queries::{DefKind, MemberId};
use vlie_item_tree::{ClassItem, FileAstId, Item, ItemTree, MemberItem};
use vlie_parse_queries::SyntaxToken;
use vlie_salsa::{Db, TypeId};

use super::matching::Declarations;
use super::{LibraryDocument, Parsed, archive_index, facade, stub_of, symbol_of, type_in_archive};

/// The symbol the name at `offset` in a library document declares or
/// names, with the name's range: a declaration's own name is its type or
/// member, and a type name in a header or an import is the type it names.
///
/// Names inside a source document's bodies name nothing, because a library
/// body isn't analyzed.
pub fn library_symbol_at<'db>(
    db: &'db dyn Db,
    document: &LibraryDocument,
    offset: TextSize,
) -> Option<(DefKind<'db>, TextRange)> {
    let jar_index = archive_index(db, &document.archive)?;
    let parsed = Parsed::of(document);
    let token = crate::navigation::identifier_at(&parsed.root, offset)?;
    let package = parsed.package();
    let symbol = declared_at(db, jar_index, document, &parsed, &token).or_else(|| {
        let kotlin = document.language == Language::Kotlin;
        named_at(db, jar_index, &package, &parsed, &token, kotlin).map(DefKind::Type)
    })?;
    Some((symbol, token.text_range()))
}

/// The types, functions, properties and fields a library document declares,
/// each with the range of its name, in the order of the text. It parses the
/// document once for consumers that need every declaration, such as lenses.
pub fn declaration_symbols<'db>(
    db: &'db dyn Db,
    document: &LibraryDocument,
) -> Vec<(DefKind<'db>, TextRange)> {
    let Some(jar_index) = archive_index(db, &document.archive) else {
        return Vec::new();
    };
    let parsed = Parsed::of(document);
    let package = parsed.package();
    let mut declared = facade::symbols(db, jar_index, document, &parsed);
    for (class, path) in classes(&parsed.tree) {
        db.unwind_if_revision_cancelled();
        declared.extend(class_symbols(
            db, jar_index, &package, class, &path, &parsed,
        ));
    }
    let mut out: Vec<_> = declared
        .into_iter()
        .filter(|(_, symbol)| !matches!(symbol, DefKind::TypeAlias(_)))
        .filter_map(|(ast_id, symbol)| Some((symbol, parsed.name(ast_id)?.text_range())))
        .collect();
    // A stable sort: of the members one declaration stands for, as a
    // property and its accessor, the first is its symbol.
    out.sort_by_key(|(_, range)| range.start());
    out.dedup_by_key(|(_, range)| *range);
    out
}

/// The named classes of `tree`, nested ones included, each with its name and
/// those of the classes around it, outermost first.
fn classes(tree: &ItemTree) -> Vec<(&ClassItem, Vec<SmolStr>)> {
    let mut pending: Vec<(&ClassItem, Vec<SmolStr>)> = tree
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Class(class) => Some((class.as_ref(), Vec::new())),
            _ => None,
        })
        .collect();
    let mut out = Vec::new();
    while let Some((class, mut path)) = pending.pop() {
        let Some(name) = class.name.as_ref() else {
            continue;
        };
        path.push(name.as_str().into());
        for member in &class.members {
            if let MemberItem::Nested(nested) = member {
                pending.push((nested.as_ref(), path.clone()));
            }
        }
        out.push((class, path));
    }
    out
}

/// The type `class` declares, whose name and those around it are `path`, and
/// its members, each with its declaration.
fn class_symbols<'db>(
    db: &'db dyn Db,
    jar_index: u32,
    package: &str,
    class: &ClassItem,
    path: &[SmolStr],
    parsed: &Parsed,
) -> Vec<(FileAstId, DefKind<'db>)> {
    let Some(owner) = type_in_archive(db, jar_index, package, path) else {
        return Vec::new();
    };
    let mut out = vec![(class.ast_id, DefKind::Type(owner))];
    if let Some(stub) = stub_of(db, jar_index, owner) {
        let declarations = Declarations::of_class(
            class,
            parsed.from_source,
            parsed.language,
            (!parsed.from_source).then(|| parsed.package()),
        );
        out.extend((0..).zip(&stub.members).filter_map(|(index, member)| {
            let symbol = symbol_of(MemberId::new(owner, index), member);
            Some((declarations.of(member)?.ast_id(), symbol))
        }));
    }
    if let Some(view) = vlie_declaration_index::ClassViewKey::of_archive(db, jar_index) {
        out.extend(class.members.iter().filter_map(|member| {
            let MemberItem::TypeAlias(alias) = member else {
                return None;
            };
            let found = vlie_declarations_kotlin::declared_type_alias(
                db,
                view,
                owner,
                alias.name.as_str(),
            )?;
            Some((alias.ast_id, DefKind::TypeAlias(found)))
        }));
    }
    out
}

/// The type or member whose own name `token` is.
fn declared_at<'db>(
    db: &'db dyn Db,
    jar_index: u32,
    document: &LibraryDocument,
    parsed: &Parsed,
    token: &SyntaxToken,
) -> Option<DefKind<'db>> {
    let range = token.text_range();
    let holds = |node: &vlie_parse_queries::SyntaxNode| node.text_range().contains_range(range);
    let ast_id = (0..)
        .map(FileAstId)
        .zip(&parsed.nodes)
        .filter(|(_, node)| holds(node))
        .filter(|(id, _)| parsed.name(*id).is_some_and(|name| name == *token))
        .min_by_key(|(_, node)| node.text_range().len())?
        .0;
    let class = classes(&parsed.tree)
        .into_iter()
        .filter_map(|(class, path)| {
            let node = parsed.nodes.get(class.ast_id.0 as usize)?;
            holds(node).then(|| (node.text_range().len(), class, path))
        })
        .min_by_key(|(length, ..)| *length);
    let declared = match class {
        Some((_, class, path)) => {
            class_symbols(db, jar_index, &parsed.package(), class, &path, parsed)
        }
        None => facade::symbols(db, jar_index, document, parsed),
    };
    declared
        .into_iter()
        .find_map(|(id, symbol)| (id == ast_id).then_some(symbol))
}

/// The type the qualified name around `token` names, up to `token`, in a
/// header or an import of the document.
fn named_at<'db>(
    db: &'db dyn Db,
    jar_index: u32,
    package: &str,
    parsed: &Parsed,
    token: &SyntaxToken,
    kotlin: bool,
) -> Option<TypeId<'db>> {
    use crate::navigation::{is_name_reference, is_type_arguments, name_segments};
    let outer = token
        .parent_ancestors()
        .take_while(|n| !is_type_arguments(n.kind()))
        .filter(|n| is_name_reference(n.kind()))
        .last()?;
    let segments: Vec<SmolStr> = name_segments(&outer)
        .into_iter()
        .take_while(|t| t.text_range().start() <= token.text_range().start())
        .map(|t| SmolStr::new(vlie_parse_queries::identifier_name(t.text())))
        .collect();
    let scope = Scope {
        jar_index,
        package,
        tree: &parsed.tree,
        enclosing: crate::navigation::enclosing_class_path(token),
        kotlin,
    };
    let (first, rest) = segments.split_first()?;
    match scope.simple(db, first) {
        Some(tid) => nested(db, tid, rest),
        None => qualified(db, &segments),
    }
}

/// What a simple type name in a library document can name.
struct Scope<'a> {
    jar_index: u32,
    package: &'a str,
    tree: &'a ItemTree,
    /// The names of the classes around the name, outermost first.
    enclosing: Vec<SmolStr>,
    kotlin: bool,
}

impl Scope<'_> {
    /// The type `name` names: an enclosing class or a class nested in one,
    /// innermost first, then a single-type import, the document's package,
    /// an on-demand import and the language's default imports, in the order
    /// JLS §6.4.1 shadows them.
    fn simple<'db>(&self, db: &'db dyn Db, name: &str) -> Option<TypeId<'db>> {
        for depth in (1..=self.enclosing.len()).rev() {
            let path = &self.enclosing[..depth];
            let Some(outer) = type_in_archive(db, self.jar_index, self.package, path) else {
                continue;
            };
            if path.last().is_some_and(|last| last == name) {
                return Some(outer);
            }
            if let Some(inner) = vlie_declaration_index::declared_nested_type_id(db, outer, name) {
                return Some(inner);
            }
        }
        for import in self.tree.imports.iter() {
            if let vlie_item_tree::ImportItem::Named { path, alias, .. } = import
                && alias
                    .as_ref()
                    .or(path.last())
                    .is_some_and(|n| n.as_str() == name)
            {
                let segments: Vec<SmolStr> =
                    path.iter().map(|n| SmolStr::new(n.as_str())).collect();
                return qualified(db, &segments);
            }
        }
        if let Some(tid) = vlie_declaration_index::classpath_type_id(db, self.package, name) {
            return Some(tid);
        }
        let on_demand = self.tree.imports.iter().filter_map(|import| match import {
            vlie_item_tree::ImportItem::Star { path, .. } => Some(
                path.iter()
                    .map(|n| n.as_str())
                    .collect::<Vec<_>>()
                    .join("."),
            ),
            _ => None,
        });
        let defaults: &[&str] = if self.kotlin {
            vlie_salsa::target_platform_of(db, self.tree.file).kotlin_imports()
        } else {
            &["java.lang"]
        };
        on_demand
            .chain(defaults.iter().map(|p| (*p).to_owned()))
            .find_map(|package| vlie_declaration_index::classpath_type_id(db, &package, name))
    }
}

/// The type a fully qualified name names: the package is the longest
/// prefix that leads to a class, and the names after the class are nested
/// in it.
fn qualified<'db>(db: &'db dyn Db, segments: &[SmolStr]) -> Option<TypeId<'db>> {
    (1..segments.len()).rev().find_map(|split| {
        let package = segments[..split].join(".");
        let top = vlie_declaration_index::classpath_type_id(db, &package, &segments[split])?;
        nested(db, top, &segments[split + 1..])
    })
}

/// The type the names `path` lead to from `outer`, each nested in the last.
fn nested<'db>(db: &'db dyn Db, outer: TypeId<'db>, path: &[SmolStr]) -> Option<TypeId<'db>> {
    path.iter().try_fold(outer, |tid, name| {
        vlie_declaration_index::declared_nested_type_id(db, tid, name)
    })
}
