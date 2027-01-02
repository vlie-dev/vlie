// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Feature catalog invariants, option builders, and static/dynamic registration
//! payloads (`SPC-0260`, `SPC-0370`, `REQ-1303`, `REQ-8807`, `REQ-9876`).

use std::collections::BTreeSet;

use gen_lsp_types::{Registration, ServerCapabilities};
use serde_json::{Value, json};
use vlie_lsp_protocol::capabilities::CapabilityFilter;
use vlie_lsp_protocol::protocol::COMMAND_NAMES;
use vlie_lsp_protocol::registration::{
    DIAGNOSTIC_IDENTIFIER, EXPLAIN_KIND, Registrations, minimum_execution_level,
};
use vlie_salsa::AvailabilityLevel::{self, FullSemantic, FullyParsed, Lexical, OpenFilesParsed};

type Spec = (&'static str, &'static str, AvailabilityLevel, &'static str);

const CATALOG: [Spec; 30] = [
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

fn scope_of(method: &str) -> &str {
    method.split_once('/').unwrap().0
}

fn expected_selector() -> Value {
    json!([
        {"language": "java"},
        {"language": "kotlin"},
        {"scheme": "file", "pattern": "**/*.{java,kt,kts}"}
    ])
}

fn setup(kinds: &[&str], capabilities: Value) -> (Registrations, Value) {
    let filter = CapabilityFilter::new();
    filter.set_client(capabilities);
    let mut registrations = Registrations::default();
    let mut server = ServerCapabilities::default();
    registrations.initialize(kinds, &filter, &mut server);
    (registrations, serde_json::to_value(server).unwrap())
}

fn capability_tree(path: &[&str], leaf: Value) -> Value {
    path.iter()
        .rev()
        .fold(leaf, |acc, &segment| json!({segment: acc}))
}

fn all_dynamic_capabilities(full_options: bool) -> Value {
    let mut root = json!({});
    for &(method, cap_key, ..) in &CATALOG {
        root[scope_of(method)][cap_key] = json!({"dynamicRegistration": true});
    }
    if full_options {
        root["textDocument"]["rename"]["prepareSupport"] = json!(true);
        root["textDocument"]["codeAction"]["codeActionLiteralSupport"] = json!({});
        root["textDocument"]["codeAction"]["documentationSupport"] = json!(true);
    }
    root
}

fn full_static_capabilities() -> Value {
    json!({
        "textDocument": {
            "rename": {"prepareSupport": true},
            "codeAction": {"codeActionLiteralSupport": {}, "documentationSupport": true}
        }
    })
}

fn find_registration<'a>(list: &'a [Registration], method: &str) -> &'a Registration {
    list.iter()
        .find(|registration| registration.method == method)
        .unwrap_or_else(|| panic!("missing registration for {method}"))
}

fn dynamic_options(due: &[Registration], method: &str) -> Value {
    find_registration(due, method)
        .register_options
        .clone()
        .unwrap()
}

#[test]
fn diagnostic_identifier_and_explain_command_match_protocol_constants() {
    assert_eq!(DIAGNOSTIC_IDENTIFIER, "vlie");
    assert_eq!(EXPLAIN_KIND, "vlie.explainActionKind");
    assert!(COMMAND_NAMES.contains(&EXPLAIN_KIND));
}

#[test]
fn actions_options_handles_empty_and_single_kind_lists() {
    let (_, static_caps) = setup(&[], full_static_capabilities());
    assert_eq!(
        static_caps["codeActionProvider"],
        json!({"codeActionKinds": [], "resolveProvider": true, "documentation": []})
    );

    let (mut dynamic_regs, dynamic_caps) = setup(&[], all_dynamic_capabilities(true));
    assert!(dynamic_caps["codeActionProvider"].is_null());
    let due = dynamic_regs.due(FullSemantic);
    assert_eq!(
        dynamic_options(&due, "textDocument/codeAction"),
        json!({
            "codeActionKinds": [],
            "resolveProvider": true,
            "documentation": [],
            "documentSelector": expected_selector(),
        })
    );

    let (_, single) = setup(&["quickfix"], full_static_capabilities());
    assert_eq!(
        single["codeActionProvider"],
        json!({
            "codeActionKinds": ["quickfix"],
            "resolveProvider": true,
            "documentation": [{"kind": "quickfix", "command": {
                "title": "What quickfix does",
                "command": EXPLAIN_KIND,
                "arguments": ["quickfix"],
            }}]
        })
    );
}

