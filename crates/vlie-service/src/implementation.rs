// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Go to type definition and go to implementation (SPC-0280), and the
//! override relation that implementation and find references share.

use std::collections::VecDeque;

use rowan::TextSize;
use rustc_hash::FxHashSet;
use vlie_common::Language;
use vlie_def::expect_actual::{ExpectActualKind, workspace_expect_actual_index};
use vlie_def::{MemberDeclKind, MemberItem, Modifiers, Visibility};
use vlie_hir::{DefKind, MemberId};
use vlie_parser::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};
use vlie_types::{Type, TypeKind};

pub(crate) use vlie_analysis::reference_types::{all_supertypes, class_of, member_supertypes};

use crate::expression_types::{expression_type, inferred_property_type};
use crate::hierarchy::subtypes;
use crate::moniker::{
    array_element_in, param_erasures, param_type_refs, primitive_letter, resolve_in,
    type_descriptor,
};
use crate::navigation::{
    Destination, NavTarget, def_location, def_target, destination, location_target, symbol_at,
    symbol_view, symbols_at, type_decl, use_at,
};

/// The declaration of the type of the expression or declaration at
/// `offset` (REQ-8607): inside a body the type inference gave the
/// expression around the name, and on a declaration its declared type.
pub fn type_definition(db: &dyn Db, file: SourceFile, offset: TextSize) -> Vec<Destination> {
    if !crate::semantic(db) {
        return Vec::new();
    }
    let parse = vlie_parser::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let Some(token) = use_at(&root, offset) else {
        return Vec::new();
    };
    // A declaration's own name resolves to its declared (or inferred) type
    // directly so an enclosing expression such as an anonymous class or block
    // never shadows a member declared inside it.
    let tid = if let Some(symbol) = crate::navigation::declaration_symbol(db, file, &token) {
        symbol_type(db, file, symbol)
    } else {
        expression_type(db, file, token.text_range())
            .and_then(|ty| class_of(db, ty))
            .or_else(|| symbol_type(db, file, symbol_at(db, file, offset)?))
    };
    tid.and_then(|t| destination(db, Some(file.file_id(db)), &DefKind::Type(t)))
        .into_iter()
        .collect()
}

fn symbol_type<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    symbol: DefKind<'db>,
) -> Option<TypeId<'db>> {
    match symbol {
        DefKind::Type(tid) => Some(tid),
        DefKind::TypeAlias(loc) => crate::navigation::alias_class(db, file, loc),
        DefKind::Field(m) | DefKind::Function(m) => {
            declared_type(db, m, || type_decl(db, symbol_view(db, file), m.owner))
        }
        DefKind::Property(m) => {
            declared_type(db, m, || type_decl(db, symbol_view(db, file), m.owner))
                .or_else(|| inferred_property_type(db, m).and_then(|ty| class_of(db, ty)))
        }
        // A local's or parameter's own name stands in no expression, so
        // its type is the one inference gave the binding.
        DefKind::Local {
            body_owner,
            binding,
        } => {
            let inference = vlie_infer::inference(db, body_owner);
            class_of(db, *inference.binding_types.get(binding)?)
        }
        _ => None,
    }
}

/// The class a field's, property's or method's declared type names, in
/// source or in a class file.
pub(crate) fn declared_type<'db>(
    db: &'db dyn Db,
    member: MemberId<'db>,
    declaration: impl FnOnce() -> std::sync::Arc<vlie_def::TypeDecl>,
) -> Option<TypeId<'db>> {
    let ty = match member.owner.origin(db) {
        DeclOrigin::Source(file) => {
            let tree = vlie_def::queries::item_tree(db, db.lookup_file(file)?);
            if let Some(class) = vlie_def::class_item_for_fqn(tree, &member.owner.fqn(db)) {
                match class.members.get(member.index as usize)? {
                    MemberItem::Field(f) => f.type_ref.clone(),
                    MemberItem::Property(p) => p.type_ref.clone()?,
                    MemberItem::Method(f) => f.return_type.clone()?,
                    _ => return None,
                }
            } else {
                match tree.items.get(member.index as usize)? {
                    vlie_def::Item::Property(p) => p.type_ref.clone()?,
                    vlie_def::Item::Function(f) => f.return_type.clone()?,
                    _ => return None,
                }
            }
        }
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => {
            match crate::navigation::body_member_item(db, member)? {
                MemberItem::Field(f) => f.type_ref,
                MemberItem::Property(p) => p.type_ref?,
                MemberItem::Method(f) => f.return_type?,
                _ => return None,
            }
        }
        // A class file's member carries the type its signature names, a
        // field's or property's own and a method's return type.
        DeclOrigin::Bytecode => declaration().member_type_ref(db, member.index)?,
        _ => return None,
    };
    let (ty, _, _) = array_element_in(db, member.owner, &ty);
    resolve_in(db, member.owner, &ty)
}

