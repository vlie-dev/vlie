// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maven classpath recovery (`dependency:list`, `dependency:tree`, and single-run
//! per-coordinate effective-POM synthetic reactor fallback).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Command;

use rustc_hash::{FxHashMap, FxHashSet};

use super::super::{SyncError, SyncOptions};
use super::ant::is_classpath_artifact_type;
use super::pom::{PomDependency, ReactorProject, module_id};
use super::toolchain::LocalRepository;
use super::tree::{
    FullCoordKey, artifact_extension, collect_reactor_managed_dependencies,
    collect_reactor_repositories, dependency_list, extract_unresolvable_full_coordinates,
    normalized_classifier, tree_classpaths, write_synthetic_child_pom, write_synthetic_root_pom,
};
use super::{DEPENDENCY_LIST, NO_BUILD_CACHE, VERIFICATION_SKIPS, best_effort, maven_run};

/// One classpath per reactor module, in reactor order; `None` for a module
/// whose classpath Maven didn't report.
pub(super) type Classpaths = Vec<Option<Vec<String>>>;

/// Recovered compile and test classpaths plus per-module unresolved dependency
/// coordinates (`REQ-8661`).
pub(super) struct RecoveredClasspaths {
    pub(super) compile: Classpaths,
    pub(super) test: Classpaths,
    pub(super) unresolved: Vec<Vec<String>>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
struct BorrowedModuleDepKey<'a> {
    group: &'a str,
    artifact: &'a str,
    version: &'a str,
    classifier: Option<&'a str>,
    kind: &'a str,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
struct BorrowedSyntheticKey<'a> {
    group: &'a str,
    artifact: &'a str,
    version: &'a str,
    kind: &'a str,
    classifier: Option<&'a str>,
    exclusions: &'a [(String, String)],
}

/// Recover each reactor module's compile and test classpaths within the
/// single lifecycle-less recovery run budget (`REQ-9518`, `REQ-9796`).
pub(super) fn reactor_classpaths(
    mvn: &Path,
    root: &Path,
    reactor: &[ReactorProject],
    generate: bool,
    repository: &LocalRepository,
    options: &SyncOptions,
) -> Result<RecoveredClasspaths, SyncError> {
    let mut lists: Vec<Option<Vec<(String, String)>>> = reactor
        .iter()
        .map(|project| {
            let path = project.dir.join(DEPENDENCY_LIST);
            let text = std::fs::read_to_string(&path).ok()?;
            std::fs::remove_file(&path).ok();
            Some(dependency_list(&text))
        })
        .collect();
    let mut unresolved: Vec<Vec<String>> = vec![Vec::new(); reactor.len()];

    let missed_indices: Vec<usize> = lists
        .iter()
        .enumerate()
        .filter(|(_, list)| list.is_none())
        .map(|(i, _)| i)
        .collect();
    let reactor_plugin_coords = reactor_plugin_coordinates(reactor);
    let has_reactor_plugin_consumer = !reactor_plugin_coords.is_empty()
        && reactor
            .iter()
            .any(|p| uses_reactor_plugin(p, &reactor_plugin_coords));
    if generate && !missed_indices.is_empty() && has_reactor_plugin_consumer {
        generate_missed_sources(
            mvn,
            root,
            reactor,
            &missed_indices,
            &reactor_plugin_coords,
            options,
        )?;
    }

    let needs_recovery: Vec<usize> = reactor
        .iter()
        .zip(&lists)
        .enumerate()
        .filter(|(_, (project, list))| list.is_none() || project.classpath_report_filtered)
        .map(|(i, _)| i)
        .collect();

    if !needs_recovery.is_empty() {
        let use_tree = needs_recovery
            .iter()
            .any(|&i| reactor[i].classpath_report_filtered)
            || needs_recovery
                .iter()
                .all(|&i| reactor[i].dependencies.is_empty());
        let mode = if use_tree {
            let trees = tree_classpaths(
                root,
                reactor,
                &needs_recovery,
                !missed_indices.is_empty(),
                repository,
                options,
            )?;
            for (&index, tree) in needs_recovery.iter().zip(trees) {
                if let Some(tree) = tree {
                    lists[index] = Some(tree);
                }
            }
            Recovery::Local
        } else {
            Recovery::Resolve
        };
        let remaining: Vec<usize> = needs_recovery
            .into_iter()
            .filter(|&i| lists[i].is_none() && !reactor[i].dependencies.is_empty())
            .collect();
        let recovered = effective_pom_classpaths(mode, root, reactor, &remaining, repository)?;
        for (index, result) in remaining.into_iter().zip(recovered) {
            lists[index] = result.entries;
            unresolved[index] = result.unresolved;
        }
    }

    let scoped = |scopes: &[&str]| -> Classpaths {
        lists
            .iter()
            .map(|list| {
                list.as_ref().map(|entries| {
                    entries
                        .iter()
                        .filter(|(scope, _)| scopes.is_empty() || scopes.contains(&scope.as_str()))
                        .map(|(_, path)| path.clone())
                        .collect()
                })
            })
            .collect()
    };
    Ok(RecoveredClasspaths {
        compile: scoped(&["compile", "provided", "system"]),
        test: scoped(&[]),
        unresolved,
    })
}

