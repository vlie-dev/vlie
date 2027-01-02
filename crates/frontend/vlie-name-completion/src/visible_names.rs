// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The names visible at a scope, which completion offers.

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
    capture_scope, class_layers, enclosing_alias_class, is_kotlin_declared, is_static_member,
    nested_alias_names, superclass_chain, with_held_instances,
};
use vlie_name_resolution::resolve::member_closure::{
    InheritancePath, same_package_supertypes, supertypes_of,
};
use vlie_name_resolution::resolve::member_shape::is_interface_type;
use vlie_name_resolution::resolve::shared::{join_package, package_to_string};
use vlie_name_resolution::resolve::visibility::{
    import_target_to_resolved, is_resolved_name_visible, is_static_imported_member,
    java_import_reaches, type_is_visible, visible_by_origin,
};
use vlie_name_resolution::resolve::{
    ResolutionFacts, WrittenFacts, is_kotlin_callable_available, is_kotlin_member_available,
};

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
    let scopes = Scopes {
        db,
        map: file_import_map,
        package: package_to_string(&file_import_map.package),
        ns,
    };
    let mut lexical = Vec::new();
    if ns != Namespace::Type {
        lexical = collect_locals(db, file_import_map, func, bws, scope, facts);
    }
    scopes.around_body_class(func, facts, &mut lexical);
    let hidden_dispatch = if file_import_map.language.is_kotlin() && ns != Namespace::Type {
        scopes.extension_receivers(func, bws, scope, &mut lexical)
    } else {
        None
    };
    scopes.enclosing_classes(&enclosing_type_ids(db, func), hidden_dispatch, &mut lexical);
    let file_level = collect_import_candidates(db, file_import_map, ns);

    // Merge in priority order, deduplicating by name. Every layer yields only
    // candidates of `ns`, so a name of the other namespace never claims a
    // name here.
    let mut seen: FxHashSet<SmolStr> = FxHashSet::default();
    let mut all = Vec::new();
    for candidate in lexical.into_iter().chain(file_level) {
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

/// A member of a class that a simple name can mean.
struct ScopeMember<'db> {
    owner: TypeId<'db>,
    member_index: u32,
    name: SmolStr,
    kind: ScopeMemberKind,
    visibility: vlie_item_tree::Visibility,
    modifiers: vlie_item_tree::Modifiers,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum ScopeMemberKind {
    /// A Java field, which hides the inherited variables of its name.
    Field,
    EnumConstant,
    Property,
    /// A Kotlin property with a receiver, which no simple name means.
    ExtensionProperty,
    Method,
}

impl<'db> ScopeMember<'db> {
    fn is_method(&self) -> bool {
        self.kind == ScopeMemberKind::Method
    }

    fn resolved(&self) -> ResolvedName<'db> {
        ResolvedName::Member {
            owner: self.owner,
            member_index: self.member_index,
        }
    }

    fn candidate(self) -> CompletionCandidate<'db> {
        CompletionCandidate {
            name: self.name,
            kind: CompletionCandidateKind::Member {
                owner: self.owner,
                member_index: self.member_index,
            },
        }
    }
}

