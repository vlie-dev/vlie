// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory Bazel artifact observations with real staging destinations.

use std::io::{self, Cursor};
use std::path::Path;

use vlie_sync_bazel::model::{ArtifactFile, BazelArtifactSource};
use vlie_sync_inputs::hashes::BuildDiscoverySource;

use crate::MemoryWorkspaceSource;

impl BazelArtifactSource for MemoryWorkspaceSource {
    fn exists(&self, path: &Path) -> bool {
        self.canonicalize(path).is_ok()
    }

    fn is_file(&self, path: &Path) -> bool {
        BuildDiscoverySource::is_file(self, path)
    }

    fn open(&self, path: &Path) -> io::Result<Box<dyn ArtifactFile>> {
        Ok(Box::new(Cursor::new(self.read_bytes(path)?.to_vec())))
    }

    fn copy_file(&self, path: &Path, destination: &Path) -> io::Result<()> {
        std::fs::write(destination, self.read_bytes(path)?)
    }
}
