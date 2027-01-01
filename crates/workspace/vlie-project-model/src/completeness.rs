// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Model-derived compilation completeness, nested-build path containment,
//! generated-source propagation across compilation dependencies, and
//! compatibility with legacy partial models.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::model::{ClasspathItem, ProjectConfig};

impl ProjectConfig {
    /// Whether `path` equals `dir` or lies strictly beneath it after
    /// normalizing separators, leading `./`, and trailing `/`.
    ///
    /// Returns `false` when `dir` is empty or `.`, because `.` names the
    /// outermost workspace root rather than a nested subdirectory.
    pub fn path_is_within(path: &str, dir: &str) -> bool {
        let dir = dir.replace('\\', "/");
        let dir = dir.trim_start_matches("./").trim_matches('/');
        if dir.is_empty() || dir == "." {
            return false;
        }
        let path = path.replace('\\', "/");
        let path = path.trim_start_matches("./").trim_end_matches('/');
        path == dir
            || path
                .strip_prefix(dir)
                .is_some_and(|rest| rest.starts_with('/'))
    }

    /// Normalized, sorted, deduplicated paths of non-root nested builds whose
    /// sync failed (excluding `unresolved_only` entries).
    pub fn failed_nested_build_paths(&self) -> Vec<String> {
        let mut paths: Vec<String> = self
            .failed_builds
            .iter()
            .filter(|failed| !failed.unresolved_only && failed.path != ".")
            .map(|failed| {
                failed
                    .path
                    .replace('\\', "/")
                    .trim_start_matches("./")
                    .trim_matches('/')
                    .to_owned()
            })
            .filter(|path| !path.is_empty() && path != ".")
            .collect();
        paths.sort();
        paths.dedup();
        paths
    }

    /// Every `(module_id, compilation_name)` pair whose model is incomplete:
    ///
    /// - directly marked `classpath_incomplete` or `generated_sources_incomplete`,
    /// - belonging to a module with non-empty `unresolved_dependencies`,
    /// - whose module directory or source roots fall under a failed nested build,
    /// - named in a legacy `unresolved_only` `failed_builds` entry on a model
    ///   written before per-compilation completeness flags existed, or
    /// - transitively depending (via `depends_on`, `friend_compilations`,
    ///   `kmp_depends_on`, `module_deps`, or ordered `classpath` entries) on a
    ///   producer compilation marked `generated_sources_incomplete`.
    pub fn incomplete_compilations(&self) -> FxHashSet<(String, String)> {
        let failed_nested = self.failed_nested_build_paths();
        let legacy = legacy_unresolved_compilations(self);
        let mut incomplete: FxHashSet<(String, String)> = FxHashSet::default();
        let mut gen_seeds: Vec<(String, String)> = Vec::new();
        let mut consumers: FxHashMap<(String, String), Vec<(String, String)>> =
            FxHashMap::default();

        for module in &self.modules {
            let module_under_failed = module.path.as_deref().is_some_and(|p| {
                failed_nested
                    .iter()
                    .any(|failed| Self::path_is_within(p, failed))
            });
            let module_unresolved = !module.unresolved_dependencies.is_empty();
            let effective = module.effective_compilations();
            for compilation in &effective {
                let key = (module.id.clone(), compilation.name.clone());
                let root_under_failed = compilation.source_roots.iter().any(|root| {
                    failed_nested
                        .iter()
                        .any(|failed| Self::path_is_within(root, failed))
                });
                if compilation.classpath_incomplete
                    || compilation.generated_sources_incomplete
                    || module_unresolved
                    || module_under_failed
                    || root_under_failed
                    || legacy.contains(&key)
                {
                    incomplete.insert(key.clone());
                }
                if compilation.generated_sources_incomplete {
                    gen_seeds.push(key.clone());
                }

                // Reverse dependency edges for propagating missing generated
                // declarations from producers to consumers.
                for local_dep in compilation
                    .depends_on
                    .iter()
                    .chain(&compilation.friend_compilations)
                    .chain(&compilation.kmp_depends_on)
                {
                    if local_dep != &compilation.name {
                        consumers
                            .entry((module.id.clone(), local_dep.clone()))
                            .or_default()
                            .push(key.clone());
                    }
                }
                for friend in &compilation.friend_module_compilations {
                    consumers
                        .entry((friend.module.clone(), friend.compilation.clone()))
                        .or_default()
                        .push(key.clone());
                }
                for item in &compilation.classpath {
                    if let ClasspathItem::Compilation {
                        module: dep_mod,
                        compilation: dep_comp,
                    } = item
                        && (dep_mod != &module.id || dep_comp != &compilation.name)
                    {
                        consumers
                            .entry((dep_mod.clone(), dep_comp.clone()))
                            .or_default()
                            .push(key.clone());
                    }
                }
                for dep in &module.module_deps {
                    if compilation.scopes.contains(&dep.scope) {
                        let dep_comp = dep.compilation.as_deref().unwrap_or("main");
                        if dep.id != module.id || dep_comp != compilation.name {
                            consumers
                                .entry((dep.id.clone(), dep_comp.to_owned()))
                                .or_default()
                                .push(key.clone());
                        }
                    }
                }
            }
        }

        // Worklist BFS with visited guard so cyclic edges terminate cleanly.
        let mut visited: FxHashSet<(String, String)> = gen_seeds.iter().cloned().collect();
        let mut worklist = gen_seeds;
        while let Some(producer) = worklist.pop() {
            if let Some(dependents) = consumers.get(&producer) {
                for consumer in dependents {
                    if visited.insert(consumer.clone()) {
                        incomplete.insert(consumer.clone());
                        worklist.push(consumer.clone());
                    }
                }
            }
        }

        incomplete
    }
}

