// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie init`: the commented default `.vlie.toml` it writes (REQ-8862).
//!
//! The template is the checked-in `init_template.toml`. A line that starts
//! `## ` is a note; a line that starts `# ` is a setting or table at its
//! default, commented out. Removing the `# ` from every such line gives a
//! file that sets each default explicitly, which the tests below parse and
//! compare against the defaults the resolvers apply.

use std::fmt::Write as _;
use std::fs::OpenOptions;
use std::io::{self, Write as _};
use std::path::Path;

use vlie_sync_dispatch::BuildSystemOverride;
use vlie_sync_dispatch::config::CONFIG_FILE_NAME;

/// The template: documented workspace tables and keys, commented out at their defaults.
const TEMPLATE: &str = include_str!("init_template.toml");

/// What the flags of `vlie init` select.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InitOptions {
    pub build_system: Option<BuildSystemOverride>,
    pub java_version: Option<u8>,
    /// Sets `[project].kotlin_version` to the latest supported release.
    pub kotlin: bool,
}

/// Renders the file `options` select: the template with each selected value
/// uncommented and set.
pub fn render(options: InitOptions) -> String {
    let mut out = String::with_capacity(TEMPLATE.len() + 128);
    if let Some(build_system) = options.build_system {
        let name = match build_system {
            BuildSystemOverride::Gradle => "gradle",
            BuildSystemOverride::Maven => "maven",
            BuildSystemOverride::Bazel => "bazel",
        };
        let _ = writeln!(
            out,
            "## Build system: {name} (vlie sync --build-system {name})."
        );
    }
    let select = options.java_version.is_some() || options.kotlin;
    for line in TEMPLATE.lines() {
        if line == "# [project]" && select {
            let _ = writeln!(out, "[project]");
        } else if line.starts_with("# java_version = ")
            && let Some(version) = options.java_version
        {
            let _ = writeln!(out, "java_version = {version}");
        } else if line.starts_with("# kotlin_version = ") && options.kotlin {
            let latest = vlie_core::KotlinVersion::LATEST;
            let _ = writeln!(out, "kotlin_version = \"{latest}\"");
        } else {
            let _ = writeln!(out, "{line}");
        }
    }
    out
}

