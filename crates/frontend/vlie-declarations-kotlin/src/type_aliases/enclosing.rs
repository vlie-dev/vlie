// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Enclosing-type resolution for Kotlin inner-class typealias expansions.
//!
//! Resolves both explicit qualifiers (`Outer<String>.Inner<Int>`, renamed
//! imports, qualified names, and subclass qualifiers `Sub<String>.Inner<Int>`)
//! and implicit enclosing types of inner classes inherited from generic
//! supertypes (`class Sub : Outer<String>() { typealias A = Inner<Int> }`),
//! including explicit enclosing arguments written on inner supertypes in both
//! source declarations and compiled bytecode signatures.

use std::sync::Arc;

use vlie_salsa::{Db, TypeId};
use vlie_type_model::Nullability;

use vlie_declaration_index::decl_queries::{
    ClassViewKey, enclosing_instance_class_in, type_decl_in,
};
use vlie_declaration_index::declaration_resolver::supertypes_in;
use vlie_declaration_types::SupertypeTypeArg;
use vlie_item_tree::item_tree::Name;

use super::expanded::{
    AliasError, ExpandedAliasType, ExpandedFunctionType, ExpandedTypeArg, ExpansionBudget,
};

/// Resolve the enclosing type of `target_owner` (the declaring enclosing
/// instance class of an inner class) from a written qualifier type
/// `qualifier_ty` (which may name `target_owner` directly or a subclass of it),
/// charging every allocated node against `budget`.
pub(super) fn enclosing_from_qualifier<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    qualifier_ty: &Arc<ExpandedAliasType<'db>>,
    target_owner: TypeId<'db>,
    budget: &mut ExpansionBudget,
) -> Result<Option<Arc<ExpandedAliasType<'db>>>, AliasError> {
    let ExpandedAliasType::Class {
        type_id,
        args,
        outer,
        ..
    } = qualifier_ty.as_ref()
    else {
        return Ok(None);
    };
    lift_to_enclosing_owner(
        db,
        view,
        *type_id,
        args,
        outer.as_ref(),
        target_owner,
        budget,
    )
}

/// Derive the implicit enclosing type of an inner class whose declaring outer
/// class is `target_owner`, when referenced by simple name inside
/// `start_enclosing` (which is `target_owner` itself or a subclass of it),
/// charging every allocated node against `budget`.
pub(super) fn implicit_enclosing_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    start_enclosing: TypeId<'db>,
    target_owner: TypeId<'db>,
    enclosing_chain: &[TypeId<'db>],
    budget: &mut ExpansionBudget,
) -> Result<Option<Arc<ExpandedAliasType<'db>>>, AliasError> {
    let own_args = class_own_param_args(db, view, start_enclosing, budget)?;
    let own_outer = match enclosing_instance_class_in(db, view, start_enclosing) {
        Some(parent) => {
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
                budget,
            )?
        }
        None => None,
    };
    lift_to_enclosing_owner(
        db,
        view,
        start_enclosing,
        &own_args,
        own_outer.as_ref(),
        target_owner,
        budget,
    )
}

fn class_own_param_args<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    budget: &mut ExpansionBudget,
) -> Result<Arc<[ExpandedTypeArg<'db>]>, AliasError> {
    let params = type_decl_in(db, view, class).type_params(db);
    let mut args = Vec::with_capacity(params.len());
    for (index, param) in params.iter().enumerate() {
        if !budget.allocate() {
            return Err(AliasError::LimitExceeded);
        }
        args.push(ExpandedTypeArg::Invariant(Arc::new(
            ExpandedAliasType::EnclosingTypeParam {
                owner: class,
                index: index as u16,
                name: param.name.clone(),
                nullable: Nullability::NotNull,
            },
        )));
    }
    Ok(Arc::from(args))
}

