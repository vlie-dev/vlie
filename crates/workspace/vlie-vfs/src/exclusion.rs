// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Built-in file and directory exclusion patterns.

use std::io::{self, Read as _};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use vlie_runtime::filesystem::{self, EntryKind};

fn is_excluded_dir_name(name: &str) -> bool {
    matches!(
        name,
        "build"
            | "target"
            | ".gradle"
            | "node_modules"
            | ".idea"
            | ".git"
            | "out"
            | "bin"
            | ".vlie"
    )
}

fn has_excluded_dir_component(dir: &Path) -> bool {
    dir.components().any(|component| {
        matches!(
            component,
            Component::Normal(name) if name.to_str().is_some_and(is_excluded_dir_name)
        )
    })
}

fn has_excluded_extension(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.ends_with(".class") || n.ends_with(".jar") || n.ends_with(".war"))
}

fn is_generated_source_pair(first: &str, second: &str) -> bool {
    matches!(
        (first, second),
        ("target", "generated-sources" | "generated-test-sources")
            | ("build", "generated" | "generated-src")
    )
}

/// Whether `dir`'s components contain any generated-source root
/// (`vlie_core::GENERATED_SOURCE_DIRS`) as consecutive components.
fn contains_generated_source_dir(dir: &Path) -> bool {
    let mut prev: Option<&str> = None;
    for component in dir.components() {
        let current = match component {
            Component::Normal(name) => name.to_str(),
            _ => None,
        };
        if let (Some(a), Some(b)) = (prev, current)
            && is_generated_source_pair(a, b)
        {
            return true;
        }
        prev = current;
    }
    false
}

/// Whether a generated-source directory can lie at or under `dir`, matching
/// `vlie_core::may_hold_generated_source` without allocating a path or string.
fn may_hold_generated_source_dir(dir: &Path) -> bool {
    if contains_generated_source_dir(dir) {
        return true;
    }
    matches!(
        dir.components().next_back(),
        Some(Component::Normal(name)) if matches!(name.to_str(), Some("target" | "build"))
    )
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ExclusionSet;

impl ExclusionSet {
    pub fn new() -> Self {
        Self
    }

    pub fn is_excluded(&self, path: &Path) -> bool {
        self.is_excluded_with_type(path, path.is_dir())
    }

    pub fn is_excluded_with_type(&self, path: &Path, is_dir: bool) -> bool {
        if self.is_build_config(path) {
            return true;
        }

        // Generated-source roots and files beneath them win over the built-in
        // `target/` and `build/` directory exclusions.
        let dir = if is_dir { Some(path) } else { path.parent() };
        if dir.is_some_and(contains_generated_source_dir) {
            return false;
        }

        if dir.is_some_and(has_excluded_dir_component) {
            return true;
        }

        !is_dir && has_excluded_extension(path)
    }

    pub fn is_build_config(&self, path: &Path) -> bool {
        Self::names_build_config(path)
    }

    /// Whether `path` names a build script or build configuration file, by
    /// its file name alone, so a caller needs no exclusion set to ask.
    pub fn names_build_config(path: &Path) -> bool {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            return false;
        };
        // Any `*.gradle`/`*.gradle.kts` file is a Gradle build script — the
        // exact names `build.gradle(.kts)`/`settings.gradle(.kts)` are only
        // the two conventionally-rooted ones. Gradle's own "precompiled
        // script plugin" convention lets a project declare an arbitrarily
        // named script anywhere under `buildSrc/src/main/kotlin/` (or
        // `groovy/`) — mockito's `buildSrc/.../mockito.java-conventions
        // .gradle.kts` is exactly this shape — and it is still ordinary
        // Gradle Kotlin/Groovy DSL, written against Gradle's own runtime
        // receivers vlie has no model for. Matching only the two rooted
        // names left every convention-plugin script indexed as ordinary
        // Kotlin source, whose top-level statements (`plugins.withType(...)
        // { ... }`) are not valid top-level declarations outside script
        // mode — every one reported "this token cannot start a declaration"
        // (K01020), by far mockito's largest false-positive source.
        if name.ends_with(".gradle") || name.ends_with(".gradle.kts") {
            return true;
        }
        matches!(name, "pom.xml" | "gradle.properties")
    }

    /// Whether a walk for source files can skip the directory `dir`
    /// whole: an exclusion covers every file in it, and no generated-source
    /// directory, which [`Self::is_excluded`] keeps, can lie under it.
    pub fn prunes_dir(&self, dir: &Path) -> bool {
        if may_hold_generated_source_dir(dir) {
            return false;
        }
        self.is_excluded_with_type(dir, true)
    }
}

/// The `.gitignore` rules in effect in a directory: its own, then those of
/// its ancestors.
struct IgnoreRules {
    matcher: Gitignore,
    outer: Option<Arc<IgnoreRules>>,
}

