// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The types of Kotlin callable references that name no single member of a
//! receiver: `::f`, and `x::f` or `T::f` where `f` is overloaded.
//!
//! `::f` denotes the function `f` in scope, a local one, a top-level one or
//! a member of the enclosing class, and its type is the function's own
//! function type (Kotlin specification, "Callable references"). An
//! overloaded name waits for the function type the context expects. What
//! this module can't read, a property, a constructor or a generic function,
//! has an unknown type and never `Any`, which would fail against the
//! function type the context expects.

use smallvec::SmallVec;
use vlie_def::{Item, MemberItem};
use vlie_hir::ExprId;
use vlie_resolve::{Namespace, ResolvedName};
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use super::candidate::{Candidate, Receiver, Site};
use crate::context::InferenceContext;

/// What the name of a Kotlin reference with no receiver resolves to in the
/// scope of the reference `expr_id`.
pub(super) fn referenced_names<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    name: &str,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let scope = ctx
        .bwsm
        .scopes
        .expr_scopes
        .get(&expr_id)
        .copied()
        .unwrap_or(ctx.bwsm.scopes.root);
    vlie_resolve::resolve_name_in_body(
        ctx.db,
        ctx.fim(),
        ctx.func,
        &ctx.bwsm,
        scope,
        name,
        Namespace::Value,
        &crate::InferredSupertypes,
    )
}

/// The type of the Kotlin reference `::name` at `expr_id`, whose function is
/// recorded as its resolution, or the error type when the reference denotes
/// nothing this module types.
pub(super) fn infer_unqualified_reference<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    name: &str,
) -> InferTy<'db> {
    let unknown = InferTy::Resolved(Type::new_error(ctx.db));
    let names = referenced_names(ctx, expr_id, name);
    if let Some(ResolvedName::Local(binding)) = names.first() {
        return match ctx.binding_types.get(binding) {
            Some(InferTy::Resolved(ty)) => match ty.kind(ctx.db) {
                TypeKind::Function { params, ret, .. } => {
                    let function = Referenced {
                        params: params.to_vec(),
                        ret: *ret,
                        omissible: None,
                        suspend: None,
                    };
                    reference_type(ctx, function)
                }
                _ => unknown,
            },
            _ => unknown,
        };
    }
    let functions: Vec<Candidate<'db>> = names
        .iter()
        .filter(|name| !is_extension(ctx, name))
        .filter_map(|name| Candidate::of(ctx, name, Site::ImplicitSelf))
        .collect();
    let expected = expected_parameters(ctx);
    let Some(function) = select(ctx, functions, expected.as_deref()) else {
        return unknown;
    };
    record(ctx, expr_id, &function);
    function_type(ctx, None, &function)
}

/// The type of the Kotlin reference at `expr_id` to one of the overloads
/// `names` of a member of `receiver`, `x::f` when `bound` and `T::f`
/// otherwise: the overload the function type the context expects selects,
/// recorded as the reference's resolution. The error type when the context
/// expects none, or it selects none.
pub(super) fn infer_overloaded_reference<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Type<'db>,
    bound: bool,
    names: &[ResolvedName<'db>],
) -> InferTy<'db> {
    let unknown = InferTy::Resolved(Type::new_error(ctx.db));
    let Some(expected) = expected_parameters(ctx) else {
        return unknown;
    };
    let functions = |is_static: bool| -> Vec<Candidate<'db>> {
        names
            .iter()
            .filter(|name| {
                bound
                    || member_of(ctx, name).is_some_and(|(owner, index)| {
                        super::func::member_is_static_ref(ctx, owner, index) == is_static
                    })
            })
            .filter_map(|name| {
                Candidate::of(ctx, name, Site::Receiver(Receiver::written(receiver)))
            })
            .collect()
    };
    // An unbound reference to an instance member takes its receiver first.
    let instance = (!bound)
        .then(|| expected.split_first())
        .flatten()
        .and_then(|(_, rest)| select(ctx, functions(false), Some(rest)));
    let (function, receiver) = match instance {
        Some(function) => (function, Some(receiver)),
        None => match select(ctx, functions(true), Some(&expected)) {
            Some(function) => (function, None),
            None => return unknown,
        },
    };
    record(ctx, expr_id, &function);
    function_type(ctx, receiver, &function)
}

/// Record `function` as what the reference `expr_id` resolves to.
fn record<'db>(ctx: &mut InferenceContext<'db>, expr_id: ExprId<'db>, function: &Candidate<'db>) {
    if let Some(member) = member_of(ctx, &function.name) {
        ctx.in_progress
            .method_ref_resolutions
            .insert(expr_id, Some(member));
    }
}

