// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The key a facts file is cached under: a hash of every input that can change
//! what javac derives.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use vlie_project::ProjectConfig;
use xxhash_rust::xxh3::Xxh3;

/// Bumped when the facts format changes in a way the oracle's source doesn't show.
const FORMAT: &[u8] = b"vlie-bench facts 2\0";

/// The 128-bit hash of the project's Java sources (each path and its bytes, in
/// path order), its classpath entries, the `java -version` text and the
/// oracle program, so any change to what javac would see derives new facts.
pub(super) fn key(
    project: &Path,
    config: &ProjectConfig,
    java_version: &str,
    oracle: &Path,
) -> Result<u128> {
    let mut hasher = Xxh3::new();
    hasher.update(FORMAT);
    let program = std::fs::read(oracle).with_context(|| format!("reading {}", oracle.display()))?;
    hasher.update(&(program.len() as u64).to_le_bytes());
    hasher.update(&program);
    hasher.update(java_version.as_bytes());
    hasher.update(b"\0");
    for entry in classpath(config) {
        hasher.update(entry.to_string_lossy().as_bytes());
        hasher.update(b"\0");
    }
    for file in java_sources(project, config) {
        let bytes = std::fs::read(&file).with_context(|| format!("reading {}", file.display()))?;
        hasher.update(file.to_string_lossy().as_bytes());
        hasher.update(b"\0");
        hasher.update(&(bytes.len() as u64).to_le_bytes());
        hasher.update(&bytes);
    }
    Ok(hasher.digest128())
}

/// Every archive any compilation of any module puts on its classpath, each once,
/// in path order.
fn classpath(config: &ProjectConfig) -> BTreeSet<PathBuf> {
    config
        .modules
        .iter()
        .flat_map(|m| {
            m.effective_compilations()
                .into_iter()
                .flat_map(|c| m.compilation_archives(config, &c))
        })
        .collect()
}

/// The Java files the oracle compiles: every `.java` file but `module-info.java`
/// under a Java source root of a compilation, each once, in path order.
fn java_sources(project: &Path, config: &ProjectConfig) -> BTreeSet<PathBuf> {
    let mut seen = BTreeSet::new();
    let mut files = BTreeSet::new();
    for module in &config.modules {
        for compilation in module.effective_compilations() {
            for root in &compilation.source_roots {
                let described = module.source_roots.iter().find(|r| &r.path == root);
                if described.is_some_and(|r| r.language.as_deref() != Some("java")) {
                    continue;
                }
                let dir = project.join(root);
                for entry in walkdir::WalkDir::new(&dir)
                    .into_iter()
                    .filter_map(|e| e.ok())
                {
                    let path = entry.path();
                    let is_java = entry.file_type().is_file()
                        && path.extension().is_some_and(|e| e == "java")
                        && path.file_name().is_some_and(|n| n != "module-info.java");
                    if !is_java {
                        continue;
                    }
                    let real = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
                    if seen.insert(real) {
                        files.insert(path.to_path_buf());
                    }
                }
            }
        }
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> (tempfile::TempDir, ProjectConfig) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src/p")).unwrap();
        std::fs::write(dir.path().join("src/p/A.java"), "class A {}").unwrap();
        std::fs::write(dir.path().join("src/module-info.java"), "module m {}").unwrap();
        std::fs::write(dir.path().join("Oracle.java"), "class Oracle {}").unwrap();
        let config: ProjectConfig = serde_json::from_str(
            r#"{"version": 2, "modules": [{"id": ":app", "source_roots": [
                {"path": "src", "kind": "source", "language": "java"}]}]}"#,
        )
        .unwrap();
        (dir, config)
    }

    #[test]
    fn the_key_changes_when_a_source_byte_changes() {
        let (dir, config) = project();
        let oracle = dir.path().join("Oracle.java");
        let before = key(dir.path(), &config, "25", &oracle).unwrap();
        assert_eq!(key(dir.path(), &config, "25", &oracle).unwrap(), before);
        std::fs::write(dir.path().join("src/p/A.java"), "class B {}").unwrap();
        assert_ne!(key(dir.path(), &config, "25", &oracle).unwrap(), before);
    }

    #[test]
    fn the_key_changes_with_the_jdk_and_the_classpath() {
        let (dir, mut config) = project();
        let oracle = dir.path().join("Oracle.java");
        let before = key(dir.path(), &config, "25", &oracle).unwrap();
        assert_ne!(key(dir.path(), &config, "21", &oracle).unwrap(), before);
        config.modules[0].dependencies = vec![
            serde_json::from_str(
                r#"{"id": "g:a:1", "group": "g", "artifact": "a", "version": "1",
                    "path": "/a.jar"}"#,
            )
            .unwrap(),
        ];
        assert_ne!(key(dir.path(), &config, "25", &oracle).unwrap(), before);
    }

    #[test]
    fn module_info_is_not_a_source_the_oracle_compiles() {
        let (dir, config) = project();
        let files = java_sources(dir.path(), &config);
        assert_eq!(files.len(), 1);
        assert!(files.iter().all(|f| f.ends_with("src/p/A.java")));
    }
}
