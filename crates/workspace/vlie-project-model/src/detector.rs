// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Convention-based project detection.
//!
//! Scans the filesystem for standard build files and directory structures
//! to identify source roots, language versions, and module boundaries.

use crate::CONFIG_FILE_NAME;
use crate::convention::{SourceRootEntry, source_roots_from};
use crate::discovery::{DiskWorkspaceSource, WorkspaceSource};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub use vlie_core::{JavaVersion, KotlinVersion};

/// Detected build system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectedBuildSystem {
    Gradle,
    Maven,
    Bazel,
}

/// Result of convention-based project detection (no build system invocation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConventionModel {
    /// Project root directory.
    pub root: PathBuf,
    /// Detected build system.
    pub build_system: DetectedBuildSystem,
    /// Discovered modules.
    pub modules: Vec<ConventionModule>,
}

/// A module discovered by filesystem conventions (no dependency info).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConventionModule {
    /// Module root directory (relative to project root, or absolute if root).
    pub path: PathBuf,
    /// Source roots within this module.
    pub source_roots: Vec<SourceRootEntry>,
    /// Detected Java version (Gradle's `sourceCompatibility`/`targetCompatibility`/
    /// `jvmTarget`, or Maven's `maven.compiler.release`/`source`/`target`).
    pub java_version: Option<JavaVersion>,
    /// Detected Kotlin version (Gradle's `kotlinOptions.languageVersion`, or Maven's
    /// `kotlin.compiler.languageVersion`).
    pub kotlin_version: Option<KotlinVersion>,
}

impl ConventionModule {
    /// Detect a module using workspace observations.
    pub fn from_source(source: &dyn WorkspaceSource, path: &Path) -> Self {
        let versions = detect_versions(source, path);
        Self {
            path: path.to_path_buf(),
            source_roots: source_roots_from(source, path),
            java_version: versions.java,
            kotlin_version: versions.kotlin,
        }
    }
}

/// Java/Kotlin versions detected from a module's Gradle or Maven build file, if any.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct DetectedVersions {
    java: Option<JavaVersion>,
    kotlin: Option<KotlinVersion>,
}

const MAX_BUILD_FILE_BYTES: u64 = 4 * 1024 * 1024;

