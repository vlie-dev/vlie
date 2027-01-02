// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Read-only launcher lookup observations.

use crate::MemoryWorkspaceSource;
use std::path::{Path, PathBuf};
use vlie_project_model::BuildSystem;
use vlie_sync_core::inspection::LauncherLookup;
use vlie_sync_core::tool::WrapperSource;

pub struct MemoryLauncherLookup<'a> {
    pub workspace: &'a MemoryWorkspaceSource,
    pub system: Option<PathBuf>,
    pub daemon: Option<PathBuf>,
    pub launchable: bool,
}

impl LauncherLookup for MemoryLauncherLookup<'_> {
    fn wrappers(&self) -> &dyn WrapperSource {
        self.workspace
    }
    fn daemon(&self, _root: &Path) -> Option<PathBuf> {
        self.daemon.clone()
    }
    fn system(&self, _system: BuildSystem, _root: &Path) -> Option<PathBuf> {
        self.system.clone()
    }
    fn ready(&self, _path: &Path) -> bool {
        self.launchable
    }
}
