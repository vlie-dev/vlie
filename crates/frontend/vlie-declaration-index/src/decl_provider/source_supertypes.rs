// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source-backed supertype type-argument resolution, bound extraction, and
//! declaration-scope typealias expansion.

use std::sync::Arc;

use smallvec::SmallVec;
use vlie_salsa::{Db, TypeId};

use crate::declaration_resolver::{TypeParameterScope, TypeScope, class_named};
use vlie_item_tree::item_tree::{Nullability, TypeRef, WildcardBound};

use super::SupertypeTypeArg;
use super::source::SourceTypeDecl;

/// Resolve a type-parameter bound `TypeRef` to the nominal type ID(s) it
/// denotes, flattening a `T extends A & B` intersection into each component so
/// every constituent bound is recorded. A component that does not resolve to a
/// nominal type (e.g. a bound naming another type parameter) is skipped.
pub(super) fn push_bound_ids<'db>(
    db: &'db dyn Db,
    scope: TypeScope<'_, 'db>,
    type_ref: &TypeRef,
    out: &mut Vec<TypeId<'db>>,
) {
    match type_ref {
        TypeRef::Intersection(parts) => {
            for part in parts.iter() {
                push_bound_ids(db, scope, part, out);
            }
        }
        other => {
            if let Some(id) = class_named(db, scope, other) {
                out.push(id);
            }
        }
    }
}

/// Precompute sibling-type-parameter bound indices for every parameter in
/// `type_params` in `O(P + B)`, fast-returning empty when `type_params` is
/// empty or no parameter declares any bound.
pub(super) fn source_all_type_param_bound_vars(
    type_params: &[vlie_item_tree::TypeParam],
) -> Box<[Arc<[u16]>]> {
    if type_params.is_empty() || type_params.iter().all(|tp| tp.bounds.is_empty()) {
        return Box::default();
    }
    vlie_type_model::graph::parameter_bound_indices(
        type_params,
        |parameter| parameter.name.as_str(),
        |parameter| {
            let mut pending: SmallVec<[&TypeRef; 4]> = parameter.bounds.iter().rev().collect();
            let mut names: SmallVec<[&str; 2]> = SmallVec::new();
            while let Some(bound) = pending.pop() {
                match bound.unannotated() {
                    TypeRef::Intersection(parts) => pending.extend(parts.iter().rev()),
                    TypeRef::Named {
                        qualifier, name, ..
                    } if qualifier.is_empty() => names.push(name.as_str()),
                    _ => {}
                }
            }
            names
        },
    )
}

/// Resolve each of a supertype reference's own type arguments (`extends
/// Bar<X, Y>`'s `X, Y`) to a [`SupertypeTypeArg`] — see
/// [`super::DeclProvider::supertype_type_args`].
pub(super) fn supertype_type_args_from_refs<'db>(
    db: &'db dyn Db,
    owner: &SourceTypeDecl,
    scope: TypeScope<'_, 'db>,
    type_args: &[TypeRef],
) -> Arc<[SupertypeTypeArg<'db>]> {
    type_args
        .iter()
        .map(|arg| supertype_type_arg_from_ref(db, owner, scope, arg))
        .collect()
}

/// Resolve one supertype-reference type argument, recursively — see
/// [`supertype_type_args_from_refs`].
fn supertype_type_arg_from_ref<'db>(
    db: &'db dyn Db,
    owner: &SourceTypeDecl,
    scope: TypeScope<'_, 'db>,
    arg: &TypeRef,
) -> SupertypeTypeArg<'db> {
    let resolved = resolve_supertype_type_arg(db, owner, scope, arg);
    let (TypeRef::Named { nullable, .. } | TypeRef::Function { nullable, .. }) = arg.unannotated()
    else {
        return resolved;
    };
    let kotlin = db
        .lookup_file(owner.file)
        .is_some_and(|file| file.language(db) != vlie_core::Language::Java);
    if kotlin {
        resolved.stated(*nullable == Nullability::Nullable)
    } else {
        resolved
    }
}