#[test]
fn actions_options_attaches_explain_command_to_every_kind_in_order() {
    let kinds = [
        "quickfix",
        "refactor",
        "refactor.extract",
        "refactor.inline",
        "refactor.rewrite",
        "source.organizeImports",
    ];
    let (mut registrations, advertised) = setup(&kinds, full_static_capabilities());
    assert!(registrations.due(FullSemantic).is_empty());

    let provider = &advertised["codeActionProvider"];
    assert_eq!(provider["codeActionKinds"], json!(kinds));
    assert_eq!(provider["resolveProvider"], json!(true));

    let docs = provider["documentation"].as_array().unwrap();
    assert_eq!(docs.len(), kinds.len());
    for (entry, &kind) in docs.iter().zip(&kinds) {
        assert_eq!(entry.as_object().unwrap().len(), 2);
        assert_eq!(entry["kind"], json!(kind));
        let cmd = entry["command"].as_object().unwrap();
        assert_eq!(cmd.len(), 3);
        assert_eq!(cmd["title"], json!(format!("What {kind} does")));
        assert_eq!(cmd["command"], json!(EXPLAIN_KIND));
        assert_eq!(cmd["arguments"], json!([kind]));
    }
}

#[test]
fn code_action_options_without_literal_support_fall_back_to_boolean_or_selector() {
    let kinds = ["quickfix", "refactor.extract"];
    for literal in &[
        Value::Null,
        json!(false),
        json!(true),
        json!([]),
        json!("x"),
    ] {
        let (_, static_caps) = setup(
            &kinds,
            json!({"textDocument": {"codeAction": {
                "codeActionLiteralSupport": literal,
                "documentationSupport": true,
            }}}),
        );
        assert_eq!(static_caps["codeActionProvider"], json!(true), "{literal}");

        let (mut dynamic_regs, dynamic_caps) = setup(
            &kinds,
            json!({"textDocument": {"codeAction": {
                "dynamicRegistration": true,
                "codeActionLiteralSupport": literal,
                "documentationSupport": true,
            }}}),
        );
        assert!(dynamic_caps["codeActionProvider"].is_null());
        let due = dynamic_regs.due(FullSemantic);
        assert_eq!(
            dynamic_options(&due, "textDocument/codeAction"),
            json!({"documentSelector": expected_selector()})
        );
    }
}

#[test]
fn code_action_options_strip_documentation_unless_client_enables_it() {
    let kinds = ["quickfix", "source.fixAll"];
    for doc_flag in &[
        Value::Null,
        json!(false),
        json!("true"),
        json!(1),
        json!({}),
    ] {
        let (_, static_caps) = setup(
            &kinds,
            json!({"textDocument": {"codeAction": {
                "codeActionLiteralSupport": {},
                "documentationSupport": doc_flag,
            }}}),
        );
        assert_eq!(
            static_caps["codeActionProvider"],
            json!({"codeActionKinds": kinds, "resolveProvider": true})
        );

        let (mut dynamic_regs, _) = setup(
            &kinds,
            json!({"textDocument": {"codeAction": {
                "dynamicRegistration": true,
                "codeActionLiteralSupport": {},
                "documentationSupport": doc_flag,
            }}}),
        );
        let due = dynamic_regs.due(FullSemantic);
        assert_eq!(
            dynamic_options(&due, "textDocument/codeAction"),
            json!({
                "codeActionKinds": kinds,
                "resolveProvider": true,
                "documentSelector": expected_selector(),
            })
        );
    }
}

