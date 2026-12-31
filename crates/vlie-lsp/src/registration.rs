// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Capability registration by availability level (ADR-0432).
//!
//! Each feature names the level at which dynamic clients receive it. A
//! feature can offer a useful partial answer at that level and refine it
//! as availability advances. The server sends `client/registerCapability`
//! once it reaches that level (REQ-1303). Static clients receive the feature
//! in the `initialize` result and get the answer the current level allows
//! (REQ-8807). Both kinds of client receive `Lexical` features in the
//! `initialize` result.
//!
//! A feature states its options once, and both forms derive from them
//! (ADR-0460): the `initialize` result sets its provider property to the
//! options, or `true` when it has none, and a registration sends the
//! options with the documents it selects.

use gen_lsp_types::{Registration, RegistrationParams, RegistrationRequest, ServerCapabilities};
use serde_json::{Value, json};
use vlie_salsa::AvailabilityLevel;
use vlie_service::fixes::FixRegistry;

use crate::capabilities::{CapabilityFilter, Negotiated};
use crate::server::ServerState;

/// One feature the server registers.
pub struct Feature {
    /// The method the registration names.
    pub method: &'static str,
    /// The client capability whose `dynamicRegistration` decides how it is
    /// registered.
    pub client_capability: &'static [&'static str],
    /// The level at which a dynamic client receives the feature.
    pub level: AvailabilityLevel,
    /// The `ServerCapabilities` property that advertises it.
    pub provider: &'static str,
    /// Its options, without a document selector, or `null` for none, as the
    /// session's fix registry shapes them.
    pub options: fn(FixRegistry) -> Value,
    /// Whether it answers on documents, so its registration selects the
    /// Java and Kotlin ones.
    pub documents: bool,
}

impl Feature {
    /// The options the client supports, shared by static and dynamic
    /// registration. Legacy clients receive the boolean advertisement.
    fn options_for(&self, fixes: FixRegistry, negotiated: &Negotiated) -> Value {
        if (self.method == "textDocument/codeAction" && !negotiated.code_action_literals)
            || (self.method == "textDocument/rename" && !negotiated.rename_prepare)
        {
            return Value::Null;
        }
        let mut options = (self.options)(fixes);
        if self.method == "textDocument/codeAction"
            && !negotiated.code_action_documentation
            && let Value::Object(options) = &mut options
        {
            options.remove("documentation");
        }
        options
    }

    /// The value its provider property takes in an initialize result.
    fn advertised(options: Value) -> Value {
        match options {
            Value::Null => Value::Bool(true),
            options => options,
        }
    }

    /// The options of its dynamic registration.
    fn register_options(&self, options: Value) -> Value {
        let mut options = match options {
            Value::Object(options) => options,
            _ => serde_json::Map::new(),
        };
        if self.documents {
            options.insert("documentSelector".to_owned(), document_selector());
        }
        Value::Object(options)
    }
}

/// The Java and Kotlin documents every registration selects.
pub fn document_selector() -> Value {
    json!([
        {"language": "java"},
        {"language": "kotlin"},
        {"scheme": "file", "pattern": "**/*.{java,kt,kts}"}
    ])
}

/// No options beyond the provider being on.
fn none(_: FixRegistry) -> Value {
    Value::Null
}

/// A document feature with no options of its own.
const fn document(
    method: &'static str,
    client_capability: &'static [&'static str],
    level: AvailabilityLevel,
    provider: &'static str,
) -> Feature {
    Feature {
        method,
        client_capability,
        level,
        provider,
        options: none,
        documents: true,
    }
}

