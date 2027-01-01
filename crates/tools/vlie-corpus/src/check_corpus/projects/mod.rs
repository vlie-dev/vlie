// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The real-world project snapshots `check-corpus` runs `vlie check` against.
//! Each is downloaded on demand from GitHub at a recorded commit into
//! `tests/.cache/check-corpus/<name>/` (gitignored).
//!
//! The corpus holds three disjoint language categories (299 total, counting
//! compiler and platform trees, REQ-7078):
//!
//! - [`Language::Java`](crate::projects::Language::Java): 94 pure-Java
//!   Maven or Gradle libraries and frameworks holding no `.kt` sources,
//!   plus the 5 OpenJDK LTS trees (`openjdk-8` through `openjdk-25`).
//! - [`Language::Kotlin`](crate::projects::Language::Kotlin): 100
//!   pure-Kotlin Maven or Gradle libraries, frameworks, Compose, and
//!   Android Kotlin projects holding no `.java` sources.
//! - [`Language::Mixed`](crate::projects::Language::Mixed): 100 Maven or
//!   Gradle projects holding both `.java` and `.kt` sources, including
//!   the Kotlin repository, Compose Multiplatform core, and Gradle.
//!
//! Every list is ordered smallest first by source bytes, followed by compiler
//! and platform trees, so one-by-one runs answer fastest first.

mod java;
mod kotlin;
mod mixed;

/// The language category a corpus project belongs to (REQ-7044, REQ-7078).
#[derive(
    Copy, Clone, Debug, PartialEq, Eq, Hash, clap::ValueEnum, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    /// Pure-Java repositories holding no `.kt` sources (plus OpenJDK LTS trees).
    Java,
    /// Pure-Kotlin repositories holding no `.java` sources.
    Kotlin,
    /// Repositories holding both `.java` and `.kt` sources.
    Mixed,
}

/// A corpus project: a GitHub repo and the commit it is fetched at.
pub struct Project {
    /// Stable identifier — used for the cache subdirectory and baseline
    /// filename, so renaming this renames both.
    pub name: &'static str,
    /// GitHub `owner/repo`.
    pub repo: &'static str,
    /// The upstream branch or release tag the pinned commit was taken from.
    pub branch: &'static str,
    /// The commit the snapshot is fetched at (REQ-9711). A branch moves, so a
    /// baseline taken on one download couldn't be compared with the next.
    pub commit: &'static str,
    /// Which language corpus this project belongs to.
    pub language: Language,
    /// Where the project's model comes from.
    pub model: Model,
    /// Build properties required by this pin, with their upstream reasons.
    pub build_properties: &'static [BuildProperty],
}

impl Project {
    /// A Maven or Gradle project checked out whole and modeled by `vlie sync`.
    pub const fn sync(
        name: &'static str,
        repo: &'static str,
        branch: &'static str,
        commit: &'static str,
        language: Language,
    ) -> Self {
        Self {
            name,
            repo,
            branch,
            commit,
            language,
            model: Model::Sync,
            build_properties: &[],
        }
    }

    /// Set the build properties a pinned project requires.
    pub const fn with_build_properties(mut self, properties: &'static [BuildProperty]) -> Self {
        self.build_properties = properties;
        self
    }

    /// A Maven or Gradle project modeled by `vlie sync` whose checkout omits
    /// gitignore-style path patterns (such as intentionally broken compiler
    /// `testData/` directories).
    pub(super) const fn sync_excluding(
        name: &'static str,
        repo: &'static str,
        branch: &'static str,
        commit: &'static str,
        language: Language,
        excludes: &'static [&'static str],
    ) -> Self {
        Self {
            name,
            repo,
            branch,
            commit,
            language,
            model: Model::SyncExcluding(excludes),
            build_properties: &[],
        }
    }

    /// An OpenJDK source tree modeled directly from its layout and JDK.
    pub(super) const fn openjdk(
        name: &'static str,
        repo: &'static str,
        branch: &'static str,
        commit: &'static str,
        feature: u8,
    ) -> Self {
        Self {
            name,
            repo,
            branch,
            commit,
            language: Language::Java,
            model: Model::OpenJdk { feature },
            build_properties: &[],
        }
    }
}

