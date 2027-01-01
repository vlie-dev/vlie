// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maven classpath recovery: each module's report from the model run
//! (`dependency:tree`, `dependency:list`) and, for the modules it leaves
//! without a classpath, one per-coordinate synthetic reactor resolve run.

use std::path::Path;
use std::process::Command;

use rustc_hash::{FxHashMap, FxHashSet};

use super::effective::effective_pom_classpaths;
use super::pom::{PomDependency, ReactorProject};
use super::toolchain::LocalRepository;
use super::tree::{module_report, tree_dependencies};
use super::{DEPENDENCY_LIST, NO_BUILD_CACHE, VERIFICATION_SKIPS, best_effort, maven_run};
use vlie_sync_core::{SyncError, SyncOptions};

/// One classpath per reactor module, in reactor order; `None` for a module
/// whose classpath Maven didn't report.
pub(super) type Classpaths = Vec<Option<Vec<String>>>;

/// Recovered compile and test classpaths plus per-module unresolved dependency
/// coordinates (`REQ-8661`).
pub(super) struct RecoveredClasspaths {
    pub(super) compile: Classpaths,
    pub(super) test: Classpaths,
    pub(super) unresolved: Vec<Vec<String>>,
    /// Whether the original model run reached dependency reporting.
    pub(super) lifecycle_reached: Vec<bool>,
}

/// Recover each reactor module's compile and test classpaths from the model
/// run's reports and at most one more lifecycle-less run (`REQ-9518`,
/// `REQ-9796`).
pub(super) fn reactor_classpaths(
    mvn: &Path,
    root: &Path,
    reactor: &[ReactorProject],
    generate: bool,
    repository: &LocalRepository,
    options: &SyncOptions,
) -> Result<RecoveredClasspaths, SyncError> {
    let (mut lists, trees): (Vec<_>, Vec<_>) = reactor
        .iter()
        .map(|project| {
            let path = project.dir.join(DEPENDENCY_LIST);
            let report = std::fs::read_to_string(&path)
                .ok()
                .map(|text| module_report(&text));
            std::fs::remove_file(&path).ok();
            report.map_or((None, None), |r| (r.list, r.tree))
        })
        .unzip();
    let lifecycle_reached = lists
        .iter()
        .zip(&trees)
        .map(|(list, tree)| list.is_some() || tree.is_some())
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
        // A module with a tree resolves the archives it names, at its tree's
        // versions; the rest resolve what they declare. The one run covers
        // every such module and evaluates the local repository.
        let exact: FxHashMap<usize, Vec<PomDependency>> = needs_recovery
            .iter()
            .filter_map(|&i| Some((i, tree_dependencies(trees[i].as_ref()?))))
            .collect();
        let resolve: Vec<usize> = needs_recovery
            .iter()
            .copied()
            .filter(|i| exact.contains_key(i) || !reactor[*i].dependencies.is_empty())
            .collect();
        let recovered = effective_pom_classpaths(root, reactor, &resolve, &exact, repository)?;
        for (index, result) in resolve.into_iter().zip(recovered) {
            // A list Maven wrote is replaced only by a proven classpath.
            if (lists[index].is_none() || result.proven) && result.entries.is_some() {
                lists[index] = result.entries;
            }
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
        lifecycle_reached,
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
            reactor[i].dir.strip_prefix(root).map_or_else(
                |_| ".".into(),
                |p| {
                    let s = p.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/");
                    if s.is_empty() { ".".into() } else { s }
                },
            )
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