/// The implementations of the declaration at `offset` (REQ-8608): every
/// workspace subtype of a type, at any depth, every declaration that
/// overrides a method or property, and every `actual` of an `expect`.
pub fn implementation(db: &dyn Db, file: SourceFile, offset: TextSize) -> Vec<NavTarget> {
    if db.availability() < vlie_salsa::AvailabilityLevel::FullyParsed {
        return Vec::new();
    }
    // A Kotlin property can override both accessors a name denotes.
    let mut seen = FxHashSet::default();
    symbols_at(db, file, offset)
        .into_iter()
        .filter_map(|symbol| match symbol {
            DefKind::TypeAlias(loc) => {
                crate::navigation::alias_class(db, file, loc).map(DefKind::Type)
            }
            symbol => Some(symbol),
        })
        .flat_map(|symbol| implementations(db, symbol_view(db, file), &symbol))
        .filter(|target| seen.insert(target.clone()))
        .collect()
}

/// The workspace implementations of the type, function or Kotlin property
/// `symbol`, the `actual`s of an `expect` first. `symbol` may be a library
/// declaration whose member index counts the members of the copy `view` reads
/// (ADR-0620).
pub fn implementations<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    symbol: &DefKind<'db>,
) -> Vec<NavTarget> {
    if let Some(owner) = crate::symbol::owner_of(symbol)
        && matches!(owner.origin(db), DeclOrigin::Bytecode)
        && matches!(symbol, DefKind::Function(_) | DefKind::Property(_))
    {
        let mut views = crate::references::family_views(db);
        if !views.contains(&view) {
            views.push(view);
        }
        let mut targets = Vec::new();
        let mut seen = FxHashSet::default();
        for (reader, equivalent) in crate::references::members_in_views(db, &views, view, *symbol) {
            db.unwind_if_revision_cancelled();
            let Some(owner) = crate::symbol::owner_of(&equivalent) else {
                continue;
            };
            let candidates = overriders(db, reader, equivalent);
            for candidate in candidates {
                if let Some(sub) = crate::symbol::owner_of(&candidate)
                    && crate::references::declaring_view(db, sub)
                        .is_some_and(|actual| actual == reader)
                    && all_supertypes(db, reader, sub).contains(&owner)
                    && let Some(target) = def_target(db, &candidate)
                    && seen.insert(target.clone())
                {
                    targets.push(target);
                }
            }
        }
        return targets;
    }
    let symbols: Vec<DefKind<'_>> = match symbol {
        DefKind::Type(tid) => all_subtypes(db, *tid)
            .into_iter()
            .map(DefKind::Type)
            .collect(),
        DefKind::Function(_) | DefKind::Property(_) => overriders(db, view, *symbol),
        _ => Vec::new(),
    };
    let mut targets = actuals(db, symbol);
    let mut seen: FxHashSet<NavTarget> = targets.iter().cloned().collect();
    for target in symbols.iter().filter_map(|s| def_target(db, s)) {
        if seen.insert(target.clone()) {
            targets.push(target);
        }
    }
    targets
}

/// The `actual` declarations that fulfill the Kotlin `expect` class, function
/// or property `symbol`, one in each source set that declares one. Empty for
/// any other symbol.
fn actuals(db: &dyn Db, symbol: &DefKind<'_>) -> Vec<NavTarget> {
    let kind = match symbol {
        DefKind::Type(_) => ExpectActualKind::Class,
        DefKind::Function(_) => ExpectActualKind::Function,
        DefKind::Property(_) => ExpectActualKind::Property,
        _ => return Vec::new(),
    };
    // Only a Kotlin declaration can be an `expect`, so a Java one needs no
    // workspace index.
    let Some(location) = def_location(db, symbol).filter(|location| {
        db.lookup_file(location.file)
            .is_some_and(|file| file.language(db) != Language::Java)
    }) else {
        return Vec::new();
    };
    let index = workspace_expect_actual_index(db);
    let Some(expected) = index.iter().find(|d| {
        d.is_expect
            && d.kind == kind
            && d.ast_id == location.ast_id
            && vlie_salsa::same_declaring_file(db, d.file, location.file)
    }) else {
        return Vec::new();
    };
    let mut seen = FxHashSet::default();
    index
        .iter()
        .filter(|d| d.fulfills(expected))
        .filter_map(|d| location_target(db, d.file, d.ast_id))
        .filter(|target| seen.insert(target.clone()))
        .collect()
}

/// Every workspace subtype of `tid`, nearest first.
fn all_subtypes<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Vec<TypeId<'db>> {
    let mut out = Vec::new();
    for_each_subtype(db, tid, |sub| {
        out.push(sub);
        false
    });
    out
}

