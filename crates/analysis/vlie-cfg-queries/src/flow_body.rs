// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A function body prepared for its flow passes, so a caller can time one pass
//! at a time.
//!
//! `flow_diagnostics` builds a body's graph from inputs other queries compute:
//! the lowered body, its inference result and, for Java, the scope tree in
//! force, constants and enhanced switches; for Kotlin, exhaustive `when`
//! statements and non-returning calls. [`FlowBody::prepare`] gathers these
//! inputs through the functions the diagnostics query uses, and the methods
//! run the passes over a graph
//! built from them, so a benchmark measures a pass and not the queries beneath
//! it. The diagnostics query doesn't run every pass the way these methods do:
//! Java's unreachable statements (`J20001`) come from
//! `vlie_name_resolution::completion::body_walks`, not `unreachable_code`, and
//! liveness there only collects the locals its codes report and is skipped
//! when they are off. The methods run each pass over every local and graph.

use std::borrow::Cow;
use std::sync::Arc;

use vlie_hir_queries::{
    BodyScopes, BodyWithSourceMap, DefKind, Expr, FunctionLoc, InferenceResult, TypedFlow,
    function_body,
};
use vlie_name_resolution::constant::BodyConstants;
use vlie_salsa::{Db, SourceFile};

use crate::{Cfg, DefiniteAssignmentResult, LivenessResult, SwitchCoverage, UnreachableResult};
use vlie_cfg_model::builder::KotlinInputs;
use vlie_hir_queries::flow::{FlowSkeleton, flow_skeleton};

type JavaConstantsProvider<'db> = fn(
    &'db dyn Db,
    FunctionLoc<'db>,
    &BodyWithSourceMap<'db>,
    &dyn vlie_name_resolution::ResolutionFacts<'db>,
) -> Arc<BodyConstants<'db>>;

/// The inputs of a Java graph beyond the body.
pub(crate) struct JavaInputs<'a, 'db> {
    pub(crate) scopes: Cow<'a, BodyScopes<'db>>,
    pub(crate) constants: Arc<BodyConstants<'db>>,
    pub(crate) switches: SwitchCoverage<'db>,
}

impl<'a, 'db> JavaInputs<'a, 'db> {
    /// The inputs of the graph of `func`'s body `bwsm`, which `sf` holds.
    pub(crate) fn gather(
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        sf: SourceFile,
        bwsm: &'a BodyWithSourceMap<'db>,
        infer: &InferenceResult<'db>,
    ) -> Self {
        Self::gather_with_constants(
            db,
            func,
            sf,
            bwsm,
            infer,
            vlie_name_resolution::constant::body_constants_with,
        )
    }

    fn gather_with_constants(
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        sf: SourceFile,
        bwsm: &'a BodyWithSourceMap<'db>,
        infer: &InferenceResult<'db>,
        constants_for: JavaConstantsProvider<'db>,
    ) -> Self {
        let fim = vlie_name_resolution::file_import_map(db, sf);
        let switches = crate::exhaustiveness::switch_coverage_of_body(db, func, bwsm, infer);
        let is_enhanced = |switch| switches.expected_exhaustive.contains(&switch);
        let facts = vlie_name_resolution::SwitchFacts::new(func, &is_enhanced);
        let constants = constants_for(db, func, bwsm, &facts);
        let scopes = vlie_name_resolution::completion::scopes_in_force(db, &fim, func, bwsm, &is_enhanced);
        Self {
            scopes,
            constants,
            switches,
        }
    }

    /// The graph of `body` from these inputs.
    pub(crate) fn graph(
        &self,
        body: &vlie_hir_queries::Body<'db>,
        infer: &InferenceResult<'db>,
        skeleton: &FlowSkeleton<'db>,
    ) -> Cfg<'db> {
        vlie_cfg_model::builder::cfg_with_flow(
            body,
            &self.scopes,
            &self.constants,
            &self.switches,
            TypedFlow::new(skeleton, infer),
        )
    }
}

pub(crate) fn gather_kotlin_inputs<'db>(
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    infer: &InferenceResult<'db>,
) -> KotlinInputs<'db> {
    let value_callees = bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(expr, _)| {
            let DefKind::Local {
                body_owner,
                binding,
            } = infer.value_callee(expr)?.kind
            else {
                return None;
            };
            (body_owner == func && !bwsm.source_map.is_kotlin_local_function(binding))
                .then_some((expr, binding))
        })
        .collect();
    KotlinInputs { value_callees }
}

