// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Consumer-visible JVM API closure extraction and Maven-order classpath
//! insertion (with per-sibling insertion cursors) for nested Maven wiring.

use std::collections::VecDeque;
use std::path::Path;

use vlie_sync_inputs::hashes::BuildDiscoverySource;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::TargetPlatform;

use super::super::super::config::{
    ClasspathItem, CompilationConfig, DependencyConfig, ModuleConfig,
};
use super::graph::{MatchedSibling, ModuleWiringPlan};
use super::pom::DeclaredDependency;

/// Consumer-visible classpath items exported by an outer Gradle module,
/// together with whether that exported API closure is incomplete (`REQ-8661`).
pub(super) struct ConsumerClosure {
    pub(super) items: Vec<ClasspathItem>,
    pub(super) incomplete: bool,
}

/// The JVM compilation of an outer Gradle producer that a JVM/Maven consumer
/// compiles against (`main`, else `jvmMain`, else the first non-test JVM
/// compilation). Returns `None` for non-JVM modules (such as JS/Native-only
/// Kotlin Multiplatform modules).
pub(super) fn jvm_main_compilation(module: &ModuleConfig) -> Option<&str> {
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
/// `jvmApiElements`) ordered classpath items and completeness for each matched
/// outer Gradle module (`REQ-9759`, `REQ-9995`, `REQ-8661`).
pub(super) fn collect_consumer_visible_closures(
    all_modules: &[ModuleConfig],
    plans: &[ModuleWiringPlan],
    is_nested: impl Fn(&str) -> bool,
    jar_pool_len: usize,
) -> FxHashMap<String, ConsumerClosure> {
    let by_id: FxHashMap<&str, &ModuleConfig> = all_modules
        .iter()
        .filter(|m| !is_nested(&m.id))
        .map(|m| (m.id.as_str(), m))
        .collect();

    let mut closures: FxHashMap<String, ConsumerClosure> = FxHashMap::default();
    for plan in plans {
        for m in &plan.matched {
            if closures.contains_key(m.outer_id.as_str()) {
                continue;
            }
            let closure =
                build_consumer_visible_closure(&m.outer_id, &by_id, &is_nested, jar_pool_len);
            closures.insert(m.outer_id.clone(), closure);
        }
    }
    closures
}

fn build_consumer_visible_closure(
    root_id: &str,
    by_id: &FxHashMap<&str, &ModuleConfig>,
    is_nested: &impl Fn(&str) -> bool,
    jar_pool_len: usize,
) -> ConsumerClosure {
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
        let incomplete =
            root_mod.exported_classpath_incomplete || closure_has_incomplete_export(&items, by_id);
        return ConsumerClosure { items, incomplete };
    }

    // Fallback when `exported_classpath` was not populated (e.g., hand-built
    // models): follow ONLY `exported: true` project edges and `"api"`-scoped
    // archives, preserving each producer's JVM main compilation classpath order.
    let Some(start_comp) = by_id
        .get(root_id)
        .and_then(|m| jvm_main_compilation(m))
        .map(str::to_string)
    else {
        return ConsumerClosure {
            items,
            incomplete: true,
        };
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

    let incomplete = by_id
        .get(root_id)
        .is_some_and(|m| m.exported_classpath_incomplete || !m.unresolved_dependencies.is_empty())
        || closure_has_incomplete_export(&items, by_id);
    ConsumerClosure { items, incomplete }
}

fn closure_has_incomplete_export(
    items: &[ClasspathItem],
    by_id: &FxHashMap<&str, &ModuleConfig>,
) -> bool {
    items.iter().any(|item| match item {
        ClasspathItem::Compilation { module, .. } => by_id
            .get(module.as_str())
            .is_some_and(|m| m.exported_classpath_incomplete),
        ClasspathItem::Archive { .. } => false,
    })
}

/// The immutable observations that give one nested Maven module its
/// classpath order. All of its compilations share these lookups, while each
/// compilation keeps its own insertion cursors.
pub(super) struct MavenClasspathOrder<'a> {
    pub(super) source: &'a dyn BuildDiscoverySource,
    pub(super) declared: &'a [DeclaredDependency],
    pub(super) jar_pool: &'a [DependencyConfig],
    pub(super) module_coords: &'a FxHashMap<String, (Option<String>, String)>,
}

