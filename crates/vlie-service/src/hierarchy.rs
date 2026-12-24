// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declaration, the type hierarchy and the call hierarchy (ADR-0446), read
//! from results the core already has: the multiplatform index, the types'
//! own supertypes and their reverse edges, and find references.

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_common::FileId;
use vlie_def::{DeclKind, MemberDeclKind};
use vlie_hir::{DefKind, Expr};
use vlie_parser::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, FqName, SourceFile, TypeId};

use crate::navigation::{
    Destination, NavTarget, declaration_named, declared_here, def_location, def_name, def_target,
    destination, header_name, identifier_at, location_target, symbol_at, type_decl,
};
use crate::references::{ReferenceKind, file_references, find_references};
use crate::structure::SymbolKind;

/// The declaration of the name at `offset`: the `expect` declaration for a
/// Kotlin `actual`, and the definition otherwise (REQ-9834).
pub fn declaration(db: &dyn Db, file: SourceFile, offset: TextSize) -> Vec<Destination> {
    if db.availability() < vlie_salsa::AvailabilityLevel::FullyParsed {
        return Vec::new();
    }
    let symbol = symbol_at(db, file, offset);
    // A Kotlin top-level `actual` has no symbol yet, but its own name has a
    // location.
    let location = symbol
        .as_ref()
        .and_then(|s| def_location(db, s))
        .or_else(|| {
            let parse = vlie_parser::queries::full_cst(db, file);
            let root = SyntaxNode::new_root(parse.green().clone());
            let token = identifier_at(&root, offset)?;
            declaration_named(db, file, &token).map(|(location, _)| location)
        });
    if let Some(location) = location {
        let index = vlie_def::expect_actual::workspace_expect_actual_index(db);
        let actual = index.iter().find(|d| {
            !d.is_expect
                && vlie_salsa::same_declaring_file(db, d.file, location.file)
                && d.ast_id == location.ast_id
        });
        if let Some(actual) = actual {
            let expects: Vec<Destination> = index
                .iter()
                .filter(|d| actual.fulfills(d))
                .filter_map(|d| location_target(db, d.file, d.ast_id))
                .map(Destination::Workspace)
                .collect();
            if !expects.is_empty() {
                return expects;
            }
        }
    }
    symbol
        .and_then(|s| destination(db, Some(file.file_id(db)), &s))
        .into_iter()
        .collect()
}

/// One entry of a type or call hierarchy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HierarchyItem {
    /// The name the editor shows.
    pub name: SmolStr,
    /// What it declares.
    pub kind: SymbolKind,
    /// The qualified name of the type that holds it, or its package.
    pub detail: SmolStr,
    /// Where it is declared: in a workspace file, or in a library class's
    /// document (ADR-0448).
    pub target: Destination,
    /// Its identity, which a later request resolves it from (ADR-0455), or
    /// `None` for an anonymous class, which has no name to resolve and
    /// which only its `new` expression's position names.
    pub symbol: Option<crate::symbol::SymbolId>,
}

/// The type the name at `offset` declares or names, or the anonymous class
/// whose `new` expression holds `offset` when no name does.
pub fn type_at<'db>(db: &'db dyn Db, file: SourceFile, offset: TextSize) -> Option<TypeId<'db>> {
    if db.availability() < vlie_salsa::AvailabilityLevel::FullyParsed {
        return None;
    }
    match symbol_at(db, file, offset) {
        Some(DefKind::Type(tid)) => Some(tid),
        _ => anonymous_at(db, file, offset),
    }
}

/// The anonymous class whose `new` expression most closely holds `offset`.
pub fn anonymous_at<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    offset: TextSize,
) -> Option<TypeId<'db>> {
    let mut best: Option<(TextRange, TypeId<'db>)> = None;
    for func in crate::navigation::file_bodies(db, file) {
        let body = vlie_hir::function_body(db, func);
        for (ptr, &expr) in body.source_map.expr_map.iter() {
            let Expr::NewAnonymous {
                anonymous_type_id, ..
            } = &body.body.exprs[expr]
            else {
                continue;
            };
            let holds = ptr.range.contains(offset) || ptr.range.end() == offset;
            if holds && best.as_ref().is_none_or(|(r, _)| ptr.range.len() < r.len()) {
                best = Some((ptr.range, *anonymous_type_id));
            }
        }
    }
    best.map(|(_, tid)| tid)
}

