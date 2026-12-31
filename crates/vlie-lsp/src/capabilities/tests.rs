// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use serde_json::json;

fn filtered(capabilities: Option<Value>, method: &str, mut message: Value) -> Value {
    let filter = CapabilityFilter::new();
    if let Some(capabilities) = capabilities {
        filter.set_client(capabilities);
    }
    filter.apply(method, &mut message);
    message
}

/// REQ-9819: a client that declares nothing gets no gated property.
#[test]
fn a_client_that_declares_nothing_gets_no_gated_form() {
    let diagnostics = filtered(
        None,
        "textDocument/publishDiagnostics",
        json!({"uri": "file:///A.java", "diagnostics": [{
            "range": {}, "message": "m", "tags": [1], "data": 7,
            "codeDescription": {"href": "https://x"},
            "relatedInformation": []
        }]}),
    );
    assert_eq!(
        diagnostics["diagnostics"][0],
        json!({"range": {}, "message": "m"})
    );

    let completion = filtered(
        None,
        "textDocument/completion",
        json!([{
            "label": "f", "deprecated": true, "tags": [1],
            "labelDetails": {"detail": "()"},
            "documentation": {"kind": "markdown", "value": "*x*"},
            "textEdit": {"newText": "f", "insert": {"i": 0}, "replace": {"r": 0}}
        }]),
    );
    assert_eq!(
        completion[0],
        json!({
            "label": "f",
            "documentation": {"kind": "plaintext", "value": "x"},
            "textEdit": {"newText": "f", "range": {"r": 0}}
        })
    );

    let edit = filtered(
        None,
        "textDocument/rename",
        json!({"documentChanges": [
            {"textDocument": {"uri": "file:///A.java", "version": 1}, "edits": [{"newText": "x"}]},
            {"kind": "create", "uri": "file:///B.java"}
        ]}),
    );
    assert_eq!(
        edit,
        json!({"changes": {"file:///A.java": [{"newText": "x"}]}})
    );

    let actions = filtered(
        None,
        "textDocument/codeAction",
        json!([
            {"title": "fix", "kind": "quickfix", "command": {"title": "fix", "command": "vlie.fix"}},
            {"title": "edit only", "kind": "quickfix", "edit": {}}
        ]),
    );
    assert_eq!(actions, json!([{"title": "fix", "command": "vlie.fix"}]));

    // ADR-0460: Markdown, and kinds past the 3.0 baseline.
    let hover = filtered(
        None,
        "textDocument/hover",
        json!({"contents": {"kind": "markdown", "value": "`x`"}}),
    );
    assert_eq!(hover["contents"]["kind"], "plaintext");
    let help = filtered(
        None,
        "textDocument/signatureHelp",
        json!({"signatures": [{
            "label": "f(x)",
            "documentation": {"kind": "markdown", "value": "*f*"},
            "parameters": [{"label": "x", "documentation": {"kind": "markdown", "value": "*x*"}}]
        }]}),
    );
    assert_eq!(help["signatures"][0]["documentation"]["kind"], "plaintext");
    assert_eq!(
        help["signatures"][0]["parameters"][0]["documentation"]["kind"],
        "plaintext"
    );
    let symbols = filtered(
        None,
        "textDocument/documentSymbol",
        json!([{"name": "T", "kind": 26, "range": {}, "selectionRange": {}, "children": [
            {"name": "E", "kind": 22, "range": {}, "selectionRange": {}}
        ]}]),
    );
    assert_eq!(symbols[0]["kind"], 5, "a type parameter reads as a class");
    assert_eq!(
        symbols[0]["children"][0]["kind"], 8,
        "an enum member as a field"
    );
    let items = filtered(
        None,
        "textDocument/completion",
        json!([{"label": "x", "kind": 21}]),
    );
    assert_eq!(items[0]["kind"], 6, "a constant reads as a variable");
}

