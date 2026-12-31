// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Walk source roots and merge virtual ref sources.

use super::*;

/// Recursively walks `root`, returning every file recognized as Java/Kotlin source.
/// Mirrors `vlie_vfs::scanner`'s walk pattern; exclusions are applied later by
/// [`vlie_vfs::DiskReader::admits`].
///
/// Prunes a directory sitting directly under `src/main/` or `src/test/` whose
/// name is not a real Java/Kotlin source-set name (`java`, `kotlin`) — this
/// only ever matters when `root` is broad enough to *contain* a
/// `src/main`/`src/test` (the workspace-root catch-all; a module's own
/// already-scoped root, e.g. `.../src/main/java` itself, is never broad
/// enough to reach a sibling this way). Two cases this excludes:
///
/// - A `resources`/`test-resources` directory: no build tool ever compiles
///   anything found there, even a `.java` file placed inside by mistake or
///   as deliberate test-fixture data (this repo's `PROJECTS`-corpus
///   projects use it for exactly that — see the `test_sourcecode` case
///   below for the general pattern).
/// - Any other non-standard sibling directory: a project can place
///   arbitrary extra data next to its real source sets under `src/main`/
///   `src/test`, and no standard tool would ever treat it as a source,
///   resource, or module root either. javaparser's own
///   `src/test/test_sourcecode/` — a tree of real-world sample `.java`
///   files used as literal parser-test input — is the concrete case that
///   surfaced this.
///
/// Without this, the catch-all indexed either kind as if it were real
/// project code: full classpath expectations, and (before the
/// `ClasspathCompleteness` two-pass fix in `workspace_type_index`) even a
/// chance of a same-named fixture class shadowing the real one it was
/// copied from.
///
/// A directory the walk can't read, for a reason other than its absence,
/// is added to `unread`: the files under it are unknown, not gone, so a
/// reconciliation keeps the members it holds (REQ-8266).
pub(crate) fn walk_source_files(
    root: &Path,
    unread: &mut Vec<PathBuf>,
) -> Vec<(PathBuf, FileLanguage)> {
    walk_source_files_inner(root, None, unread)
}

/// Like [`walk_source_files`], pruning directories excluded by `reader` on
/// untrusted roots so `.git`, `node_modules`, and similar trees are skipped.
pub(crate) fn walk_source_files_pruned(
    root: &Path,
    reader: &vlie_vfs::DiskReader,
    unread: &mut Vec<PathBuf>,
) -> Vec<(PathBuf, FileLanguage)> {
    walk_source_files_inner(root, Some(reader), unread)
}

fn walk_source_files_inner(
    root: &Path,
    prune_reader: Option<&vlie_vfs::DiskReader>,
    unread: &mut Vec<PathBuf>,
) -> Vec<(PathBuf, FileLanguage)> {
    let span = tracing::debug_span!(
        "walk_source_files",
        stage = "vfs_scan",
        root = %root.display(),
        file_count = tracing::field::Empty,
    );
    let _entered = span.enter();
    let files: Vec<_> = WalkDir::new(root)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|entry| {
            vlie_common::cancellation::checkpoint();
            if entry.depth() > 0
                && entry.file_type().is_dir()
                && let Some(reader) = prune_reader
                && reader.prunes(entry.path())
            {
                return false;
            }
            // Only a `src/main` or `src/test` the walk reaches below its
            // own root counts: the root is a directory the build or the
            // convention named as sources, and a synced module can itself
            // *be* `src/main` or `src/test`, as
            // `<sourceDirectory>src/main/</sourceDirectory>` makes it, or
            // `src`, where every directory below is a package the build
            // compiles. So the entry must sit at least three levels down,
            // with both `src` and `main` or `test` strictly inside the root
            // (`bootstrap_walks_a_synced_root_that_is_src_main_itself` and
            // `bootstrap_uses_an_already_synced_project_models_non_standard_source_root`).
            if entry.depth() < 3 || !entry.file_type().is_dir() {
                return true;
            }
            let mut ancestors = entry.path().components().rev().skip(1);
            let (Some(parent), Some(grandparent)) = (ancestors.next(), ancestors.next()) else {
                return true;
            };
            crate::layout::walked_dir(
                entry.file_name(),
                parent.as_os_str(),
                grandparent.as_os_str(),
            )
        })
        .filter_map(|entry| match entry {
            Ok(entry) => Some(entry),
            Err(error) => {
                let gone = error
                    .io_error()
                    .is_some_and(|io| vlie_vfs::is_confirmed_absent(io.kind()));
                if !gone {
                    unread.push(error.path().unwrap_or(root).to_path_buf());
                }
                None
            }
        })
        .filter(|entry| entry.file_type().is_file())
        .filter_map(|entry| {
            // A `.gradle`/`.gradle.kts` file is a build script by
            // definition, never ordinary source, regardless of which root
            // reported it — unlike the generic `target/`/`build/` exclusion
            // heuristic below it in the pipeline (which an explicitly
            // synced root is right to override, since a real build tool
            // just named that directory as source), this is a narrow,
            // structural exclusion by exact naming convention, so it holds
            // even for a root the sync step trusts. Without it, a Gradle
            // "precompiled script plugin" reached through `buildSrc`'s own
            // synced `src/main/kotlin` source root (merged in so
            // `buildSrc`'s *real* Kotlin sources get a classpath) bypassed
            // `ExclusionSet::is_excluded`'s ordinary walk-time check
            // entirely — a trusted path skips it by design — and was
            // analyzed as if it were ordinary Kotlin, whose top-level
            // statements are not valid outside Gradle's own script-plugin
            // compilation mode.
            let language = crate::layout::walked_language(entry.path())?;
            // The caller resolves the root once. WalkDir follows no links
            // below it, so each descendant already has its canonical path.
            Some((entry.into_path(), language))
        })
        .collect();
    span.record("file_count", files.len());
    files
}