/// Visit the workspace subtypes of `tid`, nearest first, until `visit`
/// answers `true`; whether it did.
fn for_each_subtype<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
    mut visit: impl FnMut(TypeId<'db>) -> bool,
) -> bool {
    let mut seen: FxHashSet<TypeId<'db>> = FxHashSet::default();
    let mut queue = VecDeque::from([tid]);
    while let Some(next) = queue.pop_front() {
        db.unwind_if_revision_cancelled();
        for sub in subtypes(db, next) {
            if seen.insert(sub) {
                if visit(sub) {
                    return true;
                }
                queue.push_back(sub);
            }
        }
    }
    false
}

/// Whether the type, function or Kotlin property `symbol` has a workspace
/// implementation, stopping at the first, which an implementations lens
/// shown only when something implements it asks for every declaration.
pub fn is_implemented<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    symbol: &DefKind<'db>,
) -> bool {
    if !actuals(db, symbol).is_empty() {
        return true;
    }
    match symbol {
        DefKind::Type(tid) => !subtypes(db, *tid).is_empty(),
        DefKind::Function(member) | DefKind::Property(member) => {
            instance_member(db, view, *member)
                && for_each_subtype(db, member.owner, |sub| {
                    !related_members(db, view, sub, *symbol, Direction::Below).is_empty()
                })
        }
        _ => false,
    }
}

/// Whether a workspace subtype of `method`'s class inherits `method` as the
/// implementation of a method that class doesn't declare a supertype of:
/// `class B extends A implements I`, where `A` has the method `I` asks for.
pub(crate) fn implements_through_subtype<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    method: MemberId<'db>,
) -> bool {
    !implemented_through_subtypes(db, view, method).is_empty()
}

/// The methods of supertypes of workspace subtypes of `method`'s class that
/// `method` implements through inheritance (`class B extends A implements I`).
pub(crate) fn implemented_through_subtypes<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    method: MemberId<'db>,
) -> Vec<DefKind<'db>> {
    let mut found = Vec::new();
    for sub in all_subtypes(db, method.owner) {
        let view = crate::references::declaring_view(db, sub).unwrap_or(view);
        for class in all_supertypes(db, view, sub) {
            if class == method.owner {
                continue;
            }
            for member in
                related_members(db, view, class, DefKind::Function(method), Direction::Above)
            {
                if !found.contains(&member) {
                    found.push(member);
                }
            }
        }
    }
    found
}

/// Whether a lambda can implement `class` or a workspace subtype of it, or
/// whether it can isn't known.
pub(crate) fn has_functional_interface<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    class: TypeId<'db>,
) -> bool {
    let functional =
        |view, class| vlie_infer::is_functional_interface(db, view, class) != Some(false);
    functional(view, class)
        || for_each_subtype(db, class, |sub| {
            functional(
                crate::references::declaring_view(db, sub).unwrap_or(view),
                sub,
            )
        })
}

/// The classes whose methods a method of `class` can override or be
/// overridden by, each with the view its declaration reads: the supertypes
/// of `class`, its workspace subtypes and their supertypes. `Object` is one
/// though no source names it.
pub(crate) fn related_classes<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    class: TypeId<'db>,
) -> Vec<(vlie_def::ClassViewKey<'db>, TypeId<'db>)> {
    let mut related: Vec<_> = all_supertypes(db, view, class)
        .into_iter()
        .map(|sup| (view, sup))
        .collect();
    for sub in all_subtypes(db, class) {
        let view = crate::references::declaring_view(db, sub).unwrap_or(view);
        let above = all_supertypes(db, view, sub);
        for class in std::iter::once(sub).chain(above) {
            if !related.contains(&(view, class)) {
                related.push((view, class));
            }
        }
    }
    related.retain(|&(_, related)| related != class);
    related
}

/// The members in workspace subtypes that override `symbol`.
pub fn overriders<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    symbol: DefKind<'db>,
) -> Vec<DefKind<'db>> {
    let (DefKind::Function(member) | DefKind::Property(member)) = symbol else {
        return Vec::new();
    };
    // JLS 8.4.8.1: static and private members cannot participate in an
    // override relation. Avoid enumerating workspace subtypes for them.
    if !instance_member(db, view, member) {
        return Vec::new();
    }
    all_subtypes(db, member.owner)
        .into_iter()
        .flat_map(|sub| related_members(db, view, sub, symbol, Direction::Below))
        .collect()
}

