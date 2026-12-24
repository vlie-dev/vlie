---
artifact: requirements
topic: java-diagnostics-lexical
revised: 2026-12-19
---

# Java Diagnostics Lexical requirements

## REQ-4040

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/00-lexical/UnexpectedChar_fffe.java,
  tests/diagnostics/java/00-lexical/UnexpectedChar_hash.java,
  tests/diagnostics/java/00-lexical/UnexpectedChar_nbsp.java]

When a character outside a literal cannot begin any Java token,
including non-ASCII whitespace, the lexer MUST report J00001
UnexpectedChar on that one-character range.

## REQ-4041

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/00-lexical/IllegalChar_del.java,
  tests/diagnostics/java/00-lexical/IllegalChar_del_between_tokens.java,
  tests/diagnostics/java/00-lexical/IllegalChar_ff.java]

When a NUL byte, a C0 control character that is not Java whitespace
(U+0001-U+0008, U+000B, U+000C, U+000E-U+001F), or DEL (U+007F) appears
outside a literal, the lexer MUST report J00002 IllegalChar.

## REQ-4042

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/00-lexical/IllegalNonAsciiDigit.java,
  tests/diagnostics/java/00-lexical/IllegalNonAsciiDigit_arabic.java,
  tests/diagnostics/java/00-lexical/IllegalNonAsciiDigit_mixed.java]

When a numeric literal contains a Unicode decimal digit (`Nd`) that is
not ASCII `0`-`9`, the lexer MUST report J00003 IllegalNonAsciiDigit.

## REQ-4043

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/00-lexical/IllegalLineContinuation.java,
  tests/diagnostics/java/00-lexical/IllegalLineContinuation_end.java,
  tests/diagnostics/java/00-lexical/IllegalLineContinuation_multi.java]

When a string or character literal reaches a line terminator or end of
file before its closing quote, the lexer MUST report J00004
UnterminatedString.

## REQ-4044

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/00-lexical/UnterminatedBlockComment.java,
  tests/diagnostics/java/00-lexical/UnterminatedBlockComment_javadoc.java,
  tests/diagnostics/java/00-lexical/UnterminatedBlockComment_multiline.java]

When a block comment opened with `/*` reaches end of file without `*/`,
the lexer MUST report J00005 UnterminatedBlockComment.

## REQ-4045

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/00-lexical/EmptyCharLiteral.java,
  tests/diagnostics/java/00-lexical/EmptyCharLiteral_assign.java,
  tests/diagnostics/java/00-lexical/EmptyCharLiteral_return.java]

When a character literal has its closing quote immediately after its
opening quote, the lexer MUST report J00008 EmptyCharLiteral.

## REQ-4046

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/00-lexical/IllegalLineEndInCharLit.java,
  tests/diagnostics/java/00-lexical/IllegalLineEndInCharLit_cr.java,
  tests/diagnostics/java/00-lexical/IllegalLineEndInCharLit_return.java]

When a line terminator follows the opening quote of a character literal
before any content, the lexer MUST report J00009
IllegalLineEndInCharLit.

## REQ-4047

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/00-lexical/MultipleSurrogates.java,
  tests/diagnostics/java/00-lexical/MultipleSurrogates_return.java,
  tests/diagnostics/java/00-lexical/MultipleSurrogates_wave.java]

When a character literal holds a code point above U+FFFF, which needs
more than one UTF-16 code unit, the lexer MUST report J00010
MultipleSurrogates.

## REQ-4048

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/00-lexical/InvalidNumericLiteral_bin.java,
  tests/diagnostics/java/00-lexical/InvalidNumericLiteral_hex_space.java,
  tests/diagnostics/java/00-lexical/InvalidNumericLiteral_letter_o_negative.java]

When a `0x`, `0b`, or `0o` numeric prefix is followed by no base digit
and then by ASCII whitespace or end of file, the lexer MUST report
J00011 InvalidNumericLiteral.

## REQ-4049

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/00-lexical/ExpectedHexDigit.java,
  tests/diagnostics/java/00-lexical/ExpectedHexDigit_q.java,
  tests/diagnostics/java/00-lexical/ExpectedHexDigit_z.java]

When a `0x` prefix is followed by no hex digit and then by a non-hex,
non-whitespace character, the lexer MUST report J00012 ExpectedHexDigit.

