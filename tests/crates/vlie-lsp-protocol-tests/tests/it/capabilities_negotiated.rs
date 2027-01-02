// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a client's declaration at `initialize` means to the handlers. The
//! paths are those of LSP 3.18's `ClientCapabilities`.

use serde_json::{Value, json};
use vlie_lsp_protocol::capabilities::{CapabilityFilter, Negotiated};

/// A flag of [`Negotiated`] with its name.
type Flag = (&'static str, fn(&Negotiated) -> bool);

macro_rules! flags {
    ($($field:ident),* $(,)?) => {
        [$((stringify!($field), |n: &Negotiated| n.$field)),*]
    };
}

/// Every flag a handler reads.
const FLAGS: [Flag; 45] = flags![
    definition_links,
    type_definition_links,
    implementation_links,
    declaration_links,
    completion_snippets,
    completion_adjust_indentation,
    completion_resolve_imports,
    signature_null_active_parameter,
    signature_active_parameter,
    signature_label_offsets,
    hierarchical_document_symbols,
    folding_line_only,
    semantic_format_unsupported,
    semantic_multiline_tokens,
    semantic_refresh,
    semantic_server_cancel,
    code_action_documentation,
    rename_prepare,
    code_action_data,
    code_action_literals,
    code_action_resolve_edit,
    apply_edit,
    edit_metadata,
    document_changes,
    aborts_workspace_edit,
    snippet_edits,
    input_request,
    pull_diagnostics,
    pull_markup,
    diagnostic_refresh,
    text_document_content,
    configuration,
    configuration_registration,
    watched_files_registration,
    watched_files_relative,
    work_done_progress,
    show_document,
    show_message,
    folding_refresh,
    inlay_hint_refresh,
    inline_value_refresh,
    code_lens_refresh,
    code_lens_resolve_command,
    inlay_hint_resolve_tooltip,
    inlay_hint_resolve_location,
];

/// The names of the flags `capabilities` turns on.
fn negotiated(capabilities: Value) -> Vec<&'static str> {
    let filter = CapabilityFilter::new();
    filter.set_client(capabilities);
    let negotiated = filter.negotiated();
    FLAGS
        .iter()
        .filter(|(_, flag)| flag(negotiated))
        .map(|&(name, _)| name)
        .collect()
}

/// `value` at the dotted `path`.
fn nested(path: &str, value: Value) -> Value {
    path.rsplit('.')
        .fold(value, |inner, segment| json!({segment: inner}))
}

/// A boolean capability turns on its one flag when it is `true`, and nothing
/// when it is `false` or no boolean.
#[test]
fn a_boolean_capability_turns_on_its_own_flag() {
    let cases = [
        ("textDocument.definition.linkSupport", "definition_links"),
        (
            "textDocument.typeDefinition.linkSupport",
            "type_definition_links",
        ),
        (
            "textDocument.implementation.linkSupport",
            "implementation_links",
        ),
        ("textDocument.declaration.linkSupport", "declaration_links"),
        (
            "textDocument.completion.completionItem.snippetSupport",
            "completion_snippets",
        ),
        (
            "textDocument.signatureHelp.signatureInformation.noActiveParameterSupport",
            "signature_null_active_parameter",
        ),
        (
            "textDocument.signatureHelp.signatureInformation.activeParameterSupport",
            "signature_active_parameter",
        ),
        (
            "textDocument.signatureHelp.signatureInformation.parameterInformation.labelOffsetSupport",
            "signature_label_offsets",
        ),
        (
            "textDocument.documentSymbol.hierarchicalDocumentSymbolSupport",
            "hierarchical_document_symbols",
        ),
        (
            "textDocument.foldingRange.lineFoldingOnly",
            "folding_line_only",
        ),
        (
            "textDocument.semanticTokens.multilineTokenSupport",
            "semantic_multiline_tokens",
        ),
        (
            "textDocument.semanticTokens.serverCancelSupport",
            "semantic_server_cancel",
        ),
        (
            "textDocument.codeAction.documentationSupport",
            "code_action_documentation",
        ),
        ("textDocument.codeAction.dataSupport", "code_action_data"),
        ("textDocument.rename.prepareSupport", "rename_prepare"),
        ("workspace.applyEdit", "apply_edit"),
        ("workspace.workspaceEdit.metadataSupport", "edit_metadata"),
        (
            "workspace.workspaceEdit.documentChanges",
            "document_changes",
        ),
        (
            "workspace.workspaceEdit.snippetEditSupport",
            "snippet_edits",
        ),
        ("workspace.configuration", "configuration"),
        (
            "workspace.didChangeConfiguration.dynamicRegistration",
            "configuration_registration",
        ),
        (
            "workspace.didChangeWatchedFiles.dynamicRegistration",
            "watched_files_registration",
        ),
        (
            "workspace.didChangeWatchedFiles.relativePatternSupport",
            "watched_files_relative",
        ),
        (
            "workspace.semanticTokens.refreshSupport",
            "semantic_refresh",
        ),
        ("workspace.diagnostics.refreshSupport", "diagnostic_refresh"),
        ("workspace.foldingRange.refreshSupport", "folding_refresh"),
        ("workspace.inlayHint.refreshSupport", "inlay_hint_refresh"),
        (
            "workspace.inlineValue.refreshSupport",
            "inline_value_refresh",
        ),
        ("workspace.codeLens.refreshSupport", "code_lens_refresh"),
        ("window.workDoneProgress", "work_done_progress"),
        ("window.showDocument.support", "show_document"),
        ("experimental.vlieInputRequest", "input_request"),
    ];
    for (path, flag) in cases {
        assert_eq!(negotiated(nested(path, json!(true))), [flag], "{path}");
        for value in [
            json!(false),
            json!("true"),
            json!(1),
            json!({}),
            Value::Null,
        ] {
            assert!(
                negotiated(nested(path, value.clone())).is_empty(),
                "{path}: {value}"
            );
        }
    }
}

