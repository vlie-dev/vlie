// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maven compiler plugin and source root configuration parsing.

use std::path::{Path, PathBuf};

use super::ant::{interpolate, managed_version};
use super::toolchain::{JarArtifact, LocalRepository};
use vlie_sync_core::config::SourceRootConfig;

/// The Java language level a Maven module compiles at: `release` when it
/// compiles with `--release`, which also picks the platform classes, and
/// `source` when it names only `-source`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JavaLevel {
    pub release: Option<u8>,
    pub source: Option<u8>,
    pub args: Vec<String>,
    pub options: Vec<String>,
    pub processor_path: Vec<JarArtifact>,
    pub preview: bool,
}

impl JavaLevel {
    /// The javac arguments in the order `plexus-compiler-javac` builds them.
    pub fn javac_args(&self, repository: &LocalRepository) -> Vec<String> {
        let mut args = self.options.clone();
        if !self.processor_path.is_empty() {
            let repo = repository.path();
            let paths: Vec<PathBuf> = self
                .processor_path
                .iter()
                .map(|jar| jar.path_in(repo))
                .collect();
            let joined = std::env::join_paths(&paths)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| {
                    paths
                        .iter()
                        .map(|p| p.to_string_lossy())
                        .collect::<Vec<_>>()
                        .join(":")
                });
            args.extend(["-processorpath".to_string(), joined]);
        }
        args.extend(self.args.iter().cloned());
        args
    }
}

pub fn java_level_number(text: &str) -> Option<u8> {
    let text = text.trim();
    text.strip_prefix("1.").unwrap_or(text).parse().ok()
}

/// `raw` with its `.` and `..` segments resolved lexically, as Maven reads a
/// POM's paths, so a source directory a module takes from a sibling
/// (`${project.basedir}/../common/src/main/java`) has one path. A `..` with
/// nothing left to climb stays.
pub fn normalize_pom_path(raw: &str) -> PathBuf {
    let stripped = vlie_project_model::trust::strip_verbatim_prefix(Path::new(raw));
    let mut out = PathBuf::new();
    for comp in Path::new(&stripped.to_string_lossy().replace('\\', "/")).components() {
        match comp {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => match out.components().next_back() {
                Some(std::path::Component::Normal(_)) => {
                    out.pop();
                }
                Some(std::path::Component::RootDir | std::path::Component::Prefix(_)) => {}
                Some(std::path::Component::ParentDir | std::path::Component::CurDir) | None => {
                    out.push(comp);
                }
            },
            other => out.push(other),
        }
    }
    out
}

fn source_root_config(path: &str, kind: &str) -> SourceRootConfig {
    source_root_config_impl(path, kind, false)
}

pub fn source_root_config_impl(path: &str, kind: &str, generated: bool) -> SourceRootConfig {
    SourceRootConfig {
        path: normalize_pom_path(path).to_string_lossy().into_owned(),
        kind: kind.to_string(),
        language: Some("java".to_string()),
        generated,
        package_prefix: None,
        excludes: Vec::new(),
    }
}

