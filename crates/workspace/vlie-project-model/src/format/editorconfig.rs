// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The EditorConfig 0.17.2 core: the files above a source file, their
//! sections matched by glob, every property they set, and the formatter's
//! typed view of those properties.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use vlie_core::IndentStyle;

use self::glob::Glob;
use super::{
    FormatOverrides, INDENT_WIDTH_RANGE, LINE_WIDTH_RANGE, normalize_path, parse_indent_style,
};

mod glob;
/// Line-level EditorConfig document parser.
pub mod parser;

const EDITORCONFIG_FILE_NAME: &str = ".editorconfig";

/// The properties whose values the specification compares without case, so a
/// core reports them in lowercase. Every other value keeps its spelling.
const CASE_INSENSITIVE_VALUES: [&str; 7] = [
    "charset",
    "end_of_line",
    "indent_size",
    "indent_style",
    "insert_final_newline",
    "tab_width",
    "trim_trailing_whitespace",
];

/// A version of the EditorConfig specification.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SpecVersion {
    pub major: u16,
    pub minor: u16,
    pub patch: u16,
}

impl SpecVersion {
    /// The version the resolver implements.
    pub const CURRENT: Self = Self {
        major: 0,
        minor: 17,
        patch: 2,
    };

    /// The first version in which `indent_style = tab` implies
    /// `indent_size = tab`.
    const TAB_IMPLIES_INDENT_SIZE: Self = Self {
        major: 0,
        minor: 9,
        patch: 0,
    };
}

impl std::fmt::Display for SpecVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// A text that is not a `major.minor.patch` version.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("invalid EditorConfig version {0}: expected major.minor.patch")]
pub struct SpecVersionError(String);

impl FromStr for SpecVersion {
    type Err = SpecVersionError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let mut parts = text.split('.').map(str::parse::<u16>);
        match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some(Ok(major)), Some(Ok(minor)), Some(Ok(patch)), None) => Ok(Self {
                major,
                minor,
                patch,
            }),
            _ => Err(SpecVersionError(text.to_owned())),
        }
    }
}

/// Every property the `.editorconfig` files above one file set for it, keyed
/// by lowercase name and ordered by it.
///
/// Properties the formatter does not know are kept, and so is the value
/// `unset`: a consumer treats that property as not set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EditorConfigProperties(BTreeMap<String, String>);

impl EditorConfigProperties {
    /// The value of the property `name`, given in lowercase.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }

    /// The properties as `(name, value)` pairs in name order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
    }

    fn set(&mut self, name: String, value: &str) {
        let value = if CASE_INSENSITIVE_VALUES.contains(&name.as_str()) {
            value.to_ascii_lowercase()
        } else {
            value.to_owned()
        };
        self.0.insert(name, value);
    }

    /// Adds the indentation properties that follow from the ones the files
    /// set.
    fn derive_indentation(&mut self, version: SpecVersion) {
        if version >= SpecVersion::TAB_IMPLIES_INDENT_SIZE
            && self.get("indent_style") == Some("tab")
            && self.get("indent_size").is_none()
        {
            self.set("indent_size".to_owned(), "tab");
        }
        if self.get("indent_size") == Some("tab")
            && let Some(width) = self.0.get("tab_width").cloned()
        {
            self.0.insert("indent_size".to_owned(), width);
        }
        if self.get("tab_width").is_none()
            && let Some(size) = self.0.get("indent_size").filter(|size| *size != "tab")
        {
            self.0.insert("tab_width".to_owned(), size.clone());
        }
    }
}

/// How `.editorconfig` files are looked up. The default is what the formatter
/// uses; the conformance adapter changes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorConfigLookup {
    /// The name of the configuration file read in each directory. Its casing
    /// is matched as the file system matches it.
    pub file_name: PathBuf,
    /// The specification version whose behaviour to follow.
    pub version: SpecVersion,
}

impl Default for EditorConfigLookup {
    fn default() -> Self {
        Self {
            file_name: PathBuf::from(EDITORCONFIG_FILE_NAME),
            version: SpecVersion::CURRENT,
        }
    }
}

/// Access to the configuration files and directory boundary of a workspace.
pub trait EditorConfigSource {
    /// Whether lookup may enter this directory.
    fn contains(&self, directory: &Path) -> bool;

    /// Read the configuration text, rejecting files larger than `limit`.
    ///
    /// # Errors
    /// Returns an error when the file is absent, invalid, or unreadable.
    fn read(&self, path: &Path, limit: u64) -> io::Result<String>;
}

/// The regular-file adapter used by workspace and standalone lookup.
pub struct WorkspaceEditorConfigSource;