pub(super) fn reactor_plugin_coordinates(reactor: &[ReactorProject]) -> FxHashSet<(&str, &str)> {
    reactor
        .iter()
        .filter(|p| {
            p.shaded_or_plugin && !p.coordinates.0.is_empty() && !p.coordinates.1.is_empty()
        })
        .map(|p| (p.coordinates.0.as_str(), p.coordinates.1.as_str()))
        .collect()
}

pub(super) fn uses_reactor_plugin(
    project: &ReactorProject,
    reactor_plugin_coords: &FxHashSet<(&str, &str)>,
) -> bool {
    project
        .build_plugins
        .iter()
        .any(|(g, a)| reactor_plugin_coords.contains(&(g.as_str(), a.as_str())))
}

fn generate_missed_sources(
    mvn: &Path,
    root: &Path,
    reactor: &[ReactorProject],
    modules: &[usize],
    reactor_plugin_coords: &FxHashSet<(&str, &str)>,
    options: &SyncOptions,
) -> Result<(), SyncError> {
    let dirs: Vec<String> = modules
        .iter()
        .copied()
        .filter(|&i| !uses_reactor_plugin(&reactor[i], reactor_plugin_coords))
        .map(|i| {
            reactor[i]
                .dir
                .strip_prefix(root)
                .map_or_else(|_| ".".into(), |p| p.to_string_lossy().into_owned())
        })
        .collect();
    if dirs.is_empty() {
        return Ok(());
    }
    let mut args = vec![
        "process-test-sources".to_string(),
        "-Dmaven.main.skip=true".to_string(),
        "-pl".to_string(),
        dirs.join(","),
        "-am".to_string(),
    ];
    args.extend(VERIFICATION_SKIPS.iter().map(|s| (*s).to_string()));
    args.extend([
        NO_BUILD_CACHE.to_string(),
        "-fn".to_string(),
        "-q".to_string(),
    ]);
    best_effort(maven_run(&mut Command::new(mvn), &args, root, options))?;
    Ok(())
}

/// Whether a dependency of this type contributes to the classpath, directly
/// as an archive or, for a `pom` type, through the dependencies it declares.
fn follows_dependencies(kind: &str) -> bool {
    kind == "pom" || is_classpath_artifact_type(kind)
}

fn scope_rank(scope: &str) -> u8 {
    match scope {
        "compile" => 4,
        "provided" => 3,
        "runtime" => 2,
        "test" => 1,
        _ => 0,
    }
}

fn combine_scope(parent: &str, child: &str) -> Option<&'static str> {
    match (parent, child) {
        ("compile", "compile") => Some("compile"),
        ("compile", "runtime") => Some("runtime"),
        ("provided", "compile" | "runtime") => Some("provided"),
        ("runtime", "compile" | "runtime") => Some("runtime"),
        ("test", "compile" | "runtime") => Some("test"),
        _ => None,
    }
}

fn format_pom_dependency(dep: &PomDependency) -> String {
    let cls = normalized_classifier(&dep.kind, dep.classifier.as_deref());
    match (dep.kind.as_str(), cls) {
        ("jar", None) => format!("{}:{}:{}", dep.group, dep.artifact, dep.version),
        (kind, None) => format!("{}:{}:{kind}:{}", dep.group, dep.artifact, dep.version),
        (kind, Some(c)) => format!("{}:{}:{kind}:{c}:{}", dep.group, dep.artifact, dep.version),
    }
}

