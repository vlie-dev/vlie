// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

// LSP capability names, registration methods and provider properties.
// Lexical features are advertised at initialize for every client.
const PROVIDERS: &[(&str, &str, &str, bool)] = &[
    (
        "foldingRange",
        "textDocument/foldingRange",
        "foldingRangeProvider",
        false,
    ),
    (
        "selectionRange",
        "textDocument/selectionRange",
        "selectionRangeProvider",
        false,
    ),
    (
        "documentLink",
        "textDocument/documentLink",
        "documentLinkProvider",
        false,
    ),
    (
        "formatting",
        "textDocument/formatting",
        "documentFormattingProvider",
        false,
    ),
    (
        "rangeFormatting",
        "textDocument/rangeFormatting",
        "documentRangeFormattingProvider",
        false,
    ),
    (
        "onTypeFormatting",
        "textDocument/onTypeFormatting",
        "documentOnTypeFormattingProvider",
        false,
    ),
    (
        "linkedEditingRange",
        "textDocument/linkedEditingRange",
        "linkedEditingRangeProvider",
        false,
    ),
    (
        "documentHighlight",
        "textDocument/documentHighlight",
        "documentHighlightProvider",
        true,
    ),
    (
        "documentSymbol",
        "textDocument/documentSymbol",
        "documentSymbolProvider",
        true,
    ),
    (
        "definition",
        "textDocument/definition",
        "definitionProvider",
        true,
    ),
    (
        "references",
        "textDocument/references",
        "referencesProvider",
        true,
    ),
    (
        "semanticTokens",
        "textDocument/semanticTokens",
        "semanticTokensProvider",
        true,
    ),
    (
        "inlayHint",
        "textDocument/inlayHint",
        "inlayHintProvider",
        true,
    ),
    (
        "codeLens",
        "textDocument/codeLens",
        "codeLensProvider",
        true,
    ),
    (
        "colorProvider",
        "textDocument/documentColor",
        "colorProvider",
        true,
    ),
    (
        "inlineValue",
        "textDocument/inlineValue",
        "inlineValueProvider",
        true,
    ),
    (
        "inlineCompletion",
        "textDocument/inlineCompletion",
        "inlineCompletionProvider",
        true,
    ),
    (
        "completion",
        "textDocument/completion",
        "completionProvider",
        true,
    ),
    ("rename", "textDocument/rename", "renameProvider", true),
    ("hover", "textDocument/hover", "hoverProvider", true),
    (
        "signatureHelp",
        "textDocument/signatureHelp",
        "signatureHelpProvider",
        true,
    ),
    (
        "symbol",
        "workspace/symbol",
        "workspaceSymbolProvider",
        true,
    ),
    (
        "typeDefinition",
        "textDocument/typeDefinition",
        "typeDefinitionProvider",
        true,
    ),
    (
        "implementation",
        "textDocument/implementation",
        "implementationProvider",
        true,
    ),
    (
        "declaration",
        "textDocument/declaration",
        "declarationProvider",
        true,
    ),
    (
        "typeHierarchy",
        "textDocument/prepareTypeHierarchy",
        "typeHierarchyProvider",
        true,
    ),
    (
        "callHierarchy",
        "textDocument/prepareCallHierarchy",
        "callHierarchyProvider",
        true,
    ),
    ("moniker", "textDocument/moniker", "monikerProvider", true),
    (
        "codeAction",
        "textDocument/codeAction",
        "codeActionProvider",
        true,
    ),
    (
        "diagnostic",
        "textDocument/diagnostic",
        "diagnosticProvider",
        true,
    ),
];

