// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa-free Kotlin CST syntax and version-gate validation checks.
//!
//! Diagnostic codes are defined in [`vlie_diagnostics::DiagnosticKind`].
//!
//! # Testing
//!
//! The companion unit tests construct small CST inputs and execute only the
//! registered check under test. No external processes or project state are
//! needed. Tests use parsed inputs or explicitly constructed public CSTs.
//! Gold fixtures guard the assembled parsing and diagnostic pipeline.
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Class and object declarations enforce constructor shape | pure data structure or algorithm | REQ-6255 | `tests/crates/vlie-syntax-check-kotlin-tests/src/class_object.rs::constructor_in_object_detected` |
//! | Data class parameters reject non-properties and varargs | pure data structure or algorithm | REQ-6256 | `tests/crates/vlie-syntax-check-kotlin-tests/src/class_object.rs::data_class_non_property_parameter_detected` |
//! | Return context is restored after nested declarations | pure data structure or algorithm | REQ-6503 | `tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs::return_scope_tracks_nested_declarations` |
//! | Flags and stable releases admit only eligible features | pure data structure or algorithm | REQ-6863 | `tests/crates/vlie-syntax-check-kotlin-tests/src/feature_gates.rs::each_feature_needs_its_release_or_its_opt_in` |
//! | A recovered contract clause reports its opening bracket unless enabled | pure data structure or algorithm | REQ-6883 | `tests/crates/vlie-syntax-check-kotlin-tests/src/feature_gates.rs::recovered_contract_clause_anchors_the_opening_bracket` |
//! | Direct feature visits use the default target | pure data structure or algorithm | REQ-6881 | `tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs::direct_feature_visits_use_the_default_target` |
//! | Destructuring checks cover both supported syntax forms | pure data structure or algorithm | REQ-8175 | `tests/crates/vlie-syntax-check-kotlin-tests/src/version_gates.rs::name_based_destructuring_full_and_bracket_fire_below_2_5` |
//! | Function checks report each offending parameter | pure data structure or algorithm | REQ-5678 | `tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs::parameter_checks_report_each_offending_token` |
//! | Label ownership stops at lexical scope boundaries | pure data structure or algorithm | REQ-6548 | `tests/crates/vlie-syntax-check-kotlin-tests/src/label.rs::duplicate_label_ignores_nested_function_scope` |
//! | Loop headers and bodies resolve distinct jump targets | pure data structure or algorithm | REQ-6501 | `tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs::jumps_in_loop_headers_and_bodies_resolve_distinct_targets` |
//! | Signed and unsigned integer limits apply across radices | pure data structure or algorithm | REQ-5516 | `tests/crates/vlie-syntax-check-kotlin-tests/src/literals.rs::integer_ranges_match_kotlinc` |
//! | Modifier compatibility reports exact diagnostics for all conflict groups in both orders | pure data structure or algorithm | REQ-5660 | `tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs::modifier_compatibility_is_symmetric_and_checks_every_conflict_group` |
//! | Class modality reports exactly the expected diagnostics, including no errors on compatible modifiers | pure data structure or algorithm | REQ-5659, REQ-5660 | `tests/crates/vlie-syntax-check-kotlin-tests/src/modifier.rs::class_modality_has_no_unexpected_modifier_diagnostics` |
//! | Inline value modifier conflicts respect compiler and language version | pure data structure or algorithm | REQ-5660 | `tests/crates/vlie-syntax-check-kotlin-tests/src/compatibility.rs::inline_value_conflicts_where_the_compiler_says_so` |
//! | Modifiers report at most one declaration diagnostic per token | pure data structure or algorithm | REQ-5659 | `tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs::modifier_reports_conflicts_at_most_once_per_token` |
//! | Property rules distinguish initializers and delegates | pure data structure or algorithm | REQ-5665 | `tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs::property_decisions_distinguish_initializers_accessors_and_delegates` |
//! | Assignment targets must have a variable shape | pure data structure or algorithm | REQ-6603 | `tests/crates/vlie-syntax-check-kotlin-tests/src/syntax_shape.rs::literal_lhs_detected` |
//! | Annotated if expressions preserve their value context | pure data structure or algorithm | REQ-5617 | `tests/crates/vlie-syntax-check-kotlin-tests/src/value_required.rs::annotated_if_keeps_value_context` |
//! | Nested annotation wrappers inherit the assignment's eventual statement or value context | pure data structure or algorithm | REQ-5615 | `tests/crates/vlie-syntax-check-kotlin-tests/src/value_required.rs::is_value_required_walks_nested_annotated_exprs_iteratively` |
//! | An assignment keeps the context of its expression annotations | pure data structure or algorithm | REQ-5615 | `tests/crates/vlie-syntax-check-kotlin-tests/src/value_required.rs::annotated_assignments_require_a_value_only_when_the_outer_expression_does` |
//! | When statements and expressions have different exhaustiveness rules | pure data structure or algorithm | REQ-6656 | `tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs::subjectless_when_needs_an_unguarded_else_only_in_value_position` |
//! | Every registered check owns a diagnostic and applies to Kotlin and scripts | pure data structure or algorithm | — | `tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs::registry_has_unique_diagnostic_owners_and_exact_language_scope` |
//! | Conflicting and misplaced modifiers emit structural diagnostics | pure data structure or algorithm | REQ-8149 | `tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs::modifier_reports_conflicts_at_most_once_per_token` |
//! | Break and continue require an enclosing loop or resolvable target | pure data structure or algorithm | REQ-8149 | `tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs::jumps_in_loop_headers_and_bodies_resolve_distinct_targets` |
//! | Return requires an enclosing function or permitted body | pure data structure or algorithm | REQ-8149 | `tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs::return_scope_tracks_nested_declarations` |
//! | A const property requires initialization | pure data structure or algorithm | REQ-8149 | `tests/crates/vlie-syntax-check-kotlin-tests/src/property.rs::const_without_initializer_detected` |
//! | A const property requires an allowed scope | pure data structure or algorithm | REQ-8149 | `tests/crates/vlie-syntax-check-kotlin-tests/src/property.rs::const_in_function_wrong_scope` |
//! | A lateinit property cannot be a val | pure data structure or algorithm | REQ-8149 | `tests/crates/vlie-syntax-check-kotlin-tests/src/property.rs::lateinit_on_val_detected` |
//! | A lateinit property cannot have an initializer | pure data structure or algorithm | REQ-8149 | `tests/crates/vlie-syntax-check-kotlin-tests/src/property.rs::lateinit_with_initializer_detected` |
//! | A class cannot declare more than one companion object | pure data structure or algorithm | REQ-8149 | `tests/crates/vlie-syntax-check-kotlin-tests/src/class_object.rs::multiple_companion_objects_detected` |
//! | Companion objects require an enclosing class or interface | pure data structure or algorithm | REQ-8149 | `tests/crates/vlie-syntax-check-kotlin-tests/src/class_object.rs::companion_at_file_level_invalid_with_production_check` |
//! | Interfaces cannot declare init blocks | pure data structure or algorithm | REQ-8149 | `tests/crates/vlie-syntax-check-kotlin-tests/src/class_object.rs::init_in_interface_invalid` |
//! | Abstract functions cannot have implementations | pure data structure or algorithm | REQ-8149 | `tests/crates/vlie-syntax-check-kotlin-tests/src/function.rs::abstract_function_with_body_detected` |
//! | External functions cannot have ordinary bodies | pure data structure or algorithm | REQ-8149 | `tests/crates/vlie-syntax-check-kotlin-tests/src/function.rs::external_function_with_body_detected` |
//! | A parameter list permits only one vararg | pure data structure or algorithm | REQ-8149 | `tests/crates/vlie-syntax-check-kotlin-tests/src/function.rs::multiple_vararg_parameters_detected` |
//! | Vararg applies only to parameters | pure data structure or algorithm | REQ-8149 | `tests/crates/vlie-syntax-check-kotlin-tests/src/modifier.rs::vararg_applicability_depends_on_parameter_context` |
//! | Tailrec, operator and infix apply only to functions | pure data structure or algorithm | REQ-5661 | `tests/crates/vlie-syntax-check-kotlin-tests/src/modifier.rs::function_modifiers_require_function_declarations` |
//! | Subjectless when entries cannot combine comma-separated conditions | pure data structure or algorithm | REQ-6657 | `tests/crates/vlie-syntax-check-kotlin-tests/src/when.rs::comma_condition_without_subject_detected` |
//! | Malformed radix literals do not report an additional overflow | pure data structure or algorithm | REQ-5516 | `tests/crates/vlie-syntax-check-kotlin-tests/src/literals.rs::malformed_radix_literals_do_not_also_report_overflow` |
//! | Integer literals must be within the signed or unsigned range | pure data structure or algorithm | REQ-8149 | `tests/crates/vlie-syntax-check-kotlin-tests/src/literals.rs::integer_ranges_match_kotlinc` |
//! | Undefined loop labels are rejected | pure data structure or algorithm | REQ-8149 | `tests/crates/vlie-syntax-check-kotlin-tests/src/label.rs::undefined_label_detected` |
//! | Return statements in expression bodies honor target features | pure data structure or algorithm | REQ-6552 | `tests/crates/vlie-syntax-check-kotlin-tests/src/control_flow.rs::expression_body_returns_follow_explicit_type_feature` |
//!
//! Type-dependent exhaustiveness and non-local inline jumps are guarded by
//! flow-analysis tests because those decisions require resolved types.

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
/// syntactic-shape checks (`syntax_shape`) and by
/// `when::EmptyWhenExpression`. It mirrors the split in HIR lowering between
/// `lower_stmt_or_expr` (statement contexts: block content, loop/if bodies,
/// when-entry bodies, labeled statements — value never required) and
/// `lower_expr` (value required everywhere else, the default).
fn is_value_required(node: &SyntaxNode, parent: &SyntaxNode) -> bool {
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
/// kotlinc's `usedAsExpression` has it. Unlike `is_value_required`, which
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
