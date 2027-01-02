// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which files are build inputs for their name and place, and which
//! directories a walk for them enters. The hashes, the watchers and the
//! worktree delta all read this table, so they agree on what a build input
//! is (REQ-0678, REQ-1132).

use std::ffi::OsStr;
use std::path::{Component, Path};

/// The files a build tool reads for their name, and for the directories
/// right above them where the pattern names some. A `*` at one end of a file
/// name stands for any text.
///
/// Only the files of `.mvn` that a tool reads are here, because extensions
/// write there in every build, as `.mvn/timing.properties` shows, and an
/// input that each build changes would leave no model to publish.
pub const BUILD_INPUT_PATTERNS: &[&str] = &[
    // Gradle, whose settings can give a project's script any `.gradle` name.
    "*.gradle",
    "*.gradle.kts",
    "settings.gradle.*",
    "gradle.properties",
    "gradle.lockfile",
    "buildscript-gradle.lockfile",
    "settings-gradle.lockfile",
    "gradle/dependency-locks/*.lockfile",
    "gradle/*.versions.toml",
    "gradle/gradle-daemon-jvm.properties",
    "gradle/verification-metadata.xml",
    "gradle/wrapper/gradle-wrapper.properties",
    // Maven.
    "pom.xml",
    ".mvn/extensions.xml",
    ".mvn/jvm.config",
    ".mvn/maven-system.properties",
    ".mvn/maven-user.properties",
    ".mvn/maven.config",
    ".mvn/settings.xml",
    ".mvn/wrapper/maven-wrapper.properties",
    // Bazel.
    "MODULE.bazel",
    "*.MODULE.bazel",
    "MODULE.bazel.lock",
    "WORKSPACE",
    "WORKSPACE.bazel",
    "BUILD",
    "BUILD.bazel",
    "*.bzl",
    ".bazelrc",
    "*.bazelrc",
    ".bazelversion",
    ".bazelignore",
    "maven_install.json",
];

/// The directories that hold no build input whatever is above them: what the
/// version control, the build tools and the editors keep, and packages of
/// other tools.
const NEVER_ENTERED: [&str; 11] = [
    ".git",
    ".gradle",
    ".vlie",
    ".idea",
    ".kotlin",
    "node_modules",
    "bower_components",
    "bazel-bin",
    "bazel-out",
    "bazel-testlogs",
    "bazel-genfiles",
];

/// Where in a build a directory lies, which decides the files in it that are
/// inputs and the directories below it that hold some. The later variants
/// take in every input the earlier ones do.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    /// A directory of the build itself, where the inputs are the files
    /// [`BUILD_INPUT_PATTERNS`] names.
    Build {
        /// Whether it is a Bazel workspace, where a package can have any
        /// directory name, such as `src` or `build`.
        bazel: bool,
    },
    /// A directory of a `buildSrc` above its sources, where every file but
    /// the outputs is an input.
    BuildSrc,
    /// The sources of a build's own plugins, where every file is an input:
    /// `build` or `target` in there is a package.
    PluginSources,
}

impl Place {
    /// The place of the directory `dir` right below this one, `None` where
    /// it holds no input.
    fn enter(self, dir: &OsStr) -> Option<Self> {
        if NEVER_ENTERED.iter().any(|never| dir == *never) {
            return None;
        }
        let is_output = dir == "target" || dir == "out" || dir == "build";
        match self {
            Self::PluginSources => Some(self),
            Self::BuildSrc if is_output => None,
            Self::BuildSrc if dir == "src" => Some(Self::PluginSources),
            Self::BuildSrc => Some(self),
            Self::Build { .. } if dir == "buildSrc" => Some(Self::BuildSrc),
            // `src` holds test fixtures, whose builds are not the workspace's.
            // A module the model places under it is inspected on its own.
            Self::Build { bazel: false } if is_output || dir == "src" => None,
            Self::Build { .. } => Some(self),
        }
    }

    /// The place of the directory `relative` below this one, `None` where
    /// a directory on the way holds no input.
    pub fn within(self, relative: &Path) -> Option<Self> {
        relative
            .components()
            .filter_map(|component| match component {
                Component::Normal(dir) => Some(dir),
                _ => None,
            })
            .try_fold(self, Self::enter)
    }

    /// Whether the build walk enters this directory. A build tree's root
    /// is admitted by its caller; nested repositories in the build are not.
    pub fn enters_directory(self, directory: &Path, relative: &Path) -> bool {
        self.enters_directory_with(
            directory,
            relative,
            vlie_project_model::trust::has_vcs_root_marker,
        )
    }

