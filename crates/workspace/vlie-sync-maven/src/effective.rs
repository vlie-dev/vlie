// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The effective-POM classpath resolve: one lifecycle-less Maven run over
//! synthetic per-coordinate projects, for modules whose `dependency:list`
//! was not written or was filtered.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};

use super::NO_BUILD_CACHE;
use super::ant::is_classpath_artifact_type;
use super::pom::{PomDependency, ReactorProject, module_id};
use super::toolchain::LocalRepository;
use super::tree::{
    FullCoordKey, artifact_extension, collect_reactor_repositories,
    extract_unresolvable_full_coordinates, managed_dependencies_of, normalized_classifier,
    write_synthetic_child_pom, write_synthetic_root_pom,
};
use vlie_sync_core::SyncError;
use vlie_sync_inputs::hashes::BuildDiscoverySource;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
struct BorrowedModuleDepKey<'a> {
    group: &'a str,
    artifact: &'a str,
    version: &'a str,
    classifier: Option<&'a str>,
    kind: &'a str,
}

/// Exclusions apply to every descendant of the edge declaring them. Keep
/// their normalized union with each traversal path and external request.
type Exclusions<'a> = Vec<(&'a str, &'a str)>;

fn merged_exclusions<'a>(
    parent: &[(&'a str, &'a str)],
    dependency: &'a PomDependency,
) -> Exclusions<'a> {
    let mut result = parent.to_vec();
    result.extend(
        dependency
            .exclusions
            .iter()
            .map(|(group, artifact)| (group.as_str(), artifact.as_str())),
    );
    result.sort_unstable();
    result.dedup();
    result
}

fn excludes_dependency(exclusions: &[(&str, &str)], dependency: &PomDependency) -> bool {
    exclusions.iter().any(|&(group, artifact)| {
        (group == "*" || group == dependency.group)
            && (artifact == "*" || artifact == dependency.artifact)
    })
}

struct ExternalDependency<'a> {
    dependency: &'a PomDependency,
    scope: &'a str,
    exclusions: Exclusions<'a>,
}

enum Entry<'a> {
    Local(&'a str, String),
    External(usize),
}

