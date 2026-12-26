// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declaration, the type hierarchy and the call hierarchy (ADR-0446), read
//! from results the core already has: the multiplatform index, the types'
//! own supertypes and their reverse edges, and find references.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_def::{ClassKind, ClassViewKey, DeclKind, MemberDeclKind};
use vlie_hir::{DefKind, Expr};
use vlie_parser::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, FqName, SourceFile, TypeId};

use crate::navigation::{
    Destination, NavTarget, declaration_named, declared_here, def_location, def_name, def_target,
    destination, header_name, location_target, symbol_at, symbols_at, type_decl, use_at,
};
use crate::references::{ReferenceKind, file_references, find_references_in};
use crate::structure::SymbolKind;

pub use vlie_infer::{warm_subtypes, workspace_subtypes as subtypes};

/// The declaration of the name at `offset`: the `expect` declaration for a
/// Kotlin `actual`, and the definition otherwise (REQ-9834).
pub fn declaration(db: &dyn Db, file: SourceFile, offset: TextSize) -> Vec<Destination> {
    if db.availability() < vlie_salsa::AvailabilityLevel::FullyParsed {
        return Vec::new();
    }
    let symbols = symbols_at(db, file, offset);
    // A Kotlin top-level `actual` has no symbol yet, but its own name has a
    // location.
    let location = symbols
        .first()
        .and_then(|s| def_location(db, s))
        .or_else(|| {
            let parse = vlie_parser::queries::full_cst(db, file);
            let root = SyntaxNode::new_root(parse.green().clone());
            let token = use_at(&root, offset)?;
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
    symbols
        .iter()
        .filter_map(|s| destination(db, Some(file.file_id(db)), s))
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
    /// `None` for a local or anonymous class, which only the position of
    /// its selection names ([`body_class_at`]).
    pub symbol: Option<crate::symbol::SymbolId>,
}

/// The type the name at `offset` declares or names, or the local or
/// anonymous class [`body_class_at`] finds there when no name does.
pub fn type_at<'db>(db: &'db dyn Db, file: SourceFile, offset: TextSize) -> Option<TypeId<'db>> {
    if db.availability() < vlie_salsa::AvailabilityLevel::FullyParsed {
        return None;
    }
    match symbol_at(db, file, offset) {
        Some(DefKind::Type(tid)) => Some(tid),
        Some(DefKind::TypeAlias(loc)) => crate::navigation::alias_class(db, file, loc),
        _ => body_class_at(db, file, offset),
    }
}