/// The cached materialized stage of a function's structural and typed flow.
/// Diagnostics and IDE queries can share its blocks without repeating the
/// control materialization. Synthetic bodies use the explicit-input builder.
// SAFETY: `la_arena::Idx<T>` is an integer key with a phantom marker.
// The graph owns its blocks, edges and operation data, including nested graphs;
// it contains no borrowed HIR or syntax nodes.
#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
pub fn body_flow_graph<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Option<Arc<Cfg<'db>>> {
    let file = db.lookup_file(func.file(db))?;
    let body = function_body(db, func);
    let infer = vlie_inference_bodies::inference(db, func);
    let skeleton = flow_skeleton(db, func);
    Some(Arc::new(materialize_body(
        db,
        func,
        file,
        &body,
        &infer,
        &skeleton,
        vlie_name_resolution::constant::body_constants_with,
    )))
}

pub(crate) fn set_lru_capacity(db: &mut dyn Db, capacity: usize) {
    body_flow_graph::set_lru_capacity(db, capacity);
}

/// Build the control-flow graph from the supplied body and attribution.
/// Canonical function bodies use the memoized [`body_flow_graph`] query.
pub fn body_cfg<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    file: SourceFile,
    bwsm: &BodyWithSourceMap<'db>,
    infer: &InferenceResult<'db>,
) -> Cfg<'db> {
    let skeleton = FlowSkeleton::of_body(bwsm, file.language(db).is_kotlin());
    materialize_body(
        db,
        func,
        file,
        bwsm,
        infer,
        &skeleton,
        |db, func, bwsm, facts| {
            Arc::new(vlie_name_resolution::constant::constants_of_body_with(
                db, func, bwsm, facts,
            ))
        },
    )
}

fn materialize_body<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    file: SourceFile,
    bwsm: &BodyWithSourceMap<'db>,
    infer: &InferenceResult<'db>,
    skeleton: &FlowSkeleton<'db>,
    constants_for: JavaConstantsProvider<'db>,
) -> Cfg<'db> {
    match file.language(db) {
        vlie_core::Language::Java => {
            JavaInputs::gather_with_constants(db, func, file, bwsm, infer, constants_for)
                .graph(&bwsm.body, infer, skeleton)
        }
        vlie_core::Language::Kotlin | vlie_core::Language::KotlinScript => {
            let inputs = gather_kotlin_inputs(func, bwsm, infer);
            kotlin_body_cfg(bwsm, infer, &inputs, skeleton)
        }
        _ => crate::cfg(
            &bwsm.body,
            &bwsm.scopes,
            &BodyConstants::default(),
            &SwitchCoverage::default(),
        ),
    }
}

/// The Kotlin graph of a lowered body. A compound assignment writes its local
/// unless inference selects an assignment operator, as it does for a plain
/// assignment that a compiler plugin turns into a call; when inference leaves the
/// choice open, only a `var` can take the value operator, which reassigns it.
/// A lambda is called in place when inference found a `callsInPlace` contract
/// that runs it at least once.
pub(crate) fn kotlin_body_cfg<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    infer: &InferenceResult<'db>,
    inputs: &KotlinInputs<'db>,
    skeleton: &FlowSkeleton<'db>,
) -> Cfg<'db> {
    vlie_cfg_model::builder::kotlin_cfg(
        bwsm,
        &|assignment, b| match infer.compound_assign_operator(assignment) {
            Some(vlie_hir_queries::CompoundAssignOperator::Assign) => false,
            Some(vlie_hir_queries::CompoundAssignOperator::Value) => true,
            // A plain assignment writes unless inference made it a call.
            None => {
                matches!(bwsm.body.exprs[assignment], Expr::Assign { .. })
                    || bwsm.body.bindings[b].is_mutable
            }
        },
        TypedFlow::new(skeleton, infer),
        inputs,
    )
}

/// Owned Java-specific inputs retained by [`FlowBody`], storing a modified
/// scope tree only when JLS 6.3.2 filtering produced one instead of cloning
/// `bwsm.scopes`.
struct OwnedJavaInputs<'db> {
    scopes_override: Option<BodyScopes<'db>>,
    constants: Arc<BodyConstants<'db>>,
    switches: SwitchCoverage<'db>,
}

/// One function body with the inputs its flow passes read.
pub struct FlowBody<'db> {
    body_base: rowan::TextSize,
    bwsm: Arc<BodyWithSourceMap<'db>>,
    infer: Arc<InferenceResult<'db>>,
    skeleton: Arc<FlowSkeleton<'db>>,
    /// `None` for a Kotlin body.
    java: Option<OwnedJavaInputs<'db>>,
    kotlin: KotlinInputs<'db>,
}

