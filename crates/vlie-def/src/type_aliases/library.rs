// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lowering compiled Kotlin metadata typealiases into [`ExpandedAlias`].
//!
//! Reads `KotlinTypeAlias` directly (including `KotlinType::outer`, type
//! arguments, projections, flexible/nullable nullability, and function types)
//! across all Kotlin metadata versions without round-tripping through text.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_salsa::{Db, DeclOrigin, FileId, FqName, TypeId};
use vlie_stubs::kotlin_model::{
    KotlinClassifier, KotlinType, KotlinTypeParameter, KotlinTypeProjection, KotlinVariance,
};
use vlie_types::Nullability;

use crate::decl_queries::{ClassViewKey, declared_nested_type_id_in, type_decl_in};
use crate::item_tree::Name;

use super::expanded::{
    AliasError, ExpandedAlias, ExpandedAliasType, ExpandedFunctionType, ExpandedTypeArg,
    ExpansionBudget,
};
use super::{TypeAliasLoc, declared_type_alias, expanded_alias_decl, package_type_alias};

/// Lower a compiled library [`vlie_stubs::kotlin_model::KotlinTypeAlias`]
/// directly from Kotlin metadata (all metadata versions) into an
/// [`ExpandedAlias`].
pub(super) fn lower_library_alias<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    facade: TypeId<'db>,
    index: u32,
) -> Option<ExpandedAlias<'db>> {
    let decl = type_decl_in(db, view, facade);
    let alias = decl.kotlin_type_aliases().get(index as usize)?;
    let type_params: Arc<[Name]> = alias
        .type_parameters
        .iter()
        .map(|p| Name::new(p.name.clone()))
        .collect();
    let mut budget = ExpansionBudget::new();
    let body = match alias.expanded_type.as_ref().or(alias.underlying_type.as_ref()) {
        Some(kt) => lower_kotlin_type(
            db,
            view,
            from,
            facade,
            &alias.type_parameters,
            kt,
            &mut budget,
        ),
        None => Arc::new(ExpandedAliasType::Error(AliasError::Unresolved)),
    };
    Some(ExpandedAlias { type_params, body })
}

fn lower_kotlin_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    facade: TypeId<'db>,
    alias_params: &[KotlinTypeParameter],
    ty: &KotlinType,
    budget: &mut ExpansionBudget,
) -> Arc<ExpandedAliasType<'db>> {
    if !budget.allocate() {
        return Arc::new(ExpandedAliasType::Error(AliasError::LimitExceeded));
    }
    let nullable = if ty.flexible_upper_bound.is_some() {
        Nullability::Unknown
    } else if ty.nullable {
        Nullability::Nullable
    } else {
        Nullability::NotNull
    };

    if ty.is_function_type() {
        let mut values: Vec<Arc<ExpandedAliasType<'db>>> = ty
            .function_arguments()
            .into_iter()
            .map(|proj| match proj {
                KotlinTypeProjection::Type { ty, .. } => {
                    lower_kotlin_type(db, view, from, facade, alias_params, ty, budget)
                }
                KotlinTypeProjection::Star => {
                    Arc::new(ExpandedAliasType::Error(AliasError::Unresolved))
                }
            })
            .collect();
        let ret = values
            .pop()
            .unwrap_or_else(|| Arc::new(ExpandedAliasType::Error(AliasError::Unresolved)));
        let mut values = values.into_iter();
        let receiver = if ty.is_extension_function_type() {
            values.next()
        } else {
            None
        };
        let params: Arc<[Arc<ExpandedAliasType<'db>>]> = values.collect();
        let func = Arc::new(ExpandedAliasType::Function(Arc::new(
            ExpandedFunctionType {
                context: Arc::from([]),
                receiver,
                params,
                ret,
                suspend: ty.suspend
                    || matches!(&ty.classifier, KotlinClassifier::Class(name) if name.contains("SuspendFunction")),
                nullable,
            },
        )));
        return if ty.definitely_non_null {
            Arc::new(ExpandedAliasType::DefinitelyNonNull(func))
        } else {
            func
        };
    }

    let base = match &ty.classifier {
        KotlinClassifier::TypeParameter { name, .. } => {
            if let Some(index) = alias_params.iter().position(|p| p.name == *name) {
                Arc::new(ExpandedAliasType::AliasParam {
                    index: index as u16,
                    name: Name::new(name.clone()),
                    nullable,
                })
            } else if let Some(index) = type_decl_in(db, view, facade)
                .type_params(db)
                .iter()
                .position(|p| p.name.as_str() == name.as_str())
            {
                Arc::new(ExpandedAliasType::EnclosingTypeParam {
                    owner: facade,
                    index: index as u16,
                    name: Name::new(name.clone()),
                    nullable,
                })
            } else {
                Arc::new(ExpandedAliasType::Error(AliasError::Unresolved))
            }
        }
        KotlinClassifier::Class(path) => {
            let type_id = resolve_metadata_class_id(db, view, from, path);
            let args: Arc<[ExpandedTypeArg<'db>]> = ty
                .arguments
                .iter()
                .map(|arg| lower_kotlin_arg(db, view, from, facade, alias_params, arg, budget))
                .collect();
            let outer = ty
                .outer
                .as_deref()
                .map(|o| lower_kotlin_type(db, view, from, facade, alias_params, o, budget));
            Arc::new(ExpandedAliasType::Class {
                type_id,
                args,
                outer,
                nullable,
            })
        }
        KotlinClassifier::TypeAlias(path) => {
            if budget.enter_depth() {
                let expanded = resolve_metadata_alias_loc(db, view, from, path).and_then(|loc| {
                    let target = expanded_alias_decl(db, from, loc)?;
                    let args: Vec<ExpandedTypeArg<'db>> = ty
                        .arguments
                        .iter()
                        .map(|arg| {
                            lower_kotlin_arg(db, view, from, facade, alias_params, arg, budget)
                        })
                        .collect();
                    Some(target.body.substitute_with_budget(&args, nullable, budget))
                });
                budget.leave_depth();
                if let Some(res) = expanded {
                    return res;
                }
            } else {
                return Arc::new(ExpandedAliasType::Error(AliasError::LimitExceeded));
            }
            let type_id = resolve_metadata_class_id(db, view, from, path);
            let args: Arc<[ExpandedTypeArg<'db>]> = ty
                .arguments
                .iter()
                .map(|arg| lower_kotlin_arg(db, view, from, facade, alias_params, arg, budget))
                .collect();
            let outer = ty
                .outer
                .as_deref()
                .map(|o| lower_kotlin_type(db, view, from, facade, alias_params, o, budget));
            Arc::new(ExpandedAliasType::Class {
                type_id,
                args,
                outer,
                nullable,
            })
        }
        KotlinClassifier::Unresolved => Arc::new(ExpandedAliasType::Error(AliasError::Unresolved)),
    };

    if ty.definitely_non_null {
        Arc::new(ExpandedAliasType::DefinitelyNonNull(base))
    } else {
        base
    }
}

fn lower_kotlin_arg<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    facade: TypeId<'db>,
    alias_params: &[KotlinTypeParameter],
    arg: &KotlinTypeProjection,
    budget: &mut ExpansionBudget,
) -> ExpandedTypeArg<'db> {
    match arg {
        KotlinTypeProjection::Star => ExpandedTypeArg::Star,
        KotlinTypeProjection::Type { variance, ty } => {
            let lowered = lower_kotlin_type(db, view, from, facade, alias_params, ty, budget);
            match variance {
                KotlinVariance::Invariant => ExpandedTypeArg::Invariant(lowered),
                KotlinVariance::Out => ExpandedTypeArg::Covariant(lowered),
                KotlinVariance::In => ExpandedTypeArg::Contravariant(lowered),
            }
        }
    }
}