/// The members `owner` itself declares, whether the item tree, a class file or
/// a body declares it.
fn declared_members<'db>(
    db: &'db dyn Db,
    file: vlie_salsa::FileId,
    owner: TypeId<'db>,
) -> Vec<ScopeMember<'db>> {
    use vlie_declaration_types::MemberDeclKind;
    use vlie_item_tree::{MemberItem, Modifiers, Visibility};
    if matches!(
        owner.origin(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        let members = vlie_hir_queries::local_or_anon_members(db, owner);
        return (0..)
            .zip(members.iter().flat_map(|members| members.iter()))
            .filter_map(|(member_index, member)| {
                let (name, kind, visibility, modifiers) = match member {
                    MemberItem::Field(f) => {
                        (&f.name, ScopeMemberKind::Field, f.visibility, f.modifiers)
                    }
                    MemberItem::EnumConstant(c) => (
                        &c.name,
                        ScopeMemberKind::EnumConstant,
                        Visibility::Public,
                        Modifiers::STATIC,
                    ),
                    MemberItem::Property(p) => (
                        &p.name,
                        if p.receiver_type.is_some() {
                            ScopeMemberKind::ExtensionProperty
                        } else {
                            ScopeMemberKind::Property
                        },
                        p.visibility,
                        p.modifiers,
                    ),
                    MemberItem::Method(m) => {
                        (&m.name, ScopeMemberKind::Method, m.visibility, m.modifiers)
                    }
                    _ => return None,
                };
                Some(ScopeMember {
                    owner,
                    member_index,
                    name: SmolStr::new(name.as_str()),
                    kind,
                    visibility,
                    modifiers,
                })
            })
            .collect();
    }
    let mut declared = Vec::new();
    for part in vlie_declaration_index::source_facade_parts(db, owner) {
        let decl = vlie_declaration_index::type_decl_from(db, file, part);
        declared.extend(decl.members(db).iter().filter_map(|m| {
            let kind = match m.kind {
                MemberDeclKind::Field { .. } => ScopeMemberKind::Field,
                MemberDeclKind::EnumConstant => ScopeMemberKind::EnumConstant,
                MemberDeclKind::Property {
                    receiver_type_index: Some(_),
                    ..
                } => ScopeMemberKind::ExtensionProperty,
                MemberDeclKind::Property { .. } => ScopeMemberKind::Property,
                MemberDeclKind::Method { .. } => ScopeMemberKind::Method,
                _ => return None,
            };
            Some(ScopeMember {
                owner: part,
                member_index: m.member_index,
                name: SmolStr::new(m.name.as_str()),
                kind,
                visibility: m.visibility,
                modifiers: m.modifiers,
            })
        }));
    }
    declared
}

/// Visit the members `taken` takes that `root` declares or inherits, nearest
/// class first, leaving out a field hidden on every path to it (JLS 8.3) and a
/// member `root` doesn't inherit (JLS 8.4.8, 9.2, 9.4.1). Access is the
/// visitor's to check.
fn for_each_inherited_member<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    root: TypeId<'db>,
    taken: &dyn Fn(&ScopeMember<'db>) -> bool,
    visit: &mut dyn FnMut(ScopeMember<'db>),
) {
    let is_kotlin = map.language.is_kotlin();
    let mut declared: FxHashMap<TypeId<'db>, Vec<ScopeMember<'db>>> = FxHashMap::default();
    let (bfs_order, hidden_all) = compute_hidden_on_all_paths(
        root,
        |owner| {
            let mut members = declared_members(db, map.file, owner);
            members.retain(taken);
            let fields = members
                .iter()
                .filter(|m| m.kind == ScopeMemberKind::Field)
                .map(|m| m.name.clone())
                .collect();
            declared.insert(owner, members);
            fields
        },
        |owner| supertypes_of(db, map.file, owner).into_iter().collect(),
    );
    let root_is_interface = is_interface_type(db, root);
    let same_package = if is_kotlin {
        FxHashSet::default()
    } else {
        same_package_supertypes(db, map.file, root)
    };
    for owner in bfs_order {
        let hidden = &hidden_all[&owner];
        let owner_is_interface = is_interface_type(db, owner);
        for m in declared.remove(&owner).into_iter().flatten() {
            // A Kotlin property of a hidden name is read by its getter.
            let hideable = !m.is_method() && !(is_kotlin && m.kind == ScopeMemberKind::Property);
            if hideable && hidden.contains(&m.name) {
                continue;
            }
            let inherited = owner == root
                || InheritancePath {
                    language: map.language,
                    root_is_interface,
                    declaring_is_interface: owner_is_interface,
                    same_package: same_package.contains(&owner),
                    enforce_visibility: true,
                }
                .allows(m.visibility, m.modifiers, m.is_method());
            if inherited {
                visit(m);
            }
        }
    }
}

/// The member classes that the class `layer` of `body`, whose identity is
/// `owner`, declares itself.
fn member_classes_in_body<'db>(
    db: &'db dyn Db,
    body: &vlie_hir_queries::Body<'db>,
    layer: vlie_hir_queries::InnerClass,
    owner: TypeId<'db>,
) -> Vec<CompletionCandidate<'db>> {
    use vlie_hir_queries::InnerClass;
    body.local_classes
        .iter()
        .filter(|class| match layer {
            InnerClass::Local(index) => class.parent_local_index == Some(index),
            InnerClass::Anonymous(index) => class.parent_anonymous_index == Some(index),
        })
        .filter_map(|class| {
            let name = vlie_salsa::Name::new(db, class.name.clone());
            let nested = *vlie_name_resolution::resolved_nested_types(db, owner, name).first()?;
            Some(CompletionCandidate {
                name: class.name.clone(),
                kind: CompletionCandidateKind::Type(nested),
            })
        })
        .collect()
}

