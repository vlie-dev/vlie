---
id: SPC-1510
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-5501,
    REQ-5502,
    REQ-5503,
    REQ-5504,
    REQ-5505,
    REQ-5506,
    REQ-5507,
    REQ-5508,
    REQ-5509,
    REQ-5510,
    REQ-5511,
    REQ-5512,
    REQ-5513,
    REQ-5514,
    REQ-5515,
    REQ-5516,
    REQ-5517,
    REQ-5518,
    REQ-5519,
    REQ-5524,
    REQ-5525,
    REQ-5526,
    REQ-5527,
    REQ-5528,
    REQ-5529,
    REQ-5530,
    REQ-5531,
    REQ-5532,
    REQ-5533,
    REQ-5534,
    REQ-5535,
  ]
---

# Kotlin lexical diagnostics (theme 00)

## Status

| Field                      | Value                                                                                                                                       |
| -------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------- |
| Declared codes (`kind.rs`) | **29** error descriptors, of which **27** emit. `K00018` and `K00019` have no emitter.                                                      |
| Emitting crate             | `vlie-lexing` (`lexer/kotlin/{mod.rs,string.rs,number.rs}` for 26 lexer codes), `vlie-syntax-check-kotlin` (`src/literals.rs` for `K00016`) |

All 29 descriptors are declared in
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs` with
`LevelRule::Fixed(Severity::Error)` and `Counterpart::Kotlinc` (using
`SYNTAX` for grammar-recovery rules without a dedicated FIR factory).

## Scope

Theme `00` (`lexical`) covers Kotlin tokenization and literal-range
errors: characters that cannot begin a token, malformed or out-of-range
numeric literals, invalid escapes, and unterminated strings, character
literals, block comments, string interpolations, and backtick
identifiers. The whole-catalog contract lives in `SPC-1500`.

## Boundary

- Twenty-six codes (`K00001`–`K00015`, `K00017`, `K00024`,
  `K00026`–`K00028`, `K00030`–`K00035`) are model by-products of the
  Kotlin lexer (`vlie-lexing/src/lexer/kotlin/`), produced while
  `token_stream` tokenizes source text. Per-token scanners return an
  optional `DiagnosticKind` attached to the token's byte range.
  `lex_string_content` pushes sub-token diagnostics into the lexer's
  buffer. Unterminated EOF contexts emit a 1-byte diagnostic covering
  the final byte (`offset.saturating_sub(1)..offset`). All land in
  `LexOutput.diagnostics`, surfaced by `lexer_diagnostics` and composed
  into `syntax_diagnostics`.
- Syntax analysis emits `K00016` `IntegerOverflow` on `KT_LITERAL_EXPR`
  in `crates/syntax/vlie-syntax-check-kotlin/src/literals.rs`.
- Kotlin processes `\uXXXX` escapes inside single-line string and
  character literals. Each four-digit escape encodes one UTF-16 code
  unit, including surrogate values (`REQ-5525`). Java (`J`) and Kotlin
  (`K`) catalogs are separate (`SPC-0780`).
- Codes `K00020`–`K00023`, `K00025`, and `K00029` are unassigned in this
  theme. Dollar signs outside a valid interpolation prefix remain
  literal string content (`REQ-5529`).

## Behaviour

Every code in this theme has `Error` severity and is non-configurable.

### K00001 UnexpectedChar

- **Trigger**: A character outside a literal that cannot begin any
  Kotlin token, including non-ASCII whitespace such as NBSP, the line
  and paragraph separators U+2028 and U+2029, a combining mark, and a
  number that is no decimal digit, such as `½` (`REQ-5501`).
- **Message**: `"unexpected character"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/mod.rs`). `lex_code`
  exhausts every token branch (whitespace, newline, comment, string,
  char, number, backtick, identifier, brace, `lex_operator`,
  multi-dollar prefix) and its fallback classifier's `else` arm (not
  NUL, not a non-whitespace control character, not a non-ASCII decimal
  digit) returns `(SyntaxKind::ERROR, Some(KUnexpectedChar))`. Compiler
  ref: `kotlinc` `SYNTAX`.

### K00002 IllegalChar

- **Trigger**: A NUL byte (`\x00`) or a control character outside a
  literal other than tab, form feed, line feed, and carriage return. A
  vertical tab and U+0085 are illegal (`REQ-5502`).
- **Message**: `"illegal character"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/mod.rs`). `lex_code`'s
  unknown-character classifier returns
  `(SyntaxKind::ERROR, Some(KIllegalChar))`. Non-ASCII spaces are not
  control characters and report `K00001`. Compiler ref: `kotlinc`
  `SYNTAX`.

### K00003 IllegalNonAsciiDigit

- **Trigger**: A decimal digit (Nd) outside ASCII (such as Arabic-Indic
  U+0660) where a numeric literal begins (`REQ-5503`).
- **Message**: `"non-ASCII digit in numeric literal"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/mod.rs`). The character
  fails `c.is_ascii_digit`, skips `lex_number_kotlin`, and matches
  `is_kotlin_identifier_part` in `lex_code`'s fallback classifier,
  returning `(SyntaxKind::ERROR, Some(KIllegalNonAsciiDigit))`. Compiler
  ref: `kotlinc` `SYNTAX`.

### K00004 UnterminatedString

- **Trigger**: A single-line string `"..."` not closed before a newline
  or EOF, or an unclosed or multi-character `char` literal
  (triple-quoted strings report `K00030`) (`REQ-5504`).
- **Message**: `"unterminated string literal"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/mod.rs`, `string.rs`) on
  three paths:
- `lex_string_content` encounters `\n` or `\r` in a single-line string
  and returns
  `(SyntaxKind::STRING_TEMPLATE_END, Some(KUnterminatedString))`.
- At EOF, `LexerState::finish` finds `Mode::SingleLineString` with an
  empty interpolation stack and pushes a diagnostic at the last
  character before EOF.
- `lex_char_literal` reaches EOF, an unclosed line end, or extra
  characters before a closing `'` and returns
  `(SyntaxKind::CHAR_LITERAL, Some(KUnterminatedString))`.
