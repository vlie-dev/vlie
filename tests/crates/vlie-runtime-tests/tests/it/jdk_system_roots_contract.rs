// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use vlie_runtime::jdk::*;

/// A 64-bit Windows process has the same directory in `ProgramFiles` and
/// `ProgramW6432`, and a 32-bit one has it in `ProgramFiles` and
/// `ProgramFiles(x86)`. Its vendor directories are searched once.
#[test]
fn each_program_files_directory_is_searched_once() {
    for (values, dirs) in [
        (["64", "64", "32"], &["64", "32"][..]),
        (["32", "64", "32"], &["32", "64"]),
        (["64", "", ""], &["64"]),
        (["a", "b", "c"], &["a", "b", "c"]),
    ] {
        let found = distinct_dirs(values.map(OsString::from));
        assert_eq!(found, dirs.iter().map(PathBuf::from).collect::<Vec<_>>());
        let roots = system_install_roots(&[], &found);
        for dir in dirs {
            for vendor in WINDOWS_VENDOR_DIRS {
                let root = Path::new(dir).join(vendor);
                assert_eq!(roots.iter().filter(|known| **known == root).count(), 1);
            }
        }
        assert_eq!(roots.len(), dirs.len() * WINDOWS_VENDOR_DIRS.len());
    }
}