#[test]
fn rename_options_toggle_between_boolean_and_prepare_provider() {
    for invalid in &[
        Value::Null,
        json!(false),
        json!("true"),
        json!(1),
        json!([]),
    ] {
        let (_, static_caps) = setup(
            &["quickfix"],
            json!({"textDocument": {"rename": {"prepareSupport": invalid}}}),
        );
        assert_eq!(static_caps["renameProvider"], json!(true));

        let (mut dynamic_regs, dynamic_caps) = setup(
            &["quickfix"],
            json!({"textDocument": {"rename": {
                "dynamicRegistration": true,
                "prepareSupport": invalid,
            }}}),
        );
        assert!(dynamic_caps["renameProvider"].is_null());
        let due = dynamic_regs.due(FullSemantic);
        assert_eq!(
            dynamic_options(&due, "textDocument/rename"),
            json!({"documentSelector": expected_selector()})
        );
    }

    let (_, static_prepared) = setup(
        &[],
        json!({"textDocument": {"rename": {"prepareSupport": true}}}),
    );
    assert_eq!(
        static_prepared["renameProvider"],
        json!({"prepareProvider": true})
    );

    let (mut dynamic_prepared, _) = setup(
        &[],
        json!({"textDocument": {"rename": {"dynamicRegistration": true, "prepareSupport": true}}}),
    );
    let due = dynamic_prepared.due(FullSemantic);
    assert_eq!(
        dynamic_options(&due, "textDocument/rename"),
        json!({"prepareProvider": true, "documentSelector": expected_selector()})
    );
}

#[test]
fn unaffected_features_ignore_action_kinds_and_rename_or_action_flags() {
    let (_, minimal_static) = setup(&[], json!({}));
    let (_, rich_static) = setup(
        &["quickfix", "refactor.extract", "source.organizeImports"],
        full_static_capabilities(),
    );
    for &(method, _, _, provider) in &CATALOG {
        if matches!(method, "textDocument/codeAction" | "textDocument/rename") {
            continue;
        }
        assert_eq!(minimal_static[provider], rich_static[provider], "{method}");
    }

    let (mut minimal_dyn, _) = setup(&[], all_dynamic_capabilities(false));
    let (mut rich_dyn, _) = setup(&["quickfix", "refactor"], all_dynamic_capabilities(true));
    let minimal_due = minimal_dyn.due(FullSemantic);
    let rich_due = rich_dyn.due(FullSemantic);
    for &(method, _, level, _) in CATALOG.iter().filter(|s| s.2 > Lexical) {
        if matches!(method, "textDocument/codeAction" | "textDocument/rename") {
            continue;
        }
        assert_eq!(
            find_registration(&minimal_due, method),
            find_registration(&rich_due, method),
            "{method} at {level:?}"
        );
    }
}

#[test]
fn workspace_symbol_omits_document_selector_while_document_features_include_it() {
    let (mut registrations, static_lexical) = setup(&["quickfix"], all_dynamic_capabilities(true));
    assert_eq!(static_lexical.as_object().unwrap().len(), 7);
    let due = registrations.due(FullSemantic);
    assert_eq!(due.len(), 23);

    let selector = expected_selector();
    for &(method, ..) in CATALOG.iter().filter(|s| s.2 > Lexical) {
        let options = find_registration(&due, method)
            .register_options
            .as_ref()
            .unwrap()
            .as_object()
            .unwrap();
        if method != "workspace/symbol" {
            assert_eq!(options.get("documentSelector"), Some(&selector), "{method}");
        } else {
            assert!(options.is_empty());
        }
    }
}

#[test]
fn feature_catalog_has_exact_counts_and_unique_methods_providers_and_ids() {
    let methods: BTreeSet<&str> = CATALOG.iter().map(|s| s.0).collect();
    let capabilities: BTreeSet<(&str, &str)> =
        CATALOG.iter().map(|s| (scope_of(s.0), s.1)).collect();
    let providers: BTreeSet<&str> = CATALOG.iter().map(|s| s.3).collect();
    assert_eq!(methods.len(), 30);
    assert_eq!(capabilities.len(), 30);
    assert_eq!(providers.len(), 30);

    let (_, all_static) = setup(&["quickfix"], json!({}));
    let static_keys: BTreeSet<&str> = all_static
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(static_keys, providers);

    let (mut dynamic_regs, lexical_only) = setup(&["quickfix"], all_dynamic_capabilities(true));
    assert_eq!(lexical_only.as_object().unwrap().len(), 7);
    let due = dynamic_regs.due(FullSemantic);
    assert_eq!(due.len(), 23);

    let ids: BTreeSet<&str> = due.iter().map(|r| r.id.as_str()).collect();
    let registered_methods: BTreeSet<&str> = due.iter().map(|r| r.method.as_str()).collect();
    assert_eq!(ids.len(), 23);
    assert_eq!(registered_methods.len(), 23);
    for registration in &due {
        assert_eq!(registration.id, format!("vlie:{}", registration.method));
    }
}

