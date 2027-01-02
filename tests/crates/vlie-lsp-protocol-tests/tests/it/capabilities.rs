// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The filter between the server's messages and a client's capabilities:
//! diagnostics, markup, code actions and workspace edits.

use serde_json::{Value, json};
use vlie_lsp_protocol::capabilities::CapabilityFilter;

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

    // Markdown, and kinds past the 3.0 baseline.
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
fn resolved_actions_filter_diagnostics_and_preference_like_offered_actions() {
    let capabilities = json!({"textDocument": {"codeAction": {
        "codeActionLiteralSupport": {}, "dataSupport": true
    }}});
    let action = json!({"title": "fix", "isPreferred": true, "data": 1,
        "diagnostics": [{"message": {"kind": "markdown", "value": "text"}, "tags": [1]}]});
    let offered = filtered(
        Some(capabilities.clone()),
        "textDocument/codeAction",
        json!([action]),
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
        json!({"contents": markup}),
    );
    assert_eq!(hover["contents"], expected);
    let item = filtered(
        Some(caps.clone()),
        "completionItem/resolve",
        json!({"documentation": markup}),
    );
    assert_eq!(item["documentation"], expected);
    let help = filtered(
        Some(caps),
        "textDocument/signatureHelp",
        json!({"signatures": [{"documentation": markup}]}),
    );
    assert_eq!(help["signatures"][0]["documentation"], expected);
}

/// The two ways a client gets diagnostics, each with the method that carries
/// them, the capability that gates them and a message that holds `diagnostic`.
fn deliveries(diagnostic: &Value) -> [(&'static str, &'static str, Value); 2] {
    [
        (
            "textDocument/publishDiagnostics",
            "publishDiagnostics",
            json!({"uri": "u", "diagnostics": [diagnostic]}),
        ),
        (
            "textDocument/diagnostic",
            "diagnostic",
            json!({"kind": "full", "items": [diagnostic]}),
        ),
    ]
}

/// Each optional property of a diagnostic has a capability of its own, which
/// push and pull declare apart.
#[test]
fn a_diagnostic_property_needs_the_capability_of_its_delivery() {
    let full = json!({
        "message": "m", "relatedInformation": [{"message": "r"}], "tags": [1],
        "codeDescription": {"href": "h"}, "data": {"partial": true}
    });
    for (method, scope, message) in deliveries(&full) {
        let shown = |capabilities: Value| {
            let shown = filtered(Some(capabilities), method, message.clone());
            let list = if scope == "diagnostic" {
                "items"
            } else {
                "diagnostics"
            };
            shown[list][0].clone()
        };
        let other_scope = if scope == "diagnostic" {
            "publishDiagnostics"
        } else {
            "diagnostic"
        };
        for (capability, value, property) in [
            ("relatedInformation", json!(true), "relatedInformation"),
            ("codeDescriptionSupport", json!(true), "codeDescription"),
            ("dataSupport", json!(true), "data"),
            ("tagSupport", json!({"valueSet": [1]}), "tags"),
        ] {
            assert_eq!(
                shown(json!({"textDocument": {scope: {capability: value}}})),
                json!({"message": "m", property: full[property]}),
                "{scope}.{capability}"
            );
            assert_eq!(
                shown(json!({"textDocument": {other_scope: {capability: value}}})),
                json!({"message": "m"}),
                "{other_scope}.{capability} for {scope}"
            );
        }
    }
}

/// A tag the client doesn't list goes, and with the last one the property.
#[test]
fn a_diagnostic_keeps_the_tags_the_client_lists() {
    for (listed, tags, kept) in [
        (json!([1, 2]), json!([2, 1]), json!([2, 1])),
        (json!([2]), json!([1, 2]), json!([2])),
        (json!([2]), json!([1]), Value::Null),
        (json!([]), json!([1]), Value::Null),
        // 3 is no `DiagnosticTag`, whoever lists it.
        (json!([3]), json!([1, 3]), Value::Null),
        (json!("all"), json!([1]), Value::Null),
    ] {
        let capabilities = json!({"textDocument": {
            "publishDiagnostics": {"tagSupport": {"valueSet": listed}}
        }});
        let shown = filtered(
            Some(capabilities),
            "textDocument/publishDiagnostics",
            json!({"diagnostics": [{"message": "m", "tags": tags}]}),
        );
        assert_eq!(shown["diagnostics"][0]["tags"], kept, "{tags} for {listed}");
    }
}

