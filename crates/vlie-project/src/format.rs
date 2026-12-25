// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Formatter settings: the `.vlie.toml` `[format]` tables, `.editorconfig`
//! lookup, and the per-file resolution every formatting entry point shares
//! (`SPC-0770`, `SPC-0340`).
//!
//! The resolved [`FormatSettings`] are plain data. The `vlie fmt` command and
//! `vlie lsp` each turn them into formatter options, so both produce the same
//! layout for a file.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use vlie_common::{AliasImports, IndentStyle, Language, StaticImports};

use crate::config::{self, ConfigError};

mod editorconfig;

pub use editorconfig::editorconfig_overrides;

/// Indentation columns allowed for `indent_width`.
pub const INDENT_WIDTH_RANGE: std::ops::RangeInclusive<u8> = 1..=16;
/// Columns allowed for `line_width`.
pub const LINE_WIDTH_RANGE: std::ops::RangeInclusive<u16> = 40..=400;

const DEFAULT_INDENT_WIDTH: u8 = 4;
const DEFAULT_LINE_WIDTH: u16 = 120;

pub(crate) fn parse_indent_style(raw: &str) -> Option<IndentStyle> {
    match raw {
        "space" => Some(IndentStyle::Spaces),
        "tab" => Some(IndentStyle::Tabs),
        _ => None,
    }
}

/// A set of formatter properties where each one may be absent. Every
/// settings layer (the editor, `.editorconfig`, `[format]`, and a language
/// table) is one of these.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct FormatOverrides {
    pub indent_style: Option<IndentStyle>,
    pub indent_width: Option<u8>,
    pub line_width: Option<u16>,
    /// `static_imports` (Java).
    pub static_imports: Option<StaticImports>,
    /// `alias_imports` (Kotlin).
    pub alias_imports: Option<AliasImports>,
}