/// ADR-0460: a kind the client lists passes unchanged, and one it
/// lacks falls to the nearest one it lists.
#[test]
fn a_kind_falls_back_only_where_the_client_lacks_it() {
    let capabilities = json!({"textDocument": {
        "documentSymbol": {"symbolKind": {"valueSet": [5, 26]}},
        "completion": {"completionItemKind": {"valueSet": [6, 21]}}
    }});
    let symbols = filtered(
        Some(capabilities.clone()),
        "textDocument/documentSymbol",
        json!([{"name": "T", "kind": 26, "range": {}, "selectionRange": {}},
               {"name": "O", "kind": 19, "range": {}, "selectionRange": {}}]),
    );
    assert_eq!(symbols[0]["kind"], 26);
    assert_eq!(symbols[1]["kind"], 5);
    let items = filtered(
        Some(capabilities),
        "textDocument/completion",
        json!([{"label": "c", "kind": 21}]),
    );
    assert_eq!(items[0]["kind"], 21);
}

/// REQ-9820: a client that takes the deprecated tag gets the tag, not
/// the deprecated `deprecated` property.
#[test]
fn the_current_form_wins_where_the_client_supports_it() {
    let capabilities = json!({"textDocument": {"completion": {"completionItem": {
        "tagSupport": {"valueSet": [1]}, "deprecatedSupport": true
    }}}});
    let completion = filtered(
        Some(capabilities),
        "textDocument/completion",
        json!({"isIncomplete": false, "items": [{"label": "f", "deprecated": true}]}),
    );
    assert_eq!(completion["items"][0], json!({"label": "f", "tags": [1]}));
}

/// REQ-9925: an action's diagnostic takes the gating of the path the
/// client was sent it by, so it equals the one the client holds.
#[test]
fn an_action_diagnostic_is_gated_as_its_delivery() {
    let action = json!([{"title": "t", "diagnostics": [{
        "message": "m", "tags": [1], "codeDescription": {"href": "h"}
    }]}]);
    let literals = json!({"codeActionLiteralSupport": {}});
    let push = json!({"textDocument": {
        "codeAction": literals,
        "publishDiagnostics": {"codeDescriptionSupport": true}
    }});
    let pushed = filtered(Some(push), "textDocument/codeAction", action.clone());
    assert_eq!(
        pushed[0]["diagnostics"][0],
        json!({"message": "m", "codeDescription": {"href": "h"}})
    );
    let pull = json!({"textDocument": {
        "codeAction": literals,
        "publishDiagnostics": {"codeDescriptionSupport": true},
        "diagnostic": {"tagSupport": {"valueSet": [1]}}
    }});
    let pulled = filtered(Some(pull), "textDocument/codeAction", action);
    assert_eq!(
        pulled[0]["diagnostics"][0],
        json!({"message": "m", "tags": [1]})
    );
}

#[test]
fn declared_forms_pass_unchanged() {
    let capabilities = json!({
        "textDocument": {"publishDiagnostics": {
            "relatedInformation": true, "tagSupport": {"valueSet": [1, 2]},
            "codeDescriptionSupport": true, "dataSupport": true
        }},
        "workspace": {"workspaceEdit": {"documentChanges": true}}
    });
    let message = json!({"uri": "u", "diagnostics": [{
        "message": "m", "tags": [2], "data": 1,
        "codeDescription": {"href": "h"}, "relatedInformation": []
    }]});
    assert_eq!(
        filtered(
            Some(capabilities.clone()),
            "textDocument/publishDiagnostics",
            message.clone()
        ),
        message
    );
    let edit = json!({"documentChanges": [{"kind": "create", "uri": "u"}]});
    assert_eq!(
        filtered(Some(capabilities), "textDocument/rename", edit.clone()),
        edit
    );
}

