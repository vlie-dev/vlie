// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pointer-memoized DAG substitution for [`ExpandedAliasType`].
//!
//! Memoizing by `(Arc::as_ptr, Nullability)` preserves subgraph sharing when a
//! type parameter or nested alias occurs multiple times, while enforcing
//! [`super::expanded::MAX_ALIAS_EXPANSION_NODES`].

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_type_model::Nullability;

use super::expanded::{
    AliasError, ExpandedAliasType, ExpandedFunctionType, ExpandedTypeArg, ExpansionBudget,
};

type SubstMemo<'db> =
    FxHashMap<(*const ExpandedAliasType<'db>, Nullability), Arc<ExpandedAliasType<'db>>>;
type NullWrapMemo<'db> = FxHashMap<*const ExpandedAliasType<'db>, Arc<ExpandedAliasType<'db>>>;

pub(super) fn subst_dag<'db>(
    root: &Arc<ExpandedAliasType<'db>>,
    alias_args: &[ExpandedTypeArg<'db>],
    use_nullability: Nullability,
    budget: &mut ExpansionBudget,
) -> Arc<ExpandedAliasType<'db>> {
    if is_identity_substitution(root, alias_args) {
        return if use_nullability == Nullability::Nullable {
            if !budget.allocate() {
                return Arc::new(ExpandedAliasType::Error(AliasError::LimitExceeded));
            }
            root.or_nullable(use_nullability)
        } else {
            Arc::clone(root)
        };
    }
    let mut memo: SubstMemo<'db> = FxHashMap::default();
    let mut null_memo: NullWrapMemo<'db> = FxHashMap::default();
    subst_node(
        root,
        alias_args,
        use_nullability,
        budget,
        &mut memo,
        &mut null_memo,
    )
}

/// Returns `true` when every `AliasParam` reachable in `root` is mapped to an
/// identical non-null `AliasParam` at the same index with the same name.
fn is_identity_substitution<'db>(
    root: &Arc<ExpandedAliasType<'db>>,
    alias_args: &[ExpandedTypeArg<'db>],
) -> bool {
    let mut seen: FxHashSet<*const ExpandedAliasType<'db>> = FxHashSet::default();
    let mut stack: Vec<Arc<ExpandedAliasType<'db>>> = vec![Arc::clone(root)];
    while let Some(node) = stack.pop() {
        if !seen.insert(Arc::as_ptr(&node)) {
            continue;
        }
        match node.as_ref() {
            ExpandedAliasType::AliasParam { index, name, .. } => {
                let Some(ExpandedTypeArg::Invariant(arg)) = alias_args.get(*index as usize) else {
                    return false;
                };
                match arg.as_ref() {
                    ExpandedAliasType::AliasParam {
                        index: arg_idx,
                        name: arg_name,
                        nullable: Nullability::NotNull,
                    } if arg_idx == index && arg_name == name => {}
                    _ => return false,
                }
            }
            ExpandedAliasType::Class { args, outer, .. } => {
                if let Some(o) = outer {
                    stack.push(Arc::clone(o));
                }
                for arg in args.iter() {
                    if let ExpandedTypeArg::Invariant(t)
                    | ExpandedTypeArg::Covariant(t)
                    | ExpandedTypeArg::Contravariant(t) = arg
                    {
                        stack.push(Arc::clone(t));
                    }
                }
            }
            ExpandedAliasType::Function(func) => {
                stack.extend(func.context.iter().cloned());
                if let Some(r) = &func.receiver {
                    stack.push(Arc::clone(r));
                }
                stack.extend(func.params.iter().cloned());
                stack.push(Arc::clone(&func.ret));
            }
            ExpandedAliasType::Array { element, .. }
            | ExpandedAliasType::DefinitelyNonNull(element) => {
                stack.push(Arc::clone(element));
            }
            ExpandedAliasType::Intersection(parts) => {
                stack.extend(parts.iter().cloned());
            }
            ExpandedAliasType::EnclosingTypeParam { .. }
            | ExpandedAliasType::Primitive(_)
            | ExpandedAliasType::Error(_) => {}
        }
    }
    true
}

