// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What names the model a sync of a checkout would build, without running a
//! build tool.

use std::path::Path;

use super::hashes::collect_build_file_hashes;
use super::jdk;
use super::options::{BuildTool, SyncOptions};
use vlie_common::KotlinVersion;

/// The blake3 digest of everything a checkout states about the model its sync
/// builds: the digests of its build files, `.vlie.toml`, the Vlie version,
/// the JDK the build runs on, the Kotlin version and the build tool. Sibling
/// worktrees that agree on all of it share one fingerprint.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct BuildFingerprint(blake3::Hash);

impl BuildFingerprint {
    /// The fingerprint of the build at `root` as `tool` would sync it, or
    /// `None` when the sync is canceled or JDK discovery doesn't end.
    ///
    /// The build files are those a walk of `root` finds, so a checkout with
    /// no model computes the same fingerprint as one that has synced.
    pub(super) fn compute(root: &Path, tool: BuildTool, options: &SyncOptions) -> Option<Self> {
        let jdk = jdk::find(root, tool, options)
            .ok()?
            .ok()
            .map(|home| crate::jdk_identity(&home));
        let config = crate::load_from(root).unwrap_or_default();
        let kotlin: Vec<KotlinVersion> = match config.project.kotlin_version {
            Some(version) => vec![version],
            None => crate::detect_project(root)
                .into_iter()
                .flat_map(|model| model.modules)
                .filter_map(|module| module.kotlin_version)
                .collect(),
        };
        let settings = crate::find_config_file(root).and_then(|path| std::fs::read(path).ok());

        let mut hasher = blake3::Hasher::new();
        // Each field is prefixed with its length, so no two lists of fields
        // hash the same bytes.
        let mut field = |value: &str| {
            hasher.update(&(value.len() as u64).to_le_bytes());
            hasher.update(value.as_bytes());
        };
        field(env!("CARGO_PKG_VERSION"));
        field(&tool.to_string());
        field(&format!("{jdk:?}"));
        field(&format!("{kotlin:?}"));
        field(&format!("{:?}", settings.map(|bytes| blake3::hash(&bytes))));
        for (path, digest) in collect_build_file_hashes(root, None) {
            field(&path);
            field(&digest);
        }
        Some(Self(hasher.finalize()))
    }

    /// The lowercase hexadecimal form, used as a file name.
    pub(super) fn to_hex(self) -> String {
        self.0.to_hex().to_string()
    }
}
