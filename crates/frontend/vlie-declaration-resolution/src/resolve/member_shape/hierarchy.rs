// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type arguments composed along member inheritance paths.

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};

use super::erasure::{erase_supertype_arg, erased_key, source_class_scope};
use super::{NamedTypeParams, ParamKeys, Substitution, TypeParams, body_enclosing_params};

/// Direct supertypes (superclass and interfaces) of `tid`, as the compilation
/// of `from` reads it: for a Kotlin reader, a mapped Java class has its Kotlin
/// class first ([`crate::kotlin_side`]), whose members it inherits.
pub fn supertypes_of<'db>(db: &'db dyn Db, from: FileId, tid: TypeId<'db>) -> Vec<TypeId<'db>> {
    if matches!(
        tid.origin(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        return crate::hierarchy::resolved_direct_supertypes(db, tid).into_vec();
    }
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
    let supertypes = crate::direct_supertypes_in(db, view, tid);
    let mut v: Vec<_> = crate::kotlin_side(db, view, tid).into_iter().collect();
    v.extend(supertypes.interfaces.iter().copied());
    v.extend(supertypes.superclass);
    v
}

/// Direct supertypes of `tid`, paired with the composed Substitution valid
/// for erasing members declared directly on each supertype (JLS 8.4.2).
pub(in crate::resolve) fn supertype_edges_of<'db>(
    db: &'db dyn Db,
    from: FileId,
    tid: TypeId<'db>,
    keys: ParamKeys,
    subst: &Substitution<'db>,
) -> Vec<(TypeId<'db>, Substitution<'db>)> {
    if matches!(
        tid.origin(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        return body_supertype_edges_of(db, from, tid, keys, subst);
    }
    let decl = vlie_declaration_index::type_decl_from(db, from, tid);
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
    let kotlin_side = crate::kotlin_side(db, view, tid);
    supertypes_of(db, from, tid)
        .into_iter()
        .map(|next| {
            if kotlin_side == Some(next) {
                return (next, subst.clone());
            }
            let given = |args: &[vlie_declaration_types::SupertypeTypeArg<'db>]| {
                (0..)
                    .zip(args)
                    .filter_map(|(index, arg)| {
                        Some((index, erase_supertype_arg(db, from, arg, keys, subst)?))
                    })
                    .collect::<Vec<(u16, SmolStr)>>()
            };
            let written = decl.supertype_enclosing_type_args(db, next);
            let written = written.iter().map(|args| given(args)).collect();
            let next_subst = Substitution {
                own: given(&decl.supertype_type_args(db, next))
                    .into_iter()
                    .collect(),
                enclosing: enclosing_arguments(db, from, tid, next, written, keys, subst),
            };
            (next, next_subst)
        })
        .collect()
}

/// What the type parameters of the classes around `next`, a direct supertype
/// of `tid`, stand for: `written` in the supertype clause, the nearest class
/// first, or else what the classes around `tid` have or inherit for them
/// (JLS 8.1.3).
fn enclosing_arguments<'db>(
    db: &'db dyn Db,
    from: FileId,
    tid: TypeId<'db>,
    next: TypeId<'db>,
    written: Vec<Vec<(u16, SmolStr)>>,
    keys: ParamKeys,
    subst: &Substitution<'db>,
) -> FxHashMap<(TypeId<'db>, u16), SmolStr> {
    if next.fqn(db).class_path.len() < 2
        || matches!(
            next.origin(db),
            DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
        )
    {
        return FxHashMap::default();
    }
    let around_next = source_class_scope(db, next).into_iter().skip(1);
    if !written.is_empty() {
        return around_next
            .zip(written)
            .flat_map(|(class, args)| {
                args.into_iter()
                    .map(move |(index, key)| ((class, index), key))
            })
            .collect();
    }
    let around_tid = match vlie_hir_queries::declaring_body(db, tid) {
        Some((function, _)) => crate::hierarchy::body_scopes(db, function, tid),
        None => source_class_scope(db, tid).into_iter().skip(1).collect(),
    };
    let mut found = subst.enclosing.clone();
    for class in around_next.filter(|class| !around_tid.contains(class)) {
        let inherited = around_tid
            .iter()
            .find_map(|&around| inherited_arguments(db, from, around, class, keys, subst));
        for (index, key) in inherited.into_iter().flatten() {
            found.insert((class, index), key);
        }
    }
    found
}

