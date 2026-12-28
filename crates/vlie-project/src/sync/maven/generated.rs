// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build-declared and discovered Maven generated source roots.

use std::path::{Path, PathBuf};

use super::super::build_inputs::resolved;
use super::super::config::SourceRootConfig;
use super::ant::xml_child_text;
use super::compiler::{normalize_pom_path, source_root_config_impl};

/// A directory declared by a lifecycle generator, including outputs that
/// have not appeared on disk.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct GeneratedDirectory {
    pub(super) path: PathBuf,
    pub(super) kind: &'static str,
    pub(super) expected: bool,
}

/// Source output directories of lifecycle generators known to Maven sync.
/// Execution configuration takes precedence over plugin configuration.
pub(super) fn lifecycle_generated_dirs(
    build: roxmltree::Node,
    module_dir: &Path,
    build_dir: &Path,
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
            let configured = |parameter: &str| {
                config
                    .and_then(|cfg| xml_child_text(cfg, parameter))
                    .filter(|text| !text.is_empty())
                    .or_else(|| {
                        plugin_config
                            .and_then(|cfg| xml_child_text(cfg, parameter))
                            .filter(|text| !text.is_empty())
                    })
            };
            let active = xml_child_text(execution, "phase").as_deref() != Some("none")
                && configured("skip").as_deref() != Some("true");
            for goal in execution
                .children()
                .filter(|n| n.has_tag_name("goals"))
                .flat_map(|n| n.children())
                .filter(|n| n.has_tag_name("goal"))
                .filter_map(|n| n.text())
                .map(str::trim)
            {
                for mut output in
                    generator_outputs(&artifact, goal, module_dir, build_dir, &configured)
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
    configured: &impl Fn(&str) -> Option<String>,
) -> Vec<GeneratedDirectory> {
    let output_path = |parameter: &str, default: &str| {
        configured(parameter)
            .map_or_else(|| build_dir.join(default), |raw| module_dir.join(raw))
    };
    let output = |path: PathBuf, kind: &'static str, expected| GeneratedDirectory {
        path: normalize_pom_path(&path.to_string_lossy()),
        kind,
        expected,
    };
    match (artifact, goal) {
        ("gmavenplus-plugin", "generateStubs" | "addStubSources") => vec![output(
            output_path("stubsOutputDirectory", "generated-sources/groovy-stubs/main"),
            "source",
            goal == "generateStubs",
        )],
        ("gmavenplus-plugin", "generateTestStubs" | "addTestStubSources") => vec![output(
            output_path("testStubsOutputDirectory", "generated-sources/groovy-stubs/test"),
            "test",
            goal == "generateTestStubs",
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
                    let path = build_dir.join("generated-sources").join(directory).join(source_set);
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
            let input =
                module_dir.join(configured(input_parameter).as_deref().unwrap_or(default_input));
            let expected = walkdir::WalkDir::new(input)
                .into_iter()
                .filter_map(Result::ok)
                .any(|entry| {
                    entry.file_type().is_file()
                        && entry.path().extension().is_some_and(|ext| ext == "proto")
                });
            let path = if goal.ends_with("-custom") {
                // The custom goal's default output depends on its required
                // pluginId. Without it only an explicit directory is known.
                configured("outputDirectory")
                    .map(|raw| module_dir.join(raw))
                    .or_else(|| {
                        configured("pluginId")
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

/// Whether a generator with an unconfirmed lifecycle has an absent output
/// directory feeding this compilation. Empty output directories are valid.
pub(super) fn missing_generated_sources(
    directories: &[GeneratedDirectory],
    roots: &[SourceRootConfig],
    kind: &str,
) -> bool {
    directories
        .iter()
        .any(|output| output.expected && output.kind == kind && !output.path.is_dir())
        || roots
            .iter()
            .any(|root| root.generated && root.kind == kind && !Path::new(&root.path).is_dir())
}

pub(super) fn dir_has_source(dir: &Path) -> bool {
    walkdir::WalkDir::new(dir)
        .into_iter()
        .filter_map(Result::ok)
        .any(|e| {
            e.path()
                .extension()
                .is_some_and(|x| x == "java" || x == "kt")
        })
}

pub(super) fn generated_roots(build_dir: &Path, known: &[&Path]) -> Vec<SourceRootConfig> {
    let build_dir = resolved(build_dir);
    // Compare paths using the same existing-prefix resolution as the build model.
    // Declared roots also reserve their boundaries before a generator writes files.
    let known: Vec<PathBuf> = known.iter().map(|path| resolved(path)).collect();
    let mut roots = Vec::new();
    for (parent, kind) in [
        ("generated-sources", "source"),
        ("generated-test-sources", "test"),
    ] {
        let mut pending = vec![build_dir.join(parent)];
        while let Some(container) = pending.pop() {
            let Ok(entries) = std::fs::read_dir(container) else {
                continue;
            };
            let mut dirs: Vec<PathBuf> = entries
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            dirs.sort();
            for dir in dirs {
                if known.iter().any(|root| dir.starts_with(root)) {
                    continue;
                }
                if known.iter().any(|root| root.starts_with(&dir)) {
                    // A declared root below this directory owns its compilation.
                    // Discover only the remaining branches of the output tree.
                    if std::fs::read_dir(&dir).is_ok_and(|entries| {
                        entries.filter_map(Result::ok).any(|entry| {
                            entry.path().is_file()
                                && entry
                                    .path()
                                    .extension()
                                    .is_some_and(|ext| ext == "java" || ext == "kt")
                        })
                    }) {
                        let mut root = source_root_config_impl(&dir.to_string_lossy(), kind, true);
                        root.excludes.push("*/*/**".into());
                        roots.push(root);
                    }
                    pending.push(dir);
                } else if dir_has_source(&dir) {
                    roots.push(source_root_config_impl(&dir.to_string_lossy(), kind, true));
                }
            }
        }
    }
    roots
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle_outputs_keep_compilation_ownership_when_unavailable() {
        let tmp = tempfile::TempDir::new().unwrap();
        let module = tmp.path();
        let target = module.join("target");
        std::fs::create_dir_all(module.join("src/main/proto")).unwrap();
        std::fs::write(module.join("src/main/proto/message.proto"), "").unwrap();
        let xml = r#"<build><plugins>
            <plugin><artifactId>protobuf-maven-plugin</artifactId>
              <executions>
                <execution><goals><goal>compile</goal></goals></execution>
                <execution><goals><goal>compile-custom</goal></goals>
                  <configuration><pluginId>grpc-java</pluginId>
                    <outputBaseDirectory>target/custom</outputBaseDirectory>
                  </configuration></execution>
                <execution><goals><goal>test-compile</goal></goals></execution>
              </executions></plugin>
            <plugin><artifactId>kotlin-maven-plugin</artifactId>
              <executions><execution><goals><goal>test-kapt</goal></goals></execution>
              </executions></plugin>
            <plugin><artifactId>gmavenplus-plugin</artifactId>
              <executions>
                <execution><goals><goal>generateTestStubs</goal></goals></execution>
                <execution><phase>none</phase><goals><goal>generateStubs</goal></goals></execution>
              </executions></plugin>
          </plugins></build>"#;
        let doc = roxmltree::Document::parse(xml).unwrap();
        let outputs = lifecycle_generated_dirs(doc.root_element(), module, &target);
        assert!(missing_generated_sources(&outputs, &[], "source"));
        assert!(missing_generated_sources(&outputs, &[], "test"));

        for path in ["generated-sources/protobuf/java", "custom/grpc-java"] {
            std::fs::create_dir_all(target.join(path)).unwrap();
        }
        assert!(!missing_generated_sources(&outputs, &[], "source"));
        assert!(missing_generated_sources(&outputs, &[], "test"));
        for path in ["generated-sources/kapt/test", "generated-sources/kaptKotlin/test"] {
            std::fs::create_dir_all(target.join(path)).unwrap();
            assert!(outputs.iter().any(|output| {
                output.path == target.join(path) && output.kind == "test"
            }));
        }
        // Missing Groovy test stubs still make the test compilation incomplete.
        assert!(missing_generated_sources(&outputs, &[], "test"));
        std::fs::create_dir_all(target.join("generated-sources/groovy-stubs/test")).unwrap();
        // Neither the disabled main stub generator nor the protobuf test goal
        // without input schemas requires an output directory.
        assert!(!missing_generated_sources(&outputs, &[], "source"));
        assert!(!missing_generated_sources(&outputs, &[], "test"));
    }

    #[test]
    fn generated_directories_are_roots() {
        let tmp = tempfile::TempDir::new().unwrap();
        let target = tmp.path().canonicalize().unwrap().join("target");
        let parser = target.join("generated-sources/javacc/p");
        std::fs::create_dir_all(&parser).unwrap();
        std::fs::write(parser.join("P.java"), "").unwrap();
        std::fs::create_dir_all(target.join("generated-sources/empty")).unwrap();
        let roots = generated_roots(&target, &[]);
        assert_eq!(roots.len(), 1);
        assert!(roots[0].generated);
    }

    #[test]
    fn fallback_respects_nested_declared_generated_roots() {
        let tmp = tempfile::TempDir::new().unwrap();
        let target = tmp.path().canonicalize().unwrap().join("target");
        let main = target.join("generated-sources/shared/main");
        let test = target.join("generated-sources/shared/test");
        for dir in [&main, &test] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("Generated.java"), "").unwrap();
        }
        let known = [test.as_path()];
        let roots = generated_roots(&target, &known);
        assert_eq!(roots.len(), 1);
        assert_eq!(Path::new(&roots[0].path), main);
        assert_eq!(roots[0].kind, "source");

        let shared = main.parent().unwrap();
        std::fs::write(shared.join("Direct.java"), "").unwrap();
        let roots = generated_roots(&target, &known);
        assert_eq!(roots.len(), 2);
        let direct = roots.iter().find(|r| Path::new(&r.path) == shared).unwrap();
        assert!(!direct.excludes_path(Path::new("Direct.java")));
        assert!(direct.excludes_path(Path::new("test/Generated.java")));
    }

    #[cfg(unix)]
    #[test]
    fn fallback_respects_declared_roots_through_build_directory_aliases() {
        let tmp = tempfile::TempDir::new().unwrap();
        let target = tmp.path().canonicalize().unwrap().join("output");
        let alias = tmp.path().join("target");
        let main = target.join("generated-sources/shared/main");
        let test = target.join("generated-sources/shared/test");
        for dir in [&main, &test] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("Generated.java"), "").unwrap();
        }
        std::os::unix::fs::symlink(&target, &alias).unwrap();
        let declared = alias.join("generated-sources/shared/test");
        let known = [declared.as_path()];
        for build_dir in [&target, &alias] {
            let roots = generated_roots(build_dir, &known);
            assert_eq!(roots.len(), 1);
            assert_eq!(Path::new(&roots[0].path), main);
            assert_eq!(roots[0].kind, "source");
        }
    }

    #[test]
    fn groovy_registration_goals_use_nonblank_output_configuration() {
        let xml = r#"<build><plugins><plugin>
          <artifactId>gmavenplus-plugin</artifactId>
          <configuration>
            <stubsOutputDirectory>target/configured/main</stubsOutputDirectory>
            <testStubsOutputDirectory>   </testStubsOutputDirectory>
          </configuration>
          <executions>
            <execution><goals><goal>addStubSources</goal></goals>
              <configuration><stubsOutputDirectory>  </stubsOutputDirectory></configuration>
            </execution>
            <execution><goals><goal>addTestStubSources</goal></goals></execution>
          </executions>
        </plugin></plugins></build>"#;
        let doc = roxmltree::Document::parse(xml).unwrap();
        let roots: Vec<_> =
            lifecycle_generated_dirs(doc.root_element(), Path::new("/m"), Path::new("/m/target"))
                .into_iter()
                .map(|output| (output.path, output.kind))
                .collect();
        assert_eq!(
            roots,
            [
                (PathBuf::from("/m/target/configured/main"), "source"),
                (
                    PathBuf::from("/m/target/generated-sources/groovy-stubs/test"),
                    "test"
                ),
            ]
        );
    }

    #[test]
    fn groovy_generation_uses_execution_and_plugin_output_directories() {
        let xml = r#"<build><plugins><plugin>
          <artifactId>gmavenplus-plugin</artifactId>
          <configuration>
            <stubsOutputDirectory>target/custom/main</stubsOutputDirectory>
          </configuration>
          <executions>
            <execution><goals><goal>generateStubs</goal></goals></execution>
            <execution><goals><goal>generateTestStubs</goal></goals>
              <configuration>
                <testStubsOutputDirectory>target/custom/test</testStubsOutputDirectory>
              </configuration>
            </execution>
            <execution><goals><goal>compileTests</goal></goals></execution>
          </executions>
        </plugin></plugins></build>"#;
        let doc = roxmltree::Document::parse(xml).unwrap();
        let roots: Vec<_> =
            lifecycle_generated_dirs(doc.root_element(), Path::new("/m"), Path::new("/m/target"))
                .into_iter()
                .map(|output| (output.path, output.kind))
                .collect();
        assert_eq!(
            roots,
            [
                (PathBuf::from("/m/target/custom/main"), "source"),
                (PathBuf::from("/m/target/custom/test"), "test")
            ]
        );
    }
}
