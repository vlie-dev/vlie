// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! File exclusion patterns based on .gitignore and project config.

use std::path::{Path, PathBuf};

use ignore::gitignore::Gitignore;
use rustc_hash::FxHashMap;

const BUILTIN_PATTERNS: &[&str] = &[
    "build/",
    "target/",
    ".gradle/",
    "node_modules/",
    ".idea/",
    ".git/",
    "out/",
    "bin/",
    ".vlie/",
    "*.class",
    "*.jar",
    "*.war",
];

/// Whether `path` lies under a generated-source directory, which wins over
/// the build-output patterns: generated source is indexed and analyzed.
fn is_generated_source(path: &Path) -> bool {
    vlie_common::is_generated_source_path(&path.to_string_lossy())
}

#[derive(Clone)]
pub struct ExclusionSet {
    gitignore: Option<Gitignore>,
    project_ignores: Vec<String>,
    builtins: Vec<String>,
    dir_cache: FxHashMap<PathBuf, bool>,
}

impl ExclusionSet {
    pub fn new() -> Self {
        Self {
            gitignore: None,
            project_ignores: Vec::new(),
            builtins: BUILTIN_PATTERNS.iter().map(|s| (*s).to_string()).collect(),
            dir_cache: FxHashMap::default(),
        }
    }

    pub fn add_gitignore(&mut self, dir: &Path) -> std::io::Result<()> {
        let ignore_path = dir.join(".gitignore");
        if ignore_path.exists() {
            let (matcher, err) = Gitignore::new(&ignore_path);
            if let Some(e) = err {
                tracing::warn!(path = %ignore_path.display(), error = %e, "failed to parse ignore file");
            }
            self.gitignore = Some(matcher);
        }
        Ok(())
    }

    pub fn add_project_ignores(&mut self, patterns: impl IntoIterator<Item = String>) {
        self.project_ignores.extend(patterns);
    }

    pub fn is_excluded(&self, path: &Path) -> bool {
        if self.is_build_config(path) {
            return true;
        }

        // Generated *source* is source: it must be indexed and analyzed even
        // though it sits under a build-output root.
        if is_generated_source(path) {
            return false;
        }

        let is_dir = self
            .dir_cache
            .get(path)
            .copied()
            .unwrap_or_else(|| path.is_dir());

        for pattern in &self.builtins {
            if glob_match(pattern, path, is_dir) {
                return true;
            }
        }

        if let Some(ref gitignore) = self.gitignore
            && gitignore.matched(path, is_dir).is_ignore()
        {
            return true;
        }

        for pattern in &self.project_ignores {
            if glob_match(pattern, path, is_dir) {
                return true;
            }
        }

        false
    }

    pub fn is_excluded_with_type(&self, path: &Path, is_dir: bool) -> bool {
        if is_generated_source(path) {
            return false;
        }

        if self.is_build_config(path) {
            return true;
        }

        for pattern in &self.builtins {
            if glob_match(pattern, path, is_dir) {
                return true;
            }
        }

        if let Some(ref gitignore) = self.gitignore
            && gitignore.matched(path, is_dir).is_ignore()
        {
            return true;
        }

        for pattern in &self.project_ignores {
            if glob_match(pattern, path, is_dir) {
                return true;
            }
        }

        false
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
        // `build/` and the other directory patterns match a path below the
        // directory, so the directory is judged as such a path.
        let inside = dir.join("");
        if vlie_common::may_hold_generated_source(&inside.to_string_lossy()) {
            return false;
        }
        self.is_excluded_with_type(&inside, true)
    }

    pub fn cache_dir_status(&mut self, path: PathBuf, is_dir: bool) {
        self.dir_cache.insert(path, is_dir);
    }
}

impl Default for ExclusionSet {
    fn default() -> Self {
        Self::new()
    }
}

/// Recursively walks `root` respecting `.gitignore` files (even outside a
/// git repository) and built-in build-directory exclusions, returning every
/// recognized Java or Kotlin source file in deterministic path order.
///
/// # Errors
///
/// Returns the traversal error when a directory cannot be read.
pub fn walk_unignored_sources(root: &Path) -> std::io::Result<Vec<(PathBuf, crate::FileLanguage)>> {
    let span = tracing::debug_span!(
        "walk_unignored_sources",
        stage = "vfs_scan",
        root = %root.display(),
        file_count = tracing::field::Empty,
    );
    let _entered = span.enter();
    let mut builder = ignore::WalkBuilder::new(root);
    // Formatting writes user sources. Unlike indexing, it skips generated
    // output trees entirely and includes Kotlin build scripts. Compare only
    // directory names below the requested root, never path suffixes.
    builder
        .require_git(false)
        .git_ignore(true)
        .git_global(false)
        .git_exclude(false)
        .ignore(false)
        .parents(true)
        .hidden(false)
        .filter_entry(|entry| {
            entry.depth() == 0
                || !entry.file_type().is_some_and(|ty| ty.is_dir())
                || !BUILTIN_PATTERNS
                    .iter()
                    .filter_map(|pattern| pattern.strip_suffix('/'))
                    .any(|name| entry.file_name() == name)
        });

    let mut files: Vec<_> = Vec::new();
    for entry in builder.build() {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                span.record("file_count", files.len());
                return Err(std::io::Error::other(error));
            }
        };
        let path = entry.path();
        if !entry.file_type().is_some_and(|ft| ft.is_file()) {
            continue;
        }
        let lang = crate::FileLanguage::from_path(path);
        if matches!(
            lang,
            crate::FileLanguage::Java
                | crate::FileLanguage::Kotlin
                | crate::FileLanguage::KotlinScript
        ) {
            files.push((path.to_path_buf(), lang));
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    span.record("file_count", files.len());
    Ok(files)
}