/// Collects the names of the scopes between a body's locals and its file's
/// imports, in the order name resolution walks them.
struct Scopes<'a, 'db> {
    db: &'db dyn Db,
    map: &'a FileImportMap<'db>,
    package: SmolStr,
    ns: Namespace,
}

impl<'db> Scopes<'_, 'db> {
    /// The members a simple name in the file reaches among those `root`
    /// declares or inherits, static ones, instance ones or both.
    fn members(
        &self,
        root: TypeId<'db>,
        statics: Option<bool>,
        visit: &mut dyn FnMut(ScopeMember<'db>),
    ) {
        let (db, file) = (self.db, self.map.file);
        let is_kotlin = self.map.language.is_kotlin();
        let taken = |m: &ScopeMember<'db>| {
            statics.is_none_or(|statics| is_static_member(db, file, &m.resolved()) == statics)
        };
        for_each_inherited_member(db, self.map, root, &taken, &mut |m| {
            let declared_in_body = matches!(
                m.owner.origin(db),
                DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
            );
            let reached = (declared_in_body
                || visible_by_origin(db, m.owner, m.visibility, file, &self.package))
                && (!is_kotlin
                    || (m.kind != ScopeMemberKind::ExtensionProperty
                        && is_kotlin_member_available(
                            db,
                            m.owner,
                            m.member_index,
                            file,
                            vlie_declaration_index::KotlinApiUseSite::Read,
                        )));
            if reached {
                visit(m);
            }
        });
    }

    /// The scopes of one Kotlin class around the use: the members of its
    /// instance when `held`, then for the class and each superclass its
    /// static scope and the members of its companion, without what is private
    /// in a superclass.
    fn kotlin_class(
        &self,
        class: TypeId<'db>,
        access: &[TypeId<'db>],
        held: bool,
        out: &mut Vec<CompletionCandidate<'db>>,
    ) {
        let (db, file) = (self.db, self.map.file);
        let values = self.ns != Namespace::Type;
        if values && held {
            self.members(class, Some(false), &mut |m| out.push(m.candidate()));
        }
        let view = vlie_declaration_index::ClassViewKey::of_file(db, file);
        for level in superclass_chain(db, file, class) {
            let hides =
                |visibility| level != class && visibility == vlie_item_tree::Visibility::Private;
            let type_hidden = |class| {
                hides(vlie_declaration_index::type_decl_from(db, file, class).visibility(db))
            };
            if values {
                // A Kotlin class has no static member of its superclass, whose
                // own static scope comes next.
                let inherits_statics = !is_kotlin_declared(db, file, level);
                self.members(level, Some(true), &mut |m| {
                    if inherits_statics || m.owner == level {
                        out.push(m.candidate());
                    }
                });
            }
            if self.ns != Namespace::Value {
                let declared =
                    vlie_declaration_index::declared_nested_type_names_in(db, view, level);
                out.extend(declared.into_iter().filter_map(|name| {
                    let nested =
                        vlie_declaration_index::declared_nested_type_id_in(db, view, level, &name)?;
                    (type_is_visible(db, nested, file, &self.package) && !type_hidden(nested))
                        .then_some(CompletionCandidate {
                            name,
                            kind: CompletionCandidateKind::Type(nested),
                        })
                }));
                out.extend(
                    nested_alias_names(db, view, level)
                        .into_iter()
                        .filter_map(|name| {
                            let aliased =
                                enclosing_alias_class(db, file, level, access, &name, true, true)?;
                            Some(CompletionCandidate {
                                name,
                                kind: CompletionCandidateKind::Type(aliased),
                            })
                        }),
                );
            }
            if values
                && let Some(companion) =
                    vlie_declaration_index::companion_type_id_in(db, view, level)
                && !type_hidden(companion)
            {
                self.members(companion, None, &mut |m| {
                    if !hides(m.visibility) {
                        out.push(m.candidate());
                    }
                });
            }
        }
    }

    /// For a member of a class declared in a body, the members of each such
    /// class around the use and the locals of each body around those.
    ///
    /// A Java class layer comes before the locals of the body that declares it
    /// (JLS 6.4.1, 15.9.5), and its methods, which hide no variable (JLS
    /// 6.5.7.1), after every one of them. Kotlin asks the locals of every body
    /// first.
    fn around_body_class(
        &self,
        func: FunctionLoc<'db>,
        facts: &dyn ResolutionFacts<'db>,
        out: &mut Vec<CompletionCandidate<'db>>,
    ) {
        use vlie_hir_queries::InnerClass;
        let db = self.db;
        let is_kotlin = self.map.language.is_kotlin();
        let mut after = Vec::new();
        let mut visited = FxHashSet::default();
        let mut current = func;
        while visited.insert(current)
            && let Some(class) = current.inner_class(db)
        {
            let creator = vlie_hir_queries::declaring_function(db, current);
            let creator_body = vlie_hir_queries::function_body(db, creator);
            let layers = class_layers(&creator_body.body, class);
            for &layer in &layers {
                let owner = match layer {
                    InnerClass::Anonymous(index) => Some(
                        vlie_hir_queries::anonymous_class_type_id(db, creator, index),
                    ),
                    InnerClass::Local(index) => vlie_hir_queries::local_class_type_id(
                        db,
                        &creator_body.body,
                        creator,
                        index,
                    ),
                };
                let Some(owner) = owner else {
                    continue;
                };
                if self.ns != Namespace::Value {
                    after.extend(member_classes_in_body(db, &creator_body.body, layer, owner));
                }
                if is_kotlin {
                    self.kotlin_class(owner, &[owner], true, &mut after);
                } else {
                    self.java_class(owner, out, &mut after);
                }
            }
            if self.ns == Namespace::Type {
                current = creator;
                continue;
            }
            let outermost = layers.last().copied().unwrap_or(class);
            let scope = capture_scope(&creator_body, outermost);
            let locals = collect_locals(db, self.map, creator, &creator_body, scope, facts);
            out.extend(locals.into_iter().map(|local| CompletionCandidate {
                kind: match local.kind {
                    CompletionCandidateKind::Local(binding) => CompletionCandidateKind::Captured {
                        owner: creator,
                        binding,
                    },
                    kind => kind,
                },
                name: local.name,
            }));
            current = creator;
        }
        out.append(&mut after);
    }

    /// The members of the Kotlin extension receivers in force, in the order
    /// [`receivers::receivers_in_force`] walks them. The dispatch receiver is
    /// the innermost enclosing class.
    fn extension_receivers(
        &self,
        func: FunctionLoc<'db>,
        bws: &BodyWithSourceMap<'db>,
        scope: ScopeIdx<'db>,
        out: &mut Vec<CompletionCandidate<'db>>,
    ) -> Option<TypeId<'db>> {
        let db = self.db;
        let static_receivers = receivers::compute_static_receivers(db, self.map, func);
        // Code outside a class can't access its private members.
        let enclosing = enclosing_type_ids(db, func);
        let mut hidden_dispatch = static_receivers
            .iter()
            .find(|receiver| receiver.kind == ImplicitReceiverKind::Dispatch)
            .map(|receiver| receiver.type_id);
        for receiver in
            receivers::receivers_in_force(db, func.file(db), bws, scope, &static_receivers)
        {
            if receiver.kind == ImplicitReceiverKind::Dispatch {
                hidden_dispatch = None;
                continue;
            }
            self.members(receiver.type_id, Some(false), &mut |m| {
                if m.visibility != vlie_item_tree::Visibility::Private
                    || enclosing.contains(&m.owner)
                {
                    out.push(CompletionCandidate {
                        name: m.name,
                        kind: CompletionCandidateKind::Extension {
                            receiver: m.owner,
                            member_index: m.member_index,
                        },
                    });
                }
            });
        }
        hidden_dispatch
    }

    /// The members and member types of the classes around the use, innermost
    /// first. A Java method hides no variable, so the methods of every class
    /// come after the variables.
    fn enclosing_classes(
        &self,
        enclosing: &[TypeId<'db>],
        hidden_dispatch: Option<TypeId<'db>>,
        out: &mut Vec<CompletionCandidate<'db>>,
    ) {
        let (db, file) = (self.db, self.map.file);
        if self.map.language.is_kotlin() {
            for (class, held) in with_held_instances(db, file, enclosing) {
                self.kotlin_class(
                    class,
                    enclosing,
                    held && hidden_dispatch != Some(class),
                    out,
                );
            }
            return;
        }
        let mut methods = Vec::new();
        for &class in enclosing {
            self.java_class(class, out, &mut methods);
        }
        out.append(&mut methods);
    }

    /// The variables and member types of one Java class around the use, and
    /// apart from them its methods.
    fn java_class(
        &self,
        class: TypeId<'db>,
        out: &mut Vec<CompletionCandidate<'db>>,
        methods: &mut Vec<CompletionCandidate<'db>>,
    ) {
        let (db, file) = (self.db, self.map.file);
        if self.ns != Namespace::Type {
            self.members(class, None, &mut |m| {
                if m.is_method() {
                    methods.push(m.candidate());
                } else {
                    out.push(m.candidate());
                }
            });
        }
        if self.ns != Namespace::Value {
            let view = vlie_declaration_index::ClassViewKey::of_file(db, file);
            let visible = |nested| type_is_visible(db, nested, file, &self.package);
            offer_member_types(db, view, class, &visible, &mut |name, kind| {
                out.push(CompletionCandidate {
                    name: name.clone(),
                    kind,
                });
            });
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
            .filter(|target| {
                !map.language.is_kotlin()
                    || (is_kotlin_callable_available(db, target, map.file)
                        && !vlie_name_resolution::resolve::shared::is_extension_property(
                            db, map.file, target,
                        ))
            })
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
            StarImportSource::Type(type_id) | StarImportSource::Alias(type_id) => {
                let view = vlie_declaration_index::ClassViewKey::of_file(db, map.file);
                if ns != Namespace::Value && !matches!(star.source, StarImportSource::Alias(_)) {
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
                    let importable = |nested| {
                        is_static_imported_member(db, map.file, &ResolvedName::Type(nested))
                            && vlie_name_resolution::type_imports::is_java_importable_type(
                                db, view, nested, &package,
                            )
                    };
                    offer_member_types(db, view, *type_id, &importable, &mut offer);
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

/// Enumerate the static members of `type_id` and its supertypes that an import
/// of all of them brings in: for Java those the importing package can access
/// (JLS 7.5.4), which a `private` member of the same file isn't, and for Kotlin
/// what a Java class has, since a Kotlin class inherits no static member.
fn offer_static_closure_members<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    type_id: TypeId<'db>,
    package: &str,
    offer: &mut dyn FnMut(&SmolStr, CompletionCandidateKind<'db>),
) {
    use vlie_item_tree::Modifiers;
    let is_java = map.language == Language::Java;
    let inherits_statics = is_java || !is_kotlin_declared(db, map.file, type_id);
    for_each_inherited_member(db, map, type_id, &|_| true, &mut |m| {
        let is_static = m.modifiers.contains(Modifiers::STATIC)
            || m.kind == ScopeMemberKind::EnumConstant
            // Every field of an interface is static (JLS 9.3).
            || (m.kind == ScopeMemberKind::Field && is_interface_type(db, m.owner));
        let eligible = is_static
            && (inherits_statics || m.owner == type_id)
            && if is_java {
                java_import_reaches(db, m.owner, m.visibility, package)
            } else {
                visible_by_origin(db, m.owner, m.visibility, map.file, package)
                    && is_kotlin_member_available(
                        db,
                        m.owner,
                        m.member_index,
                        map.file,
                        vlie_declaration_index::KotlinApiUseSite::Read,
                    )
            };
        if eligible {
            let candidate = m.candidate();
            offer(&candidate.name, candidate.kind);
        }
    });
}

/// Enumerate the member types `is_eligible` takes that `tid` declares or
/// inherits, leaving out a hidden one and a name it inherits from two
/// supertypes (JLS 8.5).
fn offer_member_types<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    tid: TypeId<'db>,
    is_eligible: &dyn Fn(TypeId<'db>) -> bool,
    offer: &mut dyn FnMut(&SmolStr, CompletionCandidateKind<'db>),
) {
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
