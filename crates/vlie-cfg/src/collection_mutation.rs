// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Collection-mutation flow analysis for Java and Kotlin bodies.
//!
//! Identifies locals and parameters of `List`, `Set`, or `Map` types (including
//! subtypes such as `ArrayList`, `HashSet`, `HashMap`, and `Mutable*`) and
//! determines which of them receive resolved mutating calls or mutating
//! operators on reachable paths (read-only versus `Mutable*` candidates).

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_def::{ClassViewKey, type_decl_in};
use vlie_hir::{
    BindingId, Body, BodyScopes, CompoundAssignOperator, DefKind, Expr, ExprId, FunctionLoc,
    InferenceResult, InnerClass, MemberId, inner_class_bodies,
};
use vlie_infer::parameterized_supertypes;
use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_types::{Nullability, Type, TypeKind};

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
    /// Subset of [`Self::collection_locals`] that receive at least one resolved
    /// mutating call or mutating operator on a reachable path (including inside
    /// loops, `try`/`finally`, lambdas, and Java inner/anonymous classes).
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
        view,
        &graph,
        &flow_body,
        &collection_locals,
        &mut mutated_locals,
    );

    if !flow_body.is_kotlin() {
        collect_mutations_in_inner_classes(
            db,
            view,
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
    // Walk import-resolved source supertypes (bounded worklist with cycle guard)
    // so source subtypes extending imported or default-imported collection
    // interfaces are classified as well.
    let mut worklist = Vec::new();
    collect_applied_bases(db, ty, &mut worklist);
    let mut visited = FxHashSet::default();
    while let Some(tid) = worklist.pop() {
        if !visited.insert(tid) {
            continue;
        }
        if let Some(kind) = type_id_collection_kind(db, tid) {
            return Some(kind);
        }
        if let Some(superclass) = vlie_resolve::resolved_superclass(db, tid) {
            worklist.push(superclass);
        }
        worklist.extend(vlie_resolve::resolved_interfaces(db, tid).iter().copied());
    }
    None
}

fn collect_applied_bases<'db>(db: &'db dyn Db, ty: Type<'db>, out: &mut Vec<TypeId<'db>>) {
    let mut worklist = vec![ty];
    let mut visited = FxHashSet::default();
    while let Some(current) = worklist.pop() {
        if !visited.insert(current) {
            continue;
        }
        match current.kind(db) {
            TypeKind::Applied { base, .. } => out.push(*base),
            TypeKind::Intersection(parts) => {
                for part in parts.iter().rev() {
                    worklist.push(*part);
                }
            }
            _ => {}
        }
    }
}

