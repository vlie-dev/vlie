// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Nested builds: a complete build inside the one being synced, synced with
//! its own tool and merged into the outer model (REQ-9762, ADR-0402).
//!
//! A directory holding a Gradle settings file is a Gradle build of its own,
//! as an `includeBuild` target or a Gradle plugin inside a Maven reactor is,
//! and a directory holding a `pom.xml` that no outer module lives in is a
//! Maven build the outer reactor doesn't list. Each is built in memory by
//! [`super::build_nested_model`], so its own nested builds are found the same
//! way, and its modules replace any outer module at or under its directory,
//! because the build that owns a directory is the one that compiles it. Only
//! the outermost sync writes a `.vlie/project.json`, once, with every nested
//! build merged.

#[cfg(test)]
mod merge_tests;
mod ownership;
mod wire;

use std::path::{Path, PathBuf};

pub(super) use ownership::{confine_to_root, merge_build};
use wire::wire_nested_maven_to_outer_gradle;

use super::config::{FailedBuild, ProjectConfig};
use super::options::{SyncError, SyncOptions};

/// The kind of build a directory holds, if it holds a complete one: a
/// Gradle settings file makes a Gradle build, which wins over a `pom.xml`
/// beside it, as a Gradle plugin wrapped into a Maven reactor is.
fn build_kind(dir: &Path) -> Option<&'static str> {
    if dir.join("settings.gradle").is_file() || dir.join("settings.gradle.kts").is_file() {
        Some("gradle")
    } else if dir.join("pom.xml").is_file() {
        Some("maven")
    } else {
        None
    }
}

