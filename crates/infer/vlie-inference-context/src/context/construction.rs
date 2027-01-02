// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Construction of an [`InferenceContext`] over a lowered body.

use std::cell::{OnceCell, RefCell};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_hir_queries::{BodyWithSourceMap, Expr, ExprId, FunctionLoc, ImplicitParam, Pat, Stmt};
use vlie_inference_flow_facts::InferenceFlow;
use vlie_name_resolution::FileImportMap;
use vlie_salsa::Db;

use super::result_expressions::{
    add_poly_operands, branch_result_expressions, lambda_result_expressions,
};
use super::{InProgressResult, InferenceContext, ReturnExpectation};
use crate::pcla::Pcla;
use crate::refinements::{CapturedLocals, compute_captured_mutated_locals};
use crate::state::InferenceStage;
use crate::table::InferenceTable;

/// The expressions of a body by the place another expression gives them.
#[derive(Default)]
struct Places<'db> {
    /// The inner access of each safe call, with the safe call.
    safe_call_inner: FxHashMap<ExprId<'db>, ExprId<'db>>,
    call_receivers: FxHashSet<ExprId<'db>>,
    assigned_variables: FxHashSet<ExprId<'db>>,
    call_arguments: FxHashSet<ExprId<'db>>,
    /// The arguments of a Kotlin call, whose completion can resume them.
    resumable_arguments: FxHashSet<ExprId<'db>>,
}

impl<'db> Places<'db> {
    fn of(bwsm: &BodyWithSourceMap<'db>, kotlin: bool) -> Self {
        let exprs = &bwsm.body.exprs;
        let mut places = Self::default();
        for (id, expr) in exprs.iter() {
            match expr {
                Expr::SafeCall { call, .. } => {
                    places.safe_call_inner.insert(*call, id);
                }
                Expr::Call { receiver, args, .. } => {
                    places.call_receivers.extend(*receiver);
                    places.call_arguments.extend(args.iter().copied());
                    if kotlin {
                        places.resumable_arguments.extend(args.iter().copied());
                    }
                }
                Expr::New { args, .. } | Expr::NewAnonymous { args, .. } => {
                    places.call_arguments.extend(args.iter().copied());
                }
                Expr::Assign { target, .. } => {
                    // An annotated target, `@Suppress("UNUSED_VALUE") x = 1`, is
                    // the target and so is the expression it wraps.
                    let mut target = *target;
                    places.assigned_variables.insert(target);
                    while let Expr::Annotated { expr, .. } = exprs[target] {
                        target = expr;
                        places.assigned_variables.insert(target);
                    }
                }
                _ => {}
            }
            // Kotlin single-index (`a[i]`) and binary convention operators
            // (`a + b`, `a in b`) desugar to calls, so their argument operands
            // enter partial completion alongside `Expr::Call` arguments.
            if kotlin {
                places
                    .call_arguments
                    .extend(crate::utils::convention_argument(expr));
            }
        }
        places
    }
}

/// The label each function literal of a Kotlin body has without writing it: a
/// local function's name, or the name of the call it is an argument of.
fn implicit_lambda_labels<'db>(
    bwsm: &BodyWithSourceMap<'db>,
) -> FxHashMap<ExprId<'db>, smol_str::SmolStr> {
    let body = &bwsm.body;
    let local_functions = body.stmts.iter().filter_map(|(_, stmt)| {
        let Stmt::Let {
            pat,
            initializer: Some(function),
            ..
        } = stmt
        else {
            return None;
        };
        let Pat::Bind { binding, .. } = body.pats[*pat] else {
            return None;
        };
        bwsm.source_map
            .is_kotlin_local_function(binding)
            .then(|| (*function, body.bindings[binding].name.clone()))
    });
    let arguments = body
        .call_argument_labels()
        .map(|(lambda, name)| (lambda, name.clone()));
    local_functions.chain(arguments).collect()
}