- Compiler ref: `kotlinc` `SYNTAX`.

### K00005 UnterminatedBlockComment

- **Trigger**: A `/* ... */` block or doc comment not closed before EOF
  (`REQ-5505`).
- **Message**: `"unterminated block comment"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/mod.rs`).
  `lex_block_comment` with nesting enabled reaches EOF before nesting
  depth returns to zero and returns `false`, emitting
  `KUnterminatedBlockComment` on the `BLOCK_COMMENT` or `DOC_COMMENT`
  token. Compiler ref: `kotlinc` `SYNTAX`.

### K00006 InvalidEscape

- **Trigger**: A backslash in a single-line string or character literal
  followed by a character outside `n`, `t`, `r`, `\`, `'`, `"`, `$`,
  `b`, `u`, and `x` (`\$` is valid; `\x` reports `K00024`), or by the
  end of its line, which stays outside the literal (`REQ-5506`).
- **Message**: `"invalid escape sequence"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/string.rs`).
  `lex_kotlin_escape`'s catch-all arm consumes the character and returns
  `KInvalidEscape`; `lex_string_content` pushes it over the escape's
  sub-token range, and `lex_char_literal` returns it on the
  `CHAR_LITERAL` token. Compiler ref: `kotlinc` `ILLEGAL_ESCAPE`.

### K00007 InvalidUnicodeEscape

- **Trigger**: `\u` in a single-line string or character literal
  followed by zero ASCII hex digits (a non-hex character or EOF)
  (`REQ-5507`).
- **Message**: `"invalid unicode escape"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/string.rs`).
  `lex_kotlin_escape`'s `'u'` arm with `count == 0` returns
  `KInvalidUnicodeEscape` (one to three hex digits report `K00027`).
  Compiler ref: `kotlinc` `ILLEGAL_ESCAPE`.

### K00008 EmptyCharLiteral

- **Trigger**: `''`, a character literal with no content (`REQ-5508`).
- **Message**: `"empty character literal"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/string.rs`).
  `lex_char_literal` sees `'` immediately after the opening `'` and
  returns `(SyntaxKind::CHAR_LITERAL, Some(KEmptyCharLiteral))`.
  Compiler ref: `kotlinc` `EMPTY_CHARACTER_LITERAL`.

### K00009 IllegalLineEndInCharLit

- **Trigger**: A character literal whose opening `'` is immediately
  followed by `\n`, `\r`, or `\r\n` and then a closing `'` (`REQ-5509`).
- **Message**: `"illegal line end in character literal"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/string.rs`).
  `lex_char_literal` checks for a closing `'` right after the line
  terminator and returns
  `(SyntaxKind::CHAR_LITERAL, Some(KIllegalLineEndInCharLit))`. Compiler
  ref: `kotlinc` `INCORRECT_CHARACTER_LITERAL`.

### K00010 MultipleSurrogates

- **Trigger**: A character literal whose single content character
  satisfies `ch.len_utf16 > 1` (a supplementary code point above U+FFFF)
  (`REQ-5510`).
- **Message**: `"multiple surrogate pairs in character literal"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/string.rs`).
  `lex_char_literal` returns
  `(SyntaxKind::CHAR_LITERAL, Some(KMultipleSurrogates))`. Compiler ref:
  `kotlinc` `TOO_MANY_CHARACTERS_IN_CHARACTER_LITERAL`.

### K00011 InvalidNumericLiteral

- **Trigger**: A `0b`/`0B` prefix with no digits or underscores,
  regardless of what follows. An empty `0x`/`0X` prefix also triggers
  this diagnostic when the position after the prefix and any integer
  suffix is EOF or the next character is neither alphanumeric nor `_`
  (`REQ-5511`).
- **Message**: `"invalid numeric literal"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/number.rs`). `lex_radix`
  reports `KInvalidNumericLiteral` whenever its scan of binary digits
  and underscores consumes no bytes. Digits `2`–`9` trigger `K00015` and
  a run of underscores alone triggers `K00014`. Only the hex radix
  checks the next character after an empty scan and any integer suffix,
  reporting `K00012` for an alphanumeric character or `_` and `K00011`
  otherwise. Compiler ref: `kotlinc` `INT_LITERAL_OUT_OF_RANGE`.

### K00012 ExpectedHexDigit