/// Iteratively classify `ty` (including nested intersection types) without
/// recursion, using a cycle-guarded worklist (`REQ-9889`).
fn direct_collection_kind<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<CollectionKind> {
    let mut worklist = vec![ty];
    let mut visited = FxHashSet::default();
    while let Some(current) = worklist.pop() {
        if !visited.insert(current) {
            continue;
        }
        match current.kind(db) {
            TypeKind::Applied { base, .. } => {
                if let Some(kind) = type_id_collection_kind(db, *base) {
                    return Some(kind);
                }
            }
            TypeKind::Intersection(parts) => {
                for part in parts.iter().rev() {
                    worklist.push(*part);
                }
            }
            _ => {}
        }
    }
    None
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

/// Whether `owner` is a collection/iterator/view type (or subtype thereof) or a
/// Kotlin `kotlin.collections` extension facade.
fn is_collection_or_iterator_owner<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
) -> bool {
    if is_direct_collection_or_iterator_tid(db, owner) {
        return true;
    }
    let fqn = owner.fqn(db);
    if fqn.package.as_str() == "kotlin.collections" {
        return true;
    }
    let ty = Type::new(
        db,
        TypeKind::Applied {
            base: owner,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    if parameterized_supertypes(db, view, ty).iter().any(|sup| {
        matches!(sup.kind(db), TypeKind::Applied { base, .. } if is_direct_collection_or_iterator_tid(db, *base))
    }) {
        return true;
    }
    let mut worklist = vec![owner];
    let mut visited = FxHashSet::default();
    while let Some(tid) = worklist.pop() {
        if !visited.insert(tid) {
            continue;
        }
        if is_direct_collection_or_iterator_tid(db, tid) {
            return true;
        }
        if let Some(superclass) = vlie_resolve::resolved_superclass(db, tid) {
            worklist.push(superclass);
        }
        worklist.extend(vlie_resolve::resolved_interfaces(db, tid).iter().copied());
    }
    false
}

fn is_direct_collection_or_iterator_tid(db: &dyn Db, tid: TypeId<'_>) -> bool {
    tid.is(db, WellKnownType::JavaUtilCollection)
        || tid.is(db, WellKnownType::JavaUtilList)
        || tid.is(db, WellKnownType::JavaUtilSet)
        || tid.is(db, WellKnownType::JavaUtilMap)
        || tid.is(db, WellKnownType::JavaUtilIterator)
        || tid.is(db, WellKnownType::JavaUtilListIterator)
        || tid.is(db, WellKnownType::KotlinCollection)
        || tid.is(db, WellKnownType::KotlinMutableCollection)
        || tid.is(db, WellKnownType::KotlinList)
        || tid.is(db, WellKnownType::KotlinMutableList)
        || tid.is(db, WellKnownType::KotlinSet)
        || tid.is(db, WellKnownType::KotlinMutableSet)
        || tid.is(db, WellKnownType::KotlinMap)
        || tid.is(db, WellKnownType::KotlinMutableMap)
        || tid.is(db, WellKnownType::KotlinIterator)
        || tid.is(db, WellKnownType::KotlinMutableIterator)
        || tid.is(db, WellKnownType::KotlinListIterator)
        || tid.is(db, WellKnownType::KotlinMutableListIterator)
}

fn collect_mutations_in_cfg<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    root: &Cfg<'db>,
    flow_body: &FlowBody<'db>,
    collection_locals: &FxHashMap<BindingId<'db>, CollectionKind>,
    mutated: &mut FxHashSet<BindingId<'db>>,
) {
    let body = &flow_body.bwsm().body;
    let scopes = flow_body.scopes();
    let infer = flow_body.infer();
    let is_kotlin = flow_body.is_kotlin();

    // Pre-collect completed indexed assignment stores (`c[k] = v`) whose
    // operator resolves to a collection `set` operator, and mutating Kotlin
    // compound-assignment targets (`c += v` where inference resolved an
    // `Assign` operator or `plusAssign`/`minusAssign` in `operator_resolutions`).
    let mut index_write_stores: FxHashMap<ExprId<'db>, ExprId<'db>> = FxHashMap::default();
    let mut mutating_compound_targets: FxHashSet<ExprId<'db>> = FxHashSet::default();
    for (expr_id, expr) in body.exprs.iter() {
        match expr {
            Expr::Assign { target, .. } => {
                if let Expr::Index { base, .. } = body.exprs[*target]
                    && has_resolved_collection_operator(db, view, infer, *target, &["set"])
                {
                    index_write_stores.insert(expr_id, base);
                }
            }
            Expr::CompoundAssign { target, .. } => {
                if let Expr::Index { base, .. } = body.exprs[*target] {
                    if has_resolved_collection_operator(db, view, infer, *target, &["set"]) {
                        index_write_stores.insert(expr_id, base);
                    }
                } else if is_kotlin {
                    let is_mutating_compound = match infer.compound_assign_operator(expr_id) {
                        Some(CompoundAssignOperator::Assign) => true,
                        Some(CompoundAssignOperator::Value) => false,
                        None => has_resolved_collection_operator(
                            db,
                            view,
                            infer,
                            expr_id,
                            &["plusAssign", "minusAssign"],
                        ),
                    };
                    if is_mutating_compound {
                        mutating_compound_targets.insert(*target);
                    }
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
                    CfgOp::Store(store_expr) => {
                        if let Some(&base) = index_write_stores.get(store_expr)
                            && let Some(binding) =
                                resolve_collection_receiver(body, scopes, infer, base)
                            && collection_locals.contains_key(&binding)
                        {
                            mutated.insert(binding);
                        }
                    }
                    CfgOp::Expr(expr_id) => {
                        if let Expr::Call {
                            receiver: Some(recv),
                            args,
                            ..
                        } = &body.exprs[*expr_id]
                            && let Some((binding, via_view)) =
                                resolve_receiver_or_view(db, view, body, scopes, infer, *recv)
                            && let Some(&kind) = collection_locals.get(&binding)
                            && is_mutating_call(
                                db,
                                view,
                                infer,
                                *expr_id,
                                args.len(),
                                kind,
                                via_view,
                            )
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
    view: ClassViewKey<'db>,
    func: FunctionLoc<'db>,
    body: &Body<'db>,
    collection_locals: &FxHashMap<BindingId<'db>, CollectionKind>,
    mutated: &mut FxHashSet<BindingId<'db>>,
) {
    let anon_classes = (0..body.anonymous_classes.len() as u32).map(InnerClass::Anonymous);
    let local_classes = (0..body.local_classes.len() as u32).map(InnerClass::Local);
    for class in anon_classes.chain(local_classes) {
        for method in inner_class_bodies(db, func, class) {
            let Some(method_flow) = FlowBody::prepare(db, method) else {
                continue;
            };
            let method_graph = method_flow.graph();
            let method_body = &method_flow.bwsm().body;
            let method_infer = method_flow.infer();
            let mut worklist = vec![&method_graph];
            while let Some(graph) = worklist.pop() {
                for block_id in reachable_blocks(graph) {
                    for op in &graph.blocks[block_id].ops {
                        match op {
                            CfgOp::Nested(idx) => {
                                worklist.push(&graph.nested[*idx as usize].graph);
                            }
                            CfgOp::Expr(expr_id) => {
                                let Expr::Call {
                                    receiver: Some(recv),
                                    args,
                                    ..
                                } = &method_body.exprs[*expr_id]
                                else {
                                    continue;
                                };
                                let Some((binding, via_view)) = resolve_captured_receiver_or_view(
                                    db,
                                    view,
                                    func,
                                    method_body,
                                    method_infer,
                                    *recv,
                                ) else {
                                    continue;
                                };
                                let Some(&kind) = collection_locals.get(&binding) else {
                                    continue;
                                };
                                if is_mutating_call(
                                    db,
                                    view,
                                    method_infer,
                                    *expr_id,
                                    args.len(),
                                    kind,
                                    via_view,
                                ) {
                                    mutated.insert(binding);
                                }
                            }
                            _ => {}
                        }
                    }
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
/// more resolved live collection view / iterator calls (e.g.
/// `list.iterator().remove()`, `list.subList(0, 1).clear()`,
/// `map.keySet().remove(k)`).
fn resolve_receiver_or_view<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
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
                args,
                ..
            } if is_resolved_view_call(db, view, infer, expr, args.len()) => {
                via_view = true;
                expr = *inner;
            }
            _ => return None,
        }
    }
}

fn resolve_captured_receiver_or_view<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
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
                args,
                ..
            } if is_resolved_view_call(db, view, infer, expr, args.len()) => {
                via_view = true;
                expr = *inner;
            }
            _ => return None,
        }
    }
}

fn resolved_member_name<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    member: MemberId<'db>,
) -> Option<vlie_def::Name> {
    let decl = type_decl_in(db, view, member.owner);
    decl.members(db)
        .iter()
        .find(|m| m.member_index == member.index)
        .map(|m| m.name.clone())
}

fn has_resolved_collection_operator<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    infer: &InferenceResult<'db>,
    expr: ExprId<'db>,
    expected_names: &[&str],
) -> bool {
    infer.operator_resolutions_of(expr).any(|def| {
        let DefKind::Function(member) = def.kind else {
            return false;
        };
        if !is_collection_or_iterator_owner(db, view, member.owner) {
            return false;
        }
        resolved_member_name(db, view, member)
            .is_some_and(|name| expected_names.contains(&name.as_str()))
    })
}

fn is_resolved_view_call<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    infer: &InferenceResult<'db>,
    call_expr: ExprId<'db>,
    arg_count: usize,
) -> bool {
    let Some(def) = infer.call_resolutions.get(call_expr) else {
        return false;
    };
    let DefKind::Function(member) = def.kind else {
        return false;
    };
    if !is_collection_or_iterator_owner(db, view, member.owner) {
        return false;
    }
    let Some(name) = resolved_member_name(db, view, member) else {
        return false;
    };
    is_view_accessor_signature(name.as_str(), arg_count)
}

