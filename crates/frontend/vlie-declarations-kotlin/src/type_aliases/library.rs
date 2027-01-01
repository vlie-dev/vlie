// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lowering compiled Kotlin metadata typealiases into [`ExpandedAlias`].
//!
//! Reads `KotlinTypeAlias` directly (including `KotlinType::outer`, context
//! parameters, type arguments, projections, flexible/nullable nullability,
//! parameter IDs across enclosing classes, and function types) across all
//! Kotlin metadata versions without round-tripping through text.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_binary_declarations::kotlin_model::{
    KotlinClassifier, KotlinType, KotlinTypeParameter, KotlinTypeProjection, KotlinVariance,
};
use vlie_salsa::{Db, DeclOrigin, FileId, FqName, TypeId};
use vlie_type_model::Nullability;

use vlie_declaration_index::decl_queries::{
    ClassViewKey, declared_nested_type_id_in, type_decl_in,
};
use vlie_item_tree::item_tree::Name;

use super::expanded::{
    AliasError, ExpandedAlias, ExpandedAliasType, ExpandedFunctionType, ExpandedTypeArg,
    ExpansionBudget,
};
use super::{
    TypeAliasLoc, class_and_enclosing, declared_type_alias, expanded_alias_decl, package_type_alias,
};

struct LibraryLowerCtx<'a, 'db> {
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    facade: TypeId<'db>,
    alias_params: &'a [KotlinTypeParameter],
}

/// Lower a compiled library [`vlie_binary_declarations::kotlin_model::KotlinTypeAlias`]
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
    let mut visited = vec![TypeAliasLoc::Library { facade, index }];
    let body = finish_lowering(lower_library_alias_body(
        db,
        view,
        from,
        facade,
        index,
        &mut budget,
        &mut visited,
    ));
    Some(ExpandedAlias { type_params, body })
}

fn lower_library_alias_body<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    facade: TypeId<'db>,
    index: u32,
    budget: &mut ExpansionBudget,
    visited: &mut Vec<TypeAliasLoc<'db>>,
) -> Result<Arc<ExpandedAliasType<'db>>, AliasError> {
    let decl = type_decl_in(db, view, facade);
    let Some(alias) = decl.kotlin_type_aliases().get(index as usize) else {
        return Ok(Arc::new(ExpandedAliasType::Error(AliasError::Unresolved)));
    };
    let Some(kt) = alias
        .expanded_type
        .as_ref()
        .or(alias.underlying_type.as_ref())
    else {
        return Ok(Arc::new(ExpandedAliasType::Error(AliasError::Unresolved)));
    };
    let ctx = LibraryLowerCtx {
        db,
        view,
        from,
        facade,
        alias_params: &alias.type_parameters,
    };
    ctx.lower_type(kt, budget, visited)
}

