// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin extension functions as what a call on a value means.
//!
//! An extension is found by its name in scope, from the innermost scope
//! outward, and is a candidate of a call only when its declared receiver
//! accepts the value (Kotlin specification, "Call with an explicit
//! receiver"). A nearer extension of another type doesn't hide a farther
//! one that takes the value.

use smallvec::SmallVec;
use vlie_common::FileId;
use vlie_def::{FunctionItem, Item, MemberItem, TypeRef};
use vlie_hir::{ExprId, ScopeIdx};
use vlie_resolve::{AcceptedName, ResolvedName};
use vlie_salsa::DeclOrigin;
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use super::call::ReceiverCall;
use super::candidate::{Candidate, OwnTypeParams, Site};
use super::overload::{Applicability, CallSelection};
use crate::context::InferenceContext;
use crate::subtype_checker::SubtypeChecker;

/// The function a source file declares as `name`, with that file.
pub(super) fn source_function<'a, 'db>(
    ctx: &'a InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<(FileId, &'a FunctionItem)> {
    match *name {
        ResolvedName::TopLevelFn { file, item_index } => {
            let tree = ctx.declarations(ctx.db.lookup_file(file)?);
            match tree.items.get(item_index as usize)? {
                Item::Function(function) => Some((file, function)),
                _ => None,
            }
        }
        ResolvedName::Member {
            owner,
            member_index,
        } => {
            let DeclOrigin::Source(file) = owner.origin(ctx.db) else {
                return None;
            };
            let tree = ctx.declarations(ctx.db.lookup_file(file)?);
            let class = vlie_def::class_item_for_fqn(tree, &owner.fqn(ctx.db))?;
            match class.members.get(member_index as usize)? {
                MemberItem::Method(function) => Some((file, function)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The receiver type the source extension `name` declares, its own type
/// parameters owned by `type_params` when it is given and unknown otherwise.
pub(super) fn declared_receiver<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
    type_params: Option<&OwnTypeParams<'db>>,
) -> Option<Type<'db>> {
    let (file, function) = source_function(ctx, name)?;
    let receiver = function.receiver_type.as_ref()?;
    let imports = vlie_resolve::file_import_map(ctx.db, ctx.db.lookup_file(file)?);
    Some(match type_params {
        Some(own) => {
            let names: Vec<(&str, u16)> = own
                .names
                .iter()
                .enumerate()
                .map(|(i, name)| (name.as_str(), i as u16))
                .collect();
            crate::context::resolve_type_ref_with_type_params(
                ctx.db, &imports, receiver, &names, own.owner, None,
            )
        }
        None => crate::context::resolve_type_ref_impl(ctx.db, &imports, receiver),
    })
}

/// The class the extension `name`, from source or a class file, declares as
/// its receiver; `None` for one that names no class.
pub(super) fn receiver_class<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<Type<'db>> {
    let library = match *name {
        ResolvedName::Member {
            owner,
            member_index,
        } => ctx.type_decl(owner).kotlin_receiver_type(member_index),
        _ => None,
    };
    let class = match library {
        Some(written) => vlie_resolve::resolve_type_ref_to_id(ctx.db, ctx.fim(), &written)?,
        None => match declared_receiver(ctx, name, None)?.kind(ctx.db) {
            TypeKind::Applied { base, .. } => *base,
            _ => return None,
        },
    };
    Some(crate::supertypes::erased_class_type(
        ctx.db,
        ctx.view,
        class,
        Nullability::Unknown,
    ))
}

/// The extension of `extensions` with the most specific receiver, `None`
/// when no receiver is a subtype of every other.
pub(super) fn most_specific_receiver<'a, 'db>(
    ctx: &InferenceContext<'db>,
    extensions: &'a [ResolvedName<'db>],
) -> Option<&'a ResolvedName<'db>> {
    if let [only] = extensions {
        return Some(only);
    }
    let classes: Vec<Option<Type<'db>>> = extensions
        .iter()
        .map(|name| receiver_class(ctx, name))
        .collect();
    let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
    let best = classes.iter().position(|class| {
        class.is_some_and(|class| {
            classes
                .iter()
                .all(|other| other.is_none_or(|other| checker.is_subtype(class, other)))
        })
    })?;
    extensions.get(best)
}

/// The scope the expression `expr_id` is in.
pub(super) fn scope_of<'db>(ctx: &InferenceContext<'db>, expr_id: ExprId<'db>) -> ScopeIdx<'db> {
    ctx.bwsm
        .scopes
        .expr_scopes
        .get(&expr_id)
        .copied()
        .unwrap_or(ctx.bwsm.scopes.root)
}

/// Whether the written type `receiver` is the type parameter `name` alone.
pub(super) fn is_type_parameter(receiver: &TypeRef, name: &vlie_def::Name) -> bool {
    matches!(receiver, TypeRef::Named { qualifier, name: written, .. }
        if qualifier.is_empty() && written == name)
}

/// Whether the extension `name` may take a value of type `value` as its
/// receiver, compared by class, type arguments and nullability left out. A
/// receiver that names no class, such as a type parameter, takes a value its
/// bounds take. What can't be read is never ruled out.
pub(super) fn may_extend<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
    value: Type<'db>,
) -> bool {
    let value = crate::kotlin_view::kotlin_class_of_primitive(ctx.db, value).unwrap_or(value);
    if !matches!(value.kind(ctx.db), TypeKind::Applied { .. }) {
        return true;
    }
    if let ResolvedName::Local(binding) = name {
        // A value of unknown type may have a function type with a receiver.
        return match ctx.binding_types.get(binding) {
            Some(InferTy::Resolved(ty)) => match ty.kind(ctx.db) {
                TypeKind::Function { receiver, .. } => {
                    receiver.is_some_and(|receiver| receiver_accepts(ctx, receiver, value))
                }
                kind => matches!(kind, TypeKind::Error),
            },
            _ => true,
        };
    }
    let Some((file, function)) = source_function(ctx, name) else {
        let mut library = smallvec::smallvec![name.clone()];
        super::call::filter_library_receivers(ctx, &mut library, Some(value));
        return !library.is_empty();
    };
    let Some(receiver) = &function.receiver_type else {
        return false;
    };
    let Some(file) = ctx.db.lookup_file(file) else {
        return true;
    };
    let imports = vlie_resolve::file_import_map(ctx.db, file);
    let accepts = |written: &TypeRef| {
        class_accepts(
            ctx,
            crate::context::resolve_type_ref_impl(ctx.db, &imports, written),
            value,
        )
    };
    let own = function
        .type_params
        .iter()
        .find(|param| is_type_parameter(receiver, &param.name));
    match own {
        Some(param) => param.bounds.iter().all(accepts),
        None => accepts(receiver),
    }
}

