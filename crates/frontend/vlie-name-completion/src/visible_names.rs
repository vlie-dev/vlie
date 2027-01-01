// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::VecDeque;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_hir_queries::{BodyWithSourceMap, FunctionLoc, ImplicitReceiverKind, ScopeIdx};
use vlie_salsa::{Db, DeclOrigin, Language, TypeId};

use vlie_name_resolution::import_map::FileImportMap;
use vlie_name_resolution::receivers;
use vlie_name_resolution::types::{Namespace, ResolvedName, StarImport, StarImportSource};

use crate::completion_types::{CompletionCandidate, CompletionCandidateKind};
use vlie_declaration_resolution::enclosing_type_ids;
use vlie_name_resolution::resolve::enclosing::{
    capture_scope, capture_site, class_layers,
};
use vlie_name_resolution::resolve::member_closure::{is_inherited_by, supertypes_of};
use vlie_name_resolution::resolve::member_shape::is_interface_type;
use vlie_name_resolution::resolve::shared::{join_package, package_to_string};
use vlie_name_resolution::resolve::visibility::{
    import_target_to_resolved, is_resolved_name_visible, is_static_imported_member,
    java_import_reaches, type_is_visible, visible_by_origin,
};
use vlie_name_resolution::resolve::{ResolutionFacts, WrittenFacts, is_kotlin_member_available};

/// Collect all names visible at a given scope position — the foundation for
/// completion.
///
/// Returns every `CompletionCandidate` of namespace `ns` visible from `scope`
/// inside `func`, ordered by priority (locals > implicit receivers >
/// enclosing class members > explicit imports > same-package types > star
/// imports > implicit imports > module imports). Within the same priority
/// level the order is deterministic but unspecified.
///
/// `scope` is a scope of [`vlie_hir_queries::function_body`]`(db, func)`, which
/// lowers one body for each address: a Kotlin class's initialization body
/// has a [`vlie_hir_queries::BodyOwner::ClassInit`] address of its own (REQ-9107).
///
/// Deduplication: when the same name is visible from multiple sources, only the
/// highest-priority occurrence is returned. For example, a local `foo` shadows
/// an enclosing-class member `foo` — only the local is included. A candidate
/// of another namespace than `ns` neither appears nor hides a lower-priority
/// candidate of `ns` with its name.
///
/// When `prefix` is `Some(s)`, only candidates whose name starts with `s` are
/// returned. Pass `None` to collect all candidates.
///
/// `facts` supplies the inference-dependent facts for conditional Java pattern
/// scopes and local/anonymous class supertypes. Scopes with neither read the
/// memoized `visible_names_in_scope` query directly.
pub fn visible_names_at<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    scope: ScopeIdx<'db>,
    ns: Namespace,
    prefix: Option<&str>,
    facts: &dyn ResolutionFacts<'db>,
) -> Vec<CompletionCandidate<'db>> {
    // Only scopes under a conditional Java pattern introduction or inside a
    // local/anonymous class depend on `facts`. Every other scope uses the
    // Salsa-memoized `visible_names_in_scope` query keyed on `(func, scope, ns)`.
    let bws = (ns != Namespace::Type).then(|| vlie_hir_queries::function_body(db, func));
    let needs_facts = bws.as_ref().is_some_and(|bws| {
        func.inner_class(db).is_some()
            || bws
                .scopes
                .enclosing(scope)
                .any(|(_, data)| data.introduced_by.is_some())
    });
    if needs_facts {
        let _span =
            vlie_runtime::phase_spans::enter(vlie_runtime::counters::AnalysisPhase::Resolution);
        vlie_name_resolution::counters::SCOPES_ENUMERATED.incr();
        let Some(sf) = db.lookup_file(func.file(db)) else {
            return Vec::new();
        };
        let file_import_map = vlie_name_resolution::import_map::file_import_map(db, sf);
        let bws = bws.unwrap_or_else(|| vlie_hir_queries::function_body(db, func));
        let all = visible_names_uncached(db, &file_import_map, func, &bws, scope, ns, facts);
        return match prefix {
            None => all,
            Some(p) => all.into_iter().filter(|c| c.name.starts_with(p)).collect(),
        };
    }
    let all = visible_names_in_scope(db, func, scope, ns);
    match prefix {
        None => all.to_vec(),
        Some(p) => all
            .iter()
            .filter(|c| c.name.starts_with(p))
            .cloned()
            .collect(),
    }
}

/// How many scopes' candidate lists `visible_names_in_scope` keeps: two
/// per worker for every file a long editing session has open would never
/// be reached, and a list is cheap to rebuild from the memoized body, import
/// map and member closures, so the cap bounds a long session's memory
/// without costing a keystroke more than one rebuild.
const VISIBLE_NAMES_LRU: usize = 256;

