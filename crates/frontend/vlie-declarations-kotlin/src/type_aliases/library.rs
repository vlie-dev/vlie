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
    AliasError, ExpandedAlias, ExpandedAliasType, ExpandedFunctionType, ExpandedTypeArg, Expansion,
    ExpansionBudget,
};
use super::subst::{starred_function_part, subst_dag};
use super::{
    TypeAliasLoc, class_and_enclosing, declared_type_alias, expanded_alias_decl, package_type_alias,
};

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
    let mut lowering = Lowering {
        db,
        view,
        from,
        budget: ExpansionBudget::new(),
        visited: Vec::new(),
    };
    let body = match lowering.alias(facade, index) {
        Ok(body) if body.within_bounds() => body,
        _ => Arc::new(ExpandedAliasType::Error(AliasError::LimitExceeded)),
    };
    Some(ExpandedAlias {
        type_params: alias
            .type_parameters
            .iter()
            .map(|p| Name::new(p.name.clone()))
            .collect(),
        body,
    })
}

/// The expansion of one library alias, the aliases it goes through included.
struct Lowering<'db> {
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    budget: ExpansionBudget,
    /// The aliases whose types are being lowered, outermost first.
    visited: Vec<TypeAliasLoc<'db>>,
}

/// The declaration whose type parameters a metadata type names.
#[derive(Clone, Copy)]
struct ParameterScope<'a, 'db> {
    facade: TypeId<'db>,
    alias_params: &'a [KotlinTypeParameter],
}

impl<'db> Lowering<'db> {
    /// The type that the alias at `index` of `facade` stands for.
    fn alias(&mut self, facade: TypeId<'db>, index: u32) -> Expansion<'db> {
        let loc = TypeAliasLoc::Library { facade, index };
        if self.visited.contains(&loc) {
            return Ok(Arc::new(ExpandedAliasType::Error(AliasError::Recursive)));
        }
        let decl = type_decl_in(self.db, self.view, facade);
        let Some((alias, ty)) = decl
            .kotlin_type_aliases()
            .get(index as usize)
            .and_then(|alias| {
                let ty = alias.expanded_type.as_ref();
                Some((alias, ty.or(alias.underlying_type.as_ref())?))
            })
        else {
            return Ok(unresolved());
        };
        let scope = ParameterScope {
            facade,
            alias_params: &alias.type_parameters,
        };
        self.visited.push(loc);
        let lowered = self.ty(scope, ty)?;
        self.visited.pop();
        Ok(lowered)
    }

    fn ty(&mut self, scope: ParameterScope<'_, 'db>, ty: &KotlinType) -> Expansion<'db> {
        self.allocate()?;
        let nullable = if ty.flexible_upper_bound.is_some() {
            Nullability::Unknown
        } else if ty.nullable {
            Nullability::Nullable
        } else {
            Nullability::NotNull
        };
        let lowered = if ty.is_function_type() {
            self.function(scope, ty, nullable)?
        } else {
            match &ty.classifier {
                KotlinClassifier::TypeParameter { id, name } => {
                    Arc::new(self.type_parameter(scope, *id, name, nullable))
                }
                KotlinClassifier::Class(path) => {
                    let (package, classes) = class_segments(path, ty.raw_class_id());
                    Arc::new(ExpandedAliasType::Class {
                        type_id: self.class(&package, &classes),
                        args: self.args(scope, &ty.arguments)?,
                        outer: ty
                            .outer
                            .as_deref()
                            .map(|outer| self.ty(scope, outer))
                            .transpose()?,
                        nullable,
                    })
                }
                KotlinClassifier::TypeAlias(path) => self.application(scope, path, ty, nullable)?,
                KotlinClassifier::Unresolved => unresolved(),
            }
        };
        if !ty.definitely_non_null {
            return Ok(lowered);
        }
        self.allocate()?;
        Ok(Arc::new(ExpandedAliasType::DefinitelyNonNull(lowered)))
    }