/// For legacy models written before `classpath_incomplete` existed (which carry
/// `unresolved_only` entries in `failed_builds` and no explicit per-compilation
/// flags), infer the affected `(module_id, compilation_name)` pairs from the
/// recorded resolution report so existing `.vlie/project.json` files do not
/// regress until re-synced.
fn legacy_unresolved_compilations(config: &ProjectConfig) -> FxHashSet<(String, String)> {
    let mut affected = FxHashSet::default();
    let has_unresolved_only = config.failed_builds.iter().any(|f| f.unresolved_only);
    if !has_unresolved_only {
        return affected;
    }
    let has_explicit_flags = config.modules.iter().any(|m| {
        m.compilations
            .iter()
            .any(|c| c.classpath_incomplete || c.generated_sources_incomplete)
    });
    if has_explicit_flags {
        return affected;
    }

    let by_id: FxHashMap<&str, &crate::model::ModuleConfig> =
        config.modules.iter().map(|m| (m.id.as_str(), m)).collect();

    for failed in config.failed_builds.iter().filter(|f| f.unresolved_only) {
        let mut matched_any_module_line = false;
        for line in failed.error.lines() {
            let trimmed = line.trim();
            let Some(rest) = trimmed.strip_prefix("module ") else {
                continue;
            };
            let Some((raw_id, detail)) = rest.split_once(": ") else {
                continue;
            };
            let raw_id = raw_id.trim();
            let remapped = remap_nested_module_id(&failed.path, raw_id);
            let Some(&module) = by_id.get(raw_id).or_else(|| by_id.get(remapped.as_str())) else {
                continue;
            };
            matched_any_module_line = true;
            let sets = parse_unresolved_source_sets(detail);
            let module_wide = sets.is_empty()
                || sets
                    .iter()
                    .any(|s| matches!(*s, "kotlin" | "android" | "*"));
            let effective = module.effective_compilations();
            let mut marked_comp = false;
            for comp in &effective {
                let comp_ap = format!("{}AnnotationProcessor", comp.name);
                let matches_comp = module_wide
                    || sets.iter().any(|s| {
                        *s == comp.name
                            || (comp.name == "main" && *s == "annotationProcessor")
                            || *s == comp_ap
                    });
                if matches_comp {
                    affected.insert((module.id.clone(), comp.name.clone()));
                    marked_comp = true;
                }
            }
            if !marked_comp {
                for comp in &effective {
                    affected.insert((module.id.clone(), comp.name.clone()));
                }
            }
        }
        if !matched_any_module_line {
            let root_scope = failed.path == "." || failed.path.is_empty();
            for module in &config.modules {
                let in_scope = root_scope
                    || module
                        .path
                        .as_deref()
                        .is_some_and(|p| ProjectConfig::path_is_within(p, &failed.path));
                if in_scope {
                    for comp in module.effective_compilations() {
                        affected.insert((module.id.clone(), comp.name));
                    }
                }
            }
        }
    }

    affected
}

fn remap_nested_module_id(rel: &str, raw_id: &str) -> String {
    let rel = rel.replace('\\', "/");
    let rel = rel.trim_start_matches("./").trim_matches('/');
    if rel.is_empty() || rel == "." {
        return raw_id.to_owned();
    }
    let prefix = format!(":{}", rel.replace('/', ":"));
    match raw_id {
        ":" | ":root" | "" => prefix,
        id if id.starts_with(':') => format!("{prefix}{id}"),
        id => format!("{prefix}:{id}"),
    }
}

fn parse_unresolved_source_sets(detail: &str) -> Vec<&str> {
    let items_str = detail
        .split_once("dependencies: ")
        .or_else(|| detail.split_once("dependency: "))
        .map_or(detail, |(_, rhs)| rhs);
    let mut sets = Vec::new();
    for item in items_str.split("; ") {
        let Some((_, after_open)) = item.split_once(" (") else {
            continue;
        };
        let inside = after_open
            .split_once(": ")
            .map_or(after_open, |(lhs, _)| lhs);
        let inside = inside.split_once(')').map_or(inside, |(lhs, _)| lhs);
        for set in inside.split(',') {
            let trimmed = set.trim();
            if !trimmed.is_empty() {
                sets.push(trimmed);
            }
        }
    }
    sets
}