/// Writes `.vlie.toml` in `dir`.
///
/// # Errors
///
/// Fails with [`io::ErrorKind::AlreadyExists`], leaving the file as it was,
/// when `dir` holds a `.vlie.toml`, and with the underlying I/O error when
/// `dir` is missing or unwritable or the write fails.
pub fn write(dir: &Path, options: InitOptions) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dir.join(CONFIG_FILE_NAME))?;
    file.write_all(render(options).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_core::config_defaults as defaults;
    use vlie_core::{JavaVersion, KotlinVersion};
    use vlie_sync_dispatch::config::{
        self, AnalysisSection, Config, ExtensionsSection, LintSection, ProjectSection,
        StarlarkSection,
    };
    use vlie_sync_dispatch::{FormatOverrides, FormatSection, FormatSettings};

    fn parse_text(text: &str) -> Config {
        config::parse(text, Path::new(CONFIG_FILE_NAME)).expect("the template parses")
    }

    /// The template with every commented default set.
    fn uncommented() -> String {
        TEMPLATE
            .lines()
            .map(|line| line.strip_prefix("# ").unwrap_or(line))
            .map(|line| format!("{line}\n"))
            .collect()
    }

    #[test]
    fn template_as_written_sets_nothing() {
        assert_eq!(
            parse_text(&render(InitOptions::default())),
            Config::default()
        );
    }

    /// The layout keys one table holds, every one at its default.
    fn layout_defaults(static_imports: bool, alias_imports: bool) -> FormatOverrides {
        let d = FormatSettings::default();
        FormatOverrides {
            indent_style: Some(d.indent_style),
            indent_width: Some(d.indent_width),
            line_width: Some(d.line_width),
            static_imports: static_imports.then_some(d.static_imports),
            alias_imports: alias_imports.then_some(d.alias_imports),
            // Unset by default, so the template can't write them as a value.
            on_demand_threshold: d.on_demand_threshold,
            static_on_demand_threshold: d.static_on_demand_threshold,
            trim_trailing_whitespace: Some(d.trim_trailing_whitespace),
            insert_final_newline: Some(d.insert_final_newline),
            trim_final_newlines: Some(d.trim_final_newlines),
        }
    }

    #[test]
    fn template_defaults_match_the_resolver_defaults() {
        let text = uncommented();
        // A missing list key parses as an empty list, so check the text.
        for key in [
            "enable = []",
            "disable = []",
            "[compiler.java]",
            "[compiler.kotlin]",
            "[sync.maven]",
            "[sync.gradle]",
            "[sync.bazel]",
            "daemon = false",
            "profiles = []",
            "properties = {}",
            "init_scripts = []",
            "targets = []",
            "environment = []",
            "exclude = []",
            "[lint.groups]",
            "[lint.categories]",
            "[lint.rules]",
        ] {
            assert!(text.lines().any(|line| line == key), "{key}");
        }
        assert_eq!(
            text.lines()
                .filter(|line| *line == "properties = {}")
                .count(),
            2
        );
        // No `..`: a new field fails to compile until this test covers it.
        // Workspace keys must be in the template; user-only settings must not be.
        let Config {
            schema_version,
            daemon_ignored,
            folder,
            refactor,
            sync,
            compiler,
            project:
                ProjectSection {
                    java_version,
                    kotlin_version,
                },
            lint:
                LintSection {
                    enabled,
                    generated,
                    exclude,
                    severity,
                    baseline,
                    groups,
                    unknown_groups,
                    categories,
                    rules,
                    rule_params,
                    overrides,
                },
            analysis:
                AnalysisSection {
                    jobs,
                    memo_scale,
                    diet_trees,
                    memory_limit,
                },
            extensions: ExtensionsSection { enable, disable },
            starlark:
                StarlarkSection {
                    rule_dirs,
                    script_ticks,
                    script_heap_mb,
                    script_deadline_seconds,
                    unknown_keys,
                },
            format:
                FormatSection {
                    use_editorconfig,
                    shared,
                    java,
                    kotlin,
                },
        } = parse_text(&text);

        assert_eq!(compiler, Default::default());
        assert_eq!(
            sync.timeout_secs,
            Some(vlie_sync_dispatch::sync::DEFAULT_BUILD_TIMEOUT.as_secs())
        );
        assert_eq!(sync.offline, Some(false));
        assert!(sync.environment.is_empty());
        assert_eq!(
            sync.maven,
            vlie_sync_dispatch::MavenSyncSection {
                daemon: Some(false),
                ..Default::default()
            }
        );
        assert_eq!(sync.gradle, Default::default());
        assert_eq!(sync.bazel, Default::default());
        assert_eq!(schema_version, Some(vlie_sync_dispatch::SUPPORTED_SCHEMA_VERSION));
        let rename = defaults::RenameOptions::default();
        assert_eq!(
            refactor.rename.rename_accessors,
            Some(rename.rename_accessors)
        );
        assert_eq!(
            refactor.rename.rename_in_strings_and_comments,
            Some(rename.rename_in_strings_and_comments)
        );
        let extract = defaults::ExtractLocalOptions::default();
        assert_eq!(
            refactor.extract_local_variable.replace_all_occurrences,
            Some(extract.replace_all_occurrences)
        );
        assert_eq!(
            refactor.extract_local_variable.declare_final,
            Some(extract.declare_final)
        );
        assert_eq!(
            refactor.extract_local_variable.use_var,
            Some(extract.use_var)
        );
        assert!(
            !daemon_ignored,
            "the workspace template must omit daemon settings"
        );
        assert_eq!(java_version, Some(JavaVersion::LATEST));
        assert_eq!(kotlin_version, Some(KotlinVersion::LATEST));
        assert_eq!(enabled, Some(defaults::LINT_ENABLED));
        assert_eq!(generated, Some(defaults::LINT_GENERATED));
        assert_eq!(severity, None);
        assert_eq!(baseline, None);
        // An entry has no default, so a note in the template shows one.
        assert!(exclude.is_empty() && overrides.is_empty());
        assert!(TEMPLATE.contains("[[lint.overrides]]"));
        assert_eq!(folder, None);
        assert!(
            groups.is_empty()
                && unknown_groups.is_empty()
                && categories.is_empty()
                && rules.is_empty()
                && rule_params.is_empty()
        );
        assert_eq!(jobs, Some(defaults::ANALYSIS_JOBS));
        assert_eq!(memo_scale, Some(defaults::MEMO_SCALE));
        assert_eq!(diet_trees, Some(defaults::DIET_TREES));
        assert_eq!(memory_limit, Some(defaults::MEMORY_LIMIT_MIB));
        assert!(enable.is_empty() && disable.is_empty());
        assert_eq!(
            rule_dirs,
            Some(
                defaults::STARLARK_RULE_DIRS
                    .iter()
                    .map(std::path::PathBuf::from)
                    .collect()
            )
        );
        assert_eq!(script_ticks, Some(defaults::SCRIPT_TICKS));
        assert_eq!(script_heap_mb, Some(defaults::SCRIPT_HEAP_MIB));
        assert_eq!(
            script_deadline_seconds,
            Some(defaults::SCRIPT_DEADLINE_SECONDS)
        );
        assert!(unknown_keys.is_empty());
        assert_eq!(use_editorconfig, Some(true));
        assert_eq!(shared, layout_defaults(true, true));
        assert_eq!(java, layout_defaults(true, false));
        assert_eq!(kotlin, layout_defaults(false, true));
    }

    #[test]
    fn flags_select_values() {
        let options = InitOptions {
            build_system: Some(BuildSystemOverride::Maven),
            java_version: Some(21),
            kotlin: true,
        };
        let text = render(options);
        let config = parse_text(&text);

        assert_eq!(config.project.java_version, Some(JavaVersion(21)));
        assert_eq!(config.project.kotlin_version, Some(KotlinVersion::LATEST));
        assert!(text.starts_with("## Build system: maven"));
        assert_eq!(
            Config {
                project: config.project.clone(),
                ..Config::default()
            },
            config
        );
    }

    #[test]
    fn kotlin_alone_opens_the_project_table() {
        let config = parse_text(&render(InitOptions {
            kotlin: true,
            ..InitOptions::default()
        }));
        assert_eq!(config.project.java_version, None);
        assert_eq!(config.project.kotlin_version, Some(KotlinVersion::LATEST));
    }

    #[test]
    fn write_refuses_to_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), InitOptions::default()).unwrap();
        let path = dir.path().join(CONFIG_FILE_NAME);
        std::fs::write(&path, "# mine\n").unwrap();

        let err = write(dir.path(), InitOptions::default()).unwrap_err();

        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(path).unwrap(), "# mine\n");
    }

    #[test]
    fn java_version_alone_opens_the_project_table() {
        let config = parse_text(&render(InitOptions {
            java_version: Some(17),
            ..InitOptions::default()
        }));
        assert_eq!(config.project.java_version, Some(JavaVersion(17)));
        assert_eq!(config.project.kotlin_version, None);
    }

    #[test]
    fn build_system_override_renders_gradle_and_bazel_headers() {
        let gradle = render(InitOptions {
            build_system: Some(BuildSystemOverride::Gradle),
            ..InitOptions::default()
        });
        assert!(
            gradle.starts_with("## Build system: gradle (vlie sync --build-system gradle)."),
            "{gradle}"
        );
        assert_eq!(parse_text(&gradle), Config::default());

        let bazel = render(InitOptions {
            build_system: Some(BuildSystemOverride::Bazel),
            ..InitOptions::default()
        });
        assert!(
            bazel.starts_with("## Build system: bazel (vlie sync --build-system bazel)."),
            "{bazel}"
        );
        assert_eq!(parse_text(&bazel), Config::default());
    }

    #[test]
    fn write_into_missing_directory_returns_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("does-not-exist");
        let err = write(&missing, InitOptions::default()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }
}