fn initialize_params(dynamic: bool) -> Value {
    let mut documents = serde_json::Map::new();
    for &(name, method, _, _) in PROVIDERS {
        if method.starts_with("textDocument/") {
            documents.insert(name.to_owned(), json!({"dynamicRegistration": dynamic}));
        }
    }
    documents.insert("semanticTokens".to_owned(), json!({
        "dynamicRegistration": dynamic, "requests": {"range": true, "full": {"delta": true}},
        "tokenTypes": ["class", "keyword"], "tokenModifiers": ["declaration"], "formats": ["relative"]
    }));
    documents.insert("codeAction".to_owned(), json!({
        "dynamicRegistration": dynamic, "codeActionLiteralSupport": {"codeActionKind": {"valueSet": ["quickfix"]}},
        "documentationSupport": true
    }));
    documents.insert(
        "rename".to_owned(),
        json!({"dynamicRegistration": dynamic, "prepareSupport": true}),
    );
    json!({"processId": null, "rootUri": null, "trace": "messages", "capabilities": {
        "textDocument": documents, "workspace": {"symbol": {"dynamicRegistration": dynamic}},
        "general": {"positionEncodings": ["utf-16", "utf-8"]}, "experimental": {"unrecognized": true}
    }})
}

#[tokio::test]
async fn review_every_provider_registers_once_with_the_same_wire_options() {
    let mut static_wire = super::serve(|_| {});
    static_wire
        .send_request(1, "initialize", initialize_params(false))
        .await;
    let static_answer = static_wire.response(1).await;
    drop(static_wire);
    let caps = &static_answer["result"]["capabilities"];
    assert_eq!(
        static_answer["result"]["serverInfo"],
        json!({"name": "vlie", "version": env!("CARGO_PKG_VERSION")})
    );
    assert_eq!(caps["positionEncoding"], "utf-8");
    let advertised = caps.as_object().unwrap().keys();
    let mut advertised: Vec<&str> = advertised
        .map(String::as_str)
        .filter(|key| key.ends_with("Provider") && *key != "executeCommandProvider")
        .collect();
    let mut expected: Vec<&str> = PROVIDERS.iter().map(|provider| provider.2).collect();
    advertised.sort_unstable();
    expected.sort_unstable();
    assert_eq!(advertised, expected);
    for &(_, _, provider, _) in PROVIDERS {
        assert!(caps.get(provider).is_some(), "{provider}: {static_answer}");
    }
    assert_eq!(
        caps["documentLinkProvider"],
        json!({"resolveProvider": true})
    );
    assert_eq!(
        caps["documentRangeFormattingProvider"],
        json!({"rangesSupport": true})
    );
    assert_eq!(
        caps["documentOnTypeFormattingProvider"],
        json!({"firstTriggerCharacter": "\n", "moreTriggerCharacter": ["}"]})
    );
    assert_eq!(
        caps["completionProvider"],
        json!({"triggerCharacters": [".", ":", "@"], "resolveProvider": true})
    );
    assert_eq!(
        caps["signatureHelpProvider"],
        json!({"triggerCharacters": ["(", ","], "retriggerCharacters": [","]})
    );
    assert_eq!(caps["renameProvider"], json!({"prepareProvider": true}));
    assert_eq!(caps["inlayHintProvider"], json!({"resolveProvider": true}));
    assert_eq!(caps["codeLensProvider"], json!({"resolveProvider": true}));
    assert_eq!(
        caps["diagnosticProvider"],
        json!({"identifier": "vlie", "interFileDependencies": true, "workspaceDiagnostics": true})
    );
    assert_eq!(
        caps["semanticTokensProvider"]["full"],
        json!({"delta": true})
    );
    assert_eq!(caps["semanticTokensProvider"]["range"], true);
    let legend = &caps["semanticTokensProvider"]["legend"];
    assert!(
        legend["tokenTypes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|kind| kind == "label")
    );
    assert!(
        legend["tokenModifiers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|kind| kind == "declaration")
    );
    let action = &caps["codeActionProvider"];
    let kinds = action["codeActionKinds"].as_array().unwrap();
    let docs = action["documentation"].as_array().unwrap();
    assert_eq!(action["resolveProvider"], true);
    assert_eq!(kinds.len(), docs.len());
    for (kind, doc) in kinds.iter().zip(docs) {
        assert_eq!(doc["kind"], *kind);
        assert_eq!(doc["command"]["command"], "vlie.explainActionKind");
        assert_eq!(doc["command"]["arguments"], json!([kind]));
    }
    assert!(caps.get("notebookDocumentSync").is_none());

    let mut wire = super::serve(|_| {});
    wire.send_request(1, "initialize", initialize_params(true))
        .await;
    let result = wire.response(1).await;
    let dynamic_caps = &result["result"]["capabilities"];
    for &(_, _, provider, dynamic) in PROVIDERS {
        if dynamic {
            assert!(dynamic_caps.get(provider).is_none(), "{provider}: {result}");
        } else {
            assert_eq!(dynamic_caps[provider], caps[provider]);
        }
    }
    wire.notify("initialized", json!({})).await;
    let mut remaining: rustc_hash::FxHashMap<_, _> = PROVIDERS
        .iter()
        .filter(|entry| entry.3)
        .map(|&(_, method, provider, _)| (method, provider))
        .collect();
    let mut refused = false;
    while !remaining.is_empty() {
        let message = wire
            .until(|message| message["method"] == "client/registerCapability")
            .await;
        for registration in message["params"]["registrations"].as_array().unwrap() {
            let method = registration["method"].as_str().unwrap();
            let provider = remaining
                .remove(method)
                .unwrap_or_else(|| panic!("duplicate/unexpected {registration}"));
            assert_eq!(registration["id"], format!("vlie:{method}"));
            let mut options = registration["registerOptions"].as_object().unwrap().clone();
            let selector = options.remove("documentSelector");
            if method.starts_with("textDocument/") {
                assert_eq!(
                    selector,
                    Some(
                        json!([{"language": "java"}, {"language": "kotlin"}, {"scheme": "file", "pattern": "**/*.{java,kt,kts}"}])
                    )
                );
            } else {
                assert!(selector.is_none());
            }
            assert_eq!(
                Value::Object(options),
                if caps[provider] == true {
                    json!({})
                } else {
                    caps[provider].clone()
                },
                "{method}"
            );
        }
        if refused {
            wire.send(json!({"jsonrpc": "2.0", "id": message["id"], "result": null}))
                .await;
        } else {
            // A failed registration cannot prevent later levels.
            wire.send(json!({"jsonrpc": "2.0", "id": message["id"], "error": {"code": -32603, "message": "refused"}})).await;
            refused = true;
        }
    }
    wire.until(|message| {
        message["method"] == "$/logTrace"
            && message["params"]["message"]
                .as_str()
                .is_some_and(|text| text.starts_with("indexed "))
    })
    .await;
    wire.send_request(2, "vlie/metrics", Value::Null).await;
    let answer = wire.response(2).await;
    assert_eq!(answer["result"]["availability"], "FullSemantic", "{answer}");
    assert!(
        !wire
            .seen()
            .iter()
            .any(|m| m["method"] == "client/registerCapability")
    );
}

#[tokio::test]
async fn review_initialize_position_encodings_and_optional_progress_token() {
    let encodings = [
        (None, "utf-16"),
        (Some(json!([])), "utf-16"),
        (Some(json!(["custom-encoding"])), "utf-16"),
        (Some(json!(["utf-16"])), "utf-16"),
        (Some(json!(["utf-16", "utf-32"])), "utf-32"),
        (Some(json!(["utf-32", "utf-8", "utf-16"])), "utf-8"),
    ];
    for (offered, expected) in encodings {
        let mut capabilities = json!({});
        if let Some(offered) = offered {
            capabilities["general"] = json!({"positionEncodings": offered});
        }
        let mut wire = super::serve(|_| {});
        wire.send_request(
            1,
            "initialize",
            json!({"processId": null, "rootUri": null,
                "capabilities": capabilities, "trace": "messages", "workDoneToken": "init-progress"
            }),
        )
        .await;
        let response = wire.response(1).await;
        assert_eq!(
            response["result"]["capabilities"]["positionEncoding"], expected,
            "{response}"
        );
        assert!(
            !wire
                .seen()
                .iter()
                .any(|message| message["method"] == "$/progress")
        );
        wire.notify("initialized", json!({})).await;
        wire.until(|message| {
            message["method"] == "$/logTrace"
                && message["params"]["message"]
                    .as_str()
                    .is_some_and(|text| text.starts_with("indexed "))
        })
        .await;
        assert!(!wire.seen().iter().any(|message| matches!(
            message["method"].as_str(),
            Some("$/progress" | "window/workDoneProgress/create")
        )));
    }
}