/// The class without a symbol at `offset`: the local class whose own name is
/// there, or else the anonymous class whose `new` expression holds it.
pub fn body_class_at<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    offset: TextSize,
) -> Option<TypeId<'db>> {
    let named = |tid: &TypeId<'db>| {
        body_class_target(db, *tid).is_some_and(|t| t.focus_range.contains_inclusive(offset))
    };
    for func in crate::navigation::file_bodies(db, file) {
        let body = vlie_hir::function_body(db, func);
        let local = (0u32..)
            .take(body.body.local_classes.len())
            .filter_map(|at| vlie_hir::local_class_type_id(db, &body.body, func, at))
            .find(named);
        if local.is_some() {
            return local;
        }
    }
    anonymous_at(db, file, offset)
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
    if let DeclOrigin::Local { .. } = tid.origin(db) {
        let kind = match vlie_hir::local_class_item(db, tid)?.kind {
            ClassKind::Interface => SymbolKind::Interface,
            ClassKind::Enum => SymbolKind::Enum,
            ClassKind::Record => SymbolKind::Record,
            ClassKind::Object => SymbolKind::Object,
            _ => SymbolKind::Class,
        };
        return Some(HierarchyItem {
            name: fqn.class_path.last()?.clone(),
            kind,
            detail: SmolStr::default(),
            target: Destination::Workspace(body_class_target(db, tid)?),
            symbol: None,
        });
    }
    if let DeclOrigin::Anonymous { .. } = tid.origin(db) {
        let target = body_class_target(db, tid)?;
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

/// The file and node that declare `tid`, a class declared inside a body: a
/// local class's declaration, or an anonymous class's `new` expression.
fn body_class_node(db: &dyn Db, tid: TypeId<'_>) -> Option<(vlie_common::FileId, SyntaxNode)> {
    let (func, index) = vlie_hir::declaring_body(db, tid)?;
    let body = vlie_hir::function_body(db, func);
    let index = index as usize;
    let site = match tid.origin(db) {
        DeclOrigin::Local { .. } => body.body.local_classes.get(index)?.declaration_site.clone(),
        DeclOrigin::Anonymous { .. } => body
            .body
            .anonymous_classes
            .get(index)?
            .declaration_site
            .clone()?,
        _ => return None,
    };
    let file = func.file(db);
    let source = db.lookup_file(file)?;
    let root = SyntaxNode::new_root(vlie_parser::queries::full_cst(db, source).green().clone());
    Some((file, site.to_node(&root)?))
}

/// The members of the local or anonymous class `tid` with their positions in
/// its class body, which is the index name resolution gives such a member
/// (`vlie_hir::local_or_anon_member_method`), and the file that holds it.
pub(crate) fn body_class_members(
    db: &dyn Db,
    tid: TypeId<'_>,
) -> Option<(vlie_common::FileId, Vec<(u32, SyntaxNode)>)> {
    let (file, declaration) = body_class_node(db, tid)?;
    let source = db.lookup_file(file)?;
    let body_nodes = declaration.children().find(|n| {
        matches!(
            n.kind(),
            vlie_common::SyntaxKind::CLASS_BODY | vlie_common::SyntaxKind::KT_CLASS_BODY
        )
    });
    // A Kotlin `val` or `var` of the primary constructor is a property
    // declared in the header, and its class may have no body.
    let header = declaration
        .children()
        .filter(|n| n.kind() == vlie_common::SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
        .flat_map(|n| n.descendants())
        .filter(|n| n.kind() == vlie_common::SyntaxKind::KT_CLASS_PARAM);
    // The HIR collector counts members (including multiple field variables),
    // not syntax children. Match declared methods and properties in order.
    let mut nodes = header
        .chain(body_nodes.iter().flat_map(SyntaxNode::children))
        .collect::<Vec<_>>();
    let members = vlie_hir::local_or_anon_members(db, tid)?;
    let members = members
        .iter()
        .enumerate()
        .filter_map(|(i, member)| {
            let (name, kinds): (_, &[_]) = match member {
                vlie_def::MemberItem::Method(m) => (
                    m.name.as_str(),
                    if source.language(db) == vlie_common::Language::Java {
                        &[vlie_common::SyntaxKind::METHOD_DECL]
                    } else {
                        &[vlie_common::SyntaxKind::KT_FUN_DECL]
                    },
                ),
                vlie_def::MemberItem::Property(p) => (
                    p.name.as_str(),
                    &[
                        vlie_common::SyntaxKind::KT_PROPERTY_DECL,
                        vlie_common::SyntaxKind::KT_CLASS_PARAM,
                    ],
                ),
                _ => return None,
            };
            let at = nodes.iter().position(|node| {
                kinds.contains(&node.kind())
                    && crate::navigation::header_name(node)
                        .is_some_and(|token| crate::navigation::names(&token, name))
            })?;
            Some((u32::try_from(i).ok()?, nodes.remove(at)))
        })
        .collect();
    Some((file, members))
}

/// The declaration of the local or anonymous class `tid`, focused on a local
/// class's name and on the type an anonymous class extends.
pub(crate) fn body_class_target(db: &dyn Db, tid: TypeId<'_>) -> Option<NavTarget> {
    let (file, node) = body_class_node(db, tid)?;
    let focus = if matches!(tid.origin(db), DeclOrigin::Local { .. }) {
        header_name(&node)?.text_range()
    } else {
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
        named
            .and_then(|n| crate::navigation::name_segments(&n).pop())
            .map_or(node.text_range(), |t| t.text_range())
    };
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

/// The methods, constructors or Kotlin properties the name at `offset`
/// declares or names ([`symbols_at`]): a property's accessors are calls,
/// which run its getter's and setter's bodies.
pub fn callables_at<'db>(db: &'db dyn Db, file: SourceFile, offset: TextSize) -> Vec<DefKind<'db>> {
    if db.availability() < vlie_salsa::AvailabilityLevel::FullSemantic {
        return Vec::new();
    }
    symbols_at(db, file, offset)
        .into_iter()
        .filter(is_callable)
        .collect()
}

/// Whether `symbol` is code a call runs: a method, a constructor or a Kotlin
/// property.
fn is_callable(symbol: &DefKind<'_>) -> bool {
    matches!(
        symbol,
        DefKind::Function(_) | DefKind::Constructor(_) | DefKind::Property(_)
    )
}

/// Whether a use of `symbol` as `kind` calls it. An operator calls the
/// function it stands for. A write to a property calls its setter, and `=`,
/// `++`, `--` and a compound assignment to the property of a Java getter
/// write through the methods themselves. A field a write names calls nothing.
fn is_call(symbol: &DefKind<'_>, kind: ReferenceKind) -> bool {
    match kind {
        ReferenceKind::Read | ReferenceKind::Operator => true,
        ReferenceKind::Write => is_callable(symbol),
        _ => false,
    }
}

/// The hierarchy entry of a method, constructor, or of a type or field
/// whose initializer makes a call.
pub fn callable_item(db: &dyn Db, symbol: &DefKind<'_>) -> Option<HierarchyItem> {
    callable_item_in(db, ClassViewKey::POOL, symbol)
}

/// The hierarchy entry of a callable in the class view that supplied it.
pub fn callable_item_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    symbol: &DefKind<'db>,
) -> Option<HierarchyItem> {
    let member = match symbol {
        DefKind::Type(tid) => return type_item(db, *tid),
        DefKind::Function(m)
        | DefKind::Constructor(m)
        | DefKind::Field(m)
        | DefKind::Property(m) => *m,
        _ => return None,
    };
    let decl = type_decl(db, view, member.owner);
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
        name: def_name(db, view, symbol)?,
        kind,
        detail: if decl.is_kotlin_file_facade(db) {
            fqn.package
        } else {
            dotted(&fqn)
        },
        target: crate::navigation::destination_in(db, view, symbol)?,
        symbol: Some(crate::symbol::SymbolId::of_in(db, view, symbol)?),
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
/// method and constructor references, operators and writes through an
/// accessor included (REQ-9847).
pub fn incoming_calls(db: &dyn Db, symbol: &DefKind<'_>) -> Vec<Call> {
    incoming_calls_in(db, ClassViewKey::POOL, symbol)
}

/// The callers of a symbol in the class view that supplied its member index.
pub fn incoming_calls_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    symbol: &DefKind<'db>,
) -> Vec<Call> {
    if db.availability() < vlie_salsa::AvailabilityLevel::FullSemantic {
        return Vec::new();
    }
    let mut calls: Vec<(DefKind<'_>, Call)> = Vec::new();
    for reference in find_references_in(db, view, symbol, false) {
        if !is_call(symbol, reference.kind) {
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
        .filter(|(callee, _)| is_callable(callee))
        .filter_map(|(callee, refs)| {
            let from_ranges: Vec<TextRange> = refs
                .iter()
                .filter(|(range, kind)| {
                    is_call(callee, *kind) && target.full_range.contains_range(*range)
                })
                .map(|(range, _)| *range)
                .collect();
            let first = from_ranges.first()?.start();
            let item = callable_item_in(db, crate::navigation::symbol_view(db, source), callee)?;
            Some((first, Call { item, from_ranges }))
        })
        .collect();
    calls.sort_by_key(|(first, _)| *first);
    calls.into_iter().map(|(_, call)| call).collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use vlie_salsa::TestDb;

    use super::*;

    fn at(text: &str, needle: &str, nth: usize) -> TextSize {
        TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
    }

    fn names(items: impl IntoIterator<Item = HierarchyItem>) -> Vec<String> {
        items.into_iter().map(|i| i.name.to_string()).collect()
    }

    /// The one callable the name at `offset` denotes.
    fn only_callable<'db>(db: &'db dyn Db, file: SourceFile, offset: TextSize) -> DefKind<'db> {
        let found = callables_at(db, file, offset);
        assert_eq!(found.len(), 1);
        found[0]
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
    }

    /// A warm start finds a type's subtypes from the stored edges, and reads
    /// the item tree of no file whose types spell another supertype.
    #[test]
    fn warm_subtypes_read_only_the_files_the_edges_select() {
        use parking_lot::Mutex;
        use vlie_salsa::AvailabilityLevel;

        let texts = [
            ("p/Base.java", "package p; public class Base {}"),
            ("p/Sub.java", "package p; class Sub extends Base {}"),
            (
                "p/Anon.java",
                "package p; class Anon { Object o() { return new Base() {}; } }",
            ),
            (
                "p/Far.java",
                "package p; class Far extends Other { Base b; }",
            ),
        ];
        let open = |db: &mut TestDb| -> Vec<SourceFile> {
            let files = texts
                .iter()
                .map(|(path, text)| db.add_file_at(path, text, vlie_salsa::Language::Java).0)
                .collect();
            db.seal_workspace();
            files
        };
        let found = |db: &TestDb, base: SourceFile| {
            let base = type_at(db.db(), base, at(texts[0].1, "Base", 0)).unwrap();
            names(
                subtypes(db.db(), base)
                    .into_iter()
                    .filter_map(|t| type_item(db.db(), t)),
            )
        };
        let dir = tempfile::tempdir().unwrap();
        let store = vlie_def::persist::CheckoutStore::new(
            vlie_store::Store::shared(dir.path()).unwrap(),
            dir.path(),
        );
        let indexes = crate::content_indexes();
        let mut cold = TestDb::new();
        let files = open(&mut cold);
        let expected = found(&cold, files[0]);
        assert_eq!(expected, ["Sub", "<anonymous Base>"]);
        vlie_def::persist::persist(cold.db(), &store, &files, &indexes).unwrap();

        let logs = Arc::new(Mutex::new(None));
        let mut warm = TestDb::with_logs_at(logs.clone(), AvailabilityLevel::FullSemantic);
        let files = open(&mut warm);
        vlie_def::persist::load(warm.db_mut(), &store, &files, &indexes);
        *logs.lock() = Some(Vec::new());
        assert_eq!(found(&warm, files[0]), expected);
        let ran = logs.lock().take().unwrap();
        let resolved = ran
            .iter()
            .filter(|e| e.contains("file_named_edges("))
            .count();
        assert_eq!(resolved, 1, "only `Sub.java` is resolved: {ran:#?}");
    }

    /// A class library's sources declare what types extend without naming it.
    #[test]
    fn an_implicit_supertype_in_the_workspace_has_its_subtypes() {
        use vlie_salsa::Language::{Java, Kotlin};
        let texts = [
            (
                "java/lang/Object.java",
                "package java.lang; public class Object {}",
                Java,
            ),
            (
                "java/lang/Enum.java",
                "package java.lang; public class Enum {}",
                Java,
            ),
            (
                "java/lang/Record.java",
                "package java.lang; public class Record {}",
                Java,
            ),
            (
                "java/lang/annotation/Annotation.java",
                "package java.lang.annotation; public interface Annotation {}",
                Java,
            ),
            ("p/Plain.java", "package p; class Plain {}", Java),
            ("p/Kind.java", "package p; enum Kind {}", Java),
            ("p/Pair.java", "package p; record Pair() {}", Java),
            ("p/Mark.java", "package p; @interface Mark {}", Java),
            ("kotlin/Any.kt", "package kotlin\nopen class Any", Kotlin),
            ("p/K.kt", "package p\nclass K", Kotlin),
        ];
        let open = |db: &mut TestDb| -> Vec<SourceFile> {
            let files = texts
                .iter()
                .map(|&(path, text, language)| db.add_file_at(path, text, language).0)
                .collect();
            db.seal_workspace();
            files
        };
        let assert_found = |db: &TestDb, files: &[SourceFile]| {
            for (at_file, name, subtype) in [
                (0, "Object", "Plain"),
                (1, "Enum", "Kind"),
                (2, "Record", "Pair"),
                (3, "Annotation {", "Mark"),
                (8, "Any", "K"),
            ] {
                let offset = at(texts[at_file].1, name, 0);
                let root = type_at(db.db(), files[at_file], offset).unwrap();
                let found = names(
                    subtypes(db.db(), root)
                        .into_iter()
                        .filter_map(|t| type_item(db.db(), t)),
                );
                assert!(found.iter().any(|n| n == subtype), "{name}: {found:?}");
            }
        };
        let dir = tempfile::tempdir().unwrap();
        let store = vlie_def::persist::CheckoutStore::new(
            vlie_store::Store::shared(dir.path()).unwrap(),
            dir.path(),
        );
        let indexes = crate::content_indexes();
        let mut cold = TestDb::new();
        let files = open(&mut cold);
        assert_found(&cold, &files);
        vlie_def::persist::persist(cold.db(), &store, &files, &indexes).unwrap();
        let mut warm = TestDb::new();
        let files = open(&mut warm);
        vlie_def::persist::load(warm.db_mut(), &store, &files, &indexes);
        assert_found(&warm, &files);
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
            let leaf = only_callable(db.db(), file, at(text, "leaf", 0));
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
        let leaf = only_callable(db.db(), file, at(text, "leaf", 0));
        let incoming = incoming_calls(db.db(), &leaf);
        let callers: Vec<(String, usize)> = incoming
            .iter()
            .map(|c| (c.item.name.to_string(), c.from_ranges.len()))
            .collect();
        assert_eq!(callers, [("mid".to_owned(), 2), ("top".to_owned(), 1)]);

        let top = only_callable(db.db(), file, at(text, "top", 0));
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
        let size = only_callable(db.db(), file, at(text, "size", 0));
        assert!(matches!(size, DefKind::Property(_)));
        let incoming = incoming_calls(db.db(), &size);
        assert_eq!(names(incoming.into_iter().map(|c| c.item)), ["top"]);
        let top = only_callable(db.db(), file, at(text, "top", 0));
        let outgoing = outgoing_calls(db.db(), &top);
        assert_eq!(
            names(outgoing.into_iter().map(|c| c.item)),
            ["leaf", "size"]
        );
    }

    /// REQ-9930: a Kotlin operator calls its function, so it is in the call
    /// hierarchy in both directions.
    #[test]
    fn an_operator_is_a_call() {
        let text = "class V\noperator fun V.plus(o: V): V = o\noperator fun V.compareTo(o: V): Int = 0\n\
                    fun top(a: V, b: V) { a + b\n a < b }";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        for (function, operator) in [("plus", "+"), ("compareTo", "<")] {
            let callee = only_callable(db.db(), file, at(text, function, 0));
            let incoming = incoming_calls(db.db(), &callee);
            assert_eq!(names(incoming.iter().map(|c| c.item.clone())), ["top"]);
            assert_eq!(&text[incoming[0].from_ranges[0]], operator);
        }
        let top = only_callable(db.db(), file, at(text, "top", 0));
        assert_eq!(
            names(outgoing_calls(db.db(), &top).into_iter().map(|c| c.item)),
            ["plus", "compareTo"]
        );
    }

    /// REQ-9847, REQ-9848: a write calls its accessors as a read does. `=`
    /// to the property of a Java getter calls the setter, `+=` and `++` call
    /// the getter and the setter, and the write to a Kotlin property calls
    /// the property, each in both directions.
    #[test]
    fn a_write_calls_its_accessors_in_both_directions() {
        let java = "package p;\npublic class J { private int size; public int getSize() { return size; } public void setSize(int s) { size = s; } }";
        let kt = "package q\nimport p.J\nclass K { var n: Int = 0 }\nfun plain(j: J) { j.size = 1 }\n\
                  fun update(j: J, o: J?) { j.size++; j.size += 2; o?.size = 3 }\n\
                  fun read(j: J): Int = j.size\nfun own(k: K) { k.n = 1; k.n++ }";
        let mut db = TestDb::new();
        let (java_file, _) = db.add_file_at("src/p/J.java", java, vlie_salsa::Language::Java);
        let (file, _) = db.add_file_at("src/q/F.kt", kt, vlie_salsa::Language::Kotlin);
        db.seal_workspace();
        let db = db.db();
        let getter = only_callable(db, java_file, at(java, "getSize", 0));
        let setter = only_callable(db, java_file, at(java, "setSize", 0));
        let property = only_callable(db, file, at(kt, "n:", 0));
        let callers = |of: &DefKind<'_>| {
            incoming_calls(db, of)
                .into_iter()
                .map(|c| (c.item.name.to_string(), c.from_ranges.len()))
                .collect::<Vec<_>>()
        };
        let counted = |calls: &[(&str, usize)]| {
            calls
                .iter()
                .map(|&(name, calls)| (name.to_owned(), calls))
                .collect::<Vec<_>>()
        };
        assert_eq!(callers(&getter), counted(&[("update", 2), ("read", 1)]));
        assert_eq!(callers(&setter), counted(&[("plain", 1), ("update", 3)]));
        assert_eq!(callers(&property), counted(&[("own", 2)]));
        let callees = |name: &str| {
            let caller = only_callable(db, file, at(kt, name, 0));
            let mut calls: Vec<_> = outgoing_calls(db, &caller)
                .into_iter()
                .map(|c| (c.item.name.to_string(), c.from_ranges.len()))
                .collect();
            calls.sort();
            calls
        };
        assert_eq!(callees("plain"), counted(&[("setSize", 1)]));
        assert_eq!(
            callees("update"),
            counted(&[("getSize", 2), ("setSize", 3)])
        );
        assert_eq!(callees("read"), counted(&[("getSize", 1)]));
        assert_eq!(callees("own"), counted(&[("n", 2)]));
        // The hierarchy of an update starts from both accessors.
        assert!(callables_at(db, file, at(kt, "size++", 0)) == [getter, setter]);
        assert!(callables_at(db, file, at(kt, "size = 1", 0)) == [setter]);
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
