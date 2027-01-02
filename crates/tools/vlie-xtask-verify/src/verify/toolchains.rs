// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolves verification toolchain variables that the caller did not supply.

use std::path::PathBuf;

use vlie_xtask_core::filesystem::ReadFileSystem;

/// Which variables are already set by the caller of `verify`.
pub struct Existing {
    /// Whether `JAVA_HOME` is present in the environment.
    pub java_home: bool,
    /// Whether `KOTLIN_STDLIB` is present in the environment.
    pub kotlin_stdlib: bool,
}

/// Toolchain environment overrides discovered from the repository's pins.
pub struct Toolchains {
    /// Java home to set, if it was absent in the caller's environment.
    pub java_home: Option<String>,
    /// Kotlin standard library to set, if it was absent in the caller's environment.
    pub kotlin_stdlib: Option<String>,
}

impl Toolchains {
    /// Locates a pinned installation only when its corresponding variable is
    /// absent, and accepts only paths that contain the requested component.
    pub fn discover(
        fs: &impl ReadFileSystem,
        existing: &Existing,
        mut locate: impl FnMut(&str) -> Option<String>,
    ) -> Self {
        let java_home = if existing.java_home {
            None
        } else {
            locate("java").filter(|home| fs.is_dir(&PathBuf::from(home)))
        };
        let kotlin_stdlib = if existing.kotlin_stdlib {
            None
        } else {
            locate("kotlin").and_then(|home| {
                let base = PathBuf::from(home);
                ["kotlinc/lib/kotlin-stdlib.jar", "lib/kotlin-stdlib.jar"]
                    .into_iter()
                    .map(|relative| base.join(relative))
                    .find(|candidate| fs.file_len(candidate).is_some())
                    .map(|candidate| candidate.to_string_lossy().into_owned())
            })
        };
        Self {
            java_home,
            kotlin_stdlib,
        }
    }
}