/// A named build-tool property required to sync an upstream pin.
#[derive(Debug)]
pub struct BuildProperty {
    /// The build tool whose user or project property receives the value.
    pub tool: vlie_sync_dispatch::BuildPropertyTool,
    /// The property name, without a command-line prefix.
    pub name: &'static str,
    /// The property value as accepted by the upstream build.
    pub value: &'static str,
    /// Why the pinned build needs this value.
    pub reason: &'static str,
}

/// Where a corpus project's `.vlie/project.json` comes from.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Model {
    /// `vlie sync` asks the project's own Maven or Gradle build (ADR-0532).
    Sync,
    /// Like [`Model::Sync`], with a sparse checkout that omits the listed
    /// gitignore-style patterns (such as `**/testData/` in the Kotlin repository).
    SyncExcluding(&'static [&'static str]),
    /// The harness writes the model of an OpenJDK source tree, which builds
    /// with neither, compiled on a JDK of the tree's own feature version
    /// (ADR-0860).
    OpenJdk {
        /// The tree's Java feature version, such as `25` for `jdk25u`.
        feature: u8,
    },
}

/// Iterates every corpus project in declaration order: Java, Kotlin, Mixed.
pub fn all() -> impl Iterator<Item = &'static Project> {
    java::JAVA_PROJECTS
        .iter()
        .chain(kotlin::KOTLIN_PROJECTS)
        .chain(mixed::MIXED_PROJECTS)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Expected active Java projects, with the catalog's documented exclusion.
    const JAVA_PROJECTS: usize = 99;
    /// Expected projects in each of the other language categories (REQ-7078).
    const PROJECTS_PER_CATEGORY: usize = 100;

    /// REQ-9711: every project names a full commit, never a branch.
    #[test]
    fn every_project_is_pinned_to_a_full_commit() {
        for project in all() {
            assert_eq!(
                project.commit.len(),
                40,
                "{} must name a full 40-hex commit",
                project.name
            );
            assert!(
                project.commit.chars().all(|c| c.is_ascii_hexdigit()),
                "{} names {:?}, not a commit",
                project.name,
                project.commit
            );
        }
    }

    /// REQ-7078: each language category holds its documented active project count.
    #[test]
    fn each_language_category_holds_its_documented_project_count() {
        let java = all().filter(|p| p.language == Language::Java).count();
        let kotlin = all().filter(|p| p.language == Language::Kotlin).count();
        let mixed = all().filter(|p| p.language == Language::Mixed).count();
        assert_eq!(java, JAVA_PROJECTS);
        assert_eq!(kotlin, PROJECTS_PER_CATEGORY);
        assert_eq!(mixed, PROJECTS_PER_CATEGORY);
        assert_eq!(all().count(), JAVA_PROJECTS + 2 * PROJECTS_PER_CATEGORY);
    }

    /// REQ-7075: each long-term support release from Java 8 on is a project of
    /// its own, modeled at its own feature version.
    #[test]
    fn every_long_term_support_jdk_is_a_project() {
        let trees: Vec<(&str, u8)> = all()
            .filter_map(|p| match p.model {
                Model::OpenJdk { feature } => Some((p.name, feature)),
                _ => None,
            })
            .collect();
        assert_eq!(
            trees,
            [
                ("openjdk-8", 8),
                ("openjdk-11", 11),
                ("openjdk-17", 17),
                ("openjdk-21", 21),
                ("openjdk-25", 25),
            ]
        );
    }

    /// REQ-3751: every declared build property needs a name and a reason.
    #[test]
    fn build_properties_have_names_and_reasons() {
        for project in all() {
            for property in project.build_properties {
                assert!(
                    !property.name.trim().is_empty(),
                    "{} has a build property without a name",
                    project.name
                );
                assert!(
                    !property.reason.trim().is_empty(),
                    "{} build property {} needs a reason",
                    project.name,
                    property.name
                );
            }
        }
    }

    #[test]
    fn project_names_and_repos_are_unique() {
        let total = all().count();
        let mut names: Vec<&str> = all().map(|p| p.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), total, "duplicate project name");

        let mut repos: Vec<String> = all().map(|p| p.repo.to_ascii_lowercase()).collect();
        repos.sort_unstable();
        repos.dedup();
        assert_eq!(repos.len(), total, "duplicate GitHub repository");
    }
}
