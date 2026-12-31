// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The capability filter every outgoing message passes (REQ-9819, REQ-9820).
//!
//! The 3.18 specification gates many properties and values on a client
//! capability: a diagnostic's `tags` on `tagSupport`, a completion item's
//! `labelDetails` on `labelDetailsSupport`, a workspace edit's
//! `documentChanges` on `workspaceEdit.documentChanges`. A server that sends
//! a gated form to a client that didn't declare it breaks that client, so one
//! filter, applied in one place, removes or converts every such form. Where a
//! structure has a deprecated and a current form, the filter keeps the
//! current one whenever the client supports it, as REQ-9820 asks.
//!
//! The filter works on the JSON of the message, because the rules follow the
//! wire shape and the router and the client handle see every message as JSON
//! anyway. Before `initialize` it knows no capabilities, which is the
//! client that declares nothing.

use std::sync::OnceLock;

use serde_json::{Map, Value};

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
    /// The preferred markup formats for documentation.
    hover_markdown: bool,
    signature_markdown: bool,
    completion_markdown: bool,
    /// Feature capability paths whose dynamic registration was declared.
    dynamic_registration: Vec<&'static [&'static str]>,
}

impl Negotiated {
    /// Negotiate `capabilities`, as the client sent them.
    pub fn of(capabilities: &Value) -> Self {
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
            dynamic_registration: crate::registration::features()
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
    pub fn registers_dynamically(&self, capability: &[&str]) -> bool {
        self.dynamic_registration.contains(&capability)
    }

    /// Whether a workspace edit may carry the resource operation `kind`:
    /// `create`, `rename` or `delete`.
    pub fn takes_resource_operation(&self, kind: &str) -> bool {
        self.document_changes && self.resource_operations.iter().any(|op| op == kind)
    }
}

/// The value at `path` in `value`.
fn at<'a>(value: &'a Value, path: &[&str]) -> Option<&'a Value> {
    let mut value = value;
    for segment in path {
        value = value.get(segment)?;
    }
    Some(value)
}

/// Keep the known numeric choices in the client's order, once per
/// session. A large list of duplicates cannot multiply filtering work
/// on every completion, symbol, or diagnostic.
fn normalize_numeric_sets(capabilities: &mut Value) {
    const SETS: &[(&[&str], u32)] = &[
        (&["textDocument", "publishDiagnostics", "tagSupport"], 2),
        (&["textDocument", "diagnostic", "tagSupport"], 2),
        (&["textDocument", "completion", "completionItemKind"], 25),
        (
            &["textDocument", "completion", "completionItem", "tagSupport"],
            1,
        ),
        (
            &[
                "textDocument",
                "completion",
                "completionItem",
                "insertTextModeSupport",
            ],
            2,
        ),
        (&["textDocument", "documentSymbol", "symbolKind"], 26),
        (&["textDocument", "documentSymbol", "tagSupport"], 1),
        (&["workspace", "symbol", "symbolKind"], 26),
        (&["workspace", "symbol", "tagSupport"], 1),
    ];
    for &(path, max) in SETS {
        let values = path
            .iter()
            .try_fold(&mut *capabilities, |value, segment| value.get_mut(*segment))
            .and_then(|value| value.get_mut("valueSet"))
            .and_then(Value::as_array_mut);
        let Some(values) = values else {
            continue;
        };
        let mut seen = 0u32;
        values.retain(|value| {
            let Some(number) = value.as_u64().and_then(|n| u32::try_from(n).ok()) else {
                return false;
            };
            if !(1..=max).contains(&number) {
                return false;
            }
            let bit = 1u32 << (number - 1);
            let fresh = seen & bit == 0;
            seen |= bit;
            fresh
        });
        values.shrink_to_fit();
    }
}

/// The client capabilities and the rules that follow from them.
#[derive(Debug, Default)]
pub struct CapabilityFilter {
    client: OnceLock<ClientCapabilities>,
}

#[derive(Debug)]
struct ClientCapabilities {
    raw: Value,
    negotiated: Negotiated,
}

impl CapabilityFilter {
    /// A filter for a client that has declared nothing yet.
    pub fn new() -> Self {
        CapabilityFilter::default()
    }

