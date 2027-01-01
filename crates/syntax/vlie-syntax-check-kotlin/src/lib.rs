// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Built-in Kotlin syntax analysis checks (EK2xxx).
//!
//! Diagnostic codes are defined in [`vlie_diagnostics::DiagnosticKind`].

#[cfg(test)]
use vlie_test_support as _;

mod class_object;
mod control_flow;
mod feature_gates;
mod function;
mod label;
mod literals;
mod modifier;
mod property;
mod syntax_shape;
mod version_gates;
mod when;

use std::sync::OnceLock;

use vlie_core::Language;
use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::analysis::SyntaxCheck;
use vlie_syntax::analysis::kind_scoped_check;
use vlie_syntax::parser::SyntaxNode;

/// The languages every Kotlin check applies to.
const LANGUAGES: &[Language] = &[Language::Kotlin, Language::KotlinScript];

/// Returns true if `node` (a `KT_CLASS_DECL`) is an interface.
pub(crate) fn is_interface(node: &SyntaxNode) -> bool {
    node.children_with_tokens().any(|e| {
        e.into_token()
            .map(|t| t.kind() == SyntaxKind::KT_INTERFACE_KW)
            .unwrap_or(false)
    })
}

/// Is `node`'s value required by its immediate `parent`, or is it a bare
/// statement whose result is discarded?
///
/// This is the shared expression-vs-statement position test used by the
/// syntactic-shape checks ([`syntax_shape`]) and by
/// [`when::EmptyWhenExpression`]. It mirrors the split in HIR lowering between
/// `lower_stmt_or_expr` (statement contexts: block content, loop/if bodies,
/// when-entry bodies, labeled statements — value never required) and
/// `lower_expr` (value required everywhere else, the default).
pub(crate) fn is_value_required(node: &SyntaxNode, parent: &SyntaxNode) -> bool {
    let mut current = node.clone();
    let mut parent = parent.clone();
    // Expression annotations preserve the context of the annotated expression.
    while parent.kind() == SyntaxKind::KT_ANNOTATED_EXPR {
        let Some(outer) = parent.parent() else {
            return false;
        };
        current = parent;
        parent = outer;
    }
    match parent.kind() {
        // A script's statements are children of the file.
        SyntaxKind::KT_BLOCK
        | SyntaxKind::KT_SOURCE_FILE
        | SyntaxKind::KT_LABELED_EXPR
        | SyntaxKind::KT_WHEN_ENTRY => false,
        // `if (cond) node else ...` — condition (first child) requires a value;
        // then/else branches (later children) do not.
        SyntaxKind::KT_IF_EXPR => parent.children().next().as_ref() == Some(&current),
        // `while (cond) node` — condition is first child, body is last.
        SyntaxKind::KT_WHILE_STMT => parent.children().last().as_ref() != Some(&current),
        // `do node while (cond)` — body is first child, condition is last.
        SyntaxKind::KT_DO_WHILE_STMT => parent.children().next().as_ref() != Some(&current),
        // `for (x in node) node` — iterable requires a value; body does not.
        // Body is whichever non-KT_PARAM child comes last.
        SyntaxKind::KT_FOR_STMT => {
            parent
                .children()
                .filter(|c| c.kind() != SyntaxKind::KT_PARAM)
                .last()
                .as_ref()
                != Some(&current)
        }
        _ => true,
    }
}

/// Whether the value of the `if`, `when` or `try` expression `node` is used, as
/// kotlinc's `usedAsExpression` has it. Unlike [`is_value_required`], which
/// reads only the slot `node` is in, a branch of an `if`, `when` or `try`, or
/// the last statement of its block, is used when the whole construct is.
pub(crate) fn is_used_as_expression(node: &SyntaxNode) -> bool {
    let mut current = node.clone();
    while let Some(parent) = current.parent() {
        match parent.kind() {
            SyntaxKind::KT_ANNOTATED_EXPR
            | SyntaxKind::KT_LABELED_EXPR
            | SyntaxKind::KT_TRY_EXPR
            | SyntaxKind::KT_CATCH_CLAUSE => current = parent,
            SyntaxKind::KT_WHEN_ENTRY => match parent.parent() {
                Some(when_expr) => current = when_expr,
                None => return false,
            },
            SyntaxKind::KT_IF_EXPR => {
                if parent.children().next().as_ref() == Some(&current) {
                    return true;
                }
                // Without an `else` no branch supplies the value.
                if !parent
                    .children_with_tokens()
                    .any(|c| c.kind() == SyntaxKind::KT_ELSE_KW)
                {
                    return false;
                }
                current = parent;
            }
            // Only the last statement of a branch supplies its value; a
            // function, lambda, loop, `init` or `finally` block supplies none.
            SyntaxKind::KT_BLOCK => {
                let owned_by_branch = parent.parent().is_some_and(|owner| {
                    matches!(
                        owner.kind(),
                        SyntaxKind::KT_IF_EXPR
                            | SyntaxKind::KT_WHEN_ENTRY
                            | SyntaxKind::KT_TRY_EXPR
                            | SyntaxKind::KT_CATCH_CLAUSE
                    )
                });
                if !owned_by_branch || parent.children().last().as_ref() != Some(&current) {
                    return false;
                }
                current = parent;
            }
            _ => return is_value_required(&current, &parent),
        }
    }
    false
}

