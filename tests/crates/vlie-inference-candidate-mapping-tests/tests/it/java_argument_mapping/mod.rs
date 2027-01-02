// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_candidate_mapping::java_argument_mapping`.

mod arguments_and_formals;
mod attribution_and_waiting;
mod method_refs_and_splits;
mod unchecked_and_completion;

use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{ExprId, InnerClass, ParameterlessLambda};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::expression_walk::ExprWalk;
use vlie_inference_context::state::{
    Applicability, CallCandidates, CallDiagnosis, CallSelection, Candidate, Joined, NestedCall,
    Phase, ReceiverSelection,
};
use vlie_inference_flow_facts::NarrowingVec;
use vlie_inference_overload_applicability::call_constraints::{Influence, Solution};
use vlie_item_tree::TypeRef;
use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_salsa::{Db, SourceFile, TestDb, TypeId};
use vlie_type_model::{CaptureSite, InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::common::add_java_lang_stubs;

/// Creates a Java `TestDb` seeded with standard library stubs, adds `src`, and seals the workspace.
pub(super) fn java_db(src: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    let (sf, _) = db.add_java(src);
    db.seal_workspace();
    (db, sf)
}

/// Builds a minimal [`NestedCall`] with explicit parameters for unit testing.
pub(super) fn make_nested_call<'db>(
    call: ExprId<'db>,
    owner: TypeId<'db>,
    declared_bounds: Vec<Vec<Type<'db>>>,
    pairs: Vec<(Type<'db>, Type<'db>)>,
    joined: Vec<Joined<'db>>,
    ret: Type<'db>,
    pending: Vec<(usize, ExprId<'db>)>,
) -> NestedCall<'db> {
    NestedCall {
        call,
        owner,
        declared_bounds,
        pairs,
        joined,
        ret,
        throws: Vec::new(),
        exact: Vec::new(),
        recorded: Vec::new(),
        pending,
    }
}

/// Builds a [`Solution`] populated with `inputs`, `resolutions`, and `nested`.
pub(super) fn make_solution<'db>(
    inputs: Vec<Option<Type<'db>>>,
    resolutions: Vec<Option<Type<'db>>>,
    nested: Vec<(ExprId<'db>, Vec<Option<Type<'db>>>)>,
) -> Solution<'db> {
    let count = inputs.len();
    Solution {
        types: inputs.clone(),
        informed: vec![true; count],
        inconsistent: false,
        violates_declared_bound: false,
        declared_bound_violations: Vec::new(),
        denotable: vec![true; count],
        mismatched_argument: None,
        unsettled: false,
        pcla_bounds: Vec::new(),
        pcla_substitutions: Vec::new(),
        nested,
        inputs,
        resolutions,
        influence: Influence::default(),
        target_irreducible: false,
        target_contradicted: false,
        completed_partially: false,
        unchecked_conversion: false,
        nested_unchecked: Vec::new(),
    }
}

/// Builds a [`ReceiverSelection`] with the given `undecided` flag.
pub(super) fn make_receiver_selection<'db>(
    site: Type<'db>,
    candidate: Candidate<'db>,
    undecided: bool,
) -> ReceiverSelection<'db> {
    ReceiverSelection {
        site,
        selection: CallSelection {
            lists: vec![candidate.clone()],
            accessible: None,
            type_args: Vec::new(),
            pertinent: Vec::new(),
            applicable: Some((Phase::Strict, vec![0])),
            best: Some(0),
            has_unique_best: !undecided,
            undecided,
        },
        diagnosis: CallDiagnosis {
            selected: Some(candidate),
            applicability: Applicability::Applies,
            fixed_arity_varargs: None,
        },
    }
}

/// Builds a transient invocation-argument capture `CAP extends upper` (with optional `lower`).
pub(super) fn transient_capture<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    index: u16,
    upper: Type<'db>,
    lower: Option<Type<'db>>,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Captured {
            owner,
            index,
            upper,
            lower,
            site: CaptureSite::Argument(0),
            siblings: Box::new([]),
        },
        Nullability::NotNull,
    )
}

/// Builds an applied type `base<arg0>` with `Nullability::NotNull`.
pub(super) fn applied1<'db>(db: &'db dyn Db, base: TypeId<'db>, arg: TypeArg<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::new([arg]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// Custom [`ExprWalk`] whose `retype_poly_argument_in_place` returns `java.lang.Object`
/// and emits a transient diagnostic so tests can verify both replacement and diagnostic truncation.
#[derive(Copy, Clone)]
pub(super) struct ObjectRetypeWalk;

impl<'db> ExprWalk<'db> for ObjectRetypeWalk {
    fn infer_expr(_ctx: &mut InferenceContext<'db>, _root: ExprId<'db>) -> InferTy<'db> {
        unreachable!("ObjectRetypeWalk::infer_expr should not be called")
    }

    fn walk_body(_ctx: &mut InferenceContext<'db>) {
        unreachable!("ObjectRetypeWalk::walk_body should not be called")
    }

    fn retype_poly_argument_in_place(
        ctx: &mut InferenceContext<'db>,
        arg_id: ExprId<'db>,
        _target: Type<'db>,
    ) -> Option<Type<'db>> {
        ctx.in_progress.diagnostics.push(Diagnostic::new(
            DiagnosticKind::IncompatibleInferenceBounds,
            ctx.expr_diagnostic_range(arg_id),
        ));
        let object = vlie_declaration_index::resolve_type_id(ctx.db, "java.lang", "Object")?;
        Some(Type::new(
            ctx.db,
            TypeKind::Applied {
                base: object,
                args: Box::new([]),
                outer: None,
            },
            Nullability::Unknown,
        ))
    }

    fn post_call_args(_ctx: &mut InferenceContext<'db>, _expr_id: ExprId<'db>) {}

    fn infer_operator_call(
        _ctx: &mut InferenceContext<'db>,
        _expr_id: ExprId<'db>,
        _receiver: ExprId<'db>,
        _convention: ConventionName,
        _args: &[ExprId<'db>],
    ) -> Option<InferTy<'db>> {
        None
    }

    fn infer_kotlin_callable_ref(
        _ctx: &mut InferenceContext<'db>,
        _expr_id: ExprId<'db>,
        _receiver: Option<ExprId<'db>>,
        _type_ref: Option<&TypeRef>,
        _method_name: &str,
    ) -> InferTy<'db> {
        unreachable!("ObjectRetypeWalk::infer_kotlin_callable_ref should not be called")
    }

    fn record_implicit_it_at_class(
        _ctx: &mut InferenceContext<'db>,
        _class: InnerClass,
    ) -> Option<ParameterlessLambda<'db>> {
        None
    }

    fn most_specific_extension_property(
        _ctx: &InferenceContext<'db>,
        names: &[ResolvedName<'db>],
        _dispatch: Option<Type<'db>>,
        _receiver: Type<'db>,
    ) -> Option<ResolvedName<'db>> {
        names.first().cloned()
    }

    fn operator_callback_candidates(
        _ctx: &InferenceContext<'db>,
        _expr_id: ExprId<'db>,
        _method_name: &str,
        _args: &[ExprId<'db>],
        _operand: ExprId<'db>,
        _receiver: &InferTy<'db>,
    ) -> CallCandidates<'db> {
        unreachable!("ObjectRetypeWalk::operator_callback_candidates should not be called")
    }

    fn narrowings_of(
        _ctx: &InferenceContext<'db>,
        _condition: ExprId<'db>,
    ) -> (NarrowingVec<'db>, NarrowingVec<'db>) {
        (NarrowingVec::new(), NarrowingVec::new())
    }
}
