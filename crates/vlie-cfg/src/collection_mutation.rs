// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Collection-mutation flow analysis for Java and Kotlin bodies.
//!
//! Identifies locals and parameters of `List`, `Set`, or `Map` types (including
//! subtypes such as `ArrayList`, `HashSet`, `HashMap`, and `Mutable*`) and
//! determines which of them receive mutating calls or mutating operators on
//! reachable paths (read-only versus `Mutable*` candidates).

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_def::ClassViewKey;
use vlie_hir::{
    BinaryOp, BindingId, Body, BodyScopes, CompoundAssignOperator, DefKind, Expr, ExprId,
    FunctionLoc, InferenceResult, InnerClass, function_body, inner_class_bodies,
};
use vlie_infer::{inference, parameterized_supertypes};
use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_types::{Type, TypeKind};

use crate::cfg::{Cfg, CfgOp};
use crate::flow_body::FlowBody;
use crate::reachability::reachable_blocks;

/// Standard collection family tracked by [`collection_mutation_analysis`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CollectionKind {
    /// `java.util.List`, `kotlin.collections.List`, `kotlin.collections.MutableList`,
    /// or a subtype.
    List,
    /// `java.util.Set`, `kotlin.collections.Set`, `kotlin.collections.MutableSet`,
    /// or a subtype.
    Set,
    /// `java.util.Map`, `kotlin.collections.Map`, `kotlin.collections.MutableMap`,
    /// or a subtype.
    Map,
}

/// Result of collection-mutation analysis for a function or initializer body.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CollectionMutationResult<'db> {
    /// Every local or parameter of the body whose inferred type is a `List`,
    /// `Set`, or `Map` (or subtype thereof), mapped to its [`CollectionKind`].
    pub collection_locals: FxHashMap<BindingId<'db>, CollectionKind>,
    /// Subset of [`Self::collection_locals`] that receive at least one mutating
    /// call or mutating operator on a reachable path (including inside loops,
    /// `try`/`finally`, lambdas, and Java inner/anonymous classes).
    pub mutated_locals: FxHashSet<BindingId<'db>>,
}

impl<'db> CollectionMutationResult<'db> {
    /// Whether `binding` has at least one mutating call or operator.
    pub fn is_mutated(&self, binding: BindingId<'db>) -> bool {
        self.mutated_locals.contains(&binding)
    }

    /// Whether `binding` is a tracked collection local with no mutating calls
    /// (a read-only `List`/`Set`/`Map` candidate).
    pub fn is_read_only_candidate(&self, binding: BindingId<'db>) -> bool {
        self.collection_locals.contains_key(&binding) && !self.mutated_locals.contains(&binding)
    }
}

/// Which locals of a `List`/`Set`/`Map` type in the Java or Kotlin body `func`
/// have mutating calls (read-only versus `Mutable*` candidates).
///
/// Empty for a declaration without a body or a file in another language.
// SAFETY: `unsafe(non_salsa_values)` suppresses the generated `SalsaValue`
// retention check for this query's output. The blocker is `BindingId`, a
// `la_arena::Idx<T>`, which is a `u32` plus `PhantomData` and carries no
// database-lifetime borrow.
#[salsa::tracked(returns(clone), lru = 128, unsafe(non_salsa_values))]
pub fn collection_mutation_analysis<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Arc<CollectionMutationResult<'db>> {
    let Some(flow_body) = FlowBody::prepare(db, func) else {
        return Arc::default();
    };
    let graph = flow_body.graph();
    let bwsm = flow_body.bwsm();
    let infer = flow_body.infer();
    let view = ClassViewKey::of_file(db, func.file(db));

    let mut collection_locals = FxHashMap::default();
    for (binding, _) in bwsm.body.bindings.iter() {
        let Some(&ty) = infer.binding_types.get(binding) else {
            continue;
        };
        if let Some(kind) = classify_collection_type(db, view, ty) {
            collection_locals.insert(binding, kind);
        }
    }

    if collection_locals.is_empty() {
        return Arc::default();
    }

    let mut mutated_locals = FxHashSet::default();
    collect_mutations_in_cfg(
        db,
        &graph,
        &flow_body,
        &collection_locals,
        &mut mutated_locals,
    );

    if !flow_body.is_kotlin() {
        collect_mutations_in_inner_classes(
            db,
            func,
            &bwsm.body,
            &collection_locals,
            &mut mutated_locals,
        );
    }

    Arc::new(CollectionMutationResult {
        collection_locals,
        mutated_locals,
    })
}