/// Size `visible_names_in_scope`'s memos for `budget`, from its declared
/// `lru` of `VISIBLE_NAMES_LRU`.
pub fn set_memo_capacity(db: &mut dyn Db, budget: vlie_core::MemoBudget) {
    if let Some(cap) = budget.capacity(VISIBLE_NAMES_LRU, 16) {
        visible_names_in_scope::set_lru_capacity(db, cap);
    }
}

/// Every name visible at `scope`, unfiltered — the memoized half of
/// [`visible_names_at`].
///
/// Keyed on the body's address, the scope and the namespace rather than on
/// the name being looked up, so memo entries are bounded by the number of
/// scopes, a structural quantity, instead of by the number of name
/// occurrences (REQ-8554), and the `lru` cap bounds them across a long
/// session.
///
/// The import map is re-derived here rather than passed in: it is a pure
/// function of the file, so taking it as an argument would put a non-key value
/// in a memoized signature.
// SAFETY: `unsafe(non_salsa_values)` suppresses the generated `SalsaValue`
// retention check for this query's interned `scope` argument and its output.
// The blocker is `la_arena::Idx<T>`, a foreign type Salsa does not implement
// the trait for, which the orphan rule keeps this crate from doing: the
// `ScopeIdx` argument is one, and so is the `BindingId` of a
// `CompletionCandidateKind::Local` or `CompletionCandidateKind::Captured`
// candidate. An `Idx<T>` is a `u32` plus a `PhantomData<fn() -> T>` with no
// borrow, and every other part of a candidate is owned data (`SmolStr`,
// `FileId`) or an interned handle (`TypeId`, `FunctionLoc`).
// Backdating runs on the derived `PartialEq`.
#[salsa::tracked(lru = 256, returns(clone), unsafe(non_salsa_values))]
fn visible_names_in_scope<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    scope: ScopeIdx<'db>,
    ns: Namespace,
) -> Arc<[CompletionCandidate<'db>]> {
    let _span = vlie_runtime::phase_spans::enter(vlie_runtime::counters::AnalysisPhase::Resolution);
    vlie_name_resolution::counters::SCOPES_ENUMERATED.incr();
    let file = func.file(db);
    let Some(sf) = db.lookup_file(file) else {
        return Arc::from(Vec::new());
    };
    let file_import_map = vlie_name_resolution::import_map::file_import_map(db, sf);
    let bws = vlie_hir_queries::function_body(db, func);
    Arc::from(visible_names_uncached(
        db,
        &file_import_map,
        func,
        &bws,
        scope,
        ns,
        &WrittenFacts,
    ))
}

/// The candidates of `visible_names_in_scope`, computed.
fn visible_names_uncached<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    bws: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    ns: Namespace,
    facts: &dyn ResolutionFacts<'db>,
) -> Vec<CompletionCandidate<'db>> {
    // Layer 1: locals and parameters — walk scope tower from innermost outward.
    // Locals are always in the Value namespace.
    // Then, in a member of a local or anonymous class, the locals of each
    // body around it that the class captures, inner body first.
    let layer1 = if ns != Namespace::Type {
        let mut locals = collect_locals(db, file_import_map, func, bws, scope, facts);
        locals.extend(collect_captured(db, file_import_map, func, facts));
        locals
    } else {
        Vec::new()
    };

    // Layer 2: Kotlin implicit receiver members, in a Kotlin source or
    // script file alike.
    let is_kotlin = matches!(
        file_import_map.language,
        Language::Kotlin | Language::KotlinScript
    );
    let layer2: Vec<CompletionCandidate<'db>> = if is_kotlin && ns != Namespace::Type {
        collect_implicit_receiver_members(db, file_import_map, func, bws, scope)
    } else {
        Vec::new()
    };

    // Layer 3: enclosing class members.
    let layer3: Vec<CompletionCandidate<'db>> =
        collect_enclosing_class_members(db, file_import_map, func, ns);

    // Layer 4-8: import-based candidates.
    let layer4_8 = collect_import_candidates(db, file_import_map, ns);

    // Merge in priority order, deduplicating by name. Every layer yields only
    // candidates of `ns`, so a name of the other namespace never claims a
    // name here.
    let mut seen: FxHashSet<SmolStr> = FxHashSet::default();
    let mut all = Vec::new();
    for candidate in layer1
        .into_iter()
        .chain(layer2)
        .chain(layer3)
        .chain(layer4_8)
    {
        if seen.insert(candidate.name.clone()) {
            all.push(candidate);
        }
    }
    all
}

/// Whether a candidate of `kind` belongs to the namespace `ns` asks for.
fn in_namespace(kind: &CompletionCandidateKind<'_>, ns: Namespace) -> bool {
    let own = match kind {
        CompletionCandidateKind::Type(_) => Namespace::Type,
        CompletionCandidateKind::Local(_)
        | CompletionCandidateKind::Captured { .. }
        | CompletionCandidateKind::TopLevel { .. }
        | CompletionCandidateKind::Member { .. }
        | CompletionCandidateKind::Extension { .. } => Namespace::Value,
    };
    ns == Namespace::Both || own == ns
}

