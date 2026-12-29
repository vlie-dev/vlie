// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The descriptor table: every diagnostic, defined once.
//!
//! Each entry gives a diagnostic's documentation, its variant, its code, its
//! compiler counterpart, its message template and, where they differ from the
//! defaults, its level, its tag, its javac lint category, its default state,
//! its doclint group and its javac stage. The `diagnostics!` macro generates
//! [`DiagnosticKind`] and every per-variant table from this one list, so adding
//! a diagnostic edits one entry, and an entry that leaves out its counterpart
//! doesn't compile.
//!
//! An entry is `Variant = "code" => counterpart, "message";`. The counterpart is
//! `javac["key", …]` with the javac keys bare, `kotlinc["NAME", …]` or
//! `vlie_only`, so the key the compiler reports sits beside the code it maps to
//! (REQ-3417, REQ-9783). The message may be followed by, in this order:
//!
//! - `, theme = Syntax` to file the diagnostic in a theme other than the one
//!   its code identifies at assignment (REQ-3416);
//! - `, level = Warning` (the default is `Error`), or
//!   `, level = Warning => Error @ "Feature"` for a level that changes once the
//!   named Kotlin language feature is enabled for the file (REQ-3418);
//! - `, tag = Unnecessary` or `, tag = Deprecated` (the default is no tag);
//! - `, lint = "unchecked"`, the javac lint category that switches a Java
//!   warning, followed by `mandatory` for one javac reports as a mandatory
//!   warning, which `-nowarn` leaves in place (the default is none);
//! - `, default = off` for a diagnostic reported only once a build option or
//!   the configuration turns it on (the default is on);
//! - `, doclint = "syntax"`, `"missing"` or `"reference"`, the doclint group of a
//!   diagnostic javac reports only under `-Xdoclint` (the default is none);
//! - `, stage = Lexer`, `, stage = Parser`, `, stage = Syntax`,
//!   `, stage = Attribution`, `, stage = Flow` or `, stage = Modules`, the
//!   javac stage that reports a code of the Java syntax stage, where it differs
//!   from the stage the emitting query implies (the default is none);
//! - `, suppress = [Tool: "name", ...]`, declared Vlie and foreign-tool
//!   suppression names accepted by `@SuppressWarnings`, `@Suppress`,
//!   `@SuppressLint`, and `// noinspection` (the default is none).
//! - `, params = ["name": Type, ...]`, the per-rule parameter schema accepted
//!   in `[lint.rules."<code>"]`, where each `Type` is `Bool`, `Int`, `String`,
//!   or `List` (the default is empty).

use super::descriptor::{Counterpart, DiagnosticTag, JavacStage, LevelRule};
use super::severity::Severity;

/// Generates [`DiagnosticKind`] and its per-variant tables from one list of
/// `Variant = "code" => counterpart, "message" [, theme = C] [, level = L [=> L2 @ "F"]]
/// [, tag = T] [, lint = "category" [mandatory]] [, default = off]
/// [, doclint = "group"] [, stage = S] [, suppress = [Tool: "name", ...]] [, params = ["name": Type, ...]];` entries.
macro_rules! diagnostics {
    (@stage) => { None };
    (@stage $stage:ident) => { Some(JavacStage::$stage) };
    (@suppress) => { &[] };
    (@suppress $( $tool:ident : $name:literal ),+ $(,)?) => {
        &[ $( $crate::diagnostics::SuppressionName {
            tool: $crate::diagnostics::SuppressionTool::$tool,
            name: $name,
        } ),+ ]
    };
    (@params) => { &[] };
    (@params $( $param_name:literal : $param_type:ident ),* $(,)?) => {
        &[
            $( $crate::RuleParamSpec {
                name: $param_name,
                param_type: $crate::RuleParamType::$param_type,
            } ),*
        ]
    };
    (@level) => { LevelRule::Fixed(Severity::Error) };
    (@level $level:ident) => { LevelRule::Fixed(Severity::$level) };
    (@level $before:ident $after:ident $feature:literal) => {
        LevelRule::Gated {
            feature: $feature,
            before: Severity::$before,
            after: Severity::$after,
        }
    };
    (@counterpart vlie_only) => { Counterpart::VlieOnly };
    (@counterpart javac [ $($key:literal),+ ]) => { Counterpart::Javac(&[ $($key),+ ]) };
    (@counterpart kotlinc [ $($key:literal),+ ]) => { Counterpart::Kotlinc(&[ $($key),+ ]) };
    (@enabled) => { true };
    (@enabled off) => { false };
    (@tag) => { None };
    (@tag $tag:ident) => { Some(DiagnosticTag::$tag) };
    (@lint) => { None };
    (@lint $lint:literal) => { Some($lint) };
    (@mandatory) => { false };
    (@mandatory mandatory) => { true };
    (@doclint) => { None };
    (@doclint $group:literal) => { Some($group) };
    ( $( $(#[$attr:meta])* $variant:ident = $code:literal
         => $source:ident $([ $($key:literal),+ ])?
         , $message:literal
         $(, theme = $theme:ident)?
         $(, level = $level:ident $(=> $after:ident @ $feature:literal)?)?
         $(, tag = $tag:ident)?
         $(, lint = $lint:literal $($mandatory:ident)?)?
         $(, default = $default:ident)?
         $(, doclint = $doclint:literal)?
         $(, stage = $stage:ident)?
         $(, suppress = [ $($sup_tool:ident : $sup_name:literal),+ $(,)? ])?
         $(, params = [ $( $param_name:literal : $param_type:ident ),* $(,)? ] )? ; )* ) => {
        /// A flat enum of every diagnostic kind across all pipeline stages.
        ///
        /// All variants are [`Copy`]. The only variant that requires extra context
        /// is [`DiagnosticKind::JDuplicateLabel`], whose label name is stored in
        /// [`crate::Diagnostic::args`].
        #[derive(Copy, Clone, Debug, PartialEq, Eq)]
        pub enum DiagnosticKind {
            $( $(#[$attr])* $variant, )*
        }

        impl DiagnosticKind {
            /// Every diagnostic kind, in declaration order.
            ///
            /// Exists so a consumer can ask what the catalog *contains*, not only
            /// what it produced. `cargo xtask check-corpus` uses it as the
            /// denominator for coverage.
            pub const ALL: &'static [DiagnosticKind] = &[ $( DiagnosticKind::$variant, )* ];

            /// Returns the machine-readable code string (e.g., `"J01065"`).
            pub fn code(self) -> &'static str {
                match self { $( DiagnosticKind::$variant => $code, )* }
            }

            /// Looks up a built-in diagnostic kind by its machine-readable code
            /// string (e.g., `"J50001"`), returning `None` for unknown or
            /// extension codes.
            pub fn from_code(code: &str) -> Option<Self> {
                match code {
                    $( $code => Some(DiagnosticKind::$variant), )*
                    _ => None,
                }
            }

            /// The theme used by configuration, defaulting to the theme at assignment.
            pub fn category(self) -> $crate::Category {
                $( $(
                    if self == Self::$variant {
                        return $crate::Category::$theme;
                    }
                )? )*
                $crate::diagnostics::meta::assigned_category(self.code())
            }

            /// Returns the variant name (e.g., `"JUnexpectedChar"`).
            pub fn name(self) -> &'static str {
                match self { $( DiagnosticKind::$variant => stringify!($variant), )* }
            }

            /// Returns the message *template*: a `'static str` that may contain
            /// `{0}`, `{1}`, … placeholders. Use [`crate::Diagnostic::message`] to
            /// render a concrete diagnostic, which substitutes its `args`.
            pub fn message(self) -> &'static str {
                match self { $( DiagnosticKind::$variant => $message, )* }
            }

            /// Returns the rule that gives this diagnostic's default level,
            /// which may depend on the file's language features (REQ-3418).
            pub fn level_rule(self) -> LevelRule {
                match self {
                    $( DiagnosticKind::$variant =>
                        diagnostics!(@level $($level $($after $feature)?)?), )*
                }
            }

            /// Returns the compiler diagnostic this one mirrors, or that it has
            /// none (REQ-3417).
            pub fn counterpart(self) -> Counterpart {
                match self {
                    $( DiagnosticKind::$variant =>
                        diagnostics!(@counterpart $source $([ $($key),+ ])?), )*
                }
            }

            /// Returns whether this diagnostic is reported with no
            /// configuration, in a compilation at the latest release with no
            /// `-Xlint` option and preview off. A compilation's own options
            /// and release decide it per file (`vlie_salsa::check_enabled`).
            ///
            /// A Java warning that mirrors a javac warning is on exactly when
            /// javac 25 reports it with no `-Xlint` option: its lint category
            /// is one javac enables by default, or `always`, for a key javac
            /// prints with no category, and it doesn't arise only with preview
            /// on. Every other diagnostic is on unless its descriptor says
            /// `default = off`.
            pub fn enabled_by_default(self) -> bool {
                match self { $( DiagnosticKind::$variant => diagnostics!(@enabled $($default)?), )* }
            }

            /// Returns whether javac reports this warning as a mandatory one,
            /// which `-nowarn` leaves in place (`Log.DefaultDiagnosticHandler`):
            /// a warning of the `deprecation`, `removal`, `unchecked` and
            /// `preview` categories, which javac's `MandatoryWarningHandler`
            /// reports, and `sun.proprietary`, which `Check.checkSunAPI` logs as
            /// mandatory.
            pub fn mandatory_javac_warning(self) -> bool {
                match self {
                    $( DiagnosticKind::$variant =>
                        diagnostics!(@mandatory $($($mandatory)?)?), )*
                }
            }

            /// Returns the doclint group whose messages hold this diagnostic,
            /// for one javac reports only under `-Xdoclint`: `syntax` for a
            /// comment its `DocCommentParser` rejects, which
            /// `Checker.visitErroneous` reports in that group, and `missing`
            /// for the comments and tags `reportMissing` and the empty main
            /// description report.
            pub fn doclint_group(self) -> Option<&'static str> {
                match self { $( DiagnosticKind::$variant => diagnostics!(@doclint $($doclint)?), )* }
            }

            /// Returns how an editor renders the marked code, if specially
            /// (REQ-3421, REQ-3432).
            pub fn tag(self) -> Option<DiagnosticTag> {
                match self { $( DiagnosticKind::$variant => diagnostics!(@tag $($tag)?), )* }
            }

            /// Returns the javac lint category that switches this Java
            /// warning, such as `"unchecked"`, which `@SuppressWarnings` also
            /// accepts (REQ-3426).
            pub fn javac_lint(self) -> Option<&'static str> {
                match self { $( DiagnosticKind::$variant => diagnostics!(@lint $($lint)?), )* }
            }

            /// Returns the javac stage that reports this code when the Java
            /// syntax stage emits it, which decides what a failed parse keeps
            /// of it (ADR-0414), or `None` when the stage follows the query
            /// that emits it: a lexer code is a [`JavacStage::Lexer`] code,
            /// a parser code a [`JavacStage::Syntax`] code and a CST validator
            /// code a [`JavacStage::Attribution`] code. A single emission can
            /// name another stage, through [`crate::Diagnostic::javac_stage`].
            pub fn javac_stage(self) -> Option<JavacStage> {
                match self { $( DiagnosticKind::$variant => diagnostics!(@stage $($stage)?), )* }
            }

            /// Returns the declared Vlie and foreign-tool suppression names for
            /// this diagnostic, in declaration order (REQ-3415, REQ-7140).
            pub fn suppression_names(self) -> &'static [$crate::diagnostics::SuppressionName] {
                match self {
                    $( DiagnosticKind::$variant =>
                        diagnostics!(@suppress $($($sup_tool : $sup_name),+)?), )*
                }
            }

            /// Returns the preferred Vlie suppression name (the first
            /// `SuppressionTool::Vlie` entry), if the descriptor declares one
            /// (`SPC-0250`).
            pub fn vlie_suppression_name(self) -> Option<&'static str> {
                self.suppression_names()
                    .iter()
                    .find(|entry| entry.tool == $crate::diagnostics::SuppressionTool::Vlie)
                    .map(|entry| entry.name)
            }

            /// Returns the per-rule parameter schema accepted by this diagnostic
            /// in `[lint.rules."<code>"]`. Empty for diagnostics without
            /// parameters.
            pub fn params(self) -> &'static [$crate::RuleParamSpec] {
                match self {
                    $( DiagnosticKind::$variant =>
                        diagnostics!(@params $($($param_name : $param_type),*)?), )*
                }
            }

        }
    };
}

// The tests build small tables of their own with the same macro, to show what
// a descriptor field does and doesn't change.
#[cfg(test)]
pub(super) use diagnostics;

