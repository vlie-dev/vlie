// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Metadata of the scripts discoverable through the API.

use std::sync::{Arc, LazyLock};
use smol_str::SmolStr;
use vlie_extension_starlark::args::ArgSchema;

/// The packaged scripts a run may list, found when `api` first asks, so a run
/// that never does reads no manifest.
pub type PackagedScripts =
    Arc<LazyLock<Vec<PackagedScriptInfo>, Box<dyn FnOnce() -> Vec<PackagedScriptInfo> + Send>>>;

/// The [`PackagedScripts`] `find` gives.
pub fn packaged_scripts(
    find: impl FnOnce() -> Vec<PackagedScriptInfo> + Send + 'static,
) -> PackagedScripts {
    Arc::new(LazyLock::new(Box::new(find)))
}

/// A packaged script as `api("scripts")` lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackagedScriptInfo {
    /// The name it is called by.
    pub name: SmolStr,
    /// What it answers, in one line.
    pub description: String,
    /// The arguments it declares.
    pub args: ArgSchema,
}

