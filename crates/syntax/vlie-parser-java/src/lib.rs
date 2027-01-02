// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa-free lossless recursive-descent Java CST parser.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Raw, lexed, and typed Java entry points dispatch compilation units, `module-info.java`, and fragments in full and diet modes. | pure data structure or algorithm | REQ-1682, REQ-1778 | `tests/crates/vlie-parser-tests/tests/it/java_parser_api/entry_types_and_lookahead.rs::raw_entry_points_dispatch_files_modules_and_modes` |
//! | Java operator precedence and associativity tables classify every infix operator and reject non-operators. | pure data structure or algorithm | REQ-1188 | `tests/crates/vlie-parser-tests/tests/it/java_parser_api/entry_types_and_lookahead.rs::infix_binding_power_covers_all_operators_and_non_operators` |
//! | Type, generic, wildcard, diamond, `yield`, cast/lambda, and contextual-keyword lookaheads disambiguate Java grammar forms cleanly. | pure data structure or algorithm | REQ-1692, REQ-8052 | `tests/crates/vlie-parser-tests/tests/it/java_parser_api/entry_types_and_lookahead.rs::lookahead_yield_statement_vs_calls_fields_assignments_and_labels` |
//! | Java angle and modifier lookahead memos isolate temporary `enter_token_limit` views from enclosing views. | pure data structure or algorithm | REQ-1188 | `tests/crates/vlie-parser-tests/tests/it/java_parser_api/entry_types_and_lookahead.rs::lookahead_angle_and_modifier_memos_isolated_across_token_limits` |
//! | Compilation units, compact units, type/record/enum/annotation declarations, and extra array dimensions parse and recover without empty dimension nodes. | pure data structure or algorithm | REQ-1776, REQ-1780 | `tests/crates/vlie-parser-tests/tests/it/java_parser_api/decls_module_and_recovery.rs::class_body_fields_extra_dims_and_annotated_bracket_regression` |
//! | Module descriptors parse all five directives and recover missing `module` keywords and trailing dots without cascading semicolon or comma errors. | pure data structure or algorithm | REQ-1682, REQ-1742 | `tests/crates/vlie-parser-tests/tests/it/java_parser_api/decls_module_and_recovery.rs::module_info_directive_errors_trailing_tokens_and_trailing_dot_regression` |
//! | Resynchronization stops, `member_body_end` stray-modifier recovery, and diet stubbing keep full/diet parity outside skipped bodies. | pure data structure or algorithm | REQ-1681, REQ-1743 | `tests/crates/vlie-parser-tests/tests/it/java_parser_api/decls_module_and_recovery.rs::diet_vs_full_parity_across_all_declaration_forms` |
//! | Java expressions, statements, switches, `try`-with-resources, and qualified anonymous classes run on the heap worklist without native recursion. | pure data structure or algorithm | REQ-1755, REQ-9889 | `tests/crates/vlie-parser-tests/tests/it/java_parser_api/exprs_stmts_and_patterns.rs::deeply_nested_qualified_anonymous_class_without_native_recursion` |
//! | Java depth-limit entries emit `JInternalLimit` and stay lossless on a 2 MiB stack. | error path that no source file can reach | REQ-9889 | `tests/crates/vlie-parser-tests/tests/it/java_parser_api/exprs_stmts_and_patterns.rs::java_depth_exceeded_entries_stay_lossless_and_emit_internal_limit` |
//! | Java patterns distinguish unnamed `_` patterns from `_` as a type name, record patterns, and annotated bare types. | pure data structure or algorithm | REQ-1774 | `tests/crates/vlie-parser-tests/tests/it/java_parser_api/exprs_stmts_and_patterns.rs::underscore_type_name_pattern_regression` |
//! | Java full and diet parses keep every byte of arbitrary UTF-8 mixed with ASCII delimiters without panicking. | property over generated input | REQ-1185, REQ-1186, REQ-1770, REQ-8930 | `tests/crates/vlie-parser-tests/tests/it/parser_properties.rs::java_parse_keeps_every_byte_of_any_ascii_input` |

pub(crate) mod declarations;
pub(crate) mod driver;
pub mod expressions;
pub mod lookahead;
pub(crate) mod module_info;
pub(crate) mod recovery;
pub(crate) mod statements;
pub(crate) mod types;

use vlie_core::is_java_module_info_path;
use vlie_diagnostics::DiagnosticKind;
use vlie_lexing::lexer::{self, Lexed};
use vlie_syntax::parser::core::Parser;
use vlie_syntax::parser::token_source::TokenSource;
use vlie_syntax::parser::{AstNode, Entry, JAVA_FILE_KIND, Parse, ParseMode, ParseResult, run_raw};
use vlie_syntax_kind::SyntaxKind;

