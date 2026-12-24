---
artifact: requirements
topic: kotlin-diagnostics-lexical
revised: 2026-12-23
---

# Kotlin Diagnostics Lexical requirements

## REQ-5501

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/00-lexical/UnexpectedChar.kt]

When a Kotlin source character outside a literal cannot begin any token,
including non-ASCII whitespace, the lexer MUST report K00001
UnexpectedChar.

## REQ-5502

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/00-lexical/IllegalChar.kt]

When a NUL byte or a control character that is not Kotlin whitespace
appears outside a literal, the lexer MUST report K00002 IllegalChar.

## REQ-5503

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/00-lexical/IllegalNonAsciiDigit.kt]

When a non-ASCII decimal digit appears where a Kotlin numeric literal
would begin, the lexer MUST report K00003 IllegalNonAsciiDigit.

## REQ-5504

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/00-lexical/UnterminatedString.kt]

When a single-line Kotlin string literal is not closed before a newline
or the end of the file, the lexer MUST report K00004 UnterminatedString.

## REQ-5505

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/UnterminatedBlockComment.kt]

When a Kotlin block comment reaches the end of the file before its
nesting depth returns to zero, the lexer MUST report K00005
UnterminatedBlockComment.

## REQ-5506

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests: [tests/diagnostics/kotlin/00-lexical/InvalidEscape.kt,
  tests/diagnostics/kotlin/00-lexical/FormFeedEscape.kt]

When the character after a backslash in a Kotlin string or char literal
is none of n, t, r, backslash, single quote, double quote, dollar, b, or
u, the lexer MUST report K00006 InvalidEscape. A form feed has no escape
in Kotlin, so `\f` is invalid.

## REQ-5507

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/00-lexical/InvalidUnicodeEscape.kt]

When a Unicode escape in a Kotlin string or char literal has no hex
digit after its u, the lexer MUST report K00007 InvalidUnicodeEscape.

## REQ-5508

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/00-lexical/EmptyCharLiteral.kt]

When a Kotlin character literal has nothing between its quotes, the
lexer MUST report K00008 EmptyCharLiteral.

## REQ-5509

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/IllegalLineEndInCharLit.kt]

When a Kotlin character literal contains an actual line break before its
closing quote, the lexer MUST report K00009 IllegalLineEndInCharLit.

## REQ-5510

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/00-lexical/MultipleSurrogates.kt]

When a Kotlin character literal holds a code point that needs more than
one UTF-16 code unit, the lexer MUST report K00010 MultipleSurrogates.

## REQ-5511

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/diagnostics/kotlin/00-lexical/InvalidNumericLiteral.kt,
  tests/diagnostics/kotlin/00-lexical/InvalidNumericLiteralBinaryLetter.kt,
  crates/vlie-parser/tests/it/kotlin_lexer_errors.rs,
  tests/layers/lexer/kotlin/BinaryLiteralBoundaries.kt]

The Kotlin lexer MUST report K00011 InvalidNumericLiteral when a `0b` or
`0B` prefix has no digits or underscores, regardless of what follows
(including letters, punctuation, whitespace, and EOF). The diagnostic
covers the prefix and any integer suffix. A following identifier starts
a separate token, as in `0bz` and `0Bfoo`. For an empty `0x` or `0X`
prefix, the lexer MUST report K00011 if the position after the prefix
and any integer suffix is EOF or the next character is neither
alphanumeric nor an underscore.

## REQ-5512

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/00-lexical/ExpectedHexDigit.kt]

When a Kotlin 0x prefix is followed by no hex digit and then by an
alphanumeric character or an underscore, the lexer MUST report K00012
ExpectedHexDigit.

## REQ-5513

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/00-lexical/ExpectedDigit.kt]

When a Kotlin floating-point exponent marker and its optional sign are
followed by no digit, the lexer MUST report K00013 ExpectedDigit.

## REQ-5514

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/NumericUnderscoreSequence.kt]

When the digits of a Kotlin decimal, hex, or binary integer literal
start or end with an underscore, the lexer MUST report K00014
NumericUnderscoreSequence. A run of underscores between two digits is
valid.

## REQ-5515

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/00-lexical/IllegalBinaryDigit.kt]

When a Kotlin binary literal contains a digit from 2 through 9, the
lexer MUST report K00015 IllegalBinaryDigit.

## REQ-5516

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/diagnostics/kotlin/00-lexical/IntegerOverflow.kt,
  tests/diagnostics/kotlin/00-lexical/SignedHexPastLongMax.kt,
  tests/diagnostics/kotlin/00-lexical/UnsignedOverflow.kt,
  tests/diagnostics/kotlin/00-lexical/UnsignedLiteralsAreClean.kt,
  tests/diagnostics/kotlin/00-lexical/UnsignedIntegerOverflow.kt,
  tests/diagnostics/kotlin/00-lexical/UnsignedAndFloat32LiteralsAccepted.kt]

When a signed Kotlin integer literal in any radix exceeds
`Long.MAX_VALUE`, or one with an unsigned suffix (`u` or `uL`) exceeds
`ULong.MAX_VALUE`, the syntax analysis MUST report K00016
IntegerOverflow. The operand of a unary minus is judged by itself. The
syntax analysis MUST NOT report a literal that fits, including an
unsuffixed one promoted to `Long` or `ULong`.