pub(crate) fn set_lru_capacity(db: &mut dyn Db, cap: usize) {
    collection_mutation_analysis::set_lru_capacity(db, cap);
}

fn classify_collection_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
) -> Option<CollectionKind> {
    if let Some(kind) = direct_collection_kind(db, ty) {
        return Some(kind);
    }
    for sup in parameterized_supertypes(db, view, ty).iter() {
        if let Some(kind) = direct_collection_kind(db, *sup) {
            return Some(kind);
        }
    }
    None
}

fn direct_collection_kind<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<CollectionKind> {
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => type_id_collection_kind(db, *base),
        TypeKind::Intersection(parts) => parts
            .iter()
            .find_map(|part| direct_collection_kind(db, *part)),
        _ => None,
    }
}

fn is_kotlin_mutable_collection_type(db: &dyn Db, ty: Type<'_>) -> bool {
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => {
            base.is(db, WellKnownType::KotlinMutableList)
                || base.is(db, WellKnownType::KotlinMutableSet)
                || base.is(db, WellKnownType::KotlinMutableMap)
        }
        _ => false,
    }
}

fn type_id_collection_kind(db: &dyn Db, tid: TypeId<'_>) -> Option<CollectionKind> {
    if tid.is(db, WellKnownType::JavaUtilList)
        || tid.is(db, WellKnownType::KotlinList)
        || tid.is(db, WellKnownType::KotlinMutableList)
    {
        Some(CollectionKind::List)
    } else if tid.is(db, WellKnownType::JavaUtilSet)
        || tid.is(db, WellKnownType::KotlinSet)
        || tid.is(db, WellKnownType::KotlinMutableSet)
    {
        Some(CollectionKind::Set)
    } else if tid.is(db, WellKnownType::JavaUtilMap)
        || tid.is(db, WellKnownType::KotlinMap)
        || tid.is(db, WellKnownType::KotlinMutableMap)
    {
        Some(CollectionKind::Map)
    } else {
        None
    }
}

