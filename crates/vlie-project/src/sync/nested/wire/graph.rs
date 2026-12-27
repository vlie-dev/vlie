// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! POM dependency parsing, outer Gradle module matching, and cycle-safe
//! Maven reactor-sibling traversal for nested Maven-to-Gradle wiring.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};

use super::super::super::config::{
    ClasspathItem, CompilationConfig, DependencyConfig, ModuleConfig, ProjectConfig,
};

#[derive(Clone, Debug)]
pub(super) struct DeclaredDependency {
    pub(super) group: Option<String>,
    pub(super) artifact: String,
    pub(super) version: Option<String>,
    pub(super) scope: String,
    pub(super) optional: bool,
    pub(super) exclusions: Vec<(String, String)>,
}

impl DeclaredDependency {
    pub(super) fn coord_string(&self) -> String {
        match (self.group.as_deref(), self.version.as_deref()) {
            (Some(g), Some(v)) => format!("{g}:{}:{v}", self.artifact),
            (Some(g), None) => format!("{g}:{}", self.artifact),
            (None, Some(v)) => format!("{}:{v}", self.artifact),
            (None, None) => self.artifact.clone(),
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct MatchedSibling {
    pub(super) outer_id: String,
    pub(super) scope: String,
    pub(super) coord: String,
    pub(super) group: Option<String>,
    pub(super) artifact: String,
    pub(super) pom_order: Option<usize>,
    pub(super) via_sibling: Option<String>,
}

#[derive(Clone, Debug)]
pub(super) struct AmbiguousSibling {
    pub(super) coord: String,
    pub(super) group: Option<String>,
    pub(super) artifact: String,
    pub(super) scope: String,
    pub(super) outer_ids: Vec<String>,
}

#[derive(Clone, Debug)]
pub(super) struct UnwiredCoord {
    pub(super) coord: String,
    pub(super) group: Option<String>,
    pub(super) artifact: String,
    pub(super) scope: String,
}

pub(super) struct ModuleWiringPlan {
    pub(super) id: String,
    pub(super) declared: Vec<DeclaredDependency>,
    pub(super) matched: Vec<MatchedSibling>,
    pub(super) ambiguous: Vec<AmbiguousSibling>,
    pub(super) unwired: Vec<UnwiredCoord>,
}

#[derive(Clone, Debug)]
struct SiblingEdge {
    target_id: String,
    scope: String,
    pom_order: Option<usize>,
    optional: bool,
    exclusions: Vec<(String, String)>,
}

pub(super) struct OuterModule<'a> {
    pub(super) id: &'a str,
    pub(super) group: Option<&'a str>,
    pub(super) artifact: &'a str,
}

pub(super) enum OuterMatch<'c, 'a> {
    Unique(&'c OuterModule<'a>),
    Ambiguous(Vec<&'c OuterModule<'a>>),
    None,
}

impl<'a> OuterModule<'a> {
    pub(super) fn of(module: &'a ModuleConfig) -> Option<Self> {
        let id = module.id.as_str();
        match &module.coordinates {
            Some(coordinates) => Some(Self {
                id,
                group: coordinates.known_group(),
                artifact: coordinates.artifact.as_str(),
            }),
            None => id
                .rsplit(':')
                .next()
                .filter(|s| !s.is_empty())
                .map(|artifact| Self {
                    id,
                    group: None,
                    artifact,
                }),
        }
    }

    pub(super) fn named_by<'c>(
        candidates: &'c [OuterModule<'a>],
        group: Option<&str>,
        artifact: &str,
    ) -> OuterMatch<'c, 'a> {
        let classify = |mut found: Vec<&'c OuterModule<'a>>| match found.len() {
            0 => OuterMatch::None,
            1 => OuterMatch::Unique(found.pop().expect("len == 1")),
            _ => {
                found.sort_by_key(|c| c.id);
                OuterMatch::Ambiguous(found)
            }
        };
        let same_artifact = || candidates.iter().filter(|c| c.artifact == artifact);
        let Some(group) = group else {
            return classify(same_artifact().collect());
        };
        let exact: Vec<_> = same_artifact().filter(|c| c.group == Some(group)).collect();
        if !exact.is_empty() {
            return classify(exact);
        }
        let groupless: Vec<_> = same_artifact().filter(|c| c.group.is_none()).collect();
        if !groupless.is_empty() {
            return classify(groupless);
        }
        classify(same_artifact().collect())
    }
}

