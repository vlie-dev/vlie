// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The accumulator of what one walk of a body finds.

use la_arena::ArenaMap;
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_diagnostics::Diagnostic;
use vlie_hir_queries::{ExprId, TypeName, TypeRefSource};
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, Type};

use super::{
    Invocation, PendingLocalSmartcast, SmartcastDemand, UnstableSmartcast, UnstableTypeTest,
};

/// In-progress mutable accumulator for the inference walk.
#[derive(Default)]
pub struct InProgressResult<'db> {
    /// Inferred `InferTy` per expression, filled during the walk.
    pub expr_tys: ArenaMap<ExprId<'db>, InferTy<'db>>,
    /// Concrete contextual types of untyped Kotlin integer constants.
    pub contextual_integer_types: FxHashMap<ExprId<'db>, Type<'db>>,
    /// Selected dispatch receiver types of Kotlin instance member accesses.
    pub dispatch_receiver_types: FxHashMap<ExprId<'db>, Type<'db>>,
    /// Navigation facts of schemas declared by a call in this body.
    pub schema_sources: FxHashMap<ExprId<'db>, vlie_hir_queries::SchemaSources<'db>>,
    /// Call expression → resolved definition.
    pub call_resolutions: ArenaMap<ExprId<'db>, Option<(vlie_salsa::TypeId<'db>, u32)>>,
    /// Calls without a uniquely selected overload, for navigation.
    pub call_candidates: FxHashMap<ExprId<'db>, Vec<vlie_name_resolution::ResolvedName<'db>>>,
    /// The implicit receiver that dispatches the member extension of a
    /// generic class that the call selects, for the DSL-marker restriction.
    pub dispatch_receivers: FxHashMap<ExprId<'db>, Type<'db>>,
    /// Receiver candidates rejected before a later Kotlin scope is considered.
    pub refused_call_candidates:
        FxHashMap<ExprId<'db>, Vec<vlie_name_resolution::ResolvedName<'db>>>,
    /// Kotlin calls reported because no candidate takes their arguments, whose
    /// recovery candidate has nothing more to report.
    pub reported_calls: FxHashSet<ExprId<'db>>,
    /// Path expression → resolved definition.
    pub path_resolutions: ArenaMap<ExprId<'db>, vlie_name_resolution::ResolvedName<'db>>,
    /// Field access expression → (owner TypeId, member_index).
    pub field_resolutions: ArenaMap<ExprId<'db>, Option<(vlie_salsa::TypeId<'db>, u32)>>,
    /// Method reference expression → (owner TypeId, member_index).
    pub method_ref_resolutions: ArenaMap<ExprId<'db>, Option<(vlie_salsa::TypeId<'db>, u32)>>,
    /// Constructor invocation in Java or Kotlin → the selected constructor,
    /// as (owner TypeId, member_index).
    pub constructor_resolutions: FxHashMap<ExprId<'db>, (TypeId<'db>, u32)>,
    /// See [`vlie_hir_queries::InferenceExtras::delegated_constructors`].
    pub delegated_constructors: FxHashMap<ExprId<'db>, (TypeId<'db>, u32)>,
    /// Java method invocation, class instance creation or explicit
    /// constructor invocation → what overload selection decided about the
    /// member it invokes.
    pub invocations: FxHashMap<ExprId<'db>, Invocation<'db>>,
    /// Java value in an assignment context (JLS 5.2) → the type it converts
    /// to: a local's initializer, an assignment's value, a field's
    /// initializer, a `return` value, a lambda's result and an array
    /// initializer's element, with each operand of a reference conditional
    /// on its own. A value checked again, as a lambda body re-typed once its
    /// target is known is, keeps the last target.
    pub assignment_targets: FxHashMap<ExprId<'db>, Type<'db>>,
    /// Java unbound method reference → whether it searches a raw type for
    /// the instance method it denotes (JLS 15.13.1), as its last typing
    /// against a function type decided.
    pub raw_method_ref_qualifiers: FxHashMap<ExprId<'db>, bool>,
    /// Generic method invocation → the owner of the method's type
    /// parameters and the type arguments inference solved for them.
    pub method_type_args: FxHashMap<ExprId<'db>, (vlie_salsa::TypeId<'db>, Vec<Type<'db>>)>,
    /// Type-ref resolutions for cast / type-check / new / array / lambda-return expressions.
    pub type_ref_resolutions: FxHashMap<TypeRefSource<'db>, Type<'db>>,
    /// See [`vlie_hir_queries::InferenceExtras::type_names`]. An expression
    /// recorded as a [`TypeName::Type`] is a **static type reference**
    /// (a classifier name used as a qualifier, e.g. `Outer` in
    /// `Outer.Nested` or the inner `Outer.Inner` in
    /// `Outer.Inner.Nested`) rather than an instance value, which
    /// tells a static nested-type access apart from an instance one
    /// (`o.Nested`).
    pub type_names: FxHashMap<ExprId<'db>, TypeName<'db>>,
    /// Call expressions structurally resolved to the function that contains them
    /// — see [`vlie_hir_queries::InferenceExtras::self_recursive_calls`].
    pub self_recursive_calls: FxHashSet<ExprId<'db>>,
    /// See [`vlie_hir_queries::InferenceExtras::anonymous_creation_throws`].
    pub anonymous_creation_throws: FxHashMap<u32, Option<Box<[vlie_salsa::TypeId<'db>]>>>,
    /// See [`vlie_hir_queries::InferenceExtras::anonymous_supertypes`].
    pub anonymous_supertypes: FxHashMap<u32, Type<'db>>,
    /// Collected diagnostics, using the shared pipeline-wide type directly.
    pub diagnostics: Vec<Diagnostic>,
    /// The K17001-K17004/K17007 report each Kotlin read of an unstable member
    /// property under a narrowing makes, keyed by the read, until its consumer
    /// shows whether it needs the smart cast; one no consumer settles is
    /// reported.
    pub unstable_smartcasts: FxHashMap<ExprId<'db>, UnstableSmartcast<'db>>,
    /// Unstable member reads and assertion results whose tested type is
    /// available for a consumer that needs it, and the branching expressions
    /// that take their value from them.
    pub unstable_type_tests: FxHashMap<ExprId<'db>, UnstableTypeTest<'db>>,
    /// `K17005`/`K17006` checks whose stability depends on full-body
    /// `in_place_closures` classification, keyed by the read. A consumer can
    /// settle a `K17005` before `fixup`.
    pub pending_local_smartcasts: FxHashMap<ExprId<'db>, PendingLocalSmartcast<'db>>,
}

