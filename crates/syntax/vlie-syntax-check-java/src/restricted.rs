// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J27015 — RestrictedTypeNameBelowRelease
//! J27016 — FutureRestrictedTypeName
//! J27017 — UnderscoreIdentifierBelowRelease9
//! J27018 — FutureYieldStatement
//!
//! The warnings javac gives where a release still accepts an identifier a
//! later release restricts (JLS 3.9): a type named, or a type use naming,
//! `var` or `yield` below the release that restricted it, the same for
//! `record`, `sealed` and `permits`, which javac words as a future
//! restriction, and `_` as an identifier at Java 8.

use vlie_core::{FileId, JavaVersion, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
use vlie_syntax::parser::SyntaxNode;

/// One of the two restricted-name warnings, over the names it covers.
pub(super) struct RestrictedNameBelowRelease {
    kind: DiagnosticKind,
    names: &'static [&'static str],
}

/// `var` and `yield`, which javac reports as restricted from a release.
pub(super) const RESTRICTED_BELOW_RELEASE: RestrictedNameBelowRelease =
    RestrictedNameBelowRelease {
        kind: DiagnosticKind::RestrictedTypeNameBelowRelease,
        names: &["var", "yield"],
    };

/// `record`, `sealed` and `permits`, which javac reports as names that may
/// become restricted.
pub(super) const FUTURE_RESTRICTED: RestrictedNameBelowRelease = RestrictedNameBelowRelease {
    kind: DiagnosticKind::FutureRestrictedTypeName,
    names: &["record", "sealed", "permits"],
};

impl RestrictedNameBelowRelease {
    /// The restricted name `text` is, when it is one of this warning's
    /// names and `release` is below the release that restricts it.
    fn warns(&self, text: &str, release: JavaVersion) -> bool {
        self.names.contains(&text) && !release.restricts_type_name(text)
    }
}

impl SyntaxCheck for RestrictedNameBelowRelease {
    fn codes(&self) -> &'static [DiagnosticKind] {
        match self.kind {
            DiagnosticKind::RestrictedTypeNameBelowRelease => {
                &[DiagnosticKind::RestrictedTypeNameBelowRelease]
            }
            _ => &[DiagnosticKind::FutureRestrictedTypeName],
        }
    }

    fn name(&self) -> &'static str {
        "JRestrictedNameBelowRelease"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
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
        use SyntaxKind::*;
        let release = context.java_version();
        vlie_runtime::counters::record_check(self.kind);
        let found = match node.kind() {
            CLASS_DECL | INTERFACE_DECL | ENUM_DECL | RECORD_DECL | ANNOTATION_DECL => node
                .children()
                .find(|c| c.kind() == NAME)
                .and_then(|name| single_ident(&name)),
            // A simple type name, but not in a position javac leaves alone.
            CLASS_TYPE if !unchecked_type_position(node) => {
                let refs: Vec<SyntaxNode> =
                    node.children().filter(|c| c.kind() == NAME_REF).collect();
                match refs.as_slice() {
                    [only] => single_ident(only),
                    _ => None,
                }
            }
            // `var` the parser reads as an inferred type, a local's or a
            // lambda parameter's, names a type `var` below Java 10.
            VAR_TYPE if !unchecked_type_position(node) => Some(("var".into(), node.text_range())),
            _ => None,
        };
        if let Some((text, at)) = found
            && self.warns(&text, release)
        {
            // javac reports a restricted name that types a local variable at
            // the variable's name, outside the type, so the type keeps its
            // range and records that position (ADR-0531).
            let d = Diagnostic::with_args(self.kind, at, [text]);
            out.push(match local_variable_name(node) {
                Some(offset) => d.with_reported_at(offset),
                None => d,
            });
        }
    }
}

/// Where javac reports a restricted name that types a local variable: the
/// name of the declaration's first variable, or of an enhanced `for`'s
/// variable, as javac's parser checks the type once it has read that name.
/// `None` for a type anywhere else, such as a field's, a parameter's or a
/// method's, which javac reports at the type.
fn local_variable_name(ty: &SyntaxNode) -> Option<rowan::TextSize> {
    let decl = ty
        .ancestors()
        .skip(1)
        .find(|a| a.kind() != SyntaxKind::ARRAY_TYPE)?;
    let name = match decl.kind() {
        SyntaxKind::LOCAL_VAR_DECL => decl
            .children()
            .find(|c| c.kind() == SyntaxKind::DECLARATOR)?
            .children()
            .find(|c| c.kind() == SyntaxKind::NAME)?,
        SyntaxKind::FOR_EACH_STMT => decl.children().find(|c| c.kind() == SyntaxKind::NAME)?,
        _ => return None,
    };
    single_ident(&name).map(|(_, range)| range.start())
}