impl<'db> LibraryLowerCtx<'_, 'db> {
    fn resolve_type_param(
        &self,
        id: u32,
        name: &SmolStr,
        nullable: Nullability,
    ) -> ExpandedAliasType<'db> {
        let by_id = id != u32::MAX;
        if let Some(index) = self
            .alias_params
            .iter()
            .position(|p| if by_id { p.id == id } else { p.name == *name })
        {
            return ExpandedAliasType::AliasParam {
                index: index as u16,
                name: Name::new(self.alias_params[index].name.clone()),
                nullable,
            };
        }

        let enclosing = class_and_enclosing(self.db, self.facade);
        let mut type_params_in_scope = true;
        for &class in &enclosing {
            if type_params_in_scope {
                let decl = type_decl_in(self.db, self.view, class);
                if by_id
                    && let Some(info) = decl.kotlin_class_info()
                    && let Some(index) = info.type_parameters.iter().position(|p| p.id == id)
                {
                    return ExpandedAliasType::EnclosingTypeParam {
                        owner: class,
                        index: index as u16,
                        name: Name::new(info.type_parameters[index].name.clone()),
                        nullable,
                    };
                }
                if (!by_id || decl.kotlin_class_info().is_none())
                    && let Some(index) = decl
                        .type_params(self.db)
                        .iter()
                        .position(|p| p.name.as_str() == name.as_str())
                {
                    return ExpandedAliasType::EnclosingTypeParam {
                        owner: class,
                        index: index as u16,
                        name: Name::new(name.clone()),
                        nullable,
                    };
                }
            }
            type_params_in_scope &= type_decl_in(self.db, self.view, class).is_inner_class(self.db);
        }

        ExpandedAliasType::Error(AliasError::Unresolved)
    }

    fn lower_type(
        &self,
        ty: &KotlinType,
        budget: &mut ExpansionBudget,
        visited: &mut Vec<TypeAliasLoc<'db>>,
    ) -> Result<Arc<ExpandedAliasType<'db>>, AliasError> {
        if !budget.allocate() {
            return Err(AliasError::LimitExceeded);
        }
        let nullable = if ty.flexible_upper_bound.is_some() {
            Nullability::Unknown
        } else if ty.nullable {
            Nullability::Nullable
        } else {
            Nullability::NotNull
        };

        if ty.is_function_type() {
            let raw_args = ty.function_arguments();
            let mut values = Vec::with_capacity(raw_args.len());
            for proj in raw_args {
                let lowered = match proj {
                    KotlinTypeProjection::Type { ty, .. } => {
                        self.lower_type(ty, budget, visited)?
                    }
                    KotlinTypeProjection::Star => {
                        if !budget.allocate() {
                            return Err(AliasError::LimitExceeded);
                        }
                        Arc::new(ExpandedAliasType::Error(AliasError::Unresolved))
                    }
                };
                values.push(lowered);
            }
            let Some(decoded) = vlie_declaration_types::decode_function_type_parts(ty, values)
            else {
                return Ok(Arc::new(ExpandedAliasType::Error(AliasError::Unresolved)));
            };
            let func = Arc::new(ExpandedAliasType::Function(Arc::new(
                ExpandedFunctionType {
                    context: Arc::from(decoded.context),
                    receiver: decoded.receiver,
                    params: Arc::from(decoded.params),
                    ret: decoded.ret,
                    suspend: decoded.suspend,
                    nullable,
                },
            )));
            return wrap_definitely_non_null(func, ty.definitely_non_null, budget);
        }

        let base = match &ty.classifier {
            KotlinClassifier::TypeParameter { id, name } => {
                Arc::new(self.resolve_type_param(*id, name, nullable))
            }
            KotlinClassifier::Class(path) => {
                let type_id = resolve_metadata_class_id(
                    self.db,
                    self.view,
                    self.from,
                    path,
                    ty.raw_class_id(),
                );
                let args = self.lower_args(&ty.arguments, budget, visited)?;
                let outer = match ty.outer.as_deref() {
                    Some(o) => Some(self.lower_type(o, budget, visited)?),
                    None => None,
                };
                Arc::new(ExpandedAliasType::Class {
                    type_id,
                    args,
                    outer,
                    nullable,
                })
            }
            KotlinClassifier::TypeAlias(path) => {
                let Some(loc) = resolve_metadata_alias_loc(
                    self.db,
                    self.view,
                    self.from,
                    path,
                    ty.raw_class_id(),
                ) else {
                    return Ok(Arc::new(ExpandedAliasType::Error(AliasError::Unresolved)));
                };
                if visited.contains(&loc) {
                    return Ok(Arc::new(ExpandedAliasType::Error(AliasError::Recursive)));
                }
                if !budget.enter_depth() {
                    return Err(AliasError::LimitExceeded);
                }
                let args = self.lower_args(&ty.arguments, budget, visited);
                let result = match args {
                    Ok(args) => {
                        visited.push(loc);
                        let target_body = match loc {
                            TypeAliasLoc::Library {
                                facade: target_facade,
                                index: target_index,
                            } => lower_library_alias_body(
                                self.db,
                                self.view,
                                self.from,
                                target_facade,
                                target_index,
                                budget,
                                visited,
                            ),
                            TypeAliasLoc::Source { .. } | TypeAliasLoc::Member { .. } => {
                                match expanded_alias_decl(self.db, self.from, loc) {
                                    Some(decl)
                                        if decl.body.error_kind()
                                            == Some(AliasError::LimitExceeded) =>
                                    {
                                        Err(AliasError::LimitExceeded)
                                    }
                                    Some(decl) => Ok(decl.body),
                                    None => Ok(Arc::new(ExpandedAliasType::Error(
                                        AliasError::Unresolved,
                                    ))),
                                }
                            }
                        };
                        visited.pop();
                        target_body.and_then(|body| {
                            if let Some(err) = body.error_kind() {
                                return if err == AliasError::LimitExceeded {
                                    Err(AliasError::LimitExceeded)
                                } else {
                                    Ok(Arc::new(ExpandedAliasType::Error(err)))
                                };
                            }
                            let substituted = body.substitute_with_budget(&args, nullable, budget);
                            if substituted.error_kind() == Some(AliasError::LimitExceeded) {
                                Err(AliasError::LimitExceeded)
                            } else {
                                Ok(substituted)
                            }
                        })
                    }
                    Err(err) => Err(err),
                };
                budget.leave_depth();
                return wrap_definitely_non_null(result?, ty.definitely_non_null, budget);
            }
            KotlinClassifier::Unresolved => {
                Arc::new(ExpandedAliasType::Error(AliasError::Unresolved))
            }
        };

        wrap_definitely_non_null(base, ty.definitely_non_null, budget)
    }

    fn lower_args(
        &self,
        args: &[KotlinTypeProjection],
        budget: &mut ExpansionBudget,
        visited: &mut Vec<TypeAliasLoc<'db>>,
    ) -> Result<Arc<[ExpandedTypeArg<'db>]>, AliasError> {
        let mut out = Vec::with_capacity(args.len());
        for arg in args {
            let lowered = match arg {
                KotlinTypeProjection::Star => ExpandedTypeArg::Star,
                KotlinTypeProjection::Type { variance, ty } => {
                    let inner = self.lower_type(ty, budget, visited)?;
                    match variance {
                        KotlinVariance::Invariant => ExpandedTypeArg::Invariant(inner),
                        KotlinVariance::Out => ExpandedTypeArg::Covariant(inner),
                        KotlinVariance::In => ExpandedTypeArg::Contravariant(inner),
                    }
                }
            };
            out.push(lowered);
        }
        Ok(Arc::from(out))
    }
}