/// The specification types these capabilities as objects, whose presence is
/// the declaration, whatever they hold.
#[test]
fn the_presence_of_an_object_is_a_declaration() {
    for (path, flag) in [
        (
            "textDocument.codeAction.codeActionLiteralSupport",
            "code_action_literals",
        ),
        ("textDocument.diagnostic", "pull_diagnostics"),
        ("workspace.textDocumentContent", "text_document_content"),
        ("window.showMessage", "show_message"),
    ] {
        assert_eq!(negotiated(nested(path, json!({}))), [flag], "{path}");
        for value in [json!(true), json!([]), Value::Null] {
            assert!(
                negotiated(nested(path, value.clone())).is_empty(),
                "{path}: {value}"
            );
        }
    }
    assert_eq!(
        negotiated(nested(
            "textDocument.diagnostic.markupMessageSupport",
            json!(true)
        )),
        ["pull_diagnostics", "pull_markup"]
    );
}

/// `resolveSupport` lists the properties a client resolves later. Only the
/// ones the server leaves out of its first answer count.
#[test]
fn a_resolvable_property_is_one_the_client_lists() {
    for (path, property, flag) in [
        (
            "textDocument.completion.completionItem.resolveSupport.properties",
            "additionalTextEdits",
            "completion_resolve_imports",
        ),
        (
            "textDocument.codeAction.resolveSupport.properties",
            "edit",
            "code_action_resolve_edit",
        ),
        (
            "textDocument.codeLens.resolveSupport.properties",
            "command",
            "code_lens_resolve_command",
        ),
        (
            "textDocument.inlayHint.resolveSupport.properties",
            "tooltip",
            "inlay_hint_resolve_tooltip",
        ),
        (
            "textDocument.inlayHint.resolveSupport.properties",
            "label.location",
            "inlay_hint_resolve_location",
        ),
    ] {
        let listed = json!(["other", property]);
        assert_eq!(negotiated(nested(path, listed)), [flag], "{path}");
        for value in [json!([]), json!(["other", 1]), json!(property)] {
            assert!(
                negotiated(nested(path, value.clone())).is_empty(),
                "{path}: {value}"
            );
        }
    }
}

/// `InsertTextMode.adjustIndentation` is 2. A client takes it as its own
/// default or in the set of modes an item can name.
#[test]
fn adjusted_indentation_is_a_default_or_a_listed_mode() {
    let default = "textDocument.completion.insertTextMode";
    let listed = "textDocument.completion.completionItem.insertTextModeSupport.valueSet";
    for (path, value, adjusts) in [
        (default, json!(2), true),
        (default, json!(1), false),
        (default, json!("2"), false),
        (listed, json!([1, 2]), true),
        (listed, json!([1]), false),
        (listed, json!([]), false),
    ] {
        let expected: &[&str] = if adjusts {
            &["completion_adjust_indentation"]
        } else {
            &[]
        };
        assert_eq!(
            negotiated(nested(path, value.clone())),
            expected,
            "{path}: {value}"
        );
    }
}

