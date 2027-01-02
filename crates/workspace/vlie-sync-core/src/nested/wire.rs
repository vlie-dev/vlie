// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Wiring unresolved nested Maven dependencies to outer Gradle sibling modules
//! using only the consumer-visible (`Usage.JAVA_API` / `jvmApiElements`)
//! variant in Maven classpath order.

mod closure;
pub mod graph;
pub mod pom;

use std::path::Path;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_sync_inputs::hashes::{BuildDiscoverySource, DiskBuildDiscoverySource};

use super::super::config::{ClasspathItem, DependencyRef, ModuleDepConfig, ProjectConfig};
use closure::{MavenClasspathOrder, collect_consumer_visible_closures};
use graph::{build_wiring_plans, maven_scope_covers, maven_scope_rank, unresolved_coord_matches};

/// Wire each direct or reactor-sibling-transitive `<dependency>` of the nested
/// Maven build in `nested_dir`, merged into `outer` under `rel`, that its sync
/// left unresolved and whose coordinates name exactly one outer Gradle module,
/// to that module's consumer-visible `JAVA_API` compilation and exported API
/// closure in Maven's classpath order (`REQ-9759`, `REQ-9995`).
///
/// `nested` holds the ids the nested build's modules have in `outer`. An
/// outer module in the nested build's directory isn't among them, though its
/// id reads like one.
///
/// Unwired coordinates (including artifact names shared by multiple outer
/// modules, outer producers without a JVM compilation, producers with an
/// incomplete exported API closure, and unmatched transitive unresolved
/// coordinates) stay recorded in `unresolved_dependencies`, keep their
/// compilations marked incomplete, and return warnings for sync to report
/// (`REQ-8661`).
pub fn wire_nested_maven_to_outer_gradle(
    outer: &mut ProjectConfig,
    nested_dir: &Path,
    rel: &str,
    nested: &FxHashSet<String>,
) -> Vec<String> {
    wire_nested_maven_to_outer_gradle_from(
        &DiskBuildDiscoverySource,
        outer,
        nested_dir,
        rel,
        nested,
    )
}

/// Wire nested dependencies using the supplied POM and archive observations.
pub fn wire_nested_maven_to_outer_gradle_from(
    source: &dyn BuildDiscoverySource,
    outer: &mut ProjectConfig,
    nested_dir: &Path,
    rel: &str,
    nested: &FxHashSet<String>,
) -> Vec<String> {
    let is_nested = |id: &str| nested.contains(id);

    let (plans, module_coords) = build_wiring_plans(source, outer, nested_dir, rel, is_nested);
    let jar_pool_len = outer.jar_pool.len();
    let outer_closures =
        collect_consumer_visible_closures(&outer.modules, &plans, is_nested, jar_pool_len);

    let mut warnings: Vec<String> = Vec::new();
    let ProjectConfig {
        modules, jar_pool, ..
    } = outer;
    let index_of: FxHashMap<String, usize> = modules
        .iter()
        .enumerate()
        .map(|(index, m)| (m.id.clone(), index))
        .collect();

    for plan in plans {
        let Some(module) = index_of
            .get(&plan.id)
            .and_then(|&index| modules.get_mut(index))
        else {
            continue;
        };
        let classpath_order = MavenClasspathOrder {
            source,
            declared: &plan.declared,
            jar_pool,
            module_coords: &module_coords,
        };
        let mut replaced_dead_archives: FxHashSet<usize> = FxHashSet::default();
        let mut sibling_cursors_by_comp: Vec<FxHashMap<String, usize>> =
            vec![FxHashMap::default(); module.compilations.len()];

        for m in &plan.matched {
            let Some(closure) = outer_closures.get(m.outer_id.as_str()) else {
                continue;
            };
            if closure.items.is_empty() {
                if !module
                    .unresolved_dependencies
                    .iter()
                    .any(|coord| unresolved_coord_matches(coord, m.group.as_deref(), &m.artifact))
                {
                    module.unresolved_dependencies.push(m.coord.clone());
                }
                warnings.push(format!(
                    "Warning: module {} dependency {} matched outer Gradle module {}, \
                     which has no JVM compilation; leaving it unresolved",
                    module.id, m.coord, m.outer_id,
                ));
                for comp in &mut module.compilations {
                    if maven_scope_covers(&m.scope, comp) {
                        comp.classpath_incomplete = true;
                    }
                }
                continue;
            }

            if closure.incomplete {
                if !module
                    .unresolved_dependencies
                    .iter()
                    .any(|coord| unresolved_coord_matches(coord, m.group.as_deref(), &m.artifact))
                {
                    module.unresolved_dependencies.push(m.coord.clone());
                }
                warnings.push(format!(
                    "Warning: module {} dependency {} wired to outer Gradle module {}, \
                     whose exported API classpath is incomplete",
                    module.id, m.coord, m.outer_id,
                ));
            } else {
                // Clear wired sibling coordinates from unresolved reports (`REQ-8661`)
                // only once the outer producer supplies a complete JVM API closure.
                module.unresolved_dependencies.retain(|coord| {
                    !unresolved_coord_matches(coord, m.group.as_deref(), &m.artifact)
                });
            }

            for item in &closure.items {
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
            for (comp, cursors) in module
                .compilations
                .iter_mut()
                .zip(&mut sibling_cursors_by_comp)
            {
                if maven_scope_covers(&m.scope, comp) {
                    if let Some(dead_idx) = classpath_order.insert(comp, m, &closure.items, cursors)
                    {
                        replaced_dead_archives.insert(dead_idx);
                    }
                    if closure.incomplete {
                        comp.classpath_incomplete = true;
                    }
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

        // Propagate unmatched unresolved coordinates inherited from Maven
        // reactor siblings (`REQ-8661`).
        for unwired in &plan.unwired {
            if !module.unresolved_dependencies.iter().any(|coord| {
                unresolved_coord_matches(coord, unwired.group.as_deref(), &unwired.artifact)
            }) {
                module.unresolved_dependencies.push(unwired.coord.clone());
                warnings.push(format!(
                    "Warning: module {} inherits unresolved dependency {} from a Maven \
                     reactor sibling; leaving compilation incomplete",
                    module.id, unwired.coord,
                ));
            }
            for comp in &mut module.compilations {
                if maven_scope_covers(&unwired.scope, comp) {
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
