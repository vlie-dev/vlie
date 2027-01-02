// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What javac's log and its parser drop of the findings of one Java file:
//! one error per position, the syntax-error mark, and one report per
//! feature. The expected lists follow javac's `Log.shouldReport` and
//! `JavacParser.reportSyntaxError`, as SPC-0240 states them.

use vlie_diagnostics::{Diagnostic, DiagnosticKind as Kind, JavacStage};
use vlie_salsa::{AvailabilityLevel, TestDb};

use super::composition_support::{
    compose_at, compose_java, finding, finding_of, range_of, rendered, start_of,
};

/// A file whose fields name the positions a case speaks of.
const FIELDS: &str = "class A { int t1, t2, t3, t4, t5, t6; }";

type ReportCase<'a> = (&'a str, Vec<Diagnostic>, Vec<Diagnostic>, &'a [&'a str]);

fn at(kind: Kind, field: &str) -> Diagnostic {
    finding(FIELDS, kind, field)
}

/// An error of the syntax stage that `stage` of javac reports.
fn staged(stage: JavacStage, kind: Kind, field: &str) -> Diagnostic {
    at(kind, field).with_javac_stage(stage)
}

fn syntax(kind: Kind, field: &str) -> Diagnostic {
    staged(JavacStage::Syntax, kind, field)
}

trait Placed {
    fn reported(self, field: &str) -> Diagnostic;
    fn checked(self, field: &str) -> Diagnostic;
}

impl Placed for Diagnostic {
    fn reported(self, field: &str) -> Diagnostic {
        self.with_reported_at(start_of(FIELDS, field))
    }

    fn checked(self, field: &str) -> Diagnostic {
        self.with_checked_at(start_of(FIELDS, field))
    }
}

/// javac's log keeps the first error it gets for a position. Where two
/// stages report at one, the earlier stage's stays, and what stands at
/// another position, or is no error, is left alone.
#[test]
fn the_earlier_stage_keeps_its_error_at_a_position() {
    let cases: [ReportCase<'_>; 6] = [
        (
            "two stages at one position",
            vec![at(Kind::UnresolvedName, "t1")],
            vec![at(Kind::TypeMismatch, "t1")],
            &["J06004@t1"],
        ),
        (
            "two positions",
            vec![at(Kind::UnresolvedName, "t1")],
            vec![at(Kind::TypeMismatch, "t2")],
            &["J06004@t1", "J08001@t2"],
        ),
        (
            "two ranges reported at one position",
            vec![at(Kind::UnresolvedName, "t1")],
            vec![at(Kind::TypeMismatch, "t2").reported("t1")],
            &["J06004@t1"],
        ),
        (
            "one range reported at two positions",
            vec![at(Kind::UnresolvedName, "t1")],
            vec![at(Kind::TypeMismatch, "t1").reported("t2")],
            &["J06004@t1", "J08001@t1"],
        ),
        (
            "one stage reports twice at one position",
            Vec::new(),
            vec![at(Kind::TypeMismatch, "t1"), at(Kind::UnresolvedName, "t1")],
            &["J08001@t1"],
        ),
        (
            "what isn't an error takes no position and loses none",
            vec![at(Kind::UnusedImport, "t1"), at(Kind::TypeMismatch, "t1")],
            vec![at(Kind::UnusedImport, "t1")],
            &["J50001@t1", "J08001@t1", "J50001@t1"],
        ),
    ];
    for (case, types, semantic, expected) in cases {
        let report = compose_java(FIELDS, &[("type", types), ("semantic", semantic)]);
        assert_eq!(rendered(FIELDS, &report.diagnostics), expected, "{case}");
        assert!(!report.partial, "{case}");
    }
}

