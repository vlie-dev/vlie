// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Capabilities negotiated once from the client declaration.

use serde_json::Value;

use super::at;

/// What the client declared that a handler reads, negotiated once at
/// `initialize` (ADR-0460). A handler reads its field; no handler looks a
/// capability path up itself, so a capability's path is spelled once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Negotiated {
    /// Each go-to request answers with links: `definition`,
    /// `typeDefinition`, `implementation` and `declaration`.
    pub definition_links: bool,
    /// See [`Self::definition_links`].
    pub type_definition_links: bool,
    /// See [`Self::definition_links`].
    pub implementation_links: bool,
    /// See [`Self::definition_links`].
    pub declaration_links: bool,
    /// Completion items may insert snippets.
    pub completion_snippets: bool,
    /// Completion edits can adjust continuation lines to the current indentation.
    pub completion_adjust_indentation: bool,
    /// The client resolves a completion item's `additionalTextEdits`, so
    /// an item's import is computed only for the item the user picks.
    pub completion_resolve_imports: bool,
    /// Signature help may have no active parameter.
    pub signature_null_active_parameter: bool,
    /// Signature information may carry its own active parameter.
    pub signature_active_parameter: bool,
    /// Signature help parameters may be label offsets.
    pub signature_label_offsets: bool,
    /// Document symbols may be a hierarchy.
    pub hierarchical_document_symbols: bool,
    /// Preferred maximum number of folding ranges.
    pub folding_range_limit: Option<usize>,
    /// Folding ranges hold whole lines only.
    pub folding_line_only: bool,
    /// The client explicitly lists no server-supported semantic token format.
    pub semantic_format_unsupported: bool,
    /// Semantic tokens may span lines.
    pub semantic_multiline_tokens: bool,
    /// The server may ask the client to refresh semantic tokens.
    pub semantic_refresh: bool,
    /// The server may cancel a semantic tokens request.
    pub semantic_server_cancel: bool,
    /// The client reads static documentation for code action kinds.
    pub code_action_documentation: bool,
    /// The client sends a prepare-rename request before renaming.
    pub rename_prepare: bool,
    /// The client keeps a code action's data for resolve.
    pub code_action_data: bool,
    /// The client accepts code action literals.
    pub code_action_literals: bool,
    /// The client resolves a code action's edit.
    pub code_action_resolve_edit: bool,
    /// The client applies an edit the server sends with `workspace/applyEdit`.
    pub apply_edit: bool,
    /// Workspace edits may carry metadata, such as `isRefactoring`.
    pub edit_metadata: bool,
    /// Workspace edits may carry `documentChanges`.
    pub document_changes: bool,
    /// A failed workspace edit can leave its preceding changes applied.
    pub aborts_workspace_edit: bool,
    /// A workspace edit may carry snippet text edits.
    pub snippet_edits: bool,
    /// The client answers `vlie/inputRequest`, as
    /// `experimental.vlieInputRequest` declares.
    pub input_request: bool,
    /// The resource operations a workspace edit may carry.
    pub resource_operations: Vec<String>,
    /// The client pulls diagnostics, and never gets a publish.
    pub pull_diagnostics: bool,
    /// A pulled diagnostic's message may be Markdown.
    pub pull_markup: bool,
    /// The server may ask the client to pull diagnostics again.
    pub diagnostic_refresh: bool,
    /// The client fetches `vlie-lib` documents' content.
    pub text_document_content: bool,
    /// The client answers `workspace/configuration`.
    pub configuration: bool,
    /// The client registers configuration change notifications dynamically.
    pub configuration_registration: bool,
    /// The server may register file watchers dynamically.
    pub watched_files_registration: bool,
    /// A file watcher may be relative to a base.
    pub watched_files_relative: bool,
    /// The client shows work-done progress.
    pub work_done_progress: bool,
    /// The client opens a document the server asks it to show, through
    /// `window/showDocument`.
    pub show_document: bool,
    /// The client shows a message the server sends through
    /// `window/showMessage`, as a client that states anything of
    /// `window.showMessage` does.
    pub show_message: bool,
    /// The server may ask the client to refresh folding ranges.
    pub folding_refresh: bool,
    /// The server may ask the client to refresh inlay hints.
    pub inlay_hint_refresh: bool,
    /// The server may ask the client to refresh inline values.
    pub inline_value_refresh: bool,
    /// The server may ask the client to refresh code lenses.
    pub code_lens_refresh: bool,
    /// The client resolves a code lens's command.
    pub code_lens_resolve_command: bool,
    /// The client resolves an inlay hint's tooltip.
    pub inlay_hint_resolve_tooltip: bool,
    /// The client resolves an inlay hint label part's location.
    pub inlay_hint_resolve_location: bool,
    /// Hover documentation prefers Markdown.
    pub(super) hover_markdown: bool,
    /// Signature documentation prefers Markdown.
    pub(super) signature_markdown: bool,
    /// Completion documentation prefers Markdown.
    pub(super) completion_markdown: bool,
    /// Feature capability paths whose dynamic registration was declared.
    dynamic_registration: Vec<&'static [&'static str]>,
}

