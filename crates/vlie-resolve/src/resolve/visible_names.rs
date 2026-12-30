// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_hir::{BodyWithSourceMap, FunctionLoc, ImplicitReceiverKind, ScopeIdx};
use vlie_salsa::{Db, Language, TypeId};

use crate::import_map::FileImportMap;
use crate::receivers;
use crate::types::{
    CompletionCandidate, CompletionCandidateKind, Namespace, ResolvedName, StarImport,
    StarImportSource,
};

use super::enclosing::{anonymous_class_scope, capture_site, enclosing_type_ids};
use super::member_closure::{is_inherited_by, members_over_type_closure, supertypes_of};
use super::shared::{join_package, package_to_string};
use super::visibility::{
    import_target_to_resolved, is_resolved_name_visible, is_static_imported_member,
    type_is_visible, visible_by_origin,
};
use super::{ResolutionFacts, WrittenFacts};

/// Collect all names visible at a given scope position — the foundation for
/// completion.
///
/// Returns every `CompletionCandidate` of namespace `ns` visible from `scope`
/// inside `func`, ordered by priority (locals > implicit receivers >
/// enclosing class members > explicit imports > same-package types > star
/// imports > implicit imports > module imports). Within the same priority
/// level the order is deterministic but unspecified.
///
/// `scope` is a scope of [`vlie_hir::function_body`]`(db, func)`, which
/// lowers one body for each address: a Kotlin class's initialization body
/// has a [`vlie_hir::BodyOwner::ClassInit`] address of its own (REQ-9107).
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
    let bws = (ns != Namespace::Type).then(|| vlie_hir::function_body(db, func));
    let needs_facts = bws.as_ref().is_some_and(|bws| {
        func.inner_class(db).is_some()
            || bws
                .scopes
                .enclosing(scope)
                .any(|(_, data)| data.introduced_by.is_some())
    });
    if needs_facts {
        let _span =
            vlie_common::phase_spans::enter(vlie_common::counters::AnalysisPhase::Resolution);
        crate::counters::SCOPES_ENUMERATED.incr();
        let Some(sf) = db.lookup_file(func.file(db)) else {
            return Vec::new();
        };
        let file_import_map = crate::import_map::file_import_map(db, sf);
        let bws = bws.unwrap_or_else(|| vlie_hir::function_body(db, func));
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

/// How many scopes' candidate lists [`visible_names_in_scope`] keeps: two
/// per worker for every file a long editing session has open would never
/// be reached, and a list is cheap to rebuild from the memoized body, import
/// map and member closures, so the cap bounds a long session's memory
/// without costing a keystroke more than one rebuild.
const VISIBLE_NAMES_LRU: usize = 256;

/// Size [`visible_names_in_scope`]'s memos for `budget`, from its declared
/// `lru` of [`VISIBLE_NAMES_LRU`].
pub(super) fn set_memo_capacity(db: &mut dyn Db, budget: vlie_common::MemoBudget) {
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
// `PackageName`, `FileId`) or an interned handle (`TypeId`, `FunctionLoc`).
// Backdating runs on the derived `PartialEq`.
#[salsa::tracked(lru = 256, returns(clone), unsafe(non_salsa_values))]
fn visible_names_in_scope<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    scope: ScopeIdx<'db>,
    ns: Namespace,
) -> Arc<[CompletionCandidate<'db>]> {
    let _span = vlie_common::phase_spans::enter(vlie_common::counters::AnalysisPhase::Resolution);
    crate::counters::SCOPES_ENUMERATED.incr();
    let file = func.file(db);
    let Some(sf) = db.lookup_file(file) else {
        return Arc::from(Vec::new());
    };
    let file_import_map = crate::import_map::file_import_map(db, sf);
    let bws = vlie_hir::function_body(db, func);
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

/// The candidates of [`visible_names_in_scope`], computed.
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
        CompletionCandidateKind::Type(_) | CompletionCandidateKind::Package(_) => Namespace::Type,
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
            !crate::completion::introduction_in_force(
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

/// A local or anonymous class consults each class layer before capturing
/// the declaring body's locals (JLS 15.9.5, 6.3). Ask the same lookup as a
/// variable use to settle shadowing, including inherited fields. In Kotlin
/// the captured local comes first.
fn collect_captured<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    facts: &dyn ResolutionFacts<'db>,
) -> Vec<CompletionCandidate<'db>> {
    let mut result = Vec::new();
    let mut seen = FxHashSet::default();
    let mut current = func;
    let mut visited = FxHashSet::default();
    while visited.insert(current)
        && let Some(site) = capture_site(db, current)
    {
        let creator = site.owner;
        for local in collect_locals(db, map, creator, &site.body, site.scope, facts) {
            let name = local.name;
            if !seen.insert(name.clone()) {
                continue;
            }
            if map.language.is_kotlin() {
                if let CompletionCandidateKind::Local(binding) = local.kind {
                    let owner = creator;
                    result.push(CompletionCandidate {
                        name,
                        kind: CompletionCandidateKind::Captured { owner, binding },
                    });
                }
                continue;
            }
            let targets = anonymous_class_scope(
                db,
                map,
                func,
                &name,
                super::lookup::Mode::Visible(Namespace::Value),
                facts,
                &|c| super::shared::filter_variables(db, map.file, c),
            );
            if let Some(kind) = targets.first().and_then(value_candidate) {
                result.push(CompletionCandidate { name, kind });
            }
        }
        current = creator;
    }
    result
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
                let mut offer = |owner, m: &vlie_def::MemberDecl| {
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
                        for m in visible_members(db, file_import_map, owner, &package).iter() {
                            if matches!(m.kind, vlie_def::MemberDeclKind::EnumConstant { .. }) {
                                continue;
                            }
                            let accessible = m.visibility != vlie_def::Visibility::Private
                                || enclosing.contains(&owner);
                            let inherited = owner == receiver.type_id
                                || is_inherited_by(db, receiver.type_id, owner, m);
                            if accessible && inherited {
                                offer(owner, m);
                            }
                        }
                        above.extend(supertypes_of(db, file_import_map.file, owner));
                    }
                    level = above;
                }
            }
            ImplicitReceiverKind::Dispatch => {
                for m in &visible_members(db, file_import_map, receiver.type_id, &package) {
                    let name = SmolStr::new(m.name.as_str());
                    if seen.insert(name.clone()) {
                        let kind = CompletionCandidateKind::Member {
                            owner: receiver.type_id,
                            member_index: m.member_index,
                        };
                        result.push(CompletionCandidate { name, kind });
                    }
                }
            }
        }
    }
    result
}