/// The members in supertypes that `symbol` overrides.
pub fn overridden<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    symbol: DefKind<'db>,
) -> Vec<DefKind<'db>> {
    let (DefKind::Function(member) | DefKind::Property(member)) = symbol else {
        return Vec::new();
    };
    // JLS 8.4.8.1: static and private members cannot participate in an
    // override relation. Avoid enumerating workspace subtypes for them.
    if !instance_member(db, view, member) {
        return Vec::new();
    }
    all_supertypes(db, view, member.owner)
        .into_iter()
        .flat_map(|sup| related_members(db, view, sup, symbol, Direction::Above))
        .collect()
}

#[derive(Clone, Copy)]
enum Direction {
    Above,
    Below,
}

/// Members of a related class connected by the override relation.
fn related_members<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    owner: TypeId<'db>,
    symbol: DefKind<'db>,
    direction: Direction,
) -> Vec<DefKind<'db>> {
    let mut found = Vec::new();
    if let DefKind::Function(method) = symbol {
        found.extend(
            matching_methods(db, view, owner, method)
                .into_iter()
                .filter(|&m| {
                    let (sub, sup) = match direction {
                        Direction::Below => (m, method),
                        Direction::Above => (method, m),
                    };
                    overrides(db, view, sub, sup)
                })
                .map(DefKind::Function),
        );
        if crate::spelling::declared_in_kotlin(db, method.owner)
            || !member_name(db, view, method)
                .is_some_and(|name| !crate::spelling::kotlin_properties(&name).is_empty())
        {
            return found;
        }
    }
    let candidates: Vec<_> = if let Some(items) = vlie_hir::local_or_anon_members(db, owner) {
        items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                let member = MemberId::new(owner, u32::try_from(i).ok()?);
                match item {
                    MemberItem::Property(_) => Some(DefKind::Property(member)),
                    MemberItem::Method(_) => Some(DefKind::Function(member)),
                    _ => None,
                }
            })
            .collect()
    } else {
        type_decl(db, view, owner)
            .members(db)
            .iter()
            .map(|m| crate::symbol::member_symbol(owner, m))
            .collect()
    };
    found.extend(
        candidates
            .into_iter()
            .filter(|candidate| match (*candidate, symbol) {
                (DefKind::Property(a), DefKind::Property(b)) => property_matches(db, view, a, b),
                (DefKind::Property(property), DefKind::Function(method))
                | (DefKind::Function(method), DefKind::Property(property)) => {
                    accessor_matches(db, view, property, method)
                }
                _ => false,
            }),
    );
    found
}

fn instance_member(db: &dyn Db, view: vlie_def::ClassViewKey<'_>, member: MemberId<'_>) -> bool {
    let (visibility, modifiers) =
        if let Some(item) = crate::navigation::body_member_item(db, member) {
            match item {
                MemberItem::Method(m) => (m.visibility, m.modifiers),
                MemberItem::Property(p) => (p.visibility, p.modifiers),
                _ => return false,
            }
        } else {
            let Some(m) = type_decl(db, view, member.owner).member(db, member.index) else {
                return false;
            };
            (m.visibility, m.modifiers)
        };
    visibility != Visibility::Private && !modifiers.contains(Modifiers::STATIC)
}

mod properties;
use properties::{accessor_matches, property_matches};

/// The methods `owner` declares with `method`'s name.
fn matching_methods<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    owner: TypeId<'db>,
    method: MemberId<'db>,
) -> Vec<MemberId<'db>> {
    let Some(name) = member_name(db, view, method) else {
        return Vec::new();
    };
    if let Some(items) = vlie_hir::local_or_anon_members(db, owner) {
        return items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                let MemberItem::Method(m) = item else {
                    return None;
                };
                (m.name.as_str() == name.as_str()).then(|| MemberId::new(owner, i as u32))
            })
            .collect();
    }
    type_decl(db, view, owner)
        .members_by_name(db, &vlie_def::Name::new(name.as_str()))
        .iter()
        .filter(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
        .map(|m| MemberId::new(owner, m.member_index))
        .collect()
}

fn member_name<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    member: MemberId<'db>,
) -> Option<smol_str::SmolStr> {
    crate::navigation::def_name(db, view, &DefKind::Function(member))
}

/// Whether `sub` overrides `sup`, which the caller has already found in a
/// supertype with the same name (JLS 8.4.8.1): neither is static or
/// private, and their parameters have the same erasure, where a type
/// variable in `sup`'s parameters stands for whatever type a parameterized
/// supertype gives it.
fn overrides<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    sub: MemberId<'db>,
    sup: MemberId<'db>,
) -> bool {
    let instance = |m: MemberId<'db>| instance_member(db, view, m);
    if !instance(sup) {
        return false;
    }
    if matches!(
        sub.owner.origin(db),
        DeclOrigin::Anonymous { .. } | DeclOrigin::Local { .. }
    ) {
        return body_class_overrides(db, view, sub, sup);
    }
    if !instance(sub) {
        return false;
    }
    let mine = param_erasures(db, view, sub.owner, sub.index);
    let theirs = param_erasures(db, view, sup.owner, sup.index);
    mine.len() == theirs.len()
        && mine
            .iter()
            .zip(&theirs)
            .enumerate()
            .all(|(i, (a, b))| match (a, b) {
                // A type variable of `sup`'s class stands for the argument
                // `sub`'s class gives it, which only a parameter of that type
                // overrides (BUG-0838); one left open matches anything.
                (_, None) => match substituted_erasure(db, view, sub.owner, sup, i) {
                    Some(expected) => a.as_ref() == Some(&expected),
                    None => true,
                },
                (Some(a), Some(b)) => a == b,
                (None, Some(_)) => false,
            })
}