/// One effective `<project>`'s main source roots, test source roots, and
/// resolved `maven-compiler-plugin` Java level and compiler arguments.
pub fn parse_project_model(
    project: roxmltree::Node,
    module_root: &Path,
) -> Option<(Vec<SourceRootConfig>, Vec<SourceRootConfig>, JavaLevel)> {
    let child_text = |parent: roxmltree::Node, name: &str| -> Option<String> {
        parent
            .children()
            .find(|n| n.has_tag_name(name))
            .and_then(|n| n.text())
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
    };
    let build = project.children().find(|n| n.has_tag_name("build"))?;

    let mut main_roots: Vec<SourceRootConfig> = Vec::new();
    let mut test_roots: Vec<SourceRootConfig> = Vec::new();
    let build_dir = child_text(build, "directory").map_or_else(
        || module_root.join("target"),
        |path| normalize_pom_path(&path),
    );
    if let Some(path) = child_text(build, "sourceDirectory") {
        main_roots.push(source_root_config(&path, "source"));
    }
    if let Some(path) = child_text(build, "testSourceDirectory") {
        test_roots.push(source_root_config(&path, "test"));
    }

    let level_of = |node: roxmltree::Node, release: &str, source: &str| JavaLevel {
        release: child_text(node, release).and_then(|v| java_level_number(&v)),
        source: child_text(node, source).and_then(|v| java_level_number(&v)),
        args: read_compiler_args(node, "compilerArgs", "compilerArgument"),
        preview: child_text(node, "enablePreview").is_some_and(|v| v.trim() == "true")
            || node
                .descendants()
                .filter(|n| n.has_tag_name("compilerArgs") || n.has_tag_name("compilerArgument"))
                .flat_map(|n| n.descendants())
                .filter_map(|n| n.text())
                .any(|t| t.trim() == "--enable-preview"),
        options: Vec::new(),
        processor_path: Vec::new(),
    };
    let mut java_level = project
        .children()
        .find(|n| n.has_tag_name("properties"))
        .map(|p| level_of(p, "maven.compiler.release", "maven.compiler.source"))
        .unwrap_or_default();

    let plugins = build
        .children()
        .find(|n| n.has_tag_name("plugins"))
        .into_iter()
        .flat_map(|p| p.children())
        .filter(|n| n.has_tag_name("plugin"));
    let mut compiler_configuration = None;
    for plugin in plugins {
        if child_text(plugin, "artifactId").as_deref() == Some("maven-compiler-plugin")
            && let Some(configuration) = plugin.children().find(|n| n.has_tag_name("configuration"))
        {
            compiler_configuration = Some(configuration);
            let configured = level_of(configuration, "release", "source");
            let release = if has_empty_child(configuration, "release") {
                None
            } else {
                configured.release.or(java_level.release)
            };
            java_level = JavaLevel {
                release,
                source: configured.source.or(java_level.source),
                preview: configured.preview || java_level.preview,
                args: configured.args,
                options: Vec::new(),
                processor_path: Vec::new(),
            };
        }
        if child_text(plugin, "artifactId").as_deref() != Some("build-helper-maven-plugin") {
            continue;
        }
        let Some(executions) = plugin.children().find(|n| n.has_tag_name("executions")) else {
            continue;
        };
        for execution in executions
            .children()
            .filter(|n| n.has_tag_name("execution"))
            .filter(|execution| execution_is_bound(*execution))
        {
            let goals: Vec<_> = execution_goals(execution).collect();
            let Some(configuration) = execution
                .children()
                .find(|n| n.has_tag_name("configuration"))
            else {
                continue;
            };
            let Some(sources) = configuration.children().find(|n| n.has_tag_name("sources")) else {
                continue;
            };
            for source in sources.children().filter(|n| n.has_tag_name("source")) {
                let Some(path) = source.text().map(str::trim).filter(|t| !t.is_empty()) else {
                    continue;
                };
                let path = if Path::new(path).is_absolute() {
                    path.to_string()
                } else {
                    module_root.join(path).to_string_lossy().into_owned()
                };
                // A generator writes below the build directory. Any other
                // added directory holds sources someone wrote, such as
                // `src/main/kotlin`.
                let generated = normalize_pom_path(&path).starts_with(&build_dir);
                if goals.contains(&"add-source") {
                    main_roots.push(source_root_config_impl(&path, "source", generated));
                }
                if goals.contains(&"add-test-source") {
                    test_roots.push(source_root_config_impl(&path, "test", generated));
                }
            }
        }
    }

    let compiler = build
        .children()
        .filter(|n| n.has_tag_name("plugins"))
        .flat_map(|p| p.children())
        .filter(|n| n.has_tag_name("plugin"))
        .find(|p| child_text(*p, "artifactId").as_deref() == Some("maven-compiler-plugin"));
    if let Some(plugin) = compiler {
        for (list, execution, target) in [
            ("excludes", "default-compile", &mut main_roots),
            ("testExcludes", "default-testCompile", &mut test_roots),
        ] {
            let configurations = plugin
                .children()
                .filter(|n| n.has_tag_name("configuration"))
                .chain(
                    plugin
                        .children()
                        .filter(|n| n.has_tag_name("executions"))
                        .flat_map(|e| e.children())
                        .filter(|e| {
                            e.has_tag_name("execution")
                                && execution_is_bound(*e)
                                && child_text(*e, "id").as_deref().map(str::trim) == Some(execution)
                        })
                        .flat_map(|e| e.children())
                        .filter(|n| n.has_tag_name("configuration")),
                );
            let excludes: Vec<String> = configurations
                .flat_map(|c| c.children())
                .filter(|n| n.has_tag_name(list))
                .flat_map(|n| n.children())
                .filter_map(|n| n.text())
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_string)
                .collect();
            for root in target.iter_mut() {
                for exclude in &excludes {
                    if !root.excludes.contains(exclude) {
                        root.excludes.push(exclude.clone());
                    }
                }
            }
        }
    }

    let kotlin = build
        .children()
        .filter(|n| n.has_tag_name("plugins"))
        .flat_map(|p| p.children())
        .filter(|n| n.has_tag_name("plugin"))
        .find(|p| child_text(*p, "artifactId").as_deref() == Some("kotlin-maven-plugin"));
    if let Some(plugin) = kotlin {
        let mut named = [Vec::new(), Vec::new()];
        let mut seen = [false, false];
        let mut uses_defaults = [false, false];
        for execution in plugin
            .children()
            .filter(|n| n.has_tag_name("executions"))
            .flat_map(|e| e.children())
            .filter(|n| n.has_tag_name("execution"))
            .filter(|execution| execution_is_bound(*execution))
        {
            let (is_main, is_test) = kotlin_execution_roles(execution);
            if !is_main && !is_test {
                continue;
            }
            let dirs: Vec<String> = execution
                .descendants()
                .filter(|n| n.has_tag_name("sourceDirs"))
                .flat_map(|n| n.children())
                .filter_map(|n| n.text())
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_string)
                .collect();
            for (slot, active) in [(0, is_main), (1, is_test)] {
                if !active {
                    continue;
                }
                seen[slot] = true;
                if dirs.is_empty() {
                    uses_defaults[slot] = true;
                } else {
                    named[slot].extend(dirs.iter().cloned());
                }
            }
        }
        for (index, (default, kind)) in [("src/main/kotlin", "source"), ("src/test/kotlin", "test")]
            .into_iter()
            .enumerate()
        {
            let target = if index == 0 {
                &mut main_roots
            } else {
                &mut test_roots
            };
            let mut dirs = Vec::new();
            if !seen[index] || uses_defaults[index] {
                dirs.extend(target.iter().map(|r| r.path.clone()));
                dirs.push(default.to_string());
            }
            dirs.extend(std::mem::take(&mut named[index]));
            for dir in dirs {
                let path = if Path::new(&dir).is_absolute() {
                    PathBuf::from(dir)
                } else {
                    module_root.join(dir)
                };
                let normalized = normalize_pom_path(&path.to_string_lossy());
                let generated = normalized.starts_with(&build_dir);
                let path = normalized.to_string_lossy().into_owned();
                let known = target
                    .iter()
                    .any(|r| r.path == path && r.language.as_deref() == Some("kotlin"));
                if Path::new(&path).is_dir() && !known {
                    target.push(SourceRootConfig {
                        language: Some("kotlin".to_string()),
                        ..source_root_config_impl(&path, kind, generated)
                    });
                }
            }
        }
    }

    let goals = bound_goals(build);
    if !goals.iter().any(|g| g == "compile") {
        main_roots.clear();
    }
    if !goals
        .iter()
        .any(|g| g == "testCompile" || g == "test-compile")
    {
        test_roots.clear();
    }

    let default_compile_config = compiler.and_then(|plugin| {
        plugin
            .children()
            .filter(|n| n.has_tag_name("executions"))
            .flat_map(|e| e.children())
            .find(|e| {
                e.has_tag_name("execution")
                    && execution_is_bound(*e)
                    && child_text(*e, "id").as_deref().map(str::trim) == Some("default-compile")
            })
            .and_then(|e| e.children().find(|n| n.has_tag_name("configuration")))
    });
    if let Some(exec_config) = default_compile_config {
        let exec_level = level_of(exec_config, "release", "source");
        if has_empty_child(exec_config, "release") {
            java_level.release = None;
        } else if exec_level.release.is_some() {
            java_level.release = exec_level.release;
        }
        if exec_level.source.is_some() {
            java_level.source = exec_level.source;
        }
        java_level.preview |= exec_level.preview;
        if !exec_level.args.is_empty() {
            java_level.args = exec_level.args;
        }
    }
    (
        java_level.args,
        java_level.options,
        java_level.processor_path,
    ) = compiler_plugin_args(
        std::mem::take(&mut java_level.args),
        compiler_configuration,
        default_compile_config,
        Some(project),
        java_level.release.is_some(),
        false,
    );
    Some((main_roots, test_roots, java_level))
}

