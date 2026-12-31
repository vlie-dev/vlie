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
use std::num::NonZeroU16;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use vlie_common::{AliasImports, IndentStyle, Language, StaticImports};

use crate::config::{self, ConfigError};

mod editorconfig;

pub use editorconfig::{
    EditorConfigLookup, EditorConfigProperties, SpecVersion, SpecVersionError,
    editorconfig_overrides, editorconfig_properties,
};

/// Indentation columns allowed for `indent_width`.
pub const INDENT_WIDTH_RANGE: std::ops::RangeInclusive<u8> = 1..=16;
/// Columns allowed for `line_width`.
pub const LINE_WIDTH_RANGE: std::ops::RangeInclusive<u16> = 40..=400;

/// Values allowed for `on_demand_threshold` and `static_on_demand_threshold`.
pub const ON_DEMAND_THRESHOLD_RANGE: std::ops::RangeInclusive<u16> = 1..=999;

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
    pub trim_trailing_whitespace: Option<bool>,
    pub insert_final_newline: Option<bool>,
    pub trim_final_newlines: Option<bool>,
    /// `static_imports` (Java).
    pub static_imports: Option<StaticImports>,
    /// `alias_imports` (Kotlin).
    pub alias_imports: Option<AliasImports>,
    /// `on_demand_threshold` (Java).
    pub on_demand_threshold: Option<NonZeroU16>,
    /// `static_on_demand_threshold` (Java).
    pub static_on_demand_threshold: Option<NonZeroU16>,
}