fn register_external<'a>(
    dependency: &'a PomDependency,
    scope: &'a str,
    exclusions: Exclusions<'a>,
    order: &mut Vec<Entry<'a>>,
    external: &mut Vec<ExternalDependency<'a>>,
    index_by_key: &mut FxHashMap<(BorrowedModuleDepKey<'a>, Exclusions<'a>), usize>,
) {
    let key = (
        BorrowedModuleDepKey {
            group: &dependency.group,
            artifact: &dependency.artifact,
            version: &dependency.version,
            classifier: normalized_classifier(&dependency.kind, dependency.classifier.as_deref()),
            kind: &dependency.kind,
        },
        exclusions.clone(),
    );
    if let Some(&pos) = index_by_key.get(&key) {
        if scope_rank(scope) > scope_rank(external[pos].scope) {
            external[pos].scope = scope;
        }
    } else {
        let pos = external.len();
        order.push(Entry::External(pos));
        external.push(ExternalDependency {
            dependency,
            scope,
            exclusions,
        });
        index_by_key.insert(key, pos);
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
struct BorrowedSyntheticKey<'a> {
    group: &'a str,
    artifact: &'a str,
    version: &'a str,
    kind: &'a str,
    classifier: Option<&'a str>,
    exclusions: &'a [(&'a str, &'a str)],
    /// The distinct `<dependencyManagement>` its transitives resolve under.
    management: usize,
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

fn snapshot_timestamp(stamp: &str) -> Option<(&str, &str, &str)> {
    // Maven substitutes yyyyMMdd.HHmmss-buildNumber for SNAPSHOT.
    let (date, rest) = stamp.split_once('.')?;
    let (time, build) = rest.split_once('-')?;
    (date.len() == 8
        && time.len() == 6
        && !build.is_empty()
        && [date, time, build]
            .iter()
            .all(|s| s.bytes().all(|b| b.is_ascii_digit())))
    .then_some((date, time, build))
}

pub fn matches_dependency_version(resolved: &str, requested: &str) -> bool {
    if resolved == requested {
        return true;
    }
    if let Some(base) = requested.strip_suffix("-SNAPSHOT")
        && let Some(stamp) = resolved
            .strip_prefix(base)
            .and_then(|rest| rest.strip_prefix('-'))
    {
        return snapshot_timestamp(stamp).is_some();
    }
    requested.starts_with(['[', '(']) && super::version::artifact_in_range(resolved, requested)
}

fn expected_path_in_repo(
    dep: &PomDependency,
    repo: &Path,
    source: &dyn BuildDiscoverySource,
) -> PathBuf {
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
    if source.is_file(&exact) {
        return exact;
    }
    if let Some(base) = dep.version.strip_suffix("-SNAPSHOT") {
        let prefix = format!("{}-{base}-", dep.artifact);
        let newest = source
            .entries(&dir)
            .into_iter()
            .filter_map(|path| {
                let name = path.file_name()?.to_str()?;
                let stamp = name.strip_prefix(&prefix)?.strip_suffix(&suffix)?;
                let (date, time, build) = snapshot_timestamp(stamp)?;
                if !source.is_file(&path) {
                    return None;
                }
                // The timestamp's fixed-width components sort lexically.
                // Build numbers sort numerically even across digit widths.
                let build = build.trim_start_matches('0');
                let order = (
                    date.to_owned(),
                    time.to_owned(),
                    build.len(),
                    build.to_owned(),
                );
                Some((order, path))
            })
            .max();
        if let Some((_, newest)) = newest {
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
            && artifact_extension(&self.kind) == artifact_extension(&dependency.kind)
            && matches_dependency_version(&self.version, &dependency.version)
            && self.classifier.as_deref()
                == normalized_classifier(&dependency.kind, dependency.classifier.as_deref())
    }
}

fn dependency_list_detailed(text: &str) -> Vec<DetailedListEntry> {
    static LINE: std::sync::OnceLock<Option<regex_lite::Regex>> = std::sync::OnceLock::new();
    let Some(line) = LINE
        .get_or_init(|| {
            regex_lite::Regex::new(concat!(
                r"^([^:\s]+):([^:\s]+):([^:\s]+):(?:([^:\s]+):)?([^:\s]+):",
                r"(compile|provided|runtime|test|system):(.+)$",
            ))
            .ok()
        })
        .as_ref()
    else {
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

pub struct ModuleClasspath {
    pub entries: Option<Vec<(String, String)>>,
    pub unresolved: Vec<String>,
    /// Whether the resolve run settled every external dependency, resolving
    /// it or confirming it unresolvable, so nothing on the classpath is a
    /// retained guess.
    pub proven: bool,
}

/// Resolve classpaths from effective-POM `<dependencies>` in at most **one**
/// lifecycle-less Maven run (`REQ-9518`), isolating each distinct external
/// coordinate in its own synthetic child `m{j}` so one unresolvable coordinate
/// or version never poisons another (`REQ-9759`), retaining unproven
/// dependencies on invocation/unrecognized failures, and recording unresolved
/// coordinates per affected module (`REQ-8661`).
///
/// A module in `trees` takes the dependencies its `dependency:tree` names
/// instead of those it declares: each at the exact version the tree resolved,
/// with no transitive followed, so its classpath is the tree's. Reactor
/// siblings are module edges, never resolved as artifacts.
///
/// # Errors
/// Returns an error when the old synthetic reactor cannot be removed or
/// a repository or Maven invocation returns a terminal sync error.
pub fn effective_pom_classpaths(
    root: &Path,
    reactor: &[ReactorProject],
    modules: &[usize],
    trees: &FxHashMap<usize, Vec<PomDependency>>,
    repository: &LocalRepository,
    source: &dyn BuildDiscoverySource,
) -> Result<Vec<ModuleClasspath>, SyncError> {
    let mut siblings_by_ga: FxHashMap<(&str, &str), Vec<usize>> = FxHashMap::default();
    for (idx, p) in reactor.iter().enumerate() {
        if !p.coordinates.0.is_empty() {
            siblings_by_ga
                .entry((p.coordinates.0.as_str(), p.coordinates.1.as_str()))
                .or_default()
                .push(idx);
        }
    }
    let find_sibling = |dep: &PomDependency| -> Option<usize> {
        let candidates = siblings_by_ga.get(&(dep.group.as_str(), dep.artifact.as_str()))?;
        candidates
            .iter()
            .copied()
            .find(|&idx| dep.version.is_empty() || reactor[idx].coordinates.2 == dep.version)
    };

    struct ModulePlan<'a> {
        module_idx: usize,
        /// The dependencies come from a tree: their versions are final.
        exact: bool,
        external: Vec<ExternalDependency<'a>>,
        order: Vec<Entry<'a>>,
    }

    let mut plans: Vec<ModulePlan> = Vec::with_capacity(modules.len());
    for &idx in modules {
        let mut order = Vec::new();
        let mut external: Vec<ExternalDependency<'_>> = Vec::new();
        let mut index_by_key: FxHashMap<(BorrowedModuleDepKey<'_>, Exclusions<'_>), usize> =
            FxHashMap::default();
        let mut visited_siblings: FxHashMap<(usize, bool, Exclusions<'_>), u8> =
            FxHashMap::default();
        let mut queue: VecDeque<(usize, &str, bool, Exclusions<'_>)> = VecDeque::new();

        let tree = trees.get(&idx);
        // A tree lists no `system` archive, so the module's own declarations
        // of them join its tree's dependencies.
        let declared_system = reactor[idx]
            .dependencies
            .iter()
            .filter(|d| tree.is_some() && d.scope == "system");
        let direct = tree.unwrap_or(&reactor[idx].dependencies);
        for dep in direct.iter().chain(declared_system) {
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
                    let exclusions = merged_exclusions(&[], dep);
                    let key = (sib, is_test_jar, exclusions.clone());
                    if tree.is_none() && visited_siblings.get(&key).is_none_or(|&r| rank > r) {
                        visited_siblings.insert(key, rank);
                        queue.push_back((sib, dep.scope.as_str(), is_test_jar, exclusions));
                    }
                }
            } else if follows_dependencies(&dep.kind)
                && !dep.version.is_empty()
                && !dep.version.contains("${")
            {
                register_external(
                    dep,
                    dep.scope.as_str(),
                    merged_exclusions(&[], dep),
                    &mut order,
                    &mut external,
                    &mut index_by_key,
                );
            }
        }

        while let Some((sib, parent_scope, is_test_jar, exclusions)) = queue.pop_front() {
            for dep in &reactor[sib].dependencies {
                if dep.optional
                    || dep.scope == "system"
                    || (is_test_jar && dep.scope == "test")
                    || excludes_dependency(&exclusions, dep)
                {
                    continue;
                }
                let Some(eff_scope) = combine_scope(parent_scope, &dep.scope) else {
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
                        let exclusions = merged_exclusions(&exclusions, dep);
                        let key = (sib2, tj2, exclusions.clone());
                        if visited_siblings.get(&key).is_none_or(|&r| rank > r) {
                            visited_siblings.insert(key, rank);
                            queue.push_back((sib2, eff_scope, tj2, exclusions));
                        }
                    }
                } else if follows_dependencies(&dep.kind)
                    && !dep.version.is_empty()
                    && !dep.version.contains("${")
                {
                    register_external(
                        dep,
                        eff_scope,
                        merged_exclusions(&exclusions, dep),
                        &mut order,
                        &mut external,
                        &mut index_by_key,
                    );
                }
            }
        }
        plans.push(ModulePlan {
            module_idx: idx,
            exact: tree.is_some(),
            order,
            external,
        });
    }

    // Deduplicate distinct external coordinates across all module plans using
    // borrowed lookup keys so each unique coordinate gets its own synthetic
    // child `m{j}` in one Maven run (`REQ-9518`, `REQ-9759`).
    //
    // A coordinate's transitives resolve under the management of the module
    // that declares it, not of the reactor as a whole: sibling modules pin
    // the same artifact to different versions. Modules with equal management
    // share one set of children.
    let mut managements: Vec<Vec<&PomDependency>> = Vec::new();
    let mut management_ids: FxHashMap<Vec<&PomDependency>, usize> = FxHashMap::default();
    let mut management_of: Vec<usize> = Vec::with_capacity(plans.len());
    for plan in &plans {
        let managed = if plan.exact {
            Vec::new()
        } else {
            managed_dependencies_of(&reactor[plan.module_idx])
        };
        let id = if let Some(&existing) = management_ids.get(&managed) {
            existing
        } else {
            let next = managements.len();
            managements.push(managed.clone());
            management_ids.insert(managed, next);
            next
        };
        management_of.push(id);
    }
    let mut unique_deps: Vec<(&ExternalDependency, usize)> = Vec::new();
    let mut child_by_key: FxHashMap<BorrowedSyntheticKey<'_>, usize> = FxHashMap::default();
    let mut plan_child_indices: Vec<Vec<usize>> = Vec::with_capacity(plans.len());
    for (plan, &management) in plans.iter().zip(&management_of) {
        let mut indices = Vec::with_capacity(plan.external.len());
        for external in &plan.external {
            let dep = external.dependency;
            let key = BorrowedSyntheticKey {
                group: &dep.group,
                artifact: &dep.artifact,
                version: &dep.version,
                kind: &dep.kind,
                classifier: normalized_classifier(&dep.kind, dep.classifier.as_deref()),
                exclusions: &external.exclusions,
                management,
            };
            let child_idx = match child_by_key.get(&key) {
                Some(&existing) => existing,
                None => {
                    let next = unique_deps.len();
                    unique_deps.push((external, management));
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

    if !unique_deps.is_empty() {
        let fallback_dir = root.join(".vlie/fallback-reactor");
        // A recovery run must never read reports left by an earlier run.
        match std::fs::remove_dir_all(&fallback_dir) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        if std::fs::create_dir_all(&fallback_dir).is_ok() {
            let repos = collect_reactor_repositories(reactor);
            let wrote_children =
                unique_deps
                    .iter()
                    .enumerate()
                    .all(|(j, &(external, management))| {
                        let mut dependency = external.dependency.clone();
                        dependency.exclusions = external
                            .exclusions
                            .iter()
                            .map(|&(group, artifact)| (group.to_owned(), artifact.to_owned()))
                            .collect();
                        write_synthetic_child_pom(
                            &fallback_dir,
                            j,
                            &dependency,
                            &managements[management],
                        )
                    });
            if wrote_children && write_synthetic_root_pom(&fallback_dir, unique_deps.len(), &repos)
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
                            if let Some(text) = super::read_text(&path) {
                                let entries = dependency_list_detailed(&text);
                                let (external, _) = unique_deps[j];
                                if entries.iter().any(|e| e.matches(external.dependency)) {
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
    let repo_dir = if need_repo {
        Some(repository.ensure()?)
    } else {
        None
    };

    let mut recovered = Vec::with_capacity(plans.len());

    for (plan, child_indices) in plans.into_iter().zip(plan_child_indices) {
        let mod_id = module_id(root, &reactor[plan.module_idx].dir);
        let mut entries: Vec<(String, String)> = Vec::new();
        let mut entry_pos_by_path: FxHashMap<String, usize> = FxHashMap::default();
        let mut mod_unresolved: Vec<String> = Vec::new();
        let mut proven = true;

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
            let external = &plan.external[pos];
            let (dep, scope) = (external.dependency, external.scope);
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
            let candidate = expected_path_in_repo(dep, repo, source);
            let exists_on_disk = source.is_file(&candidate);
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
                proven = false;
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
                if (!has_archive || !exists_on_disk) && !mod_unresolved.contains(&coord) {
                    mod_unresolved.push(coord);
                }
            }
        }

        recovered.push(ModuleClasspath {
            entries: (!entries.is_empty() || (proven && mod_unresolved.is_empty()))
                .then_some(entries),
            unresolved: mod_unresolved,
            proven,
        });
    }

    Ok(recovered)
}
