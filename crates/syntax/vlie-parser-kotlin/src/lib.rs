// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa-free lossless recursive-descent Kotlin CST parser.

mod body_shape;
pub mod declarations;
mod diet;
pub(crate) mod driver;
pub mod expressions;
mod lists;
pub mod newlines;
pub(crate) mod statements;
pub(crate) mod stubs;
pub(crate) mod types;

use vlie_diagnostics::DiagnosticKind;
use vlie_lexing::lexer::{self, Lexed};
use vlie_syntax::parser::core::Parser;
use vlie_syntax::parser::token_source::TokenSource;
use vlie_syntax::parser::{
    AstNode, Entry, KOTLIN_FILE_KIND, Parse, ParseMode, ParseResult, run_raw,
};

pub use stubs::expand_kotlin_declaration_stub;

/// Parse a Kotlin block body starting at `{`.
pub fn parse_block(p: &mut Parser) {
    statements::s00_block_and_dispatch::parse_block(p);
}

/// Stub a Kotlin block body starting at `{`, and return `true`. Return `false`
/// when its brackets don't show where it ends: recovery from a syntax error in
/// it may then depend on what follows it.
pub fn skip_closed_block(p: &mut Parser) -> bool {
    diet::skip_closed_block(p)
}

/// The diagnostics the Kotlin parser reports.
pub const KOTLIN_PARSER_CODES: &[DiagnosticKind] = &[
    DiagnosticKind::KAnnotationWithoutName,
    DiagnosticKind::KCatchParamNoDefault,
    DiagnosticKind::KConcreteFunctionWithoutBody,
    DiagnosticKind::KDuplicateSuspendModifier,
    DiagnosticKind::KEmptyCallArgument,
    DiagnosticKind::KEmptyParenthesizedExpression,
    DiagnosticKind::KExpectedArrow,
    DiagnosticKind::KExpectedCatchOrFinally,
    DiagnosticKind::KExpectedClassName,
    DiagnosticKind::KExpectedConstructorDelegation,
    DiagnosticKind::KExpectedDot,
    DiagnosticKind::KExpectedDotBeforeFunType,
    DiagnosticKind::KExpectedEq,
    DiagnosticKind::KExpectedGt,
    DiagnosticKind::KExpectedIdentAfterDot,
    DiagnosticKind::KExpectedIdentAfterSafeDot,
    DiagnosticKind::KExpectedIdentifier,
    DiagnosticKind::KExpectedImportPath,
    DiagnosticKind::KExpectedLabelName,
    DiagnosticKind::KExpectedLBrace,
    DiagnosticKind::KExpectedLParen,
    DiagnosticKind::KExpectedPackageName,
    DiagnosticKind::KExpectedRBrace,
    DiagnosticKind::KExpectedRBracket,
    DiagnosticKind::KExpectedRParen,
    DiagnosticKind::KExpectedType,
    DiagnosticKind::KExpectedTypeAliasName,
    DiagnosticKind::KExpectedWhenArrow,
    DiagnosticKind::KExpectedWhileKeyword,
    DiagnosticKind::KExpressionBodyIsDeclaration,
    DiagnosticKind::KFunTypeParamNoDefault,
    DiagnosticKind::KMissingStatementSeparator,
    DiagnosticKind::KModifierNotAllowedInForParam,
    DiagnosticKind::KModifierNotAllowedInFunType,
    DiagnosticKind::KNullableTypeMultiple,
    DiagnosticKind::KSpaceBeforeLabel,
    DiagnosticKind::KThrowRequiresExpression,
    DiagnosticKind::KUnexpectedAfterCallableRef,
    DiagnosticKind::KUnexpectedInAnnotationArgument,
    DiagnosticKind::KUnexpectedInAsExpression,
    DiagnosticKind::KUnexpectedInCallArguments,
    DiagnosticKind::KUnexpectedInCatchClause,
    DiagnosticKind::KUnexpectedInCheckExpression,
    DiagnosticKind::KUnexpectedInClassBody,
    DiagnosticKind::KUnexpectedInClassParameterList,
    DiagnosticKind::KUnexpectedInCollectionLiteral,
    DiagnosticKind::KUnexpectedInDeclaration,
    DiagnosticKind::KUnexpectedInDefinitelyNonNullType,
    DiagnosticKind::KUnexpectedInDestructuringPattern,
    DiagnosticKind::KUnexpectedInDoBody,
    DiagnosticKind::KUnexpectedInElvisExpression,
    DiagnosticKind::KUnexpectedInExpression,
    DiagnosticKind::KUnexpectedInForBody,
    DiagnosticKind::KUnexpectedInForHeader,
    DiagnosticKind::KUnexpectedInFunctionType,
    DiagnosticKind::KUnexpectedInIfBody,
    DiagnosticKind::KUnexpectedInImport,
    DiagnosticKind::KUnexpectedInIndexArguments,
    DiagnosticKind::KUnexpectedInLambdaBody,
    DiagnosticKind::KUnexpectedInLambdaParameters,
    DiagnosticKind::KUnexpectedInObjectLiteral,
    DiagnosticKind::KUnexpectedInParameterList,
    DiagnosticKind::KUnexpectedInPrimaryExpression,
    DiagnosticKind::KUnexpectedInRangeExpression,
    DiagnosticKind::KUnexpectedInStatement,
    DiagnosticKind::KUnexpectedInStringTemplate,
    DiagnosticKind::KUnexpectedInSuperTypeList,
    DiagnosticKind::KUnexpectedInTryBlock,
    DiagnosticKind::KUnexpectedInType,
    DiagnosticKind::KUnexpectedInTypeArgumentList,
    DiagnosticKind::KUnexpectedInTypeConstraintList,
    DiagnosticKind::KUnexpectedInTypeParameterList,
    DiagnosticKind::KUnexpectedInWhenBody,
    DiagnosticKind::KUnexpectedInWhenCondition,
    DiagnosticKind::KUnexpectedInWhenEntry,
    DiagnosticKind::KUnexpectedInWhileBody,
    DiagnosticKind::KValVarNotAllowedInCatchParam,
    DiagnosticKind::KValVarNotAllowedInForParam,
    DiagnosticKind::KValVarNotAllowedInFunType,
];