    /// A function type. `in` at a parameter and `out` at the result repeat the
    /// variance of the function class.
    fn function(
        &mut self,
        scope: ParameterScope<'_, 'db>,
        ty: &KotlinType,
        nullable: Nullability,
    ) -> Expansion<'db> {
        let written = ty.function_arguments();
        let values = written
            .iter()
            .enumerate()
            .map(|(index, projection)| match projection {
                KotlinTypeProjection::Type { ty, .. } => self.ty(scope, ty),
                KotlinTypeProjection::Star => {
                    self.allocate()?;
                    let is_result = index + 1 == written.len();
                    Ok(starred_function_part(self.db, self.from, is_result))
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        let Some(decoded) = vlie_declaration_types::decode_function_type_parts(ty, values) else {
            return Ok(unresolved());
        };
        Ok(Arc::new(ExpandedAliasType::Function(Arc::new(
            ExpandedFunctionType {
                context: Arc::from(decoded.context),
                receiver: decoded.receiver,
                params: Arc::from(decoded.params),
                ret: decoded.ret,
                suspend: decoded.suspend,
                nullable,
            },
        ))))
    }

    /// The alias `path` applied to the arguments of `ty`.
    fn application(
        &mut self,
        scope: ParameterScope<'_, 'db>,
        path: &str,
        ty: &KotlinType,
        nullable: Nullability,
    ) -> Expansion<'db> {
        let Some(loc) = self.alias_named(path, ty.raw_class_id()) else {
            return Ok(unresolved());
        };
        if !self.budget.enter_depth() {
            return Err(AliasError::LimitExceeded);
        }
        let args = self.args(scope, &ty.arguments)?;
        let body = match loc {
            TypeAliasLoc::Library { facade, index } => self.alias(facade, index)?,
            // Workspace source comes before a library that declares the same alias.
            TypeAliasLoc::Source { .. } | TypeAliasLoc::Member { .. } => {
                expanded_alias_decl(self.db, self.from, loc)
                    .map_or_else(unresolved, |decl| decl.body)
                    .or_halt()?
            }
        };
        let applied = if body.error_kind().is_some() {
            body
        } else {
            subst_dag(self.db, self.from, &body, &args, nullable, &mut self.budget)?
        };
        self.budget.leave_depth();
        Ok(applied)
    }

    fn args(
        &mut self,
        scope: ParameterScope<'_, 'db>,
        args: &[KotlinTypeProjection],
    ) -> Result<Arc<[ExpandedTypeArg<'db>]>, AliasError> {
        args.iter()
            .map(|arg| {
                let KotlinTypeProjection::Type { variance, ty } = arg else {
                    return Ok(ExpandedTypeArg::Star);
                };
                let projected = match variance {
                    KotlinVariance::Invariant => ExpandedTypeArg::Invariant,
                    KotlinVariance::Out => ExpandedTypeArg::Covariant,
                    KotlinVariance::In => ExpandedTypeArg::Contravariant,
                };
                self.ty(scope, ty).map(projected)
            })
            .collect()
    }

    /// The type parameter that metadata names by `id`, or by `name` where it
    /// has no id, of the alias or of a class around it that the alias can
    /// capture parameters of.
    fn type_parameter(
        &self,
        scope: ParameterScope<'_, 'db>,
        id: u32,
        name: &SmolStr,
        nullable: Nullability,
    ) -> ExpandedAliasType<'db> {
        let position = |params: &[KotlinTypeParameter]| {
            let found = params.iter().position(|p| {
                if id == u32::MAX {
                    p.name == *name
                } else {
                    p.id == id
                }
            })?;
            Some((found as u16, Name::new(params[found].name.clone())))
        };
        if let Some((index, name)) = position(scope.alias_params) {
            return ExpandedAliasType::AliasParam {
                index,
                name,
                nullable,
            };
        }
        for owner in class_and_enclosing(self.db, scope.facade) {
            let decl = type_decl_in(self.db, self.view, owner);
            let found = match decl.kotlin_class_info() {
                Some(info) => position(&info.type_parameters),
                // The generic signature still has the names of a class whose
                // metadata can't be read.
                None => decl
                    .type_params(self.db)
                    .iter()
                    .position(|p| p.name.as_str() == name.as_str())
                    .map(|index| (index as u16, Name::new(name.clone()))),
            };
            if let Some((index, name)) = found {
                return ExpandedAliasType::EnclosingTypeParam {
                    owner,
                    index,
                    name,
                    nullable,
                };
            }
            if !decl.is_inner_class(self.db) {
                break;
            }
        }
        ExpandedAliasType::Error(AliasError::Unresolved)
    }

    /// The class at `classes`, outermost first, of `package`, falling back to
    /// a canonical bytecode [`TypeId`] when the classpath lacks it.
    fn class(&self, package: &str, classes: &[&str]) -> TypeId<'db> {
        let db = self.db;
        let declared = classes.split_first().and_then(|(top, nested)| {
            let top = vlie_declaration_index::resolve_type_id_from(db, self.from, package, top)
                .or_else(|| {
                    vlie_declaration_index::kotlin_builtin_type_id_from(db, self.from, top)
                        .filter(|id| id.fqn(db).package == package)
                })?;
            nested.iter().try_fold(top, |owner, name| {
                declared_nested_type_id_in(db, self.view, owner, name)
            })
        });
        declared.unwrap_or_else(|| {
            let class_path = classes.iter().copied().map(SmolStr::new).collect();
            let fqn = FqName::new(SmolStr::new(package), class_path);
            TypeId::new(db, DeclOrigin::Bytecode, fqn)
        })
    }

    fn alias_named(&self, path: &str, raw_class_id: Option<&str>) -> Option<TypeAliasLoc<'db>> {
        let (package, names) = class_segments(path, raw_class_id);
        let (alias, owner) = names.split_last()?;
        if owner.is_empty() {
            return package_type_alias(self.db, self.from, &package, alias);
        }
        declared_type_alias(self.db, self.view, self.class(&package, owner), alias)
    }

    fn allocate(&mut self) -> Result<(), AliasError> {
        if self.budget.allocate() {
            Ok(())
        } else {
            Err(AliasError::LimitExceeded)
        }
    }
}

/// The package and the class names, outermost first, of a class in metadata.
///
/// The decoder keeps the raw `ClassId` of each name with a `$` in a class
/// segment, so every `$` in the class part of a `path` without one separates
/// nested classes.
fn class_segments<'a>(path: &'a str, raw_class_id: Option<&'a str>) -> (String, Vec<&'a str>) {
    if let Some((package, classes)) =
        raw_class_id.and_then(vlie_declaration_types::decode_raw_class_id)
    {
        return (package.join("."), classes);
    }
    let (package, classes) = path.rsplit_once('.').unwrap_or(("", path));
    (package.to_owned(), classes.split('$').collect())
}

fn unresolved<'db>() -> Arc<ExpandedAliasType<'db>> {
    Arc::new(ExpandedAliasType::Error(AliasError::Unresolved))
}