/// Whether a function type's `receiver` takes a value of type `value`,
/// compared by class as [`may_extend`] does.
pub(super) fn receiver_accepts<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    value: Type<'db>,
) -> bool {
    let boxed = |ty| crate::kotlin_view::kotlin_class_of_primitive(ctx.db, ty).unwrap_or(ty);
    let value = boxed(value);
    !matches!(value.kind(ctx.db), TypeKind::Applied { .. })
        || class_accepts(ctx, boxed(receiver), value)
}

/// Whether a value of type `value` is one of the class `receiver` names,
/// at any type arguments and nullability; true for a receiver that names no
/// class.
fn class_accepts<'db>(ctx: &InferenceContext<'db>, receiver: Type<'db>, value: Type<'db>) -> bool {
    let TypeKind::Applied { base, .. } = receiver.kind(ctx.db) else {
        return true;
    };
    let class = Type::new(
        ctx.db,
        TypeKind::Applied {
            base: *base,
            args: Box::new([]),
            outer: None,
        },
        Nullability::Nullable,
    );
    SubtypeChecker::new(ctx.db, ctx.view).is_subtype(value, class)
}

/// The extensions named `name` visible at `scope` that `accepts` takes,
/// those of the nearest scope that has one.
pub(super) fn extensions_in_scope<'db>(
    ctx: &InferenceContext<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
    accepts: &dyn Fn(&ResolvedName<'db>) -> bool,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let accepts = |candidate: &ResolvedName<'db>| match candidate {
        // A local value named as the extension is one only when it has a
        // function type with a receiver.
        ResolvedName::Local(binding) => {
            !matches!(
                ctx.binding_types.get(binding),
                Some(InferTy::Resolved(ty)) if !matches!(
                    ty.kind(ctx.db),
                    TypeKind::Error | TypeKind::Function { receiver: Some(_), .. }
                )
            ) && accepts(candidate)
        }
        candidate => accepts(candidate),
    };
    vlie_resolve::resolve_extension_in_body(
        ctx.db,
        ctx.fim(),
        ctx.func,
        &ctx.bwsm,
        scope,
        AcceptedName {
            name,
            accepts: &accepts,
        },
        &crate::InferredSupertypes,
    )
}

/// The extension `name` as a candidate of a call on a value, its receiver
/// left out of its parameters: a file's facade class lists it first, as the
/// method Java calls takes it.
pub(super) fn candidate<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<Candidate<'db>> {
    let mut candidate = Candidate::of(ctx, name, Site::Declared)?;
    let (ResolvedName::Member {
        owner,
        member_index,
    }
    | ResolvedName::Extension {
        receiver: owner,
        member_index,
    }) = *name
    else {
        return Some(candidate);
    };
    let decl = ctx.type_decl(owner);
    if !decl.is_kotlin_file_facade(ctx.db) {
        return Some(candidate);
    }
    // A class file without Kotlin metadata doesn't say which parameters are
    // the source's own.
    let declared = match decl.kotlin_member(member_index).and_then(|m| m.function()) {
        Some(function) => function.value_parameters.len(),
        None => candidate.params.len().saturating_sub(1),
    };
    if candidate.params.len() > declared {
        candidate.params.remove(0);
    }
    Some(candidate)
}

/// The type of the Kotlin call `call` on a value of type `receiver` as a
/// call of an extension in scope, which the call is resolved to. `None` when
/// no extension of the name takes the value and the arguments.
pub(super) fn type_extension_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
) -> Option<InferTy<'db>> {
    let candidates = extensions_in_scope(
        ctx,
        scope_of(ctx, call.expr_id),
        call.method_name,
        &|candidate| may_extend(ctx, candidate, receiver),
    );
    if let [name @ ResolvedName::Local(binding)] = &candidates[..] {
        let result =
            super::call::local_extension_result(ctx, *binding, call.expr_id, call.arg_tys)?;
        super::call::record_call_resolution(ctx, call.expr_id, name);
        return Some(InferTy::Resolved(result));
    }
    let type_args = super::overload::explicit_type_arg_types(
        ctx,
        call.type_args,
        ctx.expr_position(call.expr_id),
    );
    let lists = candidates
        .iter()
        .filter_map(|name| candidate(ctx, name))
        .collect();
    let selection = CallSelection::of_candidates(ctx, lists, call.arg_tys, call.args, &type_args);
    let function = selection.applicable_candidate()?.name.clone();
    super::call::record_call_resolution(ctx, call.expr_id, &function);
    Some(super::call::infer_call_result(
        ctx,
        call.expr_id,
        None,
        &Some(InferTy::Resolved(receiver)),
        Some(receiver),
        &function,
        call.arg_tys,
        call.args,
        call.type_args,
        Applicability::Applies,
    ))
}