/// Of the specification's failure handlings, `abort` alone keeps the changes
/// made before the one that failed.
#[test]
fn only_abort_leaves_a_failed_edit_half_applied() {
    let path = "workspace.workspaceEdit.failureHandling";
    assert_eq!(
        negotiated(nested(path, json!("abort"))),
        ["aborts_workspace_edit"]
    );
    for handling in ["transactional", "undo", "textOnlyTransactional", "Abort"] {
        assert!(
            negotiated(nested(path, json!(handling))).is_empty(),
            "{handling}"
        );
    }
}

#[test]
fn a_folding_range_limit_is_a_nonnegative_integer() {
    for (value, limit) in [
        (json!(0), Some(0)),
        (json!(5000), Some(5000)),
        (json!(-1), None),
        (json!(1.5), None),
        (json!("10"), None),
        (Value::Null, None),
    ] {
        let filter = CapabilityFilter::new();
        filter.set_client(nested(
            "textDocument.foldingRange.rangeLimit",
            value.clone(),
        ));
        assert_eq!(filter.negotiated().folding_range_limit, limit, "{value}");
    }
}

/// The server encodes tokens in the `relative` format alone. A client that
/// lists its formats without it gets no tokens and so no refresh, and one that
/// lists none is taken to read it.
#[test]
fn token_formats_without_relative_turn_tokens_and_their_refresh_off() {
    for (formats, supported) in [
        (None, true),
        (Some(json!("relative")), true),
        (Some(json!(["future", "relative"])), true),
        (Some(json!(["future"])), false),
        (Some(json!([])), false),
    ] {
        let mut capabilities = json!({"workspace": {"semanticTokens": {"refreshSupport": true}}});
        if let Some(formats) = &formats {
            capabilities["textDocument"] = json!({"semanticTokens": {"formats": formats}});
        }
        let expected = if supported {
            "semantic_refresh"
        } else {
            "semantic_format_unsupported"
        };
        assert_eq!(negotiated(capabilities), [expected], "{formats:?}");
    }
}

/// A resource operation needs its kind in `resourceOperations` and
/// `documentChanges`, the one form of an edit that can carry it.
#[test]
fn a_resource_operation_needs_its_kind_and_document_changes() {
    let of = |document_changes: bool, operations: Value| {
        let filter = CapabilityFilter::new();
        filter.set_client(json!({"workspace": {"workspaceEdit": {
            "documentChanges": document_changes, "resourceOperations": operations
        }}}));
        ["create", "rename", "delete"]
            .map(|kind| filter.negotiated().takes_resource_operation(kind))
    };
    assert_eq!(of(true, json!(["delete", "create"])), [true, false, true]);
    assert_eq!(of(true, json!(["rename", "copy", 1])), [false, true, false]);
    assert_eq!(of(true, json!("create")), [false; 3]);
    assert_eq!(of(false, json!(["create", "rename", "delete"])), [false; 3]);

    let filter = CapabilityFilter::new();
    filter.set_client(nested(
        "workspace.workspaceEdit.documentChanges",
        json!(true),
    ));
    assert!(!filter.negotiated().takes_resource_operation("create"));
}

/// A long list of repeated operations keeps each known one once.
#[test]
fn repeated_resource_operations_count_once() {
    let mut operations = vec!["rename"; 10_000];
    operations.extend(["unknown", "create", "rename"]);
    let filter = CapabilityFilter::new();
    filter.set_client(nested(
        "workspace.workspaceEdit.resourceOperations",
        json!(operations),
    ));
    assert_eq!(
        filter.negotiated().resource_operations,
        ["create", "rename"]
    );
}

/// The capabilities are fixed for the session at `initialize`. Before it, and
/// for a declaration that is no object, the client has declared nothing.
#[test]
fn the_first_declaration_holds_for_the_session() {
    let filter = CapabilityFilter::new();
    assert_eq!(filter.negotiated(), &Negotiated::default());
    filter.set_client(nested("workspace.applyEdit", json!(true)));
    filter.set_client(nested("workspace.configuration", json!(true)));
    assert!(filter.negotiated().apply_edit);
    assert!(!filter.negotiated().configuration);

    for malformed in [
        Value::Null,
        json!([]),
        json!("all"),
        json!({"workspace": 1}),
    ] {
        let filter = CapabilityFilter::new();
        filter.set_client(malformed.clone());
        assert_eq!(filter.negotiated(), &Negotiated::default(), "{malformed}");
    }
}