    /// Whether the build walk enters `directory`, using `has_vcs_marker` to
    /// detect nested VCS repository roots.
    pub fn enters_directory_with(
        self,
        directory: &Path,
        relative: &Path,
        has_vcs_marker: impl Fn(&Path) -> bool,
    ) -> bool {
        match self.within(relative) {
            Some(Self::Build { .. }) => !has_vcs_marker(directory),
            Some(Self::BuildSrc | Self::PluginSources) => true,
            None => false,
        }
    }

    /// Whether the walk of `tree` can reach a file at `path`. This probes
    /// the same directory boundaries as discovery, without walking siblings.
    pub fn reaches_file(self, tree: &Path, path: &Path) -> bool {
        self.reaches_file_with(tree, path, vlie_project_model::trust::has_vcs_root_marker)
    }

    /// Whether the walk of `tree` can reach `path`, evaluating nested VCS
    /// boundaries through `has_vcs_marker`.
    pub fn reaches_file_with(
        self,
        tree: &Path,
        path: &Path,
        has_vcs_marker: impl Fn(&Path) -> bool,
    ) -> bool {
        let Ok(relative) = path.strip_prefix(tree) else {
            return false;
        };
        !relative.as_os_str().is_empty()
            && self.holds_input(relative)
            && relative.parent().is_some_and(|parent| {
                parent
                    .ancestors()
                    .take_while(|dir| !dir.as_os_str().is_empty())
                    .all(|dir| self.enters_directory_with(&tree.join(dir), dir, &has_vcs_marker))
            })
    }

    /// Whether a file at `relative` below this directory is an input.
    pub fn holds_input(self, relative: &Path) -> bool {
        let dirs = relative.parent().unwrap_or(Path::new(""));
        match self.within(dirs) {
            Some(Self::Build { .. }) => is_named_input(relative),
            Some(Self::BuildSrc | Self::PluginSources) => true,
            None => false,
        }
    }
}

/// The names a build file that can appear in a module's directory has by its
/// tool's convention, in a Bazel workspace or in a Gradle or Maven build. The
/// other names of [`BUILD_INPUT_PATTERNS`] belong to the root of a build, or
/// are free, so a settings script has to give them first.
pub fn module_files(bazel: bool) -> &'static [&'static str] {
    if bazel {
        return &["BUILD", "BUILD.bazel"];
    }
    // A directory with a settings script or a POM can hold a nested build.
    &[
        "build.gradle",
        "build.gradle.kts",
        "settings.gradle",
        "settings.gradle.kts",
        "gradle.properties",
        "gradle.lockfile",
        "buildscript-gradle.lockfile",
        "pom.xml",
    ]
}

/// Whether [`BUILD_INPUT_PATTERNS`] names the file at `path`.
pub fn is_named_input(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(OsStr::to_str) else {
        return false;
    };
    BUILD_INPUT_PATTERNS.iter().any(|&pattern| {
        let (dirs, file) = pattern.rsplit_once('/').unwrap_or(("", pattern));
        let named = if let Some(end) = file.strip_prefix('*') {
            // `*.gradle` isn't Gradle's own `.gradle` directory.
            name.len() > end.len() && name.ends_with(end)
        } else if let Some(start) = file.strip_suffix('*') {
            name.len() > start.len() && name.starts_with(start)
        } else {
            name == file
        };
        named && (dirs.is_empty() || path.parent().is_some_and(|dir| dir.ends_with(dirs)))
    })
}

/// Whether the file at `relative`, a path inside a workspace, can be an input
/// whose digest a sync records, for its place and name: a file a build tool
/// reads by its name, such as a build script, a POM, a lockfile or a version
/// catalog, the workspace's `.vlie.toml`, or any file of a `buildSrc` outside
/// its output directories. The path alone doesn't say whether the file
/// belongs to a test fixture, so one under `src` counts too.
/// [`referenced_build_inputs`](super::referenced_build_inputs) finds the
/// inputs that other build files name.
pub fn is_build_input(relative: &Path) -> bool {
    if relative == Path::new(vlie_project_model::config::CONFIG_FILE_NAME)
        || is_named_input(relative)
    {
        return true;
    }
    let Some(dirs) = relative.parent() else {
        return false;
    };
    let mut dirs = dirs.components().map(Component::as_os_str);
    dirs.by_ref().any(|dir| dir == "buildSrc")
        && dirs.try_fold(Place::BuildSrc, Place::enter).is_some()
}

pub(super) fn is_settings_gradle(name: &str) -> bool {
    name == "settings.gradle" || name.starts_with("settings.gradle.")
}

/// Whether a file name denotes a Gradle build script.
pub fn is_gradle_script(name: &str) -> bool {
    (name.len() > ".gradle".len() && name.ends_with(".gradle"))
        || (name.len() > ".gradle.kts".len() && name.ends_with(".gradle.kts"))
}
