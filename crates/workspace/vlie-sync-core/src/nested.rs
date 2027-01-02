// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Nested builds: a complete build inside the one being synced, synced with
//! its own tool and merged into the outer model (REQ-9762, ADR-0402).
//!
//! A directory holding a Gradle settings file is a Gradle build of its own,
//! as a Gradle plugin inside a Maven reactor is, and so is every
//! `includeBuild` target. A directory holding a `pom.xml` that no outer
//! module lives in is a Maven build the outer reactor doesn't list. Each is
//! built in memory by [`crate::driver::build_nested_model`] with the tool found here,
//! so its own nested builds are found the same way, and its modules replace
//! the outer ones it models as well, because the build that owns a directory
//! is the one that compiles it. Only the outermost sync writes a
//! `.vlie/project.json`, once, with every nested build merged.

mod merge;
mod ownership;
pub mod paths;
pub mod wire;

use std::path::{Path, PathBuf};

use merge::push_failure;
pub use merge::{merge_build, merge_build_from};
use paths::BuildRoot;
pub use paths::confine_to_root;
use wire::wire_nested_maven_to_outer_gradle;

use super::config::{FailedBuild, ProjectConfig};
use super::driver::SyncBackend;
use super::options::{SyncError, SyncOptions};
use vlie_project_model::wrapper::BuildSystem;
use vlie_sync_inputs::hashes::{BuildDiscoverySource, DiskBuildDiscoverySource};

/// A complete build inside another one, with the tool that builds it.
pub struct NestedBuild {
    /// Directory containing the nested build.
    pub dir: PathBuf,
    /// Tool that owns the nested build.
    pub tool: BuildSystem,
    /// Path by which the including build or directory scan found this
    /// target. Used to report an outside alias that cannot be mounted.
    discovered: PathBuf,
}

/// The tool of the complete build a directory holds, if it holds one: a
/// Gradle settings file makes a Gradle build, which wins over a `pom.xml`
/// beside it, as a Gradle plugin wrapped into a Maven reactor is.
fn build_kind(source: &dyn BuildDiscoverySource, dir: &Path) -> Option<BuildSystem> {
    if source.is_file(&dir.join("settings.gradle"))
        || source.is_file(&dir.join("settings.gradle.kts"))
    {
        Some(BuildSystem::Gradle)
    } else if source.is_file(&dir.join("pom.xml")) {
        Some(BuildSystem::Maven)
    } else {
        None
    }
}

/// The tool `model` was synced with.
fn tool_of(model: &ProjectConfig) -> BuildSystem {
    match model.build_system.as_deref() {
        Some("gradle") => BuildSystem::Gradle,
        Some("maven") => BuildSystem::Maven,
        Some("bazel") => BuildSystem::Bazel,
        _ => BuildSystem::Unknown,
    }
}

fn is_maven_reactor_root(source: &dyn BuildDiscoverySource, dir: &Path) -> bool {
    let Some(text) = source.read_text(&dir.join("pom.xml")) else {
        return false;
    };
    let Some(doc) = vlie_sync_inputs::hashes::references::parse_project_xml(&text) else {
        return false;
    };
    let project = doc.root_element();
    let child = |name: &str| project.children().find(|n| n.has_tag_name(name));
    let lists_modules = ["modules", "subprojects"].iter().any(|list| {
        child(list).is_some_and(|l| {
            l.children()
                .any(|n| n.has_tag_name("module") || n.has_tag_name("subproject"))
        })
    });
    lists_modules && child("parent").is_none()
}

/// The directories of the builds nested in `outer`, the model of the build
/// at `root`.
pub fn nested_build_roots(root: &Path, outer: &ProjectConfig) -> Vec<PathBuf> {
    nested_builds(root, outer)
        .into_iter()
        .map(|build| build.dir)
        .collect()
}

/// The builds nested in `outer`, the model of the build at `root`, each once.
pub fn nested_builds(root: &Path, outer: &ProjectConfig) -> Vec<NestedBuild> {
    nested_builds_from(&DiskBuildDiscoverySource, root, outer)
}

