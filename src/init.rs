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

use vlie_project::config::CONFIG_FILE_NAME;

/// The template: every documented table and key, commented out at its default.
const TEMPLATE: &str = include_str!("init_template.toml");

/// The build system `--build-system` names. It selects no `.vlie.toml` key;
/// the file records it in a note beside the sync command that uses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InitBuildSystem {
    Gradle,
    Maven,
}

impl InitBuildSystem {
    fn name(self) -> &'static str {
        match self {
            Self::Gradle => "gradle",
            Self::Maven => "maven",
        }
    }
}

/// What the flags of `vlie init` select.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InitOptions {
    pub build_system: Option<InitBuildSystem>,
    pub java_version: Option<u8>,
    /// Sets `[project].kotlin_version` to the latest supported release.
    pub kotlin: bool,
}

/// Renders the file `options` select: the template with each selected value
/// uncommented and set.
pub fn render(options: InitOptions) -> String {
    let mut out = String::with_capacity(TEMPLATE.len() + 128);
    if let Some(build_system) = options.build_system {
        let name = build_system.name();
        let _ = writeln!(
            out,
            "## Build system: {name} (vlie sync --build-system {name})."
        );
    }
    let select = options.java_version.is_some() || options.kotlin;
    for line in TEMPLATE.lines() {
        let rewritten = match line {
            "# [project]" if select => Some("[project]".to_owned()),
            "# java_version = 25" => options
                .java_version
                .map(|version| format!("java_version = {version}")),
            "# kotlin_version = \"2.4\"" if options.kotlin => {
                let latest = vlie_common::KotlinVersion::LATEST;
                Some(format!(
                    "kotlin_version = \"{}.{}\"",
                    latest.major, latest.minor
                ))
            }
            _ => None,
        };
        out.push_str(rewritten.as_deref().unwrap_or(line));
        out.push('\n');
    }
    out
}

/// Writes `.vlie.toml` in `dir`, failing with [`io::ErrorKind::AlreadyExists`]
/// and leaving the file as it was when one exists.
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
    use vlie_common::{JavaVersion, KotlinVersion, Language};
    use vlie_project::config::{self, Config};
    use vlie_project::{FormatOverrides, FormatSettings};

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

    #[test]
    fn template_defaults_match_the_resolver_defaults() {
        let config = parse_text(&uncommented());

        assert_eq!(config.project.java_version, Some(JavaVersion::LATEST));
        assert_eq!(config.project.kotlin_version, Some(KotlinVersion::LATEST));
        assert_eq!(config.lint.enabled, Some(true));
        assert_eq!(config.lint.generated, Some(false));
        assert_eq!(config.lint.severity, None);
        assert_eq!(config.analysis.jobs, Some(0));
        assert_eq!(config.analysis.memo_scale, Some(1));
        assert_eq!(config.analysis.diet_trees, Some(1024));
        assert_eq!(config.analysis.memory_limit, Some(4096));
        assert!(config.extensions.enable.is_empty() && config.extensions.disable.is_empty());
        assert_eq!(config.format.use_editorconfig, Some(true));

        // `use_editorconfig = false` keeps a stray `.editorconfig` out of the
        // comparison; every layout key is set, so each one is checked.
        let mut format = config.format.clone();
        format.use_editorconfig = Some(false);
        for language in [Language::Java, Language::Kotlin] {
            let settings =
                format.resolve(language, Path::new("Main.java"), FormatOverrides::default());
            assert_eq!(settings, FormatSettings::default(), "{language:?}");
            let layered = config.format.overrides_for(language);
            assert!(layered.indent_style.is_some() && layered.indent_width.is_some());
            assert!(layered.line_width.is_some());
        }
        assert!(config.format.java.static_imports.is_some());
        assert!(config.format.kotlin.alias_imports.is_some());
    }

    #[test]
    fn flags_select_values() {
        let options = InitOptions {
            build_system: Some(InitBuildSystem::Maven),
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
}
