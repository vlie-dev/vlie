// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Sandboxed StarlarkHost runtime with deterministic tick and heap
//! budgets (SPC-0330).
//!
//! The Starlark runtime for Vlie's extensions (ADR-0686, SPC-0330).
//!
//! An extension is a directory with a `vlie-extension.toml` manifest and the
//! `.star` files it names. Its processor plugin adds the members an
//! annotation processor generates, such as Lombok's getters. This crate
//! reads the manifest, loads the plugin, calls its `members(cls)` on one
//! class under a deterministic tick and heap budget, and checks what
//! it returns. An extension's script runs in `vlie-script`, on this crate's
//! manifest, [`args`], [`sandbox`] and [`values`].
//!
//! The crate knows neither Salsa nor the item tree: [`vlie_extension_abi`] is the
//! data model a plugin reads and writes, this crate converts it to and from
//! Starlark values, and `vlie-extension-declarations` converts the item tree to and from it.
//!
//! The extensions Vlie ships live in the repository's `extensions/`
//! directory and are compiled in; [`bundled`] loads each one once per
//! process.

#[cfg(test)]
use vlie_test_support as _;

pub mod args;
mod convert;
mod engine;
mod host;
pub mod manifest;
pub mod rules;
pub mod values;

use std::sync::OnceLock;

use vlie_extension_abi as api;

pub use engine::{Budget, Extension, LoadError};
pub use host::{ExtensionOrigin, ExtensionSource, StarlarkHost};
pub use manifest::{MANIFEST_FILE, Manifest, ManifestError, Stability};
pub use rules::{BUNDLED_RULES, BundledRuleSource, RuleModule};
pub use vlie_extension_abi::PluginFailure;

/// The sandbox a script's host evaluates in: the same parser bounds, dialect
/// and limits a plugin's evaluation has (REQ-0780).
pub mod sandbox {
    pub use crate::engine::{budget_failure, limit, parse};
}

/// One bundled extension's manifest and entry file.
#[derive(Copy, Clone, Debug)]
pub struct BundledSource {
    pub manifest: &'static str,
    pub entry: &'static str,
}

/// The bundled extensions' sources, in a fixed order.
pub const BUNDLED: &[BundledSource] = &[BundledSource {
    manifest: include_str!("../../../../extensions/lombok/vlie-extension.toml"),
    entry: include_str!("../../../../extensions/lombok/lombok.star"),
}];

/// The bundled scripts' sources, in a fixed order. They are apart from
/// [`BUNDLED`] because no analysis loads them.
pub const BUNDLED_SCRIPTS: &[BundledSource] = &[
    BundledSource {
        manifest: include_str!("../../../../extensions/deprecated-callers/vlie-extension.toml"),
        entry: include_str!("../../../../extensions/deprecated-callers/deprecated_callers.star"),
    },
    BundledSource {
        manifest: include_str!(
            "../../../../extensions/replace-deprecated-call/vlie-extension.toml"
        ),
        entry: include_str!(
            "../../../../extensions/replace-deprecated-call/replace_deprecated_call.star"
        ),
    },
];

/// Every bundled extension that loads, in [`BUNDLED`]'s order. One that
/// fails is left out and logged; this crate's tests load each, so a broken
/// bundled extension fails the build's tests rather than a user's run.
pub fn bundled() -> &'static [Extension] {
    static LOADED: OnceLock<Vec<Extension>> = OnceLock::new();
    LOADED.get_or_init(|| {
        BUNDLED
            .iter()
            .filter_map(
                |source| match Extension::from_files(source.manifest, source.entry) {
                    Ok(extension) => Some(extension),
                    Err(e) => {
                        tracing::error!("a bundled extension failed to load: {e}");
                        None
                    }
                },
            )
            .collect()
    })
}

/// The bundled extension named `name`.
pub fn bundled_named(name: &str) -> Option<&'static Extension> {
    bundled().iter().find(|e| e.name() == name)
}

#[cfg(test)]
mod tests;
