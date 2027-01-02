// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Go to type definition and go to implementation (SPC-0280), and the
//! override relation that implementation and find references share.

use std::collections::VecDeque;

use rowan::TextSize;
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::Language;
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::{DefKind, MemberId};
use vlie_item_tree::expect_actual::{ExpectActualKind, workspace_expect_actual_index};
use vlie_item_tree::{MemberItem, Modifiers, Visibility};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId, VlieDatabase};
use vlie_type_model::{Type, TypeKind};

pub use vlie_analysis::reference_types::{all_supertypes, class_of, member_supertypes};

use crate::expression_types::{expression_type, inferred_property_type};
use crate::hierarchy::subtypes;
use crate::moniker::{
    array_element_in, is_box_of, open_parameter_erasure, own_variable_erasure, param_type_refs,
    primitive_letter, resolve_in, type_descriptor,
};
use crate::navigation::{
    NavTarget, def_location, def_target, location_target, symbol_at, symbol_view, symbols_at,
    type_decl, use_at,
};
use crate::references::OverrideFamily;

/// The class of the expression or declaration at `offset` (REQ-8607): inside
/// a body the type inference gave the expression around the name, and on a
/// declaration its declared type.
pub fn type_definition_type<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    offset: TextSize,
) -> Option<TypeId<'db>> {
    if !crate::semantic(db) {
        return None;
    }
    let parse = vlie_parse_queries::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let token = use_at(&root, offset)?;
    // A declaration's own name resolves to its declared (or inferred) type
    // directly so an enclosing expression such as an anonymous class or block
    // never shadows a member declared inside it.
    if let Some(symbol) = crate::navigation::declaration_symbol(db, file, &token) {
        symbol_type(db, file, symbol)
    } else {
        expression_type(db, file, token.text_range())
            .and_then(|ty| class_of(db, ty))
            .or_else(|| symbol_type(db, file, symbol_at(db, file, offset)?))
    }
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
            let inference = vlie_inference_bodies::inference(db, body_owner);
            class_of(db, *inference.binding_types.get(binding)?)
        }
        _ => None,
    }
}

