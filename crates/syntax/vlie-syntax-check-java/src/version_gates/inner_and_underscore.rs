// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Underscore release rules (`UnderscoreCheck`) and inner-class static member
//! validation (`StaticMembersOfInnerClasses`).

use vlie_core::{FeatureStatus, FileId, JavaFeature, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind, JavacStage};
use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
use vlie_syntax::parser::SyntaxNode;

use super::features::{has_modifier, name_range};
use super::{gate, preview_is_current};

/// The `_` rules of JLS 3.9 and 6.1. From Java 9 on `_` is a keyword; from
/// the release that finalized unnamed variables it may declare an unnamed
/// local variable, exception parameter, lambda parameter or pattern binding,
/// and nothing else. Java 8 still accepts it as an identifier.
pub(crate) struct UnderscoreCheck;

impl SyntaxCheck for UnderscoreCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JUnderscoreAsIdentifier,
            DiagnosticKind::JUnderscoreNotAllowed,
            DiagnosticKind::JPreviewFeatureDisabled,
            DiagnosticKind::PreviewFeatureUse,
            DiagnosticKind::JUnderscoreWithBrackets,
        ]
    }

    fn name(&self) -> &'static str {
        "JUnderscoreCheck"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        context: &SyntaxContext,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        let is_underscore = match node.kind() {
            SyntaxKind::UNNAMED_PATTERN => true,
            SyntaxKind::NAME | SyntaxKind::NAME_REF => node
                .children_with_tokens()
                .filter_map(|c| c.into_token())
                .filter(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| t.text() == "_")
                .eq([true]),
            _ => false,
        };
        if !is_underscore || context.java_version() < vlie_core::JavaVersion(9) {
            return;
        }
        let underscore = (node.kind() == SyntaxKind::UNNAMED_PATTERN)
            .then(|| {
                node.children_with_tokens()
                    .filter_map(|c| c.into_token())
                    .find(|t| t.kind() == SyntaxKind::IDENT)
            })
            .flatten();
        let range = underscore.map_or(node.text_range(), |t| t.text_range());
        if may_declare_unnamed(node, parent_map) {
            gate(JavaFeature::UnnamedVariables, context, range, out);
            if JavaFeature::UnnamedVariables.status(context.java_version()) == FeatureStatus::Final
                && node
                    .next_sibling()
                    .is_some_and(|next| next.kind() == SyntaxKind::DIMENSIONS)
            {
                out.push(Diagnostic::new(
                    DiagnosticKind::JUnderscoreWithBrackets,
                    range,
                ));
            }
            return;
        }
        let kind = match JavaFeature::UnnamedVariables.status(context.java_version()) {
            FeatureStatus::Final => DiagnosticKind::JUnderscoreNotAllowed,
            _ => DiagnosticKind::JUnderscoreAsIdentifier,
        };
        out.push(Diagnostic::new(kind, range));
    }
}

/// Whether `_` at `node` stands where JLS 6.1 lets it declare an unnamed
/// variable: a local variable, including one of `for` or a resource, an
/// exception parameter, a lambda parameter, or a pattern.
fn may_declare_unnamed(node: &SyntaxNode, parent_map: &ParentMap) -> bool {
    use SyntaxKind::*;
    if node.kind() == UNNAMED_PATTERN {
        return match node.parent().map(|p| p.kind()) {
            Some(RECORD_PATTERN) => true,
            Some(SWITCH_CASE | SWITCH_RULE) => node.children().any(|c| c.kind() == MODIFIER_LIST),
            _ => false,
        };
    }
    if node.kind() != NAME {
        return false;
    }
    let Some(parent) = node.parent() else {
        return false;
    };
    match parent.kind() {
        TYPE_PATTERN | LAMBDA_EXPR | LOCAL_VAR_DECL | CATCH_CLAUSE | FOR_EACH_STMT => true,
        PARAM_LIST => parent.parent().is_some_and(|p| p.kind() == LAMBDA_EXPR),
        DECLARATOR => parent.parent().is_some_and(|p| p.kind() == LOCAL_VAR_DECL),
        PARAM => {
            parent_map.ancestors(&parent).find_map(|a| match a.kind() {
                CATCH_CLAUSE | LAMBDA_EXPR | FOR_EACH_STMT | RESOURCE_LIST => Some(true),
                METHOD_DECL | CONSTRUCTOR_DECL | RECORD_DECL => Some(false),
                _ => None,
            }) == Some(true)
        }
        _ => false,
    }
}