- **Trigger**: A `0x`/`0X` prefix that consumes no hex digits or
  underscores and is followed, after any integer suffix, by an
  alphanumeric character or `_` (`REQ-5512`).
- **Message**: `"expected hexadecimal digit"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/number.rs`). `lex_radix`
  returns `KExpectedHexDigit` and leaves the following characters for
  subsequent tokens. Compiler ref: `kotlinc` `INT_LITERAL_OUT_OF_RANGE`.

### K00013 ExpectedDigit

- **Trigger**: A floating-point exponent marker `e`/`E` (with optional
  `+`/`-`) followed by no ASCII digit, including an underscore-only
  exponent (`REQ-5513`).
- **Message**: `"expected digit"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/number.rs`).
  `lex_float_tail` returns `KExpectedDigit` when the exponent holds no
  digit (for example, `1e`, `1.0e`, or `.5e`). Compiler ref: `kotlinc`
  `FLOAT_LITERAL_OUT_OF_RANGE` for an empty exponent or
  `ILLEGAL_UNDERSCORE` for an underscore-only exponent. The descriptor
  carries the `SYNTAX` counterpart.

### K00014 NumericUnderscoreSequence

- **Trigger**: An integer literal whose digits, after dropping a
  `0x`/`0b` prefix and one trailing `l`/`L`, start or end with an
  underscore (`REQ-5514`). Any run of underscores between two digits is
  valid. A leading `_` starts an identifier and never enters numeric
  lexing. An underscore immediately before an unsigned suffix stays
  within the checked body and is accepted.
- **Message**: `"illegal underscore sequence in numeric literal"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/number.rs`).
  `int_has_illegal_underscore` checks the consumed text. Compiler ref:
  `kotlinc` `ILLEGAL_UNDERSCORE`.

### K00015 IllegalBinaryDigit

- **Trigger**: A digit `2`–`9` inside a `0b`/`0B` binary literal
  (`REQ-5515`).
- **Message**: `"illegal binary digit"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/number.rs`). `lex_radix`
  consumes digits `2`–`9` and returns `KIllegalBinaryDigit` ahead of
  underscore or suffix diagnostics. Compiler ref: `kotlinc`
  `INT_LITERAL_OUT_OF_RANGE`.

### K00017 MalformedFpLit

- **Trigger**: A floating-point literal whose whole part, fraction, or
  exponent starts or ends with an underscore (`1_.5`, `1.5_`, `1e_5`,
  `1_f`) (`REQ-5517`). An underscore between two digits is valid
  (`1.0_5`).
- **Message**: `"malformed floating-point literal"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/number.rs`).
  `float_has_illegal_underscore` checks the consumed text, and
  `KExpectedDigit` takes precedence. Compiler ref: `kotlinc`
  `ILLEGAL_UNDERSCORE`. The descriptor carries the `SYNTAX` counterpart.

### K00024 UnsupportedHexEscape

- **Trigger**: A `\x` escape sequence in a single-line string or
  character literal (`REQ-5524`).
- **Message**: `"unsupported hex escape sequence"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/string.rs`).
  `lex_kotlin_escape` consumes `x` and any following ASCII hex digits
  and returns `KUnsupportedHexEscape`. Finer split of `kotlinc`
  `ILLEGAL_ESCAPE`.

### K00026 LexerInvalidUnicodeOverflow

- **Trigger**: A character literal with a `\u` escape of four ASCII hex
  digits immediately followed by another ASCII hex digit (`REQ-5526`). A
  quoted string treats the extra digits as content.
- **Message**:
  `"extra hexadecimal digits after Unicode escape in character literal"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/string.rs`). In a
  character literal, `lex_kotlin_escape` consumes the extra ASCII hex
  digits and returns `KLexerInvalidUnicodeOverflow`. Compiler ref:
  `kotlinc` `ILLEGAL_ESCAPE`.

### K00027 LexerInvalidHexDigits

- **Trigger**: A `\u` escape that stops on a non-hex character after 1
  to 3 ASCII hex digits (`REQ-5527`).
- **Message**: `"invalid hexadecimal digits in escape"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/string.rs`).
  `lex_kotlin_escape`'s `'u'` arm returns `KLexerInvalidHexDigits` when
  `0 < count < 4`. Finer split of `kotlinc` `ILLEGAL_ESCAPE`.

### K00028 UnterminatedInterpolation

- **Trigger**: A `${ ... }` template interpolation block not closed
  before EOF (`REQ-5528`).
- **Message**: `"unterminated string interpolation"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/mod.rs`, `string.rs`). On
  `${`, `lex_string_content` pushes `(mode, brace_depth)` onto the
  interpolation stack, switches to `Mode::Normal`, and sets
  `brace_depth = 1`. At EOF, if the stack is non-empty (in
  `Mode::Normal` or a nested `Mode::SingleLineString`),
  `LexerState::finish` pushes `KUnterminatedInterpolation` over the
  1-byte range at the final byte before EOF. Compiler ref: `kotlinc`
  `SYNTAX`.

### K00030 UnterminatedMultilineString

- **Trigger**: A raw `"""` multiline string not closed before EOF
  (`REQ-5530`).