fn is_maven_reactor_root(dir: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(dir.join("pom.xml")) else {
        return false;
    };
    let Ok(doc) = roxmltree::Document::parse(&text) else {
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

pub(super) fn nested_build_roots(root: &Path, outer: &ProjectConfig) -> Vec<PathBuf> {
    let canonical = super::build_inputs::resolved(root);
    let root = canonical.as_path();
    let outer_kind = outer.build_system.as_deref().unwrap_or("");
    if outer_kind == "bazel" {
        return Vec::new();
    }
    let mut candidates: Vec<PathBuf> = outer
        .included_builds
        .iter()
        .map(|p| absolute(root, p))
        .filter(|dir| dir.as_path() != root && !dir.ends_with("buildSrc"))
        .collect();
    candidates.extend(
        outer
            .modules
            .iter()
            .filter_map(|m| m.path.as_deref())
            .map(|p| absolute(root, p))
            .filter(|dir| dir.as_path() != root),
    );
    if let Ok(entries) = std::fs::read_dir(root) {
        let mut top: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_dir())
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
    let included: Vec<PathBuf> = outer
        .included_builds
        .iter()
        .map(|p| absolute(root, p))
        .collect();
    let module_dirs: Vec<PathBuf> = outer
        .modules
        .iter()
        .filter_map(|m| m.path.as_deref())
        .map(|p| absolute(root, p))
        .collect();
    let sibling_reactor = |dir: &Path| {
        outer_kind == "maven"
            && dir.parent() == Some(root)
            && !module_dirs.iter().any(|m| m.starts_with(dir))
            && is_maven_reactor_root(dir)
    };
    let mut found: Vec<PathBuf> = Vec::new();
    for dir in candidates {
        let Some(kind) = build_kind(&dir) else {
            continue;
        };
        let wanted = included.contains(&dir) || kind != outer_kind || sibling_reactor(&dir);
        if wanted && !found.contains(&dir) {
            found.push(dir);
        }
    }
    found
}

fn absolute(root: &Path, path: &str) -> PathBuf {
    let path = Path::new(path);
    if path.is_absolute() {
        path.to_path_buf()
    } else if path.as_os_str().is_empty() || path == Path::new(".") {
        root.to_path_buf()
    } else {
        root.join(path)
    }
}

/// Sync each nested build under `root` and merge it into `outer`, in memory.
/// A nested build whose sync fails leaves the outer model as it was, and
/// says so. `options` are the ones the build at `root` syncs with, and
/// `flight` gains each nested build read, with the lock the sync holds on it.
pub(super) fn merge_nested_builds(
    root: &Path,
    outer: &mut ProjectConfig,
    options: &SyncOptions,
    flight: &mut super::InFlight,
) -> Result<(), SyncError> {
    let canonical = super::build_inputs::resolved(root);
    let root = canonical.as_path();
    let outer_kind = outer.build_system.as_deref().unwrap_or("");
    let outer_is_maven = outer_kind == "maven";
    let outer_is_gradle = outer_kind == "gradle";
    for dir in nested_build_roots(root, outer) {
        options.check_cancelled()?;
        let Ok(rel) = dir.strip_prefix(root) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        let nested_tool = match build_kind(&dir) {
            Some("maven") => "Maven",
            _ => "Gradle",
        };
        // A nested Gradle build whose scripts read an outer Maven module's
        // jar from its build directory, as byte-buddy's Gradle plugin reads
        // `../byte-buddy-dep/target/*.jar`, finds it only once the outer
        // module is packaged. The packaging is the outer build's own Maven
        // run, so it takes the outer build's options and trust, and runs
        // only for a nested build that is itself allowed to run.
        if outer_is_maven
            && build_kind(&dir) == Some("gradle")
            && super::ensure_workspace_trusted(&dir, options, nested_tool).is_ok()
        {
            let unbuilt = referenced_unpackaged_modules(root, outer, &dir);
            if !unbuilt.is_empty() {
                super::maven::package_modules(root, &unbuilt, &rel, options)?;
            }
        }
        match super::build_nested_model(&dir, options, flight) {
            Ok(nested) => {
                let is_nested_maven = build_kind(&dir) == Some("maven");
                for warning in merge_build(root, outer, nested, &rel) {
                    options.report_warn(&warning);
                }
                if outer_is_gradle && is_nested_maven {
                    for warning in wire_nested_maven_to_outer_gradle(outer, &dir, &rel) {
                        options.report_warn(&warning);
                    }
                }
            }
            Err(e) if e.ends_sync() => return Err(e),
            Err(e) => {
                let mut error = e.to_string();
                if e.is_untrusted() {
                    error = format!("{error}; {}", super::trust_grant_remedy(&dir));
                }
                options.report_warn(&format!(
                    "Warning: the nested build in {rel} didn't sync, so it keeps the outer model: {error}"
                ));
                // Any outer module or compilation claiming files under the
                // failed nested build lacks that build's real model.
                mark_failed_nested_incomplete(outer, &rel);
                // The model says so, so a measurement over it reports the
                // build that failed rather than reading its files as
                // compiled with nothing (REQ-7067).
                outer.failed_builds.push(FailedBuild {
                    path: rel.clone(),
                    error: error
                        .lines()
                        .take(super::tool::ERROR_LINES)
                        .collect::<Vec<_>>()
                        .join("\n"),
                    unresolved_only: false,
                    downloads: Vec::new(),
                });
            }
        }
    }
    Ok(())
}

/// Mark every outer compilation whose module directory or source root lies
/// inside the failed nested build at `rel` as `classpath_incomplete`, so files
/// that fell back to the outer model do not report missing-model errors.
fn mark_failed_nested_incomplete(outer: &mut ProjectConfig, rel: &str) {
    for module in &mut outer.modules {
        let module_under = module
            .path
            .as_deref()
            .is_some_and(|p| ProjectConfig::path_is_within(p, rel));
        for compilation in &mut module.compilations {
            if module_under
                || compilation
                    .source_roots
                    .iter()
                    .any(|r| ProjectConfig::path_is_within(r, rel))
            {
                compilation.classpath_incomplete = true;
            }
        }
    }
}

fn gradle_scripts(nested_dir: &Path) -> String {
    let mut text = String::new();
    let walk = walkdir::WalkDir::new(nested_dir)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !skipped_script_dir(&e.file_name().to_string_lossy()));
    for entry in walk.filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy();
        if entry.file_type().is_file()
            && (name.ends_with(".gradle") || name.ends_with(".gradle.kts"))
            && let Ok(script) = std::fs::read_to_string(entry.path())
        {
            text.push_str(&script);
            text.push('\n');
        }
    }
    text
}