/// The class a field's, property's or method's declared type names, in
/// source or in a class file.
pub fn declared_type<'db>(
    db: &'db dyn Db,
    member: MemberId<'db>,
    declaration: impl FnOnce() -> std::sync::Arc<vlie_declaration_index::TypeDecl>,
) -> Option<TypeId<'db>> {
    let ty = match member.owner.origin(db) {
        DeclOrigin::Source(file) => {
            let tree = vlie_item_tree::queries::item_tree(db, db.lookup_file(file)?);
            if let Some(class) =
                vlie_declaration_index::class_item_for_fqn(tree, &member.owner.fqn(db))
            {
                match class.members.get(member.index as usize)? {
                    MemberItem::Field(f) => f.type_ref.clone(),
                    MemberItem::Property(p) => p.type_ref.clone()?,
                    MemberItem::Method(f) => f.return_type.clone()?,
                    _ => return None,
                }
            } else {
                match tree.items.get(member.index as usize)? {
                    vlie_item_tree::Item::Property(p) => p.type_ref.clone()?,
                    vlie_item_tree::Item::Function(f) => f.return_type.clone()?,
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
pub fn implementation(db: &VlieDatabase, file: SourceFile, offset: TextSize) -> Vec<NavTarget> {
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
    view: vlie_declaration_index::ClassViewKey<'db>,
    symbol: &DefKind<'db>,
) -> Vec<NavTarget> {
    if let Some(owner) = vlie_analysis_symbols::symbol::owner_of(symbol)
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
            for candidate in overriders_declared_in(db, reader, equivalent) {
                if let Some(target) = def_target(db, &candidate.member)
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
        .filter(|d| {
            vlie_declaration_index::declaration_resolver::expect_actual_matches(db, d, expected)
        })
        .filter_map(|d| location_target(db, d.file, d.ast_id))
        .filter(|target| seen.insert(target.clone()))
        .collect()
}

/// Every workspace subtype of `tid`, nearest first.
pub fn all_subtypes<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Vec<TypeId<'db>> {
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
    view: vlie_declaration_index::ClassViewKey<'db>,
    symbol: &DefKind<'db>,
) -> bool {
    if !actuals(db, symbol).is_empty() {
        return true;
    }
    match symbol {
        DefKind::Type(tid) => !subtypes(db, *tid).is_empty(),
        DefKind::Function(member) | DefKind::Property(member) => {
            let Some(compared) = Compared::declared(db, view, *symbol) else {
                return false;
            };
            instance_member(db, view, *member)
                && for_each_subtype(db, member.owner, |sub| {
                    !related_members(db, view, sub, &compared, Direction::Below).is_empty()
                })
        }
        _ => false,
    }
}

/// Whether a workspace subtype of `method`'s class inherits `method` and one
/// of a class unrelated to that one, of which either implements the other:
/// `class B extends A implements I`, where `A` has the method `I` asks for.
pub fn implements_through_subtype<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    method: MemberId<'db>,
) -> bool {
    joined_through_subtypes(db, view, method, |_| true)
}

/// The declarations that are one method or property with `symbol`: its
/// override family, and the family of each method that a subclass makes one
/// with a method of it, as it inherits both. `symbol` is the first.
pub fn connected_family<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    symbol: DefKind<'db>,
) -> OverrideFamily<DefKind<'db>> {
    let mut members = Vec::new();
    let mut certain = true;
    let mut seen = FxHashSet::default();
    let mut pending = vec![symbol];
    while let Some(next) = pending.pop() {
        if seen.contains(&next) {
            continue;
        }
        db.unwind_if_revision_cancelled();
        let family = crate::references::judged_override_family(db, &next);
        certain &= family.certain;
        for member in family.members {
            if !seen.insert(member) {
                continue;
            }
            members.push(member);
            if let DefKind::Function(method) = member {
                let view = crate::references::declaring_view(db, method.owner).unwrap_or(view);
                joined_through_subtypes(db, view, method, |related| {
                    certain &= related.certain;
                    pending.push(related.member);
                    false
                });
            }
        }
    }
    OverrideFamily { members, certain }
}

/// Visit the methods that a workspace subtype inherits beside `method`, one
/// implementing the other, until `visit` answers `true`; whether it did. Two
/// views or two subtypes can give one method twice.
pub fn joined_through_subtypes<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    method: MemberId<'db>,
    visit: impl FnMut(Related<'db>) -> bool,
) -> bool {
    if !instance_member(db, view, method) {
        return false;
    }
    Compared::declared(db, view, DefKind::Function(method))
        .is_some_and(|compared| for_each_joined(db, view, method.owner, &compared, visit))
}

/// Visit the members related to `compared`, a member of `owner`, in the
/// classes unrelated to `owner` that a workspace subtype of `owner` has as
/// supertypes too, until `visit` answers `true`; whether it did. The subtype
/// decides which member is related, by the arguments it gives both classes.
fn for_each_joined<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    compared: &Compared<'db>,
    mut visit: impl FnMut(Related<'db>) -> bool,
) -> bool {
    let mut above: FxHashSet<_> = all_supertypes(db, view, owner).into_iter().collect();
    above.extend(implicit_any(db, view, owner));
    // Subtypes share most of their supertypes, and few of those have a
    // member of the name.
    let mut candidates: FxHashMap<_, bool> = FxHashMap::default();
    for_each_subtype(db, owner, |sub| {
        let view = crate::references::declaring_view(db, sub).unwrap_or(view);
        all_supertypes(db, view, sub)
            .into_iter()
            .filter(|&class| {
                *candidates.entry((view, class)).or_insert_with(|| {
                    class != owner
                        && !above.contains(&class)
                        && !all_supertypes(db, view, class).contains(&owner)
                        && compared.may_relate_to(db, view, class)
                })
            })
            .flat_map(|class| related_members(db, view, class, compared, Direction::Beside(sub)))
            .any(&mut visit)
    })
}

/// Whether a lambda can implement `class` or a workspace subtype of it, or
/// whether it can isn't known.
pub fn has_functional_interface<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    class: TypeId<'db>,
) -> bool {
    let functional = |view, class: TypeId<'db>| {
        // An anonymous class has no declaration to read, but is no interface.
        !matches!(class.origin(db), DeclOrigin::Anonymous { .. })
            && vlie_inference_bodies::is_functional_interface(db, view, class) != Some(false)
    };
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
/// of `class`, its workspace subtypes and their supertypes. The root of the
/// hierarchy is one though no source names it.
pub fn related_classes<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    class: TypeId<'db>,
) -> Vec<(vlie_declaration_index::ClassViewKey<'db>, TypeId<'db>)> {
    let mut related: Vec<_> = all_supertypes(db, view, class)
        .into_iter()
        .chain(implicit_any(db, view, class))
        .map(|sup| (view, sup))
        .collect();
    let mut seen: FxHashSet<_> = related.iter().copied().collect();
    for sub in all_subtypes(db, class) {
        let view = crate::references::declaring_view(db, sub).unwrap_or(view);
        let above = all_supertypes(db, view, sub);
        for class in std::iter::once(sub).chain(above) {
            if seen.insert((view, class)) {
                related.push((view, class));
            }
        }
    }
    related.retain(|&(_, related)| related != class);
    related
}

