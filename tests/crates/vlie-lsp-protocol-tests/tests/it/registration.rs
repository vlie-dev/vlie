// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How each feature reaches a client: in the `initialize` result, or in a
//! registration sent at the feature's availability level.

use gen_lsp_types::{Registration, ServerCapabilities};
use serde_json::{Value, json};
use vlie_lsp_protocol::capabilities::CapabilityFilter;
use vlie_lsp_protocol::registration::{
    DIAGNOSTIC_IDENTIFIER, EXPLAIN_KIND, Registrations, minimum_execution_level,
};
use vlie_salsa::AvailabilityLevel::{self, FullSemantic, FullyParsed, Lexical, OpenFilesParsed};

/// The action kinds the server offers in these tests.
const KINDS: [&str; 2] = ["quickfix", "refactor.extract"];

/// A method, the `textDocument` or `workspace` property of the client
/// capability that decides how it registers, its level and its provider
/// property. The levels are those of the LSP server specification's table.
type Row = (&'static str, &'static str, AvailabilityLevel, &'static str);

const FEATURES: [Row; 30] = [
    (
        "textDocument/foldingRange",
        "foldingRange",
        Lexical,
        "foldingRangeProvider",
    ),
    (
        "textDocument/selectionRange",
        "selectionRange",
        Lexical,
        "selectionRangeProvider",
    ),
    (
        "textDocument/documentLink",
        "documentLink",
        Lexical,
        "documentLinkProvider",
    ),
    (
        "textDocument/formatting",
        "formatting",
        Lexical,
        "documentFormattingProvider",
    ),
    (
        "textDocument/rangeFormatting",
        "rangeFormatting",
        Lexical,
        "documentRangeFormattingProvider",
    ),
    (
        "textDocument/onTypeFormatting",
        "onTypeFormatting",
        Lexical,
        "documentOnTypeFormattingProvider",
    ),
    (
        "textDocument/linkedEditingRange",
        "linkedEditingRange",
        Lexical,
        "linkedEditingRangeProvider",
    ),
    (
        "textDocument/documentHighlight",
        "documentHighlight",
        FullSemantic,
        "documentHighlightProvider",
    ),
    (
        "textDocument/documentSymbol",
        "documentSymbol",
        FullyParsed,
        "documentSymbolProvider",
    ),
    (
        "textDocument/definition",
        "definition",
        FullyParsed,
        "definitionProvider",
    ),
    (
        "textDocument/references",
        "references",
        FullSemantic,
        "referencesProvider",
    ),
    (
        "textDocument/semanticTokens",
        "semanticTokens",
        OpenFilesParsed,
        "semanticTokensProvider",
    ),
    (
        "textDocument/inlayHint",
        "inlayHint",
        FullSemantic,
        "inlayHintProvider",
    ),
    (
        "textDocument/codeLens",
        "codeLens",
        FullSemantic,
        "codeLensProvider",
    ),
    (
        "textDocument/documentColor",
        "colorProvider",
        FullSemantic,
        "colorProvider",
    ),
    (
        "textDocument/inlineValue",
        "inlineValue",
        FullSemantic,
        "inlineValueProvider",
    ),
    (
        "textDocument/inlineCompletion",
        "inlineCompletion",
        FullSemantic,
        "inlineCompletionProvider",
    ),
    (
        "textDocument/completion",
        "completion",
        FullSemantic,
        "completionProvider",
    ),
    (
        "textDocument/rename",
        "rename",
        FullSemantic,
        "renameProvider",
    ),
    (
        "textDocument/hover",
        "hover",
        OpenFilesParsed,
        "hoverProvider",
    ),
    (
        "textDocument/signatureHelp",
        "signatureHelp",
        OpenFilesParsed,
        "signatureHelpProvider",
    ),
    (
        "workspace/symbol",
        "symbol",
        FullyParsed,
        "workspaceSymbolProvider",
    ),
    (
        "textDocument/typeDefinition",
        "typeDefinition",
        FullSemantic,
        "typeDefinitionProvider",
    ),
    (
        "textDocument/implementation",
        "implementation",
        FullyParsed,
        "implementationProvider",
    ),
    (
        "textDocument/declaration",
        "declaration",
        FullyParsed,
        "declarationProvider",
    ),
    (
        "textDocument/prepareTypeHierarchy",
        "typeHierarchy",
        FullyParsed,
        "typeHierarchyProvider",
    ),
    (
        "textDocument/prepareCallHierarchy",
        "callHierarchy",
        FullSemantic,
        "callHierarchyProvider",
    ),
    (
        "textDocument/moniker",
        "moniker",
        FullyParsed,
        "monikerProvider",
    ),
    (
        "textDocument/codeAction",
        "codeAction",
        FullSemantic,
        "codeActionProvider",
    ),
    (
        "textDocument/diagnostic",
        "diagnostic",
        FullSemantic,
        "diagnosticProvider",
    ),
];

/// The registrations for a client that declares `capabilities`, and the
/// providers it finds in the `initialize` result.
fn initialized(capabilities: Value) -> (Registrations, Value) {
    let filter = CapabilityFilter::new();
    filter.set_client(capabilities);
    let mut registrations = Registrations::default();
    let mut server = ServerCapabilities::default();
    registrations.initialize(&KINDS, &filter, &mut server);
    (registrations, serde_json::to_value(server).unwrap())
}

/// What a client declares to register the feature of `row` dynamically.
fn registers(row: &Row) -> Value {
    let scope = row.0.split('/').next().unwrap();
    json!({scope: {row.1: {"dynamicRegistration": true}}})
}

/// A client that registers every feature dynamically and takes the full form
/// of each one's options.
fn registers_all() -> Value {
    let mut capabilities = json!({});
    for row in &FEATURES {
        let scope = row.0.split('/').next().unwrap();
        capabilities[scope][row.1] = json!({"dynamicRegistration": true});
    }
    let document = &mut capabilities["textDocument"];
    document["rename"]["prepareSupport"] = json!(true);
    document["codeAction"]["codeActionLiteralSupport"] = json!({});
    document["codeAction"]["documentationSupport"] = json!(true);
    capabilities
}

fn methods(registrations: &[Registration]) -> Vec<&str> {
    registrations.iter().map(|r| r.method.as_str()).collect()
}

fn options(registration: &Registration) -> &Value {
    registration.register_options.as_ref().unwrap()
}

/// A client without dynamic registration finds every feature in the
/// `initialize` result, and nothing is registered later.
#[test]
fn a_static_client_gets_every_capability_at_initialize() {
    let (mut registrations, advertised) = initialized(json!({}));
    for (method, _, _, provider) in FEATURES {
        assert!(!advertised[provider].is_null(), "{method} isn't advertised");
    }
    assert_eq!(advertised.as_object().unwrap().len(), FEATURES.len());
    assert!(registrations.due(FullSemantic).is_empty());
}

/// One client capability moves one feature from the `initialize` result to a
/// registration, except a `Lexical` one, which answers from the start.
#[test]
fn dynamic_registration_is_scoped_to_the_actual_feature_path() {
    for row in &FEATURES {
        let (method, _, level, provider) = *row;
        let (mut registrations, advertised) = initialized(registers(row));
        let due = registrations.due(FullSemantic);
        if level == Lexical {
            assert!(due.is_empty(), "{method}");
            assert!(!advertised[provider].is_null(), "{method}");
        } else {
            assert_eq!(methods(&due), [method]);
            assert_eq!(due[0].id, format!("vlie:{method}"));
            assert!(advertised[provider].is_null(), "{method}");
            let others = advertised.as_object().unwrap().len();
            assert_eq!(others, FEATURES.len() - 1, "{method}");
        }
    }
}

#[test]
fn a_declined_or_misplaced_dynamic_registration_stays_static() {
    for capabilities in [
        json!({"textDocument": {"hover": {"dynamicRegistration": false}}}),
        json!({"textDocument": {"hover": {"dynamicRegistration": "true"}}}),
        json!({"textDocument": {"dynamicRegistration": true}}),
        json!({"textDocument": {"documentColor": {"dynamicRegistration": true}}}),
        json!({"textDocument": {"symbol": {"dynamicRegistration": true}}}),
        json!({"workspace": {"hover": {"dynamicRegistration": true}}}),
    ] {
        let (mut registrations, _) = initialized(capabilities.clone());
        assert!(registrations.due(FullSemantic).is_empty(), "{capabilities}");
    }
}

/// A dynamic client gets each capability when its level is reached, no
/// earlier, and only once.
#[test]
fn a_dynamic_client_gets_a_capability_at_its_level() {
    let (mut registrations, _) = initialized(registers_all());
    for level in [Lexical, OpenFilesParsed, FullyParsed, FullSemantic] {
        let expected: Vec<&str> = FEATURES
            .iter()
            .filter(|row| row.2 == level && level != Lexical)
            .map(|row| row.0)
            .collect();
        assert_eq!(methods(&registrations.due(level)), expected, "{level:?}");
        assert!(registrations.due(level).is_empty(), "{level:?} again");
    }
}

/// A server that reaches a late level at once registers the earlier levels'
/// features with it.
#[test]
fn a_later_level_brings_the_features_of_the_levels_before_it() {
    let (mut registrations, _) = initialized(registers_all());
    let due = registrations.due(FullyParsed);
    let early: Vec<&str> = FEATURES
        .iter()
        .filter(|row| matches!(row.2, OpenFilesParsed | FullyParsed))
        .map(|row| row.0)
        .collect();
    assert_eq!(methods(&due), early);
}

/// A repeated `initialize` starts over, with nothing left from the client
/// before.
#[test]
fn initializing_again_forgets_the_pending_registrations() {
    let (mut registrations, _) = initialized(registers_all());
    registrations.initialize(
        &KINDS,
        &CapabilityFilter::new(),
        &mut ServerCapabilities::default(),
    );
    assert!(registrations.due(FullSemantic).is_empty());
}

/// What the caller advertised before the features stays.
#[test]
fn initialize_keeps_the_capabilities_already_set() {
    let mut server = ServerCapabilities {
        position_encoding: Some(gen_lsp_types::PositionEncodingKind::UTF8),
        ..ServerCapabilities::default()
    };
    Registrations::default().initialize(&KINDS, &CapabilityFilter::new(), &mut server);
    assert_eq!(
        server.position_encoding,
        Some(gen_lsp_types::PositionEncodingKind::UTF8)
    );
    assert!(server.hover_provider.is_some());
}

/// The options of each feature that has some, for a client that takes their
/// full form. The semantic token legend has a test of its own.
fn feature_options(method: &str) -> Value {
    match method {
        "textDocument/documentLink" | "textDocument/inlayHint" | "textDocument/codeLens" => {
            json!({"resolveProvider": true})
        }
        "textDocument/rangeFormatting" => json!({"rangesSupport": true}),
        "textDocument/onTypeFormatting" => {
            json!({"firstTriggerCharacter": "\n", "moreTriggerCharacter": ["}"]})
        }
        "textDocument/completion" => {
            json!({"triggerCharacters": [".", ":", "@"], "resolveProvider": true})
        }
        "textDocument/rename" => json!({"prepareProvider": true}),
        "textDocument/signatureHelp" => {
            json!({"triggerCharacters": ["(", ","], "retriggerCharacters": [","]})
        }
        "textDocument/diagnostic" => json!({
            "identifier": "vlie", "interFileDependencies": true, "workspaceDiagnostics": true
        }),
        "textDocument/codeAction" => json!({
            "codeActionKinds": ["quickfix", "refactor.extract"],
            "resolveProvider": true,
            "documentation": [
                {"kind": "quickfix", "command": {
                    "title": "What quickfix does", "command": "vlie.explainActionKind",
                    "arguments": ["quickfix"]
                }},
                {"kind": "refactor.extract", "command": {
                    "title": "What refactor.extract does", "command": "vlie.explainActionKind",
                    "arguments": ["refactor.extract"]
                }}
            ]
        }),
        "textDocument/semanticTokens" => json!({"full": {"delta": true}, "range": true}),
        _ => Value::Null,
    }
}

/// A feature advertises and registers the same options. The `initialize`
/// result has `true` where there are none, and a registration adds the
/// documents it selects: Java and Kotlin ones, for all but the symbols of the
/// workspace.
#[test]
fn a_feature_advertises_and_registers_the_same_options() {
    let dynamic = registers_all();
    let mut fixed = dynamic.clone();
    for row in &FEATURES {
        let scope = row.0.split('/').next().unwrap();
        fixed[scope][row.1]["dynamicRegistration"] = json!(false);
    }
    let (_, mut advertised) = initialized(fixed);
    let due = initialized(dynamic).0.due(FullSemantic);
    let selector = json!([
        {"language": "java"},
        {"language": "kotlin"},
        {"scheme": "file", "pattern": "**/*.{java,kt,kts}"}
    ]);
    for (method, _, level, provider) in FEATURES {
        let expected = feature_options(method);
        let mut provided = advertised[provider].take();
        if method == "textDocument/semanticTokens" {
            provided.as_object_mut().unwrap().remove("legend");
        }
        if expected.is_null() {
            assert_eq!(provided, true, "{method}");
        } else {
            assert_eq!(provided, expected, "{method}");
        }
        if level == Lexical {
            continue;
        }
        let registration = due.iter().find(|r| r.method == method).unwrap();
        let mut registered = options(registration).as_object().unwrap().clone();
        registered.remove("legend");
        let selected = registered.remove("documentSelector");
        let documents = (method != "workspace/symbol").then_some(&selector);
        assert_eq!(selected.as_ref(), documents, "{method}");
        let expected = expected.as_object().cloned().unwrap_or_default();
        assert_eq!(registered, expected, "{method}");
    }
}

/// The legend gives each token number its name, so its order is the encoding.
#[test]
fn the_token_legend_lists_the_names_by_number() {
    let (_, advertised) = initialized(json!({}));
    let legend = &advertised["semanticTokensProvider"]["legend"];
    assert_eq!(
        legend["tokenTypes"],
        json!(vlie_ide_semantic_tokens::TOKEN_TYPES)
    );
    assert_eq!(
        legend["tokenModifiers"],
        json!(vlie_ide_semantic_tokens::TOKEN_MODIFIERS)
    );
}

/// A client that can't read `relative` tokens gets no token provider in
/// either form.
#[test]
fn semantic_registration_requires_relative_format() {
    for dynamic in [false, true] {
        let (mut registrations, advertised) = initialized(json!({"textDocument": {
            "semanticTokens": {"dynamicRegistration": dynamic, "formats": ["future"]}
        }}));
        assert!(advertised["semanticTokensProvider"].is_null(), "{dynamic}");
        assert!(registrations.due(FullSemantic).is_empty(), "{dynamic}");
        assert_eq!(advertised["hoverProvider"], true, "{dynamic}");
    }
}

/// A client without `prepareSupport` or action literals takes the boolean
/// form of the two providers alone.
#[test]
fn legacy_clients_get_boolean_rename_and_code_action_providers() {
    let (_, advertised) = initialized(json!({}));
    assert_eq!(advertised["renameProvider"], true);
    assert_eq!(advertised["codeActionProvider"], true);

    let mut legacy = json!({});
    for feature in ["rename", "codeAction"] {
        legacy["textDocument"][feature] = json!({"dynamicRegistration": true});
    }
    for registration in initialized(legacy).0.due(FullSemantic) {
        let options = options(&registration).as_object().unwrap();
        let keys: Vec<&String> = options.keys().collect();
        assert_eq!(keys, ["documentSelector"], "{}", registration.method);
    }
}

/// The documentation of the action kinds needs its own capability, whichever
/// way the provider reaches the client.
#[test]
fn dynamic_and_static_action_options_honor_documentation_support() {
    for (documented, dynamic) in [(false, false), (false, true), (true, false), (true, true)] {
        let (mut registrations, advertised) = initialized(json!({"textDocument": {"codeAction": {
            "dynamicRegistration": dynamic,
            "codeActionLiteralSupport": {"codeActionKind": {"valueSet": ["quickfix"]}},
            "documentationSupport": documented,
        }}}));
        let due = registrations.due(FullSemantic);
        let shown = if dynamic {
            options(&due[0])
        } else {
            &advertised["codeActionProvider"]
        };
        assert_eq!(shown["codeActionKinds"], json!(KINDS), "{dynamic}");
        assert_eq!(
            shown.get("documentation").is_some(),
            documented,
            "dynamic: {dynamic}"
        );
    }
}

/// The names a client sends back to the server: the diagnostic identifier in
/// a pull, the command in an execution.
#[test]
fn the_advertised_names_are_the_ones_the_server_answers_to() {
    let (_, advertised) = initialized(json!({"textDocument": {"codeAction": {
        "codeActionLiteralSupport": {}, "documentationSupport": true
    }}}));
    let identifier = &advertised["diagnosticProvider"]["identifier"];
    assert_eq!(*identifier, DIAGNOSTIC_IDENTIFIER);
    let documentation = &advertised["codeActionProvider"]["documentation"];
    assert_eq!(documentation[0]["command"]["command"], EXPLAIN_KIND);
}

/// Registration says the feature answers, so the level a request waits for is
/// never past the one that registers it.
#[test]
fn registration_never_precedes_execution() {
    for (method, _, level, _) in FEATURES {
        assert!(minimum_execution_level(method) <= level, "{method}");
    }
}

/// The level each request waits for. One the server has no rule for waits for
/// the classpath.
#[test]
fn a_request_waits_for_the_level_its_answer_needs() {
    for (level, methods) in [
        (
            Lexical,
            &[
                "initialize",
                "shutdown",
                "vlie/metrics",
                "vlie/syntaxTree",
                "documentLink/resolve",
                "textDocument/rangesFormatting",
                "textDocument/willSaveWaitUntil",
                "workspace/willCreateFiles",
                "workspace/willDeleteFiles",
            ][..],
        ),
        (
            OpenFilesParsed,
            &[
                "textDocument/hover",
                "textDocument/completion",
                "textDocument/inlineCompletion",
                "textDocument/semanticTokens/full",
                "textDocument/semanticTokens/full/delta",
                "textDocument/semanticTokens/range",
                "textDocument/diagnostic",
                "workspace/diagnostic",
            ],
        ),
        (
            FullyParsed,
            &[
                "workspaceSymbol/resolve",
                "typeHierarchy/supertypes",
                "typeHierarchy/subtypes",
                "vlie/itemTree",
            ],
        ),
        (
            FullSemantic,
            &[
                "workspace/willRenameFiles",
                "textDocument/references",
                "textDocument/rename",
                "callHierarchy/incomingCalls",
                "codeAction/resolve",
                "vlie/unknown",
                "",
            ],
        ),
    ] {
        for method in methods {
            assert_eq!(minimum_execution_level(method), level, "{method:?}");
        }
    }
}