    /// Record the capabilities the client declared at `initialize`. A second
    /// call is ignored, because the capabilities are fixed for the session.
    pub fn set_client(&self, mut capabilities: Value) {
        self.client.get_or_init(|| {
            normalize_numeric_sets(&mut capabilities);
            ClientCapabilities {
                negotiated: Negotiated::of(&capabilities),
                raw: capabilities,
            }
        });
    }

    /// What the client negotiated, or nothing before `initialize`.
    pub fn negotiated(&self) -> &Negotiated {
        static NOTHING: OnceLock<Negotiated> = OnceLock::new();
        self.client
            .get()
            .map(|client| &client.negotiated)
            .unwrap_or_else(|| NOTHING.get_or_init(Negotiated::default))
    }

    /// Whether the client declared the boolean capability at `path`, which
    /// the filter's own rules read.
    fn declares(&self, path: &[&str]) -> bool {
        self.lookup(path).and_then(Value::as_bool).unwrap_or(false)
    }

    /// The capability value at `path`, if the client declared it.
    fn lookup(&self, path: &[&str]) -> Option<&Value> {
        at(&self.client.get()?.raw, path)
    }

    /// Remove or convert every form in `message` that `method`'s rules gate
    /// on a capability the client didn't declare.
    pub fn apply(&self, method: &str, message: &mut Value) {
        match method {
            "textDocument/publishDiagnostics" => {
                if !self.declares(&["textDocument", "publishDiagnostics", "versionSupport"])
                    && let Value::Object(map) = message
                {
                    map.remove("version");
                }
                if let Some(list) = message.get_mut("diagnostics") {
                    self.diagnostics(list, &["textDocument", "publishDiagnostics"]);
                }
            }
            "textDocument/diagnostic" => self.document_diagnostic_report(message),
            "workspace/diagnostic" => {
                for item in items_mut(message.get_mut("items")) {
                    self.document_diagnostic_report(item);
                }
            }
            "textDocument/completion" => {
                let items = match message {
                    Value::Array(_) => Some(message),
                    Value::Object(list) => list.get_mut("items"),
                    _ => None,
                };
                for item in items_mut(items) {
                    self.completion_item(item);
                }
            }
            "completionItem/resolve" => self.completion_item(message),
            "textDocument/hover" => {
                if let Some(contents) = message.get_mut("contents") {
                    Self::markup(contents, self.negotiated().hover_markdown);
                }
            }
            "textDocument/codeAction" => self.code_actions(message),
            "codeAction/resolve" => self.code_action(message),
            "workspace/applyEdit" => {
                if let Some(edit) = message.get_mut("edit") {
                    self.workspace_edit(edit);
                }
            }
            "textDocument/rename"
            | "workspace/willCreateFiles"
            | "workspace/willRenameFiles"
            | "workspace/willDeleteFiles" => self.workspace_edit(message),
            "textDocument/documentSymbol" => {
                self.symbols(message, ["textDocument", "documentSymbol"]);
            }
            "workspace/symbol" => self.symbols(message, ["workspace", "symbol"]),
            "textDocument/signatureHelp" => self.signature_help(message),
            // A tooltip is the documentation hover shows, so it takes the
            // format the client declares for hover.
            "textDocument/inlayHint" => {
                for hint in items_mut(Some(message)) {
                    self.inlay_hint(hint);
                }
            }
            "inlayHint/resolve" => self.inlay_hint(message),
            _ => {}
        }
    }

    /// An inlay hint's tooltip in a format the client reads.
    fn inlay_hint(&self, hint: &mut Value) {
        if let Some(tooltip) = hint.get_mut("tooltip") {
            Self::markup(tooltip, self.negotiated().hover_markdown);
        }
    }

    /// Signature and parameter documentation in Markdown falls back to plain
    /// text for a client whose format list lacks it.
    fn signature_help(&self, help: &mut Value) {
        let markdown = self.negotiated().signature_markdown;
        for signature in items_mut(help.get_mut("signatures")) {
            if let Some(documentation) = signature.get_mut("documentation") {
                Self::markup(documentation, markdown);
            }
            for parameter in items_mut(signature.get_mut("parameters")) {
                if let Some(documentation) = parameter.get_mut("documentation") {
                    Self::markup(documentation, markdown);
                }
            }
        }
    }