struct MatchContext<'a> {
    candidates: &'a [OuterModule<'a>],
    pool: &'a [DependencyConfig],
}

impl<'a> MatchContext<'a> {
    fn record_outer_match(
        &self,
        module: &ModuleConfig,
        dep: &DeclaredDependency,
        scope: &str,
        pom_order: Option<usize>,
        via_sibling: Option<&str>,
        plan: &mut ModuleWiringPlan,
    ) -> OuterMatchKind {
        if dep
            .group
            .as_deref()
            .is_some_and(|g| resolved_by(module, self.pool, g, &dep.artifact))
        {
            return OuterMatchKind::ResolvedOnDisk;
        }
        match OuterModule::named_by(self.candidates, dep.group.as_deref(), &dep.artifact) {
            OuterMatch::Unique(outer) => {
                if let Some(existing) = plan.matched.iter_mut().find(|m| m.outer_id == outer.id) {
                    if maven_scope_rank(scope) > maven_scope_rank(&existing.scope) {
                        existing.scope = scope.to_string();
                    }
                    if existing.pom_order.is_none() {
                        existing.pom_order = pom_order;
                    }
                } else {
                    plan.matched.push(MatchedSibling {
                        outer_id: outer.id.to_string(),
                        scope: scope.to_string(),
                        coord: dep.coord_string(),
                        group: dep.group.clone(),
                        artifact: dep.artifact.clone(),
                        pom_order,
                        via_sibling: via_sibling.map(str::to_string),
                    });
                }
                OuterMatchKind::Unique
            }
            OuterMatch::Ambiguous(outs) => {
                let outer_ids: Vec<String> = outs.iter().map(|o| o.id.to_string()).collect();
                if let Some(existing) = plan
                    .ambiguous
                    .iter_mut()
                    .find(|a| a.artifact == dep.artifact && a.group == dep.group)
                {
                    if maven_scope_rank(scope) > maven_scope_rank(&existing.scope) {
                        existing.scope = scope.to_string();
                    }
                } else {
                    plan.ambiguous.push(AmbiguousSibling {
                        coord: dep.coord_string(),
                        group: dep.group.clone(),
                        artifact: dep.artifact.clone(),
                        scope: scope.to_string(),
                        outer_ids,
                    });
                }
                OuterMatchKind::Ambiguous
            }
            OuterMatch::None => OuterMatchKind::None,
        }
    }
}

enum OuterMatchKind {
    ResolvedOnDisk,
    Unique,
    Ambiguous,
    None,
}

pub(super) type ModuleCoordMap = FxHashMap<String, (Option<String>, String)>;

struct SiblingTraversalItem {
    cur_sib_id: String,
    parent_scope: String,
    anchor_pom_order: Option<usize>,
    direct_sib_id: String,
    exclusions: Vec<(String, String)>,
}

