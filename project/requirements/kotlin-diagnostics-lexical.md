---
artifact: requirements
topic: kotlin-diagnostics-lexical
revised: 2026-12-29
---

# Kotlin Diagnostics Lexical requirements

## REQ-5501

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/UnexpectedChar_identifier_part.kt,
  tests/diagnostics/kotlin/00-lexical/UnexpectedChar_identifier_part_negative.kt,
  tests/diagnostics/kotlin/00-lexical/UnexpectedChar_line_separator.kt,
  tests/diagnostics/kotlin/00-lexical/UnexpectedChar_nonascii_space.kt,
  tests/diagnostics/kotlin/00-lexical/UnexpectedChar_number_form.kt,
  tests/diagnostics/kotlin/00-lexical/UnexpectedChar_unexpected_character.kt,
  tests/diagnostics/kotlin/00-lexical/UnexpectedChar_unicode_letter.kt]

When a Kotlin source character outside a literal cannot begin any token,
including non-ASCII whitespace, the lexer MUST report K00001
UnexpectedChar.

## REQ-5502

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/IllegalChar_ascii_whitespace.kt,
  tests/diagnostics/kotlin/00-lexical/IllegalChar_control_character.kt,
  tests/diagnostics/kotlin/00-lexical/IllegalChar_nul_character.kt,
  tests/diagnostics/kotlin/00-lexical/IllegalChar_vertical_tab.kt]

When a NUL byte or a control character that is not Kotlin whitespace
appears outside a literal, the lexer MUST report K00002 IllegalChar.

## REQ-5503

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/IllegalNonAsciiDigit_ascii_digit.kt,
  tests/diagnostics/kotlin/00-lexical/IllegalNonAsciiDigit_nonascii_leading_digit.kt]

When a non-ASCII decimal digit appears where a Kotlin numeric literal
would begin, the lexer MUST report K00003 IllegalNonAsciiDigit.

## REQ-5504

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/UnterminatedString_character_at_eof.kt,
  tests/diagnostics/kotlin/00-lexical/UnterminatedString_character_before_newline.kt,
  tests/diagnostics/kotlin/00-lexical/UnterminatedString_character_escape_at_eof.kt,
  tests/diagnostics/kotlin/00-lexical/UnterminatedString_closed_literals.kt,
  tests/diagnostics/kotlin/00-lexical/UnterminatedString_multiple_character_literal.kt,
  tests/diagnostics/kotlin/00-lexical/UnterminatedString_newline_in_string.kt,
  tests/diagnostics/kotlin/00-lexical/UnterminatedString_next_line_is_a_new_statement.kt,
  tests/diagnostics/kotlin/00-lexical/UnterminatedString_string_at_eof.kt]

When a single-line Kotlin string literal is not closed before a newline
or the end of the file, the lexer MUST report K00004 UnterminatedString.

## REQ-5505

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/UnterminatedBlockComment_nested_comment.kt,
  tests/diagnostics/kotlin/00-lexical/UnterminatedBlockComment_unclosed_block_comment.kt,
  tests/diagnostics/kotlin/00-lexical/UnterminatedBlockComment_unclosed_doc_comment.kt,
  tests/diagnostics/kotlin/00-lexical/UnterminatedBlockComment_unclosed_outer_comment.kt]

When a Kotlin block comment reaches the end of the file before its
nesting depth returns to zero, the lexer MUST report K00005
UnterminatedBlockComment.

## REQ-5506

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/IllegalLineEndInCharLit_escaped_line_end.kt,
  tests/diagnostics/kotlin/00-lexical/InvalidEscape_before_line_end.kt,
  tests/diagnostics/kotlin/00-lexical/InvalidEscape_form_feed_escape.kt,
  tests/diagnostics/kotlin/00-lexical/InvalidEscape_raw_backslash.kt,
  tests/diagnostics/kotlin/00-lexical/InvalidEscape_supported_escapes.kt,
  tests/diagnostics/kotlin/00-lexical/InvalidEscape_unknown_character_escape.kt,
  tests/diagnostics/kotlin/00-lexical/InvalidEscape_unknown_string_escape.kt]

When the character after a backslash in a Kotlin string or char literal
is none of n, t, r, backslash, single quote, double quote, dollar, b, or
u, the lexer MUST report K00006 InvalidEscape. A form feed has no escape
in Kotlin, so `\f` is invalid.

## REQ-5507

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/InvalidUnicodeEscape_empty_character_unicode_escape.kt,
  tests/diagnostics/kotlin/00-lexical/InvalidUnicodeEscape_unicode_escape_at_eof.kt,
  tests/diagnostics/kotlin/00-lexical/InvalidUnicodeEscape_zero_hex_digits.kt,
  tests/diagnostics/kotlin/00-lexical/MultipleSurrogates_surrogate_code_unit.kt]