fn glob_match(pattern: &str, path: &Path, is_dir: bool) -> bool {
    if let Some(prefix) = pattern.strip_suffix('/') {
        // A directory pattern matches complete components, including the
        // directory itself when checking a directory for pruning.
        let directory = if is_dir { Some(path) } else { path.parent() };
        return !prefix.is_empty()
            && directory
                .is_some_and(|dir| dir.ancestors().any(|ancestor| ancestor.ends_with(prefix)));
    }
    let path_str = path.to_string_lossy();
    if let Some(rest) = pattern.strip_prefix('*') {
        match rest.strip_suffix('*') {
            // *middle* pattern - contains the middle part
            Some(middle) => path_str.contains(middle),
            // *suffix pattern (like *.txt); a lone `*` has an empty suffix
            // and matches every path
            None => path_str.ends_with(rest),
        }
    } else if let Some(prefix) = pattern.strip_suffix('*') {
        // prefix* pattern (like temp_*)
        path_str.starts_with(prefix) || path_str.starts_with(&format!("{}/", prefix))
    } else {
        // Literal match - check path components
        path_str.ends_with(pattern)
            || path_str.contains(&format!("/{}/", pattern))
            || path_str.contains(&format!("{}/", pattern))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn project_ignores() {
        let mut exclusions = ExclusionSet::new();
        exclusions.add_project_ignores(["generated/".to_string(), "temp_*".to_string()]);

        assert!(exclusions.is_excluded(&PathBuf::from("generated/Foo.java")));
        assert!(exclusions.is_excluded(&PathBuf::from("temp_file.txt")));
        assert!(!exclusions.is_excluded(&PathBuf::from("src/Main.java")));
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
    fn an_empty_directory_pattern_excludes_no_path() {
        let mut exclusions = ExclusionSet::new();
        exclusions.add_project_ignores(["/".to_owned()]);
        assert!(!exclusions.is_excluded(Path::new("src/A.java")));
        assert!(!exclusions.prunes_dir(Path::new("src")));
    }

    #[test]
    fn glob_match_suffix_pattern() {
        let mut exclusions = ExclusionSet::new();
        exclusions.add_project_ignores(["*.log".to_string()]);

        assert!(exclusions.is_excluded(&PathBuf::from("error.log")));
        assert!(exclusions.is_excluded(&PathBuf::from("debug.log")));
        assert!(!exclusions.is_excluded(&PathBuf::from("data.txt")));
    }

    #[test]
    fn glob_match_prefix_pattern() {
        let mut exclusions = ExclusionSet::new();
        exclusions.add_project_ignores(["temp*".to_string()]);

        assert!(exclusions.is_excluded(&PathBuf::from("temp_file.txt")));
        assert!(exclusions.is_excluded(&PathBuf::from("temp123.txt")));
        assert!(exclusions.is_excluded(&PathBuf::from("template.txt")));
    }

    #[test]
    fn glob_match_middle_pattern() {
        let mut exclusions = ExclusionSet::new();
        exclusions.add_project_ignores(["*test*".to_string()]);

        assert!(exclusions.is_excluded(&PathBuf::from("my_test_file.txt")));
        assert!(exclusions.is_excluded(&PathBuf::from("test.txt")));
        assert!(!exclusions.is_excluded(&PathBuf::from("best.txt")));
    }

    #[test]
    fn a_lone_star_pattern_excludes_every_path() {
        let mut exclusions = ExclusionSet::new();
        exclusions.add_project_ignores(["*".to_string()]);

        assert!(exclusions.is_excluded(&PathBuf::from("src/Main.java")));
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
    fn cache_dir_status() {
        let mut exclusions = ExclusionSet::new();
        let path = PathBuf::from("/some/path");
        exclusions.cache_dir_status(path.clone(), true);

        assert_eq!(exclusions.dir_cache.get(&path), Some(&true));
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
    fn multiple_project_ignores() {
        let mut exclusions = ExclusionSet::new();
        exclusions.add_project_ignores([
            "generated/".to_string(),
            "dist/".to_string(),
            "*.tmp".to_string(),
        ]);

        assert!(exclusions.is_excluded(&PathBuf::from("generated/Output.java")));
        assert!(exclusions.is_excluded(&PathBuf::from("dist/bundle.js")));
        assert!(exclusions.is_excluded(&PathBuf::from("data.tmp")));
        assert!(!exclusions.is_excluded(&PathBuf::from("src/Main.java")));
    }

    #[test]
    fn default_exclusion_set() {
        let exclusions = ExclusionSet::default();
        let path = PathBuf::from("node_modules/lodash/index.js");
        assert!(exclusions.is_excluded(&path));
    }

    #[test]
    fn add_gitignore_reads_the_patterns_of_the_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(".gitignore"), "Generated.java\n").unwrap();
        let mut exclusions = ExclusionSet::new();
        exclusions.add_gitignore(dir.path()).unwrap();
        assert!(exclusions.is_excluded(&dir.path().join("Generated.java")));
        assert!(!exclusions.is_excluded(&dir.path().join("Main.java")));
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
}
