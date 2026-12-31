// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Convention-based project detection.
//!
//! Scans the filesystem for standard build files and directory structures
//! to identify source roots, language versions, and module boundaries.

use crate::CONFIG_FILE_NAME;
use crate::convention::{SourceRootEntry, detect_source_roots};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use vlie_common::filesystem::check_workspace;

pub use vlie_common::{JavaVersion, KotlinVersion};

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
    /// Single-module project (root directory is the only module).
    pub fn single(root: &Path) -> Self {
        Self::from_conventions(root)
    }

    /// Detect source roots by convention in the given directory.
    pub fn from_conventions(path: &Path) -> Self {
        let versions = detect_versions(path);
        Self {
            path: path.to_path_buf(),
            source_roots: detect_source_roots(path),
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

fn read_build_file_lossy(path: &Path) -> std::io::Result<String> {
    use std::io::Read as _;
    check_workspace(path)?;
    let file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take(MAX_BUILD_FILE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BUILD_FILE_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "build file exceeds size limit",
        ));
    }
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
fn detect_versions(module_root: &Path) -> DetectedVersions {
    for filename in &["build.gradle.kts", "build.gradle"] {
        let build_file = vlie_common::join_path(module_root, Path::new(filename));
        if let Ok(contents) = read_build_file_lossy(&build_file) {
            let versions = DetectedVersions {
                java: parse_java_version_from_gradle(&contents),
                kotlin: parse_kotlin_version_from_gradle(&contents),
            };
            if versions.java.is_some() || versions.kotlin.is_some() {
                return versions;
            }
        }
    }
    let pom = vlie_common::join_path(module_root, Path::new("pom.xml"));
    if let Ok(contents) = read_build_file_lossy(&pom) {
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
    check_workspace(workspace_root).ok()?;
    let span = tracing::debug_span!(
        "detect_project",
        stage = "project_detection",
        root = %workspace_root.display(),
        file_count = tracing::field::Empty,
    );
    let _entered = span.enter();
    let model = detect_build_system(workspace_root).map(|build_system| ConventionModel {
        root: workspace_root.to_path_buf(),
        build_system,
        modules: detect_modules(workspace_root, build_system),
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
    let mut gradle_settings: Option<&Path> = None;
    let mut bazel_marker: Option<&Path> = None;
    let mut build_run_outermost: Option<&Path> = None;
    let mut build_run_ended = false;
    let mut config_file: Option<&Path> = None;

    for dir in directory
        .ancestors()
        .take_while(|dir| check_workspace(dir).is_ok())
    {
        if descriptor_exists(dir, ".vlie/project.json") {
            return Some(dir.to_path_buf());
        }
        let has_gradle_settings = descriptor_exists(dir, "settings.gradle")
            || descriptor_exists(dir, "settings.gradle.kts");
        if gradle_settings.is_none() && has_gradle_settings {
            gradle_settings = Some(dir);
        }
        let has_bazel = has_bazel_workspace_marker(dir);
        if bazel_marker.is_none() && has_bazel {
            bazel_marker = Some(dir);
        }
        if !build_run_ended {
            let has_build = has_gradle_settings
                || descriptor_exists(dir, "build.gradle.kts")
                || descriptor_exists(dir, "build.gradle")
                || descriptor_exists(dir, "pom.xml")
                || has_bazel;
            if has_build {
                build_run_outermost = Some(dir);
            } else if build_run_outermost.is_some() {
                build_run_ended = true;
            }
        }
        if config_file.is_none() && descriptor_exists(dir, CONFIG_FILE_NAME) {
            config_file = Some(dir);
        }
    }

    gradle_settings
        .or(bazel_marker)
        .or(build_run_outermost)
        .or(config_file)
        .map(Path::to_path_buf)
}

fn detect_build_system(root: &Path) -> Option<DetectedBuildSystem> {
    if descriptor_exists(root, "build.gradle.kts")
        || descriptor_exists(root, "build.gradle")
        || descriptor_exists(root, "settings.gradle.kts")
        || descriptor_exists(root, "settings.gradle")
    {
        Some(DetectedBuildSystem::Gradle)
    } else if descriptor_exists(root, "pom.xml") {
        Some(DetectedBuildSystem::Maven)
    } else if has_bazel_workspace_marker(root) {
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
pub(crate) fn bazel_workspace_marker(root: &Path) -> Option<PathBuf> {
    BAZEL_WORKSPACE_MARKERS
        .iter()
        .find(|&&name| exact_file_exists(root, name))
        .map(|name| root.join(name))
}

/// Whether `root` holds a Bazel workspace marker file (`MODULE.bazel`,
/// `WORKSPACE.bazel`, or `WORKSPACE`).
pub(crate) fn has_bazel_workspace_marker(root: &Path) -> bool {
    bazel_workspace_marker(root).is_some()
}

/// Whether `root` contains a file named `name` with an exact case-sensitive
/// directory entry match (safe on case-insensitive filesystems such as macOS
/// APFS and Windows NTFS).
pub(crate) fn exact_file_exists(root: &Path, name: &str) -> bool {
    let path = root.join(name);
    if check_workspace(&path).is_err() || !path.is_file() {
        return false;
    }
    let Ok(entries) = std::fs::read_dir(root) else {
        return false;
    };
    entries
        .flatten()
        .any(|entry| entry.file_name() == std::ffi::OsStr::new(name))
}

fn detect_modules(root: &Path, build_system: DetectedBuildSystem) -> Vec<ConventionModule> {
    match build_system {
        DetectedBuildSystem::Gradle => detect_gradle_modules(root),
        DetectedBuildSystem::Maven => detect_maven_modules(root),
        DetectedBuildSystem::Bazel => vec![ConventionModule::single(root)],
    }
}

fn descriptor_exists(root: &Path, name: &str) -> bool {
    let path = vlie_common::join_path(root, Path::new(name));
    check_workspace(&path).is_ok() && path.is_file()
}

fn has_build_file(path: &Path) -> bool {
    descriptor_exists(path, "build.gradle")
        || descriptor_exists(path, "build.gradle.kts")
        || descriptor_exists(path, "pom.xml")
}

fn detect_gradle_modules(root: &Path) -> Vec<ConventionModule> {
    let mut modules = vec![ConventionModule::from_conventions(root)];
    let mut subdirs: Vec<PathBuf> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| check_workspace(path).is_ok() && path.is_dir() && has_build_file(path))
        .collect();
    subdirs.sort();
    for path in subdirs {
        modules.push(ConventionModule::from_conventions(&path));
    }
    modules
}

fn detect_maven_modules(root: &Path) -> Vec<ConventionModule> {
    let mut modules = vec![ConventionModule::from_conventions(root)];
    let mut subdirs: Vec<PathBuf> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            check_workspace(path).is_ok() && path.is_dir() && descriptor_exists(path, "pom.xml")
        })
        .collect();
    subdirs.sort();
    for path in subdirs {
        modules.push(ConventionModule::from_conventions(&path));
    }
    modules
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn create_file(dir: &Path, name: &str) {
        fs::write(dir.join(name), "").unwrap();
    }

    #[test]
    fn detect_gradle_single_module() {
        let dir = TempDir::new().unwrap();
        create_file(dir.path(), "build.gradle");
        create_file(dir.path(), "settings.gradle");
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();
        fs::create_dir_all(dir.path().join("src/main/kotlin")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.build_system, DetectedBuildSystem::Gradle);
        assert_eq!(model.modules.len(), 1);
        assert_eq!(model.modules[0].source_roots.len(), 2);
    }

    #[test]
    fn detect_gradle_multi_module() {
        let dir = TempDir::new().unwrap();
        create_file(dir.path(), "build.gradle");
        create_file(dir.path(), "settings.gradle");
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

        fs::create_dir_all(dir.path().join("submodule")).unwrap();
        create_file(dir.path().join("submodule").as_path(), "build.gradle");
        fs::create_dir_all(dir.path().join("submodule/src/main/java")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.build_system, DetectedBuildSystem::Gradle);
        assert_eq!(model.modules.len(), 2);
    }

    #[test]
    fn detect_maven_single_module() {
        let dir = TempDir::new().unwrap();
        create_file(dir.path(), "pom.xml");
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();
        fs::create_dir_all(dir.path().join("src/test/java")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.build_system, DetectedBuildSystem::Maven);
        assert_eq!(model.modules.len(), 1);
        assert_eq!(model.modules[0].source_roots.len(), 2);
    }

    #[test]
    fn detect_maven_multi_module() {
        let dir = TempDir::new().unwrap();
        create_file(dir.path(), "pom.xml");
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

        fs::create_dir_all(dir.path().join("module1")).unwrap();
        create_file(dir.path().join("module1").as_path(), "pom.xml");
        fs::create_dir_all(dir.path().join("module1/src/main/java")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.build_system, DetectedBuildSystem::Maven);
        assert_eq!(model.modules.len(), 2);
    }

    #[test]
    fn detect_no_build_system() {
        let dir = TempDir::new().unwrap();
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

        let model = detect_project(dir.path());
        assert!(model.is_none());
    }

    #[test]
    fn convention_module_single() {
        let dir = TempDir::new().unwrap();
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();
        fs::create_dir_all(dir.path().join("src/main/kotlin")).unwrap();
        fs::create_dir_all(dir.path().join("src/test/java")).unwrap();

        let module = ConventionModule::single(dir.path());
        assert_eq!(module.source_roots.len(), 3);
    }

    #[test]
    fn convention_module_from_conventions() {
        let dir = TempDir::new().unwrap();
        fs::create_dir_all(dir.path().join("src/main/resources")).unwrap();

        let module = ConventionModule::from_conventions(dir.path());
        assert_eq!(module.source_roots.len(), 1);
        assert_eq!(
            module.source_roots[0].kind,
            crate::convention::SourceRootKind::Resource
        );
    }

    #[test]
    fn detect_gradle_java_version_source_compatibility() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("build.gradle.kts"),
            "sourceCompatibility = \"17\"\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.modules[0].java_version, Some(JavaVersion(17)));
    }

    #[test]
    fn detect_gradle_java_version_target_compatibility() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("build.gradle.kts"),
            "targetCompatibility = \"11\"\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.modules[0].java_version, Some(JavaVersion(11)));
    }

    #[test]
    fn detect_gradle_java_version_jvm_target() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("build.gradle.kts"), "jvmTarget = \"21\"\n").unwrap();
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.modules[0].java_version, Some(JavaVersion(21)));
    }

    #[test]
    fn detect_gradle_java_version_groovy_format() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("build.gradle"),
            "sourceCompatibility = '1.8'\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.modules[0].java_version, Some(JavaVersion(8)));
    }

    #[test]
    fn detect_gradle_no_java_version() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("build.gradle.kts"),
            "plugins { id(\"java\") }\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.modules[0].java_version, None);
    }

    #[test]
    fn detect_gradle_multi_module_java_version_per_module() {
        let dir = TempDir::new().unwrap();
        create_file(dir.path(), "build.gradle");
        create_file(dir.path(), "settings.gradle");
        fs::write(
            dir.path().join("build.gradle"),
            "sourceCompatibility = \"17\"\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

        fs::create_dir_all(dir.path().join("submodule")).unwrap();
        create_file(dir.path().join("submodule").as_path(), "build.gradle");
        fs::write(
            dir.path().join("submodule/build.gradle"),
            "sourceCompatibility = \"11\"\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("submodule/src/main/java")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.modules.len(), 2);
        assert_eq!(model.modules[0].java_version, Some(JavaVersion(17)));
        assert_eq!(model.modules[1].java_version, Some(JavaVersion(11)));
    }

    #[test]
    fn detect_gradle_settings_only() {
        let dir = TempDir::new().unwrap();
        create_file(dir.path(), "settings.gradle.kts");
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.build_system, DetectedBuildSystem::Gradle);
        assert_eq!(model.modules.len(), 1);
    }

    #[test]
    fn detect_maven_by_pom_xml() {
        let dir = TempDir::new().unwrap();
        create_file(dir.path(), "pom.xml");
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.build_system, DetectedBuildSystem::Maven);
    }

    #[test]
    fn detect_gradle_kts() {
        let dir = TempDir::new().unwrap();
        create_file(dir.path(), "build.gradle.kts");
        fs::create_dir_all(dir.path().join("src/main/kotlin")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.build_system, DetectedBuildSystem::Gradle);
    }

    #[test]
    fn convention_model_root_is_absolute() {
        let dir = TempDir::new().unwrap();
        create_file(dir.path(), "build.gradle");
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert!(model.root.is_absolute());
    }

    #[test]
    fn convention_module_path_is_absolute() {
        let dir = TempDir::new().unwrap();
        create_file(dir.path(), "build.gradle");
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

        let module = ConventionModule::single(dir.path());
        assert!(module.path.is_absolute());
    }

    #[test]
    fn detect_gradle_no_submodules() {
        let dir = TempDir::new().unwrap();
        create_file(dir.path(), "build.gradle");
        create_file(dir.path(), "settings.gradle");
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();
        fs::create_dir_all(dir.path().join("subdir-no-build")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.modules.len(), 1);
    }

    #[test]
    fn detect_maven_deeply_nested_only_top_level() {
        let dir = TempDir::new().unwrap();
        create_file(dir.path(), "pom.xml");
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();
        fs::create_dir_all(dir.path().join("submodule/src/main/java")).unwrap();
        create_file(&dir.path().join("submodule"), "pom.xml");
        fs::create_dir_all(dir.path().join("submodule/nested")).unwrap();
        create_file(&dir.path().join("submodule/nested"), "pom.xml");

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.modules.len(), 2);
    }

    #[test]
    fn detect_gradle_groovy_file() {
        let dir = TempDir::new().unwrap();
        create_file(dir.path(), "build.gradle");
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.build_system, DetectedBuildSystem::Gradle);
    }

    #[test]
    fn detect_maven_multi_module_with_java_version() {
        let dir = TempDir::new().unwrap();
        create_file(dir.path(), "pom.xml");
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

        fs::create_dir_all(dir.path().join("module1")).unwrap();
        create_file(dir.path().join("module1").as_path(), "pom.xml");
        fs::create_dir_all(dir.path().join("module1/src/main/java")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.modules.len(), 2);
        assert_eq!(model.build_system, DetectedBuildSystem::Maven);
    }

    #[test]
    fn detect_project_returns_none_for_empty_dir() {
        let dir = TempDir::new().unwrap();

        let model = detect_project(dir.path());
        assert!(model.is_none());
    }

    #[test]
    fn convention_module_from_conventions_detects_java_version() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("build.gradle.kts"),
            "sourceCompatibility = \"17\"\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

        let module = ConventionModule::from_conventions(dir.path());
        assert_eq!(module.java_version, Some(JavaVersion(17)));
    }

    #[test]
    fn convention_module_single_detects_java_version() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("build.gradle.kts"), "jvmTarget = \"21\"\n").unwrap();
        fs::create_dir_all(dir.path().join("src/main/kotlin")).unwrap();

        let module = ConventionModule::single(dir.path());
        assert_eq!(module.java_version, Some(JavaVersion(21)));
    }

    #[test]
    fn detect_gradle_kotlin_version_kotlin_dsl_quotes() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("build.gradle.kts"),
            "kotlinOptions {\n    languageVersion = \"2.1\"\n}\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("src/main/kotlin")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(
            model.modules[0].kotlin_version,
            Some(KotlinVersion::new(2, 1))
        );
    }

    #[test]
    fn detect_gradle_kotlin_version_groovy_dsl_quotes() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("build.gradle"),
            "kotlinOptions {\n    languageVersion = '2.0'\n}\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("src/main/kotlin")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(
            model.modules[0].kotlin_version,
            Some(KotlinVersion::new(2, 0))
        );
    }

    #[test]
    fn detect_gradle_no_kotlin_version() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("build.gradle.kts"),
            "plugins { kotlin(\"jvm\") }\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("src/main/kotlin")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.modules[0].kotlin_version, None);
    }

    #[test]
    fn detect_gradle_java_and_kotlin_version_from_same_file() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("build.gradle.kts"),
            "sourceCompatibility = \"17\"\nkotlinOptions {\n    languageVersion = \"2.1\"\n}\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("src/main/kotlin")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.modules[0].java_version, Some(JavaVersion(17)));
        assert_eq!(
            model.modules[0].kotlin_version,
            Some(KotlinVersion::new(2, 1))
        );
    }

    #[test]
    fn detect_gradle_multi_module_kotlin_version_per_module() {
        let dir = TempDir::new().unwrap();
        create_file(dir.path(), "build.gradle");
        create_file(dir.path(), "settings.gradle");
        fs::write(
            dir.path().join("build.gradle"),
            "kotlinOptions {\n    languageVersion = \"2.0\"\n}\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("src/main/kotlin")).unwrap();

        fs::create_dir_all(dir.path().join("submodule")).unwrap();
        create_file(dir.path().join("submodule").as_path(), "build.gradle");
        fs::write(
            dir.path().join("submodule/build.gradle"),
            "kotlinOptions {\n    languageVersion = \"2.1\"\n}\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("submodule/src/main/kotlin")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.modules.len(), 2);
        assert_eq!(
            model.modules[0].kotlin_version,
            Some(KotlinVersion::new(2, 0))
        );
        assert_eq!(
            model.modules[1].kotlin_version,
            Some(KotlinVersion::new(2, 1))
        );
    }

    #[test]
    fn convention_module_from_conventions_detects_kotlin_version() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("build.gradle.kts"),
            "languageVersion = \"2.1\"\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("src/main/kotlin")).unwrap();

        let module = ConventionModule::from_conventions(dir.path());
        assert_eq!(module.kotlin_version, Some(KotlinVersion::new(2, 1)));
    }

    #[test]
    fn detect_maven_java_version_release() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("pom.xml"),
            "<project><properties><maven.compiler.release>17</maven.compiler.release></properties></project>",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.modules[0].java_version, Some(JavaVersion(17)));
    }

    #[test]
    fn detect_maven_java_version_source_target_old_style() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("pom.xml"),
            "<project><properties><maven.compiler.source>1.8</maven.compiler.source><maven.compiler.target>1.8</maven.compiler.target></properties></project>",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.modules[0].java_version, Some(JavaVersion(8)));
    }

    #[test]
    fn detect_maven_kotlin_version() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("pom.xml"),
            "<project><properties><kotlin.compiler.languageVersion>2.1</kotlin.compiler.languageVersion></properties></project>",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("src/main/kotlin")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(
            model.modules[0].kotlin_version,
            Some(KotlinVersion::new(2, 1))
        );
    }

    #[test]
    fn detect_maven_java_and_kotlin_version_from_same_file() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("pom.xml"),
            "<project><properties><maven.compiler.release>21</maven.compiler.release><kotlin.compiler.languageVersion>2.0</kotlin.compiler.languageVersion></properties></project>",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("src/main/kotlin")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.modules[0].java_version, Some(JavaVersion(21)));
        assert_eq!(
            model.modules[0].kotlin_version,
            Some(KotlinVersion::new(2, 0))
        );
    }

    #[test]
    fn detect_maven_no_version_declared() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("pom.xml"), "<project></project>").unwrap();
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.modules[0].java_version, None);
        assert_eq!(model.modules[0].kotlin_version, None);
    }

    /// The Maven property tag names contain literal `.` characters
    /// (`maven.compiler.release`); the pattern built from them must escape
    /// those dots, not treat them as the regex any-character wildcard.
    #[test]
    fn detect_maven_java_version_does_not_treat_dots_in_tag_name_as_wildcards() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("pom.xml"),
            "<project><properties><mavenXcompilerXrelease>17</mavenXcompilerXrelease></properties></project>",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.modules[0].java_version, None);
    }

    #[test]
    fn detect_maven_multi_module_version_per_module() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("pom.xml"), "<project></project>").unwrap();
        fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

        fs::create_dir_all(dir.path().join("module1")).unwrap();
        fs::write(
            dir.path().join("module1/pom.xml"),
            "<project><properties><maven.compiler.release>11</maven.compiler.release></properties></project>",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("module1/src/main/java")).unwrap();

        let model = detect_project(dir.path()).unwrap();
        assert_eq!(model.modules.len(), 2);
        assert_eq!(model.modules[0].java_version, None);
        assert_eq!(model.modules[1].java_version, Some(JavaVersion(11)));
    }

    #[test]
    fn a_directory_lies_in_the_workspace_its_markers_name() {
        for (markers, from, root) in [
            (&["pom.xml", "core/pom.xml"][..], "core/src", Some("")),
            (&["settings.gradle", "a/b/build.gradle"], "a/b", Some("")),
            (&["tools/pom.xml"], "tools", Some("tools")),
            (&[".vlie/project.json", "app/build.gradle"], "app", Some("")),
            (&[".vlie.toml"], "src", Some("")),
            (&[".vlie.toml", "app/pom.xml"], "app", Some("app")),
            (&["notes.txt"], "src", None),
        ] {
            let dir = tempfile::tempdir().expect("tempdir");
            for marker in markers {
                let path = dir.path().join(marker);
                std::fs::create_dir_all(path.parent().expect("a parent")).expect("directories");
                std::fs::write(path, "").expect("a marker");
            }
            let from = dir.path().join(from);
            std::fs::create_dir_all(&from).expect("the directory");
            // The temporary directory's own ancestors hold no marker.
            assert_eq!(
                enclosing_workspace(&from),
                root.map(|root| dir.path().join(root)),
                "{markers:?}"
            );
        }
    }

    #[test]
    fn directory_named_like_descriptor_is_ignored_and_dotted_java_versions_parse_major() {
        let dir = TempDir::new().unwrap();
        // A directory named `pom.xml` must not trigger Maven detection.
        fs::create_dir_all(dir.path().join("pom.xml")).unwrap();
        assert!(detect_project(dir.path()).is_none());
        assert!(enclosing_workspace(dir.path()).is_none());

        // Dotted non-1.x versions like "17.0" and "21.0" must parse as 17 and 21,
        // while "1.8" still parses as 8.
        let g = TempDir::new().unwrap();
        fs::write(
            g.path().join("build.gradle"),
            "sourceCompatibility = \"21.0\"\n",
        )
        .unwrap();
        let gm = detect_project(g.path()).unwrap();
        assert_eq!(gm.modules[0].java_version, Some(JavaVersion(21)));

        let m = TempDir::new().unwrap();
        // Non-UTF-8 byte in comment + dotted "17.0" release.
        let mut pom_bytes = b"<project><!-- \xff --><properties><maven.compiler.release>17.0</maven.compiler.release></properties></project>".to_vec();
        pom_bytes.push(b'\n');
        fs::write(m.path().join("pom.xml"), pom_bytes).unwrap();
        let mm = detect_project(m.path()).unwrap();
        assert_eq!(mm.modules[0].java_version, Some(JavaVersion(17)));
    }
}