    /// The kind `kind` as a client whose kind value set is at `path` takes
    /// it: unchanged when the set lists it, else the nearest kind the
    /// fallback `nearer` gives, until one the client takes. A client with no
    /// set takes the 3.0 baseline, `1..=18`. If the nearest kind is outside
    /// an explicit restricted set, take its first valid kind (up to `max_kind`).
    fn kind(&self, path: &[&str], kind: i64, max_kind: i64, nearer: fn(i64) -> i64) -> i64 {
        let set = self.value_set(path);
        let takes = |k: i64| match &set {
            Some(set) => contains_number(set, k),
            None => (1..=18).contains(&k),
        };
        let mut kind = kind;
        while !takes(kind) {
            let next = nearer(kind);
            if next == kind {
                // A restricted set may omit even the closest baseline kind.
                // Preserve a valid kind the client listed rather than send one it lacks.
                if let Some(fallback) = set.and_then(|set| {
                    set.iter()
                        .filter_map(Value::as_i64)
                        .find(|kind| (1..=max_kind).contains(kind))
                }) {
                    return fallback;
                }
                break;
            }
            kind = next;
        }
        kind
    }

    fn document_diagnostic_report(&self, report: &mut Value) {
        if let Some(list) = report.get_mut("items") {
            self.diagnostics(list, &["textDocument", "diagnostic"]);
        }
        if let Some(Value::Object(related)) = report.get_mut("relatedDocuments") {
            if !self.declares(&["textDocument", "diagnostic", "relatedDocumentSupport"]) {
                related.clear();
            }
            for nested in related.values_mut() {
                if let Some(list) = nested.get_mut("items") {
                    self.diagnostics(list, &["textDocument", "diagnostic"]);
                }
            }
        }
        if let Value::Object(map) = report
            && map.get("relatedDocuments").is_some_and(is_empty_object)
        {
            map.remove("relatedDocuments");
        }
    }

    /// Diagnostics gate `relatedInformation`, `tags`, `codeDescription` and
    /// `data` on the capabilities of the delivery path in `scope`.
    fn diagnostics(&self, list: &mut Value, scope: &[&str; 2]) {
        let path = |leaf: &'static str| [scope[0], scope[1], leaf];
        let markup = scope[1] == "diagnostic" && self.negotiated().pull_markup;
        let related = self.declares(&path("relatedInformation"));
        let code_description = self.declares(&path("codeDescriptionSupport"));
        let data = self.declares(&path("dataSupport"));
        let tags = self.value_set(&path("tagSupport"));
        for diagnostic in items_mut(Some(list)) {
            let Value::Object(map) = diagnostic else {
                continue;
            };
            if !related {
                map.remove("relatedInformation");
            }
            if !code_description {
                map.remove("codeDescription");
            }
            if !data {
                map.remove("data");
            }
            retain_values(map, "tags", tags);
            if !markup
                && let Some(message @ Value::Object(_)) = map.get_mut("message")
                && let Some(value) = message.get_mut("value")
            {
                *message = value.take();
            }
        }
    }