impl Negotiated {
    /// Negotiate `capabilities`, as the client sent them.
    pub(super) fn of(capabilities: &Value) -> Self {
        let declares = |path: &[&str]| -> bool {
            at(capabilities, path)
                .and_then(Value::as_bool)
                .unwrap_or(false)
        };
        let links = |request: &str| declares(&["textDocument", request, "linkSupport"]);
        let prefers_markdown = |path: &[&str]| {
            at(capabilities, path)
                .and_then(Value::as_array)
                .and_then(|list| {
                    list.iter()
                        .filter_map(Value::as_str)
                        .find(|kind| matches!(*kind, "plaintext" | "markdown"))
                })
                == Some("markdown")
        };
        let resolves_inlay = |property: &str| {
            at(
                capabilities,
                &["textDocument", "inlayHint", "resolveSupport", "properties"],
            )
            .and_then(Value::as_array)
            .is_some_and(|properties| properties.iter().any(|p| p == property))
        };
        let semantic_format_unsupported =
            at(capabilities, &["textDocument", "semanticTokens", "formats"])
                .and_then(Value::as_array)
                .is_some_and(|formats| !formats.iter().any(|format| format == "relative"));
        Negotiated {
            hover_markdown: prefers_markdown(&["textDocument", "hover", "contentFormat"]),
            signature_markdown: prefers_markdown(&[
                "textDocument",
                "signatureHelp",
                "signatureInformation",
                "documentationFormat",
            ]),
            completion_markdown: prefers_markdown(&[
                "textDocument",
                "completion",
                "completionItem",
                "documentationFormat",
            ]),
            definition_links: links("definition"),
            type_definition_links: links("typeDefinition"),
            implementation_links: links("implementation"),
            declaration_links: links("declaration"),
            completion_resolve_imports: at(
                capabilities,
                &[
                    "textDocument",
                    "completion",
                    "completionItem",
                    "resolveSupport",
                    "properties",
                ],
            )
            .and_then(Value::as_array)
            .is_some_and(|properties| properties.iter().any(|p| p == "additionalTextEdits")),
            completion_snippets: declares(&[
                "textDocument",
                "completion",
                "completionItem",
                "snippetSupport",
            ]),
            completion_adjust_indentation: at(
                capabilities,
                &["textDocument", "completion", "insertTextMode"],
            )
            .and_then(Value::as_u64)
                == Some(2)
                || at(
                    capabilities,
                    &[
                        "textDocument",
                        "completion",
                        "completionItem",
                        "insertTextModeSupport",
                        "valueSet",
                    ],
                )
                .and_then(Value::as_array)
                .is_some_and(|modes| modes.iter().any(|mode| mode.as_u64() == Some(2))),
            signature_null_active_parameter: declares(&[
                "textDocument",
                "signatureHelp",
                "signatureInformation",
                "noActiveParameterSupport",
            ]),
            signature_active_parameter: declares(&[
                "textDocument",
                "signatureHelp",
                "signatureInformation",
                "activeParameterSupport",
            ]),
            signature_label_offsets: declares(&[
                "textDocument",
                "signatureHelp",
                "signatureInformation",
                "parameterInformation",
                "labelOffsetSupport",
            ]),
            hierarchical_document_symbols: declares(&[
                "textDocument",
                "documentSymbol",
                "hierarchicalDocumentSymbolSupport",
            ]),
            folding_range_limit: at(
                capabilities,
                &["textDocument", "foldingRange", "rangeLimit"],
            )
            .and_then(Value::as_u64)
            .and_then(|limit| usize::try_from(limit).ok()),
            folding_line_only: declares(&["textDocument", "foldingRange", "lineFoldingOnly"]),
            semantic_format_unsupported,
            semantic_multiline_tokens: declares(&[
                "textDocument",
                "semanticTokens",
                "multilineTokenSupport",
            ]),
            semantic_refresh: !semantic_format_unsupported
                && declares(&["workspace", "semanticTokens", "refreshSupport"]),
            semantic_server_cancel: declares(&[
                "textDocument",
                "semanticTokens",
                "serverCancelSupport",
            ]),
            code_action_documentation: declares(&[
                "textDocument",
                "codeAction",
                "documentationSupport",
            ]),
            rename_prepare: declares(&["textDocument", "rename", "prepareSupport"]),
            code_action_data: declares(&["textDocument", "codeAction", "dataSupport"]),
            code_action_literals: at(
                capabilities,
                &["textDocument", "codeAction", "codeActionLiteralSupport"],
            )
            .is_some_and(Value::is_object),
            code_action_resolve_edit: at(
                capabilities,
                &["textDocument", "codeAction", "resolveSupport", "properties"],
            )
            .and_then(Value::as_array)
            .is_some_and(|properties| properties.iter().any(|p| p == "edit")),
            apply_edit: declares(&["workspace", "applyEdit"]),
            edit_metadata: declares(&["workspace", "workspaceEdit", "metadataSupport"]),
            document_changes: declares(&["workspace", "workspaceEdit", "documentChanges"]),
            aborts_workspace_edit: at(
                capabilities,
                &["workspace", "workspaceEdit", "failureHandling"],
            )
            .and_then(Value::as_str)
                == Some("abort"),
            snippet_edits: declares(&["workspace", "workspaceEdit", "snippetEditSupport"]),
            input_request: declares(&["experimental", "vlieInputRequest"]),
            resource_operations: at(
                capabilities,
                &["workspace", "workspaceEdit", "resourceOperations"],
            )
            .and_then(Value::as_array)
            .map(|ops| {
                ["create", "rename", "delete"]
                    .into_iter()
                    .filter(|kind| ops.iter().any(|op| op.as_str() == Some(*kind)))
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
            pull_diagnostics: at(capabilities, &["textDocument", "diagnostic"])
                .is_some_and(Value::is_object),
            pull_markup: declares(&["textDocument", "diagnostic", "markupMessageSupport"]),
            diagnostic_refresh: declares(&["workspace", "diagnostics", "refreshSupport"]),
            // The object's presence is the declaration.
            text_document_content: at(capabilities, &["workspace", "textDocumentContent"])
                .is_some_and(Value::is_object),
            configuration: declares(&["workspace", "configuration"]),
            configuration_registration: declares(&[
                "workspace",
                "didChangeConfiguration",
                "dynamicRegistration",
            ]),
            watched_files_registration: declares(&[
                "workspace",
                "didChangeWatchedFiles",
                "dynamicRegistration",
            ]),
            watched_files_relative: declares(&[
                "workspace",
                "didChangeWatchedFiles",
                "relativePatternSupport",
            ]),
            work_done_progress: declares(&["window", "workDoneProgress"]),
            show_document: declares(&["window", "showDocument", "support"]),
            show_message: at(capabilities, &["window", "showMessage"])
                .is_some_and(Value::is_object),
            folding_refresh: declares(&["workspace", "foldingRange", "refreshSupport"]),
            inlay_hint_refresh: declares(&["workspace", "inlayHint", "refreshSupport"]),
            inline_value_refresh: declares(&["workspace", "inlineValue", "refreshSupport"]),
            code_lens_refresh: declares(&["workspace", "codeLens", "refreshSupport"]),
            code_lens_resolve_command: at(
                capabilities,
                &["textDocument", "codeLens", "resolveSupport", "properties"],
            )
            .and_then(Value::as_array)
            .is_some_and(|properties| properties.iter().any(|p| p == "command")),
            inlay_hint_resolve_tooltip: resolves_inlay("tooltip"),
            inlay_hint_resolve_location: resolves_inlay("label.location"),
            dynamic_registration: crate::registration_features::features()
                .iter()
                .map(|feature| feature.client_capability)
                .filter(|path| {
                    at(capabilities, path).and_then(|value| value.get("dynamicRegistration"))
                        == Some(&Value::Bool(true))
                })
                .collect(),
        }
    }

    /// Whether the client registers the feature under `capability`, such
    /// as `["textDocument", "hover"]`, dynamically.
    pub(crate) fn registers_dynamically(&self, capability: &[&str]) -> bool {
        self.dynamic_registration.contains(&capability)
    }

    /// Whether a workspace edit may carry the resource operation `kind`:
    /// `create`, `rename` or `delete`.
    pub fn takes_resource_operation(&self, kind: &str) -> bool {
        self.document_changes && self.resource_operations.iter().any(|op| op == kind)
    }
}
