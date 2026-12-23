---
id: SPC-1510
artifact: spec
status: live
revised: 2026-12-23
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

| Field                         | Value                                                                                                                                                                             |
| ----------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implemented codes (`kind.rs`) | **29** (`29 Error`, `0 Warning`, `0 Information`, `0 Hint`): `K00001`–`K00019`, `K00024`, `K00026`–`K00028`, `K00030`–`K00035` (`K00020`–`K00023`, `K00025`, `K00029` unassigned) |
| Emitting crate                | `vlie-parser` (`lexer/kotlin/{mod.rs,string.rs,number.rs}` for 26 lexer codes; `analysis/kotlin/literals.rs` for `K00016`, `K00018`, `K00019`)                                    |

All 29 descriptors are declared in `crates/vlie-common/src/diagnostics/kind.rs` with `LevelRule::Fixed(Severity::Error)` and `Counterpart::Kotlinc` (using `SYNTAX` for grammar-recovery rules without a dedicated FIR factory).

## Scope

Theme `00` (`lexical`) covers Kotlin tokenization and literal-range errors: characters that cannot begin a token, malformed or out-of-range numeric literals, invalid escapes, and unterminated strings, character literals, block comments, string interpolations, and backtick identifiers. The whole-catalog contract lives in `SPC-1500`.

## Boundary

- Twenty-six codes (`K00001`–`K00015`, `K00017`, `K00024`, `K00026`–`K00028`, `K00030`–`K00035`) are model by-products of the Kotlin lexer (`vlie-parser/src/lexer/kotlin/`), produced while `token_stream` tokenizes source text. Per-token scanners return an optional `DiagnosticKind` attached to the token's byte range. `lex_string_content` pushes sub-token diagnostics into the lexer's buffer. Unterminated EOF contexts emit a 1-byte diagnostic covering the final byte (`offset.saturating_sub(1)..offset`). All land in `LexOutput.diagnostics`, surfaced by `lexer_diagnostics` and composed into `syntax_diagnostics`.
- Three literal-range codes (`K00016` `IntegerOverflow`, `K00018` `FloatOverflow`, `K00019` `FloatUnderflow`) are emitted by syntax analysis (`crates/vlie-parser/src/analysis/kotlin/literals.rs`), dispatched on `KT_LITERAL_EXPR`, and grouped in theme `00` by subject rather than by stage.
- Kotlin processes `\uXXXX` escapes inside single-line string and character literals. Each four-digit escape encodes one UTF-16 code unit, including surrogate values (`REQ-5525`). Java (`J`) and Kotlin (`K`) catalogs are separate (`SPC-0780`).
- Codes `K00020`–`K00023`, `K00025`, and `K00029` are unassigned in this theme. Dollar signs outside a valid interpolation prefix remain literal string content (`REQ-5529`).

## Behaviour

Every code in this theme has `Error` severity and is non-configurable.

### K00001 UnexpectedChar

- **Trigger**: A character outside a literal that cannot begin any Kotlin token, including non-ASCII whitespace such as NBSP (`REQ-5501`).
- **Message**: `"unexpected character"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/mod.rs`). `lex_normal` exhausts every token branch (whitespace, newline, comment, string, char, number, backtick, identifier, brace, `lex_operator`, multi-dollar prefix) and its fallback classifier's `else` arm (not NUL, not a non-whitespace control character, not a non-ASCII numeric) returns `(SyntaxKind::ERROR, Some(KUnexpectedChar))`. Compiler ref: `kotlinc` `ILLEGAL_CHARACTER`.

### K00002 IllegalChar

- **Trigger**: A NUL byte (`\x00`) or a control character other than Kotlin whitespace (`\t`, `\n`, `\r`, U+000B, U+000C) outside a literal (`REQ-5502`).
- **Message**: `"illegal character"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/mod.rs`). `lex_normal`'s unknown-character classifier returns `(SyntaxKind::ERROR, Some(KIllegalChar))`. Non-ASCII spaces are not control characters and report `K00001`. Compiler ref: `kotlinc` `ILLEGAL_CHARACTER`.

### K00003 IllegalNonAsciiDigit

