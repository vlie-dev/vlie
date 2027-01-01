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
use serde_json::Value;
use vlie_ide_code_actions::code_actions::CodeActionRegistry;
use vlie_salsa::AvailabilityLevel;

use crate::capabilities::CapabilityFilter;
use crate::server::ServerState;

pub use vlie_lsp_protocol::registration_features::{Feature, document_selector, features};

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

/// Whether the client registers `feature` dynamically.
pub fn dynamic(filter: &CapabilityFilter, feature: &Feature) -> bool {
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
        fixes: CodeActionRegistry,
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
    vlie_runtime::context::spawn(async move {
        if let Err(e) = client
            .request::<RegistrationRequest>(RegistrationParams { registrations })
            .await
        {
            tracing::warn!("the client refused a registration: {e}");
        }
    });
}