/// Discover nested builds using the supplied file and path observations.
pub fn nested_builds_from(
    source: &dyn BuildDiscoverySource,
    root: &Path,
    outer: &ProjectConfig,
) -> Vec<NestedBuild> {
    let canonical = source.resolved(root);
    let root = canonical.as_path();
    let build_root = BuildRoot::of_from(root, source);
    let outer_tool = tool_of(outer);
    if outer_tool == BuildSystem::Bazel {
        return Vec::new();
    }
    // Gradle takes an included directory for a Gradle build whatever it
    // holds, so one without a settings file is one too. A path may reach it
    // through `..`, and may reach the root itself that way.
    let included = outer
        .included_builds
        .iter()
        .map(|p| build_root.directory(p));
    let mut found: Vec<NestedBuild> = Vec::new();
    for discovered in included {
        let dir = source.resolved(&discovered);
        if dir != root
            && !dir.ends_with("buildSrc")
            && source.is_directory(&dir)
            && !found.iter().any(|build| build.dir == dir)
        {
            found.push(NestedBuild {
                dir,
                tool: BuildSystem::Gradle,
                discovered,
            });
        }
    }
    let module_paths: Vec<PathBuf> = outer
        .modules
        .iter()
        .filter_map(|m| m.path.as_deref())
        .map(|p| build_root.directory(p))
        .collect();
    let module_dirs: Vec<PathBuf> = module_paths.iter().map(|p| source.resolved(p)).collect();
    let mut candidates = module_paths;
    {
        let mut top: Vec<PathBuf> = source
            .entries(root)
            .into_iter()
            .filter(|p| source.is_directory(p))
            .filter(|p| {
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy())
                    .unwrap_or_default();
                !name.starts_with('.') && name != "buildSrc"
            })
            .collect();
        top.sort();
        candidates.extend(top);
    }
    let sibling_reactor = |dir: &Path| {
        outer_tool == BuildSystem::Maven
            && dir.parent() == Some(root)
            && !module_dirs.iter().any(|m| m.starts_with(dir))
            && is_maven_reactor_root(source, dir)
    };
    for discovered in candidates {
        let dir = source.resolved(&discovered);
        if dir == root || dir.ends_with("buildSrc") {
            continue;
        }
        let Some(tool) = build_kind(source, &dir) else {
            continue;
        };
        let wanted = if tool == outer_tool {
            sibling_reactor(&dir)
        } else {
            tool != BuildSystem::Maven || !built_by_gradle(source, &build_root, outer, &dir)
        };
        if wanted && !found.iter().any(|build| build.dir == dir) {
            found.push(NestedBuild {
                dir,
                tool,
                discovered,
            });
        }
    }
    found
}

/// Whether `outer` is a Gradle build that itself builds the project in
/// `dir`: one with a build script of its own or with sources. A project that
/// can be built with either tool has a `pom.xml` in every such directory,
/// which says nothing Gradle doesn't.
fn built_by_gradle(
    source: &dyn BuildDiscoverySource,
    root: &BuildRoot<'_>,
    outer: &ProjectConfig,
    dir: &Path,
) -> bool {
    tool_of(outer) == BuildSystem::Gradle
        && outer
            .modules
            .iter()
            .filter(|m| {
                m.path
                    .as_deref()
                    .is_some_and(|p| source.resolved(&root.directory(p)) == dir)
            })
            .any(|m| {
                !m.source_roots.is_empty()
                    || ["build.gradle", "build.gradle.kts"]
                        .iter()
                        .any(|script| source.is_file(&dir.join(script)))
            })
}

/// Sync each nested build under `root` and merge it into `outer`, in memory.
/// A nested build whose sync fails leaves the outer model as it was, and
/// says so. `options` are the ones the build at `root` syncs with, and
/// `flight` gains each nested build read, with the lock the sync holds on it.
///
/// # Errors
/// Returns [`SyncError`] if cancellation or a sync-ending failure occurs.
pub fn merge_nested_builds(
    root: &Path,
    outer: &mut ProjectConfig,
    options: &SyncOptions,
    flight: &mut super::InFlight<'_>,
    backend: &dyn SyncBackend,
) -> Result<(), SyncError> {
    let canonical = vlie_sync_inputs::build_inputs::resolved(root);
    let root = canonical.as_path();
    let outer_tool = tool_of(outer);
    for NestedBuild {
        dir,
        tool,
        discovered,
    } in nested_builds(root, outer)
    {
        options.check_cancelled()?;
        let rel = paths::build_mount_path(root, &dir);
        if outer_tool == BuildSystem::Maven
            && tool == BuildSystem::Gradle
            && super::ensure_workspace_trusted(
                &dir,
                options,
                super::selection::build_tool_display(tool, None),
            )
            .is_ok()
        {
            let unbuilt = referenced_unpackaged_modules(root, outer, &dir);
            if !unbuilt.is_empty() {
                backend.package_maven_modules(root, &unbuilt, &rel, options)?;
            }
        }
        match crate::driver::build_nested_model(&dir, tool, options, flight, backend) {
            Ok(Some(nested)) => {
                let merged = merge_build(root, outer, nested, &rel);
                for warning in &merged.warnings {
                    options.report_warn(warning);
                }
                if outer_tool == BuildSystem::Gradle && tool == BuildSystem::Maven {
                    let wired =
                        wire_nested_maven_to_outer_gradle(outer, &dir, &rel, &merged.modules);
                    for warning in wired {
                        options.report_warn(&warning);
                    }
                }
            }
            // The build includes one that includes it. The sync of that one
            // is under way and merges its model where it belongs.
            Ok(None) => {}
            Err(e) if e.ends_sync() => return Err(e),
            Err(e) => {
                let reported = if !dir.starts_with(root)
                    && discovered.starts_with(root)
                    && !discovered
                        .components()
                        .any(|component| component == std::path::Component::ParentDir)
                {
                    // Report an alias the build actually names even when
                    // its canonical target lies outside the workspace.
                    paths::build_mount_path(root, &discovered)
                } else {
                    rel
                };
                record_nested_failure(outer, root, &reported, &e, options);
            }
        }
    }
    Ok(())
}

