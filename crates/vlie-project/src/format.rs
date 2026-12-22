// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Formatter settings: the `.vlie.toml` `[format]` tables, `.editorconfig`
//! lookup, and the per-file resolution every formatting entry point shares
//! (`SPC-0770`, `SPC-0340`).
//!
//! The resolved [`FormatSettings`] are plain data. The `vlie fmt` command and
//! `vlie lsp` each turn them into formatter options, so both produce the same
//! layout for a file.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use globset::GlobBuilder;
use vlie_common::Language;

/// Indentation columns allowed for `indent_width`.
pub const INDENT_WIDTH_RANGE: std::ops::RangeInclusive<u8> = 1..=16;
/// Columns allowed for `line_width`.
pub const LINE_WIDTH_RANGE: std::ops::RangeInclusive<u16> = 40..=400;

const DEFAULT_INDENT_WIDTH: u8 = 4;
const DEFAULT_LINE_WIDTH: u16 = 120;

/// Whether indentation uses spaces or tabs.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum IndentKind {
    /// Indent with ASCII spaces.
    #[default]
    Space,
    /// Indent with ASCII tabs.
    Tab,
}

impl IndentKind {
    fn parse(raw: &str) -> Option<Self> {
        match raw {
            "space" => Some(Self::Space),
            "tab" => Some(Self::Tab),
            _ => None,
        }
    }
}

/// A set of formatter properties where each one may be absent. Every
/// settings layer (the editor, `.editorconfig`, `[format]`, and a language
/// table) is one of these.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct FormatOverrides {
    pub indent_style: Option<IndentKind>,
    pub indent_width: Option<u8>,
    pub line_width: Option<u16>,
}

impl FormatOverrides {
    /// Returns `self` with every property `higher` sets replaced by it.
    #[must_use]
    pub fn overlaid_by(self, higher: Self) -> Self {
        Self {
            indent_style: higher.indent_style.or(self.indent_style),
            indent_width: higher.indent_width.or(self.indent_width),
            line_width: higher.line_width.or(self.line_width),
        }
    }
}

/// The parsed `[format]` table with its `[format.java]` and `[format.kotlin]`
/// language tables. A missing table or key means "no override".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FormatSection {
    /// `use_editorconfig`; `None` reads `.editorconfig` files.
    pub use_editorconfig: Option<bool>,
    /// Keys of `[format]`, shared by every language.
    pub shared: FormatOverrides,
    /// Keys of `[format.java]`.
    pub java: FormatOverrides,
    /// Keys of `[format.kotlin]`, which `.kts` scripts use as well.
    pub kotlin: FormatOverrides,
}

/// The effective formatter settings for one file.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct FormatSettings {
    pub indent_style: IndentKind,
    pub indent_width: u8,
    pub line_width: u16,
}

impl Default for FormatSettings {
    fn default() -> Self {
        Self {
            indent_style: IndentKind::Space,
            indent_width: DEFAULT_INDENT_WIDTH,
            line_width: DEFAULT_LINE_WIDTH,
        }
    }
}

impl FormatSection {
    /// The overrides `[format]` and the table of `language` give, the
    /// language table winning.
    #[must_use]
    pub fn overrides_for(&self, language: Language) -> FormatOverrides {
        let table = match language {
            Language::Java => self.java,
            Language::Kotlin | Language::KotlinScript => self.kotlin,
            _ => FormatOverrides::default(),
        };
        self.shared.overlaid_by(table)
    }

    /// Resolves the settings for the file at `path` written in `language`.
    ///
    /// Later layers win: the built-in defaults, then `editor` (the options
    /// an editor request carries), then the nearest `.editorconfig`
    /// sections (unless `use_editorconfig = false`), then `[format]`, then
    /// the language table. A project that sets a property therefore gets one
    /// layout from `vlie fmt` and from every editor request.
    #[must_use]
    pub fn resolve(
        &self,
        language: Language,
        path: &Path,
        editor: FormatOverrides,
    ) -> FormatSettings {
        let editorconfig = if self.use_editorconfig == Some(false) {
            FormatOverrides::default()
        } else {
            editorconfig_overrides(path)
        };
        let layered = editor
            .overlaid_by(editorconfig)
            .overlaid_by(self.overrides_for(language));
        let defaults = FormatSettings::default();
        FormatSettings {
            indent_style: layered.indent_style.unwrap_or(defaults.indent_style),
            indent_width: layered.indent_width.unwrap_or(defaults.indent_width),
            line_width: layered.line_width.unwrap_or(defaults.line_width),
        }
    }
}