// ── visible_names_at helpers ────────────────────────────────────────────────

/// Layer 1: walk the scope tower collecting all binding names, leaving out
/// a pattern variable whose statement doesn't introduce it at `scope` (JLS
/// 6.3.2), as name resolution does.
fn collect_locals<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    bws: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    facts: &dyn ResolutionFacts<'db>,
) -> Vec<CompletionCandidate<'db>> {
    let mut result = Vec::new();
    let mut seen: FxHashSet<SmolStr> = FxHashSet::default();
    let mut current = Some(scope);
    let mut visited = FxHashSet::default();
    let is_enhanced = |switch| facts.switch_is_enhanced(db, func, switch);
    while let Some(idx) = current {
        if !visited.insert(idx) {
            break;
        }
        let Some(data) = bws.scopes.get(idx) else {
            break;
        };
        current = data.parent();
        if data.introduced_by.as_ref().is_some_and(|introduction| {
            !vlie_name_resolution::completion::introduction_in_force(
                db,
                file_import_map,
                func,
                bws,
                introduction,
                &is_enhanced,
            )
        }) {
            continue;
        }
        for &binding_id in data.bindings.iter().rev() {
            let binding = &bws.body.bindings[binding_id];
            if seen.insert(binding.name.clone()) {
                result.push(CompletionCandidate {
                    name: binding.name.clone(),
                    kind: CompletionCandidateKind::Local(binding_id),
                });
            }
        }
    }
    result
}

/// Compute for every reachable supertype `u` starting from `root` the set
/// `H_all(u)` of names declared by at least one strict ancestor on **every**
/// path from `root` to `u`, together with the deterministic BFS visit order.
///
/// Phase 1 runs a monotone intersection worklist (`H_all[v] ∩= H_all[u] ∪ D(u)`).
/// Because `H_all[v]` only shrinks on revisit, the worklist always terminates
/// (even on cyclic supertypes) and computes the exact greatest fixed point:
/// `n ∉ H_all[u]` iff there exists a path from `root` to `u` along which no
/// strict ancestor declares `n`.
fn compute_hidden_on_all_paths<'db>(
    root: TypeId<'db>,
    mut declared_hiders: impl FnMut(TypeId<'db>) -> FxHashSet<SmolStr>,
    mut supertypes: impl FnMut(TypeId<'db>) -> SmallVec<[TypeId<'db>; 4]>,
) -> (Vec<TypeId<'db>>, FxHashMap<TypeId<'db>, FxHashSet<SmolStr>>) {
    let mut bfs_order: Vec<TypeId<'db>> = vec![root];
    let mut cached_declared: FxHashMap<TypeId<'db>, FxHashSet<SmolStr>> = FxHashMap::default();
    let mut cached_supers: FxHashMap<TypeId<'db>, SmallVec<[TypeId<'db>; 4]>> =
        FxHashMap::default();
    let mut hidden_all: FxHashMap<TypeId<'db>, FxHashSet<SmolStr>> = FxHashMap::default();
    hidden_all.insert(root, FxHashSet::default());
    let mut queue: VecDeque<TypeId<'db>> = VecDeque::from([root]);
    let mut in_queue: FxHashSet<TypeId<'db>> = FxHashSet::from_iter([root]);

    while let Some(u) = queue.pop_front() {
        in_queue.remove(&u);
        let own = cached_declared
            .entry(u)
            .or_insert_with(|| declared_hiders(u));
        let sups = cached_supers.entry(u).or_insert_with(|| supertypes(u));
        let edge_hidden: FxHashSet<SmolStr> = {
            let h_u = &hidden_all[&u];
            if own.is_empty() {
                h_u.clone()
            } else if h_u.is_empty() {
                own.clone()
            } else {
                let mut union = h_u.clone();
                union.extend(own.iter().cloned());
                union
            }
        };
        for &v in sups.iter() {
            match hidden_all.get_mut(&v) {
                None => {
                    hidden_all.insert(v, edge_hidden.clone());
                    bfs_order.push(v);
                    queue.push_back(v);
                    in_queue.insert(v);
                }
                Some(h_v) => {
                    let before = h_v.len();
                    h_v.retain(|n| edge_hidden.contains(n));
                    if h_v.len() < before && in_queue.insert(v) {
                        queue.push_back(v);
                    }
                }
            }
        }
    }

    (bfs_order, hidden_all)
}

