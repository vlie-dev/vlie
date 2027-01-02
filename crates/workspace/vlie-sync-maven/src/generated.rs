// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build-declared and discovered Maven generated source roots.

use std::path::{Path, PathBuf};

use rustc_hash::FxHashSet;

use super::ant::{recover_copies, xml_child_text};
use super::compiler::{
    execution_goals, execution_is_bound, normalize_pom_path, source_root_config_impl,
};
use super::pom::ReactorProject;
use vlie_sync_core::config::{CompilationConfig, ModuleConfig, SourceFilter, SourceRootConfig};
use vlie_sync_inputs::hashes::BuildDiscoverySource;

/// A directory declared by a lifecycle generator, including outputs that
/// have not appeared on disk.
#[derive(Debug, PartialEq, Eq)]
pub struct GeneratedDirectory {
    pub path: PathBuf,
    pub kind: &'static str,
    pub expected: bool,
}

struct ExecutionConfiguration<'a, 'input> {
    execution: Option<roxmltree::Node<'a, 'input>>,
    plugin: Option<roxmltree::Node<'a, 'input>>,
}

impl<'a, 'input> ExecutionConfiguration<'a, 'input> {
    fn text(&self, name: &str) -> Option<String> {
        [self.execution, self.plugin]
            .into_iter()
            .flatten()
            .find_map(|config| xml_child_text(config, name).filter(|text| !text.is_empty()))
    }

    fn list(&self, name: &str) -> Option<roxmltree::Node<'a, 'input>> {
        [self.execution, self.plugin]
            .into_iter()
            .flatten()
            .find_map(|config| config.children().find(|node| node.has_tag_name(name)))
    }
}

/// Source output directories of lifecycle generators known to Maven sync.
/// Execution configuration takes precedence over plugin configuration.
pub fn lifecycle_generated_dirs(
    build: roxmltree::Node,
    module_dir: &Path,
    build_dir: &Path,
    source: &dyn BuildDiscoverySource,
) -> Vec<GeneratedDirectory> {
    let mut roots: Vec<GeneratedDirectory> = Vec::new();
    for plugin in build
        .children()
        .filter(|n| n.has_tag_name("plugins"))
        .flat_map(|n| n.children())
        .filter(|n| n.has_tag_name("plugin"))
    {
        let artifact = xml_child_text(plugin, "artifactId").unwrap_or_default();
        let plugin_config = plugin.children().find(|n| n.has_tag_name("configuration"));
        for execution in plugin
            .children()
            .filter(|n| n.has_tag_name("executions"))
            .flat_map(|n| n.children())
            .filter(|n| n.has_tag_name("execution"))
        {
            let config = execution
                .children()
                .find(|n| n.has_tag_name("configuration"));
            let configured = ExecutionConfiguration {
                execution: config,
                plugin: plugin_config,
            };
            let active =
                execution_is_bound(execution) && configured.text("skip").as_deref() != Some("true");
            for goal in execution_goals(execution) {
                for mut output in
                    generator_outputs(&artifact, goal, module_dir, build_dir, &configured, source)
                {
                    output.expected &= active;
                    if let Some(existing) = roots
                        .iter_mut()
                        .find(|root| root.path == output.path && root.kind == output.kind)
                    {
                        existing.expected |= output.expected;
                    } else {
                        roots.push(output);
                    }
                }
            }
        }
    }
    roots
}

