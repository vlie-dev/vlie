---
id: SPC-1020
artifact: spec
status: live
revised: 2026-12-20
states:
  [
    REQ-4040,
    REQ-4041,
    REQ-4042,
    REQ-4043,
    REQ-4044,
    REQ-4045,
    REQ-4046,
    REQ-4047,
    REQ-4048,
    REQ-4049,
    REQ-4050,
    REQ-4051,
    REQ-4052,
    REQ-4053,
    REQ-4054,
    REQ-4055,
    REQ-4056,
    REQ-4058,
    REQ-4061,
    REQ-4062,
    REQ-4063,
    REQ-4064,
    REQ-4065,
    REQ-4066,
    REQ-4067,
    REQ-4068,
    REQ-4069,
    REQ-4072,
    REQ-4074,
    REQ-4075,
    REQ-4076,
    REQ-4077,
    REQ-4078,
    REQ-4079,
    REQ-4081,
  ]
---

# Java lexical diagnostics (theme 00)

## Status

| Field                         | Value                                                                                                                                                                                 |
| ----------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implemented codes (`kind.rs`) | **29** descriptors (**27** `Error`, **2** `Warning`), all emitted (`J00001`–`J00019`, `J00021`–`J00022`, `J00024`, `J00027`–`J00033`)                                                 |
| Unassigned sequence holes     | `J00020` (the first unescaped `"""` closes a text block), `J00023`, `J00025`, `J00026` (inputs accepted by JLS §3.10)                                                                 |
| Emitting crates               | `vlie-parser` (`lexer/java/mod.rs`, `lexer/java/number.rs`, `lexer/java/string.rs`, `lexer/java_cursor.rs`, `queries.rs`, `analysis/java/literals.rs`, `analysis/java/text_block.rs`) |

All 29 emitted codes in theme `00` have active descriptors in
`crates/vlie-common/src/diagnostics/kind.rs`, requirements in force, and
gold fixtures under `tests/diagnostics/java/00-lexical/`.

## Scope

Theme `00` covers Java lexical and literal-token diagnostics: characters
that cannot begin a token, malformed or out-of-range numeric literals,
invalid escapes, unterminated literals or comments, text-block
whitespace warnings, and undecodable input bytes. The theme defines 29
descriptors in `crates/vlie-common/src/diagnostics/kind.rs`
(`J00001`–`J00033`, excluding the permanently unassigned `J00020`,
`J00023`, `J00025`, and `J00026`). The whole-catalog contract lives in
`SPC-1000`.

## Boundary

- **Lexer model by-products**: While `token_stream`
  (`crates/vlie-parser/src/lexer/java/mod.rs`) tokenizes the source,
  per-token scanners in `lexer/java/mod.rs`, `lexer/java/number.rs`, and
  `lexer/java/string.rs` return an optional `DiagnosticKind` attached to
  the token's byte range, and `JavaCursor` (`lexer/java_cursor.rs`)
  collects malformed `\u` escapes across the entire file (comments
  included). `lexer_diagnostics` (`crates/vlie-parser/src/queries.rs`)
  surfaces these alongside `J00033` byte-decoding errors from
  `SourceFile::undecodable`.
- **Total recovery**: The lexer advances on malformed source and returns
  a complete token stream to the parser (`REQ-4069`). If token dispatch
  stalls, the lexer driver asserts in debug builds. In release builds it
  consumes one decoded character as an `ERROR` token and uses `J00001`
  when dispatch supplies no diagnostic (`SPC-0410`).
- **Splitting `javac` umbrella keys**: Vlie intentionally splits
  `javac`'s umbrella lexical keys into narrower codes—`illegal.esc.char`
  into `J00006`, `J00022`, and `J00024`; `illegal.unicode.esc` into
  `J00007` and `J00027`; and `malformed.fp.lit` into `J00013` and
  `J00021`—rather than mirroring `javac` 1:1, because finer-grained
  codes enable sharper, condition- and context-specific diagnostics and
  fixes. As a trade-off, multiple Vlie codes map many-to-one onto a
  single `javac` umbrella key in `Counterpart::Javac`, so oracle pairing
  relies on many-to-one key mapping rather than 1:1 code identity.
  Collapse a split if a downstream consumer requires strict 1:1 mapping
  from Vlie codes to `javac` keys, or if the lexer cannot reliably
  distinguish two split sibling conditions at the site, causing fixtures
  to fire the wrong sibling code. Codes `J00023`, `J00025`, and `J00026`
  are permanently unassigned because JLS §3.10 accepts those inputs.
- **CST validator literal range checks**: `J00028`, `J00029`, and
  `J00030` are emitted after parsing by
  `crates/vlie-parser/src/analysis/java/literals.rs` (`stage = Parser`
  in `kind.rs`) and grouped in theme `00` because they concern numeric
  literal tokens.