/// A local or anonymous class consults each class layer before capturing
/// the declaring body's locals (JLS 15.9.5, 6.3). In Kotlin the captured
/// local comes first.
///
/// For Java, each enclosing body-class layer's visible non-method members
/// are collected once (`O(D * H)`) and consulted in `O(1)` per local instead
/// of re-running `anonymous_class_scope` per local (`O(L * D * H)`).
fn collect_captured<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    facts: &dyn ResolutionFacts<'db>,
) -> Vec<CompletionCandidate<'db>> {
    let mut result = Vec::new();
    let mut seen = FxHashSet::default();
    let mut visited = FxHashSet::default();
    if map.language.is_kotlin() {
        let mut current = func;
        while visited.insert(current)
            && let Some(site) = capture_site(db, current)
        {
            let creator = site.owner;
            for local in collect_locals(db, map, creator, &site.body, site.scope, facts) {
                if !seen.insert(local.name.clone()) {
                    continue;
                }
                if let CompletionCandidateKind::Local(binding) = local.kind {
                    result.push(CompletionCandidate {
                        name: local.name,
                        kind: CompletionCandidateKind::Captured {
                            owner: creator,
                            binding,
                        },
                    });
                }
            }
            current = creator;
        }
        return result;
    }

    use vlie_hir_queries::InnerClass;
    let package = package_to_string(&map.package);
    let mut layer_fields: FxHashMap<SmolStr, CompletionCandidateKind<'db>> = FxHashMap::default();
    let mut current = func;
    while visited.insert(current)
        && let Some(class) = current.inner_class(db)
    {
        let creator = vlie_hir_queries::declaring_function(db, current);
        let creator_body = vlie_hir_queries::function_body(db, creator);
        let layers = class_layers(&creator_body.body, class);
        for &layer in &layers {
            let owner = match layer {
                InnerClass::Anonymous(anon_idx) => Some(vlie_hir_queries::anonymous_class_type_id(
                    db, creator, anon_idx,
                )),
                InnerClass::Local(local_index) => vlie_hir_queries::local_class_type_id(
                    db,
                    &creator_body.body,
                    creator,
                    local_index,
                ),
            };
            if let Some(owner) = owner {
                collect_layer_variable_members(db, map, &package, owner, &mut layer_fields);
            }
        }
        let outermost = layers.last().copied().unwrap_or(class);
        let scope = capture_scope(&creator_body, outermost);
        for local in collect_locals(db, map, creator, &creator_body, scope, facts) {
            if !seen.insert(local.name.clone()) {
                continue;
            }
            if let Some(kind) = layer_fields.get(&local.name) {
                result.push(CompletionCandidate {
                    name: local.name,
                    kind: kind.clone(),
                });
            } else if let CompletionCandidateKind::Local(binding) = local.kind {
                result.push(CompletionCandidate {
                    name: local.name,
                    kind: CompletionCandidateKind::Captured {
                        owner: creator,
                        binding,
                    },
                });
            }
        }
        current = creator;
    }
    result
}

/// Populate `out` with the visible non-method (field / enum-constant) members
/// declared or inherited by `root`, honoring JLS 8.3 field hiding across
/// diamond supertype paths via monotone per-node intersection.
fn collect_layer_variable_members<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    package: &str,
    root: TypeId<'db>,
    out: &mut FxHashMap<SmolStr, CompletionCandidateKind<'db>>,
) {
    let root_is_interface = is_interface_type(db, root);
    let (bfs_order, hidden_all) = compute_hidden_on_all_paths(
        root,
        |owner| {
            let mut own_fields = FxHashSet::default();
            if matches!(
                owner.origin(db),
                DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
            ) {
                if let Some(members) = vlie_hir_queries::local_or_anon_members(db, owner) {
                    for m in members.iter() {
                        if let vlie_item_tree::MemberItem::Field(f) = m {
                            own_fields.insert(SmolStr::new(f.name.as_str()));
                        }
                    }
                }
            } else {
                for part in vlie_declaration_index::source_facade_parts(db, owner) {
                    let decl = vlie_declaration_index::type_decl_from(db, map.file, part);
                    for m in decl.members(db).iter() {
                        if matches!(m.kind, vlie_declaration_types::MemberDeclKind::Field { .. }) {
                            own_fields.insert(SmolStr::new(m.name.as_str()));
                        }
                    }
                }
            }
            own_fields
        },
        |owner| supertypes_of(db, map.file, owner).into_iter().collect(),
    );

    for owner in bfs_order {
        let hidden = &hidden_all[&owner];
        let is_root = owner == root;
        let owner_is_interface = is_interface_type(db, owner);
        if matches!(
            owner.origin(db),
            DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
        ) {
            if let Some(members) = vlie_hir_queries::local_or_anon_members(db, owner) {
                for (i, m) in members.iter().enumerate() {
                    let Ok(member_index) = u32::try_from(i) else {
                        continue;
                    };
                    let (name, vis, modifiers) = match m {
                        vlie_item_tree::MemberItem::Field(f) => {
                            (f.name.as_str(), f.visibility, f.modifiers)
                        }
                        vlie_item_tree::MemberItem::EnumConstant(c) => (
                            c.name.as_str(),
                            vlie_item_tree::Visibility::Public,
                            vlie_item_tree::Modifiers::STATIC,
                        ),
                        _ => continue,
                    };
                    if hidden.contains(name) {
                        continue;
                    }
                    if !is_root
                        && (vis == vlie_item_tree::Visibility::Private
                            || (root_is_interface
                                && !owner_is_interface
                                && (vis != vlie_item_tree::Visibility::Public
                                    || modifiers.contains(vlie_item_tree::Modifiers::STATIC))))
                    {
                        continue;
                    }
                    out.entry(SmolStr::new(name))
                        .or_insert(CompletionCandidateKind::Member {
                            owner,
                            member_index,
                        });
                }
            }
        } else {
            for part in vlie_declaration_index::source_facade_parts(db, owner) {
                let decl = vlie_declaration_index::type_decl_from(db, map.file, part);
                for m in decl.members(db).iter() {
                    if matches!(
                        m.kind,
                        vlie_declaration_types::MemberDeclKind::Method { .. }
                            | vlie_declaration_types::MemberDeclKind::Constructor { .. }
                    ) {
                        continue;
                    }
                    let name = m.name.as_str();
                    if hidden.contains(name) {
                        continue;
                    }
                    if !is_root
                        && (m.visibility == vlie_item_tree::Visibility::Private
                            || (root_is_interface
                                && !owner_is_interface
                                && (m.visibility != vlie_item_tree::Visibility::Public
                                    || m.modifiers.contains(vlie_item_tree::Modifiers::STATIC))))
                    {
                        continue;
                    }
                    if !visible_by_origin(db, part, m.visibility, map.file, package) {
                        continue;
                    }
                    out.entry(SmolStr::new(name))
                        .or_insert(CompletionCandidateKind::Member {
                            owner: part,
                            member_index: m.member_index,
                        });
                }
            }
        }
    }
}