/// javac checks the `return` of a value to a `void` target before it
/// attributes the value, so that error wins over one of the value, and only
/// an error of the parse was there before it.
#[test]
fn a_check_before_attribution_yields_only_to_the_parse() {
    let value_check = || at(Kind::UnexpectedReturnValue, "t1").with_before_attribution();
    let parse_error = |stage| staged(stage, Kind::JStatementNotExpected, "t1");
    let cases = [
        (
            "an error of attribution",
            ("type", at(Kind::UnresolvedName, "t1")),
            "J20005@t1",
        ),
        (
            "a syntax check that javac makes in attribution",
            ("syntax", parse_error(JavacStage::Attribution)),
            "J20005@t1",
        ),
        (
            "an error of the lexer",
            ("syntax", parse_error(JavacStage::Lexer)),
            "J01075@t1",
        ),
        (
            "an error of the parser",
            ("syntax", parse_error(JavacStage::Parser)),
            "J01075@t1",
        ),
        (
            "a syntax error",
            ("syntax", parse_error(JavacStage::Syntax)),
            "J01075@t1",
        ),
        (
            "an earlier check of the same kind",
            (
                "type",
                at(Kind::MissingReturnValue, "t1").with_before_attribution(),
            ),
            "J20004@t1",
        ),
    ];
    for (case, (stage, first), expected) in cases {
        let found = [(stage, vec![first]), ("semantic", vec![value_check()])];
        let report = compose_java(FIELDS, &found);
        assert_eq!(rendered(FIELDS, &report.diagnostics), [expected], "{case}");
    }
}

/// Doclint reports beside javac's log, so its errors stand next to another
/// error at the same position and next to each other.
#[test]
fn doclint_errors_share_a_position() {
    let (mut db, file) = TestDb::single_java(FIELDS);
    db.seal_workspace();
    let options = vlie_salsa::JavacOptions::parse(&["-Xdoclint:all".to_string()]);
    let options = vlie_salsa::CompilerOptions::new(
        db.db(),
        Default::default(),
        Default::default(),
        std::sync::Arc::new(options),
        Default::default(),
        std::sync::Arc::default(),
    );
    db.db_mut().set_compiler_options(options);
    let doc = || at(Kind::UnresolvedDocReference, "t1");
    let report = compose_at(
        &db,
        file,
        AvailabilityLevel::FullSemantic,
        &[
            ("type", vec![doc(), at(Kind::UnresolvedName, "t1")]),
            ("semantic", vec![doc(), at(Kind::TypeMismatch, "t1")]),
        ],
    );
    assert_eq!(
        rendered(FIELDS, &report.diagnostics),
        ["J28023@t1", "J06004@t1", "J28023@t1"]
    );
}

