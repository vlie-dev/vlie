// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Enclosing-type resolution for Kotlin inner-class typealias expansions.
//!
//! Resolves both explicit qualifiers (`Outer<String>.Inner<Int>`, renamed
//! imports, qualified names, and subclass qualifiers `Sub<String>.Inner<Int>`)
//! and implicit enclosing types of inner classes inherited from generic
//! supertypes (`class Sub : Outer<String>() { typealias A = Inner<Int> }`).

use std::sync::Arc;

use vlie_salsa::{Db, TypeId};
use vlie_types::Nullability;

use crate::decl_provider::SupertypeTypeArg;
use crate::decl_queries::{ClassViewKey, enclosing_instance_class_in, type_decl_in};
use crate::declaration_resolver::supertypes_in;
use crate::item_tree::Name;

use super::expanded::{AliasError, ExpandedAliasType, ExpandedFunctionType, ExpandedTypeArg};

/// Resolve the enclosing type of `target_owner` (the declaring enclosing
/// instance class of an inner class) from a written qualifier type
/// `qualifier_ty` (which may name `target_owner` directly or a subclass of it).
pub(super) fn enclosing_from_qualifier<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    qualifier_ty: &Arc<ExpandedAliasType<'db>>,
    target_owner: TypeId<'db>,
) -> Option<Arc<ExpandedAliasType<'db>>> {
    let ExpandedAliasType::Class {
        type_id,
        args,
        outer,
        ..
    } = qualifier_ty.as_ref()
    else {
        return None;
    };
    lift_to_enclosing_owner(db, view, *type_id, args, outer.as_ref(), target_owner)
}

/// Derive the implicit enclosing type of an inner class whose declaring outer
/// class is `target_owner`, when referenced by simple name inside
/// `start_enclosing` (which is `target_owner` itself or a subclass of it).
pub(super) fn implicit_enclosing_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    start_enclosing: TypeId<'db>,
    target_owner: TypeId<'db>,
    enclosing_chain: &[TypeId<'db>],
) -> Option<Arc<ExpandedAliasType<'db>>> {
    let own_args = class_own_param_args(db, view, start_enclosing);
    let own_outer = enclosing_instance_class_in(db, view, start_enclosing).and_then(|parent| {
        let next_pos = enclosing_chain
            .iter()
            .position(|&c| c == start_enclosing)
            .map(|i| i + 1)
            .unwrap_or(enclosing_chain.len());
        let next_start = enclosing_chain.get(next_pos).copied().unwrap_or(parent);
        implicit_enclosing_type(
            db,
            view,
            next_start,
            parent,
            &enclosing_chain[next_pos..],
        )
    });
    lift_to_enclosing_owner(
        db,
        view,
        start_enclosing,
        &own_args,
        own_outer.as_ref(),
        target_owner,
    )
}

fn class_own_param_args<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
) -> Arc<[ExpandedTypeArg<'db>]> {
    let params = type_decl_in(db, view, class).type_params(db);
    let args: Vec<ExpandedTypeArg<'db>> = params
        .iter()
        .enumerate()
        .map(|(index, param)| {
            ExpandedTypeArg::Invariant(Arc::new(ExpandedAliasType::EnclosingTypeParam {
                owner: class,
                index: index as u16,
                name: param.name.clone(),
                nullable: Nullability::NotNull,
            }))
        })
        .collect();
    Arc::from(args)
}