fn collect_mutations_in_cfg<'db>(
    db: &'db dyn Db,
    root: &Cfg<'db>,
    flow_body: &FlowBody<'db>,
    collection_locals: &FxHashMap<BindingId<'db>, CollectionKind>,
    mutated: &mut FxHashSet<BindingId<'db>>,
) {
    let body = &flow_body.bwsm().body;
    let scopes = flow_body.scopes();
    let infer = flow_body.infer();
    let is_kotlin = flow_body.is_kotlin();
    // Pre-collect indexed assignment targets (`c[k] = v`) and mutating Kotlin
    // compound-assignment targets (`c += v` where operator is `Assign`).
    let mut index_write_targets: FxHashSet<ExprId<'db>> = FxHashSet::default();
    let mut mutating_compound_targets: FxHashSet<ExprId<'db>> = FxHashSet::default();
    for (expr_id, expr) in body.exprs.iter() {
        match expr {
            Expr::Assign { target, .. } => {
                if matches!(body.exprs[*target], Expr::Index { .. }) {
                    index_write_targets.insert(*target);
                }
            }
            Expr::CompoundAssign { target, op, .. } => {
                if matches!(body.exprs[*target], Expr::Index { .. }) {
                    index_write_targets.insert(*target);
                } else if is_kotlin
                    && matches!(op, BinaryOp::Add | BinaryOp::Sub)
                    && match infer.compound_assign_operator(expr_id) {
                        Some(CompoundAssignOperator::Assign) => true,
                        Some(CompoundAssignOperator::Value) => false,
                        None => resolve_collection_receiver(body, scopes, infer, *target)
                            .is_some_and(|b| {
                                !body.bindings[b].is_mutable
                                    || infer.binding_types.get(b).is_some_and(|ty| {
                                        is_kotlin_mutable_collection_type(db, *ty)
                                    })
                            }),
                    }
                {
                    mutating_compound_targets.insert(*target);
                }
            }
            _ => {}
        }
    }

    // Walk reachable blocks of `root` and every nested lambda graph reached
    // from a reachable block.
    let mut worklist = vec![root];
    while let Some(graph) = worklist.pop() {
        let reachable = reachable_blocks(graph);
        for block_id in reachable {
            for op in &graph.blocks[block_id].ops {
                match op {
                    CfgOp::Nested(idx) => {
                        worklist.push(&graph.nested[*idx as usize].graph);
                    }
                    CfgOp::Read(binding, read_expr) => {
                        if mutating_compound_targets.contains(read_expr)
                            && collection_locals.contains_key(binding)
                        {
                            mutated.insert(*binding);
                        }
                    }
                    CfgOp::Expr(expr_id) => {
                        if index_write_targets.contains(expr_id)
                            && let Expr::Index { base, .. } = &body.exprs[*expr_id]
                            && let Some(binding) =
                                resolve_collection_receiver(body, scopes, infer, *base)
                            && collection_locals.contains_key(&binding)
                        {
                            mutated.insert(binding);
                            continue;
                        }
                        if let Expr::Call {
                            receiver: Some(recv),
                            method_name,
                            ..
                        } = &body.exprs[*expr_id]
                            && let Some((binding, via_view)) =
                                resolve_receiver_or_view(body, scopes, infer, *recv)
                            && let Some(&kind) = collection_locals.get(&binding)
                            && is_mutating_call(infer, *expr_id, method_name, kind, via_view)
                        {
                            mutated.insert(binding);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

fn collect_mutations_in_inner_classes<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    body: &Body<'db>,
    collection_locals: &FxHashMap<BindingId<'db>, CollectionKind>,
    mutated: &mut FxHashSet<BindingId<'db>>,
) {
    let anon_classes = (0..body.anonymous_classes.len() as u32).map(InnerClass::Anonymous);
    let local_classes = (0..body.local_classes.len() as u32).map(InnerClass::Local);
    for class in anon_classes.chain(local_classes) {
        for method in inner_class_bodies(db, func, class) {
            let method_bwsm = function_body(db, method);
            let method_infer = inference(db, method);
            for (expr_id, expr) in method_bwsm.body.exprs.iter() {
                let Expr::Call {
                    receiver: Some(recv),
                    method_name,
                    ..
                } = expr
                else {
                    continue;
                };
                let Some((binding, via_view)) = resolve_captured_receiver_or_view(
                    func,
                    &method_bwsm.body,
                    &method_infer,
                    *recv,
                ) else {
                    continue;
                };
                let Some(&kind) = collection_locals.get(&binding) else {
                    continue;
                };
                if is_mutating_call(&method_infer, expr_id, method_name, kind, via_view) {
                    mutated.insert(binding);
                }
            }
        }
    }
}

/// Resolve an expression to a local binding in the current body, unwrapping
/// transparent wrappers (`Annotated`, `NotNullAssert`, `Cast`).
fn resolve_collection_receiver<'db>(
    body: &Body<'db>,
    scopes: &BodyScopes<'db>,
    infer: &InferenceResult<'db>,
    mut expr: ExprId<'db>,
) -> Option<BindingId<'db>> {
    loop {
        match &body.exprs[expr] {
            Expr::Annotated { expr: inner, .. }
            | Expr::NotNullAssert(inner)
            | Expr::Cast { expr: inner, .. } => expr = *inner,
            Expr::LocalRef(b) => return Some(*b),
            Expr::Path(path) => {
                if let Some(def) = infer.path_resolutions.get(expr) {
                    return match def.kind {
                        DefKind::Local { binding, .. } => Some(binding),
                        _ => None,
                    };
                }
                if path.segments.len() == 1 {
                    return scopes.local_named(expr, &path.segments[0]);
                }
                return None;
            }
            _ => return None,
        }
    }
}

/// Resolve a receiver expression to a local binding, also unwrapping one or
/// more live collection view / iterator calls (e.g. `list.iterator().remove()`,
/// `list.subList(0, 1).clear()`, `map.keySet().remove(k)`).
fn resolve_receiver_or_view<'db>(
    body: &Body<'db>,
    scopes: &BodyScopes<'db>,
    infer: &InferenceResult<'db>,
    mut expr: ExprId<'db>,
) -> Option<(BindingId<'db>, bool)> {
    let mut via_view = false;
    loop {
        if let Some(b) = resolve_collection_receiver(body, scopes, infer, expr) {
            return Some((b, via_view));
        }
        match &body.exprs[expr] {
            Expr::Annotated { expr: inner, .. }
            | Expr::NotNullAssert(inner)
            | Expr::Cast { expr: inner, .. } => expr = *inner,
            Expr::Call {
                receiver: Some(inner),
                method_name,
                ..
            } if is_view_accessor(method_name) => {
                via_view = true;
                expr = *inner;
            }
            _ => return None,
        }
    }
}

fn resolve_captured_receiver_or_view<'db>(
    owner: FunctionLoc<'db>,
    body: &Body<'db>,
    infer: &InferenceResult<'db>,
    mut expr: ExprId<'db>,
) -> Option<(BindingId<'db>, bool)> {
    let mut via_view = false;
    loop {
        if let Some(def) = infer.path_resolutions.get(expr)
            && let DefKind::Local {
                body_owner,
                binding,
            } = def.kind
            && body_owner == owner
        {
            return Some((binding, via_view));
        }
        match &body.exprs[expr] {
            Expr::Annotated { expr: inner, .. }
            | Expr::NotNullAssert(inner)
            | Expr::Cast { expr: inner, .. } => expr = *inner,
            Expr::Call {
                receiver: Some(inner),
                method_name,
                ..
            } if is_view_accessor(method_name) => {
                via_view = true;
                expr = *inner;
            }
            _ => return None,
        }
    }
}

fn is_view_accessor(name: &str) -> bool {
    matches!(
        name,
        "iterator"
            | "listIterator"
            | "subList"
            | "keySet"
            | "values"
            | "entrySet"
            | "descendingSet"
            | "descendingMap"
            | "headSet"
            | "tailSet"
            | "subSet"
            | "headMap"
            | "tailMap"
            | "subMap"
            | "reversed"
    )
}

fn is_mutating_call<'db>(
    infer: &InferenceResult<'db>,
    call_expr: ExprId<'db>,
    method_name: &str,
    kind: CollectionKind,
    via_view: bool,
) -> bool {
    // When call resolution succeeded, require that it resolved to a callable
    // (function/method), not e.g. a shadowing non-method target.
    if let Some(def) = infer.call_resolutions.get(call_expr)
        && !matches!(def.kind, DefKind::Function(_))
    {
        return false;
    }

    if via_view {
        return is_collection_or_iterator_mutator(method_name);
    }

    match kind {
        CollectionKind::List => is_list_mutator(method_name),
        CollectionKind::Set => is_set_mutator(method_name),
        CollectionKind::Map => is_map_mutator(method_name),
    }
}

fn is_collection_or_iterator_mutator(name: &str) -> bool {
    is_list_mutator(name) || is_map_mutator(name)
}

fn is_list_mutator(name: &str) -> bool {
    matches!(
        name,
        "add"
            | "addAll"
            | "addFirst"
            | "addLast"
            | "remove"
            | "removeAll"
            | "removeFirst"
            | "removeLast"
            | "removeAt"
            | "removeIf"
            | "retainAll"
            | "clear"
            | "set"
            | "replaceAll"
            | "sort"
            | "sortBy"
            | "sortByDescending"
            | "sortWith"
            | "reverse"
            | "shuffle"
            | "fill"
            | "ensureCapacity"
            | "trimToSize"
            | "plusAssign"
            | "minusAssign"
            | "pop"
            | "push"
            | "poll"
            | "pollFirst"
            | "pollLast"
            | "offer"
            | "offerFirst"
            | "offerLast"
    )
}

fn is_set_mutator(name: &str) -> bool {
    matches!(
        name,
        "add"
            | "addAll"
            | "addFirst"
            | "addLast"
            | "remove"
            | "removeAll"
            | "removeFirst"
            | "removeLast"
            | "removeIf"
            | "retainAll"
            | "clear"
            | "plusAssign"
            | "minusAssign"
            | "pollFirst"
            | "pollLast"
    )
}

fn is_map_mutator(name: &str) -> bool {
    matches!(
        name,
        "put"
            | "putAll"
            | "putFirst"
            | "putLast"
            | "putIfAbsent"
            | "remove"
            | "clear"
            | "replace"
            | "replaceAll"
            | "compute"
            | "computeIfAbsent"
            | "computeIfPresent"
            | "merge"
            | "set"
            | "getOrPut"
            | "plusAssign"
            | "minusAssign"
            | "pollFirstEntry"
            | "pollLastEntry"
    )
}
