// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K02009 — KDuplicateModifier
//! K02010 — KConflictingModifiers
//! K02011 — KModifierNotApplicable

use vlie_core::{FileId, KotlinVersion, KotlincChange, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
use vlie_syntax::parser::SyntaxNode;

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
}

/// How two modifiers of one list combine, as in `kotlinc`'s table.
///
/// The pairs `kotlinc` only warns about are compatible here.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Compatibility {
    Compatible,
    Repeated,
    Incompatible,
    /// Incompatible on everything but a class, interface or object.
    CompatibleForClassesOnly,
}

/// `inline_value_conflict` says whether the compiler takes `inline value` for an
/// error, which depends on its version.
fn compatibility(
    first: KtModifier,
    second: KtModifier,
    inline_value_conflict: bool,
) -> Compatibility {
    use KtModifier as M;

    if first == second {
        return Compatibility::Repeated;
    }
    let both_in = |group: &[M]| group.contains(&first) && group.contains(&second);
    if matches!(
        (first, second),
        (M::Private, M::Open | M::Abstract) | (M::Open | M::Abstract, M::Private)
    ) {
        Compatibility::CompatibleForClassesOnly
    } else if both_in(&[M::In, M::Out])
        || both_in(&[M::Private, M::Protected, M::Public, M::Internal])
        // `open` is only redundant to `abstract`, and `abstract` to `sealed`.
        || (both_in(&[M::Abstract, M::Open, M::Final, M::Sealed])
            && !both_in(&[M::Abstract, M::Open])
            && !both_in(&[M::Abstract, M::Sealed]))
        || (both_in(&[
            M::Data,
            M::Open,
            M::Inner,
            M::Abstract,
            M::Sealed,
            M::Inline,
            M::Value,
            M::Expect,
        ]) && (first == M::Data || second == M::Data))
        || (both_in(&[M::Inline, M::Value]) && inline_value_conflict)
        || (both_in(&[M::Const, M::Abstract, M::Open, M::Override])
            && (first == M::Const || second == M::Const))
        || both_in(&[M::Private, M::Override])
        || both_in(&[M::Crossinline, M::Noinline])
        || both_in(&[M::Sealed, M::Inner])
        || both_in(&[M::Expect, M::Actual])
    {
        Compatibility::Incompatible
    } else {
        Compatibility::Compatible
    }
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

/// Whether `owner` is a star projection a type is written with, which takes no
/// modifier. The type arguments of a call aren't written types.
fn is_star_projection_of_type(owner: &SyntaxNode) -> bool {
    owner.kind() == SyntaxKind::KT_TYPE_PROJECTION
        && owner
            .children_with_tokens()
            .any(|e| e.kind() == SyntaxKind::STAR)
        && owner
            .parent()
            .and_then(|list| list.parent())
            .is_some_and(|applied| applied.kind() != SyntaxKind::KT_CALL_EXPR)
}

/// One modifier of a list, and whether it already has its error.
struct ListedModifier {
    kind: KtModifier,
    range: rowan::TextRange,
    reported: bool,
}

impl ListedModifier {
    fn report(&mut self, code: DiagnosticKind, out: &mut Vec<Diagnostic>) {
        if !self.reported {
            self.reported = true;
            out.push(Diagnostic::new(code, self.range));
        }
    }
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
        _node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        _out: &mut Vec<Diagnostic>,
    ) {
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
        if node.kind() != SyntaxKind::KT_MODIFIER_LIST {
            return;
        }
        let parent = node.parent();
        // Modifiers with no declaration after them are one syntax error.
        if parent
            .as_ref()
            .is_some_and(|parent| parent.kind() == SyntaxKind::ERROR)
        {
            return;
        }
        let owner_is_class = parent.as_ref().is_some_and(|parent| {
            matches!(
                parent.kind(),
                SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL
            )
        });
        let on_star_projection = parent.as_ref().is_some_and(is_star_projection_of_type);
        let modifiers = node.children_with_tokens().filter_map(|child| {
            let token = child.into_token()?;
            if !matches!(token.kind(), SyntaxKind::IDENT | SyntaxKind::KT_IN_KW) {
                return None;
            }
            Some((KtModifier::parse(token.text())?, token.text_range()))
        });

        // As in `kotlinc`, a modifier gets at most one error: each is compared
        // with those before it, then checked against its declaration.
        let versions = context.target_versions();
        let inline_value_conflict = versions.kotlin < KotlinVersion::V2_5
            && versions.kotlinc_has(KotlincChange::InlineValueConflict);
        let mut earlier: Vec<ListedModifier> = Vec::new();
        for (kind, range) in modifiers {
            let mut current = ListedModifier {
                kind,
                range,
                reported: false,
            };
            let mut repeated = false;
            for first in &mut earlier {
                match compatibility(first.kind, kind, inline_value_conflict) {
                    Compatibility::Compatible => {}
                    Compatibility::CompatibleForClassesOnly if owner_is_class => {}
                    Compatibility::Repeated => {
                        repeated = true;
                        current.report(DiagnosticKind::KDuplicateModifier, out);
                    }
                    Compatibility::Incompatible | Compatibility::CompatibleForClassesOnly => {
                        first.report(DiagnosticKind::KConflictingModifiers, out);
                        current.report(DiagnosticKind::KConflictingModifiers, out);
                    }
                }
            }
            if parent.as_ref().is_some_and(|parent| {
                modifier_not_applicable_to_kind(kind, parent.kind())
                    || visibility_on_plain_class_param(kind, parent)
            }) {
                current.report(DiagnosticKind::KModifierNotApplicable, out);
            }
            // `kotlinc` checks these apart from the declarations' modifiers, so
            // a repeated or conflicting one has this error too.
            if on_star_projection {
                out.push(Diagnostic::new(
                    DiagnosticKind::KModifierNotApplicable,
                    range,
                ));
            }
            // Later occurrences of the same kind already have an error.
            // Their compatibility with future modifiers is identical to
            // the first occurrence, which precedes them in source order.
            if !repeated {
                earlier.push(current);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use vlie_diagnostics::DiagnosticKind;

    use super::*;

    fn check_kotlin(source: &str) -> Vec<Diagnostic> {
        use vlie_syntax::parser::AstNode;
        let parse = vlie_ast_kotlin::parse_kotlin(source, vlie_syntax::parser::ParseMode::Full);
        let file = parse.tree();
        let root = file.syntax().clone();
        let parent_map = vlie_syntax::analysis::ParentMap::build(&root);
        vlie_syntax::analysis::run_checks(
            &root,
            &parent_map,
            vlie_core::FileId::new(0),
            Language::Kotlin,
            &[Box::new(ModifierListCheck)],
            vlie_core::TargetVersions::default(),
        )
    }

    #[test]
    fn inline_value_conflicts_where_the_compiler_says_so() {
        for conflict in [true, false] {
            assert_eq!(
                compatibility(KtModifier::Inline, KtModifier::Value, conflict)
                    == Compatibility::Incompatible,
                conflict
            );
        }
    }

    #[test]
    fn duplicate_open_detected() {
        let diags = check_kotlin("open open class Foo");
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KDuplicateModifier);
    }

    #[test]
    fn no_duplicate_modifiers_ok() {
        let diags = check_kotlin("open class Foo");
        assert!(diags.is_empty());
    }

    #[test]
    fn abstract_final_conflict() {
        let diags = check_kotlin("abstract final class Foo");
        assert_eq!(diags.len(), 2);
        assert!(
            diags
                .iter()
                .all(|d| d.kind == DiagnosticKind::KConflictingModifiers)
        );
    }

    #[test]
    fn abstract_open_not_conflicting() {
        // `abstract open` is redundant but valid Kotlin — compiler emits REDUNDANT_MODIFIER, not error
        let diags = check_kotlin("open abstract class Foo {}");
        assert!(diags.is_empty());
    }

    #[test]
    fn abstract_override_not_conflicting() {
        // `abstract override` is valid and required when re-abstracting a concrete inherited method
        let diags = check_kotlin("abstract class A { abstract override fun f(): String }");
        assert!(diags.is_empty());
    }

    #[test]
    fn public_private_conflict() {
        let diags = check_kotlin("class Foo { public private val x: Int = 1 }");
        assert_eq!(diags.len(), 2);
        assert!(
            diags
                .iter()
                .all(|d| d.kind == DiagnosticKind::KConflictingModifiers)
        );
    }

    #[test]
    fn no_conflict_ok() {
        let diags = check_kotlin("open class Foo");
        assert!(diags.is_empty());
    }

    #[test]
    fn const_on_function_not_applicable() {
        let diags = check_kotlin("const fun f() {}");
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KModifierNotApplicable);
    }
}