fn lift_to_enclosing_owner<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    start_id: TypeId<'db>,
    start_args: &Arc<[ExpandedTypeArg<'db>]>,
    start_outer: Option<&Arc<ExpandedAliasType<'db>>>,
    target_owner: TypeId<'db>,
) -> Option<Arc<ExpandedAliasType<'db>>> {
    let canon = |id: TypeId<'db>| crate::canonical_in_view(db, view, id);
    let target_canon = canon(target_owner);
    if canon(start_id) == target_canon {
        return Some(Arc::new(ExpandedAliasType::Class {
            type_id: target_owner,
            args: Arc::clone(start_args),
            outer: start_outer.map(Arc::clone),
            nullable: Nullability::NotNull,
        }));
    }

    let mut seen = vec![canon(start_id)];
    let mut at = start_id;
    let mut cur_args = Arc::clone(start_args);
    let mut cur_outer = start_outer.map(Arc::clone);

    while let Some(next) = supertypes_in(db, view, at).superclass {
        let next_canon = canon(next);
        if seen.contains(&next_canon) {
            break;
        }
        seen.push(next_canon);

        let decl = type_decl_in(db, view, at);
        let raw_args = {
            let by_canon = decl.supertype_type_args(db, next_canon);
            if !by_canon.is_empty() || next_canon == next {
                by_canon
            } else {
                decl.supertype_type_args(db, next)
            }
        };
        let next_args: Arc<[ExpandedTypeArg<'db>]> = raw_args
            .iter()
            .map(|arg| lower_supertype_arg(db, view, arg, &cur_args, cur_outer.as_ref()))
            .collect();
        let next_outer = enclosing_instance_class_in(db, view, next).and_then(|parent| {
            cur_outer
                .as_ref()
                .and_then(|outer| enclosing_from_qualifier(db, view, outer, parent))
        });

        if next_canon == target_canon {
            return Some(Arc::new(ExpandedAliasType::Class {
                type_id: target_owner,
                args: next_args,
                outer: next_outer,
                nullable: Nullability::NotNull,
            }));
        }

        at = next;
        cur_args = next_args;
        cur_outer = next_outer;
    }

    None
}

fn lower_supertype_arg<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    arg: &SupertypeTypeArg<'db>,
    own_args: &[ExpandedTypeArg<'db>],
    cur_outer: Option<&Arc<ExpandedAliasType<'db>>>,
) -> ExpandedTypeArg<'db> {
    match arg {
        SupertypeTypeArg::Wildcard => ExpandedTypeArg::Star,
        SupertypeTypeArg::Extends(inner) => {
            ExpandedTypeArg::Covariant(lower_supertype_type(db, view, inner, own_args, cur_outer))
        }
        SupertypeTypeArg::Super(inner) => ExpandedTypeArg::Contravariant(lower_supertype_type(
            db, view, inner, own_args, cur_outer,
        )),
        SupertypeTypeArg::OwnTypeParam(idx) => own_args
            .get(*idx as usize)
            .cloned()
            .unwrap_or_else(|| {
                ExpandedTypeArg::Invariant(Arc::new(ExpandedAliasType::Error(
                    AliasError::Unresolved,
                )))
            }),
        SupertypeTypeArg::Stated { nullable, ty } => {
            let lowered = lower_supertype_arg(db, view, ty, own_args, cur_outer);
            if *nullable {
                match lowered {
                    ExpandedTypeArg::Invariant(t) => {
                        ExpandedTypeArg::Invariant(t.or_nullable(Nullability::Nullable))
                    }
                    ExpandedTypeArg::Covariant(t) => {
                        ExpandedTypeArg::Covariant(t.or_nullable(Nullability::Nullable))
                    }
                    ExpandedTypeArg::Contravariant(t) => {
                        ExpandedTypeArg::Contravariant(t.or_nullable(Nullability::Nullable))
                    }
                    ExpandedTypeArg::Star => ExpandedTypeArg::Star,
                }
            } else {
                lowered
            }
        }
        other => ExpandedTypeArg::Invariant(lower_supertype_type(
            db, view, other, own_args, cur_outer,
        )),
    }
}