/// Return all built-in Kotlin CST checks.
pub fn all_checks() -> &'static [Box<dyn SyntaxCheck>] {
    static CHECKS: OnceLock<Vec<Box<dyn SyntaxCheck>>> = OnceLock::new();
    CHECKS
        .get_or_init(|| {
            vec![
                kind_scoped_check(modifier::ModifierListCheck, &[SyntaxKind::KT_MODIFIER_LIST]),
                kind_scoped_check(control_flow::ControlFlowCheck, &[SyntaxKind::KT_JUMP_EXPR]),
                kind_scoped_check(property::PropertyDeclCheck, &[SyntaxKind::KT_PROPERTY_DECL]),
                kind_scoped_check(
                    property::GetterWithExplicitParameters,
                    &[SyntaxKind::KT_GETTER],
                ),
                kind_scoped_check(
                    class_object::MultipleCompanionObjects,
                    &[SyntaxKind::KT_CLASS_BODY],
                ),
                kind_scoped_check(class_object::ObjectDeclCheck, &[SyntaxKind::KT_OBJECT_DECL]),
                kind_scoped_check(
                    class_object::InitBlockContextCheck,
                    &[SyntaxKind::KT_INIT_BLOCK],
                ),
                kind_scoped_check(class_object::ClassDeclCheck, &[SyntaxKind::KT_CLASS_DECL]),
                kind_scoped_check(
                    class_object::ConstructorInObjectOrInterface,
                    &[
                        SyntaxKind::KT_SECONDARY_CONSTRUCTOR,
                        SyntaxKind::KT_PRIMARY_CONSTRUCTOR,
                    ],
                ),
                kind_scoped_check(
                    class_object::DataClassInvalidParameter,
                    &[SyntaxKind::KT_CLASS_DECL],
                ),
                kind_scoped_check(
                    class_object::FunInterfaceInvalidMembers,
                    &[SyntaxKind::KT_CLASS_DECL],
                ),
                kind_scoped_check(
                    class_object::FunInterfaceAbstractProperty,
                    &[SyntaxKind::KT_CLASS_DECL],
                ),
                kind_scoped_check(
                    class_object::FunInterfaceAbstractMethodWithTypeParameters,
                    &[SyntaxKind::KT_CLASS_DECL],
                ),
                kind_scoped_check(
                    class_object::FunInterfaceAbstractMethodWithDefaultValue,
                    &[SyntaxKind::KT_CLASS_DECL],
                ),
                kind_scoped_check(
                    class_object::TypeParametersInEnum,
                    &[SyntaxKind::KT_CLASS_DECL],
                ),
                kind_scoped_check(
                    class_object::TypeParametersInObject,
                    &[SyntaxKind::KT_OBJECT_DECL],
                ),
                kind_scoped_check(
                    class_object::AnnotationClassMember,
                    &[SyntaxKind::KT_CLASS_DECL],
                ),
                kind_scoped_check(
                    class_object::AnnotationClassSupertype,
                    &[SyntaxKind::KT_CLASS_DECL],
                ),
                kind_scoped_check(
                    class_object::LocalAnnotationClass,
                    &[SyntaxKind::KT_CLASS_DECL],
                ),
                kind_scoped_check(class_object::LocalValueClass, &[SyntaxKind::KT_CLASS_DECL]),
                kind_scoped_check(
                    class_object::NonPrivateOrProtectedConstructorInSealed,
                    &[SyntaxKind::KT_CLASS_DECL],
                ),
                kind_scoped_check(
                    class_object::DelegationSuperCallInEnumConstructor,
                    &[SyntaxKind::KT_CLASS_DECL],
                ),
                kind_scoped_check(
                    class_object::SupertypeInitializedWithoutPrimaryConstructor,
                    &[SyntaxKind::KT_CLASS_DECL],
                ),
                kind_scoped_check(
                    class_object::ValueClassInvalidParameters,
                    &[SyntaxKind::KT_CLASS_DECL],
                ),
                kind_scoped_check(
                    class_object::NonPrivateConstructorInEnum,
                    &[SyntaxKind::KT_CLASS_DECL],
                ),
                kind_scoped_check(
                    class_object::DataClassOwnMemberConflict,
                    &[SyntaxKind::KT_CLASS_DECL],
                ),
                kind_scoped_check(
                    class_object::ValueClassNotFinal,
                    &[SyntaxKind::KT_CLASS_DECL],
                ),
                kind_scoped_check(class_object::InnerValueClass, &[SyntaxKind::KT_CLASS_DECL]),
                kind_scoped_check(
                    class_object::ValueClassInvalidMember,
                    &[SyntaxKind::KT_CLASS_DECL],
                ),
                kind_scoped_check(
                    class_object::EnumEntryConstructorArityMismatch,
                    &[SyntaxKind::KT_CLASS_DECL],
                ),
                kind_scoped_check(function::FunDeclCheck, &[SyntaxKind::KT_FUN_DECL]),
                kind_scoped_check(
                    function::MultipleVarargParameters,
                    &[SyntaxKind::KT_PARAM_LIST, SyntaxKind::KT_CLASS_PARAM_LIST],
                ),
                kind_scoped_check(function::ReifiedWithoutInline, &[SyntaxKind::KT_TYPE_PARAM]),
                kind_scoped_check(
                    function::VarianceOnTypeParameter,
                    &[SyntaxKind::KT_TYPE_PARAM],
                ),
                kind_scoped_check(
                    function::LocalVariableWithTypeParameters,
                    &[SyntaxKind::KT_PROPERTY_DECL],
                ),
                kind_scoped_check(when::MultipleElseBranches, &[SyntaxKind::KT_WHEN_EXPR]),
                kind_scoped_check(when::ElseBranchNotLast, &[SyntaxKind::KT_WHEN_EXPR]),
                kind_scoped_check(
                    when::IllegalDeclarationInWhenSubject,
                    &[SyntaxKind::KT_WHEN_EXPR],
                ),
                kind_scoped_check(when::EmptyWhenExpression, &[SyntaxKind::KT_WHEN_EXPR]),
                kind_scoped_check(when::NoElseInWhen, &[SyntaxKind::KT_WHEN_EXPR]),
                kind_scoped_check(when::WhenStructureError, &[SyntaxKind::KT_WHEN_EXPR]),
                kind_scoped_check(literals::IntegerOverflow, &[SyntaxKind::KT_LITERAL_EXPR]),
                kind_scoped_check(
                    version_gates::WhenGuardVersionCheck,
                    &[SyntaxKind::KT_WHEN_GUARD],
                ),
                kind_scoped_check(
                    version_gates::ContextReceiverVersionCheck,
                    &[SyntaxKind::KT_CONTEXT_RECEIVER_LIST],
                ),
                kind_scoped_check(
                    version_gates::NestedTypeAliasVersionCheck,
                    &[SyntaxKind::KT_TYPEALIAS_DECL],
                ),
                kind_scoped_check(feature_gates::FeatureGateCheck, feature_gates::GATED_KINDS),
                kind_scoped_check(
                    version_gates::NameBasedDestructuringVersionCheck,
                    &[SyntaxKind::KT_DESTRUCTURING_DECL],
                ),
                kind_scoped_check(
                    label::DuplicateLabel,
                    &[SyntaxKind::KT_FUN_DECL, SyntaxKind::KT_ANONYMOUS_FUN_EXPR],
                ),
                kind_scoped_check(label::LoopJumpTarget, &[SyntaxKind::KT_JUMP_EXPR]),
                kind_scoped_check(label::ReturnLabelTarget, &[SyntaxKind::KT_JUMP_EXPR]),
                kind_scoped_check(
                    syntax_shape::SuperIsNotAnExpression,
                    &[SyntaxKind::KT_SUPER_EXPR],
                ),
                kind_scoped_check(
                    syntax_shape::AssignmentInExpressionContext,
                    &[SyntaxKind::KT_ASSIGNMENT_STMT],
                ),
                kind_scoped_check(
                    syntax_shape::WrappedLhsInAssignment,
                    &[SyntaxKind::KT_ASSIGNMENT_STMT],
                ),
                kind_scoped_check(
                    syntax_shape::VariableExpected,
                    &[
                        SyntaxKind::KT_ASSIGNMENT_STMT,
                        SyntaxKind::KT_UNARY_EXPR,
                        SyntaxKind::KT_POSTFIX_EXPR,
                    ],
                ),
                kind_scoped_check(
                    syntax_shape::InvalidIfAsExpression,
                    &[SyntaxKind::KT_IF_EXPR],
                ),
                kind_scoped_check(function::ValOrVarOnParameter, &[SyntaxKind::KT_PARAM]),
                kind_scoped_check(
                    function::InlineParameterModifierWithoutInline,
                    &[SyntaxKind::KT_PARAM],
                ),
                kind_scoped_check(
                    syntax_shape::MultipleLabelsForbidden,
                    &[SyntaxKind::KT_LABELED_EXPR],
                ),
                kind_scoped_check(
                    syntax_shape::ReturnInFunctionWithExpressionBody,
                    &[
                        SyntaxKind::KT_FUN_DECL,
                        SyntaxKind::KT_ANONYMOUS_FUN_EXPR,
                        SyntaxKind::KT_GETTER,
                        SyntaxKind::KT_SETTER,
                    ],
                ),
            ]
        })
        .as_slice()
}