/// The identifier a `NAME` or `NAME_REF` holds, with its range, when it
/// holds exactly one.
pub(super) fn single_ident(node: &SyntaxNode) -> Option<(smol_str::SmolStr, rowan::TextRange)> {
    let idents: Vec<_> = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| t.kind() == SyntaxKind::IDENT)
        .collect();
    match idents.as_slice() {
        [only] => Some((smol_str::SmolStr::new(only.text()), only.text_range())),
        _ => None,
    }
}

/// Whether a type, or the element type of the array type holding it, sits
/// where javac 25 reads a name and not a type, and so gives no warning: the
/// class an instance or array creation creates, a class literal's type, a
/// method reference's type qualifier and a type a `throws` clause lists. A
/// type argument of any of them is a type use, and its parent is a type
/// argument, not one of these.
fn unchecked_type_position(node: &SyntaxNode) -> bool {
    node.ancestors()
        .skip(1)
        .find(|a| !matches!(a.kind(), SyntaxKind::ARRAY_TYPE | SyntaxKind::NAME_EXPR))
        .is_some_and(|a| {
            matches!(
                a.kind(),
                SyntaxKind::NEW_EXPR
                    | SyntaxKind::NEW_ARRAY_EXPR
                    | SyntaxKind::CLASS_LITERAL_EXPR
                    | SyntaxKind::METHOD_REF_EXPR
                    | SyntaxKind::THROWS_LIST
            )
        })
}

/// A use of the type `yield` below Java 14, which javac's resolution warns of
/// beside the restricted-name warning. A declaration of such a type has the
/// first warning only.
pub(super) struct YieldTypeReference;

impl SyntaxCheck for YieldTypeReference {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::RestrictedTypeReference]
    }

    fn name(&self) -> &'static str {
        "JYieldTypeReference"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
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
        if node.kind() != SyntaxKind::CLASS_TYPE || unchecked_type_position(node) {
            return;
        }
        vlie_runtime::counters::record_check(DiagnosticKind::RestrictedTypeReference);
        let refs: Vec<SyntaxNode> = node
            .children()
            .filter(|c| c.kind() == SyntaxKind::NAME_REF)
            .collect();
        if let [only] = refs.as_slice()
            && let Some((text, at)) = single_ident(only)
            && text == "yield"
            && !context.java_version().restricts_type_name("yield")
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::RestrictedTypeReference,
                at,
                [text],
            ));
        }
    }
}

/// `_` as an identifier at Java 8, which javac accepts with a warning that
/// it is a keyword from Java 9.
pub(super) struct UnderscoreIdentifierBelowRelease9;

impl SyntaxCheck for UnderscoreIdentifierBelowRelease9 {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::UnderscoreIdentifierBelowRelease9]
    }

    fn name(&self) -> &'static str {
        "JUnderscoreIdentifierBelowRelease9"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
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
        if context.java_version() >= JavaVersion(9) {
            return;
        }
        vlie_runtime::counters::record_check(DiagnosticKind::UnderscoreIdentifierBelowRelease9);
        if let Some((text, at)) = single_ident(node)
            && text == "_"
        {
            out.push(Diagnostic::new(
                DiagnosticKind::UnderscoreIdentifierBelowRelease9,
                at,
            ));
        }
    }
}

/// An unqualified call of a method named `yield` below Java 14, which javac
/// accepts with a warning that `yield` starts a statement from Java 14.
pub(super) struct FutureYieldStatement;

impl SyntaxCheck for FutureYieldStatement {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::FutureYieldStatement]
    }

    fn name(&self) -> &'static str {
        "JFutureYieldStatement"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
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
        if context.java_version() >= JavaVersion(14) {
            return;
        }
        vlie_runtime::counters::record_check(DiagnosticKind::FutureYieldStatement);
        if node.kind() == SyntaxKind::CALL_EXPR {
            if let Some(callee) = super::structure::unqualified_yield_callee(node) {
                out.push(Diagnostic::new(
                    DiagnosticKind::FutureYieldStatement,
                    callee,
                ));
            }
            return;
        }
        if super::control_flow::is_call_below_release_14(node, context)
            && let Some(keyword) = node
                .children_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.text() == "yield")
        {
            out.push(Diagnostic::new(
                DiagnosticKind::FutureYieldStatement,
                keyword.text_range(),
            ));
        }
    }
}