fn lower_supertype_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    arg: &SupertypeTypeArg<'db>,
    own_args: &[ExpandedTypeArg<'db>],
    cur_outer: Option<&Arc<ExpandedAliasType<'db>>>,
) -> Arc<ExpandedAliasType<'db>> {
    match arg {
        SupertypeTypeArg::OwnTypeParam(idx) => match own_args.get(*idx as usize) {
            Some(
                ExpandedTypeArg::Invariant(t)
                | ExpandedTypeArg::Covariant(t)
                | ExpandedTypeArg::Contravariant(t),
            ) => Arc::clone(t),
            _ => Arc::new(ExpandedAliasType::Error(AliasError::Unresolved)),
        },
        SupertypeTypeArg::EnclosingTypeParam { owner, index } => {
            if let Some(found) = lookup_in_outer_chain(db, view, cur_outer, *owner, *index) {
                return found;
            }
            let name = type_decl_in(db, view, *owner)
                .type_params(db)
                .get(*index as usize)
                .map(|p| p.name.clone())
                .unwrap_or_else(|| Name::new(""));
            Arc::new(ExpandedAliasType::EnclosingTypeParam {
                owner: *owner,
                index: *index,
                name,
                nullable: Nullability::NotNull,
            })
        }
        SupertypeTypeArg::Concrete(tid, nested, written_enclosing) => {
            let args: Arc<[ExpandedTypeArg<'db>]> = nested
                .iter()
                .map(|a| lower_supertype_arg(db, view, a, own_args, cur_outer))
                .collect();
            let outer = written_enclosing
                .as_ref()
                .map(|enc| lower_supertype_type(db, view, enc, own_args, cur_outer));
            Arc::new(ExpandedAliasType::Class {
                type_id: *tid,
                args,
                outer,
                nullable: Nullability::NotNull,
            })
        }
        SupertypeTypeArg::Array(elem) => Arc::new(ExpandedAliasType::Array {
            element: lower_supertype_type(db, view, elem, own_args, cur_outer),
            nullable: Nullability::NotNull,
        }),
        SupertypeTypeArg::Primitive(p) => Arc::new(ExpandedAliasType::Primitive(*p)),
        SupertypeTypeArg::Function {
            receiver,
            params,
            ret,
            suspend,
        } => {
            let receiver = receiver
                .as_ref()
                .map(|r| lower_supertype_type(db, view, r, own_args, cur_outer));
            let params: Arc<[Arc<ExpandedAliasType<'db>>]> = params
                .iter()
                .map(|p| lower_supertype_type(db, view, p, own_args, cur_outer))
                .collect();
            let ret = lower_supertype_type(db, view, ret, own_args, cur_outer);
            Arc::new(ExpandedAliasType::Function(Arc::new(
                ExpandedFunctionType {
                    context: Arc::from([]),
                    receiver,
                    params,
                    ret,
                    suspend: *suspend,
                    nullable: Nullability::NotNull,
                },
            )))
        }
        SupertypeTypeArg::Stated { nullable, ty } => {
            let inner = lower_supertype_type(db, view, ty, own_args, cur_outer);
            if *nullable {
                inner.or_nullable(Nullability::Nullable)
            } else {
                inner
            }
        }
        SupertypeTypeArg::Extends(inner) | SupertypeTypeArg::Super(inner) => {
            lower_supertype_type(db, view, inner, own_args, cur_outer)
        }
        SupertypeTypeArg::Wildcard | SupertypeTypeArg::Unresolved => {
            Arc::new(ExpandedAliasType::Error(AliasError::Unresolved))
        }
    }
}

fn lookup_in_outer_chain<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    outer: Option<&Arc<ExpandedAliasType<'db>>>,
    owner: TypeId<'db>,
    index: u16,
) -> Option<Arc<ExpandedAliasType<'db>>> {
    let target = crate::canonical_in_view(db, view, owner);
    let mut cur = outer;
    while let Some(node) = cur {
        let ExpandedAliasType::Class {
            type_id,
            args,
            outer,
            ..
        } = node.as_ref()
        else {
            break;
        };
        if crate::canonical_in_view(db, view, *type_id) == target {
            return match args.get(index as usize)? {
                ExpandedTypeArg::Invariant(t)
                | ExpandedTypeArg::Covariant(t)
                | ExpandedTypeArg::Contravariant(t) => Some(Arc::clone(t)),
                ExpandedTypeArg::Star => None,
            };
        }
        cur = outer.as_ref();
    }
    None
}