impl FormatOverrides {
    /// Returns `self` with every property `higher` sets replaced by it.
    #[must_use]
    pub fn overlaid_by(self, higher: Self) -> Self {
        Self {
            indent_style: higher.indent_style.or(self.indent_style),
            indent_width: higher.indent_width.or(self.indent_width),
            line_width: higher.line_width.or(self.line_width),
            static_imports: higher.static_imports.or(self.static_imports),
            alias_imports: higher.alias_imports.or(self.alias_imports),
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
    pub indent_style: IndentStyle,
    pub indent_width: u8,
    pub line_width: u16,
    /// Where Java `import static` declarations sort.
    pub static_imports: StaticImports,
    /// Where Kotlin aliased imports sort.
    pub alias_imports: AliasImports,
}

impl Default for FormatSettings {
    fn default() -> Self {
        Self {
            indent_style: IndentStyle::Spaces,
            indent_width: DEFAULT_INDENT_WIDTH,
            line_width: DEFAULT_LINE_WIDTH,
            static_imports: StaticImports::default(),
            alias_imports: AliasImports::default(),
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
            static_imports: layered.static_imports.unwrap_or(defaults.static_imports),
            alias_imports: layered.alias_imports.unwrap_or(defaults.alias_imports),
        }
    }
}

/// A `[format]` table or `[format.<language>]` table with a bad entry.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum FormatConfigError {
    #[error("invalid {table}.{key} {raw}: expected {expected}")]
    InvalidValue {
        table: String,
        key: String,
        raw: String,
        expected: String,
    },
    #[error("{table}.{key} is not allowed in a language table: set it in [format]")]
    SharedOnlyKey { table: String, key: &'static str },
    #[error("{table}.{key} does not apply to {language}: set it in {home}")]
    OtherLanguageKey {
        table: String,
        key: &'static str,
        language: &'static str,
        home: &'static str,
    },
}

/// Reads the `format` value of a parsed `.vlie.toml`.
pub(crate) fn parse_section(
    value: Option<&toml::Value>,
) -> Result<FormatSection, FormatConfigError> {
    let Some(value) = value else {
        return Ok(FormatSection::default());
    };
    let table = value
        .as_table()
        .ok_or_else(|| FormatConfigError::InvalidValue {
            table: ".vlie.toml".to_owned(),
            key: "format".to_owned(),
            raw: value.to_string(),
            expected: "a table".to_owned(),
        })?;
    let use_editorconfig = table
        .get("use_editorconfig")
        .map(|value| {
            value
                .as_bool()
                .ok_or_else(|| FormatConfigError::InvalidValue {
                    table: "[format]".to_owned(),
                    key: "use_editorconfig".to_owned(),
                    raw: value.to_string(),
                    expected: "a boolean".to_owned(),
                })
        })
        .transpose()?;
    Ok(FormatSection {
        use_editorconfig,
        shared: overrides("[format]", table)?,
        java: language_overrides(table, "java")?,
        kotlin: language_overrides(table, "kotlin")?,
    })
}

fn language_overrides(
    format: &toml::Table,
    name: &str,
) -> Result<FormatOverrides, FormatConfigError> {
    let Some(value) = format.get(name) else {
        return Ok(FormatOverrides::default());
    };
    let label = format!("[format.{name}]");
    let table = value
        .as_table()
        .ok_or_else(|| FormatConfigError::InvalidValue {
            table: "[format]".to_owned(),
            key: name.to_owned(),
            raw: value.to_string(),
            expected: "a table".to_owned(),
        })?;
    if table.contains_key("use_editorconfig") {
        return Err(FormatConfigError::SharedOnlyKey {
            table: label,
            key: "use_editorconfig",
        });
    }
    // Each import setting orders one language's imports, so the other
    // language's table refuses it instead of silently ignoring it.
    let (foreign, language, home) = match name {
        "java" => ("alias_imports", "Java", "[format.kotlin]"),
        _ => ("static_imports", "Kotlin", "[format.java]"),
    };
    if table.contains_key(foreign) {
        return Err(FormatConfigError::OtherLanguageKey {
            table: label,
            key: foreign,
            language,
            home,
        });
    }
    overrides(&label, table)
}

fn overrides(table_name: &str, table: &toml::Table) -> Result<FormatOverrides, FormatConfigError> {
    let invalid =
        |key: &str, value: &toml::Value, expected: String| FormatConfigError::InvalidValue {
            table: table_name.to_owned(),
            key: key.to_owned(),
            raw: value.to_string(),
            expected,
        };
    let ranged = |key: &str, min: i64, max: i64| {
        table
            .get(key)
            .map(|value| {
                value
                    .as_integer()
                    .filter(|n| (min..=max).contains(n))
                    .ok_or_else(|| invalid(key, value, format!("an integer from {min} to {max}")))
            })
            .transpose()
    };
    let indent_style = table
        .get("indent_style")
        .map(|value| {
            value
                .as_str()
                .and_then(parse_indent_style)
                .ok_or_else(|| invalid("indent_style", value, "\"space\" or \"tab\"".to_owned()))
        })
        .transpose()?;
    let indent_width = ranged(
        "indent_width",
        i64::from(*INDENT_WIDTH_RANGE.start()),
        i64::from(*INDENT_WIDTH_RANGE.end()),
    )?;
    let line_width = ranged(
        "line_width",
        i64::from(*LINE_WIDTH_RANGE.start()),
        i64::from(*LINE_WIDTH_RANGE.end()),
    )?;
    let static_imports = table
        .get("static_imports")
        .map(|value| {
            value
                .as_str()
                .and_then(StaticImports::parse)
                .ok_or_else(|| invalid("static_imports", value, "\"last\" or \"first\"".to_owned()))
        })
        .transpose()?;
    let alias_imports = table
        .get("alias_imports")
        .map(|value| {
            value
                .as_str()
                .and_then(AliasImports::parse)
                .ok_or_else(|| invalid("alias_imports", value, "\"sorted\" or \"last\"".to_owned()))
        })
        .transpose()?;
    Ok(FormatOverrides {
        indent_style,
        static_imports,
        alias_imports,
        // The range check above keeps both values inside the target types.
        indent_width: indent_width.and_then(|n| u8::try_from(n).ok()),
        line_width: line_width.and_then(|n| u16::try_from(n).ok()),
    })
}

/// Makes `path` absolute and removes `.` and `..` components without
/// touching the file system, so an ancestor walk of the result never leaves
/// the directory the path names (`../other/A.java` is not under the current
/// directory).
#[must_use]
pub fn normalize_path(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut out = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// The identity of a `.vlie.toml` as last read: a change to either field
/// makes [`FormatConfigs`] read the file again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
}

impl Stamp {
    fn of(path: &Path) -> Self {
        let metadata = fs::metadata(path).ok();
        Self {
            modified: metadata.as_ref().and_then(|m| m.modified().ok()),
            len: metadata.map_or(0, |m| m.len()),
        }
    }
}

/// Finds the nearest `.vlie.toml` of each file and keeps its parsed
/// `[format]` tables, so `vlie fmt` and `vlie lsp` give a file the same
/// settings whichever workspace folder or directory it sits in. An edited
/// `.vlie.toml` is read again on the next lookup. Clones share one cache.
#[derive(Clone, Default)]
pub struct FormatConfigs {
    loaded: Arc<Mutex<FxHashMap<PathBuf, Loaded>>>,
}

/// A parsed `.vlie.toml` and the stamp it was read at.
type Loaded = (Stamp, Arc<FormatSection>, bool);

impl FormatConfigs {
    /// The `[format]` tables of the nearest `.vlie.toml` above `path`, or the
    /// defaults when there is none.
    ///
    /// # Errors
    ///
    /// Returns the [`ConfigError`] of a malformed `.vlie.toml`.
    pub fn section_for(&self, path: &Path) -> Result<Arc<FormatSection>, ConfigError> {
        self.section_for_observing(path, |_, _| {})
    }

    /// Resolve the nearest format section and report whether its file contains
    /// ignored daemon settings. The observer sees cached and freshly read
    /// entries alike, in the order they are read. It must not re-enter this
    /// resolver while the cache is locked.
    ///
    /// # Errors
    /// Returns the configuration error of a malformed file.
    pub fn section_for_observing(
        &self,
        path: &Path,
        observe: impl FnOnce(&Path, bool),
    ) -> Result<Arc<FormatSection>, ConfigError> {
        let path = normalize_path(path);
        let Some(config_path) = path.parent().and_then(config::find_config_file) else {
            return Ok(Arc::default());
        };
        let stamp = Stamp::of(&config_path);
        let mut loaded = self.loaded.lock();
        if let Some((seen, section, ignored)) = loaded.get(&config_path)
            && *seen == stamp
        {
            observe(&config_path, *ignored);
            return Ok(Arc::clone(section));
        }
        let config = match config::load(&config_path) {
            Ok(config) => config,
            Err(error) => {
                loaded.remove(&config_path);
                observe(&config_path, false);
                return Err(error);
            }
        };
        observe(&config_path, config.daemon_ignored);
        let section = Arc::new(config.format);
        loaded.insert(
            config_path,
            (stamp, Arc::clone(&section), config.daemon_ignored),
        );
        Ok(section)
    }

    /// Warnings for workspace configuration files read by this resolver.
    pub fn daemon_warnings(&self) -> Vec<String> {
        let loaded = self.loaded.lock();
        let mut paths: Vec<_> = loaded
            .iter()
            .filter(|(_, (_, _, ignored))| *ignored)
            .map(|(path, _)| path)
            .collect();
        paths.sort_unstable();
        paths
            .into_iter()
            .map(|path| format!("{}: {}", path.display(), config::WORKSPACE_DAEMON_WARNING))
            .collect()
    }

    /// The settings for the file at `path` written in `language`, given the
    /// options `editor` supplies (see [`FormatSection::resolve`]).
    ///
    /// # Errors
    ///
    /// Returns the [`ConfigError`] of a malformed `.vlie.toml`.
    pub fn resolve(
        &self,
        language: Language,
        path: &Path,
        editor: FormatOverrides,
    ) -> Result<FormatSettings, ConfigError> {
        let path = normalize_path(path);
        Ok(self.section_for(&path)?.resolve(language, &path, editor))
    }
}

#[cfg(test)]
mod tests {
    use super::editorconfig::section_regex;
    use super::*;
    use crate::config::parse;

    fn section(toml: &str) -> FormatSection {
        parse(toml, Path::new(".vlie.toml")).unwrap().format
    }

    fn error(toml: &str) -> String {
        match parse(toml, Path::new(".vlie.toml")) {
            Err(ConfigError::Format(e)) => e.to_string(),
            other => panic!("expected a format error, got {other:?}"),
        }
    }

    fn matches(header: &str, relative: &str) -> bool {
        section_regex(header).is_some_and(|re| re.is_match(relative))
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
    fn import_settings_resolve_per_language_and_default_to_the_established_order() {
        let dir = tempfile::tempdir().unwrap();
        let resolve = |config: &FormatSection, language, file: &str| {
            config.resolve(language, &dir.path().join(file), FormatOverrides::default())
        };
        let none = FormatSection::default();
        let java = resolve(&none, Language::Java, "A.java");
        assert_eq!(
            (java.static_imports, java.alias_imports),
            (StaticImports::Last, AliasImports::Sorted)
        );
        let config = section(
            "[format]\nstatic_imports = \"first\"\n[format.java]\nstatic_imports = \"last\"\n\
             [format.kotlin]\nalias_imports = \"last\"\n",
        );
        assert_eq!(
            resolve(&config, Language::Java, "A.java").static_imports,
            StaticImports::Last
        );
        for (language, file) in [
            (Language::Kotlin, "A.kt"),
            (Language::KotlinScript, "b.kts"),
        ] {
            let kotlin = resolve(&config, language, file);
            assert_eq!(kotlin.alias_imports, AliasImports::Last);
            assert_eq!(kotlin.static_imports, StaticImports::First);
        }
    }

    #[test]
    fn rejects_bad_import_settings_naming_the_table_and_key() {
        let cases = [
            (
                "[format]\nstatic_imports = \"top\"",
                "[format].static_imports",
            ),
            (
                "[format.java]\nstatic_imports = 1",
                "[format.java].static_imports",
            ),
            (
                "[format.kotlin]\nalias_imports = \"end\"",
                "[format.kotlin].alias_imports",
            ),
            (
                "[format.java]\nalias_imports = \"last\"",
                "[format.java].alias_imports",
            ),
            (
                "[format.kotlin]\nstatic_imports = \"first\"",
                "[format.kotlin].static_imports",
            ),
        ];
        for (toml, expected) in cases {
            let message = error(toml);
            assert!(message.contains(expected), "{toml}: {message}");
        }
    }

    #[test]
    fn rejects_invalid_values_and_shared_only_keys() {
        assert!(error("[format]\nindent_style = \"tabs\"").contains("[format].indent_style"));
        assert!(error("[format.java]\nindent_width = 0").contains("[format.java].indent_width"));
        assert!(error("[format.kotlin]\nline_width = 9000").contains("[format.kotlin].line_width"));
        assert!(error("[format.kotlin]\nuse_editorconfig = false").contains("use_editorconfig"));
    }

    /// A value of the wrong type names its table and key.
    #[test]
    fn rejects_wrong_types_naming_the_table_and_key() {
        let cases = [
            ("[format]\nindent_style = 2", "[format].indent_style"),
            ("[format]\nindent_width = \"four\"", "[format].indent_width"),
            ("[format]\nline_width = true", "[format].line_width"),
            (
                "[format]\nuse_editorconfig = \"no\"",
                "[format].use_editorconfig",
            ),
            (
                "[format.java]\nindent_style = 1",
                "[format.java].indent_style",
            ),
            (
                "[format.java]\nindent_width = 2.5",
                "[format.java].indent_width",
            ),
            (
                "[format.kotlin]\nindent_width = \"four\"",
                "[format.kotlin].indent_width",
            ),
            (
                "[format.kotlin]\nline_width = [1]",
                "[format.kotlin].line_width",
            ),
            ("[format]\njava = 2", "[format].java"),
            ("[format]\nkotlin = \"x\"", "[format].kotlin"),
            ("format = 3", ".vlie.toml.format"),
        ];
        for (toml, expected) in cases {
            let message = error(toml);
            assert!(message.contains(expected), "{toml}: {message}");
        }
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
            "[*.kts]\nindent_size = 3\n[*.java]\nindent_size = unset\n",
        )
        .unwrap();
        let java = editorconfig_overrides(&root.join("src/A.java"));
        assert_eq!(java.indent_style, Some(IndentStyle::Tabs));
        // `unset` removes `indent_size`, so tab indentation uses `tab_width`.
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

    /// `unset` removes an inherited value instead of storing it.
    #[test]
    fn unset_removes_an_inherited_property() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(".editorconfig"),
            "root = true\n[*]\nmax_line_length = 90\n[*.java]\nmax_line_length = unset\n",
        )
        .unwrap();
        assert_eq!(
            editorconfig_overrides(&dir.path().join("A.java")).line_width,
            None
        );
        assert_eq!(
            editorconfig_overrides(&dir.path().join("A.kt")).line_width,
            Some(90)
        );
    }

    /// EditorConfig's `**` matches any string, `/` included, wherever it sits.
    #[test]
    fn glob_translation_follows_editorconfig_semantics() {
        assert!(matches("src/**.java", "src/D.java"));
        assert!(matches("src/**.java", "src/a/b/C.java"));
        assert!(!matches("src/**.java", "lib/C.java"));
        assert!(matches("**/a/**.java", "src/a/b/C.java"));
        assert!(matches("*.java", "src/a/C.java"));
        assert!(matches("*", "x/y.kt"));
        assert!(matches("src/*.java", "src/C.java"));
        assert!(!matches("src/*.java", "src/a/C.java"));
        assert!(matches("/src/*.java", "src/C.java"));
        assert!(!matches("/A.java", "src/A.java"));
        assert!(matches("*.{java,kt}", "a/B.kt"));
        assert!(!matches("*.{java,kt}", "a/B.kts"));
        assert!(matches("file{1..3}.kt", "file2.kt"));
        assert!(!matches("file{1..3}.kt", "file4.kt"));
        assert!(matches("{one}.kt", "{one}.kt"));
        assert!(matches("[ab].kt", "a.kt"));
        assert!(!matches("[!ab].kt", "a.kt"));
        assert!(matches("?.kt", "z.kt"));
        assert!(!matches("?.kt", "zz.kt"));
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
            indent_style: Some(IndentStyle::Tabs),
            indent_width: Some(8),
            line_width: None,
            ..FormatOverrides::default()
        };
        let plain = FormatSection::default().resolve(Language::Java, &path, editor);
        assert_eq!(
            (plain.indent_style, plain.indent_width, plain.line_width),
            (IndentStyle::Tabs, 2, 80)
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

    /// A `..` operand names the sibling project's files, so that project's
    /// `.vlie.toml` and `.editorconfig` apply, not the current directory's.
    #[test]
    fn normalize_path_removes_parent_components() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert_eq!(
            normalize_path(&root.join("proj/../other/./A.java")),
            root.join("other/A.java")
        );
        fs::create_dir_all(root.join("proj")).unwrap();
        fs::create_dir_all(root.join("other")).unwrap();
        fs::write(root.join("proj/.editorconfig"), "[*]\nindent_size = 2\n").unwrap();
        let found = editorconfig_overrides(&root.join("proj/../other/A.java"));
        assert_eq!(found.indent_width, None);
    }

    #[test]
    fn daemon_keys_in_format_config_warn_once_per_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(
            root.join(".vlie.toml"),
            "[daemon]\nenabled = false\n[format]\nindent_width = 2",
        )
        .unwrap();
        let configs = FormatConfigs::default();
        for path in ["A.java", "B.kt"] {
            configs.section_for(&root.join(path)).unwrap();
        }
        let warnings = configs.daemon_warnings();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains(config::WORKSPACE_DAEMON_WARNING));
        fs::write(root.join(".vlie.toml"), "[format]\nindent_width = 3").unwrap();
        configs.section_for(&root.join("A.java")).unwrap();
        assert!(configs.daemon_warnings().is_empty());
    }

    /// The cache serves the nearest `.vlie.toml` of each file and reads an
    /// edited one again.
    #[test]
    fn format_configs_resolve_the_nearest_config_and_notice_edits() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("pkg")).unwrap();
        fs::write(root.join(".vlie.toml"), "[format]\nindent_width = 3\n").unwrap();
        fs::write(root.join("pkg/.vlie.toml"), "[format]\nindent_width = 2\n").unwrap();
        let configs = FormatConfigs::default();
        let width = |path: &str| {
            configs
                .resolve(Language::Java, &root.join(path), FormatOverrides::default())
                .unwrap()
                .indent_width
        };
        assert_eq!((width("A.java"), width("pkg/B.java")), (3, 2));
        fs::write(root.join("pkg/.vlie.toml"), "[format]\nindent_width = 5\n").unwrap();
        assert_eq!(width("pkg/B.java"), 5);
        fs::write(root.join("pkg/.vlie.toml"), "[format]\nindent_width = 99\n").unwrap();
        assert!(
            configs
                .resolve(
                    Language::Java,
                    &root.join("pkg/B.java"),
                    FormatOverrides::default()
                )
                .is_err()
        );
    }
}