fn is_snapshot_timestamp(stamp: &str) -> bool {
    // Maven substitutes yyyyMMdd.HHmmss-buildNumber for SNAPSHOT.
    let Some((date, rest)) = stamp.split_once('.') else {
        return false;
    };
    let Some((time, build)) = rest.split_once('-') else {
        return false;
    };
    date.len() == 8
        && time.len() == 6
        && !build.is_empty()
        && [date, time, build]
            .iter()
            .all(|s| s.bytes().all(|b| b.is_ascii_digit()))
}

fn matches_dependency_version(resolved: &str, requested: &str) -> bool {
    if resolved == requested {
        return true;
    }
    if let Some(base) = requested.strip_suffix("-SNAPSHOT")
        && let Some(stamp) = resolved
            .strip_prefix(base)
            .and_then(|rest| rest.strip_prefix('-'))
    {
        return is_snapshot_timestamp(stamp);
    }
    requested.starts_with(['[', '(']) && super::version::artifact_in_range(resolved, requested)
}

fn expected_path_in_repo(dep: &PomDependency, repo: &Path) -> PathBuf {
    let ext = artifact_extension(&dep.kind);
    let cls = normalized_classifier(&dep.kind, dep.classifier.as_deref());
    let mut dir = repo.to_path_buf();
    dir.extend(dep.group.split('.'));
    dir.push(&dep.artifact);
    dir.push(&dep.version);
    let suffix = match cls {
        Some(c) => format!("-{c}.{ext}"),
        None => format!(".{ext}"),
    };
    let exact = dir.join(format!("{}-{}{suffix}", dep.artifact, dep.version));
    if exact.is_file() {
        return exact;
    }
    if let Some(base) = dep.version.strip_suffix("-SNAPSHOT")
        && let Ok(entries) = std::fs::read_dir(&dir)
    {
        let prefix = format!("{}-{base}-", dep.artifact);
        let mut stamped: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let file_name = entry.file_name();
                let name = file_name.to_str()?;
                let stamp = name.strip_prefix(&prefix)?.strip_suffix(&suffix)?;
                is_snapshot_timestamp(stamp).then(|| entry.path())
            })
            .collect();
        stamped.sort();
        if let Some(newest) = stamped.pop() {
            return newest;
        }
    }
    exact
}

enum FallbackRunOutcome {
    NotRun,
    InvocationFailed(String),
    Executed {
        failed_coords: FxHashMap<usize, FxHashSet<FullCoordKey>>,
    },
}

struct DetailedListEntry {
    group: String,
    artifact: String,
    kind: String,
    classifier: Option<String>,
    version: String,
    scope: String,
    file: String,
}

impl DetailedListEntry {
    fn matches(&self, dependency: &PomDependency) -> bool {
        self.group == dependency.group
            && self.artifact == dependency.artifact
            && matches_dependency_version(&self.version, &dependency.version)
            && self.classifier.as_deref()
                == normalized_classifier(&dependency.kind, dependency.classifier.as_deref())
    }
}

fn dependency_list_detailed(text: &str) -> Vec<DetailedListEntry> {
    let Ok(line) = regex_lite::Regex::new(concat!(
        r"^([^:\s]+):([^:\s]+):([^:\s]+):(?:([^:\s]+):)?([^:\s]+):",
        r"(compile|provided|runtime|test|system):(.+)$",
    )) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|raw| {
            let caps = line.captures(raw.trim())?;
            let mut file = &caps[7];
            if let Some(at) = file.find(" -- ") {
                file = &file[..at];
            }
            let file = file.trim_end_matches(" (optional)").trim().to_string();
            Some(DetailedListEntry {
                group: caps[1].to_string(),
                artifact: caps[2].to_string(),
                kind: caps[3].to_string(),
                classifier: normalized_classifier(&caps[3], caps.get(4).map(|m| m.as_str()))
                    .map(str::to_string),
                version: caps[5].to_string(),
                scope: caps[6].to_string(),
                file,
            })
        })
        .collect()
}