pub fn read_compiler_args(node: roxmltree::Node, list_tag: &str, single_tag: &str) -> Vec<String> {
    node.children()
        .filter(|n| n.has_tag_name(list_tag))
        .flat_map(|n| n.children())
        .filter(|n| n.is_element())
        .filter_map(|n| n.text())
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .chain(
            node.children()
                .filter(|n| n.has_tag_name(single_tag))
                .filter_map(|n| n.text())
                .flat_map(|t| t.split_whitespace())
                .map(str::to_string),
        )
        .collect()
}

pub fn has_empty_child(node: roxmltree::Node, name: &str) -> bool {
    node.children()
        .find(|n| n.has_tag_name(name))
        .is_some_and(|n| n.text().is_none_or(|t| t.trim().is_empty()))
}

pub fn compiler_plugin_args(
    mut args: Vec<String>,
    configuration: Option<roxmltree::Node>,
    execution_configuration: Option<roxmltree::Node>,
    project: Option<roxmltree::Node>,
    release: bool,
    is_test: bool,
) -> (Vec<String>, Vec<String>, Vec<JarArtifact>) {
    let mut options = Vec::new();
    let properties = project.and_then(|p| p.children().find(|n| n.has_tag_name("properties")));
    let text = |node: Option<roxmltree::Node>, name: &str| {
        node?
            .children()
            .find(|n| n.has_tag_name(name))
            .and_then(|n| n.text())
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
    };
    let merged_text =
        |name: &str| text(execution_configuration, name).or_else(|| text(configuration, name));
    let forked = merged_text("fork").as_deref() == Some("true");
    if !forked {
        args = vlie_sync_core::drop_operands(args);
    }
    let target = if is_test {
        text(execution_configuration, "testTarget")
            .or_else(|| text(execution_configuration, "target"))
            .or_else(|| text(configuration, "testTarget"))
            .or_else(|| text(properties, "maven.compiler.testTarget"))
            .or_else(|| text(configuration, "target"))
            .or_else(|| text(properties, "maven.compiler.target"))
    } else {
        merged_text("target").or_else(|| text(properties, "maven.compiler.target"))
    };
    let read_processor_paths = |node: roxmltree::Node| -> Vec<JarArtifact> {
        node.children()
            .filter(|n| n.has_tag_name("annotationProcessorPaths"))
            .flat_map(|n| n.children())
            .filter(|n| n.is_element())
            .filter_map(|path| {
                let field = |name| text(Some(path), name);
                let group = field("groupId")?;
                let artifact = field("artifactId")?;
                let version = match field("version") {
                    Some(version) => version,
                    None => managed_version(project?, &group, &artifact)?,
                };
                let version = match project {
                    Some(project) => interpolate(&version, project),
                    None => version,
                };
                (!version.contains("${")).then_some(JarArtifact {
                    group,
                    artifact,
                    version,
                    classifier: field("classifier"),
                })
            })
            .collect()
    };
    let processor_path = execution_configuration
        .map(read_processor_paths)
        .filter(|p| !p.is_empty())
        .or_else(|| configuration.map(read_processor_paths))
        .unwrap_or_default();
    let read_processors = |node: roxmltree::Node| -> Vec<String> {
        node.children()
            .filter(|n| n.has_tag_name("annotationProcessors"))
            .flat_map(|n| n.children())
            .filter_map(|n| n.text())
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect()
    };
    let processors = execution_configuration
        .map(read_processors)
        .filter(|p| !p.is_empty())
        .or_else(|| configuration.map(read_processors))
        .unwrap_or_default();
    if let Some(proc) = merged_text("proc").or_else(|| text(properties, "maven.compiler.proc")) {
        options.push(format!("-proc:{proc}"));
    }
    if !processors.is_empty() {
        options.extend(["-processor".to_string(), processors.join(",")]);
    }
    if let Some(target) = target.filter(|_| !release) {
        options.extend(["-target".to_string(), target]);
    }
    (args, options, processor_path)
}

