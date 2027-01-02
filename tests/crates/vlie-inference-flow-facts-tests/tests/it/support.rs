// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Small builders of places, expressions, and flows without a body.

use std::sync::Arc;

use la_arena::{Idx, RawIdx};
use rustc_hash::FxHashSet;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{BindingId, Body, Expr, ExprId, Stmt, flow::FlowSkeleton};
use vlie_inference_flow_facts::{InferenceFlow, NarrowTarget, Narrowing};
use vlie_salsa::Db;

/// The local variable with the given number.
pub fn binding<'db>(index: u32) -> BindingId<'db> {
    Idx::from_raw(RawIdx::from_u32(index))
}

/// The expression with the given number.
pub fn expr<'db>(index: u32) -> ExprId<'db> {
    Idx::from_raw(RawIdx::from_u32(index))
}

/// The place of the local variable with the given number.
pub fn local<'db>(index: u32) -> NarrowTarget<'db> {
    NarrowTarget::Local(binding(index))
}

/// The property `name` read through `receiver`.
pub fn member<'db>(receiver: &NarrowTarget<'db>, name: &str) -> NarrowTarget<'db> {
    NarrowTarget::qualified(receiver.clone(), [name.into()])
}

/// The places a piece of code writes.
pub fn writes<'db, const N: usize>(
    places: [&NarrowTarget<'db>; N],
) -> FxHashSet<NarrowTarget<'db>> {
    places.into_iter().cloned().collect()
}

/// A flow at the entry of a body without structure.
pub fn flow(db: &dyn Db) -> InferenceFlow<'_> {
    InferenceFlow::with_skeleton(db, ClassViewKey::POOL, Arc::new(FlowSkeleton::default()))
}

/// The facts in force about the value `place` holds, in the order the flow
/// learned them.
pub fn known<'db>(flow: &InferenceFlow<'db>, place: &NarrowTarget<'db>) -> Vec<Narrowing<'db>> {
    let value = flow.representative(place);
    flow.facts()
        .filter(|(target, _)| *target == value)
        .map(|(_, fact)| fact)
        .collect()
}

/// A Kotlin body built one expression at a time, whose structure a flow
/// follows.
#[derive(Default)]
pub struct Structure<'db> {
    body: Body<'db>,
}

impl<'db> Structure<'db> {
    pub fn add(&mut self, expr: Expr<'db>) -> ExprId<'db> {
        self.body.exprs.alloc(expr)
    }

    /// The call `f(args)`.
    pub fn call(&mut self, args: &[ExprId<'db>]) -> ExprId<'db> {
        self.add(Expr::Call {
            receiver: None,
            method_name: "f".into(),
            args: args.into(),
            arg_names: Box::default(),
            type_args: Box::default(),
            outer: None,
        })
    }

    /// The function literal `{ body }`.
    pub fn lambda(&mut self, body: ExprId<'db>) -> ExprId<'db> {
        self.add(Expr::Lambda {
            params: Box::default(),
            param_types: Box::default(),
            return_type: None,
            body,
            label: None,
            signature: None,
        })
    }

    pub fn block(&mut self, exprs: &[ExprId<'db>]) -> ExprId<'db> {
        let stmts = exprs
            .iter()
            .map(|&expr| self.body.stmts.alloc(Stmt::Expr(expr)))
            .collect();
        self.add(Expr::Block {
            stmts,
            tail: None,
            label: None,
        })
    }

    /// The flow at the entry of the body that evaluates `root`.
    pub fn flow(mut self, db: &'db dyn Db, root: ExprId<'db>) -> InferenceFlow<'db> {
        self.body.body_expr = Some(root);
        let skeleton = FlowSkeleton::of_raw_body(&self.body, true);
        InferenceFlow::with_skeleton(db, ClassViewKey::POOL, Arc::new(skeleton))
    }
}
