// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa-free Java CST syntax and version-gate validation checks.
//!
//! Diagnostic codes are defined in [`vlie_diagnostics::DiagnosticKind`].
//!
//! # Testing
//!
//! Each check is selected from the public registry by name and diagnostic
//! kind. Its input is a small, in-memory CST and a target release. The
//! runner supplies the same traversal context as the production entry
//! point. No project, compiler process, or Salsa database is needed.
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Registry declares its language, kind and code | pure data structure or algorithm | — | `tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs::registry_exposes_language_scope_and_diagnostic_ownership` |
//! | Annotation default values require annotation interfaces | pure data structure or algorithm | REQ-5377 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::annotation_default_value_belongs_to_annotation_methods` |
//! | Record patterns cannot carry annotations | pure data structure or algorithm | REQ-5378 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::annotation_on_record_pattern` |
//! | Jump targets respect switch expressions | pure data structure or algorithm | REQ-8171 | `tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs::switch_expression_is_a_jump_boundary` |
//! | Detached documentation comments are flagged | pure data structure or algorithm | REQ-5691 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::dangling_doc_comment_when_another_comment_supersedes_it` |
//! | Each deprecated field declarator needs an annotation | pure data structure or algorithm | REQ-5724 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::deprecation_reports_each_declarator_of_a_field` |
//! | Shared documentation comments report one syntax problem | pure data structure or algorithm | REQ-5329 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::doc_comment_shared_by_field_declarators_is_reported_once` |
//! | A continue label target kind takes precedence over an intervening switch expression | pure data structure or algorithm | REQ-5380 | `tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs::continue_checks_label_kind_before_crossing_switch_expression` |
//! | Label scopes identify duplicates and unresolved labels | pure data structure or algorithm | REQ-4353 | `tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs::labelled_jumps_bind_to_the_correct_target` |
//! | Lambda parameters share a parameter style | pure data structure or algorithm | REQ-4166, REQ-8146 | `tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs::lambda_parameter_styles_cannot_mix` |
//! | Only bare empty if bodies without else are flagged | pure data structure or algorithm | REQ-5290 | `tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs::empty_if_body_has_no_effect_without_else` |
//! | Integer bounds include directly negated minimum values | pure data structure or algorithm | REQ-4066 | `tests/crates/vlie-syntax-check-java-tests/src/cases/literals.rs::decimal_integer_bounds_include_only_directly_negated_minimum` |
//! | Floating-point range uses literal precision and radix | pure data structure or algorithm | REQ-4067, REQ-4068 | `tests/crates/vlie-syntax-check-java-tests/src/cases/literals.rs::hexadecimal_float_range_checks_rounding_and_nonzero_significand` |
//! | Abstract and native methods cannot declare bodies | pure data structure or algorithm | REQ-4205, REQ-4206, REQ-8146 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::method_bodies_are_forbidden_with_abstract_or_native` |
//! | Escaped floating-point spelling retains raw diagnostic ranges | pure data structure or algorithm | REQ-4067, REQ-4068 | `tests/crates/vlie-syntax-check-java-tests/src/cases/literals.rs::escaped_float_spelling_preserves_raw_diagnostic_ranges` |
//! | Escaped integer spelling preserves bounds and negated minimum | pure data structure or algorithm | REQ-4066 | `tests/crates/vlie-syntax-check-java-tests/src/cases/literals.rs::escaped_integer_spelling_preserves_bounds_and_negated_minimum` |
//! | A rejected var declarator reports a missing semicolon at its last token | pure data structure or algorithm | — | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::rejected_var_declarator_reports_missing_semicolon_at_last_token` |
//! | Duplicate modifiers report the repeated token | pure data structure or algorithm | REQ-4207 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::modifier_list_rejects_repeated_and_incompatible_tokens` |
//! | Modifier permissions depend on declaration context | pure data structure or algorithm | REQ-4209 | `tests/crates/vlie-syntax-check-java-tests/src/modifier.rs::type_and_member_modifier_rows_choose_the_contextual_permissions` |
//! | Varargs must follow fixed parameters and be unique | pure data structure or algorithm | REQ-4203, REQ-4204, REQ-8146 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::vararg_parameter_order_and_multiplicity` |
//! | Functional expressions require a target type context | pure data structure or algorithm | REQ-5412, REQ-5413 | `tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs::functional_expressions_require_target_type_context` |
//! | Restricted identifiers depend on release | pure data structure or algorithm | REQ-5262, REQ-5264 | `tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs::restricted_type_names_warn_only_below_the_restriction` |
//! | Unbraced statement bodies cannot declare types or variables | pure data structure or algorithm | REQ-4175, REQ-4177 | `tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs::declarations_cannot_be_unbraced_statements` |
//! | Array creation dimensions and initializer shapes | pure data structure or algorithm | REQ-8172 | `tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs::array_creation_needs_dimensions_or_initializer_and_never_both` |
//! | Switch expressions require cases and unique default labels | pure data structure or algorithm | REQ-5392, REQ-5381 | `tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs::switch_label_structure_requires_a_nonempty_expression_and_unique_default` |
//! | Text block stripping finds trailing whitespace | pure data structure or algorithm | REQ-4081 | `tests/crates/vlie-syntax-check-java-tests/src/text_block.rs::stripped_closing_line_and_content_trailers_count` |
//! | Text block indentation examines the removed prefix | pure data structure or algorithm | REQ-4072 | `tests/crates/vlie-syntax-check-java-tests/src/text_block.rs::indentation_checks_only_the_removed_common_prefix` |
//! | Try statements require resources, catch or finally | pure data structure or algorithm | REQ-4168 | `tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs::try_without_resources_requires_catch_or_finally` |
//! | Type members respect their owner kind | pure data structure or algorithm | REQ-4802, REQ-4803, REQ-4804, REQ-4805 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::type_members_respect_owner_kind` |
//! | Inferred locals require one initialized non-array declarator | pure data structure or algorithm | REQ-4218, REQ-4219, REQ-4220, REQ-8146 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::var_declarations_need_one_initialized_non_array_variable` |
//! | Varargs reifiability guards heap pollution | pure data structure or algorithm | REQ-5794 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::varargs_heap_pollution_depends_on_reifiability` |
//! | Forced preview reports each accepted use at its compiler offset | pure data structure or algorithm | REQ-6810 | `tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs::forced_preview_keeps_the_reported_offset_for_every_use` |
//! | Dedicated gates accept their final language release | pure data structure or algorithm | REQ-5250, REQ-5251, REQ-5253, REQ-5254, REQ-5255 | `tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs::dedicated_feature_gates_distinguish_last_unsupported_and_first_final_release` |
//!
//! Parser recovery and diagnostic composition are checked separately in
//! the parser test crate and Java diagnostics fixtures. The isolated
//! checks do not depend on symbol resolution or diagnostic suppression.

