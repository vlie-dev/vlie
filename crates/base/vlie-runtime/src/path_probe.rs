// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Operating-system adapter for [`vlie_compiler_options::PathProbe`].

use std::path::{Path, PathBuf};

use vlie_compiler_options::PathProbe;

/// Real filesystem adapter for [`PathProbe`].
#[derive(Copy, Clone, Debug, Default)]
pub struct OsPathProbe;

impl PathProbe for OsPathProbe {
    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn canonicalize(&self, path: &Path) -> std::io::Result<PathBuf> {
        std::fs::canonicalize(path)
    }
}
