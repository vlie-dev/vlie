// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Constructs javac's parser rejects by their shape, each reported where
//! javac reports it.
//!
//! J01078 — ArrayCreationDimensionAndInitializer
//! J01079 — ArrayDimensionMissing
//! J01080 — ArrayCreationWithDiamond
//! J01081 — DefaultLabelNotAllowed
//! J01082 — GuardNotAllowed
//! J01084 — VarargsAndOldArraySyntax
//! J01085 — RecordComponentOldArraySyntax
//! J01086 — ReceiverArrayOrVarargs
//! J01087 — RestrictedTypeNotAllowed
//! J01088 — AnnotationOnClassLiteral
//! J01089 — DotClassExpected
//! J01090 — CreationArgumentsExpected
//! J01091 — DimensionAfterEmptyBrackets
//! J01092 — TypeArgumentsWithoutQualifier
//! J01093 — NonSealedSpelling
//! J01094 — UnnamedVariableWithoutInitializer
//! J02010 — ModifierNotAllowed, on a pattern
//! J01101 — AnnotationValueMustBeNameValue
//! J01103 — InvalidMethodDeclaration, a method with no result type
//! J01104 — InvalidYield, an unqualified call of a method named `yield`
//! J14019 — InitializerInInterface
//! J14020 — RecordComponentModifier

mod expressions;

use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use super::restricted::single_ident;
use vlie_syntax::analysis::{
    ParentMap, SyntaxCheck, SyntaxContext, checked_after_construct, reported_after_construct,
};
use vlie_syntax::parser::{SyntaxNode, SyntaxToken};

pub(super) use expressions::unqualified_yield_callee;

pub(super) struct StructureCheck;

impl SyntaxCheck for StructureCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JArrayCreationDimensionAndInitializer,
            DiagnosticKind::JArrayDimensionMissing,
            DiagnosticKind::JArrayCreationWithDiamond,
            DiagnosticKind::JDefaultLabelNotAllowed,
            DiagnosticKind::JGuardNotAllowed,
            DiagnosticKind::JVarargsAndOldArraySyntax,
            DiagnosticKind::JRecordComponentOldArraySyntax,
            DiagnosticKind::JReceiverArrayOrVarargs,
            DiagnosticKind::JRestrictedTypeNotAllowed,
            DiagnosticKind::JAnnotationOnClassLiteral,
            DiagnosticKind::JDotClassExpected,
            DiagnosticKind::JCreationArgumentsExpected,
            DiagnosticKind::JDimensionAfterEmptyBrackets,
            DiagnosticKind::JTypeArgumentsWithoutQualifier,
            DiagnosticKind::JNonSealedSpelling,
            DiagnosticKind::JCompactSourceFileWithPackage,
            DiagnosticKind::JUnnamedVariableWithoutInitializer,
            DiagnosticKind::JModifierNotAllowed,
            DiagnosticKind::JInitializerInInterface,
            DiagnosticKind::JRecordComponentModifier,
            DiagnosticKind::JAnnotationValueMustBeNameValue,
            DiagnosticKind::JInvalidMethodDeclaration,
            DiagnosticKind::JInvalidYield,
            DiagnosticKind::ReferenceTypeRequired,
            DiagnosticKind::UnexpectedType,
        ]
    }

    fn name(&self) -> &'static str {
        "JStructureCheck"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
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
        use SyntaxKind::*;
        let release = context.java_version();
        match node.kind() {
            NEW_ARRAY_EXPR => expressions::array_creation(node, out),
            NEW_EXPR => expressions::new_expr(node, out),
            SWITCH_RULE | SWITCH_CASE => case_labels(node, context, out),
            PARAM => parameter(node, release, out),
            RECORD_COMPONENT => record_component(node, out),
            LOCAL_VAR_DECL
                if vlie_core::JavaFeature::UnnamedVariables.status(release)
                    == vlie_core::FeatureStatus::Final =>
            {
                unnamed_without_initializer(node, out);
            }
            FIELD_DECL => restricted_var_type(node, release, out),
            CLASS_DECL | INTERFACE_DECL | ENUM_DECL | RECORD_DECL | ANNOTATION_DECL => {
                restricted_declaration_name(node, release, out);
            }
            CLASS_TYPE => restricted_type_use(node, release, out),
            TYPE_PATTERN => type_pattern(node, release, out),
            CLASS_LITERAL_EXPR => expressions::class_literal(node, out),
            METHOD_REF_EXPR => expressions::method_ref_constructor(node, out),
            NAME_EXPR => expressions::type_name_expr(node, out),
            ANNOTATION => expressions::annotation_elements(node, out),
            CONSTRUCTOR_DECL => constructor_name(node, out),
            CALL_EXPR => expressions::call_expr(node, release, out),
            MODIFIER_LIST => non_sealed_spelling(node, out),
            SOURCE_FILE => compact_source_package(node, out),
            INITIALIZER_BLOCK
                if node
                    .parent()
                    .and_then(|body| body.parent())
                    .is_some_and(|decl| {
                        matches!(decl.kind(), INTERFACE_DECL | ANNOTATION_DECL)
                    }) =>
            {
                let at = node
                    .children()
                    .find(|c| c.kind() == BLOCK)
                    .map_or_else(|| node.text_range(), |b| b.text_range());
                out.push(Diagnostic::new(DiagnosticKind::JInitializerInInterface, at));
            }
            _ => {}
        }
    }
}

