// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What names the model a sync of a checkout would build, without running a
//! build tool.

use std::collections::BTreeMap;
use std::path::Path;

use vlie_core::KotlinVersion;

use super::config::ProjectConfig;
use super::jdk;
use super::options::{BuildTool, SyncError, SyncOptions};
use vlie_project_model::discovery::{DiskPathIdentitySource, PathIdentitySource};
use vlie_sync_inputs::hashes::{
    BuildDiscoverySource, DiskBuildDiscoverySource, build_files_and_inputs_from, digests,
};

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
    pub version: &'static str,
    /// The tool the sync runs.
    pub tool: BuildTool,
    /// The identity of the JDK the build runs on, `None` when there is none.
    pub jdk: Option<(Option<u32>, Option<u64>)>,
    /// `[project].kotlin_version`, else what convention detection reads from
    /// the build files.
    pub kotlin: Vec<KotlinVersion>,
    /// The digest of the bytes of `.vlie.toml`.
    pub settings: Option<blake3::Hash>,
    /// Digest of the effective sync settings, when known.
    pub sync_settings: Option<String>,
    /// The digest of each build file, by path.
    pub build_files: BTreeMap<String, String>,
}

impl Inputs {
    /// The inputs of the build at `root` as `tool` would sync it.
    ///
    /// # Errors
    ///
    /// When the sync is canceled or JDK discovery doesn't end.
    pub fn gather(root: &Path, tool: BuildTool, options: &SyncOptions) -> Result<Self, SyncError> {
        let jdk = jdk::find(root, tool, options)?.ok();
        let mut inputs = Self::read(root, tool, jdk.as_deref());
        inputs.sync_settings = options.settings_digest();
        Ok(inputs)
    }

    /// The inputs of the build at `root` as `tool` would sync it on the JDK
    /// at `jdk_home`.
    pub fn read(root: &Path, tool: BuildTool, jdk_home: Option<&Path>) -> Self {
        Self::read_from(
            &DiskBuildDiscoverySource,
            &DiskPathIdentitySource,
            root,
            tool,
            jdk_home.map(vlie_project_model::jdk_identity),
        )
    }

    /// Read build fingerprint inputs through the supplied observations.
    pub fn read_from(
        source: &dyn BuildDiscoverySource,
        identity: &dyn PathIdentitySource,
        root: &Path,
        tool: BuildTool,
        jdk: Option<(Option<u32>, Option<u64>)>,
    ) -> Self {
        let config = vlie_project_model::config::load_nearest_from(
            source.workspace(),
            identity,
            root,
            source.user_config_path().as_deref(),
        )
        .unwrap_or_default();
        let kotlin = match config.project.kotlin_version {
            Some(version) => vec![version],
            None => vlie_project_model::detector::detect_project_from(source.workspace(), root)
                .into_iter()
                .flat_map(|model| model.modules)
                .filter_map(|module| module.kotlin_version)
                .collect(),
        };
        Self {
            version: env!("CARGO_PKG_VERSION"),
            tool,
            jdk,
            kotlin,
            settings: vlie_project_model::config::find_config_file_from(
                source.workspace(),
                root,
                source.user_config_path(),
            )
            .and_then(|path| source.read_bytes(&path))
            .map(|bytes| blake3::hash(&bytes)),
            sync_settings: None,
            build_files: digests(&build_files_and_inputs_from(source, root, None).0),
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
    pub fn held_by(&self, root: &Path, options: &SyncOptions, config: &ProjectConfig) -> bool {
        self.held_by_from(config, || Self::gather(root, self.tool, options))
    }

    /// Compare a published model and a fresh observation of its build inputs.
    pub fn held_by_from(
        &self,
        config: &ProjectConfig,
        gather: impl FnOnce() -> Result<Self, SyncError>,
    ) -> bool {
        let read = config.build_files.as_ref().is_some_and(|read| {
            self.build_files
                .iter()
                .all(|(path, digest)| read.get(path) == Some(digest))
        });
        read && gather().is_ok_and(|now| now == *self)
    }
}