#[test]
fn empty_capabilities_produce_clean_default_negotiated_state() {
    let filter = CapabilityFilter::new();
    filter.set_client(json!({}));
    let empty = filter.negotiated();
    let expected = Negotiated::default();

    assert_eq!(empty, &expected);
    assert_eq!(empty.clone(), expected);
    assert!(format!("{empty:?}").contains("Negotiated"));
    assert_eq!(empty.folding_range_limit, None);
    assert!(empty.resource_operations.is_empty());
    assert!(negotiated(json!({})).is_empty());
    for op in ["create", "rename", "delete", "copy", ""] {
        assert!(!empty.takes_resource_operation(op), "{op}");
    }
}

#[test]
fn full_client_declaration_enables_all_compatible_flags_and_sub_options_together() {
    let full = json!({
        "textDocument": {
            "definition": {"linkSupport": true},
            "typeDefinition": {"linkSupport": true},
            "implementation": {"linkSupport": true},
            "declaration": {"linkSupport": true},
            "completion": {
                "insertTextMode": 2,
                "completionItem": {
                    "snippetSupport": true,
                    "documentationFormat": ["markdown", "plaintext"],
                    "insertTextModeSupport": {"valueSet": [1, 2]},
                    "resolveSupport": {"properties": ["documentation", "additionalTextEdits"]},
                }
            },
            "signatureHelp": {
                "signatureInformation": {
                    "documentationFormat": ["markdown"],
                    "noActiveParameterSupport": true,
                    "activeParameterSupport": true,
                    "parameterInformation": {"labelOffsetSupport": true},
                }
            },
            "hover": {"contentFormat": ["markdown", "plaintext"]},
            "documentSymbol": {"hierarchicalDocumentSymbolSupport": true},
            "foldingRange": {"rangeLimit": 2500, "lineFoldingOnly": true},
            "semanticTokens": {
                "formats": ["relative"],
                "multilineTokenSupport": true,
                "serverCancelSupport": true,
            },
            "codeAction": {
                "codeActionLiteralSupport": {"codeActionKind": {"valueSet": ["quickfix"]}},
                "documentationSupport": true,
                "dataSupport": true,
                "resolveSupport": {"properties": ["edit", "command"]},
            },
            "rename": {"prepareSupport": true},
            "diagnostic": {"markupMessageSupport": true},
            "codeLens": {"resolveSupport": {"properties": ["command"]}},
            "inlayHint": {"resolveSupport": {"properties": ["tooltip", "label.location"]}},
        },
        "workspace": {
            "applyEdit": true,
            "workspaceEdit": {
                "documentChanges": true,
                "metadataSupport": true,
                "failureHandling": "abort",
                "snippetEditSupport": true,
                "resourceOperations": ["delete", "rename", "create"],
            },
            "semanticTokens": {"refreshSupport": true},
            "diagnostics": {"refreshSupport": true},
            "textDocumentContent": {},
            "configuration": true,
            "didChangeConfiguration": {"dynamicRegistration": true},
            "didChangeWatchedFiles": {
                "dynamicRegistration": true,
                "relativePatternSupport": true,
            },
            "foldingRange": {"refreshSupport": true},
            "inlayHint": {"refreshSupport": true},
            "inlineValue": {"refreshSupport": true},
            "codeLens": {"refreshSupport": true},
        },
        "window": {
            "workDoneProgress": true,
            "showDocument": {"support": true},
            "showMessage": {"messageActionItem": {"additionalPropertiesSupport": true}},
        },
        "experimental": {"vlieInputRequest": true},
    });

    let filter = CapabilityFilter::new();
    filter.set_client(full);
    let active = filter.negotiated();

    for &(name, getter) in &FLAGS {
        if name == "semantic_format_unsupported" {
            assert!(
                !getter(active),
                "{name} must stay false when relative is listed"
            );
        } else {
            assert!(getter(active), "{name} should be enabled");
        }
    }
    assert_eq!(active.folding_range_limit, Some(2500));
    // Resource operations canonicalize to `["create", "rename", "delete"]`.
    assert_eq!(active.resource_operations, ["create", "rename", "delete"]);
    for allowed in ["create", "rename", "delete"] {
        assert!(active.takes_resource_operation(allowed), "{allowed}");
    }
    for rejected in ["copy", "CREATE", "move", ""] {
        assert!(!active.takes_resource_operation(rejected), "{rejected}");
    }
}

