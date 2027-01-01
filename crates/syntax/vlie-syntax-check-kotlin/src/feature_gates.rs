// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K27011 — KMultiDollarInterpolationBelowMinVersion
//! K27014 — KExplicitBackingFieldBelowMinVersion
//! K27015 — KLocalTypeAliasNotEnabled
//! K27016 — KCollectionLiteralNotEnabled
//! K27017 — KContractSyntaxNotEnabled
//!
//! Reports syntax whose language feature the file's compilation doesn't
//! enable. [`vlie_core::KOTLIN_FEATURES`] holds the release that turns each
//! feature on and its opt-in flag, so a gate here names only the feature and
//! the syntax that needs it. An experimental feature has no release, and only
//! its flag or `-XXLanguage:+Feature` admits it.

use rowan::TextRange;
use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
use vlie_syntax::parser::SyntaxNode;

/// A language feature some syntax needs.
struct FeatureGate {
    /// The feature's `LanguageFeature` name.
    feature: &'static str,
    code: DiagnosticKind,
    /// Where `node` uses the feature, or `None` when it doesn't.
    used_at: fn(node: &SyntaxNode) -> Option<TextRange>,
}

const GATES: &[FeatureGate] = &[
    FeatureGate {
        feature: "MultiDollarInterpolation",
        code: DiagnosticKind::KMultiDollarInterpolationBelowMinVersion,
        used_at: multi_dollar_prefix,
    },
    FeatureGate {
        feature: "ExplicitBackingFields",
        code: DiagnosticKind::KExplicitBackingFieldBelowMinVersion,
        used_at: explicit_backing_field,
    },
    FeatureGate {
        feature: "LocalTypeAliases",
        code: DiagnosticKind::KLocalTypeAliasNotEnabled,
        used_at: local_type_alias,
    },
    FeatureGate {
        feature: "CollectionLiterals",
        code: DiagnosticKind::KCollectionLiteralNotEnabled,
        used_at: collection_literal_value,
    },
    FeatureGate {
        feature: "ContractSyntaxV2",
        code: DiagnosticKind::KContractSyntaxNotEnabled,
        used_at: contract_clause,
    },
];

/// The `$$` prefix of a string template.
fn multi_dollar_prefix(node: &SyntaxNode) -> Option<TextRange> {
    if node.kind() != SyntaxKind::KT_STRING_TEMPLATE_EXPR {
        return None;
    }
    node.children_with_tokens()
        .find(|e| e.kind() == SyntaxKind::INTERPOLATION_PREFIX)
        .map(|prefix| prefix.text_range())
}

fn explicit_backing_field(node: &SyntaxNode) -> Option<TextRange> {
    (node.kind() == SyntaxKind::KT_BACKING_FIELD).then(|| node.text_range())
}

/// A `typealias` in a function, lambda, or initializer block. K27009 gates
/// one in a class body.
fn local_type_alias(node: &SyntaxNode) -> Option<TextRange> {
    let local = node.kind() == SyntaxKind::KT_TYPEALIAS_DECL
        && node.parent().is_some_and(|parent| {
            !matches!(
                parent.kind(),
                SyntaxKind::KT_SOURCE_FILE | SyntaxKind::KT_CLASS_BODY
            )
        });
    local.then(|| node.text_range())
}

/// A `[...]` that isn't an annotation argument or the default value of an
/// annotation class's parameter, where the feature isn't needed.
fn collection_literal_value(node: &SyntaxNode) -> Option<TextRange> {
    if node.kind() != SyntaxKind::KT_COLLECTION_LITERAL_EXPR {
        return None;
    }
    for ancestor in node.ancestors().skip(1) {
        match ancestor.kind() {
            SyntaxKind::KT_COLLECTION_LITERAL_EXPR => return None,
            SyntaxKind::KT_ANNOTATION => return None,
            SyntaxKind::KT_CLASS_DECL if is_annotation_class(&ancestor) => return None,
            SyntaxKind::KT_CLASS_BODY | SyntaxKind::KT_BLOCK | SyntaxKind::KT_CLASS_DECL => break,
            _ => {}
        }
    }
    Some(node.text_range())
}

fn is_annotation_class(node: &SyntaxNode) -> bool {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .flat_map(|modifiers| modifiers.children_with_tokens())
        .filter_map(|e| e.into_token())
        .any(|t| t.kind() == SyntaxKind::IDENT && t.text() == "annotation")
}

/// The effects of a `contract [...]` clause. kotlinc checks the clause only
/// in a file that imports from `kotlin.contracts`, without which no effect
/// resolves and it ignores the clause.
fn contract_clause(node: &SyntaxNode) -> Option<TextRange> {
    if !matches!(
        node.kind(),
        SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_GETTER | SyntaxKind::KT_SETTER
    ) {
        return None;
    }
    let mut clause = node
        .children_with_tokens()
        .filter(|e| !e.kind().is_trivia())
        .skip_while(|e| {
            e.as_token()
                .is_none_or(|t| t.kind() != SyntaxKind::IDENT || t.text() != "contract")
        })
        .skip(1);
    let open = clause
        .next()
        .filter(|e| e.kind() == SyntaxKind::L_BRACKET)?;
    let range = match clause.find(|e| e.kind() == SyntaxKind::R_BRACKET) {
        Some(close) => open.text_range().cover(close.text_range()),
        None => open.text_range(),
    };
    imports_contracts(node).then_some(range)
}

fn imports_contracts(node: &SyntaxNode) -> bool {
    node.ancestors()
        .last()
        .into_iter()
        .flat_map(|root| root.children())
        .filter(|c| c.kind() == SyntaxKind::KT_IMPORT_DIRECTIVE)
        .any(|import| {
            let mut segments = import
                .children()
                .filter(|c| c.kind() == SyntaxKind::KT_NAME_REF);
            segments
                .next()
                .is_some_and(|n| n.text().to_string().trim() == "kotlin")
                && segments.next().is_some_and(|n| n.text() == "contracts")
        })
}

/// Reports each use of a feature of [`GATES`] the compilation doesn't enable.
pub(super) struct FeatureGateCheck;

/// The node kinds [`FeatureGateCheck`] inspects.
pub(super) const GATED_KINDS: &[SyntaxKind] = &[
    SyntaxKind::KT_COLLECTION_LITERAL_EXPR,
    SyntaxKind::KT_STRING_TEMPLATE_EXPR,
    SyntaxKind::KT_BACKING_FIELD,
    SyntaxKind::KT_TYPEALIAS_DECL,
    SyntaxKind::KT_FUN_DECL,
    SyntaxKind::KT_GETTER,
    SyntaxKind::KT_SETTER,
];

impl SyntaxCheck for FeatureGateCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::KMultiDollarInterpolationBelowMinVersion,
            DiagnosticKind::KExplicitBackingFieldBelowMinVersion,
            DiagnosticKind::KLocalTypeAliasNotEnabled,
            DiagnosticKind::KCollectionLiteralNotEnabled,
            DiagnosticKind::KContractSyntaxNotEnabled,
        ]
    }

    fn name(&self) -> &'static str {
        "KFeatureGateCheck"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        file: FileId,
        language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        self.visit_with_context(
            node,
            parent_map,
            &SyntaxContext::new(Default::default()),
            file,
            language,
            out,
        );
    }

    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        context: &SyntaxContext,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        for gate in GATES {
            if context
                .target_versions()
                .kotlin_feature_enabled(gate.feature)
            {
                continue;
            }
            if let Some(range) = (gate.used_at)(node) {
                out.push(Diagnostic::new(gate.code, range));
            }
        }
    }
}