fn generator_outputs(
    artifact: &str,
    goal: &str,
    module_dir: &Path,
    build_dir: &Path,
    configured: &ExecutionConfiguration<'_, '_>,
    source: &dyn BuildDiscoverySource,
) -> Vec<GeneratedDirectory> {
    let output_path = |parameter: &str, default: &str| {
        configured
            .text(parameter)
            .map_or_else(|| build_dir.join(default), |raw| module_dir.join(raw))
    };
    let output = |path: PathBuf, kind: &'static str, expected| GeneratedDirectory {
        path: normalize_pom_path(&path.to_string_lossy()),
        kind,
        expected,
    };
    match (artifact, goal) {
        ("gmavenplus-plugin", "generateStubs" | "addStubSources") => vec![output(
            output_path(
                "stubsOutputDirectory",
                "generated-sources/groovy-stubs/main",
            ),
            "source",
            goal == "generateStubs" && groovy_inputs(module_dir, configured, false, source),
        )],
        ("gmavenplus-plugin", "generateTestStubs" | "addTestStubSources") => vec![output(
            output_path(
                "testStubsOutputDirectory",
                "generated-sources/groovy-stubs/test",
            ),
            "test",
            goal == "generateTestStubs"
                && configured.text("skipTests").as_deref() != Some("true")
                && groovy_inputs(module_dir, configured, true, source),
        )],
        ("kotlin-maven-plugin", "kapt" | "test-kapt") => {
            // Both source sets live under generated-sources, including the
            // test outputs of AnnotationProcessingManager.
            let (source_set, kind) = if goal == "test-kapt" {
                ("test", "test")
            } else {
                ("compile", "source")
            };
            ["kapt", "kaptKotlin"]
                .into_iter()
                .map(|directory| {
                    let path = build_dir
                        .join("generated-sources")
                        .join(directory)
                        .join(source_set);
                    output(path, kind, true)
                })
                .collect()
        }
        (
            "protobuf-maven-plugin",
            "compile" | "test-compile" | "compile-custom" | "test-compile-custom",
        ) => {
            let (parent, kind, input_parameter, default_input) = if goal.starts_with("test-") {
                (
                    "generated-test-sources/protobuf",
                    "test",
                    "protoTestSourceRoot",
                    "src/test/proto",
                )
            } else {
                (
                    "generated-sources/protobuf",
                    "source",
                    "protoSourceRoot",
                    "src/main/proto",
                )
            };
            let configured_input = configured.text(input_parameter);
            let input = module_dir.join(configured_input.as_deref().unwrap_or(default_input));
            let expected = has_input(&input, "proto", &SourceFilter::default(), source);
            let path = if goal.ends_with("-custom") {
                // The custom goal's default output depends on its required
                // pluginId. Without it only an explicit directory is known.
                configured
                    .text("outputDirectory")
                    .map(|raw| module_dir.join(raw))
                    .or_else(|| {
                        configured
                            .text("pluginId")
                            .map(|id| output_path("outputBaseDirectory", parent).join(id))
                    })
            } else {
                Some(output_path("outputDirectory", &format!("{parent}/java")))
            };
            path.into_iter()
                .map(|path| output(path, kind, expected))
                .collect()
        }
        _ => Vec::new(),
    }
}

/// GMavenPlus accepts Maven FileSets for Groovy inputs, with conventional
/// source directories when no file sets are configured.
fn groovy_inputs(
    module: &Path,
    config: &ExecutionConfiguration<'_, '_>,
    test: bool,
    source: &dyn BuildDiscoverySource,
) -> bool {
    let (parameter, default) = if test {
        ("testSources", "src/test/groovy")
    } else {
        ("sources", "src/main/groovy")
    };
    if let Some(list) = config.list(parameter) {
        return list
            .children()
            .filter(|node| node.is_element())
            .any(|files| {
                let Some(directory) = xml_child_text(files, "directory") else {
                    return false;
                };
                let patterns = |name| {
                    files
                        .children()
                        .filter(|node| node.has_tag_name(name))
                        .flat_map(|node| node.children().filter(|child| child.is_element()))
                        .filter_map(|node| node.text().map(str::trim).map(str::to_owned))
                        .collect()
                };
                let filter = SourceFilter {
                    includes: patterns("includes"),
                    excludes: patterns("excludes"),
                };
                has_input(&module.join(directory), "groovy", &filter, source)
            });
    }
    has_input(
        &module.join(default),
        "groovy",
        &SourceFilter::default(),
        source,
    )
}

fn has_input(
    dir: &Path,
    extension: &str,
    filter: &SourceFilter,
    source: &dyn BuildDiscoverySource,
) -> bool {
    any_file(dir, source, |path| {
        path.extension().is_some_and(|ext| ext == extension)
            && path
                .strip_prefix(dir)
                .is_ok_and(|relative| filter.admits(relative))
    })
}