/// A case of the syntax stage: its name, what the stage finds, and what is
/// left.
type SyntaxCase = (&'static str, Vec<Diagnostic>, &'static [&'static str]);

fn assert_syntax_cases(cases: Vec<SyntaxCase>) {
    for (case, found, expected) in cases {
        let report = compose_java(FIELDS, &[("syntax", found)]);
        assert_eq!(rendered(FIELDS, &report.diagnostics), expected, "{case}");
    }
}

/// javac drops a syntax error that doesn't stand past the last one its lexer
/// or parser found, dropped or not.
#[test]
fn a_syntax_error_is_kept_only_past_the_mark() {
    use JavacStage::{Attribution, Lexer, Parser};
    // An error at `t1` that javac finds once it has read up to `t4`.
    let late = || syntax(Kind::JExpectedIdent, "t1").reported("t4");
    assert_syntax_cases(vec![
        (
            "each past the one before",
            vec![
                syntax(Kind::JExpectedSemicolon, "t1"),
                syntax(Kind::JExpectedExpr, "t2"),
            ],
            &["J01001@t1", "J01008@t2"],
        ),
        (
            "one that starts before the mark",
            vec![late(), syntax(Kind::JExpectedExpr, "t2")],
            &["J01008@t2"],
        ),
        (
            "the same one where the other error comes after it",
            vec![late(), syntax(Kind::JExpectedExpr, "t5")],
            &["J01006@t1", "J01008@t5"],
        ),
        (
            "a dropped one moves the mark back",
            vec![
                late(),
                syntax(Kind::JExpectedSemicolon, "t2").reported("t5"),
                syntax(Kind::JExpectedExpr, "t3"),
            ],
            &["J01001@t2", "J01008@t3"],
        ),
        (
            "without the dropped one the mark stays",
            vec![
                syntax(Kind::JExpectedSemicolon, "t2").reported("t5"),
                syntax(Kind::JExpectedExpr, "t3"),
            ],
            &["J01008@t3"],
        ),
        (
            "a lexer error moves the mark",
            vec![late(), staged(Lexer, Kind::JHexFloatWithoutExponent, "t3")],
            &["J00021@t3"],
        ),
        (
            "a lexer error isn't held back",
            vec![
                staged(Lexer, Kind::JLexerInvalidHexDigits, "t1").reported("t4"),
                syntax(Kind::JExpectedExpr, "t3"),
            ],
            &["J00027@t1", "J01008@t3"],
        ),
        (
            "an ordinary error of the parser doesn't move the mark",
            vec![late(), staged(Parser, Kind::JStatementNotExpected, "t3")],
            &["J01006@t1", "J01075@t3"],
        ),
        (
            "an ordinary error of the parser isn't held back",
            vec![
                staged(Parser, Kind::JStatementNotExpected, "t1").reported("t4"),
                syntax(Kind::JExpectedExpr, "t3"),
            ],
            &["J01075@t1", "J01008@t3"],
        ),
        (
            "a check of attribution doesn't move the mark",
            vec![late(), staged(Attribution, Kind::JVariableNotAllowed, "t3")],
            &["J01006@t1", "J01077@t3"],
        ),
        (
            "a check of attribution isn't held back",
            vec![
                staged(Attribution, Kind::JVariableNotAllowed, "t1").reported("t4"),
                syntax(Kind::JExpectedExpr, "t3"),
            ],
            &["J01077@t1", "J01008@t3"],
        ),
        (
            "what isn't an error is no part of it",
            vec![
                at(Kind::UnusedImport, "t1"),
                late(),
                at(Kind::UnusedImport, "t2"),
                syntax(Kind::JExpectedExpr, "t3"),
            ],
            &["J50001@t1", "J50001@t2", "J01008@t3"],
        ),
    ]);
}

/// Of the syntax stage's errors at one offset, javac reports the one it
/// finds first: the lexer's, then one found there, then one about what ends
/// there, and what attribution checks last.
#[test]
fn the_first_error_found_at_an_offset_is_kept() {
    use JavacStage::{Attribution, Lexer, Parser};
    assert_syntax_cases(vec![
        (
            "the lexer before the parser",
            vec![
                staged(Parser, Kind::JExpectedSemicolon, "t2"),
                staged(Lexer, Kind::JStatementNotExpected, "t2"),
            ],
            &["J01075@t2"],
        ),
        (
            "the parse before attribution",
            vec![
                staged(Attribution, Kind::JExpectedSemicolon, "t2"),
                staged(Parser, Kind::JStatementNotExpected, "t2"),
            ],
            &["J01075@t2"],
        ),
        (
            "one that stands there before one that starts earlier",
            vec![
                staged(Parser, Kind::JExpectedSemicolon, "t1").reported("t2"),
                staged(Parser, Kind::JExpectedIdent, "t2"),
            ],
            &["J01006@t2"],
        ),
        (
            "two offsets",
            vec![
                staged(Attribution, Kind::JExpectedSemicolon, "t1"),
                staged(Parser, Kind::JStatementNotExpected, "t2"),
            ],
            &["J01001@t1", "J01075@t2"],
        ),
    ]);
}

/// javac makes some checks once it has read a whole construct. They come
/// after an error at the token it then stands at, and the innermost
/// construct's comes first.
#[test]
fn a_check_of_a_construct_comes_when_its_parser_has_read_it() {
    use JavacStage::Parser;
    assert_syntax_cases(vec![
        (
            "after the error at the next token",
            vec![
                syntax(Kind::JExpectedIdent, "t2").checked("t5"),
                syntax(Kind::JExpectedExpr, "t5"),
            ],
            &["J01008@t5"],
        ),
        (
            "before an error past the next token",
            vec![
                syntax(Kind::JExpectedIdent, "t2").checked("t5"),
                syntax(Kind::JExpectedExpr, "t6"),
            ],
            &["J01006@t2", "J01008@t6"],
        ),
        (
            "the innermost construct first",
            vec![
                staged(Parser, Kind::JExpectedSemicolon, "t1")
                    .checked("t5")
                    .reported("t5"),
                staged(Parser, Kind::JExpectedIdent, "t3")
                    .checked("t5")
                    .reported("t5"),
            ],
            &["J01006@t3"],
        ),
        (
            "the mark is where the check is reported",
            vec![
                syntax(Kind::JExpectedSemicolon, "t1")
                    .checked("t5")
                    .reported("t5"),
                syntax(Kind::JExpectedIdent, "t4").reported("t6"),
            ],
            &["J01001@t1"],
        ),
    ]);
}

/// The parts of `1.2.3.4` are one fault: javac's parser finds the first that
/// nothing separates from the literal before it, and the next ones stand at
/// the mark.
#[test]
fn the_fractions_of_one_literal_are_one_error() {
    use JavacStage::Lexer;
    let fraction = |from, to| staged(Lexer, Kind::JMalformedFpLit, from).reported(to);
    assert_syntax_cases(vec![
        (
            "fractions that follow each other",
            vec![fraction("t1", "t2"), fraction("t2", "t3")],
            &["J00017@t1"],
        ),
        (
            "fractions with a token between them",
            vec![fraction("t1", "t2"), fraction("t3", "t4")],
            &["J00017@t1", "J00017@t3"],
        ),
    ]);
    // javac 27 reports one `compiler.err.expected` for each literal. It takes
    // what follows the first fault of the second line for a declaration
    // without a type.
    for (source, expected) in [
        ("class A { double d = 1.2.3.4; }", &["J00017@1.2"][..]),
        (
            "class A { double d = 1.2.3, e = 5.6.7; }",
            &["J00017@1.2", "J01054@e", "J00017@5.6"],
        ),
    ] {
        assert_eq!(syntax_errors(source), expected, "{source}");
    }
}

/// The findings of the whole composition of `source` that its syntax stage
/// makes.
fn syntax_errors(source: &str) -> Vec<String> {
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    let syntax = ["J00", "J01", "J02"];
    let found: Vec<_> = vlie_analysis::all_diagnostics(db.db(), file)
        .iter()
        .filter(|d| syntax.iter().any(|theme| d.code().starts_with(theme)))
        .cloned()
        .collect();
    rendered(source, &found)
}

/// javac checks the declarators of a `var` before it looks for the `;`
/// after them, so the check and the missing `;` are both reported. An error
/// inside the declarators comes before the check and hides it.
#[test]
fn a_check_comes_before_the_semicolon_missing_after_its_construct() {
    for (declaration, expected) in [
        ("var a = 1, b = 2", &["J02001@var", "J01001@"][..]),
        ("var a = 1, b = 2;", &["J02001@var"]),
        ("var a = 1, b = 1 + );", &["J01001@", "J01008@)"]),
    ] {
        let source = format!("class C {{ void m() {{ {declaration}\n int c = 3; }} }}");
        assert_eq!(syntax_errors(&source), expected, "{declaration}");
    }
}

/// javac reports a feature its release lacks at the first use its parser
/// finds, and at the first one attribution finds where the parser finds
/// none.
#[test]
fn a_missing_feature_is_reported_at_its_first_use() {
    let gate = |kind, field, feature: &str| finding_of(FIELDS, kind, field, &[feature, "16"]);
    let record = |field| gate(Kind::JRecordBelowMinVersion, field, "a record");
    let feature = |field, name| gate(Kind::JFeatureBelowMinVersion, field, name);
    let preview = |field, name| gate(Kind::JPreviewFeatureDisabled, field, name);
    const STATIC_MEMBER: &str = "A static member of an inner class";
    let cases: [ReportCase<'_>; 8] = [
        (
            "two uses the parser finds",
            vec![record("t1"), record("t2")],
            vec![],
            &["J27002@t1"],
        ),
        (
            "the parser's use wins over an earlier one of attribution",
            vec![record("t4")],
            vec![record("t1")],
            &["J27002@t4"],
        ),
        (
            "two uses attribution finds, the later one first",
            vec![],
            vec![record("t3"), record("t2")],
            &["J27002@t2"],
        ),
        (
            "two features with a code of their own",
            vec![
                record("t1"),
                gate(Kind::JSealedClassBelowMinVersion, "t2", "a sealed class"),
            ],
            vec![],
            &["J27002@t1", "J27003@t2"],
        ),
        (
            "two features of one code",
            vec![feature("t1", "A switch rule"), feature("t2", "'case null'")],
            vec![feature("t3", "A switch rule")],
            &["J27014@t1", "J27014@t2"],
        ),
        (
            "a feature javac reports at every use",
            vec![feature("t1", STATIC_MEMBER), feature("t2", STATIC_MEMBER)],
            vec![feature("t3", STATIC_MEMBER)],
            &["J27014@t1", "J27014@t2", "J27014@t3"],
        ),
        (
            "a preview feature that is off",
            vec![preview("t1", "x"), preview("t2", "x")],
            vec![preview("t3", "y")],
            &["J27011@t1", "J27011@t3"],
        ),
        (
            "what is no feature",
            vec![at(Kind::JVariableNotAllowed, "t1")],
            vec![at(Kind::TypeMismatch, "t2"), at(Kind::TypeMismatch, "t3")],
            &["J01077@t1", "J08001@t2", "J08001@t3"],
        ),
    ];
    for (case, syntax, semantic, expected) in cases {
        let report = compose_java(FIELDS, &[("syntax", syntax), ("semantic", semantic)]);
        assert_eq!(rendered(FIELDS, &report.diagnostics), expected, "{case}");
    }
}

/// javac reports `not.stmt` at the position of the expression's tree, its
/// operator, and goes on to attribute the expression, so a name in it keeps
/// its own error.
#[test]
fn a_misplaced_expression_is_reported_at_its_operator() {
    for (statement, expression, position) in [
        ("x + 1;", "x + 1", "+ 1"),
        ("for (int ; ; ) {}", "int", "int"),
        ("for (x + 1; ; ) {}", "x + 1", "+ 1"),
        ("for (f(), x + 1; ; ) {}", "x + 1", "+ 1"),
        ("for (; ; x + 1) {}", "x + 1", "+ 1"),
        ("x;", "x", "x"),
        ("-x;", "-x", "-x"),
        ("x[0];", "x[0]", "[0]"),
    ] {
        let source = format!("class A {{ void f() {{ {statement} }} }}");
        let (mut db, file) = TestDb::single_java(&source);
        db.seal_workspace();
        let found = vlie_analysis::all_diagnostics(db.db(), file);
        let misplaced: Vec<_> = found
            .iter()
            .filter(|d| d.kind == Kind::JNotAStatement)
            .map(|d| (d.range, d.reported_at()))
            .collect();
        let expected = (range_of(&source, expression), start_of(&source, position));
        assert_eq!(misplaced, [expected], "{statement}: {found:?}");
        // At one position only one error is kept, the earlier stage's.
        let names = found
            .iter()
            .filter(|d| d.kind == Kind::UnresolvedName)
            .count();
        let apart = source
            .find('x')
            .is_some_and(|x| x != usize::from(expected.1));
        assert_eq!(names, usize::from(apart), "{statement}: {found:?}");
    }
}

/// A finding that stands in no statement keeps its own start.
#[test]
fn a_misplaced_expression_outside_a_statement_keeps_its_start() {
    for text in ["A", "int t1"] {
        let found = vec![finding(FIELDS, Kind::JNotAStatement, text)];
        let report = compose_java(FIELDS, &[("syntax", found)]);
        let [only] = &report.diagnostics[..] else {
            panic!("{text}: {:?}", report.diagnostics);
        };
        assert_eq!(only.reported_at(), start_of(FIELDS, text), "{text}");
    }
}

/// javac's rules hold for Java files alone: kotlinc reports every error.
#[test]
fn a_kotlin_file_keeps_every_finding() {
    let source = "val t1 = 1\nval t2 = 2\n";
    for language in [
        vlie_core::Language::Kotlin,
        vlie_core::Language::KotlinScript,
    ] {
        let mut db = TestDb::new();
        let (file, _) = db.add_file_lang(source, language);
        db.seal_workspace();
        let late = finding(source, Kind::KEmptyParenthesizedExpression, "t1")
            .with_reported_at(start_of(source, "t2"));
        let report = compose_at(
            &db,
            file,
            AvailabilityLevel::FullSemantic,
            &[
                (
                    "syntax",
                    vec![
                        late,
                        finding(source, Kind::KEmptyParenthesizedExpression, "t2"),
                    ],
                ),
                ("type", vec![finding(source, Kind::KTypeMismatch, "t2")]),
                (
                    "semantic",
                    vec![finding(source, Kind::KUnresolvedReference, "t2")],
                ),
            ],
        );
        let [late, here, mismatch, name] = &report.diagnostics[..] else {
            panic!("{language:?}: {:?}", report.diagnostics);
        };
        assert_eq!(late.range, range_of(source, "t1"));
        assert_eq!(here.kind, late.kind);
        assert_eq!(mismatch.kind, Kind::KTypeMismatch);
        assert_eq!(name.kind, Kind::KUnresolvedReference);
    }
}