/// The hierarchy entry of type `tid`, in the workspace or a library.
pub fn type_item(db: &dyn Db, tid: TypeId<'_>) -> Option<HierarchyItem> {
    let fqn = tid.fqn(db);
    if let DeclOrigin::Anonymous { .. } = tid.origin(db) {
        let target = anonymous_target(db, tid)?;
        // The type the `new` expression names, as the source spells it.
        let base = db
            .lookup_file(target.file)
            .and_then(|f| {
                f.content(db)
                    .get(
                        usize::from(target.focus_range.start())
                            ..usize::from(target.focus_range.end()),
                    )
                    .map(SmolStr::new)
            })
            .unwrap_or_default();
        return Some(HierarchyItem {
            name: SmolStr::new(format!("<anonymous {base}>")),
            kind: SymbolKind::Class,
            detail: dotted(&fqn),
            target: Destination::Workspace(target),
            symbol: None,
        });
    }
    let target = destination(db, None, &DefKind::Type(tid))?;
    let kind = match type_decl(db, vlie_def::ClassViewKey::POOL, tid).kind(db) {
        DeclKind::Interface | DeclKind::FunInterface => SymbolKind::Interface,
        DeclKind::Enum => SymbolKind::Enum,
        DeclKind::Record => SymbolKind::Record,
        DeclKind::AnnotationDecl => SymbolKind::Annotation,
        DeclKind::Object | DeclKind::CompanionObject => SymbolKind::Object,
        DeclKind::TypeAlias => SymbolKind::TypeAlias,
        DeclKind::Class | DeclKind::ValueClass | DeclKind::Error => SymbolKind::Class,
    };
    let (name, outer) = fqn.class_path.split_last()?;
    let detail = if outer.is_empty() {
        fqn.package
    } else {
        dotted(&FqName::new(fqn.package, outer.into()))
    };
    Some(HierarchyItem {
        name: name.clone(),
        kind,
        detail,
        target,
        symbol: Some(crate::symbol::SymbolId::of(db, &DefKind::Type(tid))?),
    })
}

fn dotted(fqn: &FqName) -> SmolStr {
    let mut out = String::from(fqn.package.as_str());
    for segment in fqn.class_path.iter() {
        if !out.is_empty() {
            out.push('.');
        }
        out.push_str(segment);
    }
    out.into()
}

/// The members of the anonymous class `tid` with their positions in its
/// class body, which is the index name resolution gives such a member
/// (`vlie_hir::local_or_anon_member_method`), and the file that holds it.
pub(crate) fn anonymous_members(
    db: &dyn Db,
    tid: TypeId<'_>,
) -> Option<(vlie_common::FileId, Vec<(u32, SyntaxNode)>)> {
    let DeclOrigin::Anonymous { file, .. } = tid.origin(db) else {
        return None;
    };
    let (func, anon_index) = vlie_hir::declaring_body(db, tid)?;
    let body = vlie_hir::function_body(db, func);
    let site = body
        .body
        .anonymous_classes
        .get(anon_index as usize)?
        .declaration_site
        .clone()?;
    let source = db.lookup_file(file)?;
    let root = SyntaxNode::new_root(vlie_parser::queries::full_cst(db, source).green().clone());
    let class_body = site.to_node(&root)?.children().find(|n| {
        matches!(
            n.kind(),
            vlie_common::SyntaxKind::CLASS_BODY | vlie_common::SyntaxKind::KT_CLASS_BODY
        )
    })?;
    // The HIR collector counts members (including multiple field variables),
    // not syntax children. Match declared methods and properties in order.
    let mut nodes = class_body.children().collect::<Vec<_>>();
    let members = vlie_hir::local_or_anon_members(db, tid)?;
    let members = members
        .iter()
        .enumerate()
        .filter_map(|(i, member)| {
            let (name, kind) = match member {
                vlie_def::MemberItem::Method(m) => (
                    m.name.as_str(),
                    if source.language(db) == vlie_common::Language::Java {
                        vlie_common::SyntaxKind::METHOD_DECL
                    } else {
                        vlie_common::SyntaxKind::KT_FUN_DECL
                    },
                ),
                vlie_def::MemberItem::Property(p) => {
                    (p.name.as_str(), vlie_common::SyntaxKind::KT_PROPERTY_DECL)
                }
                _ => return None,
            };
            let at = nodes.iter().position(|node| {
                node.kind() == kind
                    && crate::navigation::header_name(node)
                        .is_some_and(|token| crate::navigation::names(&token, name))
            })?;
            Some((u32::try_from(i).ok()?, nodes.remove(at)))
        })
        .collect();
    Some((file, members))
}