/// [`supertype_type_arg_from_ref`] before what a Kotlin clause says about its
/// nullness.
fn resolve_supertype_type_arg<'db>(
    db: &'db dyn Db,
    owner: &SourceTypeDecl,
    scope: TypeScope<'_, 'db>,
    arg: &TypeRef,
) -> SupertypeTypeArg<'db> {
    let arg = arg.unannotated();
    match arg {
        TypeRef::Array { element, .. } => {
            return SupertypeTypeArg::Array(Arc::new(supertype_type_arg_from_ref(
                db, owner, scope, element,
            )));
        }
        TypeRef::Primitive(p) => return SupertypeTypeArg::Primitive(*p),
        TypeRef::DefinitelyNonNull(inner) => {
            return super::kotlin_types::definitely_non_null(supertype_type_arg_from_ref(
                db, owner, scope, inner,
            ));
        }
        TypeRef::Wildcard { bound: None } => return SupertypeTypeArg::Wildcard,
        TypeRef::Wildcard {
            bound: Some((direction, bound)),
        } => {
            let bound = Arc::new(supertype_type_arg_from_ref(db, owner, scope, bound));
            return match direction {
                WildcardBound::Extends => SupertypeTypeArg::Extends(bound),
                WildcardBound::Super => SupertypeTypeArg::Super(bound),
            };
        }
        TypeRef::Function {
            context,
            receiver,
            params,
            ret,
            suspend,
            ..
        } => {
            let receiver = receiver
                .as_deref()
                .map(|r| Arc::new(supertype_type_arg_from_ref(db, owner, scope, r)));
            let params: Arc<[SupertypeTypeArg<'db>]> = context
                .iter()
                .chain(params.iter())
                .map(|p| supertype_type_arg_from_ref(db, owner, scope, p))
                .collect();
            let ret = Arc::new(supertype_type_arg_from_ref(db, owner, scope, ret));
            return SupertypeTypeArg::Function {
                receiver,
                params,
                ret,
                suspend: *suspend,
            };
        }
        _ => {}
    }
    if let TypeRef::Named {
        qualifier,
        name,
        type_args,
        ..
    } = arg
        && qualifier.is_empty()
        && type_args.is_empty()
        && let Some(idx) = scope
            .own_parameters
            .iter()
            .position(|n| *n == name.as_str())
    {
        return u16::try_from(idx)
            .map_or(SupertypeTypeArg::Unresolved, SupertypeTypeArg::OwnTypeParam);
    }
    if let TypeRef::Named {
        qualifier,
        name,
        type_args,
        ..
    } = arg
        && qualifier.is_empty()
        && type_args.is_empty()
        && let Some(found) = enclosing_type_param(
            db,
            owner.view(db),
            scope.type_parameters,
            scope.enclosing,
            name.as_str(),
        )
    {
        return found;
    }
    if let Some(ty) = expand_alias_in(db, scope, arg).or_else(|| arg.function_class()) {
        return supertype_type_arg_from_ref(db, owner, scope, &ty);
    }
    match class_named(db, scope, arg) {
        Some(tid) => {
            let tid = owner.canonicalize(db, tid);
            let nested_refs: &[TypeRef] = match arg {
                TypeRef::Named { type_args, .. } => type_args,
                _ => &[],
            };
            let nested: Arc<[SupertypeTypeArg<'db>]> = nested_refs
                .iter()
                .map(|a| supertype_type_arg_from_ref(db, owner, scope, a))
                .collect();
            // A qualifier that names no class, as a package does, writes no
            // enclosing type.
            let written_enclosing = crate::enclosing_instance_class_in(db, owner.view(db), tid)
                .and_then(|_| arg.qualifier_type_ref())
                .map(|q| resolve_supertype_type_arg(db, owner, scope, &q))
                .filter(|q| matches!(q, SupertypeTypeArg::Concrete(..)))
                .map(Arc::new);
            SupertypeTypeArg::Concrete(tid, nested, written_enclosing)
        }
        None => SupertypeTypeArg::Unresolved,
    }
}

/// The type parameter `name` of the nearest class in `enclosing` that declares
/// one, as a [`SupertypeTypeArg::EnclosingTypeParam`]. A clause naming it
/// can't mean a package type of that name, which the parameter shadows.
pub(super) fn enclosing_type_param<'db>(
    db: &'db dyn Db,
    view: crate::ClassViewKey<'db>,
    parameters: TypeParameterScope,
    enclosing: &[TypeId<'db>],
    name: &str,
) -> Option<SupertypeTypeArg<'db>> {
    parameters
        .classes(db, view, enclosing)
        .take_while(|(_, scope)| scope.includes())
        .find_map(|(owner, _)| {
            let index = crate::type_decl_in(db, view, owner)
                .type_params(db)
                .iter()
                .position(|tp| tp.name.as_str() == name)?;
            Some(
                u16::try_from(index).map_or(SupertypeTypeArg::Unresolved, |index| {
                    SupertypeTypeArg::EnclosingTypeParam { owner, index }
                }),
            )
        })
}

/// The type `ty` stands for when it names a typealias in `scope`, with
/// enclosing classes shadowing the file's aliases through the shared
/// classifier lookup and the declaration's type parameter scope.
pub fn expand_alias_in<'db>(
    db: &'db dyn Db,
    scope: TypeScope<'_, 'db>,
    ty: &TypeRef,
) -> Option<TypeRef> {
    crate::declaration_resolver::expand_alias_in_port(db, scope, ty)
}