    fn completion_item(&self, item: &mut Value) {
        let scope = ["textDocument", "completion", "completionItem"];
        let path = |leaf: &'static str| [scope[0], scope[1], scope[2], leaf];
        let Value::Object(map) = item else {
            return;
        };
        if let Some(kind) = map.get("kind").and_then(Value::as_i64) {
            let kinds = ["textDocument", "completion", "completionItemKind"];
            let taken = self.kind(&kinds, kind, 25, nearer_completion_kind);
            map.insert("kind".to_owned(), Value::from(taken));
        }
        if !self.declares(&path("labelDetailsSupport")) {
            map.remove("labelDetails");
        }
        if !self.declares(&path("preselectSupport")) {
            map.remove("preselect");
        }
        if !self.declares(&path("commitCharactersSupport")) {
            map.remove("commitCharacters");
        }
        if map
            .get("insertTextMode")
            .and_then(Value::as_i64)
            .is_some_and(|mode| {
                !self
                    .value_set(&path("insertTextModeSupport"))
                    .is_some_and(|set| contains_number(set, mode))
            })
        {
            map.remove("insertTextMode");
        }
        let tags = self.value_set(&path("tagSupport"));
        // Tag 1 is `Deprecated`. A client that takes the tag gets the current
        // form, and the deprecated `deprecated` property goes (REQ-9820).
        let tag_deprecated = tags.is_some_and(|set| contains_number(set, 1));
        if map.get("deprecated") == Some(&Value::Bool(true)) && tag_deprecated {
            let tags = map
                .entry("tags")
                .or_insert_with(|| Value::Array(Vec::new()));
            if let Value::Array(list) = tags
                && !list.contains(&Value::from(1))
            {
                list.push(Value::from(1));
            }
        }
        if tag_deprecated || !self.declares(&path("deprecatedSupport")) {
            map.remove("deprecated");
        }
        retain_values(map, "tags", tags);
        if let Some(documentation) = map.get_mut("documentation") {
            Self::markup(documentation, self.negotiated().completion_markdown);
        }
        // An insert-replace edit falls back to a plain edit over the range it
        // replaces, which is the range a client without the capability edits.
        if !self.declares(&path("insertReplaceSupport"))
            && let Some(Value::Object(edit)) = map.get_mut("textEdit")
            && let Some(replace) = edit.remove("replace")
        {
            edit.remove("insert");
            edit.insert("range".to_owned(), replace);
        }
    }

    /// Honor the first supported format in the client's preference list.
    /// Clients with no preference receive plain text.
    fn markup(content: &mut Value, markdown: bool) {
        if markdown {
            return;
        }
        if let Value::Object(map) = content
            && map.get("kind").and_then(Value::as_str) == Some("markdown")
        {
            if let Some(text) = map.get_mut("value")
                && let Some(markdown) = text.as_str()
            {
                *text = Value::String(vlie_service::hover::markdown_to_plain_text(markdown));
            }
            map.insert("kind".to_owned(), Value::from("plaintext"));
        }
    }

    /// A client without `codeActionLiteralSupport` takes commands only: an
    /// action with a command becomes that command, and one without is
    /// dropped, because it has no form that client can run. A client
    /// without `isPreferredSupport` gets no `isPreferred` (REQ-9933).
    fn code_actions(&self, list: &mut Value) {
        let literals = self.negotiated().code_action_literals;
        let Value::Array(items) = list else {
            return;
        };
        if literals {
            for item in items.iter_mut() {
                self.code_action(item);
            }
            return;
        }
        items.retain_mut(|item| {
            // Already a `Command`, whose `command` is the command's name.
            if item.get("command").is_some_and(Value::is_string) {
                return true;
            }
            match item.get_mut("command") {
                Some(command @ Value::Object(_)) => {
                    *item = command.take();
                    true
                }
                _ => false,
            }
        });
    }

    /// Apply the same rules to an offered or resolved literal action.
    fn code_action(&self, action: &mut Value) {
        let delivered = if self.negotiated().pull_diagnostics {
            ["textDocument", "diagnostic"]
        } else {
            ["textDocument", "publishDiagnostics"]
        };
        if let Some(edit) = action.get_mut("edit") {
            self.workspace_edit(edit);
        }
        if let Some(list) = action.get_mut("diagnostics") {
            self.diagnostics(list, &delivered);
        }
        if let Value::Object(map) = action {
            if !self.declares(&["textDocument", "codeAction", "isPreferredSupport"]) {
                map.remove("isPreferred");
            }
            if !self.negotiated().code_action_data {
                map.remove("data");
            }
        }
    }

    /// A client without `workspaceEdit.documentChanges` gets `changes`, the
    /// older form; text document edits convert to it, and resource
    /// operations, which it can't express, are dropped.
    fn workspace_edit(&self, edit: &mut Value) {
        let Value::Object(map) = edit else {
            return;
        };
        if self.declares(&["workspace", "workspaceEdit", "documentChanges"]) {
            return;
        }
        let Some(Value::Array(document_changes)) = map.remove("documentChanges") else {
            return;
        };
        let mut changes = match map.remove("changes") {
            Some(Value::Object(existing)) => existing,
            _ => Map::new(),
        };
        for mut change in document_changes {
            let (Some(uri), Some(Value::Array(edits))) = (
                change
                    .get("textDocument")
                    .and_then(|d| d.get("uri"))
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                change.get_mut("edits").map(Value::take),
            ) else {
                continue;
            };
            let entry = changes
                .entry(uri)
                .or_insert_with(|| Value::Array(Vec::new()));
            if let Value::Array(list) = entry {
                list.extend(edits);
            }
        }
        map.insert("changes".to_owned(), Value::Object(changes));
    }