impl<'db> InProgressResult<'db> {
    /// Demand a tested type after the declared type failed the consumer.
    pub fn require_type_test(&mut self, test: UnstableTypeTest<'db>) {
        self.require_smartcasts(test.demands);
    }

    /// Make the stability checks `demands`. That of a local waits for `fixup`.
    pub fn require_smartcasts(&mut self, demands: impl IntoIterator<Item = SmartcastDemand<'db>>) {
        for demand in demands {
            match demand {
                SmartcastDemand::Member(cast) => self.diagnostics.push(cast.report),
                SmartcastDemand::Local(pending) => {
                    self.pending_local_smartcasts
                        .insert(pending.read_expr, pending);
                }
            }
        }
    }

    pub fn record_expr(&mut self, id: ExprId<'db>, ty: InferTy<'db>) {
        self.expr_tys.insert(id, ty);
    }

    /// Record that `id` is the name of the type `tid`, a static type
    /// reference.
    pub fn record_type_name(&mut self, id: ExprId<'db>, tid: TypeId<'db>) {
        self.type_names.insert(id, TypeName::Type(tid));
    }

    /// The type that `id` is the name of, if it is a static type reference.
    pub fn type_name(&self, id: ExprId<'db>) -> Option<TypeId<'db>> {
        match self.type_names.get(&id) {
            Some(TypeName::Type(tid)) => Some(*tid),
            _ => None,
        }
    }

    /// Whether `id` is a static type reference: a type's name, not a value.
    pub fn is_type_name(&self, id: ExprId<'db>) -> bool {
        matches!(self.type_names.get(&id), Some(TypeName::Type(_)))
    }
}
