// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maven classpath recovery (`dependency:list`, `dependency:tree`, and single-run
//! per-coordinate effective-POM synthetic reactor fallback).

use std::path::Path;
use std::process::Command;

use rustc_hash::{FxHashMap, FxHashSet};

use super::super::{SyncError, SyncOptions};
use super::effective::{ModuleClasspath, effective_pom_classpaths};
use super::pom::ReactorProject;
use super::toolchain::LocalRepository;
use super::tree::{dependency_list, tree_classpaths};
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
        let trees = if use_tree {
            tree_classpaths(root, reactor, &needs_recovery, repository, options)?
        } else {
            needs_recovery.iter().map(|_| None).collect()
        };
        // The transitive resolve covers every module with dependencies: it
        // downloads what the tree only names and classpaths the modules the
        // tree run missed. Reactor siblings stay module edges.
        let resolve: Vec<usize> = needs_recovery
            .iter()
            .copied()
            .filter(|&i| !reactor[i].dependencies.is_empty())
            .collect();
        let recovered = effective_pom_classpaths(root, reactor, &resolve, repository)?;
        let mut resolved: FxHashMap<usize, ModuleClasspath> =
            resolve.into_iter().zip(recovered).collect();
        for (&index, tree) in needs_recovery.iter().zip(trees) {
            if let Some(artifacts) = tree {
                // The repository is known from the resolve run's evaluation;
                // a tree naming no archive needs none.
                lists[index] = Some(
                    artifacts
                        .into_iter()
                        .map(|a| {
                            let path = a.path_in(repository.path()).to_string_lossy().into_owned();
                            (a.scope, path)
                        })
                        .collect(),
                );
            } else if let Some(result) = resolved.remove(&index) {
                lists[index] = result.entries;
                unresolved[index] = result.unresolved;
            }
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