/// The first level at which the handler can produce a useful answer.
/// Static clients can ask for progressive results before full registration.
/// New semantic methods default to waiting for the classpath.
pub fn minimum_execution_level(method: &str) -> AvailabilityLevel {
    use AvailabilityLevel::*;
    match method {
        "initialize"
        | "shutdown"
        | "vlie/metrics"
        | "vlie/syntaxTree"
        | "textDocument/foldingRange"
        | "textDocument/selectionRange"
        | "textDocument/documentLink"
        | "documentLink/resolve"
        | "textDocument/onTypeFormatting"
        | "textDocument/linkedEditingRange"
        | "textDocument/formatting"
        | "textDocument/rangeFormatting"
        | "textDocument/rangesFormatting"
        | "textDocument/willSaveWaitUntil"
        | "workspace/willCreateFiles"
        | "workspace/willDeleteFiles" => Lexical,
        "textDocument/hover"
        | "textDocument/signatureHelp"
        | "textDocument/completion"
        | "textDocument/inlineCompletion"
        | "textDocument/semanticTokens"
        | "textDocument/semanticTokens/full"
        | "textDocument/semanticTokens/full/delta"
        | "textDocument/semanticTokens/range"
        | "textDocument/diagnostic"
        | "workspace/diagnostic" => OpenFilesParsed,
        "textDocument/documentSymbol"
        | "workspace/symbol"
        | "workspaceSymbol/resolve"
        | "textDocument/definition"
        | "textDocument/declaration"
        | "textDocument/implementation"
        | "textDocument/prepareTypeHierarchy"
        | "typeHierarchy/supertypes"
        | "typeHierarchy/subtypes"
        | "textDocument/moniker"
        | "vlie/itemTree" => FullyParsed,
        _ => FullSemantic,
    }
}