/// JLS 7.3: a compact source file's class is in the unnamed package.
fn compact_source_package(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let implicit_class = node.children().any(|c| {
        c.kind() == SyntaxKind::CLASS_DECL
            && !c
                .children_with_tokens()
                .any(|t| t.kind() == SyntaxKind::CLASS_KW)
    });
    if implicit_class
        && let Some(package) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::PACKAGE_DECL)
    {
        out.push(Diagnostic::new(
            DiagnosticKind::JCompactSourceFileWithPackage,
            package.text_range(),
        ));
    }
}

/// A constructor whose name isn't its class's: javac reads `m() {}` in a
/// class `C` as a method with its result type missing, and so does it in an
/// anonymous class and a compact source file's class, which have no
/// constructor of that name. In an interface javac finds the method's name
/// missing instead, a parse error this check leaves alone.
fn constructor_name(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let Some(name) = node.children().find(|c| c.kind() == NAME) else {
        return;
    };
    let owner = node.parent().and_then(|body| body.parent());
    if owner
        .as_ref()
        .is_some_and(|o| matches!(o.kind(), INTERFACE_DECL | ANNOTATION_DECL))
    {
        return;
    }
    let class_name = owner.as_ref().and_then(|owner| match owner.kind() {
        CLASS_DECL | ENUM_DECL | RECORD_DECL => owner
            .children()
            .find(|c| c.kind() == NAME)
            .and_then(|n| name_token(&n)),
        _ => None,
    });
    let Some(name_token) = name_token(&name) else {
        return;
    };
    if class_name.as_ref().map(|t| t.text()) != Some(name_token.text()) {
        out.push(Diagnostic::new(
            DiagnosticKind::JInvalidMethodDeclaration,
            name_token.text_range(),
        ));
    }
}

/// The identifier a `NAME` node holds, its trivia aside.
fn name_token(name: &SyntaxNode) -> Option<SyntaxToken> {
    name.children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
}

/// `default` among other labels, and a guard after a label holding no
/// pattern (JLS 14.11.1).
fn case_labels(node: &SyntaxNode, context: &SyntaxContext, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let elements: Vec<_> = node
        .children_with_tokens()
        .take_while(|e| !matches!(e.kind(), ARROW | COLON))
        .filter(|e| !e.kind().is_trivia())
        .collect();
    let guard = elements.iter().position(|e| {
        e.as_token()
            .is_some_and(|t| t.kind() == IDENT && t.text() == "when")
    });
    let label_slice = match guard {
        Some(at) => &elements[..at],
        None => &elements,
    };
    let starts_with_case = label_slice.first().is_some_and(|e| e.kind() == CASE_KW);
    if starts_with_case && let Some(default) = label_slice.iter().find(|e| e.kind() == DEFAULT_KW) {
        let is_null = |e: &rowan::NodeOrToken<SyntaxNode, SyntaxToken>| {
            e.kind() == LITERAL_EXPR
                && e.as_node()
                    .is_some_and(|n| n.children_with_tokens().any(|t| t.kind() == NULL_LITERAL))
        };
        let null_default = matches!(
            label_slice,
            [case_kw, null_expr, comma, default_kw]
                if case_kw.kind() == CASE_KW
                    && is_null(null_expr)
                    && comma.kind() == COMMA
                    && default_kw.kind() == DEFAULT_KW
        );
        if !null_default
            && super::version_gates::feature_available(
                vlie_core::JavaFeature::PatternMatchingSwitch,
                context,
            )
        {
            out.push(Diagnostic::new(
                DiagnosticKind::JDefaultLabelNotAllowed,
                default.text_range(),
            ));
        }
    }
    if let Some(at) = guard {
        let pattern_label = elements[..at]
            .iter()
            .any(|e| matches!(e.kind(), TYPE_PATTERN | RECORD_PATTERN | UNNAMED_PATTERN));
        if !pattern_label {
            out.push(checked_after_construct(
                Diagnostic::new(DiagnosticKind::JGuardNotAllowed, elements[at].text_range()),
                &elements[elements.len() - 1],
            ));
        }
    }
}

