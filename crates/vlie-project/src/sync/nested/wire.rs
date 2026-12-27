// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Wiring unresolved nested Maven dependencies to outer Gradle sibling modules
//! using only the consumer-visible (`Usage.JAVA_API`) variant in order.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_common::TargetPlatform;

use super::super::config::{
    ClasspathItem, CompilationConfig, DependencyConfig, DependencyRef, ModuleConfig,
    ModuleDepConfig, ProjectConfig,
};

/// A retained path for a dependency Maven could not resolve does not
/// establish availability. Check the consumer's archives, scoped to this
/// module, only when a Gradle sibling could supply the same artifact.
fn resolved_by(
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

#[derive(Clone, Debug)]
struct DeclaredDependency {
    group: Option<String>,
    artifact: String,
    version: Option<String>,
    scope: String,
    optional: bool,
}

impl DeclaredDependency {
    fn coord_string(&self) -> String {
        match (self.group.as_deref(), self.version.as_deref()) {
            (Some(g), Some(v)) => format!("{g}:{}:{v}", self.artifact),
            (Some(g), None) => format!("{g}:{}", self.artifact),
            (None, Some(v)) => format!("{}:{v}", self.artifact),
            (None, None) => self.artifact.clone(),
        }
    }
}

#[derive(Clone, Debug)]
struct MatchedSibling {
    outer_id: String,
    scope: String,
    group: Option<String>,
    artifact: String,
    pom_order: Option<usize>,
    via_sibling: Option<String>,
}

#[derive(Clone, Debug)]
struct AmbiguousSibling {
    coord: String,
    group: Option<String>,
    artifact: String,
    scope: String,
    outer_ids: Vec<String>,
}

struct ModuleWiringPlan {
    id: String,
    declared: Vec<DeclaredDependency>,
    matched: Vec<MatchedSibling>,
    ambiguous: Vec<AmbiguousSibling>,
}

/// Wire each direct or reactor-sibling-transitive `<dependency>` of the nested
/// Maven build in `nested_dir`, merged into `outer` under `rel`, that its sync
/// left unresolved and whose coordinates name exactly one outer Gradle module,
/// to that module's consumer-visible `JAVA_API` compilation and exported API
/// closure in Maven's classpath order (`REQ-9759`, `REQ-9995`).
///
/// Unwired coordinates (including artifact names shared by multiple outer
/// modules) stay recorded in `unresolved_dependencies`, keep their
/// compilations marked incomplete, and return warnings for sync to report
/// (`REQ-8661`).
pub(super) fn wire_nested_maven_to_outer_gradle(
    outer: &mut ProjectConfig,
    nested_dir: &Path,
    rel: &str,
) -> Vec<String> {
    let prefix = format!(":{}", rel.trim_matches('/').replace('/', ":"));
    let nested_prefix = format!("{prefix}:");
    let is_nested = |id: &str| id == prefix || id.starts_with(&nested_prefix);
    let candidates: Vec<OuterModule> = outer
        .modules
        .iter()
        .filter(|m| !is_nested(&m.id))
        .filter_map(OuterModule::of)
        .collect();
    let rel_dir = rel.trim_matches('/');

    // Parse inherited POMs once per nested module so we know both each
    // module's declared dependencies in POM order and its Maven coordinates
    // for reactor-sibling resolution.
    let mut declared_by_nested: FxHashMap<String, Vec<DeclaredDependency>> = FxHashMap::default();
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
        let declared = declared_dependencies(&docs);
        declared_by_nested.insert(m.id.clone(), declared);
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

    let mut plans: Vec<ModuleWiringPlan> = Vec::new();
    for &m in &nested_modules {
        let declared = declared_by_nested.get(&m.id).cloned().unwrap_or_default();
        let mut matched: Vec<MatchedSibling> = Vec::new();
        let mut ambiguous: Vec<AmbiguousSibling> = Vec::new();

        // Direct sibling edges from POM declarations and model edges.
        let mut direct_siblings: Vec<(String, String, Option<usize>)> = Vec::new();
        let mut push_direct_sibling = |sib_id: String, scope: String, pom_order: Option<usize>| {
            if let Some(existing) = direct_siblings.iter_mut().find(|(id, _, _)| *id == sib_id) {
                if maven_scope_rank(&scope) > maven_scope_rank(&existing.1) {
                    existing.1 = scope;
                }
                if existing.2.is_none() {
                    existing.2 = pom_order;
                }
            } else {
                direct_siblings.push((sib_id, scope, pom_order));
            }
        };

        for (pom_index, dep) in declared.iter().enumerate() {
            if let Some(sib_id) = find_nested_sibling(&m.id, dep.group.as_deref(), &dep.artifact) {
                push_direct_sibling(sib_id, dep.scope.clone(), Some(pom_index));
                continue;
            }
            record_outer_match(
                &candidates,
                m,
                &outer.jar_pool,
                dep,
                &dep.scope,
                Some(pom_index),
                None,
                &mut matched,
                &mut ambiguous,
            );
        }

        // Also include reactor-sibling edges already present in the synced
        // Maven model (`module_deps` and compilation classpaths) in case a POM
        // referenced the sibling through properties or inherited profiles.
        for edge in &m.module_deps {
            if is_nested(&edge.id) && edge.id != m.id {
                push_direct_sibling(edge.id.clone(), edge.scope.clone(), None);
            }
        }
        for comp in &m.compilations {
            let edge_scope = if comp.compiles_tests() {
                "test"
            } else {
                "compile"
            };
            for item in &comp.classpath {
                if let ClasspathItem::Compilation { module: dep_id, .. } = item
                    && is_nested(dep_id)
                    && dep_id != &m.id
                {
                    push_direct_sibling(dep_id.clone(), edge_scope.to_string(), None);
                }
            }
        }

        // Propagate unresolved outer Gradle coordinates across Maven reactor
        // siblings using Maven's transitive scope rules (`REQ-9759`).
        let mut best_rank: FxHashMap<String, u8> = FxHashMap::default();
        let mut queue: VecDeque<(String, String, Option<usize>, String)> = VecDeque::new();
        for (sib_id, scope, pom_order) in direct_siblings {
            let rank = maven_scope_rank(&scope);
            if rank > best_rank.get(&sib_id).copied().unwrap_or(0) {
                best_rank.insert(sib_id.clone(), rank);
                queue.push_back((sib_id.clone(), scope, pom_order, sib_id));
            }
        }

        while let Some((cur_sib_id, parent_scope, anchor_pom_order, direct_sib_id)) =
            queue.pop_front()
        {
            if let Some(sib_declared) = declared_by_nested.get(&cur_sib_id) {
                for dep in sib_declared {
                    if dep.optional {
                        continue;
                    }
                    let Some(eff_scope) = combine_maven_scope(&parent_scope, &dep.scope) else {
                        continue;
                    };
                    if let Some(next_sib) =
                        find_nested_sibling(&cur_sib_id, dep.group.as_deref(), &dep.artifact)
                    {
                        if next_sib != m.id {
                            let rank = maven_scope_rank(eff_scope);
                            if rank > best_rank.get(&next_sib).copied().unwrap_or(0) {
                                best_rank.insert(next_sib.clone(), rank);
                                queue.push_back((
                                    next_sib,
                                    eff_scope.to_string(),
                                    anchor_pom_order,
                                    direct_sib_id.clone(),
                                ));
                            }
                        }
                        continue;
                    }
                    record_outer_match(
                        &candidates,
                        m,
                        &outer.jar_pool,
                        dep,
                        eff_scope,
                        anchor_pom_order,
                        Some(&direct_sib_id),
                        &mut matched,
                        &mut ambiguous,
                    );
                }
            }
            if let Some(&sib_mod) = nested_by_id.get(cur_sib_id.as_str()) {
                for edge in &sib_mod.module_deps {
                    if !is_nested(&edge.id) || edge.id == cur_sib_id || edge.id == m.id {
                        continue;
                    }
                    let Some(eff_scope) = combine_maven_scope(&parent_scope, &edge.scope) else {
                        continue;
                    };
                    let rank = maven_scope_rank(eff_scope);
                    if rank > best_rank.get(&edge.id).copied().unwrap_or(0) {
                        best_rank.insert(edge.id.clone(), rank);
                        queue.push_back((
                            edge.id.clone(),
                            eff_scope.to_string(),
                            anchor_pom_order,
                            direct_sib_id.clone(),
                        ));
                    }
                }
            }
        }

        if !matched.is_empty() || !ambiguous.is_empty() || !m.unresolved_dependencies.is_empty() {
            plans.push(ModuleWiringPlan {
                id: m.id.clone(),
                declared,
                matched,
                ambiguous,
            });
        }
    }

    let jar_pool_len = outer.jar_pool.len();
    let outer_closures =
        collect_consumer_visible_closures(&outer.modules, &plans, is_nested, jar_pool_len);

    let mut warnings: Vec<String> = Vec::new();
    let jar_pool_snapshot = outer.jar_pool.clone();

    for plan in plans {
        let Some(module) = outer.modules.iter_mut().find(|m| m.id == plan.id) else {
            continue;
        };
        let mut replaced_dead_archives: FxHashSet<usize> = FxHashSet::default();
        for m in &plan.matched {
            let Some(items) = outer_closures
                .get(m.outer_id.as_str())
                .filter(|items| !items.is_empty())
            else {
                continue;
            };
            // Clear wired sibling coordinates from unresolved reports (`REQ-8661`)
            // only once the outer producer supplies consumer-visible items.
            module
                .unresolved_dependencies
                .retain(|coord| !unresolved_coord_matches(coord, m.group.as_deref(), &m.artifact));

            for item in items {
                match item {
                    ClasspathItem::Compilation {
                        module: dep_id,
                        compilation: dep_comp,
                    } => {
                        let comp_opt = (dep_comp != "main").then(|| dep_comp.clone());
                        if let Some(existing) = module
                            .module_deps
                            .iter_mut()
                            .find(|d| d.id == *dep_id && d.compilation == comp_opt)
                        {
                            if maven_scope_rank(&m.scope) > maven_scope_rank(&existing.scope) {
                                existing.scope.clone_from(&m.scope);
                            }
                        } else {
                            module.module_deps.push(ModuleDepConfig {
                                id: dep_id.clone(),
                                scope: m.scope.clone(),
                                exported: false,
                                compilation: comp_opt,
                            });
                        }
                    }
                    ClasspathItem::Archive { index } => {
                        if let Some(existing) = module
                            .dependency_refs
                            .iter_mut()
                            .find(|r| r.index == *index)
                        {
                            if maven_scope_rank(&m.scope) > maven_scope_rank(&existing.scope) {
                                existing.scope.clone_from(&m.scope);
                            }
                        } else {
                            module.dependency_refs.push(DependencyRef {
                                index: *index,
                                scope: m.scope.clone(),
                            });
                        }
                    }
                }
            }
            for comp in &mut module.compilations {
                if maven_scope_covers(&m.scope, comp)
                    && let Some(dead_idx) = insert_in_maven_order(
                        comp,
                        m,
                        items,
                        &plan.declared,
                        &jar_pool_snapshot,
                        &module_coords,
                    )
                {
                    replaced_dead_archives.insert(dead_idx);
                }
            }
        }
        if !replaced_dead_archives.is_empty() {
            module.dependency_refs.retain(|r| {
                !replaced_dead_archives.contains(&r.index)
                    || module.compilations.iter().any(|c| {
                        c.classpath
                            .contains(&ClasspathItem::Archive { index: r.index })
                    })
            });
        }

        // Report ambiguous outer artifact matches and keep them unresolved and
        // incomplete (`REQ-8661`).
        for amb in &plan.ambiguous {
            if !module
                .unresolved_dependencies
                .iter()
                .any(|coord| unresolved_coord_matches(coord, amb.group.as_deref(), &amb.artifact))
            {
                module.unresolved_dependencies.push(amb.coord.clone());
            }
            warnings.push(format!(
                "Warning: module {} dependency {} matches multiple outer Gradle modules ({}); \
                 leaving it unresolved",
                module.id,
                amb.coord,
                amb.outer_ids.join(", "),
            ));
            for comp in &mut module.compilations {
                if maven_scope_covers(&amb.scope, comp) {
                    comp.classpath_incomplete = true;
                }
            }
        }

        if !module.unresolved_dependencies.is_empty() {
            for comp in &mut module.compilations {
                comp.classpath_incomplete = true;
            }
        }
    }

    warnings
}

#[expect(
    clippy::too_many_arguments,
    reason = "records a unique or ambiguous outer match into the module's wiring plan"
)]
fn record_outer_match(
    candidates: &[OuterModule<'_>],
    module: &ModuleConfig,
    pool: &[DependencyConfig],
    dep: &DeclaredDependency,
    scope: &str,
    pom_order: Option<usize>,
    via_sibling: Option<&str>,
    matched: &mut Vec<MatchedSibling>,
    ambiguous: &mut Vec<AmbiguousSibling>,
) {
    if dep
        .group
        .as_deref()
        .is_some_and(|g| resolved_by(module, pool, g, &dep.artifact))
    {
        return;
    }
    match OuterModule::named_by(candidates, dep.group.as_deref(), &dep.artifact) {
        OuterMatch::Unique(outer) => {
            if let Some(existing) = matched.iter_mut().find(|m| m.outer_id == outer.id) {
                if maven_scope_rank(scope) > maven_scope_rank(&existing.scope) {
                    existing.scope = scope.to_string();
                }
                if existing.pom_order.is_none() {
                    existing.pom_order = pom_order;
                }
            } else {
                matched.push(MatchedSibling {
                    outer_id: outer.id.to_string(),
                    scope: scope.to_string(),
                    group: dep.group.clone(),
                    artifact: dep.artifact.clone(),
                    pom_order,
                    via_sibling: via_sibling.map(str::to_string),
                });
            }
        }
        OuterMatch::Ambiguous(outs) => {
            let outer_ids: Vec<String> = outs.iter().map(|o| o.id.to_string()).collect();
            if let Some(existing) = ambiguous
                .iter_mut()
                .find(|a| a.artifact == dep.artifact && a.group == dep.group)
            {
                if maven_scope_rank(scope) > maven_scope_rank(&existing.scope) {
                    existing.scope = scope.to_string();
                }
            } else {
                ambiguous.push(AmbiguousSibling {
                    coord: dep.coord_string(),
                    group: dep.group.clone(),
                    artifact: dep.artifact.clone(),
                    scope: scope.to_string(),
                    outer_ids,
                });
            }
        }
        OuterMatch::None => {}
    }
}

/// Insert `items` into `comp.classpath` at the position Maven's classpath
/// order gives `m` (`REQ-9995`): replacing a retained non-existent archive
/// in-place if present, otherwise inserting before the first classpath entry
/// belonging to a later declared POM dependency (or after the reactor sibling
/// that introduced a transitive match).
fn insert_in_maven_order(
    comp: &mut CompilationConfig,
    m: &MatchedSibling,
    items: &[ClasspathItem],
    declared: &[DeclaredDependency],
    jar_pool: &[DependencyConfig],
    module_coords: &FxHashMap<String, (Option<String>, String)>,
) -> Option<usize> {
    // 1. Replace an absent retained archive in-place when present.
    let absent_pos = comp.classpath.iter().position(|item| {
        if let ClasspathItem::Archive { index } = item
            && let Some(dep) = jar_pool.get(*index)
        {
            dep.artifact == m.artifact
                && m.group.as_deref().is_none_or(|g| dep.group == g)
                && !Path::new(&dep.path).is_file()
        } else {
            false
        }
    });
    if let Some(pos) = absent_pos {
        let removed = match comp.classpath.remove(pos) {
            ClasspathItem::Archive { index } => Some(index),
            ClasspathItem::Compilation { .. } => None,
        };
        let mut cursor = pos;
        for item in items {
            if !comp.classpath.contains(item) {
                comp.classpath.insert(cursor, item.clone());
                cursor += 1;
            }
        }
        return removed;
    }

    // 2. Otherwise, find the earliest entry in `comp.classpath` corresponding
    // to a dependency declared after `m` in the POM (starting after the
    // introducing reactor sibling when `m` is transitive).
    let start_scan = m
        .via_sibling
        .as_deref()
        .and_then(|sib_id| {
            comp.classpath.iter().position(|item| {
                matches!(
                    item,
                    ClasspathItem::Compilation { module, .. } if module == sib_id
                )
            })
        })
        .map_or(0, |pos| pos + 1);

    let insert_at = m.pom_order.and_then(|order| {
        let later = declared.get(order + 1..)?;
        if later.is_empty() {
            return None;
        }
        comp.classpath
            .iter()
            .enumerate()
            .skip(start_scan)
            .find(|(_, item)| classpath_item_matches_any(item, later, jar_pool, module_coords))
            .map(|(idx, _)| idx)
    });

    if let Some(mut cursor) = insert_at {
        for item in items {
            if !comp.classpath.contains(item) {
                comp.classpath.insert(cursor, item.clone());
                cursor += 1;
            }
        }
    } else {
        for item in items {
            if !comp.classpath.contains(item) {
                comp.classpath.push(item.clone());
            }
        }
    }
    None
}

fn classpath_item_matches_any(
    item: &ClasspathItem,
    deps: &[DeclaredDependency],
    jar_pool: &[DependencyConfig],
    module_coords: &FxHashMap<String, (Option<String>, String)>,
) -> bool {
    match item {
        ClasspathItem::Archive { index } => jar_pool.get(*index).is_some_and(|entry| {
            deps.iter().any(|dep| {
                dep.artifact == entry.artifact
                    && dep
                        .group
                        .as_deref()
                        .is_none_or(|g| entry.group.is_empty() || entry.group == g)
            })
        }),
        ClasspathItem::Compilation { module, .. } => {
            module_coords.get(module).is_some_and(|(mg, ma)| {
                deps.iter().any(|dep| {
                    dep.artifact == *ma
                        && match (dep.group.as_deref(), mg.as_deref()) {
                            (Some(g), Some(mg)) => g == mg,
                            _ => true,
                        }
                })
            })
        }
    }
}

fn unresolved_coord_matches(coord: &str, group: Option<&str>, artifact: &str) -> bool {
    let mut parts = coord.split(':');
    let Some(cg) = parts.next() else {
        return false;
    };
    let Some(ca) = parts.next() else {
        return cg == artifact && group.is_none();
    };
    ca == artifact && group.is_none_or(|g| g == cg)
}

/// The JVM compilation of an outer Gradle producer that a JVM/Maven consumer
/// compiles against (`main`, else `jvmMain`, else the first non-test JVM
/// compilation). Returns `None` for non-JVM modules (such as JS/Native-only
/// Kotlin Multiplatform modules).
fn jvm_main_compilation(module: &ModuleConfig) -> Option<&str> {
    if module.compilations.is_empty() {
        return Some("main");
    }
    module
        .compilations
        .iter()
        .find(|c| c.name == "main" && c.target_platform == TargetPlatform::Jvm)
        .or_else(|| {
            module
                .compilations
                .iter()
                .find(|c| c.name == "jvmMain" && c.target_platform == TargetPlatform::Jvm)
        })
        .or_else(|| {
            module
                .compilations
                .iter()
                .find(|c| c.target_platform == TargetPlatform::Jvm && !c.compiles_tests())
        })
        .map(|c| c.name.as_str())
}

/// Collect the consumer-visible (`Usage.JAVA_API` / `apiElements` /
/// `jvmApiElements`) ordered classpath items for each matched outer Gradle
/// module (`REQ-9759`, `REQ-9995`), excluding private `implementation`,
/// `compileOnly`, and `bootstrapClasspath` archives as well as non-exported
/// (`exported: false`) project edges.
fn collect_consumer_visible_closures(
    all_modules: &[ModuleConfig],
    plans: &[ModuleWiringPlan],
    is_nested: impl Fn(&str) -> bool,
    jar_pool_len: usize,
) -> FxHashMap<String, Vec<ClasspathItem>> {
    let by_id: FxHashMap<&str, &ModuleConfig> = all_modules
        .iter()
        .filter(|m| !is_nested(&m.id))
        .map(|m| (m.id.as_str(), m))
        .collect();

    let mut closures: FxHashMap<String, Vec<ClasspathItem>> = FxHashMap::default();
    for plan in plans {
        for m in &plan.matched {
            if closures.contains_key(m.outer_id.as_str()) {
                continue;
            }
            let items = build_consumer_visible_items(&m.outer_id, &by_id, &is_nested, jar_pool_len);
            closures.insert(m.outer_id.clone(), items);
        }
    }
    closures
}

fn build_consumer_visible_items(
    root_id: &str,
    by_id: &FxHashMap<&str, &ModuleConfig>,
    is_nested: &impl Fn(&str) -> bool,
    jar_pool_len: usize,
) -> Vec<ClasspathItem> {
    let mut items: Vec<ClasspathItem> = Vec::new();
    let mut push_unique = |item: ClasspathItem| {
        if !items.contains(&item) {
            items.push(item);
        }
    };

    if let Some(&root_mod) = by_id.get(root_id)
        && !root_mod.exported_classpath.is_empty()
    {
        let exports_self = root_mod.exported_classpath.iter().any(|item| {
            matches!(
                item,
                ClasspathItem::Compilation { module, .. } if module == root_id
            )
        });
        if !exports_self && let Some(comp) = jvm_main_compilation(root_mod) {
            push_unique(ClasspathItem::Compilation {
                module: root_id.to_string(),
                compilation: comp.to_string(),
            });
        }
        for item in &root_mod.exported_classpath {
            match item {
                ClasspathItem::Archive { index } if *index < jar_pool_len => {
                    push_unique(item.clone());
                }
                ClasspathItem::Compilation { module, .. } if !is_nested(module) => {
                    push_unique(item.clone());
                }
                _ => {}
            }
        }
        return items;
    }

    // Fallback when `exported_classpath` was not populated (e.g., hand-built
    // models): follow ONLY `exported: true` project edges and `"api"`-scoped
    // archives, preserving each producer's JVM main compilation classpath order.
    let Some(start_comp) = by_id
        .get(root_id)
        .and_then(|m| jvm_main_compilation(m))
        .map(str::to_string)
    else {
        return items;
    };
    let mut visited: FxHashSet<(String, String)> = FxHashSet::default();
    let mut queue: VecDeque<(String, String)> = VecDeque::new();
    let start = (root_id.to_string(), start_comp);
    visited.insert(start.clone());
    queue.push_back(start);

    while let Some((cur_id, cur_comp)) = queue.pop_front() {
        push_unique(ClasspathItem::Compilation {
            module: cur_id.clone(),
            compilation: cur_comp.clone(),
        });
        let Some(&cur_mod) = by_id.get(cur_id.as_str()) else {
            continue;
        };
        let api_archives: FxHashSet<usize> = cur_mod
            .dependency_refs
            .iter()
            .filter(|r| r.scope == "api" && r.index < jar_pool_len)
            .map(|r| r.index)
            .collect();
        let exported_edges: FxHashSet<(String, String)> = cur_mod
            .module_deps
            .iter()
            .filter(|d| d.exported && d.id != cur_id && !is_nested(&d.id))
            .map(|d| {
                let comp = d
                    .compilation
                    .clone()
                    .or_else(|| {
                        by_id
                            .get(d.id.as_str())
                            .and_then(|m| jvm_main_compilation(m))
                            .map(str::to_string)
                    })
                    .unwrap_or_else(|| "main".into());
                (d.id.clone(), comp)
            })
            .collect();

        if let Some(main_comp) = cur_mod.compilations.iter().find(|c| c.name == cur_comp) {
            for item in &main_comp.classpath {
                match item {
                    ClasspathItem::Archive { index } if api_archives.contains(index) => {
                        push_unique(ClasspathItem::Archive { index: *index });
                    }
                    ClasspathItem::Compilation {
                        module,
                        compilation,
                    } => {
                        let edge = (module.clone(), compilation.clone());
                        if exported_edges.contains(&edge) {
                            push_unique(item.clone());
                            if visited.insert(edge.clone()) {
                                queue.push_back(edge);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        for dep_ref in &cur_mod.dependency_refs {
            if api_archives.contains(&dep_ref.index) {
                push_unique(ClasspathItem::Archive {
                    index: dep_ref.index,
                });
            }
        }
        for dep in &cur_mod.module_deps {
            if dep.exported && dep.id != cur_id && !is_nested(&dep.id) {
                let comp = dep
                    .compilation
                    .clone()
                    .or_else(|| {
                        by_id
                            .get(dep.id.as_str())
                            .and_then(|m| jvm_main_compilation(m))
                            .map(str::to_string)
                    })
                    .unwrap_or_else(|| "main".into());
                let edge = (dep.id.clone(), comp);
                if visited.insert(edge.clone()) {
                    queue.push_back(edge);
                }
            }
        }
    }
    items
}

struct OuterModule<'a> {
    id: &'a str,
    group: Option<&'a str>,
    artifact: &'a str,
}

enum OuterMatch<'c, 'a> {
    Unique(&'c OuterModule<'a>),
    Ambiguous(Vec<&'c OuterModule<'a>>),
    None,
}

impl<'a> OuterModule<'a> {
    fn of(module: &'a ModuleConfig) -> Option<Self> {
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

    fn named_by<'c>(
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
        declared.push(DeclaredDependency {
            group,
            artifact,
            version,
            scope,
            optional,
        });
    }
    declared
}

fn combine_maven_scope(parent: &str, child: &str) -> Option<&'static str> {
    match (parent, child) {
        ("compile", "compile") => Some("compile"),
        ("compile", "runtime") => Some("runtime"),
        ("provided", "compile" | "runtime") => Some("provided"),
        ("runtime", "compile" | "runtime") => Some("runtime"),
        ("test", "compile" | "runtime") => Some("test"),
        _ => None,
    }
}

fn maven_scope_rank(scope: &str) -> u8 {
    match scope {
        "compile" => 4,
        "provided" => 3,
        "system" => 3,
        "runtime" => 2,
        "test" => 1,
        _ => 0,
    }
}

fn maven_scope_covers(scope: &str, compilation: &CompilationConfig) -> bool {
    compilation.compiles_tests() || matches!(scope, "compile" | "provided" | "system")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::config::{DependencyConfig, ModuleCoordinates, SourceRootConfig};

    fn config(build_system: &str) -> ProjectConfig {
        ProjectConfig {
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            version: 2,
            synced_at: None,
            build_files: None,
            build_system: Some(build_system.to_string()),
            modules: Vec::new(),
            jar_pool: Vec::new(),
            working_set: Vec::new(),
        }
    }

    fn module(id: &str, path: &str, root: &str) -> ModuleConfig {
        ModuleConfig {
            id: id.to_string(),
            display_name: None,
            path: Some(path.to_string()),
            source_roots: vec![SourceRootConfig {
                path: root.to_string(),
                kind: "source".to_string(),
                language: Some("java".to_string()),
                generated: false,
                package_prefix: None,
                excludes: Vec::new(),
            }],
            dependencies: Vec::new(),
            dependency_refs: Vec::new(),
            module_deps: Vec::new(),
            exported_classpath: Vec::new(),
            unresolved_dependencies: Vec::new(),
            compiler: None,
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: None,
            coordinates: None,
        }
    }

    fn compilation(name: &str, roots: &[&str]) -> CompilationConfig {
        CompilationConfig {
            target_platform: Default::default(),
            friend_compilations: Default::default(),
            kmp_depends_on: Default::default(),
            kmp_variants: None,
            kmp_default_source_set: false,
            kotlin_compiler_args: Default::default(),
            name: name.to_string(),
            source_roots: roots.iter().map(|r| (*r).to_string()).collect(),
            scopes: Vec::new(),
            depends_on: Vec::new(),
            java_release: None,
            java_source: None,
            java_compiler_args: None,
            java_compiler_command_line: false,
            java_home: None,
            java_output: None,
            other_outputs: Vec::new(),
            classpath: Vec::new(),
            source_filter: None,
            classpath_incomplete: false,
            generated_sources_incomplete: false,
        }
    }

    fn jar(path: &str) -> DependencyConfig {
        DependencyConfig {
            id: path.to_string(),
            group: "g".to_string(),
            artifact: "a".to_string(),
            version: "1".to_string(),
            classifier: None,
            path: path.to_string(),
            source_path: None,
            scope: "compile".to_string(),
            direct: true,
        }
    }

    #[test]
    fn a_nested_maven_dependency_wires_only_an_unresolved_unique_sibling() {
        let tmp = tempfile::TempDir::new().unwrap();
        let nested_dir = tmp.path().join("maven");
        std::fs::create_dir_all(&nested_dir).unwrap();
        std::fs::write(
            nested_dir.join("pom.xml"),
            r#"<project>
              <dependencyManagement><dependencies>
                <dependency><groupId>g</groupId><artifactId>managed</artifactId></dependency>
              </dependencies></dependencyManagement>
              <build><plugins><plugin><artifactId>p</artifactId><dependencies>
                <dependency><groupId>g</groupId><artifactId>plugindep</artifactId></dependency>
              </dependencies></plugin></plugins></build>
              <dependencies>
                <dependency><groupId>g</groupId><artifactId>api</artifactId></dependency>
                <dependency><groupId>g</groupId><artifactId>testkit</artifactId>
                  <scope>test</scope></dependency>
                <dependency><groupId>ext</groupId><artifactId>resolved</artifactId></dependency>
                <dependency><groupId>g</groupId><artifactId>core</artifactId></dependency>
              </dependencies>
            </project>"#,
        )
        .unwrap();
        let mut outer = config("gradle");
        for id in [
            ":api",
            ":testkit",
            ":managed",
            ":plugindep",
            ":resolved",
            ":a:core",
            ":b:core",
        ] {
            outer
                .modules
                .push(module(id, id.trim_start_matches(':'), "src"));
        }
        let mut nested = module(":maven", "maven", "maven/src/main/java");
        nested.compilations = vec![
            compilation("main", &["maven/src/main/java"]),
            compilation("test", &["maven/src/test/java"]),
        ];
        let available = tmp.path().join("resolved.jar");
        std::fs::write(&available, b"jar").unwrap();
        let mut resolved = jar(available.to_str().unwrap());
        resolved.group = "ext".into();
        resolved.artifact = "resolved".into();
        nested.dependencies.push(resolved);
        let mut missing = jar(tmp.path().join("absent.jar").to_str().unwrap());
        missing.artifact = "api".into();
        let mut other = jar(available.to_str().unwrap());
        other.artifact = "testkit".into();
        outer.jar_pool = vec![missing, other];
        nested.dependency_refs.push(DependencyRef {
            index: 0,
            scope: "compile".into(),
        });
        outer.modules.push(nested);

        wire_nested_maven_to_outer_gradle(&mut outer, &nested_dir, "maven");

        let wired = outer.modules.last().unwrap();
        let deps: Vec<&str> = wired.module_deps.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(deps, [":api", ":testkit"]);
    }

    #[test]
    fn consumer_visible_wiring_exports_api_and_excludes_private_compile_only_and_boot_jars() {
        let tmp = tempfile::TempDir::new().unwrap();
        let nested_dir = tmp.path().join("osgi");
        std::fs::create_dir_all(&nested_dir).unwrap();
        std::fs::write(
            nested_dir.join("pom.xml"),
            r#"<project>
              <dependencies>
                <dependency><groupId>org.apache.poi</groupId><artifactId>poi</artifactId>
                  <scope>test</scope></dependency>
                <dependency><groupId>org.apache.poi</groupId>
                  <artifactId>poi-ooxml</artifactId><scope>compile</scope></dependency>
              </dependencies>
            </project>"#,
        )
        .unwrap();

        let mut outer = config("gradle");
        outer.jar_pool = vec![
            jar("/sdk/boot.jar"),
            jar("/m2/api-xmlbeans.jar"),
            jar("/m2/private-impl.jar"),
            jar("/m2/compile-only.jar"),
            jar("/m2/poi-api-commons.jar"),
        ];

        let mut poi = module(":poi", "poi", "poi/src/main/java");
        poi.coordinates = Some(ModuleCoordinates {
            group: "org.apache.poi".into(),
            artifact: "poi".into(),
        });
        poi.exported_classpath = vec![
            ClasspathItem::Compilation {
                module: ":poi".into(),
                compilation: "main".into(),
            },
            ClasspathItem::Archive { index: 4 },
        ];

        let mut private_mod = module(":private-helper", "private-helper", "private/src");
        private_mod.coordinates = Some(ModuleCoordinates {
            group: "org.apache.poi".into(),
            artifact: "private-helper".into(),
        });

        let mut ooxml = module(":poi-ooxml", "poi-ooxml", "poi-ooxml/src/main/java");
        ooxml.coordinates = Some(ModuleCoordinates {
            group: "org.apache.poi".into(),
            artifact: "poi-ooxml".into(),
        });
        // Producer's own compiler classpath contains boot, api, private impl,
        // compileOnly, and non-exported `:private-helper`:
        let mut ooxml_main = compilation("main", &["poi-ooxml/src/main/java"]);
        ooxml_main.classpath = vec![
            ClasspathItem::Archive { index: 0 },
            ClasspathItem::Archive { index: 1 },
            ClasspathItem::Archive { index: 2 },
            ClasspathItem::Archive { index: 3 },
            ClasspathItem::Compilation {
                module: ":poi".into(),
                compilation: "main".into(),
            },
            ClasspathItem::Compilation {
                module: ":private-helper".into(),
                compilation: "main".into(),
            },
        ];
        ooxml.compilations = vec![ooxml_main];
        // Consumer-visible Gradle `Usage.JAVA_API` variant exposes ONLY ooxml,
        // api-xmlbeans, :poi, and poi-api-commons in exact interleaved order:
        ooxml.exported_classpath = vec![
            ClasspathItem::Compilation {
                module: ":poi-ooxml".into(),
                compilation: "main".into(),
            },
            ClasspathItem::Archive { index: 1 },
            ClasspathItem::Compilation {
                module: ":poi".into(),
                compilation: "main".into(),
            },
            ClasspathItem::Archive { index: 4 },
        ];

        let mut osgi = module(":osgi", "osgi", "osgi/src/main/java");
        osgi.unresolved_dependencies = vec![
            "org.apache.poi:poi-ooxml:5.4.1-SNAPSHOT".into(),
            "org.missing:other:1.0".into(),
        ];
        osgi.compilations = vec![
            compilation("main", &["osgi/src/main/java"]),
            compilation("test", &["osgi/src/test/java"]),
        ];

        outer.modules = vec![poi, private_mod, ooxml, osgi];
        wire_nested_maven_to_outer_gradle(&mut outer, &nested_dir, "osgi");

        let wired = outer.modules.iter().find(|m| m.id == ":osgi").unwrap();
        assert_eq!(
            wired.unresolved_dependencies,
            ["org.missing:other:1.0"],
            "wired sibling coordinate must be removed from unresolved_dependencies"
        );
        // `:poi` was direct `test`, then reached transitively at `compile` via
        // `:poi-ooxml`'s API, so its module_dep scope upgrades to `compile`!
        let poi_edge = wired.module_deps.iter().find(|d| d.id == ":poi").unwrap();
        assert_eq!(poi_edge.scope, "compile");
        assert!(
            !wired.module_deps.iter().any(|d| d.id == ":private-helper"),
            "non-exported module edge must never leak to nested Maven consumer"
        );

        let main_cp = &wired
            .compilations
            .iter()
            .find(|c| c.name == "main")
            .unwrap()
            .classpath;
        assert_eq!(
            main_cp,
            &[
                ClasspathItem::Compilation {
                    module: ":poi-ooxml".into(),
                    compilation: "main".into(),
                },
                ClasspathItem::Archive { index: 1 },
                ClasspathItem::Compilation {
                    module: ":poi".into(),
                    compilation: "main".into(),
                },
                ClasspathItem::Archive { index: 4 },
            ],
            "main classpath must preserve exact consumer-visible order \
                and exclude private/compileOnly/boot jars"
        );
    }

    #[test]
    fn kmp_outer_producer_wires_jvm_compilation_in_maven_classpath_order() {
        let tmp = tempfile::TempDir::new().unwrap();
        let nested_dir = tmp.path().join("libraries");
        let app_dir = nested_dir.join("app");
        std::fs::create_dir_all(&app_dir).unwrap();
        std::fs::write(
            app_dir.join("pom.xml"),
            r#"<project>
              <groupId>org.jetbrains.kotlin</groupId>
              <artifactId>app</artifactId>
              <dependencies>
                <dependency>
                  <groupId>ext</groupId>
                  <artifactId>before</artifactId>
                  <version>1.0</version>
                </dependency>
                <dependency>
                  <groupId>org.jetbrains.kotlin</groupId>
                  <artifactId>kotlin-stdlib</artifactId>
                  <version>2.5.255-SNAPSHOT</version>
                </dependency>
                <dependency>
                  <groupId>ext</groupId>
                  <artifactId>after</artifactId>
                  <version>1.0</version>
                </dependency>
              </dependencies>
            </project>"#,
        )
        .unwrap();

        let before_jar = tmp.path().join("before.jar");
        let after_jar = tmp.path().join("after.jar");
        let api_jar = tmp.path().join("annotations.jar");
        let absent_stdlib_jar = tmp.path().join("kotlin-stdlib-2.5.255-SNAPSHOT.jar");
        std::fs::write(&before_jar, b"jar").unwrap();
        std::fs::write(&after_jar, b"jar").unwrap();
        std::fs::write(&api_jar, b"jar").unwrap();

        let mut before_dep = jar(before_jar.to_str().unwrap());
        before_dep.group = "ext".into();
        before_dep.artifact = "before".into();
        let mut after_dep = jar(after_jar.to_str().unwrap());
        after_dep.group = "ext".into();
        after_dep.artifact = "after".into();
        let mut api_dep = jar(api_jar.to_str().unwrap());
        api_dep.group = "org.jetbrains".into();
        api_dep.artifact = "annotations".into();
        let mut absent_stdlib = jar(absent_stdlib_jar.to_str().unwrap());
        absent_stdlib.group = "org.jetbrains.kotlin".into();
        absent_stdlib.artifact = "kotlin-stdlib".into();

        let mut outer = config("gradle");
        outer.jar_pool = vec![before_dep, after_dep, api_dep, absent_stdlib];

        let mut stdlib = module(
            ":kotlin-stdlib",
            "libraries/stdlib",
            "libraries/stdlib/jvm/src",
        );
        stdlib.coordinates = Some(ModuleCoordinates {
            group: "org.jetbrains.kotlin".into(),
            artifact: "kotlin-stdlib".into(),
        });
        let mut common_main = compilation("commonMain", &["libraries/stdlib/common/src"]);
        common_main.target_platform = TargetPlatform::Common;
        let mut jvm_main = compilation("jvmMain", &["libraries/stdlib/jvm/src"]);
        jvm_main.target_platform = TargetPlatform::Jvm;
        let mut js_main = compilation("jsMain", &["libraries/stdlib/js/src"]);
        js_main.target_platform = TargetPlatform::Js;
        stdlib.compilations = vec![common_main, jvm_main, js_main];
        stdlib.exported_classpath = vec![
            ClasspathItem::Compilation {
                module: ":kotlin-stdlib".into(),
                compilation: "jvmMain".into(),
            },
            ClasspathItem::Archive { index: 2 },
        ];

        let mut app = module(
            ":libraries:app",
            "libraries/app",
            "libraries/app/src/main/java",
        );
        app.unresolved_dependencies =
            vec!["org.jetbrains.kotlin:kotlin-stdlib:2.5.255-SNAPSHOT".into()];
        app.dependency_refs = vec![
            DependencyRef {
                index: 0,
                scope: "compile".into(),
            },
            DependencyRef {
                index: 1,
                scope: "compile".into(),
            },
            DependencyRef {
                index: 3,
                scope: "test".into(),
            },
        ];
        // `main` has the unresolved dependency omitted by Maven; `test` has
        // an absent retained archive placeholder in its Maven position.
        let mut app_main = compilation("main", &["libraries/app/src/main/java"]);
        app_main.classpath = vec![
            ClasspathItem::Archive { index: 0 },
            ClasspathItem::Archive { index: 1 },
        ];
        let mut app_test = compilation("test", &["libraries/app/src/test/java"]);
        app_test.classpath = vec![
            ClasspathItem::Compilation {
                module: ":libraries:app".into(),
                compilation: "main".into(),
            },
            ClasspathItem::Archive { index: 0 },
            ClasspathItem::Archive { index: 3 },
            ClasspathItem::Archive { index: 1 },
        ];
        app.compilations = vec![app_main, app_test];

        outer.modules = vec![stdlib, app];
        let warnings = wire_nested_maven_to_outer_gradle(&mut outer, &nested_dir, "libraries");

        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
        let wired = outer
            .modules
            .iter()
            .find(|m| m.id == ":libraries:app")
            .unwrap();
        assert!(wired.unresolved_dependencies.is_empty());
        assert_eq!(wired.module_deps.len(), 1);
        assert_eq!(wired.module_deps[0].id, ":kotlin-stdlib");
        assert_eq!(wired.module_deps[0].scope, "compile");
        assert!(!wired.module_deps[0].exported);
        assert_eq!(wired.module_deps[0].compilation.as_deref(), Some("jvmMain"));
        assert_eq!(
            wired.compilations[0].classpath,
            vec![
                ClasspathItem::Archive { index: 0 },
                ClasspathItem::Compilation {
                    module: ":kotlin-stdlib".into(),
                    compilation: "jvmMain".into(),
                },
                ClasspathItem::Archive { index: 2 },
                ClasspathItem::Archive { index: 1 },
            ],
            "KMP JVM compilation must be inserted in Maven POM dependency order"
        );
        assert_eq!(
            wired.compilations[1].classpath,
            vec![
                ClasspathItem::Compilation {
                    module: ":libraries:app".into(),
                    compilation: "main".into(),
                },
                ClasspathItem::Archive { index: 0 },
                ClasspathItem::Compilation {
                    module: ":kotlin-stdlib".into(),
                    compilation: "jvmMain".into(),
                },
                ClasspathItem::Archive { index: 2 },
                ClasspathItem::Archive { index: 1 },
            ],
            "absent retained archive must be replaced in-place by KMP JVM compilation"
        );
        assert!(!wired.compilations[0].classpath_incomplete);
        assert!(!wired.compilations[1].classpath_incomplete);
        assert!(outer.incomplete_compilations().is_empty());
    }

    #[test]
    fn transitive_outer_snapshot_dependencies_wire_through_maven_reactor_siblings() {
        let tmp = tempfile::TempDir::new().unwrap();
        let nested_dir = tmp.path().join("libraries");
        let plugin_dir = nested_dir.join("tools/kotlin-maven-plugin");
        let plugin_test_dir = nested_dir.join("tools/kotlin-maven-plugin-test");
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::create_dir_all(&plugin_test_dir).unwrap();
        std::fs::write(
            plugin_dir.join("pom.xml"),
            r#"<project>
              <groupId>org.jetbrains.kotlin</groupId>
              <artifactId>kotlin-maven-plugin</artifactId>
              <dependencies>
                <dependency>
                  <groupId>org.jetbrains.kotlin</groupId>
                  <artifactId>kotlin-stdlib</artifactId>
                  <version>2.5.255-SNAPSHOT</version>
                </dependency>
                <dependency>
                  <groupId>org.jetbrains.kotlin</groupId>
                  <artifactId>kotlin-compiler-embeddable</artifactId>
                  <version>2.5.255-SNAPSHOT</version>
                </dependency>
                <dependency>
                  <groupId>org.jetbrains.kotlin</groupId>
                  <artifactId>kotlin-test-only</artifactId>
                  <version>2.5.255-SNAPSHOT</version>
                  <scope>test</scope>
                </dependency>
                <dependency>
                  <groupId>org.jetbrains.kotlin</groupId>
                  <artifactId>kotlin-optional</artifactId>
                  <version>2.5.255-SNAPSHOT</version>
                  <optional>true</optional>
                </dependency>
              </dependencies>
            </project>"#,
        )
        .unwrap();
        std::fs::write(
            plugin_test_dir.join("pom.xml"),
            r#"<project>
              <groupId>org.jetbrains.kotlin</groupId>
              <artifactId>kotlin-maven-plugin-test</artifactId>
              <dependencies>
                <dependency>
                  <groupId>ext</groupId>
                  <artifactId>before</artifactId>
                  <version>1.0</version>
                </dependency>
                <dependency>
                  <groupId>org.jetbrains.kotlin</groupId>
                  <artifactId>kotlin-maven-plugin</artifactId>
                  <version>2.5.255-SNAPSHOT</version>
                </dependency>
                <dependency>
                  <groupId>ext</groupId>
                  <artifactId>after</artifactId>
                  <version>1.0</version>
                </dependency>
              </dependencies>
            </project>"#,
        )
        .unwrap();

        let before_jar = tmp.path().join("before.jar");
        let after_jar = tmp.path().join("after.jar");
        std::fs::write(&before_jar, b"jar").unwrap();
        std::fs::write(&after_jar, b"jar").unwrap();
        let mut before_dep = jar(before_jar.to_str().unwrap());
        before_dep.group = "ext".into();
        before_dep.artifact = "before".into();
        let mut after_dep = jar(after_jar.to_str().unwrap());
        after_dep.group = "ext".into();
        after_dep.artifact = "after".into();

        let mut outer = config("gradle");
        outer.jar_pool = vec![before_dep, after_dep];

        let mut stdlib = module(
            ":kotlin-stdlib",
            "libraries/stdlib",
            "libraries/stdlib/jvm/src",
        );
        stdlib.coordinates = Some(ModuleCoordinates {
            group: "org.jetbrains.kotlin".into(),
            artifact: "kotlin-stdlib".into(),
        });
        let mut jvm_main = compilation("jvmMain", &["libraries/stdlib/jvm/src"]);
        jvm_main.target_platform = TargetPlatform::Jvm;
        stdlib.compilations = vec![jvm_main];
        stdlib.exported_classpath = vec![ClasspathItem::Compilation {
            module: ":kotlin-stdlib".into(),
            compilation: "jvmMain".into(),
        }];

        let mut compiler = module(
            ":kotlin-compiler-embeddable",
            "prepare/compiler-embeddable",
            "prepare/compiler-embeddable/src",
        );
        compiler.coordinates = Some(ModuleCoordinates {
            group: "org.jetbrains.kotlin".into(),
            artifact: "kotlin-compiler-embeddable".into(),
        });
        compiler.exported_classpath = vec![ClasspathItem::Compilation {
            module: ":kotlin-compiler-embeddable".into(),
            compilation: "main".into(),
        }];

        let mut test_only = module(":kotlin-test-only", "test-only", "test-only/src");
        test_only.coordinates = Some(ModuleCoordinates {
            group: "org.jetbrains.kotlin".into(),
            artifact: "kotlin-test-only".into(),
        });
        let mut optional_mod = module(":kotlin-optional", "optional", "optional/src");
        optional_mod.coordinates = Some(ModuleCoordinates {
            group: "org.jetbrains.kotlin".into(),
            artifact: "kotlin-optional".into(),
        });

        let mut plugin = module(
            ":libraries:tools:kotlin-maven-plugin",
            "libraries/tools/kotlin-maven-plugin",
            "libraries/tools/kotlin-maven-plugin/src/main/java",
        );
        plugin.coordinates = Some(ModuleCoordinates {
            group: "org.jetbrains.kotlin".into(),
            artifact: "kotlin-maven-plugin".into(),
        });
        plugin.unresolved_dependencies = vec![
            "org.jetbrains.kotlin:kotlin-stdlib:2.5.255-SNAPSHOT".into(),
            "org.jetbrains.kotlin:kotlin-compiler-embeddable:2.5.255-SNAPSHOT".into(),
        ];
        plugin.compilations = vec![compilation(
            "main",
            &["libraries/tools/kotlin-maven-plugin/src/main/java"],
        )];

        let mut plugin_test = module(
            ":libraries:tools:kotlin-maven-plugin-test",
            "libraries/tools/kotlin-maven-plugin-test",
            "libraries/tools/kotlin-maven-plugin-test/src/main/java",
        );
        plugin_test.coordinates = Some(ModuleCoordinates {
            group: "org.jetbrains.kotlin".into(),
            artifact: "kotlin-maven-plugin-test".into(),
        });
        plugin_test.unresolved_dependencies = vec![
            "org.jetbrains.kotlin:kotlin-stdlib:2.5.255-SNAPSHOT".into(),
            "org.jetbrains.kotlin:kotlin-compiler-embeddable:2.5.255-SNAPSHOT".into(),
        ];
        plugin_test.module_deps = vec![ModuleDepConfig {
            id: ":libraries:tools:kotlin-maven-plugin".into(),
            scope: "compile".into(),
            exported: false,
            compilation: None,
        }];
        let mut pt_main = compilation(
            "main",
            &["libraries/tools/kotlin-maven-plugin-test/src/main/java"],
        );
        pt_main.classpath = vec![
            ClasspathItem::Archive { index: 0 },
            ClasspathItem::Compilation {
                module: ":libraries:tools:kotlin-maven-plugin".into(),
                compilation: "main".into(),
            },
            ClasspathItem::Archive { index: 1 },
        ];
        plugin_test.compilations = vec![pt_main];

        outer.modules = vec![
            stdlib,
            compiler,
            test_only,
            optional_mod,
            plugin,
            plugin_test,
        ];
        let warnings = wire_nested_maven_to_outer_gradle(&mut outer, &nested_dir, "libraries");

        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
        let wired = outer
            .modules
            .iter()
            .find(|m| m.id == ":libraries:tools:kotlin-maven-plugin-test")
            .unwrap();
        assert!(wired.unresolved_dependencies.is_empty());
        assert_eq!(
            wired.compilations[0].classpath,
            vec![
                ClasspathItem::Archive { index: 0 },
                ClasspathItem::Compilation {
                    module: ":libraries:tools:kotlin-maven-plugin".into(),
                    compilation: "main".into(),
                },
                ClasspathItem::Compilation {
                    module: ":kotlin-stdlib".into(),
                    compilation: "jvmMain".into(),
                },
                ClasspathItem::Compilation {
                    module: ":kotlin-compiler-embeddable".into(),
                    compilation: "main".into(),
                },
                ClasspathItem::Archive { index: 1 },
            ],
            "transitive outer snapshot artifacts must wire after the reactor sibling and before later entries"
        );
        assert!(
            !wired
                .module_deps
                .iter()
                .any(|d| d.id == ":kotlin-test-only" || d.id == ":kotlin-optional"),
            "test-scoped and optional dependencies of a reactor sibling must not propagate transitively"
        );
        assert!(outer.incomplete_compilations().is_empty());
    }

    #[test]
    fn ambiguous_outer_artifact_name_warns_and_keeps_compilation_incomplete() {
        let tmp = tempfile::TempDir::new().unwrap();
        let nested_dir = tmp.path().join("maven");
        std::fs::create_dir_all(&nested_dir).unwrap();
        std::fs::write(
            nested_dir.join("pom.xml"),
            r#"<project>
              <groupId>org.example</groupId>
              <artifactId>consumer</artifactId>
              <dependencies>
                <dependency>
                  <groupId>org.example</groupId>
                  <artifactId>shared-core</artifactId>
                  <version>1.0-SNAPSHOT</version>
                </dependency>
                <dependency>
                  <groupId>org.missing</groupId>
                  <artifactId>absent</artifactId>
                  <version>2.0-SNAPSHOT</version>
                </dependency>
              </dependencies>
            </project>"#,
        )
        .unwrap();

        let mut outer = config("gradle");
        for id in [":a:shared-core", ":b:shared-core"] {
            let mut m = module(id, id.trim_start_matches(':'), "src");
            m.coordinates = Some(ModuleCoordinates {
                group: "org.example".into(),
                artifact: "shared-core".into(),
            });
            outer.modules.push(m);
        }
        let mut consumer = module(":maven", "maven", "maven/src/main/java");
        consumer.unresolved_dependencies = vec![
            "org.example:shared-core:1.0-SNAPSHOT".into(),
            "org.missing:absent:2.0-SNAPSHOT".into(),
        ];
        consumer.compilations = vec![
            compilation("main", &["maven/src/main/java"]),
            compilation("test", &["maven/src/test/java"]),
        ];
        outer.modules.push(consumer);

        let warnings = wire_nested_maven_to_outer_gradle(&mut outer, &nested_dir, "maven");

        assert_eq!(warnings.len(), 1);
        assert!(
            warnings[0].contains("org.example:shared-core:1.0-SNAPSHOT")
                && warnings[0].contains(":a:shared-core")
                && warnings[0].contains(":b:shared-core"),
            "warning must name the ambiguous coordinate and outer modules: {:?}",
            warnings[0]
        );
        let wired = outer.modules.iter().find(|m| m.id == ":maven").unwrap();
        assert!(
            wired.module_deps.is_empty(),
            "ambiguous outer artifact must not be wired"
        );
        assert_eq!(
            wired.unresolved_dependencies,
            [
                "org.example:shared-core:1.0-SNAPSHOT",
                "org.missing:absent:2.0-SNAPSHOT",
            ]
        );
        assert!(wired.compilations[0].classpath_incomplete);
        assert!(wired.compilations[1].classpath_incomplete);
        assert!(!outer.is_complete());
        let incomplete = outer.incomplete_compilations();
        assert!(incomplete.contains(&(":maven".into(), "main".into())));
        assert!(incomplete.contains(&(":maven".into(), "test".into())));
    }
}
