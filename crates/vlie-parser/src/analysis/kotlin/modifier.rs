// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K02009 — KDuplicateModifier
//! K02010 — KConflictingModifiers
//! K02011 — KModifierNotApplicable

use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language, SyntaxKind};

use crate::analysis::{ParentMap, SyntaxCheck};
use crate::parser::SyntaxNode;

/// Collect all soft-keyword modifier texts and their ranges from a `KT_MODIFIER_LIST`.
/// Annotations (`@…`) are skipped — they're not keyword modifiers.
#[cfg(test)]
fn modifier_idents(node: &SyntaxNode) -> Vec<(String, rowan::TextRange)> {
    node.children_with_tokens()
        .filter_map(|e| {
            let tok = e.into_token()?;
            if tok.kind() == SyntaxKind::IDENT {
                Some((tok.text().to_string(), tok.text_range()))
            } else {
                None
            }
        })
        .collect()
}

/// The set of known soft-keyword modifiers for Kotlin.
#[cfg(test)]
fn is_kt_modifier(text: &str) -> bool {
    matches!(
        text,
        "abstract"
            | "final"
            | "open"
            | "annotation"
            | "sealed"
            | "data"
            | "override"
            | "lateinit"
            | "inner"
            | "enum"
            | "companion"
            | "inline"
            | "value"
            | "noinline"
            | "crossinline"
            | "reified"
            | "vararg"
            | "suspend"
            | "tailrec"
            | "operator"
            | "infix"
            | "external"
            | "const"
            | "expect"
            | "actual"
            | "public"
            | "private"
            | "protected"
            | "internal"
            | "out"
            | "in"
    )
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum KtModifier {
    Abstract,
    Final,
    Open,
    Annotation,
    Sealed,
    Data,
    Override,
    Lateinit,
    Inner,
    Enum,
    Companion,
    Inline,
    Value,
    Noinline,
    Crossinline,
    Reified,
    Vararg,
    Suspend,
    Tailrec,
    Operator,
    Infix,
    External,
    Const,
    Expect,
    Actual,
    Public,
    Private,
    Protected,
    Internal,
    Out,
    In,
}

impl KtModifier {
    fn parse(text: &str) -> Option<Self> {
        let modifier = match text {
            "abstract" => Self::Abstract,
            "final" => Self::Final,
            "open" => Self::Open,
            "annotation" => Self::Annotation,
            "sealed" => Self::Sealed,
            "data" => Self::Data,
            "override" => Self::Override,
            "lateinit" => Self::Lateinit,
            "inner" => Self::Inner,
            "enum" => Self::Enum,
            "companion" => Self::Companion,
            "inline" => Self::Inline,
            "value" => Self::Value,
            "noinline" => Self::Noinline,
            "crossinline" => Self::Crossinline,
            "reified" => Self::Reified,
            "vararg" => Self::Vararg,
            "suspend" => Self::Suspend,
            "tailrec" => Self::Tailrec,
            "operator" => Self::Operator,
            "infix" => Self::Infix,
            "external" => Self::External,
            "const" => Self::Const,
            "expect" => Self::Expect,
            "actual" => Self::Actual,
            "public" => Self::Public,
            "private" => Self::Private,
            "protected" => Self::Protected,
            "internal" => Self::Internal,
            "out" => Self::Out,
            "in" => Self::In,
            _ => return None,
        };
        Some(modifier)
    }

    fn bit(self) -> u64 {
        1 << self as u8
    }
}

/// Mutually exclusive modifier pairs for Kotlin.
#[cfg(test)]
fn conflicting(a: &str, b: &str) -> bool {
    matches!(
        (a, b),
        ("public", "private")
            | ("public", "protected")
            | ("public", "internal")
            | ("private", "protected")
            | ("private", "internal")
            | ("protected", "internal")
            | ("abstract", "final")
            | ("open", "final")
    ) || matches!(
        (b, a),
        ("public", "private")
            | ("public", "protected")
            | ("public", "internal")
            | ("private", "protected")
            | ("private", "internal")
            | ("protected", "internal")
            | ("abstract", "final")
            | ("open", "final")
    )
}

fn conflicting_modifiers(a: KtModifier, b: KtModifier) -> bool {
    matches!(
        (a, b),
        (KtModifier::Public, KtModifier::Private)
            | (KtModifier::Public, KtModifier::Protected)
            | (KtModifier::Public, KtModifier::Internal)
            | (KtModifier::Private, KtModifier::Protected)
            | (KtModifier::Private, KtModifier::Internal)
            | (KtModifier::Protected, KtModifier::Internal)
            | (KtModifier::Abstract, KtModifier::Final)
            | (KtModifier::Open, KtModifier::Final)
    ) || matches!(
        (b, a),
        (KtModifier::Public, KtModifier::Private)
            | (KtModifier::Public, KtModifier::Protected)
            | (KtModifier::Public, KtModifier::Internal)
            | (KtModifier::Private, KtModifier::Protected)
            | (KtModifier::Private, KtModifier::Internal)
            | (KtModifier::Protected, KtModifier::Internal)
            | (KtModifier::Abstract, KtModifier::Final)
            | (KtModifier::Open, KtModifier::Final)
    )
}

fn modifier_not_applicable_to_kind(modifier: KtModifier, parent: SyntaxKind) -> bool {
    match modifier {
        KtModifier::Const => !matches!(parent, SyntaxKind::KT_PROPERTY_DECL),
        KtModifier::Lateinit => !matches!(parent, SyntaxKind::KT_PROPERTY_DECL),
        KtModifier::Vararg => !matches!(parent, SyntaxKind::KT_PARAM | SyntaxKind::KT_CLASS_PARAM),
        KtModifier::Reified => !matches!(parent, SyntaxKind::KT_TYPE_PARAM),
        KtModifier::Tailrec | KtModifier::Operator | KtModifier::Infix => {
            !matches!(parent, SyntaxKind::KT_FUN_DECL)
        }
        _ => false,
    }
}

/// A visibility modifier needs a declaration to apply to, and a constructor
/// parameter without `val` or `var` declares no property.
fn visibility_on_plain_class_param(modifier: KtModifier, parent: &SyntaxNode) -> bool {
    matches!(
        modifier,
        KtModifier::Public | KtModifier::Private | KtModifier::Protected | KtModifier::Internal
    ) && parent.kind() == SyntaxKind::KT_CLASS_PARAM
        && !parent
            .children_with_tokens()
            .any(|e| matches!(e.kind(), SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW))
}

pub(super) struct ModifierListCheck;

impl SyntaxCheck for ModifierListCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::KDuplicateModifier,
            DiagnosticKind::KModifierNotApplicable,
            DiagnosticKind::KConflictingModifiers,
        ]
    }

    fn name(&self) -> &'static str {
        "KModifierList"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_MODIFIER_LIST {
            return;
        }
        let parent = node.parent();
        let mut seen = 0u64;
        let mut first_modifiers = Vec::new();
        let mut conflict = None;

        for child in node.children_with_tokens() {
            let Some(token) = child.into_token() else {
                continue;
            };
            if token.kind() != SyntaxKind::IDENT {
                continue;
            }
            let Some(modifier) = KtModifier::parse(token.text()) else {
                continue;
            };
            let range = token.text_range();
            let bit = modifier.bit();
            if seen & bit != 0 {
                out.push(Diagnostic::new(DiagnosticKind::KDuplicateModifier, range));
            } else {
                for &(existing, _) in &first_modifiers {
                    if conflict.is_none() && conflicting_modifiers(existing, modifier) {
                        conflict = Some(range);
                    }
                }
                seen |= bit;
                first_modifiers.push((modifier, range));
            }
            if parent.as_ref().is_some_and(|parent| {
                modifier_not_applicable_to_kind(modifier, parent.kind())
                    || visibility_on_plain_class_param(modifier, parent)
            }) {
                out.push(Diagnostic::new(
                    DiagnosticKind::KModifierNotApplicable,
                    range,
                ));
            }
        }

        if let Some(range) = conflict {
            out.push(Diagnostic::new(
                DiagnosticKind::KConflictingModifiers,
                range,
            ));
        }
    }
}

