// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pointer-memoized DAG substitution for [`ExpandedAliasType`].
//!
//! Memoizing by `(Arc::as_ptr, Nullability)` preserves subgraph sharing when a
//! type parameter or nested alias occurs multiple times, while enforcing
//! [`super::expanded::MAX_ALIAS_EXPANSION_NODES`].

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_declaration_index::kotlin_builtin_type_id_from;
use vlie_salsa::{Db, FileId};
use vlie_type_model::Nullability;

use super::expanded::{
    AliasError, ExpandedAliasType, ExpandedFunctionType, ExpandedTypeArg, Expansion,
    ExpansionBudget,
};

/// `root` with each alias parameter replaced by its argument in `alias_args`,
/// made nullable when `use_nullability` is, as the file `from` sees the
/// Kotlin builtins.
pub(super) fn subst_dag<'db>(
    db: &'db dyn Db,
    from: FileId,
    root: &Arc<ExpandedAliasType<'db>>,
    alias_args: &[ExpandedTypeArg<'db>],
    use_nullability: Nullability,
    budget: &mut ExpansionBudget,
) -> Expansion<'db> {
    let mut substitution = Substitution {
        db,
        from,
        alias_args,
        budget,
        memo: FxHashMap::default(),
    };
    if is_identity_substitution(root, alias_args) {
        return substitution.with_nullability(root, use_nullability);
    }
    substitution.node(root, use_nullability)
}

/// Returns `true` when every `AliasParam` reachable in `root` is mapped to an
/// identical non-null `AliasParam` at the same index with the same name.
fn is_identity_substitution<'db>(
    root: &Arc<ExpandedAliasType<'db>>,
    alias_args: &[ExpandedTypeArg<'db>],
) -> bool {
    let mut seen: FxHashSet<*const ExpandedAliasType<'db>> = FxHashSet::default();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if !seen.insert(Arc::as_ptr(node)) {
            continue;
        }
        if let ExpandedAliasType::AliasParam { index, name, .. } = node.as_ref() {
            let same = matches!(
                alias_args.get(usize::from(*index)),
                Some(ExpandedTypeArg::Invariant(arg)) if matches!(
                    arg.as_ref(),
                    ExpandedAliasType::AliasParam {
                        index: arg_index,
                        name: arg_name,
                        nullable: Nullability::NotNull,
                    } if arg_index == index && arg_name == name
                )
            );
            if !same {
                return false;
            }
        }
        node.for_each_child(|child| stack.push(child));
    }
    true
}

/// The type a star projection leaves at a part of a function type. Nothing can
/// be passed for a parameter, and the result can be anything, as kotlinc reads
/// `Function1<*, *>`.
pub(super) fn starred_function_part<'db>(
    db: &'db dyn Db,
    from: FileId,
    is_result: bool,
) -> Arc<ExpandedAliasType<'db>> {
    let (name, nullable) = if is_result {
        ("Any", Nullability::Nullable)
    } else {
        ("Nothing", Nullability::NotNull)
    };
    Arc::new(kotlin_builtin_type_id_from(db, from, name).map_or(
        ExpandedAliasType::Error(AliasError::Unresolved),
        |type_id| ExpandedAliasType::Class {
            type_id,
            args: Arc::from([]),
            outer: None,
            nullable,
        },
    ))
}

/// One substitution in progress.
struct Substitution<'a, 'db> {
    db: &'db dyn Db,
    from: FileId,
    alias_args: &'a [ExpandedTypeArg<'db>],
    budget: &'a mut ExpansionBudget,
    memo: FxHashMap<(*const ExpandedAliasType<'db>, Nullability), Arc<ExpandedAliasType<'db>>>,
}