/// A Kotlin source file.
const KOTLIN_FILE: Entry = Entry {
    grammar: declarations::parse_source_file,
    unread: Some(DiagnosticKind::KUnexpectedInDeclaration),
};

/// A Kotlin script.
const KOTLIN_SCRIPT: Entry = Entry {
    grammar: declarations::parse_script_file,
    unread: Some(DiagnosticKind::KUnexpectedInDeclaration),
};

/// The Kotlin parse shared by every entry point.
pub fn parse_kotlin_from_raw(
    source: &str,
    lexed: &Lexed,
    mode: ParseMode,
    entry: Entry,
) -> ParseResult {
    let tokens = TokenSource::from_lexed(lexed, source);
    let p = Parser::new(tokens, mode);
    run_raw(
        p,
        source,
        lexed,
        KOTLIN_FILE_KIND,
        entry,
        KOTLIN_PARSER_CODES,
    )
}

/// Parse a Kotlin source file into an untyped [`ParseResult`].
pub fn parse_kotlin_raw(source: &str, mode: ParseMode) -> ParseResult {
    let lexed = lexer::kotlin::token_stream(source).into();
    parse_kotlin_lexed_raw(source, &lexed, mode)
}

/// Parse a Kotlin script (`.kts`) into an untyped [`ParseResult`].
pub fn parse_kotlin_script_raw(source: &str, mode: ParseMode) -> ParseResult {
    let lexed = lexer::kotlin::token_stream(source).into();
    parse_kotlin_script_lexed_raw(source, &lexed, mode)
}

/// [`parse_kotlin_raw`] over `lexed`, the Kotlin lex of `source`.
pub fn parse_kotlin_lexed_raw(source: &str, lexed: &Lexed, mode: ParseMode) -> ParseResult {
    parse_kotlin_from_raw(source, lexed, mode, KOTLIN_FILE)
}

/// [`parse_kotlin_script_raw`] over `lexed`, the Kotlin lex of `source`.
pub fn parse_kotlin_script_lexed_raw(source: &str, lexed: &Lexed, mode: ParseMode) -> ParseResult {
    parse_kotlin_from_raw(source, lexed, mode, KOTLIN_SCRIPT)
}

/// Parse a fragment of Kotlin with `grammar` into an untyped [`ParseResult`].
pub fn parse_kotlin_fragment_raw(source: &str, grammar: fn(&mut Parser)) -> ParseResult {
    let lexed = lexer::kotlin::token_stream(source).into();
    let entry = Entry {
        grammar,
        unread: None,
    };
    parse_kotlin_from_raw(source, &lexed, ParseMode::Full, entry)
}

/// Parse a Kotlin type reference into an untyped [`ParseResult`].
pub fn parse_kotlin_type_raw(source: &str) -> ParseResult {
    parse_kotlin_fragment_raw(source, |p| {
        types::parse_type(p);
    })
}

/// Parse a Kotlin expression into an untyped [`ParseResult`].
pub fn parse_kotlin_expr_raw(source: &str) -> ParseResult {
    parse_kotlin_fragment_raw(source, |p| {
        expressions::parse_expr(p);
    })
}

/// Parse a Kotlin source file into a typed [`Parse<T>`].
pub fn parse_kotlin_as<T: AstNode>(source: &str, mode: ParseMode) -> Parse<T> {
    parse_kotlin_raw(source, mode).into_typed()
}

/// Parse a Kotlin script (`.kts`) into a typed [`Parse<T>`].
pub fn parse_kotlin_script_as<T: AstNode>(source: &str, mode: ParseMode) -> Parse<T> {
    parse_kotlin_script_raw(source, mode).into_typed()
}

/// Parse a Kotlin type reference into a typed [`Parse<T>`].
pub fn parse_kotlin_type_as<T: AstNode>(source: &str) -> Parse<T> {
    parse_kotlin_type_raw(source).into_typed()
}

/// Parse a Kotlin expression into a typed [`Parse<T>`].
pub fn parse_kotlin_expr_as<T: AstNode>(source: &str) -> Parse<T> {
    parse_kotlin_expr_raw(source).into_typed()
}
