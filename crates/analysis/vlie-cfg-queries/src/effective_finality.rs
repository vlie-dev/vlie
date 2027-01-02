// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which locals of a Java body aren't effectively final (JLS 4.12.4), the
//! classes declared in the body included.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use vlie_core::Language;
use vlie_hir_queries::{
    BindingId, Body, BodyWithSourceMap, CompoundAssignOperator, DefKind, Expr, ExprId, FunctionLoc,
    InferenceResult, InnerClass, ResourceClose, function_body,
};
use vlie_inference_bodies::inference;
use vlie_salsa::Db;

use crate::Cfg;
use crate::flow::{expr_range, unannotated};

/// A use of a local by a method of a class its body declares.
pub(crate) struct CapturedUse<'db> {
    pub(crate) binding: BindingId<'db>,
    pub(crate) is_write: bool,
    /// Whether this read is a try-with-resources resource variable (`try (r)`),
    /// which `try_resources::collect_resource_variables` diagnoses with J21010
    /// instead of J21007.
    pub(crate) is_try_resource: bool,
    pub(crate) range: Option<rowan::TextRange>,
    /// The expression that creates the class, where the local must be
    /// definitely assigned.
    pub(crate) creation: Option<ExprId<'db>>,
}

/// Each use of a local of `func` by a body inside one of its anonymous and
/// local classes, a member's or that of a class nested in it at any depth.
/// Each such body's own inference resolves its names, a captured local
/// resolving to a local of `func`.
pub(crate) fn inner_class_uses<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
) -> Vec<CapturedUse<'db>> {
    let is_kotlin = db
        .lookup_file(func.file(db))
        .is_some_and(|sf| sf.language(db).is_kotlin());
    let mut uses = Vec::new();
    for (class, creation) in declared_classes(bwsm) {
        for method in vlie_hir_queries::inner_class_bodies(db, func, class) {
            let method_body = function_body(db, method);
            let infer = inference(db, method);
            let written = write_targets(&method_body.body, &infer, is_kotlin);
            let try_resources: FxHashSet<ExprId<'db>> = method_body
                .source_map
                .resource_close_targets()
                .filter_map(|close| match close {
                    ResourceClose::Expression(expr) => Some(*expr),
                    ResourceClose::Declared(_) => None,
                })
                .collect();
            for (expr, def) in infer.path_resolutions.iter() {
                let DefKind::Local {
                    body_owner,
                    binding,
                } = &def.kind
                else {
                    continue;
                };
                if *body_owner != func {
                    continue;
                }
                uses.push(CapturedUse {
                    binding: *binding,
                    is_write: written.contains(&expr),
                    is_try_resource: try_resources.contains(&expr),
                    range: expr_range(&method_body.source_map, expr).and_then(|range| {
                        Some(range + vlie_hir_queries::body_offset_in_ancestor(db, method, func)?)
                    }),
                    creation,
                });
            }
        }
    }
    uses
}

/// Every class declared in the body, with the expression where it is created
/// or declared.
fn declared_classes<'db>(bwsm: &BodyWithSourceMap<'db>) -> Vec<(InnerClass, Option<ExprId<'db>>)> {
    let mut classes = Vec::new();
    for (i, anon) in (0..).zip(bwsm.body.anonymous_classes.iter()) {
        let creation = anon
            .declaration_site
            .as_ref()
            .and_then(|ptr| bwsm.source_map.expr_for_source(ptr).copied());
        classes.push((InnerClass::Anonymous(i), creation));
    }
    for (i, local) in (0..).zip(bwsm.body.local_classes.iter()) {
        let mut root = local;
        for _ in 0..bwsm.body.local_classes.len() {
            let Some(parent) = root
                .parent_local_index
                .and_then(|p| bwsm.body.local_classes.get(p as usize))
            else {
                break;
            };
            root = parent;
        }
        // A member type of an anonymous class is declared where that class is
        // created.
        let site = match root.parent_anonymous_index {
            Some(a) => bwsm
                .body
                .anonymous_classes
                .get(a as usize)
                .and_then(|anon| anon.declaration_site.clone()),
            None => Some(root.declaration_site.clone()),
        };
        let declaration = site.and_then(|s| bwsm.source_map.expr_for_source(&s).copied());
        classes.push((InnerClass::Local(i), declaration));
    }
    classes
}