/// A `[format]` table or `[format.<language>]` table with a bad entry.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum FormatConfigError {
    #[error("invalid {table}.{key} {raw}: expected {expected}")]
    InvalidValue {
        table: String,
        key: &'static str,
        raw: String,
        expected: String,
    },
    #[error("{table}.{key} is not allowed in a language table: set it in [format]")]
    SharedOnlyKey { table: String, key: &'static str },
}

/// The raw shape of `[format]` and of its language tables.
#[derive(Debug, serde::Deserialize, Default)]
pub(crate) struct RawFormatTable {
    use_editorconfig: Option<bool>,
    indent_style: Option<String>,
    indent_width: Option<i64>,
    line_width: Option<i64>,
    java: Option<Box<RawFormatTable>>,
    kotlin: Option<Box<RawFormatTable>>,
}

impl RawFormatTable {
    pub(crate) fn validate(self) -> Result<FormatSection, FormatConfigError> {
        let shared = self.overrides("[format]")?;
        let language = |table: Option<Box<RawFormatTable>>, name: &str| {
            let Some(table) = table else {
                return Ok(FormatOverrides::default());
            };
            let label = format!("[format.{name}]");
            if table.use_editorconfig.is_some() {
                return Err(FormatConfigError::SharedOnlyKey {
                    table: label,
                    key: "use_editorconfig",
                });
            }
            table.overrides(&label)
        };
        Ok(FormatSection {
            use_editorconfig: self.use_editorconfig,
            shared,
            java: language(self.java, "java")?,
            kotlin: language(self.kotlin, "kotlin")?,
        })
    }

    fn overrides(&self, table: &str) -> Result<FormatOverrides, FormatConfigError> {
        let invalid = |key, raw: String, expected: String| FormatConfigError::InvalidValue {
            table: table.to_owned(),
            key,
            raw,
            expected,
        };
        let indent_style = self
            .indent_style
            .as_deref()
            .map(|raw| {
                IndentKind::parse(raw).ok_or_else(|| {
                    invalid(
                        "indent_style",
                        format!("{raw:?}"),
                        "\"space\" or \"tab\"".to_owned(),
                    )
                })
            })
            .transpose()?;
        let indent_width = self
            .indent_width
            .map(|raw| {
                u8::try_from(raw)
                    .ok()
                    .filter(|n| INDENT_WIDTH_RANGE.contains(n))
                    .ok_or_else(|| {
                        invalid(
                            "indent_width",
                            raw.to_string(),
                            format!(
                                "an integer from {} to {}",
                                INDENT_WIDTH_RANGE.start(),
                                INDENT_WIDTH_RANGE.end()
                            ),
                        )
                    })
            })
            .transpose()?;
        let line_width = self
            .line_width
            .map(|raw| {
                u16::try_from(raw)
                    .ok()
                    .filter(|n| LINE_WIDTH_RANGE.contains(n))
                    .ok_or_else(|| {
                        invalid(
                            "line_width",
                            raw.to_string(),
                            format!(
                                "an integer from {} to {}",
                                LINE_WIDTH_RANGE.start(),
                                LINE_WIDTH_RANGE.end()
                            ),
                        )
                    })
            })
            .transpose()?;
        Ok(FormatOverrides {
            indent_style,
            indent_width,
            line_width,
        })
    }
}

const EDITORCONFIG_FILE_NAME: &str = ".editorconfig";