#[cfg(test)]
pub(super) struct DuplicateModifier;

#[cfg(test)]
impl SyntaxCheck for DuplicateModifier {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KDuplicateModifier]
    }

    fn name(&self) -> &'static str {
        "KDuplicateModifier"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_MODIFIER_LIST {
            return;
        }
        let mut seen: Vec<String> = Vec::new();
        for (text, range) in modifier_idents(node) {
            if !is_kt_modifier(&text) {
                continue;
            }
            if seen.contains(&text) {
                out.push(Diagnostic::new(DiagnosticKind::KDuplicateModifier, range));
            } else {
                seen.push(text);
            }
        }
    }
}

#[cfg(test)]
pub(super) struct ConflictingModifiers;

#[cfg(test)]
impl SyntaxCheck for ConflictingModifiers {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KConflictingModifiers]
    }

    fn name(&self) -> &'static str {
        "KConflictingModifiers"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_MODIFIER_LIST {
            return;
        }
        let mods = modifier_idents(node);
        let filtered: Vec<_> = mods.iter().filter(|(t, _)| is_kt_modifier(t)).collect();

        for (i, (a, _)) in filtered.iter().enumerate() {
            for (b, range) in &filtered[i + 1..] {
                if conflicting(a, b) {
                    out.push(Diagnostic::new(
                        DiagnosticKind::KConflictingModifiers,
                        *range,
                    ));
                    return;
                }
            }
        }
    }
}