/// The function type of a reference to `function`, which takes `receiver`
/// first when it is given; the error type for a generic or variable-arity
/// function, whose reference is typed from its context alone.
fn function_type<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Option<Type<'db>>,
    function: &Candidate<'db>,
) -> InferTy<'db> {
    if function.is_generic() || function.varargs {
        return InferTy::Resolved(Type::new_error(ctx.db));
    }
    let function = Referenced {
        params: receiver.iter().chain(&function.params).copied().collect(),
        ret: function.result.read(ctx),
        omissible: omissible(ctx, &function.name),
        suspend: is_suspend(ctx, &function.name),
    };
    reference_type(ctx, function)
}

/// Whether the function `name` is a `suspend` one; `None` when neither its
/// source nor Kotlin metadata says.
pub(super) fn is_suspend<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<bool> {
    if let Some((_, function)) = super::extension::source_function(ctx, name) {
        return Some(function.modifiers.contains(vlie_def::Modifiers::SUSPEND));
    }
    let (owner, index) = member_of(ctx, name)?;
    let decl = ctx.type_decl(owner);
    decl.kotlin_member(index)?.function()?;
    let member = decl.member(ctx.db, index)?;
    Some(member.modifiers.contains(vlie_def::Modifiers::SUSPEND))
}

/// The function a reference denotes, as its function type reads it.
pub(super) struct Referenced<'db> {
    /// Its parameter types, a receiver the reference leaves unbound first.
    pub(super) params: Vec<Type<'db>>,
    pub(super) ret: Type<'db>,
    /// See [`omissible`].
    pub(super) omissible: Option<usize>,
    /// See [`is_suspend`].
    pub(super) suspend: Option<bool>,
}

/// How many of the last parameters of the Kotlin source function `name` have
/// a default value, which an adapted reference leaves out; `None` when the
/// declaration can't be read.
pub(super) fn omissible<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<usize> {
    let params = super::overload::kt_candidate_params(ctx, name)?;
    Some(params.iter().rev().take_while(|p| p.has_default).count())
}

/// The type of a Kotlin reference to `function`, adapted to the function type
/// the context expects: one that takes fewer parameters leaves out up to
/// `omissible` of the last ones, one that returns `Unit` drops the result, a
/// `suspend` one takes a function that isn't, and one with a receiver takes
/// the first parameter as it. The error type when a parameter may have to be
/// left out and `omissible` is unknown. A function type's parts are Kotlin
/// classes: a literal's or a Java member's JVM primitive stands for the class
/// Kotlin reads it as.
pub(super) fn reference_type<'db>(
    ctx: &InferenceContext<'db>,
    function: Referenced<'db>,
) -> InferTy<'db> {
    let Referenced {
        mut params,
        mut ret,
        omissible,
        suspend,
    } = function;
    let mut suspend = suspend.unwrap_or(false);
    let mut takes_receiver = false;
    if let Some(expected) = expected_function(ctx) {
        suspend |= expected.suspend;
        takes_receiver = expected.takes_receiver;
        let (expected, expected_ret) = (expected.params, expected.ret);
        let extra = params.len().saturating_sub(expected.len());
        match omissible {
            None if extra > 0 => return InferTy::Resolved(Type::new_error(ctx.db)),
            Some(omissible) if extra <= omissible => params.truncate(expected.len()),
            _ => {}
        }
        let drops_result = match expected_ret.kind(ctx.db) {
            TypeKind::Unit => true,
            TypeKind::Applied { base, .. } => {
                vlie_def::kotlin_builtin_type_id(ctx.db, "Unit") == Some(*base)
            }
            _ => false,
        };
        if drops_result {
            ret = expected_ret;
        }
    }
    let class = |ty| crate::kotlin_view::kotlin_class_of_primitive(ctx.db, ty).unwrap_or(ty);
    let mut params = params.into_iter().map(class);
    let receiver = takes_receiver.then(|| params.next()).flatten();
    InferTy::Resolved(Type::new(
        ctx.db,
        TypeKind::Function {
            receiver,
            params: params.collect(),
            ret: class(ret),
            suspend,
        },
        Nullability::NotNull,
    ))
}