/// Parse a Java method or constructor body starting at `{`.
pub fn parse_body(p: &mut Parser) {
    statements::s01_public_api::parse_body(p);
}

/// The diagnostics the Java parser reports. A parser check inspects every
/// parse event, because each event is a point where the grammar decides
/// whether the input fits, so the parse counts each check once per event.
const JAVA_PARSER_CODES: &[DiagnosticKind] = &[
    DiagnosticKind::JAssertAsIdentifier,
    DiagnosticKind::JEnumAsIdentifier,
    DiagnosticKind::JThisAsIdentifier,
    DiagnosticKind::WrongReceiverName,
    DiagnosticKind::JEnumConstantNotExpected,
    DiagnosticKind::JNotAStatement,
    DiagnosticKind::JCatchWithoutTry,
    DiagnosticKind::JFinallyWithoutTry,
    DiagnosticKind::JElseWithoutIf,
    DiagnosticKind::JOrphanedCaseOrDefault,
    DiagnosticKind::JExpectedAnnotationName,
    DiagnosticKind::JExpectedArrow,
    DiagnosticKind::JExpectedAt,
    DiagnosticKind::JExpectedColon,
    DiagnosticKind::JExpectedComma,
    DiagnosticKind::JExpectedDot,
    DiagnosticKind::JExpectedEq,
    DiagnosticKind::JExpectedExpr,
    DiagnosticKind::JExpectedExtendsImplements,
    DiagnosticKind::JExpectedGt,
    DiagnosticKind::JExpectedIdent,
    DiagnosticKind::JExpectedIn,
    DiagnosticKind::JExpectedLambdaParam,
    DiagnosticKind::JExpectedLBrace,
    DiagnosticKind::JExpectedLParen,
    DiagnosticKind::JExpectedMemberName,
    DiagnosticKind::JExpectedModuleDirective,
    DiagnosticKind::JExpectedQualifiedName,
    DiagnosticKind::JExpectedRBrace,
    DiagnosticKind::JExpectedRBracket,
    DiagnosticKind::JExpectedRParen,
    DiagnosticKind::JExpectedSemicolon,
    DiagnosticKind::JExpectedType,
    DiagnosticKind::JExpectedWhileKeyword,
    DiagnosticKind::JMissingTypeInDeclaration,
    DiagnosticKind::JPrematureEOF,
    DiagnosticKind::JUnexpectedAfterCaseLabel,
    DiagnosticKind::JUnexpectedAfterMethodRef,
    DiagnosticKind::JUnexpectedColonInForEach,
    DiagnosticKind::JUnexpectedInAnnotationArg,
    DiagnosticKind::JUnexpectedInAssertStatement,
    DiagnosticKind::JUnexpectedInCastExpression,
    DiagnosticKind::JUnexpectedInClassBody,
    DiagnosticKind::JUnexpectedInDeclaration,
    DiagnosticKind::JUnexpectedInEnumBody,
    DiagnosticKind::JUnexpectedInExpression,
    DiagnosticKind::JUnexpectedInFieldDeclaration,
    DiagnosticKind::JUnexpectedInForBody,
    DiagnosticKind::JUnexpectedInIfBody,
    DiagnosticKind::JUnexpectedInImport,
    DiagnosticKind::JUnexpectedInIntersectionType,
    DiagnosticKind::JUnexpectedInMethodDeclaration,
    DiagnosticKind::JUnexpectedInModule,
    DiagnosticKind::JUnexpectedInParameterList,
    DiagnosticKind::JUnexpectedInPrimaryExpression,
    DiagnosticKind::JUnexpectedInRecordBody,
    DiagnosticKind::JUnexpectedInRecordComponent,
    DiagnosticKind::JUnexpectedInReturnStatement,
    DiagnosticKind::JUnexpectedInStatement,
    DiagnosticKind::JUnexpectedInSwitchBody,
    DiagnosticKind::JUnexpectedInSwitchExpression,
    DiagnosticKind::JUnexpectedInTernaryExpression,
    DiagnosticKind::JUnexpectedInThrowStatement,
    DiagnosticKind::JUnexpectedInTryBlock,
    DiagnosticKind::JUnexpectedInType,
    DiagnosticKind::JUnexpectedInTypeArgumentList,
    DiagnosticKind::JUnexpectedInTypeParameterList,
    DiagnosticKind::JUnexpectedInTypeParams,
    DiagnosticKind::JUnexpectedInWhileBody,
    DiagnosticKind::JUnexpectedInWildcardType,
    DiagnosticKind::JYieldMissingValue,
];

/// An ordinary Java compilation unit.
const COMPILATION_UNIT: Entry = Entry {
    grammar: declarations::parse_compilation_unit,
    unread: Some(DiagnosticKind::JUnexpectedInDeclaration),
};