/// Resolve a Kotlin metadata class FQN (such as `"java.util.ArrayList"` or
/// `"lib.Outer$Inner"`) to a [`TypeId`] in `view`, falling back to a canonical
/// bytecode [`TypeId`] when the target archive is not on the current classpath.
fn resolve_metadata_class_id<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    path: &str,
) -> TypeId<'db> {
    let (pkg_and_top, nested_tail) = match path.split_once('$') {
        Some((head, tail)) => (head, Some(tail)),
        None => (path, None),
    };
    let (package, top_simple) = match pkg_and_top.rsplit_once('.') {
        Some((pkg, name)) => (pkg, name),
        None => ("", pkg_and_top),
    };
    let nested_segments: Vec<&str> = nested_tail
        .map(|tail| tail.split('$').filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();

    if let Some(top) = crate::resolve_type_id_from(db, from, package, top_simple).or_else(|| {
        crate::kotlin_builtin_type_id_from(db, from, top_simple)
            .filter(|id| id.fqn(db).package == package)
    }) && let Some(resolved) = nested_segments.iter().try_fold(top, |owner, seg| {
        declared_nested_type_id_in(db, view, owner, seg)
    }) {
        return resolved;
    }

    let dot_parts: Vec<&str> = path.split(['.', '$']).filter(|s| !s.is_empty()).collect();
    if dot_parts.len() >= 2 {
        for split in 0..dot_parts.len() - 1 {
            let pkg = dot_parts[..split].join(".");
            let top_name = dot_parts[split];
            let Some(top) = crate::resolve_type_id_from(db, from, &pkg, top_name).or_else(|| {
                crate::kotlin_builtin_type_id_from(db, from, top_name)
                    .filter(|id| id.fqn(db).package == pkg)
            }) else {
                continue;
            };
            if let Some(resolved) = dot_parts[split + 1..].iter().try_fold(top, |owner, seg| {
                declared_nested_type_id_in(db, view, owner, seg)
            }) {
                return resolved;
            }
        }
    }

    let mut class_path: Vec<SmolStr> = Vec::with_capacity(1 + nested_segments.len());
    class_path.push(SmolStr::new(top_simple));
    class_path.extend(nested_segments.into_iter().map(SmolStr::new));
    TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::new(SmolStr::new(package), class_path.into_boxed_slice()),
    )
}

fn resolve_metadata_alias_loc<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    path: &str,
) -> Option<TypeAliasLoc<'db>> {
    let (prefix, last) = match path.rsplit_once(['.', '$']) {
        Some((p, n)) => (p, n),
        None => ("", path),
    };
    if let Some(loc) = package_type_alias(db, from, prefix, last) {
        return Some(loc);
    }
    if !prefix.is_empty() {
        let owner = resolve_metadata_class_id(db, view, from, prefix);
        return declared_type_alias(db, view, owner, last);
    }
    None
}

#[cfg(test)]
pub(super) fn lower_kotlin_type_for_test<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    facade: TypeId<'db>,
    alias_params: &[KotlinTypeParameter],
    ty: &KotlinType,
) -> Arc<ExpandedAliasType<'db>> {
    let mut budget = ExpansionBudget::new();
    lower_kotlin_type(db, view, from, facade, alias_params, ty, &mut budget)
}