fn lift_to_enclosing_owner<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    start_id: TypeId<'db>,
    start_args: &Arc<[ExpandedTypeArg<'db>]>,
    start_outer: Option<&Arc<ExpandedAliasType<'db>>>,
    target_owner: TypeId<'db>,
    budget: &mut ExpansionBudget,
) -> Result<Option<Arc<ExpandedAliasType<'db>>>, AliasError> {
    let canon = |id: TypeId<'db>| vlie_declaration_index::canonical_in_view(db, view, id);
    let target_canon = canon(target_owner);
    if canon(start_id) == target_canon {
        if !budget.allocate() {
            return Err(AliasError::LimitExceeded);
        }
        return Ok(Some(Arc::new(ExpandedAliasType::Class {
            type_id: target_owner,
            args: Arc::clone(start_args),
            outer: start_outer.map(Arc::clone),
            nullable: Nullability::NotNull,
        })));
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
        let mut next_args_vec = Vec::with_capacity(raw_args.len());
        for arg in raw_args.iter() {
            next_args_vec.push(lower_supertype_arg(
                db,
                view,
                arg,
                &cur_args,
                cur_outer.as_ref(),
                budget,
            )?);
        }
        let next_args: Arc<[ExpandedTypeArg<'db>]> = Arc::from(next_args_vec);

        let next_outer = match enclosing_instance_class_in(db, view, next) {
            Some(parent) => {
                let raw_enclosing = {
                    let by_canon = decl.supertype_enclosing_type_args(db, next_canon);
                    if !by_canon.is_empty() || next_canon == next {
                        by_canon
                    } else {
                        decl.supertype_enclosing_type_args(db, next)
                    }
                };
                if !raw_enclosing.is_empty() {
                    build_enclosing_from_levels(
                        db,
                        view,
                        parent,
                        &raw_enclosing,
                        &cur_args,
                        cur_outer.as_ref(),
                        budget,
                    )?
                } else if let Some(outer) = cur_outer.as_ref() {
                    enclosing_from_qualifier(db, view, outer, parent, budget)?
                } else {
                    None
                }
            }
            None => None,
        };

        if next_canon == target_canon {
            if !budget.allocate() {
                return Err(AliasError::LimitExceeded);
            }
            return Ok(Some(Arc::new(ExpandedAliasType::Class {
                type_id: target_owner,
                args: next_args,
                outer: next_outer,
                nullable: Nullability::NotNull,
            })));
        }

        at = next;
        cur_args = next_args;
        cur_outer = next_outer;
    }

    Ok(None)
}

fn build_enclosing_from_levels<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    parent: TypeId<'db>,
    levels: &[Arc<[SupertypeTypeArg<'db>]>],
    own_args: &[ExpandedTypeArg<'db>],
    cur_outer: Option<&Arc<ExpandedAliasType<'db>>>,
    budget: &mut ExpansionBudget,
) -> Result<Option<Arc<ExpandedAliasType<'db>>>, AliasError> {
    let Some((first, rest)) = levels.split_first() else {
        return match cur_outer {
            Some(outer) => enclosing_from_qualifier(db, view, outer, parent, budget),
            None => Ok(None),
        };
    };
    if first.is_empty()
        && let Some(outer) = cur_outer
        && let Some(lifted) = enclosing_from_qualifier(db, view, outer, parent, budget)?
    {
        return Ok(Some(lifted));
    }
    let mut args = Vec::with_capacity(first.len());
    for arg in first.iter() {
        args.push(lower_supertype_arg(
            db, view, arg, own_args, cur_outer, budget,
        )?);
    }
    let outer = match enclosing_instance_class_in(db, view, parent) {
        Some(grandparent) => {
            build_enclosing_from_levels(db, view, grandparent, rest, own_args, cur_outer, budget)?
        }
        None => None,
    };
    if !budget.allocate() {
        return Err(AliasError::LimitExceeded);
    }
    Ok(Some(Arc::new(ExpandedAliasType::Class {
        type_id: parent,
        args: Arc::from(args),
        outer,
        nullable: Nullability::NotNull,
    })))
}

fn lower_supertype_arg<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    arg: &SupertypeTypeArg<'db>,
    own_args: &[ExpandedTypeArg<'db>],
    cur_outer: Option<&Arc<ExpandedAliasType<'db>>>,
    budget: &mut ExpansionBudget,
) -> Result<ExpandedTypeArg<'db>, AliasError> {
    match arg {
        SupertypeTypeArg::Wildcard => Ok(ExpandedTypeArg::Star),
        SupertypeTypeArg::Extends(inner) => Ok(ExpandedTypeArg::Covariant(lower_supertype_type(
            db, view, inner, own_args, cur_outer, budget,
        )?)),
        SupertypeTypeArg::Super(inner) => Ok(ExpandedTypeArg::Contravariant(lower_supertype_type(
            db, view, inner, own_args, cur_outer, budget,
        )?)),
        SupertypeTypeArg::OwnTypeParam(idx) => match own_args.get(*idx as usize) {
            Some(found) => Ok(found.clone()),
            None => {
                if !budget.allocate() {
                    return Err(AliasError::LimitExceeded);
                }
                Ok(ExpandedTypeArg::Invariant(Arc::new(
                    ExpandedAliasType::Error(AliasError::Unresolved),
                )))
            }
        },
        SupertypeTypeArg::Stated { nullable, ty } => {
            let lowered = lower_supertype_arg(db, view, ty, own_args, cur_outer, budget)?;
            if *nullable {
                if !budget.allocate() {
                    return Err(AliasError::LimitExceeded);
                }
                Ok(match lowered {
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
                })
            } else {
                Ok(lowered)
            }
        }
        other => Ok(ExpandedTypeArg::Invariant(lower_supertype_type(
            db, view, other, own_args, cur_outer, budget,
        )?)),
    }
}