pub fn parse_test_java_level(project: roxmltree::Node, main: &JavaLevel) -> JavaLevel {
    let child_text = |parent: roxmltree::Node, name: &str| -> Option<String> {
        parent
            .children()
            .find(|n| n.has_tag_name(name))
            .and_then(|n| n.text())
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
    };
    let has_preview = |node: roxmltree::Node, list_tag: &str, single_tag: &str| -> bool {
        child_text(node, "enablePreview").is_some_and(|v| v.trim() == "true")
            || node
                .descendants()
                .filter(|n| n.has_tag_name(list_tag) || n.has_tag_name(single_tag))
                .flat_map(|n| n.descendants())
                .filter_map(|n| n.text())
                .any(|t| t.trim() == "--enable-preview")
    };

    let mut level = main.clone();
    let properties = project.children().find(|n| n.has_tag_name("properties"));
    if let Some(props) = properties {
        if let Some(r) =
            child_text(props, "maven.compiler.testRelease").and_then(|v| java_level_number(&v))
        {
            level.release = Some(r);
        }
        if let Some(s) =
            child_text(props, "maven.compiler.testSource").and_then(|v| java_level_number(&v))
        {
            level.source = Some(s);
        }
    }

    let build = project.children().find(|n| n.has_tag_name("build"));
    let plugin = build.and_then(|b| {
        b.children()
            .filter(|n| n.has_tag_name("plugins"))
            .flat_map(|p| p.children())
            .filter(|n| n.has_tag_name("plugin"))
            .find(|p| child_text(*p, "artifactId").as_deref() == Some("maven-compiler-plugin"))
    });
    let plugin_config = plugin.and_then(|p| p.children().find(|n| n.has_tag_name("configuration")));
    let mut raw_args = plugin_config
        .map(|cfg| {
            let ta = read_compiler_args(cfg, "testCompilerArgs", "testCompilerArgument");
            if ta.is_empty() {
                read_compiler_args(cfg, "compilerArgs", "compilerArgument")
            } else {
                ta
            }
        })
        .unwrap_or_default();
    if let Some(config) = plugin_config {
        if has_empty_child(config, "testRelease") {
            level.release = None;
        } else if let Some(r) =
            child_text(config, "testRelease").and_then(|v| java_level_number(&v))
        {
            level.release = Some(r);
        }
        if let Some(s) = child_text(config, "testSource").and_then(|v| java_level_number(&v)) {
            level.source = Some(s);
        }
        if has_preview(config, "testCompilerArgs", "testCompilerArgument") {
            level.preview = true;
        }
    }
    let mut test_exec_config = None;
    if let Some(plugin) = plugin {
        for execution in plugin
            .children()
            .filter(|n| n.has_tag_name("executions"))
            .flat_map(|e| e.children())
            .filter(|n| n.has_tag_name("execution"))
        {
            if !default_compiler_execution(execution, true) {
                continue;
            }
            let Some(config) = execution
                .children()
                .find(|n| n.has_tag_name("configuration"))
            else {
                continue;
            };
            test_exec_config = Some(config);
            if has_empty_child(config, "testRelease") || has_empty_child(config, "release") {
                level.release = None;
            } else if let Some(r) = child_text(config, "testRelease")
                .or_else(|| child_text(config, "release"))
                .and_then(|v| java_level_number(&v))
            {
                level.release = Some(r);
            }
            if let Some(s) = child_text(config, "testSource")
                .or_else(|| child_text(config, "source"))
                .and_then(|v| java_level_number(&v))
            {
                level.source = Some(s);
            }
            let exec_args = {
                let ta = read_compiler_args(config, "testCompilerArgs", "testCompilerArgument");
                if ta.is_empty() {
                    read_compiler_args(config, "compilerArgs", "compilerArgument")
                } else {
                    ta
                }
            };
            if !exec_args.is_empty() {
                raw_args = exec_args;
            }
            if has_preview(config, "compilerArgs", "compilerArgument")
                || has_preview(config, "testCompilerArgs", "testCompilerArgument")
            {
                level.preview = true;
            }
        }
    }
    (level.args, level.options, level.processor_path) = compiler_plugin_args(
        raw_args,
        plugin_config,
        test_exec_config,
        Some(project),
        level.release.is_some(),
        true,
    );
    level
}