- **Severities**: Every code in theme `00` has default severity `Error`
  except `J00031` and `J00032`, which have default severity `Warning`.
- **CST validator text-block whitespace warnings**: `J00031` and
  `J00032` are emitted by
  `crates/vlie-parser/src/analysis/java/text_block.rs`
  (`level = Warning`, `lint = "text-blocks"`, `stage = Parser`), off by
  default. Both read a text block's content as `javac`'s
  `TextBlockSupport.checkWhitespace` does before stripping (JLS
  §3.10.6): the content runs from after the opening delimiter's line
  terminator to the closing delimiter, split into lines as
  `String.split("\\R")` splits it (so vertical tab, form feed, `\u0085`,
  and Unicode line/paragraph separators end a line), trailing empty
  lines are dropped, and the stripped indentation is `0` when the
  content ends with a line terminator or else the minimum indentation
  across the last line and every non-blank line. Whitespace follows
  Java's `Character.isWhitespace`. Both translate `\uXXXX` escapes first
  (JLS §3.3), report at the opening delimiter, and cannot be silenced by
  `@SuppressWarnings("text-blocks")` (matching `javac`, `REQ-3434`).

## Behaviour

### Characters

| Code     | Name           | Fires when                                                                                                                                                                                                                                                                   | Scanner                       | javac ref                   | Req      |
| -------- | -------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------- | --------------------------- | -------- |
| `J00001` | UnexpectedChar | the code point falls through every branch of `lex_java_token` (BOM, control char, whitespace, newline, comment, identifier, number, `.`, quote, operator); non-ASCII whitespace such as NBSP lands here                                                                      | `lex_java_token` trailing arm | `compiler.err.illegal.char` | REQ-4040 |
| `J00002` | IllegalChar    | the `is_illegal_char` guard, checked before any other branch, matches NUL, U+0001–U+0008, U+000B, U+000E–U+001F, or DEL (U+007F) between tokens; form feed is white space, an identifier-ignorable one inside an identifier is part of it, and non-ASCII spaces are excluded | `lex_java_token`              | `compiler.err.illegal.char` | REQ-4041 |

### Literals and comments