## REQ-4050

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/00-lexical/ExpectedDigit.java,
  tests/diagnostics/java/00-lexical/ExpectedDigit_hex.java,
  tests/diagnostics/java/00-lexical/ExpectedDigit_minus.java]

When a floating-point exponent marker (`e`, `E`, `p`, or `P`) and its
optional sign are followed by no digit, the lexer MUST report J00013
ExpectedDigit.

## REQ-4051

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/00-lexical/IllegalBinaryDigit.java,
  tests/diagnostics/java/00-lexical/IllegalBinaryDigit_3.java,
  tests/diagnostics/java/00-lexical/IllegalBinaryDigit_9.java]

When a binary literal after `0b` or `0B` contains a digit other than `0`
or `1`, the lexer MUST report J00015 IllegalBinaryDigit.

## REQ-4052

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/00-lexical/IllegalOctalDigit_8.java,
  tests/diagnostics/java/00-lexical/IllegalOctalDigit_9.java,
  tests/diagnostics/java/00-lexical/IllegalOctalDigit_long.java]

When an octal literal (a leading `0`, or an `0o`/`0O` prefix) contains
the digit `8` or `9`, the lexer MUST report J00016 IllegalOctalDigit.

## REQ-4053

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/00-lexical/MalformedFpLit.java,
  tests/diagnostics/java/00-lexical/MalformedFpLit_four.java,
  tests/diagnostics/java/00-lexical/MalformedFpLit_pi.java]

When a floating-point literal's fractional part is followed by a second
`.` that starts a fraction, exponent, suffix, or a non-identifier
character, the lexer MUST report J00017 MalformedFpLit.

## REQ-4054

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/00-lexical/NumericUnderscoreSequence_after_prefix.java,
  tests/diagnostics/java/00-lexical/NumericUnderscoreSequence_double.java,
  tests/diagnostics/java/00-lexical/NumericUnderscoreSequence_hex.java]

When a numeric literal has a leading or trailing underscore, an
underscore not flanked by ASCII digits on both sides, or two consecutive
underscores, the lexer MUST report J00014 NumericUnderscoreSequence.

## REQ-4055

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/00-lexical/InvalidEscape.java,
  tests/diagnostics/java/00-lexical/InvalidEscape_char.java,
  tests/diagnostics/java/00-lexical/InvalidEscape_eof.java]

When the character after a backslash in a literal is outside the set
`b t n f r " ' \ s`, `0`-`7`, `x`, and `u`, or a lone backslash ends the
file, the lexer MUST report J00006 InvalidEscape.

## REQ-4056

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/00-lexical/InvalidUnicodeEscape.java,
  tests/diagnostics/java/00-lexical/InvalidUnicodeEscape_bare.java,
  tests/diagnostics/java/00-lexical/InvalidUnicodeEscape_comment.java]

When a `\u` escape is followed by no hex digit at all, the lexer MUST
report J00007 InvalidUnicodeEscape.

## REQ-4058

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/00-lexical/UnsupportedHexEscape.java,
  tests/diagnostics/java/00-lexical/UnsupportedHexEscape_bare.java,
  tests/diagnostics/java/00-lexical/UnsupportedHexEscape_char.java]

When a literal contains a `\x` or `\X` escape, the lexer MUST report
J00024 UnsupportedHexEscape.

## REQ-4061

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/00-lexical/LexerInvalidHexDigits.java,
  tests/diagnostics/java/00-lexical/LexerInvalidHexDigits_one.java,
  tests/diagnostics/java/00-lexical/LexerInvalidHexDigits_two.java]

When a `\u` escape ends after one to three hex digits, the lexer MUST
report J00027 LexerInvalidHexDigits.

## REQ-4062

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/00-lexical/UnterminatedTextBlock.java,
  tests/diagnostics/java/00-lexical/UnterminatedTextBlock_content.java,
  tests/diagnostics/java/00-lexical/UnterminatedTextBlock_empty.java]

When a text block opened with `"""` reaches end of file without a
closing `"""`, the lexer MUST report J00018 UnterminatedTextBlock.

## REQ-4063

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/00-lexical/IllegalTextBlockOpen.java,
  tests/diagnostics/java/00-lexical/IllegalTextBlockOpen_spaces.java,
  tests/diagnostics/java/00-lexical/IllegalTextBlockOpen_spaces_then_newline.java]