/// Classifies a `kotlin-maven-plugin` `<execution>` as contributing to main
/// compilation, test compilation, both, or neither (such as utility goals like
/// `script` or executions without `<goals>`).
fn kotlin_execution_roles(execution: roxmltree::Node) -> (bool, bool) {
    let mut main = false;
    let mut test = false;
    for goal in execution_goals(execution) {
        match goal {
            "compile" | "kapt" | "js" | "metadata" => main = true,
            g if g.starts_with("test-") => test = true,
            _ => {}
        }
    }
    (main, test)
}

/// A POM can unbind an inherited plugin execution with `<phase>none`.
pub(super) fn execution_is_bound(execution: roxmltree::Node) -> bool {
    execution
        .children()
        .find(|n| n.has_tag_name("phase"))
        .and_then(|n| n.text())
        .is_none_or(|phase| phase.trim() != "none")
}

/// Matches an active default compiler execution by its ID or an unnamed
/// execution of the corresponding compiler goal.
pub(super) fn default_compiler_execution(execution: roxmltree::Node, is_test: bool) -> bool {
    if !execution_is_bound(execution) {
        return false;
    }
    let (id, goal) = if is_test {
        ("default-testCompile", "testCompile")
    } else {
        ("default-compile", "compile")
    };
    match super::ant::xml_child_text(execution, "id").filter(|id| !id.is_empty()) {
        Some(actual) => actual == id,
        None => execution_goals(execution).any(|actual| actual == goal),
    }
}

/// The goals belonging directly to an execution rather than its configuration.
pub(super) fn execution_goals<'a, 'input>(
    execution: roxmltree::Node<'a, 'input>,
) -> impl Iterator<Item = &'a str> {
    execution
        .children()
        .filter(|n| n.has_tag_name("goals"))
        .flat_map(|goals| goals.children())
        .filter(|n| n.has_tag_name("goal"))
        .filter_map(|g| g.text())
        .map(str::trim)
        .filter(|g| !g.is_empty())
}

pub fn bound_goals(build: roxmltree::Node) -> Vec<String> {
    build
        .children()
        .filter(|n| n.has_tag_name("plugins"))
        .flat_map(|p| p.children())
        .filter(|n| n.has_tag_name("plugin"))
        .flat_map(|p| p.children())
        .filter(|n| n.has_tag_name("executions"))
        .flat_map(|e| e.children())
        .filter(|n| n.has_tag_name("execution"))
        .filter(|execution| execution_is_bound(*execution))
        .flat_map(execution_goals)
        .map(str::to_string)
        .collect()
}
