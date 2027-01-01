// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The key a facts file is cached under: a hash of every input that can change
//! what javac derives.

use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use vlie_sync_dispatch::ProjectConfig;
use walkdir::WalkDir;
use xxhash_rust::xxh3::Xxh3;

/// Bumped when the facts format changes in a way the oracle's source doesn't show.
const FORMAT: &[u8] = b"vlie-bench facts 3\0";

/// The 128-bit hash of everything javac would see: the project's Java sources
/// (each path and its bytes, in path order), the modules and the jar pool of
/// its model, which state each compilation's sources, classpath and options,
/// the bytes of each archive or class directory on a classpath, or that it's
/// absent, the `java -version` text and the oracle program.
pub fn key(
    project: &Path,
    config: &ProjectConfig,
    java_version: &str,
    oracle: &Path,
) -> Result<u128> {
    let mut hasher = Xxh3::new();
    hasher.update(FORMAT);
    let program = std::fs::read(oracle).with_context(|| format!("reading {}", oracle.display()))?;
    field(&mut hasher, &program);
    field(&mut hasher, java_version.as_bytes());
    let model = serde_json::to_vec(&(&config.modules, &config.jar_pool))
        .context("serializing the project model")?;
    field(&mut hasher, &model);
    for entry in classpath(config) {
        let entry = project.join(entry);
        hash_file(&mut hasher, &entry)?;
        for file in files_under(&entry)? {
            hash_file(&mut hasher, &file)?;
        }
    }
    for file in java_sources(project, config)? {
        hash_file(&mut hasher, &file)?;
    }
    Ok(hasher.digest128())
}

/// Hashes `bytes` with their length, so no two sequences of fields hash alike.
fn field(hasher: &mut Xxh3, bytes: &[u8]) {
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}

/// Hashes the path and the bytes of the file at `path`, or that `path` is a
/// directory or absent.
fn hash_file(hasher: &mut Xxh3, path: &Path) -> Result<()> {
    field(hasher, path.to_string_lossy().as_bytes());
    if path.is_dir() {
        hasher.update(b"directory\0");
        return Ok(());
    }
    match std::fs::read(path) {
        Ok(bytes) => {
            hasher.update(b"file\0");
            field(hasher, &bytes);
        }
        Err(error) if error.kind() == ErrorKind::NotFound => hasher.update(b"absent\0"),
        Err(error) => {
            return Err(error).with_context(|| format!("reading {}", path.display()));
        }
    }
    Ok(())
}

/// Every archive and class directory a dependency of any module names, each
/// once, in path order.
fn classpath(config: &ProjectConfig) -> BTreeSet<PathBuf> {
    config
        .modules
        .iter()
        .flat_map(|m| m.module_archives(config))
        .collect()
}

/// Every file under the directory `dir`, a link to one included, in path
/// order, none when `dir` is absent or itself a file.
fn files_under(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in WalkDir::new(dir).sort_by_file_name() {
        match entry {
            Ok(entry) if entry.depth() > 0 && entry.path().is_file() => {
                files.push(entry.into_path());
            }
            Ok(_) => {}
            Err(error)
                if error.depth() == 0
                    && error
                        .io_error()
                        .is_some_and(|io| io.kind() == ErrorKind::NotFound) => {}
            Err(error) => {
                return Err(error).with_context(|| format!("listing {}", dir.display()));
            }
        }
    }
    Ok(files)
}

/// The Java files the oracle compiles: every `.java` file but `module-info.java`
/// under a Java source root of a compilation, each once, in path order.
pub fn java_sources(project: &Path, config: &ProjectConfig) -> Result<BTreeSet<PathBuf>> {
    let mut seen = BTreeSet::new();
    let mut files = BTreeSet::new();
    for module in &config.modules {
        for compilation in module.effective_compilations() {
            for root in &compilation.source_roots {
                let described = module.source_roots.iter().find(|r| &r.path == root);
                if described.is_some_and(|r| r.language.as_deref() != Some("java")) {
                    continue;
                }
                for path in files_under(&project.join(root))? {
                    let is_java = path.extension().is_some_and(|e| e == "java")
                        && path.file_name().is_some_and(|n| n != "module-info.java");
                    if !is_java {
                        continue;
                    }
                    let real = path.canonicalize().unwrap_or_else(|_| path.clone());
                    if seen.insert(real) {
                        files.insert(path);
                    }
                }
            }
        }
    }
    Ok(files)
}
