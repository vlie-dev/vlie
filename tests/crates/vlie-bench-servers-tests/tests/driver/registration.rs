// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a server offers, from `initialize` and from registrations
//! (REQ-3945, REQ-3990).

use std::time::Instant;

use serde_json::{Value, json};
use vlie_bench_harness::lsp_client::Message;
use vlie_bench_servers::servers::session::provider_options;
use vlie_bench_servers_tests::registration;

/// Each `ServerCapabilities` field and the request whose registration
/// offers it, as the LSP specification pairs them.
pub const REGISTRATIONS: &[(&str, &str)] = &[
    ("completionProvider", "textDocument/completion"),
    ("hoverProvider", "textDocument/hover"),
    ("signatureHelpProvider", "textDocument/signatureHelp"),
    ("declarationProvider", "textDocument/declaration"),
    ("definitionProvider", "textDocument/definition"),
    ("typeDefinitionProvider", "textDocument/typeDefinition"),
    ("implementationProvider", "textDocument/implementation"),
    ("referencesProvider", "textDocument/references"),
    (
        "documentHighlightProvider",
        "textDocument/documentHighlight",
    ),
    ("documentSymbolProvider", "textDocument/documentSymbol"),
    ("codeActionProvider", "textDocument/codeAction"),
    ("codeLensProvider", "textDocument/codeLens"),
    ("documentLinkProvider", "textDocument/documentLink"),
    ("documentFormattingProvider", "textDocument/formatting"),
    (
        "documentRangeFormattingProvider",
        "textDocument/rangeFormatting",
    ),
    (
        "documentOnTypeFormattingProvider",
        "textDocument/onTypeFormatting",
    ),
    ("renameProvider", "textDocument/rename"),
    ("foldingRangeProvider", "textDocument/foldingRange"),
    ("selectionRangeProvider", "textDocument/selectionRange"),
    (
        "linkedEditingRangeProvider",
        "textDocument/linkedEditingRange",
    ),
    ("callHierarchyProvider", "textDocument/prepareCallHierarchy"),
    ("typeHierarchyProvider", "textDocument/prepareTypeHierarchy"),
    ("semanticTokensProvider", "textDocument/semanticTokens"),
    ("inlayHintProvider", "textDocument/inlayHint"),
    ("inlineValueProvider", "textDocument/inlineValue"),
    ("diagnosticProvider", "textDocument/diagnostic"),
    ("workspaceSymbolProvider", "workspace/symbol"),
    ("textDocumentSync", "textDocument/didChange"),
];

fn message(value: Value) -> Message {
    let now = Instant::now();
    Message {
        value,
        first: now,
        last: now,
    }
}

#[test]
fn a_registration_of_its_request_offers_each_capability_and_no_other() {
    for (capability, method) in REGISTRATIONS {
        let registered = [registration(method, json!({"x": 1}))];
        for (other, _) in REGISTRATIONS {
            let options = provider_options(&json!({}), &registered, other);
            let expected = if other == capability {
                json!({"x": 1})
            } else {
                Value::Null
            };
            assert_eq!(options, expected, "{method} registered, {other} asked");
        }
    }
}

#[test]
fn an_advertised_value_offers_a_capability_unless_it_says_no() {
    let none = Value::Null;
    for (advertised, options) in [
        (json!({}), none.clone()),
        (json!({"p": null}), none.clone()),
        (json!({"p": false}), none.clone()),
        (json!({"p": 0}), none.clone()),
        (json!({"p": true}), json!({})),
        (json!({"p": 1}), json!({})),
        (json!({"p": 2}), json!({})),
        (json!({"p": "yes"}), json!({})),
        (json!({"p": []}), json!({})),
        (json!({"p": {}}), json!({})),
        (json!({"p": {"a": 1}}), json!({"a": 1})),
        (json!({"q": true}), none.clone()),
        (Value::Null, none),
    ] {
        assert_eq!(
            provider_options(&advertised, &[], "p"),
            options,
            "{advertised}"
        );
    }
}

