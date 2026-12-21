// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Built-in Java syntax analysis checks (EJ2xxx).
//!
//! Diagnostic codes are defined in [`vlie_common::DiagnosticKind`].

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

use vlie_common::SyntaxKind;

use crate::analysis::SyntaxCheck;
use crate::analysis::kind_scoped_check;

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
pub(crate) fn all_checks() -> &'static [Box<dyn SyntaxCheck>] {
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
                kind_scoped_check(lint::ExplicitCloseOfTryResource, &[SyntaxKind::TRY_STMT]),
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
                kind_scoped_check(
                    varargs::IneffectiveDeprecatedAnnotation,
                    &[
                        SyntaxKind::LOCAL_VAR_DECL,
                        SyntaxKind::PARAM,
                        SyntaxKind::CATCH_CLAUSE,
                        SyntaxKind::FOR_EACH_STMT,
                    ],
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
                    &[SyntaxKind::MODIFIER_LIST],
                ),
                kind_scoped_check(
                    version_gates::SwitchExpressionVersionCheck,
                    &[SyntaxKind::SWITCH_EXPR],
                ),
                kind_scoped_check(
                    version_gates::PatternMatchingVersionCheck,
                    &[SyntaxKind::TYPE_PATTERN, SyntaxKind::RECORD_PATTERN],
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