mod annotation_syntax;
mod control_flow;
mod dangling;
mod deprecation;
mod doc_comment;
pub(crate) mod label;
mod lambda;
mod lint;
mod literals;
mod method;
mod modifier;
mod params;
mod poly_context;
mod restricted;
mod statement;
mod structure;
mod switch;
mod text_block;
mod try_catch;
mod type_decl;
mod var;
mod varargs;
mod version_gates;

use std::sync::OnceLock;

use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::analysis::SyntaxCheck;
use vlie_syntax::analysis::kind_scoped_check;

/// Where a restricted identifier names or uses a type.
const RESTRICTED_NAME_SITES: &[SyntaxKind] = &[
    SyntaxKind::CLASS_DECL,
    SyntaxKind::INTERFACE_DECL,
    SyntaxKind::ENUM_DECL,
    SyntaxKind::RECORD_DECL,
    SyntaxKind::ANNOTATION_DECL,
    SyntaxKind::CLASS_TYPE,
    SyntaxKind::VAR_TYPE,
];

/// Return all built-in Java CST checks.
pub fn all_checks() -> &'static [Box<dyn SyntaxCheck>] {
    static CHECKS: OnceLock<Vec<Box<dyn SyntaxCheck>>> = OnceLock::new();
    CHECKS
        .get_or_init(|| {
            vec![
                kind_scoped_check(switch::MixedSwitchStyles, &[SyntaxKind::SWITCH_BODY]),
                kind_scoped_check(switch::SwitchLabelStructure, &[SyntaxKind::SWITCH_BODY]),
                kind_scoped_check(
                    lambda::MixedLambdaParameterTypes,
                    &[SyntaxKind::LAMBDA_EXPR],
                ),
                kind_scoped_check(
                    poly_context::UnexpectedFunctionalExpression,
                    &[SyntaxKind::LAMBDA_EXPR, SyntaxKind::METHOD_REF_EXPR],
                ),
                kind_scoped_check(modifier::ModifierListCheck, &[SyntaxKind::MODIFIER_LIST]),
                kind_scoped_check(modifier::RedundantStrictfp, &[SyntaxKind::MODIFIER_LIST]),
                kind_scoped_check(
                    modifier::InterfaceMethodBodyCheck,
                    &[SyntaxKind::METHOD_DECL],
                ),
                kind_scoped_check(
                    modifier::ModifierOnLocalVariable,
                    &[SyntaxKind::LOCAL_VAR_DECL],
                ),
                kind_scoped_check(
                    modifier::CatchParameterWithIllegalModifier,
                    &[SyntaxKind::CATCH_CLAUSE],
                ),
                kind_scoped_check(
                    var::VarCheck,
                    &[SyntaxKind::VAR_TYPE, SyntaxKind::LOCAL_VAR_DECL],
                ),
                kind_scoped_check(params::VarargNotLastParameter, &[SyntaxKind::PARAM_LIST]),
                kind_scoped_check(params::MultipleVarargParameters, &[SyntaxKind::PARAM_LIST]),
                kind_scoped_check(method::MethodDeclCheck, &[SyntaxKind::METHOD_DECL]),
                kind_scoped_check(
                    control_flow::ControlFlowCheck,
                    &[
                        SyntaxKind::BREAK_STMT,
                        SyntaxKind::CONTINUE_STMT,
                        SyntaxKind::YIELD_STMT,
                        SyntaxKind::RETURN_STMT,
                    ],
                ),
                kind_scoped_check(try_catch::TryWithoutCatchFinally, &[SyntaxKind::TRY_STMT]),
                kind_scoped_check(
                    try_catch::InvalidTryResourceExpression,
                    &[SyntaxKind::RESOURCE_LIST],
                ),
                kind_scoped_check(statement::VoidNotAllowedHere, &[SyntaxKind::PRIMITIVE_TYPE]),
                kind_scoped_check(
                    statement::TypeDeclInStatementPosition,
                    &[
                        SyntaxKind::LOCAL_VAR_DECL,
                        SyntaxKind::CLASS_DECL,
                        SyntaxKind::INTERFACE_DECL,
                        SyntaxKind::ENUM_DECL,
                        SyntaxKind::RECORD_DECL,
                    ],
                ),
                kind_scoped_check(
                    deprecation::MissingDeprecatedAnnotation,
                    &[
                        SyntaxKind::CLASS_DECL,
                        SyntaxKind::INTERFACE_DECL,
                        SyntaxKind::ENUM_DECL,
                        SyntaxKind::RECORD_DECL,
                        SyntaxKind::ANNOTATION_DECL,
                        SyntaxKind::METHOD_DECL,
                        SyntaxKind::CONSTRUCTOR_DECL,
                        SyntaxKind::FIELD_DECL,
                        SyntaxKind::ENUM_CONSTANT,
                    ],
                ),
                kind_scoped_check(restricted::RESTRICTED_BELOW_RELEASE, RESTRICTED_NAME_SITES),
                kind_scoped_check(restricted::FUTURE_RESTRICTED, RESTRICTED_NAME_SITES),
                kind_scoped_check(restricted::YieldTypeReference, &[SyntaxKind::CLASS_TYPE]),
                kind_scoped_check(
                    restricted::UnderscoreIdentifierBelowRelease9,
                    &[SyntaxKind::NAME, SyntaxKind::NAME_REF],
                ),
                kind_scoped_check(
                    restricted::FutureYieldStatement,
                    &[SyntaxKind::YIELD_STMT, SyntaxKind::CALL_EXPR],
                ),
                kind_scoped_check(lint::EmptyIfBody, &[SyntaxKind::IF_STMT]),
                kind_scoped_check(
                    text_block::TrailingWhitespaceInTextBlock,
                    &[SyntaxKind::LITERAL_EXPR],
                ),
                kind_scoped_check(
                    text_block::InconsistentTextBlockIndentation,
                    &[SyntaxKind::LITERAL_EXPR],
                ),
                kind_scoped_check(
                    varargs::PossibleHeapPollutionVarargs,
                    &[SyntaxKind::METHOD_DECL, SyntaxKind::CONSTRUCTOR_DECL],
                ),
                kind_scoped_check(
                    varargs::RedundantSafeVarargs,
                    &[SyntaxKind::METHOD_DECL, SyntaxKind::CONSTRUCTOR_DECL],
                ),
                kind_scoped_check(
                    varargs::SafeVarargsOnInvalidMethod,
                    &[
                        SyntaxKind::METHOD_DECL,
                        SyntaxKind::CONSTRUCTOR_DECL,
                        SyntaxKind::RECORD_COMPONENT,
                    ],
                ),
                kind_scoped_check(
                    annotation_syntax::AnnotatedRecordPattern,
                    &[SyntaxKind::RECORD_PATTERN],
                ),
                kind_scoped_check(
                    annotation_syntax::AnnotationInterfaceExtends,
                    &[SyntaxKind::ANNOTATION_DECL],
                ),
                kind_scoped_check(
                    annotation_syntax::DefaultValueOutsideAnnotationInterface,
                    &[SyntaxKind::METHOD_DECL],
                ),
                kind_scoped_check(dangling::DanglingDocComment, &[SyntaxKind::SOURCE_FILE]),
                kind_scoped_check(doc_comment::DocCommentSyntax, &[SyntaxKind::SOURCE_FILE]),
                kind_scoped_check(label::DuplicateLabel, &[SyntaxKind::LABELED_STMT]),
                kind_scoped_check(
                    label::UndefinedLabel,
                    &[SyntaxKind::BREAK_STMT, SyntaxKind::CONTINUE_STMT],
                ),
                kind_scoped_check(literals::IntegerOverflow, &[SyntaxKind::LITERAL_EXPR]),
                kind_scoped_check(literals::FloatRangeCheck, &[SyntaxKind::LITERAL_EXPR]),
                kind_scoped_check(
                    type_decl::TypeDeclCheck,
                    &[
                        SyntaxKind::ENUM_DECL,
                        SyntaxKind::RECORD_DECL,
                        SyntaxKind::CLASS_DECL,
                        SyntaxKind::INTERFACE_DECL,
                    ],
                ),
                kind_scoped_check(
                    type_decl::TypeMemberCheck,
                    &[
                        SyntaxKind::CONSTRUCTOR_DECL,
                        SyntaxKind::METHOD_DECL,
                        SyntaxKind::INITIALIZER_BLOCK,
                        SyntaxKind::FIELD_DECL,
                    ],
                ),
                kind_scoped_check(version_gates::TextBlockCheck, &[SyntaxKind::LITERAL_EXPR]),
                kind_scoped_check(
                    version_gates::RecordVersionCheck,
                    &[SyntaxKind::RECORD_DECL],
                ),
                kind_scoped_check(
                    version_gates::SealedClassVersionCheck,
                    &[SyntaxKind::MODIFIER_LIST, SyntaxKind::PERMITS_LIST],
                ),
                kind_scoped_check(
                    version_gates::SwitchExpressionVersionCheck,
                    &[SyntaxKind::SWITCH_EXPR],
                ),
                kind_scoped_check(
                    version_gates::PatternMatchingVersionCheck,
                    &[
                        SyntaxKind::TYPE_PATTERN,
                        SyntaxKind::RECORD_PATTERN,
                        SyntaxKind::SWITCH_CASE,
                        SyntaxKind::SWITCH_RULE,
                    ],
                ),
                kind_scoped_check(
                    version_gates::ModuleImportVersionCheck,
                    &[SyntaxKind::IMPORT_MODULE_DECL],
                ),
                kind_scoped_check(
                    version_gates::CompactSourceFileVersionCheck,
                    &[SyntaxKind::CLASS_DECL],
                ),
                kind_scoped_check(
                    structure::StructureCheck,
                    &[
                        SyntaxKind::ANNOTATION,
                        SyntaxKind::CONSTRUCTOR_DECL,
                        SyntaxKind::NEW_ARRAY_EXPR,
                        SyntaxKind::NEW_EXPR,
                        SyntaxKind::SWITCH_RULE,
                        SyntaxKind::SWITCH_CASE,
                        SyntaxKind::PARAM,
                        SyntaxKind::RECORD_COMPONENT,
                        SyntaxKind::LOCAL_VAR_DECL,
                        SyntaxKind::FIELD_DECL,
                        SyntaxKind::CLASS_DECL,
                        SyntaxKind::INTERFACE_DECL,
                        SyntaxKind::ENUM_DECL,
                        SyntaxKind::RECORD_DECL,
                        SyntaxKind::CLASS_TYPE,
                        SyntaxKind::TYPE_PATTERN,
                        SyntaxKind::CLASS_LITERAL_EXPR,
                        SyntaxKind::METHOD_REF_EXPR,
                        SyntaxKind::NAME_EXPR,
                        SyntaxKind::CALL_EXPR,
                        SyntaxKind::MODIFIER_LIST,
                        SyntaxKind::INITIALIZER_BLOCK,
                        SyntaxKind::SOURCE_FILE,
                    ],
                ),
                kind_scoped_check(
                    version_gates::FeatureGateCheck,
                    &[
                        SyntaxKind::METHOD_DECL,
                        SyntaxKind::NEW_EXPR,
                        SyntaxKind::RESOURCE_LIST,
                        SyntaxKind::MODULE_DECL,
                        SyntaxKind::PARAM,
                        SyntaxKind::SWITCH_CASE,
                        SyntaxKind::SWITCH_RULE,
                        SyntaxKind::ENUM_DECL,
                        SyntaxKind::RECORD_DECL,
                        SyntaxKind::INTERFACE_DECL,
                        SyntaxKind::CONSTRUCTOR_DECL,
                        SyntaxKind::MODULE_DIRECTIVE,
                        SyntaxKind::CLASS_BODY,
                    ],
                ),
                kind_scoped_check(
                    version_gates::UnderscoreCheck,
                    &[
                        SyntaxKind::NAME,
                        SyntaxKind::NAME_REF,
                        SyntaxKind::UNNAMED_PATTERN,
                    ],
                ),
            ]
        })
        .as_slice()
}