#[test]
fn flat_document_symbols_use_the_document_symbol_capability() {
    let capabilities = json!({
        "textDocument": {"documentSymbol": {
            "symbolKind": {"valueSet": [26]}, "tagSupport": {"valueSet": [1]}
        }},
        "workspace": {"symbol": {"symbolKind": {"valueSet": [5]}}}
    });
    let value = json!([{"name": "T", "kind": 26, "deprecated": true,
        "location": {"uri": "file:///A.java", "range": {}}}]);
    let document = filtered(
        Some(capabilities.clone()),
        "textDocument/documentSymbol",
        value.clone(),
    );
    assert_eq!(document[0]["kind"], 26);
    assert_eq!(document[0]["tags"], json!([1]));
    assert!(document[0].get("deprecated").is_none());
    let workspace = filtered(Some(capabilities), "workspace/symbol", value);
    assert_eq!(workspace[0]["kind"], 5);
    assert!(workspace[0].get("tags").is_none());
}

#[test]
fn resolved_actions_filter_diagnostics_and_preference_like_offered_actions() {
    let capabilities = json!({"textDocument": {"codeAction": {
        "codeActionLiteralSupport": {}, "dataSupport": true
    }}});
    let action = json!({"title": "fix", "isPreferred": true, "data": 1,
        "diagnostics": [{"message": {"kind": "markdown", "value": "text"}, "tags": [1]}]});
    let offered = filtered(
        Some(capabilities.clone()),
        "textDocument/codeAction",
        json!([action.clone()]),
    );
    let resolved = filtered(Some(capabilities), "codeAction/resolve", action);
    assert_eq!(resolved, offered[0]);
    assert_eq!(resolved["diagnostics"][0], json!({"message": "text"}));
    assert!(resolved.get("isPreferred").is_none());
}

#[test]
fn diagnostic_markup_is_downgraded_to_plain_text_for_unsupported_clients() {
    let markup = json!({"kind": "markdown", "value": "**name** `value`"});
    let plain = json!({"kind": "plaintext", "value": "**literal**"});
    let messages = json!([
        {"message": markup},
        {"message": plain},
        {"message": "already plain"}
    ]);
    let expected = json!([
        {"message": "name value"},
        {"message": "**literal**"},
        {"message": "already plain"}
    ]);

    let pushed = filtered(
        None,
        "textDocument/publishDiagnostics",
        json!({"diagnostics": messages}),
    );
    assert_eq!(pushed["diagnostics"], expected);

    for markup_support in [false, true] {
        let capabilities = json!({"textDocument": {
            "diagnostic": {"markupMessageSupport": markup_support, "relatedDocumentSupport": true},
            "codeAction": {"codeActionLiteralSupport": {}}
        }});
        let expected = if markup_support { &messages } else { &expected };
        let pulled = filtered(
            Some(capabilities.clone()),
            "textDocument/diagnostic",
            json!({"kind": "full", "items": messages,
                "relatedDocuments": {"file:///B.java": {"kind": "full", "items": messages}}
            }),
        );
        assert_eq!(
            pulled["items"], *expected,
            "markup support {markup_support}"
        );
        assert_eq!(
            pulled["relatedDocuments"]["file:///B.java"]["items"], *expected,
            "markup support {markup_support}"
        );
        let workspace = filtered(
            Some(capabilities.clone()),
            "workspace/diagnostic",
            json!({"items": [{"kind": "full", "items": messages}]}),
        );
        assert_eq!(
            workspace["items"][0]["items"], *expected,
            "markup support {markup_support}"
        );
        let action = filtered(
            Some(capabilities.clone()),
            "textDocument/codeAction",
            json!([{"title": "Fix", "diagnostics": messages}]),
        );
        assert_eq!(
            action[0]["diagnostics"], *expected,
            "markup support {markup_support}"
        );
        let resolved = filtered(
            Some(capabilities),
            "codeAction/resolve",
            json!({"title": "Fix", "diagnostics": messages}),
        );
        assert_eq!(
            resolved["diagnostics"], *expected,
            "markup support {markup_support}"
        );
    }
}

#[test]
fn dynamic_registration_is_scoped_to_the_actual_feature_path() {
    let negotiated = Negotiated::of(&json!({"textDocument.hover": {"dynamicRegistration": true}}));
    assert!(!negotiated.registers_dynamically(&["textDocument", "hover"]));
    let negotiated =
        Negotiated::of(&json!({"textDocument": {"hover": {"dynamicRegistration": true}}}));
    assert!(negotiated.registers_dynamically(&["textDocument", "hover"]));
}