/// Reads the formatter properties the `.editorconfig` files above `path`
/// set for it (`indent_style`, `indent_size`, `tab_width`, and
/// `max_line_length`). Files nearer the source win, and a file with
/// `root = true` ends the search. A value outside the range the formatter
/// accepts is ignored, as the EditorConfig specification asks of a value a
/// tool cannot use.
#[must_use]
pub fn editorconfig_overrides(path: &Path) -> FormatOverrides {
    let Ok(path) = std::path::absolute(path) else {
        return FormatOverrides::default();
    };
    let mut files: Vec<(PathBuf, String)> = Vec::new();
    for dir in path.ancestors().skip(1) {
        let Ok(text) = fs::read_to_string(dir.join(EDITORCONFIG_FILE_NAME)) else {
            continue;
        };
        let root = is_root(&text);
        files.push((dir.to_path_buf(), text));
        if root {
            break;
        }
    }
    let mut properties: BTreeMap<String, String> = BTreeMap::new();
    for (dir, text) in files.iter().rev() {
        apply_sections(text, dir, &path, &mut properties);
    }
    overrides_of(&properties)
}

fn is_root(text: &str) -> bool {
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if line.starts_with('[') {
            return false;
        }
        if let Some((key, value)) = split_property(line)
            && key == "root"
        {
            return value.eq_ignore_ascii_case("true");
        }
    }
    false
}

fn split_property(line: &str) -> Option<(String, &str)> {
    if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
        return None;
    }
    let (key, value) = line.split_once('=')?;
    Some((key.trim().to_ascii_lowercase(), value.trim()))
}

fn apply_sections(text: &str, dir: &Path, file: &Path, properties: &mut BTreeMap<String, String>) {
    let mut matching = false;
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if let Some(header) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            matching = section_matches(header, dir, file);
        } else if matching && let Some((key, value)) = split_property(line) {
            properties.insert(key, value.to_ascii_lowercase());
        }
    }
}

/// Whether the section `header` of the `.editorconfig` in `dir` covers
/// `file`. A pattern without `/` matches the file name in any directory
/// under `dir`; one with `/` is anchored at `dir`.
fn section_matches(header: &str, dir: &Path, file: &Path) -> bool {
    let Ok(relative) = file.strip_prefix(dir) else {
        return false;
    };
    let Some(relative) = relative.to_str() else {
        return false;
    };
    let relative = relative.replace('\\', "/");
    let pattern = match header.strip_prefix('/') {
        Some(anchored) => anchored.to_owned(),
        None if header.contains('/') => header.to_owned(),
        None => format!("**/{header}"),
    };
    GlobBuilder::new(&pattern)
        .literal_separator(true)
        .build()
        .is_ok_and(|glob| glob.compile_matcher().is_match(&relative))
}

fn overrides_of(properties: &BTreeMap<String, String>) -> FormatOverrides {
    let get = |key: &str| properties.get(key).map(String::as_str);
    let indent_style = get("indent_style").and_then(IndentKind::parse);
    let tab_width = get("tab_width").and_then(width);
    let indent_width = match get("indent_size") {
        Some("tab") => tab_width,
        Some(raw) => width(raw),
        None if indent_style == Some(IndentKind::Tab) => tab_width,
        None => None,
    };
    let line_width = get("max_line_length")
        .and_then(|raw| raw.parse::<u16>().ok())
        .filter(|n| LINE_WIDTH_RANGE.contains(n));
    FormatOverrides {
        indent_style,
        indent_width,
        line_width,
    }
}