/// A `module-info.java` descriptor.
const MODULE_DESCRIPTOR: Entry = Entry {
    grammar: module_info::parse_module_file,
    unread: Some(DiagnosticKind::JUnexpectedInModule),
};

/// The Java parse shared by every entry point: one error per fault, with the
/// lexer's faults known, then [`run_raw`].
fn parse_java_from_raw(source: &str, lexed: &Lexed, mode: ParseMode, entry: Entry) -> ParseResult {
    let tokens = TokenSource::from_lexed(lexed, source);
    let mut p = Parser::new(tokens, mode);
    p.report_one_error_per_fault(lexer::java::lexer_faults(&lexed.diagnostics));
    run_raw(p, source, lexed, JAVA_FILE_KIND, entry, JAVA_PARSER_CODES)
}

/// Parse an ordinary Java compilation unit into an untyped [`ParseResult`].
pub fn parse_java_raw(source: &str, mode: ParseMode) -> ParseResult {
    let lexed = lexer::java::token_stream(source).into();
    parse_java_from_raw(source, &lexed, mode, COMPILATION_UNIT)
}

/// Parse a Java source file named `path` into an untyped [`ParseResult`].
pub fn parse_java_at_raw(path: &str, source: &str, mode: ParseMode) -> ParseResult {
    let lexed = lexer::java::token_stream(source).into();
    parse_java_at_lexed_raw(path, source, &lexed, mode)
}

/// [`parse_java_at_raw`] over `lexed`, the Java lex of `source`.
pub fn parse_java_at_lexed_raw(
    path: &str,
    source: &str,
    lexed: &Lexed,
    mode: ParseMode,
) -> ParseResult {
    if is_java_module_info_path(path) {
        parse_java_from_raw(source, lexed, ParseMode::Full, MODULE_DESCRIPTOR)
    } else {
        parse_java_from_raw(source, lexed, mode, COMPILATION_UNIT)
    }
}

/// Parse a Java `module-info.java` file into an untyped [`ParseResult`].
fn parse_java_module_raw(source: &str) -> ParseResult {
    let lexed = lexer::java::token_stream(source).into();
    parse_java_from_raw(source, &lexed, ParseMode::Full, MODULE_DESCRIPTOR)
}

/// Parse a fragment of Java with `grammar` into an untyped [`ParseResult`].
fn parse_java_fragment_raw(source: &str, grammar: fn(&mut Parser)) -> ParseResult {
    let lexed = lexer::java::token_stream(source).into();
    let entry = Entry {
        grammar,
        unread: None,
    };
    parse_java_from_raw(source, &lexed, ParseMode::Full, entry)
}

/// Parse a Java type reference into an untyped [`ParseResult`].
pub fn parse_java_type_raw(source: &str) -> ParseResult {
    parse_java_fragment_raw(source, |p| {
        types::parse_type(p);
    })
}

/// Parse Java type parameters `<T, U extends Bound>` into an untyped [`ParseResult`].
fn parse_java_type_params_raw(source: &str) -> ParseResult {
    parse_java_fragment_raw(source, |p| {
        if p.at(SyntaxKind::LT) {
            types::parse_type_param_list(p);
        }
    })
}

/// Parse a Java expression into an untyped [`ParseResult`].
fn parse_java_expr_raw(source: &str) -> ParseResult {
    parse_java_fragment_raw(source, |p| {
        expressions::parse_expr(p);
    })
}

/// Parse an ordinary Java compilation unit into a typed [`Parse<T>`].
pub fn parse_java_as<T: AstNode>(source: &str, mode: ParseMode) -> Parse<T> {
    parse_java_raw(source, mode).into_typed()
}

/// Parse a Java source file named `path` into a typed [`Parse<T>`].
pub fn parse_java_at_as<T: AstNode>(path: &str, source: &str, mode: ParseMode) -> Parse<T> {
    parse_java_at_raw(path, source, mode).into_typed()
}

/// Parse a Java `module-info.java` file into a typed [`Parse<T>`].
pub fn parse_java_module_as<T: AstNode>(source: &str) -> Parse<T> {
    parse_java_module_raw(source).into_typed()
}

/// Parse a Java type reference into a typed [`Parse<T>`].
pub fn parse_java_type_as<T: AstNode>(source: &str) -> Parse<T> {
    parse_java_type_raw(source).into_typed()
}

/// Parse Java type parameters into a typed [`Parse<T>`].
pub fn parse_java_type_params_as<T: AstNode>(source: &str) -> Parse<T> {
    parse_java_type_params_raw(source).into_typed()
}

/// Parse a Java expression into a typed [`Parse<T>`].
pub fn parse_java_expr_as<T: AstNode>(source: &str) -> Parse<T> {
    parse_java_expr_raw(source).into_typed()
}