| Code     | Name                     | Fires when                                                                                     | Scanner                               | javac ref                                                         | Req      |
| -------- | ------------------------ | ---------------------------------------------------------------------------------------------- | ------------------------------------- | ----------------------------------------------------------------- | -------- |
| `J00004` | UnterminatedString       | EOF or a bare `\n`/`\r` before the closing `"`, or EOL/EOF before the closing `'`              | `lex_string_body`, `lex_char_literal` | `compiler.err.unclosed.char.lit`, `compiler.err.unclosed.str.lit` | REQ-4043 |
| `J00005` | UnterminatedBlockComment | after `/*`, EOF is reached without `*/`; the caller emits on failure                           | `lex_block_comment`                   | `compiler.err.unclosed.comment`                                   | REQ-4044 |
| `J00008` | EmptyCharLiteral         | the character after the opening `'` is the closing `'`                                         | `lex_char_literal`                    | `compiler.err.empty.char.lit`                                     | REQ-4045 |
| `J00009` | IllegalLineEndInCharLit  | `\n` or `\r` right after the opening `'`                                                       | `lex_char_literal`                    | `compiler.err.illegal.line.end.in.char.lit`                       | REQ-4046 |
| `J00010` | MultipleSurrogates       | the single content character has `len_utf16 > 1` (above U+FFFF)                                | `lex_char_literal`                    | `compiler.err.illegal.char.literal.multiple.surrogates`           | REQ-4047 |
| `J00018` | UnterminatedTextBlock    | after the opening `"""`, the content loop reaches EOF                                          | `lex_text_block`                      | `compiler.err.unclosed.text.block`                                | REQ-4062 |
| `J00019` | IllegalTextBlockOpen     | after the opener and any spaces or tabs, a character that is neither a line terminator nor EOF | `lex_text_block`                      | `compiler.err.illegal.text.block.open`                            | REQ-4063 |
| `J00022` | IllegalLineContinuation  | in a normal string, `\` is immediately followed by `\n`/`\r`, checked before `lex_escape`      | `lex_string_body`                     | `compiler.err.illegal.esc.char`, `compiler.err.unclosed.str.lit`  | REQ-4065 |

### Numeric literals

| Code     | Name                      | Fires when                                                                                                                                                                                                                                                         | Scanner                            | javac ref                                                               | Req      |
| -------- | ------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------- | ----------------------------------------------------------------------- | -------- |
| `J00003` | IllegalNonAsciiDigit      | the decimal run, consumed with a predicate that also accepts `is_numeric && !is_ascii_digit`, contains an `Nd` digit that is not ASCII `0`–`9`                                                                                                                     | `lex_number`                       | `compiler.err.illegal.nonascii.digit`                                   | REQ-4042 |
| `J00011` | InvalidNumericLiteral     | no base digit after `0x`/`0b` and the next character is ASCII whitespace or EOF                                                                                                                                                                                    | `lex_hex_number`, `lex_bin_number` | `compiler.err.invalid.binary.number`, `compiler.err.invalid.hex.number` | REQ-4048 |
| `J00012` | ExpectedHexDigit          | no hex digit after `0x` and the next character is non-hex and non-whitespace                                                                                                                                                                                       | `lex_hex_number`                   | `compiler.err.invalid.hex.number`, `compiler.err.expected`              | REQ-4049 |
| `J00013` | ExpectedDigit             | no digit after an exponent marker and optional sign, in the decimal or hex `p` path                                                                                                                                                                                | `lex_float_exponent`               | `compiler.err.malformed.fp.lit`                                         | REQ-4050 |
| `J00014` | NumericUnderscoreSequence | `has_illegal_underscore` finds a leading or trailing `_`, or a run of `_` not flanked by digits (JLS §3.10.1)                                                                                                                                                      | after the numeric token            | `compiler.err.illegal.underscore`                                       | REQ-4054 |
| `J00015` | IllegalBinaryDigit        | after `0b`/`0B`, a digit `2`–`9` or other non-`0/1` non-terminator; the rest of the run joins the token                                                                                                                                                            | `lex_bin_number`                   | `compiler.err.illegal.digit.in.binary.literal`                          | REQ-4051 |
| `J00016` | IllegalOctalDigit         | an integer literal with a leading `0` holds an `8` or `9`; a `.`, an exponent, or a float suffix makes the literal decimal floating point instead; the rest of the run joins the token; JLS §3.10.1 has no `0o` prefix, so `0o17` is `0` then the identifier `o17` | `lex_number`                       | `compiler.err.illegal.digit.in.octal.literal`                           | REQ-4052 |
| `J00017` | MalformedFpLit            | after the fractional part, a second `.` followed by a fraction, exponent, or suffix start or a non-identifier character                                                                                                                                            | `lex_number`                       | `compiler.err.malformed.fp.lit`                                         | REQ-4053 |
| `J00021` | HexFloatWithoutExponent   | a `.` follows the hex digits but no `p`/`P` appears (JLS §3.10.2)                                                                                                                                                                                                  | `lex_hex_number`                   | `compiler.err.malformed.fp.lit`                                         | REQ-4064 |

### Escapes

| Code     | Name                  | Fires when                                                                                                              | Scanner                                     | javac ref                                                         | Req      |
| -------- | --------------------- | ----------------------------------------------------------------------------------------------------------------------- | ------------------------------------------- | ----------------------------------------------------------------- | -------- |
| `J00006` | InvalidEscape         | the character after `\` is outside `b t n f r " ' \ s`, `0`–`7`, `x`, `u`, or a lone `\` is at EOF                      | `lex_escape` (`string.rs`)                  | `compiler.err.illegal.esc.char`                                   | REQ-4055 |
| `J00007` | InvalidUnicodeEscape  | lazy `\uXXXX` decoding finds an eligible `\u` with no hex digit after its `u`s, anywhere in the file, comments included | `JavaCursor::decode_one` (`java_cursor.rs`) | `compiler.err.illegal.unicode.esc`                                | REQ-4056 |
| `J00024` | UnsupportedHexEscape  | the character after `\` is `x` or `X`                                                                                   | `lex_escape` (`string.rs`)                  | `compiler.err.illegal.esc.char`                                   | REQ-4058 |
| `J00027` | LexerInvalidHexDigits | lazy `\uXXXX` decoding finds an eligible `\u` followed by one to three hex digits, anywhere in the file                 | `JavaCursor::decode_one` (`java_cursor.rs`) | `compiler.err.illegal.unicode.esc`, `compiler.err.empty.char.lit` | REQ-4061 |

`J00006` and `J00024` come from `lex_escape` and attach to the enclosing
literal's token range; `J00007` and `J00027` are recorded during lazy
JLS §3.3 decoding in `JavaCursor::decode_one`
(`crates/vlie-parser/src/lexer/java_cursor.rs`) and finalized into
sorted diagnostics in `crates/vlie-parser/src/lexer/java/mod.rs`
(`JavaIncrementalLexer::into_diagnostics_before`), attaching to the
first character following the malformed escape's hex digits anywhere in
the file.

### Numeric range, from the CST validator

| Code     | Name            | Fires when                                                      | javac ref                           | Req      |
| -------- | --------------- | --------------------------------------------------------------- | ----------------------------------- | -------- |
| `J00028` | IntegerOverflow | the parsed integer value is outside the target type's range     | `compiler.err.int.number.too.large` | REQ-4066 |
| `J00029` | FloatOverflow   | the parsed floating-point value exceeds the type's finite range | `compiler.err.fp.number.too.large`  | REQ-4067 |
| `J00030` | FloatUnderflow  | non-zero source text rounds to zero in the target type          | `compiler.err.fp.number.too.small`  | REQ-4068 |

### Text-block whitespace, from the CST validator

| Code     | Name                             | Severity / lint           | Fires when                                                                                                                                                                                | javac ref                                            | Req      |
| -------- | -------------------------------- | ------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------- | -------- |
| `J00031` | TrailingWhitespaceInTextBlock    | `Warning` (`text-blocks`) | a line keeps text past the stripped indentation that ends in white space: a content line's trailer, a blank line longer than the indentation, or a closing-delimiter line indented deeper | `compiler.warn.trailing.white.space.will.be.removed` | REQ-4081 |
| `J00032` | InconsistentTextBlockIndentation | `Warning` (`text-blocks`) | the lines whose indentation counts differ in their first characters, up to the stripped indentation's length                                                                              | `compiler.warn.inconsistent.white.space.indentation` | REQ-4072 |

### Decoding, from the file's bytes

| Code     | Name                   | Fires when                                                                                                                                                                                                                                                       | javac ref                                | Req                                    |
| -------- | ---------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------- | -------------------------------------- |
| `J00033` | IllegalCharForEncoding | the file's `SourceFile::undecodable` record, populated by the VFS when decoding the file's bytes with its build module's encoding (`SPC-0140`), holds a byte sequence the encoding cannot map; `lexer_diagnostics` reports each at the U+FFFD that stands for it | `compiler.err.illegal.char.for.encoding` | REQ-4074, REQ-4075, REQ-4077, REQ-4078 |

The message names the sequence's bytes as uppercase hexadecimal pairs
and the encoding as the build module's `-encoding` writes it, or `UTF-8`
when none is specified, matching javac's `BaseFileManager.decode`. The
range covers the three UTF-8 bytes of the U+FFFD replacement character,
whether in a string literal, a comment, or code. Because javac keeps one
error per position and decodes before scanning, the lexer suppresses its
own `J00001` error at a reported `J00033` position (`REQ-4076`).

Under UTF-8, sequences group as the Java platform's decoder groups them:
a lead byte and its valid continuation bytes before the breaking byte or
EOF form one sequence, three bytes encoding a surrogate form one
sequence, and any other invalid byte (including each byte of an overlong
form or a code point above U+10FFFF) forms a single-byte sequence
(`REQ-4075`). Under US-ASCII each byte above `0x7F` is one sequence
(`REQ-4077`), under windows-1252 each of `0x81`, `0x8D`, `0x8F`, `0x90`,
and `0x9D` is one sequence (`REQ-4078`), and under ISO-8859-1 every byte
decodes (`REQ-4079`). Encodings handled only by `encoding_rs`, encodings
without a Vlie decoder, and unknown encoding names (reported by
`J33001`) emit no `J00033` sequence.

An editor's in-memory text buffer carries no raw bytes, so an open
document's undecodable record is empty and `J00033` applies only to
files read from disk.

### Messages

- `J00001`:
  `"This character is not valid in Java source here. Remove it, or replace it with a valid identifier, operator, or whitespace."`
- `J00002`:
  `"An illegal control character was found outside a string literal. Only space, tab, form feed, and line terminators are valid Java whitespace (JLS §3.6). Remove it."`
- `J00003`:
  `"Java numeric literals must use ASCII digits 0–9. Replace the non-ASCII digit with its ASCII equivalent."`
- `J00004`:
  `"This string literal is not closed before the end of the line or file. Add a closing double-quote."`
- `J00005`:
  `"This block comment is not closed. Add */ to terminate it."`
- `J00006`:
  `"Not a valid Java escape sequence. Use \\n, \\t, \\r, \\\\, \\\", \\', \\b, \\f, \\s, \\0, \\uXXXX, or an octal escape."`
- `J00007`:
  `"A Unicode escape \\u needs exactly four hex digits (0–9, a–f). Provide four, e.g. \\u0041 for 'A'."`
- `J00008`:
  `"A character literal cannot be empty. Put one character between the quotes, e.g. 'a'."`
- `J00009`:
  `"A character literal cannot span lines. Use the escape \\n for a newline, or a string for multiple characters."`
- `J00010`:
  `"A char literal holds a single UTF-16 code unit. Use a string for a supplementary character such as an emoji."`
- `J00011`:
  `"This numeric literal has no digits after its prefix. Hex needs 0x followed by 0–9/a–f; binary needs 0b followed by 0–1."`
- `J00012`:
  `"This hexadecimal literal contains an invalid digit. Use 0–9 or a–f (A–F)."`
- `J00013`:
  `"This floating-point literal has no digit after its exponent marker. Add the exponent digits, e.g. 1.0e10."`
- `J00014`:
  `"Underscores in a number cannot be leading, trailing, or consecutive. Group digits like 1_000_000."`
- `J00015`:
  `"Binary literals contain only 0 and 1. Replace the invalid digit."`
- `J00016`:
  `"Octal literals contain only 0–7. If you meant decimal 8, remove the leading 0."`
- `J00017`:
  `"This floating-point literal is malformed. Use a single fractional part and at most one exponent."`
- `J00018`:
  `"This text block is not closed. Add \"\"\" on its own line to terminate it."`
- `J00019`:
  `"A text-block opener \"\"\" must be followed only by optional whitespace and then a line break (JLS §3.10.6). Move the content to the next line."`
- `J00021`:
  `"A hexadecimal floating-point literal needs a binary exponent marked with p or P, e.g. 0x1.5p0."`
- `J00022`:
  `"Line continuations (\\ at end of line) are allowed only in text blocks. Use \\n for a newline, or convert this to a text block."`
- `J00024`:
  `"Java has no \\x escape. Use \\uXXXX for Unicode code points, e.g. \\u0041 for 'A'."`
- `J00027`:
  `"A Unicode escape \\u needs exactly four hex digits, but fewer were found. Pad with leading zeros, e.g. \\u000A."`
- `J00028`:
  `"This integer literal is out of range for its type. Use a long suffix (L) or a smaller value."`
- `J00029`:
  `"This floating-point literal is too large for its type and would round to infinity. Use a smaller magnitude."`
- `J00030`:
  `"This floating-point literal is too small for its type and would round to zero. Use a larger magnitude or accept zero."`
- `J00031`:
  `"This text block has whitespace at the end of a line, which is removed. Remove it, or escape it with '\\s'."`
- `J00032`:
  `"This text block's lines indent with different whitespace characters. Indent every line with the same mix."`
- `J00033`:
  `"The bytes {0} don't encode a character in {1}, so the file reads U+FFFD here. Save the file as {1}, or compile it with the encoding it is written in."`

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                                    | What the fixture shows                                                                                                                                                                                      |
| -------- | -------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J00001` | `ascii-character-starting-no-token`          | an ASCII character such as `#` that begins no token stands in a class body                                                                                                                                  |
| `J00001` | `non-ascii-space`                            | a no-break space, which is not Java white space, stands in a class body                                                                                                                                     |
| `J00001` | `noncharacter-code-point`                    | the noncharacter U+FFFE stands where an expression belongs                                                                                                                                                  |
| `J00002` | `c0-control-between-tokens`                  | a C0 control character, U+0001, stands alone between two tokens                                                                                                                                             |
| `J00002` | `delete-between-tokens`                      | DEL, U+007F, stands alone between two tokens                                                                                                                                                                |
| `J00002` | `form-feed-is-white-space`                   | near miss: a form feed separates two tokens, as white space                                                                                                                                                 |
| `J00002` | `ignorable-in-identifier`                    | near miss: U+0001 or U+007F sits inside an identifier, which it is part of                                                                                                                                  |
| `J00003` | `non-ascii-digit-after-ascii-digit`          | an Arabic-Indic digit follows an ASCII digit in one decimal literal                                                                                                                                         |
| `J00004` | `string-ended-by-line-break`                 | a line terminator comes before a string literal's closing `"`                                                                                                                                               |
| `J00004` | `char-literal-with-several-chars`            | a character literal holds more than one character before its closing `'`                                                                                                                                    |
| `J00004` | `octal-escape-then-second-character`         | `'\79'` holds the escape `\7` and the character `9`                                                                                                                                                         |
| `J00005` | `block-comment-to-eof`                       | a `/*` comment reaches the end of the file without `*/`                                                                                                                                                     |
| `J00005` | `doc-comment-to-eof`                         | a `/**` comment reaches the end of the file without `*/`                                                                                                                                                    |
| `J00006` | `unknown-escape-in-string`                   | a letter that names no escape follows `\` in a string literal                                                                                                                                               |
| `J00006` | `unknown-escape-in-char-literal`             | a letter that names no escape follows `\` in a character literal                                                                                                                                            |
| `J00006` | `octal-escape-ends-at-non-octal-digit`       | near miss: `"\08"`, `"\78"` and `"\477"` end their octal escape early (JLS 3.10.7)                                                                                                                          |
| `J00006` | `lone-surrogate-unicode-escape`              | near miss: `"\uD800"` and `'\uD800'` name one UTF-16 code unit each                                                                                                                                         |
| `J00007` | `non-hex-letters-after-u`                    | letters that are not hex digits follow `\u` in a string literal                                                                                                                                             |
| `J00007` | `space-after-u`                              | a space follows `\u` in a string literal                                                                                                                                                                    |
| `J00007` | `malformed-escape-in-comment`                | a `\u` with no hex digit in a line comment, which javac decodes before lexing                                                                                                                               |
| `J00008` | `adjacent-quotes`                            | a character literal is written `''`                                                                                                                                                                         |
| `J00009` | `line-feed-after-quote`                      | a line feed follows a character literal's opening `'`                                                                                                                                                       |
| `J00009` | `carriage-return-after-quote`                | a carriage return follows a character literal's opening `'`                                                                                                                                                 |
| `J00010` | `code-point-above-bmp`                       | a character literal holds one code point above U+FFFF                                                                                                                                                       |
| `J00011` | `binary-prefix-without-digits`               | `0B` has no binary digit after it                                                                                                                                                                           |
| `J00011` | `hex-prefix-before-whitespace`               | `0x` is followed by a space instead of a hex digit                                                                                                                                                          |
| `J00012` | `letter-after-hex-prefix`                    | `0x` is followed by a letter that is not a hex digit                                                                                                                                                        |
| `J00012` | `punctuation-after-hex-prefix`               | `0x` is followed directly by `;`                                                                                                                                                                            |
| `J00013` | `exponent-marker-without-digit`              | a decimal literal ends at its `e`                                                                                                                                                                           |
| `J00013` | `signed-exponent-without-digit`              | a decimal literal ends at the `+` or `-` after its `e`                                                                                                                                                      |
| `J00013` | `hex-exponent-without-digit`                 | a hexadecimal floating-point literal ends at its `p`                                                                                                                                                        |
| `J00014` | `trailing-underscore`                        | a decimal literal ends with `_`                                                                                                                                                                             |
| `J00014` | `trailing-underscore-in-hex`                 | a hexadecimal literal ends with `_`                                                                                                                                                                         |
| `J00014` | `underscore-after-prefix`                    | `_` follows `0x` directly                                                                                                                                                                                   |
| `J00014` | `single-underscore-between-digits`           | near miss: one `_` between hex digits of a long literal, which javac accepts                                                                                                                                |
| `J00014` | `run-of-underscores-between-digits`          | near miss: a run of `_` between two digits, which javac accepts                                                                                                                                             |
| `J00015` | `digit-above-one-after-prefix`               | a digit from `2` to `9` follows `0b`                                                                                                                                                                        |
| `J00016` | `eight-or-nine-after-leading-zero`           | `8` or `9` follows the leading `0` of an integer literal                                                                                                                                                    |
| `J00016` | `eight-or-nine-after-octal-digits`           | `8` or `9` follows octal digits in an integer literal with a leading `0`                                                                                                                                    |
| `J00016` | `leading-zero-floating-point`                | near miss: `090f`, `08.5` and `09e1`, decimal floating-point literals                                                                                                                                       |
| `J00018` | `opener-then-eof`                            | the file ends right after the line that opens a text block                                                                                                                                                  |
| `J00018` | `content-then-eof`                           | a text block holds content lines and the file ends before a closing `"""`                                                                                                                                   |
| `J00019` | `content-after-opener`                       | a character other than white space follows the opening `"""` on its line                                                                                                                                    |
| `J00019` | `content-after-spaces`                       | spaces and then other characters follow the opening `"""` on its line                                                                                                                                       |
| `J00019` | `spaces-then-line-break`                     | near miss: only spaces follow the opening `"""` before the line break                                                                                                                                       |
| `J00021` | `hex-fraction-without-exponent`              | a hexadecimal literal has a `.` and a fraction but no `p` exponent                                                                                                                                          |
| `J00022` | `backslash-before-line-feed`                 | a `\` ends a line inside a string literal                                                                                                                                                                   |
| `J00024` | `x-with-hex-digits`                          | `\x` is followed by hex digits in a string literal                                                                                                                                                          |
| `J00024` | `x-alone`                                    | `\x` is followed by the closing `"`                                                                                                                                                                         |
| `J00024` | `x-in-char-literal`                          | `\x` is followed by a hex digit in a character literal                                                                                                                                                      |
| `J00007` | `fifth-hex-digit-is-text`                    | near miss: a fifth hex digit after `\uXXXX`, which javac reads as plain text                                                                                                                                |
| `J00027` | `one-hex-digit`                              | `\u` is followed by one hex digit and then a character that is not one                                                                                                                                      |
| `J00027` | `two-hex-digits`                             | `\u` is followed by two hex digits and then a character that is not one                                                                                                                                     |
| `J00027` | `three-hex-digits`                           | `\u` is followed by three hex digits and then a character that is not one                                                                                                                                   |
| `J00028` | `int-literal-above-max`                      | a decimal `int` literal is greater than 2147483647                                                                                                                                                          |
| `J00028` | `long-literal-above-max`                     | a decimal `long` literal is greater than 9223372036854775807                                                                                                                                                |
| `J00028` | `hex-literal-above-range`                    | a hexadecimal `int` literal needs more than 32 bits                                                                                                                                                         |
| `J00028` | `negated-min-value`                          | near miss: 2147483648 and 9223372036854775808L as the operand of unary minus                                                                                                                                |
| `J00029` | `double-above-max`                           | a `double` literal rounds to infinity                                                                                                                                                                       |
| `J00029` | `float-above-max`                            | a `float` literal rounds to infinity                                                                                                                                                                        |
| `J00029` | `max-finite-value`                           | near miss: the largest finite `double` and `float` values, which javac accepts                                                                                                                              |
| `J00030` | `double-rounds-to-zero`                      | a non-zero `double` literal rounds to zero                                                                                                                                                                  |
| `J00030` | `float-rounds-to-zero`                       | a non-zero `float` literal rounds to zero                                                                                                                                                                   |
| `J00030` | `subnormal-double`                           | near miss: a `double` literal in the subnormal range, which javac accepts                                                                                                                                   |
| `J00031` | `trailing-whitespace-or-deeper-closing-line` | with `-Xlint:text-blocks`, a content line ending in spaces and a closing line indented deeper than the content                                                                                              |
| `J00031` | `closing-line-deeper-than-tab-indent`        | the closing line's spaces outnumber a tab-indented line's tabs, so stripping leaves them                                                                                                                    |
| `J00031` | `stripped-cleanly`                           | near miss: deeper content lines, a closing line left of the content and a `\s` escape                                                                                                                       |
| `J00032` | `mixed-tab-and-space-indent`                 | with `-Xlint:text-blocks`, one line indented with spaces and the next with tabs                                                                                                                             |
| `J00032` | `same-indent-characters`                     | near miss: lines indented with spaces to different depths                                                                                                                                                   |
| `J00031` | `escaped-trailing-space`                     | a content line ending in the escape `\u0009`, which the lexer reads as a tab                                                                                                                                |
| `J00032` | `escaped-tab-indent`                         | a line indented with `\u0009` escapes beside one indented with spaces                                                                                                                                       |
| `J00031` | `whitespace-before-closing-delimiter`        | spaces between a content line's text and a closing delimiter on the same line                                                                                                                               |
| `J00031` | `blank-line-past-indentation`                | a blank line of `\uu0020` escapes, and one of a `\u0009` escape, longer than the stripped indentation                                                                                                       |
| `J00031` | `closing-delimiter-at-line-start`            | a closing delimiter at the start of a line, so nothing is stripped and a blank line of an escaped space trails, and a `\u000D` escape ending a blank line                                                   |
| `J00031` | `blank-lines-within-indentation`             | near miss: blank lines as long as the stripped indentation or shorter, an empty line before a closing delimiter at the line start, a closing delimiter right after the text, and an escaped line terminator |
| `J00031` | `form-feed-or-separator-splits-line`         | a `\u000C` escape before text, which `\R` splits so the indentation before it trails, and blank lines of a `\u001C` and a ` ` escape, which Java counts as whitespace                                       |
| `J00031` | `vertical-tab-or-form-feed-ends-line`        | near miss: a `\u000B` escape alone and after text and a `\u000C` escape alone, which end a line rather than trail, and a ` ` escape, no whitespace to Java                                                  |
| `J00033` | `invalid-byte-in-string`                     | the byte `FF`, which starts no UTF-8 character, stands in a string literal                                                                                                                                  |
| `J00033` | `invalid-byte-in-comment`                    | the Latin-1 byte `E9` stands in a line comment of a UTF-8 file                                                                                                                                              |
| `J00033` | `invalid-byte-in-code`                       | the byte `FE` stands between two tokens of an expression, with no `J00001` beside it                                                                                                                        |
| `J00033` | `truncated-sequence`                         | the lead byte `E2` and one continuation byte, then a quote, are one sequence                                                                                                                                |
| `J00033` | `truncated-at-end-of-file`                   | the lead byte `F0` and two continuation bytes end the file, and are one sequence                                                                                                                            |
| `J00033` | `encoded-surrogate`                          | the three bytes `ED A0 80`, which encode a surrogate, are one sequence                                                                                                                                      |
| `J00033` | `overlong-form`                              | the overlong form `C0 AF` is two sequences of one byte                                                                                                                                                      |
| `J00033` | `us-ascii-byte-above-7f`                     | with `-encoding US-ASCII`, each of the two UTF-8 bytes of `é` is a sequence                                                                                                                                 |
| `J00033` | `windows-1252-undefined-byte`                | with `-encoding Cp1252`, the undefined byte `81` is a sequence and `80`, the euro sign, is not                                                                                                              |
| `J00033` | `iso-8859-1-maps-every-byte`                 | near miss: with `-encoding ISO-8859-1`, the bytes `FF` and `E9` read as characters                                                                                                                          |
| `J00033` | `valid-utf8-text`                            | near miss: well-formed UTF-8 text of two, three and four bytes per character                                                                                                                                |

