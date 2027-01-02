// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source-root grouping, `.srcjar` unpacking, external-repo materialization,
//! and atomic staging of `.vlie/bazel-gen`.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Seek};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rustc_hash::FxHashSet;

use super::model::{AspectFile, AspectTarget, resolve_execroot_path, slash_string};
use vlie_sync_core::config::{SourceFilter, SourceRootConfig};
use vlie_sync_core::options::SyncError;

/// Directory under the workspace root where Bazel generated JVM sources,
/// unpacked `.srcjar` files, and external-repo sources are materialized so
/// source roots stay workspace-relative (REQ-8721, REQ-9520).
const GENERATED_DIR: &str = ".vlie/bazel-gen";

/// Maximum decompressed bytes per generated `.srcjar` entry (32 MiB) to guard
/// against zip bombs.
const MAX_SRCJAR_ENTRY_BYTES: u64 = 32 * 1024 * 1024;
/// Maximum prefix length in `target_gen_dir_name` so `prefix_<8-hex>` stays
/// well below the 255-byte filesystem component limit.
const MAX_TARGET_DIR_PREFIX_LEN: usize = 120;

static STAGING_SEQ: AtomicU64 = AtomicU64::new(0);

/// A seekable build artifact, such as a generated source archive.
pub trait ArtifactFile: Read + Seek {}

impl<T: Read + Seek> ArtifactFile for T {}

/// The workspace and execution-root observations used to prepare a Bazel model.
pub trait BazelArtifactSource {
    /// Whether a path names an existing artifact, including a class directory.
    fn exists(&self, path: &Path) -> bool;
    /// Whether a path names a regular source or archive.
    fn is_file(&self, path: &Path) -> bool;
    /// Open an artifact for streaming, seekable archive reads.
    ///
    /// # Errors
    /// Returns an error when the path cannot be opened as a regular file.
    fn open(&self, path: &Path) -> io::Result<Box<dyn ArtifactFile>>;
    /// Copy a source file to its validated destination in the staging tree.
    ///
    /// # Errors
    /// Returns an error when the source cannot be read or the destination
    /// cannot be written.
    fn copy_file(&self, path: &Path, destination: &Path) -> io::Result<()>;
}

/// Read and copy artifacts from the local filesystem.
pub struct DiskBazelArtifactSource;

impl BazelArtifactSource for DiskBazelArtifactSource {
    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn open(&self, path: &Path) -> io::Result<Box<dyn ArtifactFile>> {
        use vlie_project_model::regular_file::{Opened, open};
        match open(path)? {
            Opened::Regular(file) => Ok(Box::new(file)),
            Opened::Special => Err(io::ErrorKind::InvalidInput.into()),
        }
    }

    fn copy_file(&self, path: &Path, destination: &Path) -> io::Result<()> {
        let mut source = self.open(path)?;
        let mut destination = fs::File::create(destination)?;
        io::copy(&mut source, &mut destination).map(|_| ())
    }
}

/// Deterministic, collision-free directory name under `.vlie/bazel-gen/` for a
/// Bazel target label.
fn target_gen_dir_name(label: &str) -> String {
    let sanitized: String = label
        .trim_start_matches("//")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(MAX_TARGET_DIR_PREFIX_LEN)
        .collect();
    let hash = blake3::hash(label.as_bytes()).to_hex();
    let prefix = if sanitized.is_empty() {
        "root"
    } else {
        sanitized.as_str()
    };
    format!("{prefix}_{}", &hash[..8])
}