/// Build per-module wiring plans and coordinate lookup table for all nested
/// Maven modules merged under `rel`.
pub(super) fn build_wiring_plans(
    outer: &ProjectConfig,
    nested_dir: &Path,
    rel: &str,
    is_nested: impl Fn(&str) -> bool,
) -> (Vec<ModuleWiringPlan>, ModuleCoordMap) {
    let candidates: Vec<OuterModule> = outer
        .modules
        .iter()
        .filter(|m| !is_nested(&m.id))
        .filter_map(OuterModule::of)
        .collect();
    let rel_dir = rel.trim_matches('/');

    let mut declared_by_nested: FxHashMap<String, Vec<DeclaredDependency>> = FxHashMap::default();
    let mut has_parsed_pom: FxHashSet<String> = FxHashSet::default();
    let mut module_coords: FxHashMap<String, (Option<String>, String)> = FxHashMap::default();
    for m in &outer.modules {
        if let Some(coords) = &m.coordinates {
            module_coords.insert(
                m.id.clone(),
                (
                    coords.known_group().map(str::to_string),
                    coords.artifact.clone(),
                ),
            );
        } else if let Some(artifact) = m.id.rsplit(':').next().filter(|s| !s.is_empty()) {
            module_coords.insert(m.id.clone(), (None, artifact.to_string()));
        }
    }

    for m in outer.modules.iter().filter(|m| is_nested(&m.id)) {
        let Some(path) = m.path.as_deref() else {
            continue;
        };
        let path = Path::new(path);
        let dir = if path.is_absolute() {
            path.to_path_buf()
        } else if let Ok(stripped) = path.strip_prefix(rel_dir) {
            nested_dir.join(stripped)
        } else {
            continue;
        };
        let poms = inherited_poms(&dir, nested_dir);
        let docs: Vec<roxmltree::Document> = poms
            .iter()
            .filter_map(|xml| roxmltree::Document::parse(xml).ok())
            .collect();
        if let Some(own) = docs.first() {
            has_parsed_pom.insert(m.id.clone());
            let group = pom_group(own);
            let artifact = child_text(own.root_element(), "artifactId");
            if let Some(artifact) = artifact {
                module_coords
                    .entry(m.id.clone())
                    .and_modify(|(g, a)| {
                        if g.is_none() {
                            *g = group.clone();
                        }
                        if a.is_empty() {
                            *a = artifact.clone();
                        }
                    })
                    .or_insert((group, artifact));
            }
        }
        declared_by_nested.insert(m.id.clone(), declared_dependencies(&docs));
    }

    let nested_modules: Vec<&ModuleConfig> =
        outer.modules.iter().filter(|m| is_nested(&m.id)).collect();
    let nested_by_id: FxHashMap<&str, &ModuleConfig> =
        nested_modules.iter().map(|&m| (m.id.as_str(), m)).collect();

    let find_nested_sibling =
        |self_id: &str, group: Option<&str>, artifact: &str| -> Option<String> {
            let matches: Vec<&str> = nested_modules
                .iter()
                .filter(|m| m.id != self_id)
                .filter(|m| {
                    module_coords.get(&m.id).is_some_and(|(mg, ma)| {
                        ma == artifact
                            && match (group, mg.as_deref()) {
                                (Some(g), Some(mg)) => g == mg,
                                _ => true,
                            }
                    })
                })
                .map(|m| m.id.as_str())
                .collect();
            (matches.len() == 1).then(|| matches[0].to_string())
        };

    // Reconcile each nested module's outgoing reactor-sibling edges once
    // before traversal. Keep POM edges separate from model-only fallback edges
    // so flattened `module_deps` / `classpath` edges on a transitive sibling
    // whose POM was parsed never bypass optional or provided POM edges.
    let mut pom_edges_by_nested: FxHashMap<String, Vec<SiblingEdge>> = FxHashMap::default();
    let mut model_edges_by_nested: FxHashMap<String, Vec<SiblingEdge>> = FxHashMap::default();
    for &m in &nested_modules {
        let mut pom_edges: Vec<SiblingEdge> = Vec::new();
        let mut pom_declared_targets: FxHashSet<String> = FxHashSet::default();
        if let Some(declared) = declared_by_nested.get(&m.id) {
            for (pom_index, dep) in declared.iter().enumerate() {
                if let Some(sib_id) =
                    find_nested_sibling(&m.id, dep.group.as_deref(), &dep.artifact)
                {
                    pom_declared_targets.insert(sib_id.clone());
                    if let Some(existing) = pom_edges.iter_mut().find(|e| e.target_id == sib_id) {
                        if maven_scope_rank(&dep.scope) > maven_scope_rank(&existing.scope) {
                            existing.scope.clone_from(&dep.scope);
                        }
                        existing.optional &= dep.optional;
                        for ex in &dep.exclusions {
                            if !existing.exclusions.contains(ex) {
                                existing.exclusions.push(ex.clone());
                            }
                        }
                    } else {
                        pom_edges.push(SiblingEdge {
                            target_id: sib_id,
                            scope: dep.scope.clone(),
                            pom_order: Some(pom_index),
                            optional: dep.optional,
                            exclusions: dep.exclusions.clone(),
                        });
                    }
                }
            }
        }
        let mut model_edges: Vec<SiblingEdge> = Vec::new();
        let mut add_model_edge = |target_id: &str, scope: &str| {
            if target_id == m.id
                || !is_nested(target_id)
                || pom_declared_targets.contains(target_id)
            {
                return;
            }
            if let Some(existing) = model_edges.iter_mut().find(|e| e.target_id == target_id) {
                if maven_scope_rank(scope) > maven_scope_rank(&existing.scope) {
                    existing.scope = scope.to_string();
                }
            } else {
                model_edges.push(SiblingEdge {
                    target_id: target_id.to_string(),
                    scope: scope.to_string(),
                    pom_order: None,
                    optional: false,
                    exclusions: Vec::new(),
                });
            }
        };
        for edge in &m.module_deps {
            add_model_edge(&edge.id, &edge.scope);
        }
        for comp in &m.compilations {
            let scope = if comp.compiles_tests() {
                "test"
            } else {
                "compile"
            };
            for item in &comp.classpath {
                if let ClasspathItem::Compilation { module: dep_id, .. } = item {
                    add_model_edge(dep_id, scope);
                }
            }
        }
        pom_edges_by_nested.insert(m.id.clone(), pom_edges);
        model_edges_by_nested.insert(m.id.clone(), model_edges);
    }

    // Whether `coord` is declared or recorded on any sibling reachable from
    // `origin_id` (across all POM/model edges, including optional/test/provided).
    // If a sibling owns `coord`, the main BFS either visits that sibling
    // directly (for transitive edges) or intentionally skips it (for
    // non-transitive edges), so `origin_id` must not blindly carry it forward.
    let coord_explained_by_sibling =
        |origin_id: &str, coord: &str, cg: Option<&str>, ca: &str| -> bool {
            let mut seen: FxHashSet<&str> = FxHashSet::default();
            let mut stack: Vec<&str> = Vec::new();
            seen.insert(origin_id);
            for edges in [
                pom_edges_by_nested.get(origin_id),
                model_edges_by_nested.get(origin_id),
            ]
            .into_iter()
            .flatten()
            {
                for e in edges {
                    if seen.insert(e.target_id.as_str()) {
                        stack.push(e.target_id.as_str());
                    }
                }
            }
            while let Some(sib) = stack.pop() {
                if declared_by_nested.get(sib).is_some_and(|deps| {
                    deps.iter().any(|d| {
                        d.artifact == ca && cg.is_none_or(|g| d.group.as_deref() == Some(g))
                    })
                }) {
                    return true;
                }
                if nested_by_id.get(sib).is_some_and(|sm| {
                    sm.unresolved_dependencies
                        .iter()
                        .any(|c| unresolved_coord_matches(c, cg, ca) || c == coord)
                }) {
                    return true;
                }
                for edges in [pom_edges_by_nested.get(sib), model_edges_by_nested.get(sib)]
                    .into_iter()
                    .flatten()
                {
                    for e in edges {
                        if seen.insert(e.target_id.as_str()) {
                            stack.push(e.target_id.as_str());
                        }
                    }
                }
            }
            false
        };

    let ctx = MatchContext {
        candidates: &candidates,
        pool: &outer.jar_pool,
    };

    let mut plans: Vec<ModuleWiringPlan> = Vec::new();
    for &m in &nested_modules {
        let declared = declared_by_nested.get(&m.id).cloned().unwrap_or_default();
        let mut plan = ModuleWiringPlan {
            id: m.id.clone(),
            declared: declared.clone(),
            matched: Vec::new(),
            ambiguous: Vec::new(),
            unwired: Vec::new(),
        };

        for (pom_index, dep) in declared.iter().enumerate() {
            if find_nested_sibling(&m.id, dep.group.as_deref(), &dep.artifact).is_some() {
                continue;
            }
            ctx.record_outer_match(m, dep, &dep.scope, Some(pom_index), None, &mut plan);
        }

        // Propagate outer snapshot wiring and unresolved coordinates across
        // reconciled Maven reactor-sibling edges (`REQ-9759`, `REQ-8661`).
        let mut carried_candidates: Vec<UnwiredCoord> = Vec::new();
        let mut best_rank: FxHashMap<String, u8> = FxHashMap::default();
        let mut queue: VecDeque<SiblingTraversalItem> = VecDeque::new();
        for edges in [
            pom_edges_by_nested.get(&m.id),
            model_edges_by_nested.get(&m.id),
        ]
        .into_iter()
        .flatten()
        {
            for edge in edges {
                let rank = maven_scope_rank(&edge.scope);
                if rank > best_rank.get(&edge.target_id).copied().unwrap_or(0) {
                    best_rank.insert(edge.target_id.clone(), rank);
                    queue.push_back(SiblingTraversalItem {
                        cur_sib_id: edge.target_id.clone(),
                        parent_scope: edge.scope.clone(),
                        anchor_pom_order: edge.pom_order,
                        direct_sib_id: edge.target_id.clone(),
                        exclusions: edge.exclusions.clone(),
                    });
                }
            }
        }

        while let Some(SiblingTraversalItem {
            cur_sib_id,
            parent_scope,
            anchor_pom_order,
            direct_sib_id,
            exclusions,
        }) = queue.pop_front()
        {
            // For a sibling whose POM was parsed, follow ONLY its POM edges
            // so flattened model `module_deps` never bypass optional/provided
            // POM edges at depth 2+. Use model edges only when no POM exists.
            let next_edges = if has_parsed_pom.contains(&cur_sib_id) {
                pom_edges_by_nested.get(&cur_sib_id)
            } else {
                model_edges_by_nested.get(&cur_sib_id)
            };
            if let Some(next_edges) = next_edges {
                for edge in next_edges {
                    if edge.optional || edge.target_id == m.id {
                        continue;
                    }
                    if let Some((eg, ea)) = module_coords.get(&edge.target_id)
                        && is_excluded(eg.as_deref(), ea, &exclusions)
                    {
                        continue;
                    }
                    let Some(eff_scope) = combine_maven_scope(&parent_scope, &edge.scope) else {
                        continue;
                    };
                    let rank = maven_scope_rank(eff_scope);
                    if rank > best_rank.get(&edge.target_id).copied().unwrap_or(0) {
                        best_rank.insert(edge.target_id.clone(), rank);
                        let mut merged_exclusions = exclusions.clone();
                        for ex in &edge.exclusions {
                            if !merged_exclusions.contains(ex) {
                                merged_exclusions.push(ex.clone());
                            }
                        }
                        queue.push_back(SiblingTraversalItem {
                            cur_sib_id: edge.target_id.clone(),
                            parent_scope: eff_scope.to_string(),
                            anchor_pom_order,
                            direct_sib_id: direct_sib_id.clone(),
                            exclusions: merged_exclusions,
                        });
                    }
                }
            }

            let sib_mod = nested_by_id.get(cur_sib_id.as_str()).copied();
            let sib_declared = declared_by_nested.get(&cur_sib_id);
            if let Some(sib_declared) = sib_declared {
                for dep in sib_declared {
                    if dep.optional
                        || find_nested_sibling(&cur_sib_id, dep.group.as_deref(), &dep.artifact)
                            .is_some()
                        || is_excluded(dep.group.as_deref(), &dep.artifact, &exclusions)
                    {
                        continue;
                    }
                    let Some(eff_scope) = combine_maven_scope(&parent_scope, &dep.scope) else {
                        continue;
                    };
                    let outcome = ctx.record_outer_match(
                        m,
                        dep,
                        eff_scope,
                        anchor_pom_order,
                        Some(&direct_sib_id),
                        &mut plan,
                    );
                    if matches!(outcome, OuterMatchKind::None)
                        && let Some(sib_mod) = sib_mod
                        && let Some(unres) = sib_mod.unresolved_dependencies.iter().find(|coord| {
                            unresolved_coord_matches(coord, dep.group.as_deref(), &dep.artifact)
                        })
                    {
                        push_unwired(
                            &mut carried_candidates,
                            unres.clone(),
                            dep.group.clone(),
                            dep.artifact.clone(),
                            eff_scope,
                        );
                    }
                }
            }

            // Carry forward an undeclared unresolved coordinate on `cur_sib`
            // only when no reactor sibling of `cur_sib` explains it (so
            // coordinates from optional/test/provided sibling edges never leak)
            // and `cur_sib` did not declare it optional/test/provided.
            if let Some(sib_mod) = sib_mod
                && let Some(eff_scope) = combine_maven_scope(&parent_scope, "compile")
            {
                for coord in &sib_mod.unresolved_dependencies {
                    let Some((cg, ca)) = parse_coord_group_artifact(coord) else {
                        continue;
                    };
                    if is_excluded(cg.as_deref(), &ca, &exclusions) {
                        continue;
                    }
                    if let Some(sib_declared) = sib_declared
                        && sib_declared.iter().any(|d| {
                            d.artifact == ca
                                && d.group.as_deref() == cg.as_deref()
                                && (d.optional
                                    || combine_maven_scope(&parent_scope, &d.scope).is_none())
                        })
                    {
                        continue;
                    }
                    if coord_explained_by_sibling(&cur_sib_id, coord, cg.as_deref(), &ca) {
                        continue;
                    }
                    if cg
                        .as_deref()
                        .is_some_and(|g| resolved_by(m, &outer.jar_pool, g, &ca))
                    {
                        continue;
                    }
                    push_unwired(&mut carried_candidates, coord.clone(), cg, ca, eff_scope);
                }
            }
        }

        // Filter carried unresolved candidates AFTER the BFS finishes so a
        // coordinate wired at a deeper sibling level is never re-added as
        // unresolved (`REQ-9759`).
        for cand in carried_candidates {
            let handled =
                plan.matched.iter().any(|ms| {
                    unresolved_coord_matches(&cand.coord, ms.group.as_deref(), &ms.artifact)
                }) || plan.ambiguous.iter().any(|amb| {
                    unresolved_coord_matches(&cand.coord, amb.group.as_deref(), &amb.artifact)
                });
            if !handled {
                push_unwired(
                    &mut plan.unwired,
                    cand.coord,
                    cand.group,
                    cand.artifact,
                    &cand.scope,
                );
            }
        }

        if !plan.matched.is_empty()
            || !plan.ambiguous.is_empty()
            || !plan.unwired.is_empty()
            || !m.unresolved_dependencies.is_empty()
        {
            plans.push(plan);
        }
    }

    (plans, module_coords)
}

