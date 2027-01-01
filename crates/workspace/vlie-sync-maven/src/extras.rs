// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Extra `maven-compiler-plugin` executions (`<compileSourceRoots>`) and custom
//! `<generatedSourcesDirectory>` discovery.

use std::path::{Path, PathBuf};

use vlie_sync_core::config::SourceFilter;
use super::compiler::{
    JavaLevel, compiler_plugin_args, has_empty_child, java_level_number, normalize_pom_path,
    read_compiler_args,
};

/// An extra `maven-compiler-plugin` execution (other than `default-compile` /
/// `default-testCompile`) that compiles its own `<compileSourceRoots>`, such as
/// a multi-release `Java21` execution.
pub(super) struct ExtraCompileExecution {
    pub(super) name: String,
    pub(super) is_test: bool,
    pub(super) source_roots: Vec<String>,
    pub(super) level: JavaLevel,
    pub(super) output: Option<PathBuf>,
    pub(super) processor_output: PathBuf,
    /// The files under its roots it compiles, where its `<includes>` or
    /// `<excludes>` select them; `None` when it compiles every file, which
    /// takes the roots from the default compilations.
    pub(super) filter: Option<SourceFilter>,
}

/// Output roots of the default compiler executions and extra executions,
/// including custom directories contributed to source-root discovery.
pub(super) struct CompilerExecutions {
    pub(super) processor_outputs: [PathBuf; 2],
    pub(super) custom_generated_dirs: Vec<(PathBuf, &'static str)>,
    pub(super) extras: Vec<ExtraCompileExecution>,
}

pub(super) fn parse_compiler_extras(
    project: roxmltree::Node,
    build: roxmltree::Node,
    module_root: &Path,
    build_dir: &Path,
    main_level: &JavaLevel,
) -> CompilerExecutions {
    let child_text = |parent: roxmltree::Node, name: &str| -> Option<String> {
        parent
            .children()
            .find(|n| n.has_tag_name(name))
            .and_then(|n| n.text())
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
    };
    let resolve_dir = |raw: &str| -> PathBuf {
        let p = Path::new(raw);
        let joined = if p.is_absolute() {
            p.to_path_buf()
        } else {
            module_root.join(p)
        };
        normalize_pom_path(&joined.to_string_lossy())
    };
    let defaults = [
        build_dir.join("generated-sources/annotations"),
        build_dir.join("generated-test-sources/test-annotations"),
    ];
    let Some(plugin) = build
        .children()
        .filter(|n| n.has_tag_name("plugins"))
        .flat_map(|p| p.children())
        .filter(|n| n.has_tag_name("plugin"))
        .find(|p| child_text(*p, "artifactId").as_deref() == Some("maven-compiler-plugin"))
    else {
        return CompilerExecutions {
            processor_outputs: defaults,
            custom_generated_dirs: Vec::new(),
            extras: Vec::new(),
        };
    };
    let plugin_config = plugin.children().find(|n| n.has_tag_name("configuration"));
    let processor_output = |cfg: Option<roxmltree::Node>, is_test: bool| {
        let tag = if is_test {
            "generatedTestSourcesDirectory"
        } else {
            "generatedSourcesDirectory"
        };
        cfg.and_then(|cfg| child_text(cfg, tag))
            .or_else(|| plugin_config.and_then(|cfg| child_text(cfg, tag)))
            .map_or_else(
                || defaults[usize::from(is_test)].clone(),
                |raw| resolve_dir(&raw),
            )
    };
    let mut processor_outputs = [processor_output(None, false), processor_output(None, true)];
    let mut custom_gen: Vec<(PathBuf, &'static str)> = Vec::new();
    let mut collect_gen = |config: roxmltree::Node| {
        for (tag, kind) in [
            ("generatedSourcesDirectory", "source"),
            ("generatedTestSourcesDirectory", "test"),
        ] {
            if let Some(raw) = child_text(config, tag) {
                let path = resolve_dir(&raw);
                if !custom_gen.iter().any(|(p, _)| p == &path) {
                    custom_gen.push((path, kind));
                }
            }
        }
    };
    if let Some(cfg) = plugin_config {
        collect_gen(cfg);
    }

    let mut extra_executions = Vec::new();
    for execution in plugin
        .children()
        .filter(|n| n.has_tag_name("executions"))
        .flat_map(|e| e.children())
        .filter(|n| n.has_tag_name("execution"))
    {
        let Some(cfg) = execution
            .children()
            .find(|n| n.has_tag_name("configuration"))
        else {
            continue;
        };
        collect_gen(cfg);
        let id = child_text(execution, "id").unwrap_or_default();
        if id == "default-compile" || id == "default-testCompile" {
            let is_test = id == "default-testCompile";
            processor_outputs[usize::from(is_test)] = processor_output(Some(cfg), is_test);
            continue;
        }
        let goals: Vec<&str> = execution
            .children()
            .filter(|n| n.has_tag_name("goals"))
            .flat_map(|g| g.children())
            .filter(|n| n.has_tag_name("goal"))
            .filter_map(|g| g.text())
            .map(str::trim)
            .collect();
        let is_compile = goals.contains(&"compile");
        let is_test = goals.contains(&"testCompile");
        if !is_compile && !is_test {
            continue;
        }
        let roots: Vec<String> = cfg
            .children()
            .filter(|n| n.has_tag_name("compileSourceRoots"))
            .flat_map(|n| n.children())
            .filter(|n| n.is_element())
            .filter_map(|n| n.text())
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(|raw| resolve_dir(raw).to_string_lossy().into_owned())
            .collect();
        if roots.is_empty() {
            continue;
        }
        let release = if has_empty_child(cfg, "release") {
            None
        } else {
            child_text(cfg, "release")
                .and_then(|v| java_level_number(&v))
                .or(main_level.release)
        };
        let source = child_text(cfg, "source")
            .and_then(|v| java_level_number(&v))
            .or(main_level.source);
        let raw_args = read_compiler_args(cfg, "compilerArgs", "compilerArgument");
        let plugin_preview = plugin_config
            .and_then(|c| child_text(c, "enablePreview"))
            .is_some_and(|v| v == "true");
        let preview = match child_text(cfg, "enablePreview") {
            Some(v) => v == "true",
            None => plugin_preview,
        } || raw_args.iter().any(|a| a == "--enable-preview");
        let (args, options, processor_path) = compiler_plugin_args(
            raw_args,
            plugin_config,
            Some(cfg),
            Some(project),
            release.is_some(),
            is_test && !is_compile,
        );
        let patterns = |list: &str| -> Vec<String> {
            cfg.children()
                .filter(|n| n.has_tag_name(list))
                .flat_map(|n| n.children())
                .filter(|n| n.is_element())
                .filter_map(|n| n.text())
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_string)
                .collect()
        };
        let (includes, excludes) = if is_test && !is_compile {
            (patterns("testIncludes"), patterns("testExcludes"))
        } else {
            (patterns("includes"), patterns("excludes"))
        };
        let filter = Some(SourceFilter { includes, excludes }).filter(|f| !f.is_empty());
        let output = child_text(cfg, "outputDirectory").map(|raw| resolve_dir(&raw));
        let name = if id.is_empty() || matches!(id.as_str(), "main" | "test") {
            format!("extra-{}", extra_executions.len())
        } else {
            id
        };
        extra_executions.push(ExtraCompileExecution {
            name,
            is_test: is_test && !is_compile,
            source_roots: roots,
            level: JavaLevel {
                release,
                source,
                preview,
                args,
                options,
                processor_path,
            },
            output,
            processor_output: processor_output(Some(cfg), is_test && !is_compile),
            filter,
        });
    }
    CompilerExecutions {
        processor_outputs,
        custom_generated_dirs: custom_gen,
        extras: extra_executions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_java21_extra_execution_and_custom_generated_dir() {
        let xml = r#"<project><build><plugins><plugin>
          <artifactId>maven-compiler-plugin</artifactId>
          <configuration>
            <generatedSourcesDirectory>target/custom-gen</generatedSourcesDirectory>
          </configuration>
          <executions>
            <execution><id>Java21</id><goals><goal>compile</goal></goals>
              <configuration>
                <release>21</release>
                <compileSourceRoots><compileSourceRoot>src/main/java21</compileSourceRoot>
                  </compileSourceRoots>
              </configuration>
            </execution>
          </executions>
        </plugin></plugins></build></project>"#;
        let doc = roxmltree::Document::parse(xml).unwrap();
        let project = doc.root_element();
        let build = project
            .children()
            .find(|n| n.has_tag_name("build"))
            .unwrap();
        let executions = parse_compiler_extras(
            project,
            build,
            Path::new("/m"),
            Path::new("/m/target"),
            &JavaLevel::default(),
        );
        assert_eq!(
            executions.custom_generated_dirs,
            [(PathBuf::from("/m/target/custom-gen"), "source")]
        );
        assert_eq!(
            executions.processor_outputs[0],
            Path::new("/m/target/custom-gen")
        );
        assert_eq!(
            executions.processor_outputs[1],
            Path::new("/m/target/generated-test-sources/test-annotations")
        );
        assert_eq!(executions.extras.len(), 1);
        assert_eq!(executions.extras[0].name, "Java21");
        assert_eq!(executions.extras[0].level.release, Some(21));
        assert_eq!(
            executions.extras[0].processor_output,
            Path::new("/m/target/custom-gen")
        );
    }
}
