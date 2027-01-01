// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The catalog of providers, their options, and availability levels.

use serde_json::{Value, json};
use vlie_salsa::AvailabilityLevel;
use {vlie_ide_edit::code_action_api::CodeActionKind, vlie_ide_code_actions::code_actions::CodeActionRegistry};

use crate::capabilities::Negotiated;

/// The diagnostic provider identifier advertised by pull diagnostics.
pub const DIAGNOSTIC_IDENTIFIER: &str = "vlie";

/// The command that explains a code action kind (REQ-9876).
pub const EXPLAIN_KIND: &str = "vlie.explainActionKind";

/// Code action provider options advertised in `initialize` and dynamic
/// registrations (`SPC-0370`, `REQ-9876`).
pub fn actions_options(fixes: CodeActionRegistry) -> Value {
    let offered = fixes.offered_kinds();
    let kinds: Vec<&str> = offered.iter().copied().map(CodeActionKind::as_str).collect();
    let documentation: Vec<Value> = offered
        .into_iter()
        .map(|kind| {
            json!({
                "kind": kind.as_str(),
                "command": {
                    "title": format!("What {} does", kind.as_str()),
                    "command": EXPLAIN_KIND,
                    "arguments": [kind.as_str()],
                },
            })
        })
        .collect();
    json!({"codeActionKinds": kinds, "resolveProvider": true, "documentation": documentation})
}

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
    pub options: fn(CodeActionRegistry) -> Value,
    /// Whether it answers on documents, so its registration selects the
    /// Java and Kotlin ones.
    pub documents: bool,
}

impl Feature {
    /// The options the client supports, shared by static and dynamic
    /// registration. Legacy clients receive the boolean advertisement.
    pub fn options_for(&self, fixes: CodeActionRegistry, negotiated: &Negotiated) -> Value {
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
    pub fn advertised(options: Value) -> Value {
        match options {
            Value::Null => Value::Bool(true),
            options => options,
        }
    }

    /// The options of its dynamic registration.
    pub fn register_options(&self, options: Value) -> Value {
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
fn none(_: CodeActionRegistry) -> Value {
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
            options: |_| crate::semantic_cache::options(),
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
            options: actions_options,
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
                    "identifier": DIAGNOSTIC_IDENTIFIER,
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