#[test]
fn kind_fallback_stays_in_a_restricted_client_value_set() {
    let caps = json!({"textDocument": {
        "documentSymbol": {"symbolKind": {"valueSet": [5]}},
        "completion": {"completionItemKind": {"valueSet": [1]}}
    }});
    let symbols = filtered(
        Some(caps.clone()),
        "textDocument/documentSymbol",
        json!([{"kind": 6}]),
    );
    assert_eq!(symbols[0]["kind"], 5);
    let completion = filtered(Some(caps), "textDocument/completion", json!([{"kind": 2}]));
    assert_eq!(completion[0]["kind"], 1);
}

#[test]
fn completion_item_edit_modes_and_optional_fields_follow_declared_support() {
    let item = json!({"label": "f", "insertTextMode": 2, "preselect": true,
        "commitCharacters": ["."]});
    let minimal = filtered(None, "completionItem/resolve", item.clone());
    assert!(minimal.get("insertTextMode").is_none());
    assert!(minimal.get("preselect").is_none());
    assert!(minimal.get("commitCharacters").is_none());
    let caps = json!({"textDocument": {"completion": {"completionItem": {
        "insertTextModeSupport": {"valueSet": [2]}, "preselectSupport": true,
        "commitCharactersSupport": true
    }}}});
    assert_eq!(
        filtered(Some(caps), "completionItem/resolve", item.clone()),
        item
    );
    let caps = json!({"textDocument": {"completion": {"completionItem": {
        "insertTextModeSupport": {"valueSet": [1]}
    }}}});
    assert!(
        filtered(Some(caps), "completionItem/resolve", item)
            .get("insertTextMode")
            .is_none()
    );
}

#[test]
fn preferred_plaintext_markup_removes_commonmark_syntax() {
    let caps = json!({"textDocument": {
        "hover": {"contentFormat": ["plaintext", "markdown"]},
        "signatureHelp": {"signatureInformation": {"documentationFormat": ["plaintext", "markdown"]}},
        "completion": {"completionItem": {"documentationFormat": ["plaintext", "markdown"]}}
    }});
    let markup = json!({"kind": "markdown", "value": "**name** `value`"});
    let expected = json!({"kind": "plaintext", "value": "name value"});
    let hover = filtered(
        Some(caps.clone()),
        "textDocument/hover",
        json!({"contents": markup.clone()}),
    );
    assert_eq!(hover["contents"], expected);
    let item = filtered(
        Some(caps.clone()),
        "completionItem/resolve",
        json!({"documentation": markup.clone()}),
    );
    assert_eq!(item["documentation"], expected);
    let help = filtered(
        Some(caps),
        "textDocument/signatureHelp",
        json!({"signatures": [{"documentation": markup}]}),
    );
    assert_eq!(help["signatures"][0]["documentation"], expected);
}

#[test]
fn large_numeric_capability_sets_keep_distinct_supported_choices() {
    let filter = CapabilityFilter::new();
    let mut kinds = vec![Value::from(26); 10_000];
    kinds.extend([Value::from(5), Value::from(26), Value::from(u32::MAX)]);
    let mut operations = vec!["rename"; 10_000];
    operations.extend(["unknown", "create", "rename"]);
    filter.set_client(json!({"textDocument": {"documentSymbol": {"symbolKind": {"valueSet": kinds}}},
        "workspace": {"workspaceEdit": {"documentChanges": true, "resourceOperations": operations}}}));
    assert_eq!(
        filter.value_set(&["textDocument", "documentSymbol", "symbolKind"]),
        Some([Value::from(26), Value::from(5)].as_slice())
    );
    assert_eq!(filter.negotiated().resource_operations.len(), 2);
    assert!(filter.negotiated().takes_resource_operation("rename"));
    assert!(filter.negotiated().takes_resource_operation("create"));
    assert!(!filter.negotiated().takes_resource_operation("delete"));
}