impl FormatOverrides {
    /// Returns `self` with every property `higher` sets replaced by it.
    #[must_use]
    pub fn overlaid_by(self, higher: Self) -> Self {
        Self {
            indent_style: higher.indent_style.or(self.indent_style),
            indent_width: higher.indent_width.or(self.indent_width),
            line_width: higher.line_width.or(self.line_width),
            trim_trailing_whitespace: higher.trim_trailing_whitespace.or(self.trim_trailing_whitespace),
            insert_final_newline: higher.insert_final_newline.or(self.insert_final_newline),
            trim_final_newlines: higher.trim_final_newlines.or(self.trim_final_newlines),
            static_imports: higher.static_imports.or(self.static_imports),
            alias_imports: higher.alias_imports.or(self.alias_imports),
            on_demand_threshold: higher.on_demand_threshold.or(self.on_demand_threshold),
            static_on_demand_threshold: higher
                .static_on_demand_threshold
                .or(self.static_on_demand_threshold),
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
    pub trim_trailing_whitespace: bool,
    pub insert_final_newline: bool,
    pub trim_final_newlines: bool,
    /// Where Java `import static` declarations sort.
    pub static_imports: StaticImports,
    /// Where Kotlin aliased imports sort.
    pub alias_imports: AliasImports,
    /// How many single-type imports of one package organize imports replaces
    /// with an on-demand import; `None` leaves Java imports as they are.
    pub on_demand_threshold: Option<NonZeroU16>,
    /// The same for single-static imports of one type.
    pub static_on_demand_threshold: Option<NonZeroU16>,
}

impl Default for FormatSettings {
    fn default() -> Self {
        Self {
            indent_style: IndentStyle::Spaces,
            indent_width: DEFAULT_INDENT_WIDTH,
            line_width: DEFAULT_LINE_WIDTH,
            trim_trailing_whitespace: true,
            insert_final_newline: true,
            trim_final_newlines: true,
            static_imports: StaticImports::default(),
            alias_imports: AliasImports::default(),
            on_demand_threshold: None,
            static_on_demand_threshold: None,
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
            trim_trailing_whitespace: layered.trim_trailing_whitespace.unwrap_or(defaults.trim_trailing_whitespace),
            insert_final_newline: layered.insert_final_newline.unwrap_or(defaults.insert_final_newline),
            trim_final_newlines: layered.trim_final_newlines.unwrap_or(defaults.trim_final_newlines),
            static_imports: layered.static_imports.unwrap_or(defaults.static_imports),
            alias_imports: layered.alias_imports.unwrap_or(defaults.alias_imports),
            on_demand_threshold: layered.on_demand_threshold,
            static_on_demand_threshold: layered.static_on_demand_threshold,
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
    let (foreign, language, home): (&[&'static str], _, _) = match name {
        "java" => (&["alias_imports"], "Java", "[format.kotlin]"),
        _ => (
            &[
                "static_imports",
                "on_demand_threshold",
                "static_on_demand_threshold",
            ],
            "Kotlin",
            "[format.java]",
        ),
    };
    if let Some(&foreign) = foreign.iter().find(|key| table.contains_key(**key)) {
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
    let threshold = |key: &str| {
        let value = ranged(
            key,
            i64::from(*ON_DEMAND_THRESHOLD_RANGE.start()),
            i64::from(*ON_DEMAND_THRESHOLD_RANGE.end()),
        )?;
        // The range check keeps the value a nonzero `u16`.
        Ok::<_, FormatConfigError>(
            value
                .and_then(|n| u16::try_from(n).ok())
                .and_then(NonZeroU16::new),
        )
    };
    let on_demand_threshold = threshold("on_demand_threshold")?;
    let static_on_demand_threshold = threshold("static_on_demand_threshold")?;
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
    let boolean = |key: &str| {
        table.get(key).map(|value| {
            value.as_bool().ok_or_else(|| invalid(key, value, "a boolean".to_owned()))
        }).transpose()
    };
    Ok(FormatOverrides {
        trim_trailing_whitespace: boolean("trim_trailing_whitespace")?,
        insert_final_newline: boolean("insert_final_newline")?,
        trim_final_newlines: boolean("trim_final_newlines")?,
        indent_style,
        static_imports,
        alias_imports,
        on_demand_threshold,
        static_on_demand_threshold,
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

/// The observable generation of a configuration file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
    len: u64,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}

impl Stamp {
    fn of(path: &Path) -> Option<Self> {
        let metadata = fs::metadata(path).ok()?;
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt as _;
        Some(Self {
            modified: metadata.modified().ok(),
            created: metadata.created().ok(),
            len: metadata.len(),
            #[cfg(unix)]
            identity: (metadata.dev(), metadata.ino(), metadata.ctime(), metadata.ctime_nsec()),
        })
    }
}

/// Finds the configuration of each file (or uses an explicit file) and
/// shares parsed format sections across requests.
#[derive(Clone, Default)]
pub struct FormatConfigs {
    loaded: Arc<Mutex<FxHashMap<PathBuf, Arc<Slot>>>>,
    explicit: Option<PathBuf>,
}

type Loaded = (Stamp, Arc<FormatSection>, bool);
type Slot = Mutex<Option<Loaded>>;

impl FormatConfigs {
    /// Uses an explicit configuration file for all target paths, or discovers
    /// the configuration for each target when no file is supplied.
    ///
    /// # Errors
    /// Returns the configuration error if the explicit file cannot be loaded.
    pub fn new(path: Option<&Path>) -> Result<Self, ConfigError> {
        let Some(path) = path else {
            return Ok(Self::default());
        };
        let configs = Self {
            explicit: Some(path.to_path_buf()),
            ..Self::default()
        };
        let _ = configs.section_for(path)?;
        Ok(configs)
    }

    /// The configuration file selected for a target, if one is available.
    pub fn config_path_for(&self, path: &Path) -> Option<PathBuf> {
        // Keep the explicit path for subsequent target lookups.
        self.explicit.clone().or_else(|| {
            normalize_path(path)
                .parent()
                .and_then(config::find_config_file)
        })
    }

    /// The `[format]` tables of the selected configuration for `path`, or the
    /// defaults when there is none.
    ///
    /// # Errors
    ///
    /// Returns the [`ConfigError`] of a malformed configuration.
    pub fn section_for(&self, path: &Path) -> Result<Arc<FormatSection>, ConfigError> {
        self.section_for_observing(path, |_, _| {})
    }

    /// Resolve the nearest format section and report whether its file contains
    /// ignored daemon settings. The observer receives the accepted snapshot
    /// after all cache locks have been released.
    ///
    /// # Errors
    /// Returns the configuration error of a malformed file.
    pub fn section_for_observing(
        &self,
        path: &Path,
        observe: impl FnOnce(&Path, bool),
    ) -> Result<Arc<FormatSection>, ConfigError> {
        self.section_with_loader(path, observe, config::load)
    }

    fn section_with_loader(
        &self,
        path: &Path,
        observe: impl FnOnce(&Path, bool),
        load: impl Fn(&Path) -> Result<config::Config, ConfigError>,
    ) -> Result<Arc<FormatSection>, ConfigError> {
        loop {
            let Some(config_path) = self.config_path_for(path) else {
                return Ok(Arc::default());
            };
            vlie_common::filesystem::check_workspace(&config_path).map_err(|source| {
                ConfigError::Io {
                    path: config_path.clone(),
                    source,
                }
            })?;
            let slot = Arc::clone(
                self.loaded.lock().entry(config_path.clone()).or_default(),
            );
            let stamp = {
                let current = slot.lock();
                let stamp = Stamp::of(&config_path);
                if let Some((seen, section, ignored)) = current.as_ref()
                    && Some(*seen) == stamp
                {
                    let (section, ignored) = (Arc::clone(section), *ignored);
                    drop(current);
                    observe(&config_path, ignored);
                    return Ok(section);
                }
                stamp
            };
            let parsed = load(&config_path);
            if self.config_path_for(path).as_ref() != Some(&config_path) {
                continue;
            }

            let result = {
                let mut current = slot.lock();
                if Stamp::of(&config_path) != stamp {
                    continue;
                }
                if let Some((seen, section, ignored)) = current.as_ref()
                    && Some(*seen) == stamp
                {
                    Ok((Arc::clone(section), *ignored))
                } else {
                    *current = None;
                    parsed.map(|config| {
                        let section = Arc::new(config.format);
                        if let Some(stamp) = stamp {
                            *current = Some((stamp, Arc::clone(&section), config.daemon_ignored));
                        }
                        (section, config.daemon_ignored)
                    })
                }
            };
            observe(&config_path, result.as_ref().is_ok_and(|(_, ignored)| *ignored));
            return result.map(|(section, _)| section);
        }
    }

    /// Warnings for workspace configuration files read by this resolver.
    pub fn daemon_warnings(&self) -> Vec<String> {
        let slots: Vec<_> = self.loaded.lock().iter()
            .map(|(path, slot)| (path.clone(), Arc::clone(slot)))
            .collect();
        let mut paths: Vec<_> = slots.into_iter()
            .filter_map(|(path, slot)| {
                let current = slot.lock();
                let (stamp, _, ignored) = current.as_ref()?;
                (*ignored && Stamp::of(&path) == Some(*stamp)).then_some(path)
            })
            .collect();
        paths.sort_unstable();
        paths.into_iter()
            .map(|path| format!("{}: {}", path.display(), config::WORKSPACE_DAEMON_WARNING))
            .collect()
    }

    /// The settings for the file at `path` written in `language`, given the
    /// options `editor` supplies (see [`FormatSection::resolve`]).
    ///
    /// # Errors
    ///
    /// Returns the [`ConfigError`] of a malformed configuration.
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
mod tests;