diagnostics! {
    // ════════════════════════════════════════════════════════════
    // Java Lexer
    // ════════════════════════════════════════════════════════════
    JUnexpectedChar = "J00001" => javac["illegal.char"], "This character is not valid in Java source here. Remove it, or replace it with a valid identifier, operator, or whitespace.";
    JIllegalChar = "J00002" => javac["illegal.char"], "An illegal control character was found outside a string literal. Only space, tab, form feed, and line terminators are valid Java whitespace (JLS §3.6). Remove it.";
    JIllegalNonAsciiDigit = "J00003" => javac["illegal.nonascii.digit"], "Java numeric literals must use ASCII digits 0–9. Replace the non-ASCII digit with its ASCII equivalent.";
    JUnterminatedString = "J00004" => javac["unclosed.char.lit", "unclosed.str.lit"], "This string literal is not closed before the end of the line or file. Add a closing double-quote.";
    JUnterminatedBlockComment = "J00005" => javac["unclosed.comment"], "This block comment is not closed. Add */ to terminate it.";
    JInvalidEscape = "J00006" => javac["illegal.esc.char"], "Not a valid Java escape sequence. Use \\n, \\t, \\r, \\\\, \\\", \\', \\b, \\f, \\s, \\0, \\uXXXX, or an octal escape.";
    JInvalidUnicodeEscape = "J00007" => javac["illegal.unicode.esc"], "A Unicode escape \\u needs exactly four hex digits (0–9, a–f). Provide four, e.g. \\u0041 for 'A'.";
    JEmptyCharLiteral = "J00008" => javac["empty.char.lit"], "A character literal cannot be empty. Put one character between the quotes, e.g. 'a'.";
    JIllegalLineEndInCharLit = "J00009" => javac["illegal.line.end.in.char.lit"], "A character literal cannot span lines. Use the escape \\n for a newline, or a string for multiple characters.";
    JMultipleSurrogates = "J00010" => javac["illegal.char.literal.multiple.surrogates"], "A char literal holds a single UTF-16 code unit. Use a string for a supplementary character such as an emoji.";
    JInvalidNumericLiteral = "J00011" => javac["invalid.binary.number", "invalid.hex.number"], "This numeric literal has no digits after its prefix. Hex needs 0x followed by 0–9/a–f; binary needs 0b followed by 0–1.";
    JExpectedHexDigit = "J00012" => javac["invalid.hex.number", "expected"], "This hexadecimal literal contains an invalid digit. Use 0–9 or a–f (A–F).";
    JExpectedDigit = "J00013" => javac["malformed.fp.lit"], "This floating-point literal has no digit after its exponent marker. Add the exponent digits, e.g. 1.0e10.";
    JNumericUnderscoreSequence = "J00014" => javac["illegal.underscore"], "Underscores in a number cannot be leading, trailing, or consecutive. Group digits like 1_000_000.";
    JIllegalBinaryDigit = "J00015" => javac["illegal.digit.in.binary.literal"], "Binary literals contain only 0 and 1. Replace the invalid digit.";
    JIllegalOctalDigit = "J00016" => javac["illegal.digit.in.octal.literal"], "Octal literals contain only 0–7. If you meant decimal 8, remove the leading 0.";
    JMalformedFpLit = "J00017" => javac["malformed.fp.lit"], "This floating-point literal is malformed. Use a single fractional part and at most one exponent.";
    JUnterminatedTextBlock = "J00018" => javac["unclosed.text.block"], "This text block is not closed. Add \"\"\" on its own line to terminate it.";
    JIllegalTextBlockOpen = "J00019" => javac["illegal.text.block.open"], "A text-block opener \"\"\" must be followed only by optional whitespace and then a line break (JLS §3.10.6). Move the content to the next line.";
    JHexFloatWithoutExponent = "J00021" => javac["malformed.fp.lit"], "A hexadecimal floating-point literal needs a binary exponent marked with p or P, e.g. 0x1.5p0.";
    JIllegalLineContinuation = "J00022" => javac["illegal.esc.char", "unclosed.str.lit"], "Line continuations (\\ at end of line) are allowed only in text blocks. Use \\n for a newline, or convert this to a text block.";
    JUnsupportedHexEscape = "J00024" => javac["illegal.esc.char"], "Java has no \\x escape. Use \\uXXXX for Unicode code points, e.g. \\u0041 for 'A'.";
    JLexerInvalidHexDigits = "J00027" => javac["illegal.unicode.esc", "empty.char.lit"], "A Unicode escape \\u needs exactly four hex digits, but fewer were found. Pad with leading zeros, e.g. \\u000A.";
    IllegalCharForEncoding = "J00033" => javac["illegal.char.for.encoding"], "The bytes {0} don't encode a character in {1}, so the file reads U+FFFD here. Save the file as {1}, or compile it with the encoding it is written in.";

    // ════════════════════════════════════════════════════════════
    // Kotlin Lexer
    // ════════════════════════════════════════════════════════════
    KUnexpectedChar = "K00001" => kotlinc["SYNTAX"], "unexpected character";
    KIllegalChar = "K00002" => kotlinc["SYNTAX"], "illegal character";
    KIllegalNonAsciiDigit = "K00003" => kotlinc["SYNTAX"], "non-ASCII digit in numeric literal";
    KUnterminatedString = "K00004" => kotlinc["SYNTAX"], "unterminated string literal";
    KUnterminatedBlockComment = "K00005" => kotlinc["SYNTAX"], "unterminated block comment";
    KInvalidEscape = "K00006" => kotlinc["ILLEGAL_ESCAPE"], "invalid escape sequence";
    KInvalidUnicodeEscape = "K00007" => kotlinc["ILLEGAL_ESCAPE"], "invalid unicode escape";
    KEmptyCharLiteral = "K00008" => kotlinc["EMPTY_CHARACTER_LITERAL"], "empty character literal";
    KIllegalLineEndInCharLit = "K00009" => kotlinc["INCORRECT_CHARACTER_LITERAL"], "illegal line end in character literal";
    KMultipleSurrogates = "K00010" => kotlinc["TOO_MANY_CHARACTERS_IN_CHARACTER_LITERAL"], "multiple surrogate pairs in character literal";
    KInvalidNumericLiteral = "K00011" => kotlinc["INT_LITERAL_OUT_OF_RANGE"], "invalid numeric literal";
    KExpectedHexDigit = "K00012" => kotlinc["INT_LITERAL_OUT_OF_RANGE"], "expected hexadecimal digit";
    KExpectedDigit = "K00013" => kotlinc["SYNTAX"], "expected digit";
    KNumericUnderscoreSequence = "K00014" => kotlinc["ILLEGAL_UNDERSCORE"], "illegal underscore sequence in numeric literal";
    KIllegalBinaryDigit = "K00015" => kotlinc["INT_LITERAL_OUT_OF_RANGE"], "illegal binary digit";
    KMalformedFpLit = "K00017" => kotlinc["SYNTAX"], "malformed floating-point literal";
    KUnsupportedHexEscape = "K00024" => kotlinc["ILLEGAL_ESCAPE"], "unsupported hex escape sequence";
    KLexerInvalidUnicodeOverflow = "K00026" => kotlinc["ILLEGAL_ESCAPE"], "extra hexadecimal digits after Unicode escape in character literal";
    KLexerInvalidHexDigits = "K00027" => kotlinc["ILLEGAL_ESCAPE"], "invalid hexadecimal digits in escape";
    KUnterminatedInterpolation = "K00028" => kotlinc["SYNTAX"], "unterminated string interpolation";
    KUnterminatedMultilineString = "K00030" => kotlinc["SYNTAX"], "unterminated multiline string";
    KUnterminatedBacktickIdentifier = "K00031" => kotlinc["SYNTAX"], "unterminated backtick identifier";
    KEmptyBacktickIdentifier = "K00032" => kotlinc["SYNTAX"], "empty backtick identifier";
    KNewlineInBacktickIdentifier = "K00033" => kotlinc["SYNTAX"], "newline inside backtick identifier";
    KWrongLongSuffix = "K00034" => kotlinc["WRONG_LONG_SUFFIX"], "use 'L' instead of 'l' for a long literal suffix";
    KLeadingZeroInDecimalLiteral = "K00035" => kotlinc["INT_LITERAL_WITH_LEADING_ZEROS"], "leading zeros are not allowed in a decimal literal";

    // ════════════════════════════════════════════════════════════
    // Java Syntax
    // ════════════════════════════════════════════════════════════
    JExpectedSemicolon = "J01001" => javac["expected"], "A semicolon is required to end this statement. Add ';' after the expression.";
    JExpectedRParen = "J01002" => javac["expected", "expected2", "expected3"], "A closing parenthesis ')' is required to close this '(' construct. Add ')'.";
    JExpectedRBracket = "J01003" => javac["expected"], "A closing bracket ']' is required to close the array dimension. Add ']' after the index expression.";
    JExpectedRBrace = "J01004" => javac["expected", "premature.eof", "illegal.start.of.expr"], "A closing brace '}' is required to close this block. Add '}'.";
    JExpectedComma = "J01005" => javac["expected", "expected2", "expected3", "class.method.or.field.expected"], "A comma is required to separate elements in this list. Add ',' between the items.";
    JExpectedIdent = "J01006" => javac["expected", "enum.constant.expected", "premature.eof", "expected.str"], "An identifier (name) is required here. Provide a valid name.";
    JExpectedType = "J01007" => javac["expected", "illegal.start.of.expr", "illegal.start.of.type"], "A type name is required here (e.g. a class or interface name). Provide a valid type.";
    JExpectedExpr = "J01008" => javac["illegal.start.of.expr", "premature.eof"], "An expression is required here (e.g. a variable, literal, or method call). Provide a valid expression.";
    JExpectedColon = "J01009" => javac["expected"], "A colon ':' is required here (e.g. in a ternary expression or enhanced-for loop). Add ':'.";
    JExpectedArrow = "J01010" => javac["expected2", "not.stmt"], "An arrow '->' is required here (e.g. in a lambda or switch rule). Add '->'.";
    JExpectedExtendsImplements = "J01011" => javac["illegal.start.of.type"], "The keyword 'extends' or 'implements' is required here after the class/interface name. Add the appropriate keyword and a type.";
    JExpectedIn = "J01012" => javac["expected"], "A colon ':' is required between the variable and the iterable in a for-each loop. Add ':'.";
    JExpectedDot = "J01015" => javac["expected"], "A dot '.' is required here to continue a qualified name or member access. Add '.'.";
    JExpectedQualifiedName = "J01016" => javac["expected"], "A qualified name (e.g. java.lang.String) is required here. Provide a valid name.";
    JExpectedLambdaParam = "J01017" => javac["expected", "illegal.start.of.expr"], "A lambda parameter (identifier or parameter list) is required here. Provide a valid lambda parameter.";
    JExpectedAnnotationName = "J01018" => javac["expected"], "An annotation name is required after '@'. Provide the name of the annotation type.";
    JExpectedMemberName = "J01019" => javac["expected"], "A member name is required here after '.'. Provide a valid field or method name.";
    JExpectedModuleDirective = "J01020" => javac["invalid.module.directive"], "A module directive (requires, exports, opens, uses, provides) is required here. Provide a valid directive.";
    JExpectedLBrace = "J01021" => javac["expected", "class.method.or.field.expected"], "An opening brace '{' is required here to start a block or body. Add '{'.";
    JExpectedLParen = "J01022" => javac["expected"], "An opening parenthesis '(' is required here. Add '('.";
    JExpectedWhileKeyword = "J01023" => javac["expected", "illegal.start.of.expr"], "The keyword 'while' is required here to close a do-while loop. Add 'while (...);'.";
    JExpectedAt = "J01024" => javac["expected", "dot.class.expected"], "An '@' is required here to start an annotation. Add '@' followed by the annotation name.";
    JExpectedEq = "J01025" => javac["expected"], "An '=' is required here (e.g. in a variable declaration or annotation element). Add '='.";
    JExpectedGt = "J01026" => javac["expected", "expected2", "class.method.or.field.expected"], "A closing '>' is required to close the type argument list. Add '>'.";
    JUnexpectedInDeclaration = "J01027" => javac["statement.not.expected", "class.method.or.field.expected", "expected4", "expected.module", "expected.module.or.open"], "This token cannot appear here in a declaration. Remove it or fix the surrounding declaration syntax.";
    JUnexpectedInStatement = "J01028" => javac["expected", "illegal.start.of.expr"], "This token cannot start or continue a statement here. Remove it or fix the surrounding statement syntax.";
    JUnexpectedInExpression = "J01029" => javac["illegal.start.of.expr"], "This token cannot appear in an expression here. Remove it or fix the expression syntax.";
    JUnexpectedInType = "J01030" => javac["expected", "illegal.start.of.type"], "This token cannot appear in a type here. Remove it or provide a valid type.";
    JUnexpectedAfterCaseLabel = "J01031" => javac["illegal.start.of.expr"], "This token is not valid after a case label. Add ':' or '->' and a statement or expression.";
    JUnexpectedColonInForEach = "J01032" => javac["expected", "illegal.start.of.expr"], "A ':' is not valid here in a for statement. Use '=', ';', or switch to a for-each loop.";
    JUnexpectedInClassBody = "J01033" => javac["illegal.start.of.type"], "This token cannot appear directly in a class body. Remove it or wrap it in a valid member declaration.";
    JUnexpectedAfterMethodRef = "J01034" => javac["expected"], "This token cannot appear after '::' in a method reference. Provide a valid method name.";
    JUnexpectedInAnnotationArg = "J01035" => javac["expected", "illegal.start.of.expr"], "This token cannot appear in an annotation argument. Provide a valid constant expression or annotation.";
    JUnexpectedInImport = "J01036" => javac["expected", "class.method.or.field.expected"], "This token cannot appear in an import declaration. Fix the import path.";
    JUnexpectedInRecordComponent = "J01037" => javac["illegal.start.of.type"], "This token cannot appear in a record component. Provide a valid component type and name.";
    JUnexpectedInEnumBody = "J01038" => javac["enum.constant.expected"], "This token cannot appear directly in an enum body. Remove it or wrap it in a valid enum member.";
    JUnexpectedInModule = "J01039" => javac["expected"], "This token cannot appear in a module declaration. Use a valid module directive.";
    JUnexpectedInTypeParams = "J01040" => javac["expected", "class.method.or.field.expected"], "This token cannot appear in a type parameter. Provide a valid type parameter (e.g. 'T extends Foo').";
    JUnexpectedInRecordBody = "J01041" => javac["illegal.start.of.type"], "This token cannot appear directly in a record body. Remove it or wrap it in a valid record member.";
    JUnexpectedInSwitchBody = "J01042" => javac["expected3", "switch.case.unexpected.statement"], "This token cannot appear directly in a switch body. Use 'case' or 'default' labels.";
    JUnexpectedInReturnStatement = "J01043" => javac["illegal.start.of.expr"], "This token cannot appear in a return statement. Fix or remove the return expression.";
    JUnexpectedInThrowStatement = "J01044" => javac["illegal.start.of.expr"], "This token cannot appear in a throw statement. Provide a valid throwable expression.";
    JUnexpectedInParameterList = "J01045" => javac["expected", "illegal.start.of.type"], "This token cannot appear in a parameter list. Provide valid parameter declarations.";
    JUnexpectedInAssertStatement = "J01046" => javac["illegal.start.of.expr"], "This token cannot appear in an assert statement. Provide a valid boolean expression.";
    JUnexpectedInTryBlock = "J01047" => javac["illegal.start.of.type"], "This token cannot appear directly in a try block. Use valid statements inside the try body.";
    JUnexpectedInMethodDeclaration = "J01048" => javac["expected2", "illegal.start.of.expr", "illegal.start.of.type", "premature.eof"], "This token cannot appear in a method declaration. Fix the return type, name, or parameter list.";
    JUnexpectedInFieldDeclaration = "J01049" => javac["expected", "illegal.start.of.type"], "This token cannot appear in a field declaration. Fix the field type, name, or initializer.";
    JUnexpectedInIfBody = "J01050" => javac["illegal.start.of.type", "illegal.start.of.stmt"], "This token cannot appear as the body of an if statement. Provide a valid statement.";
    JUnexpectedInWhileBody = "J01051" => javac["illegal.start.of.type"], "This token cannot appear as the body of a while loop. Provide a valid statement.";
    JUnexpectedInForBody = "J01052" => javac["illegal.start.of.type"], "This token cannot appear as the body of a for loop. Provide a valid statement.";
    JPrematureEOF = "J01053" => javac["premature.eof"], "The file ended while the parser was still reading a construct. Complete or close the unfinished code.";
    JMissingTypeInDeclaration = "J01054" => javac["expected"], "A type is missing in this declaration. Provide a valid type before the variable or field name.";
    JUnexpectedInTernaryExpression = "J01056" => javac["illegal.start.of.expr"], "This token cannot appear in a ternary expression. Provide valid condition, then-value, and else-value.";
    JUnexpectedInCastExpression = "J01057" => javac["illegal.start.of.type"], "This token cannot appear in a cast expression. Provide a valid type inside '(' ')'.";
    JUnexpectedInSwitchExpression = "J01058" => javac["illegal.start.of.expr"], "This token cannot appear in a switch expression. Use valid case rules or statements.";
    JUnexpectedInPrimaryExpression = "J01059" => javac["illegal.start.of.expr"], "This token cannot start or continue a primary expression. Provide a valid literal, name, or parenthesized expression.";
    JUnexpectedInTypeArgumentList = "J01060" => javac["illegal.start.of.type", "not.stmt"], "This token cannot appear in a type argument list. Provide valid type arguments inside '<' '>'.";
    JUnexpectedInTypeParameterList = "J01061" => javac["expected"], "This token cannot appear between type parameters. Provide valid type parameter declarations.";
    JUnexpectedInWildcardType = "J01062" => javac["expected", "expected2"], "This token cannot appear in a wildcard type. Use '? extends T' or '? super T'.";
    JUnexpectedInIntersectionType = "J01063" => javac["expected", "illegal.start.of.expr", "illegal.start.of.type", "not.stmt"], "This token cannot appear in an intersection type. Separate type bounds with '&'.";
    JVarWithMultipleDeclarators = "J02001" => javac["restricted.type.not.allowed.compound"], "'var' can declare only one variable. Split this into separate declarations, e.g. 'var x = 1; var y = 2;'.", stage = Syntax;
    /// `yield` with no value expression.
    JYieldMissingValue = "J01064" => javac["illegal.start.of.expr"], "A 'yield' statement in a switch expression requires a value. Add an expression after 'yield'.";

    // ════════════════════════════════════════════════════════════
    // Kotlin Parser
    // ════════════════════════════════════════════════════════════
    KExpectedRParen = "K01001" => kotlinc["SYNTAX"], "A closing parenthesis ')' is required to close the '(' opened here. Add ')'.";
    KExpectedRBracket = "K01002" => kotlinc["SYNTAX"], "A closing bracket ']' is required to close the '[' opened here. Add ']'.";
    KExpectedRBrace = "K01003" => kotlinc["SYNTAX"], "A closing brace '}' is required to close the block opened here. Add '}'.";
    KExpectedDot = "K01004" => kotlinc["SYNTAX"], "A '.' is required to access a member of the parenthesized expression. Insert '.' before the member name.";
    KExpectedArrow = "K01005" => kotlinc["SYNTAX"], "A lambda or function type requires '->' after its parameter list. Add '->' before the body.";
    KExpectedLBrace = "K01006" => kotlinc["SYNTAX"], "A block body must start with '{'. Add '{' to open the body.";
    KExpectedLParen = "K01007" => kotlinc["SYNTAX"], "'if', 'while', and 'for' must be followed by '(' enclosing the condition. Add '('.";
    KExpectedGt = "K01008" => kotlinc["SYNTAX"], "A type argument list must be closed with '>'. Add '>'.";
    KExpectedIdentifier = "K01009" => kotlinc["SYNTAX"], "An identifier (name) is required here. Provide a valid name.";
    KExpectedType = "K01010" => kotlinc["SYNTAX"], "A type is required here. Provide a type name, a nullable type 'T?', or a function type '(T) -> U'.";
    KExpectedWhileKeyword = "K01011" => kotlinc["SYNTAX"], "A 'do' loop must end with 'while (condition)'. Add 'while (...)' after the body.";
    KExpectedWhenArrow = "K01012" => kotlinc["SYNTAX"], "A 'when' entry requires '->' between its condition and body. Add '->'.";
    KExpectedClassName = "K01013" => kotlinc["SYNTAX"], "A class or interface declaration must have a name. Provide a name after 'class' or 'interface'.";
    KExpectedTypeAliasName = "K01014" => kotlinc["SYNTAX"], "A typealias must have a name. Provide a name after 'typealias'.";
    KExpectedPackageName = "K01015" => kotlinc["SYNTAX"], "The 'package' directive must be followed by a package name. Provide the dotted package name.";
    KExpectedImportPath = "K01016" => kotlinc["SYNTAX"], "An 'import' must be followed by a qualified name, optionally ending with '*' or 'as alias'. Provide the import path.";
    KExpectedConstructorDelegation = "K01017" => kotlinc["SYNTAX"], "A secondary constructor must delegate with 'this(...)' or 'super(...)' after ':'. Add the delegation call.";
    KExpectedEq = "K01018" => kotlinc["SYNTAX"], "A typealias requires '=' between the alias name and the aliased type. Add '='.";
    KExpectedLabelName = "K01019" => kotlinc["SYNTAX"], "A labeled jump ('return@', 'break@', 'continue@') needs a label name after '@'. Provide the label.";
    KUnexpectedInDeclaration = "K01020" => kotlinc["SYNTAX"], "This token cannot start a declaration. Use a declaration (class, fun, val, var, object, typealias) or a modifier.";
    KUnexpectedInStatement = "K01021" => kotlinc["SYNTAX"], "This token cannot start a statement. Use a statement, expression, declaration, or control-flow construct.";
    KUnexpectedInExpression = "K01022" => kotlinc["SYNTAX"], "This token cannot start an expression. Use a literal, identifier, operator, or control-flow expression.";
    KUnexpectedInType = "K01023" => kotlinc["SYNTAX"], "This token cannot start a type. Use a type name, a function type '(T) -> U', or a nullable type 'T?'.";
    KUnexpectedInClassBody = "K01024" => kotlinc["SYNTAX"], "This token is not valid inside a class body. Use a property, function, init block, companion object, or nested class.";
    KUnexpectedInWhenBody = "K01025" => kotlinc["SYNTAX"], "This token is not valid in a 'when' body. Entries take the form 'condition -> body' or 'else -> body'.";
    KUnexpectedInWhenEntry = "K01026" => kotlinc["SYNTAX"], "This token is not valid as a 'when' condition. Use an expression, 'is Type', 'in range', or 'else'.";
    KUnexpectedInParameterList = "K01027" => kotlinc["SYNTAX"], "This token is not valid in a parameter list. Parameters take the form 'name: Type' or 'modifier name: Type = default'.";
    KUnexpectedInClassParameterList = "K01028" => kotlinc["SYNTAX"], "This token is not valid in a primary constructor parameter list. Class parameters take the form '(val/var)? name: Type (= default)?'.";
    KUnexpectedInTypeParameterList = "K01029" => kotlinc["SYNTAX"], "This token is not valid as a type parameter. Type parameters are identifiers, optionally with variance ('in'/'out') or bounds (': Type').";
    KUnexpectedInTypeArgumentList = "K01030" => kotlinc["SYNTAX"], "This token is not valid as a type argument. Use a type name, a nullable type, or '*' for a star projection.";
    KUnexpectedInAnnotationArgument = "K01031" => kotlinc["SYNTAX"], "This token is not valid in an annotation argument list. Check for a missing comma or an extra token.";
    KUnexpectedInImport = "K01032" => kotlinc["SYNTAX"], "This token is not valid in an import path. Import paths are identifiers separated by '.', optionally ending with '*' or 'as Alias'.";
    KUnexpectedInSuperTypeList = "K01033" => kotlinc["SYNTAX"], "This token is not valid as a super type. Use a class or interface name, optionally with constructor arguments '(...)' or a delegation 'by expr'.";
    KUnexpectedInForHeader = "K01034" => kotlinc["SYNTAX"], "This token is not valid in a for-loop header. Use 'for (val? name in iterable)' or 'for ((a, b) in iterable)'.";
    KUnexpectedInDestructuringPattern = "K01035" => kotlinc["SYNTAX"], "This token is not valid in a destructuring declaration. Components are identifiers or '_', optionally with a type annotation.";
    KUnexpectedAfterCallableRef = "K01036" => kotlinc["SYNTAX"], "After '::', provide a member name, 'class', or '<T>' for a generic reference (e.g. 'String::length', 'String::class', '::println').";
    KUnexpectedInStringTemplate = "K01037" => kotlinc["SYNTAX"], "This token is not valid inside a string interpolation '${ }'. Provide a valid expression.";
    KUnexpectedInLambdaParameters = "K01038" => kotlinc["SYNTAX"], "This token is not valid as a lambda parameter. Lambda parameters are identifiers with optional type annotations, e.g. '{ x: Int -> ... }'.";
    KUnexpectedInIfBody = "K01039" => kotlinc["SYNTAX"], "This token is not valid as the body of an 'if'. Provide an expression, a statement, or a block.";
    KUnexpectedInWhileBody = "K01040" => kotlinc["SYNTAX"], "This token is not valid as the body of a 'while' loop. Provide a block or a single statement.";
    KUnexpectedInForBody = "K01041" => kotlinc["SYNTAX"], "This token is not valid as the body of a 'for' loop. Provide a block or a single statement.";
    KUnexpectedInDoBody = "K01042" => kotlinc["SYNTAX"], "This token is not valid as the body of a 'do-while' loop. Provide a block or a single statement.";
    KUnexpectedInTryBlock = "K01043" => kotlinc["SYNTAX"], "This token is not valid inside a 'try' block. Provide a valid statement.";
    KUnexpectedInCatchClause = "K01044" => kotlinc["SYNTAX"], "This token is not valid in a 'catch' clause. Use 'catch (name: ExceptionType)'.";
    KUnexpectedInPrimaryExpression = "K01045" => kotlinc["SYNTAX"], "This token cannot start an expression. Provide a literal, identifier, call, control-flow expression, or operator.";
    KUnexpectedInWhenCondition = "K01046" => kotlinc["SYNTAX"], "This token is not valid in a 'when' condition. Use an expression, 'is Type', 'in range', or 'else'.";
    KUnexpectedInTypeConstraintList = "K01047" => kotlinc["SYNTAX"], "This token is not valid in a 'where' clause. Constraints take the form 'T : TypeBound'; provide a valid type as the bound.";
    KUnexpectedInCallArguments = "K01048" => kotlinc["SYNTAX"], "This token is not valid in an argument list. Arguments are expressions, named arguments 'name = expr', or spreads '*expr'.";
    KUnexpectedInIndexArguments = "K01049" => kotlinc["SYNTAX"], "This token is not valid inside '[...]'. Provide a valid index expression.";
    KAnnotationWithoutName = "K01050" => kotlinc["SYNTAX"], "'@' must be followed by an annotation name (an identifier). Provide a valid name after '@'.";
    KUnexpectedInElvisExpression = "K01051" => kotlinc["SYNTAX"], "After '?:', provide a fallback expression.";
    KUnexpectedInCheckExpression = "K01052" => kotlinc["SYNTAX"], "After 'is'/'!is', provide a type; after 'in'/'!in', provide a range or collection expression.";
    KUnexpectedInAsExpression = "K01053" => kotlinc["SYNTAX"], "After 'as' or 'as?', provide a target type for the cast.";
    KUnexpectedInRangeExpression = "K01054" => kotlinc["SYNTAX"], "After '..' or '..<', provide an end expression for the range.";
    KUnexpectedInLambdaBody = "K01055" => kotlinc["SYNTAX"], "This token is not valid inside a lambda body. Provide a valid statement or expression.";
    KUnexpectedInObjectLiteral = "K01056" => kotlinc["SYNTAX"], "This token is not valid inside an object body. Provide a property, function, or nested class declaration.";
    KUnexpectedInCollectionLiteral = "K01057" => kotlinc["SYNTAX"], "This token is not valid inside a collection literal '[ ]'. Provide valid elements.";
    KUnexpectedInFunctionType = "K01058" => kotlinc["SYNTAX"], "This token is not valid in a function type parameter. Provide a type, e.g. '(Int, String) -> Boolean'.";
    KUnexpectedInDefinitelyNonNullType = "K01059" => kotlinc["SYNTAX"], "A definitely-non-nullable type takes the form 'T & Any'. Provide valid type names on both sides of '&'.";
    KNullableTypeMultiple = "K12012" => kotlinc["REDUNDANT_NULLABLE"], "type cannot be nullable more than once",
        level = Warning, tag = Unnecessary;
    KExpectedDotBeforeFunType = "K01060" => kotlinc["SYNTAX"], "A receiver function type needs a '.' between the receiver type and the parameter list: 'ReceiverType.(Params) -> ReturnType'. Add '.'.";
    KDuplicateSuspendModifier = "K02001" => kotlinc["REPEATED_MODIFIER"], "The 'suspend' modifier appears more than once in this function type. Remove the duplicate.";
    KFunTypeParamNoDefault = "K02002" => kotlinc["UNSUPPORTED"], "Function-type parameters cannot have default values. Remove '= <expr>' — defaults are only allowed in function declarations.";
    KModifierNotAllowedInFunType = "K02003" => kotlinc["UNSUPPORTED"], "This modifier is not valid in a function-type parameter. Only 'suspend' applies to function types — remove the modifier.";
    KValVarNotAllowedInFunType = "K02004" => kotlinc["UNSUPPORTED"], "'val' and 'var' are not valid in function-type parameters, which are types only, e.g. '(Int, String) -> Boolean'. Remove the keyword.";
    KExpectedIdentAfterDot = "K01061" => kotlinc["SYNTAX"], "After '.', provide a member name (property, method, or nested class). Remove the invalid token.";
    KExpectedIdentAfterSafeDot = "K01062" => kotlinc["SYNTAX"], "After '?.', provide a member name (property, method, or nested class). Remove the invalid token.";
    KExpectedCatchOrFinally = "K01063" => kotlinc["SYNTAX"], "A 'try' must have at least one 'catch' clause or a 'finally' clause. Add 'catch (e: Exception) { }' or 'finally { }'.";
    KCatchParamNoDefault = "K02005" => kotlinc["CATCH_PARAMETER_WITH_DEFAULT_VALUE"], "A catch-clause parameter cannot have a default value. Remove '= <expr>' — catch parameters only declare the exception variable and its type.";
    KModifierNotAllowedInForParam = "K02006" => kotlinc["WRONG_MODIFIER_TARGET"], "Modifiers are not allowed on a for-loop variable binding. Remove the modifier.";
    KValVarNotAllowedInForParam = "K02007" => kotlinc["VAL_OR_VAR_ON_LOOP_PARAMETER"], "In a Kotlin 'for' loop the binding is implicit. Remove 'val'/'var': 'for (x in list)'.";
    KValVarNotAllowedInCatchParam = "K02008" => kotlinc["VAL_OR_VAR_ON_CATCH_PARAMETER"], "Catch-clause parameters do not take 'val' or 'var'. Remove the keyword: 'catch (e: Exception)'.";
    KThrowRequiresExpression = "K01068" => kotlinc["SYNTAX"], "'throw' requires an expression";
    KEmptyCallArgument = "K01069" => kotlinc["SYNTAX"], "call argument is empty";
    KEmptyParenthesizedExpression = "K01070" => kotlinc["SYNTAX"], "parenthesized expression is empty";
    KExpressionBodyIsDeclaration = "K01071" => kotlinc["EXPRESSION_EXPECTED"], "expression expected, but a declaration was found";
    KSpaceBeforeLabel = "K01072" => kotlinc["SYNTAX"], "A label reference must follow its keyword directly, as in 'return@label'. Remove the space or comment before '@'.";
    KMissingStatementSeparator = "K01073" => kotlinc["SYNTAX"], "Two statements or declarations on one line need a ';' between them. Add ';', or start a new line.";

    // Kotlin Syntax — syntax-analysis syntactic-shape rules
    KSuperIsNotAnExpression = "K01064" => kotlinc["SUPER_IS_NOT_AN_EXPRESSION"], "'super' cannot be used as a value. Only member access such as 'super.member' is allowed.";
    KAssignmentInExpressionContext = "K01065" => kotlinc["ASSIGNMENT_IN_EXPRESSION_CONTEXT"], "An assignment cannot be used as an expression. Use '==' for comparison, or assign on its own line.";
    KWrappedLhsInAssignment = "K01066" => kotlinc["WRAPPED_LHS_IN_ASSIGNMENT_WARNING", "WRAPPED_LHS_IN_ASSIGNMENT_ERROR"], "The left-hand side of an assignment cannot be parenthesized. Remove the parentheses.", level = Warning => Error @ "ForbidParenthesizedLhsInAssignments";
    KInvalidIfAsExpression = "K01067" => kotlinc["INVALID_IF_AS_EXPRESSION"], "An 'if' used as an expression must have an 'else' branch. Add 'else', or use the 'if' as a statement.";

    // Kotlin Modifiers & declaration shape — syntax-analysis structural rules
    KVariableWithNoTypeNoInitializer = "K02026" => kotlinc["VARIABLE_WITH_NO_TYPE_NO_INITIALIZER", "PROPERTY_WITH_NO_TYPE_NO_INITIALIZER"], "A 'val' or 'var' needs either a declared type or an initializer. Add ': Type' or '= value'.";
    KPropertyInitializerError = "K02027" => kotlinc["PROPERTY_INITIALIZER_IN_INTERFACE", "PROPERTY_INITIALIZER_NO_BACKING_FIELD", "PROPERTY_INITIALIZER_WITH_EXPLICIT_FIELD_DECLARATION"], "This property cannot have an initializer for its declaration shape (abstract, interface, no backing field, or an explicit 'field'). Remove the initializer, or change the declaration.";
    KValOrVarOnParameter = "K02028" => kotlinc["VAL_OR_VAR_ON_FUN_PARAMETER", "VAL_OR_VAR_ON_SECONDARY_CONSTRUCTOR_PARAMETER"], "'val'/'var' is not allowed on a function parameter. Remove the modifier (use a primary-constructor parameter to declare a property).";
    KInlineParameterModifierWithoutInline = "K02029" => kotlinc["ILLEGAL_INLINE_PARAMETER_MODIFIER"], "'noinline'/'crossinline' is only allowed on a parameter of an 'inline' function. Mark the function 'inline', or remove the modifier.";

    // Kotlin Imports & packages — file-import-map model by-products
    KUnresolvedImport = "K03001" => kotlinc["UNRESOLVED_IMPORT"], "Unresolved import '{0}': the target is not on the classpath or in the project. Check the spelling, add the dependency, or remove the import.";
    KPackageCannotBeImported = "K03002" => kotlinc["PACKAGE_CANNOT_BE_IMPORTED"], "Packages cannot be imported. Import a specific member with '.Name', or use an on-demand import with '.*'.";
    KCannotBeImported = "K03003" => kotlinc["CANNOT_BE_IMPORTED"], "Cannot import '{0}'. Functions and properties can only be imported from packages or objects. Import from a companion object or the enclosing object instead.";
    KCannotAllUnderImportFromSingleton = "K03004" => kotlinc["CANNOT_ALL_UNDER_IMPORT_FROM_SINGLETON"], "Cannot import on demand from object '{0}'. Import its members individually.";
    KConflictingImport = "K03005" => kotlinc["CONFLICTING_IMPORT"], "Conflicting import: the name '{0}' is imported more than once. Alias one import with 'as', e.g. 'import java.sql.Date as SqlDate'.";
    KOperatorRenamedOnImport = "K03006" => kotlinc["OPERATOR_RENAMED_ON_IMPORT"], "An operator function cannot be renamed to a different operator on import. Remove the 'as' alias, or use a non-operator name.", level = Warning;
    /// A single named import (`import a.b.C`) resolves to more than one distinct
    /// top-level type declared under the same package and simple name — e.g. two
    /// workspace files each declaring `class C` in package `a.b`. Kotlin has no
    /// cross-file duplicate-classifier check (unlike Java's `DuplicateClass`,
    /// which already covers this precondition), so this is the only place the
    /// condition is ever flagged.
    KAmbiguousImport = "K03007" => kotlinc["CLASSIFIER_REDECLARATION"], "Ambiguous import: '{0}' matches more than one declaration under this package and name. Rename one declaration, or remove the duplicate.";

    // Kotlin Redeclaration & conflicts — semantic-analysis structural checks
    KRedeclaration = "K05001" => kotlinc["REDECLARATION"], "Conflicting declarations: '{0}' is declared more than once in this scope. Rename or remove one declaration.";
    KClassifierRedeclaration = "K05002" => kotlinc["CLASSIFIER_REDECLARATION"], "Redeclaration: '{0}' is already declared as a classifier in this scope. Rename one declaration.";
    KConflictingOverloads = "K05003" => kotlinc["CONFLICTING_OVERLOADS"], "Conflicting overloads: '{0}' has the same parameter types as another declaration in this scope. Change a parameter type, or remove one.";

    // Kotlin control-flow / reachability — syntax-analysis structural checks
    KMultipleLabelsForbidden = "K19007" => kotlinc["MULTIPLE_LABELS_ARE_FORBIDDEN"], "Multiple labels on a single statement are forbidden. Keep at most one label.";
    KReturnInFunctionWithExpressionBody = "K20002" => kotlinc["RETURN_IN_FUNCTION_WITH_EXPRESSION_BODY", "RETURN_IN_FUNCTION_WITH_EXPRESSION_BODY_AND_IMPLICIT_TYPE"], "An explicit 'return' is not allowed in an expression-body function. Drop 'return', or convert to a block body.";
    KNotALoopLabel = "K19005" => kotlinc["NOT_A_LOOP_LABEL"], "This label does not name a loop. Label the loop you intend to break or continue, or remove the label.";
    /// A `return@label` targets an explicit label attached to a loop, a call or
    /// another expression that is never a function frame.
    KNotAFunctionLabel = "K19006" => kotlinc["NOT_A_FUNCTION_LABEL"], "This label does not name a function, so it cannot be a 'return' target. Use a plain 'return', or label a function literal instead.";

    // Kotlin Resolution — semantic-analysis structural subset
    KUnresolvedTypeRef = "K06001" => kotlinc["UNRESOLVED_REFERENCE"], "Unresolved reference '{0}' in type position. Import the type, add the dependency, or correct the name.";
    /// A `return@label` whose label names no enclosing labeled construct and no
    /// enclosing lambda's implicit label.
    KUnresolvedLabel = "K06002" => kotlinc["UNRESOLVED_LABEL"], "Unresolved label '@{0}'. No enclosing loop or function carries this label. Add a matching label, or use an in-scope one.";
    /// An enum entry name is used in type position (`Color.RED` as a type).
    KEnumEntryAsType = "K06003" => kotlinc["ENUM_ENTRY_AS_TYPE"], "Use of an enum entry name as a type is prohibited. Use the enum type '{0}' instead.";
    /// A use-site name, callee, or member reference resolves to no candidate
    /// during the inference walk.
    KUnresolvedReference = "K06004" => kotlinc["UNRESOLVED_REFERENCE", "HAS_NEXT_MISSING", "NEXT_MISSING", "DSL_SCOPE_VIOLATION", "NO_GET_METHOD", "NO_SET_METHOD"], "Unresolved reference '{0}'. No callable, member, or name with this identifier is visible here. Check the spelling, add an import, or define it.";
    /// A classifier (class/interface/enum) name is used in value position where a
    /// value is required.
    KResolutionToClassifier = "K06005" => kotlinc["RESOLUTION_TO_CLASSIFIER"], "Resolution to the classifier '{0}' is not appropriate here. Use a value, a constructor call '{0}(...)', or the companion object.";
    /// A nested class is accessed through an instance reference rather than the
    /// enclosing class name.
    KNestedClassViaInstance = "K06006" => kotlinc["NESTED_CLASS_ACCESSED_VIA_INSTANCE_REFERENCE"], "Nested class '{0}' accessed via an instance reference. Qualify it with the class name: '{1}'.";
    /// A non-callable value is invoked as a function (no `invoke` operator).
    KFunctionExpected = "K06007" => kotlinc["FUNCTION_EXPECTED"], "Expression '{0}' of type '{1}' cannot be invoked as a function — no 'invoke()' operator is found. Remove the call parentheses, or provide an 'invoke' operator.";
    /// A call has two or more equally-applicable candidates with no single
    /// most-specific one.
    KOverloadResolutionAmbiguity = "K06008" => kotlinc["OVERLOAD_RESOLUTION_AMBIGUITY", "ASSIGN_OPERATOR_AMBIGUITY"], "Overload resolution ambiguity between candidates for '{0}'. Add an explicit type or cast to select one overload.";
    /// A class without a companion object is used as a value (`A.member`).
    KNoCompanionObject = "K06009" => kotlinc["NO_COMPANION_OBJECT"], "Classifier '{0}' does not have a companion object, so it cannot be used as an expression. Add a 'companion object', or use an instance.";
    /// A bare package name appears in expression (value) position.
    KExpressionExpectedPackageFound = "K06010" => kotlinc["EXPRESSION_EXPECTED_PACKAGE_FOUND"], "Expression expected, but a package name was found. Append a member, e.g. '{0}.Date'.";
    /// A member name exists only on a receiver type incompatible with the one at
    /// the use site.
    KUnresolvedReferenceWrongReceiver = "K06011" => kotlinc["UNRESOLVED_REFERENCE_WRONG_RECEIVER"], "Candidate '{0}' is inapplicable because of a receiver type mismatch. Call it on a compatible receiver, or import the correct extension.";
    /// The left-hand side of a `::` callable reference is not a class or a value
    /// declaring the member (incl. a reference to an annotation constructor).
    KCallableReferenceLhsNotAClass = "K06012" => kotlinc["CALLABLE_REFERENCE_LHS_NOT_A_CLASS", "CALLABLE_REFERENCE_TO_ANNOTATION_CONSTRUCTOR"], "The left-hand side of '::' must be a class, or a value that declares the referenced member. Provide a class or a receiver that declares the member.";
    /// A classpath class file is indexed but fails to parse — corrupt, truncated,
    /// or compiled with an incompatible tool version.
    KDeserializationError = "K06013" => kotlinc["DESERIALIZATION_ERROR"], "Cannot read the class file for '{0}' — it is corrupt, truncated, or was compiled with an incompatible tool version. Check the dependency on the classpath.";
    /// A classpath class's declared supertype or interface names a transitive
    /// dependency type absent from the classpath.
    KMissingDependencyClass = "K06014" => kotlinc["MISSING_DEPENDENCY_CLASS", "MISSING_DEPENDENCY_SUPERCLASS"], "'{1}' depends on '{0}', which is missing from the classpath. Add the transitive dependency that declares '{0}'.";
    /// A delegate-operator convention (`getValue`/`setValue`/`provideDelegate`)
    /// resolves to two or more equally-applicable candidates over the delegate's
    /// receiver-type closure, with no single most-specific one.
    KConventionCallAmbiguity = "K06015" => kotlinc["DELEGATE_SPECIAL_FUNCTION_AMBIGUITY", "ITERATOR_AMBIGUITY", "HAS_NEXT_FUNCTION_AMBIGUITY", "NEXT_AMBIGUITY", "COMPONENT_FUNCTION_AMBIGUITY"], "Method '{0}()' is ambiguous for this expression. Disambiguate the receiver type, or remove the conflicting extension.";
    /// K2 context-sensitive resolution (an enum/sealed shorthand matched against
    /// a `when` subject's expected type) also resolves through ordinary scope to
    /// a distinct same-named binding.
    KContextSensitiveResolutionAmbiguity = "K06016" => kotlinc["CONTEXT_SENSITIVE_RESOLUTION_AMBIGUITY"], "Context-sensitive resolution is ambiguous. Qualify the name explicitly, e.g. '{0}.{1}'.";
    /// A call's required `context(...)` parameter matches more than one
    /// enclosing context parameter/receiver of a compatible type.
    KAmbiguousContextArgument = "K06017" => kotlinc["AMBIGUOUS_CONTEXT_ARGUMENT"], "Ambiguous context argument: more than one context receiver matches. Disambiguate the context parameters.";

    // Kotlin Type compatibility — inference by-product
    KTypeMismatch = "K08001" => kotlinc["INITIALIZER_TYPE_MISMATCH", "TYPE_MISMATCH"], "Initializer type mismatch: expected '{1}', actual '{0}'. Convert the value, or change the declared type.";

    // Kotlin Nullability — inference by-product
    KNullabilityMismatch = "K12001" => kotlinc["INITIALIZER_TYPE_MISMATCH", "TYPE_MISMATCH"], "Null cannot be a value of the non-null type '{1}'. Declare the type as nullable ('{1}?'), or handle null with '?:' or '!!'.";
    /// A `null` literal is assigned where a non-null type is required.
    KNullForNonNullType = "K12002" => kotlinc["NULL_FOR_NONNULL_TYPE"], "Null cannot be a value of the non-null type '{0}'. Make the type nullable ('{0}?'), or provide a non-null value.";
    /// A safe call `?.` is used on a receiver that can never be null (`super`).
    KUnexpectedSafeCall = "K12003" => kotlinc["UNEXPECTED_SAFE_CALL"], "The safe-call operator '?.' is not allowed here. Use a plain '.' call.";
    /// A member is called on a nullable receiver without `?.` or `!!`.
    KUnsafeCall = "K12004" => kotlinc["UNSAFE_CALL"], "Only safe (?.) or non-null asserted (!!) calls are allowed on a receiver of nullable type '{0}'. Use '?.', assert non-null with '!!', or guard with a null check.";
    /// An operator (`+`, `<`, `[]`, …) is applied to a nullable receiver.
    KUnsafeOperatorCall = "K12005" => kotlinc["UNSAFE_OPERATOR_CALL"], "Operator call on a receiver of nullable type '{0}'. Guard with a null check, or assert non-null with '!!'.";
    /// A nullable functional value is invoked implicitly (`g()`).
    KUnsafeImplicitInvokeCall = "K12006" => kotlinc["UNSAFE_IMPLICIT_INVOKE_CALL"], "Implicit 'invoke' on a value of nullable function type '{0}'. Use '?.invoke()', assert non-null with '!!', or guard with a null check.";
    /// A Java platform type (`T!`) is coerced to a non-null Kotlin type without
    /// a guard.
    KPlatformTypeCoercion = "K46001" => vlie_only, "Java platform type '{0}' is coerced to a non-null type here. Add an explicit type or a null check to make the nullability intent explicit.",
        level = Warning,
        suppress = [
            Vlie: "nullness",
            NullAway: "NullAway",
            CheckerFramework: "nullness",
            Detekt: "detekt:potential-bugs:HasPlatformType",
            AndroidLint: "UnknownNullness",
        ];
    /// An infix function call targets a nullable receiver.
    KUnsafeInfixCall = "K12008" => kotlinc["UNSAFE_INFIX_CALL"], "Infix call on a nullable receiver of type '{0}'. Use a safe call or a null check.";
    /// A `for`-loop iterates a nullable expression.
    KIteratorOnNullable = "K12009" => kotlinc["ITERATOR_ON_NULLABLE"], "Cannot iterate over a nullable value of type '{0}'. Use '?.let { for (x in it) ... }', or guard with a null check.";
    /// A destructuring declaration is applied to a nullable value.
    KComponentFunctionOnNullable = "K12010" => kotlinc["COMPONENT_FUNCTION_ON_NULLABLE"], "Cannot destructure a nullable value. Guard with a null check before destructuring.";
    /// A bound callable reference is taken on a nullable receiver.
    KUnsafeCallableReference = "K12011" => kotlinc["UNSAFE_CALLABLE_REFERENCE"], "Bound callable reference on a nullable receiver of type '{0}'. Assert non-null, or guard before '::'.";
    /// A Java nullability or mutability annotation in warning mode rejects an
    /// expression's type where the flexible Java type still fits.
    KTypeMismatchBasedOnJavaAnnotations = "K12013" => kotlinc["TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS"], "Java type mismatch: inferred type is '{0}', but '{1}' was expected.",
        level = Warning;
    /// A member or extension call targets a flexible Java receiver whose
    /// warning-mode Java nullability annotation marks it nullable.
    KReceiverNullabilityMismatchBasedOnJavaAnnotations = "K12014" => kotlinc["RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS"], "Only safe (?.) or non-null asserted (!!.) calls are allowed on a nullable receiver of type '{0}'.",
        level = Warning;
    /// A mutating member is called on a Java collection whose warning-mode
    /// mutability annotation marks it read-only.
    KReceiverMutabilityMismatchBasedOnJavaAnnotations = "K12015" => kotlinc["RECEIVER_MUTABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS"], "Java type mismatch: inferred receiver type is '{0}', but a member from '{1}' is called on it.",
        level = Warning;
    /// An explicit nullable type argument to a Java generic made flexible
    /// synthetically mismatches a non-null target or receiver.
    KNullabilityMismatchBasedOnExplicitTypeArgumentsForJava = "K12016" => kotlinc["NULLABILITY_MISMATCH_BASED_ON_EXPLICIT_TYPE_ARGUMENTS_FOR_JAVA"], "Java type mismatch because of nullable type argument '{0}', as not-null '{1}' was expected.",
        level = Warning;
    /// A lambda passed to a Java SAM constructor returns a value whose
    /// nullability does not match the SAM method's non-null return type when
    /// flexibility changes.
    KTypeMismatchWhenFlexibilityChanges = "K12017" => kotlinc["TYPE_MISMATCH_WHEN_FLEXIBILITY_CHANGES"], "Argument type mismatch: actual type is '{0}', but '{1}' was expected.",
        level = Warning;

    // Kotlin Smart casts — inference by-product
    /// A smart cast is required but the target member property is a mutable
    /// `var` that could change between the check and the use
    /// (`SMARTCAST_IMPOSSIBLE`, `MUTABLE_PROPERTY`).
    KMutablePropertySmartcastImpossible = "K17001" => kotlinc["SMARTCAST_IMPOSSIBLE", "SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"], "Smart cast to '{0}' is impossible because '{1}' is a mutable 'var' that could change. Copy it to a local 'val' first, then use that.";
    /// A smart cast is required but the target member property has a custom
    /// getter that may not return the checked value
    /// (`SMARTCAST_IMPOSSIBLE`, `PROPERTY_WITH_GETTER`).
    KCustomGetterSmartcastImpossible = "K17002" => kotlinc["SMARTCAST_IMPOSSIBLE", "SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"], "Smart cast to '{0}' is impossible because '{1}' is a property with a custom getter. Copy it to a local 'val' first, then use that.";
    /// A smart cast is required but the target member property is delegated,
    /// so its value is computed by the delegate, not read from a stable
    /// backing field (`SMARTCAST_IMPOSSIBLE`, `DELEGATED_PROPERTY`).
    KDelegatedPropertySmartcastImpossible = "K17003" => kotlinc["SMARTCAST_IMPOSSIBLE", "SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"], "Smart cast to '{0}' is impossible because '{1}' is a delegated property. Copy it to a local 'val' first, then use that.";
    /// A smart cast is required but the target member property is `open` or
    /// `abstract`, so a subclass could override it with an unstable
    /// implementation (`SMARTCAST_IMPOSSIBLE`).
    KOpenPropertySmartcastImpossible = "K17004" => kotlinc["SMARTCAST_IMPOSSIBLE", "SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"], "Smart cast to '{0}' is impossible because '{1}' is an open property that a subclass could override. Copy it to a local 'val' first, then use that.";
    /// A smart cast is required but the local `var` is captured and
    /// reassigned by a nested lambda or local function, so the compiler
    /// cannot prove the value is unchanged between the check and the use
    /// (`SMARTCAST_IMPOSSIBLE`, `CAPTURED_VARIABLE`).
    KCapturedVariableSmartcastImpossible = "K17005" => kotlinc["SMARTCAST_IMPOSSIBLE"], "Smart cast to '{0}' is impossible because '{1}' is a local 'var' captured and reassigned by a closure. Copy it to a local 'val' before the closure, then use that.";
    /// A smart cast is required for the implicit `invoke` receiver of a bare
    /// call (`g()`), but the callee is a captured, reassigned local `var`
    /// (`SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER`).
    KSmartcastImpossibleOnImplicitInvokeReceiver = "K17006" => kotlinc["SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"], "Smart cast to '{0}' is impossible for the implicit 'invoke' receiver '{1}' because it is a local 'var' captured and reassigned by a closure. Copy it to a local 'val' before the closure, then call that.";
    /// A smart cast is required but the target member property is declared in
    /// a separately-compiled module (a classpath ancestor), which could be
    /// recompiled independently with a different implementation — unstable
    /// regardless of `var`/`val`, getter, or delegate (`SMARTCAST_IMPOSSIBLE`,
    /// module-boundary `desc`).
    KCrossModulePropertySmartcastImpossible = "K17007" => kotlinc["SMARTCAST_IMPOSSIBLE", "SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER"], "Smart cast to '{0}' is impossible because '{1}' is a property declared in a separately-compiled module, which could change independently. Copy it to a local 'val' first, then use that.";

    // Kotlin Generics & type arguments — semantic-analysis
    KWrongNumberOfTypeArguments = "K09002" => kotlinc["WRONG_NUMBER_OF_TYPE_ARGUMENTS"], "{1} type argument(s) expected for '{0}'. Supply the correct number of type arguments.";
    KTypeArgumentsNotAllowed = "K09003" => kotlinc["TYPE_ARGUMENTS_NOT_ALLOWED"], "Type arguments are not allowed here. Remove the angle-bracket arguments.";

    // Kotlin Type inference — inference by-product
    KRecursionInImplicitTypes = "K10001" => kotlinc["TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM", "RECURSION_IN_IMPLICIT_TYPES"], "The implicit return type of '{0}' depends on itself. Declare an explicit return type.";
    KImplicitNothingType = "K10002" => kotlinc["IMPLICIT_NOTHING_RETURN_TYPE", "IMPLICIT_NOTHING_PROPERTY_TYPE"], "Implicit 'Nothing' type inferred. Declare an explicit type to make the intent clear.";
    /// A generic call's type parameter has no binding at all to infer from.
    KNoInformationForTypeParameter = "K10003" => kotlinc["CANNOT_INFER_PARAMETER_TYPE"], "Cannot infer a type for type parameter '{0}'. Specify it explicitly with a type argument.";
    /// An inference variable's accumulated bounds have no consistent instantiation.
    KIncompatibleInferenceBounds = "K10004" => kotlinc["INFERENCE_ERROR", "NEW_INFERENCE_ERROR"], "Cannot infer a consistent type: the inference variable has incompatible bounds. Provide explicit type arguments to resolve the constraints.";
    /// An inferred type argument does not conform to its declared bound(s).
    KInferredTypeViolatesBounds = "K10005" => kotlinc["INFERENCE_ERROR", "NEW_INFERENCE_ERROR"], "The inferred type does not conform to the declared bound(s). Supply an explicit type argument within the bound.";
    /// A lambda parameter reaches inference fixup with no inferred or declared type.
    KCannotInferParameterType = "K10006" => kotlinc["CANNOT_INFER_VALUE_PARAMETER_TYPE"], "Cannot infer a type for parameter '{0}'. Declare it explicitly.";
    /// A builder-inference call has more than one builder-shaped (postponed-receiver)
    /// lambda argument for the same unresolved type parameter — kotlinc allows at
    /// most one.
    KBuilderInferenceMultiLambdaRestriction = "K10007" => kotlinc["BUILDER_INFERENCE_MULTI_LAMBDA_RESTRICTION"], "Builder inference allows only one builder lambda argument per call. Add an explicit type argument, or restructure the call to use a single builder lambda.";
    /// A builder lambda's postponed (not-yet-solved) receiver value escapes the
    /// lambda — passed to an unrelated call, or returned from the lambda —
    /// instead of only ever being used as the receiver of a call back into its
    /// own member set.
    KBuilderInferenceStubReceiverEscapes = "K10008" => kotlinc["BUILDER_INFERENCE_STUB_RECEIVER"], "Builder inference could not complete here: the receiver's type is not yet known at this point. Add an explicit type argument, or restructure the call so this value does not leave the builder lambda.";
    /// A builder-inference type parameter solved to an anonymous or local
    /// class type, which has no expressible name to substitute back at the
    /// call site.
    KBuilderInferenceAnonymousType = "K10009" => kotlinc["AMBIGUOUS_ANONYMOUS_TYPE_INFERRED"], "Builder inference could not complete here: the inferred type is an anonymous object, which has no name to write down. Add an explicit type argument.";

    // Kotlin Call application — inference by-product
    KRecursionInInline = "K11001" => kotlinc["RECURSION_IN_INLINE"], "An 'inline' function cannot call itself recursively. Remove 'inline', or restructure the recursion.";
    KInvalidArgumentCount = "K11002" => kotlinc["TOO_MANY_ARGUMENTS", "NO_VALUE_FOR_PARAMETER"], "'{0}' expects {1}, but {2} supplied. Add or remove arguments to match '{0}'.";
    /// None of a call's candidates is applicable to the argument types.
    KInapplicableCandidate = "K11003" => kotlinc["INAPPLICABLE_CANDIDATE", "NONE_APPLICABLE"], "None of the candidates for '{0}' is applicable to the given arguments. Adjust the argument types, or call a matching overload.";
    /// A named argument's name has no matching parameter on the callee.
    KUnknownNamedArgument = "K11004" => kotlinc["NAMED_PARAMETER_NOT_FOUND"], "No parameter named '{0}' found on '{1}'. Use the correct parameter name, or a positional argument.";
    /// A named argument binds a parameter that is already bound.
    KArgumentPassedTwice = "K11005" => kotlinc["ARGUMENT_PASSED_TWICE"], "Argument for parameter '{0}' of '{1}' is already assigned. Remove the duplicate argument.";
    /// Named arguments are used against a callee with no accessible Kotlin
    /// parameter names (a Java declaration).
    KNamedArgumentsNotAllowed = "K11006" => kotlinc["NAMED_ARGUMENTS_NOT_ALLOWED"], "Named arguments are not allowed here: '{0}' has no accessible Kotlin parameter names. Use positional arguments instead.";
    /// A positional argument follows a named argument in the same call.
    KMixingNamedAndPositionalArguments = "K11007" => kotlinc["MIXING_NAMED_AND_POSITIONAL_ARGUMENTS"], "A positional argument cannot follow a named argument in the call to '{0}'. Move it before the named arguments, or name it.";
    /// A `*`-spread targets a non-vararg parameter slot.
    KNonVarargSpread = "K11008" => kotlinc["NON_VARARG_SPREAD"], "The spread operator '*' can only be applied in a vararg position. Remove '*', or call a vararg function.";
    /// A `*`-spread's operand has a nullable array type.
    KSpreadOfNullableArray = "K11009" => kotlinc["SPREAD_OF_NULLABLE"], "Spread of a nullable array is not allowed here. Assert non-null with '!!', or provide a non-null array.";
    /// A `tailrec` self-call sits inside a `try` block, so it cannot be a tail call
    /// (flow analysis).
    KTailRecursionInTry = "K11010" => kotlinc["TAIL_RECURSION_IN_TRY_IS_NOT_SUPPORTED"], "Tail recursion is not supported inside a 'try' block. Move the recursive call out of 'try', or drop 'tailrec'.", level = Warning;
    /// A trailing lambda outside parentheses targets a `vararg` parameter.
    KVarargOutsideParentheses = "K11011" => kotlinc["VARARG_OUTSIDE_PARENTHESES"], "Vararg parameter '{0}' of '{1}' cannot receive a trailing lambda outside parentheses. Move the lambda inside '(...)'.";

    // Kotlin Visibility & access — semantic-analysis
    KExposedVisibility = "K04001" => kotlinc["EXPOSED_FUNCTION_RETURN_TYPE", "EXPOSED_PROPERTY_TYPE", "EXPOSED_PROPERTY_TYPE_IN_CONSTRUCTOR_ERROR", "EXPOSED_PARAMETER_TYPE", "EXPOSED_RECEIVER_TYPE", "EXPOSED_SUPER_CLASS", "EXPOSED_SUPER_INTERFACE", "EXPOSED_TYPEALIAS_EXPANDED_TYPE", "EXPOSED_TYPE_PARAMETER_BOUND"], "'{0}' exposes the {1} type '{2}', which is less visible than '{0}' itself. Widen '{2}', or reduce the visibility of '{0}'.";
    KInvisibleReference = "K04002" => kotlinc["INVISIBLE_REFERENCE"], "Cannot access '{0}': it is {1} in '{2}'. Widen its visibility, or move the access into scope.";
    KInvisibleSetter = "K04003" => kotlinc["INVISIBLE_SETTER"], "Cannot assign to '{0}': its setter is {1} in '{2}'. Widen the setter visibility, or assign where the setter is visible.";
    /// A bare or imported type reference resolves but its own access modifier
    /// (not a member's) forbids use from the call site — the Kotlin twin of
    /// Java's `InaccessibleType`.
    KInaccessibleType = "K04004" => kotlinc["INVISIBLE_REFERENCE"], "'{0}' has {1} access and cannot be used here. Widen its visibility, or reference it from within its declaring file.";

    // Kotlin Context & receivers — semantic-analysis
    KNoThis = "K07001" => kotlinc["NO_THIS"], "'this' is not defined in this context. Use 'this' inside a class, an object, or a function with a receiver.";
    KSuperNotAvailable = "K07002" => kotlinc["SUPER_NOT_AVAILABLE"], "No supertypes are accessible in this context. 'super' is only valid inside a class member that has a supertype.";
    KAmbiguousSuper = "K07003" => kotlinc["AMBIGUOUS_SUPER"], "Multiple supertypes define '{0}'. Specify the intended supertype in angle brackets, e.g. 'super<Type>.{0}()'.";
    KInaccessibleOuterClassReceiver = "K07004" => kotlinc["INACCESSIBLE_OUTER_CLASS_RECEIVER"], "The outer class '{0}' of a non-inner class cannot be used as a receiver. Mark '{1}' as 'inner', or pass the outer instance explicitly.";
    /// A `super.member()` call reaches a member declared `abstract` — there is
    /// no implementation to dispatch to. The Kotlin twin of
    /// `AbstractMemberAccessedDirectly` (`J07005`); both are emitted by the
    /// same shared, language-gated type-inference call walk.
    KAbstractMemberAccessedDirectly = "K07005" => kotlinc["ABSTRACT_SUPER_CALL"], "Abstract function '{0}' cannot be called directly through 'super' — there is no implementation to call. Call a concrete implementation instead.";

    // Kotlin Overriding & inheritance — semantic-analysis structural subset
    KCyclicInheritance = "K13001" => kotlinc["CYCLIC_INHERITANCE_HIERARCHY"], "Cyclic inheritance: '{0}' is a supertype of itself. Break the cycle by removing one of the supertype relationships.";
    /// An interface's supertype entry carries a constructor call, which an
    /// interface cannot make (`SUPERTYPE_INITIALIZED_IN_INTERFACE`).
    KSupertypeInitializedInInterface = "K13002" => kotlinc["SUPERTYPE_INITIALIZED_IN_INTERFACE"], "'{0}' is initialized with a constructor call in an interface's supertype list, but an interface has no constructor to call. Remove the '()'.";
    /// A nullable type is named as a supertype (`NULLABLE_SUPERTYPE`).
    KNullableSupertype = "K13013" => kotlinc["NULLABLE_SUPERTYPE"], "'{0}' is a nullable type, so it cannot be a supertype. Remove the '?'.";
    /// An object is named as a supertype (`SINGLETON_IN_SUPERTYPE`).
    KSingletonInSupertype = "K13014" => kotlinc["SINGLETON_IN_SUPERTYPE"], "'{0}' is an object, so it cannot be a supertype. Extend or implement a class or interface instead.";
    /// An enum class or annotation class is named as a supertype
    /// (`SUPERTYPE_NOT_A_CLASS_OR_INTERFACE`).
    KSupertypeNotAClassOrInterface = "K13015" => kotlinc["SUPERTYPE_NOT_A_CLASS_OR_INTERFACE"], "'{0}' is an enum class or an annotation class, so it cannot be a supertype. Extend or implement a class or interface instead.";
    /// A `final` class is named as a superclass (`FINAL_SUPERTYPE`).
    KFinalSupertype = "K13016" => kotlinc["FINAL_SUPERTYPE"], "'{0}' is final, so it cannot be a supertype. Mark it 'open', or extend another class.";
    /// A supertype list names a second class (`MANY_CLASSES_IN_SUPERTYPE_LIST`).
    KManyClassesInSupertypeList = "K13017" => kotlinc["MANY_CLASSES_IN_SUPERTYPE_LIST"], "'{0}' is a second class in the supertype list, which allows only one class. Keep one class and make the others interfaces.";
    /// A supertype is listed twice (`SUPERTYPE_APPEARS_TWICE`).
    KSupertypeAppearsTwice = "K13018" => kotlinc["SUPERTYPE_APPEARS_TWICE"], "'{0}' is listed more than once as a supertype. Remove the duplicate.";
    /// A member marked `override` matches no member in any supertype.
    KNothingToOverride = "K13003" => kotlinc["NOTHING_TO_OVERRIDE", "CANNOT_OVERRIDE_INVISIBLE_MEMBER"], "'{0}' overrides nothing: no supertype declares a visible member with this signature. Remove 'override', or match the name and parameter types of a super member.";
    /// A member marked `override` targets a supertype member that is `final`.
    KOverridingFinalMember = "K13004" => kotlinc["OVERRIDING_FINAL_MEMBER"], "'{0}' in '{1}' is final and cannot be overridden. Mark the super member 'open', or remove 'override'.";
    /// A non-abstract class leaves an inherited abstract member unimplemented.
    KAbstractMemberNotImplemented = "K13005" => kotlinc["ABSTRACT_MEMBER_NOT_IMPLEMENTED", "ABSTRACT_CLASS_MEMBER_NOT_IMPLEMENTED", "ABSTRACT_MEMBER_NOT_IMPLEMENTED_BY_ENUM_ENTRY", "INVISIBLE_ABSTRACT_MEMBER_FROM_SUPER_ERROR"], "Class '{0}' is not abstract and does not implement abstract member '{1}'. Implement it, or mark '{0}' abstract.";
    /// A class inherits conflicting concrete members from unrelated supertypes.
    KInheritedMemberConflict = "K13006" => kotlinc["CONFLICTING_INHERITED_MEMBERS", "MANY_IMPL_MEMBER_NOT_IMPLEMENTED", "MANY_INTERFACES_MEMBER_NOT_IMPLEMENTED", "VIRTUAL_MEMBER_HIDDEN"], "Class '{0}' inherits conflicting members named '{1}' from unrelated supertypes. Override '{1}' to disambiguate.";
    /// An override's return type is not a subtype of the overridden member's.
    KOverrideReturnTypeMismatch = "K13007" => kotlinc["RETURN_TYPE_MISMATCH_ON_OVERRIDE"], "Return type of '{0}' is not a subtype of the overridden member's return type. Make it conform to the overridden member.";
    /// An override property's type is not a subtype of the overridden property's.
    KOverridePropertyTypeMismatch = "K13008" => kotlinc["PROPERTY_TYPE_MISMATCH_ON_OVERRIDE", "VAR_TYPE_MISMATCH_ON_OVERRIDE"], "Type of override property '{0}' does not conform to the overridden property's type. Keep the exact type of a 'var', or narrow a 'val' to a subtype.";
    /// An `override val` property overrides a `var` property.
    KVarOverriddenByVal = "K13009" => kotlinc["VAR_OVERRIDDEN_BY_VAL"], "'val' property '{0}' cannot override a 'var' property. Declare '{0}' as 'var', or change the supertype member to 'val'.";
    /// An override's `suspend` modifier disagrees with the overridden member.
    KSuspendOverrideMismatch = "K13010" => kotlinc["NON_SUSPEND_OVERRIDDEN_BY_SUSPEND", "SUSPEND_OVERRIDDEN_BY_NON_SUSPEND"], "'suspend' modifier of override '{0}' does not match the overridden member. Match the overridden member's 'suspend' modifier.";
    /// An `override` function restates a default value on a parameter.
    KDefaultValueInOverride = "K13011" => kotlinc["DEFAULT_VALUE_NOT_ALLOWED_IN_OVERRIDE"], "An overriding function cannot specify default values for its parameters. Remove the default; the overridden declaration's defaults are inherited.";
    /// A `super.member(...)` call omits arguments that only have a value through
    /// a default parameter (`SUPER_CALL_WITH_DEFAULT_PARAMETERS`).
    KSuperCallWithDefaultParameters = "K13012" => kotlinc["SUPER_CALL_WITH_DEFAULT_PARAMETERS"], "The 'super' call to '{0}' relies on default parameter values, which are not available through 'super'. Supply every argument explicitly.";
    /// A secondary constructor of a class with a primary constructor does not
    /// delegate to it with `this(...)` (`PRIMARY_CONSTRUCTOR_DELEGATION_CALL_EXPECTED`).
    KPrimaryConstructorDelegationCallExpected = "K13019" => kotlinc["PRIMARY_CONSTRUCTOR_DELEGATION_CALL_EXPECTED"], "A secondary constructor of '{0}' must delegate to the primary constructor with 'this(...)'. Add the call.";

    // Kotlin Delegation — semantic-analysis structural subset
    /// A `by` interface delegation whose target resolves to a class rather than
    /// an interface (`DELEGATION_NOT_TO_INTERFACE`).
    KDelegationNotToInterface = "K16001" => kotlinc["DELEGATION_NOT_TO_INTERFACE"], "Only an interface can be delegated to with 'by'. '{0}' is a class — delegate to an interface it implements, or drop the 'by' clause.";
    /// A `by` delegation appears in an interface, which cannot delegate
    /// (`DELEGATION_IN_INTERFACE`).
    KDelegationInInterface = "K16002" => kotlinc["DELEGATION_IN_INTERFACE"], "An interface cannot use 'by' delegation. Remove the 'by' clause delegating to '{0}'.";
    /// A delegated property is declared in an interface
    /// (`DELEGATED_PROPERTY_IN_INTERFACE`).
    KDelegatedPropertyInInterface = "K16003" => kotlinc["DELEGATED_PROPERTY_IN_INTERFACE"], "Property '{0}' is declared in an interface, which cannot hold a delegated property. Remove the 'by' clause, or declare the property in a class.";
    /// An `abstract` property has a delegate (`ABSTRACT_DELEGATED_PROPERTY`).
    KAbstractDelegatedProperty = "K16008" => kotlinc["ABSTRACT_DELEGATED_PROPERTY"], "Property '{0}' is abstract, so it cannot be delegated. Remove 'abstract' or the 'by' clause.";
    /// An `expect` property has a delegate (`EXPECTED_DELEGATED_PROPERTY`).
    KExpectedDelegatedProperty = "K16009" => kotlinc["EXPECTED_DELEGATED_PROPERTY"], "Property '{0}' is expected, so it cannot be delegated. Remove 'expect' or the 'by' clause.";
    /// A delegated property declares an accessor with a body
    /// (`ACCESSOR_FOR_DELEGATED_PROPERTY`).
    KAccessorForDelegatedProperty = "K16010" => kotlinc["ACCESSOR_FOR_DELEGATED_PROPERTY"], "Delegated property '{0}' cannot declare an accessor with a body, because the delegate supplies it. Remove the accessor body.";
    /// A `const` property has a delegate (`CONST_VAL_WITH_DELEGATE`).
    KConstDelegatedProperty = "K16011" => kotlinc["CONST_VAL_WITH_DELEGATE"], "Property '{0}' is 'const', so it cannot be delegated. Remove 'const' or the 'by' clause.";
    /// A delegated property is marked `@Volatile` (`VOLATILE_ON_DELEGATE`).
    KVolatileDelegatedProperty = "K16012" => kotlinc["VOLATILE_ON_DELEGATE"], "Delegated property '{0}' cannot be marked '@Volatile', because it has no backing field. Remove '@Volatile'.";
    /// A delegated property is unnamed (`UNNAMED_DELEGATED_PROPERTY`).
    KUnnamedDelegatedProperty = "K16013" => kotlinc["UNNAMED_DELEGATED_PROPERTY"], "A delegated property cannot be named '_'. Give it a name.";
    /// A property annotation carries the `@delegate:` use-site target but the
    /// property has no delegate to attach it to
    /// (`INAPPLICABLE_TARGET_PROPERTY_HAS_NO_DELEGATE`).
    KDelegateAnnotationTargetHasNoDelegate = "K16004" => kotlinc["INAPPLICABLE_TARGET_PROPERTY_HAS_NO_DELEGATE"], "'@delegate:' annotations can only be applied to a delegated property. Property '{0}' has no 'by' clause.";
    /// A class delegation specifier (`by`) appears in an `expect class`
    /// (`IMPLEMENTATION_BY_DELEGATION_IN_EXPECT_CLASS`).
    KDelegationInExpectClass = "K16005" => kotlinc["IMPLEMENTATION_BY_DELEGATION_IN_EXPECT_CLASS"], "An 'expect class' cannot implement a supertype by delegation. Remove the 'by' clause delegating to '{0}'.";
    /// The delegate of a local or top-level property lacks a `getValue` or `setValue`
    /// convention function (`DELEGATE_SPECIAL_FUNCTION_MISSING`). Model
    /// by-product of inference, scoped to function-body delegated properties;
    /// [`Self::KDelegatedPropertyMemberOperatorMissing`] is the class-level
    /// counterpart.
    KDelegateOperatorMissing = "K16006" => kotlinc["DELEGATE_SPECIAL_FUNCTION_MISSING"], "The delegate of this property has no '{0}' function. Declare 'operator fun {0}' on the delegate, or import one.";
    /// The delegate of a local or top-level property has a `getValue` or `setValue`
    /// that no call fits (`DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE`).
    KDelegateOperatorNoneApplicable = "K16014" => kotlinc["DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE"], "No '{0}' function of the delegate of this property applies to the property access. Change its parameters to accept the receiver and the property.";
    /// The `getValue` of a local or top-level delegated property returns a type that isn't a subtype
    /// of the property's (`DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH`).
    KDelegateOperatorReturnTypeMismatch = "K16015" => kotlinc["DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH"], "The 'getValue' function of the delegate of this property returns '{0}', but the property's type is '{1}'. Change one of the two types.";
    /// A class-level delegated property's delegate lacks a `getValue` or
    /// `setValue` convention function (`DELEGATE_SPECIAL_FUNCTION_MISSING`):
    /// the member-property generalization of
    /// [`Self::KDelegateOperatorMissing`]. Model by-product of inference over
    /// the delegate expression scoped from the class's constructor-init body.
    KDelegatedPropertyMemberOperatorMissing = "K16007" => kotlinc["DELEGATE_SPECIAL_FUNCTION_MISSING"], "The delegate of this class-level property has no '{0}' function. Declare 'operator fun {0}' on the delegate, or import one.";
    /// A class-level delegated property's delegate has a `getValue` or
    /// `setValue` that no call fits (`DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE`).
    KDelegatedPropertyMemberOperatorNoneApplicable = "K16016" => kotlinc["DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE"], "No '{0}' function of the delegate of this class-level property applies to the property access. Change its parameters to accept the receiver and the property.";
    /// A class-level delegated property's `getValue` returns a type that isn't a subtype
    /// of the property's (`DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH`).
    KDelegatedPropertyMemberOperatorReturnTypeMismatch = "K16017" => kotlinc["DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH"], "The 'getValue' function of the delegate of this class-level property returns '{0}', but the property's type is '{1}'. Change one of the two types.";

    // Kotlin Operators & conventions — semantic-analysis subset
    /// A compound-assignment convention operator (`plusAssign`, …) declares a
    /// return type other than `Unit`.
    KAssignmentOperatorReturnsUnit = "K18001" => kotlinc["ASSIGNMENT_OPERATOR_SHOULD_RETURN_UNIT"], "Assignment operator '{0}' must return 'Unit', not '{1}'. Change the declared return type to 'Unit'.";
    /// An `operator` function of a fixed-arity convention declares the wrong
    /// number of value parameters.
    KInapplicableOperatorModifier = "K18002" => kotlinc["INAPPLICABLE_OPERATOR_MODIFIER"], "'operator' function '{0}' must declare {1} value parameter(s), but has {2}. Match the operator's arity, or remove 'operator'.";
    /// An `operator fun compareTo` declares a return type other than `Int`.
    KCompareToOperatorReturnsInt = "K18003" => kotlinc["COMPARE_TO_TYPE_MISMATCH"], "Operator 'compareTo' must return 'Int', not '{0}'. Change the declared return type to 'Int'.";
    /// An `infix` function is not a member or extension taking one value parameter.
    KInapplicableInfixModifier = "K18004" => kotlinc["INAPPLICABLE_INFIX_MODIFIER"], "'infix' function '{0}' must be a member or extension function that takes a single value parameter.";
    /// An operator's call fits only a function without the `operator` modifier.
    KOperatorModifierRequired = "K18005" => kotlinc["OPERATOR_MODIFIER_REQUIRED"], "'{0}' is called as an operator but isn't declared 'operator'. Add the modifier, or call it by name.";

    // ════════════════════════════════════════════════════════════
    // Java syntax analysis
    // ════════════════════════════════════════════════════════════
    JMixedSwitchStyles = "J01065" => javac["switch.mixing.case.types"], "A switch block cannot mix ':' (traditional) and '->' (rule) styles. Use one style consistently.";
    JMixedLambdaParameterTypes = "J01066" => javac["invalid.lambda.parameter.declaration"], "A lambda parameter list cannot mix typed and untyped parameters. Either provide types for all parameters or omit types for all.", stage = Parser;
    JDuplicateModifier = "J02008" => javac["repeated.modifier"], "This modifier appears more than once. Remove the redundant occurrence.", stage = Parser;
    JConflictingModifiers = "J02009" => javac["illegal.combination.of.modifiers"], "These modifiers conflict (e.g. 'public' with 'private'). Keep only one of them.";
    JModifierNotAllowed = "J02010" => javac["mod.not.allowed.here"], "This modifier is not allowed on this kind of declaration. Remove it, or change the declaration.";
    JModifierOnLocalVariable = "J02011" => javac["class.method.or.field.expected", "illegal.start.of.expr"], "Local variables take only 'final' and annotations — visibility modifiers like 'public' are not allowed here. Remove the modifier.", stage = Syntax;
    JVarWithoutInitializer = "J02002" => javac["cant.infer.local.var.type"], "'var' needs an initializer to infer the type from. Add '= <expression>', or replace 'var' with an explicit type.";
    JVarWithArrayNotation = "J02003" => javac["restricted.type.not.allowed.array"], "'var' cannot be combined with array brackets. Use an explicit array type such as 'int[]', or let 'var' infer the type from the right-hand side.", stage = Syntax;
    JVarargNotLastParameter = "J02004" => javac["varargs.must.be.last"], "A varargs ('...') parameter must come last. Move the parameter before the varargs parameter, or make the varargs parameter the final one.", stage = Parser;
    JMultipleVarargParameters = "J02005" => javac["varargs.must.be.last"], "A method or constructor can have at most one varargs parameter. Remove the extra '...', changing that parameter to an array type if needed.", stage = Parser;
    JAbstractMethodWithBody = "J02006" => javac["abstract.meth.cant.have.body"], "An abstract method cannot have a body. Remove the body, or drop 'abstract' and keep the implementation.";
    JNativeMethodWithBody = "J02007" => javac["native.meth.cant.have.body"], "A native method cannot have a body — its implementation comes from JNI. Remove the body, or drop 'native'.";
    /// A method's body presence disagrees with its modifiers or kind.
    JIllegalMethodBody = "J02016" => javac["missing.meth.body.or.decl.abstract", "intf.meth.cant.have.body"],"This method's body is missing or its presence contradicts its modifiers. Abstract and interface methods must not have a body; non-abstract methods must have one.", stage = Attribution;
    JRedundantStrictfp = "J02017" => javac["strictfp"], "'strictfp' has no effect: from Java 17 on, every floating-point expression is evaluated strictly. Remove it.", level = Warning, lint = "strictfp";
    JBreakOutsideSwitchOrLoop = "J19001" => javac["break.outside.switch.loop"], "'break' outside switch or loop";
    JBreakOutsideSwitchExpr = "J19002" => javac["break.outside.switch.expression"], "'break' outside switch expression";
    JContinueOutsideLoop = "J19003" => javac["cont.outside.loop"], "'continue' outside loop";
    JContinueOutsideSwitchExpr = "J19004" => javac["continue.outside.switch.expression"], "'continue' outside switch expression";
    JYieldOutsideSwitchExpr = "J19005" => javac["no.switch.expression", "no.switch.expression.qualify"], "'yield' outside switch expression";
    /// A `return` inside a switch expression, which it may not leave.
    JReturnOutsideSwitchExpr = "J19008" => javac["return.outside.switch.expression"], "'return' cannot leave a switch expression. Give the arm's value with 'yield', or move the 'return' out of the switch.";
    /// A labeled `continue` whose label names a statement that is no loop.
    JNotLoopLabel = "J19009" => javac["not.loop.label"], "'{0}' labels no loop, so 'continue {0}' has nothing to continue. Label the loop instead, or use 'break'.";
    CaseFallThrough = "J19007" => javac["possible.fall-through.into.case"], "Control can fall through from the previous group into this label. End that group with 'break', or say the fall-through is intended.", level = Warning, lint = "fallthrough", default = off;
    FinallyCannotComplete = "J20008" => javac["finally.cannot.complete"], "This 'finally' block cannot complete normally, so it discards the exception or value of its 'try'. Let it complete.", level = Warning, lint = "finally", default = off;
    JReturnOutsideMethod = "J19006" => javac["ret.outside.meth"], "'return' outside method";
    JTryWithoutCatchFinally = "J01068" => javac["try.without.catch.finally.or.resource.decls"], "A 'try' block must have at least one 'catch' clause, a 'finally' clause, or a resource declaration. Add one.", stage = Parser;
    JCatchWithoutTry = "J01069" => javac["catch.without.try"], "A 'catch' block must follow a 'try' block. Add a matching 'try' or remove the 'catch'.", stage = Syntax;
    JFinallyWithoutTry = "J01070" => javac["finally.without.try"], "A 'finally' block must follow a 'try' block. Add a matching 'try' or remove the 'finally'.", stage = Syntax;
    JElseWithoutIf = "J01071" => javac["else.without.if"], "An 'else' clause must follow an 'if' statement. Add a matching 'if' or remove the 'else'.", stage = Syntax;
    JVoidNotAllowedHere = "J01072" => javac["void.not.allowed.here", "expected", "expected3", "prob.found.req"], "The type 'void' cannot be used in this position. Use a concrete type instead.";
    JNotAStatement = "J01073" => javac["not.stmt"], "This expression cannot be used as a statement. Only assignments, calls, increments, decrements, object creations, and lambda calls are valid statements.", stage = Syntax;
    JStatementNotExpected = "J01075" => javac["class.not.allowed"], "A type declaration is not allowed as the body of a control-flow statement. Wrap it in a block '{ ... }', or move it out.", stage = Parser;
    JOrphanedCaseOrDefault = "J01076" => javac["orphaned"], "A 'case' or 'default' label appears outside a 'switch' block. Move it inside a 'switch' or remove it.", stage = Syntax;
    /// A local variable declaration as the body of a control-flow statement.
    JVariableNotAllowed = "J01077" => javac["variable.not.allowed"], "A variable declaration is not allowed as the body of a control-flow statement. Wrap it in a block '{ ... }'.", stage = Parser;
    /// An array creation with both a dimension expression and an initializer.
    JArrayCreationDimensionAndInitializer = "J01078" => javac["illegal.array.creation.both.dimension.and.initialization"], "An array creation takes either dimension sizes or an initializer, not both. Remove the size, or the initializer.", stage = Syntax;
    /// `new T[]` with neither a dimension expression nor an initializer.
    JArrayDimensionMissing = "J01079" => javac["array.dimension.missing"], "An array creation needs a size for its first dimension or an initializer. Add one.", stage = Syntax;
    /// A diamond on an array creation, `new List<>[3]`.
    JArrayCreationWithDiamond = "J01080" => javac["cannot.create.array.with.diamond"], "An array creation cannot use a diamond '<>'. Remove it, or write the element type out.", stage = Syntax;
    /// `default` inside a list of case labels.
    JDefaultLabelNotAllowed = "J01081" => javac["default.label.not.allowed"], "'default' cannot appear in a list of case labels. Give it its own label, or write 'case null, default'.", stage = Syntax;
    /// A guard on a case label that holds no pattern.
    JGuardNotAllowed = "J01082" => javac["guard.not.allowed"], "A guard 'when ...' is allowed only after a pattern label. Remove the guard, or use a pattern.", stage = Syntax;
    /// A semicolon among the import declarations, before an import.
    JExtraneousSemicolon = "J01083" => javac["extraneous.semicolon"], "A semicolon cannot come before an import declaration. Remove it.";
    JExtraneousSemicolonBeforeImport = "J01098" => javac["extraneous.semicolon"], "A semicolon before an import declaration is an error from Java 21 on. Remove it.", level = Warning, lint = "always", stage = Parser;
    /// `this` written where a name belongs; it names only a receiver
    /// parameter (JLS 8.4).
    JThisAsIdentifier = "J01099" => javac["this.as.identifier"], "'this' is a keyword and names only a receiver parameter. Choose another name.", stage = Parser;
    /// An enum constant after the members of an enum began, past the `;`
    /// that ends its constants (JLS 8.9).
    JEnumConstantNotExpected = "J01100" => javac["enum.constant.not.expected"], "An enum's constants come before its members. Move this constant before the ';' that ends the constants.", stage = Parser;
    /// Two dots, which are neither a separator nor an ellipsis (JLS 3.11).
    JIllegalDot = "J01102" => javac["illegal.dot"], "Two dots are not a Java token. Write one '.' to select a member, or '...' for a variable arity parameter.", stage = Lexer;
    /// An element of an annotation that should be a `name = value` pair and
    /// isn't (JLS 9.7.1).
    JAnnotationValueMustBeNameValue = "J01101" => javac["annotation.value.must.be.name.value"], "Each element of an annotation with several elements is 'name = value', with a simple name. Name this element.", stage = Attribution;
    /// A method declared with no result type, which reads as a constructor
    /// of another class (JLS 8.4).
    JInvalidMethodDeclaration = "J01103" => javac["invalid.meth.decl.ret.type.req"], "This method has no result type, and only a constructor, named for its class, may omit it. Add a result type, such as 'void'.", stage = Parser;
    /// An unqualified call of a method named `yield`, which from Java 14 on
    /// reads as no call (JLS 3.9).
    JInvalidYield = "J01104" => javac["invalid.yield"], "A method named 'yield' can't be called by its simple name from Java 14 on. Qualify the call, as in 'this.yield(...)'.", stage = Parser;
    /// A case label naming a type where a constant or a pattern belongs,
    /// as `case String:` (JLS 14.11.1).
    JPatternExpected = "J01105" => javac["pattern.expected"], "This case label names a type, which is no constant. Write a type pattern, such as 'case String s', or a constant.", stage = Attribution;
    /// A type name in parentheses, as `(Integer).toString(1)` writes it,
    /// where only an expression may stand in parentheses (JLS 15.8.5).
    JIllegalParenthesizedExpression = "J01107" => javac["illegal.parenthesized.expression"], "A type name can't stand in parentheses. Remove the parentheses.", stage = Attribution;
    /// Array brackets after the `_` of an unnamed variable (JLS 6.1).
    JUnderscoreWithBrackets = "J01106" => javac["use.of.underscore.not.allowed.with.brackets"], "An unnamed variable '_' can't have brackets after it. Write them after its type, as 'int[] _'.", stage = Parser;
    /// A variable arity parameter also written with brackets after its name.
    JVarargsAndOldArraySyntax = "J01084" => javac["varargs.and.old.array.syntax"], "A variable arity parameter cannot also have brackets after its name. Move the brackets to the type, before '...'.", stage = Parser;
    /// A record component with brackets after its name.
    JRecordComponentOldArraySyntax = "J01085" => javac["record.component.and.old.array.syntax"], "A record component cannot have brackets after its name. Write them after the type.", stage = Parser;
    /// A receiver parameter written as variable arity or with brackets.
    JReceiverArrayOrVarargs = "J01086" => javac["array.and.receiver", "varargs.and.receiver"], "A receiver parameter is the enclosing type itself, never an array or variable arity. Remove the brackets or '...'.", stage = Parser;
    /// `var`, `yield`, `record`, `sealed` or `permits` used as a type name where the language restricts it.
    JRestrictedTypeNotAllowed = "J01087" => javac["restricted.type.not.allowed", "restricted.type.not.allowed.here", "restricted.type.not.allowed.array"], "'{0}' is a restricted identifier and cannot be used as a type here. Choose another name, or write the type out.", stage = Syntax;
    /// An annotation on the type of a class literal.
    JAnnotationOnClassLiteral = "J01088" => javac["no.annotations.on.dot.class"], "A class literal's type cannot be annotated. Remove the annotation.", stage = Parser;
    /// A primitive type or `void` used as an expression without `.class`.
    JDotClassExpected = "J01089" => javac["dot.class.expected"], "A type here needs '.class' to form a class literal. Add '.class', or use a value.", stage = Syntax;
    /// `new T` with neither arguments nor dimensions.
    JCreationArgumentsExpected = "J01090" => javac["expected2", "expected"], "An instance creation needs an argument list '(...)', or an array creation '[...]'. Add one.", stage = Syntax;
    /// A dimension expression after an empty pair of brackets, `new int[][2]`.
    JDimensionAfterEmptyBrackets = "J01091" => javac["expected"], "A dimension size cannot follow an empty pair of brackets. Give the sizes from the first dimension on.", stage = Syntax;
    /// Explicit type arguments on a method call with no qualifier, `<T>m()`.
    JTypeArgumentsWithoutQualifier = "J01092" => javac["illegal.start.of.expr"], "Explicit type arguments need a qualifier: write 'this.<T>m()' or 'Type.<T>m()'.", stage = Syntax;
    /// A receiver parameter whose type is not the class its method is in.
    JIncorrectReceiverType = "J01097" => javac["incorrect.receiver.type"], "A receiver parameter's type must be the class that declares the method, '{0}'. Change its type to '{0}'.";
    /// A package declaration in a compact source file.
    JCompactSourceFileWithPackage = "J01095" => javac["implicit.class.should.not.have.package.declaration"], "A compact source file belongs to the unnamed package and cannot declare a package. Remove the package declaration, or declare a class.", stage = Parser;
    /// An unnamed local variable `_` declared without an initializer.
    JUnnamedVariableWithoutInitializer = "J01094" => javac["expected"], "An unnamed local variable '_' needs an initializer. Add '= value', or name the variable.", stage = Syntax;
    /// `non-sealed` written with white space around the hyphen.
    JNonSealedSpelling = "J01093" => javac["class.method.or.field.expected", "expected"], "'non-sealed' is one keyword and cannot contain spaces. Write 'non-sealed'.", stage = Syntax;
    /// An instance or static initializer in an interface.
    JInitializerInInterface = "J14019" => javac["initializer.not.allowed"], "An interface cannot have an initializer block. Move the code into a method, or into a class.", stage = Parser;
    /// A modifier on a record component.
    JRecordComponentModifier = "J14020" => javac["record.cant.declare.field.modifiers"], "A record component cannot have modifiers. Remove the modifier.", stage = Parser;
    /// A class that names `java.lang.Record` or `java.lang.Enum` as its
    /// superclass, which only a record or an enum extends, implicitly.
    JInvalidSupertype = "J14021" => javac["invalid.supertype.record", "enum.no.subclassing"], "'{1}' is extended only implicitly, by {0} declarations. Declare one instead, or extend another class.";
    /// An enum declares `finalize()`, which `Enum` makes final (JLS 8.9.2).
    EnumDeclaresFinalize = "J14022" => javac["enum.no.finalize"], "An enum cannot declare 'finalize()': 'Enum.finalize' is final. Remove the method.";
    /// `non-sealed` on a class or interface with no sealed direct supertype
    /// (JLS 8.1.1.2).
    NonSealedWithoutSealedSupertype = "J14023" => javac["non.sealed.with.no.sealed.supertype"], "'{0}' is 'non-sealed' but has no sealed direct supertype. Remove 'non-sealed', or seal the supertype.";
    /// A local or anonymous class names a sealed class or interface as a
    /// direct supertype (JLS 8.1.1.2).
    LocalClassExtendsSealed = "J14024" => javac["local.classes.cant.extend.sealed"], "A local or anonymous class cannot extend the sealed type '{0}'. Declare a named member or top-level class instead.";
    /// A compact source file's class has no main method a launcher can
    /// start.
    ImplicitClassWithoutMain = "J14025" => javac["implicit.class.does.not.have.main.method"], "A compact source file needs a main method, 'void main()' or 'void main(String[] args)', to start from. Declare one.";
    /// A record's non-canonical constructor doesn't begin with `this(...)`.
    NonCanonicalConstructorWithoutDelegation = "J14026" => javac["non.canonical.constructor.invoke.another.constructor"], "A constructor of the record '{0}' that isn't its canonical one must begin by invoking another constructor with 'this(...)'. Add the call.";
    /// A sealed type of the unnamed module permits a subtype in another
    /// package.
    PermittedSubtypeInOtherPackage = "J14027" => javac["class.in.unnamed.module.cant.extend.sealed.in.diff.package"], "The sealed type permits '{0}', which is in another package of the unnamed module. Move '{0}' next to the sealed type.";
    /// A sealed type permits a subtype in another named module.
    PermittedSubtypeInOtherModule = "J14041" => javac["class.in.module.cant.extend.sealed.in.diff.module"], "The sealed type permits '{0}', which is in another module. Move '{0}' next to the sealed type.";
    /// An enum declares type parameters.
    GenericEnum = "J14028" => javac["enum.cant.be.generic"], "An enum cannot be generic. Remove the type parameters.", stage = Parser;
    /// A local class is declared `sealed` or `non-sealed`.
    SealedLocalClass = "J14029" => javac["sealed.or.non.sealed.local.classes.not.allowed"], "A local class cannot be 'sealed' or 'non-sealed'. Remove the modifier, or declare the class as a member.", stage = Parser;
    JDuplicateLabel = "J05004" => javac["label.already.in.use"], "This label name is already used by an enclosing statement. Rename one of the labels.";
    /// A labeled `break` or `continue` names a label that is not in scope.
    JUndefinedLabel = "J06002" => javac["undef.label"], "Undefined label. Use a label attached to an enclosing statement, or remove it.";
    JIntegerOverflow = "J00028" => javac["int.number.too.large"], "This integer literal is out of range for its type. Use a long suffix (L) or a smaller value.", stage = Parser;
    JFloatOverflow = "J00029" => javac["fp.number.too.large"], "This floating-point literal is too large for its type and would round to infinity. Use a smaller magnitude.", stage = Parser;
    JFloatUnderflow = "J00030" => javac["fp.number.too.small"], "This floating-point literal is too small for its type and would round to zero. Use a larger magnitude or accept zero.", stage = Parser;
    JAbstractNative = "J02012" => javac["illegal.combination.of.modifiers"], "A method cannot be both 'abstract' (no body) and 'native' (body supplied by JNI). Remove one of the modifiers.";
    JAbstractSynchronized = "J02013" => javac["illegal.combination.of.modifiers"], "A method cannot be both 'abstract' (no body) and 'synchronized' (acquires a monitor). Remove one of the modifiers.";
    JAbstractStrictfp = "J02014" => javac["illegal.combination.of.modifiers"], "A method cannot be both 'abstract' and 'strictfp'. Remove one of the modifiers ('strictfp' has been deprecated since Java 17).";
    JEnumWithExtendsClause = "J14001" => javac["enum.constant.expected", "expected", "premature.eof"], "enum types may not be subclassed", stage = Syntax;
    JRecordWithExtendsClause = "J14002" => javac["expected"], "'extends' not allowed here", stage = Syntax;
    JInterfaceWithConstructor = "J14003" => javac["expected"], "interface cannot have a constructor", stage = Syntax;
    JAnnotationTypeWithBody = "J14004" => javac["intf.meth.cant.have.body"], "annotation type members cannot have bodies";
    JRecordWithInstanceInitializer = "J14005" => javac["instance.initializer.not.allowed.in.records"], "instance initializers not allowed in records", stage = Parser;
    RecordInstanceField = "J14006" => javac["record.cannot.declare.instance.fields"], "field declarations in records cannot declare instance fields", stage = Syntax;
    JCatchParameterWithIllegalModifier = "J02015" => javac["mod.not.allowed.here"], "A catch parameter takes only 'final' and annotations. Remove the unsupported modifier.", stage = Parser;

    // Version-gated language features (#227) — see
    // project/specs/SPC-0180-target-language-versions.md.
    /// A text block (`"""..."""`) appears below its minimum target version (15).
    JTextBlockBelowMinVersion = "J27001" => javac["feature.not.supported.in.source.plural", "feature.not.supported.in.source"], "text blocks require Java 15 or newer", stage = Lexer;
    /// A `record` declaration appears below its minimum target version (16).
    JRecordBelowMinVersion = "J27002" => javac["feature.not.supported.in.source.plural", "feature.not.supported.in.source"], "records require Java 16 or newer", stage = Parser;
    /// A `sealed` class/interface appears below its minimum target version (17).
    JSealedClassBelowMinVersion = "J27003" => javac["feature.not.supported.in.source.plural", "feature.not.supported.in.source"], "sealed classes require Java 17 or newer", stage = Parser;
    /// A type pattern in `instanceof` appears below its minimum target version (16).
    JPatternMatchingInstanceofBelowMinVersion = "J27004" => javac["feature.not.supported.in.source", "feature.not.supported.in.source.plural"], "pattern matching for instanceof requires Java 16 or newer", stage = Parser;
    /// A `switch` expression appears below its minimum target version (14).
    JSwitchExpressionBelowMinVersion = "J27005" => javac["feature.not.supported.in.source.plural", "feature.not.supported.in.source"], "switch expressions require Java 14 or newer", stage = Parser;
    /// A pattern (type/record/guarded) used as a `switch` case label appears below
    /// its minimum target version (21).
    /// A record pattern below Java 21 (JEP 440).
    JRecordPatternsBelowMinVersion = "J27007" => javac["feature.not.supported.in.source.plural"], "record patterns require Java 21 or newer", stage = Parser;
    /// `_` used as an identifier below the release where it names an
    /// unnamed variable (JLS 3.9).
    RestrictedTypeNameBelowRelease = "J27015" => javac["restricted.type.not.allowed"], "'{0}' names a type here, which a later release forbids: it is a restricted identifier from Java 10 ('var') or 14 ('yield'). Choose another name.", level = Warning, lint = "always", stage = Parser;
    FutureRestrictedTypeName = "J27016" => javac["restricted.type.not.allowed.preview"], "'{0}' names a type here, which a later release forbids as a restricted identifier. Choose another name.", level = Warning, lint = "always", stage = Parser;
    UnderscoreIdentifierBelowRelease9 = "J27017" => javac["underscore.as.identifier"], "'_' is a keyword from Java 9 on and can't be an identifier there. Choose another name.", level = Warning, lint = "always", stage = Parser;
    FutureYieldStatement = "J27018" => javac["invalid.yield"], "This calls a method named 'yield', which reads as a 'yield' statement from Java 14 on. Qualify the call, as in 'this.yield(...)'.", level = Warning, lint = "always", stage = Parser;
    JUnderscoreAsIdentifier = "J27008" => javac["underscore.as.identifier", "feature.not.supported.in.source.plural"], "'_' is a keyword from Java 9 on, and declares an unnamed variable only from Java 22 on. Choose another name.", stage = Parser;
    /// `import module` below Java 25 (JEP 511).
    JModuleImportsBelowMinVersion = "J27009" => javac["feature.not.supported.in.source.plural"], "module imports require Java 25 or newer", stage = Parser;
    /// A compact source file below Java 25 (JEP 512).
    JCompactSourceFileBelowMinVersion = "J27010" => javac["feature.not.supported.in.source.plural", "class.expected"], "compact source files require Java 25 or newer", stage = Parser;
    /// A feature that is only a preview in the release, with preview off.
    PreviewApiDisabled = "J27019" => javac["is.preview"], "'{0}' is a preview API, which preview features must be enabled to use. Enable preview, or avoid the API.";
    /// A use of a reflective preview API, which javac warns of in its
    /// `preview` lint.
    PreviewApiReflectiveUse = "J27024" => javac["is.preview.reflective"], "'{0}' is a reflective preview API, which may change or go away in a future release. Avoid it where a final API serves.", level = Warning, lint = "preview" mandatory;
    JPreviewFeatureDisabled = "J27011" => javac["preview.feature.disabled", "preview.feature.disabled.plural"], "This feature is a preview in this Java release and preview features are not enabled. Enable preview, or target the release that finalized it.";
    /// `_` in a position that may not declare an unnamed variable (JLS 6.1).
    JUnderscoreNotAllowed = "J27012" => javac["use.of.underscore.not.allowed", "use.of.underscore.not.allowed.non.variable"], "'_' may declare only an unnamed local variable, exception parameter, lambda parameter or pattern. Choose another name.", stage = Parser;
    /// A primitive type in a pattern, which no supported release finalized.
    JPrimitivePatternsUnsupported = "J27013" => javac["preview.feature.disabled.plural(feature.primitive.patterns)"], "primitive types in patterns are a preview feature of Java 23 to 27 and are not final in any release";
    JPatternMatchingSwitchBelowMinVersion = "J27006" => javac["feature.not.supported.in.source.plural", "feature.not.supported.in.source"], "pattern matching for switch requires Java 21 or newer", stage = Parser;
    /// A use of a feature of the feature table that has no code of its own,
    /// below the release that finalized it: `{0}` names the feature and
    /// `{1}` its release.
    JFeatureBelowMinVersion = "J27014" => javac["feature.not.supported.in.source.plural", "feature.not.supported.in.source", "local.enum", "varargs.invalid.trustme.anno", "cant.apply.diamond.1", "icls.cant.have.static.decl", "static.declaration.not.allowed.in.inner.classes", "intf.not.allowed.here"], "{0} requires Java {1} or newer. Raise the release, or rewrite the code without it.", stage = Parser;
    /// `assert` written where a name belongs, a keyword from Java 1.4 on.
    JAssertAsIdentifier = "J27020" => javac["assert.as.identifier"], "'assert' is a keyword from Java 1.4 on and can't be a name. Choose another name.", stage = Parser;
    /// `enum` written where a name belongs, a keyword from Java 5 on.
    JEnumAsIdentifier = "J27021" => javac["enum.as.identifier"], "'enum' is a keyword from Java 5 on and can't be a name. Choose another name.", stage = Parser;
    /// A preview language feature used with preview on, which javac warns of
    /// under `-Xlint:preview`.
    PreviewFeatureUse = "J27022" => javac["preview.feature.use", "preview.feature.use.plural"], "Using {0} relies on a preview feature, which a later release may change or remove. Avoid it in code that must outlive this release.", level = Warning, lint = "preview" mandatory, default = off;
    /// A use of `yield` as a type name below Java 14, which javac warns of
    /// beside the restricted-name warning.
    RestrictedTypeReference = "J27023" => javac["illegal.ref.to.restricted.type"], "'yield' names a type here, and a later release rejects the reference. Choose another name.", level = Warning, lint = "always", stage = Attribution;

    // ════════════════════════════════════════════════════════════
    // Kotlin syntax analysis
    // ════════════════════════════════════════════════════════════
    KDuplicateModifier = "K02009" => kotlinc["REPEATED_MODIFIER"], "This modifier appears more than once on this declaration. Remove the duplicate.";
    KConflictingModifiers = "K02010" => kotlinc["INCOMPATIBLE_MODIFIERS"], "These modifiers are incompatible on the same declaration. Remove one of them.";
    KModifierNotApplicable = "K02011" => kotlinc["WRONG_MODIFIER_TARGET"], "This modifier is not allowed on this declaration kind or in this position. Remove it.";
    KBreakOutsideLoop = "K19001" => kotlinc["BREAK_OR_CONTINUE_OUTSIDE_A_LOOP"], "A 'break' can only appear inside a 'for', 'while', or 'do-while' loop. Remove it, or move it inside a loop.";
    KContinueOutsideLoop = "K19002" => kotlinc["BREAK_OR_CONTINUE_OUTSIDE_A_LOOP"], "A 'continue' can only appear inside a 'for', 'while', or 'do-while' loop. Remove it, or move it inside a loop.";
    KReturnOutsideFunction = "K19003" => kotlinc["RETURN_NOT_ALLOWED"], "A 'return' must be inside a function, property accessor, or anonymous function. Remove it, or wrap the code in a function.";
    KValWithSetter = "K02012" => kotlinc["VAL_WITH_SETTER"], "A 'val' property is read-only and cannot have a 'set' accessor. Change 'val' to 'var', or remove the setter.";
    KConstWithoutInitializer = "K02013" => kotlinc["CONST_VAL_WITHOUT_INITIALIZER"], "A 'const val' must have an initializer. Add '= <constant expression>'.";
    KConstInWrongScope = "K02014" => kotlinc["CONST_VAL_NOT_TOP_LEVEL_OR_OBJECT"], "'const val' is only allowed at the top level, in an 'object', or in a 'companion object'. Move the declaration, or use plain 'val'.";
    KAbstractPropertyWithInitializer = "K02015" => kotlinc["ABSTRACT_PROPERTY_WITH_INITIALIZER", "ABSTRACT_DELEGATED_PROPERTY", "ABSTRACT_PROPERTY_WITH_GETTER", "ABSTRACT_PROPERTY_WITH_SETTER"], "An 'abstract' property cannot have an initializer, a delegate, or accessor bodies. Remove them, or drop 'abstract'.";
    KLateinitOnVal = "K02016" => kotlinc["INAPPLICABLE_LATEINIT_MODIFIER"], "'lateinit' can only be applied to a 'var'. Change 'val' to 'var', or remove 'lateinit'.";
    KLateinitWithInitializer = "K02017" => kotlinc["INAPPLICABLE_LATEINIT_MODIFIER"], "A 'lateinit' property defers initialization and cannot have an initializer. Remove the initializer, or drop 'lateinit'.";
    KGetterWithExplicitParameters = "K02018" => kotlinc["SYNTAX"], "A property getter never takes parameters — it is called implicitly when the property is read. Remove the parameter list.";
    KAbstractPropertyInNonAbstractClass = "K02019" => kotlinc["ABSTRACT_PROPERTY_IN_NON_ABSTRACT_CLASS"], "An 'abstract' property is only allowed in an 'abstract' class, interface, sealed class, or enum class. Make the enclosing class 'abstract', or give the property a body and initializer.";
    KMultipleCompanionObjects = "K14001" => kotlinc["MANY_COMPANION_OBJECTS"], "A class can have at most one companion object. Merge the members into one, or remove the extra 'companion object'.";
    KCompanionObjectInInvalidContext = "K14002" => kotlinc["WRONG_MODIFIER_CONTAINING_DECLARATION", "NESTED_CLASS_NOT_ALLOWED"], "A 'companion object' is only allowed inside a class, enum class, interface, or annotation class. Move it into a class body, or remove it.";
    KInitBlockInInvalidContext = "K24001" => kotlinc["ANONYMOUS_INITIALIZER_IN_INTERFACE"], "An 'init' block is only valid inside a class, object, or companion object. Interfaces and annotation classes cannot have one.";
    KCyclicConstructorDelegation = "K24002" => kotlinc["CYCLIC_CONSTRUCTOR_DELEGATION_CALL"], "Cyclic constructor delegation: these constructors delegate to each other. Break the cycle so one constructor delegates to the primary.";
    /// An enum secondary constructor delegates to a superclass constructor with
    /// `super(...)`, which enum classes never permit.
    KDelegationSuperCallInEnumConstructor = "K24003" => kotlinc["DELEGATION_SUPER_CALL_IN_ENUM_CONSTRUCTOR"], "An enum constructor cannot delegate to a superclass constructor with 'super'. Delegate to another enum constructor with 'this(...)', or remove the 'super' call.";
    /// A class initializes a supertype but has only secondary constructors.
    KSupertypeInitializedWithoutPrimaryConstructor = "K24004" => kotlinc["SUPERTYPE_INITIALIZED_WITHOUT_PRIMARY_CONSTRUCTOR"], "A supertype is initialized here, but the class has no primary constructor. Add a primary constructor, or initialize the supertype from each secondary constructor with 'super(...)'.";
    /// An instance member of the class being constructed is referenced within
    /// its own super-constructor call arguments, before the instance exists.
    KInstanceAccessBeforeSuperCall = "K24005" => kotlinc["INSTANCE_ACCESS_BEFORE_SUPER_CALL"], "Cannot access '{0}' before the instance is initialized (before the super constructor call). Reorder so the super call runs first.";
    KAbstractOrOpenModifierOnEnum = "K14003" => kotlinc["WRONG_MODIFIER_TARGET"], "An 'enum class' is always implicitly final and cannot be marked 'abstract' or 'open'. Remove the modifier.";
    KDataClassWithoutPrimaryConstructor = "K14004" => kotlinc["DATA_CLASS_WITHOUT_PARAMETERS"], "A 'data class' requires a primary constructor with at least one parameter, e.g. 'data class Foo(val x: Int)'. Add one, or drop 'data'.";
    // Kotlin Class-kind semantics — syntax-analysis structural subset
    KConstructorInObjectOrInterface = "K14005" => kotlinc["CONSTRUCTOR_IN_OBJECT", "CONSTRUCTOR_IN_INTERFACE"], "An 'object' or 'interface' cannot declare a constructor. Remove the constructor.";
    KDataClassInvalidParameter = "K14006" => kotlinc["DATA_CLASS_NOT_PROPERTY_PARAMETER", "DATA_CLASS_VARARG_PARAMETER"], "A 'data class' primary-constructor parameter '{0}' must be a 'val'/'var' property and cannot be 'vararg'. Make it a property.";
    KFunInterfaceInvalidMembers = "K14007" => kotlinc["FUN_INTERFACE_WRONG_COUNT_OF_ABSTRACT_MEMBERS"], "A 'fun interface' must have exactly one abstract method. Adjust the members, or drop 'fun'.";
    /// A `fun interface` declares an abstract property, which it never permits.
    KFunInterfaceAbstractProperty = "K14015" => kotlinc["FUN_INTERFACE_CANNOT_HAVE_ABSTRACT_PROPERTIES"], "A 'fun interface' cannot have abstract properties. Give the property a getter, or move it out of the functional interface.";
    /// A `fun interface`'s abstract method declares type parameters.
    KFunInterfaceAbstractMethodWithTypeParameters = "K14016" => kotlinc["FUN_INTERFACE_ABSTRACT_METHOD_WITH_TYPE_PARAMETERS"], "The abstract method of a 'fun interface' cannot declare type parameters. Remove the type parameters, or drop 'fun'.";
    /// A `fun interface`'s abstract method has a parameter with a default value.
    KFunInterfaceAbstractMethodWithDefaultValue = "K14017" => kotlinc["FUN_INTERFACE_ABSTRACT_METHOD_WITH_DEFAULT_VALUE"], "The abstract method of a 'fun interface' cannot have parameters with default values. Remove the default value, or drop 'fun'.";
    /// An `enum class` lists a class (not an interface) as a supertype.
    KClassInSupertypeForEnum = "K14018" => kotlinc["CLASS_IN_SUPERTYPE_FOR_ENUM"], "An 'enum class' cannot extend a class '{0}'. Enums implicitly extend 'kotlin.Enum'; they may only implement interfaces.";
    KTypeParametersInEnum = "K14008" => kotlinc["TYPE_PARAMETERS_IN_ENUM"], "An 'enum class' cannot declare type parameters. Remove them.";
    /// An `object` declaration declares type parameters, which objects never permit.
    KTypeParametersInObject = "K14014" => kotlinc["TYPE_PARAMETERS_IN_OBJECT"], "An 'object' cannot declare type parameters. Convert it to a 'class', or remove them.";
    KAnnotationClassMember = "K14009" => kotlinc["ANNOTATION_CLASS_MEMBER"], "An annotation class cannot declare members. Remove '{0}', or convert the class to a regular class.";
    /// An annotation class declares an explicit supertype.
    KAnnotationClassSupertype = "K14012" => kotlinc["SUPERTYPES_FOR_ANNOTATION_CLASS"], "An annotation class cannot declare supertypes. Remove the supertype from '{0}', or convert it to a regular class.";
    /// An annotation class is declared inside an executable scope (a function
    /// body, initializer, or lambda), which is never allowed.
    KLocalAnnotationClass = "K14019" => kotlinc["LOCAL_ANNOTATION_CLASS_ERROR"], "An annotation class cannot be local. Declare '{0}' at the top level or as a member of a class.";
    /// A `value`/inline class is declared inside an executable scope, which is
    /// never allowed — value classes must be top-level or a nested member.
    KLocalValueClass = "K14020" => kotlinc["VALUE_CLASS_NOT_TOP_LEVEL"], "A 'value' class cannot be local. Declare '{0}' at the top level or as a nested member of a class.";
    KValueClassInvalidParameters = "K14010" => kotlinc["INLINE_CLASS_CONSTRUCTOR_WRONG_PARAMETERS_SIZE", "VALUE_CLASS_CONSTRUCTOR_NOT_FINAL_READ_ONLY_PARAMETER", "VALUE_CLASS_EMPTY_CONSTRUCTOR"], "A 'value' class must have exactly one read-only ('val') constructor parameter. Adjust the constructor, or use a regular class.";
    KNonPrivateConstructorInEnum = "K14011" => kotlinc["NON_PRIVATE_CONSTRUCTOR_IN_ENUM"], "An enum constructor is implicitly private and cannot carry a visibility modifier. Remove it.";
    /// A `sealed` class constructor is declared `public` or `internal` (only
    /// `private` or `protected` is allowed).
    KNonPrivateOrProtectedConstructorInSealed = "K14013" => kotlinc["NON_PRIVATE_OR_PROTECTED_CONSTRUCTOR_IN_SEALED"], "A sealed class constructor may only be 'private' or 'protected'. Remove the modifier, or use 'protected'.";
    /// A `data class` declares `copy` or `componentN` in its own body with an
    /// arity that conflicts with the compiler-synthesized member of the same
    /// name.
    KDataClassOwnMemberConflict = "K14021" => kotlinc["DATA_CLASS_OVERRIDE_CONFLICT"], "A 'data class' cannot declare '{0}' with the same signature as the compiler-generated member. Remove or rename '{0}', or drop 'data'.";
    /// A `value`/inline class is marked `abstract` or `open`, which is never
    /// valid — value classes are always implicitly final.
    KValueClassNotFinal = "K14022" => kotlinc["VALUE_CLASS_NOT_FINAL"], "A 'value' class is always implicitly final and cannot be marked 'abstract' or 'open'. Remove the modifier.";
    /// A `value`/inline class carries the `inner` modifier, which is never
    /// valid — value classes have no run-time identity to tie to an outer
    /// instance.
    KInnerValueClass = "K14023" => kotlinc["VALUE_CLASS_NOT_TOP_LEVEL"], "A 'value' class cannot be an 'inner' class. Remove the 'inner' modifier, or use a top-level or nested non-inner class.";
    /// A `value`/inline class declares a property with a backing-field
    /// initializer in its body (`PROPERTY_WITH_BACKING_FIELD_INSIDE_VALUE_CLASS`).
    KValueClassBackingField = "K14024" => kotlinc["PROPERTY_WITH_BACKING_FIELD_INSIDE_VALUE_CLASS"], "A 'value' class cannot declare the property {0} with a backing field; it may only have its single primary-constructor property and computed members. Remove the initializer.";
    /// A `value`/inline class declares a delegated property in its body
    /// (`DELEGATED_PROPERTY_INSIDE_VALUE_CLASS`).
    KValueClassDelegatedProperty = "K14037" => kotlinc["DELEGATED_PROPERTY_INSIDE_VALUE_CLASS"], "A 'value' class cannot declare the delegated property {0}; it may only have its single primary-constructor property and computed members. Remove the 'by' clause.";
    /// A `value`/inline class's primary-constructor parameter type is itself,
    /// directly or through a chain of other value classes.
    KValueClassRecursiveContainment = "K14025" => kotlinc["VALUE_CLASS_CANNOT_BE_RECURSIVE"], "A 'value' class cannot contain itself as its constructor-parameter type, directly or through another 'value' class. Break the cycle.";
    /// A `value`/inline class lists a class (not an interface) as a
    /// supertype.
    KValueClassIllegalSupertype = "K14026" => kotlinc["VALUE_CLASS_CANNOT_EXTEND_CLASSES"], "A 'value' class cannot extend a class '{0}'. Value classes may only implement interfaces.";
    /// An enum entry's constructor-call argument count is structurally
    /// incompatible with the enum class's primary constructor.
    KEnumEntryConstructorArityMismatch = "K14027" => kotlinc["NO_VALUE_FOR_PARAMETER", "TOO_MANY_ARGUMENTS"], "Enum entry '{0}' passes {1} argument(s), but '{2}''s constructor requires {3}.";
    /// A direct subclass/subinterface of a `sealed` class or interface is
    /// declared in a different package than the sealed type itself.
    KSealedInheritorInDifferentPackage = "K14028" => kotlinc["SEALED_INHERITOR_IN_DIFFERENT_PACKAGE"], "A sealed class or interface's direct subclass must be declared in the same package as it. Move '{0}' into package '{1}', or move '{2}' into '{1}'.";
    /// A local class or object extends a `sealed` class or interface.
    KSealedSupertypeInLocalClass = "K14029" => kotlinc["SEALED_SUPERTYPE_IN_LOCAL_CLASS"], "A local class or object cannot extend a sealed class or interface '{0}'. Move '{1}' out of the local scope.";
    /// A `==`/`!=` comparison between two unrelated `enum class` types, which
    /// is always `false` — each Kotlin enum class is a closed, disjoint value
    /// domain even where both sides implement a common interface.
    KIncompatibleEnumComparison = "K14030" => kotlinc["INCOMPATIBLE_ENUM_COMPARISON_ERROR", "EQUALITY_NOT_APPLICABLE"], "Comparing incompatible enum types '{0}' and '{1}' is always 'false'. Compare values of the same enum type.";
    /// A call expression's use-site-resolved callee names an `abstract` class,
    /// which cannot be instantiated directly.
    KAbstractClassInstantiated = "K14031" => kotlinc["CREATING_AN_INSTANCE_OF_ABSTRACT_CLASS"], "An abstract class cannot be instantiated directly. Instantiate one of its concrete subclasses instead.";
    /// A call expression's use-site-resolved callee names a `sealed` class,
    /// which cannot be instantiated directly.
    KSealedClassInstantiated = "K14032" => kotlinc["SEALED_CLASS_CONSTRUCTOR_CALL"], "A sealed class cannot be instantiated directly. Instantiate one of its permitted subclasses instead.";
    /// A `data class`'s synthesized `copy`/`componentN` member conflicts with
    /// a member of the same name *inherited* from a supertype: the inherited
    /// member is final, or its parameter count is incompatible with the
    /// synthesized member.
    KDataClassInheritedMemberConflict = "K14033" => kotlinc["DATA_CLASS_OVERRIDE_CONFLICT"], "A 'data class' cannot generate '{0}': the member of that name inherited from '{1}' is final, or has an incompatible parameter count, so the compiler-generated member cannot validly override it. Adjust or remove '{1}''s '{0}', or drop 'data'.";
    /// A `data class`'s synthesized `copy` would have to override an
    /// inherited, otherwise-overridable `copy` — but every parameter of a
    /// synthesized `copy` always carries a default value, and Kotlin forbids
    /// an overriding function from declaring default parameter values.
    KDataClassCopyOverrideDefaultValues = "K14034" => kotlinc["DATA_CLASS_OVERRIDE_DEFAULT_VALUES"], "A 'data class' cannot generate 'copy': it would override the inherited 'copy' from '{0}', but every parameter of a generated 'copy' has a default value, and an override may not declare default values. Make '{0}''s 'copy' final, or drop 'data'.";
    /// A call expression's use-site-resolved callee names an `object` or
    /// `interface` with no declared companion object and no own `operator fun
    /// invoke` — there is no legitimate interpretation of the call as an
    /// `invoke` dispatch, so it can only be an illegal direct construction.
    KObjectOrInterfaceInstantiated = "K14035" => kotlinc["INTERFACE_AS_FUNCTION", "FUNCTION_EXPECTED"], "An 'object' or 'interface' cannot be instantiated with a call. Remove the call, or reference the '{0}' directly.";
    /// A direct subclass/subinterface of a `sealed` type is declared in a
    /// different Gradle/build module than the sealed type itself. Only fires
    /// when both sides' module identity is known (see
    /// `vlie_salsa::ModuleAssignments`) — an unknown module on either side
    /// never fires.
    KSealedInheritorInDifferentModule = "K14036" => kotlinc["SEALED_INHERITOR_IN_DIFFERENT_MODULE"], "A sealed class or interface's direct subclass must be declared in the same module as it. Move '{0}' into module '{1}', or move '{2}' into '{1}'.";
    // Kotlin Annotations
    /// An API marked `@RequiresOptIn(level = ERROR)` is used at a resolved use
    /// site (an unqualified call or property read) without an enclosing
    /// `@OptIn(Marker::class)` or a propagated marker annotation.
    KOptInUsageError = "K15001" => kotlinc["OPT_IN_USAGE_ERROR"], "'{0}' is experimental and requires opt-in. Add '@OptIn({1}::class)' to the use site, or propagate '@{1}' to the caller.";
    KAbstractFunctionWithBody = "K02020" => kotlinc["ABSTRACT_FUNCTION_WITH_BODY"], "An 'abstract' function cannot have an implementation body. Remove the body, or drop 'abstract'.";
    KExternalFunctionWithBody = "K02021" => kotlinc["EXTERNAL_DECLARATION_CANNOT_HAVE_BODY"], "An 'external' function's implementation is provided by the platform. Remove the body.";
    KAbstractFunctionInNonAbstractClass = "K02022" => kotlinc["ABSTRACT_FUNCTION_IN_NON_ABSTRACT_CLASS"], "An 'abstract' function is only allowed in an 'abstract' class, interface, sealed class, or enum class. Make the enclosing class 'abstract', or give the function a body.";
    /// A concrete (non-abstract, non-external) Kotlin function has no body.
    KConcreteFunctionWithoutBody = "K02024" => kotlinc["NON_ABSTRACT_FUNCTION_WITH_NO_BODY", "NON_MEMBER_FUNCTION_NO_BODY"], "Add a function body '{ … }' or '= expr', or mark the function 'abstract' or 'external'.";
    KMultipleVarargParameters = "K02023" => kotlinc["MULTIPLE_VARARG_PARAMETERS"], "A function can have at most one 'vararg' parameter. Remove the extra 'vararg'.";
    KReifiedWithoutInline = "K09001" => kotlinc["REIFIED_TYPE_PARAMETER_NO_INLINE"], "'reified' type parameter requires 'inline' function";
    /// A declaration-site variance modifier (`in`/`out`) is placed on a type
    /// parameter of a function or property, where it is never allowed.
    KVarianceOnTypeParameterNotAllowed = "K09004" => kotlinc["VARIANCE_ON_TYPE_PARAMETER_NOT_ALLOWED"], "Variance modifier 'in'/'out' is not allowed on the type parameter of a function or property. Declaration-site variance can only be used on classes and interfaces.";
    /// A local variable declares type parameters, which are never allowed.
    KLocalVariableWithTypeParameters = "K09005" => kotlinc["LOCAL_VARIABLE_WITH_TYPE_PARAMETERS"], "A local variable cannot declare type parameters. Remove the type parameters.";
    /// A type argument is not a subtype of its type parameter's upper bound.
    KUpperBoundViolated = "K09006" => kotlinc["UPPER_BOUND_VIOLATED"], "Type argument '{0}' is not within the bound of type parameter '{1}': it must be a subtype of '{2}'. Use a conforming type.";
    /// A use-site variance projection (`in`/`out`) on a type argument contradicts
    /// the declaration-site variance of the corresponding type parameter.
    KProjectionConflict = "K09007" => kotlinc["CONFLICTING_PROJECTION"], "Use-site projection '{0}' conflicts with the declaration-site variance '{1}' of type parameter '{2}'. Remove the projection.";
    /// A use-site variance projection repeats the declaration-site variance of the
    /// corresponding type parameter, making it redundant. A warning.
    KRedundantProjection = "K09018" => kotlinc["REDUNDANT_PROJECTION"], "Projection '{0}' is redundant: type parameter '{1}' is already declared '{0}'. Remove the projection.",
        level = Warning, tag = Unnecessary;
    /// A type parameter's declared upper bounds include more than one class type
    /// (at most one class bound is allowed; the rest must be interfaces).
    KConflictingUpperBounds = "K09008" => kotlinc["CONFLICTING_UPPER_BOUNDS"], "Upper bounds '{0}' and '{1}' cannot be satisfied simultaneously: a type parameter can have at most one class bound. Use compatible bounds.";
    /// A type parameter's upper bound chain cycles back to the parameter itself
    /// through one or more sibling type parameters.
    KCyclicUpperBound = "K09009" => kotlinc["CYCLIC_GENERIC_UPPER_BOUND"], "Type parameter '{0}' has a cyclic upper bound through '{1}'. Break the cyclic bound chain.";
    /// A `where`-clause constraint names an identifier that is not one of the
    /// declaration's own type parameters.
    KNameInConstraintIsNotATypeParameter = "K09010" => kotlinc["NAME_IN_CONSTRAINT_IS_NOT_A_TYPE_PARAMETER"], "'{0}' in the where-clause constraint is not a type parameter of this declaration. Use a declared type parameter name.";
    /// A type parameter bounded by another type parameter (`<S, T : S>`) also
    /// declares an additional bound, which is never allowed once a type
    /// parameter is bounded by a sibling type parameter.
    KBoundedByTypeParameterWithAdditionalBounds = "K09011" => kotlinc["BOUNDS_NOT_ALLOWED_IF_BOUNDED_BY_TYPE_PARAMETER"], "Type parameter '{0}' is already bounded by type parameter '{1}' and cannot declare additional bounds. Remove the extra bounds.";
    /// A type parameter's upper bound is an extension function type
    /// (`Receiver.() -> R`), which is never a valid upper bound.
    KUpperBoundIsExtensionFunctionType = "K09012" => kotlinc["UPPER_BOUND_IS_EXTENSION_OR_CONTEXT_FUNCTION_TYPE"], "Upper bound of type parameter '{0}' cannot be an extension function type. Use a plain function type or class bound.";
    /// A `KClass<T>` signature position's type argument `T` is nullable, which
    /// `KClass` never permits.
    KNullableTypeParameterInKClassSignature = "K09013" => kotlinc["KCLASS_WITH_NULLABLE_TYPE_PARAMETER_IN_SIGNATURE"], "Type argument '{0}' to 'KClass' cannot be nullable. Use the non-nullable type.";
    /// A type parameter is used as a `catch` clause's exception type, which is
    /// never allowed — only a concrete `Throwable` subtype can be caught.
    KTypeParameterInCatchClause = "K09014" => kotlinc["TYPE_PARAMETER_IN_CATCH_CLAUSE"], "Type parameter '{0}' cannot be used as a 'catch' clause's exception type. Catch a concrete 'Throwable' subtype.";
    /// An extension function or property member of a `companion object` has a
    /// receiver type that is (or references) the outer class's own type
    /// parameter, which is never allowed — a companion object has no instance
    /// of the outer class to bind the type parameter to.
    KCompanionExtensionReceiverIsTypeParameter = "K09015" => kotlinc["COMPANION_EXTENSION_RECEIVER_IS_TYPE_PARAMETER"], "A companion object's extension receiver cannot be the outer class's type parameter '{0}'. Use a concrete type.";
    /// A type parameter is referenced in a value/expression position — as a
    /// bare expression or on the left-hand side of `.` — where only a value is
    /// permitted, not a type.
    KTypeParameterNotAValue = "K09016" => kotlinc["TYPE_PARAMETER_IS_NOT_AN_EXPRESSION", "TYPE_PARAMETER_ON_LHS_OF_DOT"], "Type parameter '{0}' cannot be used here. Use a concrete type, or restructure the declaration.";
    /// A generic inheritance chain does not terminate: a class's own type
    /// parameter recurs, wrapped in ever-deeper type applications, through its
    /// supertype chain.
    KExpansiveInheritance = "K09017" => kotlinc["EXPANSIVE_INHERITANCE"], "Expansive (non-terminating) generic inheritance detected through type parameter '{0}'. Break the recursive type-argument chain.";
    KMultipleElseBranches = "K22002" => kotlinc["ELSE_MISPLACED_IN_WHEN"], "A 'when' can have at most one 'else' branch. Remove the extra 'else'.";
    KElseBranchNotLast = "K22003" => kotlinc["ELSE_MISPLACED_IN_WHEN"], "An 'else' branch must appear last in a 'when'. Move it to the end, or remove the entries that follow it.";
    KIntegerOverflow = "K00016" => kotlinc["INT_LITERAL_OUT_OF_RANGE"], "integer number too large";
    KFloatOverflow = "K00018" => kotlinc["FLOAT_LITERAL_OUT_OF_RANGE"], "floating-point number too large";
    KFloatUnderflow = "K00019" => kotlinc["FLOAT_LITERAL_OUT_OF_RANGE"], "floating-point number too small";
    KDuplicateLabel = "K19008" => kotlinc["LABEL_NAME_CLASH"], "duplicate label", level = Warning;
    KUndefinedLabel = "K19004" => kotlinc["UNRESOLVED_LABEL"], "The label is not defined in any enclosing scope. Add a matching 'label@' before the enclosing loop, or remove the label from the jump.";
    /// A Kotlin `when` subject declares destructured bindings.
    KDestructuringInWhenSubject = "K22005" => kotlinc["ILLEGAL_DECLARATION_IN_WHEN_SUBJECT"], "Declare one named subject variable, or destructure the value before the 'when'.";
    /// A destructuring declaration has neither `= expr` nor a valid initializer.
    /// `by` delegation does not count — Kotlin destructuring cannot be delegated.
    KInitializerRequiredForDestructuringDeclaration = "K02025" => kotlinc["INITIALIZER_REQUIRED_FOR_DESTRUCTURING_DECLARATION"], "Add an '= expr' initializer; destructuring declarations cannot use 'by' delegation.";
    /// `when` expression has no arms and its value is required — always results in
    /// a missing value. Empty `when` in statement position is legal Kotlin.
    KEmptyWhenExpression = "K22004" => kotlinc["NO_ELSE_IN_WHEN"], "Add at least one branch, or an 'else' branch, to this 'when'.";
    KNoElseInWhen = "K22006" => kotlinc["NO_ELSE_IN_WHEN"], "A 'when' used as an expression must be exhaustive. This subjectless 'when' needs an 'else' branch.";
    /// A `when` guard/comma-condition rule is violated: a guard or comma-separated
    /// condition without a subject, or a comma condition combined with a guard.
    KWhenStructureError = "K22007" => kotlinc["WHEN_GUARD_WITHOUT_SUBJECT", "COMMA_IN_WHEN_CONDITION_WITH_WHEN_GUARD", "COMMA_IN_WHEN_CONDITION_WITHOUT_ARGUMENT"], "This 'when' is structurally invalid. A comma-separated condition needs a subject, and a guard cannot stand without one.";
    /// A non-`Unit` Kotlin block-body function has a path that reaches its
    /// closing brace without returning (CFG fall-through).
    KNoReturnInFunctionWithBlockBody = "K20001" => kotlinc["NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY"], "Not all paths of '{0}' return a '{1}'. Add a 'return' on the fall-through path.";
    /// A Kotlin local is read before it is definitely assigned on every path.
    KUninitializedVariable = "K21001" => kotlinc["UNINITIALIZED_VARIABLE", "UNINITIALIZED_PARAMETER", "INITIALIZATION_BEFORE_DECLARATION"], "Variable '{0}' is read before it is assigned. Assign it on every path before this use.";
    /// A Kotlin `val` (or parameter) is assigned after its initializing write.
    KValReassignment = "K21002" => kotlinc["VAL_REASSIGNMENT", "VAL_REASSIGNMENT_VIA_BACKING_FIELD_ERROR"], "'{0}' is a 'val' and cannot be reassigned. Change it to 'var', or remove the assignment.";
    /// The left-hand side of a Kotlin assignment is not an assignable variable
    /// — a literal, a call result, or another non-lvalue expression.
    KVariableExpected = "K21003" => kotlinc["VARIABLE_EXPECTED"], "The left-hand side of an assignment must be a variable. Assign to a 'var' or a mutable property.";
    /// Kotlin code that control flow can never reach (after `return`/`throw`/
    /// `break`/`continue`). A warning.
    KUnreachableCode = "K20003" => kotlinc["UNREACHABLE_CODE"], "This code is unreachable: control flow can never reach it. Remove it, or fix the preceding control flow.",
        level = Warning, tag = Unnecessary;
    /// A Kotlin local variable that is never read nor assigned after its
    /// declaration, which kotlinc reports under `-Wextra` (SPC-1929).
    KUnusedVariable = "K29001" => kotlinc["UNUSED_VARIABLE"], "Variable '{0}' is never used. Remove it.", level = Warning, tag = Unnecessary, default = off, suppress = [Detekt: "detekt:style:UnusedVariable", Detekt: "detekt:style:unused"];
    /// A Kotlin local variable that is assigned but never read (SPC-1929).
    KVariableNeverRead = "K29002" => kotlinc["VARIABLE_NEVER_READ"], "Variable '{0}' is assigned but never read. Remove it and its assignments.", level = Warning, tag = Unnecessary, default = off;
    /// An assignment to a Kotlin local whose value no read observes
    /// (SPC-1929).
    KAssignedValueIsNeverRead = "K29003" => kotlinc["ASSIGNED_VALUE_IS_NEVER_READ"], "The value assigned to '{0}' here is never read. Remove the assignment.", level = Warning, tag = Unnecessary, default = off;
    /// The initializer of a Kotlin local that every path assigns again
    /// before reading it (SPC-1929).
    KVariableInitializerIsRedundant = "K29004" => kotlinc["VARIABLE_INITIALIZER_IS_REDUNDANT"], "The initializer of '{0}' is never read: '{0}' is assigned again before any read. Remove the initializer.", level = Warning, tag = Unnecessary, default = off;
    /// A block-bodied or bodiless Kotlin function that declares `: Unit`,
    /// the return type every such function has anyway (SPC-1929).
    KRedundantReturnUnitType = "K29005" => kotlinc["REDUNDANT_RETURN_UNIT_TYPE"], "Redundant return 'Unit' type. Remove ': Unit'.", level = Warning, tag = Unnecessary, default = off;
    /// A Kotlin setter parameter that writes a type, which can only restate
    /// the property's type (SPC-1929).
    KRedundantSetterParameterType = "K29006" => kotlinc["REDUNDANT_SETTER_PARAMETER_TYPE"], "Redundant setter parameter type. Remove the type of '{0}'.", level = Warning, tag = Unnecessary, default = off;
    /// An integral division or remainder whose divisor is a literal zero,
    /// which throws `ArithmeticException` whenever it runs (SPC-1932).
    KDivisionByZero = "K32001" => kotlinc["DIVISION_BY_ZERO"], "This integer division by a constant zero throws ArithmeticException whenever it runs. Check the divisor.", level = Warning;
    /// A range whose literal bounds make it empty, which kotlinc reports under
    /// `-Xuse-fir-experimental-checkers` (SPC-1932).
    KEmptyRange = "K32002" => kotlinc["EMPTY_RANGE"], "This range is empty, so a loop over it never runs and no value is in it. Check its bounds.", level = Warning, default = off;
    /// A `trimMargin` call whose margin prefix is a blank string literal
    /// (SPC-1932).
    KTrimMarginBlankPrefix = "K32003" => kotlinc["TRIM_MARGIN_BLANK_PREFIX"], "The prefix of trimMargin must not be blank. Pass a non-blank prefix.", level = Warning;

    // Version-gated language features (#227) — see
    // project/specs/SPC-0180-target-language-versions.md.
    /// A `sealed interface` appears below its minimum target version (1.5).
    KSealedInterfaceBelowMinVersion = "K27001" => kotlinc["UNSUPPORTED_FEATURE"], "Sealed interfaces require Kotlin 1.5+. Set 'languageVersion' to 1.5 or higher, or use an abstract class instead.";
    /// A `value class` appears below its minimum target version (1.5).
    KValueClassBelowMinVersion = "K27002" => kotlinc["UNSUPPORTED_FEATURE"], "Value classes require Kotlin 1.5+. Set 'languageVersion' to 1.5 or higher, or use a regular class.";
    /// A `fun interface` appears below its minimum target version (1.4).
    KFunInterfaceBelowMinVersion = "K27003" => kotlinc["UNSUPPORTED_FEATURE"], "Functional interfaces require Kotlin 1.4+. Set 'languageVersion' to 1.4 or higher, or use a regular interface with a single abstract method.";
    /// A `data object` appears below its minimum target version (1.9).
    KDataObjectBelowMinVersion = "K27004" => kotlinc["UNSUPPORTED_FEATURE"], "Data objects require Kotlin 1.9+. Set 'languageVersion' to 1.9 or higher, or use a regular object.";
    /// A `when` branch guard (`if` in a `when` arm) appears below its minimum
    /// target version (2.2, where it left preview and became stable).
    KWhenGuardBelowMinVersion = "K27005" => kotlinc["UNSUPPORTED_FEATURE"], "When guards require Kotlin 2.2+. Set 'languageVersion' to 2.2 or higher, or restructure the branches using nested if-expressions.";
    /// A context parameter list appears below its minimum target version
    /// (2.4, where context parameters left preview and became stable).
    KContextReceiverBelowMinVersion = "K27006" => kotlinc["UNSUPPORTED_FEATURE"], "Context parameters require Kotlin 2.4+ for the stable form. Set 'languageVersion' to 2.4 or higher, or pass dependencies as explicit parameters.";
    /// A definitely non-nullable type (`T & Any`) appears below its minimum
    /// target version (1.7, where it left preview and became stable).
    KDefinitelyNonNullTypeBelowMinVersion = "K27007" => kotlinc["UNSUPPORTED_FEATURE"], "Definitely non-nullable types ('T & Any') require Kotlin 1.7+. Set 'languageVersion' to 1.7 or higher, or restructure the generic bound to avoid the intersection type.";
    /// The range-until operator (`..<`) appears below its minimum target
    /// version (1.8, where it left preview and became stable).
    KRangeUntilOperatorBelowMinVersion = "K27008" => kotlinc["UNSUPPORTED_FEATURE"], "The '..<' operator requires Kotlin 1.8+. Set 'languageVersion' to 1.8 or higher, or use the 'until' function instead.";
    /// A `typealias` declared inside a class/interface/object body appears
    /// below its minimum target version (2.3, where nested type aliases
    /// left the `-Xnested-type-aliases` opt-in and became stable).
    KNestedTypeAliasBelowMinVersion = "K27009" => kotlinc["UNSUPPORTED_FEATURE"], "A 'typealias' declared inside a class, interface, or object requires Kotlin 2.3+. Set 'languageVersion' to 2.3 or higher, or move the typealias to the top level.";
    /// A trailing comma before the closing delimiter of a parameter, argument,
    /// type, destructuring, index, context, collection-literal, lambda-parameter,
    /// or `when`-condition list appears below
    /// its minimum target version (1.4, where trailing commas became stable).
    KTrailingCommaBelowMinVersion = "K27010" => kotlinc["UNSUPPORTED_FEATURE"], "A trailing comma requires Kotlin 1.4+. Set 'languageVersion' to 1.4 or higher, or remove the comma before the closing delimiter.";
    /// A multi-dollar interpolation prefix (`$$"..."`) appears below its
    /// minimum target version (2.2, where multi-dollar interpolation became
    /// stable) without `-Xmulti-dollar-interpolation`.
    KMultiDollarInterpolationBelowMinVersion = "K27011" => kotlinc["UNSUPPORTED_FEATURE"], "Multi-dollar string interpolation requires Kotlin 2.2+. Set 'languageVersion' to 2.2 or higher, or use a single-dollar string template.";
    /// `@JvmStatic` or `@JvmField` on a member of an interface's companion
    /// object appears below its minimum target version (1.3).
    KJvmAnnotationInInterfaceCompanionBelowMinVersion = "K27012" => kotlinc["JVM_STATIC_NOT_IN_OBJECT_OR_CLASS_COMPANION", "INAPPLICABLE_JVM_FIELD"], "'@JvmStatic' and '@JvmField' on a member of an interface companion object require Kotlin 1.3+. Set 'languageVersion' to 1.3 or higher, or remove the annotation.";
    /// A `break` or `continue` crosses an inline lambda below its minimum
    /// target version (2.2) without its opt-in.
    KBreakContinueInInlineLambdaBelowMinVersion = "K27013" => kotlinc["UNSUPPORTED_FEATURE"], "A 'break' or 'continue' out of an inline lambda requires Kotlin 2.2+. Set 'languageVersion' to 2.2 or higher, or restructure the loop.";
    /// An explicit backing field (`field = ...`) appears below its minimum
    /// target version (2.4) without its opt-in.
    KExplicitBackingFieldBelowMinVersion = "K27014" => kotlinc["UNSUPPORTED_FEATURE"], "An explicit backing field requires Kotlin 2.4+. Set 'languageVersion' to 2.4 or higher, or declare a separate private property.";
    /// A `typealias` in a function body, an experimental feature.
    KLocalTypeAliasNotEnabled = "K27015" => kotlinc["UNSUPPORTED_FEATURE"], "Local type aliases are experimental. Enable them with '-Xlocal-type-aliases', or move the typealias to the top level.";
    /// A collection literal outside an annotation, an experimental feature.
    KCollectionLiteralNotEnabled = "K27016" => kotlinc["UNSUPPORTED_FEATURE", "UNSUPPORTED"], "Collection literals outside annotations are experimental. Enable them with '-Xcollection-literals', or call a function such as 'listOf'.";
    /// A `contract [...]` clause, an experimental feature.
    KContractSyntaxNotEnabled = "K27017" => kotlinc["UNSUPPORTED_FEATURE"], "The 'contract [...]' clause is experimental. Enable it with '-XXLanguage:+ContractSyntaxV2', or call 'contract { ... }' in the body.";
    /// Name-based destructuring (full form `(val x = y) = ...` or bracket form
    /// `val [x, y] = ...`) appears below its minimum target version (2.5)
    /// without its opt-in.
    KNameBasedDestructuringBelowMinVersion = "K27018" => kotlinc["UNSUPPORTED_FEATURE"], "Name-based destructuring requires Kotlin 2.5+. Set 'languageVersion' to 2.5 or higher, or use positional destructuring with parentheses.";

    // Kotlin Exceptions — inference by-product
    /// A `throw` operand or `catch` parameter type that is not a subtype of
    /// `Throwable`.
    KThrowableTypeMismatch = "K23001" => kotlinc["THROWABLE_TYPE_MISMATCH", "TYPE_MISMATCH"], "Only subtypes of 'Throwable' can be thrown; '{0}' is not. Throw an exception type instead.";

    // ════════════════════════════════════════════════════════════
    // Imports & Packages
    // ════════════════════════════════════════════════════════════
    /// An explicit import path could not be resolved to any known type.
    UnresolvedImport = "J03001" => javac["cant.resolve.location", "doesnt.exist"], "Cannot resolve import '{0}'. Check the name and spelling, add the dependency that provides it, or remove the import.";
    /// Two single imports, single-type or single-static, bring in different
    /// types under the same simple name.
    DuplicateSingleTypeImport = "J03003" => javac["already.defined.single.import", "already.defined.static.single.import"], "The simple name '{0}' is already imported from another type. Remove one import, or fully qualify one of the uses.";
    /// A single-type import of a type whose simple name a top-level type of
    /// the same file declares (JLS 7.5.1).
    ImportClashesWithTypeInFile = "J03007" => javac["already.defined.this.unit"], "This file declares its own type '{0}', so a different '{0}' cannot be imported. Remove the import, or rename one of the types.";
    /// A star import or qualified reference names a package that has no types.
    PackageDoesNotExist = "J03002" => javac["doesnt.exist"], "Package '{0}' does not exist. Add the dependency that provides it, or correct the package name.";
    /// A static import targets a package rather than a class or interface.
    StaticImportNotFromClassOrInterface = "J03006" => javac["cant.resolve.location", "cant.resolve", "doesnt.exist", "static.imp.only.classes.and.interfaces"], "Static imports may only reference classes and interfaces, and '{0}' names neither. Use a regular import, or static-import from a type.";
    /// A single-type import names a nested type through a subtype that inherits
    /// it rather than through the type that declares it (canonical name).
    ImportRequiresCanonical = "J03005" => javac["import.requires.canonical"], "Imports must use the canonical name. Import this type by its canonical fully-qualified name, '{0}'.";

    // ════════════════════════════════════════════════════════════
    // Visibility & Access
    // ════════════════════════════════════════════════════════════
    /// A member or type resolves but its access modifier forbids use from the call site.
    InaccessibleMember = "J04001" => javac["report.access", "not.def.public.cant.access", "cant.apply.symbol(report.access)"], "'{0}' has {1} access in '{2}' and cannot be used here. Widen its visibility, add an accessor, or reference it from within its declaring type.";
    /// A type is not visible across a module boundary.
    TypeNotVisibleAcrossModule = "J04002" => javac["package.not.visible", "not.def.access.class.intf.cant.access", "not.def.access.class.intf.cant.access.reason", "not.def.access.package.cant.access"], "Type '{0}' is not visible: module '{1}' does not export package '{2}' to module '{3}'. Add an 'exports {2}' directive (optionally 'to {3}') in '{1}'.";
    /// A package itself is not visible across a module boundary.
    PackageNotVisible = "J04003" => javac["package.not.visible"], "Package '{0}' is not visible: module '{1}' does not read module '{2}' that owns it. Add 'requires {2};' to '{1}'.";
    /// Code in the unnamed module names a type of a module, on the module
    /// path or a system module, that no root module brings into its
    /// compilation (ADR-0535).
    PackageNotReadFromUnnamed = "J04009" => javac["package.not.visible"], "Package '{0}' is not visible: it belongs to module '{1}' on the module path, which the unnamed module doesn't read. Pass '--add-modules {1}' to the compiler.";
    /// A member reached through an expression whose class belongs to a
    /// module the code's module doesn't read.
    MemberOfUnreadModule = "J04011" => javac["not.def.access.class.intf.cant.access.reason(not.def.access.does.not.read)", "not.def.access.class.intf.cant.access.reason(not.def.access.does.not.read.unnamed)", "not.def.access.class.intf.cant.access.reason(not.def.access.does.not.read.from.unnamed)"], "This member's class '{0}' is in package '{1}' of {2}, which {3} doesn't read, so its members can't be used here. Read that module, or reach the member through a type this module reads.";
    /// Code in the unnamed module names a type of a module, on the module
    /// path or a system module, whose package that module doesn't export
    /// to it (ADR-0535).
    PackageNotExportedToUnnamed = "J04010" => javac["package.not.visible"], "Package '{0}' is not visible: module '{1}' doesn't export it to the unnamed module. Export it from '{1}', or pass '--add-exports {1}/{0}=ALL-UNNAMED' to the compiler.";
    /// Code in the unnamed module calls a method or reads a field whose
    /// class-path signature names a class of a package the unnamed module
    /// can't see, so the compiler finds no class file for it.
    SignatureClassNotFound = "J04012" => javac["cant.access(class.file.not.found)"], "Class '{0}' isn't found: a class-path signature names it, and the unnamed module can't see its package '{1}' of module '{2}'. Pass '--add-modules {2}' or '--add-exports {2}/{1}=ALL-UNNAMED' to the compiler, or use the result as a type the unnamed module sees.";
    /// A member is reachable but its declaring class/interface is itself inaccessible.
    InaccessibleEnclosingType = "J04004" => javac["report.access", "not.def.public.cant.access", "not.def.access.class.intf.cant.access"], "This member is declared in an inaccessible enclosing type. Make the enclosing type accessible, or reach the member through an accessible type.";
    /// A class file cannot be loaded — corrupt, missing, or an IO error.
    CannotAccessClassFile = "J04005" => javac["cant.access"], "Cannot access this type — its class file is missing, unreadable, or corrupt. Check the dependency on the classpath or module-path.";
    /// A bare or imported type reference resolves but its own access modifier
    /// (not a member's) forbids use from the call site.
    InaccessibleType = "J04006" => javac["not.def.public.cant.access"], "'{0}' has {1} access and cannot be used here. Widen its visibility, or reference it from within its declaring package.";

    // ════════════════════════════════════════════════════════════
    // Redeclaration & Conflicts
    // ════════════════════════════════════════════════════════════
    /// Two top-level types share the same fully-qualified name.
    DuplicateClass = "J05001" => javac["duplicate.class"], "Duplicate class. A public type must be the only top-level type with that name; rename the type or move it to its own file.";
    /// Two top-level types in one file share a simple name.
    TypeAlreadyDefinedInUnit = "J05002" => javac["duplicate.class", "already.defined[class]", "already.defined[interface]", "already.defined[enum]", "already.defined[record]", "already.defined[annotation]"], "Type '{0}' is already defined in this file. Rename one of the types.";
    /// A type's FQN collides with a package name, or vice versa.
    TypePackageNameClash = "J05003" => javac["clash.with.pkg.of.same.name", "pkg.clashes.with.class.of.same.name"], "This type's fully-qualified name clashes with a package of the same name. Rename the type or the package so their fully-qualified names do not collide.";
    /// A local variable, parameter, exception parameter or lambda parameter
    /// declared where another of the same name is in scope (JLS 6.4).
    VariableAlreadyDefined = "J05005" => javac["already.defined[variable]", "already.defined.in.clinit"], "A variable named '{0}' is already in scope here. Rename this one.";
    /// Two fields of one name in one class (JLS 8.3).
    FieldAlreadyDefined = "J05006" => javac["already.defined[variable]"], "This class already declares a field named '{0}'. Rename one of them.";
    /// Two methods with the same name and parameter types in one class (JLS 8.4.2).
    MethodAlreadyDefined = "J05007" => javac["already.defined[method]", "already.defined[constructor]"], "This class already declares '{0}' with the same parameter types. Remove one, or change its parameters.";
    /// A type parameter declared twice in one list (JLS 8.1.2, 8.4.4).
    TypeParameterAlreadyDefined = "J05008" => javac["already.defined[type.variable]"], "Type parameter '{0}' is already declared in this list. Rename one of them.";
    /// A public top-level type in a file named for another (JLS 7.6).
    PublicTypeInWrongFile = "J05009" => javac["class.public.should.be.in.file"], "Public type '{0}' must be declared in a file named '{0}.java'. Rename the file, or the type, or drop 'public'.";
    /// A compact source file whose name is no Java identifier (JLS 7.3).
    BadSourceFileName = "J05010" => javac["bad.file.name"], "A compact source file's name must be a Java identifier, because it names the file's class. Rename the file.";
    /// Two pattern variables of one name in one condition, case label or
    /// record pattern, where JLS 6.3.1 or 6.3.3 would put both in scope
    /// together.
    DuplicatePatternVariable = "J05011" => javac["match.binding.exists"], "A pattern variable named '{0}' is already declared by this condition or case. Rename one of them.";
    /// Two methods or constructors of a class whose signatures differ only
    /// in that one takes an array where the other takes varargs, which
    /// JLS 8.4.2 makes the same signature.
    /// Two types of one file whose binary names are one, `Foo$Bar` beside
    /// a member `Bar` of `Foo` (JLS 13.1).
    SameBinaryName = "J05013" => javac["same.binary.name"], "Type '{1}' has the binary name '{0}', which another type of this file already has. Rename one of them.";
    /// A record header naming two components alike (JLS 8.10.1).
    DuplicateRecordComponent = "J05014" => javac["already.defined[record.component]", "already.defined[method]"], "This record already has a component named '{0}'. Rename one of them.";
    /// An inner class whose enclosing-instance field `this$N`, which javac
    /// generates, clashes with a field of that name and type a superclass
    /// declares.
    SyntheticNameConflict = "J05016" => javac["cannot.generate.class"], "This inner class keeps its enclosing instance in a field named '{0}', and '{1}', which it extends, declares a field of that name and type, so the class can't be compiled. Rename that field.";
    /// A second `package-info.java` of one package in one compilation.
    DuplicatePackageInfo = "J05015" => javac["pkg-info.already.seen"], "Package '{0}' already has a 'package-info.java' in this compilation, so this one is ignored. Keep one of them.", level = Warning, lint = "always";
    ArrayAndVarargs = "J05012" => javac["array.and.varargs"], "'{0}' is declared both with an array parameter and with a varargs parameter of the same type, which is one signature. Remove one, or change its parameters.";

    // ════════════════════════════════════════════════════════════
    // Resolution
    // ════════════════════════════════════════════════════════════
    /// A package- or type-qualifier segment of a use-site name fails to resolve.
    UnresolvedQualifierSegment = "J06001" => javac["doesnt.exist", "cant.resolve.location"], "Cannot resolve the qualifier '{0}'. Check the package or type name, add the dependency, or import the type.";
    /// A simple name matches two unrelated declarations visible at the same level.
    /// `var` given type arguments, `var<String>`, a reference to a type that
    /// can't exist from Java 10 on (JLS 3.9, 14.4).
    IllegalReferenceToRestrictedType = "J06008" => javac["illegal.ref.to.restricted.type"], "'{0}' is a restricted identifier, which names no type, so it takes no type arguments. Write the type out.";
    /// A type name whose source path file, read by the name's path, declares
    /// no such class (ADR-0570).
    SourceFileWithoutClass = "J06010" => javac["cant.access(bad.source.file.header)"], "Class '{0}' is read from '{1}' on the source path, which doesn't declare it. Correct the file's package or class name, or move the file to the path its class names.";
    AmbiguousReference = "J06003" => javac["ref.ambiguous"], "Reference is ambiguous — it matches members from multiple sources. Qualify the reference to disambiguate.";

    // ════════════════════════════════════════════════════════════
    // Context & Receivers
    // ════════════════════════════════════════════════════════════
    /// An instance member, `this`, or `super` is used from a static context.
    NonStaticReferenceFromStaticContext = "J07001" => javac["non-static.cant.be.ref"], "Non-static member '{0}' cannot be referenced from a static context. Make it static, or access it through an instance.";
    /// An inner-class member is referenced without a qualifying outer instance.
    EnclosingInstanceRequired = "J07002" => javac["non-static.cant.be.ref", "encl.class.required"], "'{0}' is an inner class, and no instance of its outer class is available here to enclose a new one. Supply one with 'outer.new' or 'outer.super()', or make '{0}' static.";
    /// `Outer.this` names a class that does not lexically enclose the expression.
    NotAnEnclosingClass = "J07003" => javac["not.encl.class"], "'{0}' is not an enclosing class here. Use the name of a class that lexically encloses this expression.";
    /// `outer.new S()` is used for a static nested class.
    QualifiedNewOfStaticClass = "J07004" => javac["qualified.new.of.static.class", "illegal.qual.not.icls"], "'{0}' is a static nested class and cannot be created with a qualified 'new' — use an unqualified 'new' with the qualified type name instead.";
    /// `super.m()` or direct access resolves to an abstract member.
    AbstractMemberAccessedDirectly = "J07005" => javac["abstract.cant.be.accessed.directly"], "Abstract method '{0}' cannot be accessed directly through 'super' — there is no implementation to call. Call a concrete implementation instead.";
    /// `I.super` names a superinterface that another direct supertype of the
    /// class already extends, so `I`'s members may be overridden there.
    RedundantSuperInterfaceQualifier = "J07006" => javac["illegal.default.super.call(redundant.supertype)"], "'{0}.super' is not allowed because the direct supertype '{1}' already extends '{0}'. Remove '{0}' from the supertypes, or reach the member through '{1}'.";
    /// An anonymous class of a member interface is created with a qualified
    /// `new`, though an interface takes no enclosing instance.
    AnonymousInterfaceQualifiedNew = "J07008" => javac["anon.class.impl.intf.no.qual.for.new"], "An anonymous class of the interface '{0}' takes no enclosing instance, because an interface is never inner. Remove the qualifier before 'new'.";
    /// `this` is the variable an assignment, an increment or a decrement
    /// writes.
    AssignmentToThis = "J07009" => javac["cant.assign.val.to.this"], "'this' is a value, not a variable, so nothing can be assigned to it. Assign to a field or a local variable instead.";
    /// A top-level class's constructor declares a receiver parameter.
    ConstructorReceiverInTopLevelClass = "J07010" => javac["receiver.parameter.not.applicable.constructor.toplevel.class"], "A top-level class has no enclosing instance, so its constructor takes no receiver parameter. Remove the receiver parameter.";
    /// An inner class constructor's receiver parameter names another class
    /// than the one immediately enclosing the inner class.
    IncorrectConstructorReceiver = "J07011" => javac["incorrect.constructor.receiver.name", "incorrect.constructor.receiver.type"], "A constructor's receiver parameter stands for the enclosing instance, so it must be written '{0} {0}.this'. Write it that way.";
    /// A method's receiver parameter is qualified by another class than the
    /// method's own.
    IncorrectReceiverName = "J07012" => javac["incorrect.receiver.name"], "A method's receiver parameter is 'this' or '{0}.this', named for the class that declares the method. Rename it.";
    /// A formal parameter is named by a qualified name that doesn't end in
    /// `this`.
    WrongReceiverName = "J07013" => javac["wrong.receiver"], "Only a receiver parameter may have a qualified name, and it ends in 'this'. Give the parameter a simple name.", stage = Parser;
    /// A local class is created from a static context inside its own scope.
    LocalClassFromStaticContext = "J07014" => javac["local.cant.be.inst.static"], "The local class '{0}' is inner, and this static context has no instance to enclose a new one. Create it outside the static context, or make it a record or a static nested class.";
    /// A static class extends an inner class whose outer class encloses it
    /// only across the static class.
    NoEnclosingInstanceInScope = "J07015" => javac["no.encl.instance.of.type.in.scope"], "This class extends an inner class of '{0}', but no instance of '{0}' encloses it, because the class is static. Make the class inner, or pass an instance with 'outer.super()'.";
    /// A static method of an anonymous or local class is called through an
    /// expression.
    StaticMemberOfUnnamedClassThroughInstance = "J07016" => javac["static.not.qualified.by.type2"], "This static method of an anonymous or local class is called through an expression, though the method is static. Make it an instance method, or move it to a named class.", level = Warning, lint = "static", default = off, suppress = [Eclipse: "static-access"];
    /// An interface's static method is called through an expression.
    StaticInterfaceMethodThroughInstance = "J07017" => javac["illegal.static.intf.meth.call"], "A static method of the interface '{0}' is called only through the interface's name. Write '{0}.' before the method instead of the expression.";
    /// An anonymous class's qualifying instance has a captured type.
    NonDenotableEnclosingType = "J07018" => javac["enclosing.class.type.non.denotable"], "The instance '{0}' that encloses this anonymous class has a captured wildcard type, which no signature can write. Give the variable a type without wildcards, or declare a named class.";
    /// `K.super.m()` reaches a method that another direct supertype
    /// overrides.
    OverriddenDefaultSuperCall = "J07019" => javac["illegal.default.super.call(overridden.default)"], "'{0}.super.{1}' would skip the override of '{1}' in '{2}', another direct supertype. Call '{2}.super.{1}' instead, or override '{1}' here.";

    // ════════════════════════════════════════════════════════════
    // Type Compatibility
    // ════════════════════════════════════════════════════════════
    /// A narrowing primitive conversion is performed without a cast.
    LossyConversion = "J08002" => javac["prob.found.req"], "Possible lossy conversion from '{0}' to '{1}'. Add an explicit '({1})' cast if the narrowing is intended.";
    /// A `.member` selection is applied to a primitive value.
    CannotDereference = "J08003" => javac["cant.deref"], "'{0}' cannot be dereferenced. Use a wrapper type, or a static helper.";
    /// An index `[]` operation is applied to a non-array value.
    ArrayRequired = "J08004" => javac["array.req.but.found"], "Array required, but '{0}' found. Index an array type, or use an accessor method.";
    /// `==`/`!=` compares two reference types that can never share a value.
    IncomparableTypes = "J08005" => javac["incomparable.types"], "Incomparable types: '{0}' and '{1}' can never be equal with '=='. Use '.equals(...)', or compare compatible types.";
    /// A value appears where a type, variable, or package was required.
    UnexpectedType = "J08006" => javac["cant.resolve.location", "unexpected.type"], "Unexpected type: '{0}' is a type, but a value is required here. Reference a static member, or use '.class'.";
    /// A cast is written between two types with no casting conversion.
    InconvertibleCast = "J08007" => javac["prob.found.req"], "Inconvertible types: '{0}' cannot be cast to '{1}'. Cast to a related type, or convert the value.";
    /// A unary, binary, compound assignment or increment operator is applied
    /// to operand types its section of JLS 15 doesn't allow.
    OperatorNotApplicable = "J08008" => javac["operator.cant.be.applied", "operator.cant.be.applied.1"], "Operator '{0}' cannot be applied to {1}. Convert the operand, or use an operator its type has.";
    /// A lambda body's value doesn't convert to the function type's result
    /// (JLS 15.27.3).
    LambdaReturnNotConvertible = "J08009" => javac["prob.found.req(incompatible.ret.type.in.lambda)"], "Bad return type in lambda expression: '{0}' cannot be converted to '{1}'. Return what the target's function type expects.";
    /// A lambda body's value converts to the function type's result only by a
    /// narrowing that loses information.
    LambdaReturnLossyConversion = "J08042" => javac["prob.found.req(incompatible.ret.type.in.lambda)"], "Bad return type in lambda expression: possible lossy conversion from '{0}' to '{1}'. Cast the value, or return what the target's function type expects.";
    /// A lambda body returns a value where its function type returns `void`.
    LambdaReturnsValueForVoid = "J08043" => javac["prob.found.req(unexpected.ret.val)"], "Bad return type in lambda expression: unexpected return value. The target's function type returns 'void'; remove the value.";
    /// A lambda body is a conditional or `switch` expression where its
    /// function type returns `void`, which such a poly expression can't be.
    LambdaConditionalBodyForVoid = "J08048" => javac["prob.found.req(incompatible.ret.type.in.lambda)"], "Bad return type in lambda expression: a conditional or switch expression can't be 'void'. Use a statement expression or a block body.";
    /// A lambda body gives no value where its function type returns one.
    LambdaMissingReturnValue = "J08044" => javac["prob.found.req(incompatible.ret.type.in.lambda)"], "Bad return type in lambda expression: missing return value. Return a value of the type the target's function type expects.";
    /// A method reference whose qualifier has methods of its name, none of
    /// which accepts the parameters of the target's function type.
    MethodReferenceNotApplicable = "J08010" => javac["prob.found.req(invalid.mref)"], "Invalid method reference to '{0}' of '{1}': no method of the name accepts the parameters of the target's function type. Reference a method the target's function type can call.";
    /// A method reference where two methods of the name accept the target's
    /// parameters and neither is more specific.
    MethodReferenceAmbiguous = "J08045" => javac["prob.found.req(invalid.mref)"], "Invalid method reference to '{0}' of '{1}': two methods of the name take the target's parameters, and neither is more specific. Reference one method unambiguously.";
    /// A bound method reference that finds a static method.
    BoundMethodReferenceToStatic = "J08046" => javac["prob.found.req(invalid.mref)"], "Invalid method reference to '{0}' of '{1}': the method is static, but the reference is bound to an instance. Qualify it with the type.";
    /// A method reference to a method that is not accessible.
    MethodReferenceInaccessible = "J08047" => javac["prob.found.req(invalid.mref)"], "Invalid method reference to '{0}' of '{1}': the method isn't accessible here. Reference an accessible method.";
    /// A primitive value or type stands where only a reference type is
    /// allowed, such as a `synchronized` lock (JLS 14.19).
    /// A bare array initializer `{...}` whose target type isn't an array
    /// type (JLS 10.6).
    /// The expression of an enhanced `for` is neither an array nor an
    /// `Iterable` (JLS 14.14.2).
    ForeachNotApplicable = "J08014" => javac["foreach.not.applicable.to.type"], "An enhanced 'for' can't iterate over '{0}', which is neither an array nor an 'Iterable'. Iterate over an array or a collection.";
    /// A `try`-with-resources resource whose type isn't a subtype of
    /// `AutoCloseable` (JLS 14.20.3).
    ResourceNotAutoCloseable = "J08015" => javac["prob.found.req(try.not.applicable.to.type)"], "A resource of a 'try' must be an 'AutoCloseable', and '{0}' isn't. Declare an 'AutoCloseable' resource, or close it in a 'finally'.";
    /// A record pattern whose type is a class or interface that isn't a
    /// record (JLS 14.30.1).
    DeconstructionPatternOnlyRecords = "J08016" => javac["deconstruction.pattern.only.records"], "Only a record can be deconstructed, and '{0}' isn't one. Use a type pattern, or a record type.";
    /// A record pattern whose type is written `var` (JLS 14.30.1).
    DeconstructionPatternVarNotAllowed = "J08017" => javac["deconstruction.pattern.var.not.allowed"], "A record pattern can't name its type 'var'. Name the record type.";
    /// A record pattern with a number of nested patterns other than its
    /// record's number of components (JLS 14.30.1).
    IncorrectNumberOfNestedPatterns = "J08018" => javac["incorrect.number.of.nested.patterns"], "This record pattern needs one nested pattern per component ({0}), but has {1}. Match each component once.";
    /// An expression lambda for a `void` function type whose body is no
    /// statement expression (JLS 15.27.3, 14.8).
    LambdaBodyNotStatementExpression = "J08019" => javac["prob.found.req(stat.expr.expected)"], "A lambda for a 'void' function type needs a statement expression as its body, such as a call or an assignment. Use a block body, or drop the value.";
    /// A lambda or method reference whose target is a class, an enum, a
    /// record or an annotation interface (JLS 9.8, 15.13.2, 15.27.3).
    NotAFunctionalInterface = "J08020" => javac["prob.found.req(not.a.functional.intf)"], "'{0}' is no interface, so a lambda or method reference can't implement it. Target a functional interface.";
    /// A lambda or method reference whose target interface has no abstract
    /// method (JLS 9.8).
    FunctionalInterfaceWithoutAbstractMethod = "J08021" => javac["prob.found.req(not.a.functional.intf.1)"], "'{0}' has no abstract method, so it is no functional interface for a lambda or method reference. Target an interface with exactly one abstract method.";
    /// A lambda or method reference whose target interface has abstract
    /// methods of more than one signature (JLS 9.8).
    FunctionalInterfaceWithSeveralAbstractMethods = "J08022" => javac["prob.found.req(not.a.functional.intf.1)"], "'{0}' has more than one abstract method, so it is no functional interface for a lambda or method reference. Target an interface with exactly one abstract method.";
    /// A lambda or method reference whose target interface inherits
    /// abstract methods of one signature but return types no one of which is
    /// substitutable for every other (JLS 9.9).
    IncompatibleFunctionDescriptors = "J08023" => javac["prob.found.req(incompatible.descs.in.functional.intf)"], "The abstract methods '{0}' inherits have one signature but incompatible return types, so it has no function type. Override the method in '{0}' with one return type.";
    /// A lambda whose target's function type is generic (JLS 15.27.3).
    GenericLambdaTarget = "J08024" => javac["prob.found.req(invalid.generic.lambda.target)"], "The method of '{0}' is generic, which a lambda can't implement. Use a method reference, or make the method non-generic.";
    /// A lambda or method reference cast to an intersection with a
    /// component that is no interface (JLS 9.9, 15.16).
    IntersectionTargetComponentNotInterface = "J08025" => javac["prob.found.req(bad.intersection.target.for.functional.expr)"], "A lambda or method reference cast to an intersection needs every component to be an interface, and '{0}' isn't one. Remove it from the cast.";
    /// A lambda whose number of parameters or declared parameter types
    /// differ from its target's function type (JLS 15.27.3).
    LambdaParameterTypesMismatch = "J08026" => javac["prob.found.req(incompatible.arg.types.in.lambda)"], "The parameters of this lambda don't match those of '{0}''s function type. Declare one parameter per parameter of the method, of its type.";
    /// A method reference whose method returns a value its target's function
    /// type can't take, or none where it takes one (JLS 15.13.2).
    /// An explicitly typed lambda whose wildcard-parameterized target infers
    /// a type argument outside its type parameter's bounds from the lambda's
    /// parameter types (JLS 18.5.3).
    NoFunctionalInterfaceInstance = "J08028" => javac["prob.found.req(no.suitable.functional.intf.inst)"], "No parameterization of '{0}' takes this lambda's parameter types within its type parameters' bounds. Declare parameter types within the bounds.";
    /// An enhanced `for` whose header names a variable with no type before
    /// its `:` (JLS 14.14.2).
    BadForEachVariable = "J08029" => javac["bad.initializer"], "An enhanced 'for' declares its variable with a type, and this one has none. Write its type, or 'var', before the name.", stage = Parser;
    /// A primitive type used as a type argument, which must be a reference
    /// type (JLS 4.5.1).
    PrimitiveTypeArgument = "J08030" => javac["type.found.req"], "A type argument must be a reference type, and '{0}' is primitive. Use its box, such as 'Integer' for 'int'.";
    /// A type variable given type arguments, which only a class or
    /// interface takes (JLS 4.5).
    TypeVariableWithTypeArguments = "J08031" => javac["type.found.req"], "'{0}' is a type variable, which takes no type arguments. Remove them.";
    /// An assignment, increment or decrement whose operand is a value, not a
    /// variable (JLS 15.26, 15.14.2, 15.15.1).
    VariableRequired = "J08032" => javac["unexpected.type"], "A variable is required here, but this is a value. Assign to a variable, a field or an array element.";
    /// A type of more than 255 array dimensions, which no class file can
    /// describe (JVMS 4.3.2).
    TooManyArrayDimensions = "J08033" => javac["limit.dimensions"], "This array type has more than 255 dimensions, which a class file can't describe. Use fewer dimensions.", stage = Flow;
    /// An inexact method reference argument whose methods of its name take
    /// no number of parameters the function type of the invoked method's
    /// parameter has (JLS 15.12.2.1).
    MethodReferenceArityMismatch = "J08034" => javac["prob.found.req(incompatible.arg.types.in.mref)"], "No method '{0}' takes the {1} parameter(s) of the function type this reference is passed as. Reference a method of that many parameters, or pass a lambda.";
    /// A constant string of 65,535 or more UTF-16 units, longer than a class
    /// file's constant pool can hold (JVMS 4.4.7).
    ConstantStringTooLong = "J08040" => javac["limit.string"], "This constant string is 65,535 characters or longer, which a class file can't hold. Split it, or read it from a resource.", stage = Flow;
    /// A constant string whose class-file encoding takes more than 65,535
    /// bytes (JVMS 4.4.7).
    ConstantStringEncodingTooLong = "J08041" => javac["limit.string.overflow"], "A constant string starting '{0}' takes more than 65,535 bytes in the class file. Split it, or read it from a resource.", stage = Flow;
    MethodReferenceReturnIncompatible = "J08027" => javac["prob.found.req(incompatible.ret.type.in.mref)"], "Bad return type in method reference: '{0}' cannot be converted to '{1}'. Reference a method returning what the target's function type expects.";
    IllegalInitializerForType = "J08013" => javac["illegal.initializer.for.type"], "An array initializer can't initialize a '{0}'. Use an array type, or give a single value.";
    ReferenceTypeRequired = "J08011" => javac["type.found.req"], "Unexpected type '{0}': a reference type is required here. Use an object, or box the value.";

    // ════════════════════════════════════════════════════════════
    // Generics & Type Arguments
    // ════════════════════════════════════════════════════════════
    /// A member is selected from a type variable, e.g. `T.member`.
    CannotSelectFromTypeVariable = "J09001" => javac["type.var.cant.be.deref", "cant.resolve.location", "cant.resolve.location.args", "report.access"], "Cannot select from the type variable '{0}'. Type variables are erased at runtime — pass a 'Class<T>' instead.";
    /// A static member type is selected through a parameterized outer type.
    StaticClassFromParameterizedType = "J09002" => javac["cant.select.static.class.from.param.type"], "Cannot select the static nested type '{0}' from a parameterized type. Drop the type arguments on the outer type and use the raw form.";
    /// An explicit type argument violates a type variable's declared bound.
    TypeArgumentNotWithinBounds = "J09003" => javac["not.within.bounds"], "Type argument '{0}' is not within the bounds of type variable '{1}' (extends '{2}'). Use a subtype of '{2}'.";
    /// A type reference supplies the wrong number of type arguments.
    WrongNumberOfTypeArguments = "J09004" => javac["wrong.number.type.args"], "Wrong number of type arguments: '{0}' requires {1}. Provide the correct number of arguments.";
    /// Type arguments are applied to a non-generic type.
    TypeDoesNotTakeParameters = "J09005" => javac["type.doesnt.take.params"], "Type '{0}' does not take type parameters. Remove the type arguments.";
    /// An array is created with a generic or type-variable element type.
    GenericArrayCreation = "J09006" => javac["generic.array.creation"], "Generic array creation is not allowed. Use a raw array and cast, or use a collection.";
    /// A generic class extends `java.lang.Throwable`.
    GenericThrowable = "J09007" => javac["generic.throwable"], "A generic class may not extend 'java.lang.Throwable'. Remove the type parameter.";
    /// A nested generic type omits inner parameters, or arguments are given
    /// on a member of a raw outer.
    ImproperlyFormedType = "J09008" => javac["improperly.formed.type.inner.raw.param", "improperly.formed.type.param.missing"], "Improperly formed type: type arguments cannot be given on a member of a raw type, and inner parameters cannot be omitted. Parameterize the outer type, or drop the inner arguments.";
    /// A type variable used as a bound is followed by additional bounds.
    /// Explicit constructor type arguments on an anonymous class of an
    /// interface, whose implicit constructor declares no type parameters
    /// (JLS 15.9.5.1).
    AnonymousInterfaceWithTypeArguments = "J09018" => javac["anon.class.impl.intf.no.typeargs"], "An anonymous class of an interface takes no constructor type arguments. Remove them.";
    /// Explicit type arguments on an array creation (JLS 15.10.1).
    CannotCreateArrayWithTypeArguments = "J09019" => javac["cannot.create.array.with.type.arguments"], "An array creation takes no type arguments after 'new'. Remove them.";
    /// An `instanceof` testing a type that isn't reifiable, where the
    /// operand's type doesn't make the test safe (JLS 15.20.2).
    InstanceofReifiableNotSafe = "J09020" => javac["instanceof.reifiable.not.safe"], "A '{0}' can't be safely tested against '{1}', whose type arguments aren't checked at run time. Test against '{1}' with wildcards, or narrow the operand first.";
    MalformedTypeParameterBounds = "J09009" => javac["type.var.may.not.be.followed.by.other.bounds"], "Type variable '{0}' may not be followed by other bounds. Put the class or interface bound first.";

    // ════════════════════════════════════════════════════════════
    // Type Inference
    // ════════════════════════════════════════════════════════════
    /// The diamond `<>` in a `new Foo<>()` expression cannot be inferred.
    DiamondInferenceFailure = "J10001" => javac["cant.apply.diamond.1", "cant.apply.diamond"], "Cannot infer type arguments for the diamond '<>'. Supply explicit type arguments.";
    /// An inference variable's accumulated bounds have no consistent instantiation.
    IncompatibleInferenceBounds = "J10002" => javac["cant.apply.symbol", "prob.found.req(incompatible.bounds)"], "Cannot infer a consistent type: the inference variable has incompatible bounds. Provide explicit type arguments to resolve the constraints.";
    /// An inferred type does not conform to a declared bound or constraint.
    InferredTypeViolatesBounds = "J10003" => javac["cant.apply.symbol", "prob.found.req(incompatible.bounds)"], "The inferred type does not conform to the declared bound(s). Supply an explicit type argument within the bound.";
    /// A `var` declaration has an initializer with no inferable type.
    /// A lambda where no target type reaches it: an operand of an operator,
    /// or the qualifier of a member or array access (JLS 15.27).
    UnexpectedLambda = "J10005" => javac["unexpected.lambda"], "A lambda can't appear here, where no target type gives it a functional interface. Assign it, pass it, or cast it first.";
    /// A method reference where no target type reaches it (JLS 15.13).
    UnexpectedMethodReference = "J10006" => javac["unexpected.mref"], "A method reference can't appear here, where no target type gives it a functional interface. Assign it, pass it, or cast it first.";
    /// A block lambda body with both a `return;` and a `return` of a value,
    /// neither void- nor value-compatible (JLS 15.27.2).
    LambdaBodyNeitherValueNorVoidCompatible = "J10007" => javac["lambda.body.neither.value.nor.void.compatible"], "This lambda body returns a value on one path and nothing on another, so it fits no function type. Return a value on every path, or on none.";
    /// A raw generic record pattern whose type arguments the type it matches
    /// can't infer (JLS 18.5.5).
    PatternTypeCannotInfer = "J10008" => javac["pattern.type.cannot.infer"], "The type arguments of record pattern '{0}' can't be inferred from the type it matches. Write them out, or match a type they fit.";
    CannotInferLocalVariableType = "J10004" => javac["cant.infer.local.var.type"], "Cannot infer the type of this local variable from its initializer. Give it an explicit type.";
    /// An unresolvable type variable occurs more than once and cannot be

    // Type Inference  (E4xxx)
    // ════════════════════════════════════════════════════════════
    /// A name in expression position could not be resolved to any declaration.
    UnresolvedName = "J06004" => javac["cant.resolve.location", "cant.resolve"], "Cannot find symbol '{0}'. Check the spelling, import the type, or declare the variable.";
    /// A method call could not be resolved to any candidate with the given name.
    UnresolvedMethod = "J06005" => javac["cant.resolve.location.args", "cant.resolve.args", "cant.resolve.args.params", "cant.resolve.location.args.params"], "Cannot find method '{0}'. Check the name, the argument types, or the receiver's type.";
    /// A field access could not be resolved on the receiver type.
    UnresolvedField = "J06006" => javac["cant.resolve.location"], "Cannot resolve field '{0}' on type '{1}'. Check the spelling or the receiver's type.";
    /// The inferred type of an expression is incompatible with the expected type.
    TypeMismatch = "J08001" => javac["prob.found.req"], "Incompatible types: '{0}' cannot be converted to '{1}'. Convert the value, or change the declared type.";
    /// A call site provides the wrong number of arguments for a target that
    /// infers nothing: a method or constructor that declares no type
    /// parameters, a generic one a raw type erases, or one the call gives
    /// explicit type arguments.
    InvalidArgumentCount = "J11001" => javac["cant.apply.symbol(arg.length.mismatch)"], "Method '{0}' expects {1} but {2} provided. Add or remove arguments to match a valid overload.";
    /// Several overloads exist for the called name but none is applicable to
    /// the given arguments.
    NoApplicableOverload = "J11002" => javac["cant.apply.symbols"], "No suitable method '{0}' found for '{0}({1})'. Adjust the argument types, or add a matching overload.";
    /// A single candidate matches on arity, but one argument's type is not
    /// convertible to the corresponding parameter.
    ArgumentTypeMismatch = "J11003" => javac["prob.found.req", "cant.apply.symbol(no.conforming.assignment.exists)", "cant.apply.symbol(infer.no.conforming.assignment.exists)"], "Argument {0} of '{1}' requires '{2}' but '{3}' was passed. Convert the argument, or pick a matching overload.";
    /// A varargs element passed to the `T...` tail is not convertible to the
    /// varargs element type.
    VarargsArgumentMismatch = "J11004" => javac["cant.apply.symbol"], "Varargs element {0} of '{1}' requires '{2}' but '{3}' was passed. Adjust the argument, or its type.";
    /// A call of a generic method or constructor that leaves its type
    /// arguments to inference supplies an argument count that blocks the
    /// inference.
    InferenceArgLengthMismatch = "J11005" => javac["cant.apply.symbol(infer.arg.length.mismatch)"], "Cannot infer type arguments: the actual and formal argument lists differ in length. Match the parameter count.";
    /// Two or more overloads are applicable and none is uniquely most specific,
    /// so the call cannot be disambiguated.
    AmbiguousMethodInvocation = "J11006" => javac["ref.ambiguous"], "Reference to '{0}' is ambiguous: two overloads match. Add a cast to select one.";
    /// A call's explicit type arguments don't match the number of type
    /// parameters of the generic method it names.
    InexactVarargsArgument = "J11008" => javac["inexact.non-varargs.call"], "This argument could be the whole varargs array or one element of it. Cast it to '{0}' to pass one element, or to '{1}' to pass the array.", level = Warning, lint = "always";
    /// Two overloads take different functional interfaces of one arity at a
    /// parameter position, so a call passing an implicitly typed lambda there
    /// finds neither more specific (JLS 15.12.2.1, 15.12.2.5).
    PotentiallyAmbiguousOverload = "J11009" => javac["potentially.ambiguous.overload"], "'{0}' in '{1}' and '{2}' in '{3}' take different functional interfaces of the same arity at one position, so a call passing an implicitly typed lambda there is ambiguous. Rename one, or change its parameters.", level = Warning, lint = "overloads", default = off;
    /// Arguments to the creation of an anonymous class of an interface,
    /// whose implicit constructor takes none (JLS 15.9.5.1).
    /// A call's explicit type arguments outside the bounds of the method's
    /// type parameters, which makes the method inapplicable (JLS 15.12.2.1).
    ExplicitTypeArgumentsOutsideBounds = "J11011" => javac["cant.apply.symbol.noargs(explicit.param.do.not.conform.to.bounds)", "cant.apply.symbol(explicit.param.do.not.conform.to.bounds)"], "The explicit type arguments of this call are outside the bounds of the method's type parameters. Use type arguments within the bounds.";
    /// A method reference whose qualifier has no method of its name.
    MethodReferenceNoSuchMethod = "J11012" => javac["invalid.mref"], "Invalid method reference: '{0}' has no method '{1}'. Reference a method the qualifier has.";
    /// A raw constructor reference with explicit type arguments.
    RawConstructorReferenceWithTypeArguments = "J11016" => javac["invalid.mref"], "Invalid method reference: the raw constructor reference of '{0}' can't take explicit type arguments. Give the class its type arguments, or drop the explicit ones.";
    /// A static method named through a parameterized type.
    StaticMethodReferenceThroughParameterizedType = "J11017" => javac["invalid.mref"], "Invalid method reference: the static method '{0}' can't be referenced through the parameterized type '{1}<...>'. Drop the type arguments from the qualifier.";
    /// A method or constructor whose parameters take more than the 255 slots
    /// a class file allows, a `long` or `double` taking two and an instance
    /// one (JVMS 4.3.3).
    TooManyParameters = "J11013" => javac["limit.parameters"], "'{0}' takes more than 255 parameter slots, which a class file can't describe; a 'long' or 'double' takes two, and the instance one. Pass fewer parameters, or group them in an object.", stage = Flow;
    /// A call applicable only by variable arity whose varargs element type
    /// the call site can't access, so the call can't create its array.
    InaccessibleVarargsType = "J11014" => javac["cant.apply.symbol(inaccessible.varargs.type)"], "'{1}' takes its trailing arguments as an array of '{0}', which isn't accessible here, so the call can't create that array. Pass the arguments in an array, or make '{0}' accessible.";
    /// An anonymous class creation whose superclass constructor rejects an
    /// argument gets no constructor of its own, so its creation finds none
    /// for the arguments; javac's compact form reports it beside the
    /// argument's error (ADR-0586).
    AnonymousClassConstructorNotFound = "J11015" => javac["cant.resolve.args"], "The anonymous class has no constructor taking ({0}), because the constructor of '{1}' it would call rejects an argument. Fix that argument.";
    AnonymousInterfaceWithArguments = "J11010" => javac["anon.class.impl.intf.no.args"], "An anonymous class of an interface takes no constructor arguments. Remove them.";
    WrongNumberOfMethodTypeArguments = "J11007" => javac["cant.apply.symbol.noargs(wrong.number.type.args)", "cant.apply.symbol(wrong.number.type.args)"], "Method '{0}' takes {1} type argument(s) but {2} were given. Match the method's type parameters.";

    // Overriding & Inheritance
    // ════════════════════════════════════════════════════════════
    /// A class or interface extends/implements itself, directly or transitively.
    CyclicInheritance = "J13001" => javac["cyclic.inheritance"], "Cyclic inheritance involving '{0}'. Remove one edge so the supertype hierarchy is acyclic.";
    /// The same interface appears more than once in an `implements`/`extends`
    /// list.
    RepeatedInterface = "J13003" => javac["repeated.interface"], "Interface '{0}' is listed more than once. Remove the duplicate.";
    /// A class extends a `final` class.
    CannotInheritFromFinal = "J13011" => javac["cant.inherit.from.final"], "Cannot inherit from final class '{0}'. Remove 'final' on '{0}', or use composition.";
    /// A supertype clause names an anonymous class.
    CannotInheritFromAnonymous = "J13028" => javac["cant.inherit.from.anon"], "Cannot inherit from anonymous class '{0}'. Give the class a name, or use composition.";
    /// A method carries `@Override` but overrides no supertype method.
    NotAnOverride = "J13012" => javac["method.does.not.override.superclass"], "Method '{0}' does not override or implement a method from a supertype. Remove '@Override', or fix the signature.";
    /// An instance method overrides a static one (JLS 8.4.8.1).
    InstanceMethodOverridesStatic = "J13013" => javac["override.meth"], "'{0}' cannot override the static method of the supertype. Make both methods static or both instance methods.";
    /// A static method hides an instance one (JLS 8.4.8.2).
    StaticMethodHidesInstance = "J13029" => javac["override.static"], "'{0}' cannot hide the instance method of the supertype. Make both methods static or both instance methods.";
    /// `@Override` on a static method, which hides and never overrides (JLS
    /// 9.6.4.4).
    StaticMethodAnnotatedOverride = "J13014" => javac["static.methods.cannot.be.annotated.with.override"], "Static method '{0}' cannot be annotated '@Override': a static method hides and doesn't override. Remove '@Override'.";
    /// A non-generic override of a generic method throws an exception the
    /// overridden method's `throws` clause allows only after erasure (JLS
    /// 8.4.8.3), which javac reports in its `unchecked` category.
    UncheckedOverrideThrows = "J13015" => javac["override.unchecked.thrown"], "'{0}' throws '{1}', which the generic method it overrides allows only after erasure. Make the override generic, or throw a narrower exception.",
        level = Warning, lint = "unchecked" mandatory, default = off;
    /// An override's return type is not covariant with the overridden method.
    OverrideIncompatibleReturn = "J13004" => javac["override.incompatible.ret"], "Return type is not compatible with the overridden method. Use a subtype of the overridden return type.";
    /// An override narrows the visibility of the overridden method.
    OverrideWeakerAccess = "J13005" => javac["override.weaker.access"], "Cannot assign weaker access privileges ('{0}') than the overridden '{1}' method. Widen the override's visibility.";
    /// An override targets a `final` method, or static/instance disagree.
    OverridesFinalStaticOrPrivate = "J13007" => javac["override.meth"], "Cannot override the final method '{0}' from the supertype. Remove 'final' on the base, or rename the method.";
    /// A concrete class leaves an inherited abstract method unimplemented.
    AbstractMethodNotImplemented = "J13008" => javac["does.not.override.abstract"], "'{0}' is not abstract and does not override abstract method '{1}' in '{2}'. Implement '{1}', or declare '{0}' abstract.";
    /// Two methods in one class erase to the same signature.
    NameClashSameErasure = "J13009" => javac["name.clash.same.erasure"], "Name clash: both '{0}' methods have the same erasure. Rename one, or change the parameter types.";
    /// A type inherits two incompatible parameterizations of one generic
    /// supertype.
    InheritsGenericWithDifferentArgs = "J13002" => javac["cant.inherit.diff.arg"], "'{0}' cannot be inherited with different arguments '{1}' and '{2}'. A type may implement a generic interface with only one parameterization.";
    /// Two unrelated interfaces contribute `default` methods of one signature
    /// that nothing overrides.
    InheritsUnrelatedDefaults = "J13010" => javac["types.incompatible(incompatible.unrelated.defaults)"], "Method '{0}' is inherited as defaults from unrelated interfaces, and nothing overrides it. Override it here to resolve the conflict.";
    /// Two unrelated supertypes contribute a `default` method and an abstract
    /// method of one signature that nothing overrides.
    InheritsDefaultAndAbstract = "J13026" => javac["types.incompatible(incompatible.abstract.default)"], "Method '{0}' is inherited as a default from one interface and abstract from another, and nothing overrides it. Override it here to resolve the conflict.";
    /// Two unrelated supertypes contribute methods of one signature whose
    /// return types neither can stand for the other.
    InheritsIncompatibleReturns = "J13027" => javac["types.incompatible(incompatible.diff.ret)"], "Method '{0}' is inherited with return types neither of which can stand for the other. Override it here, or inherit from one of the interfaces only.";
    /// A superclass declares two concrete methods that have one signature
    /// once the class's type arguments substitute into it.
    ConcreteMethodsCollide = "J13021" => javac["concrete.inheritance.conflict"], "'{1}' declares two concrete methods '{0}' that have the same signature as this class parameterizes '{1}', so the class inherits both. Give the type arguments that keep them apart, or override '{0}'.";
    /// A supertype declares two methods that have one signature but
    /// different return types once parameterized.
    InheritedReturnTypesCollide = "J13022" => javac["incompatible.diff.ret.same.type"], "'{1}' declares two methods '{0}' that have the same signature as this type parameterizes '{1}' but different return types. Give type arguments that keep them apart.";
    /// A method has the erasure of an inherited method but not its
    /// signature, so it neither overrides nor hides it.
    InheritedNameClash = "J13023" => javac["name.clash.same.erasure.no.override"], "'{0}' has the same erasure as the '{0}' it inherits from '{1}' but not the same signature, so it doesn't override it, and the two clash. Rename one, or give both the same parameter types.";
    InheritedStaticNameClash = "J13030" => javac["name.clash.same.erasure.no.hide"], "Static '{0}' has the same erasure as the static '{0}' it inherits from '{1}' but not the same signature, so it doesn't hide it, and the two clash. Rename one, or give both the same parameter types.";
    /// A method overrides an inherited method whose erasure is that of
    /// another inherited method it doesn't override, so the two inherited
    /// methods clash in the class.
    InheritedMethodsNameClash = "J13024" => javac["name.clash.same.erasure.no.override.1"], "'{0}' overrides the '{0}' of '{1}', whose erasure is that of the '{0}' of '{2}', which it doesn't override, so the two clash. Override both with one signature, or rename one.";
    /// An interface's default method has the signature of a public method of
    /// `Object`.
    DefaultOverridesObjectMember = "J13019" => javac["default.overrides.object.member"], "The default method '{0}' has the signature of a public method of 'Object', which every class implements, so the default never runs. Remove it, or make it abstract.";
    /// A diamond anonymous class declares a method that overrides nothing.
    AnonymousDiamondMethodNotOverride = "J13020" => javac["anonymous.diamond.method.does.not.override.superclass"], "An anonymous class created with '<>' may declare only methods that override its supertype's, and '{0}' overrides none. Make it private, give the type arguments, or remove it.";

    // Class-kind Semantics
    // ════════════════════════════════════════════════════════════
    /// A `new` expression instantiates an interface, enum, or abstract class.
    AbstractTypeInstantiation = "J14008" => javac["abstract.cant.be.instantiated", "enum.cant.be.instantiated"], "'{0}' is abstract and cannot be instantiated. Provide a concrete implementation, e.g. an anonymous class or a lambda.";
    /// A non-interface appears in `implements` or as an additional bound of a
    /// type variable.
    InterfaceExpected = "J14009" => javac["intf.expected.here"], "Interface expected here: '{0}' is a class. Name an interface, or move the class to the first bound or to 'extends'.";
    /// An interface appears in a class's `extends`.
    NoInterfaceExpected = "J14030" => javac["no.intf.expected.here"], "'{0}' is an interface, not a class. Use 'implements {0}' instead of 'extends'.";
    /// An enum declaration violates an enum-specific rule (e.g. it is generic).
    EnumSemantics = "J14010" => javac["enum.types.not.extensible"], "'{0}' cannot subclass the enum '{1}'. Enum types are implicitly final and cannot be extended.";
    /// A record component has an illegal name or modifiers.
    InvalidRecordComponent = "J14011" => javac["illegal.record.component.name"], "Illegal record component name '{0}': it collides with an 'Object' method. Rename the component.";
    /// A canonical record constructor's parameter types differ from the
    /// components' types.
    CanonicalConstructorParameterTypes = "J14012" => javac["invalid.canonical.constructor.in.record"], "The canonical constructor's parameter types must be exactly the record components' types. Declare each parameter with its component's type.";
    /// A canonical record constructor gives less access than its record.
    CanonicalConstructorLessAccess = "J14031" => javac["invalid.canonical.constructor.in.record"], "The canonical constructor gives less access than its record. Declare it at least as accessible as the record.";
    /// A canonical record constructor declares type parameters.
    CanonicalConstructorTypeParameters = "J14032" => javac["invalid.canonical.constructor.in.record"], "The canonical constructor declares type parameters. Remove them.";
    /// A canonical record constructor declares `throws`.
    CanonicalConstructorThrows = "J14033" => javac["invalid.canonical.constructor.in.record"], "The canonical constructor declares 'throws'. Remove the 'throws' clause.";
    /// A canonical record constructor invokes another constructor.
    CanonicalConstructorInvokesConstructor = "J14034" => javac["invalid.canonical.constructor.in.record"], "The canonical constructor invokes another constructor. Remove the explicit constructor call.";
    /// A canonical record constructor names its parameters differently from
    /// the components.
    CanonicalConstructorParameterNames = "J14035" => javac["invalid.canonical.constructor.in.record"], "The canonical constructor's parameters are not named as the record components are. Rename each parameter to its component's name.";
    /// A compact record constructor returns.
    CompactConstructorReturns = "J14036" => javac["invalid.canonical.constructor.in.record"], "A compact constructor cannot return. Remove the 'return' statement.";
    /// An explicit record accessor breaks the accessor rules.
    InvalidRecordAccessor = "J14013" => javac["invalid.accessor.method.in.record"], "Invalid accessor '{0}': its return type must match the component type, and it must be public, neither static nor generic, and declare no 'throws'.";
    /// A subtype of a sealed type is not permitted or lacks the required
    /// modifier.
    IllegalSealedSubtype = "J14016" => javac["cant.inherit.from.sealed"], "'{0}' is not allowed to extend sealed type '{1}': it is not listed in the 'permits' clause. Add it to 'permits', and mark '{0}' 'final', 'sealed', or 'non-sealed'.";
    /// A type that is not sealed has a `permits` clause.
    PermitsClauseOnUnsealedType = "J14015" => javac["invalid.permits.clause"], "'{0}' is not sealed, so it cannot have a 'permits' clause. Remove the clause, or declare '{0}' 'sealed'.";
    /// A `permits` entry is a type variable.
    PermitsTypeVariable = "J14037" => javac["invalid.permits.clause"], "Permits entry '{0}' is a type variable, which cannot be permitted. Name a class or interface.";
    /// A `permits` entry is listed more than once.
    PermitsEntryDuplicated = "J14038" => javac["invalid.permits.clause"], "Permits entry '{0}' is listed more than once. Remove the duplicate.";
    /// A `permits` entry is the sealed type itself.
    PermitsSelf = "J14039" => javac["invalid.permits.clause"], "Permits entry '{0}' is the sealed type itself. Remove it.";
    /// A `permits` entry doesn't directly extend or implement the sealed type.
    PermitsNonSubtype = "J14040" => javac["invalid.permits.clause"], "Permits entry '{0}' does not directly extend or implement the sealed type. Make it a direct subtype, or remove the entry.";
    /// A sealed class or interface permits no subclass.
    SealedTypeWithoutSubtypes = "J14017" => javac["sealed.class.must.have.subclasses"], "Sealed type '{0}' permits no subtype. Declare a subtype that extends it, or remove 'sealed'.";
    /// A permitted subtype of a sealed type is neither `final`, `sealed` nor
    /// `non-sealed`.
    PermittedSubtypeNotClosed = "J14018" => javac["non.sealed.sealed.or.final.expected", "non.sealed.or.sealed.expected"], "'{0}' extends a sealed type, so it must be declared 'final', 'sealed' or 'non-sealed'.";

    // Annotations
    // ════════════════════════════════════════════════════════════
    /// `@X` is used where `X` resolves to a non-annotation type.
    NotAnAnnotationType = "J15005" => javac["prob.found.req"], "'{0}' is not an annotation interface. Use an '@interface' type.";
    /// An annotation element's type cycles back to the annotation type.
    CyclicAnnotationElement = "J15001" => javac["cyclic.annotation.element"], "The type of element '{0}' is cyclic. An annotation element cannot have its own (or a mutually-referencing) annotation type.";
    /// An `@interface` element declares parameters, type parameters, or throws.
    InvalidAnnotationElementShape = "J15007" => javac["intf.annotation.members.cant.have.params", "intf.annotation.members.cant.have.type.params", "throws.not.allowed.in.intf.annotation"], "Annotation elements cannot declare formal parameters, type parameters, or 'throws'. Declare '{0}()' with no parameters.";
    /// An annotation on a package declaration outside `package-info.java` (JLS 7.4.1).
    PackageAnnotationOutsidePackageInfo = "J15008" => javac["pkg.annotations.sb.in.package-info.java"], "A package declaration may be annotated only in 'package-info.java'. Move the annotation there.";
    /// An annotation interface declared inside a block (JLS 14.3).
    LocalAnnotationInterface = "J15009" => javac["annotation.decl.not.allowed.here"], "An annotation interface cannot be declared locally. Declare it as a member or top-level type.";
    /// An annotation interface with type parameters (JLS 9.6).
    AnnotationInterfaceTypeParameters = "J15010" => javac["intf.annotation.cant.have.type.params"], "An annotation interface cannot have type parameters. Remove them.";
    /// `@FunctionalInterface` on a type that is no functional interface
    /// (JLS 9.6.4.9).
    InvalidFunctionalInterfaceAnnotation = "J15011" => javac["bad.functional.intf.anno.1"], "'{0}' is annotated '@FunctionalInterface' but is no functional interface. Give the interface exactly one abstract method, or remove the annotation.";
    /// One annotation element given two values in one annotation (JLS 9.7.1).
    DuplicateAnnotationMemberValue = "J15012" => javac["duplicate.annotation.member.value"], "Element '{0}' is given a value twice in this annotation. Keep one.";
    /// One element kind listed twice in `@Target` (JLS 9.6.4.1).
    RepeatedAnnotationTarget = "J15013" => javac["repeated.annotation.target"], "'{0}' is listed twice in '@Target'. Remove the repetition.";
    /// An annotation element whose type is no primitive, `String`, `Class`,
    /// enum, annotation or array of one of these (JLS 9.6.1).
    InvalidAnnotationMemberType = "J15014" => javac["invalid.annotation.member.type"], "Element '{0}' has a type an annotation element cannot have. Use a primitive, 'String', 'Class', an enum, an annotation or a one-dimensional array of one.";
    /// An annotation element named like a public method of `Object` or
    /// `Annotation` (JLS 9.6.1).
    AnnotationMemberClash = "J15015" => javac["intf.annotation.member.clash"], "Element '{0}' clashes with '{0}()' of '{1}'. Rename the element.";
    JMissingDeprecatedAnnotation = "J15016" => javac["missing.deprecated.annotation"], "This declaration's doc comment has the '@deprecated' tag but the declaration has no '@Deprecated' annotation. Add the annotation.", level = Warning, lint = "dep-ann";
    /// An annotation use omits a required element that has no default value.
    AnnotationMissingElementValue = "J15003" => javac["annotation.missing.default.value", "annotation.missing.default.value.1"], "Annotation '@{0}' gives no value for '{1}', which has no default. Give each listed element a value, or declare a default for it.";
    /// An annotation element value has a type incompatible with the element.
    AnnotationValueWrongType = "J15004" => javac["prob.found.req", "annotation.not.valid.for.type"], "Annotation value for '{0}' must be '{1}'. Provide a constant of the element type.";
    /// An annotation is used on a declaration kind its `@Target` forbids.
    AnnotationNotApplicable = "J15002" => javac["annotation.type.not.applicable"], "Annotation '@{0}' is not applicable to this kind of declaration. Apply it only to the targets allowed by its '@Target'.";
    /// An annotation is repeated on one element but its type is not `@Repeatable`.
    InvalidRepeatableAnnotation = "J15006" => javac["duplicate.annotation.missing.container", "duplicate.annotation.invalid.repeated"], "'@{0}' is not repeatable here. Declare it '@Repeatable' with a matching container annotation, or remove the duplicate.";
    /// A `@Repeatable` annotation interface whose containing annotation
    /// interface declares no `value()` element (JLS 9.6.3).
    RepeatableContainerWithoutValue = "J15019" => javac["invalid.repeatable.annotation.no.value"], "Containing annotation interface '{0}' declares no 'value()' element. Declare '{1}[] value()' in '{0}'.";
    /// A containing annotation interface whose `value()` element doesn't
    /// return an array of the repeatable annotation interface (JLS 9.6.3).
    RepeatableContainerValueType = "J15020" => javac["invalid.repeatable.annotation.value.return"], "Element 'value()' of containing annotation interface '{0}' must return '{1}[]'. Change its return type.";
    /// A containing annotation interface with an element besides `value()`
    /// that has no default (JLS 9.6.3).
    RepeatableContainerElementWithoutDefault = "J15021" => javac["invalid.repeatable.annotation.elem.nondefault"], "Element '{1}()' of containing annotation interface '{0}' has no default value. Give it a default, or remove it.";
    /// A containing annotation interface retained for less time than the
    /// annotation interface it contains (JLS 9.6.3).
    RepeatableContainerRetention = "J15022" => javac["invalid.repeatable.annotation.retention"], "Containing annotation interface '{0}' has retention {1}, shorter than the {3} retention of '{2}'. Give '{0}' at least the retention of '{2}'.";
    /// A containing annotation interface applicable to a kind of program
    /// element its repeatable annotation interface isn't (JLS 9.6.3).
    RepeatableContainerTarget = "J15023" => javac["invalid.repeatable.annotation.incompatible.target"], "Containing annotation interface '{0}' applies to more kinds of program element than '{1}'. Narrow the '@Target' of '{0}'.";
    /// A `@Documented` repeatable annotation interface whose containing
    /// annotation interface isn't `@Documented` (JLS 9.6.3).
    RepeatableContainerNotDocumented = "J15024" => javac["invalid.repeatable.annotation.not.documented"], "Containing annotation interface '{0}' is not '@Documented' though '{1}' is. Annotate '{0}' '@Documented'.";
    /// An `@Inherited` repeatable annotation interface whose containing
    /// annotation interface isn't `@Inherited` (JLS 9.6.3).
    RepeatableContainerNotInherited = "J15025" => javac["invalid.repeatable.annotation.not.inherited"], "Containing annotation interface '{0}' is not '@Inherited' though '{1}' is. Annotate '{0}' '@Inherited'.";
    /// A repeated annotation beside an explicit annotation of its containing
    /// annotation interface (JLS 9.7.5).
    RepeatedAnnotationWithContainer = "J15026" => javac["invalid.repeatable.annotation.repeated.and.container.present"], "'@{0}' is written here although the repeated annotations it contains are too. Keep the repeated annotations, or the container alone.";
    /// A repeated annotation where its containing annotation interface isn't
    /// applicable (JLS 9.7.5).
    RepeatableContainerNotApplicable = "J15027" => javac["invalid.repeatable.annotation.not.applicable", "invalid.repeatable.annotation.not.applicable.in.context"], "'@{0}' is repeated where its containing annotation interface '{1}' is not applicable. Widen the '@Target' of '{1}', or don't repeat '@{0}'.";
    /// An annotation element value of a primitive or `String` element that
    /// isn't a constant expression (JLS 9.7.1).
    NonConstantAnnotationValue = "J15028" => javac["attribute.value.must.be.constant"], "The value of element '{0}' must be a constant expression. Use a literal or a constant variable.";
    /// An annotation element value that isn't an expression an annotation
    /// can hold, such as a method call or a lambda (JLS 9.7.1).
    AnnotationValueNotAllowed = "J15029" => javac["expression.not.allowable.as.annotation.value"], "This expression can't be an annotation element value. Use a constant expression, a class literal, an enum constant or an annotation.";
    /// A `Class` element given a value that is no class literal (JLS 9.7.1).
    AnnotationValueNotClassLiteral = "J15030" => javac["annotation.value.must.be.class.literal"], "The value of element '{0}' must be a class literal, such as 'String.class'.";
    /// An enum element given a value that is no enum constant (JLS 9.7.1).
    AnnotationValueNotEnumConstant = "J15031" => javac["enum.annotation.must.be.enum.constant"], "The value of element '{0}' must be an enum constant of '{1}'. Name the constant itself.";
    /// An annotation-typed element given a value that is no annotation
    /// (JLS 9.7.1).
    AnnotationValueNotAnnotation = "J15032" => javac["annotation.value.must.be.annotation"], "The value of element '{0}' must be an annotation '@{1}(...)'.";
    /// An array creation expression as an annotation element value
    /// (JLS 9.7.1).
    ArrayCreationInAnnotation = "J15033" => javac["new.not.allowed.in.annotation"], "'new' is not allowed in an annotation. Write the elements in braces, as '{ ... }'.";
    /// An array value for an element whose type isn't an array (JLS 9.7.1).
    AnnotationArrayForNonArrayElement = "J15034" => javac["annotation.value.not.allowable.type"], "Element '{0}' is not an array, so it takes a single value, not an array.";
    /// An annotation names an element its annotation interface doesn't
    /// declare (JLS 9.7.1).
    UnknownAnnotationElement = "J15035" => javac["cant.resolve.location.args", "no.annotation.member"], "Annotation interface '{1}' declares no element '{0}'. Use one of its elements.";
    /// An annotation interface declared with an `extends` clause (JLS 9.6).
    AnnotationInterfaceExtends = "J15036" => javac["cant.extend.intf.annotation"], "An annotation interface cannot extend another interface. Remove the 'extends' clause.";
    /// A `default` value on a method of an interface or class that is no
    /// annotation interface (JLS 9.6.2).
    DefaultValueOutsideAnnotationInterface = "J15037" => javac["default.allowed.in.intf.annotation.member"], "Only an annotation interface element can declare a default value. Remove 'default ...', or declare an '@interface'.";
    /// An annotation on a record pattern (JLS 14.30.1).
    AnnotatedRecordPattern = "J15038" => javac["record.patterns.annotations.not.allowed"], "A record pattern cannot be annotated. Remove the annotation.", stage = Parser;
    /// `@SafeVarargs` on a method or constructor with no varargs parameter.
    SafeVarargsOnNonVarargs = "J15039" => javac["varargs.invalid.trustme.anno"], "'@SafeVarargs' is not allowed on a method or constructor without a varargs parameter. Remove it.";
    /// `@SafeVarargs` on a varargs method that can be overridden.
    SafeVarargsOnOverridableMethod = "J15043" => javac["varargs.invalid.trustme.anno"], "'@SafeVarargs' is not allowed on a varargs method that can be overridden. Make the method static, final or private, or remove the annotation.";
    /// `@SafeVarargs` on a record component.
    SafeVarargsOnRecordComponent = "J15044" => javac["varargs.invalid.trustme.anno"], "'@SafeVarargs' is not allowed on a record component, whose accessor takes no varargs. Remove it.";
    /// An annotation in a type context whose annotation interface isn't
    /// applicable in type contexts (JLS 9.7.4).
    TypeAnnotationNotApplicable = "J15040" => javac["annotation.type.not.applicable.to.type"], "Annotation '@{0}' is not applicable in a type context. Add 'ElementType.TYPE_USE' to its '@Target', or move it onto a declaration.";
    /// A type annotation on a type name qualified by a type, where it would
    /// annotate the qualifier's scoping (JLS 9.7.4).
    InadmissibleTypeAnnotation = "J15041" => javac["type.annotation.inadmissible"], "A type annotation cannot annotate '{0}' here, because '{0}' only qualifies '{1}'. Write the annotation right before '{1}', as '{0}.@A {1}'.";
    /// A comma that starts an annotation's array initializer with no
    /// element before it (JLS 9.7.1).
    MissingAnnotationArrayElement = "J15042" => javac["annotation.missing.element.value"], "An element value is missing after the opening ','. Remove the comma, or write a value before it.";

    // Reachability & Returns
    // ════════════════════════════════════════════════════════════
    /// A statement can never be executed on any path (Java error).
    UnreachableStatement = "J20001" => javac["unreachable.stmt"], "Unreachable statement. Remove the dead code, or fix the control flow that makes it unreachable.",
        tag = Unnecessary;
    /// An instance or static initializer block can never complete normally.
    InitializerCannotCompleteNormally = "J20002" => javac["initializer.must.be.able.to.complete.normally"], "This initializer block cannot complete normally. Remove the always-throwing or infinite-loop path so control can reach its end.";
    /// A switch-expression arm can complete normally without yielding a value.
    SwitchExpressionCompletesNormally = "J20006" => javac["rule.completes.normally", "switch.expression.completes.normally"], "Control can reach the end of this switch-expression arm without providing a value. Every path of a switch-expression arm must 'yield' a value or throw.";
    /// A switch expression has no arm that yields a value (every arm throws).
    SwitchExpressionNoResultExpressions = "J20007" => javac["switch.expression.no.result.expressions"], "This switch expression has no result value — every arm throws. Make at least one arm 'yield' a value.";

    // Definite Assignment & Finality
    // ════════════════════════════════════════════════════════════
    /// A local is read before it is definitely assigned on every path.
    VariableMightNotBeInitialized = "J21001" => javac["var.might.not.have.been.initialized"], "Variable '{0}' might not have been initialized. Ensure it is assigned on every path before it is read.";
    /// A second assignment to a `final` that may already be assigned on a path.
    FinalVariableMightAlreadyBeAssigned = "J21002" => javac["var.might.already.be.assigned"], "Variable '{0}' might already have been assigned. A 'final' variable can be assigned only once.";
    /// An assignment to a `final` local appears inside a loop.
    FinalVariableAssignedInLoop = "J21003" => javac["var.might.be.assigned.in.loop"], "Variable '{0}' might be assigned more than once — its assignment is inside a loop. A 'final' variable can be assigned only once.";
    /// A blank `final` field is left unassigned by the synthesized default constructor.
    FinalFieldNotInitializedInDefaultConstructor = "J21004" => javac["var.not.initialized.in.default.constructor"], "Final field '{0}' is not initialized by the default constructor. Add a field initializer, or declare a constructor that assigns it.";
    /// An assignment to a `final` parameter.
    FinalParameterAssignment = "J21005" => javac["final.parameter.may.not.be.assigned"], "Final parameter '{0}' cannot be assigned. Remove 'final', or copy it into a local variable.";
    /// A reassignment of a `final` local variable (single-assignment target).
    AssignmentToFinal = "J21006" => javac["cant.assign.val.to.var", "multicatch.parameter.may.not.be.assigned"], "Cannot assign to final variable '{0}'. Remove 'final', or assign only once at initialization.";
    /// A local captured by a lambda is reassigned, so it is not effectively final.
    /// A `case` guard assigns a variable it doesn't declare.
    GuardAssignsOuterVariable = "J21008" => javac["cannot.assign.not.declared.guard"], "This guard assigns '{0}', which it doesn't declare. A guard may assign only its own variables; move the assignment into the case body.", stage = Flow;
    /// An assignment to a try-with-resources resource variable.
    TryResourceAssignment = "J21009" => javac["try.resource.may.not.be.assigned"], "Resource '{0}' of a try-with-resources statement is implicitly final and can't be assigned. Declare another variable for the new value.";
    /// A try-with-resources resource names a variable that is not effectively final.
    TryResourceNotEffectivelyFinal = "J21010" => javac["try.with.resources.expr.effectively.final.var"], "Variable '{0}' is used as a try-with-resources resource, so it must be final or effectively final. Stop reassigning it, or declare the resource in the 'try'.";
    NonEffectivelyFinalCapture = "J21007" => javac["cant.ref.non.effectively.final.var"], "Local variable '{0}' referenced from {1} must be final or effectively final. Avoid reassigning it, or copy it into a final local.";
    /// A value-returning method can complete normally without returning.
    MissingReturnStatement = "J20003" => javac["missing.ret.stmt"], "Missing return statement — not all paths return a value. Add a 'return' on every path, or an 'else' branch.";
    /// A bare `return;` appears in a value-returning method.
    MissingReturnValue = "J20004" => javac["prob.found.req"], "Missing return value — this method must return a '{0}'. Provide a value, e.g. 'return 0;'.";
    /// A `return expr;` appears in a `void` method or constructor.
    UnexpectedReturnValue = "J20005" => javac["prob.found.req(unexpected.ret.val)"], "Unexpected return value — a 'void' method cannot return a value. Use 'return;', or change the return type.";

    // Exhaustiveness
    // ════════════════════════════════════════════════════════════
    /// A switch expression over an enum/sealed type lacks total coverage.
    NonExhaustiveSwitchExpression = "J22001" => javac["not.exhaustive"], "This switch expression does not cover all possible values. Add the missing cases, or a 'default'.";
    /// A pattern- or `null`-using switch statement is not exhaustive.
    NonExhaustiveSwitchStatement = "J22002" => javac["not.exhaustive.statement"], "This switch statement does not cover all possible values. Add the missing cases, or a 'default'.";
    /// A case label is dominated by an earlier, more general case.
    PatternDominated = "J22003" => javac["pattern.dominated"], "This case label is dominated by an earlier case and can never match. Reorder the cases, most specific first.";
    /// A case label names a value an earlier label of the same switch names.
    DuplicateCaseLabel = "J22004" => javac["duplicate.case.label"], "Duplicate case label: an earlier case of this switch already has this value. Remove one of the labels, or give it a different value.";
    /// A switch has a second `default` label.
    DuplicateDefaultLabel = "J22005" => javac["duplicate.default.label"], "This switch already has a 'default' label. Remove one of them.";
    /// A second unconditional pattern in one switch.
    DuplicateUnconditionalPattern = "J22006" => javac["duplicate.unconditional.pattern"], "An earlier pattern of this switch already matches every value of the selector, so this one never matches. Remove one of them.";
    /// An unconditional pattern and a `default` in one switch.
    UnconditionalPatternAndDefault = "J22007" => javac["unconditional.pattern.and.default"], "This switch has both a 'default' and a pattern that matches every value of the selector, so one of them never matches. Remove one of them.";
    /// A guard that is the constant `false`.
    FalseConstantGuard = "J22008" => javac["guard.has.constant.expression.false"], "This guard is the constant 'false', so the case never matches. Remove the case, or fix the guard.";
    /// A statement group falls through into a pattern that declares variables.
    FallthroughToPattern = "J22009" => javac["flows.through.to.pattern"], "Control can fall into this pattern from the group before it, where its pattern variables have no value. End that group with 'break', or remove the variables.";
    /// A pattern that declares variables falls through into the next label.
    FallthroughFromPattern = "J22010" => javac["flows.through.from.pattern"], "This pattern declares variables, but control falls from it into the next label, where they have no value. Give the case its own statements, or remove the variables.";
    /// A case label list mixes `null`, constants and patterns in a way the language forbids.
    InvalidCaseLabelCombination = "J22011" => javac["invalid.case.label.combination"], "This label can't share a case with the labels before it. A case may combine constants, patterns, or 'null' with 'default', but not mix them.";
    /// A non-constant label in a switch whose selector is no enum, `String` or integral type.
    PatternOrEnumConstantRequired = "J22012" => javac["pattern.or.enum.req"], "This case label is no constant, enum constant or pattern. Use a constant, an enum constant, or a type pattern.";
    /// A constant label of a switch whose selector type no constant label fits.
    CaseConstantIncompatibleWithSelector = "J22013" => javac["constant.label.not.compatible"], "A constant label of type '{0}' can't match a selector of type '{1}'. Use a type pattern, or switch over a primitive, its box, 'String' or an enum.";
    /// A qualified enum constant label below Java 21.
    QualifiedEnumCaseLabel = "J22014" => javac["enum.label.must.be.unqualified.enum"], "Before Java 21, an enum case label must be the constant's simple name. Drop the qualifier, or compile for Java 21 or later.";
    /// A label of an enum switch that names no constant of the enum.
    EnumCaseLabelNotConstant = "J22015" => javac["enum.label.must.be.enum.constant"], "A case label of a switch over an enum must name one of its constants. Use the constant's name.";
    /// A switch expression with no case at all.
    EmptySwitchExpression = "J22016" => javac["switch.expression.empty"], "This switch expression has no cases, so it has no value. Add the cases it needs.";
    /// A non-constant label of a switch over an integral type or `String`.
    /// A `default` label after unguarded `true` and `false` labels, which
    /// cover a `boolean` selector already (JLS 14.11.1).
    DefaultAndBothBooleanValues = "J22018" => javac["default.and.both.boolean.values"], "The 'true' and 'false' labels before this 'default' cover every value of the 'boolean' selector, so it never matches. Remove the 'default'.";
    /// An unconditional `boolean` pattern after unguarded `true` and `false`
    /// labels, which cover a `boolean` selector already (JLS 14.11.1).
    UnconditionalPatternAndBothBooleanValues = "J22019" => javac["unconditional.pattern.and.both.boolean.values"], "The 'true' and 'false' labels before this pattern cover every value of the 'boolean' selector, so it never matches. Remove the pattern.";
    NonConstantCaseLabel = "J22017" => javac["const.expr.req", "string.const.req"], "A case label of a switch over '{0}' must be a constant expression. Use a literal or a 'static final' constant.";

    /// An override declares a checked exception the overridden method does not.
    OverrideThrowsBroaderChecked = "J13006" => javac["override.meth.doesnt.throw"], "Overridden method does not throw '{0}'. An override may not add checked exceptions — remove it, or catch internally.";

    // Exceptions
    // ════════════════════════════════════════════════════════════
    /// A later `catch` clause's type is a subtype of an earlier clause's type.
    ExceptionAlreadyCaught = "J23004" => javac["except.already.caught"], "Exception '{0}' is already caught by an earlier clause. Reorder the catches (most specific first), or remove the redundant one.";
    /// A superclass constructor throws a checked exception the default
    /// constructor cannot declare.
    UnreportedExceptionDefaultConstructor = "J23002" => javac["unreported.exception.default.constructor"], "The default constructor of '{0}' cannot throw '{1}' inherited from the superclass constructor. Declare an explicit constructor that handles or declares it.";
    /// A checked exception escapes a method without a `catch` or a `throws`.
    UnreportedCheckedException = "J23001" => javac["unreported.exception.need.to.catch.or.throw"], "Unreported exception '{0}' must be caught or declared. Add it to the method's 'throws' clause, or wrap the call in try/catch.", stage = Flow;
    /// A `catch` clause names a checked exception the try body cannot throw.
    ExceptionNeverThrownInTry = "J23003" => javac["except.never.thrown.in.try"], "Exception '{0}' is never thrown in the try body. Remove the catch clause, or throw the exception.", stage = Flow;
    /// A try-with-resources resource's implicit `close()` throws an unhandled
    /// checked exception.
    UncheckedAssignment = "J09011" => javac["unchecked.assign", "prob.found.req"], "This assigns a raw value to a parameterized type, an unchecked conversion. Give the value its type arguments.", level = Warning, lint = "unchecked" mandatory, default = off;
    UncheckedCast = "J09012" => javac["prob.found.req", "unchecked.cast.to.type"], "This cast to a parameterized type can't be checked at run time. Check the elements, or cast to a wildcard type.", level = Warning, lint = "unchecked" mandatory, default = off;
    UncheckedCallOnRawType = "J09013" => javac["unchecked.call.mbr.of.raw.type"], "This calls a generic method through a raw type, so its arguments aren't checked. Give the receiver its type arguments.", level = Warning, lint = "unchecked" mandatory, default = off;
    UnsafeVarargsParameterUse = "J09014" => javac["varargs.unsafe.use.varargs.param"], "This '@SafeVarargs' method hands on its varargs array '{0}' as another type, which can pollute the heap. Pass a copy of the elements instead.", level = Warning, lint = "varargs", default = off;
    PossibleHeapPollutionVarargs = "J09015" => javac["unchecked.varargs.non.reifiable.type"], "This varargs parameter has a non-reifiable element type, so callers may pollute the heap. Add '@SafeVarargs' if the method is safe.", level = Warning, lint = "unchecked" mandatory, default = off;
    UncheckedGenericArrayCreation = "J09016" => javac["unchecked.generic.array.creation"], "This varargs call creates an array of the non-reifiable type '{0}', which can pollute the heap. Pass the elements as an array, or mark the method '@SafeVarargs' if it's safe.", level = Warning, lint = "unchecked" mandatory, default = off;
    UncheckedMethodInvocation = "J09017" => javac["unchecked.meth.invocation.applied"], "This call to '{0}' applies only by an unchecked conversion of an argument, so its result type is erased. Give the argument its type arguments.", level = Warning, lint = "unchecked" mandatory, default = off;
    /// An assignment to a field of a raw type whose declared type names a
    /// type variable of its class, which the erasure leaves unchecked (JLS
    /// 4.8).
    UncheckedAssignToField = "J09021" => javac["unchecked.assign.to.var"], "This assigns field '{0}' of raw '{1}', whose type names its class's type variable, so the value isn't checked. Give the receiver its type arguments.", level = Warning, lint = "unchecked" mandatory, default = off;
    TrailingWhitespaceInTextBlock = "J00031" => javac["trailing.white.space.will.be.removed"], "This text block has whitespace at the end of a line, which is removed. Remove it, or escape it with '\\s'.", level = Warning, lint = "text-blocks", default = off, stage = Parser;
    InconsistentTextBlockIndentation = "J00032" => javac["inconsistent.white.space.indentation"], "This text block's lines indent with different whitespace characters. Indent every line with the same mix.", level = Warning, lint = "text-blocks", default = off, stage = Parser;
    IneffectiveDeprecatedAnnotation = "J15017" => javac["deprecated.annotation.has.no.effect"], "'@Deprecated' has no effect on a {0}. Remove it.", level = Warning, tag = Unnecessary, lint = "deprecation" mandatory, default = off;
    RedundantSafeVarargs = "J15018" => javac["varargs.redundant.trustme.anno"], "'@SafeVarargs' is redundant here: the varargs element type is reifiable. Remove it.", level = Warning, tag = Unnecessary, lint = "varargs", default = off;
    RawTypeUse = "J09010" => javac["raw.class.use"], "Generic type '{0}' is used raw, without type arguments. Give its type arguments, or '<?>' when any will do.", level = Warning, lint = "rawtypes", default = off;
    MissingExplicitConstructor = "J24010" => javac["missing-explicit-ctor"], "Class '{0}' in exported package '{1}' declares no constructor, so its default constructor is API of module '{2}'. Declare the constructor explicitly.", level = Warning, lint = "missing-explicit-ctor", default = off;
    /// A field is read through a qualified name by an initializer that runs
    /// before its declaration, which javac reports only under a hidden option.
    QualifiedForwardReference = "J24012" => javac["forward.ref"], "'{0}' is read through a qualified name by an initializer that runs before its declaration, so it still has its default value here. Reorder the declarations, or read it later.", level = Warning, lint = "-XDuseBeforeDeclarationWarning", default = off;
    /// A field is read through a qualified name by its own initializer, which
    /// javac reports only under a hidden option.
    QualifiedSelfReference = "J24015" => javac["self.ref"], "'{0}' is read through a qualified name by its own initializer, so it still has its default value here. Remove the read.", level = Warning, lint = "-XDuseBeforeDeclarationWarning", default = off;
    PossibleThisEscape = "J24011" => javac["possible.this.escape", "possible.this.escape.location"], "This can hand 'this' to code a subclass supplies before the subclass is initialized. During construction call only private, static or final methods, and pass 'this' out once it is done.", level = Warning, lint = "this-escape", default = off;
    AuxiliaryClassUse = "J04007" => javac["auxiliary.class.accessed.from.outside.of.its.source.file"], "Class '{0}' is declared in '{1}', a file of another name, so a compiler looking for it by name can't find it. Move it to its own file.", level = Warning, lint = "auxiliaryclass", default = off;
    /// An overriding method declares an array parameter where the overridden
    /// method declares varargs, dropping the `...`.
    OverrideDropsVarargs = "J13017" => javac["override.varargs.extra"], "'{0}' overrides a method that takes a variable number of arguments, but its parameter lacks the '...'. Declare the parameter with '...' as the overridden method does.", level = Warning, lint = "overrides", default = off;
    /// An overriding method declares varargs where the overridden method
    /// declares an array parameter, adding a `...`.
    OverrideAddsVarargs = "J13025" => javac["override.varargs.missing"], "'{0}' overrides a method that takes an array, but its parameter adds a '...'. Declare the parameter as an array as the overridden method does.", level = Warning, lint = "overrides", default = off;
    EqualsWithoutHashCode = "J13016" => javac["override.equals.but.not.hashcode"], "This class overrides 'equals' but not 'hashCode', so equal instances can hash differently. Override 'hashCode' too.", level = Warning, lint = "overrides", default = off;
    /// An override's return type is return-type-substitutable for the
    /// overridden method's only through an unchecked conversion (JLS 8.4.8.3).
    UncheckedOverrideReturn = "J13018" => javac["override.unchecked.ret"], "'{0}' returns a type that matches the overridden method's return type only by an unchecked conversion. Give the return type its type arguments, or declare the overridden method's type parameters.", level = Warning, lint = "unchecked" mandatory, default = off;
    ExplicitCloseOfTryResource = "J32003" => javac["try.explicit.close.call"], "This resource is closed explicitly inside the try-with-resources that already closes it. Remove the call.", level = Warning, lint = "try", default = off, suppress = [Eclipse: "resource"];
    UnusedTryResource = "J32004" => javac["try.resource.not.referenced"], "Resource '{0}' is never referenced in its try-with-resources. Use it, or name it '_'.", level = Warning, lint = "try", default = off, suppress = [Eclipse: "resource"];
    DanglingDocComment = "J32005" => javac["dangling.doc.comment"], "This documentation comment documents no declaration. Move it before one, or make it a plain comment.", level = Warning, lint = "dangling-doc-comments", default = off;
    // Java documentation comment syntax (J28xxx, theme 28): javac reports
    // each one only under `-Xdoclint` (SPC-1828).
    DocBadEntity = "J28001" => javac["dc.bad.entity"], "This '&' starts no HTML entity. Write '&amp;' for an ampersand, or complete the entity, as in '&lt;'.", lint = "-Xdoclint", default = off, doclint = "syntax";
    DocBadInlineTag = "J28002" => javac["dc.bad.inline.tag"], "This tag is an inline tag, which can't start a block tag. Write it inside braces, as in '{@code text}'.", lint = "-Xdoclint", default = off, doclint = "syntax";
    DocGtExpected = "J28003" => javac["dc.gt.expected"], "A type parameter's '@param' name needs its closing '>'. Write '@param <T>'.", lint = "-Xdoclint", default = off, doclint = "syntax";
    DocIdentifierExpected = "J28004" => javac["dc.identifier.expected"], "This tag needs a name here. Write the name of the parameter or the field it documents.", lint = "-Xdoclint", default = off, doclint = "syntax";
    DocInvalidHtml = "J28005" => javac["dc.invalid.html"], "This '<!' starts no HTML comment, doctype or closed CDATA section. Complete it, or write '&lt;' for a literal '<'.", lint = "-Xdoclint", default = off, doclint = "syntax";
    DocMalformedHtml = "J28006" => javac["dc.malformed.html"], "This '<' starts no well-formed HTML tag. Complete the tag, or write '&lt;' for a literal '<'.", lint = "-Xdoclint", default = off, doclint = "syntax";
    DocMissingSemicolon = "J28007" => javac["dc.missing.semicolon"], "This HTML entity has no closing ';'. Add it, as in '&lt;'.", lint = "-Xdoclint", default = off, doclint = "syntax";
    DocNoContent = "J28008" => javac["dc.no.content"], "This tag needs content here. Add it, or remove the tag.", lint = "-Xdoclint", default = off, doclint = "syntax";
    DocNoTagName = "J28009" => javac["dc.no.tag.name"], "This '@' starts a tag but no tag name follows. Add the name, or write '&#64;' for a literal '@'.", lint = "-Xdoclint", default = off, doclint = "syntax";
    DocNoTitle = "J28010" => javac["dc.no.title"], "This '@spec' tag gives a URL but no title. Add the title after the URL.", lint = "-Xdoclint", default = off, doclint = "syntax";
    DocNoUrl = "J28011" => javac["dc.no.url"], "This '@spec' tag gives no URL. Add the URL and a title.", lint = "-Xdoclint", default = off, doclint = "syntax";
    DocRefAnnotationsNotAllowed = "J28012" => javac["dc.ref.annotations.not.allowed"], "A reference's parameter types can't carry annotations. Remove the annotation.", lint = "-Xdoclint", default = off, doclint = "syntax";
    DocRefBadParens = "J28013" => javac["dc.ref.bad.parens"], "Text follows this reference's parameter list. End the reference at its ')'.", lint = "-Xdoclint", default = off, doclint = "syntax";
    DocRefSyntaxError = "J28014" => javac["dc.ref.syntax.error"], "This reference is malformed. Write it as 'package.Class#member(Type, ...)'.", lint = "-Xdoclint", default = off, doclint = "syntax";
    DocRefUnexpectedInput = "J28015" => javac["dc.ref.unexpected.input"], "This reference holds text that belongs to no reference here. Remove it, or write the reference as 'package.Class#member(Type, ...)'.", lint = "-Xdoclint", default = off, doclint = "syntax";
    DocUnexpectedContent = "J28016" => javac["dc.unexpected.content"], "This tag takes no such content here. Remove the text, or fix the tag.", lint = "-Xdoclint", default = off, doclint = "syntax";
    DocUnterminatedInlineTag = "J28017" => javac["dc.unterminated.inline.tag"], "This inline tag has no closing '}'. Close it.", lint = "-Xdoclint", default = off, doclint = "syntax";
    DocUnterminatedSignature = "J28018" => javac["dc.unterminated.signature"], "This reference's '(' or '<' is never closed. Close it.", lint = "-Xdoclint", default = off, doclint = "syntax";
    DocMissingComment = "J28019" => javac["dc.missing.comment"], "This declaration has no documentation comment. Add one.", level = Warning, lint = "-Xdoclint", default = off, doclint = "missing";
    DocDefaultConstructor = "J28020" => javac["dc.default.constructor"], "This class's default constructor has no documentation comment. Declare the constructor and document it.", level = Warning, lint = "-Xdoclint", default = off, doclint = "missing";
    DocEmptyMainDescription = "J28021" => javac["dc.empty.main.description"], "This documentation comment has tags but no main description. Describe the declaration before the first tag.", level = Warning, lint = "-Xdoclint", default = off, doclint = "missing";
    DocMissingParam = "J28022" => javac["dc.missing.param"], "No '@param' documents '{0}'. Add one.", level = Warning, lint = "-Xdoclint", default = off, doclint = "missing";
    UnresolvedDocReference = "J28023" => javac["dc.ref.not.found"], "This reference names no type, member or package in scope here. Fix the name, or import or qualify the type.", lint = "-Xdoclint", default = off, doclint = "reference";
    DocParamNamesNoParameter = "J28024" => javac["dc.param.name.not.found"], "This '@param' names no parameter of the declaration. Write the name of one of its parameters or type parameters, or remove the tag.", lint = "-Xdoclint", default = off, doclint = "reference";
    ThrowsTagForUndeclaredException = "J28025" => javac["dc.exception.not.thrown"], "The declaration doesn't throw '{0}'. Add it to the 'throws' clause, or remove the tag.", lint = "-Xdoclint", default = off, doclint = "reference";
    DocValueTagInvalid = "J28026" => javac["dc.value.not.a.constant", "dc.value.bad.format", "dc.value.not.allowed.here"], "This '{@value}' can't show a value. Name a constant field, and give a format with one '%' conversion.", lint = "-Xdoclint", default = off, doclint = "reference";
    DocParamInvalid = "J28027" => javac["dc.invalid.param"], "This declaration takes no such '@param'. Remove the tag.", lint = "-Xdoclint", default = off, doclint = "reference";
    DocReturnInvalid = "J28028" => javac["dc.invalid.return"], "This declaration returns no value, so it takes no '@return'. Remove the tag.", lint = "-Xdoclint", default = off, doclint = "reference";
    DocThrowsInvalid = "J28029" => javac["dc.invalid.throws"], "'@throws' documents an exception that a method or constructor throws. Name a 'Throwable' type there, or remove the tag.", lint = "-Xdoclint", default = off, doclint = "reference";
    DocProvidesInvalid = "J28030" => javac["dc.invalid.provides"], "Only a module's comment takes '@provides'. Remove the tag.", lint = "-Xdoclint", default = off, doclint = "reference";
    DocUsesInvalid = "J28031" => javac["dc.invalid.uses"], "Only a module's comment takes '@uses'. Remove the tag.", lint = "-Xdoclint", default = off, doclint = "reference";
    DocServiceNotFound = "J28032" => javac["dc.service.not.found"], "This tag names no service type in scope here. Fix the name, or import or qualify the type.", lint = "-Xdoclint", default = off, doclint = "reference";
    DocRefInMissingModule = "J28033" => javac["dc.ref.in.missing.module"], "The module '{0}' of this reference can't be found. Fix the module name, or add the module to the build.", level = Warning, lint = "-Xdoclint", default = off, doclint = "reference";
    StaticAccessThroughInstance = "J07007" => javac["static.not.qualified.by.type"], "This static member is reached through an expression. Qualify it by its type instead.", level = Warning, lint = "static", default = off, suppress = [Eclipse: "static-access"];
    CompoundAssignmentNarrowing = "J08012" => javac["possible.loss.of.precision"], "This compound assignment converts '{0}' to '{1}', which can lose precision. Cast explicitly, or widen the variable.", level = Warning, lint = "lossy-conversions", default = off;
    RedundantCast = "J29002" => javac["redundant.cast"], "This cast to '{0}' is redundant: the expression already has that type. Remove it.", level = Warning, tag = Unnecessary, lint = "cast", default = off;
    /// A class instance creation whose explicit type arguments a diamond
    /// would infer from its assignment target (JLS 15.9.1), which javac
    /// reports under `-XDfind=diamond`.
    RedundantDiamondArguments = "J29003" => javac["diamond.redundant.args"], "These type arguments are the ones a diamond '<>' infers from the target. Write '<>' instead.", level = Warning, tag = Unnecessary, lint = "-XDfind=diamond", default = off;
    /// A local variable whose declared type is its initializer's own, which
    /// `var` would declare (JLS 14.4.1), which javac reports under
    /// `-XDfind=local`.
    RedundantLocalType = "J29004" => javac["local.redundant.type"], "This variable's type is its initializer's own. Declare it with 'var' instead.", level = Warning, tag = Unnecessary, lint = "-XDfind=local", default = off;
    /// An anonymous class that implements a functional interface with its
    /// one method alone, which a lambda can express (JLS 15.27), which javac
    /// reports under `-XDfind=lambda`.
    /// An invocation's explicit type arguments that inference infers from
    /// its arguments alike (JLS 18.5.1), which javac reports under
    /// `-XDfind=method`.
    RedundantMethodTypeArguments = "J29006" => javac["method.redundant.typeargs"], "These type arguments are the ones inference infers from the call's arguments. Remove them.", level = Warning, tag = Unnecessary, lint = "-XDfind=method", default = off;
    AnonymousClassCouldBeLambda = "J29005" => javac["potential.lambda.found"], "This anonymous class only implements the one method of functional interface '{0}'. Write a lambda instead.", level = Warning, lint = "-XDfind=lambda", default = off;
    EmptyIfBody = "J29001" => javac["empty.if"], "This 'if' controls only an empty statement, so the condition does nothing. Remove the ';' or the 'if'.", level = Warning, lint = "empty", default = off;
    ForRemovalApiUse = "J30001" => javac["has.been.deprecated.for.removal"], "'{0}' in '{1}' is deprecated and marked for removal. Move off it before it is removed.", level = Warning, tag = Deprecated, lint = "removal" mandatory;
    DivisionByConstantZero = "J32002" => javac["div.zero"], "This integer division by a constant zero throws ArithmeticException whenever it runs. Check the divisor.", level = Warning, lint = "divzero", default = off;
    /// A serializable lambda or method reference that uses a member of a
    /// platform package that isn't public, which deserialization can't
    /// reach.
    AccessToMemberFromSerializableLambda = "J31015" => javac["access.to.member.from.serializable.lambda"], "This serializable lambda uses '{0}', a member of a platform package that isn't public, which deserializing it may not reach. Use a public member, or make the lambda not serializable.", level = Warning, lint = "serial", default = off;
    /// A serializable anonymous class that uses a member that isn't public,
    /// which javac reports only under `-XDwarnOnAccessToMembers`.
    AccessToMemberFromSerializableElement = "J31016" => javac["access.to.member.from.serializable.element"], "This serializable class uses '{0}', which isn't public, so deserializing it may not reach it. Use a public member, or make the class not serializable.", level = Warning, lint = "-XDwarnOnAccessToMembers", default = off;
    MissingSerialVersionUid = "J31001" => javac["missing.SVUID"], "Serializable class '{0}' declares no 'serialVersionUID'. Add 'private static final long serialVersionUID'.", level = Warning, lint = "serial", default = off;
    InvalidSerialVersionUid = "J31002" => javac["improper.SVUID", "constant.SVUID", "long.SVUID"], "The 'serialVersionUID' of '{0}' must be a 'static final long' constant. Fix its modifiers, type or value.", level = Warning, lint = "serial", default = off;
    SerialMethodNotPrivate = "J31003" => javac["serial.method.not.private"], "Serialization calls '{0}' only when it is private. Declare it 'private'.", level = Warning, lint = "serial", default = off;
    SerialMethodNotInstance = "J31004" => javac["serial.method.static", "serial.concrete.instance.method"], "Serialization calls '{0}' only as a concrete instance method. Remove 'static' or 'abstract'.", level = Warning, lint = "serial", default = off;
    SerialMethodReturnType = "J31005" => javac["serial.method.unexpected.return.type"], "Serialization ignores '{0}' with this return type. Return 'void' from a stream method and 'Object' from 'writeReplace' or 'readResolve'.", level = Warning, lint = "serial", default = off;
    SerialMethodParameters = "J31006" => javac["serial.method.one.arg", "serial.method.no.args", "serial.method.parameter.type"], "Serialization ignores '{0}' with these parameters. Take one stream in 'writeObject' or 'readObject', and nothing in the others.", level = Warning, lint = "serial", default = off;
    IneffectiveSerialPersistentFields = "J31007" => javac["improper.SPF", "OSF.array.SPF", "SPF.null.init"], "Serialization ignores this 'serialPersistentFields'. Declare it a 'private static final ObjectStreamField[]' that isn't null.", level = Warning, lint = "serial", default = off;
    /// A serialization member an enum class never has called.
    IneffectiveSerialMemberInEnum = "J31008" => javac["ineffectual.serial.method.enum", "ineffectual.serial.field.enum", "ineffectual.extern.method.enum"], "Serialization ignores '{0}' in an enum class. Remove it.", level = Warning, tag = Unnecessary, lint = "serial", default = off;
    /// A serialization member a record class never has called.
    IneffectiveSerialMemberInRecord = "J31017" => javac["ineffectual.serial.method.record", "ineffectual.serial.field.record", "ineffectual.externalizable.method.record"], "Serialization ignores '{0}' in a record class. Remove it.", level = Warning, tag = Unnecessary, lint = "serial", default = off;
    /// A stream member an `Externalizable` class never has called.
    IneffectiveSerialMemberInExternalizable = "J31018" => javac["ineffectual.serial.method.externalizable", "ineffectual.serial.field.externalizable"], "Serialization ignores '{0}' in an Externalizable class. Remove it.", level = Warning, tag = Unnecessary, lint = "serial", default = off;
    /// A `serialPersistentFields` an interface never has read.
    IneffectiveSerialMemberInInterface = "J31019" => javac["ineffectual.serial.field.interface"], "Serialization ignores '{0}' in an interface. Remove it.", level = Warning, tag = Unnecessary, lint = "serial", default = off;
    /// A serialization method declares a checked exception serialization doesn't expect.
    SerialMethodUnexpectedException = "J31010" => javac["serial.method.unexpected.exception"], "Serialization calls '{0}' expecting it to throw only '{1}', not '{2}'. Remove the exception, or catch it inside the method.", level = Warning, lint = "serial", default = off;
    /// A serialization method declared non-private in a serializable interface.
    NonPrivateSerialMethodInInterface = "J31011" => javac["non.private.method.weaker.access"], "This interface declares '{0}' non-private, so no serializable class that implements it can declare it private, as serialization requires. Remove it from the interface.", level = Warning, lint = "serial", default = off;
    /// A default serialization method in a serializable interface.
    IneffectiveSerialDefaultMethod = "J31012" => javac["default.ineffective"], "Serialization never calls the default method '{0}' of an interface. Declare it in each class that needs it.", level = Warning, tag = Unnecessary, lint = "serial", default = off;
    /// A serializable class whose first non-serializable superclass has no accessible no-argument constructor.
    SerializableWithInaccessibleSuperConstructor = "J31013" => javac["serializable.missing.access.no.arg.ctor"], "Deserializing '{0}' needs a no-argument constructor of '{1}' it can access, and there is none. Add one that isn't private.", level = Warning, lint = "serial", default = off;
    /// An `Externalizable` class without a public no-argument constructor.
    ExternalizableWithoutPublicNoArgConstructor = "J31014" => javac["externalizable.missing.public.no.arg.ctor"], "Deserializing the Externalizable class '{0}' needs a public no-argument constructor, and it has none. Add one.", level = Warning, lint = "serial", default = off;
    NonSerializableInstanceField = "J31009" => javac["non.serializable.instance.field", "non.serializable.instance.field.array"], "This field of a serializable class has the type '{0}', which isn't serializable, so writing the object fails. Mark the field 'transient', or give it a serializable type.", level = Warning, lint = "serial", default = off;
    /// A type of the JDK's `jdk.unsupported` module named in a type position.
    InternalProprietaryApiUse = "J30003" => javac["sun.proprietary"], "'{0}' is internal proprietary API of the Java Development Kit and may be removed in a future release. Move to a supported API.", level = Warning, lint = "always" mandatory, suppress = [Eclipse: "restriction"];
    /// A call or method reference of a method the JDK marks restricted.
    RestrictedMethodUse = "J30004" => javac["restricted.method"], "'{0}.{1}' is a restricted method, which can crash the virtual machine or corrupt memory if misused. Grant native access to the module that calls it, and use it with care.", level = Warning, lint = "restricted", default = off, suppress = [Eclipse: "restriction"];
    /// A use of a class the compilation's `-profile` leaves out.
    NotInProfile = "J30005" => javac["not.in.profile"], "'{0}' is not in profile '{1}', which this compilation is limited to. Use a class of that profile, or compile for a larger one.";
    DeprecatedApiUse = "J30002" => javac["has.been.deprecated"], "'{0}' in '{1}' is deprecated. Move to its replacement.", level = Warning, tag = Deprecated, lint = "deprecation" mandatory, default = off;
    SynchronizedOnValueBasedClass = "J32001" => javac["attempt.to.synchronize.on.instance.of.value.based.class"], "This synchronizes on an instance of value-based class '{0}', which has no identity to lock. Synchronize on a dedicated lock object.", level = Warning, lint = "identity";
    ValueBasedWhereIdentityExpected = "J32006" => javac["attempt.to.use.value.based.where.identity.expected"], "Value-based class '{0}' is used where an object with identity is expected, which it doesn't reliably have. Use a class with identity here.", level = Warning, lint = "identity";
    /// A single-type or single-static import whose name nothing in the file
    /// spells (SPC-1850, REQ-9918).
    UnusedImport = "J50001" => vlie_only, "Import '{0}' is never used. Remove it.", level = Information, tag = Unnecessary,
        suppress = [Vlie: "unused", Pmd: "UnnecessaryImport", Pmd: "UnusedImports", Sonar: "java:S1128", Checkstyle: "UnusedImports"];
    /// A Kotlin named import whose name the file spells nowhere and whose
    /// function no construct calls by convention (SPC-1950, REQ-9930).
    KUnusedImport = "K50001" => vlie_only, "Import '{0}' is never used. Remove it.", level = Information, tag = Unnecessary,
        suppress = [
            Vlie: "unused",
            Sonar: "kotlin:S1128",
            Detekt: "detekt:style:UnusedImport",
            Detekt: "detekt:style:UnusedImports",
            Ktlint: "ktlint:standard:no-unused-imports",
            Diktat: "UNUSED_IMPORT",
        ];
    /// A local variable no operation of its method reads (SPC-1850,
    /// REQ-8583).
    UnusedLocalVariable = "J50002" => vlie_only, "Local variable '{0}' is never read. Remove it, or use its value.", level = Warning, tag = Unnecessary, default = off,
        suppress = [Vlie: "unused", ErrorProne: "UnusedVariable", Pmd: "UnusedLocalVariable", Sonar: "java:S1481"];
    /// A write to a local variable whose value no read observes (SPC-1850,
    /// REQ-8583).
    DeadStore = "J50003" => vlie_only, "The value assigned to '{0}' here is never read: every path overwrites it or leaves its scope first. Remove the assignment.", level = Warning, tag = Unnecessary, default = off,
        suppress = [
            Vlie: "unused",
            ErrorProne: "UnusedVariable",
            Pmd: "UnusedAssignment",
            SpotBugs: "DLS_DEAD_LOCAL_STORE",
            SpotBugs: "DLS",
            Sonar: "java:S1854",
        ];
    /// A field or parameter declared `Optional`, which is meant as a return
    /// type only (SPC-1843, REQ-8962).
    OptionalAsFieldOrParameterType = "J43001" => vlie_only, "This declaration has type 'Optional', which is meant for return types only. Declare the contained type and handle absence at the boundary.", level = Warning, default = off,
        suppress = [Vlie: "optional", Sonar: "java:S3553"];
    /// A method returning an array, collection or map that returns `null`
    /// (SPC-1843, REQ-8963).
    ReturnsNullInsteadOfEmpty = "J43002" => vlie_only, "Returning null here makes callers of this {0}-returning method check for it. Return an empty {0} instead.", level = Warning, default = off,
        suppress = [
            Vlie: "return-empty-collection",
            SpotBugs: "PZLA_PREFER_ZERO_LENGTH_ARRAYS",
            SpotBugs: "PZLA",
            Pmd: "ReturnEmptyCollectionRatherThanNull",
            Sonar: "java:S1168",
        ];
    /// An `Optional` of an array, collection or map (SPC-1843, REQ-8964).
    OptionalOfCollection = "J43003" => vlie_only, "An 'Optional' of {0} adds a second way to say nothing, because the {0} can be empty. Drop the 'Optional'.", level = Warning, default = off,
        suppress = [Vlie: "optional"];
    /// An `Optional` of an `Optional` (SPC-1843, REQ-8965).
    NestedOptionalType = "J43004" => vlie_only, "This 'Optional' holds another 'Optional', which is hard to reason about. Flatten it to one 'Optional'.", level = Warning, default = off,
        suppress = [Vlie: "optional"];
    /// An `Optional` as the element, key or value type of a collection or map
    /// (SPC-1843, REQ-8966).
    OptionalAsCollectionElement = "J43005" => vlie_only, "'Optional' is a type argument of '{0}', where filtering absent values or a missing key expresses absence. Store the contained type.", level = Warning, default = off,
        suppress = [Vlie: "optional"];
    /// A `static final` collection field initialized with a mutable
    /// collection nothing in the file mutates (SPC-1843, REQ-8967).
    MutableStaticFinalCollection = "J43006" => vlie_only, "The collection in '{0}' is never mutated in this file. Wrap it as unmodifiable, or build it with an immutable factory.", level = Hint, default = off,
        suppress = [Vlie: "mutable-collection", Sonar: "java:S2386"];
    /// A wrapper built from a string only to unbox it (SPC-1854, REQ-8975).
    TemporaryObjectOnStringParse = "J54001" => vlie_only, "A temporary '{0}' is created from a string only to call '{1}'.", level = Warning, default = off,
        suppress = [
            Vlie: "unnecessary-boxing",
            ErrorProne: "BoxedPrimitiveConstructor",
            Pmd: "UnnecessaryBoxing",
            SpotBugs: "DM_BOXED_PRIMITIVE_FOR_PARSING",
            Sonar: "java:S2130",
        ];
    /// A primitive boxed only to call `toString` or `compareTo` (SPC-1854,
    /// REQ-8976).
    TemporaryObjectOnToString = "J54002" => vlie_only, "A temporary '{0}' is created from a primitive only to call '{1}'.", level = Warning, default = off,
        suppress = [
            Vlie: "unnecessary-boxing",
            ErrorProne: "BoxedPrimitiveConstructor",
            Pmd: "UnnecessaryBoxing",
            SpotBugs: "DM_BOXED_PRIMITIVE_TOSTRING",
            SpotBugs: "DM_BOXED_PRIMITIVE_FOR_COMPARE",
            Sonar: "java:S1158",
        ];
    /// A `long` hash folded by hand (SPC-1854, REQ-8977).
    ManualPrimitiveHashCode = "J54003" => vlie_only, "This expression folds a 'long' into an 'int' by hand, as 'Long.hashCode' does.", level = Warning, default = off,
        suppress = [Vlie: "simplifiable-library-call"];
    /// `Objects.hash` applied to one `hashCode()` result (SPC-1854,
    /// REQ-8978).
    HashOfHashCode = "J54004" => vlie_only, "'Objects.hash' hashes the result of 'hashCode()', which it computes itself.", level = Warning, default = off,
        suppress = [Vlie: "simplifiable-library-call"];
    /// A date compared with `before` and `equals` where `after` decides it
    /// (SPC-1854, REQ-8979).
    DoubleDateComparison = "J54005" => vlie_only, "This comparison calls '{0}' and 'equals' on the same date, which '{1}' answers alone.", level = Warning, default = off,
        suppress = [Vlie: "simplifiable-library-call"];
    /// A `hashCode` that folds field hashes by hand (SPC-1854, REQ-8980).
    ManualHashCombination = "J54006" => vlie_only, "This 'hashCode' folds the hashes of {0} fields by hand, as 'Objects.hash' does.", level = Hint, default = off,
        suppress = [Vlie: "simplifiable-library-call"];
    /// A method reference's method throws a checked exception its function type doesn't declare.
    MethodReferenceThrowsIncompatible = "J23007" => javac["incompatible.thrown.types.in.mref"], "The method this reference names throws '{0}', which the function type's 'throws' doesn't allow. Catch it in a lambda, or target an interface that declares it.", stage = Flow;
    /// Two alternatives of a multi-catch where one is a subclass of the other.
    MultiCatchAlternativesRelated = "J23008" => javac["multicatch.types.must.be.disjoint"], "'{0}' is a subclass of '{1}', so this multi-catch names it twice. Remove the subclass alternative.";
    /// A try-with-resources resource that is an expression but no variable.
    InvalidTryResourceExpression = "J23009" => javac["try.with.resources.expr.needs.var"], "A try-with-resources resource must declare a variable or name one. Declare it, as in 'try (var r = ...)'.", stage = Parser;
    /// An `AutoCloseable` whose `close()` may throw `InterruptedException`.
    TryResourceCloseMayBeInterrupted = "J23010" => javac["try.resource.throws.interrupted.exc"], "The 'close()' of resource type '{0}' may throw 'InterruptedException', which a try-with-resources then suppresses. Declare a 'close()' that doesn't throw it.", level = Warning, lint = "try", default = off;
    UnreachableCatch = "J23006" => javac["unreachable.catch", "unreachable.catch.1"], "This catch clause is unreachable: every exception it could catch here ('{0}') is caught by an earlier clause. Remove it.", level = Warning, lint = "always";
    UnreportedExceptionImplicitClose = "J23005" => javac["unreported.exception.implicit.close"], "The implicit 'close()' on this resource throws an unreported checked exception '{0}'. Catch it, or declare it in 'throws'.", stage = Flow;

    // Initialization & Construction
    // ════════════════════════════════════════════════════════════
    /// A field initializer reads a field declared later, or itself.
    /// An enum's instance initialization reads a static field of the enum
    /// that isn't a constant variable.
    IllegalEnumStaticReference = "J24013" => javac["illegal.enum.static.ref"], "'{0}' is a static field of this enum, and it is read while the enum's constants are still being created, before it has its value. Read it after initialization, or make it a constant.";
    /// `super(...)` in a constructor of the platform's own
    /// `java.lang.Object`, which has no superclass.
    SuperCallInObject = "J24014" => javac["no.superclass"], "'java.lang.Object' has no superclass, so its constructor can't call 'super(...)'. Remove the call.";
    IllegalFieldReference = "J24001" => javac["illegal.forward.ref", "illegal.self.ref"], "Illegal forward reference to '{0}' — it is read before its declaration in the same initializer scope. Reorder the declarations.";
    /// A `this`/instance-member read appears before the explicit `super()`/`this()`.
    ReferenceBeforeConstructorCalled = "J24002" => javac["cant.ref.before.ctor.called"], "'{0}' may only be referenced after an explicit constructor invocation. Move the read after the 'super()'/'this()' call.";
    /// An initialized field is assigned before the explicit `super()`/`this()`.
    AssignInitializedFieldBeforeConstructor = "J24003" => javac["cant.assign.initialized.before.ctor.called"], "Assignment to the initialized field '{0}' may only appear after an explicit constructor invocation. Move it after 'super()'/'this()'.";
    /// A `this(...)` constructor-delegation chain forms a cycle.
    RecursiveConstructorInvocation = "J24004" => javac["recursive.ctor.invocation"], "Recursive constructor invocation — the 'this(...)' chain forms a cycle. Break the cycle so one constructor does not delegate back to itself.";
    /// `return` in a constructor prologue (JLS 8.8.7.1).
    ReturnBeforeConstructorInvocation = "J24006" => javac["return.before.superclass.initialized"], "'return' isn't allowed before the explicit constructor invocation. Move it after 'this(...)' or 'super(...)'.";
    /// A `super(...)` call appears in an enum constructor.
    SuperCallInEnumConstructor = "J24005" => javac["call.to.super.not.allowed.in.enum.ctor"], "'super(...)' is not allowed in an enum constructor — the enum superclass is implicit. Remove it.";
    /// `this(...)` or `super(...)` outside a constructor body (JLS 8.8.7.1).
    ConstructorCallOutsideConstructor = "J24007" => javac["call.must.only.appear.in.ctor"], "'{0}(...)' may only appear in a constructor. Move the call into a constructor, or call a method.";
    /// `this(...)` or `super(...)` in a constructor, but not as one of its
    /// body's own statements (JLS 8.8.7).
    ConstructorCallNotAllowedHere = "J24008" => javac["ctor.calls.not.allowed.here"], "'{0}(...)' must be a statement of the constructor body itself, not nested in another statement. Move it out.";
    /// A second explicit constructor invocation in one constructor (JLS 8.8.7).
    RedundantConstructorInvocation = "J24009" => javac["redundant.superclass.init"], "This constructor already invokes another constructor. Keep one 'this(...)' or 'super(...)' call.";

    // Modules
    // ════════════════════════════════════════════════════════════
    /// The same module is required more than once.
    DuplicateRequires = "J25003" => javac["duplicate.requires"], "Module '{0}' is required more than once. Remove the duplicate 'requires'.", stage = Modules;
    /// The same package is exported more than once.
    ConflictingExports = "J25004" => javac["conflicting.exports"], "Package '{0}' is exported more than once. Merge the 'exports' directives.", stage = Modules;
    /// The same package is opened more than once.
    ConflictingOpens = "J25005" => javac["conflicting.opens"], "Package '{0}' is opened more than once. Merge the 'opens' directives.", stage = Modules;
    /// The same service is used (`uses`) more than once.
    DuplicateUses = "J25008" => javac["duplicate.uses"], "Service '{0}' is used more than once. Remove the duplicate 'uses'.";
    /// The same service has more than one `provides` directive.
    RepeatedProvidesForService = "J25009" => javac["repeated.provides.for.service"], "Service '{0}' has more than one 'provides' directive. Merge them into one 'provides ... with ...'.";
    /// A `package` declaration appears in a `module-info` file.
    PackageDeclarationInModuleInfo = "J25013" => javac["no.pkg.in.module-info.java"], "A 'package' declaration is not allowed in a module declaration. Remove it.";
    /// More than one module declaration appears in a compilation unit.
    DuplicateModule = "J25015" => javac["expected", "duplicate.module"], "More than one module is declared in this compilation unit. Keep a single 'module' declaration.";
    /// A `requires` names a module that does not exist.
    ModuleNotFound = "J25001" => javac["module.not.found"], "Module '{0}' not found. Add it to the module path, or correct the module name.", stage = Modules;
    /// A `requires` names a module whose own `requires` lead back to the
    /// requiring module.
    CyclicRequires = "J25002" => javac["cyclic.requires"], "Cyclic module dependency involving '{0}'. Restructure the 'requires' directives to break the cycle.", stage = Modules;
    /// A package is readable from more than one required module.
    PackageClashFromRequires = "J25007" => javac["package.clash.from.requires"], "Package '{0}' is read from both '{1}' and '{2}'. A module may read a package from only one source — drop one 'requires', or restructure the exports.", stage = Modules;
    /// A `provides ... with` implementation is not a valid service provider.
    InvalidServiceImplementation = "J25010" => javac["service.implementation.must.be.subtype.of.service.interface", "service.implementation.is.abstract"], "Service implementation '{0}' is invalid: it must be a non-abstract, non-inner subtype of '{1}' (or expose a public static no-args 'provider()' method) with a public no-args constructor.";
    /// A source file in a named module has no package (the unnamed package).
    UnnamedPackageInNamedModule = "J25014" => javac["unnamed.pkg.not.allowed.named.modules"], "The unnamed package is not allowed in a named module. Add a 'package' declaration.", stage = Modules;
    /// The declared module name differs from the name derived from its location.
    ModuleNameMismatch = "J25006" => javac["module.name.mismatch"], "Module name '{0}' does not match the expected name '{1}' derived from its location. Rename the module declaration to match its directory.", stage = Modules;
    /// A package declared here is already owned by another module (a split package).
    PackageInOtherModule = "J25016" => javac["package.in.other.module"], "Package '{0}' is also exported by module '{1}', which this module reads. Rename the package, or stop reading '{1}'.";
    /// `import module M;` names a module that is not on the module graph.
    ModuleNameTerminalDigits = "J25017" => javac["poor.choice.for.module.name"], "Module name component '{0}' ends in a digit, which reads as a version number. Choose a name without terminal digits.", level = Warning, lint = "module";
    EmptyOrMissingOpenedPackage = "J25018" => javac["package.empty.or.not.found"], "Package '{0}' is opened but this module holds no compilation unit of it. Correct the package name, or remove the 'opens'.", level = Warning, lint = "opens";
    ProvidedServiceNotExportedOrUsed = "J25019" => javac["service.provided.but.not.exported.or.used"], "Service '{0}' is provided but its package is neither exported nor is the service used. Export its package, or add 'uses {0};'.", level = Warning, lint = "always";
    /// The exported API of a module names a type of the module that its
    /// clients can't access.
    ExportedApiTypeNotAccessible = "J25020" => javac["leaks.not.accessible"], "{0} '{1}' in module '{2}' is not accessible to clients that require this module, but this exported declaration uses it. Make it public, or keep it out of the exported API.", level = Warning, lint = "exports", default = off;
    /// The exported API of a module names a type of a package the module
    /// doesn't export, or a type of the class path, whose unnamed module
    /// exports nothing to named modules.
    ExportedApiTypeNotExported = "J25021" => javac["leaks.not.accessible.unexported"], "{0} '{1}' in {2} is in a package that module does not export, but this exported declaration uses it. Export the package from a named module, or keep the type out of the exported API.", level = Warning, lint = "exports", default = off;
    /// The exported API of a module names a type of a package exported only
    /// to named modules.
    ExportedApiTypeQualifiedExport = "J25022" => javac["leaks.not.accessible.unexported.qualified"], "{0} '{1}' in module '{2}' is exported only to named modules, so not every client of this module can see it. Export its package to all modules, or keep it out of the exported API.", level = Warning, lint = "exports", default = off;
    /// The exported API of a module names a type of a module its clients
    /// don't read through `requires transitive`.
    ExportedApiTypeNotRequiredTransitive = "J25023" => javac["leaks.not.accessible.not.required.transitive"], "{0} '{1}' in module '{2}' is used by this exported declaration, but clients don't read '{2}'. Use 'requires transitive {2}'.", level = Warning, lint = "exports", default = off;
    ImportModuleNotFound = "J25011" => javac["import.module.not.found"], "Imported module '{0}' not found. Add it to the module path, or correct the name.";
    /// `import module M;` appears in a module that does not read `M`.
    ImportModuleDoesNotRead = "J25012" => javac["import.module.does.not.read"], "Module '{0}' is imported but not read by this module. Add 'requires {0};' to module-info.java.";
    /// `import module M;` in the unnamed module, which doesn't read `M`.
    ImportModuleDoesNotReadUnnamed = "J25045" => javac["import.module.does.not.read.unnamed"], "Module '{0}' is imported, and the unnamed module doesn't read it. Pass '--add-modules {0}' to the compiler.";
    /// A module named twice after `exports ... to` or `opens ... to`
    /// (JLS 7.7.2).
    DuplicateQualifiedTarget = "J25024" => javac["conflicting.exports.to.module", "conflicting.opens.to.module"], "Module '{0}' is named twice as a target of package '{1}'. Remove the repetition.", stage = Modules;
    /// An implementation named twice after `provides ... with` (JLS 7.7.4).
    DuplicateServiceImplementation = "J25025" => javac["duplicate.provides"], "'{0}' is named twice as an implementation of '{1}'. Remove the repetition.";
    /// An `opens` directive in an `open` module (JLS 7.7.2).
    OpensInOpenModule = "J25026" => javac["no.opens.unless.strong"], "An 'open' module opens every package already, so it can't declare 'opens'. Remove the directive, or the module's 'open'.";
    /// `requires static java.base` (JLS 7.7.1).
    ModifierOnRequiresJavaBase = "J25027" => javac["mod.not.allowed.here"], "'requires java.base' cannot be '{0}': every module reads 'java.base'. Remove the modifier.";
    /// A `uses` directive naming an enum (JLS 7.7.3).
    ServiceIsEnum = "J25028" => javac["service.definition.is.enum"], "Service '{0}' is an enum, and a service must be an interface or a class. Name an interface or a class.";
    /// A `provides` implementation that isn't a type of this module
    /// (JLS 7.7.4).
    ServiceImplementationNotInModule = "J25029" => javac["service.implementation.not.in.right.module"], "Implementation '{0}' isn't declared in this module, and a module can provide only its own types. Provide a type of this module.";
    /// A `provides` implementation without a no-argument constructor
    /// (JLS 7.7.4).
    ServiceImplementationWithoutNoArgsConstructor = "J25030" => javac["service.implementation.doesnt.have.a.no.args.constructor"], "Implementation '{0}' has no constructor without parameters, which the service loader calls. Declare one, or a public static 'provider()' method.";
    /// A `provides` implementation whose no-argument constructor isn't public
    /// (JLS 7.7.4).
    ServiceImplementationConstructorNotPublic = "J25031" => javac["service.implementation.no.args.constructor.not.public"], "The constructor without parameters of implementation '{0}' isn't public, so the service loader can't call it. Make it public.";
    /// A `provides` implementation that is an inner class (JLS 7.7.4).
    ServiceImplementationIsInner = "J25032" => javac["service.implementation.is.inner"], "Implementation '{0}' is an inner class, which needs an enclosing instance the service loader can't supply. Make it a static member or top-level class.";
    /// A module declaration in a file not named `module-info.java` (JLS 7.7).
    ModuleDeclarationOutsideModuleInfo = "J25033" => javac["module.decl.sb.in.module-info.java"], "A module declaration belongs in a file named 'module-info.java'. Move it there.", stage = Modules;
    /// An `exports ... to` or `opens ... to` names a target module that is
    /// neither in the compilation nor on the module path.
    QualifiedTargetModuleNotFound = "J25034" => javac["module.not.found"], "Target module '{0}' not found, so this qualified directive grants it nothing. Add the module, or correct its name.", level = Warning, lint = "module";
    /// An `exports` names a package no compilation unit of the module
    /// declares.
    EmptyOrMissingExportedPackage = "J25035" => javac["package.empty.or.not.found"], "Package '{0}' is exported but this module holds no compilation unit of it. Correct the package name, or remove the 'exports'.";
    /// Two directories of a module source path declare one module.
    DuplicateModuleOnSourcePath = "J25036" => javac["duplicate.module"], "Module '{0}' is declared in another directory of the module source path too. Keep one declaration of it.", stage = Modules;
    /// A `module-info.java` on a module source path lies below its module's
    /// directory instead of in it.
    ModuleInfoNotAtModuleRoot = "J25037" => javac["module.not.found.on.module.source.path"], "This module declaration lies below the directory of module '{0}' on the module source path. Move 'module-info.java' into that directory.", stage = Modules;
    /// One compilation without a module source path holds two module
    /// declarations.
    TooManyModules = "J25038" => javac["too.many.modules"], "This compilation already holds a module declaration, and without a module source path it compiles one module. Compile each module apart, or use a module source path.", stage = Modules;
    /// A provider's public static `provider()` method returns a type that
    /// isn't a subtype of the service.
    ProviderMethodReturnNotService = "J25039" => javac["service.implementation.provider.return.must.be.subtype.of.service.interface"], "The 'provider()' method of '{0}' returns a type that isn't a subtype of service '{1}'. Return the service type or a subtype of it.";
    /// A `requires` names a module whose descriptor is `@Deprecated`.
    RequiresDeprecatedModule = "J25040" => javac["has.been.deprecated.module"], "Module '{0}' is deprecated. Require a replacement, if it names one.", level = Warning, tag = Deprecated, lint = "deprecation" mandatory, default = off;
    /// A `requires` names a module whose descriptor is
    /// `@Deprecated(forRemoval = true)`.
    RequiresModuleDeprecatedForRemoval = "J25041" => javac["has.been.deprecated.for.removal.module"], "Module '{0}' is deprecated and marked for removal. Stop requiring it before a release removes it.", level = Warning, tag = Deprecated, lint = "removal" mandatory;
    /// A plain `requires` names an automatic module, a JAR on the module
    /// path with no `module-info.class`.
    RequiresAutomaticModule = "J25042" => javac["requires.automatic"], "Module '{0}' is an automatic module, a JAR without a module descriptor, whose name and exports may change once it gains one. Require an explicit module where one exists.", level = Warning, lint = "requires-automatic", default = off;
    /// A `requires transitive` names an automatic module.
    RequiresTransitiveAutomaticModule = "J25043" => javac["requires.transitive.automatic"], "Module '{0}' is an automatic module, and 'requires transitive' passes it on to every client of this module. Require an explicit module, or drop 'transitive'.", level = Warning, lint = "requires-transitive-automatic";
    /// A `module-info.java` in a module's directory on a module source path
    /// declares no module.
    ModuleInfoWithoutModule = "J25044" => javac["expected.module"], "This 'module-info.java' lies in the directory of a module on the module source path but declares no module. Add the module declaration.", stage = Modules;
    /// A file compiled with a module source path that lies in no module's
    /// directory on it.
    NotInModuleOnModuleSourcePath = "J25046" => javac["not.in.module.on.module.source.path"], "This file is compiled with a module source path but lies in no module's directory on it. Move it into a module's directory.", stage = Modules;
    /// A compiled file of a named module, compiled with a source path, that
    /// lies on no entry of it (ADR-0570).
    FileNotOnSourcePath = "J25047" => javac["file.sb.on.source.or.patch.path.for.module"], "This file is compiled into a named module with a source path, but lies on no entry of it. Move it under the source path, or add its directory to the source path.", stage = Modules;
    // Java Compilation  (J33xxx, theme 33): findings about a compilation as
    // a whole, which javac reports with no source position (ADR-0545).
    /// `-encoding` names a character set the Java platform doesn't support.
    UnsupportedEncoding = "J33001" => javac["unsupported.encoding"], "The compiler option '-encoding {0}' names a character set the Java platform doesn't support, so javac reads no source file of this module. Name a supported encoding, such as UTF-8.";
    /// `-Werror` makes a compilation that reports a warning fail.
    WarningsWithWerror = "J33002" => javac["warnings.and.werror"], "This module's compilation reports warnings, and '-Werror' makes javac fail on them. Fix the warnings, or drop '-Werror'.";
    /// The boot class path names no entry, so the platform's classes are gone.
    /// Files of two patched modules in one compilation without a module
    /// source path.
    TooManyPatchedModules = "J33004" => javac["too.many.patched.modules"], "This module's compilation holds files patched into several modules, {0}, and without a module source path javac compiles one module. Compile each patched module apart, or use a module source path.";
    NoJavaLang = "J33003" => javac["no.java.lang"], "The boot class path of this module names no entry, so javac finds no package 'java.lang'. Give it the platform's classes, or drop the boot class path option.";
    /// The compilation's source level is the oldest javac still accepts.
    ObsoleteSourceLevel = "J33005" => javac["option.obsolete.source"], "Source level {0} is obsolete, and a future javac will refuse it. Compile at a newer level.", level = Warning, lint = "options";
    /// The compilation's target level is the oldest javac still accepts.
    ObsoleteTargetLevel = "J33006" => javac["option.obsolete.target"], "Target level {0} is obsolete, and a future javac will refuse it. Compile for a newer release.", level = Warning, lint = "options";
    /// javac's note after an obsolete level on how to silence it.
    ObsoleteLevelSuppression = "J33007" => javac["option.obsolete.suppression"], "This module compiles at an obsolete level. Turn off the 'options' lint to silence the warnings about it.", level = Warning, lint = "options";
    /// `-source 8` or older without `--release` compiles against the running
    /// JDK's classes, not those of the level.
    SourceLevelWithoutBootClassPath = "J33008" => javac["source.no.bootclasspath"], "Source level {0} without '--release' compiles against this JDK's classes, not those of Java {0}, so the code may call an API the older release lacks. Use '--release {0}'.", level = Warning, lint = "options";
    /// `-source 9` or later, below javac's own level, without `--release` or
    /// `--system` compiles against the running JDK's modules, not those of
    /// the level.
    SourceLevelWithoutSystemModules = "J33009" => javac["source.no.system.modules.path"], "Source level {0} without '--release' compiles against this JDK's modules, not those of Java {0}, so the code may call an API the older release lacks. Use '--release {0}'.", level = Warning, lint = "options";
    /// An option's value javac's file manager rejects, such as a module
    /// source path pattern with a misplaced `*` (ADR-0590).
    IllegalArgumentForOption = "J33010" => javac["illegal.argument.for.option"], "The compiler option '{0}' has a value javac rejects: {1}. javac compiles nothing until the value is fixed.";
    /// `-m` names modules to compile without a class output directory.
    OutputDirRequiredWithModule = "J33064" => javac["output.dir.must.be.specified.with.dash.m.option"], "The compiler option '-m' needs a class output directory. Pass '-d' with an output directory, or drop '-m'.";
    /// `-m` names modules to compile, and no module source path holds them.
    ModuleSourcePathRequiredWithModule = "J33011" => javac["modulesourcepath.must.be.specified.with.dash.m.option"], "The compiler option '-m' needs '--module-source-path', which this module's compilation doesn't pass. Pass the module source path, or drop '-m'.";
    /// `-m` names a module the module source path has no directory for.
    ModuleNotFoundInModuleSourcePath = "J33012" => javac["module.not.found.in.module.source.path"], "The compiler option '-m' names module '{0}', which no directory of the module source path holds. Add the module's directory, or correct the name.";
    /// A source level older than javac's oldest.
    OptionRemovedSource = "J33013" => javac["option.removed.source"], "Source level {0} is no longer supported; this compilation's javac compiles source level {1} or newer. Compile at a newer level.";
    /// A target level older than javac's oldest.
    OptionRemovedTarget = "J33014" => javac["option.removed.target"], "Target level {0} is no longer supported; this compilation's javac compiles for target {1} or newer. Compile for a newer release.";
    /// Both an annotation processor path and a processor module path.
    ProcessorPathWithProcessorModulePath = "J33015" => javac["processorpath.no.processormodulepath"], "This module's compilation passes both '-processorpath' and '--processor-module-path'. Pass one of them.";
    /// `--add-opens` has no effect at compile time.
    AddOpensIgnored = "J33016" => javac["addopens.ignored"], "The compiler option '--add-opens' has no effect at compile time. Drop it from the compiler's options.", level = Warning, lint = "options";
    /// `--add-modules` or `--limit-modules` names something that isn't a
    /// module name.
    BadModuleNameForOption = "J33017" => javac["bad.name.for.option"], "The compiler option '{0}' names '{1}', which isn't a valid module name. Correct the name.";
    /// `--add-exports` or `--add-reads` names something that isn't a module
    /// or package name, which javac ignores.
    BadNameForOptionIgnored = "J33018" => javac["bad.name.for.option"], "The compiler option '{0}' names '{1}', which isn't a valid name, so javac ignores the entry. Correct the name.", level = Warning, lint = "always";
    /// `--add-exports` from a system module with `--release`.
    AddExportsWithRelease = "J33019" => javac["add.exports.with.release"], "'--add-exports' from system module '{0}' isn't allowed with '--release'. Compile with '-source' and '-target', or drop the option.";
    /// `--add-reads` for a system module with `--release`.
    AddReadsWithRelease = "J33020" => javac["add.reads.with.release"], "'--add-reads' for system module '{0}' isn't allowed with '--release'. Compile with '-source' and '-target', or drop the option.";
    /// A module option names a module javac doesn't find.
    ModuleForOptionNotFound = "J33021" => javac["module.for.option.not.found"], "The compiler option '{0}' names module '{1}', which this compilation doesn't find, so javac ignores it. Correct the name, or put the module on the module path.", level = Warning, lint = "options";
    /// `--add-modules ALL-MODULE-PATH` while compiling a named module.
    AllModulePathInvalid = "J33022" => javac["addmods.all.module.path.invalid"], "'--add-modules ALL-MODULE-PATH' is allowed only when compiling the unnamed module, and this compilation compiles a named one. Name the modules instead.";
    /// Two modules the unnamed module reads export one package.
    PackageClashFromRequiresInUnnamed = "J33023" => javac["package.clash.from.requires.in.unnamed"], "The unnamed module reads package '{0}' from both module '{1}' and module '{2}'. Drop one of the modules from the module path or from '--add-modules'.";
    /// `-Xplugin:` names a plugin no plugin provider can be.
    PluginNotFound = "J33024" => javac["plugin.not.found"], "The compiler option '-Xplugin:{0}' names a plugin, and no javac plugin on this compilation's class path has that name. Put the plugin on the class path, correct the name, or drop the option.";
    // Captured from the build's javac by `vlie sync` (ADR-0592): each
    // message is javac's own, `{0}`, with the processor that caused it,
    // `{1}`, and the sync that captured it, `{2}`.
    /// An annotation processor's `Messager` error.
    ProcessorError = "J33025" => javac["proc.messager"], "{0} (annotation processor {1}, reported by the build's javac at sync {2})";
    /// An annotation processor's `Messager` warning.
    ProcessorWarning = "J33026" => javac["proc.messager"], "{0} (annotation processor {1}, reported by the build's javac at sync {2})", level = Warning, lint = "always";
    /// A processor created a file in the last round, which javac doesn't compile.
    ProcessorFileInLastRound = "J33027" => javac["proc.file.create.last.round"], "{0} (annotation processor {1}, reported by the build's javac at sync {2})", level = Warning, lint = "always";
    /// A processor reopened a file it had created.
    ProcessorFileReopening = "J33028" => javac["proc.file.reopening"], "{0} (annotation processor {1}, reported by the build's javac at sync {2})", level = Warning, lint = "processing", default = off;
    /// A processor created a file whose name javac can't use.
    ProcessorIllegalFileName = "J33029" => javac["proc.illegal.file.name"], "{0} (annotation processor {1}, reported by the build's javac at sync {2})", level = Warning, lint = "processing", default = off;
    /// A processor created a type whose name ends like a file extension.
    ProcessorSuspiciousClassName = "J33030" => javac["proc.suspicious.class.name"], "{0} (annotation processor {1}, reported by the build's javac at sync {2})", level = Warning, lint = "processing", default = off;
    /// A processor created a type that already exists.
    ProcessorTypeRecreate = "J33031" => javac["proc.type.recreate"], "{0} (annotation processor {1}, reported by the build's javac at sync {2})", level = Warning, lint = "processing", default = off;
    /// A processor left a type's file unclosed.
    ProcessorUnclosedTypeFiles = "J33032" => javac["proc.unclosed.type.files"], "{0} (reported by the build's javac at sync {2})", level = Warning, lint = "always";
    /// A processor's supported options repeat a name.
    ProcessorDuplicateOptionName = "J33033" => javac["proc.duplicate.option.name"], "{0} (annotation processor {1}, reported by the build's javac at sync {2})", level = Warning, lint = "processing", default = off;
    /// A processor's supported annotation types repeat an entry.
    ProcessorDuplicateSupportedAnnotation = "J33034" => javac["proc.duplicate.supported.annotation"], "{0} (annotation processor {1}, reported by the build's javac at sync {2})", level = Warning, lint = "processing", default = off;
    /// Processing read a type from the source path implicitly.
    ProcessorUseImplicit = "J33035" => javac["proc.use.implicit"], "{0} (reported by the build's javac at sync {2})", level = Warning, lint = "always";
    // Decided before any processor runs, from the options, the class path's
    // service entries and the processors' class files (ADR-0591).
    /// The processor javac loads doesn't implement `Processor`.
    ProcessorWrongType = "J33036" => javac["proc.processor.wrong.type"], "Annotation processor '{0}' doesn't implement javax.annotation.processing.Processor, so javac can't run it. Name a processor class, or fix its supertypes.";
    /// The processor javac loads has no public no-argument constructor.
    ProcessorCantInstantiate = "J33037" => javac["proc.processor.cant.instantiate"], "javac can't create annotation processor '{0}': it needs a public, concrete class with a public constructor that takes no argument.";
    /// `-proc:only` with no processor to run.
    ProcOnlyWithoutProcessors = "J33038" => javac["proc.proc-only.requested.no.procs"], "'-proc:only' asks javac only to run annotation processors, and this compilation has none, so it does nothing. Add a processor, or drop '-proc:only'.", level = Warning, lint = "always";
    // Decided from a processor's `@Supported*` annotations where its class
    // file gives them, else captured from the build's javac (ADR-0591): the
    // message is Vlie's sentence, or javac's with its provenance.
    /// A processor supports an older source version than the compilation's.
    ProcessorIncompatibleSourceVersion = "J33039" => javac["proc.processor.incompatible.source.version"], "{0}", level = Warning, lint = "always";
    /// A processor lists `*` beside other supported types.
    ProcessorRedundantTypesWithWildcard = "J33040" => javac["proc.redundant.types.with.wildcard"], "{0}", level = Warning, lint = "processing", default = off;
    /// A processor's supported type string isn't a valid pattern.
    ProcessorMalformedSupportedString = "J33041" => javac["proc.malformed.supported.string"], "{0}", level = Warning, lint = "processing", default = off;
    /// A `-A` option no processor supports.
    ProcessorUnmatchedOptions = "J33042" => javac["proc.unmatched.processor.options"], "{0}", level = Warning, lint = "always";
    /// Annotations no processor claims.
    ProcessorAnnotationsWithoutProcessors = "J33043" => javac["proc.annotations.without.processors"], "{0} (reported by the build's javac at sync {2})", level = Warning, lint = "processing", default = off;
    /// Class names given as operands to a compilation that runs no
    /// annotation processing.
    ProcClassNamesWithoutProcessing = "J33044" => javac["proc.no.explicit.annotation.processing.requested"], "The compiler arguments name the classes {0} for annotation processing, and this compilation runs none, so javac rejects them. Request processing, as with '-processor' or '-proc:full', or drop the class names.";
    /// A class name operand that names no class.
    ProcCantFindClass = "J33045" => javac["proc.cant.find.class"], "The compiler arguments name '{0}' for annotation processing, and no class of that name exists. Correct the name, or drop it.";
    /// A package name operand that names no package.
    ProcPackageDoesNotExist = "J33046" => javac["proc.package.does.not.exist"], "The compiler arguments name package '{0}' for annotation processing, and no such package exists. Correct the name, or drop it.", level = Warning, lint = "always";
    /// A class file an annotation processor generated that javac can't read.
    GeneratedClassFileUnreadable = "J33047" => javac["cant.access(bad.class.file.header)"], "Annotation processing generated the class file of '{0}', which javac reads in its next round and can't read: {1}. Fix the processor that writes it.";
    // Read from the class files a compilation loads (ADR-0581).
    /// The compilation reads a class file one major version newer than
    /// javac's own.
    ClassFileBigMajorVersion = "J33048" => javac["big.major.version"], "The class file of '{0}' has major version {1}, newer than {2}, the newest this compiler reads. Compile against a library built for this release.", level = Warning, lint = "always";
    /// The compilation reads a class file carrying an attribute its version
    /// doesn't define.
    ClassFileFutureAttribute = "J33049" => javac["future.attr"], "The class file of '{0}' carries the attribute '{1}', which its version {2} doesn't define, so it is ignored. Rebuild the library with a consistent compiler.", level = Warning, lint = "classfile", default = off;
    /// The compilation reads a class file whose constant pool holds a string
    /// that isn't modified UTF-8.
    ClassFileInvalidUtf8 = "J33050" => javac["invalid.utf8.in.classfile"], "The class file of '{0}' holds a string that isn't valid modified UTF-8, which this compiler reads leniently. Rebuild the library that holds it.", level = Warning, lint = "always";
    /// The compilation reads a class file that depends on preview features
    /// without enabling them.
    PreviewClassFileDisabled = "J33051" => javac["preview.feature.disabled.classfile"], "The class file of '{0}' uses preview features of Java {1}, which this module doesn't enable. Compile with '--enable-preview', or use a library built without preview features.";
    /// The compilation reads a class file that depends on the preview
    /// features it enables.
    PreviewClassFileUse = "J33052" => javac["preview.feature.use.classfile"], "The class file of '{0}' uses preview features of Java {1}, which a later release may change or remove.", level = Warning, lint = "preview" mandatory, default = off;
    /// The first annotation processor a class path's service file names
    /// isn't a processor the service loader can create (ADR-0591).
    /// A `-target` below the release the source level requires.
    /// An element of a path option that doesn't exist, under `-Xlint:path`.
    PathElementNotFound = "J33055" => javac["path.element.not.found"], "The path element '{0}' doesn't exist, so javac skips it. Correct the path, or drop it from the option.", level = Warning, lint = "path", default = off;
    UnknownEnumConstantReason = "J33056" => javac["unknown.enum.constant.reason"], "An annotation in the class file '{0}' names the enum constant '{1}.{2}', and the class path holds no class file for '{1}', so the value is dropped. Add the library that declares '{1}' to the class path.", level = Warning, lint = "always";
    UnknownEnumConstant = "J33057" => javac["unknown.enum.constant"], "An annotation in the class file '{0}' names the enum constant '{1}.{2}', which the class path doesn't declare, so the value is dropped. Add the library that declares '{1}', or the version of it that has '{2}', to the class path.", level = Warning, lint = "always";
    SourceTargetConflict = "J33054" => javac["source.target.conflict"], "Target release {1} is too old for source level {0}, so javac compiles nothing. Compile for release {0} or newer, or use '--release {1}' to compile code that runs on Java {1}.";
    /// A bundled processor plugin failed on a class, by a Starlark error, a
    /// passed budget or an invalid member, so the class has none of its
    /// members (ADR-0686, REQ-1448).
    ExtensionFailed = "J33058" => vlie_only, "The extension '{0}' failed on class '{1}', so Vlie shows none of the members it adds there: {2}", level = Warning;
    // ADR-0687: what a processor plugin reports, as its processor would.
    ExtensionError = "J33059" => javac["proc.messager"], "{1} (reported by the extension '{0}')";
    ExtensionWarning = "J33060" => javac["proc.messager"], "{1} (reported by the extension '{0}')", level = Warning, lint = "always";
    /// Workspace dependencies are unknown for classpath-incomplete files.
    IncompleteClasspath = "J33061" => vlie_only, "Workspace root '{0}' has unknown dependencies (affected file count {1}). Sync the build or use a supported source layout so a build module claims them.", level = Warning;
    /// A compilation has no installed platform library.
    MissingPlatformLibrary = "J33062" => vlie_only, "Workspace '{0}' has compilations missing {1}. Configure the platform library to enable complete analysis.", level = Warning;
    /// The build files changed since the last sync and none has run since
    /// (REQ-1132). `vlie check` and the language server report it on the
    /// changed build file.
    ProjectModelStale = "J33063" => vlie_only, "Project model is stale. Run `vlie sync`.", level = Information;
    ProcessorBadConfigFile = "J33053" => javac["proc.bad.config.file"], "The class path's service file for annotation processors names '{0}', which the service loader rejects: {1}. javac stops. Correct the entry, or fix the class.";
    /// A `provides` implementation that isn't public (JLS 7.7.4).
    ServiceImplementationNotPublic = "J04008" => javac["not.def.public"], "Implementation '{0}' isn't public, so the service loader can't create it. Make it public.";

    /// A use of a class whose class file javac rejects as a bad class file.
    ClassFileUnreadable = "J06009" => javac["cant.access(bad.class.file.header)"], "Class '{0}' can't be used, because javac can't read its class file: {1}. Rebuild or replace the archive that holds it.";
    /// A type reference in a cast, new, or annotation could not be resolved.
    UnresolvedTypeRef = "J06007" => javac["cant.resolve.location", "cant.resolve"], "Cannot resolve type '{0}'. Import it, add the dependency, or correct the name.";

    // Kotlin Control-Flow Jumps
    // ════════════════════════════════════════════════════════════
    /// A `break` inside a lambda / anonymous-function argument targets an
    /// enclosing loop, but the call it is passed to is not inline-transparent
    /// (the callee is not `inline`, or the parameter is `noinline`/`crossinline`).
    KNonLocalBreakInNonInlineLambda = "K19010" => kotlinc["BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY"], "'break' cannot jump across a function boundary out of a non-inline lambda. Restructure the loop, or make the called function 'inline'.";
    /// A `continue` inside a lambda / anonymous-function argument targets an
    /// enclosing loop, but the call it is passed to is not inline-transparent.
    KNonLocalContinueInNonInlineLambda = "K19011" => kotlinc["BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY"], "'continue' cannot jump across a function boundary out of a non-inline lambda. Restructure the loop, or make the called function 'inline'.";
    /// An unlabeled `return` inside a Kotlin lambda resolves to no targetable
    /// enclosing function frame: it must cross a lambda argument that is not
    /// inline-transparent (the callee is not `inline`, or the parameter is
    /// `noinline`/`crossinline`) to reach the enclosing function.
    KReturnNotAllowed = "K19009" => kotlinc["RETURN_NOT_ALLOWED", "NON_LOCAL_RETURN_NOT_ALLOWED"], "'return' is not allowed here. Use a labeled return ('return@run'), or remove it.";

    // Internal  (J90NNN / K90NNN, the internal band)
    // ════════════════════════════════════════════════════════════
    /// Analysis of a Java file panicked, and the driver caught the panic at
    /// the unit boundary, or a generic invocation's inference bounds never
    /// settled (ADR-0706), which the inference reports at the invocation.
    /// `args[0]` names the stage and `args[1]` what failed.
    JInternalError = "J90001" => vlie_only, "Vlie couldn't finish analyzing this file: {0} failed with '{1}'. Other files are unaffected; please report this file.";
    /// Analysis of a Kotlin file panicked. As [`Self::JInternalError`].
    KInternalError = "K90001" => vlie_only, "Vlie couldn't finish analyzing this file: {0} failed with '{1}'. Other files are unaffected; please report this file.";
    /// Java code nests deeper than the thread's recursion budget
    /// (`vlie_common::depth::MAX_DEPTH`); the walk stopped and yielded an error
    /// value.
    JInternalLimit = "J90002" => vlie_only, "This code nests deeper than Vlie can analyze, so Vlie stopped analyzing the deepest part here. Other diagnostics in the file still hold.";
    /// A Kotlin file nests deeper than a recursive analysis walk allows. As
    /// [`Self::JInternalLimit`].
    KInternalLimit = "K90002" => vlie_only, "This code nests deeper than Vlie can analyze, so Vlie stopped analyzing the deepest part here. Other diagnostics in the file still hold.";
}

impl DiagnosticKind {
    /// Whether this diagnostic reports a name, type, qualifier, method,
    /// field or import that doesn't resolve, in Java or Kotlin. A file that
    /// has one may lose the import that resolves it, so organizing imports
    /// keeps every import of such a file.
    #[must_use]
    pub fn is_unresolved_name(self) -> bool {
        matches!(
            self,
            Self::UnresolvedName
                | Self::UnresolvedTypeRef
                | Self::UnresolvedQualifierSegment
                | Self::UnresolvedMethod
                | Self::UnresolvedField
                | Self::UnresolvedImport
                | Self::KUnresolvedImport
                | Self::KUnresolvedTypeRef
                | Self::KUnresolvedReference
                | Self::KUnresolvedReferenceWrongReceiver
        )
    }
}