fn push_unwired(
    unwired: &mut Vec<UnwiredCoord>,
    coord: String,
    group: Option<String>,
    artifact: String,
    scope: &str,
) {
    if let Some(existing) = unwired
        .iter_mut()
        .find(|u| u.artifact == artifact && u.group == group)
    {
        if maven_scope_rank(scope) > maven_scope_rank(&existing.scope) {
            existing.scope = scope.to_string();
        }
    } else {
        unwired.push(UnwiredCoord {
            coord,
            group,
            artifact,
            scope: scope.to_string(),
        });
    }
}

fn is_excluded(group: Option<&str>, artifact: &str, exclusions: &[(String, String)]) -> bool {
    exclusions.iter().any(|(eg, ea)| {
        let group_ok = eg == "*" || group.is_some_and(|g| g == eg);
        let artifact_ok = ea == "*" || artifact == ea;
        group_ok && artifact_ok
    })
}

fn parse_coord_group_artifact(coord: &str) -> Option<(Option<String>, String)> {
    let mut parts = coord.split(':');
    let first = parts.next()?.trim();
    if first.is_empty() {
        return None;
    }
    match parts.next().map(str::trim).filter(|s| !s.is_empty()) {
        Some(second) => Some((Some(first.to_string()), second.to_string())),
        None => Some((None, first.to_string())),
    }
}

