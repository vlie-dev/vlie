// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pointer-memoized DAG substitution for [`ExpandedAliasType`].
//!
//! Memoizing by `(Arc::as_ptr, Nullability)` preserves subgraph sharing when a
//! type parameter or nested alias occurs multiple times, while enforcing
//! [`super::expanded::MAX_ALIAS_EXPANSION_NODES`].

use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_types::Nullability;

use super::expanded::{
    AliasError, ExpandedAliasType, ExpandedFunctionType, ExpandedTypeArg, ExpansionBudget,
};

type SubstMemo<'db> =
    FxHashMap<(*const ExpandedAliasType<'db>, Nullability), Arc<ExpandedAliasType<'db>>>;

pub(super) fn subst_dag<'db>(
    root: &Arc<ExpandedAliasType<'db>>,
    alias_args: &[ExpandedTypeArg<'db>],
    use_nullability: Nullability,
    budget: &mut ExpansionBudget,
) -> Arc<ExpandedAliasType<'db>> {
    let mut memo: SubstMemo<'db> = FxHashMap::default();
    let substituted = subst_node(root, alias_args, Nullability::NotNull, budget, &mut memo);
    substituted.or_nullable(use_nullability)
}

fn subst_node<'db>(
    node: &Arc<ExpandedAliasType<'db>>,
    alias_args: &[ExpandedTypeArg<'db>],
    extra_nullability: Nullability,
    budget: &mut ExpansionBudget,
    memo: &mut SubstMemo<'db>,
) -> Arc<ExpandedAliasType<'db>> {
    let key = (Arc::as_ptr(node), extra_nullability);
    if let Some(cached) = memo.get(&key) {
        return Arc::clone(cached);
    }
    if !budget.allocate() {
        return Arc::new(ExpandedAliasType::Error(AliasError::LimitExceeded));
    }
    let result = match node.as_ref() {
        ExpandedAliasType::AliasParam {
            index, nullable, ..
        } => {
            let combined = combine_nullability(*nullable, extra_nullability);
            match alias_args.get(*index as usize) {
                Some(
                    ExpandedTypeArg::Invariant(arg)
                    | ExpandedTypeArg::Covariant(arg)
                    | ExpandedTypeArg::Contravariant(arg),
                ) => arg.or_nullable(combined),
                Some(ExpandedTypeArg::Star) | None => {
                    Arc::new(ExpandedAliasType::Error(AliasError::Unresolved))
                }
            }
        }
        ExpandedAliasType::Class {
            type_id,
            args,
            outer,
            nullable,
        } => {
            let mut new_args = Vec::with_capacity(args.len());
            for arg in args.iter() {
                let mapped = subst_arg(arg, alias_args, budget, memo);
                if matches!(
                    &mapped,
                    ExpandedTypeArg::Invariant(t)
                        | ExpandedTypeArg::Covariant(t)
                        | ExpandedTypeArg::Contravariant(t)
                        if t.error_kind() == Some(AliasError::LimitExceeded)
                ) {
                    return Arc::new(ExpandedAliasType::Error(AliasError::LimitExceeded));
                }
                new_args.push(mapped);
            }
            let new_outer = match outer {
                Some(outer) => {
                    let mapped = subst_node(outer, alias_args, Nullability::NotNull, budget, memo);
                    if mapped.error_kind() == Some(AliasError::LimitExceeded) {
                        return mapped;
                    }
                    Some(mapped)
                }
                None => None,
            };
            Arc::new(ExpandedAliasType::Class {
                type_id: *type_id,
                args: Arc::from(new_args),
                outer: new_outer,
                nullable: combine_nullability(*nullable, extra_nullability),
            })
        }
        ExpandedAliasType::Function(func) => {
            let Some(context) = subst_slice(&func.context, alias_args, budget, memo) else {
                return Arc::new(ExpandedAliasType::Error(AliasError::LimitExceeded));
            };
            let receiver = match &func.receiver {
                Some(r) => {
                    let mapped = subst_node(r, alias_args, Nullability::NotNull, budget, memo);
                    if mapped.error_kind() == Some(AliasError::LimitExceeded) {
                        return mapped;
                    }
                    Some(mapped)
                }
                None => None,
            };
            let Some(params) = subst_slice(&func.params, alias_args, budget, memo) else {
                return Arc::new(ExpandedAliasType::Error(AliasError::LimitExceeded));
            };
            let ret = subst_node(&func.ret, alias_args, Nullability::NotNull, budget, memo);
            if ret.error_kind() == Some(AliasError::LimitExceeded) {
                return ret;
            }
            Arc::new(ExpandedAliasType::Function(Arc::new(
                ExpandedFunctionType {
                    context,
                    receiver,
                    params,
                    ret,
                    suspend: func.suspend,
                    nullable: combine_nullability(func.nullable, extra_nullability),
                },
            )))
        }
        ExpandedAliasType::Array { element, nullable } => {
            let mapped = subst_node(element, alias_args, Nullability::NotNull, budget, memo);
            if mapped.error_kind() == Some(AliasError::LimitExceeded) {
                return mapped;
            }
            Arc::new(ExpandedAliasType::Array {
                element: mapped,
                nullable: combine_nullability(*nullable, extra_nullability),
            })
        }
        ExpandedAliasType::DefinitelyNonNull(inner) => {
            let mapped = subst_node(inner, alias_args, Nullability::NotNull, budget, memo);
            if mapped.error_kind() == Some(AliasError::LimitExceeded) {
                return mapped;
            }
            Arc::new(ExpandedAliasType::DefinitelyNonNull(mapped))
        }
        ExpandedAliasType::Intersection(parts) => {
            let Some(out) = subst_slice(parts, alias_args, budget, memo) else {
                return Arc::new(ExpandedAliasType::Error(AliasError::LimitExceeded));
            };
            Arc::new(ExpandedAliasType::Intersection(out))
        }
        ExpandedAliasType::EnclosingTypeParam { .. }
        | ExpandedAliasType::Primitive(_)
        | ExpandedAliasType::Error(_) => node.or_nullable(extra_nullability),
    };
    memo.insert(key, Arc::clone(&result));
    result
}