#[test]
fn published_diagnostics_name_their_version_only_with_version_support() {
    let message = json!({"uri": "u", "version": 3, "diagnostics": []});
    let declares = |support: bool| json!({"textDocument": {"publishDiagnostics": {"versionSupport": support}}});
    let method = "textDocument/publishDiagnostics";
    assert_eq!(
        filtered(Some(declares(true)), method, message.clone()),
        message
    );
    for capabilities in [None, Some(declares(false))] {
        assert_eq!(
            filtered(capabilities, method, message.clone()),
            json!({"uri": "u", "diagnostics": []})
        );
    }
}

/// The reports of related documents need `relatedDocumentSupport`. An empty
/// map of them says nothing and goes.
#[test]
fn related_documents_need_their_capability() {
    let report = json!({"kind": "full", "items": [], "relatedDocuments": {
        "file:///B.java": {"kind": "full", "items": [{"message": "m", "data": 1}]},
        "file:///C.java": {"kind": "unchanged", "resultId": "7"}
    }});
    let declares = |support: bool| {
        Some(json!({"textDocument": {"diagnostic": {"relatedDocumentSupport": support}}}))
    };
    let method = "textDocument/diagnostic";
    let bare = json!({"kind": "full", "items": []});
    assert_eq!(filtered(declares(false), method, report.clone()), bare);
    assert_eq!(
        filtered(declares(true), method, report),
        json!({"kind": "full", "items": [], "relatedDocuments": {
            "file:///B.java": {"kind": "full", "items": [{"message": "m"}]},
            "file:///C.java": {"kind": "unchanged", "resultId": "7"}
        }})
    );
    let empty = json!({"kind": "full", "items": [], "relatedDocuments": {}});
    assert_eq!(filtered(declares(true), method, empty), bare);
}

/// A report without items, and a method with no gated form, pass unchanged.
#[test]
fn messages_without_gated_forms_pass_unchanged() {
    let gated = json!({"version": 1, "deprecated": true, "data": 1, "tags": [1]});
    for (method, message) in [
        ("textDocument/references", gated.clone()),
        ("window/logMessage", gated),
        (
            "textDocument/diagnostic",
            json!({"kind": "unchanged", "resultId": "1"}),
        ),
        (
            "workspace/diagnostic",
            json!({"items": [{"kind": "unchanged", "uri": "u", "resultId": "1"}]}),
        ),
        ("textDocument/publishDiagnostics", json!([1])),
        ("textDocument/hover", Value::Null),
        ("textDocument/signatureHelp", Value::Null),
        ("textDocument/inlayHint", Value::Null),
        ("textDocument/documentSymbol", Value::Null),
        ("textDocument/codeAction", Value::Null),
        ("codeAction/resolve", Value::Null),
        ("completionItem/resolve", Value::Null),
        ("textDocument/rename", Value::Null),
        ("workspace/applyEdit", json!({"label": "x"})),
    ] {
        assert_eq!(filtered(None, method, message.clone()), message, "{method}");
    }
}

/// A client lists the markup it takes in the order it prefers. The first
/// format of the two that the protocol knows decides, and no list means plain
/// text.
#[test]
fn the_first_known_markup_format_decides() {
    let markdown = json!({"kind": "markdown", "value": "*x*"});
    let plain = json!({"kind": "plaintext", "value": "x"});
    for (formats, reads_markdown) in [
        (json!(["markdown"]), true),
        (json!(["markdown", "plaintext"]), true),
        (json!(["html", 1, "markdown"]), true),
        (json!(["plaintext", "markdown"]), false),
        (json!(["html"]), false),
        (json!([]), false),
        (json!("markdown"), false),
    ] {
        let expected = if reads_markdown { &markdown } else { &plain };
        let capabilities = json!({"textDocument": {
            "hover": {"contentFormat": formats},
            "signatureHelp": {"signatureInformation": {"documentationFormat": formats}},
            "completion": {"completionItem": {"documentationFormat": formats}}
        }});
        let shown = |method, message| filtered(Some(capabilities.clone()), method, message);
        let hover = shown("textDocument/hover", json!({"contents": markdown}));
        assert_eq!(hover["contents"], *expected, "hover: {formats}");
        let item = shown("completionItem/resolve", json!({"documentation": markdown}));
        assert_eq!(item["documentation"], *expected, "completion: {formats}");
        let help = shown(
            "textDocument/signatureHelp",
            json!({"signatures": [
                {"documentation": markdown, "parameters": [{"documentation": markdown}]}
            ]}),
        );
        let signature = &help["signatures"][0];
        assert_eq!(
            signature["documentation"], *expected,
            "signature: {formats}"
        );
        assert_eq!(
            signature["parameters"][0]["documentation"], *expected,
            "parameter: {formats}"
        );
        let hints = shown("textDocument/inlayHint", json!([{"tooltip": markdown}]));
        assert_eq!(hints[0]["tooltip"], *expected, "hint: {formats}");
        let hint = shown("inlayHint/resolve", json!({"tooltip": markdown}));
        assert_eq!(hint["tooltip"], *expected, "resolved hint: {formats}");
    }
}