/// A retained path for a dependency Maven could not resolve does not
/// establish availability. Check the consumer's archives, scoped to this
/// module, only when a Gradle sibling could supply the same artifact.
pub(super) fn resolved_by(
    module: &ModuleConfig,
    pool: &[DependencyConfig],
    group: &str,
    artifact: &str,
) -> bool {
    module
        .dependencies
        .iter()
        .chain(
            module
                .dependency_refs
                .iter()
                .filter_map(|r| pool.get(r.index)),
        )
        .any(|d| d.group == group && d.artifact == artifact && Path::new(&d.path).is_file())
}

pub(super) fn unresolved_coord_matches(coord: &str, group: Option<&str>, artifact: &str) -> bool {
    let mut parts = coord.split(':');
    let Some(cg) = parts.next() else {
        return false;
    };
    let Some(ca) = parts.next() else {
        return cg == artifact && group.is_none();
    };
    ca == artifact && group.is_none_or(|g| g == cg)
}

fn pom_group(doc: &roxmltree::Document) -> Option<String> {
    let project = doc.root_element();
    child_text(project, "groupId").or_else(|| {
        project
            .children()
            .find(|n| n.has_tag_name("parent"))
            .and_then(|parent| child_text(parent, "groupId"))
    })
}

fn child_text(node: roxmltree::Node, name: &str) -> Option<String> {
    node.children()
        .find(|n| n.has_tag_name(name))
        .and_then(|n| n.text())
        .map(|t| t.trim().to_string())
}