When a text-block opener `"""` is followed on the same line by a
character other than spaces, tabs, a line terminator, or end of file,
the lexer MUST report J00019 IllegalTextBlockOpen.

## REQ-4064

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/00-lexical/HexFloatWithoutExponent.java,
  tests/diagnostics/java/00-lexical/HexFloatWithoutExponent_float.java,
  tests/diagnostics/java/00-lexical/HexFloatWithoutExponent_long.java]

When a hexadecimal literal has a `.` after its hex digits and no `p` or
`P` binary exponent, the lexer MUST report J00021
HexFloatWithoutExponent.

## REQ-4065

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/00-lexical/IllegalLineContinuation.java,
  tests/diagnostics/java/00-lexical/IllegalLineContinuation_end.java,
  tests/diagnostics/java/00-lexical/IllegalLineContinuation_multi.java]

When a backslash inside a normal string literal is immediately followed
by a line terminator, the lexer MUST report J00022
IllegalLineContinuation.

## REQ-4066

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When an integer literal's value is outside the representable range of
its type, the syntax analysis MUST report J00028 IntegerOverflow, except
when the Java literal `2147483648` is the operand of a unary minus,
where it MUST NOT report J00028 IntegerOverflow so `Integer.MIN_VALUE`
stays expressible.

## REQ-4067

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a floating-point literal's value exceeds its type's finite range
and rounds to infinity, the syntax analysis MUST report J00029
FloatOverflow.

## REQ-4068

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a floating-point literal with non-zero source text rounds to zero
in its type, the syntax analysis MUST report J00030 FloatUnderflow.

## REQ-4069

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/diagnostics.rs]

The Java lexer MUST deliver a complete token stream to the parser for
every input, advancing on every character and never panicking.

## REQ-4072

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- elaborates: [REQ-9720]

When the lines of a text block whose indentation counts begin with
different whitespace characters within the indentation stripped from the
block, the CST validator MUST report the warning J00032
InconsistentTextBlockIndentation at the opening delimiter, in javac's
lint category `text-blocks`, off by default, because javac 25 reports
`compiler.warn.inconsistent.white.space.indentation` there under
`-Xlint:text-blocks` (JLS 3.10.6).

## REQ-4074

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-1091]
- tests: [tests/diagnostics/java/00-lexical/IllegalCharForEncoding.java,
  tests/diagnostics/java/00-lexical/IllegalCharForEncoding_code.java,
  tests/diagnostics/java/00-lexical/IllegalCharForEncoding_comment.java]

When decoding a Java source file from disk finds a byte sequence its
encoding can't map, the lexical analysis MUST report J00033
IllegalCharForEncoding at the replacement character decoding put in its
place, whether it stands in a string literal, a comment or code, with
the sequence's bytes as uppercase hexadecimal pairs and the encoding's
name as the build module's `-encoding` writes it, or `UTF-8` where the
module states none.

javac 25's `BaseFileManager.decode` runs the charset's decoder with
`CodingErrorAction.REPORT` and logs
`compiler.err.illegal.char.for.encoding` at `dest.limit()`, the decoded
position, with the bytes formatted `%02X` and `encName`, the option as
written, then puts U+FFFD in the text and goes on; javac 25.0.5 reports
`FF, UTF-8` at 2:18 for `"a\xffb"`, `E9, UTF-8` at 3:11 in a comment and
`FE, UTF-8` at 4:15 after `int x = 1;`.

## REQ-4075

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-4074]
- tests: [tests/diagnostics/java/00-lexical/IllegalCharForEncoding.java,
  tests/diagnostics/java/00-lexical/IllegalCharForEncoding_code.java,
  tests/diagnostics/java/00-lexical/IllegalCharForEncoding_comment.java]

When a Java source file decodes as UTF-8, J00033 MUST report one
sequence for a lead byte and the continuation bytes before the byte that
breaks it, or before the end of the file, one sequence of three bytes
for an encoded surrogate, and one sequence for each other byte that
starts no well-formed character, such as each byte of an overlong form
or of a code point above U+10FFFF.