fn subst_slice<'db>(
    items: &[Arc<ExpandedAliasType<'db>>],
    alias_args: &[ExpandedTypeArg<'db>],
    budget: &mut ExpansionBudget,
    memo: &mut SubstMemo<'db>,
) -> Option<Arc<[Arc<ExpandedAliasType<'db>>]>> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let mapped = subst_node(item, alias_args, Nullability::NotNull, budget, memo);
        if mapped.error_kind() == Some(AliasError::LimitExceeded) {
            return None;
        }
        out.push(mapped);
    }
    Some(Arc::from(out))
}

fn subst_arg<'db>(
    arg: &ExpandedTypeArg<'db>,
    alias_args: &[ExpandedTypeArg<'db>],
    budget: &mut ExpansionBudget,
    memo: &mut SubstMemo<'db>,
) -> ExpandedTypeArg<'db> {
    match arg {
        ExpandedTypeArg::Star => ExpandedTypeArg::Star,
        ExpandedTypeArg::Invariant(inner) => {
            if let ExpandedAliasType::AliasParam {
                index, nullable, ..
            } = inner.as_ref()
            {
                return match alias_args.get(*index as usize) {
                    Some(ExpandedTypeArg::Invariant(t)) => {
                        ExpandedTypeArg::Invariant(t.or_nullable(*nullable))
                    }
                    Some(ExpandedTypeArg::Covariant(t)) => {
                        ExpandedTypeArg::Covariant(t.or_nullable(*nullable))
                    }
                    Some(ExpandedTypeArg::Contravariant(t)) => {
                        ExpandedTypeArg::Contravariant(t.or_nullable(*nullable))
                    }
                    Some(ExpandedTypeArg::Star) => ExpandedTypeArg::Star,
                    None => ExpandedTypeArg::Invariant(Arc::new(ExpandedAliasType::Error(
                        AliasError::Unresolved,
                    ))),
                };
            }
            ExpandedTypeArg::Invariant(subst_node(
                inner,
                alias_args,
                Nullability::NotNull,
                budget,
                memo,
            ))
        }
        ExpandedTypeArg::Covariant(inner) => {
            if let ExpandedAliasType::AliasParam {
                index, nullable, ..
            } = inner.as_ref()
            {
                return match alias_args.get(*index as usize) {
                    Some(ExpandedTypeArg::Invariant(t) | ExpandedTypeArg::Covariant(t)) => {
                        ExpandedTypeArg::Covariant(t.or_nullable(*nullable))
                    }
                    Some(ExpandedTypeArg::Contravariant(_) | ExpandedTypeArg::Star) => {
                        ExpandedTypeArg::Star
                    }
                    None => ExpandedTypeArg::Covariant(Arc::new(ExpandedAliasType::Error(
                        AliasError::Unresolved,
                    ))),
                };
            }
            ExpandedTypeArg::Covariant(subst_node(
                inner,
                alias_args,
                Nullability::NotNull,
                budget,
                memo,
            ))
        }
        ExpandedTypeArg::Contravariant(inner) => {
            if let ExpandedAliasType::AliasParam {
                index, nullable, ..
            } = inner.as_ref()
            {
                return match alias_args.get(*index as usize) {
                    Some(ExpandedTypeArg::Invariant(t) | ExpandedTypeArg::Contravariant(t)) => {
                        ExpandedTypeArg::Contravariant(t.or_nullable(*nullable))
                    }
                    Some(ExpandedTypeArg::Covariant(_) | ExpandedTypeArg::Star) => {
                        ExpandedTypeArg::Star
                    }
                    None => ExpandedTypeArg::Contravariant(Arc::new(ExpandedAliasType::Error(
                        AliasError::Unresolved,
                    ))),
                };
            }
            ExpandedTypeArg::Contravariant(subst_node(
                inner,
                alias_args,
                Nullability::NotNull,
                budget,
                memo,
            ))
        }
    }
}

fn combine_nullability(base: Nullability, added: Nullability) -> Nullability {
    if added == Nullability::Nullable || base == Nullability::Nullable {
        Nullability::Nullable
    } else {
        base
    }
}