impl IgnoreRules {
    /// Add the rules of `directory/.gitignore`, if it has one. A confined
    /// worker fails on a file it may not open, because skipping its rules
    /// would select files they exclude; a standalone process passes over it.
    fn extend(outer: Option<Arc<Self>>, directory: &Path) -> io::Result<Option<Arc<Self>>> {
        let path = directory.join(".gitignore");
        let mut bytes = Vec::new();
        let read = filesystem::open_read(&path).and_then(|mut file| file.read_to_end(&mut bytes));
        if let Err(error) = read {
            if error.kind() == io::ErrorKind::NotFound || !filesystem::is_confined() {
                return Ok(outer);
            }
            return Err(error);
        }
        let mut builder = GitignoreBuilder::new(directory);
        let text = String::from_utf8_lossy(&bytes);
        for line in text.trim_start_matches('\u{feff}').lines() {
            if let Err(error) = builder.add_line(Some(path.clone()), line) {
                tracing::debug!(%error, "cannot read part of a .gitignore file");
            }
        }
        let matcher = builder.build().map_err(io::Error::other)?;
        Ok(Some(Arc::new(Self { matcher, outer })))
    }

    /// Whether the nearest rule that matches `path` ignores it.
    fn ignores(rules: Option<&Self>, path: &Path, is_dir: bool) -> bool {
        let mut next = rules;
        while let Some(rules) = next {
            let matched = rules.matcher.matched(path, is_dir);
            if !matched.is_none() {
                return matched.is_ignore();
            }
            next = rules.outer.as_deref();
        }
        false
    }
}

/// Recursively walks `root` respecting `.gitignore` files (even outside a
/// git repository) and built-in build-directory exclusions, returning every
/// recognized Java or Kotlin source file in deterministic path order.
///
/// Directories and ignore files are opened through
/// [`vlie_runtime::filesystem`]. A confined worker therefore refuses a linked
/// root and reads no ignore file above its workspace grant.
///
/// # Errors
///
/// Returns the traversal error when a directory cannot be read.
pub fn walk_unignored_sources(root: &Path) -> io::Result<Vec<(PathBuf, crate::FileLanguage)>> {
    let span = tracing::debug_span!(
        "walk_unignored_sources",
        stage = "vfs_scan",
        root = %root.display(),
        file_count = tracing::field::Empty,
    );
    let _entered = span.enter();
    let mut files = Vec::new();
    let walked = collect_sources(root, &mut files);
    span.record("file_count", files.len());
    walked?;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

fn collect_sources(root: &Path, files: &mut Vec<(PathBuf, crate::FileLanguage)>) -> io::Result<()> {
    // A confined worker resolves no links; its grants refuse them.
    let resolved = if filesystem::is_confined() {
        std::path::absolute(root)?
    } else {
        root.canonicalize()?
    };
    let above: Vec<&Path> = resolved
        .ancestors()
        .skip(1)
        .take_while(|directory| filesystem::workspace_contains(directory))
        .collect();
    let mut inherited = None;
    for directory in above.into_iter().rev() {
        inherited = IgnoreRules::extend(inherited, directory)?;
    }
    // Each pending directory has the path that results spell, the path that
    // is opened, and the rules above it.
    let mut pending = vec![(root.to_path_buf(), resolved.clone(), inherited)];
    while let Some((shown, directory, inherited)) = pending.pop() {
        let entries = match filesystem::read_directory(&directory) {
            Ok(entries) => entries,
            // A directory may be removed while the walk runs.
            Err(error) if error.kind() == io::ErrorKind::NotFound && directory != resolved => {
                continue;
            }
            Err(error) => return Err(error),
        };
        let rules = IgnoreRules::extend(inherited, &directory)?;
        for entry in entries {
            let path = directory.join(&entry.name);
            let is_dir = entry.kind == EntryKind::Directory;
            if IgnoreRules::ignores(rules.as_deref(), &path, is_dir) {
                continue;
            }
            // Formatting writes user sources. Unlike indexing, it skips
            // generated output trees entirely and includes Kotlin build
            // scripts. Only directory names below the requested root count.
            if is_dir {
                if !entry.name.to_str().is_some_and(is_excluded_dir_name) {
                    pending.push((shown.join(&entry.name), path, rules.clone()));
                }
                continue;
            }
            let lang = crate::FileLanguage::from_path(&path);
            if entry.kind == EntryKind::File
                && matches!(
                    lang,
                    crate::FileLanguage::Java
                        | crate::FileLanguage::Kotlin
                        | crate::FileLanguage::KotlinScript
                )
            {
                files.push((shown.join(&entry.name), lang));
            }
        }
    }
    Ok(())
}
