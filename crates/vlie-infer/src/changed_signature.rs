// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inference of a body as if methods had other signatures than those their
//! declarations write, for a refactoring that has to know what its change
//! does to the code before it makes it.
//!
//! The body keeps its source and its parameters' positions. What changes is
//! the types that a method's own body and its callers read.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_def::ClassViewKey;
use vlie_hir::{ExprId, FunctionLoc, InferenceResult, MemberId, function_body};
use vlie_salsa::{Db, DeclOrigin};
use vlie_types::{Nullability, Type};

use crate::context::{InferenceContext, LexicalEnvironment};
use crate::{InferenceStage, refinements, walk};

/// The types a method has in place of its declared ones.
#[derive(Clone, Debug, Default)]
pub struct ChangedMethod<'db> {
    /// The new type at each declared parameter's position, the array for a
    /// variable-arity one; `None` keeps the declared type.
    pub parameters: Vec<Option<Type<'db>>>,
    /// Whether the last parameter is of variable arity; `None` keeps what the
    /// declaration says.
    pub variadic: Option<bool>,
    /// The new result type, `Unit` for `void`; `None` keeps the declared one.
    pub result: Option<Type<'db>>,
}

/// An overload that the change adds: a method under its new name, or with
/// parameters that its callers don't have yet.
#[derive(Clone, Debug)]
pub struct NewOverload<'db> {
    /// The declaration that gets the signature.
    pub member: MemberId<'db>,
    /// The name it is called by; `None` for a constructor.
    pub name: Option<SmolStr>,
    /// The name that it had, where each import and use of that one gets the
    /// new name.
    pub renamed_from: Option<SmolStr>,
    /// Its parameter types in order, the array for a variable-arity one.
    pub parameters: Vec<Type<'db>>,
    /// Whether the last parameter is of variable arity.
    pub variadic: bool,
    /// Whether another class than the declaring one can call it.
    pub inherited: bool,
    /// Whether the change also widens or narrows who can call it, so that
    /// the declared access says nothing.
    pub access_changes: bool,
}

/// A call that a change rewrites, beside the methods it could mean instead.
#[derive(Clone, Debug)]
pub struct ChangedCall<'db> {
    /// The call as it is written.
    pub call: ExprId<'db>,
    /// The methods of the new name that may take it. Those that an import
    /// brings need not be among them.
    pub rivals: Vec<MemberId<'db>>,
    /// The arguments that it gets.
    pub arguments: Vec<ChangedArgument<'db>>,
}

/// An argument of a [`ChangedCall`].
#[derive(Copy, Clone, Debug)]
pub enum ChangedArgument<'db> {
    /// The one that the written call has at this position.
    Written(usize),
    /// A new one of this type.
    Added(Type<'db>),
}

/// The signatures that inference reads in place of the declared ones.
#[derive(Clone, Debug, Default)]
pub struct ChangedSignatures<'db> {
    /// What a caller of each method reads.
    pub methods: FxHashMap<MemberId<'db>, ChangedMethod<'db>>,
    /// What each method's own body reads.
    pub bodies: FxHashMap<FunctionLoc<'db>, ChangedMethod<'db>>,
    /// The overloads that callers may now mean.
    pub overloads: Vec<NewOverload<'db>>,
    /// The methods whose calls follow the change, so that no call of one
    /// counts as lost to an overload.
    pub followed: FxHashSet<MemberId<'db>>,
}

impl<'db> ChangedSignatures<'db> {
    /// `ty`, a type the refactoring gives a declaration, as a body of `ctx`
    /// reads it, `kotlin` saying that a Kotlin declaration writes it.
    fn read(ctx: &InferenceContext<'db>, ty: Type<'db>, kotlin: bool) -> Type<'db> {
        let read = crate::platform_reading::canonicalize_type_in_view(ctx.db, ctx.view, ty);
        // Kotlin writes no type of unknown nullability.
        if kotlin && read.nullability(ctx.db) == Nullability::Unknown {
            read.with_top_nullability(ctx.db, Nullability::NotNull)
        } else {
            read
        }
    }

    /// The parameter types of the body `ctx` infers, `declared` where the
    /// change says nothing.
    pub(crate) fn body_parameter(
        ctx: &InferenceContext<'db>,
        position: usize,
        declared: Type<'db>,
    ) -> Type<'db> {
        let Some(changed) = Self::of_body(ctx) else {
            return declared;
        };
        match changed.parameters.get(position).copied().flatten() {
            Some(ty) => Self::read(ctx, ty, ctx.fim().language.is_kotlin()),
            None => declared,
        }
    }

    /// The new result type of the body `ctx` infers.
    pub(crate) fn body_result(ctx: &InferenceContext<'db>) -> Option<Type<'db>> {
        let result = Self::of_body(ctx)?.result?;
        Some(Self::read(ctx, result, ctx.fim().language.is_kotlin()))
    }

    fn of_body<'a>(ctx: &'a InferenceContext<'db>) -> Option<&'a ChangedMethod<'db>> {
        ctx.changed_signatures
            .as_ref()?
            .bodies
            .get(&ctx.func.declared(ctx.db))
    }

    /// What a caller reads of `member` in place of its declaration.
    pub(crate) fn of_method<'a>(
        ctx: &'a InferenceContext<'db>,
        member: MemberId<'db>,
    ) -> Option<&'a ChangedMethod<'db>> {
        ctx.changed_signatures.as_ref()?.methods.get(&member)
    }

    /// `ty`, a type the change gives `member`, as the calling body reads it.
    pub(crate) fn seen_by_caller(
        ctx: &InferenceContext<'db>,
        member: MemberId<'db>,
        ty: Type<'db>,
    ) -> Type<'db> {
        let kotlin = vlie_def::declaring_language(ctx.db, ctx.view, member.owner)
            .is_some_and(vlie_common::Language::is_kotlin);
        Self::read(ctx, ty, kotlin)
    }
}

