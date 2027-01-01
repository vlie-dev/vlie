// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gradle build-system sync backend and bundled init script.

use std::path::Path;

pub mod generation;
pub mod invocation;
pub mod jvm;
pub mod model;
mod model_run;
mod report;
pub mod retry;
pub mod wrapper;

use invocation::bundled_gradle_init_script;

use invocation::invoke_gradle;
use jvm::Jvms;
use model::extract_model;
use wrapper::{find_gradle, wrapper_release};

use vlie_sync_core::Extracted;
use vlie_sync_core::options::{SyncError, SyncOptions};
use vlie_sync_core::refinement::ExtractionScope;

/// The model of the Gradle build at `root` alone, which the caller writes:
/// its [`Extracted::raw_output`] is the `sync-output.json` Gradle wrote it
/// to.
///
/// # Errors
///
/// A [`SyncError`] when Gradle gave no model.
pub fn extract(
    root: &Path,
    options: &SyncOptions,
    scope: ExtractionScope,
) -> Result<Extracted, SyncError> {
    extract_on(
        root,
        options,
        &Jvms::of_host(options.sync_environment()),
        scope,
    )
}

/// [`extract`] with the JVMs it may run Gradle on.
pub fn extract_on(
    root: &Path,
    options: &SyncOptions,
    jvms: &Jvms,
    scope: ExtractionScope,
) -> Result<Extracted, SyncError> {
    let gradle = find_gradle(root, options)?;
    let result = extract_on_binary(root, options, jvms, &gradle, scope);
    let Err(SyncError::GradleFailed(message)) = &result else {
        return result;
    };
    let wrapper_release = wrapper_release(&gradle);
    let uses_wrapper = gradle.file_stem().is_some_and(|stem| stem == "gradlew");
    if uses_wrapper
        && !(wrapper_release.is_some_and(|release| release.major >= 9)
            && retry::is_gradle_9_plugin_incompatibility(message))
    {
        return result;
    }
    let installed = retry::discover_gradle_installations(options.sync_environment());
    if let Some(selected) = retry::newest_gradle_8(&installed)
        && !retry::same_binary(&gradle, &selected.binary)
    {
        options.report_warn(&format!(
            "Retrying with Gradle {}.{}.{}",
            selected.release.major, selected.release.minor, selected.patch
        ));
        return extract_on_binary(root, options, jvms, &selected.binary, scope);
    }
    result
}

/// Extract using a caller-selected Gradle binary and installed JVMs.
pub fn extract_on_binary(
    root: &Path,
    options: &SyncOptions,
    jvms: &Jvms,
    gradle: &Path,
    scope: ExtractionScope,
) -> Result<Extracted, SyncError> {
    let script = bundled_gradle_init_script()?;
    let mut java_home = jvms.default.clone();
    let result = extract_model(root, options, jvms, gradle, &script, &mut java_home, scope);
    // Stop only daemons that this sync created, even if extraction failed.
    if script.registry().is_dir() {
        let _ = invoke_gradle(
            gradle,
            &[script.registry_option(), "--stop".into(), "--quiet".into()],
            root,
            &java_home,
            &options.cleanup_options(),
        );
    }
    result
}