fn parameter(node: &SyntaxNode, release: vlie_core::JavaVersion, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let varargs = token_of(node, ELLIPSIS);
    let receiver = token_of(node, THIS_KW);
    let brackets_after_name = node
        .children()
        .skip_while(|c| c.kind() != NAME)
        .find(|c| c.kind() == DIMENSIONS);
    let receiver_brackets = node.children().find(|c| c.kind() == DIMENSIONS);
    if let Some(receiver) = &receiver {
        if varargs.is_some() || receiver_brackets.is_some() {
            out.push(reported_after_construct(
                Diagnostic::new(
                    DiagnosticKind::JReceiverArrayOrVarargs,
                    receiver.text_range(),
                ),
                &receiver.clone().into(),
            ));
        }
    } else if varargs.is_some()
        && let Some(brackets) = &brackets_after_name
    {
        out.push(Diagnostic::new(
            DiagnosticKind::JVarargsAndOldArraySyntax,
            brackets.text_range(),
        ));
    }
    let in_lambda = node.ancestors().skip(1).find_map(|a| match a.kind() {
        LAMBDA_EXPR => Some(true),
        METHOD_DECL | CONSTRUCTOR_DECL => Some(false),
        _ => None,
    });
    if in_lambda == Some(false)
        && release.restricts_type_name("var")
        && let Some(var) = node.children().find(|c| c.kind() == VAR_TYPE)
        && !var.children().any(|c| c.kind() == TYPE_ARG_LIST)
    {
        push_restricted(var.text_range(), "var", out);
    }
}

fn record_component(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let tokens: Vec<_> = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia())
        .collect();
    if let Some(range) = tokens.iter().enumerate().find_map(|(i, token)| {
        if is_modifier_keyword(token.kind()) || token.kind() == IDENT && token.text() == "sealed" {
            Some(token.text_range())
        } else if token.kind() == IDENT
            && token.text() == "non"
            && let Some(suffix) = tokens.get(i + 1..i + 3)
            && suffix[0].kind() == MINUS
            && suffix[1].kind() == IDENT
            && suffix[1].text() == "sealed"
        {
            Some(token.text_range().cover(suffix[1].text_range()))
        } else {
            None
        }
    }) {
        out.push(Diagnostic::new(
            DiagnosticKind::JRecordComponentModifier,
            range,
        ));
    }
    if let Some(brackets) = node
        .children()
        .skip_while(|c| c.kind() != NAME)
        .find(|c| c.kind() == DIMENSIONS)
    {
        out.push(Diagnostic::new(
            DiagnosticKind::JRecordComponentOldArraySyntax,
            brackets.text_range(),
        ));
    }
}

fn is_modifier_keyword(kind: SyntaxKind) -> bool {
    use SyntaxKind::*;
    matches!(
        kind,
        FINAL_KW
            | STATIC_KW
            | PUBLIC_KW
            | PROTECTED_KW
            | PRIVATE_KW
            | ABSTRACT_KW
            | TRANSIENT_KW
            | VOLATILE_KW
            | SYNCHRONIZED_KW
            | NATIVE_KW
            | STRICTFP_KW
            | DEFAULT_KW
    )
}

/// `int _;` as a statement or `for`-init: an unnamed local needs its
/// initializer (JLS 14.4.2, 14.14.1.1).
fn unnamed_without_initializer(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    if !node
        .parent()
        .is_some_and(|p| matches!(p.kind(), BLOCK | SWITCH_CASE | SWITCH_RULE | FOR_STMT))
    {
        return;
    }
    for declarator in node.children().filter(|c| c.kind() == DECLARATOR) {
        let unnamed = declarator
            .children()
            .find(|c| c.kind() == NAME)
            .is_some_and(|n| vlie_syntax::positioning::source_text(&n) == "_");
        if unnamed && token_of(&declarator, EQ).is_none() {
            let range = declarator.text_range();
            out.push(
                Diagnostic::new(DiagnosticKind::JUnnamedVariableWithoutInitializer, range)
                    .with_reported_at(range.end()),
            );
        }
    }
}