fn is_view_accessor_signature(name: &str, arg_count: usize) -> bool {
    match name {
        "iterator" | "keySet" | "values" | "entrySet" | "descendingSet" | "descendingMap"
        | "reversed" => arg_count == 0,
        "listIterator" => arg_count <= 1,
        "subList" => arg_count == 2,
        "headSet" | "tailSet" | "headMap" | "tailMap" => matches!(arg_count, 1 | 2),
        "subSet" | "subMap" => matches!(arg_count, 2 | 4),
        _ => false,
    }
}

fn is_mutating_call<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    infer: &InferenceResult<'db>,
    call_expr: ExprId<'db>,
    arg_count: usize,
    kind: CollectionKind,
    via_view: bool,
) -> bool {
    let Some(def) = infer.call_resolutions.get(call_expr) else {
        return false;
    };
    let DefKind::Function(member) = def.kind else {
        return false;
    };
    if !is_collection_or_iterator_owner(db, view, member.owner) {
        return false;
    }
    let Some(name) = resolved_member_name(db, view, member) else {
        return false;
    };
    let name = name.as_str();

    if via_view {
        return is_view_mutator_signature(name, arg_count);
    }

    match kind {
        CollectionKind::List => is_list_mutator_signature(name, arg_count),
        CollectionKind::Set => is_set_mutator_signature(name, arg_count),
        CollectionKind::Map => is_map_mutator_signature(name, arg_count),
    }
}

