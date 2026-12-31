// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Built-in file and directory exclusion patterns.

use std::io::{self, Read as _};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use vlie_common::filesystem::{self, EntryKind};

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
/// (`vlie_common::GENERATED_SOURCE_DIRS`) as consecutive components.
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
/// `vlie_common::may_hold_generated_source` without allocating a path or string.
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
/// [`vlie_common::filesystem`]. A confined worker therefore refuses a linked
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_generated_source_build_config_is_excluded_with_or_without_type() {
        let exclusions = ExclusionSet::new();
        let path = Path::new("target/generated-sources/model/build.gradle.kts");
        assert!(exclusions.is_excluded(path));
        assert!(exclusions.is_excluded_with_type(path, false));
    }

    #[test]
    fn builtins_exclude_directories() {
        let exclusions = ExclusionSet::new();
        let path = PathBuf::from("build/test.txt");
        assert!(exclusions.is_excluded(&path));
    }

    #[test]
    fn builtins_exclude_target() {
        let exclusions = ExclusionSet::new();
        let path = PathBuf::from("target/debug/main");
        assert!(exclusions.is_excluded(&path));
    }

    #[test]
    fn not_excluded_regular_file() {
        let exclusions = ExclusionSet::new();
        let path = PathBuf::from("src/Main.java");
        assert!(!exclusions.is_excluded(&path));
    }

    #[test]
    fn is_build_config_java() {
        let exclusions = ExclusionSet::new();
        assert!(exclusions.is_build_config(&PathBuf::from("build.gradle")));
        assert!(exclusions.is_build_config(&PathBuf::from("build.gradle.kts")));
        assert!(exclusions.is_build_config(&PathBuf::from("settings.gradle")));
        assert!(exclusions.is_build_config(&PathBuf::from("settings.gradle.kts")));
        assert!(exclusions.is_build_config(&PathBuf::from("pom.xml")));
        assert!(exclusions.is_build_config(&PathBuf::from("gradle.properties")));
        assert!(!exclusions.is_build_config(&PathBuf::from("Main.java")));
    }

    /// Regression: a Gradle "precompiled script plugin" — any arbitrarily
    /// named `*.gradle.kts`/`*.gradle` file, conventionally under
    /// `buildSrc/src/main/kotlin/` (or `groovy/`) — is still a Gradle build
    /// script, not application source, even though its name doesn't match
    /// the two canonically-rooted `build.gradle(.kts)`/`settings.gradle
    /// (.kts)` names. Matching only those two left mockito's
    /// `buildSrc/.../mockito.java-conventions.gradle.kts` (and 14 sibling
    /// convention scripts) indexed as ordinary Kotlin source, whose
    /// top-level statements are not valid outside script mode — reporting
    /// hundreds of "this token cannot start a declaration" (K01020).
    #[test]
    fn is_build_config_recognizes_arbitrarily_named_precompiled_script_plugins() {
        let exclusions = ExclusionSet::new();
        assert!(exclusions.is_build_config(&PathBuf::from(
            "buildSrc/src/main/kotlin/mockito.java-conventions.gradle.kts"
        )));
        assert!(
            exclusions.is_build_config(&PathBuf::from("buildSrc/src/main/groovy/my-plugin.gradle"))
        );
        assert!(exclusions.is_excluded(&PathBuf::from(
            "buildSrc/src/main/kotlin/mockito.java-conventions.gradle.kts"
        )));
    }

    /// Regression test: `is_build_config` existed with its own tests but was
    /// never actually consulted by `is_excluded`/`is_excluded_with_type` — a
    /// `build.gradle.kts`/`settings.gradle.kts` build script (recognized as
    /// indexable Kotlin/Groovy *source* purely by file extension) was
    /// analyzed like ordinary application code wherever a source walk
    /// reached it directly (not nested under an already-excluded directory),
    /// flooding results with diagnostics from Gradle's own DSL extensions
    /// vlie has no model for — a false-positive source, not a real project
    /// bug.
    #[test]
    fn is_excluded_treats_build_scripts_as_excluded() {
        let exclusions = ExclusionSet::new();
        assert!(exclusions.is_excluded(&PathBuf::from("build.gradle.kts")));
        assert!(exclusions.is_excluded(&PathBuf::from("settings.gradle.kts")));
        assert!(exclusions.is_excluded(&PathBuf::from("submodule/build.gradle")));
        assert!(exclusions.is_excluded_with_type(&PathBuf::from("build.gradle.kts"), false));
        assert!(!exclusions.is_excluded(&PathBuf::from("src/Main.java")));
    }

    #[test]
    fn glob_match_directory_pattern() {
        let exclusions = ExclusionSet::new();
        let path = PathBuf::from("node_modules/package/index.js");
        assert!(exclusions.is_excluded(&path));
    }

    #[test]
    fn directory_patterns_match_complete_components() {
        let exclusions = ExclusionSet::new();
        for name in ["bin", "out", "build", "target"] {
            for source in ["A.java", "B.kt"] {
                let excluded = PathBuf::from(name).join(source);
                let included = PathBuf::from(format!(".tmp123{name}")).join(source);
                assert!(exclusions.is_excluded(&excluded));
                assert!(!exclusions.is_excluded(&included), "{included:?}");
                assert!(!exclusions.is_excluded_with_type(&included, false));
            }
        }
        assert!(exclusions.prunes_dir(Path::new("bin")));
        assert!(!exclusions.prunes_dir(Path::new(".tmp123bin")));
    }

    #[test]
    fn is_excluded_with_type_file() {
        let exclusions = ExclusionSet::new();
        let path = PathBuf::from("src/Main.java");
        assert!(!exclusions.is_excluded_with_type(&path, false));
    }

    #[test]
    fn is_excluded_with_type_directory() {
        let exclusions = ExclusionSet::new();
        let path = PathBuf::from("build/file.txt");
        assert!(exclusions.is_excluded_with_type(&path, true));
    }

    #[test]
    fn exclude_jar_files() {
        let exclusions = ExclusionSet::new();
        let path = PathBuf::from("lib/something.jar");
        assert!(exclusions.is_excluded(&path));
    }

    #[test]
    fn exclude_class_files() {
        let exclusions = ExclusionSet::new();
        let path = PathBuf::from("target/classes/Main.class");
        assert!(exclusions.is_excluded(&path));
    }

    #[test]
    fn exclude_gradle_directory() {
        let exclusions = ExclusionSet::new();
        let path = PathBuf::from(".gradle/8.5/fileChanges");
        assert!(exclusions.is_excluded(&path));
    }

    #[test]
    fn exclude_idea_directory() {
        let exclusions = ExclusionSet::new();
        let path = PathBuf::from(".idea/modules.xml");
        assert!(exclusions.is_excluded(&path));
    }

    #[test]
    fn exclude_git_directory() {
        let exclusions = ExclusionSet::new();
        let path = PathBuf::from(".git/config");
        assert!(exclusions.is_excluded(&path));
    }

    #[test]
    fn exclude_vlie_directory() {
        let exclusions = ExclusionSet::new();
        let path = PathBuf::from(".vlie/cache");
        assert!(exclusions.is_excluded(&path));
    }

    #[test]
    fn default_exclusion_set() {
        let exclusions = ExclusionSet::new();
        let path = PathBuf::from("node_modules/lodash/index.js");
        assert!(exclusions.is_excluded(&path));
    }

    #[test]
    fn generated_source_root_directory_itself_is_not_excluded() {
        let exclusions = ExclusionSet::new();
        let tmp = tempfile::tempdir().unwrap();
        for dir in vlie_common::GENERATED_SOURCE_DIRS {
            let trimmed = dir.trim_end_matches('/');
            assert!(!exclusions.is_excluded_with_type(Path::new(trimmed), true));
            assert!(!exclusions.prunes_dir(Path::new(trimmed)));

            let nested = tmp.path().join(trimmed);
            std::fs::create_dir_all(&nested).unwrap();
            assert!(!exclusions.is_excluded(&nested), "{nested:?}");
            assert!(!exclusions.is_excluded_with_type(&nested, true));
            assert!(!exclusions.prunes_dir(&nested));
        }

        // Build output roots are excluded as directories but not pruned, while
        // compiled-output subdirectories are both excluded and pruned.
        for root in ["target", "build"] {
            assert!(exclusions.is_excluded_with_type(Path::new(root), true));
            assert!(!exclusions.prunes_dir(Path::new(root)));
            let classes = PathBuf::from(root).join("classes");
            assert!(exclusions.is_excluded_with_type(&classes, true));
            assert!(exclusions.prunes_dir(&classes));
        }
    }

    #[test]
    fn walk_unignored_sources_preserves_error_kind() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing");
        let err = walk_unignored_sources(&missing).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::NotFound);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            let locked = dir.path().join("locked");
            std::fs::create_dir(&locked).unwrap();
            let orig = locked.metadata().unwrap().permissions();
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
            let denied = std::fs::read_dir(&locked).is_err();
            let result = walk_unignored_sources(&locked);
            std::fs::set_permissions(&locked, orig).unwrap();
            if denied {
                assert_eq!(
                    result.unwrap_err().kind(),
                    std::io::ErrorKind::PermissionDenied
                );
            }
        }
    }

    #[test]
    fn failed_source_walk_logs_completed_count() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("missing");
        let log = tempfile::NamedTempFile::new().unwrap();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(log.reopen().unwrap())
            .with_ansi(false)
            .with_max_level(tracing::Level::DEBUG)
            .with_span_events(tracing_subscriber::fmt::format::FmtSpan::CLOSE)
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            assert!(walk_unignored_sources(&root).is_err());
        });
        let stderr = std::fs::read_to_string(log.path()).unwrap();
        let fields = format!(
            "walk_unignored_sources{{stage=\"vfs_scan\" root={} file_count=0}}",
            root.display()
        );
        assert!(
            stderr
                .lines()
                .any(|line| line.contains(&fields) && line.contains("close")),
            "{stderr}"
        );
    }

    #[test]
    fn walk_unignored_sources_honors_gitignore_and_builtins() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join(".gitignore"), "gen/\n").unwrap();
        for rel in [
            "build.gradle.kts",
            "src/layout/Panel.java",
            "src/A.java",
            "src/B.kt",
            "src/c.kts",
            "gen/G.java",
            "target/T.java",
            "target/generated-sources/Generated.java",
            "README.md",
        ] {
            let path = root.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        let found: Vec<PathBuf> = walk_unignored_sources(root)
            .unwrap()
            .into_iter()
            .map(|(path, _)| path.strip_prefix(root).unwrap().to_path_buf())
            .collect();
        assert_eq!(
            found,
            vec![
                PathBuf::from("build.gradle.kts"),
                PathBuf::from("src/A.java"),
                PathBuf::from("src/B.kt"),
                PathBuf::from("src/c.kts"),
                PathBuf::from("src/layout/Panel.java"),
            ]
        );
    }

    #[test]
    fn walk_unignored_sources_lets_the_nearest_ignore_rule_decide() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for rel in ["sub/Kept.java", "sub/Dropped.java", "sub/deep/Other.java"] {
            let path = root.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        // The ancestor's rules apply below a root that doesn't hold them,
        // and a nearer file takes one of them back.
        std::fs::write(root.join(".gitignore"), "\u{feff}*.java\n").unwrap();
        std::fs::write(root.join("sub/.gitignore"), "!Kept.java\n").unwrap();
        let found: Vec<PathBuf> = walk_unignored_sources(&root.join("sub"))
            .unwrap()
            .into_iter()
            .map(|(path, _)| path.strip_prefix(root).unwrap().to_path_buf())
            .collect();
        assert_eq!(found, vec![PathBuf::from("sub/Kept.java")]);
    }
}
