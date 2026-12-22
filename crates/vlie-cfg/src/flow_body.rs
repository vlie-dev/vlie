// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A function body prepared for its flow passes, so a caller can time one pass
//! at a time.
//!
//! `flow_diagnostics` builds a body's graph from inputs other queries compute:
//! the lowered body, its inference result and, for Java, the scope tree in
//! force, the constants and the switches that complete only through their
//! arms. [`FlowBody::prepare`] gathers those inputs once, and the methods run
//! the passes the diagnostics query runs, each over a graph built from them,
//! so a benchmark measures a pass and not the queries beneath it.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use vlie_hir::{
    BodyScopes, BodyWithSourceMap, ExprId, FunctionLoc, InferenceResult, function_body,
};
use vlie_resolve::constant::BodyConstants;
use vlie_salsa::Db;

use crate::{Cfg, DefiniteAssignmentResult, LivenessResult, UnreachableResult};

/// The inputs of a Java graph beyond the body.
struct JavaInputs<'db> {
    scopes: BodyScopes<'db>,
    constants: Arc<BodyConstants<'db>>,
    expected_exhaustive: FxHashSet<ExprId<'db>>,
}

/// One function body with the inputs its flow passes read.
pub struct FlowBody<'db> {
    bwsm: Arc<BodyWithSourceMap<'db>>,
    infer: Arc<InferenceResult<'db>>,
    /// `None` for a Kotlin body.
    java: Option<JavaInputs<'db>>,
}

impl<'db> FlowBody<'db> {
    /// The body of `func` with its flow inputs, or `None` for a function in a
    /// file that is neither Java nor Kotlin.
    pub fn prepare(db: &'db dyn Db, func: FunctionLoc<'db>) -> Option<Self> {
        let sf = db.lookup_file(func.file(db))?;
        let bwsm = function_body(db, func);
        let infer = vlie_infer::inference(db, func);
        let java = match sf.language(db) {
            vlie_common::Language::Java => {
                let fim = vlie_resolve::file_import_map(db, sf);
                let expected_exhaustive = crate::expected_exhaustive_switches(
                    db,
                    vlie_def::ClassViewKey::of_file(db, func.file(db)),
                    &bwsm.body,
                    &infer,
                );
                Some(JavaInputs {
                    scopes: vlie_resolve::completion::scopes_in_force(db, &fim, func, &bwsm)
                        .into_owned(),
                    constants: vlie_resolve::constant::body_constants(db, func),
                    expected_exhaustive,
                })
            }
            vlie_common::Language::Kotlin | vlie_common::Language::KotlinScript => None,
            _ => return None,
        };
        Some(Self { bwsm, infer, java })
    }

    /// Whether the body is Kotlin.
    pub fn is_kotlin(&self) -> bool {
        self.java.is_none()
    }

    /// The body's control-flow graph.
    pub fn graph(&self) -> Cfg<'db> {
        match &self.java {
            Some(java) => crate::cfg(
                &self.bwsm.body,
                &java.scopes,
                &java.constants,
                &java.expected_exhaustive,
            ),
            None => crate::builder::kotlin_body_cfg(&self.bwsm, &self.infer),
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

    /// Liveness over `graph` for every local.
    pub fn liveness(&self, graph: &Cfg<'db>) -> LivenessResult<'db> {
        crate::liveness(graph, |_| true)
    }

    /// The code `graph` cannot reach.
    pub fn reachability(&self, graph: &Cfg<'db>) -> UnreachableResult<'db> {
        crate::unreachable_code(graph)
    }
}