/// Every feature that registers by level, as SPC-0260's table assigns
/// them. Text synchronization is left out: it is `Lexical`, and the server
/// always advertises it.
pub fn features() -> &'static [Feature] {
    use AvailabilityLevel::{FullSemantic, FullyParsed, Lexical, OpenFilesParsed};
    static FEATURES: &[Feature] = &[
        document(
            "textDocument/foldingRange",
            &["textDocument", "foldingRange"],
            Lexical,
            "foldingRangeProvider",
        ),
        document(
            "textDocument/selectionRange",
            &["textDocument", "selectionRange"],
            Lexical,
            "selectionRangeProvider",
        ),
        Feature {
            options: |_| json!({"resolveProvider": true}),
            ..document(
                "textDocument/documentLink",
                &["textDocument", "documentLink"],
                Lexical,
                "documentLinkProvider",
            )
        },
        // Document and range formatting read only the document's syntax tree
        // and run outside Salsa (`SPC-0340`, `REQ-9859`).
        document(
            "textDocument/formatting",
            &["textDocument", "formatting"],
            Lexical,
            "documentFormattingProvider",
        ),
        Feature {
            options: |_| json!({"rangesSupport": true}),
            ..document(
                "textDocument/rangeFormatting",
                &["textDocument", "rangeFormatting"],
                Lexical,
                "documentRangeFormattingProvider",
            )
        },
        // Indentation reads only the syntax tree's brackets and formatter
        // layout (`REQ-9860`, `REQ-9972`).
        Feature {
            options: |_| json!({"firstTriggerCharacter": "\n", "moreTriggerCharacter": ["}"]}),
            ..document(
                "textDocument/onTypeFormatting",
                &["textDocument", "onTypeFormatting"],
                Lexical,
                "documentOnTypeFormattingProvider",
            )
        },
        document(
            "textDocument/linkedEditingRange",
            &["textDocument", "linkedEditingRange"],
            Lexical,
            "linkedEditingRangeProvider",
        ),
        // A highlight is the uses of the symbol resolution names, so it
        // answers fully only once the workspace is analyzed.
        document(
            "textDocument/documentHighlight",
            &["textDocument", "documentHighlight"],
            FullSemantic,
            "documentHighlightProvider",
        ),
        document(
            "textDocument/documentSymbol",
            &["textDocument", "documentSymbol"],
            FullyParsed,
            "documentSymbolProvider",
        ),
        document(
            "textDocument/definition",
            &["textDocument", "definition"],
            FullyParsed,
            "definitionProvider",
        ),
        // It reads every candidate file's resolutions, so it answers fully
        // only once the workspace is analyzed.
        document(
            "textDocument/references",
            &["textDocument", "references"],
            FullSemantic,
            "referencesProvider",
        ),
        // The first parse supplies lexical tokens. Later levels refresh them
        // with declarations and resolved references.
        Feature {
            options: |_| crate::semantic::options(),
            ..document(
                "textDocument/semanticTokens",
                &["textDocument", "semanticTokens"],
                OpenFilesParsed,
                "semanticTokensProvider",
            )
        },
        // The types and callees a hint shows come from inference.
        Feature {
            options: |_| json!({"resolveProvider": true}),
            ..document(
                "textDocument/inlayHint",
                &["textDocument", "inlayHint"],
                FullSemantic,
                "inlayHintProvider",
            )
        },
        // A count is a search over the analyzed workspace.
        Feature {
            options: |_| json!({"resolveProvider": true}),
            ..document(
                "textDocument/codeLens",
                &["textDocument", "codeLens"],
                FullSemantic,
                "codeLensProvider",
            )
        },
        // A color call counts once inference resolves it.
        document(
            "textDocument/documentColor",
            &["textDocument", "colorProvider"],
            FullSemantic,
            "colorProvider",
        ),
        // The names resolve through the body's scopes and inference.
        document(
            "textDocument/inlineValue",
            &["textDocument", "inlineValue"],
            FullSemantic,
            "inlineValueProvider",
        ),
        // The suggestion is completion's first candidate.
        document(
            "textDocument/inlineCompletion",
            &["textDocument", "inlineCompletion"],
            FullSemantic,
            "inlineCompletionProvider",
        ),
        // A receiver's members and the expected type come from inference.
        Feature {
            options: |_| json!({"triggerCharacters": [".", ":", "@"], "resolveProvider": true}),
            ..document(
                "textDocument/completion",
                &["textDocument", "completion"],
                FullSemantic,
                "completionProvider",
            )
        },
        // It edits every reference, which needs the workspace analyzed.
        Feature {
            options: |_| json!({"prepareProvider": true}),
            ..document(
                "textDocument/rename",
                &["textDocument", "rename"],
                FullSemantic,
                "renameProvider",
            )
        },
        // A parsed file supplies local headers before inference is available.
        document(
            "textDocument/hover",
            &["textDocument", "hover"],
            OpenFilesParsed,
            "hoverProvider",
        ),
        Feature {
            options: |_| json!({"triggerCharacters": ["(", ","], "retriggerCharacters": [","]}),
            ..document(
                "textDocument/signatureHelp",
                &["textDocument", "signatureHelp"],
                OpenFilesParsed,
                "signatureHelpProvider",
            )
        },
        // The index reads every workspace file's outline; it answers for
        // the workspace, not a document.
        Feature {
            documents: false,
            ..document(
                "workspace/symbol",
                &["workspace", "symbol"],
                FullyParsed,
                "workspaceSymbolProvider",
            )
        },
        // A local's or an expression's type comes from inference.
        document(
            "textDocument/typeDefinition",
            &["textDocument", "typeDefinition"],
            FullSemantic,
            "typeDefinitionProvider",
        ),
        document(
            "textDocument/implementation",
            &["textDocument", "implementation"],
            FullyParsed,
            "implementationProvider",
        ),
        document(
            "textDocument/declaration",
            &["textDocument", "declaration"],
            FullyParsed,
            "declarationProvider",
        ),
        document(
            "textDocument/prepareTypeHierarchy",
            &["textDocument", "typeHierarchy"],
            FullyParsed,
            "typeHierarchyProvider",
        ),
        // Incoming calls run find references.
        document(
            "textDocument/prepareCallHierarchy",
            &["textDocument", "callHierarchy"],
            FullSemantic,
            "callHierarchyProvider",
        ),
        document(
            "textDocument/moniker",
            &["textDocument", "moniker"],
            FullyParsed,
            "monikerProvider",
        ),
        // A fix is offered for a diagnostic, which needs the analysis.
        Feature {
            options: crate::actions::options,
            ..document(
                "textDocument/codeAction",
                &["textDocument", "codeAction"],
                FullSemantic,
                "codeActionProvider",
            )
        },
        Feature {
            options: |_| {
                json!({
                    "identifier": crate::delivery::DIAGNOSTIC_IDENTIFIER,
                    "interFileDependencies": true,
                    "workspaceDiagnostics": true
                })
            },
            ..document(
                "textDocument/diagnostic",
                &["textDocument", "diagnostic"],
                FullSemantic,
                "diagnosticProvider",
            )
        },
    ];
    FEATURES
}

