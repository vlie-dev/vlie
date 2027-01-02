// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa-free lossless recursive-descent Java CST parser.

mod body_shape;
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

/// Stub a Java member body starting at `{` in diet mode, and return `true`.
/// Return `false` without moving when its braces don't show where it ends:
/// recovery from a syntax error in it may then depend on what follows it.
pub fn skip_closed_body(p: &mut Parser) -> bool {
    let closed = body_shape::closed_body_end(p).is_some();
    if closed {
        statements::s01_public_api::parse_body(p);
    }
    closed
}

/// The diagnostics the Java parser reports. A parser check inspects every
/// parse event, because each event is a point where the grammar decides
/// whether the input fits, so the parse counts each check once per event.
pub const JAVA_PARSER_CODES: &[DiagnosticKind] = &[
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
pub fn parse_java_from_raw(
    source: &str,
    lexed: &Lexed,
    mode: ParseMode,
    entry: Entry,
) -> ParseResult {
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
pub fn parse_java_module_raw(source: &str) -> ParseResult {
    let lexed = lexer::java::token_stream(source).into();
    parse_java_from_raw(source, &lexed, ParseMode::Full, MODULE_DESCRIPTOR)
}

/// Parse a fragment of Java with `grammar` into an untyped [`ParseResult`].
pub fn parse_java_fragment_raw(source: &str, grammar: fn(&mut Parser)) -> ParseResult {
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
pub fn parse_java_type_params_raw(source: &str) -> ParseResult {
    parse_java_fragment_raw(source, |p| {
        if p.at(SyntaxKind::LT) {
            types::parse_type_param_list(p);
        }
    })
}

/// Parse a Java expression into an untyped [`ParseResult`].
pub fn parse_java_expr_raw(source: &str) -> ParseResult {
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