/// Preserve the owner of the declaration selected by simple-name lookup.
fn value_candidate<'db>(target: &ResolvedName<'db>) -> Option<CompletionCandidateKind<'db>> {
    Some(match *target {
        ResolvedName::Member {
            owner,
            member_index,
        } => CompletionCandidateKind::Member {
            owner,
            member_index,
        },
        ResolvedName::Captured { owner, binding } => {
            CompletionCandidateKind::Captured { owner, binding }
        }
        ResolvedName::TopLevelFn { file, item_index }
        | ResolvedName::ScriptProperty { file, item_index } => {
            CompletionCandidateKind::TopLevel { file, item_index }
        }
        _ => return None,
    })
}

/// Layer 2: collect all members from Kotlin implicit receivers across the
/// scope tower, in the order [`receivers::receivers_in_force`] walks them,
/// which leaves out a receiver a DSL marker hides. An extension receiver
/// has the members its type inherits as well as those it declares; the
/// enclosing class's are the next layer's.
fn collect_implicit_receiver_members<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    bws: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
) -> Vec<CompletionCandidate<'db>> {
    let package = package_to_string(&file_import_map.package);
    let static_receivers = receivers::compute_static_receivers(db, file_import_map, func);
    // Code outside a class can't access its private members, and a subclass
    // inherits none.
    let enclosing = enclosing_type_ids(db, func);
    let mut result = Vec::new();
    let mut seen: FxHashSet<SmolStr> = FxHashSet::default();
    for receiver in receivers::receivers_in_force(db, func.file(db), bws, scope, &static_receivers)
    {
        match receiver.kind {
            ImplicitReceiverKind::Extension => {
                let mut offer = |owner, m: &vlie_declaration_types::MemberDecl| {
                    let name = SmolStr::new(m.name.as_str());
                    if seen.insert(name.clone()) {
                        let kind = CompletionCandidateKind::Extension {
                            receiver: owner,
                            member_index: m.member_index,
                        };
                        result.push(CompletionCandidate { name, kind });
                    }
                };
                let mut walked: FxHashSet<TypeId<'db>> = FxHashSet::default();
                let mut level = vec![receiver.type_id];
                while !level.is_empty() {
                    let mut above = Vec::new();
                    for owner in level {
                        if !walked.insert(owner) {
                            continue;
                        }
                        for_each_visible_member(db, file_import_map, owner, &package, |m| {
                            if matches!(
                                m.kind,
                                vlie_declaration_types::MemberDeclKind::EnumConstant
                            ) {
                                return;
                            }
                            let accessible = m.visibility != vlie_item_tree::Visibility::Private
                                || enclosing.contains(&owner);
                            let inherited = owner == receiver.type_id
                                || is_inherited_by(db, receiver.type_id, owner, m);
                            if accessible && inherited {
                                offer(owner, m);
                            }
                        });
                        above.extend(supertypes_of(db, file_import_map.file, owner));
                    }
                    level = above;
                }
            }
            ImplicitReceiverKind::Dispatch => {
                for_each_visible_member(db, file_import_map, receiver.type_id, &package, |m| {
                    let name = SmolStr::new(m.name.as_str());
                    if seen.insert(name.clone()) {
                        let kind = CompletionCandidateKind::Member {
                            owner: receiver.type_id,
                            member_index: m.member_index,
                        };
                        result.push(CompletionCandidate { name, kind });
                    }
                });
            }
        }
    }
    result
}