/// An anonymous class's `new` expression, focused on the type it extends.
pub(crate) fn anonymous_target(db: &dyn Db, tid: TypeId<'_>) -> Option<NavTarget> {
    let DeclOrigin::Anonymous { file, .. } = tid.origin(db) else {
        return None;
    };
    let (func, anon_index) = vlie_hir::declaring_body(db, tid)?;
    let body = vlie_hir::function_body(db, func);
    let site = body
        .body
        .anonymous_classes
        .get(anon_index as usize)?
        .declaration_site
        .clone()?;
    let source = db.lookup_file(file)?;
    let parse = vlie_parser::queries::full_cst(db, source);
    let root = SyntaxNode::new_root(parse.green().clone());
    let node = site.to_node(&root)?;
    // A Java `new` names its type as a child; a Kotlin object expression
    // lists it in its supertype list, whose first entry the focus names.
    let named = node
        .children()
        .find(|n| crate::navigation::is_name_reference(n.kind()))
        .or_else(|| {
            node.children()
                .find(|n| n.kind() == vlie_common::SyntaxKind::KT_SUPER_TYPE_LIST)?
                .descendants()
                .find(|n| crate::navigation::is_name_reference(n.kind()))
        });
    let focus = named
        .and_then(|n| crate::navigation::name_segments(&n).pop())
        .map_or(node.text_range(), |t| t.text_range());
    Some(NavTarget {
        file,
        full_range: crate::structure::declaration_range(&node),
        focus_range: focus,
    })
}

/// The direct supertypes of `tid`, its superclass first (REQ-9849). A type
/// hierarchy belongs to no document's compilation, so a library class's
/// come from the pool's first copy (ADR-0571).
pub fn supertypes<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Vec<TypeId<'db>> {
    vlie_infer::direct_supertypes(db, vlie_def::ClassViewKey::POOL, tid)
}

/// The workspace types that name `tid` as a direct supertype, anonymous
/// classes included (REQ-9850). The named ones come from the item trees,
/// which indexing already holds, so no body is lowered for them; an
/// anonymous class lives in a body, so only the bodies of a file whose
/// word filter holds `tid`'s name are lowered to find one, as find
/// references narrows its search.
pub fn subtypes<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Vec<TypeId<'db>> {
    let mut found = workspace_named_subtypes(db)
        .get(&tid)
        .cloned()
        .unwrap_or_default();
    found.extend(anonymous_subtypes(db, tid).iter().copied());
    found
}

/// The anonymous classes that extend or implement `tid`, from the bodies
/// of the files whose word filter holds its name.
#[salsa::tracked(returns(clone))]
fn anonymous_subtypes<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Arc<[TypeId<'db>]> {
    let Some(name) = tid.fqn(db).class_path.last().cloned() else {
        return Arc::from([]);
    };
    // An object expression can name the supertype through a Kotlin
    // typealias declared in another file, so a file that spells an alias of
    // the name is read too.
    let names = spellings_through_aliases(db, name);
    let files = db
        .workspace()
        .map(|w| w.files(db).to_vec())
        .unwrap_or_default();
    let mut found = Vec::new();
    for file in files {
        let Some(source) = db.lookup_file(file) else {
            continue;
        };
        if !crate::word_filter::may_spell(db, source, &names) {
            continue;
        }
        found.extend(
            file_anonymous_edges(db, source)
                .iter()
                .filter(|(sup, _)| *sup == tid)
                .map(|(_, sub)| *sub),
        );
    }
    found.into()
}