fn lower_supertype_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    arg: &SupertypeTypeArg<'db>,
    own_args: &[ExpandedTypeArg<'db>],
    cur_outer: Option<&Arc<ExpandedAliasType<'db>>>,
    budget: &mut ExpansionBudget,
) -> Result<Arc<ExpandedAliasType<'db>>, AliasError> {
    if !budget.allocate() {
        return Err(AliasError::LimitExceeded);
    }
    match arg {
        SupertypeTypeArg::OwnTypeParam(idx) => match own_args.get(*idx as usize) {
            Some(
                ExpandedTypeArg::Invariant(t)
                | ExpandedTypeArg::Covariant(t)
                | ExpandedTypeArg::Contravariant(t),
            ) => Ok(Arc::clone(t)),
            _ => Ok(Arc::new(ExpandedAliasType::Error(AliasError::Unresolved))),
        },
        SupertypeTypeArg::EnclosingTypeParam { owner, index } => {
            if let Some(found) = lookup_in_outer_chain(db, view, cur_outer, *owner, *index) {
                return Ok(found);
            }
            let name = type_decl_in(db, view, *owner)
                .type_params(db)
                .get(*index as usize)
                .map(|p| p.name.clone())
                .unwrap_or_else(|| Name::new(""));
            Ok(Arc::new(ExpandedAliasType::EnclosingTypeParam {
                owner: *owner,
                index: *index,
                name,
                nullable: Nullability::NotNull,
            }))
        }
        SupertypeTypeArg::Concrete(tid, nested, written_enclosing) => {
            let mut args = Vec::with_capacity(nested.len());
            for a in nested.iter() {
                args.push(lower_supertype_arg(
                    db, view, a, own_args, cur_outer, budget,
                )?);
            }
            let outer = match written_enclosing.as_ref() {
                Some(enc) => Some(lower_supertype_type(
                    db, view, enc, own_args, cur_outer, budget,
                )?),
                None => None,
            };
            Ok(Arc::new(ExpandedAliasType::Class {
                type_id: *tid,
                args: Arc::from(args),
                outer,
                nullable: Nullability::NotNull,
            }))
        }
        SupertypeTypeArg::Array(elem) => Ok(Arc::new(ExpandedAliasType::Array {
            element: lower_supertype_type(db, view, elem, own_args, cur_outer, budget)?,
            nullable: Nullability::NotNull,
        })),
        SupertypeTypeArg::Primitive(p) => Ok(Arc::new(ExpandedAliasType::Primitive(*p))),
        SupertypeTypeArg::Function {
            receiver,
            params,
            ret,
            suspend,
        } => {
            let receiver = match receiver.as_ref() {
                Some(r) => Some(lower_supertype_type(
                    db, view, r, own_args, cur_outer, budget,
                )?),
                None => None,
            };
            let mut lowered_params = Vec::with_capacity(params.len());
            for p in params.iter() {
                lowered_params.push(lower_supertype_type(
                    db, view, p, own_args, cur_outer, budget,
                )?);
            }
            let ret = lower_supertype_type(db, view, ret, own_args, cur_outer, budget)?;
            Ok(Arc::new(ExpandedAliasType::Function(Arc::new(
                ExpandedFunctionType {
                    context: Arc::from([]),
                    receiver,
                    params: Arc::from(lowered_params),
                    ret,
                    suspend: *suspend,
                    nullable: Nullability::NotNull,
                },
            ))))
        }
        SupertypeTypeArg::Stated { nullable, ty } => {
            let inner = lower_supertype_type(db, view, ty, own_args, cur_outer, budget)?;
            Ok(if *nullable {
                inner.or_nullable(Nullability::Nullable)
            } else {
                inner
            })
        }
        SupertypeTypeArg::Extends(inner) | SupertypeTypeArg::Super(inner) => {
            lower_supertype_type(db, view, inner, own_args, cur_outer, budget)
        }
        SupertypeTypeArg::Wildcard | SupertypeTypeArg::Unresolved => {
            Ok(Arc::new(ExpandedAliasType::Error(AliasError::Unresolved)))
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
    let target = vlie_declaration_index::canonical_in_view(db, view, owner);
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
        if vlie_declaration_index::canonical_in_view(db, view, *type_id) == target {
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