- **Trigger**: A non-ASCII numeric character (such as Arabic-Indic U+0660) where a numeric literal begins (`REQ-5503`).
- **Message**: `"non-ASCII digit in numeric literal"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/mod.rs`). The character fails `c.is_ascii_digit`, skips `lex_number_kotlin`, and matches `!c.is_ascii && c.is_numeric` in `lex_normal`'s fallback classifier, returning `(SyntaxKind::ERROR, Some(KIllegalNonAsciiDigit))`. Compiler ref: `kotlinc` `ILLEGAL_CONST_EXPRESSION`.

### K00004 UnterminatedString

- **Trigger**: A single-line string `"..."` not closed before a newline or EOF, or an unclosed or multi-character `char` literal (triple-quoted strings report `K00030`) (`REQ-5504`).
- **Message**: `"unterminated string literal"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/mod.rs`, `string.rs`) on three paths:
- `lex_string_content` encounters `\n` or `\r` in a single-line string and returns `(SyntaxKind::STRING_TEMPLATE_END, Some(KUnterminatedString))`.
- At EOF, `LexerState::finish` finds `Mode::SingleLineString` with an empty interpolation stack and pushes a 1-byte diagnostic at the final byte before EOF.
- `lex_char_literal` reaches EOF, an unclosed line end, or extra characters before a closing `'` and returns `(SyntaxKind::CHAR_LITERAL, Some(KUnterminatedString))`.
- Compiler ref: `kotlinc` `UNCLOSED_STRING_LITERAL`.

### K00005 UnterminatedBlockComment

- **Trigger**: A `/* ... */` block or doc comment not closed before EOF (`REQ-5505`).
- **Message**: `"unterminated block comment"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/mod.rs`). `lex_block_comment` with nesting enabled reaches EOF before nesting depth returns to zero and returns `false`, emitting `KUnterminatedBlockComment` on the `BLOCK_COMMENT` or `DOC_COMMENT` token. Compiler ref: `kotlinc` `UNCLOSED_COMMENT`.

### K00006 InvalidEscape

- **Trigger**: A backslash in a single-line string or character literal followed by a character outside `n`, `t`, `r`, `\`, `'`, `"`, `$`, `b`, `u`, and `x` (`\$` is valid; `\x` reports `K00024`) (`REQ-5506`).
- **Message**: `"invalid escape sequence"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/string.rs`). `lex_kotlin_escape`'s catch-all arm consumes the character and returns `KInvalidEscape`; `lex_string_content` pushes it over the escape's sub-token range, and `lex_char_literal` returns it on the `CHAR_LITERAL` token. Compiler ref: `kotlinc` `ILLEGAL_ESCAPE`.

### K00007 InvalidUnicodeEscape

- **Trigger**: `\u` in a single-line string or character literal followed by zero ASCII hex digits (a non-hex character or EOF) (`REQ-5507`).
- **Message**: `"invalid unicode escape"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/string.rs`). `lex_kotlin_escape`'s `'u'` arm with `count == 0` returns `KInvalidUnicodeEscape` (one to three hex digits report `K00027`). Compiler ref: `kotlinc` `ILLEGAL_ESCAPE`.

### K00008 EmptyCharLiteral

- **Trigger**: `''`, a character literal with no content (`REQ-5508`).
- **Message**: `"empty character literal"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/string.rs`). `lex_char_literal` sees `'` immediately after the opening `'` and returns `(SyntaxKind::CHAR_LITERAL, Some(KEmptyCharLiteral))`. Compiler ref: `kotlinc` `EMPTY_CHARACTER_LITERAL`.

### K00009 IllegalLineEndInCharLit

- **Trigger**: A character literal whose opening `'` is immediately followed by `\n`, `\r`, or `\r\n` and then a closing `'` (`REQ-5509`).
- **Message**: `"illegal line end in character literal"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/string.rs`). `lex_char_literal` checks for a closing `'` right after the line terminator and returns `(SyntaxKind::CHAR_LITERAL, Some(KIllegalLineEndInCharLit))`. Compiler ref: `kotlinc` `ILLEGAL_LINE_END_IN_CHARACTER_LITERAL`.

### K00010 MultipleSurrogates

- **Trigger**: A character literal whose single content character satisfies `ch.len_utf16 > 1` (a supplementary code point above U+FFFF) (`REQ-5510`).
- **Message**: `"multiple surrogate pairs in character literal"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/string.rs`). `lex_char_literal` returns `(SyntaxKind::CHAR_LITERAL, Some(KMultipleSurrogates))`. Compiler ref: `kotlinc` `ILLEGAL_CHARACTER`.