struct ModuleClasspath {
    entries: Option<Vec<(String, String)>>,
    unresolved: Vec<String>,
}

#[derive(Copy, Clone)]
enum Recovery {
    Local,
    Resolve,
}

/// Resolve classpaths from effective-POM `<dependencies>` in at most **one**
/// lifecycle-less Maven run (`REQ-9518`), isolating each distinct external
/// coordinate in its own synthetic child `m{j}` so one unresolvable coordinate
/// or version never poisons another (`REQ-9759`), retaining unproven
/// dependencies on invocation/unrecognized failures, and recording unresolved
/// coordinates per affected module (`REQ-8661`).
fn effective_pom_classpaths(
    recovery: Recovery,
    root: &Path,
    reactor: &[ReactorProject],
    modules: &[usize],
    repository: &LocalRepository,
) -> Result<Vec<ModuleClasspath>, SyncError> {
    let find_sibling = |dep: &PomDependency| -> Option<usize> {
        reactor.iter().position(|p| {
            !p.coordinates.0.is_empty()
                && p.coordinates.0 == dep.group
                && p.coordinates.1 == dep.artifact
                && (dep.version.is_empty() || p.coordinates.2 == dep.version)
        })
    };

    struct ModulePlan<'a> {
        module_idx: usize,
        external: Vec<(&'a PomDependency, &'a str)>,
        order: Vec<Entry<'a>>,
    }

    enum Entry<'a> {
        Local(&'a str, String),
        External(usize),
    }

    let mut plans: Vec<ModulePlan> = Vec::with_capacity(modules.len());
    for &idx in modules {
        let mut order = Vec::new();
        let mut external: Vec<(&PomDependency, &str)> = Vec::new();
        let mut index_by_key: FxHashMap<BorrowedModuleDepKey<'_>, usize> = FxHashMap::default();
        let mut visited_siblings: FxHashMap<(usize, bool), u8> = FxHashMap::default();
        let mut queue: VecDeque<(usize, String, bool)> = VecDeque::new();

        for dep in &reactor[idx].dependencies {
            if dep.scope == "system" {
                if let Some(path) = &dep.system_path {
                    order.push(Entry::Local("system", path.clone()));
                }
                continue;
            }
            if let Some(sib) = find_sibling(dep) {
                let is_test_jar =
                    dep.kind == "test-jar" || dep.classifier.as_deref() == Some("tests");
                if is_test_jar || follows_dependencies(&dep.kind) {
                    if is_test_jar || is_classpath_artifact_type(&dep.kind) {
                        let out = if is_test_jar {
                            &reactor[sib].outputs[1]
                        } else {
                            &reactor[sib].outputs[0]
                        };
                        order.push(Entry::Local(&dep.scope, out.to_string_lossy().into_owned()));
                    }
                    let rank = scope_rank(&dep.scope);
                    if visited_siblings
                        .get(&(sib, is_test_jar))
                        .is_none_or(|&r| rank > r)
                    {
                        visited_siblings.insert((sib, is_test_jar), rank);
                        queue.push_back((sib, dep.scope.clone(), is_test_jar));
                    }
                }
            } else if follows_dependencies(&dep.kind)
                && !dep.version.is_empty()
                && !dep.version.contains("${")
            {
                let key = BorrowedModuleDepKey {
                    group: &dep.group,
                    artifact: &dep.artifact,
                    version: &dep.version,
                    classifier: normalized_classifier(&dep.kind, dep.classifier.as_deref()),
                    kind: &dep.kind,
                };
                if let Some(&pos) = index_by_key.get(&key) {
                    if scope_rank(&dep.scope) > scope_rank(external[pos].1) {
                        external[pos].1 = &dep.scope;
                    }
                } else {
                    let pos = external.len();
                    order.push(Entry::External(pos));
                    external.push((dep, &dep.scope));
                    index_by_key.insert(key, pos);
                }
            }
        }

        while let Some((sib, parent_scope, is_test_jar)) = queue.pop_front() {
            for dep in &reactor[sib].dependencies {
                if dep.optional || dep.scope == "system" || (is_test_jar && dep.scope == "test") {
                    continue;
                }
                let Some(eff_scope) = combine_scope(&parent_scope, &dep.scope) else {
                    continue;
                };
                if let Some(sib2) = find_sibling(dep) {
                    let tj2 = dep.kind == "test-jar" || dep.classifier.as_deref() == Some("tests");
                    if tj2 || follows_dependencies(&dep.kind) {
                        if tj2 || is_classpath_artifact_type(&dep.kind) {
                            let out = if tj2 {
                                &reactor[sib2].outputs[1]
                            } else {
                                &reactor[sib2].outputs[0]
                            };
                            order.push(Entry::Local(eff_scope, out.to_string_lossy().into_owned()));
                        }
                        let rank = scope_rank(eff_scope);
                        if visited_siblings.get(&(sib2, tj2)).is_none_or(|&r| rank > r) {
                            visited_siblings.insert((sib2, tj2), rank);
                            queue.push_back((sib2, eff_scope.to_string(), tj2));
                        }
                    }
                } else if follows_dependencies(&dep.kind)
                    && !dep.version.is_empty()
                    && !dep.version.contains("${")
                {
                    let key = BorrowedModuleDepKey {
                        group: &dep.group,
                        artifact: &dep.artifact,
                        version: &dep.version,
                        classifier: normalized_classifier(&dep.kind, dep.classifier.as_deref()),
                        kind: &dep.kind,
                    };
                    if let Some(&pos) = index_by_key.get(&key) {
                        if scope_rank(eff_scope) > scope_rank(external[pos].1) {
                            external[pos].1 = eff_scope;
                        }
                    } else {
                        let pos = external.len();
                        order.push(Entry::External(pos));
                        external.push((dep, eff_scope));
                        index_by_key.insert(key, pos);
                    }
                }
            }
        }
        plans.push(ModulePlan {
            module_idx: idx,
            order,
            external,
        });
    }

    // Deduplicate distinct external coordinates across all module plans using
    // borrowed lookup keys so each unique coordinate gets its own synthetic
    // child `m{j}` in one Maven run (`REQ-9518`, `REQ-9759`).
    let mut unique_deps: Vec<&PomDependency> = Vec::new();
    let mut child_by_key: FxHashMap<BorrowedSyntheticKey<'_>, usize> = FxHashMap::default();
    let mut plan_child_indices: Vec<Vec<usize>> = Vec::with_capacity(plans.len());
    for plan in &plans {
        let mut indices = Vec::with_capacity(plan.external.len());
        for &(dep, _) in &plan.external {
            let key = BorrowedSyntheticKey {
                group: &dep.group,
                artifact: &dep.artifact,
                version: &dep.version,
                kind: &dep.kind,
                classifier: normalized_classifier(&dep.kind, dep.classifier.as_deref()),
                exclusions: &dep.exclusions,
            };
            let child_idx = match child_by_key.get(&key) {
                Some(&existing) => existing,
                None => {
                    let next = unique_deps.len();
                    unique_deps.push(dep);
                    child_by_key.insert(key, next);
                    next
                }
            };
            indices.push(child_idx);
        }
        plan_child_indices.push(indices);
    }

    let mut child_resolved: Vec<Option<Vec<DetailedListEntry>>> =
        (0..unique_deps.len()).map(|_| None).collect();
    let mut outcome = FallbackRunOutcome::NotRun;

    if matches!(recovery, Recovery::Resolve) && !unique_deps.is_empty() {
        let fallback_dir = root.join(".vlie/fallback-reactor");
        let _ = std::fs::remove_dir_all(&fallback_dir);
        if std::fs::create_dir_all(&fallback_dir).is_ok() {
            let repos = collect_reactor_repositories(reactor);
            let managed = collect_reactor_managed_dependencies(reactor);
            let wrote_children = unique_deps
                .iter()
                .enumerate()
                .all(|(j, dep)| write_synthetic_child_pom(&fallback_dir, j, dep));
            if wrote_children
                && write_synthetic_root_pom(&fallback_dir, unique_deps.len(), &repos, &managed)
            {
                let args = vec![
                    "-f".to_string(),
                    fallback_dir.join("pom.xml").to_string_lossy().into_owned(),
                    "dependency:list".to_string(),
                    "-DincludeScope=test".to_string(),
                    "-DoutputAbsoluteArtifactFilename=true".to_string(),
                    "-DoutputFile=deps.txt".to_string(),
                    NO_BUILD_CACHE.to_string(),
                    "-fn".to_string(),
                ];
                match repository.recover(args) {
                    Ok(out) => {
                        let mut combined = String::from_utf8_lossy(&out.stdout).into_owned();
                        combined.push('\n');
                        combined.push_str(&String::from_utf8_lossy(&out.stderr));
                        for (j, slot) in child_resolved.iter_mut().enumerate() {
                            let path = fallback_dir.join(format!("m{j}/deps.txt"));
                            if let Ok(text) = std::fs::read_to_string(&path) {
                                let entries = dependency_list_detailed(&text);
                                let dep = unique_deps[j];
                                if entries.iter().any(|e| e.matches(dep)) {
                                    *slot = Some(entries);
                                }
                            }
                        }
                        outcome = FallbackRunOutcome::Executed {
                            failed_coords: extract_unresolvable_full_coordinates(&combined),
                        };
                    }
                    Err(err) if err.ends_sync() => {
                        let _ = std::fs::remove_dir_all(&fallback_dir);
                        return Err(err);
                    }
                    Err(err) => {
                        outcome = FallbackRunOutcome::InvocationFailed(err.to_string());
                    }
                }
            }
            let _ = std::fs::remove_dir_all(&fallback_dir);
        }
    }

    drop(unique_deps);
    drop(child_by_key);

    let need_repo = child_resolved.iter().any(Option::is_none);
    let repo_dir = need_repo.then(|| repository.path());

    let mut recovered = Vec::with_capacity(plans.len());

    for (plan, child_indices) in plans.into_iter().zip(plan_child_indices) {
        let mod_id = module_id(root, &reactor[plan.module_idx].dir);
        let mut entries: Vec<(String, String)> = Vec::new();
        let mut entry_pos_by_path: FxHashMap<String, usize> = FxHashMap::default();
        let mut mod_unresolved: Vec<String> = Vec::new();

        let mut push_or_upgrade = |scope: &str, path: String| {
            if let Some(&pos) = entry_pos_by_path.get(&path) {
                if scope_rank(scope) > scope_rank(&entries[pos].0) {
                    entries[pos].0 = scope.to_string();
                }
            } else {
                let pos = entries.len();
                entry_pos_by_path.insert(path.clone(), pos);
                entries.push((scope.to_string(), path));
            }
        };

        for entry in plan.order {
            let pos = match entry {
                Entry::Local(scope, path) => {
                    push_or_upgrade(scope, path);
                    continue;
                }
                Entry::External(pos) => pos,
            };
            let (dep, scope) = plan.external[pos];
            let child_idx = child_indices[pos];
            if let Some(resolved_list) = &child_resolved[child_idx] {
                for item in resolved_list {
                    if !is_classpath_artifact_type(&item.kind) {
                        continue;
                    }
                    let mapped_scope = if item.matches(dep) {
                        Some(scope)
                    } else {
                        combine_scope(scope, &item.scope)
                    };
                    if let Some(eff_scope) = mapped_scope {
                        push_or_upgrade(eff_scope, item.file.clone());
                    }
                }
                continue;
            }

            let coord = format_pom_dependency(dep);
            let norm_cls = normalized_classifier(&dep.kind, dep.classifier.as_deref());
            let confirmed_unresolvable = match &outcome {
                FallbackRunOutcome::Executed { failed_coords } => failed_coords
                    .get(&child_idx)
                    .into_iter()
                    .flatten()
                    .any(|fc| {
                        fc.group == dep.group
                            && fc.artifact == dep.artifact
                            && fc.classifier.as_deref() == norm_cls
                            && artifact_extension(&fc.kind) == artifact_extension(&dep.kind)
                            && fc.version == dep.version
                    }),
                FallbackRunOutcome::NotRun | FallbackRunOutcome::InvocationFailed(_) => false,
            };

            let repo = repo_dir.unwrap_or_else(|| Path::new(""));
            let candidate = expected_path_in_repo(dep, repo);
            let exists_on_disk = candidate.is_file();
            // A `pom` dependency has no archive of its own to retain.
            let has_archive = is_classpath_artifact_type(&dep.kind);

            if confirmed_unresolvable {
                if exists_on_disk && has_archive {
                    push_or_upgrade(scope, candidate.to_string_lossy().into_owned());
                }
                if !mod_unresolved.contains(&coord) {
                    tracing::warn!(
                        module = %mod_id,
                        dependency = %coord,
                        "Maven sync could not resolve dependency"
                    );
                    mod_unresolved.push(coord);
                }
            } else {
                match &outcome {
                    FallbackRunOutcome::InvocationFailed(err) => {
                        tracing::warn!(
                            module = %mod_id,
                            dependency = %coord,
                            error = %err,
                            "Maven fallback invocation failed; retaining unproven dependency"
                        );
                    }
                    FallbackRunOutcome::Executed { .. } => {
                        tracing::warn!(
                            module = %mod_id,
                            dependency = %coord,
                            "Maven fallback failed without confirming resolution error; \
                             retaining unproven dependency"
                        );
                    }
                    FallbackRunOutcome::NotRun => {}
                }
                // Retain unproven dependencies (including uncached snapshots)
                // rather than silently dropping them (`REQ-8661`).
                if has_archive {
                    push_or_upgrade(scope, candidate.to_string_lossy().into_owned());
                }
                if !exists_on_disk && !mod_unresolved.contains(&coord) {
                    mod_unresolved.push(coord);
                }
            }
        }

        recovered.push(ModuleClasspath {
            entries: (!entries.is_empty()).then_some(entries),
            unresolved: mod_unresolved,
        });
    }

    Ok(recovered)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artifact_ranges_compare_numeric_components_and_qualifiers() {
        assert!(matches_dependency_version("1.8", "[1.0,2.0)"));
        assert!(matches_dependency_version("2.0", "[2.0.0,3)"));
        assert!(matches_dependency_version("2.0-beta", "[1.0,2.0)"));
        assert!(!matches_dependency_version("2.0-rc1", "[2,3)"));
        assert!(!matches_dependency_version("8", "[1.7,1.9)"));
        assert!(!matches_dependency_version("2.0", "[1.0,2.0)"));
    }

    #[test]
    fn snapshot_versions_require_a_timestamp_and_build_number() {
        let requested = "3.0-rc0-SNAPSHOT";
        assert!(matches_dependency_version(
            "3.0-rc0-20260918.134801-1",
            requested
        ));
        for version in [
            "3.0-rc0-1",
            "3.0-rc0-20260918.134801",
            "3.0-rc0-20260918.134801-1-2",
        ] {
            assert!(!matches_dependency_version(version, requested), "{version}");
        }
    }

    #[test]
    fn unresolvable_coordinate_extraction_retains_version_and_classifier() {
        let maven_output = "\
[INFO] --- dependency:3.6.1:list (default-cli) @ m0 ---
[ERROR] Failed on project m0: Could not resolve dependencies for project vlie.synthetic:m0:jar:0
[ERROR] \tg:a:jar:1 was not found in https://repo.maven.apache.org/maven2
[ERROR] dependency: org.slf4j:slf4j-api:jar:tests:3.0.0-rc0-SNAPSHOT (test)
[ERROR] Failed on project m1: Could not resolve dependencies for project vlie.synthetic:m1:jar:0
[ERROR] Could not find artifact g:b:jar:1
";
        let children = extract_unresolvable_full_coordinates(maven_output);
        let bad = &children[&0];
        assert!(!bad.iter().any(|c| c.artifact == "b"));
        assert!(children[&1].iter().any(|c| c.artifact == "b"));
        assert!(bad.contains(&FullCoordKey {
            kind: "jar".into(),
            group: "g".into(),
            artifact: "a".into(),
            classifier: None,
            version: "1".into(),
        }));
        assert!(!bad.contains(&FullCoordKey {
            kind: "jar".into(),
            group: "g".into(),
            artifact: "a".into(),
            classifier: None,
            version: "2".into(),
        }));
        assert!(bad.contains(&FullCoordKey {
            kind: "jar".into(),
            group: "org.slf4j".into(),
            artifact: "slf4j-api".into(),
            classifier: Some("tests".into()),
            version: "3.0.0-rc0-SNAPSHOT".into(),
        }));
    }
}