/// Report a nested build that wrote no usable model and mark any outer
/// compilation whose files fall under that build incomplete.
pub fn record_nested_failure(
    outer: &mut ProjectConfig,
    root: &Path,
    rel: &str,
    error: &SyncError,
    options: &SyncOptions,
) {
    let mut detail = error.to_string();
    if error.is_untrusted() {
        detail = format!("{detail}; {}", super::trust_grant_remedy(&root.join(rel)));
    }
    options.report_warn(&format!(
        "Warning: the nested build in {rel} didn't sync, so it keeps the outer model: {detail}"
    ));
    mark_failed_nested_incomplete(outer, root, rel);
    push_failure(
        &mut outer.failed_builds,
        FailedBuild {
            downloads: match error {
                SyncError::Download(failures) => failures.clone(),
                _ => Vec::new(),
            },
            path: rel.to_owned(),
            error: detail
                .lines()
                .take(super::tool::ERROR_LINES)
                .collect::<Vec<_>>()
                .join("\n"),
            unresolved_only: false,
        },
    );
}

/// Mark every outer compilation whose module directory or source root lies
/// inside the failed nested build at `rel` as `classpath_incomplete`, so files
/// that fell back to the outer model do not report missing-model errors.
fn mark_failed_nested_incomplete(outer: &mut ProjectConfig, root: &Path, rel: &str) {
    let root = BuildRoot::of(root);
    let under = |path: &str| ProjectConfig::path_is_within(&root.relative(path), rel);
    for module in &mut outer.modules {
        let module_under = module.path.as_deref().is_some_and(under);
        for compilation in &mut module.compilations {
            if module_under || compilation.source_roots.iter().any(|r| under(r)) {
                compilation.classpath_incomplete = true;
            }
        }
    }
}

fn gradle_scripts(source: &dyn BuildDiscoverySource, nested_dir: &Path) -> String {
    let mut text = String::new();
    source.walk(
        nested_dir,
        &|dir| !skipped_script_dir(&dir.file_name().unwrap_or_default().to_string_lossy()),
        &mut |path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if source.is_regular_file_no_follow(path)
                && (name.ends_with(".gradle") || name.ends_with(".gradle.kts"))
                && let Some(bytes) = source.read_bytes(path)
                && let Ok(script) = String::from_utf8(bytes)
            {
                text.push_str(&script);
                text.push('\n');
            }
        },
    );
    text
}

fn skipped_script_dir(name: &str) -> bool {
    name.starts_with('.')
        || matches!(
            name,
            "build" | "target" | "node_modules" | "bower_components"
        )
}

pub fn referenced_unpackaged_modules(
    root: &Path,
    outer: &ProjectConfig,
    nested_dir: &Path,
) -> Vec<String> {
    referenced_unpackaged_modules_from(&DiskBuildDiscoverySource, root, outer, nested_dir)
}

/// Find referenced Maven artifacts using the supplied script and archive observations.
pub fn referenced_unpackaged_modules_from(
    source: &dyn BuildDiscoverySource,
    root: &Path,
    outer: &ProjectConfig,
    nested_dir: &Path,
) -> Vec<String> {
    let scripts = gradle_scripts(source, nested_dir);
    if scripts.is_empty() {
        return Vec::new();
    }
    let scripts_slash = scripts.replace('\\', "/");
    let root_resolved = source.resolved(root);
    let nested_resolved = source.resolved(nested_dir);
    let depth = nested_resolved
        .strip_prefix(&root_resolved)
        .map_or(0, |rel| rel.components().count());
    let up = "../".repeat(depth);
    let mut unpackaged = Vec::new();
    for module in &outer.modules {
        let Some(mod_path) = module
            .path
            .as_deref()
            .filter(|p| !p.is_empty() && *p != ".")
        else {
            continue;
        };
        let build_dir = module
            .compilations
            .iter()
            .find(|c| c.name == "main")
            .and_then(|c| c.java_output.as_deref())
            .and_then(|out| Path::new(out).parent().map(Path::to_path_buf))
            .unwrap_or_else(|| root_resolved.join(mod_path).join("target"));
        let build_dir = source.resolved(&root_resolved.join(&build_dir));
        let Ok(build_rel) = build_dir.strip_prefix(&root_resolved) else {
            continue;
        };
        let build_rel = build_rel.to_string_lossy().replace('\\', "/");
        let relative = format!("{up}{build_rel}/");
        let absolute = format!("{}/", build_dir.to_string_lossy().replace('\\', "/"));
        if !scripts_slash.contains(&relative) && !scripts_slash.contains(&absolute) {
            continue;
        }
        let packaged = source.entries(&build_dir).into_iter().any(|path| {
            source.is_file(&path)
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|n| {
                        n.ends_with(".jar")
                            && !n.ends_with("-sources.jar")
                            && !n.ends_with("-javadoc.jar")
                    })
        });
        if !packaged {
            unpackaged.push(mod_path.to_string());
        }
    }
    unpackaged
}