### K00011 InvalidNumericLiteral

- **Trigger**: A `0b`/`0B` prefix with no digits or underscores, regardless of what follows. An empty `0x`/`0X` prefix also triggers this diagnostic when the position after the prefix and any integer suffix is EOF or the next character is neither alphanumeric nor `_` (`REQ-5511`).
- **Message**: `"invalid numeric literal"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/number.rs`). `lex_radix` reports `KInvalidNumericLiteral` whenever its scan of binary digits and underscores consumes no bytes. Digits `2`–`9` trigger `K00015` and a run of underscores alone triggers `K00014`. Only the hex radix checks the next character after an empty scan and any integer suffix, reporting `K00012` for an alphanumeric character or `_` and `K00011` otherwise. Compiler ref: `kotlinc` `INT_LITERAL_OUT_OF_RANGE`.

### K00012 ExpectedHexDigit

- **Trigger**: A `0x`/`0X` prefix that consumes no hex digits and is followed by an alphanumeric character or `_` (`REQ-5512`).
- **Message**: `"expected hexadecimal digit"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/number.rs`). `lex_radix` returns `KExpectedHexDigit` and leaves the following characters for subsequent tokens. Compiler ref: `kotlinc` `INT_LITERAL_OUT_OF_RANGE`.

### K00013 ExpectedDigit

- **Trigger**: A floating-point exponent marker `e`/`E` (with optional `+`/`-`) followed by no ASCII digit or underscore (`REQ-5513`).
- **Message**: `"expected digit"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/number.rs`). `lex_float_tail` returns `KExpectedDigit` when the exponent holds no digit (for example, `1e`, `1.0e`, or `.5e`). Compiler ref: `kotlinc` `FLOAT_LITERAL_CONFORMS_*`.

### K00014 NumericUnderscoreSequence

- **Trigger**: An integer literal whose digits, after dropping a `0x`/`0b` prefix and one trailing `l`/`L`, start or end with an underscore (`REQ-5514`). Any run of underscores between two digits is valid. A leading `_` starts an identifier and never enters numeric lexing.
- **Message**: `"illegal underscore sequence in numeric literal"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/number.rs`). `int_has_illegal_underscore` checks the consumed text. Compiler ref: `kotlinc` `ILLEGAL_UNDERSCORE`.

### K00015 IllegalBinaryDigit

- **Trigger**: A digit `2`–`9` inside a `0b`/`0B` binary literal (`REQ-5515`).
- **Message**: `"illegal binary digit"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/number.rs`). `lex_radix` consumes digits `2`–`9` and returns `KIllegalBinaryDigit` ahead of underscore or suffix diagnostics. Compiler ref: `kotlinc` `INT_LITERAL_OUT_OF_RANGE`.

### K00017 MalformedFpLit

- **Trigger**: A floating-point literal whose whole part, fraction, or exponent starts or ends with an underscore (`1_.5`, `1.5_`, `1e_5`, `1_f`) (`REQ-5517`). An underscore between two digits is valid (`1.0_5`).
- **Message**: `"malformed floating-point literal"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/number.rs`). `float_has_illegal_underscore` checks the consumed text, and `KExpectedDigit` takes precedence. Compiler ref: `kotlinc` `ILLEGAL_UNDERSCORE`.

### K00024 UnsupportedHexEscape

- **Trigger**: A `\x` escape sequence in a single-line string or character literal (`REQ-5524`).
- **Message**: `"unsupported hex escape sequence"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/string.rs`). `lex_kotlin_escape` consumes `x` and any following ASCII hex digits and returns `KUnsupportedHexEscape`. Finer split of `kotlinc` `ILLEGAL_ESCAPE`.

### K00026 LexerInvalidUnicodeOverflow

- **Trigger**: A character literal with a `\u` escape of four ASCII hex digits immediately followed by another ASCII hex digit (`REQ-5526`). A quoted string treats the extra digits as content.
- **Message**: `"extra hexadecimal digits after Unicode escape in character literal"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/string.rs`). In a character literal, `lex_kotlin_escape` consumes the extra ASCII hex digits and returns `KLexerInvalidUnicodeOverflow`.

