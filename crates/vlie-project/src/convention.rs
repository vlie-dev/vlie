// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Standard source root conventions for Java and Kotlin projects.

use std::path::{Path, PathBuf};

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

/// Apply standard source root conventions to a module directory.
pub fn detect_source_roots(module_path: &Path) -> Vec<SourceRootEntry> {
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
            let path = vlie_common::join_path(module_path, Path::new(dir));
            (vlie_common::filesystem::check_workspace(&path).is_ok() && path.is_dir())
                .then(|| SourceRootEntry::new(path, *kind, *lang))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn create_dir(dir: &Path, subdir: &str) {
        fs::create_dir_all(dir.join(subdir)).unwrap();
    }

    #[test]
    fn detect_java_source_and_test() {
        let dir = TempDir::new().unwrap();
        create_dir(dir.path(), "src/main/java");
        create_dir(dir.path(), "src/test/java");

        let roots = detect_source_roots(dir.path());
        assert_eq!(roots.len(), 2);
        assert!(
            roots
                .iter()
                .any(|r| r.kind == SourceRootKind::Source
                    && r.language == Some(SourceLanguage::Java))
        );
        assert!(roots.iter().any(|r| r.kind == SourceRootKind::Test && r.language == Some(SourceLanguage::Java)));
    }

    #[test]
    fn detect_kotlin_source_and_test() {
        let dir = TempDir::new().unwrap();
        create_dir(dir.path(), "src/main/kotlin");
        create_dir(dir.path(), "src/test/kotlin");

        let roots = detect_source_roots(dir.path());
        assert_eq!(roots.len(), 2);
        assert!(roots.iter().any(
            |r| r.kind == SourceRootKind::Source && r.language == Some(SourceLanguage::Kotlin)
        ));
        assert!(
            roots
                .iter()
                .any(|r| r.kind == SourceRootKind::Test
                    && r.language == Some(SourceLanguage::Kotlin))
        );
    }

    #[test]
    fn detect_mixed_java_and_kotlin() {
        let dir = TempDir::new().unwrap();
        create_dir(dir.path(), "src/main/java");
        create_dir(dir.path(), "src/main/kotlin");

        let roots = detect_source_roots(dir.path());
        assert_eq!(roots.len(), 2);
    }

    #[test]
    fn detect_resources() {
        let dir = TempDir::new().unwrap();
        create_dir(dir.path(), "src/main/resources");
        create_dir(dir.path(), "src/test/resources");

        let roots = detect_source_roots(dir.path());
        assert_eq!(roots.len(), 2);
        assert!(
            roots
                .iter()
                .any(|r| r.kind == SourceRootKind::Resource && r.language.is_none())
        );
        assert!(
            roots
                .iter()
                .any(|r| r.kind == SourceRootKind::TestResource && r.language.is_none())
        );
    }

    #[test]
    fn detect_all_conventions() {
        let dir = TempDir::new().unwrap();
        create_dir(dir.path(), "src/main/java");
        create_dir(dir.path(), "src/main/kotlin");
        create_dir(dir.path(), "src/test/java");
        create_dir(dir.path(), "src/test/kotlin");
        create_dir(dir.path(), "src/main/resources");
        create_dir(dir.path(), "src/test/resources");

        let roots = detect_source_roots(dir.path());
        assert_eq!(roots.len(), 6);
    }

    #[test]
    fn detect_nonexistent() {
        let dir = TempDir::new().unwrap();

        let roots = detect_source_roots(dir.path());
        assert!(roots.is_empty());
    }

    #[test]
    fn source_root_entry_new() {
        let path = PathBuf::from("/foo/bar");
        let entry = SourceRootEntry::new(
            path.clone(),
            SourceRootKind::Source,
            Some(SourceLanguage::Java),
        );
        assert_eq!(entry.path, path);
        assert_eq!(entry.kind, SourceRootKind::Source);
        assert_eq!(entry.language, Some(SourceLanguage::Java));
        assert!(!entry.generated);
        assert!(entry.package_prefix.is_none());
        assert!(entry.excludes.is_empty());
    }

    #[test]
    fn detect_only_test_source() {
        let dir = TempDir::new().unwrap();
        create_dir(dir.path(), "src/test/java");
        create_dir(dir.path(), "src/test/kotlin");

        let roots = detect_source_roots(dir.path());
        assert_eq!(roots.len(), 2);
        assert!(roots.iter().all(|r| r.kind == SourceRootKind::Test));
    }

    #[test]
    fn detect_only_resources() {
        let dir = TempDir::new().unwrap();
        create_dir(dir.path(), "src/main/resources");

        let roots = detect_source_roots(dir.path());
        assert_eq!(roots.len(), 1);
        let root = &roots[0];
        assert_eq!(root.kind, SourceRootKind::Resource);
        assert!(root.language.is_none());
    }

    #[test]
    fn source_root_paths_are_absolute() {
        let dir = TempDir::new().unwrap();
        create_dir(dir.path(), "src/main/java");
        create_dir(dir.path(), "src/main/kotlin");

        let roots = detect_source_roots(dir.path());
        assert!(roots.iter().all(|r| r.path.is_absolute()));
    }

    #[test]
    fn source_root_paths_join_correctly() {
        let dir = TempDir::new().unwrap();
        create_dir(dir.path(), "src/test/resources");

        let roots = detect_source_roots(dir.path());
        assert_eq!(roots.len(), 1);
        assert_eq!(roots[0].path, dir.path().join("src/test/resources"));
    }

    #[test]
    fn detect_java_only() {
        let dir = TempDir::new().unwrap();
        create_dir(dir.path(), "src/main/java");

        let roots = detect_source_roots(dir.path());
        assert_eq!(roots.len(), 1);
        assert_eq!(roots[0].kind, SourceRootKind::Source);
        assert_eq!(roots[0].language, Some(SourceLanguage::Java));
    }

    #[test]
    fn detect_kotlin_only() {
        let dir = TempDir::new().unwrap();
        create_dir(dir.path(), "src/main/kotlin");

        let roots = detect_source_roots(dir.path());
        assert_eq!(roots.len(), 1);
        assert_eq!(roots[0].kind, SourceRootKind::Source);
        assert_eq!(roots[0].language, Some(SourceLanguage::Kotlin));
    }
}