fn dependency_group(spelled: String, own: Option<&str>) -> Option<String> {
    match spelled.as_str() {
        "${project.groupId}" | "${pom.groupId}" | "${groupId}" => own.map(str::to_string),
        s if s.contains("${") => None,
        _ => Some(spelled),
    }
}

fn inherited_poms(module_dir: &Path, nested_dir: &Path) -> Vec<String> {
    let mut poms = Vec::new();
    let mut seen: FxHashSet<PathBuf> = FxHashSet::default();
    let mut next = Some(module_dir.join("pom.xml"));
    while let Some(file) = next.take() {
        let Ok(file) = file.canonicalize() else {
            break;
        };
        let inside = nested_dir
            .canonicalize()
            .is_ok_and(|nested| file.starts_with(nested));
        if !inside || !seen.insert(file.clone()) {
            break;
        }
        let Ok(xml) = std::fs::read_to_string(&file) else {
            break;
        };
        if let Ok(doc) = roxmltree::Document::parse(&xml)
            && let Some(parent) = doc
                .root_element()
                .children()
                .find(|n| n.has_tag_name("parent"))
        {
            let relative =
                child_text(parent, "relativePath").unwrap_or_else(|| "../pom.xml".into());
            if !relative.is_empty() {
                let path = file.parent().map(|dir| dir.join(&relative));
                next = path.map(|p| if p.is_dir() { p.join("pom.xml") } else { p });
            }
        }
        poms.push(xml);
    }
    poms
}