### K00027 LexerInvalidHexDigits

- **Trigger**: A `\u` escape that stops on a non-hex character after 1 to 3 ASCII hex digits (`REQ-5527`).
- **Message**: `"invalid hexadecimal digits in escape"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/string.rs`). `lex_kotlin_escape`'s `'u'` arm returns `KLexerInvalidHexDigits` when `0 < count < 4`. Finer split of `kotlinc` `ILLEGAL_ESCAPE`.

### K00028 UnterminatedInterpolation

- **Trigger**: A `${ ... }` template interpolation block not closed before EOF (`REQ-5528`).
- **Message**: `"unterminated string interpolation"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/mod.rs`, `string.rs`). On `${`, `lex_string_content` pushes `(mode, brace_depth)` onto the interpolation stack, switches to `Mode::Normal`, and sets `brace_depth = 1`. At EOF, if the stack is non-empty (in `Mode::Normal` or a nested `Mode::SingleLineString`), `LexerState::finish` pushes `KUnterminatedInterpolation` over the 1-byte range at the final byte before EOF. Compiler ref: `kotlinc` `UNCLOSED_TEMPLATE`.

### K00030 UnterminatedMultilineString

- **Trigger**: A raw `"""` multiline string not closed before EOF (`REQ-5530`).
- **Message**: `"unterminated multiline string"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/mod.rs`). At EOF, `LexerState::finish` pushes `KUnterminatedMultilineString` in `Mode::MultiLineString` over the 1-byte range at the final byte before EOF. Compiler ref: `kotlinc` `UNCLOSED_STRING_LITERAL`.

### K00031 UnterminatedBacktickIdentifier

- **Trigger**: An opening backtick with no closing backtick anywhere later in the file (`REQ-5531`).
- **Message**: `"unterminated backtick identifier"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/string.rs`). `lex_backtick_ident` returns `(SyntaxKind::ERROR, Some(KUnterminatedBacktickIdentifier))` when `close_pos` is `None`. Compiler ref: `kotlinc` `UNCLOSED_BACKTICK`.

### K00032 EmptyBacktickIdentifier

- **Trigger**: Two adjacent backticks (` ` ``) with no identifier characters between them (`REQ-5532`).
- **Message**: `"empty backtick identifier"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/string.rs`). `lex_backtick_ident` with `close == 0` returns `(SyntaxKind::IDENT, Some(KEmptyBacktickIdentifier))`. Compiler ref: `kotlinc` `INVALID_CHARACTERS`.

### K00033 NewlineInBacktickIdentifier

- **Trigger**: A closing backtick exists later in the file, but a line terminator (`\n` or `\r`) appears before it (`REQ-5533`).
- **Message**: `"newline inside backtick identifier"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/string.rs`). `lex_backtick_ident` returns `(SyntaxKind::ERROR, Some(KNewlineInBacktickIdentifier))` when `nl < close`. Compiler ref: `kotlinc` `UNCLOSED_BACKTICK`.

### K00034 WrongLongSuffix

- **Trigger**: A lowercase `l` long suffix on an integer literal, bare (`1l`) or after `u`/`U` (`1ul`); uppercase `L` is valid (`REQ-5534`).
- **Message**: `"use 'L' instead of 'l' for a long literal suffix"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/number.rs`). `lex_int_suffix` (shared by decimal, hex, and binary integer lexing) returns `KWrongLongSuffix` at `Error` severity (matching `kotlinc`, and the lexer has no warning tier), preserving `LONG_LITERAL` or `ULONG_LITERAL` with the literal's full text so parsing and typing continue unaffected. Compiler ref: `kotlinc` `WRONG_LONG_SUFFIX`.

### K00035 LeadingZeroInDecimalLiteral

- **Trigger**: A decimal integer literal starting with `0` followed by at least one additional decimal digit (`0123`, `0_1`); a lone `0` and floating-point literals (`0123.5`, `01e2`, `01f`) are valid (`REQ-5535`).
- **Message**: `"leading zeros are not allowed in a decimal literal"`
- **Emission and detection**: Lexer (`crates/vlie-parser/src/lexer/kotlin/number.rs`). `has_leading_zero` checks the digits, and `KLeadingZeroInDecimalLiteral` precedes the underscore and suffix diagnostics.

