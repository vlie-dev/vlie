// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build-declared and discovered Maven generated source roots.

use std::path::{Path, PathBuf};

use super::super::build_inputs::resolved;
use super::super::config::SourceRootConfig;
use super::ant::xml_child_text;
use super::compiler::{normalize_pom_path, source_root_config_impl};

/// GMavenPlus generation and registration goals contribute stub source roots.
pub(super) fn groovy_generated_dirs(
    build: roxmltree::Node,
    module_dir: &Path,
    build_dir: &Path,
) -> Vec<(PathBuf, &'static str)> {
    let mut roots = Vec::new();
    for plugin in build
        .children()
        .filter(|n| n.has_tag_name("plugins"))
        .flat_map(|n| n.children())
        .filter(|n| n.has_tag_name("plugin"))
        .filter(|n| xml_child_text(*n, "artifactId").as_deref() == Some("gmavenplus-plugin"))
    {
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
            for goal in execution
                .children()
                .filter(|n| n.has_tag_name("goals"))
                .flat_map(|n| n.children())
                .filter(|n| n.has_tag_name("goal"))
                .filter_map(|n| n.text())
                .map(str::trim)
            {
                let (parameter, default, kind) = match goal {
                    "generateStubs" | "addStubSources" => {
                        ("stubsOutputDirectory", "main", "source")
                    }
                    "generateTestStubs" | "addTestStubSources" => {
                        ("testStubsOutputDirectory", "test", "test")
                    }
                    _ => continue,
                };
                let configured_output =
                    |cfg| xml_child_text(cfg, parameter).filter(|text| !text.is_empty());
                let path = config
                    .and_then(configured_output)
                    .or_else(|| plugin_config.and_then(configured_output))
                    .map_or_else(
                        || {
                            build_dir
                                .join("generated-sources/groovy-stubs")
                                .join(default)
                        },
                        |raw| module_dir.join(raw),
                    );
                roots.push((normalize_pom_path(&path.to_string_lossy()), kind));
            }
        }
    }
    roots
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
        let roots =
            groovy_generated_dirs(doc.root_element(), Path::new("/m"), Path::new("/m/target"));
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
        let roots =
            groovy_generated_dirs(doc.root_element(), Path::new("/m"), Path::new("/m/target"));
        assert_eq!(
            roots,
            [
                (PathBuf::from("/m/target/custom/main"), "source"),
                (PathBuf::from("/m/target/custom/test"), "test")
            ]
        );
    }
}
