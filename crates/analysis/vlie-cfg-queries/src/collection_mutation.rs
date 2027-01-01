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
use vlie_core::Language;
use vlie_declaration_index::{ClassViewKey, type_decl_in};
use vlie_hir_queries::{
    BindingId, Body, BodyScopes, BodyWithSourceMap, CompoundAssignOperator, DefKind, Expr, ExprId,
    FunctionLoc, InferenceResult, InnerClass, MemberId, function_body, inner_class_bodies,
};
use vlie_inference_bodies::parameterized_supertypes;
use vlie_item_tree::Name;
use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_type_model::{Nullability, Type, TypeKind};

use crate::flow::unannotated;
use vlie_cfg_model::cfg::{BasicBlockId, Cfg, CfgOp};
use vlie_cfg_model::reachability::reachable_blocks;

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
    /// loops, `try`/`finally`, lambdas, and inner/anonymous classes).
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
    let Some(sf) = db.lookup_file(func.file(db)) else {
        return Arc::default();
    };
    let is_kotlin = match sf.language(db) {
        Language::Java => false,
        Language::Kotlin | Language::KotlinScript => true,
        _ => return Arc::default(),
    };
    let bwsm = function_body(db, func);
    if bwsm.body.body_expr.is_none() {
        return Arc::default();
    }
    let infer = vlie_inference_bodies::inference(db, func);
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

    let Some(graph) = crate::body_flow_graph(db, func) else {
        return Arc::default();
    };

    let has_inner_classes =
        !bwsm.body.anonymous_classes.is_empty() || !bwsm.body.local_classes.is_empty();

    let mut analyzer = MutationAnalyzer {
        db,
        view,
        func,
        is_kotlin,
        collection_locals,
        mutated: FxHashSet::default(),
        owner_is_collection: FxHashMap::default(),
        member_names: FxHashMap::default(),
    };

    let reachable_graphs =
        analyzer.collect_mutations_in_cfg(&graph, &bwsm, &infer, has_inner_classes);

    if has_inner_classes {
        analyzer.collect_mutations_in_inner_classes(&bwsm, &reachable_graphs);
    }

    Arc::new(CollectionMutationResult {
        collection_locals: analyzer.collection_locals,
        mutated_locals: analyzer.mutated,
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
        if let Some(superclass) = vlie_name_resolution::resolved_superclass(db, tid) {
            worklist.push(superclass);
        }
        worklist.extend(
            vlie_name_resolution::resolved_interfaces(db, tid)
                .iter()
                .copied(),
        );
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
fn compute_is_collection_or_iterator_owner<'db>(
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
        if let Some(superclass) = vlie_name_resolution::resolved_superclass(db, tid) {
            worklist.push(superclass);
        }
        worklist.extend(
            vlie_name_resolution::resolved_interfaces(db, tid)
                .iter()
                .copied(),
        );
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

struct MutationAnalyzer<'db> {
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    func: FunctionLoc<'db>,
    is_kotlin: bool,
    collection_locals: FxHashMap<BindingId<'db>, CollectionKind>,
    mutated: FxHashSet<BindingId<'db>>,
    owner_is_collection: FxHashMap<TypeId<'db>, bool>,
    member_names: FxHashMap<MemberId<'db>, Option<Name>>,
}

impl<'db> MutationAnalyzer<'db> {
    fn is_collection_or_iterator_owner(&mut self, owner: TypeId<'db>) -> bool {
        if let Some(&cached) = self.owner_is_collection.get(&owner) {
            return cached;
        }
        let result = compute_is_collection_or_iterator_owner(self.db, self.view, owner);
        self.owner_is_collection.insert(owner, result);
        result
    }

    fn resolved_member_name(&mut self, member: MemberId<'db>) -> Option<&str> {
        let db = self.db;
        let view = self.view;
        self.member_names
            .entry(member)
            .or_insert_with(|| {
                let decl = type_decl_in(db, view, member.owner);
                decl.members(db)
                    .iter()
                    .find(|m| m.member_index == member.index)
                    .map(|m| m.name.clone())
            })
            .as_ref()
            .map(Name::as_str)
    }

    fn collect_operator_mutations(
        &mut self,
        body: &Body<'db>,
        infer: &InferenceResult<'db>,
    ) -> (FxHashMap<ExprId<'db>, ExprId<'db>>, FxHashSet<ExprId<'db>>) {
        // Pre-collect completed indexed assignment stores (`c[k] = v`) whose
        // operator resolves to a collection `set` operator, and mutating Kotlin
        // compound-assignment targets (`c += v` where inference resolved an
        // `Assign` operator or `plusAssign`/`minusAssign` in `operator_resolutions`).
        let mut index_write_stores: FxHashMap<ExprId<'db>, ExprId<'db>> = FxHashMap::default();
        let mut mutating_compound_targets: FxHashSet<ExprId<'db>> = FxHashSet::default();
        for (expr_id, expr) in body.exprs.iter() {
            match expr {
                Expr::Assign { target, .. } => {
                    let target = unannotated(body, *target);
                    if let Expr::Index { base, .. } = body.exprs[target]
                        && self.has_resolved_collection_operator(infer, target, &["set"])
                    {
                        index_write_stores.insert(expr_id, base);
                    }
                }
                Expr::CompoundAssign { target, .. } => {
                    let target = unannotated(body, *target);
                    if let Expr::Index { base, .. } = body.exprs[target] {
                        if self.has_resolved_collection_operator(infer, target, &["set"]) {
                            index_write_stores.insert(expr_id, base);
                        }
                    } else if self.is_kotlin {
                        let is_mutating_compound = match infer.compound_assign_operator(expr_id) {
                            Some(CompoundAssignOperator::Assign) => true,
                            Some(CompoundAssignOperator::Value) => false,
                            None => self.has_resolved_collection_operator(
                                infer,
                                expr_id,
                                &["plusAssign", "minusAssign"],
                            ),
                        };
                        if is_mutating_compound {
                            mutating_compound_targets.insert(target);
                        }
                    }
                }
                _ => {}
            }
        }
        (index_write_stores, mutating_compound_targets)
    }

    fn collect_mutations_in_cfg<'a>(
        &mut self,
        root: &'a Cfg<'db>,
        bwsm: &BodyWithSourceMap<'db>,
        infer: &InferenceResult<'db>,
        record_reachable: bool,
    ) -> Vec<(&'a Cfg<'db>, FxHashSet<BasicBlockId<'db>>)> {
        let body = &bwsm.body;
        let scopes = &bwsm.scopes;
        let (index_write_stores, mutating_compound_targets) =
            self.collect_operator_mutations(body, infer);

        // Walk reachable blocks of `root` and every nested lambda graph reached
        // from a reachable block.
        let mut worklist = vec![root];
        let mut visited: FxHashSet<*const Cfg<'db>> = FxHashSet::default();
        let mut reachable_graphs = Vec::new();
        while let Some(graph) = worklist.pop() {
            if !visited.insert(std::ptr::from_ref(graph)) {
                continue;
            }
            let reachable = reachable_blocks(graph);
            for &block_id in &reachable {
                for op in &graph.blocks[block_id].ops {
                    match op {
                        CfgOp::Nested(idx) => {
                            if let Some(nested) = graph.nested.get(*idx as usize) {
                                worklist.push(&nested.graph);
                            }
                        }
                        CfgOp::Read(binding, read_expr) => {
                            if mutating_compound_targets.contains(read_expr)
                                && self.collection_locals.contains_key(binding)
                            {
                                self.mutated.insert(*binding);
                            }
                        }
                        CfgOp::Store(store_expr) => {
                            if let Some(&base) = index_write_stores.get(store_expr)
                                && let Some((binding, _)) =
                                    self.resolve_receiver_or_view(body, scopes, infer, base)
                                && self.collection_locals.contains_key(&binding)
                            {
                                self.mutated.insert(binding);
                            }
                        }
                        CfgOp::Expr(expr_id) => {
                            if let Expr::Call {
                                receiver: Some(recv),
                                args,
                                ..
                            } = &body.exprs[*expr_id]
                                && let Some((binding, via_view)) =
                                    self.resolve_receiver_or_view(body, scopes, infer, *recv)
                                && let Some(&kind) = self.collection_locals.get(&binding)
                                && self.is_mutating_call(
                                    infer,
                                    *expr_id,
                                    args.len(),
                                    kind,
                                    via_view,
                                )
                            {
                                self.mutated.insert(binding);
                            }
                        }
                        _ => {}
                    }
                }
            }
            if record_reachable {
                reachable_graphs.push((graph, reachable));
            }
        }
        reachable_graphs
    }

    fn collect_mutations_in_inner_classes(
        &mut self,
        bwsm: &BodyWithSourceMap<'db>,
        reachable_graphs: &[(&Cfg<'db>, FxHashSet<BasicBlockId<'db>>)],
    ) {
        for (class, site) in declared_classes(bwsm) {
            if let Some(site_expr) = site
                && !is_site_reachable(site_expr, reachable_graphs)
            {
                continue;
            }
            for method in inner_class_bodies(self.db, self.func, class) {
                let method_bwsm = function_body(self.db, method);
                if method_bwsm.body.body_expr.is_none() {
                    continue;
                }
                let method_infer = vlie_inference_bodies::inference(self.db, method);
                let references_collection = method_infer.path_resolutions.iter().any(|(_, def)| {
                    matches!(
                        def.kind,
                        DefKind::Local {
                            body_owner,
                            binding,
                        } if body_owner == self.func
                            && self.collection_locals.contains_key(&binding)
                    )
                });
                if !references_collection {
                    continue;
                }
                let Some(method_graph) = crate::body_flow_graph(self.db, method) else {
                    continue;
                };
                let method_body = &method_bwsm.body;
                let (index_write_stores, mutating_compound_targets) =
                    self.collect_operator_mutations(method_body, &method_infer);
                let mut worklist = vec![method_graph.as_ref()];
                let mut visited: FxHashSet<*const Cfg<'db>> = FxHashSet::default();
                while let Some(graph) = worklist.pop() {
                    if !visited.insert(std::ptr::from_ref(graph)) {
                        continue;
                    }
                    for block_id in reachable_blocks(graph) {
                        for op in &graph.blocks[block_id].ops {
                            match op {
                                CfgOp::Nested(idx) => {
                                    if let Some(nested) = graph.nested.get(*idx as usize) {
                                        worklist.push(&nested.graph);
                                    }
                                }
                                CfgOp::Store(store_expr) => {
                                    if let Some(&base) = index_write_stores.get(store_expr)
                                        && let Some((binding, _)) = self
                                            .resolve_captured_receiver_or_view(
                                                method_body,
                                                &method_infer,
                                                base,
                                            )
                                        && self.collection_locals.contains_key(&binding)
                                    {
                                        self.mutated.insert(binding);
                                    }
                                }
                                CfgOp::Expr(expr_id) => {
                                    if mutating_compound_targets.contains(expr_id)
                                        && let Some(binding) = resolve_captured_local(
                                            self.func,
                                            method_body,
                                            &method_infer,
                                            *expr_id,
                                        )
                                        && self.collection_locals.contains_key(&binding)
                                    {
                                        self.mutated.insert(binding);
                                    }
                                    if let Expr::Call {
                                        receiver: Some(recv),
                                        args,
                                        ..
                                    } = &method_body.exprs[*expr_id]
                                        && let Some((binding, via_view)) = self
                                            .resolve_captured_receiver_or_view(
                                                method_body,
                                                &method_infer,
                                                *recv,
                                            )
                                        && let Some(&kind) = self.collection_locals.get(&binding)
                                        && self.is_mutating_call(
                                            &method_infer,
                                            *expr_id,
                                            args.len(),
                                            kind,
                                            via_view,
                                        )
                                    {
                                        self.mutated.insert(binding);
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

    /// Resolve a receiver expression to a local binding, also unwrapping one or
    /// more resolved live collection view / iterator calls (e.g.
    /// `list.iterator().remove()`, `list?.iterator()?.remove()`,
    /// `list.subList(0, 1).clear()`, `map.keySet().remove(k)`).
    fn resolve_receiver_or_view(
        &mut self,
        body: &Body<'db>,
        scopes: &BodyScopes<'db>,
        infer: &InferenceResult<'db>,
        mut expr: ExprId<'db>,
    ) -> Option<(BindingId<'db>, bool)> {
        let mut via_view = false;
        loop {
            if let Some(b) = resolve_collection_receiver(self.func, body, scopes, infer, expr) {
                return Some((b, via_view));
            }
            match &body.exprs[expr] {
                Expr::Annotated { expr: inner, .. }
                | Expr::NotNullAssert(inner)
                | Expr::Cast { expr: inner, .. }
                | Expr::SafeCall { call: inner, .. } => expr = *inner,
                Expr::Call {
                    receiver: Some(inner),
                    args,
                    ..
                } if self.is_resolved_view_call(infer, expr, args.len()) => {
                    via_view = true;
                    expr = *inner;
                }
                _ => return None,
            }
        }
    }

    fn resolve_captured_receiver_or_view(
        &mut self,
        body: &Body<'db>,
        infer: &InferenceResult<'db>,
        mut expr: ExprId<'db>,
    ) -> Option<(BindingId<'db>, bool)> {
        let mut via_view = false;
        loop {
            if let Some(b) = resolve_captured_local(self.func, body, infer, expr) {
                return Some((b, via_view));
            }
            match &body.exprs[expr] {
                Expr::Annotated { expr: inner, .. }
                | Expr::NotNullAssert(inner)
                | Expr::Cast { expr: inner, .. }
                | Expr::SafeCall { call: inner, .. } => expr = *inner,
                Expr::Call {
                    receiver: Some(inner),
                    args,
                    ..
                } if self.is_resolved_view_call(infer, expr, args.len()) => {
                    via_view = true;
                    expr = *inner;
                }
                _ => return None,
            }
        }
    }

    fn has_resolved_collection_operator(
        &mut self,
        infer: &InferenceResult<'db>,
        expr: ExprId<'db>,
        expected_names: &[&str],
    ) -> bool {
        for def in infer.operator_resolutions_of(expr) {
            let DefKind::Function(member) = def.kind else {
                continue;
            };
            if !self.is_collection_or_iterator_owner(member.owner) {
                continue;
            }
            if self
                .resolved_member_name(member)
                .is_some_and(|name| expected_names.contains(&name))
            {
                return true;
            }
        }
        false
    }

    fn is_resolved_view_call(
        &mut self,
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
        if !self.is_collection_or_iterator_owner(member.owner) {
            return false;
        }
        let Some(name) = self.resolved_member_name(member) else {
            return false;
        };
        is_view_accessor_signature(name, arg_count)
    }

    fn is_mutating_call(
        &mut self,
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
        if !self.is_collection_or_iterator_owner(member.owner) {
            return false;
        }
        let Some(name) = self.resolved_member_name(member) else {
            return false;
        };

        if via_view {
            return is_view_mutator_signature(name, arg_count);
        }

        match kind {
            CollectionKind::List => is_list_mutator_signature(name, arg_count),
            CollectionKind::Set => is_set_mutator_signature(name, arg_count),
            CollectionKind::Map => is_map_mutator_signature(name, arg_count),
        }
    }
}

/// Every anonymous or local class declared in `bwsm`, with the expression
/// where it is created or declared when one exists in the source map.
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
        while let Some(parent) = root
            .parent_local_index
            .and_then(|p| bwsm.body.local_classes.get(p as usize))
        {
            root = parent;
        }
        let site = match root.parent_anonymous_index {
            Some(a) => bwsm
                .body
                .anonymous_classes
                .get(a as usize)
                .and_then(|anon| anon.declaration_site.as_ref()),
            None => Some(&root.declaration_site),
        };
        let declaration = site.and_then(|s| bwsm.source_map.expr_for_source(s).copied());
        classes.push((InnerClass::Local(i), declaration));
    }
    classes
}

fn is_site_reachable<'db>(
    site: ExprId<'db>,
    reachable_graphs: &[(&Cfg<'db>, FxHashSet<BasicBlockId<'db>>)],
) -> bool {
    reachable_graphs.iter().any(|(graph, reachable)| {
        graph
            .expr_block_map
            .get(&site)
            .is_some_and(|b| reachable.contains(b))
            || graph
                .expr_copy_blocks
                .get(&site)
                .is_some_and(|copies| copies.iter().any(|b| reachable.contains(b)))
    })
}

/// Resolve an expression to a local binding owned by `func`, unwrapping
/// transparent wrappers (`Annotated`, `NotNullAssert`, `Cast`).
fn resolve_collection_receiver<'db>(
    func: FunctionLoc<'db>,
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
                        DefKind::Local {
                            body_owner,
                            binding,
                        } if body_owner == func => Some(binding),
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

fn resolve_captured_local<'db>(
    owner: FunctionLoc<'db>,
    body: &Body<'db>,
    infer: &InferenceResult<'db>,
    mut expr: ExprId<'db>,
) -> Option<BindingId<'db>> {
    loop {
        if let Some(def) = infer.path_resolutions.get(expr)
            && let DefKind::Local {
                body_owner,
                binding,
            } = def.kind
            && body_owner == owner
        {
            return Some(binding);
        }
        match &body.exprs[expr] {
            Expr::Annotated { expr: inner, .. }
            | Expr::NotNullAssert(inner)
            | Expr::Cast { expr: inner, .. } => expr = *inner,
            _ => return None,
        }
    }
}

fn is_view_accessor_signature(name: &str, arg_count: usize) -> bool {
    match name {
        "iterator" | "keySet" | "values" | "entrySet" | "descendingSet" | "descendingMap"
        | "reversed" | "asReversed" => arg_count == 0,
        "listIterator" => arg_count <= 1,
        "subList" => arg_count == 2,
        "headSet" | "tailSet" | "headMap" | "tailMap" => matches!(arg_count, 1 | 2),
        "subSet" | "subMap" => matches!(arg_count, 2 | 4),
        _ => false,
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
        "addFirst"
        | "addLast"
        | "remove"
        | "removeAll"
        | "removeAt"
        | "removeIf"
        | "removeFirstOccurrence"
        | "removeLastOccurrence"
        | "retainAll"
        | "replaceAll"
        | "sortBy"
        | "sortByDescending"
        | "sortWith"
        | "fill"
        | "ensureCapacity"
        | "plusAssign"
        | "minusAssign"
        | "push"
        | "offer"
        | "offerFirst"
        | "offerLast" => arg_count == 1,
        "set" | "removeRange" => arg_count == 2,
        "sort" | "shuffle" => arg_count <= 1,
        "sortDescending" | "removeFirst" | "removeFirstOrNull" | "removeLast"
        | "removeLastOrNull" | "clear" | "reverse" | "trimToSize" | "pop" | "poll"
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
