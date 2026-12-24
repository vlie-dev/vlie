// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin extension functions as what a call on a value means.
//!
//! [`super::call::extensions_in_scope`] finds an extension by its name, from
//! the innermost scope outward, among those whose declared receiver accepts
//! the value (Kotlin specification, "Call with an explicit receiver"). The
//! calls an operator, a delegate and a value's `invoke` stand for select one
//! of them here.

use vlie_common::FileId;
use vlie_def::{FunctionItem, Item, KotlinValueParam, MemberItem};
use vlie_hir::{Expr, ExprId, FunctionLoc};
use vlie_resolve::ResolvedName;
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use super::call::ReceiverCall;
use super::candidate::{Candidate, Site};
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
        None => {
            let (file, function) = source_function(ctx, name)?;
            let receiver = function.receiver_type.as_ref()?;
            let imports = vlie_resolve::file_import_map(ctx.db, ctx.db.lookup_file(file)?);
            vlie_resolve::resolve_type_ref_to_id(ctx.db, &imports, receiver)?
        }
    };
    Some(crate::supertypes::erased_class_type(
        ctx.db,
        ctx.view,
        class,
        Nullability::Unknown,
    ))
}

/// Whether a function type's `receiver` takes a value of type `value`,
/// compared by class, type arguments and nullability left out. What can't be
/// read is never ruled out.
pub(super) fn receiver_accepts<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    value: Type<'db>,
) -> bool {
    let (TypeKind::Applied { .. }, TypeKind::Applied { base, .. }) =
        (value.kind(ctx.db), receiver.kind(ctx.db))
    else {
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

/// The source-level value parameters of a Kotlin extension read from a class file.
pub(super) fn library_value_parameters<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<Vec<KotlinValueParam>> {
    let (ResolvedName::Member {
        owner,
        member_index,
    }
    | ResolvedName::Extension {
        receiver: owner,
        member_index,
    }) = *name
    else {
        return None;
    };
    let declaration = ctx.type_decl(owner);
    let (has_receiver, _) = declaration.member_kotlin_param_shape(ctx.db, member_index)?;
    if !has_receiver {
        return None;
    }
    declaration.member_kotlin_value_params(ctx.db, member_index)
}

/// The function that the Kotlin call `call` on a value of type `receiver`
/// means, as an extension in scope, with the call's type. `None` when no
/// extension of the name takes the value and the arguments.
pub(super) fn type_extension_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
) -> Option<(ResolvedName<'db>, InferTy<'db>)> {
    let names = super::call::extensions_in_scope(ctx, call.expr_id, call.method_name, receiver);
    if let [name @ ResolvedName::Local(binding)] = &names[..] {
        let result =
            super::call::local_extension_result(ctx, *binding, call.expr_id, call.arg_tys)?;
        return Some((name.clone(), InferTy::Resolved(result)));
    }
    let type_args = super::overload::explicit_type_arg_types(
        ctx,
        call.type_args,
        ctx.expr_position(call.expr_id),
    );
    let candidates = names
        .iter()
        .filter_map(|name| {
            let mut candidate = candidate(ctx, name)?;
            super::kotlin_call::apply_argument_mapping(
                ctx,
                &mut candidate,
                call.expr_id,
                call.args,
            );
            Some(candidate)
        })
        .collect();
    let selection =
        CallSelection::of_candidates(ctx, candidates, call.arg_tys, call.args, &type_args);
    let function = selection.applicable_candidate()?.name.clone();
    let result = super::call::infer_call_result(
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
    );
    Some((function, result))
}

/// An extension a call through a receiver can select, with what the receiver
/// says about its type parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionOverload<'db> {
    /// The facade or class that declares it.
    pub owner: TypeId<'db>,
    /// Its index among `owner`'s members.
    pub member_index: u32,
    /// The argument the receiver decides for each of its type parameters.
    pub receiver_type_args: Box<[Option<Type<'db>>]>,
}

/// The extensions named `name` that the Kotlin call `expr` of the body of
/// `func` can select through a receiver of type `receiver`, as inference
/// finds them: those in scope whose declared receiver, bounds included, the
/// receiver satisfies, whatever the call's arguments.
pub fn extension_overloads<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
) -> Vec<ExtensionOverload<'db>> {
    let Some(file) = db.lookup_file(func.file(db)) else {
        return Vec::new();
    };
    let body = vlie_hir::function_body(db, func);
    let safe = body
        .body
        .exprs
        .iter()
        .any(|(_, e)| matches!(e, Expr::SafeCall { call, .. } if *call == expr));
    let receiver = if safe {
        Type::new(db, receiver.kind(db).clone(), Nullability::NotNull)
    } else {
        receiver
    };
    let ctx = InferenceContext::new(db, func, body, vlie_resolve::file_import_map(db, file));
    super::call::extensions_in_scope(&ctx, expr, name, receiver)
        .iter()
        .filter_map(|found| overload(&ctx, found, receiver))
        .collect()
}

/// `found` as an overload of a call on `receiver`, `None` when the receiver
/// doesn't satisfy it.
fn overload<'db>(
    ctx: &InferenceContext<'db>,
    found: &ResolvedName<'db>,
    receiver: Type<'db>,
) -> Option<ExtensionOverload<'db>> {
    let db = ctx.db;
    let (owner, member_index) = match *found {
        ResolvedName::TopLevelFn { file, item_index } => (
            vlie_def::source_facade(db, db.lookup_file(file)?)?,
            item_index,
        ),
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => (owner, member_index),
        _ => return None,
    };
    let candidate = candidate(ctx, found)?;
    let (declared, declaring) = super::call::declared_extension_receiver(ctx, found)?;
    let imports = declaring.as_deref().unwrap_or(ctx.fim());
    let receiver_type_args = match candidate.type_params.as_ref() {
        None => {
            let formal = crate::context::resolve_type_ref_impl(db, imports, &declared);
            let fits = formal.has_error(db)
                || SubtypeChecker::new(db, ctx.view).is_subtype(receiver, formal);
            fits.then(Box::default)?
        }
        Some(own) => {
            let names: Vec<(&str, u16)> = own
                .names
                .iter()
                .enumerate()
                .map(|(i, name)| (name.as_str(), i as u16))
                .collect();
            let formal = crate::context::resolve_type_ref_with_type_params(
                db, imports, &declared, &names, own.owner, None,
            );
            let solution = super::solve::solve(
                ctx,
                &super::solve::Problem {
                    owner: own.owner,
                    declared_bounds: own.bounds.clone(),
                    pairs: vec![(formal, receiver)],
                    return_target: None,
                    lower: Vec::new(),
                    exact: Vec::new(),
                    mode: crate::infer::CompletionMode::Applicability,
                    exceptions: Default::default(),
                },
            );
            if solution.inconsistent {
                return None;
            }
            solution
                .types
                .into_iter()
                .zip(solution.informed)
                .map(|(ty, informed)| ty.filter(|_| informed))
                .collect()
        }
    };
    Some(ExtensionOverload {
        owner,
        member_index,
        receiver_type_args,
    })
}