## Failure paths

Every lexical code recovers by emitting a token and continuing, so the
stream stays gap-free (`REQ-4069`):

| Code                                             | Recovery                                                                                                                                                              |
| ------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J00001`, `J00002`                               | one code point becomes an `ERROR` token; the cursor advances one character                                                                                            |
| `J00003`, `J00014`, `J00015`, `J00016`, `J00021` | the whole numeric run, including offending digits, becomes one numeric token with the diagnostic                                                                      |
| `J00004`                                         | the literal closes implicitly at the line terminator or EOF as `STRING_LITERAL` / `CHAR_LITERAL`; the cursor stops at the newline                                     |
| `J00005`                                         | a `BLOCK_COMMENT` / `DOC_COMMENT` token spans `/*` to EOF                                                                                                             |
| `J00008`                                         | a `CHAR_LITERAL` spans `''`; the cursor passes the closing quote                                                                                                      |
| `J00009`                                         | the line terminator is the literal's character and a `'` right after it closes the `CHAR_LITERAL`, as javac reads `'⏎'`, so the closing quote opens no second literal |
| `J00010`                                         | the character and closing `'` are consumed into a `CHAR_LITERAL`                                                                                                      |
| `J00011`                                         | an `INT_LITERAL` covers the bare prefix; the cursor stops at whitespace or EOF                                                                                        |
| `J00012`                                         | an `INT_LITERAL` covers `0x`; the invalid characters re-lex as a following identifier                                                                                 |
| `J00013`                                         | a floating-point token covers the base and empty exponent                                                                                                             |
| `J00017`                                         | `1.2` is a floating-point token; the trailing `.3` re-lexes                                                                                                           |
| `J00006`, `J00007`, `J00027`                     | the escape is consumed into the surrounding literal or comment, which tokenizes to completion                                                                         |
| `J00024`                                         | only the `x`/`X` is consumed; the following hex characters stay ordinary literal content                                                                              |
| `J00018`                                         | a `TEXT_BLOCK` spans the opener and the block's first content line, and the lines after it lex as code again, matching javac's resumption                             |
| `J00019`                                         | a `TEXT_BLOCK` spans the opener and the white space after it; the text after it lexes as code again, so a later `"""` opens another block                             |
| `J00022`                                         | the string closes at the offending `\`; the cursor stops before the newline                                                                                           |
| `J00028`                                         | the value is clamped to the type bound downstream; reported once                                                                                                      |
| `J00029`                                         | the value is treated as the type's max finite value downstream; reported once                                                                                         |
| `J00030`                                         | the value is treated as zero downstream; reported once                                                                                                                |
| `J00033`                                         | the text holds U+FFFD in the sequence's place, as javac's does, and the lexer reads it as it reads that character anywhere                                            |

The parser reads each lexer fault through its error frontier
(`SPC-1040`'s one error per fault): the fault counts as an error at its
position once the parser reaches its token. A fault in a numeric literal
or a Unicode escape (`J00003`, `J00007`, `J00011` to `J00017`, `J00021`,
`J00027`) leaves the literal a usable operand, so a token missing after
it is reported (matching javac reporting `expected ';'` after `0x`); any
other fault loses the token, so the parser reports nothing missing right
after it (matching javac reporting nothing more after an unclosed
string).

Under JLS §3.10.6, the first unescaped `"""` closes a text block, so
`lex_text_block` surfaces a premature `"""` as a short `TEXT_BLOCK`
followed by re-lexed trailing tokens. `J00020` is therefore unassigned;
`illegal.text.block.open` and `unclosed.str.lit` are owned by `J00019`
and `J00004`.