/// Below release 16 an inner class declares no static member but a constant
/// variable (JLS 8.1.3 of release 15): javac reports, while it attributes the
/// class, each static field or method and each member interface, enum or
/// record, and a `static` member class as a modifier not allowed there.
/// Unlike a gate it reports every member, not the first use in the file.
pub(super) fn static_members_of_inner_class(
    body: &SyntaxNode,
    context: &SyntaxContext,
    out: &mut Vec<Diagnostic>,
) {
    use SyntaxKind::*;
    let feature = JavaFeature::StaticMembersOfInnerClasses;
    let forced = context.target_versions().java_force_preview;
    let member_kind = match feature.status_in(context.target_versions()) {
        FeatureStatus::Final => return,
        FeatureStatus::Preview if preview_is_current(context) => {
            if context.java_preview() {
                if !forced {
                    return;
                }
                DiagnosticKind::PreviewFeatureUse
            } else {
                DiagnosticKind::JPreviewFeatureDisabled
            }
        }
        FeatureStatus::Preview | FeatureStatus::Absent => {
            vlie_diagnostics::java_feature_code(feature)
        }
    };
    if !is_inner_class_body(body) {
        return;
    }
    let row = feature.row();
    for member in body.children() {
        let at = match member.kind() {
            FIELD_DECL if has_modifier(&member, STATIC_KW) && !declares_constant(&member) => member
                .descendants()
                .find(|d| d.kind() == NAME)
                .map_or_else(|| member.text_range(), |n| n.text_range()),
            METHOD_DECL if has_modifier(&member, STATIC_KW) => name_range(&member),
            INITIALIZER_BLOCK if member.children_with_tokens().any(|t| t.kind() == STATIC_KW) => {
                member.text_range()
            }
            INTERFACE_DECL | ENUM_DECL | ANNOTATION_DECL => declaration_keyword(&member),
            CLASS_DECL if has_modifier(&member, STATIC_KW) => {
                let modifier = member
                    .children()
                    .find(|c| c.kind() == MODIFIER_LIST)
                    .and_then(|ml| {
                        ml.children_with_tokens()
                            .filter_map(|e| e.into_token())
                            .find(|t| t.kind() == STATIC_KW)
                    });
                if let Some(modifier) = modifier {
                    let class_kw = member
                        .children_with_tokens()
                        .filter_map(|e| e.into_token())
                        .find(|t| t.kind() == CLASS_KW);
                    let d = if member_kind == DiagnosticKind::PreviewFeatureUse {
                        Diagnostic::with_args(
                            DiagnosticKind::PreviewFeatureUse,
                            modifier.text_range(),
                            [smol_str::SmolStr::new(row.name)],
                        )
                    } else {
                        Diagnostic::new(DiagnosticKind::JModifierNotAllowed, modifier.text_range())
                    };
                    out.push(match class_kw {
                        Some(kw) => d.with_reported_at(kw.text_range().start()),
                        None => d,
                    });
                }
                continue;
            }
            _ => continue,
        };
        let diagnostic = if member_kind == DiagnosticKind::JFeatureBelowMinVersion {
            Diagnostic::with_args(
                member_kind,
                at,
                [
                    smol_str::SmolStr::new(row.name),
                    smol_str::SmolStr::new(row.release.0.to_string()),
                ],
            )
            .with_javac_stage(JavacStage::Attribution)
        } else {
            Diagnostic::with_args(member_kind, at, [smol_str::SmolStr::new(row.name)])
                .with_javac_stage(JavacStage::Attribution)
        };
        out.push(diagnostic);
    }
}

/// Whether `body` is an inner class's (JLS 8.1.3): a local or anonymous
/// class's, or a member class's that isn't `static` and isn't a member of an
/// interface, whose member classes are static.
fn is_inner_class_body(body: &SyntaxNode) -> bool {
    use SyntaxKind::*;
    let Some(owner) = body.parent() else {
        return false;
    };
    match owner.kind() {
        NEW_EXPR | ENUM_CONSTANT => true,
        CLASS_DECL => {
            if has_modifier(&owner, STATIC_KW) {
                return false;
            }
            match owner.parent().map(|p| p.kind()) {
                Some(BLOCK | SWITCH_CASE | ENUM_BODY) => true,
                Some(CLASS_BODY) => owner
                    .parent()
                    .and_then(|outer_body| outer_body.parent())
                    .is_some_and(|outer| {
                        matches!(
                            outer.kind(),
                            CLASS_DECL | RECORD_DECL | NEW_EXPR | ENUM_CONSTANT
                        )
                    }),
                _ => false,
            }
        }
        _ => false,
    }
}

/// Whether a `CLASS_TYPE` names `String` or `java.lang.String` (ignoring type
/// annotations and trivia, with no type arguments).
fn is_string_type(ty: &SyntaxNode) -> bool {
    if ty.children().any(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST) {
        return false;
    }
    let segments: Vec<_> = ty
        .children()
        .filter(|c| c.kind() == SyntaxKind::NAME_REF)
        .filter_map(|n| {
            n.children_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| t.text().to_string())
        })
        .collect();
    let refs: Vec<&str> = segments.iter().map(String::as_str).collect();
    refs == ["String"] || refs == ["java", "lang", "String"]
}

/// Whether a `static` field declaration declares constant variables only: it
/// is `final`, of a primitive type or `String`, and each declarator has an
/// initializer built of literals, names and operators. A name may not be a
/// constant, so this can take a declaration javac rejects for one it
/// accepts, never the reverse.
fn declares_constant(field: &SyntaxNode) -> bool {
    use SyntaxKind::*;
    if !has_modifier(field, FINAL_KW) {
        return false;
    }
    let constant_type = field
        .children()
        .any(|c| c.kind() == PRIMITIVE_TYPE || (c.kind() == CLASS_TYPE && is_string_type(&c)));
    let declarators: Vec<_> = field
        .children()
        .filter(|c| c.kind() == DECLARATOR)
        .collect();
    constant_type
        && !declarators.is_empty()
        && declarators.iter().all(|d| {
            let Some(init) = d
                .children()
                .find(|c| c.kind() != NAME && c.kind() != DIMENSIONS)
            else {
                return false;
            };
            init.descendants_with_tokens().all(|e| match e {
                rowan::NodeOrToken::Node(n) => matches!(
                    n.kind(),
                    LITERAL_EXPR
                        | NAME_EXPR
                        | NAME_REF
                        | FIELD_ACCESS_EXPR
                        | BINARY_EXPR
                        | UNARY_EXPR
                        | PAREN_EXPR
                        | TERNARY_EXPR
                        | CAST_EXPR
                        | PRIMITIVE_TYPE
                        | CLASS_TYPE
                ),
                rowan::NodeOrToken::Token(_) => true,
            })
        })
}

/// The keyword that starts a type declaration, after its modifiers.
fn declaration_keyword(node: &SyntaxNode) -> rowan::TextRange {
    node.children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| !t.kind().is_trivia())
        .map_or_else(|| node.text_range(), |t| t.text_range())
}