- **Message**: `"unterminated multiline string"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/mod.rs`). At EOF,
  `LexerState::finish` pushes `KUnterminatedMultilineString` in
  `Mode::MultiLineString` over the 1-byte range at the final byte before
  EOF. Compiler ref: `kotlinc` `SYNTAX`.

### K00031 UnterminatedBacktickIdentifier

- **Trigger**: An opening backtick with no closing backtick anywhere
  later in the file (`REQ-5531`).
- **Message**: `"unterminated backtick identifier"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/string.rs`).
  `lex_backtick_ident` returns
  `(SyntaxKind::ERROR, Some(KUnterminatedBacktickIdentifier))` when
  `close_pos` is `None`. Compiler ref: `kotlinc` `SYNTAX`.

### K00032 EmptyBacktickIdentifier

- **Trigger**: Two adjacent backticks with no identifier characters
  between them (`REQ-5532`).
- **Message**: `"empty backtick identifier"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/string.rs`).
  `lex_backtick_ident` with `close == 0` returns
  `(SyntaxKind::IDENT, Some(KEmptyBacktickIdentifier))`. Compiler ref:
  `kotlinc` `SYNTAX`.

### K00033 NewlineInBacktickIdentifier

- **Trigger**: A closing backtick exists later in the file, but a line
  terminator (`\n` or `\r`) appears before it (`REQ-5533`).
- **Message**: `"newline inside backtick identifier"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/string.rs`).
  `lex_backtick_ident` returns
  `(SyntaxKind::ERROR, Some(KNewlineInBacktickIdentifier))` when
  `nl < close`. Compiler ref: `kotlinc` `SYNTAX`.

### K00034 WrongLongSuffix

- **Trigger**: A lowercase `l` long suffix on an integer literal, bare
  (`1l`) or after `u`/`U` (`1ul`); uppercase `L` is valid (`REQ-5534`).
- **Message**: `"use 'L' instead of 'l' for a long literal suffix"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/number.rs`).
  `lex_int_suffix` (shared by decimal, hex, and binary integer lexing)
  returns `KWrongLongSuffix` at `Error` severity (matching `kotlinc`,
  and the lexer has no warning tier), preserving `LONG_LITERAL` or
  `ULONG_LITERAL` with the literal's full text so parsing and typing
  continue unaffected. Compiler ref: `kotlinc` `WRONG_LONG_SUFFIX`.

### K00035 LeadingZeroInDecimalLiteral

- **Trigger**: A decimal integer literal starting with `0` followed by
  at least one additional decimal digit (`0123`, `0_1`); a lone `0` and
  floating-point literals (`0123.5`, `01e2`, `01f`) are valid
  (`REQ-5535`).
- **Message**: `"leading zeros are not allowed in a decimal literal"`
- **Emission and detection**: Lexer
  (`crates/syntax/vlie-lexing/src/lexer/kotlin/number.rs`).
  `has_leading_zero` checks the digits, and
  `KLeadingZeroInDecimalLiteral` precedes the underscore and suffix
  diagnostics. Compiler ref: `kotlinc` `INT_LITERAL_WITH_LEADING_ZEROS`.

### K00016 IntegerOverflow

- **Trigger**: An integer token in a `KT_LITERAL_EXPR` whose value
  exceeds its widest type. A signed literal (`INT_LITERAL`,
  `LONG_LITERAL`) in any radix must not exceed `Long.MAX_VALUE`, and an
  unsigned one (`UINT_LITERAL`, `ULONG_LITERAL`) must not exceed
  `ULong.MAX_VALUE` (`REQ-5516`). An unsuffixed literal past `Int`
  promotes to `Long`, and a `u` literal past `UInt` promotes to `ULong`.
  The operand of a unary minus is judged by itself, so
  `-9223372036854775808L` overflows. Malformed radix tokens with no
  digits or illegal digits for their radix are left to lexical
  diagnostics.
- **Message**: `"integer number too large"`
- **Emission and detection**: Syntax analysis
  (`crates/syntax/vlie-syntax-check-kotlin/src/literals.rs`),
  `IntegerOverflow` dispatched on `KT_LITERAL_EXPR`. Compiler ref:
  `kotlinc` `INT_LITERAL_OUT_OF_RANGE`.

### K00018 FloatOverflow

The descriptor maps to kotlinc's `FLOAT_LITERAL_OUT_OF_RANGE` and has no
emitter. Kotlinc accepts valid `Float` and `Double` literals that round
to infinity (`REQ-5518`).

### K00019 FloatUnderflow

The descriptor maps to kotlinc's `FLOAT_LITERAL_OUT_OF_RANGE` and has no
emitter. Kotlinc accepts valid `Float` and `Double` literals that round
to zero or produce a representable subnormal (`REQ-5519`).

### Conditions

Each row states a rule condition and names a fixture target, or records
why the kind does not apply (REQ-3435, REQ-9433). Accepted boundaries
use a `//! tests:` header and expect no diagnostics. Recovery targets
assert the report count and the diagnostics in subsequent source. The
lexer rules and integer range check read source text and are independent
of the language level and classpath (REQ-9435, REQ-9436).