impl EditorConfigSource for WorkspaceEditorConfigSource {
    fn contains(&self, directory: &Path) -> bool {
        vlie_runtime::filesystem::workspace_contains(directory)
    }

    fn read(&self, path: &Path, limit: u64) -> io::Result<String> {
        crate::regular_file::read_workspace_text(path, limit)
    }
}

struct OwnedSection {
    name: String,
    pairs: Vec<(String, String)>,
}

impl EditorConfigLookup {
    /// Resolves every property that applies to the file at `path`, which need
    /// not exist. Files nearer the source win, later sections of one file win,
    /// and a file with `root = true` ends the search.
    #[must_use]
    pub fn properties(&self, path: &Path) -> EditorConfigProperties {
        self.properties_from(&normalize_path(path), &WorkspaceEditorConfigSource)
    }

    /// Resolve properties using a workspace's configuration source. `path`
    /// is an absolute, lexically normalized source path.
    #[must_use]
    pub fn properties_from(
        &self,
        path: &Path,
        source: &impl EditorConfigSource,
    ) -> EditorConfigProperties {
        const MAX_EDITORCONFIG_BYTES: u64 = 1024 * 1024;
        let mut files: Vec<(&Path, Vec<OwnedSection>)> = Vec::new();
        for dir in path.ancestors().skip(1) {
            if !source.contains(dir) {
                break;
            }
            let config = dir.join(&self.file_name);
            let Ok(text) = source.read(&config, MAX_EDITORCONFIG_BYTES) else {
                continue;
            };
            let parsed = parser::parse(&text);
            let root = parsed.root;
            let owned_sections: Vec<OwnedSection> = parsed
                .sections
                .into_iter()
                .map(|section| OwnedSection {
                    name: section.name.to_owned(),
                    pairs: section
                        .pairs
                        .into_iter()
                        .map(|(k, v)| (k, v.to_owned()))
                        .collect(),
                })
                .collect();
            files.push((dir, owned_sections));
            if root {
                break;
            }
        }
        let mut properties = EditorConfigProperties::default();
        for (dir, sections) in files.into_iter().rev() {
            let Some(relative) = relative_path(dir, path) else {
                continue;
            };
            for section in sections {
                if Glob::new(&section.name).matches(&relative) {
                    for (key, value) in section.pairs {
                        properties.set(key, &value);
                    }
                }
            }
        }
        properties.derive_indentation(self.version);
        properties
    }
}

/// `path` below `dir` with `/` between its components. A `\` that is part of a
/// name, as it may be outside Windows, stays.
fn relative_path(dir: &Path, path: &Path) -> Option<String> {
    let parts: Vec<_> = path
        .strip_prefix(dir)
        .ok()?
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect();
    Some(parts.join("/"))
}

/// Resolves every property the `.editorconfig` files above `path` set for it,
/// as EditorConfig 0.17.2 defines. The file at `path` need not exist.
#[must_use]
pub fn editorconfig_properties(path: &Path) -> EditorConfigProperties {
    EditorConfigLookup::default().properties(path)
}

/// The formatter settings among [`editorconfig_properties`] of `path`
/// (`indent_style`, `indent_size`, `tab_width`, `max_line_length`,
/// `trim_trailing_whitespace`, and `insert_final_newline`). A
/// value outside the range the formatter accepts is ignored, as the
/// EditorConfig specification asks of a value a tool cannot use.
#[must_use]
pub fn editorconfig_overrides(path: &Path) -> FormatOverrides {
    overrides_of(&editorconfig_properties(path))
}

fn overrides_of(properties: &EditorConfigProperties) -> FormatOverrides {
    let get = |name: &str| properties.get(name).filter(|value| *value != "unset");
    let indent_style = get("indent_style").and_then(parse_indent_style);
    let tab_width = get("tab_width").and_then(width);
    let indent_width = match get("indent_size") {
        Some("tab") => tab_width,
        Some(raw) => width(raw),
        None if indent_style == Some(IndentStyle::Tabs) => tab_width,
        None => None,
    };
    let line_width = get("max_line_length")
        .and_then(|raw| raw.parse::<u16>().ok())
        .filter(|n| LINE_WIDTH_RANGE.contains(n));
    FormatOverrides {
        indent_style,
        indent_width,
        line_width,
        trim_trailing_whitespace: get("trim_trailing_whitespace").and_then(|raw| raw.parse().ok()),
        insert_final_newline: get("insert_final_newline").and_then(|raw| raw.parse().ok()),
        ..FormatOverrides::default()
    }
}

fn width(raw: &str) -> Option<u8> {
    raw.parse::<u8>()
        .ok()
        .filter(|n| INDENT_WIDTH_RANGE.contains(n))
}