The Java platform's UTF-8 decoder, `sun.nio.cs.UTF_8`, sizes a malformed
result so, and `CharsetDecoder.decode` reports the bytes left at the end
of input as one; javac 25.0.5 reports `E282` for `\xe2\x82b`, `C0` and
`AF` for `\xc0\xaf`, `EDA080` for `\xed\xa0\x80`, `F4`, `90`, `80` and
`80` for `\xf4\x90\x80\x80`, and `F09F98` for `\xf0\x9f\x98` before a
quote.

## REQ-4076

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-4074]
- tests: [tests/diagnostics/java/00-lexical/UnexpectedChar_fffe.java,
  tests/diagnostics/java/00-lexical/UnexpectedChar_hash.java,
  tests/diagnostics/java/00-lexical/UnexpectedChar_nbsp.java]

When J00033 is reported at a replacement character that stands in code,
the lexical analysis MUST NOT also report J00001 UnexpectedChar for that
character.

javac's `Log` reports one error per source position, and
`BaseFileManager.decode` logs before the scanner reads the text, so the
scanner's `compiler.err.illegal.char` for U+FFFD at the same position is
dropped; javac 25.0.5 reports only `illegal.char.for.encoding` at 4:15
for a stray `\xfe` after `int x = 1;`.

## REQ-4077

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-4074]
- tests: [tests/diagnostics/java/00-lexical/IllegalCharForEncoding.java,
  tests/diagnostics/java/00-lexical/IllegalCharForEncoding_code.java,
  tests/diagnostics/java/00-lexical/IllegalCharForEncoding_comment.java]

When a build module passes `-encoding` naming US-ASCII, J00033 MUST
report each byte above `0x7F` in its files as one sequence.

The Java platform's `US_ASCII` decoder rejects every byte above `0x7F`,
one at a time; javac 25.0.5 reports each of the five non-ASCII bytes of
`"café €"` in UTF-8 under `-encoding US-ASCII`.

## REQ-4078

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-4074]
- tests: [tests/diagnostics/java/00-lexical/IllegalCharForEncoding.java,
  tests/diagnostics/java/00-lexical/IllegalCharForEncoding_code.java,
  tests/diagnostics/java/00-lexical/IllegalCharForEncoding_comment.java]

When a build module passes `-encoding` naming windows-1252, J00033 MUST
report each of the bytes `0x81`, `0x8D`, `0x8F`, `0x90` and `0x9D` in
its files as one sequence, and no other byte.

The Java platform's `windows-1252` table maps no character to those five
bytes and one to every other; javac 25.0.5 reports `81`, `8D`, `8F`,
`90` and `9D` and reads `80` as `€` under `-encoding Cp1252`.

## REQ-4079

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-4074]
- tests: [tests/diagnostics/java/00-lexical/IllegalCharForEncoding.java,
  tests/diagnostics/java/00-lexical/IllegalCharForEncoding_code.java,
  tests/diagnostics/java/00-lexical/IllegalCharForEncoding_comment.java]

When a build module passes `-encoding` naming ISO-8859-1, J00033 MUST
NOT be reported for its files.

The Java platform's `ISO_8859_1` decoder maps every byte to the code
point of its value; javac 25.0.5 reports no decoding error for the bytes
`FF`, `E9` and `FE` under `-encoding latin1`.

## REQ-4081

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-9720]

When a line of a text block's content keeps text past the indentation
that stripping removes, and that text ends in whitespace, the CST
validator MUST report the warning J00031 TrailingWhitespaceInTextBlock
at the opening delimiter, in javac's lint category `text-blocks`, off by
default, because javac 25's `TextBlockSupport.checkWhitespace` reports
`compiler.warn.trailing.white.space.will.be.removed` there under
`-Xlint:text-blocks` (JLS 3.10.6). The content runs from after the
opening delimiter's line terminator to the closing delimiter, read with
its `\uXXXX` escapes translated, so an escaped carriage return ends a
line, split into lines as Java's `String.split("\\R")` splits it, so a
vertical tab, a form feed, `\u0085` and the line and paragraph
separators end a line too, and with the empty lines at its end dropped.
The indentation is none when the content ends with a line terminator,
and otherwise the least of the last line's and every non-blank line's.
Whitespace is Java's `Character.isWhitespace`. So a blank line longer
than the indentation, whitespace before a closing delimiter on a content
line, and a closing delimiter line indented deeper than the content each
report, and a blank line as long as the indentation or shorter doesn't.