/// Validate and normalize a relative path (rejects absolute paths, NUL bytes,
/// and parent traversal).
fn safe_relative_path(raw: &str) -> Option<PathBuf> {
    let normalized = raw.replace('\\', "/");
    if normalized.is_empty() || normalized.contains('\0') {
        return None;
    }
    let mut out = PathBuf::new();
    for comp in Path::new(&normalized).components() {
        match comp {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// Normalize a Bazel generated-file or external-repo `short_path` into a safe
/// relative destination under the target's materialized directory. Leading
/// `../<repo>/...` prefixes (how Bazel spells external-repo `short_path`s) map
/// under `_external/<repo>/...`; inner `..` traversal is still rejected.
fn safe_materialized_relative_path(raw: &str) -> Option<PathBuf> {
    let normalized = raw.replace('\\', "/");
    if let Some(rest) = normalized.strip_prefix("../") {
        let inner = safe_relative_path(rest)?;
        return Some(Path::new("_external").join(inner));
    }
    safe_relative_path(&normalized)
}

/// Partition `target.srcs` into in-workspace hand-written sources and
/// external-repository sources (which must be materialized like generated
/// sources so source roots stay workspace-relative).
fn partition_hand_written_sources<'a>(
    source: &dyn BazelArtifactSource,
    workspace_root: &Path,
    srcs: &'a [AspectFile],
) -> (Vec<&'a AspectFile>, Vec<&'a AspectFile>) {
    let mut local = Vec::new();
    let mut external = Vec::new();
    for src in srcs {
        let normalized = src.path.replace('\\', "/");
        if normalized.starts_with("external/") || normalized.starts_with("../") {
            external.push(src);
            continue;
        }
        if let Some(rel) = safe_relative_path(&normalized)
            && source.is_file(&workspace_root.join(&rel))
        {
            local.push(src);
        } else {
            external.push(src);
        }
    }
    (local, external)
}

struct MaterializedSources {
    rel_root: Option<String>,
    rel_paths: Vec<String>,
    incomplete: bool,
}

fn materialize_sources(
    source: &dyn BazelArtifactSource,
    staging_root: &Path,
    execution_root: &Path,
    target: &AspectTarget,
    external_srcs: &[&AspectFile],
) -> Result<MaterializedSources, SyncError> {
    if target.generated_srcs.is_empty()
        && target.generated_srcjars.is_empty()
        && external_srcs.is_empty()
    {
        return Ok(MaterializedSources {
            rel_root: None,
            rel_paths: Vec::new(),
            incomplete: false,
        });
    }

    let dir_name = target_gen_dir_name(&target.label);
    let rel_root = format!("{GENERATED_DIR}/{dir_name}");
    let abs_root = staging_root.join(&dir_name);
    let mut rel_paths = Vec::new();
    let mut seen = FxHashSet::default();
    let mut incomplete = false;

    for gen_src in target
        .generated_srcs
        .iter()
        .chain(external_srcs.iter().copied())
    {
        let src_path = resolve_execroot_path(execution_root, &gen_src.path);
        if !source.is_file(&src_path) {
            incomplete = true;
            continue;
        }
        let rel_hint = if !gen_src.short_path.is_empty() {
            gen_src.short_path.as_str()
        } else {
            gen_src.path.as_str()
        };
        let Some(rel_file) = safe_materialized_relative_path(rel_hint)
            .or_else(|| safe_materialized_relative_path(&gen_src.path))
        else {
            incomplete = true;
            continue;
        };
        let dest = abs_root.join(&rel_file);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        source.copy_file(&src_path, &dest)?;
        let rel_str = slash_string(&rel_file);
        if seen.insert(rel_str.clone()) {
            rel_paths.push(rel_str);
        }
    }

    for srcjar in &target.generated_srcjars {
        let jar_path = resolve_execroot_path(execution_root, &srcjar.path);
        if !source.is_file(&jar_path) {
            incomplete = true;
            continue;
        }
        unpack_srcjar(
            source,
            &jar_path,
            &abs_root,
            &mut rel_paths,
            &mut seen,
            target.is_kotlin,
        )?;
    }

    if rel_paths.is_empty() {
        return Ok(MaterializedSources {
            rel_root: None,
            rel_paths,
            incomplete,
        });
    }
    rel_paths.sort();
    Ok(MaterializedSources {
        rel_root: Some(rel_root),
        rel_paths,
        incomplete,
    })
}

fn unpack_srcjar(
    source: &dyn BazelArtifactSource,
    jar_path: &Path,
    dest_root: &Path,
    out_paths: &mut Vec<String>,
    seen: &mut FxHashSet<String>,
    kotlin: bool,
) -> Result<(), SyncError> {
    let file = source.open(jar_path)?;
    let mut archive = zip::ZipArchive::new(file).map_err(|err| {
        SyncError::ParseError(format!(
            "failed to read generated srcjar {}: {err}",
            jar_path.display()
        ))
    })?;
    for idx in 0..archive.len() {
        let entry = archive.by_index(idx).map_err(|err| {
            SyncError::ParseError(format!(
                "failed to read entry {idx} in {}: {err}",
                jar_path.display()
            ))
        })?;
        if entry.is_dir() {
            continue;
        }
        let Ok(name) = entry.name() else {
            continue;
        };
        let name = name.into_owned();
        if (kotlin && !name.ends_with(".kt")) || (!kotlin && !name.ends_with(".java")) {
            continue;
        }
        let Some(rel_file) = safe_relative_path(&name) else {
            continue;
        };
        let dest = dest_root.join(&rel_file);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut bytes = Vec::new();
        entry
            .take(MAX_SRCJAR_ENTRY_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_SRCJAR_ENTRY_BYTES {
            return Err(SyncError::ParseError(format!(
                "generated srcjar entry {name} in {} exceeds {} byte limit",
                jar_path.display(),
                MAX_SRCJAR_ENTRY_BYTES
            )));
        }
        fs::write(&dest, bytes)?;
        let rel_str = slash_string(&rel_file);
        if seen.insert(rel_str.clone()) {
            out_paths.push(rel_str);
        }
    }
    Ok(())
}

fn group_hand_written_sources(srcs: &[&AspectFile]) -> (Vec<String>, Vec<String>) {
    let mut normalized_paths: Vec<PathBuf> = srcs
        .iter()
        .filter_map(|s| safe_relative_path(&s.path))
        .collect();
    normalized_paths.sort();
    normalized_paths.dedup();
    if normalized_paths.is_empty() {
        return (Vec::new(), Vec::new());
    }

    // Group by top-level directory so a target with sources in two top-level
    // directories never falls back to walking `.`.
    let mut groups: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    for path in normalized_paths {
        let top = path
            .parent()
            .and_then(|p| p.components().next())
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .unwrap_or_default();
        groups.entry(top).or_default().push(path);
    }

    let mut roots: Vec<String> = Vec::new();
    let mut includes: Vec<String> = Vec::new();
    let mut seen_includes: FxHashSet<String> = FxHashSet::default();

    for (_top, paths) in groups {
        let root_dir = common_parent_dir(&paths);
        let root_str = if root_dir.as_os_str().is_empty() {
            ".".to_owned()
        } else {
            slash_string(&root_dir)
        };
        roots.push(root_str);

        for path in paths {
            let rel = if root_dir.as_os_str().is_empty() {
                path
            } else {
                path.strip_prefix(&root_dir)
                    .map(Path::to_path_buf)
                    .unwrap_or(path)
            };
            let rel_str = slash_string(&rel);
            if seen_includes.insert(rel_str.clone()) {
                includes.push(rel_str);
            }
        }
    }

    includes.sort();
    (roots, includes)
}

fn common_parent_dir(paths: &[PathBuf]) -> PathBuf {
    let mut iter = paths
        .iter()
        .map(|p| p.parent().unwrap_or_else(|| Path::new("")));
    let Some(first) = iter.next() else {
        return PathBuf::new();
    };
    let mut common: Vec<_> = first.components().collect();
    for parent in iter {
        let comps: Vec<_> = parent.components().collect();
        let shared = common
            .iter()
            .zip(&comps)
            .take_while(|(a, b)| a == b)
            .count();
        common.truncate(shared);
    }
    common.into_iter().collect()
}

pub(super) struct TargetSources {
    pub(super) source_roots: Vec<SourceRootConfig>,
    pub(super) comp_source_roots: Vec<String>,
    pub(super) source_filter: Option<SourceFilter>,
    pub(super) generated_incomplete: bool,
    pub(super) materialized_any: bool,
}

fn source_languages<'a>(paths: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut languages = Vec::new();
    for path in paths {
        let language = if path.ends_with(".java") {
            "java"
        } else if path.ends_with(".kt") {
            "kotlin"
        } else {
            continue;
        };
        if !languages.iter().any(|existing| existing == language) {
            languages.push(language.to_owned());
        }
    }
    languages
}

pub(super) fn build_target_sources(
    source: &dyn BazelArtifactSource,
    workspace_root: &Path,
    staging_root: &Path,
    execution_root: &Path,
    target: &AspectTarget,
    root_kind: &str,
) -> Result<TargetSources, SyncError> {
    let (local_srcs, external_srcs) =
        partition_hand_written_sources(source, workspace_root, &target.srcs);
    let (hand_roots, mut include_patterns) = group_hand_written_sources(&local_srcs);
    let materialized =
        materialize_sources(source, staging_root, execution_root, target, &external_srcs)?;

    let mut source_roots = Vec::new();
    let mut comp_source_roots = Vec::new();
    let normalized_local: Vec<PathBuf> = local_srcs
        .iter()
        .filter_map(|src| safe_relative_path(&src.path))
        .collect();
    for root_path in &hand_roots {
        for language in source_languages(
            normalized_local
                .iter()
                .filter(|path| root_path == "." || path.starts_with(root_path))
                .filter_map(|path| path.to_str()),
        ) {
            source_roots.push(SourceRootConfig {
                path: root_path.clone(),
                kind: root_kind.to_owned(),
                language: Some(language),
                generated: false,
                package_prefix: None,
                excludes: Vec::new(),
            });
        }
        comp_source_roots.push(root_path.clone());
    }

    let has_hand_written = !hand_roots.is_empty();
    let materialized_any = materialized.rel_root.is_some();
    if let Some(gen_root_path) = materialized.rel_root {
        for language in source_languages(materialized.rel_paths.iter().map(String::as_str)) {
            source_roots.push(SourceRootConfig {
                path: gen_root_path.clone(),
                kind: root_kind.to_owned(),
                language: Some(language),
                generated: true,
                package_prefix: None,
                excludes: Vec::new(),
            });
        }
        comp_source_roots.push(gen_root_path);
        if has_hand_written || target.actions.kotlin.is_some() {
            include_patterns.extend(materialized.rel_paths);
            include_patterns.sort();
            include_patterns.dedup();
        }
    }

    let source_filter = (has_hand_written || (materialized_any && target.actions.kotlin.is_some()))
        .then_some(SourceFilter {
            includes: include_patterns,
            excludes: if target.actions.kotlin.is_some() {
                vec![if target.is_kotlin {
                    "**/*.java".to_owned()
                } else {
                    "**/*.kt".to_owned()
                }]
            } else {
                Vec::new()
            },
        });

    Ok(TargetSources {
        source_roots,
        comp_source_roots,
        source_filter,
        generated_incomplete: materialized.incomplete,
        materialized_any,
    })
}

/// Owned staging directory cleaned up on error so a failed build never
/// corrupts or deletes an earlier `.vlie/bazel-gen` tree.
pub(super) struct StagingDirGuard {
    path: PathBuf,
    committed: bool,
}

impl StagingDirGuard {
    pub(super) fn new(workspace_root: &Path) -> Result<Self, SyncError> {
        let vlie_dir = workspace_root.join(".vlie");
        fs::create_dir_all(&vlie_dir)?;
        let seq = STAGING_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = vlie_dir.join(format!(".bazel-gen.staging.{}.{seq}", std::process::id()));
        if path.exists() {
            fs::remove_dir_all(&path)?;
        }
        Ok(Self {
            path,
            committed: false,
        })
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn commit(
        mut self,
        workspace_root: &Path,
        has_files: bool,
    ) -> Result<(), SyncError> {
        let live_dir = workspace_root.join(GENERATED_DIR);
        let backup_dir = workspace_root.join(".vlie").join(format!(
            ".bazel-gen.old.{}.{}",
            std::process::id(),
            STAGING_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let had_live = live_dir.exists();
        if had_live {
            fs::rename(&live_dir, &backup_dir)?;
        }
        if has_files
            && self.path.exists()
            && let Err(err) = fs::rename(&self.path, &live_dir)
        {
            if had_live {
                let _ = fs::rename(&backup_dir, &live_dir);
            }
            return Err(err.into());
        }
        self.committed = true;
        if had_live && let Err(err) = fs::remove_dir_all(&backup_dir) {
            tracing::warn!(
                path = %backup_dir.display(),
                error = %err,
                "failed to remove previous Bazel generated-source backup after swap"
            );
        }
        Ok(())
    }
}

impl Drop for StagingDirGuard {
    fn drop(&mut self) {
        if !self.committed && self.path.exists() {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}