fn skipped_script_dir(name: &str) -> bool {
    name.starts_with('.')
        || matches!(
            name,
            "build" | "target" | "node_modules" | "bower_components"
        )
}

fn referenced_unpackaged_modules(
    root: &Path,
    outer: &ProjectConfig,
    nested_dir: &Path,
) -> Vec<String> {
    let scripts = gradle_scripts(nested_dir);
    if scripts.is_empty() {
        return Vec::new();
    }
    let scripts_slash = scripts.replace('\\', "/");
    let root_resolved = super::build_inputs::resolved(root);
    let nested_resolved = super::build_inputs::resolved(nested_dir);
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
        let build_dir = super::build_inputs::resolved(&build_dir);
        let Ok(build_rel) = build_dir.strip_prefix(&root_resolved) else {
            continue;
        };
        let build_rel = build_rel.to_string_lossy().replace('\\', "/");
        let relative = format!("{up}{build_rel}/");
        let absolute = format!("{}/", build_dir.to_string_lossy().replace('\\', "/"));
        if !scripts_slash.contains(&relative) && !scripts_slash.contains(&absolute) {
            continue;
        }
        let packaged = std::fs::read_dir(&build_dir)
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| {
                e.file_name().to_str().is_some_and(|n| {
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

#[cfg(test)]
mod tests {
    use super::ownership::normalize_rel_path;
    use super::*;
    use crate::sync::config::{CompilationConfig, ModuleConfig, SourceRootConfig};

    fn config(build_system: &str) -> ProjectConfig {
        ProjectConfig {
            model_features: 0,
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            build_files: None,
            version: 2,
            synced_at: None,
            build_system: Some(build_system.to_string()),
            modules: Vec::new(),
            jar_pool: Vec::new(),
            working_set: Vec::new(),
        }
    }

    fn module(id: &str, path: &str, root: &str) -> ModuleConfig {
        ModuleConfig {
            id: id.to_string(),
            display_name: None,
            path: Some(path.to_string()),
            source_roots: vec![SourceRootConfig {
                path: root.to_string(),
                kind: "source".to_string(),
                language: Some("java".to_string()),
                generated: false,
                package_prefix: None,
                excludes: Vec::new(),
            }],
            dependencies: Vec::new(),
            dependency_refs: Vec::new(),
            module_deps: Vec::new(),
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
            compiler: None,
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: None,
            coordinates: None,
        }
    }

    #[test]
    fn nested_builds_are_the_ones_the_requirements_name() {
        let tmp = tempfile::TempDir::new().unwrap();
        let canonical = super::super::build_inputs::resolved(tmp.path());
        let r = canonical.as_path();
        let touch = |p: &str| {
            let path = r.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        };
        touch("pom.xml");
        touch("core/pom.xml");
        touch("plugin/pom.xml");
        touch("plugin/settings.gradle");
        touch("dataflow/settings.gradle");
        touch("standalone/pom.xml");
        touch("docker/files/jdk/pom.xml");
        touch("tools/deep/settings.gradle");
        let mut outer = config("maven");
        outer
            .modules
            .push(module(":core", "core", "core/src/main/java"));
        outer
            .modules
            .push(module(":plugin", "plugin", "plugin/src/main/java"));
        let found: Vec<String> = nested_build_roots(r, &outer)
            .iter()
            .map(|p| {
                p.strip_prefix(r)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(found, ["plugin", "dataflow"]);

        let mut gradle = config("gradle");
        gradle.included_builds = vec!["tools/deep".into()];
        let found: Vec<String> = nested_build_roots(r, &gradle)
            .iter()
            .map(|p| {
                p.strip_prefix(r)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(found, ["tools/deep", "core", "standalone"]);
    }

    #[test]
    fn a_sibling_maven_reactor_is_a_nested_build() {
        let tmp = tempfile::TempDir::new().unwrap();
        let canonical = super::super::build_inputs::resolved(tmp.path());
        let r = canonical.as_path();
        let write = |p: &str, text: &str| {
            let path = r.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        let reactor = r#"<project xmlns="http://maven.apache.org/POM/4.0.0">
          <modelVersion>4.0.0</modelVersion>
            <modules><module>lib</module></modules></project>"#;
        let child = r#"<project><parent><groupId>g</groupId><artifactId>p</artifactId></parent>
            <modules><module>lib</module></modules></project>"#;
        write("pom.xml", reactor);
        write("android/pom.xml", reactor);
        write(
            "maven4/pom.xml",
            "<project><subprojects><subproject>a</subproject></subprojects></project>",
        );
        write("aggregator/pom.xml", child);
        write("listed/pom.xml", reactor);
        let mut outer = config("maven");
        outer.modules.push(module(
            ":listed:lib",
            "listed/lib",
            "listed/lib/src/main/java",
        ));
        let found: Vec<String> = nested_build_roots(r, &outer)
            .iter()
            .map(|p| {
                p.strip_prefix(r)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(found, ["android", "maven4"]);
    }

    #[test]
    fn the_script_walk_skips_package_directories_and_finds_unpackaged_outer_jars() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = super::super::build_inputs::resolved(tmp.path());
        let nested_dir = root.join("tools/plugin");
        std::fs::create_dir_all(nested_dir.join("node_modules/pkg")).unwrap();
        std::fs::write(
            nested_dir.join("node_modules/pkg/build.gradle"),
            "../../../other/target/x.jar",
        )
        .unwrap();
        std::fs::write(
            nested_dir.join("build.gradle.kts"),
            format!("files(\"{}/built/target/b.jar\")", root.display()),
        )
        .unwrap();
        let mut outer = config("maven");
        let mut built = module(":built", "built", "built/src/main/java");
        built.compilations = vec![CompilationConfig {
            name: "main".into(),
            source_roots: vec!["built/src/main/java".into()],
            scopes: Vec::new(),
            depends_on: Vec::new(),
            target_platform: Default::default(),
            friend_module_compilations: Vec::new(),
            friend_compilations: Vec::new(),
            kmp_depends_on: Vec::new(),
            kmp_variants: None,
            kmp_metadata_visibility: None,
            kmp_default_source_set: false,
            kotlin_compiler_args: None,
            java_release: None,
            java_source: None,
            java_compiler_args: None,
            java_compiler_command_line: false,
            java_home: None,
            java_output: None,
            other_outputs: Vec::new(),
            classpath: Vec::new(),
            source_filter: None,
            classpath_incomplete: false,
            generated_sources_incomplete: false,
        }];
        outer.modules.push(built);
        outer
            .modules
            .push(module(":other", "other", "other/src/main/java"));
        assert_eq!(
            referenced_unpackaged_modules(&root, &outer, &nested_dir),
            ["built"]
        );
    }

    /// REQ-0756: packaging outer Maven modules for a nested Gradle build runs
    /// the outer build's Maven, so it starts only where the outer root is
    /// trusted; a grant the nested build holds by itself doesn't start it.
    #[cfg(unix)]
    #[test]
    fn packaging_outer_modules_for_a_nested_build_needs_the_outer_roots_trust() {
        let write_script = |path: &Path, body: &str| {
            vlie_test_support::write_executable(path, format!("#!/bin/sh\n{body}")).unwrap();
        };
        let cfg = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let plugin = root.join("gradle-plugin");
        std::fs::create_dir_all(&plugin).unwrap();
        std::fs::create_dir_all(root.join("core")).unwrap();
        std::fs::write(
            plugin.join("settings.gradle.kts"),
            "rootProject.name = \"gradle-plugin\"\n",
        )
        .unwrap();
        std::fs::write(
            plugin.join("build.gradle.kts"),
            "dependencies { implementation(files(\"../core/target/core.jar\")) }\n",
        )
        .unwrap();
        let maven_ran = root.join("mvnw-ran.marker");
        let gradle_ran = root.join("gradlew-ran.marker");
        write_script(
            &root.join("mvnw"),
            &format!("touch '{}'\nexit 0\n", maven_ran.display()),
        );
        let nested_model = r#"{"version":2,"build_system":"gradle","modules":[]}"#;
        write_script(
            &plugin.join("gradlew"),
            &format!(
                "case \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
                 touch '{}'\n\
                 mkdir -p .vlie && printf '%s' '{nested_model}' > .vlie/sync-output.json\n",
                gradle_ran.display()
            ),
        );
        let outer = || {
            let mut outer = config("maven");
            outer
                .modules
                .push(module(":core", "core", "core/src/main/java"));
            outer.modules.push(module(
                ":gradle-plugin",
                "gradle-plugin",
                "gradle-plugin/src/main/java",
            ));
            outer
        };
        let options =
            SyncOptions::new(root.clone()).with_trust_config_dir(cfg.path().to_path_buf());

        // Only the nested build is trusted: it syncs, and the outer Maven
        // stays unrun.
        crate::trust::trust_workspace_in(&plugin, Some(cfg.path())).unwrap();
        let mut flight = super::super::InFlight::starting();
        merge_nested_builds(&root, &mut outer(), &options, &mut flight).unwrap();
        assert!(gradle_ran.exists(), "the trusted nested build syncs");
        assert!(
            !maven_ran.exists(),
            "the outer build's Maven must not run without the outer root's trust"
        );
        assert!(
            plugin.join(".vlie/sync-output.json").is_file(),
            "the nested raw model stays for the sync that publishes to remove"
        );
        drop(flight);

        // With the outer root trusted, its modules are packaged for the
        // nested build.
        crate::trust::trust_workspace_in(&root, Some(cfg.path())).unwrap();
        let mut flight = super::super::InFlight::starting();
        merge_nested_builds(&root, &mut outer(), &options, &mut flight).unwrap();
        assert!(maven_ran.exists());
    }

    #[test]
    fn normalize_rel_path_collapses_dots_but_keeps_leading_parents() {
        assert_eq!(normalize_rel_path("a/./b/../c"), "a/c");
        assert_eq!(normalize_rel_path("../../x/src"), "../../x/src");
        assert_eq!(normalize_rel_path("lint/../core/"), "core");
        assert_eq!(normalize_rel_path(""), "");
    }

    #[test]
    fn failed_nested_build_marks_outer_compilations_under_its_path_incomplete() {
        let compilation = |name: &str, roots: &[&str]| CompilationConfig {
            name: name.into(),
            source_roots: roots.iter().map(|r| (*r).into()).collect(),
            scopes: Vec::new(),
            depends_on: Vec::new(),
            target_platform: Default::default(),
            friend_module_compilations: Vec::new(),
            friend_compilations: Vec::new(),
            kmp_depends_on: Vec::new(),
            kmp_variants: None,
            kmp_metadata_visibility: None,
            kmp_default_source_set: false,
            kotlin_compiler_args: None,
            java_release: None,
            java_source: None,
            java_compiler_args: None,
            java_compiler_command_line: false,
            java_home: None,
            java_output: None,
            other_outputs: Vec::new(),
            classpath: Vec::new(),
            source_filter: None,
            classpath_incomplete: false,
            generated_sources_incomplete: false,
        };
        let mut outer = config("gradle");
        let mut plugin = module(":plugin", "nested/plugin", "nested/plugin/src/main/java");
        plugin.compilations = vec![compilation("main", &["nested/plugin/src/main/java"])];
        let mut shared = module(":shared", "shared", "shared/src/main/java");
        shared.compilations = vec![
            compilation("main", &["nested/plugin/extra", "shared/src/main/java"]),
            compilation("test", &["shared/src/test/java"]),
        ];
        let mut core = module(":core", "core", "core/src/main/java");
        core.compilations = vec![compilation("main", &["core/src/main/java"])];
        outer.modules = vec![plugin, shared, core];

        mark_failed_nested_incomplete(&mut outer, "nested/plugin");

        assert!(outer.modules[0].compilations[0].classpath_incomplete);
        assert!(outer.modules[1].compilations[0].classpath_incomplete);
        assert!(!outer.modules[1].compilations[1].classpath_incomplete);
        assert!(!outer.modules[2].compilations[0].classpath_incomplete);
    }
}