/// Visit each member `owner` declares that code of the file `map` serves can
/// access, without cloning [`vlie_declaration_types::MemberDecl`]s.
fn for_each_visible_member<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    owner: TypeId<'db>,
    package: &str,
    mut visit: impl FnMut(&vlie_declaration_types::MemberDecl),
) {
    let decl = vlie_declaration_index::type_decl_from(db, map.file, owner);
    for m in decl.members(db).iter() {
        if visible_by_origin(db, owner, m.visibility, map.file, package) {
            visit(m);
        }
    }
}

/// Layer 3: collect all declared members of the function's enclosing classes,
/// innermost first.
///
/// For `Namespace::Type`, returns nothing: `vlie-ide-completion` enumerates enclosing
/// member types directly via `enclosing_member_types`.
fn collect_enclosing_class_members<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    ns: Namespace,
) -> Vec<CompletionCandidate<'db>> {
    if ns == Namespace::Type {
        return Vec::new();
    }
    let package = package_to_string(&file_import_map.package);
    let mut result = Vec::new();
    let mut seen = FxHashSet::default();
    for owner in enclosing_type_ids(db, func) {
        for_each_visible_member(db, file_import_map, owner, &package, |m| {
            let name = SmolStr::new(m.name.as_str());
            if seen.insert(name.clone()) {
                result.push(CompletionCandidate {
                    name,
                    kind: CompletionCandidateKind::Member {
                        owner,
                        member_index: m.member_index,
                    },
                });
            }
        });
    }
    result
}

/// Layers 4-8: collect candidates from explicit imports, same-package types,
/// star imports, implicit imports and module imports, each of namespace
/// `ns`, the first tier with a name winning.
///
/// Types come from the workspace type index as the file sees it
/// ([`vlie_declaration_index::ScopedTypeIndex`]), so a type of a module the file's module
/// can't read is no candidate (REQ-9726), and neither is a Kotlin file facade
/// in a Kotlin file.
fn collect_import_candidates<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    ns: Namespace,
) -> Vec<CompletionCandidate<'db>> {
    let mut result = Vec::new();
    let mut seen: FxHashSet<SmolStr> = FxHashSet::default();
    // A candidate of another namespace is left out before it claims its
    // name, so it never hides a lower tier's candidate of `ns`.
    let mut offer = |name: &SmolStr, kind: CompletionCandidateKind<'db>| {
        if in_namespace(&kind, ns) && seen.insert(name.clone()) {
            result.push(CompletionCandidate {
                name: name.clone(),
                kind,
            });
        }
    };

    let package = package_to_string(&map.package);
    let accessible =
        |target: &ResolvedName<'db>| is_resolved_name_visible(db, target, map.file, &package, true);
    let mut explicit: Vec<(
        &SmolStr,
        &smallvec::SmallVec<[vlie_name_resolution::types::ImportTarget<'db>; 1]>,
    )> = map.explicit.iter().collect();
    explicit.sort_by_key(|(a, _)| *a);
    for (name, targets) in explicit {
        for target in targets
            .iter()
            .filter_map(|target| import_target_to_resolved(db, map.file, target))
            .map(|r| {
                vlie_name_resolution::resolve::kotlin_scopes::source_facade_member_as_name(db, r)
            })
            .filter(&accessible)
        {
            match target {
                ResolvedName::Type(t) => offer(name, CompletionCandidateKind::Type(t)),
                _ => {
                    if let Some(kind) = value_candidate(&target) {
                        offer(name, kind);
                    }
                }
            }
        }
    }

    let index = vlie_declaration_index::ScopedTypeIndex::new(db, map.file);
    // A Kotlin file facade is a class only to Java (REQ-9913): Kotlin names
    // its top-level declarations directly.
    let kotlin = matches!(map.language, Language::Kotlin | Language::KotlinScript);
    if kotlin && ns != Namespace::Type {
        vlie_name_resolution::resolve::kotlin_scopes::own_file_top_level_names(
            db,
            map.file,
            |name, target| {
                // An extension property is no value without its receiver.
                if !vlie_name_resolution::resolve::shared::is_extension_property(
                    db, map.file, &target,
                ) && let Some(kind) = value_candidate(&target)
                {
                    offer(&SmolStr::new(name), kind);
                }
            },
        );
    }
    let types_in = |imported: &str| -> Vec<(SmolStr, vlie_salsa::TypeId<'db>)> {
        if ns == Namespace::Value {
            return Vec::new();
        }
        let mut types = index.types_in_package(imported);
        types.retain(|(_, tid)| {
            type_is_visible(db, *tid, map.file, &package)
                && !(kotlin
                    && vlie_declaration_index::type_decl_from(db, map.file, *tid)
                        .is_kotlin_file_facade(db))
        });
        types
    };

    // Layer 5: same-package types (including the default/unnamed package).
    for (type_name, type_id) in types_in(&package) {
        offer(&type_name, CompletionCandidateKind::Type(type_id));
    }

    // The default named imports, which rank above every star import, by the
    // scope name resolution reads them in.
    if kotlin && ns != Namespace::Value {
        let scopes = vlie_name_resolution::resolve::kotlin_scopes::KotlinScopes {
            db,
            map,
            from_file: map.file,
            from_package: &package,
            ns: Namespace::Type,
            enforce_visibility: true,
            default_imports: true,
            use_site: vlie_declaration_index::KotlinApiUseSite::Read,
        };
        for &(name, _) in vlie_core::KOTLIN_DEFAULT_NAMED_IMPORTS {
            if let Some(type_id) = scopes.default_named_class(name) {
                offer(
                    &SmolStr::new_static(name),
                    CompletionCandidateKind::Type(type_id),
                );
            }
        }
    }

    // Layers 6-7: star imports and implicit imports (both in `on_demand`),
    // then layer 8: module imports (JLS 7.5.5), which every other import
    // shadows.
    let stars: Vec<&StarImport<'db>> = map.on_demand.iter().chain(&map.module_on_demand).collect();
    for star in stars {
        match &star.source {
            StarImportSource::Package(pkg) => {
                for (type_name, type_id) in types_in(join_package(pkg).as_str()) {
                    offer(&type_name, CompletionCandidateKind::Type(type_id));
                }
            }
            StarImportSource::Type(type_id) => {
                let view = vlie_declaration_index::ClassViewKey::of_file(db, map.file);
                if ns != Namespace::Value {
                    for nested_name in
                        vlie_declaration_index::declared_nested_type_names_in(db, view, *type_id)
                    {
                        if let Some(nested) = vlie_declaration_index::declared_nested_type_id_in(
                            db,
                            view,
                            *type_id,
                            &nested_name,
                        ) {
                            let eligible = if map.language == Language::Java {
                                vlie_name_resolution::type_imports::is_java_importable_type(
                                    db, view, nested, &package,
                                )
                            } else {
                                type_is_visible(db, nested, map.file, &package)
                            };
                            if eligible {
                                offer(&nested_name, CompletionCandidateKind::Type(nested));
                            }
                        }
                    }
                }
                if map.language != Language::Java && ns != Namespace::Type {
                    offer_static_closure_members(db, map, *type_id, &package, &mut offer);
                }
            }
            StarImportSource::Static(type_id) => {
                if ns != Namespace::Type {
                    offer_static_closure_members(db, map, *type_id, &package, &mut offer);
                }
                if ns != Namespace::Value {
                    let view = vlie_declaration_index::ClassViewKey::of_file(db, map.file);
                    offer_static_closure_member_types(
                        db, map, view, *type_id, &package, &mut offer,
                    );
                }
            }
        }
    }

    // The other builtins, as `UInt`, come in with the default star imports,
    // and are modeled where nothing declares them.
    if kotlin && ns != Namespace::Value {
        for builtin in vlie_declaration_index::kotlin_builtin_names() {
            if let Some(type_id) = vlie_declaration_index::kotlin_builtin_type_id(db, builtin) {
                offer(
                    &SmolStr::new_static(builtin),
                    CompletionCandidateKind::Type(type_id),
                );
            }
        }
    }

    result
}