impl<'db> Substitution<'_, 'db> {
    fn node(&mut self, node: &Arc<ExpandedAliasType<'db>>, added: Nullability) -> Expansion<'db> {
        let key = (Arc::as_ptr(node), added);
        if let Some(cached) = self.memo.get(&key) {
            return Ok(Arc::clone(cached));
        }
        let result = match node.as_ref() {
            ExpandedAliasType::AliasParam {
                index, nullable, ..
            } => {
                let arg = self.alias_args.get(usize::from(*index));
                match arg.and_then(ExpandedTypeArg::ty) {
                    Some(arg) => {
                        self.with_nullability(arg, combine_nullability(*nullable, added))?
                    }
                    None => Arc::new(ExpandedAliasType::Error(AliasError::Unresolved)),
                }
            }
            ExpandedAliasType::Class {
                type_id,
                args,
                outer,
                nullable,
            } => {
                self.allocate()?;
                let args = args
                    .iter()
                    .map(|arg| self.arg(arg))
                    .collect::<Result<Arc<[_]>, _>>()?;
                let outer = outer
                    .as_ref()
                    .map(|outer| self.node(outer, Nullability::NotNull))
                    .transpose()?;
                Arc::new(ExpandedAliasType::Class {
                    type_id: *type_id,
                    args,
                    outer,
                    nullable: combine_nullability(*nullable, added),
                })
            }
            ExpandedAliasType::Function(func) => {
                self.allocate()?;
                let context = self.parameters(&func.context)?;
                let receiver = func
                    .receiver
                    .as_ref()
                    .map(|receiver| self.function_part(receiver, false))
                    .transpose()?;
                let params = self.parameters(&func.params)?;
                let ret = self.function_part(&func.ret, true)?;
                Arc::new(ExpandedAliasType::Function(Arc::new(
                    ExpandedFunctionType {
                        context,
                        receiver,
                        params,
                        ret,
                        suspend: func.suspend,
                        nullable: combine_nullability(func.nullable, added),
                    },
                )))
            }
            ExpandedAliasType::Array { element, nullable } => {
                self.allocate()?;
                Arc::new(ExpandedAliasType::Array {
                    element: self.node(element, Nullability::NotNull)?,
                    nullable: combine_nullability(*nullable, added),
                })
            }
            ExpandedAliasType::DefinitelyNonNull(inner) => {
                self.allocate()?;
                let inner = self.node(inner, Nullability::NotNull)?;
                Arc::new(ExpandedAliasType::DefinitelyNonNull(inner)).or_nullable(added)
            }
            ExpandedAliasType::EnclosingTypeParam { .. }
            | ExpandedAliasType::Primitive(_)
            | ExpandedAliasType::Error(_) => self.with_nullability(node, added)?,
        };
        self.memo.insert(key, Arc::clone(&result));
        Ok(result)
    }

    /// The type argument `arg` of a class. The projection of an alias's
    /// argument stays on the parameter it replaces: `List<T>` of `out A` is
    /// `List<out A>`. Two projections that conflict, which is an error at the
    /// use of the alias, leave nothing known about the argument.
    fn arg(&mut self, arg: &ExpandedTypeArg<'db>) -> Result<ExpandedTypeArg<'db>, AliasError> {
        let Some(ty) = arg.ty() else {
            return Ok(ExpandedTypeArg::Star);
        };
        let written = replacement(self.alias_args, ty);
        if matches!(written, Some(ExpandedTypeArg::Star)) {
            return Ok(ExpandedTypeArg::Star);
        }
        let ty = self.node(ty, Nullability::NotNull)?;
        Ok(match (written, arg) {
            (None | Some(ExpandedTypeArg::Invariant(_)), _) => arg.with_ty(ty),
            (Some(written), ExpandedTypeArg::Invariant(_)) => written.with_ty(ty),
            (Some(written), _)
                if std::mem::discriminant(written) == std::mem::discriminant(arg) =>
            {
                arg.with_ty(ty)
            }
            _ => ExpandedTypeArg::Star,
        })
    }

    fn parameters(
        &mut self,
        types: &[Arc<ExpandedAliasType<'db>>],
    ) -> Result<Arc<[Arc<ExpandedAliasType<'db>>]>, AliasError> {
        types
            .iter()
            .map(|ty| self.function_part(ty, false))
            .collect()
    }

    /// A parameter, receiver or result of a function type. `in` at a parameter
    /// and `out` at the result repeat the variance of the function class, so
    /// only a star projection changes the type.
    fn function_part(
        &mut self,
        ty: &Arc<ExpandedAliasType<'db>>,
        is_result: bool,
    ) -> Expansion<'db> {
        if matches!(
            replacement(self.alias_args, ty),
            Some(ExpandedTypeArg::Star)
        ) {
            self.allocate()?;
            return Ok(starred_function_part(self.db, self.from, is_result));
        }
        self.node(ty, Nullability::NotNull)
    }

    fn with_nullability(
        &mut self,
        ty: &Arc<ExpandedAliasType<'db>>,
        added: Nullability,
    ) -> Expansion<'db> {
        let nullable = ty.or_nullable(added);
        if !Arc::ptr_eq(&nullable, ty) {
            self.allocate()?;
        }
        Ok(nullable)
    }

    fn allocate(&mut self) -> Result<(), AliasError> {
        if self.budget.allocate() {
            Ok(())
        } else {
            Err(AliasError::LimitExceeded)
        }
    }
}

/// The argument for the alias parameter that `ty` is, `T & Any` included.
fn replacement<'a, 'db>(
    alias_args: &'a [ExpandedTypeArg<'db>],
    ty: &ExpandedAliasType<'db>,
) -> Option<&'a ExpandedTypeArg<'db>> {
    match ty {
        ExpandedAliasType::AliasParam { index, .. } => alias_args.get(usize::from(*index)),
        ExpandedAliasType::DefinitelyNonNull(inner) => replacement(alias_args, inner),
        _ => None,
    }
}

fn combine_nullability(base: Nullability, added: Nullability) -> Nullability {
    if added == Nullability::Nullable {
        Nullability::Nullable
    } else {
        base
    }
}