/// Modifiers that are not applicable to certain declaration kinds.
///
/// Currently checks: `const` on non-property declarations, `lateinit` on non-property,
/// `abstract`/`open` on local declarations, `vararg` outside parameter lists.
#[cfg(test)]
pub(super) struct ModifierNotApplicable;

#[cfg(test)]
impl SyntaxCheck for ModifierNotApplicable {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KModifierNotApplicable]
    }

    fn name(&self) -> &'static str {
        "KModifierNotApplicable"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_MODIFIER_LIST {
            return;
        }
        let Some(parent_kind) = node.parent().map(|p| p.kind()) else {
            return;
        };

        for (text, range) in modifier_idents(node) {
            if !is_kt_modifier(&text) {
                continue;
            }
            if modifier_not_applicable_to(&text, parent_kind) {
                out.push(Diagnostic::new(
                    DiagnosticKind::KModifierNotApplicable,
                    range,
                ));
            }
        }
    }
}

#[cfg(test)]
fn modifier_not_applicable_to(modifier: &str, parent: SyntaxKind) -> bool {
    match modifier {
        // `const` only valid on top-level/companion-object property declarations
        "const" => !matches!(parent, SyntaxKind::KT_PROPERTY_DECL),
        // `lateinit` only valid on var property declarations (checked separately)
        "lateinit" => !matches!(parent, SyntaxKind::KT_PROPERTY_DECL),
        // `vararg` only valid on function/class parameters
        "vararg" => !matches!(parent, SyntaxKind::KT_PARAM | SyntaxKind::KT_CLASS_PARAM),
        // `reified` only valid on type parameters
        "reified" => !matches!(parent, SyntaxKind::KT_TYPE_PARAM),
        // `tailrec`/`operator`/`infix`/`suspend`/`inline`/`external`/`noinline`/`crossinline` only on functions
        "tailrec" | "operator" | "infix" => !matches!(parent, SyntaxKind::KT_FUN_DECL),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;

    use super::*;

    fn check_kotlin(source: &str, check: impl SyntaxCheck + 'static) -> Vec<Diagnostic> {
        use crate::parser::AstNode;
        let parse = crate::parser::parse_kotlin(source, crate::parser::ParseMode::Full);
        let file = parse.tree();
        let root = file.syntax().clone();
        let parent_map = crate::analysis::ParentMap::build(&root);
        crate::analysis::run_checks(
            &root,
            &parent_map,
            vlie_common::FileId::new(0),
            Language::Kotlin,
            &[Box::new(check)],
            vlie_common::TargetVersions::default(),
        )
    }

    #[test]
    fn duplicate_open_detected() {
        let diags = check_kotlin("open open class Foo", DuplicateModifier);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KDuplicateModifier);
    }

    #[test]
    fn no_duplicate_modifiers_ok() {
        let diags = check_kotlin("open class Foo", DuplicateModifier);
        assert!(diags.is_empty());
    }

    #[test]
    fn abstract_final_conflict() {
        let diags = check_kotlin("abstract final class Foo", ConflictingModifiers);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KConflictingModifiers);
    }

    #[test]
    fn abstract_open_not_conflicting() {
        // `abstract open` is redundant but valid Kotlin — compiler emits REDUNDANT_MODIFIER, not error
        let diags = check_kotlin("open abstract class Foo {}", ConflictingModifiers);
        assert!(diags.is_empty());
    }

    #[test]
    fn abstract_override_not_conflicting() {
        // `abstract override` is valid and required when re-abstracting a concrete inherited method
        let diags = check_kotlin(
            "abstract class A { abstract override fun f(): String }",
            ConflictingModifiers,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn public_private_conflict() {
        let diags = check_kotlin(
            "class Foo { public private val x: Int = 1 }",
            ConflictingModifiers,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KConflictingModifiers);
    }

    #[test]
    fn no_conflict_ok() {
        let diags = check_kotlin("open class Foo", ConflictingModifiers);
        assert!(diags.is_empty());
    }

    #[test]
    fn const_on_function_not_applicable() {
        let diags = check_kotlin("const fun f() {}", ModifierNotApplicable);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KModifierNotApplicable);
    }
}