When a Unicode escape in a Kotlin string or char literal has no hex
digit after its u, the lexer MUST report K00007 InvalidUnicodeEscape.

## REQ-5508

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/EmptyCharLiteral_empty_character.kt,
  tests/diagnostics/kotlin/00-lexical/EmptyCharLiteral_one_character.kt]

When a Kotlin character literal has nothing between its quotes, the
lexer MUST report K00008 EmptyCharLiteral.

## REQ-5509

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/IllegalLineEndInCharLit_carriage_return_character.kt,
  tests/diagnostics/kotlin/00-lexical/IllegalLineEndInCharLit_crlf_character.kt,
  tests/diagnostics/kotlin/00-lexical/IllegalLineEndInCharLit_escaped_line_end.kt,
  tests/diagnostics/kotlin/00-lexical/IllegalLineEndInCharLit_line_feed_character.kt]

When a Kotlin character literal contains an actual line break before its
closing quote, the lexer MUST report K00009 IllegalLineEndInCharLit.

## REQ-5510

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/MultipleSurrogates_bmp_character.kt,
  tests/diagnostics/kotlin/00-lexical/MultipleSurrogates_supplementary_character.kt,
  tests/diagnostics/kotlin/00-lexical/MultipleSurrogates_surrogate_code_unit.kt]

When a Kotlin character literal holds a code point that needs more than
one UTF-16 code unit, the lexer MUST report K00010 MultipleSurrogates.

## REQ-5511

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/InvalidNumericLiteral_bare_hex_prefix.kt,
  tests/diagnostics/kotlin/00-lexical/InvalidNumericLiteral_binary_prefix_at_eof.kt,
  tests/diagnostics/kotlin/00-lexical/InvalidNumericLiteral_binary_prefix_before_letter.kt,
  tests/diagnostics/kotlin/00-lexical/InvalidNumericLiteral_empty_radix_before_punctuation.kt,
  tests/diagnostics/kotlin/00-lexical/InvalidNumericLiteral_empty_radix_with_suffix.kt,
  tests/diagnostics/kotlin/00-lexical/InvalidNumericLiteral_hex_prefix_at_eof.kt,
  tests/diagnostics/kotlin/00-lexical/InvalidNumericLiteral_populated_radix.kt,
  tests/layers/lexer/kotlin/BinaryLiteralBoundaries.kt,
  tests/layers/lexer/kotlin/lex_binary_prefix_eof.kt,
  tests/layers/lexer/kotlin/lex_numeric_boundaries.kt]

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
- tests:
  [tests/diagnostics/kotlin/00-lexical/ExpectedHexDigit_hex_digit.kt,
  tests/diagnostics/kotlin/00-lexical/ExpectedHexDigit_nonhex_after_prefix.kt]

When a Kotlin 0x prefix is followed by no hex digit and then by an
alphanumeric character or an underscore, the lexer MUST report K00012
ExpectedHexDigit.

## REQ-5513

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/ExpectedDigit_exponent_only_underscores.kt,
  tests/diagnostics/kotlin/00-lexical/ExpectedDigit_fraction_exponent_empty.kt,
  tests/diagnostics/kotlin/00-lexical/ExpectedDigit_signed_empty_exponent.kt,
  tests/diagnostics/kotlin/00-lexical/ExpectedDigit_signed_exponent.kt,
  tests/diagnostics/kotlin/00-lexical/ExpectedDigit_whole_exponent_empty.kt]

When a Kotlin floating-point exponent marker and its optional sign are
followed by no digit, the lexer MUST report K00013 ExpectedDigit.

## REQ-5514

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/NumericUnderscoreSequence_decimal_underscore_before_long.kt,
  tests/diagnostics/kotlin/00-lexical/NumericUnderscoreSequence_identifier_initial_underscore.kt,
  tests/diagnostics/kotlin/00-lexical/NumericUnderscoreSequence_interior_underscores.kt,
  tests/diagnostics/kotlin/00-lexical/NumericUnderscoreSequence_radix_leading_underscore.kt,
  tests/diagnostics/kotlin/00-lexical/NumericUnderscoreSequence_radix_trailing_underscore.kt,
  tests/diagnostics/kotlin/00-lexical/NumericUnderscoreSequence_trailing_decimal_underscore.kt]

When the digits of a Kotlin decimal, hex, or binary integer literal
start or end with an underscore, the lexer MUST report K00014
NumericUnderscoreSequence. A run of underscores between two digits is
valid.

## REQ-5515

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/IllegalBinaryDigit_binary_digits.kt,
  tests/diagnostics/kotlin/00-lexical/IllegalBinaryDigit_nonbinary_digit.kt]