fn read_build_file_lossy(source: &dyn WorkspaceSource, path: &Path) -> std::io::Result<String> {
    let bytes = source.read(path, MAX_BUILD_FILE_BYTES)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Heuristic: detect Java and Kotlin versions from a module's build file — Gradle's
/// `sourceCompatibility`/`targetCompatibility`/`jvmTarget` and `kotlinOptions.languageVersion`,
/// or Maven's `maven.compiler.release`/`source`/`target` and
/// `kotlin.compiler.languageVersion` properties. Reads each candidate file once and
/// extracts both languages, rather than one file read per language. Tries Gradle files
/// before `pom.xml` — a module is one build system or the other in practice, but nothing
/// stops both files existing (e.g. mid-migration), and Gradle is checked first only
/// because it was supported first, with no other significance to the order. Returns a
/// default (both `None`) if no build file is found or nothing matches.
fn detect_versions(source: &dyn WorkspaceSource, module_root: &Path) -> DetectedVersions {
    for filename in &["build.gradle.kts", "build.gradle"] {
        let build_file = vlie_core::join_path(module_root, Path::new(filename));
        if let Ok(contents) = read_build_file_lossy(source, &build_file) {
            let versions = DetectedVersions {
                java: parse_java_version_from_gradle(&contents),
                kotlin: parse_kotlin_version_from_gradle(&contents),
            };
            if versions.java.is_some() || versions.kotlin.is_some() {
                return versions;
            }
        }
    }
    let pom = vlie_core::join_path(module_root, Path::new("pom.xml"));
    if let Ok(contents) = read_build_file_lossy(source, &pom) {
        let versions = DetectedVersions {
            java: parse_java_version_from_maven(&contents),
            kotlin: parse_kotlin_version_from_maven(&contents),
        };
        if versions.java.is_some() || versions.kotlin.is_some() {
            return versions;
        }
    }
    DetectedVersions::default()
}

fn parse_major_java_version(version_str: &str) -> Option<JavaVersion> {
    let major = if let Some(rest) = version_str.strip_prefix("1.") {
        rest.split('.').next()?
    } else {
        version_str.split('.').next()?
    };
    major.parse().ok().map(JavaVersion)
}

fn parse_java_version_from_gradle(contents: &str) -> Option<JavaVersion> {
    static PATTERNS: OnceLock<Vec<regex_lite::Regex>> = OnceLock::new();
    let regexes = PATTERNS.get_or_init(|| {
        [
            r#"sourceCompatibility\s*=\s*"(\d+(?:\.\d+)?)""#,
            r#"sourceCompatibility\s*=\s*'(\d+(?:\.\d+)?)'"#,
            r#"targetCompatibility\s*=\s*"(\d+(?:\.\d+)?)""#,
            r#"targetCompatibility\s*=\s*'(\d+(?:\.\d+)?)'"#,
            r#"jvmTarget\s*=\s*"(\d+(?:\.\d+)?)""#,
            r#"jvmTarget\s*=\s*'(\d+(?:\.\d+)?)'"#,
        ]
        .iter()
        .filter_map(|pattern| regex_lite::Regex::new(pattern).ok())
        .collect()
    });
    for re in regexes {
        if let Some(caps) = re.captures(contents)
            && let Some(m) = caps.get(1)
        {
            return parse_major_java_version(m.as_str());
        }
    }
    None
}

/// Heuristic: detect Kotlin's `languageVersion` out of a `kotlinOptions { ... }` block
/// (Groovy or Kotlin DSL, either quote style), e.g. `languageVersion = "2.1"`. A bare
/// text scan like [`parse_java_version_from_gradle`] — it does not parse the enclosing
/// `kotlinOptions`/`tasks.withType(KotlinCompile)` block structure, so a `languageVersion`
/// assignment anywhere in the file matches.
fn parse_kotlin_version_from_gradle(contents: &str) -> Option<KotlinVersion> {
    static PATTERNS: OnceLock<Vec<regex_lite::Regex>> = OnceLock::new();
    let regexes = PATTERNS.get_or_init(|| {
        [
            r#"languageVersion\s*=\s*"(\d+\.\d+)""#,
            r#"languageVersion\s*=\s*'(\d+\.\d+)'"#,
        ]
        .iter()
        .filter_map(|pattern| regex_lite::Regex::new(pattern).ok())
        .collect()
    });
    for re in regexes {
        if let Some(caps) = re.captures(contents)
            && let Some(m) = caps.get(1)
        {
            return m.as_str().parse::<KotlinVersion>().ok();
        }
    }
    None
}

/// Heuristic: detect Java version from `pom.xml`'s `maven.compiler.release`/`source`/
/// `target` properties, e.g. `<maven.compiler.release>17</maven.compiler.release>`. A
/// bare text scan like [`parse_java_version_from_gradle`] — it does not parse XML
/// structure, so a matching tag anywhere in the file (inside `<properties>`, a profile,
/// or elsewhere) matches.
fn parse_java_version_from_maven(contents: &str) -> Option<JavaVersion> {
    static PATTERNS: OnceLock<Vec<regex_lite::Regex>> = OnceLock::new();
    let regexes = PATTERNS.get_or_init(|| {
        [
            r#"<maven\.compiler\.release>\s*(\d+(?:\.\d+)?)\s*</maven\.compiler\.release>"#,
            r#"<maven\.compiler\.source>\s*(\d+(?:\.\d+)?)\s*</maven\.compiler\.source>"#,
            r#"<maven\.compiler\.target>\s*(\d+(?:\.\d+)?)\s*</maven\.compiler\.target>"#,
        ]
        .iter()
        .filter_map(|pattern| regex_lite::Regex::new(pattern).ok())
        .collect()
    });
    for re in regexes {
        if let Some(caps) = re.captures(contents)
            && let Some(m) = caps.get(1)
        {
            return parse_major_java_version(m.as_str());
        }
    }
    None
}

/// Heuristic: detect Kotlin version from `pom.xml`'s
/// `kotlin.compiler.languageVersion` property (the Kotlin Maven plugin's standard
/// property), e.g. `<kotlin.compiler.languageVersion>2.1</kotlin.compiler.languageVersion>`.
fn parse_kotlin_version_from_maven(contents: &str) -> Option<KotlinVersion> {
    static PATTERN: OnceLock<Option<regex_lite::Regex>> = OnceLock::new();
    let re = PATTERN
        .get_or_init(|| {
            regex_lite::Regex::new(
                r#"<kotlin\.compiler\.languageVersion>\s*(\d+\.\d+)\s*</kotlin\.compiler\.languageVersion>"#,
            )
            .ok()
        })
        .as_ref()?;
    let caps = re.captures(contents)?;
    caps.get(1)?.as_str().parse::<KotlinVersion>().ok()
}

/// Detect project structure from filesystem conventions.
///
/// Scans for build system files (Gradle/Maven) and standard source root
/// directory structures to build a convention-based project model.
///
/// Returns `None` if no recognized build system is found.
pub fn detect_project(workspace_root: &Path) -> Option<ConventionModel> {
    detect_project_from(&DiskWorkspaceSource, workspace_root)
}

/// Detect the project using workspace observations.
pub fn detect_project_from(
    source: &dyn WorkspaceSource,
    workspace_root: &Path,
) -> Option<ConventionModel> {
    if !source.is_directory(workspace_root) {
        return None;
    }
    let span = tracing::debug_span!(
        "detect_project",
        stage = "project_detection",
        root = %workspace_root.display(),
        file_count = tracing::field::Empty,
    );
    let _entered = span.enter();
    let model = detect_build_system(source, workspace_root).map(|build_system| ConventionModel {
        root: workspace_root.to_path_buf(),
        build_system,
        modules: detect_modules(source, workspace_root, build_system),
    });
    // Convention detection identifies directories without enumerating source files.
    span.record("file_count", 0_u64);
    model
}

/// The root of the workspace `directory` lies in, or `None` when neither it
/// nor any directory above it is one.
///
/// The nearest synced model (`.vlie/project.json`) names it. Without one, a
/// Gradle settings file does, or else the outermost of the unbroken run of
/// directories with a build descriptor that starts at the nearest one. Without
/// either, the nearest `.vlie.toml` does.
#[must_use]
pub fn enclosing_workspace(directory: &Path) -> Option<PathBuf> {
    enclosing_workspace_from(&DiskWorkspaceSource, directory)
}

/// Find the enclosing workspace using workspace observations.
pub fn enclosing_workspace_from(source: &dyn WorkspaceSource, directory: &Path) -> Option<PathBuf> {
    let mut gradle_settings: Option<&Path> = None;
    let mut bazel_marker: Option<&Path> = None;
    let mut build_run_outermost: Option<&Path> = None;
    let mut build_run_ended = false;
    let mut config_file: Option<&Path> = None;

    for dir in directory.ancestors().take_while(|dir| source.contains(dir)) {
        if descriptor_exists(source, dir, ".vlie/project.json") {
            return Some(dir.to_path_buf());
        }
        let has_gradle_settings = descriptor_exists(source, dir, "settings.gradle")
            || descriptor_exists(source, dir, "settings.gradle.kts");
        if gradle_settings.is_none() && has_gradle_settings {
            gradle_settings = Some(dir);
        }
        let has_bazel = bazel_workspace_marker_from(source, dir).is_some();
        if bazel_marker.is_none() && has_bazel {
            bazel_marker = Some(dir);
        }
        if !build_run_ended {
            let has_build = has_gradle_settings
                || descriptor_exists(source, dir, "build.gradle.kts")
                || descriptor_exists(source, dir, "build.gradle")
                || descriptor_exists(source, dir, "pom.xml")
                || has_bazel;
            if has_build {
                build_run_outermost = Some(dir);
            } else if build_run_outermost.is_some() {
                build_run_ended = true;
            }
        }
        if config_file.is_none() && descriptor_exists(source, dir, CONFIG_FILE_NAME) {
            config_file = Some(dir);
        }
    }

    gradle_settings
        .or(bazel_marker)
        .or(build_run_outermost)
        .or(config_file)
        .map(Path::to_path_buf)
}

fn detect_build_system(source: &dyn WorkspaceSource, root: &Path) -> Option<DetectedBuildSystem> {
    if descriptor_exists(source, root, "build.gradle.kts")
        || descriptor_exists(source, root, "build.gradle")
        || descriptor_exists(source, root, "settings.gradle.kts")
        || descriptor_exists(source, root, "settings.gradle")
    {
        Some(DetectedBuildSystem::Gradle)
    } else if descriptor_exists(source, root, "pom.xml") {
        Some(DetectedBuildSystem::Maven)
    } else if bazel_workspace_marker_from(source, root).is_some() {
        Some(DetectedBuildSystem::Bazel)
    } else {
        None
    }
}

/// Bazel workspace root marker filenames in preference order.
const BAZEL_WORKSPACE_MARKERS: [&str; 3] = ["MODULE.bazel", "WORKSPACE.bazel", "WORKSPACE"];

/// Return the first Bazel workspace marker file in `root` (`MODULE.bazel`,
/// `WORKSPACE.bazel`, or `WORKSPACE`), requiring a regular file whose on-disk
/// name matches case-sensitively so a `workspace/` directory or lowercase
/// `workspace` file on macOS/Windows never matches `WORKSPACE`.
pub fn bazel_workspace_marker(root: &Path) -> Option<PathBuf> {
    bazel_workspace_marker_from(&DiskWorkspaceSource, root)
}

/// Find the first exact Bazel marker using workspace observations.
pub fn bazel_workspace_marker_from(source: &dyn WorkspaceSource, root: &Path) -> Option<PathBuf> {
    BAZEL_WORKSPACE_MARKERS
        .iter()
        .find(|&&name| exact_file_exists_from(source, root, name))
        .map(|name| root.join(name))
}

/// Whether `root` contains a file named `name` with an exact case-sensitive
/// directory entry match (safe on case-insensitive filesystems such as macOS
/// APFS and Windows NTFS).
pub fn exact_file_exists(root: &Path, name: &str) -> bool {
    exact_file_exists_from(&DiskWorkspaceSource, root, name)
}

/// Match an actual case-sensitive directory entry using workspace observations.
pub fn exact_file_exists_from(source: &dyn WorkspaceSource, root: &Path, name: &str) -> bool {
    if !source.is_file(&root.join(name)) {
        return false;
    }
    source
        .names(root)
        .is_ok_and(|entries| entries.iter().any(|entry| entry == name))
}

fn detect_modules(
    source: &dyn WorkspaceSource,
    root: &Path,
    build_system: DetectedBuildSystem,
) -> Vec<ConventionModule> {
    match build_system {
        DetectedBuildSystem::Gradle => detect_gradle_modules(source, root),
        DetectedBuildSystem::Maven => detect_maven_modules(source, root),
        DetectedBuildSystem::Bazel => vec![ConventionModule::from_source(source, root)],
    }
}

fn descriptor_exists(source: &dyn WorkspaceSource, root: &Path, name: &str) -> bool {
    source.is_file(&vlie_core::join_path(root, Path::new(name)))
}

fn has_build_file(source: &dyn WorkspaceSource, path: &Path) -> bool {
    descriptor_exists(source, path, "build.gradle")
        || descriptor_exists(source, path, "build.gradle.kts")
        || descriptor_exists(source, path, "pom.xml")
}

fn detect_gradle_modules(source: &dyn WorkspaceSource, root: &Path) -> Vec<ConventionModule> {
    let mut modules = vec![ConventionModule::from_source(source, root)];
    modules.extend(submodules(source, root, |path| {
        has_build_file(source, path)
    }));
    modules
}

/// The modules in the directories right in `root` that `is_module` accepts,
/// in the order of their paths.
fn submodules(
    source: &dyn WorkspaceSource,
    root: &Path,
    is_module: impl Fn(&Path) -> bool,
) -> Vec<ConventionModule> {
    let mut paths: Vec<PathBuf> = source
        .names(root)
        .unwrap_or_default()
        .into_iter()
        .map(|entry| root.join(entry))
        .filter(|path| source.is_directory(path) && is_module(path))
        .collect();
    paths.sort();
    paths
        .iter()
        .map(|path| ConventionModule::from_source(source, path))
        .collect()
}

fn detect_maven_modules(source: &dyn WorkspaceSource, root: &Path) -> Vec<ConventionModule> {
    let mut modules = vec![ConventionModule::from_source(source, root)];
    modules.extend(submodules(source, root, |path| {
        descriptor_exists(source, path, "pom.xml")
    }));
    modules
}