/// Enumerate static-importable value members of `type_id` over its supertype
/// hierarchy, honoring JLS 8.3 field hiding across diamond paths via monotone
/// per-node intersection, JLS 8.4.8 interface-static exclusion, and JLS 7.5.4
/// importability (rejecting same-file `private` and cross-package `protected`
/// static members for Java completion, matching `resolve/file_imports.rs`).
fn offer_static_closure_members<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    type_id: TypeId<'db>,
    package: &str,
    offer: &mut dyn FnMut(&SmolStr, CompletionCandidateKind<'db>),
) {
    let is_java = map.language == Language::Java;
    let root_is_interface = is_interface_type(db, type_id);
    let (bfs_order, hidden_all) = compute_hidden_on_all_paths(
        type_id,
        |owner| {
            let mut own_fields = FxHashSet::default();
            for part in vlie_declaration_index::source_facade_parts(db, owner) {
                let decl = vlie_declaration_index::type_decl_from(db, map.file, part);
                for m in decl.members(db).iter() {
                    if matches!(m.kind, vlie_declaration_types::MemberDeclKind::Field { .. }) {
                        own_fields.insert(SmolStr::new(m.name.as_str()));
                    }
                }
            }
            own_fields
        },
        |owner| supertypes_of(db, map.file, owner).into_iter().collect(),
    );

    for owner in bfs_order {
        let hidden = &hidden_all[&owner];
        let is_root = owner == type_id;
        for part in vlie_declaration_index::source_facade_parts(db, owner) {
            let decl = vlie_declaration_index::type_decl_from(db, map.file, part);
            let decl_kind = decl.kind(db);
            let part_is_interface = matches!(
                decl_kind,
                vlie_declaration_types::DeclKind::Interface
                    | vlie_declaration_types::DeclKind::FunInterface
                    | vlie_declaration_types::DeclKind::AnnotationDecl
            );
            for m in decl.members(db).iter() {
                let is_field =
                    matches!(m.kind, vlie_declaration_types::MemberDeclKind::Field { .. });
                if is_field && hidden.contains(m.name.as_str()) {
                    continue;
                }
                if !is_root {
                    let is_method = matches!(
                        m.kind,
                        vlie_declaration_types::MemberDeclKind::Method { .. }
                    );
                    if m.visibility == vlie_item_tree::Visibility::Private
                        || (part_is_interface
                            && is_method
                            && m.modifiers.contains(vlie_item_tree::Modifiers::STATIC))
                        || (root_is_interface
                            && !part_is_interface
                            && (m.visibility != vlie_item_tree::Visibility::Public
                                || m.modifiers.contains(vlie_item_tree::Modifiers::STATIC)))
                    {
                        continue;
                    }
                }
                let is_static = match m.kind {
                    vlie_declaration_types::MemberDeclKind::EnumConstant => true,
                    vlie_declaration_types::MemberDeclKind::Field { .. } if part_is_interface => {
                        true
                    }
                    _ => m.modifiers.contains(vlie_item_tree::Modifiers::STATIC),
                };
                if !is_static {
                    continue;
                }
                let eligible = if is_java {
                    java_import_reaches(db, part, m.visibility, package)
                } else {
                    visible_by_origin(db, part, m.visibility, map.file, package)
                        && is_kotlin_member_available(
                            db,
                            part,
                            m.member_index,
                            map.file,
                            vlie_declaration_index::KotlinApiUseSite::Read,
                        )
                };
                if eligible {
                    let name = SmolStr::new(m.name.as_str());
                    offer(
                        &name,
                        CompletionCandidateKind::Member {
                            owner: part,
                            member_index: m.member_index,
                        },
                    );
                }
            }
        }
    }
}