fn width(raw: &str) -> Option<u8> {
    raw.parse::<u8>()
        .ok()
        .filter(|n| INDENT_WIDTH_RANGE.contains(n))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ConfigError, parse};

    fn section(toml: &str) -> FormatSection {
        parse(toml, Path::new(".vlie.toml")).unwrap().format
    }

    fn error(toml: &str) -> String {
        match parse(toml, Path::new(".vlie.toml")) {
            Err(ConfigError::Format(e)) => e.to_string(),
            other => panic!("expected a format error, got {other:?}"),
        }
    }

    #[test]
    fn omitted_tables_resolve_to_the_defaults() {
        assert_eq!(section(""), FormatSection::default());
        let dir = tempfile::tempdir().unwrap();
        let settings = FormatSection::default().resolve(
            Language::Java,
            &dir.path().join("A.java"),
            FormatOverrides::default(),
        );
        assert_eq!(settings, FormatSettings::default());
    }

    #[test]
    fn language_tables_inherit_and_override_the_shared_table() {
        let s = section(
            "[format]\nindent_width = 2\nline_width = 100\n[format.kotlin]\nindent_width = 3\n",
        );
        let java = s.overrides_for(Language::Java);
        assert_eq!((java.indent_width, java.line_width), (Some(2), Some(100)));
        for language in [Language::Kotlin, Language::KotlinScript] {
            let kotlin = s.overrides_for(language);
            assert_eq!(
                (kotlin.indent_width, kotlin.line_width),
                (Some(3), Some(100))
            );
        }
    }

    #[test]
    fn rejects_invalid_values_and_shared_only_keys() {
        assert!(error("[format]\nindent_style = \"tabs\"").contains("[format].indent_style"));
        assert!(error("[format.java]\nindent_width = 0").contains("[format.java].indent_width"));
        assert!(error("[format.kotlin]\nline_width = 9000").contains("[format.kotlin].line_width"));
        assert!(error("[format.kotlin]\nuse_editorconfig = false").contains("use_editorconfig"));
    }

    #[test]
    fn editorconfig_sections_and_precedence() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(
            root.join(".editorconfig"),
            "root = true\n[*]\nindent_style = tab\ntab_width = 8\nmax_line_length = 90\n\
             [*.{kt,kts}]\nindent_style = space\nindent_size = 2\n",
        )
        .unwrap();
        fs::write(
            root.join("src/.editorconfig"),
            "[*.kts]\nindent_size = 3\n[src/**.java]\nindent_size = unset\n",
        )
        .unwrap();
        let java = editorconfig_overrides(&root.join("src/A.java"));
        assert_eq!(java.indent_style, Some(IndentKind::Tab));
        assert_eq!(java.indent_width, Some(8));
        assert_eq!(java.line_width, Some(90));
        assert_eq!(
            editorconfig_overrides(&root.join("src/B.kt")).indent_width,
            Some(2)
        );
        assert_eq!(
            editorconfig_overrides(&root.join("src/build.kts")).indent_width,
            Some(3)
        );
    }

    #[test]
    fn vlie_toml_beats_editorconfig_which_beats_the_editor() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(".editorconfig"),
            "root = true\n[*]\nindent_size = 2\nmax_line_length = 80\n",
        )
        .unwrap();
        let path = dir.path().join("A.java");
        let editor = FormatOverrides {
            indent_style: Some(IndentKind::Tab),
            indent_width: Some(8),
            line_width: None,
        };
        let plain = FormatSection::default().resolve(Language::Java, &path, editor);
        assert_eq!(
            (plain.indent_style, plain.indent_width, plain.line_width),
            (IndentKind::Tab, 2, 80)
        );
        let config = section("[format]\nindent_width = 6\n[format.java]\nline_width = 100\n");
        let resolved = config.resolve(Language::Java, &path, editor);
        assert_eq!((resolved.indent_width, resolved.line_width), (6, 100));
        let opted_out = section("[format]\nuse_editorconfig = false\n");
        let resolved = opted_out.resolve(Language::Java, &path, editor);
        assert_eq!((resolved.indent_width, resolved.line_width), (8, 120));
    }

    #[test]
    fn a_root_editorconfig_stops_the_search() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("a")).unwrap();
        fs::write(root.join(".editorconfig"), "[*]\nindent_size = 2\n").unwrap();
        fs::write(
            root.join("a/.editorconfig"),
            "root = true\n[*]\nmax_line_length = 90\n",
        )
        .unwrap();
        let found = editorconfig_overrides(&root.join("a/A.java"));
        assert_eq!((found.indent_width, found.line_width), (None, Some(90)));
    }
}