/// Whether the client registers `feature` dynamically.
fn dynamic(filter: &CapabilityFilter, feature: &Feature) -> bool {
    filter
        .negotiated()
        .registers_dynamically(feature.client_capability)
}

/// A fully negotiated registration waiting for its availability level.
struct PendingRegistration {
    level: AvailabilityLevel,
    registration: Registration,
}

/// What the server registers, and what it still has to.
#[derive(Default)]
pub struct Registrations {
    pending: Vec<PendingRegistration>,
}

impl Registrations {
    /// Advertise in `capabilities` every feature the client doesn't
    /// register dynamically, and keep the rest for their level.
    pub fn initialize(
        &mut self,
        fixes: FixRegistry,
        filter: &CapabilityFilter,
        capabilities: &mut ServerCapabilities,
    ) {
        self.pending.clear();
        let Ok(Value::Object(mut advertised)) = serde_json::to_value(&*capabilities) else {
            return;
        };
        let negotiated = filter.negotiated();
        for feature in features() {
            if feature.method == "textDocument/semanticTokens"
                && negotiated.semantic_format_unsupported
            {
                continue;
            }
            let options = feature.options_for(fixes, negotiated);
            if feature.level > AvailabilityLevel::Lexical && dynamic(filter, feature) {
                self.pending.push(PendingRegistration {
                    level: feature.level,
                    registration: Registration {
                        id: format!("vlie:{}", feature.method),
                        method: feature.method.to_owned(),
                        register_options: Some(feature.register_options(options)),
                    },
                });
            } else {
                advertised.insert(feature.provider.to_owned(), Feature::advertised(options));
            }
        }
        match serde_json::from_value(Value::Object(advertised)) {
            Ok(merged) => *capabilities = merged,
            Err(e) => tracing::error!("a feature's options don't form server capabilities: {e}"),
        }
    }

    /// The registrations due at `level`, which leave the pending list.
    pub fn due(&mut self, level: AvailabilityLevel) -> Vec<Registration> {
        let mut due = Vec::new();
        for pending in std::mem::take(&mut self.pending) {
            if pending.level <= level {
                due.push(pending.registration);
            } else {
                self.pending.push(pending);
            }
        }
        due
    }
}