fn wrap_definitely_non_null<'db>(
    node: Arc<ExpandedAliasType<'db>>,
    definitely_non_null: bool,
    budget: &mut ExpansionBudget,
) -> Result<Arc<ExpandedAliasType<'db>>, AliasError> {
    if !definitely_non_null {
        return Ok(node);
    }
    if !budget.allocate() {
        return Err(AliasError::LimitExceeded);
    }
    Ok(Arc::new(ExpandedAliasType::DefinitelyNonNull(node)))
}

/// Resolve a decoded `(package, top_simple, nested_segments)` class path in
/// `view`, falling back to a canonical bytecode [`TypeId`] when absent from the
/// current classpath.
fn resolve_class_segments<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    package: &str,
    top_simple: &str,
    nested_segments: &[&str],
) -> TypeId<'db> {
    if let Some(top) = vlie_declaration_index::resolve_type_id_from(db, from, package, top_simple)
        .or_else(|| {
            vlie_declaration_index::kotlin_builtin_type_id_from(db, from, top_simple)
                .filter(|id| id.fqn(db).package == package)
        })
        && let Some(resolved) = nested_segments.iter().try_fold(top, |owner, seg| {
            declared_nested_type_id_in(db, view, owner, seg)
        })
    {
        return resolved;
    }

    let mut class_path: Vec<SmolStr> = Vec::with_capacity(1 + nested_segments.len());
    class_path.push(SmolStr::new(top_simple));
    class_path.extend(nested_segments.iter().map(|seg| SmolStr::new(*seg)));
    TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::new(SmolStr::new(package), class_path.into_boxed_slice()),
    )
}