/// Walk the input tree without following nested directory links. Stop
/// descending once an admitted file has been observed.
fn any_file(
    dir: &Path,
    source: &dyn BuildDiscoverySource,
    accepts: impl Fn(&Path) -> bool,
) -> bool {
    if !source.is_directory(dir) {
        return false;
    }
    let found = std::cell::Cell::new(false);
    source.walk(dir, &|_| !found.get(), &mut |path| {
        if !found.get() && accepts(path) && source.is_file(path) {
            found.set(true);
        }
    });
    found.get()
}

/// Whether a generator with an unconfirmed lifecycle has an absent output
/// directory feeding this compilation. Empty output directories are valid.
pub fn missing_generated_sources<'a>(
    directories: impl IntoIterator<Item = &'a GeneratedDirectory>,
    roots: impl IntoIterator<Item = &'a SourceRootConfig>,
    kind: &str,
    source: &dyn BuildDiscoverySource,
) -> bool {
    directories
        .into_iter()
        .any(|output| output.expected && output.kind == kind && !source.is_directory(&output.path))
        || roots
            .into_iter()
            .any(|root| root.generated && !source.is_directory(Path::new(&root.path)))
}

/// Check the actual Java inputs of a compilation before expecting an
/// annotation processor's output, respecting its source filters.
fn has_java_inputs(
    roots: &[SourceRootConfig],
    compilation: &CompilationConfig,
    source: &dyn BuildDiscoverySource,
) -> bool {
    roots
        .iter()
        .filter(|root| compilation.source_roots.contains(&root.path))
        .any(|root| {
            has_input(
                Path::new(&root.path),
                "java",
                &compilation.filter_for(root),
                source,
            )
        })
}

/// Source roots with ownership boundaries for the default and extra
/// compiler executions. Copy recovery takes place before availability checks.
pub struct ModuleSourceRoots {
    pub roots: Vec<SourceRootConfig>,
    pub default_roots: FxHashSet<String>,
    pub extra_roots: Vec<Vec<String>>,
}

pub fn module_source_roots(
    root: &Path,
    project_info: &ReactorProject,
    source: &dyn BuildDiscoverySource,
) -> ModuleSourceRoots {
    let mut source_roots = project_info.roots.clone();
    recover_copies(root, &project_info.source_copies, &mut source_roots, source);
    let declared_generated_dirs = project_info
        .custom_generated_dirs
        .iter()
        .map(|(path, kind)| (path, *kind))
        .chain(
            project_info
                .lifecycle_generated_dirs
                .iter()
                .map(|output| (&output.path, output.kind)),
        );
    for (dir, kind) in declared_generated_dirs.clone() {
        let path = dir.to_string_lossy().into_owned();
        if source.is_directory(dir)
            && !source_roots.iter().any(|r| r.path == path)
            && dir_has_source(dir, source)
        {
            source_roots.push(source_root_config_impl(&path, kind, true));
        }
    }
    // Each declared root reserves its boundary, including roots that are
    // empty or belong only to an extra compiler execution.
    let known: Vec<&Path> = source_roots
        .iter()
        .map(|r| Path::new(&r.path))
        .chain(declared_generated_dirs.map(|(dir, _)| dir.as_path()))
        .chain(
            project_info
                .extra_executions
                .iter()
                .flat_map(|extra| extra.source_roots.iter().map(Path::new)),
        )
        .collect();
    let discovered = generated_roots(&project_info.build_dir, &known, source);
    source_roots.extend(discovered);
    let default_roots: FxHashSet<String> = source_roots.iter().map(|r| r.path.clone()).collect();
    let extra_roots: Vec<Vec<String>> = project_info
        .extra_executions
        .iter()
        .map(|extra| {
            let kind = if extra.is_test { "test" } else { "source" };
            let mut paths = extra.source_roots.clone();
            // A distinct processor output belongs to the execution that writes it.
            let slot = usize::from(extra.is_test);
            let output = extra.processor_output.to_string_lossy();
            if extra.processor_output != project_info.processor_outputs[slot]
                && source_roots.iter().any(|root| root.path == output)
                && !paths.iter().any(|path| path == output.as_ref())
            {
                paths.push(output.into_owned());
            }
            for root_path in &paths {
                if !source_roots.iter().any(|r| r.path == *root_path) {
                    let generated = source
                        .resolved(Path::new(root_path))
                        .starts_with(&project_info.build_dir);
                    source_roots.push(source_root_config_impl(root_path, kind, generated));
                }
            }
            paths
        })
        .collect();

    ModuleSourceRoots {
        roots: source_roots,
        default_roots,
        extra_roots,
    }
}