/// The expressions of `body` an assignment, increment or decrement writes.
/// Kotlin mutating compound-assignment calls (`plusAssign`/`minusAssign`) do
/// not rebind the target variable and are excluded.
fn write_targets<'db>(
    body: &Body<'db>,
    infer: &InferenceResult<'db>,
    is_kotlin: bool,
) -> FxHashSet<ExprId<'db>> {
    body.exprs
        .iter()
        .filter_map(|(expr_id, expr)| {
            if is_kotlin
                && infer.compound_assign_operator(expr_id) == Some(CompoundAssignOperator::Assign)
            {
                return None;
            }
            let target = match expr {
                Expr::Assign { target, .. }
                | Expr::CompoundAssign { target, .. }
                | Expr::PreIncrement { target }
                | Expr::PreDecrement { target }
                | Expr::PostIncrement { target }
                | Expr::PostDecrement { target } => *target,
                _ => return None,
            };
            Some(unannotated(body, target))
        })
        .collect()
}

/// The one judgement of which locals of a Java body aren't effectively final
/// (JLS 4.12.4), read by the capture checks and by
/// [`not_effectively_final_locals`].
pub(crate) struct Reassigned<'db> {
    /// Those [`crate::not_effectively_final`] finds in the body's graph and
    /// its lambdas'. The lambda and resource-variable checks report these:
    /// for a local only a class in the body assigns, javac reports the
    /// assignment alone.
    pub(crate) in_body: FxHashSet<BindingId<'db>>,
    /// `in_body` and those a class declared in the body assigns: every local
    /// that isn't effectively final.
    pub(crate) anywhere: FxHashSet<BindingId<'db>>,
}

impl<'db> Reassigned<'db> {
    /// The judgement over a body's `graph` and the `uses`
    /// [`inner_class_uses`] finds in its classes.
    pub(crate) fn new(graph: &Cfg<'db>, uses: &[CapturedUse<'db>]) -> Self {
        let in_body = crate::not_effectively_final(graph);
        let mut anywhere = in_body.clone();
        anywhere.extend(uses.iter().filter(|u| u.is_write).map(|u| u.binding));
        Self { in_body, anywhere }
    }
}

/// The locals of the Java body `func` reassigned in `func` itself or its
/// lambdas (`Reassigned::in_body`), excluding assignments inside classes
/// declared in `func`.
// SAFETY: `unsafe(non_salsa_values)` suppresses the generated `SalsaValue`
// retention check for this query's output. The blocker is `BindingId`, a
// `la_arena::Idx<T>`, a foreign type Salsa does not implement the trait for,
// which the orphan rule keeps this crate from doing. An `Idx<T>` is a `u32`
// plus a `PhantomData<fn() -> T>` and holds no `T`, so it carries no
// database-lifetime borrow.
#[salsa::tracked(returns(clone), lru = 128, unsafe(non_salsa_values))]
pub(crate) fn reassigned_in_body<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Arc<FxHashSet<BindingId<'db>>> {
    let Some(sf) = db.lookup_file(func.file(db)) else {
        return Arc::default();
    };
    if sf.language(db) != Language::Java {
        return Arc::default();
    }
    if function_body(db, func).body.body_expr.is_none() {
        return Arc::default();
    }
    let Some(graph) = crate::body_flow_graph(db, func) else {
        return Arc::default();
    };
    Arc::new(crate::not_effectively_final(&graph))
}

/// The locals and parameters of the Java body `func` that aren't effectively
/// final (JLS 4.12.4), an assignment in a lambda or in a class declared in the
/// body included. A `final` local
/// is judged like any other, so a caller reads the declared modifier from
/// its binding. Empty for a body in another language and for a declaration
/// with no body.
// SAFETY: `unsafe(non_salsa_values)` suppresses the generated `SalsaValue`
// retention check for this query's output. The blocker is `BindingId`, a
// `la_arena::Idx<T>`, a foreign type Salsa does not implement the trait for,
// which the orphan rule keeps this crate from doing. An `Idx<T>` is a `u32`
// plus a `PhantomData<fn() -> T>` and holds no `T`, so it carries no
// database-lifetime borrow.
#[salsa::tracked(returns(clone), lru = 128, unsafe(non_salsa_values))]
pub fn not_effectively_final_locals<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Arc<FxHashSet<BindingId<'db>>> {
    let Some(sf) = db.lookup_file(func.file(db)) else {
        return Arc::default();
    };
    if sf.language(db) != Language::Java {
        return Arc::default();
    }
    let bwsm = function_body(db, func);
    if bwsm.body.body_expr.is_none() {
        return Arc::default();
    }
    let in_body = reassigned_in_body(db, func);
    let uses = inner_class_uses(db, func, &bwsm);
    if !uses.iter().any(|u| u.is_write) {
        return in_body;
    }
    let mut anywhere = (*in_body).clone();
    anywhere.extend(uses.iter().filter(|u| u.is_write).map(|u| u.binding));
    Arc::new(anywhere)
}

pub(crate) fn set_lru_capacity(db: &mut dyn Db, cap: usize) {
    reassigned_in_body::set_lru_capacity(db, cap);
    not_effectively_final_locals::set_lru_capacity(db, cap);
}
