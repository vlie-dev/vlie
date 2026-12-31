// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source-backed supertype type-argument resolution, bound extraction, and
//! declaration-scope typealias expansion.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_salsa::{Db, TypeId};

use crate::declaration_resolver::{TypeParameterScope, TypeScope, class_named};
use crate::item_tree::{Nullability, TypeRef, WildcardBound};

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

/// Collect sibling-type-parameter bound indices for the parameter at `index`,
/// fast-returning empty when it has no declared bounds and indexing parameter
/// names once when both the parameter list and bound count are large.
pub(super) fn source_type_param_bound_vars(
    type_params: &[crate::TypeParam],
    index: usize,
) -> Arc<[u16]> {
    let Some(tp) = type_params.get(index) else {
        return Arc::from([]);
    };
    if tp.bounds.is_empty() {
        return Arc::from([]);
    }
    let mut out: Vec<u16> = Vec::new();
    let multiple_candidates = tp.bounds.len() > 1
        || tp
            .bounds
            .iter()
            .any(|b| matches!(b.unannotated(), TypeRef::Intersection(_)));
    if multiple_candidates && type_params.len() > 8 {
        let mut by_name: FxHashMap<&str, u16> =
            FxHashMap::with_capacity_and_hasher(type_params.len(), Default::default());
        for (i, p) in type_params.iter().enumerate() {
            if let Ok(idx) = u16::try_from(i) {
                by_name.entry(p.name.as_str()).or_insert(idx);
            }
        }
        for type_ref in tp.bounds.iter() {
            push_bound_var_indices_indexed(type_ref, &by_name, &mut out);
        }
    } else {
        for type_ref in tp.bounds.iter() {
            push_bound_var_indices(type_ref, type_params, &mut out);
        }
    }
    Arc::from(out)
}

/// Collect the sibling-type-parameter indices a bound `TypeRef` names, flattening
/// intersections. A bound is a sibling reference when it is an unqualified
/// `Named` whose simple name matches one of `type_params`; its index in
/// `type_params` is pushed.
pub(super) fn push_bound_var_indices(
    type_ref: &TypeRef,
    type_params: &[crate::TypeParam],
    out: &mut Vec<u16>,
) {
    match type_ref.unannotated() {
        TypeRef::Intersection(parts) => {
            if type_params.len() > 8 {
                let mut by_name: FxHashMap<&str, u16> =
                    FxHashMap::with_capacity_and_hasher(type_params.len(), Default::default());
                for (i, p) in type_params.iter().enumerate() {
                    if let Ok(idx) = u16::try_from(i) {
                        by_name.entry(p.name.as_str()).or_insert(idx);
                    }
                }
                for part in parts.iter() {
                    push_bound_var_indices_indexed(part, &by_name, out);
                }
                return;
            }
            for part in parts.iter() {
                push_bound_var_indices(part, type_params, out);
            }
        }
        TypeRef::Named {
            qualifier, name, ..
        } if qualifier.is_empty() => {
            if let Some(i) = type_params.iter().position(|p| p.name == *name)
                && let Ok(index) = u16::try_from(i)
            {
                out.push(index);
            }
        }
        _ => {}
    }
}

fn push_bound_var_indices_indexed(
    type_ref: &TypeRef,
    by_name: &FxHashMap<&str, u16>,
    out: &mut Vec<u16>,
) {
    match type_ref.unannotated() {
        TypeRef::Intersection(parts) => {
            for part in parts.iter() {
                push_bound_var_indices_indexed(part, by_name, out);
            }
        }
        TypeRef::Named {
            qualifier, name, ..
        } if qualifier.is_empty() => {
            if let Some(&index) = by_name.get(name.as_str()) {
                out.push(index);
            }
        }
        _ => {}
    }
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
        .is_some_and(|file| file.language(db) != vlie_common::Language::Java);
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
pub(crate) fn expand_alias_in<'db>(
    db: &'db dyn Db,
    scope: TypeScope<'_, 'db>,
    ty: &TypeRef,
) -> Option<TypeRef> {
    let alias = crate::type_alias_in_declaration_scope(db, scope, ty)?;
    crate::expand_type_alias_loc(db, scope.file, alias, ty)
}
