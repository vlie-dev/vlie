// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Model fingerprint observations independent of the local checkout and JDKs.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use vlie_project_model::cache_identity::FingerprintSource;
use vlie_project_model::config::ProjectSection;
use vlie_project_model::repo_group::RepositorySource;

use crate::MemoryWorkspaceSource;

pub struct MemoryFingerprintSource {
    pub workspace: MemoryWorkspaceSource,
    pub jdks: BTreeMap<PathBuf, (Option<u32>, Option<u64>)>,
    pub config: ProjectSection,
}

impl MemoryFingerprintSource {
    pub fn new(workspace: MemoryWorkspaceSource) -> Self {
        Self {
            workspace,
            jdks: BTreeMap::new(),
            config: ProjectSection::default(),
        }
    }
}

impl FingerprintSource for MemoryFingerprintSource {
    fn repository(&self) -> &dyn RepositorySource {
        &self.workspace
    }
    fn jdk_identity(&self, home: &Path) -> (Option<u32>, Option<u64>) {
        self.jdks.get(home).copied().unwrap_or_default()
    }

    fn project_config(&self, _root: &Path) -> ProjectSection {
        self.config.clone()
    }
}