/// `name` and every Kotlin typealias that names it, directly or through
/// another alias, by the simple name the alias's type spells. The match is
/// by name, so it can take in an alias of another type of that name; the
/// edges read from the files it selects still compare resolved types.
fn spellings_through_aliases(db: &dyn Db, name: SmolStr) -> Vec<SmolStr> {
    let aliases = workspace_typealiases(db);
    let mut names = vec![name];
    let mut grew = true;
    while grew {
        grew = false;
        for (alias, target) in aliases.iter() {
            if names.contains(target) && !names.contains(alias) {
                names.push(alias.clone());
                grew = true;
            }
        }
    }
    names
}

/// Every top-level Kotlin typealias the workspace declares, as its name and
/// the simple name of the type it aliases. A typealias nested in a class,
/// which Kotlin allows from 2.3, isn't listed.
#[salsa::tracked(returns(clone))]
fn workspace_typealiases(db: &dyn Db) -> Arc<[(SmolStr, SmolStr)]> {
    let files = db
        .workspace()
        .map(|w| w.files(db).to_vec())
        .unwrap_or_default();
    let mut aliases = Vec::new();
    for file in files {
        let Some(source) = db.lookup_file(file) else {
            continue;
        };
        for item in vlie_def::queries::item_tree(db, source).items.iter() {
            if let vlie_def::Item::TypeAlias(alias) = item
                && let vlie_def::TypeRef::Named { name, .. } = alias.aliased_type.unannotated()
            {
                aliases.push((
                    SmolStr::new(alias.name.as_str()),
                    SmolStr::new(name.as_str()),
                ));
            }
        }
    }
    aliases.into()
}

/// Build the index of the workspace's named subtypes, which
/// implementations, the type hierarchy and the implementations lens read.
pub fn warm_subtypes(db: &dyn Db) {
    workspace_named_subtypes(db);
}

/// The `(supertype, subtype)` edges of the named types `file` declares,
/// nested ones included, from its item tree.
#[salsa::tracked(returns(clone))]
fn file_named_edges<'db>(db: &'db dyn Db, file: SourceFile) -> Arc<[(TypeId<'db>, TypeId<'db>)]> {
    let tree = vlie_def::queries::item_tree(db, file);
    let file_id = file.file_id(db);
    let package = crate::navigation::file_package(db, file);
    let mut types = Vec::new();
    fn walk<'db>(
        db: &'db dyn Db,
        file: FileId,
        package: &SmolStr,
        class: &vlie_def::ClassItem,
        path: &mut Vec<SmolStr>,
        out: &mut Vec<TypeId<'db>>,
    ) {
        let Some(name) = &class.name else { return };
        path.push(SmolStr::new(name.as_str()));
        let fqn = FqName::new(package.clone(), path.clone().into_boxed_slice());
        out.push(TypeId::new(db, DeclOrigin::Source(file), fqn));
        for member in class.members.iter() {
            if let vlie_def::MemberItem::Nested(nested) = member {
                walk(db, file, package, nested, path, out);
            }
        }
        path.pop();
    }
    for item in tree.items.iter() {
        if let vlie_def::Item::Class(class) = item {
            walk(db, file_id, &package, class, &mut Vec::new(), &mut types);
        }
    }
    edges_of(db, types)
}

/// The `(supertype, subtype)` edges of the anonymous classes in `file`'s
/// bodies, Java field initializers included, which lowering every body
/// finds, a Kotlin property initializer's, accessor's, `init` block's and
/// default value's included.
#[salsa::tracked(returns(clone))]
fn file_anonymous_edges<'db>(
    db: &'db dyn Db,
    file: SourceFile,
) -> Arc<[(TypeId<'db>, TypeId<'db>)]> {
    let mut types = Vec::new();
    // Every body: a method's, and a Java field's initializer, which can hold
    // an anonymous class too.
    for func in crate::navigation::file_bodies(db, file) {
        let body = vlie_hir::function_body(db, func);
        for (_, expr) in body.body.exprs.iter() {
            if let Expr::NewAnonymous {
                anonymous_type_id, ..
            } = expr
            {
                types.push(*anonymous_type_id);
            }
        }
    }
    edges_of(db, types)
}