/// Resolve a Kotlin metadata class FQN (such as `"java.util.ArrayList"` or
/// `"lib.Outer$Inner"`) to a [`TypeId`] in `view`, falling back to a canonical
/// bytecode [`TypeId`] when the target archive is not on the current classpath.
///
/// When `raw_class_id` is present and decodes via
/// [`vlie_declaration_types::decode_raw_class_id`], resolves directly from the
/// exact package and nested segments without running the `$`-splitting
/// heuristic, preserving literal `$` characters inside class identifiers.
fn resolve_metadata_class_id<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    path: &str,
    raw_class_id: Option<&str>,
) -> TypeId<'db> {
    if let Some((pkg_segments, class_segments)) =
        raw_class_id.and_then(vlie_declaration_types::decode_raw_class_id)
    {
        let package = pkg_segments.join(".");
        let (&top_simple, nested_segments) = class_segments
            .split_first()
            .expect("decode_raw_class_id returns non-empty class segments");
        return resolve_class_segments(db, view, from, &package, top_simple, nested_segments);
    }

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

    if let Some(top) = vlie_declaration_index::resolve_type_id_from(db, from, package, top_simple)
        .or_else(|| {
            vlie_declaration_index::kotlin_builtin_type_id_from(db, from, top_simple)
                .filter(|id| id.fqn(db).package == package)
        })
        && let Some(resolved) = nested_segments.iter().try_fold(top, |owner, seg| {
            declared_nested_type_id_in(db, view, owner, seg)
        })
    {
        return resolved;
    }

    let dot_parts: Vec<&str> = path.split(['.', '$']).filter(|s| !s.is_empty()).collect();
    if dot_parts.len() >= 2 {
        for split in 0..dot_parts.len() - 1 {
            let pkg = dot_parts[..split].join(".");
            let top_name = dot_parts[split];
            let Some(top) = vlie_declaration_index::resolve_type_id_from(db, from, &pkg, top_name)
                .or_else(|| {
                    vlie_declaration_index::kotlin_builtin_type_id_from(db, from, top_name)
                        .filter(|id| id.fqn(db).package == pkg)
                })
            else {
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
    raw_class_id: Option<&str>,
) -> Option<TypeAliasLoc<'db>> {
    if let Some((pkg_segments, class_segments)) =
        raw_class_id.and_then(vlie_declaration_types::decode_raw_class_id)
    {
        let package = pkg_segments.join(".");
        let (&alias_name, owner_segments) = class_segments
            .split_last()
            .expect("decode_raw_class_id returns non-empty class segments");
        if let Some((&top_simple, nested_segments)) = owner_segments.split_first() {
            let owner =
                resolve_class_segments(db, view, from, &package, top_simple, nested_segments);
            return declared_type_alias(db, view, owner, alias_name);
        }
        return package_type_alias(db, from, &package, alias_name);
    }

    let (prefix, last) = match path.rsplit_once(['.', '$']) {
        Some((p, n)) => (p, n),
        None => ("", path),
    };
    if let Some(loc) = package_type_alias(db, from, prefix, last) {
        return Some(loc);
    }
    if !prefix.is_empty() {
        let owner = resolve_metadata_class_id(db, view, from, prefix, None);
        return declared_type_alias(db, view, owner, last);
    }
    None
}

/// Lower a standalone metadata type in a library alias’s declaration context.
/// Applies the same expansion budget and bounds as a declared library alias.
pub fn lower_kotlin_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    facade: TypeId<'db>,
    alias_params: &[KotlinTypeParameter],
    ty: &KotlinType,
) -> Arc<ExpandedAliasType<'db>> {
    let mut budget = ExpansionBudget::new();
    let mut visited = Vec::new();
    let ctx = LibraryLowerCtx {
        db,
        view,
        from,
        facade,
        alias_params,
    };
    finish_lowering(ctx.lower_type(ty, &mut budget, &mut visited))
}

fn finish_lowering<'db>(
    lowered: Result<Arc<ExpandedAliasType<'db>>, AliasError>,
) -> Arc<ExpandedAliasType<'db>> {
    match lowered {
        Ok(body) if body.error_kind().is_none() && !body.within_bounds() => {
            Arc::new(ExpandedAliasType::Error(AliasError::LimitExceeded))
        }
        Ok(body) => body,
        Err(err) => Arc::new(ExpandedAliasType::Error(err)),
    }
}