/// Like `walk_source_files`, merging virtual ref-overlay additions and
/// omitting paths absent at the ref when `overlay` is present.
pub(super) fn walk_source_files_with_overlay(
    root: &Path,
    prune_reader: Option<&vlie_vfs::DiskReader>,
    unread: &mut Vec<PathBuf>,
    overlay: Option<&VirtualRefOverlay<'_>>,
) -> Vec<(PathBuf, FileLanguage)> {
    let Some(overlay) = overlay else {
        return walk_source_files_inner(root, prune_reader, unread);
    };
    let mut files = if root.is_dir() {
        walk_source_files_inner(root, prune_reader, unread)
    } else {
        Vec::new()
    };
    files.retain(|(path, _)| !overlay.removed.contains(path));
    if overlay.files.is_empty() {
        return files;
    }
    let additions: Vec<(PathBuf, FileLanguage)> = {
        let present: FxHashSet<&Path> = files.iter().map(|(path, _)| path.as_path()).collect();
        overlay
            .files
            .keys()
            .filter_map(|path| {
                let relative = path.strip_prefix(root).ok()?;
                if present.contains(path.as_path()) || !crate::layout::walked_below(relative) {
                    return None;
                }
                let language = crate::layout::walked_language(path)?;
                Some((path.clone(), language))
            })
            .collect()
    };
    if !additions.is_empty() {
        files.extend(additions);
        files.sort_unstable_by(|left, right| left.0.cmp(&right.0));
    }
    files
}

pub(crate) fn map_language(language: FileLanguage) -> vlie_salsa::Language {
    match language {
        FileLanguage::Unknown => vlie_salsa::Language::Unknown,
        FileLanguage::Java => vlie_salsa::Language::Java,
        FileLanguage::Kotlin => vlie_salsa::Language::Kotlin,
        FileLanguage::KotlinScript => vlie_salsa::Language::KotlinScript,
        FileLanguage::Groovy => vlie_salsa::Language::Groovy,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_walk_prunes_only_excluded_untrusted_descendants() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let excluded = root.join(".git");
        std::fs::create_dir(&excluded).unwrap();
        let ordinary = root.join("Visible.kt");
        let hidden = excluded.join("Hidden.java");
        std::fs::write(&ordinary, "class Visible").unwrap();
        std::fs::write(&hidden, "class Hidden {}").unwrap();

        let mut reader = vlie_vfs::Vfs::new().disk_reader();
        let ordinary = (ordinary, FileLanguage::Kotlin);
        let hidden = (hidden, FileLanguage::Java);
        let mut unread = Vec::new();
        assert_eq!(
            walk_source_files_pruned(root, &reader, &mut unread).as_slice(),
            std::slice::from_ref(&ordinary)
        );
        assert_eq!(
            walk_source_files_pruned(&excluded, &reader, &mut unread).as_slice(),
            std::slice::from_ref(&hidden)
        );
        let both = [hidden, ordinary];
        assert_eq!(walk_source_files(root, &mut unread), both);
        reader.set_trusted_roots([excluded]);
        assert_eq!(walk_source_files_pruned(root, &reader, &mut unread), both);
        assert!(unread.is_empty());
    }
}