/// The members `owner` declares that code of the file `map` serves can
/// access.
fn visible_members<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    owner: TypeId<'db>,
    package: &str,
) -> Vec<vlie_def::MemberDecl> {
    vlie_def::type_decl_from(db, map.file, owner)
        .members(db)
        .iter()
        .filter(|m| visible_by_origin(db, owner, m.visibility, map.file, package))
        .cloned()
        .collect()
}

/// Layer 3: collect all declared members of the function's enclosing classes,
/// innermost first.
///
/// For `Namespace::Type`, returns nothing: `vlie-service` enumerates enclosing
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
        for m in visible_members(db, file_import_map, owner, &package) {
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
        }
    }
    result
}

/// Layers 4-8: collect candidates from explicit imports, same-package types,
/// star imports, implicit imports and module imports, each of namespace
/// `ns`, the first tier with a name winning.
///
/// Types come from the workspace type index as the file sees it
/// ([`vlie_def::ScopedTypeIndex`]), so a type of a module the file's module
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
        &smallvec::SmallVec<[crate::types::ImportTarget<'db>; 1]>,
    )> = map.explicit.iter().collect();
    explicit.sort_by_key(|(a, _)| *a);
    for (name, targets) in explicit {
        for target in targets
            .iter()
            .filter_map(|target| import_target_to_resolved(db, map.file, target))
            .map(|r| super::kotlin_scopes::source_facade_member_as_name(db, r))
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

    let index = vlie_def::ScopedTypeIndex::new(db, map.file);
    // A Kotlin file facade is a class only to Java (REQ-9913): Kotlin names
    // its top-level declarations directly.
    let kotlin = matches!(map.language, Language::Kotlin | Language::KotlinScript);
    if kotlin && ns != Namespace::Type {
        super::kotlin_scopes::own_file_top_level_names(db, map.file, |name, target| {
            // An extension property is no value without its receiver.
            if !super::shared::is_extension_property(db, map.file, &target)
                && let Some(kind) = value_candidate(&target)
            {
                offer(&SmolStr::new(name), kind);
            }
        });
    }
    let types_in = |imported: &str| -> Vec<(SmolStr, vlie_salsa::TypeId<'db>)> {
        if ns == Namespace::Value {
            return Vec::new();
        }
        let mut types = index.types_in_package(imported);
        types.retain(|(_, tid)| {
            type_is_visible(db, *tid, map.file, &package)
                && !(kotlin
                    && vlie_def::type_decl_from(db, map.file, *tid).is_kotlin_file_facade(db))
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
        let scopes = super::kotlin_scopes::KotlinScopes {
            db,
            map,
            from_file: map.file,
            from_package: &package,
            ns: Namespace::Type,
            enforce_visibility: true,
            default_imports: true,
            use_site: vlie_def::KotlinApiUseSite::Read,
        };
        for &(name, _) in vlie_common::KOTLIN_DEFAULT_NAMED_IMPORTS {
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
                let view = vlie_def::ClassViewKey::of_file(db, map.file);
                if ns != Namespace::Value {
                    for nested_name in vlie_def::declared_nested_type_names_in(db, view, *type_id) {
                        if let Some(nested) =
                            vlie_def::declared_nested_type_id_in(db, view, *type_id, &nested_name)
                        {
                            let eligible = if map.language == Language::Java {
                                crate::type_imports::is_java_importable_type(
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
                    offer_static_closure_members(db, map, *type_id, &accessible, &mut offer);
                }
            }
            StarImportSource::Static(type_id) => {
                if ns != Namespace::Type {
                    offer_static_closure_members(db, map, *type_id, &accessible, &mut offer);
                }
                if ns != Namespace::Value {
                    let view = vlie_def::ClassViewKey::of_file(db, map.file);
                    for nested_name in closure_member_type_names(db, map.file, view, *type_id) {
                        if let Some(nested) =
                            crate::resolve_nested_type_in(db, view, *type_id, &nested_name)
                                .type_id()
                        {
                            let eligible = is_static_imported_member(
                                db,
                                map.file,
                                &ResolvedName::Type(nested),
                            ) && if map.language == Language::Java {
                                crate::type_imports::is_java_importable_type(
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
            }
        }
    }

    // The other builtins, as `UInt`, come in with the default star imports,
    // and are modeled where nothing declares them.
    if kotlin && ns != Namespace::Value {
        for builtin in vlie_def::kotlin_builtin_names() {
            if let Some(type_id) = vlie_def::kotlin_builtin_type_id(db, builtin) {
                offer(
                    &SmolStr::new_static(builtin),
                    CompletionCandidateKind::Type(type_id),
                );
            }
        }
    }

    result
}

/// Enumerate static-importable members of `type_id` via `members_over_type_closure`
/// so JLS 8.3 field hiding, interface-static exclusion, and visibility match
/// name lookup exactly.
fn offer_static_closure_members<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    type_id: TypeId<'db>,
    accessible: &dyn Fn(&ResolvedName<'db>) -> bool,
    offer: &mut dyn FnMut(&SmolStr, CompletionCandidateKind<'db>),
) {
    let mut walked: FxHashSet<TypeId<'db>> = FxHashSet::default();
    let mut seen_names: FxHashSet<SmolStr> = FxHashSet::default();
    let mut names: Vec<SmolStr> = Vec::new();
    let mut frontier = vec![type_id];
    while !frontier.is_empty() {
        let mut next = Vec::new();
        for owner in frontier {
            if !walked.insert(owner) {
                continue;
            }
            let decl = vlie_def::type_decl_from(db, map.file, owner);
            for m in decl.members(db).iter() {
                let name = SmolStr::new(m.name.as_str());
                if seen_names.insert(name.clone()) {
                    names.push(name);
                }
            }
            next.extend(supertypes_of(db, map.file, owner));
        }
        frontier = next;
    }
    for name in names {
        for target in members_over_type_closure(db, type_id, &name, map.file) {
            if is_static_imported_member(db, map.file, &target)
                && accessible(&target)
                && let Some(kind) = value_candidate(&target)
            {
                offer(&name, kind);
                break;
            }
        }
    }
}

/// Distinct member-type names across `tid` and its supertype closure.
fn closure_member_type_names<'db>(
    db: &'db dyn Db,
    from_file: vlie_salsa::FileId,
    view: vlie_def::ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Vec<SmolStr> {
    let mut walked: FxHashSet<TypeId<'db>> = FxHashSet::default();
    let mut seen: FxHashSet<SmolStr> = FxHashSet::default();
    let mut names = Vec::new();
    let mut frontier = vec![tid];
    while !frontier.is_empty() {
        let mut next = Vec::new();
        for owner in frontier {
            if !walked.insert(owner) {
                continue;
            }
            for name in vlie_def::declared_nested_type_names_in(db, view, owner) {
                if seen.insert(name.clone()) {
                    names.push(name);
                }
            }
            next.extend(supertypes_of(db, from_file, owner));
        }
        frontier = next;
    }
    names
}