| Code     | Condition                           | Kind      | What the fixture shows                                           |
| -------- | ----------------------------------- | --------- | ---------------------------------------------------------------- |
| `K00001` | `nonascii-space`                    | fires     | Non-ASCII space outside literal cannot start a token             |
| `K00001` | `unexpected-character`              | fires     | Unsupported punctuation outside a literal                        |
| `K00001` | `line-separator`                    | fires     | U+2028 and U+2029 are no line ends and start no token            |
| `K00001` | `number-form`                       | fires     | A number that is no decimal digit starts no token                |
| `K00001` | `no-identifier-part`                | fires     | Combining mark, connector and letter number are in no identifier |
| `K00001` | `literal-content`                   | near-miss | Unsupported outside-literal characters are valid string content  |
| `K00001` | `unicode-letter`                    | near-miss | Unicode letter starts a valid identifier                         |
| `K00001` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00001` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00001` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00001` | `continues-after-error`             | recovery  | Later declaration still reports its own literal error.           |
| `K00002` | `control-character`                 | fires     | Non-whitespace control character                                 |
| `K00002` | `vertical-tab`                      | fires     | Vertical tab and U+0085 are no whitespace                        |
| `K00002` | `nul-character`                     | fires     | NUL outside literal becomes an error token                       |
| `K00002` | `ascii-whitespace`                  | near-miss | Tab is valid whitespace                                          |
| `K00002` | `literal-control`                   | near-miss | Control character inside a string literal                        |
| `K00002` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00002` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00002` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00002` | `continues-after-report`            | recovery  | Later declaration still reports its own literal error.           |
| `K00003` | `nonascii-leading-digit`            | fires     | Non-ASCII numeric at token start                                 |
| `K00003` | `ascii-digit`                       | near-miss | ASCII digits begin integer tokens                                |
| `K00003` | `nonascii-digit-in-identifier`      | near-miss | Non-ASCII digit after an identifier letter                       |
| `K00003` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00003` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00003` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00003` | `continues-after-report`            | recovery  | Later declaration still reports its own literal error.           |
| `K00004` | `character-at-eof`                  | fires     | Opening character quote reaches EOF                              |
| `K00004` | `character-before-newline`          | fires     | Unclosed character literal stops before line terminator          |
| `K00004` | `character-escape-at-eof`           | fires     | Character escape backslash reaches EOF.                          |
| `K00004` | `crlf-in-string`                    | fires     | Single-line string consumes CRLF as its terminal newline         |
| `K00004` | `empty-character-before-newline`    | fires     | Opening character quote followed by unclosed line end            |
| `K00004` | `multiple-character-literal`        | fires     | More than one character in literal                               |
| `K00004` | `newline-in-string`                 | fires     | Single-line string reaches newline                               |
| `K00004` | `next-line-is-a-new-statement`      | recovery  | The next line needs no `;` and reports nothing                   |
| `K00004` | `string-at-eof`                     | fires     | Single-line string reaches EOF without closing quote             |
| `K00004` | `closed-literals`                   | near-miss | String and character delimiters close normally                   |
| `K00004` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00004` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00004` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00004` | `continues-after-newline`           | recovery  | Next declaration is checked after unclosed string                |
| `K00005` | `unclosed-block-comment`            | fires     | Block comment reaches EOF                                        |
| `K00005` | `unclosed-doc-comment`              | fires     | Documentation comment reaches EOF                                |
| `K00005` | `unclosed-outer-comment`            | fires     | Inner block comment closes but outer comment reaches EOF         |
| `K00005` | `nested-comment`                    | near-miss | Nested comment closes at depth zero                              |
| `K00005` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00005` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00005` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00005` | -                                   | recovery  | Unclosed comment consumes all remaining source.                  |
| `K00006` | `form-feed-escape`                  | fires     | Unsupported form-feed escape                                     |
| `K00006` | `before-line-end`                   | fires     | Backslash ends the line of a string                              |
| `K00006` | `unknown-character-escape`          | fires     | Unknown escape in character literal                              |
| `K00006` | `unknown-string-escape`             | fires     | Unknown string escape                                            |
| `K00006` | `raw-backslash`                     | near-miss | Raw string does not interpret unsupported escapes                |
| `K00006` | `supported-character-escape`        | near-miss | Supported escape in character literal.                           |
| `K00006` | `supported-escapes`                 | near-miss | Supported single-line escapes                                    |
| `K00006` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00006` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00006` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00006` | `continues-after-report`            | recovery  | Later declaration still reports its own literal error.           |
| `K00007` | `empty-character-unicode-escape`    | fires     | Character Unicode escape contains zero digits                    |
| `K00007` | `unicode-escape-at-eof`             | fires     | Unicode escape with no digits before EOF                         |
| `K00007` | `zero-hex-digits`                   | fires     | Unicode escape without a hexadecimal digit                       |
| `K00007` | `four-hex-digits`                   | near-miss | Four hexadecimal digits make a valid escape                      |
| `K00007` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00007` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00007` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00007` | `continues-after-report`            | recovery  | Later declaration still reports its own literal error.           |
| `K00008` | `empty-character`                   | fires     | Adjacent character quotes                                        |
| `K00008` | `one-character`                     | near-miss | One character between quotes                                     |
| `K00008` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00008` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00008` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00008` | `continues-after-report`            | recovery  | Later declaration still reports its own literal error.           |
| `K00009` | `carriage-return-character`         | fires     | Carriage return between character quotes                         |
| `K00009` | `crlf-character`                    | fires     | CRLF between character quotes consumed as one line end           |
| `K00009` | `line-feed-character`               | fires     | Line feed between character quotes                               |
| `K00009` | `escaped-line-end`                  | near-miss | Escaped line terminator is legal                                 |
| `K00009` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00009` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00009` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00009` | `continues-after-report`            | recovery  | Later declaration still reports its own literal error.           |
| `K00010` | `supplementary-character`           | fires     | Code point occupies two UTF-16 units                             |
| `K00010` | `bmp-character`                     | near-miss | One BMP character occupies one UTF-16 code unit                  |
| `K00010` | `surrogate-code-unit`               | near-miss | Escaped single surrogate code unit fits a character              |
| `K00010` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00010` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00010` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00010` | `continues-after-report`            | recovery  | Later declaration still reports its own literal error.           |
| `K00011` | `bare-binary-prefix`                | fires     | Binary prefix without digits                                     |
| `K00011` | `bare-hex-prefix`                   | fires     | Hexadecimal prefix without digits                                |
| `K00011` | `binary-prefix-at-eof`              | fires     | Empty radix prefix at physical EOF                               |
| `K00011` | `binary-prefix-before-f`            | fires     | Binary prefix before f does not become a float                   |
| `K00011` | `binary-prefix-before-letter`       | fires     | Binary prefix before identifier                                  |
| `K00011` | `empty-radix-before-punctuation`    | fires     | Empty binary and hex prefixes before closing parenthesis         |
| `K00011` | `empty-radix-with-suffix`           | fires     | Empty radix prefix retains integer suffix                        |
| `K00011` | `hex-prefix-at-eof`                 | fires     | Empty radix prefix at physical EOF                               |
| `K00011` | `plain-integer`                     | near-miss | Decimal digits need no radix prefix                              |
| `K00011` | `populated-radix`                   | near-miss | Each radix prefix is followed by one digit                       |
| `K00011` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00011` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00011` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00011` | `continues-after-report`            | recovery  | Later declaration still reports its own literal error.           |
| `K00012` | `nonhex-after-prefix`               | fires     | Letter outside the hexadecimal alphabet                          |
| `K00012` | `hex-digit`                         | near-miss | Hexadecimal prefix followed by hex digits                        |
| `K00012` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00012` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00012` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00012` | `continues-after-report`            | recovery  | Later declaration still reports its own literal error.           |
| `K00013` | `exponent-only-underscores`         | fires     | Exponent has underscores but no digit                            |
| `K00013` | `fraction-exponent-empty`           | fires     | Leading-dot fraction with empty exponent                         |
| `K00013` | `signed-empty-exponent`             | fires     | Exponent sign without digits                                     |
| `K00013` | `whole-exponent-empty`              | fires     | Exponent after whole digits has no digits                        |
| `K00013` | `fraction-without-exponent`         | near-miss | Fraction need not have an exponent                               |
| `K00013` | `signed-exponent`                   | near-miss | Signed exponent contains digits                                  |
| `K00013` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00013` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00013` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00013` | `continues-after-report`            | recovery  | Later declaration still reports its own literal error.           |
| `K00014` | `decimal-underscore-before-long`    | fires     | Trailing digit underscore before long suffix                     |
| `K00014` | `radix-leading-underscore`          | fires     | Leading underscore after radix prefix                            |
| `K00014` | `radix-trailing-underscore`         | fires     | Trailing underscore in radix digits                              |
| `K00014` | `trailing-decimal-underscore`       | fires     | Decimal digit group ends in underscore                           |
| `K00014` | `underscore-only-radix`             | fires     | Radix prefix followed only by underscores.                       |
| `K00014` | `identifier-initial-underscore`     | near-miss | Initial underscore starts identifier rather than numeric literal |
| `K00014` | `interior-underscores`              | near-miss | Repeated interior underscores and radix groups                   |
| `K00014` | `unsigned-suffix-boundary`          | near-miss | Underscore immediately before unsigned suffix is accepted.       |
| `K00014` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00014` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00014` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00014` | `continues-after-report`            | recovery  | Later declaration still reports its own literal error.           |
| `K00015` | `nonbinary-digit`                   | fires     | Decimal digit outside binary alphabet                            |
| `K00015` | `binary-digits`                     | near-miss | Only zero and one in binary literal                              |
| `K00015` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00015` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00015` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00015` | `continues-after-report`            | recovery  | Later declaration still reports its own literal error.           |
| `K00016` | `negative-magnitude-overflow`       | fires     | Unary minus operand exceeds signed literal maximum               |
| `K00016` | `signed-binary-overflow`            | fires     | Signed binary value exceeds Long maximum                         |
| `K00016` | `signed-decimal-overflow`           | fires     | Decimal value exceeds signed long                                |
| `K00016` | `signed-hex-overflow`               | fires     | Hexadecimal value exceeds signed long with and without suffix    |
| `K00016` | `unsigned-decimal-and-hex-overflow` | fires     | Ungrouped unsigned decimal and hexadecimal overflow              |
| `K00016` | `unsigned-radix-overflow`           | fires     | Unsigned decimal hex and binary values exceed unsigned long      |
| `K00016` | `signed-max`                        | near-miss | Largest signed hexadecimal value fits                            |
| `K00016` | `signed-maxima`                     | near-miss | Largest signed values fit in decimal and binary                  |
| `K00016` | `signed-promotion`                  | near-miss | Unsuffixed decimal past Int range promotes to Long               |
| `K00016` | `small-long`                        | near-miss | Explicit long suffix fits signed range                           |
| `K00016` | `unsigned-maxima`                   | near-miss | Unsigned maxima in decimal hex and binary                        |
| `K00016` | `unsigned-promotion`                | near-miss | UInt promotes to ULong and largest unsigned values fit           |
| `K00016` | `malformed-radix`                   | unknown   | Empty radix prefix is reported by the lexer alone.               |
| `K00016` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00016` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00016` | `continues-after-overflow`          | recovery  | Subsequent literal is checked after overflow                     |
| `K00017` | `exponent-underscore`               | fires     | Underscore at either exponent boundary                           |
| `K00017` | `suffix-underscore`                 | fires     | Underscore before float suffix                                   |
| `K00017` | `trailing-fraction-underscore`      | fires     | Underscore at end of fractional digits                           |
| `K00017` | `whole-part-trailing-underscore`    | fires     | Underscore before fractional dot                                 |
| `K00017` | `interior-exponent-underscore`      | near-miss | Underscore between exponent digits                               |
| `K00017` | `interior-fraction-underscore`      | near-miss | Underscores between fractional digits                            |
| `K00017` | `interior-whole-underscore`         | near-miss | Underscore between whole-part digits                             |
| `K00017` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00017` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00017` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00017` | `continues-after-report`            | recovery  | Later declaration still reports its own literal error.           |
| `K00018` | -                                   | fires     | Descriptor has no emitter. Valid floating literals are accepted. |
| `K00018` | `infinity`                          | near-miss | Float and double round to infinity                               |
| `K00018` | -                                   | unknown   | Descriptor has no emitter. Valid floating literals are accepted. |
| `K00018` | -                                   | gate      | Descriptor has no emitter. Valid floating literals are accepted. |
| `K00018` | -                                   | binary    | Descriptor has no emitter. Valid floating literals are accepted. |
| `K00018` | -                                   | recovery  | Descriptor has no emitter. Valid floating literals are accepted. |
| `K00019` | -                                   | fires     | Descriptor has no emitter. Valid floating literals are accepted. |
| `K00019` | `representable-subnormal`           | near-miss | Representable subnormal and boundary floating values             |
| `K00019` | `rounded-zero`                      | near-miss | Float and double round to zero                                   |
| `K00019` | -                                   | unknown   | Descriptor has no emitter. Valid floating literals are accepted. |
| `K00019` | -                                   | gate      | Descriptor has no emitter. Valid floating literals are accepted. |
| `K00019` | -                                   | binary    | Descriptor has no emitter. Valid floating literals are accepted. |
| `K00019` | -                                   | recovery  | Descriptor has no emitter. Valid floating literals are accepted. |
| `K00024` | `hex-character-escape`              | fires     | Hexadecimal escape in character literal                          |
| `K00024` | `hex-escape-no-digits`              | fires     | Hex escape rejected even without following digits                |
| `K00024` | `hex-string-escape`                 | fires     | Hexadecimal escape in string                                     |
| `K00024` | `escaped-backslash`                 | near-miss | Escaped backslash before x is ordinary content                   |
| `K00024` | `raw-hex-content`                   | near-miss | Raw string does not interpret backslashes                        |
| `K00024` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00024` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00024` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00024` | `continues-after-report`            | recovery  | Later declaration still reports its own literal error.           |
| `K00026` | `extra-digit-in-character-literal`  | fires     | Fifth hexadecimal digit in character escape                      |
| `K00026` | `exact-character-escape`            | near-miss | Character Unicode escape has exactly four digits.                |
| `K00026` | `extra-digit-in-string`             | near-miss | Fifth hexadecimal digit is string content                        |
| `K00026` | `paired-surrogate-escapes`          | near-miss | String escapes may encode surrogate pairs and extra digits       |
| `K00026` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00026` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00026` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00026` | `continues-after-report`            | recovery  | Later declaration still reports its own literal error.           |
| `K00027` | `short-character-unicode-escape`    | fires     | One two and three hexadecimal digits in character escapes        |
| `K00027` | `short-unicode-escape`              | fires     | Unicode escape with fewer than four digits                       |
| `K00027` | `four-hex-digits`                   | near-miss | Exactly four hexadecimal digits are accepted                     |
| `K00027` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00027` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00027` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00027` | `continues-after-report`            | recovery  | Later declaration still reports its own literal error.           |
| `K00028` | `nested-string-at-eof`              | fires     | EOF inside nested single-line string leaves interpolation open   |
| `K00028` | `unclosed-expression`               | fires     | Template expression reaches EOF                                  |
| `K00028` | `literal-dollar`                    | near-miss | Dollars without interpolation prefixes and quoted references     |
| `K00028` | `multidollar-closed`                | near-miss | Complete multi-dollar template with literal dollars              |
| `K00028` | `nested-expression`                 | near-miss | Nested braces and nested string template close normally          |
| `K00028` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00028` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00028` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00028` | -                                   | recovery  | The open interpolation is reported at EOF.                       |
| `K00030` | `unclosed-raw-string`               | fires     | Raw string reaches EOF                                           |
| `K00030` | `closed-raw-string`                 | near-miss | Raw string spans lines and closes                                |
| `K00030` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00030` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00030` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00030` | -                                   | recovery  | The open raw string is reported at EOF.                          |
| `K00031` | `missing-backtick-after-newline`    | fires     | Second opening backtick has no closing backtick                  |
| `K00031` | `missing-closing-backtick`          | fires     | No closing backtick in file                                      |
| `K00031` | `closed-backtick`                   | near-miss | Quoted identifier closes on same line                            |
| `K00031` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00031` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00031` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00031` | `continues-after-report`            | recovery  | Later declaration still reports its own literal error.           |
| `K00032` | `empty-name`                        | fires     | Empty quoted identifier                                          |
| `K00032` | `nonempty-backtick`                 | near-miss | One character in quoted identifier                               |
| `K00032` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00032` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00032` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00032` | `continues-after-report`            | recovery  | Later declaration still reports its own literal error.           |
| `K00033` | `closing-backtick-after-newline`    | fires     | Closing backtick follows a line terminator                       |
| `K00033` | `same-line-backtick`                | near-miss | Closing backtick precedes newline                                |
| `K00033` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00033` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00033` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00033` | `continues-after-report`            | recovery  | Later declaration still reports its own literal error.           |
| `K00034` | `radix-lowercase-suffix`            | fires     | Lowercase long suffix on radix integer                           |
| `K00034` | `signed-lowercase-suffix`           | fires     | Lowercase signed long suffix                                     |
| `K00034` | `unsigned-lowercase-suffix`         | fires     | Lowercase unsigned long suffix                                   |
| `K00034` | `unsigned-uppercase-suffix`         | near-miss | Uppercase long suffix across radices                             |
| `K00034` | `uppercase-suffix`                  | near-miss | Uppercase long suffix                                            |
| `K00034` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00034` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00034` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00034` | `continues-after-report`            | recovery  | Later declaration still reports its own literal error.           |
| `K00035` | `grouped-leading-zero`              | fires     | Leading zero separated by underscore                             |
| `K00035` | `leading-zero-in-script`            | fires     | Decimal leading zero in script source                            |
| `K00035` | `leading-zero-integer`              | fires     | Leading zero before another digit                                |
| `K00035` | `leading-zero-float`                | near-miss | Leading zeros in decimal floating literals                       |
| `K00035` | `radix-leading-zero`                | near-miss | Leading zero digits allowed in radix literals                    |
| `K00035` | `single-zero`                       | near-miss | Single decimal zero                                              |
| `K00035` | `suffix-only-float`                 | near-miss | Leading zero before float suffix is legal                        |
| `K00035` | `zero-fraction`                     | near-miss | Zero whole part in fractional literal                            |
| `K00035` | -                                   | unknown   | Rule reads source characters without resolution.                 |
| `K00035` | -                                   | gate      | Rule applies at every supported language level.                  |
| `K00035` | -                                   | binary    | Rule reads no declarations.                                      |
| `K00035` | `continues-after-report`            | recovery  | Later declaration still reports its own literal error.           |

## Failure paths

- The lexer advances on malformed source and returns a complete token
  stream to the parser. If token dispatch stalls, the lexer driver
  asserts in debug builds. In release builds it consumes one character
  as an `ERROR` token and uses `K00001` when dispatch supplies no
  diagnostic (`SPC-0410`).
- `K00001`, `K00002`, `K00003`: the offending code point becomes a
  one-character `ERROR` token and lexing resumes at the next character;
  for `K00003`, any following ASCII digits lex as a normal numeric
  literal.
- `K00004`: a single-line string closes at the newline (consuming it) or
  at EOF and returns to `Mode::Normal`; an unclosed character literal
  emits a `CHAR_LITERAL` token up to the closing `'`, newline, or EOF.
- `K00005`: a `BLOCK_COMMENT` or `DOC_COMMENT` token spans from `/*` to
  EOF.
- Escape errors `K00006`, `K00007`, `K00024`, `K00026`, and `K00027`
  consume the malformed escape and continue scanning to the closing
  delimiter, keeping the enclosing literal intact.
- Character-literal errors `K00008`, `K00009`, and `K00010` emit a
  `CHAR_LITERAL` token and resume after the closing quote.
- Numeric errors: `K00011` covers the prefix and any integer suffix. A
  following identifier starts its own token; `K00012` emits
  `INT_LITERAL` over `0x` and lexes the following characters as separate
  tokens; `K00013` emits `DOUBLE_LITERAL` or `FLOAT_LITERAL` with the
  empty exponent; `K00014`, `K00015`, `K00017`, `K00034`, and `K00035`
  retain the full literal as one token with its computed `SyntaxKind`.
- `K00028` and `K00030` keep all emitted tokens and attach the
  diagnostic to the final byte at EOF.
- `K00031` and `K00033` consume only the opening backtick as an `ERROR`
  token; `K00032` emits a zero-content `IDENT`.
- `K00016` emits and continues; the literal token remains in the CST and
  sibling expressions continue analyzing.