#[test]
fn feature_catalog_assigns_every_method_to_its_exact_availability_level() {
    let (mut registrations, lexical_advertised) =
        setup(&["quickfix"], all_dynamic_capabilities(true));
    let expected_lexical: BTreeSet<&str> = CATALOG
        .iter()
        .filter(|s| s.2 == Lexical)
        .map(|s| s.3)
        .collect();
    let actual_lexical: BTreeSet<&str> = lexical_advertised
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(actual_lexical.len(), 7);
    assert_eq!(actual_lexical, expected_lexical);
    assert!(registrations.due(Lexical).is_empty());

    for (level, expected_count) in [(OpenFilesParsed, 3), (FullyParsed, 7), (FullSemantic, 13)] {
        let expected: Vec<&str> = CATALOG
            .iter()
            .filter(|s| s.2 == level)
            .map(|s| s.0)
            .collect();
        let actual: Vec<String> = registrations
            .due(level)
            .into_iter()
            .map(|r| r.method)
            .collect();
        assert_eq!(actual.len(), expected_count, "{level:?}");
        assert_eq!(actual, expected, "{level:?}");
        assert!(registrations.due(level).is_empty(), "{level:?} repeat");
    }
}

#[test]
fn every_client_capability_path_controls_its_exact_feature_and_rejects_near_misses() {
    for &(method, cap_key, level, provider) in &CATALOG {
        let path = [scope_of(method), cap_key];
        let caps = capability_tree(&path, json!({"dynamicRegistration": true}));
        let (mut registrations, advertised) = setup(&["quickfix"], caps);
        let due = registrations.due(FullSemantic);
        if level == Lexical {
            assert!(due.is_empty(), "{method} is lexical");
            assert!(!advertised[provider].is_null(), "{method}");
        } else {
            assert_eq!(due.len(), 1, "{method}");
            assert_eq!(due[0].method, method);
            assert!(advertised[provider].is_null(), "{method}");
        }
    }

    for wrong_path in [
        &["textDocument", "documentColor"][..],
        &["textDocument", "prepareTypeHierarchy"],
        &["textDocument", "prepareCallHierarchy"],
        &["textDocument", "workspaceSymbol"],
        &["workspace", "documentSymbol"],
        &["workspace", "diagnostic"],
        &["textDocument", "foldingRange", "nested"],
    ] {
        let caps = capability_tree(wrong_path, json!({"dynamicRegistration": true}));
        let (mut registrations, advertised) = setup(&["quickfix"], caps);
        assert!(registrations.due(FullSemantic).is_empty(), "{wrong_path:?}");
        assert_eq!(advertised.as_object().unwrap().len(), 30);
    }
}