/// Whether the method of a local or anonymous class `sub` overrides `sup`. Its
/// parameters are read from its syntax, which names their types as written:
/// each is resolved through its file's imports and compared by erasure, and
/// one its file's imports don't resolve, such as a member type of the class
/// the expression sits in, by its simple name. A type variable of `sup`'s
/// class stands for the argument the anonymous class's supertype gives it,
/// so `compare(String, String)` in `new Comparator<String>() { .. }`
/// overrides `compare(T, T)` and `compare(Object, Object)` doesn't.
fn body_class_overrides<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    sub: MemberId<'db>,
    sup: MemberId<'db>,
) -> bool {
    let Some(method) = vlie_hir::local_or_anon_member_method(db, sub.owner, sub.index) else {
        return false;
    };
    if method.visibility == Visibility::Private || method.modifiers.contains(Modifiers::STATIC) {
        return false;
    }
    let theirs = param_erasures(db, view, sup.owner, sup.index);
    method.params.len() == theirs.len()
        && method
            .params
            .iter()
            .zip(&theirs)
            .enumerate()
            .all(|(i, (param, erasure))| {
                let expected = match erasure {
                    Some(erasure) => erasure.clone(),
                    None => match substituted_erasure(db, view, sub.owner, sup, i) {
                        Some(expected) => expected,
                        None => return true,
                    },
                };
                match crate::moniker::open_parameter_erasure(db, sub.owner, &param.type_ref) {
                    Some(written) => written == expected,
                    None => written_matches(&param.type_ref, &expected),
                }
            })
}

/// Whether the type `written` in source, by its simple name, is the one the
/// descriptor `erasure` names; an array matches element by element.
fn written_matches(written: &vlie_def::TypeRef, erasure: &str) -> bool {
    match written.unannotated() {
        vlie_def::TypeRef::Named { name, .. } => erasure.strip_suffix(';').is_some_and(|binary| {
            binary.ends_with(&format!("/{name}"))
                || binary.ends_with(&format!("${name}"))
                || binary == format!("L{name}")
        }),
        vlie_def::TypeRef::Primitive(p) => {
            erasure.len() == 1 && erasure.starts_with(primitive_letter(*p))
        }
        vlie_def::TypeRef::Array { element, .. } => erasure
            .strip_prefix('[')
            .is_some_and(|inner| written_matches(element, inner)),
        _ => false,
    }
}