/// `kotlin.Any` for a Kotlin interface, whose supertypes leave it out,
/// although each of its implementations inherits the members of `Any`.
fn implicit_any<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    class: TypeId<'db>,
) -> Option<TypeId<'db>> {
    if !crate::spelling::declared_in_kotlin(db, class)
        || !type_decl(db, view, class).kind(db).is_interface_like()
    {
        return None;
    }
    vlie_declaration_index::resolve_type_id_in_view(db, view, "kotlin", "Any")
        .or_else(|| vlie_declaration_index::kotlin_builtin_type_id_in_view(db, view, "Any"))
}

/// The members in workspace subtypes that override `symbol`, or that may
/// override it where a type that decides it doesn't resolve.
pub fn overriders<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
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
    let Some(compared) = Compared::declared(db, view, symbol) else {
        return Vec::new();
    };
    all_subtypes(db, member.owner)
        .into_iter()
        .flat_map(|sub| related_members(db, view, sub, &compared, Direction::Below))
        .map(|related| related.member)
        .collect()
}

/// The members that override `symbol` in the workspace subtypes `reader`
/// declares, whose supertypes there lead to `symbol`'s class: another
/// compilation can give a library class of one name other supertypes.
pub fn overriders_declared_in<'db>(
    db: &'db dyn Db,
    reader: vlie_declaration_index::ClassViewKey<'db>,
    symbol: DefKind<'db>,
) -> Vec<Related<'db>> {
    let (DefKind::Function(member) | DefKind::Property(member)) = symbol else {
        return Vec::new();
    };
    if !instance_member(db, reader, member) {
        return Vec::new();
    }
    let Some(compared) = Compared::declared(db, reader, symbol) else {
        return Vec::new();
    };
    all_subtypes(db, member.owner)
        .into_iter()
        .filter(|&sub| {
            crate::references::declaring_view(db, sub) == Some(reader)
                && all_supertypes(db, reader, sub).contains(&member.owner)
        })
        .flat_map(|sub| related_members(db, reader, sub, &compared, Direction::Below))
        .collect()
}

/// The members in supertypes that `symbol` overrides, or may override where a
/// type that decides it doesn't resolve.
pub fn overridden<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    symbol: DefKind<'db>,
) -> Vec<DefKind<'db>> {
    related_above(db, view, symbol)
        .into_iter()
        .map(|related| related.member)
        .collect()
}

/// [`overridden`], each with whether it is certain.
pub fn related_above<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    symbol: DefKind<'db>,
) -> Vec<Related<'db>> {
    let (DefKind::Function(member) | DefKind::Property(member)) = symbol else {
        return Vec::new();
    };
    // JLS 8.4.8.1: static and private members cannot participate in an
    // override relation. Avoid enumerating workspace subtypes for them.
    if !instance_member(db, view, member) {
        return Vec::new();
    }
    let Some(compared) = Compared::declared(db, view, symbol) else {
        return Vec::new();
    };
    all_supertypes(db, view, member.owner)
        .into_iter()
        .flat_map(|sup| related_members(db, view, sup, &compared, Direction::Above))
        .collect()
}

/// The members of related classes that `symbol` would replace, or be replaced
/// by, if its name were `name`: it would override, implement or hide them, or
/// they it, or the language would refuse the pair. A member of which that
/// isn't known counts.
pub fn replaced_under<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    symbol: DefKind<'db>,
    name: &str,
) -> Vec<DefKind<'db>> {
    let (DefKind::Function(member) | DefKind::Property(member)) = symbol else {
        return Vec::new();
    };
    let compared = Compared {
        symbol,
        name: name.into(),
        relation: Relation::Replaces,
    };
    let owner = member.owner;
    let mut above: FxHashSet<_> = all_supertypes(db, view, owner).into_iter().collect();
    above.extend(implicit_any(db, view, owner));
    let mut found: Vec<Related<'db>> = Vec::new();
    for (view, class) in related_classes(db, view, owner) {
        db.unwind_if_revision_cancelled();
        if above.contains(&class) {
            found.extend(related_members(
                db,
                view,
                class,
                &compared,
                Direction::Above,
            ));
        } else if all_supertypes(db, view, class).contains(&owner) {
            found.extend(related_members(
                db,
                view,
                class,
                &compared,
                Direction::Below,
            ));
        }
    }
    for_each_joined(db, view, owner, &compared, |related| {
        found.push(related);
        false
    });
    let mut seen = FxHashSet::default();
    found
        .into_iter()
        .map(|related| related.member)
        .filter(|&member| seen.insert(member))
        .collect()
}

mod functions;
mod properties;
mod relation;
mod signatures;
pub use relation::Related;
use relation::{Compared, Direction, Relation, instance_member, related_members};
pub use signatures::changed::{ChangedMethod, collide};