fn edges_of<'db>(db: &'db dyn Db, types: Vec<TypeId<'db>>) -> Arc<[(TypeId<'db>, TypeId<'db>)]> {
    types
        .into_iter()
        .flat_map(|sub| supertypes(db, sub).into_iter().map(move |sup| (sup, sub)))
        .collect()
}

/// Every named workspace type's direct subtypes, by supertype: the reverse
/// of the item trees' supertype edges. An edit recomputes the edited file's
/// edges and this join.
#[salsa::tracked(returns(clone))]
fn workspace_named_subtypes<'db>(db: &'db dyn Db) -> Arc<FxHashMap<TypeId<'db>, Vec<TypeId<'db>>>> {
    let mut index: FxHashMap<TypeId<'db>, Vec<TypeId<'db>>> = FxHashMap::default();
    let files = db
        .workspace()
        .map(|w| w.files(db).to_vec())
        .unwrap_or_default();
    for file in files {
        let Some(source) = db.lookup_file(file) else {
            continue;
        };
        for &(sup, sub) in file_named_edges(db, source).iter() {
            index.entry(sup).or_default().push(sub);
        }
    }
    Arc::new(index)
}

/// The method, constructor or Kotlin property the name at `offset`
/// declares or names: a property's accessors are calls, which run its
/// getter's and setter's bodies.
pub fn callable_at<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    offset: TextSize,
) -> Option<DefKind<'db>> {
    if db.availability() < vlie_salsa::AvailabilityLevel::FullSemantic {
        return None;
    }
    symbol_at(db, file, offset).filter(|s| {
        matches!(
            s,
            DefKind::Function(_) | DefKind::Constructor(_) | DefKind::Property(_)
        )
    })
}

/// The hierarchy entry of a method, constructor, or of a type or field
/// whose initializer makes a call.
pub fn callable_item(db: &dyn Db, symbol: &DefKind<'_>) -> Option<HierarchyItem> {
    let member = match symbol {
        DefKind::Type(tid) => return type_item(db, *tid),
        DefKind::Function(m)
        | DefKind::Constructor(m)
        | DefKind::Field(m)
        | DefKind::Property(m) => *m,
        _ => return None,
    };
    // A hierarchy belongs to no document's compilation (ADR-0571).
    let decl = type_decl(db, vlie_def::ClassViewKey::POOL, member.owner);
    let kind = if decl.is_kotlin_file_facade(db) {
        SymbolKind::Function
    } else {
        let members = decl.members(db);
        match members
            .iter()
            .find(|m| m.member_index == member.index)?
            .kind
        {
            MemberDeclKind::Method { .. } => SymbolKind::Method,
            MemberDeclKind::Constructor { .. } => SymbolKind::Constructor,
            MemberDeclKind::Field { .. } => SymbolKind::Field,
            MemberDeclKind::Property { .. } => SymbolKind::Property,
            MemberDeclKind::EnumConstant { .. } => SymbolKind::EnumConstant,
        }
    };
    let fqn = member.owner.fqn(db);
    Some(HierarchyItem {
        name: def_name(db, vlie_def::ClassViewKey::POOL, symbol)?,
        kind,
        detail: if decl.is_kotlin_file_facade(db) {
            fqn.package
        } else {
            dotted(&fqn)
        },
        target: destination(db, None, symbol)?,
        symbol: Some(crate::symbol::SymbolId::of(db, symbol)?),
    })
}

/// One call between two hierarchy entries, with the ranges of the call
/// names in the caller's file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    /// The other end of the call: the caller for an incoming call, the
    /// callee for an outgoing one.
    pub item: HierarchyItem,
    /// The calls' names, in the caller's file.
    pub from_ranges: Vec<TextRange>,
}