### K00016 IntegerOverflow

- **Trigger**: An integer token in a `KT_LITERAL_EXPR` whose value exceeds its widest type. A signed literal (`INT_LITERAL`, `LONG_LITERAL`) in any radix must not exceed `Long.MAX_VALUE`, and an unsigned one (`UINT_LITERAL`, `ULONG_LITERAL`) must not exceed `ULong.MAX_VALUE` (`REQ-5516`). An unsuffixed literal past `Int` promotes to `Long`, and a `u` literal past `UInt` promotes to `ULong`. The operand of a unary minus is judged by itself, so `-9223372036854775808L` overflows.
- **Message**: `"integer number too large"`
- **Emission and detection**: Syntax analysis (`crates/vlie-parser/src/analysis/kotlin/literals.rs`), `IntegerOverflow` dispatched on `KT_LITERAL_EXPR`. Compiler ref: `kotlinc` `INT_LITERAL_OUT_OF_RANGE`.

### K00018 FloatOverflow

- **Trigger**: A `FLOAT_LITERAL` or `DOUBLE_LITERAL` token in a `KT_LITERAL_EXPR` that rounds to infinity as a `Double` (`REQ-5518`). An `f`/`F` literal is checked against the `Double` range only, as `kotlinc` accepts values beyond `Float.MAX_VALUE`.
- **Message**: `"floating-point number too large"`
- **Emission and detection**: Syntax analysis (`crates/vlie-parser/src/analysis/kotlin/literals.rs`), `FloatRangeCheck` dispatched on `KT_LITERAL_EXPR`. Compiler ref: `kotlinc` `FLOAT_LITERAL_OUT_OF_RANGE`.

### K00019 FloatUnderflow

- **Trigger**: A positive `FLOAT_LITERAL` or `DOUBLE_LITERAL` token in a `KT_LITERAL_EXPR` whose value is subnormal as a `Double`, with or without an `f`/`F` suffix (`REQ-5519`).
- **Message**: `"floating-point number too small"`
- **Emission and detection**: Syntax analysis (`crates/vlie-parser/src/analysis/kotlin/literals.rs`), `FloatRangeCheck` dispatched on `KT_LITERAL_EXPR`. Compiler ref: `kotlinc` `FLOAT_LITERAL_OUT_OF_RANGE`.

## Failure paths

- The lexer advances on malformed source and returns a complete token stream to the parser. If token dispatch stalls, the lexer driver asserts in debug builds. In release builds it consumes one character as an `ERROR` token and uses `K00001` when dispatch supplies no diagnostic (`SPC-0410`).
- `K00001`, `K00002`, `K00003`: the offending code point becomes a one-character `ERROR` token and lexing resumes at the next character; for `K00003`, any following ASCII digits lex as a normal numeric literal.
- `K00004`: a single-line string closes at the newline (consuming it) or at EOF and returns to `Mode::Normal`; an unclosed character literal emits a `CHAR_LITERAL` token up to the closing `'`, newline, or EOF.
- `K00005`: a `BLOCK_COMMENT` or `DOC_COMMENT` token spans from `/*` to EOF.
- Escape errors `K00006`, `K00007`, `K00024`, `K00026`, and `K00027` consume the malformed escape and continue scanning to the closing delimiter, keeping the enclosing literal intact.
- Character-literal errors `K00008`, `K00009`, and `K00010` emit a `CHAR_LITERAL` token and resume after the closing quote.
- Numeric errors: `K00011` covers the prefix and any integer suffix. A following identifier starts its own token; `K00012` emits `INT_LITERAL` over `0x` and lexes the following characters as separate tokens; `K00013` emits `DOUBLE_LITERAL` or `FLOAT_LITERAL` with the empty exponent; `K00014`, `K00015`, `K00017`, `K00034`, and `K00035` retain the full literal as one token with its computed `SyntaxKind`.
- `K00028` and `K00030` keep all emitted tokens and attach the diagnostic to the final byte at EOF.
- `K00031` and `K00033` consume only the opening backtick as an `ERROR` token; `K00032` emits a zero-content `IDENT`.
- `K00016`, `K00018`, and `K00019` emit and continue; the literal token remains in the CST and sibling expressions continue analyzing.