/// Text that is plain already, as a string or as marked up plain text, isn't
/// read as Markdown.
#[test]
fn plain_documentation_keeps_its_characters() {
    for plain in [json!("*x*"), json!({"kind": "plaintext", "value": "*x*"})] {
        for (method, message) in [
            ("textDocument/hover", json!({"contents": plain})),
            ("completionItem/resolve", json!({"documentation": plain})),
            ("inlayHint/resolve", json!({"tooltip": plain})),
        ] {
            assert_eq!(filtered(None, method, message.clone()), message, "{method}");
        }
    }
}

/// A client without action literals gets commands: the ones the answer holds
/// and those of its actions. An action with no command has no such form.
#[test]
fn actions_become_commands_without_literal_support() {
    let command = json!({"title": "run", "command": "vlie.run", "arguments": [1]});
    let actions = json!([
        command,
        {"title": "both", "edit": {}, "command": {"title": "b", "command": "vlie.b"}},
        {"title": "edit only", "edit": {}},
        {"title": "no command", "command": null}
    ]);
    assert_eq!(
        filtered(None, "textDocument/codeAction", actions),
        json!([command, {"title": "b", "command": "vlie.b"}])
    );
}

/// `isPreferred` and `data` have a capability each.
#[test]
fn an_action_property_needs_its_own_capability() {
    let full = json!({"title": "t", "isPreferred": true, "data": 1});
    for (capability, property) in [
        ("isPreferredSupport", "isPreferred"),
        ("dataSupport", "data"),
    ] {
        let capabilities = json!({"textDocument": {"codeAction": {
            "codeActionLiteralSupport": {}, capability: true
        }}});
        let expected = json!({"title": "t", property: full[property]});
        let offered = filtered(
            Some(capabilities.clone()),
            "textDocument/codeAction",
            json!([full]),
        );
        assert_eq!(offered[0], expected, "{capability}");
        let resolved = filtered(Some(capabilities), "codeAction/resolve", full.clone());
        assert_eq!(resolved, expected, "{capability}");
    }
}

/// An edit's document changes, in the older form that names no version.
/// Operations on whole files have no such form, several changes of one
/// document add up, and what the edit says in the older form stays.
#[test]
fn document_changes_convert_to_changes_by_document() {
    let edit = json!({
        "changes": {"file:///A.java": [{"newText": "1"}], "file:///C.java": [{"newText": "c"}]},
        "documentChanges": [
            {"textDocument": {"uri": "file:///A.java", "version": 1}, "edits": [{"newText": "2"}]},
            {"kind": "rename", "oldUri": "file:///A.java", "newUri": "file:///B.java"},
            {"textDocument": {"uri": "file:///B.java", "version": null}, "edits": []},
            {"textDocument": {"uri": "file:///A.java", "version": 1},
                "edits": [{"newText": "3"}, {"newText": "4"}]}
        ]
    });
    let converted = json!({"changes": {
        "file:///A.java": [{"newText": "1"}, {"newText": "2"}, {"newText": "3"}, {"newText": "4"}],
        "file:///B.java": [],
        "file:///C.java": [{"newText": "c"}]
    }});
    let takes = json!({
        "textDocument": {"codeAction": {"codeActionLiteralSupport": {}}},
        "workspace": {"workspaceEdit": {"documentChanges": true}}
    });
    let lacks = json!({"textDocument": {"codeAction": {"codeActionLiteralSupport": {}}}});
    for (method, wrap) in [
        ("textDocument/rename", None),
        ("workspace/willCreateFiles", None),
        ("workspace/willRenameFiles", None),
        ("workspace/willDeleteFiles", None),
        ("workspace/applyEdit", Some("edit")),
        ("codeAction/resolve", Some("edit")),
    ] {
        let message = |edit: &Value| match wrap {
            Some(key) => json!({key: edit}),
            None => edit.clone(),
        };
        assert_eq!(
            filtered(Some(lacks.clone()), method, message(&edit)),
            message(&converted),
            "{method}"
        );
        assert_eq!(
            filtered(Some(takes.clone()), method, message(&edit)),
            message(&edit),
            "{method}"
        );
    }
    let older = json!({"changes": {"file:///A.java": [{"newText": "1"}]}});
    assert_eq!(
        filtered(Some(lacks), "textDocument/rename", older.clone()),
        older
    );
}