/// The callers of `symbol`, grouped by the declaration each call sits in,
/// method and constructor references included (REQ-9847).
pub fn incoming_calls(db: &dyn Db, symbol: &DefKind<'_>) -> Vec<Call> {
    if db.availability() < vlie_salsa::AvailabilityLevel::FullSemantic {
        return Vec::new();
    }
    let mut calls: Vec<(DefKind<'_>, Call)> = Vec::new();
    for reference in find_references(db, symbol, false) {
        if reference.kind != ReferenceKind::Read {
            continue;
        }
        let Some(source) = db.lookup_file(reference.file) else {
            continue;
        };
        let Some(caller) = enclosing_declaration(db, source, reference.range) else {
            continue;
        };
        if let Some((_, call)) = calls.iter_mut().find(|(c, _)| *c == caller) {
            call.from_ranges.push(reference.range);
            continue;
        }
        if let Some(item) = callable_item(db, &caller) {
            calls.push((
                caller,
                Call {
                    item,
                    from_ranges: vec![reference.range],
                },
            ));
        }
    }
    calls.into_iter().map(|(_, call)| call).collect()
}

/// The declaration whose source most closely holds `range`.
fn enclosing_declaration<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    range: TextRange,
) -> Option<DefKind<'db>> {
    let parse = vlie_parser::queries::expanded_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let nodes = vlie_def::declaration_nodes(&root, file.language(db));
    let mut holders: Vec<&SyntaxNode> = nodes
        .iter()
        .filter(|n| n.text_range().contains_range(range))
        .collect();
    holders.sort_by_key(|n| n.text_range().len());
    holders
        .into_iter()
        .filter_map(header_name)
        .find_map(|name| declared_here(db, file, &name))
}

