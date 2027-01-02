// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Standard source root conventions for Java and Kotlin projects.

use std::path::{Path, PathBuf};

use crate::discovery::WorkspaceSource;

/// Source root kind classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceRootKind {
    Source,
    Test,
    Resource,
    TestResource,
}

/// Source language hint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceLanguage {
    Java,
    Kotlin,
}

/// A detected source root entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRootEntry {
    /// Absolute path to the source root.
    pub path: PathBuf,
    /// Kind of source root.
    pub kind: SourceRootKind,
    /// Detected language (None for resource-only roots).
    pub language: Option<SourceLanguage>,
    /// Whether this root contains generated code.
    pub generated: bool,
    /// Optional package prefix override.
    pub package_prefix: Option<String>,
    /// Exclude patterns within this root.
    pub excludes: Vec<String>,
}

impl SourceRootEntry {
    pub fn new(path: PathBuf, kind: SourceRootKind, language: Option<SourceLanguage>) -> Self {
        Self {
            path,
            kind,
            language,
            generated: false,
            package_prefix: None,
            excludes: Vec::new(),
        }
    }
}

/// Apply standard source root conventions using workspace observations.
pub(crate) fn source_roots_from(
    source: &dyn WorkspaceSource,
    module_path: &Path,
) -> Vec<SourceRootEntry> {
    const CONVENTIONS: &[(&str, SourceRootKind, Option<SourceLanguage>)] = &[
        (
            "src/main/java",
            SourceRootKind::Source,
            Some(SourceLanguage::Java),
        ),
        (
            "src/main/kotlin",
            SourceRootKind::Source,
            Some(SourceLanguage::Kotlin),
        ),
        (
            "src/test/java",
            SourceRootKind::Test,
            Some(SourceLanguage::Java),
        ),
        (
            "src/test/kotlin",
            SourceRootKind::Test,
            Some(SourceLanguage::Kotlin),
        ),
        ("src/main/resources", SourceRootKind::Resource, None),
        ("src/test/resources", SourceRootKind::TestResource, None),
    ];

    CONVENTIONS
        .iter()
        .filter_map(|(dir, kind, lang)| {
            let path = vlie_core::join_path(module_path, Path::new(dir));
            source
                .is_directory(&path)
                .then(|| SourceRootEntry::new(path, *kind, *lang))
        })
        .collect()
}
