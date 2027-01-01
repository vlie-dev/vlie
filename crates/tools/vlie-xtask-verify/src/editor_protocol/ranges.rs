// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The source ranges that own a wire contract.

pub(super) const LSP: &str = "crates/app/vlie-lsp/src/";
pub(super) const LSP_PROTO: &str = "crates/app/vlie-lsp-protocol/src/";
pub(super) const LSP_RUNTIME: &str = "crates/app/vlie-lsp-session/src/";
pub(super) const LEGACY_LSP: &str = "crates/vlie-lsp/src/";
pub const PROTOCOL: &str = "crates/app/vlie-lsp-protocol/src/protocol.rs";
pub(super) const LEGACY_PROTOCOL: &str = "crates/vlie-lsp/src/protocol.rs";
pub(super) const LSP_ROOTS: [&str; 3] = [LSP, LSP_PROTO, LSP_RUNTIME];

/// The same wire contract can move between crates without a new protocol.
/// Keep its current and former source locations and the markers of each.
pub struct WireSource {
    pub path: &'static str,
    pub legacy: &'static str,
    pub ranges: &'static [WireRange],
}

pub struct WireRange {
    pub current: (&'static str, &'static str),
    pub legacy: (&'static str, &'static str),
}

const fn same(start: &'static str, end: &'static str) -> WireRange {
    WireRange {
        current: (start, end),
        legacy: (start, end),
    }
}

const fn moved(
    start: &'static str,
    end: &'static str,
    old_start: &'static str,
    old_end: &'static str,
) -> WireRange {
    WireRange {
        current: (start, end),
        legacy: (old_start, old_end),
    }
}

