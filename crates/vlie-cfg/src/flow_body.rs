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
//! `vlie_resolve::completion::body_reachability`, not `unreachable_code`, and
//! liveness there only collects the locals its codes report and is skipped
//! when they are off. The methods run each pass over every local and graph.

use std::borrow::Cow;
use std::sync::Arc;

use rustc_hash::FxHashSet;
use vlie_hir::{
    BodyScopes, BodyWithSourceMap, DefKind, Expr, FunctionLoc, InferenceResult, function_body,
};
use vlie_resolve::FileImportMap;
use vlie_resolve::constant::BodyConstants;
use vlie_salsa::{Db, SourceFile};

use crate::builder::KotlinInputs;
use vlie_hir::flow::WhenCoverage;
use crate::{Cfg, DefiniteAssignmentResult, LivenessResult, SwitchCoverage, UnreachableResult};

/// The inputs of a Java graph beyond the body.
pub(crate) struct JavaInputs<'a, 'db> {
    pub(crate) fim: Arc<FileImportMap<'db>>,
    pub(crate) scopes: Cow<'a, BodyScopes<'db>>,
    pub(crate) constants: Arc<BodyConstants<'db>>,
    pub(crate) switches: SwitchCoverage<'db>,
    pub(crate) skeleton: Arc<vlie_hir::flow::FlowSkeleton<'db>>,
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
        let fim = vlie_resolve::file_import_map(db, sf);
        let switches = SwitchCoverage::of_body(db, func, bwsm, infer);
        let is_enhanced = |switch| switches.expected_exhaustive.contains(&switch);
        let facts = vlie_resolve::SwitchFacts::new(func, &is_enhanced);
        let constants = vlie_resolve::constant::body_constants_with(db, func, bwsm, &facts);
        let scopes = vlie_resolve::completion::scopes_in_force(db, &fim, func, bwsm, &is_enhanced);
        Self {
            fim,
            scopes,
            constants,
            switches,
            skeleton: vlie_hir::flow::flow_skeleton(db, func),
        }
    }

    /// The graph of `body` from these inputs.
    pub(crate) fn graph(&self, body: &vlie_hir::Body<'db>) -> Cfg<'db> {
        crate::builder::cfg_with_targets(body, &self.scopes, &self.constants, &self.switches, self.skeleton.jump_targets())
    }

    fn into_owned(self) -> JavaInputs<'db, 'db> {
        JavaInputs {
            fim: self.fim,
            scopes: Cow::Owned(self.scopes.into_owned()),
            constants: self.constants,
            switches: self.switches,
            skeleton: self.skeleton,
        }
    }
}

impl<'db> KotlinInputs<'db> {
    pub(crate) fn gather(
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        bwsm: &BodyWithSourceMap<'db>,
        infer: &InferenceResult<'db>,
    ) -> Self {
        let mut exhaustive = FxHashSet::default();
        let mut missing_cases = Vec::new();
        for &(when, coverage) in infer.when_coverage() {
            match coverage {
                WhenCoverage::Exhaustive => {
                    exhaustive.insert(when);
                }
                WhenCoverage::Missing { finite } => missing_cases.push((when, finite)),
                WhenCoverage::Unknown => {}
            }
        }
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
        Self {
            exhaustive,
            missing_cases,
            dead_normal_exits: infer.dead_normal_exits().iter().copied().collect(),
            skeleton: Some(vlie_hir::flow::flow_skeleton(db, func)),
            value_callees,
        }
    }
}

/// Build the control-flow graph of `func`'s lowered body `bwsm` in `file`
/// using the same language-specific inputs as `flow_diagnostics`.
pub fn body_cfg<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    file: SourceFile,
    bwsm: &BodyWithSourceMap<'db>,
    infer: &InferenceResult<'db>,
) -> Cfg<'db> {
    match file.language(db) {
        vlie_common::Language::Java => {
            JavaInputs::gather(db, func, file, bwsm, infer).graph(&bwsm.body)
        }
        vlie_common::Language::Kotlin | vlie_common::Language::KotlinScript => {
            let inputs = KotlinInputs::gather(db, func, bwsm, infer);
            kotlin_body_cfg(bwsm, infer, &inputs)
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
) -> Cfg<'db> {
    crate::builder::kotlin_cfg(
        bwsm,
        &|assignment, b| match infer.compound_assign_operator(assignment) {
            Some(vlie_hir::CompoundAssignOperator::Assign) => false,
            Some(vlie_hir::CompoundAssignOperator::Value) => true,
            // A plain assignment writes unless inference made it a call.
            None => {
                matches!(bwsm.body.exprs[assignment], Expr::Assign { .. })
                    || bwsm.body.bindings[b].is_mutable
            }
        },
        &|lambda| infer.is_called_in_place(lambda),
        &|lambda| infer.nonlocal_loop_jumps(lambda).to_vec(),
        inputs,
    )
}

/// One function body with the inputs its flow passes read.
pub struct FlowBody<'db> {
    body_base: rowan::TextSize,
    bwsm: Arc<BodyWithSourceMap<'db>>,
    infer: Arc<InferenceResult<'db>>,
    /// `None` for a Kotlin body.
    java: Option<JavaInputs<'db, 'db>>,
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
        let infer = vlie_infer::inference(db, func);
        let java = match sf.language(db) {
            vlie_common::Language::Java => {
                Some(JavaInputs::gather(db, func, sf, &bwsm, &infer).into_owned())
            }
            vlie_common::Language::Kotlin | vlie_common::Language::KotlinScript => None,
            _ => return None,
        };
        let kotlin = if java.is_none() {
            KotlinInputs::gather(db, func, &bwsm, &infer)
        } else {
            KotlinInputs::default()
        };
        Some(Self {
            body_base: vlie_hir::body_base_offset(db, func),
            bwsm,
            infer,
            java,
            kotlin,
        })
    }

    pub(crate) fn is_kotlin(&self) -> bool {
        self.java.is_none()
    }

    pub(crate) fn bwsm(&self) -> &BodyWithSourceMap<'db> {
        &self.bwsm
    }

    pub(crate) fn infer(&self) -> &InferenceResult<'db> {
        &self.infer
    }

    pub(crate) fn scopes(&self) -> &BodyScopes<'db> {
        match &self.java {
            Some(java) => &java.scopes,
            None => &self.bwsm.scopes,
        }
    }

    /// The body's control-flow graph.
    pub fn graph(&self) -> Cfg<'db> {
        match &self.java {
            Some(java) => java.graph(&self.bwsm.body),
            None => kotlin_body_cfg(&self.bwsm, &self.infer, &self.kotlin),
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
    pub fn java_capture_diagnostics(&self, graph: &Cfg<'db>) -> Vec<vlie_common::Diagnostic> {
        let mut diagnostics = Vec::new();
        if let Some(java) = &self.java {
            crate::flow::collect_effectively_final_captures(
                &self.bwsm,
                &java.scopes,
                graph,
                &crate::not_effectively_final(graph),
                &mut diagnostics,
            );
        }
        diagnostics
            .into_iter()
            .map(|d| vlie_hir::diagnostic_at(d, self.body_base))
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