/// The lifecycle outputs that an unverified generation phase must supply
/// to the compilation.
pub(super) struct UnverifiedLifecycle {
    /// Main or test source kind.
    pub kind: &'static str,
    /// Whether this compilation owns the shared lifecycle outputs.
    pub shared_outputs: bool,
}

/// Use only the roots owned by this compilation, after copy recovery and
/// extra execution placement. Shared lifecycle outputs belong to the default
/// compilation or to its replacement when no default survives.
pub(super) fn generated_sources_incomplete(
    project: &ReactorProject,
    module: &ModuleConfig,
    compilation: &CompilationConfig,
    lifecycle: Option<UnverifiedLifecycle>,
    unverified_processor_output: Option<&Path>,
    source: &dyn BuildDiscoverySource,
) -> bool {
    let owns = |path: &str| compilation.source_roots.iter().any(|root| root == path);
    let lifecycle_missing = lifecycle.is_some_and(|lifecycle| {
        missing_generated_sources(
            project.lifecycle_generated_dirs.iter().filter(|output| {
                let path = output.path.to_string_lossy();
                owns(&path)
                    || (lifecycle.shared_outputs
                        && !project.extra_executions.iter().any(|extra| {
                            extra.source_roots.iter().any(|root| root == path.as_ref())
                        }))
            }),
            module.source_roots.iter().filter(|root| owns(&root.path)),
            lifecycle.kind,
            source,
        )
    });
    lifecycle_missing
        || unverified_processor_output.is_some_and(|output| {
            !source.is_directory(output)
                && has_java_inputs(&module.source_roots, compilation, source)
        })
}

fn is_source_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext == "java" || ext == "kt")
}

fn dir_has_source(dir: &Path, source: &dyn BuildDiscoverySource) -> bool {
    any_file(dir, source, is_source_file)
}

pub fn generated_roots(
    build_dir: &Path,
    known: &[&Path],
    source: &dyn BuildDiscoverySource,
) -> Vec<SourceRootConfig> {
    let build_dir = source.resolved(build_dir);
    // Compare canonical paths, including aliases in the generated tree.
    // Declared roots reserve their boundaries before a generator writes files.
    let known: Vec<PathBuf> = known.iter().map(|path| source.resolved(path)).collect();
    let mut roots = Vec::new();
    let mut visited = FxHashSet::default();
    for (parent, kind) in [
        ("generated-sources", "source"),
        ("generated-test-sources", "test"),
    ] {
        let mut pending = vec![build_dir.join(parent)];
        while let Some(container) = pending.pop() {
            if !visited.insert(source.resolved(&container)) {
                continue;
            }
            let mut dirs: Vec<PathBuf> = source
                .entries(&container)
                .into_iter()
                .filter(|path| source.is_directory(path))
                .map(|path| source.resolved(&path))
                .collect();
            dirs.sort();
            dirs.dedup();
            for dir in dirs {
                if known.iter().any(|root| dir.starts_with(root)) {
                    continue;
                }
                if visited.contains(&dir) {
                    continue;
                }
                if known.iter().any(|root| root.starts_with(&dir)) {
                    // A declared root below this directory owns its compilation.
                    // Discover only the remaining branches of the output tree.
                    if source
                        .entries(&dir)
                        .iter()
                        .any(|path| is_source_file(path) && source.is_file(path))
                    {
                        let mut root = source_root_config_impl(&dir.to_string_lossy(), kind, true);
                        root.excludes.push("*/*/**".into());
                        roots.push(root);
                    }
                    pending.push(dir);
                } else if dir_has_source(&dir, source) {
                    visited.insert(dir.clone());
                    roots.push(source_root_config_impl(&dir.to_string_lossy(), kind, true));
                }
            }
        }
    }
    roots
}