#[test]
fn every_feature_carries_its_exact_static_and_dynamic_options_payload() {
    let kinds = ["quickfix", "refactor.extract"];
    let (_, static_caps) = setup(&kinds, full_static_capabilities());
    let (mut dynamic_regs, _) = setup(&kinds, all_dynamic_capabilities(true));
    let due = dynamic_regs.due(FullSemantic);
    let selector = expected_selector();

    for &(method, _, level, provider) in &CATALOG {
        let expected_base = match method {
            "textDocument/documentLink" | "textDocument/inlayHint" | "textDocument/codeLens" => {
                json!({"resolveProvider": true})
            }
            "textDocument/rangeFormatting" => json!({"rangesSupport": true}),
            "textDocument/onTypeFormatting" => {
                json!({"firstTriggerCharacter": "\n", "moreTriggerCharacter": ["}"]})
            }
            "textDocument/semanticTokens" => json!({
                "legend": {
                    "tokenTypes": vlie_ide_semantic_tokens::TOKEN_TYPES,
                    "tokenModifiers": vlie_ide_semantic_tokens::TOKEN_MODIFIERS,
                },
                "full": {"delta": true},
                "range": true,
            }),
            "textDocument/completion" => {
                json!({"triggerCharacters": [".", ":", "@"], "resolveProvider": true})
            }
            "textDocument/rename" => json!({"prepareProvider": true}),
            "textDocument/signatureHelp" => {
                json!({"triggerCharacters": ["(", ","], "retriggerCharacters": [","]})
            }
            "textDocument/codeAction" => json!({
                "codeActionKinds": ["quickfix", "refactor.extract"],
                "resolveProvider": true,
                "documentation": [
                    {"kind": "quickfix", "command": {
                        "title": "What quickfix does",
                        "command": EXPLAIN_KIND,
                        "arguments": ["quickfix"],
                    }},
                    {"kind": "refactor.extract", "command": {
                        "title": "What refactor.extract does",
                        "command": EXPLAIN_KIND,
                        "arguments": ["refactor.extract"],
                    }}
                ]
            }),
            "textDocument/diagnostic" => json!({
                "identifier": DIAGNOSTIC_IDENTIFIER,
                "interFileDependencies": true,
                "workspaceDiagnostics": true,
            }),
            _ => Value::Null,
        };

        let expected_static = if expected_base.is_null() {
            json!(true)
        } else {
            expected_base.clone()
        };
        assert_eq!(static_caps[provider], expected_static, "static {method}");

        if level > Lexical {
            let registration = find_registration(&due, method);
            let mut expected_dynamic = match expected_base {
                Value::Object(map) => map,
                _ => serde_json::Map::new(),
            };
            if method != "workspace/symbol" {
                expected_dynamic.insert("documentSelector".to_owned(), selector.clone());
            }
            assert_eq!(
                registration.register_options,
                Some(Value::Object(expected_dynamic)),
                "dynamic {method}"
            );
        }
    }
}

#[test]
fn due_preserves_catalog_order_when_skipping_intermediate_levels() {
    let (mut registrations, _) = setup(&["quickfix"], all_dynamic_capabilities(false));
    assert!(registrations.due(Lexical).is_empty());
    assert_eq!(registrations.due(OpenFilesParsed).len(), 3);
    assert!(registrations.due(OpenFilesParsed).is_empty());

    let jumped = registrations.due(FullSemantic);
    let expected_remaining: Vec<&str> = CATALOG
        .iter()
        .filter(|s| matches!(s.2, FullyParsed | FullSemantic))
        .map(|s| s.0)
        .collect();
    let actual_remaining: Vec<&str> = jumped.iter().map(|r| r.method.as_str()).collect();
    assert_eq!(actual_remaining, expected_remaining);
    assert!(registrations.due(FullyParsed).is_empty());
    assert!(registrations.due(FullSemantic).is_empty());
}

#[test]
fn semantic_format_unsupported_omits_only_semantic_tokens_leaving_other_29_intact() {
    let (_, static_caps) = setup(
        &["quickfix"],
        json!({"textDocument": {"semanticTokens": {"formats": ["other"]}}}),
    );
    assert_eq!(static_caps.as_object().unwrap().len(), 29);
    assert!(static_caps["semanticTokensProvider"].is_null());

    let mut all_dyn = all_dynamic_capabilities(true);
    all_dyn["textDocument"]["semanticTokens"]["formats"] = json!([]);
    let (mut registrations, lexical_caps) = setup(&["quickfix"], all_dyn);
    assert_eq!(lexical_caps.as_object().unwrap().len(), 7);
    let due = registrations.due(FullSemantic);
    assert_eq!(due.len(), 22);
    assert!(
        due.iter()
            .all(|r| r.method != "textDocument/semanticTokens")
    );
}

#[test]
fn minimum_execution_level_covers_every_catalog_method_and_follow_up_request() {
    for &(method, _, level, _) in &CATALOG {
        assert!(minimum_execution_level(method) <= level, "{method}");
    }
    assert_eq!(minimum_execution_level("documentLink/resolve"), Lexical);
    assert_eq!(
        minimum_execution_level("textDocument/rangesFormatting"),
        Lexical
    );
    assert_eq!(
        minimum_execution_level("textDocument/semanticTokens/range"),
        OpenFilesParsed
    );
    assert_eq!(
        minimum_execution_level("workspaceSymbol/resolve"),
        FullyParsed
    );
    assert_eq!(minimum_execution_level("inlayHint/resolve"), FullSemantic);
    assert_eq!(minimum_execution_level("codeLens/resolve"), FullSemantic);
    assert_eq!(
        minimum_execution_level("completionItem/resolve"),
        FullSemantic
    );
}