When a Kotlin binary literal contains a digit from 2 through 9, the
lexer MUST report K00015 IllegalBinaryDigit.

## REQ-5516

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/literals.rs,
  tests/diagnostics/kotlin/00-lexical/IntegerOverflow_continues_after_overflow.kt,
  tests/diagnostics/kotlin/00-lexical/IntegerOverflow_negative_magnitude_overflow.kt,
  tests/diagnostics/kotlin/00-lexical/IntegerOverflow_signed_binary_overflow.kt,
  tests/diagnostics/kotlin/00-lexical/IntegerOverflow_signed_decimal_overflow.kt,
  tests/diagnostics/kotlin/00-lexical/IntegerOverflow_signed_hex_overflow.kt,
  tests/diagnostics/kotlin/00-lexical/IntegerOverflow_signed_maxima.kt,
  tests/diagnostics/kotlin/00-lexical/IntegerOverflow_unsigned_decimal_and_hex_overflow.kt,
  tests/diagnostics/kotlin/00-lexical/IntegerOverflow_unsigned_maxima.kt,
  tests/diagnostics/kotlin/00-lexical/IntegerOverflow_unsigned_promotion.kt,
  tests/diagnostics/kotlin/00-lexical/IntegerOverflow_unsigned_radix_overflow.kt,
  tests/diagnostics/kotlin/00-lexical/InvalidNumericLiteral_bare_hex_prefix.kt]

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
- tests:
  [tests/diagnostics/kotlin/00-lexical/MalformedFpLit_exponent_underscore.kt,
  tests/diagnostics/kotlin/00-lexical/MalformedFpLit_interior_exponent_underscore.kt,
  tests/diagnostics/kotlin/00-lexical/MalformedFpLit_interior_fraction_underscore.kt,
  tests/diagnostics/kotlin/00-lexical/MalformedFpLit_suffix_underscore.kt,
  tests/diagnostics/kotlin/00-lexical/MalformedFpLit_trailing_fraction_underscore.kt]

When the whole part, the fraction, or the exponent of a Kotlin
floating-point literal starts or ends with an underscore, the lexer MUST
report K00017 MalformedFpLit. An underscore between two digits of any
part is valid.

## REQ-5518

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/diagnostics/kotlin/00-lexical/FloatOverflow_infinity.kt,
  tests/diagnostics/kotlin/00-lexical/IntegerOverflow_unsigned_maxima.kt]

For a valid Kotlin floating-point literal, rounding to infinity in its
own type MUST NOT trigger K00018 FloatOverflow. Kotlinc accepts this
conversion for both `Float` and `Double`.

## REQ-5519

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/FloatUnderflow_representable_subnormal.kt,
  tests/diagnostics/kotlin/00-lexical/FloatUnderflow_rounded_zero.kt]

For a valid Kotlin floating-point literal, rounding to zero or producing
a representable subnormal in its own type MUST NOT trigger K00019
FloatUnderflow. Kotlinc accepts both conversions for `Float` and
`Double`.

## REQ-5524

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/UnsupportedHexEscape_escaped_backslash.kt,
  tests/diagnostics/kotlin/00-lexical/UnsupportedHexEscape_hex_character_escape.kt,
  tests/diagnostics/kotlin/00-lexical/UnsupportedHexEscape_hex_escape_no_digits.kt,
  tests/diagnostics/kotlin/00-lexical/UnsupportedHexEscape_hex_string_escape.kt,
  tests/diagnostics/kotlin/00-lexical/UnsupportedHexEscape_raw_hex_content.kt]

When a Kotlin string or char literal contains a backslash-x hex escape,
the lexer MUST report K00024 UnsupportedHexEscape.

## REQ-5525

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/LexerInvalidUnicodeOverflow_paired_surrogate_escapes.kt,
  tests/diagnostics/kotlin/00-lexical/MultipleSurrogates_surrogate_code_unit.kt]

The lexer MUST accept every UTF-16 code unit expressed as a four-digit
Kotlin Unicode escape in a string or char literal, including paired and
unpaired surrogate code units.

## REQ-5526

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/LexerInvalidUnicodeOverflow_extra_digit_in_character_literal.kt,
  tests/diagnostics/kotlin/00-lexical/LexerInvalidUnicodeOverflow_extra_digit_in_string.kt,
  tests/diagnostics/kotlin/00-lexical/LexerInvalidUnicodeOverflow_paired_surrogate_escapes.kt,
  tests/diagnostics/kotlin/00-lexical/MultipleSurrogates_surrogate_code_unit.kt]

The lexer MUST end a Kotlin Unicode escape after four hex digits.
Further hex digits are string content inside a string. In a char literal
they MUST produce K00026 LexerInvalidUnicodeOverflow because the literal
can hold only one UTF-16 code unit.