#[cfg(test)]
pub(crate) mod test_support {
    use vlie_ast_kotlin::parse_kotlin;
    use vlie_core::{FileId, Language, TargetVersions};
    use vlie_diagnostics::Diagnostic;
    use vlie_syntax::analysis::{ParentMap, SyntaxCheck, run_checks};
    use vlie_syntax::parser::{AstNode, ParseMode};

    /// Parse `source` as Kotlin and run `check` against the resulting CST,
    /// against the latest target Kotlin version.
    pub fn check_kotlin(source: &str, check: impl SyntaxCheck + 'static) -> Vec<Diagnostic> {
        check_kotlin_with_version(source, check, TargetVersions::default())
    }

    /// Like [`check_kotlin`], but against an explicit target version — used by
    /// version-gating tests (see `project/specs/SPC-0180-target-language-versions.md`).
    pub fn check_kotlin_with_version(
        source: &str,
        check: impl SyntaxCheck + 'static,
        target_versions: TargetVersions,
    ) -> Vec<Diagnostic> {
        let parse = parse_kotlin(source, ParseMode::Full);
        let file = parse.tree();
        let root = file.syntax().clone();
        let parent_map = ParentMap::build(&root);
        run_checks(
            &root,
            &parent_map,
            FileId::new(0),
            Language::Kotlin,
            &[Box::new(check)],
            target_versions,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_value_required_walks_nested_annotated_exprs_iteratively() {
        let stmt_source = "fun f(x: Boolean) { @A @B if (x) 1 }";
        let stmt_parsed = vlie_ast_kotlin::parse_kotlin(stmt_source, vlie_syntax::ParseMode::Full);
        let stmt_root = SyntaxNode::new_root(stmt_parsed.green().clone());
        let stmt_if = stmt_root
            .descendants()
            .find(|n| n.kind() == SyntaxKind::KT_IF_EXPR)
            .expect("if expression in statement position");
        let stmt_parent = stmt_if.parent().expect("parent");
        assert_eq!(stmt_parent.kind(), SyntaxKind::KT_ANNOTATED_EXPR);
        assert!(
            !is_value_required(&stmt_if, &stmt_parent),
            "annotated if in block statement position does not require a value"
        );

        let val_source = "fun f(x: Boolean) { val y = @A @B if (x) 1 }";
        let val_parsed = vlie_ast_kotlin::parse_kotlin(val_source, vlie_syntax::ParseMode::Full);
        let val_root = SyntaxNode::new_root(val_parsed.green().clone());
        let val_if = val_root
            .descendants()
            .find(|n| n.kind() == SyntaxKind::KT_IF_EXPR)
            .expect("if expression in value position");
        let val_parent = val_if.parent().expect("parent");
        assert_eq!(val_parent.kind(), SyntaxKind::KT_ANNOTATED_EXPR);
        assert!(
            is_value_required(&val_if, &val_parent),
            "annotated if in initializer value position requires a value"
        );
    }
}