/// A server that syncs with `None` (0) and registers `didChange` later
/// syncs after all.
#[test]
fn a_registration_offers_what_initialize_refused() {
    let registered = [registration(
        "textDocument/didChange",
        json!({"syncKind": 2}),
    )];
    for refused in [json!(0), json!(false), Value::Null] {
        let capabilities = json!({"textDocumentSync": refused});
        let options = provider_options(&capabilities, &registered, "textDocumentSync");
        assert_eq!(options, json!({"syncKind": 2}), "{capabilities}");
    }
}

#[test]
fn a_registration_without_options_offers_the_request() {
    for options in [Value::Null, json!(true), json!("x"), json!([1])] {
        let registered = [registration("textDocument/hover", options.clone())];
        let found = provider_options(&json!({}), &registered, "hoverProvider");
        assert_eq!(found, json!({}), "{options}");
    }
}

/// A later registration's options replace an earlier one's by key and
/// keep the rest, in the order the server sent them.
#[test]
fn registrations_are_laid_over_each_other_in_order() {
    let registered = [
        registration("textDocument/completion", json!({"a": 1, "b": 1})),
        registration("textDocument/completion", json!({"b": 2, "c": 2})),
    ];
    let capabilities = json!({"completionProvider": {"a": 0, "z": 0}});
    let options = provider_options(&capabilities, &registered, "completionProvider");
    assert_eq!(options, json!({"a": 1, "b": 2, "c": 2, "z": 0}));
}

/// One request's registration covers the methods below it, such as the
/// full and range forms of semantic tokens.
#[test]
fn a_registration_of_a_sub_method_offers_the_request() {
    let registered = [registration("textDocument/semanticTokens/full", json!({}))];
    let options = provider_options(&json!({}), &registered, "semanticTokensProvider");
    assert_eq!(options, json!({}));
    let shorter = [registration("textDocument/semantic", json!({}))];
    let options = provider_options(&json!({}), &shorter, "semanticTokensProvider");
    assert_eq!(options, Value::Null);
}

#[test]
fn one_message_may_register_several_requests() {
    let both = [message(json!({
        "method": "client/registerCapability",
        "params": {"registrations": [
            {"id": "1", "method": "textDocument/hover"},
            {"id": "2", "method": "textDocument/rename",
             "registerOptions": {"prepareProvider": true}},
        ]},
    }))];
    assert_eq!(
        provider_options(&json!({}), &both, "hoverProvider"),
        json!({})
    );
    assert_eq!(
        provider_options(&json!({}), &both, "renameProvider"),
        json!({"prepareProvider": true})
    );
}

#[test]
fn a_message_that_registers_nothing_offers_nothing() {
    for value in [
        json!({"method": "window/logMessage", "params": {"registrations": [
            {"method": "textDocument/hover"}]}}),
        json!({"method": "client/unregisterCapability", "params": {"unregisterations": [
            {"method": "textDocument/hover"}]}}),
        json!({"method": "client/registerCapability"}),
        json!({"method": "client/registerCapability", "params": {"registrations": {}}}),
        json!({"method": "client/registerCapability", "params": {"registrations": [{}]}}),
        json!({"method": "client/registerCapability",
            "params": {"registrations": [{"method": 3}]}}),
    ] {
        let messages = [message(value.clone())];
        let options = provider_options(&json!({}), &messages, "hoverProvider");
        assert_eq!(options, Value::Null, "{value}");
    }
}

/// A name that is no capability is offered only as advertised.
#[test]
fn a_registration_cannot_offer_an_unknown_capability() {
    let registered = [registration("textDocument/hover", json!({}))];
    let options = provider_options(&json!({}), &registered, "monikerProvider");
    assert_eq!(options, Value::Null);
    let options = provider_options(
        &json!({"monikerProvider": true}),
        &registered,
        "monikerProvider",
    );
    assert_eq!(options, json!({}));
}