/// The type arguments `class` has as a supertype of `sub`, a class around the
/// walk's. They come from the supertype clauses alone, so a clause that leads
/// back to `sub` ends.
fn inherited_arguments<'db>(
    db: &'db dyn Db,
    from: FileId,
    sub: TypeId<'db>,
    class: TypeId<'db>,
    keys: ParamKeys,
    subst: &Substitution<'db>,
) -> Option<FxHashMap<u16, SmolStr>> {
    let of_sub = subst
        .enclosing
        .iter()
        .filter(|((owner, _), _)| *owner == sub)
        .map(|((_, index), key)| (*index, key.clone()))
        .collect();
    let mut seen = FxHashSet::default();
    let mut stack = vec![(
        sub,
        Substitution {
            own: of_sub,
            enclosing: subst.enclosing.clone(),
        },
    )];
    while let Some((below, subst)) = stack.pop() {
        if below == class {
            return Some(subst.own);
        }
        if !seen.insert(below) || seen.len() > MAX_SUPERTYPE_WALK {
            continue;
        }
        let decl = vlie_declaration_index::type_decl_from(db, from, below);
        for next in supertypes_of(db, from, below) {
            let own = (0..)
                .zip(decl.supertype_type_args(db, next).iter())
                .filter_map(|(index, arg)| {
                    Some((index, erase_supertype_arg(db, from, arg, keys, &subst)?))
                })
                .collect();
            stack.push((
                next,
                Substitution {
                    own,
                    enclosing: subst.enclosing.clone(),
                },
            ));
        }
    }
    None
}

/// Direct supertype edges for a local or anonymous class, reading the
/// written type arguments in its enclosing lexical header scope.
fn body_supertype_edges_of<'db>(
    db: &'db dyn Db,
    from: FileId,
    tid: TypeId<'db>,
    keys: ParamKeys,
    subst: &Substitution<'db>,
) -> Vec<(TypeId<'db>, Substitution<'db>)> {
    let (super_refs, own_tps) = crate::hierarchy::body_supertype_type_refs(db, tid);
    let enclosing = body_enclosing_params(db, tid);
    let class_params: NamedTypeParams<'_> = own_tps
        .iter()
        .map(|tp| (tp.name.as_str(), &*tp.bounds))
        .collect();
    let type_params = TypeParams {
        method: &[],
        class: &class_params,
        enclosing: &enclosing,
    };
    let given = |args: &[vlie_item_tree::TypeRef]| {
        (0..)
            .zip(args)
            .filter(|(_, arg)| {
                !matches!(arg.unannotated(), vlie_item_tree::TypeRef::Wildcard { .. })
            })
            .map(|(index, arg)| (index, erased_key(db, tid, arg, type_params, keys, subst)))
            .collect::<Vec<(u16, SmolStr)>>()
    };
    let resolved_refs: Vec<_> = super_refs
        .iter()
        .map(|written| {
            let class = crate::hierarchy::body_resolve_type_ref(db, tid, written);
            (
                written.unannotated(),
                class.map(|class| (class, class.fqn(db))),
            )
        })
        .collect();
    supertypes_of(db, from, tid)
        .into_iter()
        .map(|next| {
            let next_fqn = next.fqn(db);
            let next_simple = next_fqn.class_path.last().map(SmolStr::as_str);
            let clause = resolved_refs.iter().find_map(|(written, class)| {
                let vlie_item_tree::TypeRef::Named {
                    name,
                    type_args,
                    qualifier_args,
                    ..
                } = written
                else {
                    return None;
                };
                match class {
                    Some((class, fqn)) => *class == next || *fqn == next_fqn,
                    None => Some(name.as_str()) == next_simple,
                }
                .then_some((type_args, qualifier_args))
            });
            let Some((type_args, qualifier_args)) = clause else {
                return (next, Substitution::default());
            };
            let written = if qualifier_args.iter().all(|args| args.is_empty()) {
                Vec::new()
            } else {
                qualifier_args
                    .iter()
                    .rev()
                    .map(|args| given(args))
                    .collect()
            };
            let next_subst = Substitution {
                own: given(type_args).into_iter().collect(),
                enclosing: enclosing_arguments(db, from, tid, next, written, keys, subst),
            };
            (next, next_subst)
        })
        .collect()
}

/// Whether `sup` is a proper supertype of `sub`, through the supertype
/// clauses as `from` reads them.
pub(in crate::resolve) fn reaches_supertype<'db>(
    db: &'db dyn Db,
    from: FileId,
    sub: TypeId<'db>,
    sup: TypeId<'db>,
) -> bool {
    let mut seen = FxHashSet::default();
    let mut stack = vec![sub];
    while let Some(t) = stack.pop() {
        for s in supertypes_of(db, from, t) {
            if s == sup {
                return true;
            }
            if seen.insert(s) && seen.len() < MAX_SUPERTYPE_WALK {
                stack.push(s);
            }
        }
    }
    false
}

/// A bound on the types `reaches_supertype` walks, far beyond any real
/// hierarchy.
const MAX_SUPERTYPE_WALK: usize = 4096;