/// Besides the files defining custom methods, these ranges own the other wire
/// contracts, including the transitive types of command arguments. Each range
/// runs from its first marker up to its second.
pub const RANGES: &[WireSource] = &[
    WireSource {
        path: PROTOCOL,
        legacy: LEGACY_PROTOCOL,
        ranges: &[same("pub const CUSTOM_REQUESTS", "#[cfg(test)]")],
    },
    WireSource {
        path: "crates/app/vlie-lsp-session/src/sync.rs",
        legacy: "crates/vlie-lsp/src/sync.rs",
        ranges: &[moved(
            "pub struct SyncStatusNotification",
            "pub struct FirstSyncAccepted",
            "pub(crate) struct SyncStatusNotification",
            "impl Syncs",
        )],
    },
    WireSource {
        path: "crates/app/vlie-lsp/src/commands.rs",
        legacy: "crates/vlie-lsp/src/commands.rs",
        ranges: &[same("static COMMANDS", "#[cfg(test)]")],
    },
    WireSource {
        path: "crates/app/vlie-lsp-protocol/src/settings.rs",
        legacy: "crates/vlie-lsp/src/workspace/settings.rs",
        ranges: &[moved(
            "pub enum SyncMode",
            "#[cfg(test)]",
            "pub enum SyncMode",
            "pub(super) struct SettingsArrived",
        )],
    },
    WireSource {
        path: "crates/app/vlie-lsp-protocol/src/protocol/initialization.rs",
        legacy: "crates/vlie-lsp/src/protocol/initialization.rs",
        ranges: &[moved(
            "pub struct Options",
            "#[cfg(test)]",
            "pub(crate) struct Options",
            "#[cfg(test)]",
        )],
    },
    WireSource {
        path: "crates/app/vlie-lsp-session/src/server.rs",
        legacy: "crates/vlie-lsp/src/server.rs",
        ranges: &[same(
            "crate::protocol::initialization::Options::read",
            "let mut capabilities",
        )],
    },
    WireSource {
        path: "crates/app/vlie-lsp-protocol/src/uri.rs",
        legacy: "crates/vlie-lsp/src/uri.rs",
        ranges: &[
            same("pub const LIBRARY_SCHEME", "const DIAGNOSTIC_DOCS"),
            same("fn escape_into", "#[cfg(test)]"),
        ],
    },
    WireSource {
        path: "crates/app/vlie-lsp/src/completion/list.rs",
        legacy: "crates/vlie-lsp/src/completion/list.rs",
        ranges: &[
            same("let accepted =", "let is_stub ="),
            same("command: accepted,", "insert_text_mode:"),
        ],
    },
    WireSource {
        path: "crates/app/vlie-lsp-protocol/src/registration_features.rs",
        legacy: "crates/vlie-lsp/src/actions.rs",
        ranges: &[
            moved(
                "pub const EXPLAIN_KIND",
                "pub fn actions_options",
                "pub const EXPLAIN_KIND",
                "fn explanation",
            ),
            moved(
                "pub fn actions_options",
                "pub struct Feature",
                "pub fn options",
                "fn wanted",
            ),
        ],
    },
    WireSource {
        path: "crates/app/vlie-lsp/src/actions.rs",
        legacy: "crates/vlie-lsp/src/actions.rs",
        ranges: &[
            moved(
                "fn explanation",
                "fn wanted",
                "fn explanation",
                "pub fn options",
            ),
            same("pub const APPLY_ACTION", "struct ActionEdit"),
            same("Delivery::Command => {", "Delivery::Eager => {"),
        ],
    },
    // Target enumeration is an internal query. Guard the command name,
    // serialized location conversion, count and argument mapping.
    WireSource {
        path: "crates/app/vlie-lsp/src/lenses.rs",
        legacy: "crates/vlie-lsp/src/lenses.rs",
        ranges: &[
            same("pub const SHOW_REFERENCES", "let locations:"),
            same("let locations:", " ="),
            same("match cx.range(", "fn resolves_commands"),
        ],
    },
    WireSource {
        path: "crates/app/vlie-lsp-protocol/src/recency.rs",
        legacy: "crates/vlie-lsp/src/recency.rs",
        ranges: &[same("pub const ACCEPTED", "pub struct Recency")],
    },
    WireSource {
        path: "crates/app/vlie-lsp/src/resolve.rs",
        legacy: "crates/vlie-lsp/src/resolve.rs",
        ranges: &[same("const VERSION", "#[cfg(test)]")],
    },
    WireSource {
        path: "crates/ide/vlie-ide-symbol-queries/src/symbol.rs",
        legacy: "crates/vlie-service/src/symbol.rs",
        ranges: &[same("pub struct SymbolId", "impl SymbolId")],
    },
    WireSource {
        path: "crates/ide/vlie-ide-edit/src/code_action_api.rs",
        legacy: "crates/vlie-service/src/fixes.rs",
        ranges: &[
            same("pub enum CodeActionKind", "impl CodeActionKind"),
            same("pub fn as_str", "pub fn is_refactoring"),
            same("pub trait CodeActionProvider", "fn codes"),
            same("pub enum CodeActionData", "impl CodeActionData"),
            same("pub struct ActionAnchor", "impl ActionAnchor"),
        ],
    },
    WireSource {
        path: "crates/ide/vlie-ide-code-actions/src/code_actions.rs",
        legacy: "crates/vlie-service/src/fixes.rs",
        ranges: &[
            same("static PROVIDERS", "\n];"),
            same(
                "impl CodeActionProvider for OrganizeImports",
                "fn languages",
            ),
            same("impl CodeActionProvider for FixAll", "fn languages"),
        ],
    },
    WireSource {
        path: "crates/ide/vlie-ide-code-actions/src/code_actions/registry.rs",
        legacy: "crates/vlie-service/src/fixes/registry.rs",
        ranges: &[same("pub fn offered_kinds", "pub fn code_actions")],
    },
    WireSource {
        path: "crates/ide/vlie-ide-edit/src/add_override.rs",
        legacy: "crates/vlie-service/src/add_override.rs",
        ranges: &[same(
            "impl CodeActionProvider for AddOverride",
            "fn languages",
        )],
    },
    WireSource {
        path: "crates/ide/vlie-ide-decorations/src/lenses.rs",
        legacy: "crates/vlie-service/src/lenses.rs",
        ranges: &[same("pub enum LensKind", "pub struct Lens")],
    },
];