#[test]
fn markup_format_lists_pick_the_first_recognized_format_for_hover_inlay_signature_and_completion() {
    let apply_with = |capabilities: Value, method: &str, mut payload: Value| {
        let filter = CapabilityFilter::new();
        filter.set_client(capabilities);
        filter.apply(method, &mut payload);
        payload
    };

    for (formats, expected_kind) in &[
        (json!(["markdown", "plaintext"]), "markdown"),
        (json!(["html", "rst", "markdown", "plaintext"]), "markdown"),
        (json!(["plaintext", "markdown"]), "plaintext"),
        (json!(["html", "plaintext", "markdown"]), "plaintext"),
        (json!(["html"]), "plaintext"),
        (json!([]), "plaintext"),
        (json!("markdown"), "plaintext"),
    ] {
        let caps = json!({
            "textDocument": {
                "hover": {"contentFormat": formats},
                "signatureHelp": {"signatureInformation": {"documentationFormat": formats}},
                "completion": {"completionItem": {"documentationFormat": formats}},
            }
        });

        let hover = apply_with(
            caps.clone(),
            "textDocument/hover",
            json!({"contents": {"kind": "markdown", "value": "**bold**"}}),
        );
        assert_eq!(hover["contents"]["kind"], *expected_kind, "hover {formats}");

        let inlay = apply_with(
            caps.clone(),
            "inlayHint/resolve",
            json!({"tooltip": {"kind": "markdown", "value": "**bold**"}}),
        );
        assert_eq!(inlay["tooltip"]["kind"], *expected_kind, "inlay {formats}");

        let sig = apply_with(
            caps.clone(),
            "textDocument/signatureHelp",
            json!({"signatures": [{
                "documentation": {"kind": "markdown", "value": "**sig**"},
                "parameters": [{"documentation": {"kind": "markdown", "value": "**param**"}}],
            }]}),
        );
        assert_eq!(
            sig["signatures"][0]["documentation"]["kind"], *expected_kind,
            "signature {formats}"
        );
        assert_eq!(
            sig["signatures"][0]["parameters"][0]["documentation"]["kind"], *expected_kind,
            "parameter {formats}"
        );

        let completion = apply_with(
            caps,
            "completionItem/resolve",
            json!({"label": "x", "documentation": {"kind": "markdown", "value": "**doc**"}}),
        );
        assert_eq!(
            completion["documentation"]["kind"], *expected_kind,
            "completion {formats}"
        );
    }
}

#[test]
fn diagnostic_inlay_code_action_and_folding_sub_capabilities_reject_misspelled_or_partial_shapes() {
    // Singular vs plural scope mismatch: `textDocument.diagnostics` and `workspace.diagnostic`
    // are non-standard and must not enable `pull_diagnostics` or `diagnostic_refresh`.
    let mismatched = json!({
        "textDocument": {
            "diagnostics": {"markupMessageSupport": true},
            "inlayHint": {"resolveSupport": {"properties": ["label", "location"]}},
            "codeAction": {
                "codeActionLiteralSupport": "quickfix",
                "resolveSupport": {"properties": ["command", "diagnostics"]},
            },
            "foldingRange": true,
            "completion": {
                "insertTextMode": 1,
                "completionItem": {
                    "insertTextModeSupport": {"valueSet": [1, 3]},
                    "resolveSupport": {"properties": [1, null, "detail"]},
                }
            },
        },
        "workspace": {
            "diagnostic": {"refreshSupport": true},
            "workspaceEdit": {
                "documentChanges": "true",
                "failureHandling": "transactional",
                "resourceOperations": ["copy", "move"],
            },
        },
        "window": {
            "showDocument": true,
            "showMessage": "ok",
        },
    });

    let filter = CapabilityFilter::new();
    filter.set_client(mismatched);
    assert_eq!(filter.negotiated(), &Negotiated::default());

    // Enabling both inlayHint resolve properties simultaneously sets both flags.
    assert_eq!(
        negotiated(nested(
            "textDocument.inlayHint.resolveSupport.properties",
            json!(["label.location", "tooltip"]),
        )),
        ["inlay_hint_resolve_tooltip", "inlay_hint_resolve_location"]
    );

    // Large uint64 folding range limits fit in usize on 64-bit targets.
    let big_limit = CapabilityFilter::new();
    big_limit.set_client(nested(
        "textDocument.foldingRange.rangeLimit",
        json!(usize::MAX as u64),
    ));
    assert_eq!(big_limit.negotiated().folding_range_limit, Some(usize::MAX));
}