fn is_view_mutator_signature(name: &str, arg_count: usize) -> bool {
    (name == "remove" && arg_count == 0)
        || (name == "set" && arg_count == 1)
        || is_list_mutator_signature(name, arg_count)
        || is_map_mutator_signature(name, arg_count)
}

fn is_list_mutator_signature(name: &str, arg_count: usize) -> bool {
    match name {
        "add" | "addAll" => matches!(arg_count, 1 | 2),
        "addFirst" | "addLast" | "remove" | "removeAll" | "removeAt" | "removeIf" | "retainAll"
        | "replaceAll" | "sortBy" | "sortByDescending" | "sortWith" | "fill" | "ensureCapacity"
        | "plusAssign" | "minusAssign" | "push" | "offer" | "offerFirst" | "offerLast" => {
            arg_count == 1
        }
        "set" => arg_count == 2,
        "sort" | "shuffle" => arg_count <= 1,
        "removeFirst" | "removeLast" | "clear" | "reverse" | "trimToSize" | "pop" | "poll"
        | "pollFirst" | "pollLast" => arg_count == 0,
        _ => false,
    }
}

fn is_set_mutator_signature(name: &str, arg_count: usize) -> bool {
    match name {
        "add" | "addAll" | "addFirst" | "addLast" | "remove" | "removeAll" | "removeIf"
        | "retainAll" | "plusAssign" | "minusAssign" => arg_count == 1,
        "removeFirst" | "removeLast" | "clear" | "pollFirst" | "pollLast" => arg_count == 0,
        _ => false,
    }
}

fn is_map_mutator_signature(name: &str, arg_count: usize) -> bool {
    match name {
        "put" | "putFirst" | "putLast" | "putIfAbsent" | "compute" | "computeIfAbsent"
        | "computeIfPresent" | "set" | "getOrPut" => arg_count == 2,
        "putAll" | "replaceAll" | "plusAssign" | "minusAssign" => arg_count == 1,
        "remove" => matches!(arg_count, 1 | 2),
        "replace" => matches!(arg_count, 2 | 3),
        "merge" => arg_count == 3,
        "clear" | "pollFirstEntry" | "pollLastEntry" => arg_count == 0,
        _ => false,
    }
}