impl<'db> FlowBody<'db> {
    /// The body of `func` with its flow inputs, or `None` for a declaration
    /// with no body (an abstract method, a field without an initializer) and
    /// for a function in a file that is neither Java nor Kotlin.
    pub fn prepare(db: &'db dyn Db, func: FunctionLoc<'db>) -> Option<Self> {
        let sf = db.lookup_file(func.file(db))?;
        let bwsm = function_body(db, func);
        bwsm.body.body_expr?;
        let infer = vlie_inference_bodies::inference(db, func);
        let java = match sf.language(db) {
            vlie_core::Language::Java => {
                let inputs = JavaInputs::gather(db, func, sf, &bwsm, &infer);
                let scopes_override = match inputs.scopes {
                    Cow::Borrowed(_) => None,
                    Cow::Owned(scopes) => Some(scopes),
                };
                Some(OwnedJavaInputs {
                    scopes_override,
                    constants: inputs.constants,
                    switches: inputs.switches,
                })
            }
            vlie_core::Language::Kotlin | vlie_core::Language::KotlinScript => None,
            _ => return None,
        };
        let kotlin = if java.is_none() {
            gather_kotlin_inputs(func, &bwsm, &infer)
        } else {
            KotlinInputs::default()
        };
        Some(Self {
            body_base: vlie_hir_queries::body_base_offset(db, func),
            bwsm,
            infer,
            skeleton: flow_skeleton(db, func),
            java,
            kotlin,
        })
    }

    pub(crate) fn is_kotlin(&self) -> bool {
        self.java.is_none()
    }

