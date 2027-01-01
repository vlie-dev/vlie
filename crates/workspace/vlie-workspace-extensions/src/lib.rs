// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Workspace extension loading, rule discovery, and script discovery backed by
//! `vlie-extension-starlark` and `vlie-extension-wasm`.

#[cfg(test)]
use vlie_test_support as _;

mod extension_hosts;
mod extensions;
mod rules;
mod scripts;

pub use extension_hosts::ExtensionHosts;
pub use extensions::{
    CollectedExtensions, ConfigNames, ExtensionConfig, ExtensionReport, ExtensionTrust,
    PROJECT_EXTENSIONS_DIR, RefusedExtension, apply_collected_extensions, apply_extensions,
    collect_extensions, read_extension_config, read_source_file, skipped_extensions_notice,
};
pub use rules::{
    CollectedRuleFiles, DiscoveredRuleFile, RefusedRuleFile, RuleOrigin, collect_rule_files,
    collect_rule_files_from_config, load_rule_file,
};
pub use scripts::{CollectedScripts, PackagedScript, collect_scripts, list_scripts};