## REQ-5527

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/LexerInvalidHexDigits_short_character_unicode_escape.kt,
  tests/diagnostics/kotlin/00-lexical/LexerInvalidHexDigits_short_unicode_escape.kt,
  tests/diagnostics/kotlin/00-lexical/MultipleSurrogates_surrogate_code_unit.kt]

When a Unicode escape in a Kotlin string or char literal ends after one
to three hex digits, the lexer MUST report K00027 LexerInvalidHexDigits.

## REQ-5528

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/UnterminatedInterpolation_literal_dollar.kt,
  tests/diagnostics/kotlin/00-lexical/UnterminatedInterpolation_multidollar_closed.kt,
  tests/diagnostics/kotlin/00-lexical/UnterminatedInterpolation_nested_expression.kt,
  tests/diagnostics/kotlin/00-lexical/UnterminatedInterpolation_nested_string_at_eof.kt,
  tests/diagnostics/kotlin/00-lexical/UnterminatedInterpolation_unclosed_expression.kt]

When a Kotlin string interpolation block opened with a dollar brace is
not closed before the end of the file, the lexer MUST report K00028
UnterminatedInterpolation.

## REQ-5529

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/UnterminatedInterpolation_literal_dollar.kt,
  tests/diagnostics/kotlin/00-lexical/UnterminatedInterpolation_multidollar_closed.kt,
  tests/layers/lexer/kotlin/lex_interpolation_dollars.kt]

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
  [tests/diagnostics/kotlin/00-lexical/UnterminatedMultilineString_closed_raw_string.kt,
  tests/diagnostics/kotlin/00-lexical/UnterminatedMultilineString_unclosed_raw_string.kt]

When a triple-quoted Kotlin raw string is not closed before the end of
the file, the lexer MUST report K00030 UnterminatedMultilineString.

## REQ-5531

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/NewlineInBacktickIdentifier_closing_backtick_after_newline.kt,
  tests/diagnostics/kotlin/00-lexical/UnterminatedBacktickIdentifier_closed_backtick.kt,
  tests/diagnostics/kotlin/00-lexical/UnterminatedBacktickIdentifier_missing_closing_backtick.kt]

When an opening backtick in Kotlin source has no closing backtick after
it, the lexer MUST report K00031 UnterminatedBacktickIdentifier.

## REQ-5532

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/EmptyBacktickIdentifier_empty_name.kt,
  tests/diagnostics/kotlin/00-lexical/EmptyBacktickIdentifier_nonempty_backtick.kt]

When a Kotlin backtick-quoted identifier has nothing between its
backticks, the lexer MUST report K00032 EmptyBacktickIdentifier.

## REQ-5533

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/NewlineInBacktickIdentifier_closing_backtick_after_newline.kt,
  tests/diagnostics/kotlin/00-lexical/NewlineInBacktickIdentifier_same_line_backtick.kt]

When a line terminator occurs between the opening and the closing
backtick of a Kotlin backtick-quoted identifier, the lexer MUST report
K00033 NewlineInBacktickIdentifier.

## REQ-5534

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/WrongLongSuffix_radix_lowercase_suffix.kt,
  tests/diagnostics/kotlin/00-lexical/WrongLongSuffix_signed_lowercase_suffix.kt,
  tests/diagnostics/kotlin/00-lexical/WrongLongSuffix_unsigned_lowercase_suffix.kt,
  tests/diagnostics/kotlin/00-lexical/WrongLongSuffix_unsigned_uppercase_suffix.kt,
  tests/diagnostics/kotlin/00-lexical/WrongLongSuffix_uppercase_suffix.kt]

When a Kotlin integer literal carries a lowercase l long suffix, bare or
after an unsigned marker, the lexer MUST report K00034 WrongLongSuffix.

## REQ-5535

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/00-lexical/LeadingZeroInDecimalLiteral_grouped_leading_zero.kt,
  tests/diagnostics/kotlin/00-lexical/LeadingZeroInDecimalLiteral_leading_zero_float.kt,
  tests/diagnostics/kotlin/00-lexical/LeadingZeroInDecimalLiteral_leading_zero_integer.kt,
  tests/diagnostics/kotlin/00-lexical/LeadingZeroInDecimalLiteral_radix_leading_zero.kt,
  tests/diagnostics/kotlin/00-lexical/LeadingZeroInDecimalLiteral_single_zero.kt,
  tests/diagnostics/kotlin/00-lexical/LeadingZeroInDecimalLiteral_suffix_only_float.kt,
  tests/diagnostics/kotlin/00-lexical/LeadingZeroInDecimalLiteral_zero_fraction.kt]

When a Kotlin decimal integer literal starts with a zero followed by
more decimal digits, the lexer MUST report K00035
LeadingZeroInDecimalLiteral. A floating-point literal may start with
zeros.