/// The one function of `functions`, or, of several, the most specific that
/// accepts the `expected` parameter types: its own parameters fit every
/// other's (Kotlin specification, "Choosing the most specific candidate").
/// One that has to leave out parameters is taken only when no other accepts
/// them.
/// Of an override and the function it overrides, the first listed.
fn select<'db>(
    ctx: &InferenceContext<'db>,
    mut functions: Vec<Candidate<'db>>,
    expected: Option<&[Type<'db>]>,
) -> Option<Candidate<'db>> {
    if functions.len() > 1 {
        let expected = expected?;
        let whole = functions.iter().any(|f| takes(ctx, f, expected));
        functions.retain(|function| {
            if whole {
                return takes(ctx, function, expected);
            }
            let extra = function.params.len().saturating_sub(expected.len());
            omissible(ctx, &function.name).is_some_and(|count| extra <= count)
                && accepts(ctx, function, expected)
        });
    }
    let selected = functions.iter().position(|function| {
        functions
            .iter()
            .all(|other| takes(ctx, other, &function.params))
    });
    if functions.len() == 1 {
        return functions.pop();
    }
    Some(functions.swap_remove(selected?))
}

/// The parameter types of the function type the context expects, its
/// receiver first; `None` when it expects no function type.
fn expected_parameters<'db>(ctx: &InferenceContext<'db>) -> Option<Vec<Type<'db>>> {
    expected_function(ctx).map(|function| function.params)
}

/// A function type the context expects.
struct ExpectedFunction<'db> {
    /// Its parameter types, its receiver first.
    params: Vec<Type<'db>>,
    ret: Type<'db>,
    takes_receiver: bool,
    suspend: bool,
}

/// The function type the context expects.
fn expected_function<'db>(ctx: &InferenceContext<'db>) -> Option<ExpectedFunction<'db>> {
    let InferTy::Resolved(expected) = ctx.current_expected()? else {
        return None;
    };
    let TypeKind::Function {
        receiver,
        params,
        ret,
        suspend,
    } = expected.kind(ctx.db)
    else {
        return None;
    };
    Some(ExpectedFunction {
        params: receiver.iter().chain(params.iter()).copied().collect(),
        ret: *ret,
        takes_receiver: receiver.is_some(),
        suspend: *suspend,
    })
}

/// Whether `function` has exactly as many parameters as `expected` has
/// types, and accepts a value of each.
fn takes<'db>(
    ctx: &InferenceContext<'db>,
    function: &Candidate<'db>,
    expected: &[Type<'db>],
) -> bool {
    function.params.len() == expected.len() && accepts(ctx, function, expected)
}

/// Whether the first parameters of `function` accept a value of each of the
/// `expected` types.
fn accepts<'db>(
    ctx: &InferenceContext<'db>,
    function: &Candidate<'db>,
    expected: &[Type<'db>],
) -> bool {
    let mut checker = crate::subtype_checker::SubtypeChecker::new(ctx.db, ctx.view);
    !function.varargs
        && function.params.len() >= expected.len()
        && expected
            .iter()
            .zip(&function.params)
            .all(|(&given, &param)| checker.is_subtype(given, param))
}

/// The class and member index a call of `function` records: a top-level
/// function is a member of its file's facade class.
fn member_of<'db>(
    ctx: &InferenceContext<'db>,
    function: &ResolvedName<'db>,
) -> Option<(TypeId<'db>, u32)> {
    match *function {
        ResolvedName::Member {
            owner,
            member_index,
        } => Some((owner, member_index)),
        ResolvedName::TopLevelFn { file, item_index } => {
            let facade = vlie_def::source_facade(ctx.db, ctx.db.lookup_file(file)?)?;
            Some((facade, item_index))
        }
        _ => None,
    }
}

/// Whether `name` is an extension function or property, which is reached only
/// through its receiver, `String::f` or `x.p`, and never by its simple name.
pub(super) fn is_extension<'db>(ctx: &InferenceContext<'db>, name: &ResolvedName<'db>) -> bool {
    let Some((owner, index)) = member_of(ctx, name) else {
        return matches!(name, ResolvedName::Extension { .. });
    };
    let decl = ctx.type_decl(owner);
    let DeclOrigin::Source(file) = owner.origin(ctx.db) else {
        return decl.kotlin_receiver_type(index).is_some();
    };
    let Some(file) = ctx.db.lookup_file(file) else {
        return false;
    };
    let tree = ctx.declarations(file);
    let receiver = if decl.is_kotlin_file_facade(ctx.db) {
        match tree.items.get(index as usize) {
            Some(Item::Function(function)) => function.receiver_type.as_ref(),
            Some(Item::Property(property)) => property.receiver_type.as_ref(),
            _ => None,
        }
    } else {
        match vlie_def::class_item_for_fqn(tree, &owner.fqn(ctx.db))
            .and_then(|class| class.members.get(index as usize))
        {
            Some(MemberItem::Method(function)) => function.receiver_type.as_ref(),
            Some(MemberItem::Property(property)) => property.receiver_type.as_ref(),
            _ => None,
        }
    };
    receiver.is_some()
}
