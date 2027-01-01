// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The source ranges that own a wire contract.

pub(super) const LSP: &str = "crates/app/vlie-lsp";
pub(super) const SERVICE: &str = "crates/ide/vlie-";

/// Besides the files defining custom methods, these ranges own the other wire
/// contracts, including the transitive types of command arguments. Each range
/// runs from its first marker up to its second.
pub(super) const RANGES: &[(&str, &[(&str, &str)])] = &[
    (
        "crates/app/vlie-lsp-proto/src/protocol.rs",
        &[("pub const CUSTOM_REQUESTS", "#[cfg(test)]")],
    ),
    (
        "crates/app/vlie-lsp-runtime/src/sync.rs",
        &[("pub(crate) struct SyncStatusNotification", "impl Syncs")],
    ),
    (
        "crates/app/vlie-lsp/src/commands.rs",
        &[("static COMMANDS", "#[cfg(test)]")],
    ),
    (
        "crates/app/vlie-lsp-runtime/src/workspace/settings.rs",
        &[("pub enum SyncMode", "pub(super) struct SettingsArrived")],
    ),
    (
        "crates/app/vlie-lsp-proto/src/protocol/initialization.rs",
        &[("pub(crate) struct Options", "#[cfg(test)]")],
    ),
    (
        "crates/app/vlie-lsp-runtime/src/server.rs",
        &[(
            "crate::protocol::initialization::Options::read",
            "let mut capabilities",
        )],
    ),
    (
        "crates/app/vlie-lsp-proto/src/uri.rs",
        &[
            ("pub const LIBRARY_SCHEME", "const DIAGNOSTIC_DOCS"),
            ("fn escape_into", "#[cfg(test)]"),
        ],
    ),
    (
        "crates/app/vlie-lsp/src/completion/list.rs",
        &[
            ("let accepted =", "let is_stub ="),
            ("command: accepted,", "insert_text_mode:"),
        ],
    ),
    (
        "crates/app/vlie-lsp/src/actions.rs",
        &[
            ("pub const EXPLAIN_KIND", "fn wanted"),
            ("pub const APPLY_ACTION", "struct ActionEdit"),
            ("Delivery::Command => {", "Delivery::Eager => {"),
        ],
    ),
    // Target enumeration is an internal query. Guard the command name,
    // serialized location conversion, count and argument mapping.
    (
        "crates/app/vlie-lsp/src/lenses.rs",
        &[
            ("pub const SHOW_REFERENCES", "let locations:"),
            ("let locations:", " ="),
            ("match cx.range(", "fn resolves_commands"),
        ],
    ),
    (
        "crates/app/vlie-lsp-proto/src/recency.rs",
        &[("pub const ACCEPTED", "pub struct Recency")],
    ),
    (
        "crates/app/vlie-lsp-proto/src/resolve.rs",
        &[("const VERSION", "#[cfg(test)]")],
    ),
    (
        "crates/ide/vlie-ide-core/src/symbol.rs",
        &[("pub struct SymbolId", "impl SymbolId")],
    ),
    (
        "crates/ide/vlie-ide-refactor/src/fixes.rs",
        &[
            ("pub enum ActionKind", "impl ActionKind"),
            ("pub fn as_str", "pub fn is_refactoring"),
            ("pub trait FixProvider", "fn codes"),
            ("static PROVIDERS", "\n];"),
            ("impl FixProvider for OrganizeImports", "fn languages"),
            ("impl FixProvider for FixAll", "fn languages"),
            ("pub enum FixData", "impl FixData"),
            ("pub struct ActionAnchor", "impl ActionAnchor"),
        ],
    ),
    (
        "crates/ide/vlie-ide-refactor/src/fixes/registry.rs",
        &[("pub fn offered_kinds", "pub fn code_actions")],
    ),
    (
        "crates/ide/vlie-ide-edit/src/add_override.rs",
        &[("impl FixProvider for AddOverride", "fn languages")],
    ),
    (
        "crates/ide/vlie-ide-view/src/lenses.rs",
        &[("pub enum LensKind", "pub struct Lens")],
    ),
];

/// The ranges listed for `path`.
pub(super) fn ranges_of(path: &str) -> Option<&'static [(&'static str, &'static str)]> {
    RANGES
        .iter()
        .find(|(listed, _)| *listed == path)
        .map(|&(_, ranges)| ranges)
}
