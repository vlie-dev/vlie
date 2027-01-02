// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gradle launcher discovery and release compatibility.

use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use super::retry;
use vlie_sync_core::options::{SyncError, SyncOptions};
use vlie_sync_core::tool;

/// A Gradle release, as its major and minor version.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct GradleRelease {
    pub major: u32,
    pub minor: u32,
}

impl GradleRelease {
    /// The first release with dependency verification.
    pub(super) const DEPENDENCY_VERIFICATION: Self = Self::new(6, 2);

    /// The first release with a configuration cache.
    pub(super) const CONFIGURATION_CACHE: Self = Self::new(6, 6);

    /// The first release that reads the toolchain installation paths from a
    /// system property.
    pub(super) const TOOLCHAIN_PATHS_AS_SYSTEM_PROPERTY: Self = Self::new(9, 2);

    pub const fn new(major: u32, minor: u32) -> Self {
        Self { major, minor }
    }

    /// The release a distribution's file name names, as in
    /// `gradle-6.0.1-bin.zip` or `gradle-9.1.0-rc-2-all.zip`.
    pub fn from_distribution(name: &str) -> Option<Self> {
        if !name.starts_with("gradle-") {
            return None;
        }
        let name = name.strip_suffix(".zip").unwrap_or(name);
        Self::parse_version(name).map(|(release, _)| release)
    }

    /// Parse the numeric release and patch, with an optional `gradle-`
    /// prefix and hyphenated qualifiers, rejecting malformed components.
    pub fn parse_version(name: &str) -> Option<(Self, u32)> {
        let name = name.strip_prefix("gradle-").unwrap_or(name);
        let version = name.split('-').next()?;
        let mut parts = version.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next().map_or(Some(0), |m| m.parse().ok())?;
        let patch = parts.next().map_or(Some(0), |p| p.parse().ok())?;
        if parts.next().is_some() {
            return None;
        }
        Some((Self::new(major, minor), patch))
    }

    /// The Java versions this release runs on, from the table "Java
    /// Compatibility" in Gradle's compatibility notes: Gradle 9 needs Java
    /// 17, and each Java version from 9 on runs the first release the table
    /// gives it and every later one. A release newer than the table's last
    /// row has no known ceiling.
    pub fn running_java(self) -> RangeInclusive<u32> {
        const FIRST_RUNNING: [(u32, GradleRelease); 19] = [
            (9, GradleRelease::new(4, 3)),
            (10, GradleRelease::new(4, 7)),
            (11, GradleRelease::new(5, 0)),
            (12, GradleRelease::new(5, 4)),
            (13, GradleRelease::new(6, 0)),
            (14, GradleRelease::new(6, 3)),
            (15, GradleRelease::new(6, 7)),
            (16, GradleRelease::new(7, 0)),
            (17, GradleRelease::new(7, 3)),
            (18, GradleRelease::new(7, 5)),
            (19, GradleRelease::new(7, 6)),
            (20, GradleRelease::new(8, 3)),
            (21, GradleRelease::new(8, 5)),
            (22, GradleRelease::new(8, 8)),
            (23, GradleRelease::new(8, 10)),
            (24, GradleRelease::new(8, 14)),
            (25, GradleRelease::new(9, 1)),
            (26, GradleRelease::new(9, 4)),
            (27, GradleRelease::new(9, 8)),
        ];
        let lowest = if self.major >= 9 { 17 } else { 8 };
        let newest_release = FIRST_RUNNING[FIRST_RUNNING.len() - 1].1;
        let highest = if self > newest_release {
            u32::MAX
        } else {
            FIRST_RUNNING
                .iter()
                .filter(|(_, first)| *first <= self)
                .map(|(java, _)| *java)
                .max()
                .unwrap_or(8)
        };
        lowest..=highest
    }
}

/// The Gradle release the wrapper `gradle` downloads, from the
/// `distributionUrl` of the `gradle/wrapper/gradle-wrapper.properties` beside
/// it; `None` for a Gradle on `PATH` or a URL that names no release.
pub(super) fn wrapper_release(gradle: &Path) -> Option<GradleRelease> {
    let properties = gradle
        .parent()?
        .join("gradle/wrapper/gradle-wrapper.properties");
    let url = vlie_sync_core::network::properties(&properties)
        .into_iter()
        .rev()
        .find_map(|(key, value)| (key == "distributionUrl").then_some(value))?;
    GradleRelease::from_distribution(url.rsplit('/').next()?)
}

/// Detect the release of either the wrapper or an installed distribution.
pub(super) fn gradle_release(gradle: &Path) -> Option<GradleRelease> {
    wrapper_release(gradle).or_else(|| retry::installed_release(gradle))
}

/// Find Gradle executable (wrapper or system).
/// The Gradle that runs the build at `root`: the wrapper in `root` or, for a
/// build nested in the project at `project`, in the nearest directory
/// between them, because the outer build runs an included build with its
/// own Gradle, and else the `gradle` on `PATH`. elasticsearch's
/// `build-tools-internal` has no wrapper, and the `PATH` Gradle, newer
/// than the 9.7.1 the repository pins, failed its dependency verification.
pub fn find_gradle(root: &Path, options: &SyncOptions) -> Result<PathBuf, SyncError> {
    let project = vlie_sync_inputs::build_inputs::resolved(&options.project_dir);
    let root = vlie_sync_inputs::build_inputs::resolved(root);
    if let Some(wrapper) = wrapper_in(&root)? {
        return Ok(wrapper);
    }
    if vlie_sync_core::ensure_workspace_trusted(&project, options, "Gradle").is_ok() {
        for dir in root
            .ancestors()
            .skip(1)
            .take_while(|d| d.starts_with(&project))
        {
            if !vlie_project_model::trust::has_nested_vcs_root(dir, &project)
                && let Some(wrapper) = wrapper_in(dir)?
            {
                return Ok(wrapper);
            }
        }
    }
    tool::find_system_tool(
        vlie_project_model::BuildSystem::Gradle,
        options.sync_environment(),
        &root,
    )
    .ok_or(SyncError::NoGradle)
}

/// The Gradle wrapper in `dir`, if it has one, made executable where it
/// isn't (REQ-1139).
fn wrapper_in(dir: &Path) -> Result<Option<PathBuf>, SyncError> {
    if let Some(wrapper) = tool::find_wrapper(dir, vlie_project_model::BuildSystem::Gradle)? {
        tool::ensure_executable(&wrapper)?;
        return Ok(Some(wrapper));
    }
    Ok(None)
}