/// The calls `symbol`'s declaration makes, grouped by callee, in source
/// order (REQ-9848). A library declaration has no body, so it makes none.
pub fn outgoing_calls(db: &dyn Db, symbol: &DefKind<'_>) -> Vec<Call> {
    if !crate::semantic(db) {
        return Vec::new();
    }
    let Some(target) = def_target(db, symbol) else {
        return Vec::new();
    };
    let Some(source) = db.lookup_file(target.file) else {
        return Vec::new();
    };
    let index = file_references(db, source);
    let mut calls: Vec<(TextSize, Call)> = index
        .iter()
        .filter(|(callee, _)| {
            matches!(
                callee,
                DefKind::Function(_) | DefKind::Constructor(_) | DefKind::Property(_)
            )
        })
        .filter_map(|(callee, refs)| {
            // A property is called by its accessors: a read calls its
            // getter and an assignment its setter.
            let is_call = |kind: ReferenceKind| match callee {
                DefKind::Property(_) => {
                    matches!(kind, ReferenceKind::Read | ReferenceKind::Write)
                }
                _ => kind == ReferenceKind::Read,
            };
            let from_ranges: Vec<TextRange> = refs
                .iter()
                .filter(|(range, kind)| is_call(*kind) && target.full_range.contains_range(*range))
                .map(|(range, _)| *range)
                .collect();
            let first = from_ranges.first()?.start();
            let item = callable_item(db, callee)?;
            Some((first, Call { item, from_ranges }))
        })
        .collect();
    calls.sort_by_key(|(first, _)| *first);
    calls.into_iter().map(|(_, call)| call).collect()
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    fn at(text: &str, needle: &str, nth: usize) -> TextSize {
        TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
    }

    fn names(items: impl IntoIterator<Item = HierarchyItem>) -> Vec<String> {
        items.into_iter().map(|i| i.name.to_string()).collect()
    }

    fn in_workspace(destination: &Destination) -> &NavTarget {
        match destination {
            Destination::Workspace(target) => target,
            Destination::Library(location) => panic!("a library destination: {location:?}"),
        }
    }

    #[test]
    fn supertypes_and_subtypes_follow_the_declarations() {
        let text = "interface Shape {}\nclass Base {}\nclass Square extends Base implements Shape {}\n\
                    class User { Shape make() { return new Shape() {}; } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let square = type_at(db.db(), file, at(text, "Square", 0)).unwrap();
        let supers: Vec<HierarchyItem> = supertypes(db.db(), square)
            .into_iter()
            .filter_map(|t| type_item(db.db(), t))
            .collect();
        assert_eq!(names(supers), ["Base", "Shape"]);

        let shape = type_at(db.db(), file, at(text, "Shape", 0)).unwrap();
        let subs: Vec<HierarchyItem> = subtypes(db.db(), shape)
            .into_iter()
            .filter_map(|t| type_item(db.db(), t))
            .collect();
        assert_eq!(names(subs.clone()), ["Square", "<anonymous Shape>"]);
        assert!(subs[1].symbol.is_none());
        assert_eq!(
            in_workspace(&subs[1].target).focus_range.start(),
            at(text, "Shape()", 0)
        );
    }

    /// An object expression in a Kotlin property's accessor or in a
    /// parameter's default value is a subtype like one in a function body.
    #[test]
    fn an_object_expression_in_an_accessor_or_default_value_is_a_subtype() {
        let text = "interface Shape\nval made: Shape get() = object : Shape {}\n\
                    fun draw(shape: Shape = object : Shape {}) {}\n";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let shape = type_at(db.db(), file, at(text, "Shape", 0)).unwrap();
        let subs: Vec<TextSize> = subtypes(db.db(), shape)
            .into_iter()
            .filter_map(|t| type_item(db.db(), t))
            .map(|item| in_workspace(&item.target).focus_range.start())
            .collect();
        assert_eq!(subs, [at(text, "Shape {}", 0), at(text, "Shape {}", 1)]);
    }

    /// An object expression that names its supertype through a typealias
    /// another file declares is a subtype too, though its file never
    /// spells the supertype's name.
    #[test]
    fn an_object_expression_through_a_typealias_is_a_subtype() {
        let decl = "package p\n\ninterface Callback\ntypealias Handler = Callback\n";
        let user = "package p\n\nval h = object : Callback {}\nfun direct() = object : Callback {}\nfun aliased() = object : Handler {}\n";
        let mut db = TestDb::new();
        let file = db
            .add_file_at("src/p/Decl.kt", decl, vlie_salsa::Language::Kotlin)
            .0;
        db.add_file_at("src/p/User.kt", user, vlie_salsa::Language::Kotlin);
        db.seal_workspace();
        let callback = type_at(db.db(), file, at(decl, "Callback", 0)).unwrap();
        let subs: Vec<HierarchyItem> = subtypes(db.db(), callback)
            .into_iter()
            .filter_map(|t| type_item(db.db(), t))
            .collect();
        // The object in `h`, the one in `direct` and the one that names
        // `Callback` through `Handler`.
        assert_eq!(
            names(subs),
            [
                "<anonymous Callback>",
                "<anonymous Callback>",
                "<anonymous Handler>"
            ]
        );
        assert_eq!(
            spellings_through_aliases(db.db(), "Callback".into()),
            ["Callback", "Handler"]
        );
    }

    /// REQ-9847: a method reference calls its target, in Java and Kotlin.
    #[test]
    fn a_method_reference_is_an_incoming_call() {
        let java = "class A { void leaf() {} Runnable r() { return this::leaf; } void direct() { leaf(); } }";
        let kotlin = "class A {\n  fun leaf() {}\n  fun r(): () -> Unit = this::leaf\n  fun direct() { leaf() }\n}";
        for (language, text) in [
            (vlie_salsa::Language::Java, java),
            (vlie_salsa::Language::Kotlin, kotlin),
        ] {
            let mut db = TestDb::new();
            let file = db.add_file_lang(text, language).0;
            db.seal_workspace();
            let leaf = callable_at(db.db(), file, at(text, "leaf", 0)).unwrap();
            let incoming = incoming_calls(db.db(), &leaf);
            assert_eq!(
                names(incoming.iter().map(|c| c.item.clone())),
                ["r", "direct"],
                "{language:?}"
            );
            let call = &incoming[0].from_ranges;
            assert_eq!(call.len(), 1);
            assert_eq!(&text[call[0]], "leaf");
        }
    }

    #[test]
    fn calls_are_grouped_by_caller_and_by_callee() {
        let text = "class A { void leaf() {} void mid() { leaf(); leaf(); } void top() { mid(); leaf(); } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let leaf = callable_at(db.db(), file, at(text, "leaf", 0)).unwrap();
        let incoming = incoming_calls(db.db(), &leaf);
        let callers: Vec<(String, usize)> = incoming
            .iter()
            .map(|c| (c.item.name.to_string(), c.from_ranges.len()))
            .collect();
        assert_eq!(callers, [("mid".to_owned(), 2), ("top".to_owned(), 1)]);

        let top = callable_at(db.db(), file, at(text, "top", 0)).unwrap();
        let outgoing = outgoing_calls(db.db(), &top);
        assert_eq!(names(outgoing.into_iter().map(|c| c.item)), ["mid", "leaf"]);
    }

    /// A Kotlin property is a callable: a function that reads it calls its
    /// getter, so the property is among the function's outgoing calls and
    /// the function among the property's incoming ones.
    #[test]
    fn a_kotlin_property_is_in_the_call_hierarchy() {
        let text = "class A {\n  fun leaf(): Int = 1\n  val size: Int = 2\n  \
                    fun top(): Int { leaf(); return size }\n}";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let size = callable_at(db.db(), file, at(text, "size", 0)).unwrap();
        assert!(matches!(size, DefKind::Property(_)));
        let incoming = incoming_calls(db.db(), &size);
        assert_eq!(names(incoming.into_iter().map(|c| c.item)), ["top"]);
        let top = callable_at(db.db(), file, at(text, "top", 0)).unwrap();
        let outgoing = outgoing_calls(db.db(), &top);
        assert_eq!(
            names(outgoing.into_iter().map(|c| c.item)),
            ["leaf", "size"]
        );
    }

    /// REQ-9834: an overriding method, in a class or a record, is declared
    /// where it's written, in Java as in Kotlin.
    #[test]
    fn declaration_of_an_override_is_itself() {
        let text = "interface Shape { double area(); }\n\
                    record Circle(double r) implements Shape { public double area() { return r; } }\n\
                    class Sq implements Shape { public double area() { return 1; } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        for n in 1..3 {
            let found = declaration(db.db(), file, at(text, "area", n));
            assert_eq!(found.len(), 1, "area #{n}");
            assert_eq!(
                in_workspace(&found[0]).focus_range.start(),
                at(text, "area", n)
            );
        }
    }

    #[test]
    fn actual_member_navigates_to_its_owner_and_overload() {
        let common = "package p\nexpect class A { fun run(i: Int); fun run(s: String) }\nexpect class B { fun run(s: String) }";
        let platform = "package p\nactual class A { actual fun run(s: kotlin.String) {} }";
        let mut db = TestDb::new();
        let (_, common_id) = db.add_kotlin(common);
        let file = db.add_kotlin(platform).0;
        db.seal_workspace();
        let found = declaration(db.db(), file, at(platform, "run", 0));
        assert_eq!(found.len(), 1);
        let target = in_workspace(&found[0]);
        assert_eq!(target.file, common_id);
        assert_eq!(target.focus_range.start(), at(common, "run", 1));
    }

    #[test]
    fn declaration_of_an_actual_is_its_expect() {
        let common = "package p\nexpect fun now(): Long";
        let platform = "package p\nactual fun now(): Long = 0L";
        let mut db = TestDb::new();
        let (_, common_id) = db.add_kotlin(common);
        let platform_file = db.add_kotlin(platform).0;
        db.seal_workspace();
        let at_actual = declaration(db.db(), platform_file, at(platform, "now", 0));
        assert_eq!(
            at_actual
                .iter()
                .map(|t| in_workspace(t).file)
                .collect::<Vec<_>>(),
            [common_id]
        );
        assert_eq!(
            in_workspace(&at_actual[0]).focus_range.start(),
            at(common, "now", 0)
        );
        // Outside multiplatform, a declaration is its definition.
        let java = "class J { void run() {} }";
        let (java_file, java_id) = db.add_java(java);
        db.seal_workspace();
        let plain = declaration(db.db(), java_file, at(java, "run", 0));
        assert_eq!(
            plain
                .iter()
                .map(|t| in_workspace(t).file)
                .collect::<Vec<_>>(),
            [java_id]
        );
    }
}