/// Register with the client every feature whose level the server reached.
pub fn level_reached(state: &mut ServerState) {
    let level = state.workspace.db.availability();
    let registrations = state.registrations.due(level);
    if registrations.is_empty() {
        return;
    }
    let client = state.client.clone();
    vlie_common::context::spawn(async move {
        if let Err(e) = client
            .request::<RegistrationRequest>(RegistrationParams { registrations })
            .await
        {
            tracing::warn!("the client refused a registration: {e}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter(capabilities: Value) -> CapabilityFilter {
        let filter = CapabilityFilter::new();
        filter.set_client(capabilities);
        filter
    }

    #[test]
    fn registration_never_precedes_execution() {
        for feature in features() {
            assert!(
                minimum_execution_level(feature.method) <= feature.level,
                "{}",
                feature.method
            );
        }
    }

    #[test]
    fn parsed_open_files_unlock_hover_signature_help_and_semantic_tokens_once() {
        let mut registrations = Registrations::default();
        let mut capabilities = ServerCapabilities::default();
        registrations.initialize(
            FixRegistry::default(),
            &filter(json!({"textDocument": {
                "hover": {"dynamicRegistration": true},
                "signatureHelp": {"dynamicRegistration": true},
                "semanticTokens": {"dynamicRegistration": true}
            }})),
            &mut capabilities,
        );
        assert!(capabilities.hover_provider.is_none());
        assert!(capabilities.signature_help_provider.is_none());
        assert!(capabilities.semantic_tokens_provider.is_none());
        assert!(registrations.due(AvailabilityLevel::Lexical).is_empty());
        let due = registrations.due(AvailabilityLevel::OpenFilesParsed);
        assert_eq!(
            due.iter().map(|r| r.method.as_str()).collect::<Vec<_>>(),
            [
                "textDocument/semanticTokens",
                "textDocument/hover",
                "textDocument/signatureHelp",
            ]
        );
        assert!(
            registrations
                .due(AvailabilityLevel::FullSemantic)
                .is_empty()
        );
    }

    /// REQ-8807: a client without dynamic registration gets every
    /// capability in the `initialize` result.
    #[test]
    fn a_static_client_gets_every_capability_at_initialize() {
        let mut registrations = Registrations::default();
        let mut capabilities = ServerCapabilities::default();
        registrations.initialize(
            FixRegistry::default(),
            &filter(json!({})),
            &mut capabilities,
        );
        let advertised = serde_json::to_value(&capabilities).unwrap();
        for feature in features() {
            assert!(
                advertised.get(feature.provider).is_some(),
                "{} isn't advertised",
                feature.method
            );
        }
        assert!(
            registrations
                .due(AvailabilityLevel::FullSemantic)
                .is_empty()
        );
    }

    /// ADR-0460: a feature's `initialize` advertisement and its
    /// registration carry the same options, the registration with the
    /// documents it selects.
    #[test]
    fn a_feature_advertises_and_registers_the_same_options() {
        for feature in features() {
            let options = feature.options_for(FixRegistry::default(), &Negotiated::default());
            let mut registered = feature.register_options(options.clone());
            let selector = registered
                .as_object_mut()
                .and_then(|options| options.remove("documentSelector"));
            assert_eq!(selector.is_some(), feature.documents, "{}", feature.method);
            match Feature::advertised(options) {
                Value::Bool(true) => assert_eq!(registered, json!({}), "{}", feature.method),
                advertised => assert_eq!(registered, advertised, "{}", feature.method),
            }
        }
    }

    #[test]
    fn parsed_documents_enable_hover_and_signature_help() {
        let mut registrations = Registrations::default();
        registrations.initialize(
            FixRegistry::default(),
            &filter(json!({"textDocument": {
                "hover": {"dynamicRegistration": true},
                "signatureHelp": {"dynamicRegistration": true}
            }})),
            &mut ServerCapabilities::default(),
        );
        assert!(registrations.due(AvailabilityLevel::Lexical).is_empty());
        let due = registrations.due(AvailabilityLevel::OpenFilesParsed);
        assert_eq!(
            due.iter().map(|r| r.method.as_str()).collect::<Vec<_>>(),
            ["textDocument/hover", "textDocument/signatureHelp"]
        );
    }

    /// REQ-1303: a dynamic client gets a capability only once its level is
    /// reached, and only once.
    #[test]
    fn a_dynamic_client_gets_a_capability_at_its_level() {
        let mut registrations = Registrations::default();
        let mut capabilities = ServerCapabilities::default();
        registrations.initialize(
            FixRegistry::default(),
            &filter(json!({"textDocument": {"diagnostic": {"dynamicRegistration": true}}})),
            &mut capabilities,
        );
        assert!(capabilities.diagnostic_provider.is_none());
        assert!(registrations.due(AvailabilityLevel::FullyParsed).is_empty());
        let due = registrations.due(AvailabilityLevel::FullSemantic);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].method, "textDocument/diagnostic");
        assert!(
            registrations
                .due(AvailabilityLevel::FullSemantic)
                .is_empty()
        );
    }
}

#[cfg(test)]
mod review_tests {
    use super::*;

    #[test]
    fn semantic_registration_requires_relative_format() {
        for dynamic in [false, true] {
            let filter = CapabilityFilter::new();
            filter.set_client(json!({"textDocument": {"semanticTokens": {
                "dynamicRegistration": dynamic, "formats": ["future"]
            }}, "workspace": {"semanticTokens": {"refreshSupport": true}}}));
            let mut registrations = Registrations::default();
            let mut capabilities = ServerCapabilities::default();
            registrations.initialize(FixRegistry::default(), &filter, &mut capabilities);
            assert!(capabilities.semantic_tokens_provider.is_none());
            assert!(
                registrations
                    .due(AvailabilityLevel::FullSemantic)
                    .iter()
                    .all(|registration| registration.method != "textDocument/semanticTokens")
            );
            assert!(filter.negotiated().semantic_format_unsupported);
            assert!(!filter.negotiated().semantic_refresh);
        }
    }

    #[test]
    fn legacy_clients_get_boolean_rename_and_code_action_providers() {
        let filter = CapabilityFilter::new();
        filter.set_client(json!({}));
        let mut registrations = Registrations::default();
        let mut capabilities = ServerCapabilities::default();
        registrations.initialize(FixRegistry::default(), &filter, &mut capabilities);
        let advertised = serde_json::to_value(capabilities).unwrap();
        assert_eq!(advertised["renameProvider"], true);
        assert_eq!(advertised["codeActionProvider"], true);
    }

    #[test]
    fn dynamic_and_static_action_options_honor_documentation_support() {
        for supports_documentation in [false, true] {
            for dynamic in [false, true] {
                let filter = CapabilityFilter::new();
                filter.set_client(json!({"textDocument": {
                    "codeAction": {
                        "dynamicRegistration": dynamic,
                        "codeActionLiteralSupport": {"codeActionKind": {"valueSet": ["quickfix"]}},
                        "documentationSupport": supports_documentation,
                    },
                    "rename": {"prepareSupport": true, "dynamicRegistration": dynamic}
                }}));
                let mut registrations = Registrations::default();
                let mut capabilities = ServerCapabilities::default();
                registrations.initialize(FixRegistry::default(), &filter, &mut capabilities);
                let advertised = serde_json::to_value(capabilities).unwrap();
                let due = registrations.due(AvailabilityLevel::FullSemantic);
                let options = if dynamic {
                    assert!(advertised.get("codeActionProvider").is_none());
                    due.iter()
                        .find(|r| r.method == "textDocument/codeAction")
                        .unwrap()
                        .register_options
                        .as_ref()
                        .unwrap()
                } else {
                    &advertised["codeActionProvider"]
                };
                assert_eq!(
                    options.get("documentation").is_some(),
                    supports_documentation
                );
                assert!(options["codeActionKinds"].is_array());
                let rename = if dynamic {
                    due.iter()
                        .find(|r| r.method == "textDocument/rename")
                        .unwrap()
                        .register_options
                        .as_ref()
                        .unwrap()
                } else {
                    &advertised["renameProvider"]
                };
                assert_eq!(rename["prepareProvider"], true);
            }
        }
    }
}

#[cfg(test)]
mod wire_tests {
    use super::*;
    use crate::guard::tests::Wire;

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
        let mut static_wire = Wire::serve(|_| {});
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
        assert_eq!(PROVIDERS.len(), features().len());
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

        let mut wire = Wire::serve(|_| {});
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
            let mut wire = Wire::serve(|_| {});
            wire.send_request(1, "initialize", json!({"processId": null, "rootUri": null,
                "capabilities": capabilities, "trace": "messages", "workDoneToken": "init-progress"
            })).await;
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
}