impl MavenClasspathOrder<'_> {
    /// Insert `items` into `comp.classpath` at the position Maven's classpath
    /// order gives `m` (`REQ-9995`): replacing a retained non-existent archive
    /// in-place if present; for transitive matches anchored to a reactor sibling,
    /// inserting at the sibling's advancing cursor right after the sibling; and
    /// for direct matches, inserting before the first classpath entry belonging
    /// to a later declared POM dependency.
    pub(super) fn insert(
        &self,
        comp: &mut CompilationConfig,
        m: &MatchedSibling,
        items: &[ClasspathItem],
        sibling_cursors: &mut FxHashMap<String, usize>,
    ) -> Option<usize> {
        // 1. Replace an absent retained archive in-place when present.
        let absent_pos = comp.classpath.iter().position(|item| {
            if let ClasspathItem::Archive { index } = item
                && let Some(dep) = self.jar_pool.get(*index)
            {
                dep.artifact == m.artifact
                    && m.group.as_deref().is_none_or(|g| dep.group == g)
                    && !self.source.is_file(Path::new(&dep.path))
            } else {
                false
            }
        });
        if let Some(pos) = absent_pos {
            let removed = match comp.classpath.remove(pos) {
                ClasspathItem::Archive { index } => Some(index),
                ClasspathItem::Compilation { .. } => None,
            };
            let mut seen: FxHashSet<ClasspathItem> = comp.classpath.iter().cloned().collect();
            let new_items: Vec<ClasspathItem> = items
                .iter()
                .filter(|item| seen.insert((*item).clone()))
                .cloned()
                .collect();
            let inserted = new_items.len();
            if inserted > 0 {
                comp.classpath.splice(pos..pos, new_items);
            }
            let delta = inserted as isize - 1;
            if delta != 0 {
                for c in sibling_cursors.values_mut() {
                    if *c > pos {
                        *c = (*c as isize + delta).max(0) as usize;
                    }
                }
            }
            if let Some(sib_id) = m.via_sibling.as_deref() {
                let end = pos + inserted;
                sibling_cursors
                    .entry(sib_id.to_string())
                    .and_modify(|cur| *cur = (*cur).max(end))
                    .or_insert(end);
            }
            return removed;
        }

        // 2. For transitive matches introduced by a reactor sibling, maintain an
        // advancing insertion cursor anchored directly after that sibling so the
        // entire transitive closure stays immediately after the sibling even when
        // the sibling is the last declared POM dependency or a model-only edge.
        if let Some(sib_id) = m.via_sibling.as_deref() {
            let anchor = sibling_cursors.get(sib_id).copied().or_else(|| {
                comp.classpath
                    .iter()
                    .position(|item| {
                        matches!(
                            item,
                            ClasspathItem::Compilation { module, .. } if module == sib_id
                        )
                    })
                    .map(|pos| pos + 1)
            });
            if let Some(start) = anchor {
                let mut seen: FxHashSet<ClasspathItem> = comp.classpath.iter().cloned().collect();
                let new_items: Vec<ClasspathItem> = items
                    .iter()
                    .filter(|item| seen.insert((*item).clone()))
                    .cloned()
                    .collect();
                let inserted = new_items.len();
                if inserted > 0 {
                    comp.classpath.splice(start..start, new_items);
                    for (key, val) in sibling_cursors.iter_mut() {
                        if key != sib_id && *val >= start {
                            *val += inserted;
                        }
                    }
                }
                sibling_cursors.insert(sib_id.to_string(), start + inserted);
                return None;
            }
        }

        // 3. Otherwise, insert before the earliest entry in `comp.classpath`
        // corresponding to a dependency declared after `m` in the POM.
        let insert_at = m.pom_order.and_then(|order| {
            let later = self.declared.get(order + 1..)?;
            if later.is_empty() {
                return None;
            }
            comp.classpath
                .iter()
                .enumerate()
                .find(|(_, item)| {
                    classpath_item_matches_any(item, later, self.jar_pool, self.module_coords)
                })
                .map(|(idx, _)| idx)
        });

        if let Some(start) = insert_at {
            let mut seen: FxHashSet<ClasspathItem> = comp.classpath.iter().cloned().collect();
            let new_items: Vec<ClasspathItem> = items
                .iter()
                .filter(|item| seen.insert((*item).clone()))
                .cloned()
                .collect();
            let inserted = new_items.len();
            if inserted > 0 {
                comp.classpath.splice(start..start, new_items);
            }
            if inserted > 0 {
                for val in sibling_cursors.values_mut() {
                    if *val >= start {
                        *val += inserted;
                    }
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