    pub(crate) fn scopes(&self) -> &BodyScopes<'db> {
        self.java
            .as_ref()
            .and_then(|java| java.scopes_override.as_ref())
            .unwrap_or(&self.bwsm.scopes)
    }

    /// The body's control-flow graph.
    pub fn graph(&self) -> Cfg<'db> {
        match &self.java {
            Some(java) => vlie_cfg_model::builder::cfg_with_flow(
                &self.bwsm.body,
                self.scopes(),
                &java.constants,
                &java.switches,
                TypedFlow::new(&self.skeleton, &self.infer),
            ),
            None => kotlin_body_cfg(&self.bwsm, &self.infer, &self.kotlin, &self.skeleton),
        }
    }

    /// Definite assignment over `graph`, a lambda body's reads included for
    /// Java as the diagnostics query runs it.
    pub fn definite_assignment(&self, graph: &Cfg<'db>) -> DefiniteAssignmentResult<'db> {
        if self.is_kotlin() {
            crate::definite_assignment(graph)
        } else {
            crate::definite_assignment_with_lambdas(graph)
        }
    }

    /// Java lambda and switch-guard capture diagnostics over `graph`.
    /// Returns an empty list for a Kotlin body.
    pub fn java_capture_diagnostics(&self, graph: &Cfg<'db>) -> Vec<vlie_diagnostics::Diagnostic> {
        let mut diagnostics = Vec::new();
        if self.java.is_some() {
            crate::flow::collect_effectively_final_captures(
                &self.bwsm,
                self.scopes(),
                &self.infer,
                graph,
                &crate::not_effectively_final(graph),
                &mut diagnostics,
            );
        }
        diagnostics
            .into_iter()
            .map(|d| vlie_hir_queries::diagnostic_at(d, self.body_base))
            .collect()
    }

    /// Liveness over `graph` for every local.
    pub fn liveness(&self, graph: &Cfg<'db>) -> LivenessResult<'db> {
        crate::liveness(graph, |_| true)
    }

    /// The code `graph` cannot reach.
    pub fn reachability(&self, graph: &Cfg<'db>) -> UnreachableResult<'db> {
        crate::unreachable_code(graph)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_java_graph_uses_supplied_constant_values() {
        let (mut fixture, file) =
            vlie_salsa::TestDb::single_java("class C { int f() { while (true) {} } }");
        fixture.seal_workspace();
        let (_, func) = vlie_gold::hir::collect_java_functions(&fixture, file)
            .into_iter()
            .find(|(label, _)| label.ends_with(".f"))
            .unwrap();
        let db = fixture.db();
        let original = body_flow_graph(db, func).unwrap();
        assert!(!original.reaches_body_end());

        let mut supplied = function_body(db, func).as_ref().clone();
        for (_, expr) in supplied.body.exprs.iter_mut() {
            if let Expr::Literal(literal) = expr
                && literal.kind == vlie_hir_queries::LiteralKind::Bool(true)
            {
                literal.kind = vlie_hir_queries::LiteralKind::Bool(false);
            }
        }
        let infer = vlie_inference_bodies::inference(db, func);
        let graph = body_cfg(db, func, file, &supplied, &infer);
        assert!(graph.reaches_body_end());
    }

    #[test]
    fn materialized_callback_paths_follow_typed_stage() {
        use crate::{CfgOp, Terminator};
        use vlie_binary_declarations::InvocationKind;
        use vlie_hir_queries::{InferenceExtras, SparseMap};

        let (mut fixture, file) =
            vlie_salsa::TestDb::single_kotlin("fun f() { callback { 1 }; 0 }");
        fixture.seal_workspace();
        let db = fixture.db();
        let func = vlie_hir_queries::file_functions(db, file)[0];
        let body = function_body(db, func);
        let skeleton = flow_skeleton(db, func);
        let lambda = body
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| matches!(expr, Expr::Lambda { .. }).then_some(id))
            .unwrap();
        let materialize = |kind, completes| {
            let infer = InferenceResult::new(
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
                Vec::new(),
                InferenceExtras {
                    lambda_invocations: SparseMap::from_entries(vec![(lambda, kind)]),
                    lambda_outcomes: SparseMap::from_entries(vec![(lambda, completes)]),
                    ..Default::default()
                },
            );
            kotlin_body_cfg(&body, &infer, &KotlinInputs::default(), &skeleton)
        };
        let required = materialize(Some(InvocationKind::ExactlyOnce), false);
        assert!(required.nested[0].called_in_place);
        assert!(!required.completes_normally());
        assert!(
            required
                .blocks
                .iter()
                .any(|(_, block)| block.dead_successor.is_some())
        );

        let optional = materialize(Some(InvocationKind::Optional), false);
        assert!(!optional.nested[0].called_in_place);
        assert!(optional.completes_normally());
        assert!(optional.blocks.iter().any(|(_, block)| {
            block.ops.contains(&CfgOp::Nested(0))
                && matches!(block.terminator, Terminator::Throw { .. })
        }));

        let repeated = materialize(Some(InvocationKind::AtLeastOnce), true);
        assert!(repeated.nested[0].called_in_place);
        assert!(repeated.completes_normally());
        assert!(repeated.blocks.iter().any(|(ran, block)| {
            block.ops.contains(&CfgOp::Nested(0))
                && matches!(&block.terminator, Terminator::Switch { arms, .. }
                if arms.iter().any(|&(_, target)| {
                    repeated.blocks[target].terminator == Terminator::Goto(ran)
                }))
        }));
    }

    #[test]
    fn materialized_flow_matches_fresh_database_after_type_edit() {
        let before = "fun f(value: Int): Int { value; return 1 }";
        let (mut fixture, file) = vlie_salsa::TestDb::single_kotlin(before);
        fixture.seal_workspace();
        {
            let db = fixture.db();
            let func = vlie_hir_queries::file_functions(db, file)[0];
            let graph = body_flow_graph(db, func).unwrap();
            assert!(Arc::ptr_eq(&graph, &body_flow_graph(db, func).unwrap()));
            assert!(crate::unreachable_code(&graph).exprs.is_empty());
        }
        let edited = "fun f(value: Nothing): Int { value; return 1 }";
        fixture.set_file_text(file, edited);
        let (mut fresh, fresh_file) = vlie_salsa::TestDb::single_kotlin(edited);
        fresh.seal_workspace();
        let db = fixture.db();
        let func = vlie_hir_queries::file_functions(db, file)[0];
        let graph = body_flow_graph(db, func).unwrap();
        assert!(!crate::unreachable_code(&graph).exprs.is_empty());
        let source = function_body(db, func);
        let infer = vlie_inference_bodies::inference(db, func);
        let skeleton = flow_skeleton(db, func);
        let typed = TypedFlow::new(&skeleton, &infer);
        assert!(
            source
                .body
                .exprs
                .iter()
                .any(|(expr, _)| typed.value_exception(expr).is_some())
        );
        let explicit = body_cfg(db, func, file, &source, &infer);
        assert_eq!(*graph, explicit);
        let fresh_db = fresh.db();
        let fresh_func = vlie_hir_queries::file_functions(fresh_db, fresh_file)[0];
        let fresh_graph = body_flow_graph(fresh_db, fresh_func).unwrap();
        assert_eq!(graph, fresh_graph);
    }
}