/// A body inferred with changed signatures.
#[derive(Clone)]
pub struct BodyWithChanges<'db> {
    /// Its types, resolutions and diagnostics.
    pub result: Arc<InferenceResult<'db>>,
    /// The calls and method references that would no longer mean the method
    /// they mean, because a new overload takes them, makes them ambiguous or
    /// hides it.
    pub lost: Arc<[ExprId<'db>]>,
    /// The Kotlin calls that several methods take as far as inference knows,
    /// as with a reference to one of several methods for an argument.
    pub undecided: FxHashSet<ExprId<'db>>,
    /// The type that the body gives its Kotlin function or property, which
    /// writes none.
    pub declares: Option<Type<'db>>,
    environment: LexicalEnvironment<'db>,
}

/// The body of `func` with the types and resolutions that `changes` leaves,
/// where `known` keeps each body inferred with the same `changes`. The bodies
/// around a local or anonymous class's member are inferred so first, because
/// it captures their locals.
pub fn inference_with_changes<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    changes: &Arc<ChangedSignatures<'db>>,
    known: &mut FxHashMap<FunctionLoc<'db>, BodyWithChanges<'db>>,
) -> Option<BodyWithChanges<'db>> {
    let mut chain = vec![func];
    let mut inner = func;
    while let Some(site) = vlie_resolve::capture_site(db, inner) {
        inner = site.owner;
        chain.push(inner);
    }
    while let Some(body) = chain.pop() {
        if known.contains_key(&body) {
            continue;
        }
        db.unwind_if_revision_cancelled();
        let types = infer(db, body, changes, None, known)?;
        // A captured local keeps a narrowing only where every closure's write
        // does, which the types of a whole walk tell.
        let inferred = if types.result.has_capture_candidates() {
            infer(db, body, changes, Some(&types.result), known)?
        } else {
            types
        };
        known.insert(body, inferred);
    }
    known.get(&func).cloned()
}

/// Those of `calls`, calls in the body of `func` that `changes` rewrites, that
/// would mean another method than the changed one or be ambiguous. `known` is
/// that of [`inference_with_changes`].
pub fn moved_calls<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    changes: &Arc<ChangedSignatures<'db>>,
    calls: &[ChangedCall<'db>],
    known: &mut FxHashMap<FunctionLoc<'db>, BodyWithChanges<'db>>,
) -> Option<Vec<ExprId<'db>>> {
    let result = inference_with_changes(db, func, changes, known)?.result;
    let captured = result.has_capture_candidates().then_some(&*result);
    let mut ctx = walked(db, func, changes, captured, known)?;
    Some(walk::moved_calls(&mut ctx, changes, calls))
}

fn infer<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    changes: &Arc<ChangedSignatures<'db>>,
    captured: Option<&InferenceResult<'db>>,
    known: &FxHashMap<FunctionLoc<'db>, BodyWithChanges<'db>>,
) -> Option<BodyWithChanges<'db>> {
    let mut ctx = walked(db, func, changes, captured, known)?;
    crate::check_walked_body(&mut ctx);
    let lost = walk::lost_calls(&ctx, changes);
    let undecided = std::mem::take(&mut ctx.undecided_calls);
    let declares = walk::omitted_result_type(&ctx);
    let result = Arc::new(ctx.fixup_with_lowering_facts().0);
    let body = function_body(db, func);
    let mut captures = refinements::compute_captured_mutated_locals(db, func, &body);
    captures.load_snapshot(&result);
    Some(BodyWithChanges {
        result: Arc::clone(&result),
        lost: lost.into(),
        undecided,
        declares,
        environment: LexicalEnvironment {
            result,
            captures: Arc::new(captures),
        },
    })
}

/// The inference of a body whose statements are walked, and nothing else.
fn walked<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    changes: &Arc<ChangedSignatures<'db>>,
    captured: Option<&InferenceResult<'db>>,
    known: &FxHashMap<FunctionLoc<'db>, BodyWithChanges<'db>>,
) -> Option<InferenceContext<'db>> {
    let file = db.lookup_file(func.file(db))?;
    let body = function_body(db, func);
    let imports = vlie_resolve::file_import_map(db, file);
    let mut ctx = InferenceContext::new(db, func, body, imports);
    ctx.changed_signatures = Some(Arc::clone(changes));
    let mut inner = func;
    while let Some(site) = vlie_resolve::capture_site(db, inner) {
        if let Some(around) = known.get(&site.owner) {
            ctx.enclosing_overrides
                .insert(site.owner, around.environment.clone());
        }
        inner = site.owner;
    }
    if let Some(types) = captured {
        ctx.stage = InferenceStage::Complete;
        ctx.captured_mutable_locals.load_snapshot(types);
    }
    walk::walk_body(&mut ctx);
    Some(ctx)
}

/// The body of `member`, a method or constructor that `view` lists: of a
/// class the workspace declares, a local or an anonymous one. `None` for a
/// member of a class file, and for one that is no function.
pub fn member_function<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    member: MemberId<'db>,
) -> Option<FunctionLoc<'db>> {
    if vlie_hir::is_local_or_anonymous(db, member.owner) {
        return vlie_hir::inner_member_function(db, member.owner, member.index);
    }
    let DeclOrigin::Source(file) = member.owner.origin(db) else {
        return None;
    };
    let file = db.lookup_file(file)?;
    let declarations = vlie_def::declarations_in(db, view, file);
    let loc = vlie_def::locate_class_path(declarations, &member.owner.fqn(db).class_path)?;
    Some(crate::declared_member_function(
        db,
        view,
        file,
        &loc,
        member.index,
    ))
}