impl<'db> InferenceContext<'db> {
    /// A context over the body `bwsm`, which
    /// [`vlie_hir_queries::function_body`]`(func)` lowered.
    pub fn new(
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        bwsm: Arc<BodyWithSourceMap<'db>>,
        file_import_map: Arc<FileImportMap<'db>>,
    ) -> Self {
        let view = vlie_declaration_index::ClassViewKey::of_file(db, func.file(db));
        let mut table = InferenceTable::new(view);
        let return_ty = table.fresh_var();
        let kotlin = file_import_map.language.is_kotlin();
        let expression_count = bwsm.body.exprs.len();
        let Places {
            safe_call_inner,
            call_receivers,
            assigned_variables,
            mut call_arguments,
            resumable_arguments,
        } = Places::of(&bwsm, kotlin);
        let mut lambda_results = lambda_result_expressions(&bwsm, kotlin);
        add_poly_operands(&bwsm.body, kotlin, &mut call_arguments);
        add_poly_operands(&bwsm.body, kotlin, &mut lambda_results);
        let kotlin_branch_results = if kotlin {
            branch_result_expressions(&bwsm.body)
        } else {
            FxHashSet::default()
        };
        // The instability of a captured and reassigned `var` (K17005/K17006)
        // is a Kotlin concept: Java has no notion of smart-cast stability.
        let captured_mutable_locals = if kotlin {
            compute_captured_mutated_locals(db, func, &bwsm)
        } else {
            CapturedLocals::default()
        };
        let implicit_lambda_labels = if kotlin {
            implicit_lambda_labels(&bwsm)
        } else {
            FxHashMap::default()
        };
        InferenceContext {
            db,
            file: func.file(db),
            view,
            func,
            bwsm,
            sites: OnceCell::new(),
            receivers: OnceCell::new(),
            case_constants: OnceCell::new(),
            rigid_owners: OnceCell::new(),
            file_import_map,
            table,
            in_progress: InProgressResult::default(),
            refinements: InferenceFlow::with_skeleton(
                db,
                view,
                vlie_hir_queries::flow::flow_skeleton(db, func),
            ),
            return_ty,
            expected_stack: Vec::new(),
            return_targets: Vec::new(),
            yield_targets: Vec::new(),
            deferred_lambdas: Vec::new(),
            targeted_calls: FxHashSet::default(),
            lambda_targets: FxHashMap::default(),
            lambda_value_exits: FxHashMap::default(),
            lambda_inference_sites: FxHashMap::default(),
            functional_targets: FxHashMap::default(),
            serializable_functions: FxHashSet::default(),
            compound_assign_operators: FxHashMap::default(),
            captured_results: FxHashMap::default(),
            condition_writes: FxHashMap::default(),
            ruled_out: FxHashMap::default(),
            ruled_out_locals: FxHashMap::default(),
            operator_resolutions: FxHashMap::default(),
            java_properties: FxHashMap::default(),
            java_property_calls: FxHashSet::default(),
            update_setters: FxHashMap::default(),
            final_bindings: FxHashSet::default(),
            hidden_members: FxHashSet::default(),
            implicit_returns_read: RefCell::default(),
            implicit_return_calls: FxHashMap::default(),
            invoked_operators: FxHashMap::default(),
            delegate_operators: FxHashMap::default(),
            delegate_constraints: FxHashMap::default(),
            smart_cast_reads: FxHashSet::default(),
            smart_casts: FxHashSet::default(),
            value_callees: FxHashMap::default(),
            lone_candidate_lambdas: FxHashSet::default(),
            keep_target_captures: false,
            class_facts: FxHashMap::default(),
            class_aliases: FxHashMap::default(),
            initializer_entry: None,
            binding_types: FxHashMap::default(),
            record_component_types: FxHashMap::default(),
            fn_return: ReturnExpectation::Unknown,
            lambda_depth: 0,
            lambda_frames: Vec::new(),
            lambda_return_frames: Vec::new(),
            implicit_lambda_labels,
            safe_call_inner,
            call_receivers,
            assigned_variables,
            call_arguments,
            kotlin_resumable_arguments: resumable_arguments,
            polymorphic_cast_targets: FxHashMap::default(),
            kotlin_cast_targets: FxHashMap::default(),
            lambda_results,
            kotlin_branch_results,
            postponed_branch_results: FxHashSet::default(),
            captured_mutable_locals,
            enclosing_captures: FxHashMap::default(),
            enclosing_write_values: FxHashMap::default(),
            enclosing_overrides: FxHashMap::default(),
            changed_signatures: None,
            undecided_calls: FxHashSet::default(),
            live_pcla_ancestors: FxHashMap::default(),
            enclosing_has_captures: false,
            assignment_values: FxHashMap::default(),
            stage: InferenceStage::Types,
            pcla: Pcla::new(view, func, expression_count),
            postponed_assignability: FxHashMap::default(),
            lambda_receiver_scopes: FxHashMap::default(),
            implicit_its: FxHashMap::default(),
            enclosing_it: ImplicitParam::Unknown,
            enclosing_it_calls: Box::new([]),
            class_implicit_params: FxHashMap::default(),
            open_calls: FxHashSet::default(),
            in_place_lambdas: FxHashMap::default(),
            in_place_closures: FxHashSet::default(),
            unclassified_closures: FxHashSet::default(),
            loop_lambda_args: FxHashSet::default(),
            inline_loop_lambdas: FxHashSet::default(),
            call_contract_narrowings: FxHashMap::default(),
            callee_facts: FxHashMap::default(),
            property_receivers: FxHashMap::default(),
            postponed_consumed_args: FxHashSet::default(),
            nested_calls: FxHashMap::default(),
            kotlin_nested_no_information: FxHashMap::default(),
            kotlin_callable_refs: FxHashMap::default(),
            kotlin_suspended: FxHashMap::default(),
            kotlin_joined_lambda_results: FxHashMap::default(),
            nested_method_refs: FxHashMap::default(),
            formal_fits: RefCell::default(),
            attributed_lambdas: FxHashMap::default(),
            receiver_selections: FxHashMap::default(),
            diamond_selections: FxHashMap::default(),
            unchecked_checked_args: FxHashMap::default(),
            unchecked_reduction_invocations: FxHashSet::default(),
            invocation_lambda_results: FxHashMap::default(),
            propagated_invocations: FxHashSet::default(),
            inferred_invocations: FxHashSet::default(),
            reference_sites: FxHashMap::default(),
            record_lowering_facts: false,
            call_arg_targets: FxHashMap::default(),
            kotlin_invocations: FxHashMap::default(),
            intrinsic_signatures: FxHashMap::default(),
            valid_conversions: FxHashMap::default(),
            operator_targets: FxHashMap::default(),
            sam_conversions: FxHashMap::default(),
            kotlin_reference_sites: FxHashMap::default(),
            smart_cast_declared_types: FxHashMap::default(),
            #[cfg(feature = "test-utils")]
            speculative_rollback_entries: 0,
        }
    }
}
