// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa-free lossless recursive-descent Java CST parser.

#[cfg(test)]
use vlie_test_support as _;

pub(crate) mod declarations;
pub(crate) mod driver;
pub mod expressions;
pub(crate) mod lookahead;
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

#[cfg(test)]
mod recovery_tests {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_syntax::parser::{ParseMode, SyntaxNode};
    use vlie_syntax_kind::SyntaxKind;

    use crate::parse_java_raw;

    fn count_node_kind(node: &SyntaxNode, kind: SyntaxKind) -> usize {
        node.descendants().filter(|n| n.kind() == kind).count()
    }

    /// Each error of `source`, with the position javac reports it at.
    fn errors_at(source: &str) -> Vec<(DiagnosticKind, usize)> {
        parse_java_raw(source, ParseMode::Full)
            .errors
            .iter()
            .map(|d| (d.kind, usize::from(d.reported_at())))
            .collect()
    }

    /// javac's parser reports the end of the file after an error of its
    /// lexer, and after a token it read as an error itself: just past the
    /// token. A body's missing brace is the error at the end of a body.
    #[test]
    fn the_end_of_the_file_is_reported_after_an_error_before_it() {
        for source in [
            "class A {}\n#",
            "class A { int x = 1 # ",
            "class A { int x = # ",
            "class A { void f() { x = # ",
            "class A {}\n/* open",
            "void main() {}\n/* open",
            "class A { String s = \"open",
            "class A { void f() { x = \"open",
        ] {
            let ends = errors_at(source);
            assert_eq!(ends.len(), 1, "{source:?} {ends:?}");
            assert_eq!(ends[0].1, source.trim_end().len(), "{source:?} {ends:?}");
        }
        let ends = errors_at("class A { int x = )");
        let at: Vec<_> = ends.iter().map(|(_, at)| *at).collect();
        assert_eq!(at, [18, 19], "{ends:?}");
    }

    /// A comment that closes ends no file early, whatever else is wrong in
    /// it.
    #[test]
    fn an_error_in_a_closed_comment_leaves_the_end_of_the_file_alone() {
        for source in ["class A {}\n/* \\u123 */", "void main() {}\n/* \\u123 */"] {
            assert_eq!(errors_at(source), [], "{source:?}");
        }
    }

    /// The statements after a header without its `{` are its body, up to the
    /// `}` that closes it, in both modes, and the first of them may start
    /// with an expression that later tokens wrap. The members after it are
    /// still the class's, so the unit is no compact one.
    #[test]
    fn a_body_without_its_brace_is_read_whole() {
        let source =
            "class A { void f()\n g().h = 1; } int h; void i(int a)\n this.h = a; } int j; }";
        let full = parse_java_raw(source, ParseMode::Full);
        let diet = parse_java_raw(source, ParseMode::Diet);
        for (parse, body, other) in [
            (&full, SyntaxKind::BLOCK, SyntaxKind::BLOCK_STUB),
            (&diet, SyntaxKind::BLOCK_STUB, SyntaxKind::BLOCK),
        ] {
            let root = parse.cst();
            assert_eq!(root.text().to_string(), source);
            for (kind, count) in [
                (SyntaxKind::CLASS_DECL, 1),
                (SyntaxKind::METHOD_DECL, 2),
                (SyntaxKind::FIELD_DECL, 2),
                (body, 2),
                (other, 0),
            ] {
                assert_eq!(count_node_kind(&root, kind), count, "{kind:?}\n{root:#?}");
            }
        }
        let braces: Vec<_> = errors_at(source);
        assert_eq!(
            braces,
            [
                (
                    DiagnosticKind::JUnexpectedInMethodDeclaration,
                    source.find("\n g()").unwrap()
                ),
                (
                    DiagnosticKind::JUnexpectedInMethodDeclaration,
                    source.find("\n this").unwrap()
                ),
            ]
        );
    }