/// Enumerate static-importable member types declared or uniquely inherited by
/// `tid`, honoring JLS 8.5 hiding and ambiguity suppression across diamond
/// supertype paths via monotone per-node intersection.
fn offer_static_closure_member_types<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    view: vlie_declaration_index::ClassViewKey<'db>,
    tid: TypeId<'db>,
    package: &str,
    offer: &mut dyn FnMut(&SmolStr, CompletionCandidateKind<'db>),
) {
    let is_eligible = |nested: TypeId<'db>| {
        is_static_imported_member(db, map.file, &ResolvedName::Type(nested))
            && if map.language == Language::Java {
                vlie_name_resolution::type_imports::is_java_importable_type(
                    db, view, nested, package,
                )
            } else {
                type_is_visible(db, nested, map.file, package)
            }
    };

    let mut root_declared: FxHashSet<SmolStr> = FxHashSet::default();
    for nested_name in vlie_declaration_index::declared_nested_type_names_in(db, view, tid) {
        root_declared.insert(nested_name.clone());
        if let Some(nested) =
            vlie_declaration_index::declared_nested_type_id_in(db, view, tid, &nested_name)
            && is_eligible(nested)
        {
            offer(&nested_name, CompletionCandidateKind::Type(nested));
        }
    }

    let tid_package = tid.fqn(db).package;
    let (bfs_order, hidden_all) = compute_hidden_on_all_paths(
        tid,
        |owner| {
            vlie_declaration_index::declared_nested_type_names_in(db, view, owner)
                .into_iter()
                .collect()
        },
        |owner| {
            vlie_name_resolution::direct_supertypes_in(db, view, owner)
                .iter()
                .collect()
        },
    );

    let mut order: Vec<SmolStr> = Vec::new();
    let mut candidates: FxHashMap<SmolStr, Option<TypeId<'db>>> = FxHashMap::default();

    for owner in bfs_order {
        if owner == tid {
            continue;
        }
        let hidden = &hidden_all[&owner];
        for nested_name in vlie_declaration_index::declared_nested_type_names_in(db, view, owner) {
            if root_declared.contains(&nested_name) || hidden.contains(&nested_name) {
                continue;
            }
            let Some(nested) =
                vlie_declaration_index::declared_nested_type_id_in(db, view, owner, &nested_name)
            else {
                continue;
            };
            if !vlie_name_resolution::hierarchy::is_inherited_nested_accessible(
                db,
                view,
                tid,
                nested,
                &tid_package,
            ) {
                continue;
            }
            if let Some(slot) = candidates.get_mut(&nested_name) {
                if slot.is_some_and(|prev| prev != nested) {
                    *slot = None;
                }
            } else {
                order.push(nested_name.clone());
                candidates.insert(nested_name, Some(nested));
            }
        }
    }

    for nested_name in order {
        if let Some(Some(nested)) = candidates.get(&nested_name).copied()
            && is_eligible(nested)
        {
            offer(&nested_name, CompletionCandidateKind::Type(nested));
        }
    }
}