fn subst_node<'db>(
    node: &Arc<ExpandedAliasType<'db>>,
    alias_args: &[ExpandedTypeArg<'db>],
    extra_nullability: Nullability,
    budget: &mut ExpansionBudget,
    memo: &mut SubstMemo<'db>,
    null_memo: &mut NullWrapMemo<'db>,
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
                ) => apply_nullability_memoized(arg, combined, budget, null_memo).unwrap_or_else(
                    || Arc::new(ExpandedAliasType::Error(AliasError::LimitExceeded)),
                ),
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
                let mapped = subst_arg(arg, alias_args, budget, memo, null_memo);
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
                    let mapped = subst_node(
                        outer,
                        alias_args,
                        Nullability::NotNull,
                        budget,
                        memo,
                        null_memo,
                    );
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
            let Some(context) = subst_slice(&func.context, alias_args, budget, memo, null_memo)
            else {
                return Arc::new(ExpandedAliasType::Error(AliasError::LimitExceeded));
            };
            let receiver = match &func.receiver {
                Some(r) => {
                    let mapped =
                        subst_node(r, alias_args, Nullability::NotNull, budget, memo, null_memo);
                    if mapped.error_kind() == Some(AliasError::LimitExceeded) {
                        return mapped;
                    }
                    Some(mapped)
                }
                None => None,
            };
            let Some(params) = subst_slice(&func.params, alias_args, budget, memo, null_memo)
            else {
                return Arc::new(ExpandedAliasType::Error(AliasError::LimitExceeded));
            };
            let ret = subst_node(
                &func.ret,
                alias_args,
                Nullability::NotNull,
                budget,
                memo,
                null_memo,
            );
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
            let mapped = subst_node(
                element,
                alias_args,
                Nullability::NotNull,
                budget,
                memo,
                null_memo,
            );
            if mapped.error_kind() == Some(AliasError::LimitExceeded) {
                return mapped;
            }
            Arc::new(ExpandedAliasType::Array {
                element: mapped,
                nullable: combine_nullability(*nullable, extra_nullability),
            })
        }
        ExpandedAliasType::DefinitelyNonNull(inner) => {
            let mapped = subst_node(
                inner,
                alias_args,
                Nullability::NotNull,
                budget,
                memo,
                null_memo,
            );
            if mapped.error_kind() == Some(AliasError::LimitExceeded) {
                return mapped;
            }
            Arc::new(ExpandedAliasType::DefinitelyNonNull(mapped))
        }
        ExpandedAliasType::Intersection(parts) => {
            let Some(out) = subst_slice(parts, alias_args, budget, memo, null_memo) else {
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
    null_memo: &mut NullWrapMemo<'db>,
) -> Option<Arc<[Arc<ExpandedAliasType<'db>>]>> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let mapped = subst_node(
            item,
            alias_args,
            Nullability::NotNull,
            budget,
            memo,
            null_memo,
        );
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
    null_memo: &mut NullWrapMemo<'db>,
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
                        match apply_nullability_memoized(t, *nullable, budget, null_memo) {
                            Some(mapped) => ExpandedTypeArg::Invariant(mapped),
                            None => ExpandedTypeArg::Invariant(Arc::new(ExpandedAliasType::Error(
                                AliasError::LimitExceeded,
                            ))),
                        }
                    }
                    Some(ExpandedTypeArg::Covariant(t)) => {
                        match apply_nullability_memoized(t, *nullable, budget, null_memo) {
                            Some(mapped) => ExpandedTypeArg::Covariant(mapped),
                            None => ExpandedTypeArg::Covariant(Arc::new(ExpandedAliasType::Error(
                                AliasError::LimitExceeded,
                            ))),
                        }
                    }
                    Some(ExpandedTypeArg::Contravariant(t)) => {
                        match apply_nullability_memoized(t, *nullable, budget, null_memo) {
                            Some(mapped) => ExpandedTypeArg::Contravariant(mapped),
                            None => ExpandedTypeArg::Contravariant(Arc::new(
                                ExpandedAliasType::Error(AliasError::LimitExceeded),
                            )),
                        }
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
                null_memo,
            ))
        }
        ExpandedTypeArg::Covariant(inner) => {
            if let ExpandedAliasType::AliasParam {
                index, nullable, ..
            } = inner.as_ref()
            {
                return match alias_args.get(*index as usize) {
                    Some(ExpandedTypeArg::Invariant(t) | ExpandedTypeArg::Covariant(t)) => {
                        match apply_nullability_memoized(t, *nullable, budget, null_memo) {
                            Some(mapped) => ExpandedTypeArg::Covariant(mapped),
                            None => ExpandedTypeArg::Covariant(Arc::new(ExpandedAliasType::Error(
                                AliasError::LimitExceeded,
                            ))),
                        }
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
                null_memo,
            ))
        }
        ExpandedTypeArg::Contravariant(inner) => {
            if let ExpandedAliasType::AliasParam {
                index, nullable, ..
            } = inner.as_ref()
            {
                return match alias_args.get(*index as usize) {
                    Some(ExpandedTypeArg::Invariant(t) | ExpandedTypeArg::Contravariant(t)) => {
                        match apply_nullability_memoized(t, *nullable, budget, null_memo) {
                            Some(mapped) => ExpandedTypeArg::Contravariant(mapped),
                            None => ExpandedTypeArg::Contravariant(Arc::new(
                                ExpandedAliasType::Error(AliasError::LimitExceeded),
                            )),
                        }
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
                null_memo,
            ))
        }
    }
}

fn apply_nullability_memoized<'db>(
    node: &Arc<ExpandedAliasType<'db>>,
    added: Nullability,
    budget: &mut ExpansionBudget,
    null_memo: &mut NullWrapMemo<'db>,
) -> Option<Arc<ExpandedAliasType<'db>>> {
    if added != Nullability::Nullable {
        return Some(Arc::clone(node));
    }
    let ptr = Arc::as_ptr(node);
    if let Some(cached) = null_memo.get(&ptr) {
        return Some(Arc::clone(cached));
    }
    let wrapped = node.or_nullable(Nullability::Nullable);
    if !Arc::ptr_eq(&wrapped, node) && !budget.allocate() {
        return None;
    }
    null_memo.insert(ptr, Arc::clone(&wrapped));
    Some(wrapped)
}

fn combine_nullability(base: Nullability, added: Nullability) -> Nullability {
    if added == Nullability::Nullable || base == Nullability::Nullable {
        Nullability::Nullable
    } else {
        base
    }
}