    /// A comma beside a missing name stands for a variable without one, first
    /// or not: no empty node and no error node holds its place.
    #[test]
    fn a_comma_stands_for_a_variable_without_a_name() {
        for source in [
            "class A { void f() { final var , b = 1; } }",
            "class A { void f() { var a = 1, ; } }",
        ] {
            let parse = parse_java_raw(source, ParseMode::Full);
            let root = parse.cst();
            for (kind, count) in [(SyntaxKind::DECLARATOR, 1), (SyntaxKind::ERROR, 0)] {
                assert_eq!(count_node_kind(&root, kind), count, "{source:?}\n{root:#?}");
            }
        }
    }

    /// An annotation before a value is an error at the annotation, and one
    /// before no value is an error at the token found there (JLS 9.7.4).
    #[test]
    fn an_annotation_before_a_value_is_reported_once() {
        let source = "class A { int a = @B 5; int b = @B ; int c = 1; }";
        assert_eq!(
            errors_at(source),
            [
                (DiagnosticKind::JExpectedExpr, source.find('@').unwrap()),
                (
                    DiagnosticKind::JExpectedExpr,
                    source.find("; int c").unwrap()
                ),
            ]
        );
    }

    /// The member after a body an annotated value leaves open is a member of
    /// the class, and the `;` missing before it is reported too, because
    /// javac moves its error mark back to the annotation.
    #[test]
    fn an_annotation_before_a_modifier_reports_the_semicolon_too() {
        let source = "class A { void a() { int x =\n@Override\npublic int b() { return 1; } }";
        for mode in [ParseMode::Full, ParseMode::Diet] {
            let parse = parse_java_raw(source, mode);
            let members = count_node_kind(&parse.cst(), SyntaxKind::METHOD_DECL);
            assert_eq!(members, 2, "{mode:?}");
        }
        let mut errors = errors_at(source);
        errors.sort_by_key(|(_, at)| *at);
        assert_eq!(
            errors,
            [
                (
                    DiagnosticKind::JExpectedSemicolon,
                    source.find("\npublic").unwrap()
                ),
                (
                    DiagnosticKind::JExpectedRBrace,
                    source.find("public").unwrap()
                ),
            ]
        );
    }

    /// Recovery keeps the parts a broken declaration has, as javac's tree
    /// does, so the checks after the parse still read them: the number of
    /// nodes of each kind.
    #[test]
    fn a_broken_declaration_keeps_the_parts_it_has() {
        use SyntaxKind::{DECLARATOR, ERROR, FIELD_DECL, LOCAL_VAR_DECL, METHOD_DECL, NAME, PARAM};
        for (source, expected) in [
            // The name after a missing `,` ends the parameter list.
            (
                "class A { void f(int a int b) {} }",
                vec![(METHOD_DECL, 1), (PARAM, 1), (FIELD_DECL, 1)],
            ),
            // A missing type leaves the name as the type.
            (
                "class A { void f() { final x = 5; } }",
                vec![(LOCAL_VAR_DECL, 1), (DECLARATOR, 1), (NAME, 2)],
            ),
            // A comma stands for the variable without a name after it.
            (
                "class A { void f() { int a = 1, ; } }",
                vec![(LOCAL_VAR_DECL, 1), (DECLARATOR, 1), (ERROR, 0)],
            ),
            // An annotation where a body starts declares nothing.
            (
                "class A { void f(boolean b) { while (b) @B } }",
                vec![(LOCAL_VAR_DECL, 1), (DECLARATOR, 0), (ERROR, 1)],
            ),
        ] {
            let parse = parse_java_raw(source, ParseMode::Full);
            let root = parse.cst();
            for (kind, count) in expected {
                assert_eq!(
                    count_node_kind(&root, kind),
                    count,
                    "{kind:?} in {source}\n{root:#?}"
                );
            }
            assert_eq!(root.text().to_string(), source);
        }
    }
}
