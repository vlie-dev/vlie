// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What names the model a sync of a checkout would build, without running a
//! build tool.

use std::collections::BTreeMap;
use std::path::Path;

use vlie_core::KotlinVersion;

use super::config::ProjectConfig;
use super::hashes::collect_build_file_hashes;
use super::jdk;
use super::options::{BuildTool, SyncError, SyncOptions};

/// The blake3 digest of [`Inputs`]. Sibling worktrees that agree on all of
/// them share one fingerprint.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct BuildFingerprint(blake3::Hash);

impl BuildFingerprint {
    /// The lowercase hexadecimal form, used as a file name.
    pub fn to_hex(self) -> String {
        self.0.to_hex().to_string()
    }
}

/// Everything a checkout states about the model its sync builds.
///
/// The build files are those a walk of the root finds, so a checkout with no
/// model reads the same inputs as one that has synced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inputs {
    /// The Vlie version.
    version: &'static str,
    /// The tool the sync runs.
    tool: BuildTool,
    /// The identity of the JDK the build runs on, `None` when there is none.
    jdk: Option<(Option<u32>, Option<u64>)>,
    /// `[project].kotlin_version`, else what convention detection reads from
    /// the build files.
    kotlin: Vec<KotlinVersion>,
    /// The digest of the bytes of `.vlie.toml`.
    settings: Option<blake3::Hash>,
    sync_settings: Option<String>,
    /// The digest of each build file, by path.
    build_files: BTreeMap<String, String>,
}

impl Inputs {
    /// The inputs of the build at `root` as `tool` would sync it.
    ///
    /// # Errors
    ///
    /// When the sync is canceled or JDK discovery doesn't end.
    pub fn gather(
        root: &Path,
        tool: BuildTool,
        options: &SyncOptions,
    ) -> Result<Self, SyncError> {
        let jdk = jdk::find(root, tool, options)?.ok();
        let mut inputs = Self::read(root, tool, jdk.as_deref());
        inputs.sync_settings = options.settings_digest();
        Ok(inputs)
    }

    /// The inputs of the build at `root` as `tool` would sync it on the JDK
    /// at `jdk_home`.
    fn read(root: &Path, tool: BuildTool, jdk_home: Option<&Path>) -> Self {
        let config = vlie_project_model::load_from(root).unwrap_or_default();
        let kotlin = match config.project.kotlin_version {
            Some(version) => vec![version],
            None => vlie_project_model::detect_project(root)
                .into_iter()
                .flat_map(|model| model.modules)
                .filter_map(|module| module.kotlin_version)
                .collect(),
        };
        Self {
            version: env!("CARGO_PKG_VERSION"),
            tool,
            jdk: jdk_home.map(vlie_project_model::jdk_identity),
            kotlin,
            settings: vlie_project_model::find_config_file(root)
                .and_then(|path| vlie_project_model::regular_file::read(&path).ok())
                .map(|bytes| blake3::hash(&bytes)),
            sync_settings: None,
            build_files: collect_build_file_hashes(root, None),
        }
    }

    pub fn fingerprint(&self) -> BuildFingerprint {
        let mut hasher = blake3::Hasher::new();
        // Each field is prefixed with its length, so no two lists of fields
        // hash the same bytes.
        let mut field = |value: &str| {
            hasher.update(&(value.len() as u64).to_le_bytes());
            hasher.update(value.as_bytes());
        };
        field(self.version);
        field(&self.tool.to_string());
        field(&format!("{:?}", self.jdk));
        field(&format!("{:?}", self.kotlin));
        field(&format!("{:?}", self.settings));
        field(&format!("{:?}", self.sync_settings));
        for (path, digest) in &self.build_files {
            field(path);
            field(digest);
        }
        BuildFingerprint(hasher.finalize())
    }

    /// Whether `config`, a model published after these inputs were read, is
    /// a model of them: the checkout at `root` still states them, and the
    /// build read each build file as they name it.
    pub fn held_by(
        &self,
        root: &Path,
        options: &SyncOptions,
        config: &ProjectConfig,
    ) -> bool {
        let read = config.build_files.as_ref().is_some_and(|read| {
            self.build_files
                .iter()
                .all(|(path, digest)| read.get(path) == Some(digest))
        });
        read && Self::gather(root, self.tool, options).is_ok_and(|now| now == *self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, rel: &str, content: &str) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().expect("a file path has a directory"))
            .expect("the directory is created");
        std::fs::write(path, content).expect("the file is written");
    }

    /// REQ-6223: the tool, the JDK, the Kotlin version from either source,
    /// `.vlie.toml`, the build files and the Vlie version each change the
    /// fingerprint.
    #[test]
    fn each_input_of_a_build_changes_its_fingerprint() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let (root, jdk17, jdk21) = (
            dir.path().join("root"),
            dir.path().join("jdk17"),
            dir.path().join("jdk21"),
        );
        write(&root, "build.gradle.kts", "plugins { java }\n");
        write(&jdk17, "release", "JAVA_VERSION=\"17\"\n");
        write(&jdk21, "release", "JAVA_VERSION=\"21\"\n");
        let read = |tool, jdk: &Path| Inputs::read(&root, tool, Some(jdk));
        let base = read(BuildTool::Gradle, &jdk17);
        assert_eq!(base, read(BuildTool::Gradle, &jdk17));

        let mut seen = vec![base.fingerprint()];
        let mut differs = |inputs: Inputs| {
            let fingerprint = inputs.fingerprint();
            assert!(!seen.contains(&fingerprint), "{inputs:?}");
            seen.push(fingerprint);
        };
        differs(read(BuildTool::Maven, &jdk17));
        differs(read(BuildTool::Gradle, &jdk21));
        differs(Inputs::read(&root, BuildTool::Gradle, None));
        differs(Inputs {
            version: "0.0.0-other",
            ..base.clone()
        });

        write(&root, "src/main/kotlin/A.kt", "class A\n");
        write(
            &root,
            "build.gradle.kts",
            "kotlinOptions { languageVersion = \"2.1\" }\n",
        );
        let convention = read(BuildTool::Gradle, &jdk17);
        assert_ne!(convention.kotlin, base.kotlin);
        differs(Inputs {
            build_files: base.build_files.clone(),
            ..convention
        });

        write(&root, "build.gradle.kts", "plugins { java }\n");
        write(&root, ".vlie.toml", "[project]\nkotlin_version = \"2.0\"\n");
        let configured = read(BuildTool::Gradle, &jdk17);
        assert_ne!(configured.kotlin, base.kotlin);
        differs(Inputs {
            settings: base.settings,
            ..configured.clone()
        });
        differs(Inputs {
            kotlin: base.kotlin,
            ..configured
        });

        std::fs::remove_file(root.join(".vlie.toml")).expect("the file is removed");
        write(&root, "build.gradle.kts", "plugins { java }\n// changed\n");
        differs(read(BuildTool::Gradle, &jdk17));
    }
}