/// The erasure of the `index`th parameter of `sup` as `sub_owner` sees it,
/// when that parameter is a type variable of `sup`'s class, or an array of
/// one, and `sub_owner`'s supertype `sup`'s class gives it a class: `String` for `put(T)` in a
/// class that extends `A<String>`. `None` when the parameter is the
/// method's own type variable or the argument is a type variable too.
fn substituted_erasure<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    sub_owner: TypeId<'db>,
    sup: MemberId<'db>,
    index: usize,
) -> Option<String> {
    let parameters = param_type_refs(db, view, sup.owner, sup.index);
    let (element, dimensions, boxed) = array_element_in(db, sup.owner, parameters.get(index)?);
    let name = match &element {
        vlie_def::TypeRef::Named {
            qualifier, name, ..
        } if qualifier.is_empty() => name,
        vlie_def::TypeRef::TypeVariable { name, .. } => name,
        _ => return None,
    };
    let position = type_decl(db, view, sup.owner)
        .type_params(db)
        .iter()
        .position(|p| p.name == *name)?;
    let declared = crate::signature::declared_type(db, view, sub_owner);
    let argument = vlie_infer::parameterized_supertypes(db, view, declared)
        .iter()
        .find_map(|supertype| match supertype.kind(db) {
            // A supertype takes no wildcard argument (JLS 8.1.4).
            TypeKind::Applied { base, args, .. } if *base == sup.owner => {
                match args.get(position)? {
                    vlie_types::TypeArg::Invariant(argument) => Some(*argument),
                    _ => None,
                }
            }
            _ => None,
        })?;
    let erased = type_descriptor(db, argument, boxed)?;
    Some(format!("{}{erased}", "[".repeat(dimensions)))
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    fn at(text: &str, needle: &str, nth: usize) -> TextSize {
        TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
    }

    fn starts(targets: &[NavTarget]) -> Vec<TextSize> {
        targets.iter().map(|t| t.focus_range.start()).collect()
    }

    fn in_workspace(destinations: Vec<Destination>) -> Vec<NavTarget> {
        destinations
            .into_iter()
            .map(|d| match d {
                Destination::Workspace(t) => t,
                Destination::Library(l) => panic!("a library destination: {l:?}"),
            })
            .collect()
    }

    #[test]
    fn a_type_definition_follows_the_expression_and_the_declaration() {
        let text = "class Box {}\nclass A { Box field; Box make() { return field; } \
                    void f() { Box local = make(); local.hashCode(); } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let box_at = at(text, "Box", 0);
        for (needle, nth) in [
            ("field", 0),
            ("field", 1),
            ("make", 0),
            ("make", 1),
            ("local", 1),
        ] {
            assert_eq!(
                starts(&in_workspace(type_definition(
                    db.db(),
                    file,
                    at(text, needle, nth)
                ))),
                [box_at],
                "{needle} #{nth}"
            );
        }
    }

    /// REQ-8607: type definition answers on a local's, a parameter's and a
    /// for-each variable's own name, as on their uses.
    #[test]
    fn a_type_definition_answers_on_a_local_declaration() {
        let text = "class Box {}\nclass A { void f(Box param) { Box local = param; \
                    for (Box each : new Box[0]) {} } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        for needle in ["param)", "local", "each"] {
            assert_eq!(
                starts(&in_workspace(type_definition(
                    db.db(),
                    file,
                    at(text, needle, 0)
                ))),
                [at(text, "Box", 0)],
                "{needle}"
            );
        }
    }

    #[test]
    fn property_override_implements_java_getter() {
        let java = "package p; public interface Named { String getName(); }";
        let kt = "package p\nclass User(override val name: String) : Named";
        let mut db = TestDb::new();
        let (java_file, _) = db.add_java(java);
        let (_, kt_id) = db.add_kotlin(kt);
        db.seal_workspace();
        let targets = implementation(db.db(), java_file, at(java, "getName", 0));
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].file, kt_id);
        assert_eq!(targets[0].focus_range.start(), at(kt, "name", 0));
    }

    #[test]
    fn non_overridable_members_do_not_search_subtypes() {
        use crate::references::{Reference, ReferenceKind, find_references};
        use parking_lot::Mutex;
        use rowan::TextRange;
        use std::sync::Arc;

        let at = |text: &str, name: &str, nth| {
            TextSize::from(text.match_indices(name).nth(nth).unwrap().0 as u32)
        };
        for (text, kotlin, name) in [
            (
                "class A { private void secret() {} void use() { secret(); } }",
                false,
                "secret",
            ),
            (
                "class A { static void secret() {} void use() { secret(); } }",
                false,
                "secret",
            ),
            (
                "class A { private fun secret() {} fun use() { secret() } }",
                true,
                "secret",
            ),
        ] {
            let logs = Arc::new(Mutex::new(None));
            let mut db = TestDb::with_logs(logs.clone());
            let (file, id) = if kotlin {
                db.add_kotlin(text)
            } else {
                db.add_java(text)
            };
            db.add_java("class Other { void secret() {} }");
            db.seal_workspace();
            let symbol = symbol_at(db.db(), file, at(text, name, 0)).unwrap();
            *logs.lock() = Some(Vec::new());
            let found = find_references(db.db(), &symbol, false);
            let ran = logs.lock().take().unwrap();
            assert_eq!(
                found,
                [Reference {
                    file: id,
                    range: TextRange::at(at(text, name, 1), TextSize::of(name)),
                    kind: ReferenceKind::Read
                }]
            );
            assert!(
                !ran.iter().any(
                    |e| e.contains("workspace_spelled_subtypes") || e.contains("body_subtypes")
                ),
                "{ran:?}"
            );
        }
    }

    #[test]
    fn implementations_are_subtypes_and_overriders() {
        let text = "interface Shape<T> { void draw(T on); void size(int n); }\n\
                    class Square implements Shape<String> { public void draw(String on) {} \
                    public void size(long n) {} }\n\
                    class Big extends Square { public void draw(String on) {} }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        assert_eq!(
            starts(&implementation(db.db(), file, at(text, "Shape", 0))),
            [at(text, "Square", 0), at(text, "Big", 0)]
        );
        assert_eq!(
            starts(&implementation(db.db(), file, at(text, "draw", 0))),
            [at(text, "draw", 1), at(text, "draw", 2)]
        );
        // `size(long)` overloads `size(int)`; it doesn't override it.
        assert!(implementation(db.db(), file, at(text, "size", 0)).is_empty());
    }

    /// REQ-8608: a property of a local class's primary constructor overrides
    /// like one in its body, with or without a body.
    #[test]
    fn a_local_class_header_property_implements() {
        for text in [
            "interface HasX { val x: Int }\nfun f() { class Local(override val x: Int) : HasX }\n",
            "interface HasX { val x: Int }\n\
             fun f() { class Local(override val x: Int) : HasX { fun g() = x } }\n",
        ] {
            let mut db = vlie_salsa::TestDb::new();
            let file = db.add_file_lang(text, vlie_salsa::Language::Kotlin).0;
            db.seal_workspace();
            let found = starts(&implementation(db.db(), file, at(text, "x", 0)));
            assert_eq!(found, [at(text, "x", 1)], "{text}");
        }
    }

    /// REQ-9850, REQ-8608: a class declared in a method body implements the
    /// type and its methods.
    #[test]
    fn implementations_include_local_classes() {
        use vlie_salsa::Language::{Java, Kotlin};
        for (language, text) in [
            (
                Java,
                "interface Shape { void draw(); }\n\
                 class User { void f() { class Local implements Shape { public void draw() {} } } }",
            ),
            (
                Kotlin,
                "interface Shape { fun draw() }\n\
                 fun f() { class Local : Shape { override fun draw() {} } }\n",
            ),
        ] {
            let mut db = vlie_salsa::TestDb::new();
            let file = db.add_file_lang(text, language).0;
            db.seal_workspace();
            let found = starts(&implementation(db.db(), file, at(text, "Shape", 0)));
            assert_eq!(found, [at(text, "Local", 0)], "{language:?}");
            let found = starts(&implementation(db.db(), file, at(text, "draw", 0)));
            assert_eq!(found, [at(text, "draw", 1)], "{language:?}");

            let shape = crate::type_at(db.db(), file, at(text, "Shape", 0)).unwrap();
            let items: Vec<_> = crate::subtypes(db.db(), shape)
                .into_iter()
                .filter_map(|t| crate::type_item(db.db(), t))
                .collect();
            assert_eq!(items.len(), 1, "{language:?}");
            assert_eq!(items[0].name, "Local");
            assert!(items[0].symbol.is_none());
            // The item's selection finds the class again, and its supertypes.
            let local =
                crate::hierarchy::body_class_at(db.db(), file, at(text, "Local", 0)).unwrap();
            assert_eq!(crate::supertypes(db.db(), local).last(), Some(&shape));
        }
    }

    /// REQ-8608: an anonymous class implements its supertype and overrides
    /// its methods, as a named subclass does, and an overload in it doesn't.
    #[test]
    fn implementations_include_anonymous_classes() {
        let text = "interface Greeter { void hi(); }\n\
                    class U {\n  Greeter g = new Greeter() { public void hi() {} void hi(int n) {} };\n}";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        assert_eq!(
            implementation(db.db(), file, at(text, "Greeter", 0)).len(),
            1,
            "the anonymous class"
        );
        assert_eq!(
            starts(&implementation(db.db(), file, at(text, "hi", 0))),
            [at(text, "hi", 1)]
        );
        let arrays = "interface Sink { void accept(byte[] b); }\n\
                      class U {\n  Sink s = new Sink() { public void accept(byte[] b) {} };\n}";
        let mut db = TestDb::new();
        let file = db.add_java(arrays).0;
        db.seal_workspace();
        assert_eq!(
            starts(&implementation(db.db(), file, at(arrays, "accept", 0))),
            [at(arrays, "accept", 1)],
            "an array parameter"
        );
    }

    /// JLS 8.4.8.1: an anonymous class's method overrides by the erasure of
    /// the types its file's imports resolve, so a class of the same simple
    /// name from another package is an overload, and a type variable of
    /// the supertype stands for the argument the anonymous class gives it.
    #[test]
    fn an_anonymous_override_resolves_its_parameter_types() {
        let mut db = TestDb::new();
        let (_, _) = db.add_file_at(
            "a/Item.java",
            "package a;\npublic class Item {}",
            vlie_salsa::Language::Java,
        );
        let (_, _) = db.add_file_at(
            "b/Item.java",
            "package b;\npublic class Item {}",
            vlie_salsa::Language::Java,
        );
        let api = "package a;\npublic interface Sink<T> { void take(Item i); void put(T t); }";
        let (api_file, _) = db.add_file_at("a/Sink.java", api, vlie_salsa::Language::Java);
        let user = "package c;\nimport a.Sink;\nimport a.Item;\nclass S {}\nclass N {}\n\
                    class U {\n  class Item {}\n  Sink<S> one = new Sink<S>() {\n    \
                    public void take(b.Item i) {}\n    public void put(S t) {}\n  };\n  \
                    Sink<S> two = new Sink<S>() {\n    \
                    public void take(a.Item i) {}\n    public void put(N t) {}\n  };\n  Sink<S> three = new Sink<S>() { public void take(Item i) {} };\n}";
        let (_, user_id) = db.add_file_at("c/U.java", user, vlie_salsa::Language::Java);
        db.seal_workspace();
        let found = |needle: &str| -> Vec<(vlie_common::FileId, TextSize)> {
            implementation(db.db(), api_file, at(api, needle, 0))
                .iter()
                .map(|t| (t.file, t.focus_range.start()))
                .collect()
        };
        assert_eq!(found("take"), [(user_id, at(user, "take", 1))]);
        assert_eq!(found("put"), [(user_id, at(user, "put", 0))]);
    }

    /// BUG-0838, JLS 8.4.8.1: a method of a subclass of `A<String>`
    /// overrides `A<T>.put(T)` only when it takes a `String`, so an overload
    /// taking an `Integer` is no implementation of it.
    #[test]
    fn an_overload_in_a_parameterized_subclass_overrides_nothing() {
        let text = "class S {}\nclass N {}\nclass A<T> { void put(T value) {} }\n\
                    class B extends A<S> { void put(N value) {} }\n\
                    class C extends A<S> { void put(S value) {} }\n\
                    class D<U> extends A<U> { void put(U value) {} }\n\
                    class E<U> extends A<S> { void put(N value) {} }\n\
                    class F<U> extends A<S> { void put(S value) {} }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        assert_eq!(
            starts(&implementation(db.db(), file, at(text, "put", 0))),
            [at(text, "put", 2), at(text, "put", 3), at(text, "put", 5)]
        );
    }

    /// An array of a type variable stands for an array of its argument.
    #[test]
    fn a_method_that_takes_an_array_of_the_type_argument_overrides() {
        let text = "class S {}\nclass N {}\nclass A<T> { void put(T[] value) {} }\n\
                    class B extends A<S> { void put(N[] value) {} }\n\
                    class C extends A<S> { void put(S[] value) {} }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        assert_eq!(
            starts(&implementation(db.db(), file, at(text, "put", 0))),
            [at(text, "put", 2)]
        );
    }

    #[test]
    fn kotlin_body_class_overrides_methods_with_primitive_parameters() {
        let text = "interface Adder { fun add(x: Int, ys: IntArray) }\n\
                    fun f() {\n\
                      val o = object : Adder { override fun add(x: Int, ys: IntArray) {} }\n\
                      class Local : Adder { override fun add(x: Int, ys: IntArray) {} }\n\
                    }\n";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        assert_eq!(
            starts(&implementation(db.db(), file, at(text, "add", 0))),
            [at(text, "add", 1), at(text, "add", 2)]
        );
    }

    #[test]
    fn kotlin_overrides_match_substituted_generic_array_parameters() {
        let text = "class Box\n\
                    class Other\n\
                    interface I<T> { fun take(a: Array<T>) }\n\
                    class GoodInt : I<Int> { override fun take(a: Array<Int>) {} }\n\
                    class GoodBox : I<Box> { override fun take(a: Array<Box>) {} }\n\
                    class Wrong : I<Box> { fun take(a: Array<Other>) {} }\n";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        assert_eq!(
            starts(&implementation(db.db(), file, at(text, "take", 0))),
            [at(text, "take", 1), at(text, "take", 2)]
        );
    }

    #[test]
    fn type_definition_handles_multidimensional_arrays_and_top_level_kotlin() {
        let java = "class Box {}\n\
                    class A {\n\
                      Box[][] grid;\n\
                      void f() {\n\
                        class L { Box item; Box read() { return item; } }\n\
                        Object o = new Object() { Box anonItem; };\n\
                      }\n\
                    }";
        let mut db = TestDb::new();
        let file = db.add_java(java).0;
        db.seal_workspace();
        let box_at = at(java, "Box", 0);
        for needle in ["grid", "item", "anonItem"] {
            assert_eq!(
                starts(&in_workspace(type_definition(
                    db.db(),
                    file,
                    at(java, needle, 0)
                ))),
                [box_at],
                "{needle}"
            );
        }

        let kt =
            "class Box\nfun make(): Box = Box()\nval declared: Box = Box()\nval inferred = Box()\n";
        let mut db = TestDb::new();
        let file = db.add_kotlin(kt).0;
        db.seal_workspace();
        let box_at = at(kt, "Box", 0);
        for needle in ["make", "declared", "inferred"] {
            assert_eq!(
                starts(&in_workspace(type_definition(
                    db.db(),
                    file,
                    at(kt, needle, 0)
                ))),
                [box_at],
                "{needle}"
            );
        }
    }
}