fn declared_dependencies(docs: &[roxmltree::Document]) -> Vec<DeclaredDependency> {
    let Some(own) = docs.first() else {
        return Vec::new();
    };
    let own_group = pom_group(own);
    let mut declared = Vec::new();
    let dependencies = docs.iter().flat_map(|doc| {
        doc.root_element()
            .children()
            .filter(|n| n.has_tag_name("dependencies"))
            .flat_map(|n| n.children())
            .filter(|n| n.has_tag_name("dependency"))
    });
    for dep in dependencies {
        let (Some(raw_group), Some(artifact)) =
            (child_text(dep, "groupId"), child_text(dep, "artifactId"))
        else {
            continue;
        };
        let scope = child_text(dep, "scope").unwrap_or_else(|| "compile".to_string());
        if scope == "import" {
            continue;
        }
        let group = dependency_group(raw_group, own_group.as_deref());
        let version = child_text(dep, "version").filter(|v| !v.is_empty() && !v.contains("${"));
        let optional = child_text(dep, "optional").is_some_and(|v| v.eq_ignore_ascii_case("true"));
        let exclusions = dep
            .children()
            .filter(|n| n.has_tag_name("exclusions"))
            .flat_map(|n| n.children())
            .filter(|n| n.has_tag_name("exclusion"))
            .filter_map(|ex| {
                let eg = child_text(ex, "groupId")?;
                let ea = child_text(ex, "artifactId")?;
                Some((eg, ea))
            })
            .collect();
        declared.push(DeclaredDependency {
            group,
            artifact,
            version,
            scope,
            optional,
            exclusions,
        });
    }
    declared
}

pub(super) fn combine_maven_scope(parent: &str, child: &str) -> Option<&'static str> {
    match (parent, child) {
        ("compile", "compile") => Some("compile"),
        ("compile", "runtime") => Some("runtime"),
        ("provided", "compile" | "runtime") => Some("provided"),
        ("runtime", "compile" | "runtime") => Some("runtime"),
        ("test", "compile" | "runtime") => Some("test"),
        _ => None,
    }
}

pub(super) fn maven_scope_rank(scope: &str) -> u8 {
    match scope {
        "compile" => 4,
        "provided" => 3,
        "system" => 3,
        "runtime" => 2,
        "test" => 1,
        _ => 0,
    }
}

pub(super) fn maven_scope_covers(scope: &str, compilation: &CompilationConfig) -> bool {
    compilation.compiles_tests() || matches!(scope, "compile" | "provided" | "system")
}
