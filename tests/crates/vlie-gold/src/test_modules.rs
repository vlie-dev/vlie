// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! When a fixture may mark build modules as test compilations with
//! `test-modules:`: only when the harness and `cargo xtask verdict` both give
//! each of its build modules a compilation of its own.

use vlie_fixtures::{FixtureFile, build_modules};

use crate::header::FixtureHeader;

/// Reports why the fixture's `test-modules:` can't mark its compilations: it
/// names a build module no file is of, the header or a patch archive makes
/// the whole fixture one compilation, or the `// MODULE:` lines don't state
/// the complete build-module graph the verdict compiles by.
pub(crate) fn check(
    header: &FixtureHeader,
    files: &[FixtureFile],
    has_patch_archives: bool,
) -> Result<(), String> {
    if header.test_modules.is_empty() {
        return Ok(());
    }
    for module in &header.test_modules {
        if !files.iter().any(|f| f.module_id.as_deref() == Some(module)) {
            return Err(format!(
                "`test-modules:` names {module:?}, which no file is of"
            ));
        }
    }
    if header.no_module_source_path {
        return Err(
            "`test-modules:` needs a compilation per build module, and `module-source-path: \
             none` compiles the fixture as one"
                .to_string(),
        );
    }
    if has_patch_archives {
        return Err(
            "`test-modules:` needs a compilation per build module, and a `patcharchive/` file \
             compiles the fixture as one"
                .to_string(),
        );
    }
    if build_modules(files).is_none() {
        return Err(
            "`test-modules:` needs the complete build-module graph: a `// MODULE: :id -> :dep` \
             line on every file, naming only the fixture's build modules and with no cycle"
                .to_string(),
        );
    }
    Ok(())
}
