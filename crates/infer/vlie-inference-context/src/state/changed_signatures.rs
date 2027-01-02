// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The signatures a refactoring gives methods, which inference reads in place
//! of the declared ones.

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_hir_queries::{FunctionLoc, MemberId};
use vlie_type_model::{Nullability, Type};

use crate::context::InferenceContext;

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
        let read =
            vlie_type_views::platform_reading::canonicalize_type_in_view(ctx.db, ctx.view, ty);
        // Kotlin writes no type of unknown nullability.
        if kotlin && read.nullability(ctx.db) == Nullability::Unknown {
            read.with_top_nullability(ctx.db, Nullability::NotNull)
        } else {
            read
        }
    }

    /// The parameter types of the body `ctx` infers, `declared` where the
    /// change says nothing.
    pub fn body_parameter(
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
    pub fn body_result(ctx: &InferenceContext<'db>) -> Option<Type<'db>> {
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
    pub fn of_method<'a>(
        ctx: &'a InferenceContext<'db>,
        member: MemberId<'db>,
    ) -> Option<&'a ChangedMethod<'db>> {
        ctx.changed_signatures.as_ref()?.methods.get(&member)
    }

    /// `ty`, a type the change gives `member`, as the calling body reads it.
    pub fn seen_by_caller(
        ctx: &InferenceContext<'db>,
        member: MemberId<'db>,
        ty: Type<'db>,
    ) -> Type<'db> {
        let kotlin = vlie_declaration_index::declaring_language(ctx.db, ctx.view, member.owner)
            .is_some_and(vlie_core::Language::is_kotlin);
        Self::read(ctx, ty, kotlin)
    }
}

/// What a change makes of the methods that a method reference can mean.
pub struct ReferencedAfter<'a, 'db> {
    /// The overloads that it can mean too, in place of the methods that the
    /// change rewrites.
    pub overloads: Vec<&'a NewOverload<'db>>,
    /// The new name of the method that it means.
    pub renamed: Option<&'a str>,
}