## REQ-5517

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests: [tests/diagnostics/kotlin/00-lexical/MalformedFpLit.kt,
  tests/diagnostics/kotlin/00-lexical/FractionalUnderscoreIsClean.kt]

When the whole part, the fraction, or the exponent of a Kotlin
floating-point literal starts or ends with an underscore, the lexer MUST
report K00017 MalformedFpLit. An underscore between two digits of any
part is valid.

## REQ-5518

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/diagnostics/kotlin/00-lexical/FloatOverflow.kt,
  tests/diagnostics/kotlin/00-lexical/UnsignedAndFloat32LiteralsAccepted.kt]

For a valid Kotlin floating-point literal, rounding to infinity in its
own type MUST NOT trigger K00018 FloatOverflow. Kotlinc accepts this
conversion for both `Float` and `Double`.

## REQ-5519

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/diagnostics/kotlin/00-lexical/FloatUnderflow.kt,
  tests/diagnostics/kotlin/00-lexical/RepresentableFloatLiterals.kt]

For a valid Kotlin floating-point literal, rounding to zero or producing
a representable subnormal in its own type MUST NOT trigger K00019
FloatUnderflow. Kotlinc accepts both conversions for `Float` and
`Double`.

## REQ-5524

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/00-lexical/UnsupportedHexEscape.kt]

When a Kotlin string or char literal contains a backslash-x hex escape,
the lexer MUST report K00024 UnsupportedHexEscape.

## REQ-5525

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/PairedSurrogateEscapesAreClean.kt,
  tests/diagnostics/kotlin/00-lexical/SurrogateCodeUnitEscapesAreClean.kt]

The lexer MUST accept every UTF-16 code unit expressed as a four-digit
Kotlin Unicode escape in a string or char literal, including paired and
unpaired surrogate code units.

## REQ-5526

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/LexerInvalidUnicodeOverflow.kt,
  tests/diagnostics/kotlin/00-lexical/PairedSurrogateEscapesAreClean.kt,
  tests/diagnostics/kotlin/00-lexical/UnicodeEscapeEndsAfterFourDigits.kt]

The lexer MUST end a Kotlin Unicode escape after four hex digits.
Further hex digits are string content inside a string. In a char literal
they MUST produce K00026 LexerInvalidUnicodeOverflow because the literal
can hold only one UTF-16 code unit.

## REQ-5527

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/00-lexical/LexerInvalidHexDigits.kt]

When a Unicode escape in a Kotlin string or char literal ends after one
to three hex digits, the lexer MUST report K00027 LexerInvalidHexDigits.

## REQ-5528

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/UnterminatedInterpolation.kt]

When a Kotlin string interpolation block opened with a dollar brace is
not closed before the end of the file, the lexer MUST report K00028
UnterminatedInterpolation.

## REQ-5529

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/LiteralDollarsInStringTemplates.kt,
  tests/diagnostics/kotlin/00-lexical/MultiDollarInterpolation.kt,
  crates/vlie-parser/tests/it/kotlin_lexer_errors.rs]

The lexer MUST treat dollar signs as ordinary Kotlin string content
unless they form the interpolation prefix immediately before an
identifier, a backtick identifier, or an opening brace. In a run longer
than the required prefix, only the trailing dollar signs can start
interpolation.

## REQ-5530

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/UnterminatedMultilineString.kt]

When a triple-quoted Kotlin raw string is not closed before the end of
the file, the lexer MUST report K00030 UnterminatedMultilineString.

## REQ-5531

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/NewlineInBacktickIdentifier.kt,
  tests/diagnostics/kotlin/00-lexical/UnterminatedBacktickIdentifier.kt]

When an opening backtick in Kotlin source has no closing backtick after
it, the lexer MUST report K00031 UnterminatedBacktickIdentifier.

## REQ-5532

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/EmptyBacktickIdentifier.kt]

When a Kotlin backtick-quoted identifier has nothing between its
backticks, the lexer MUST report K00032 EmptyBacktickIdentifier.

## REQ-5533

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/NewlineInBacktickIdentifier.kt]

When a line terminator occurs between the opening and the closing
backtick of a Kotlin backtick-quoted identifier, the lexer MUST report
K00033 NewlineInBacktickIdentifier.

## REQ-5534

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/LowercaseLongSuffixIsFlagged.kt,
  tests/diagnostics/kotlin/00-lexical/LowercaseLongSuffixOnUnsignedIsFlagged.kt]

When a Kotlin integer literal carries a lowercase l long suffix, bare or
after an unsigned marker, the lexer MUST report K00034 WrongLongSuffix.

## REQ-5535

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/LeadingZeroDecimalIntIsFlagged.kt,
  tests/diagnostics/kotlin/00-lexical/LeadingZeroDecimalFloatIsClean.kt]

When a Kotlin decimal integer literal starts with a zero followed by
more decimal digits, the lexer MUST report K00035
LeadingZeroInDecimalLiteral. A floating-point literal may start with
zeros.