/// `var` on a field (JLS 14.4: `var` types only a local variable).
fn restricted_var_type(
    node: &SyntaxNode,
    release: vlie_core::JavaVersion,
    out: &mut Vec<Diagnostic>,
) {
    if release.restricts_type_name("var")
        && let Some(var) = node.children().find(|c| c.kind() == SyntaxKind::VAR_TYPE)
        && !var
            .children()
            .any(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST)
    {
        push_restricted(var.text_range(), "var", out);
    }
}

fn restricted_declaration_name(
    node: &SyntaxNode,
    release: vlie_core::JavaVersion,
    out: &mut Vec<Diagnostic>,
) {
    let name = node.children().find(|c| c.kind() == SyntaxKind::NAME);
    if let Some((text, range)) = name.and_then(|name| single_ident(&name))
        && release.restricts_type_name(&text)
    {
        push_restricted(range, &text, out);
    }
}

/// A simple type named by a restricted identifier, `yield g()`.
fn restricted_type_use(
    node: &SyntaxNode,
    release: vlie_core::JavaVersion,
    out: &mut Vec<Diagnostic>,
) {
    let refs: Vec<SyntaxNode> = node
        .children()
        .filter(|c| c.kind() == SyntaxKind::NAME_REF)
        .collect();
    if let [only] = refs.as_slice()
        && let Some((text, range)) = single_ident(only)
        && release.restricts_type_name(&text)
    {
        let diagnostic = Diagnostic::with_args(
            DiagnosticKind::JRestrictedTypeNotAllowed,
            range,
            [text.clone()],
        );
        let position = (text == "record"
            && !node
                .children()
                .any(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST))
        .then(|| record_header_end(node))
        .flatten();
        out.push(match position {
            Some(position) => diagnostic.with_reported_at(position),
            None => diagnostic,
        });
    }
}

fn record_header_end(ty: &SyntaxNode) -> Option<rowan::TextSize> {
    let decl = ty.parent()?;
    if !matches!(
        decl.kind(),
        SyntaxKind::FIELD_DECL | SyntaxKind::LOCAL_VAR_DECL
    ) {
        return None;
    }
    let declarator = decl
        .children()
        .find(|child| child.kind() == SyntaxKind::DECLARATOR)?;
    let name = declarator
        .children()
        .find(|child| child.kind() == SyntaxKind::NAME)?;
    single_ident(&name).map(|(_, range)| range.end())
}

fn type_pattern(node: &SyntaxNode, release: vlie_core::JavaVersion, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let top_level = node
        .parent()
        .is_some_and(|p| matches!(p.kind(), INSTANCEOF_EXPR | SWITCH_CASE | SWITCH_RULE));
    if top_level
        && release.restricts_type_name("var")
        && let Some(var) = node.children().find(|c| c.kind() == VAR_TYPE)
    {
        push_restricted(var.text_range(), "var", out);
    }
    let declares = node.children().any(|c| c.kind() == NAME);
    let typed = node
        .children()
        .any(|c| !matches!(c.kind(), MODIFIER_LIST | NAME));
    if !declares
        && typed
        && let Some(modifier) = node
            .children()
            .find(|c| c.kind() == MODIFIER_LIST)
            .and_then(|list| list.children_with_tokens().find(|e| e.kind() == FINAL_KW))
    {
        out.push(Diagnostic::new(
            DiagnosticKind::JModifierNotAllowed,
            modifier.text_range(),
        ));
    }
}

/// `non - sealed` is no keyword: `non-sealed` admits no white space.
fn non_sealed_spelling(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let tokens: Vec<SyntaxToken> = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .collect();
    for (i, token) in tokens.iter().enumerate() {
        if token.kind() != SyntaxKind::MINUS {
            continue;
        }
        let before = tokens[..i].iter().rev().find(|t| !t.kind().is_trivia());
        let after = tokens[i + 1..].iter().find(|t| !t.kind().is_trivia());
        if let (Some(before), Some(after)) = (before, after)
            && before.text() == "non"
            && after.text() == "sealed"
            && (tokens[i - 1].kind().is_trivia()
                || tokens.get(i + 1).is_some_and(|t| t.kind().is_trivia()))
        {
            out.push(Diagnostic::new(
                DiagnosticKind::JNonSealedSpelling,
                before.text_range().cover(after.text_range()),
            ));
        }
    }
}

fn push_restricted(range: rowan::TextRange, name: &str, out: &mut Vec<Diagnostic>) {
    out.push(Diagnostic::with_args(
        DiagnosticKind::JRestrictedTypeNotAllowed,
        range,
        [smol_str::SmolStr::new(name)],
    ));
}

fn token_of(node: &SyntaxNode, kind: SyntaxKind) -> Option<SyntaxToken> {
    node.children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == kind)
}