    /// Symbol tags are gated on `tagSupport`, and the deprecated
    /// `deprecated` property gives way to the tag when the client takes it.
    fn symbols(&self, message: &mut Value, scope: [&str; 2]) {
        let mut pending = Vec::new();
        pending.extend(items_mut(Some(message)));
        while let Some(symbol) = pending.pop() {
            self.symbol(symbol, scope);
            pending.extend(items_mut(symbol.get_mut("children")));
        }
    }

    fn symbol(&self, symbol: &mut Value, scope: [&str; 2]) {
        let tags = self.value_set(&[scope[0], scope[1], "tagSupport"]);
        let kinds = [scope[0], scope[1], "symbolKind"];
        let Value::Object(map) = symbol else {
            return;
        };
        if let Some(kind) = map.get("kind").and_then(Value::as_i64) {
            let taken = self.kind(&kinds, kind, 26, nearer_symbol_kind);
            map.insert("kind".to_owned(), Value::from(taken));
        }
        if tags.is_some_and(|set| contains_number(set, 1))
            && map.remove("deprecated") == Some(Value::Bool(true))
        {
            let entry = map
                .entry("tags")
                .or_insert_with(|| Value::Array(Vec::new()));
            if let Value::Array(list) = entry
                && !list.contains(&Value::from(1))
            {
                list.push(Value::from(1));
            }
        }
        retain_values(map, "tags", tags);
    }

    /// The numeric values of a `{ valueSet: [...] }` capability at `path`.
    fn value_set(&self, path: &[&str]) -> Option<&[Value]> {
        Some(self.lookup(path)?.get("valueSet")?.as_array()?.as_slice())
    }
}

/// The symbol kind a client that lacks `kind` takes in its place: an
/// `Object`, `Struct` or `TypeParameter` reads as a `Class`, an
/// `EnumMember`, `Key` or `Event` as a `Field`, an `Operator` as a
/// `Function` and a `Null` as a `Variable`; the 3.0 kinds stay.
fn nearer_symbol_kind(kind: i64) -> i64 {
    match kind {
        19 | 23 | 26 => 5,
        20 | 22 | 24 => 8,
        25 => 12,
        21 => 13,
        other => other,
    }
}

/// The completion kind a client that lacks `kind` takes in its place: a
/// `Folder` reads as a `File`, an `EnumMember` as an `Enum`, a `Constant`
/// as a `Variable`, a `Struct` as a `Class`, an `Event` as a `Field`, an
/// `Operator` as a `Function` and a `TypeParameter` as `Text`; the 3.0
/// kinds stay.
fn nearer_completion_kind(kind: i64) -> i64 {
    match kind {
        19 => 17,
        20 => 13,
        21 => 6,
        22 => 7,
        23 => 5,
        24 => 3,
        25 => 1,
        other => other,
    }
}

/// The elements of an array value, or nothing.
fn items_mut(value: Option<&mut Value>) -> impl Iterator<Item = &mut Value> {
    value
        .and_then(|v| v.as_array_mut())
        .into_iter()
        .flat_map(|list| list.iter_mut())
}

/// Keep only the values of `map[key]` that `allowed` lists, removing the
/// property when none are left or the client allows none.
fn retain_values(map: &mut Map<String, Value>, key: &str, allowed: Option<&[Value]>) {
    let Some(Value::Array(values)) = map.get_mut(key) else {
        return;
    };
    match allowed {
        Some(set) => values.retain(|v| v.as_i64().is_some_and(|n| contains_number(set, n))),
        None => values.clear(),
    }
    if values.is_empty() {
        map.remove(key);
    }
}

fn contains_number(set: &[Value], number: i64) -> bool {
    set.iter().any(|value| value.as_i64() == Some(number))
}

fn is_empty_object(value: &Value) -> bool {
    value.as_object().is_some_and(Map::is_empty)
}

#[cfg(test)]
mod tests;
