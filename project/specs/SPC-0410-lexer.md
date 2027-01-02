---
id: SPC-0410
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-1500,
    REQ-1501,
    REQ-1502,
    REQ-1503,
    REQ-1504,
    REQ-1505,
    REQ-1506,
    REQ-1507,
    REQ-1508,
    REQ-1510,
    REQ-1511,
    REQ-1512,
    REQ-1513,
    REQ-1514,
    REQ-1515,
    REQ-1516,
    REQ-1517,
    REQ-1631,
    REQ-7606,
    REQ-8001,
    REQ-8003,
    REQ-8004,
    REQ-8007,
    REQ-8011,
    REQ-8012,
    REQ-8013,
    REQ-8015,
    REQ-8020,
    REQ-8021,
    REQ-8930,
    REQ-8931,
    REQ-8933,
    REQ-8934,
    REQ-8935,
    REQ-8995,
    REQ-9741,
  ]
---

# The Java and Kotlin lexers

## Status

| Attribute      | Value                                                                                                                                                                                                                   |
| -------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation | **Implemented** — Java (through Java 27) and Kotlin lexers, `JavaCursor`, `LineIndex`, literal decoders, and lexical diagnostics are live                                                                               |
| Owning crates  | `vlie-lexing` (`lexer/`), `vlie-syntax` (`line_index.rs`), `vlie-parse-queries` (`src/queries.rs`), `vlie-vfs` (`src/encoding.rs`), `vlie-syntax-kind` (`syntax_kind/`), `vlie-diagnostics` (`src/diagnostics/kind.rs`) |

## Scope

This specification defines how `vlie-parse-queries` turns UTF-8 Java
(through Java 27, `SPC-0180`) and Kotlin source text into a lossless
token stream and lexical diagnostics. Lexers classify bytes and
understand no grammar. Incremental re-lexing belongs to `SPC-0420`,
`TokenSource` to `SPC-0430`, and full diagnostic rule cards to
`SPC-1020` and the Kotlin theme-00 catalog. Part of `SPC-0400`.

## Boundary

Entry points:

- `vlie_parse_queries::lexer::java::token_stream(input: &str) -> LexOutput`
  (also re-exported at crate root)
- `vlie_parse_queries::lexer::kotlin::token_stream(input: &str) -> LexOutput`
- Literal value decoders:
  `lexer::java_literal::{java_string_value, java_char_value}`,
  `lexer::kotlin_literal::{kotlin_template_part_value, kotlin_string_ref_name, kotlin_char_value, kotlin_integer_value}`,
  and
  `lexer::float_literal::{float_literal_value, double_literal_value}`.
  String decoders return `vlie_diagnostics::JvmString`, which holds
  UTF-8 text or, when a surrogate is unpaired, the UTF-16 code units.
  HIR lowering, constant evaluation, and the literal-range checks share
  these decoders

```rust
pub struct Token {
 pub kind: SyntaxKind,
 pub len: u32,
}

pub struct LexOutput {
 pub tokens: Vec<Token>,
 pub diagnostics: Vec<Diagnostic>,
}
```

- `Token` is defined in `crates/syntax/vlie-syntax-kind/src/token.rs`
  and re-exported by `vlie-parse-queries` (`vlie_parse_queries::Token`,
  `vlie_parse_queries::lexer::Token`). It is 8 bytes (a 16-bit
  `SyntaxKind` and a 32-bit byte length), checked by a compile-time
  assertion in `crates/syntax/vlie-syntax-kind/src/token.rs`, and stores
  no text (`REQ-8995`); callers slice the source using cumulative byte
  offsets.
- Only a character no token starts with gets `SyntaxKind::ERROR`.
  Malformed literals with diagnostics (such as unterminated strings or
  bad numbers) retain their nominal token kind and report through
  `LexOutput::diagnostics` (`REQ-1507`).
- No lexer emits a zero-length token.

### Source encoding boundary

The lexer always receives UTF-8 `&str`. For files loaded from disk,
`crates/workspace/vlie-vfs/src/encoding.rs` (`SourceEncoding::javac`)
decodes bytes using the compilation's `-encoding` option (defaulting to
UTF-8):

- Supports UTF-8, US-ASCII, ISO-8859-1, Windows-1252, UTF-16, and 33
  additional Java/WHATWG charsets via `encoding_rs` and
  `vlie_core::java_charset`.
- Skips binary files containing a NUL byte in the first 8 KiB for
  ASCII-compatible encodings and strips a UTF-8 BOM.
- Replaces unmappable byte sequences with `U+FFFD` and records their
  byte offsets on `SourceFile::undecodable`.
  `queries::lexer_diagnostics` emits `J00033` (`IllegalCharForEncoding`)
  at each recorded `U+FFFD` and suppresses `J00001` at that same
  position; an unsupported `-encoding` name is reported at compilation
  level as `J33001` (`UnsupportedEncoding`).

## Behaviour

### Invariants

| Invariant             | Requirement | Current behavior                                                                                                                              |
| --------------------- | ----------- | --------------------------------------------------------------------------------------------------------------------------------------------- |
| Lossless              | `REQ-1500`  | `tokens.iter.map(\|t\| t.len).sum::<u32> == source.len as u32` holds for both lexers                                                          |
| No panic              | `REQ-1501`  | Any valid UTF-8 string produces tokens and diagnostics; unrecognized characters emit `ERROR` tokens                                           |
| Always advance        | `REQ-1502`  | Both lexers check `debug_assert!(len > 0)` in debug builds. In release builds, `len == 0` triggers recovery before the lexer emits the token. |
| Context-free keywords | `REQ-1503`  | Java contextual keywords and Kotlin soft keywords lex as `IDENT`; the parser resolves them by text                                            |
| Original-byte lengths | `REQ-1504`  | Java token lengths count pre-decoded original source bytes                                                                                    |

If dispatch consumes nothing, the release build takes one character as a
`SyntaxKind::ERROR` token. Its length and diagnostic range cover all
original bytes of the character, including a complete Java Unicode
escape. The lexer keeps a diagnostic supplied by dispatch or uses
`JUnexpectedChar` (`J00001`) in Java and `KUnexpectedChar` (`K00001`) in
Kotlin. For tokens wholly inside a malformed Java Unicode escape, the
lexer reports the malformed escape. Kotlin applies recovery in code and
string templates and clears any pending interpolation prefix.

### Shared infrastructure (`lexer/cursor.rs`, `lexer/kotlin_helpers.rs`)

`vlie-parse-queries` intentionally shares only the output types
(`Token`, `LexOutput`) across Java and Kotlin while keeping per-language
cursors and literal, whitespace, and identifier scanners separate,
because Java's JLS §3.3 Unicode-escape decoding and Kotlin's stateful
string-template and literal grammar diverge enough that shared literal
helpers would require per-language flags and compromise clarity and
throughput. Each contested lexical boundary (`REQ-1511`, `REQ-1512`,
`REQ-1514`, `REQ-1515`, `REQ-1516`, `REQ-1517`) stays in its language's
own lexer rather than a shared table because each depends on
language-specific lexer state (`JavaCursor`'s decoded Unicode stream vs.
Kotlin's `dollar_count` and comment-nesting stack).

- `Cursor<'a>` wraps `std::str::Chars<'a>` with `first`, `second`,
  `third` (`'\0'` at EOF), `advance`, `eat_while(pred)`, `is_eof`,
  `pos_within_token`, and `remaining`. Used by the Kotlin lexer.
- `lexer/kotlin_helpers.rs` provides the Kotlin lexer's
  `lex_line_comment`, nesting `lex_block_comment` and `lex_operator`,
  and the public `is_kotlin_identifier_start` and
  `is_kotlin_identifier_part`, which the syntax constructors and the
  declaration renderer share to decide whether a name needs backticks.
- Neither lexer reads a stretch of text again for each repetition of an
  unfinished construct, so lexing time grows with the length of the
  text. A Java file scans to its end for the closing delimiter of a text
  block once: every later block that is unclosed too ends after its
  first line without a scan. The Kotlin lexer counts a run of `$` once,
  and a backtick looks past its line only when no backtick closes it on
  that line.

### Java lexer (`lexer/java/`, `lexer/java_cursor.rs`, `lexer/java_literal.rs`)

- **Unicode decoding (`REQ-1510`, `REQ-1511`, `REQ-9741`)**:
  `JavaCursor::new` (full-file) and `JavaCursor::new_incremental`
  (checkpoint restart) lazily decode `\uXXXX`, multi-`u` `\uuu...XXXX`,
  and surrogate pairs (`\uD800`–`\uDBFF` followed by `\uDC00`–`\uDFFF`)
  on demand via `JavaCursor::decode_one` with a 3-character lookahead
  buffer (`ensure_lookahead`) per JLS §3.3 while maintaining exact
  original-byte token boundaries on Java corpus round-trip checks
  (`REQ-1504`). `JavaCursor` retains `chars: Vec<char>`,
  `byte_offsets: Vec<u32>`, packed post-character escape states
  (`after_states: Vec<u8>`), malformed escape ranges, and lone high
  surrogate ranges so decoded JLS §3.3 characters (such as `\u0070ublic`
  -> `PUBLIC_KW`) measure token lengths in original source bytes (length
  11), preserving the lossless invariant (`REQ-1500`), and exposes
  `JavaLexerState { was_backslash, was_unicode_escape, in_escape_tail }`
  at token boundaries for incremental restart. Numeric consumers reuse
  translated token text, borrowing ordinary spellings without escapes.
  Two consecutive literal backslashes cancel escape eligibility
  (`JDK-8269150`), whereas a backslash produced by `\u005c` does not
  pair (`REQ-1511`). Every malformed `\u` escape is recorded wherever it
  appears (including inside comments) and finalized as `J00007` or
  `J00027` in `crates/syntax/vlie-lexing/src/lexer/java/mod.rs`; tokens
  wholly inside a malformed escape emit no duplicate fault. Lone
  surrogate escapes stay in the stream as written so literal lexers read
  them as one UTF-16 code unit.
- **Keywords**: `operator::java_keyword` maps the 50 reserved keywords
  on decoded text (`token_decoded_text`); `true`/`false` become
  `BOOL_LITERAL` and `null` becomes `NULL_LITERAL`. Contextual keywords
  (`var`, `record`, `sealed`, `permits`, `yield`, `when`, `module`,
  `open`, etc.) lex as `IDENT` (`REQ-1503`).
- **Identifiers and control characters**: `is_java_identifier_start`
  (ASCII fast path + Unicode Lu/Ll/Lt/Lm/Lo/Nl/Sc/Pc) and
  `is_java_identifier_part` (adds Nd/Mn/Mc and
  `is_java_identifier_ignorable`: `U+0000..=U+0008`, `U+000E..=U+001B`,
  `U+007F..=U+009F`, and category Cf). These live in the layer `-1` leaf
  crate `crates/base/vlie-core/src/lib.rs` alongside
  `is_java_identifier_chars` and are re-exported by `vlie-core` (as
  `is_java_identifier` and the character predicates) and consumed by
  `vlie-extension-abi` so every crate shares one JLS 3.8 implementation.
  The categories are those of Unicode 16, which JDK 25 reads, so a
  letter that Unicode 17 adds starts no identifier although JDK 26 and
  27 accept it. Between tokens, `is_illegal_char` rejects NUL,
  `U+0001..=U+0008`, `U+000B`, `U+000E..=U+001F`, and `U+007F` as
  `ERROR` (`J00002`); form feed (`U+000C`) is whitespace, and a trailing
  `Ctrl-Z` (`U+001A`) at EOF is ignored as `WHITESPACE` per JLS §3.5.
- **Whitespace, BOM, and comments**: `U+FEFF` becomes `BOM`; spaces,
  tabs, and `U+000C` become `WHITESPACE`; `\n`, `\r`, and `\r\n` become
  `NEWLINE`. `//` produces `LINE_COMMENT`; `/*` produces `BLOCK_COMMENT`
  and does not nest (`REQ-1514`,
  `tests/layers/lexer/java/lex_block_comment_not_nested.java`); `/**`
  (including `/**/`) produces `DOC_COMMENT`, matching javac's
  `JAVADOC_BLOCK`.
- **Numbers (`REQ-8004`, `REQ-9741`)**: Decimal, hex (`0x`/`0X`), binary
  (`0b`/`0B`), leading-zero octal (`0755`; no `0o` prefix, so `0o17`
  lexes as `0` plus `o17`), and floats (`1.0`, `.5`, `1e10`, hex floats
  requiring `p`/`P`), with suffixes `L`/`l`, `F`/`f`, `D`/`d` and JLS
  §3.10.1 underscore validation. `lexer/java/number.rs` scans a number
  as javac does: hexadecimal fraction digits include `f` and `d`
  (`0x1.5fp1`), a digit outside ASCII belongs to the literal in every
  part and radix, and each part of a floating-point literal rejects a
  leading and a trailing `_`. A literal reports one fault: its shape
  first (a missing digit or exponent, a digit of a higher radix), then a
  digit outside ASCII, then an underscore. Only ASCII digits are checked
  against the radix.
- **Strings, chars, and text blocks (`REQ-1512`, `REQ-8007`,
  `REQ-9741`)**: `"..."` ends at `"`, newline, or EOF so the next line
  lexes freshly (`REQ-8007`). `"""..."""` requires only horizontal
  whitespace before the opening newline (`J00019`, with `reported_at`
  set to the token end) and closes at the first `"""` (`REQ-1512`).
  Valid escapes are `b t n f r " ' \ s`, octal `\0`–`\377` (stopping at
  non-octal digits), and Unicode escapes; a `char` literal holds one
  UTF-16 code unit (lone surrogate accepted; supplementary code point
  rejected as `J00010`). When a character or escape is followed by
  another character instead of its closing quote, the unclosed literal
  ends there and the remaining characters are lexed anew. A literal
  whose character already has a lexer diagnostic consumes through its
  closing quote or line end. `java_literal::java_string_value` decodes
  string and text-block values (including incidental indentation
  stripping). The decoder shares the lexer's opening-line whitespace
  predicate. An invalid opening line or missing closing delimiter yields
  no content for whitespace diagnostics, and the value decoder preserves
  the undelimited text in those cases.
- **Operators and parser fault handoff**: Covers all Java compound and
  single-character operators (`::`, `...`, `->`, shifts, compound
  assignments, etc.); `..` lexes as one `ERROR` token with `J01102`
  (`JIllegalDot`). `lexer::java::lexer_faults` classifies lexer
  diagnostics into `LexerFault { offset, token_lost }` for the Java
  parser's `ErrorFrontier`.

### Kotlin lexer (`lexer/kotlin/`, `lexer/kotlin_helpers.rs`, `lexer/kotlin_literal.rs`)

- **Cursor, shebang, whitespace, and comments**: Uses plain `Cursor`
  with no Unicode pre-scan. A leading `#!` line becomes `SHEBANG`
  (`REQ-1515`); a later `#!` is two tokens, as pinned by
  `tests/layers/lexer/kotlin/lex_shebang.kt`. As in kotlinc, whitespace
  is space, tab, and `U+000C`, and the line terminators are LF, CR, and
  CRLF, each emitting `NEWLINE`. A vertical tab (`U+000B`) and NEL
  (`U+0085`) are illegal control characters, and LS (`U+2028`) and PS
  (`U+2029`) are unexpected characters. Block comments nest
  (`REQ-1513`); `/**` not followed by `/` emits `DOC_COMMENT`.
- **Keywords and identifiers**: `kotlin_keyword` matches Kotlin's hard
  keywords
  (`as break class continue do else false for fun if in interface is null object package return super this throw true try typealias typeof val var when while`);
  `as?` lexes as `KT_AS_SAFE_KW`. Soft keywords (~40) lex as `IDENT`
  (`REQ-1503`). An identifier starts with a letter (Unicode Lu, Ll, Lt,
  Lm, Lo) or `_` and goes on with letters, decimal digits (Nd), and `_`,
  so a combining mark, a letter number, or a connector other than `_` is
  an unexpected character. `$` is excluded from identifiers and emits
  `ERROR` outside templates (`REQ-1516`). Backtick identifiers produce
  `IDENT` (or `ERROR` with `K00031`/`K00033` if unterminated or
  containing a newline; empty ` ` `` emits `IDENT` with `K00032`).
- **String templates (`REQ-1517`, `REQ-8011`, `REQ-8012`, `REQ-8013`,
  `REQ-8015`)**: Stateful lexer with
  `Mode::{Normal, SingleLineString { dollar_count }, MultiLineString { dollar_count }}`,
  `brace_depth`, and `stack: Vec<(Mode, u32)>`. Strings open with
  `STRING_TEMPLATE_START` and close with `STRING_TEMPLATE_END`
  (single-line at `"` or newline with `K00004`; multi-line at the first
  `"""` not followed by `"`). `$name` and `` $`name` `` emit
  `STRING_REF`. `${` emits `TEMPLATE_ENTRY_START` and pushes state until
  a matching `}` emits `TEMPLATE_ENTRY_END` and pops. An
  `INTERPOLATION_PREFIX` of `N` `$` before `"` sets `dollar_count = N`
  (`REQ-1517`). Only the final `N` dollars of a run before a valid
  reference or expression open interpolation. Other dollar signs remain
  literal. Raw `"""` strings keep backslashes literal (`REQ-8015`).
  `kotlin_literal` decodes template parts and `$name` references.
- **Chars and escapes**: Both single-line strings and char literals
  route escapes through `lex_kotlin_escape` (`n r t \ ' " $ b \uXXXX`).
  A backslash at the end of a line is an invalid escape, and the line
  end stays outside the literal. Each Unicode escape consumes four hex
  digits and accepts any UTF-16 code unit. The string decoder combines
  surrogate pairs into one scalar and keeps an unpaired surrogate as its
  code unit. Extra hex digits count as string content in quoted strings
  and produce `K00026` in char literals.
- **Numbers (`REQ-7606`)**: Decimal, hex (`0x`), and binary (`0b`) with
  no octal form; leading zeros on multi-digit decimal integers emit
  `K00035` (`KLeadingZeroInDecimalLiteral`), while floating-point
  literals may start with zeros. Lowercase `l` emits `K00034`
  (`KWrongLongSuffix`) without changing the token kind. The suffix
  selects the kind: none `INT_LITERAL`, `L` `LONG_LITERAL`, `u`/`U`
  `UINT_LITERAL`, `uL`/`UL` `ULONG_LITERAL`. An underscore between
  digits is valid in every part of a number. A floating-point part that
  starts or ends with an underscore emits `K00017`, and an integer that
  does emits `K00014`. Only decimal literals take a float suffix. A
  binary prefix with no digits before an identifier reports `K00011` and
  leaves the identifier for its own token.
- **Operators**: `kotlin_helpers::lex_operator` adds `?.` (`SAFE_DOT`),
  `!!` (`BANG_BANG`), `?:` (`ELVIS`), `..` (`RANGE`), `..<`
  (`RANGE_UNTIL`), `...` (`ELLIPSIS`), `===` (`EQ_EQ_EQ`), `!==`
  (`BANG_EQ_EQ`), `=>` (`FAT_ARROW`), and `;;` (`DOUBLE_SEMICOLON`).
  `?::` lexes as `QUESTION` followed by `COLON_COLON`.

### `LineIndex` (`crates/syntax/vlie-syntax/src/line_index.rs`)

`LineIndex::new(source)` scans the text's bytes once, for the consumers
that report positions as lines: the LSP server, the command line, and
the script host. `\n` and bare `\r` record the next line start, while
`\r\n` records one line start after `\n` (`REQ-1631`, `REQ-8003`).
Internal positions stay UTF-8 byte offsets; `vlie-lsp` converts at its
boundary via `PositionCodec`.

| Method                                                     | Behavior                                                                     |
| ---------------------------------------------------------- | ---------------------------------------------------------------------------- |
| `line_col(offset) -> (u32, u32)`                           | Binary search to 0-indexed `(line, byte_col)`                                |
| `scalar_line_col(source, offset) -> Option<(u32, u32)>`    | Checked 0-indexed `(line, scalar_col)` (`None` if out of bounds or mid-char) |
| `scalar_offset(source, line, col) -> Option<u32>`          | Scalar `(line, col)` to byte offset (`None` if out of bounds)                |
| `line_count -> u32`                                        | Total line count (`>= 1`)                                                    |
| `line_start(line) -> u32`                                  | Starting byte offset of `line`                                               |
| `to_utf16_col(source, line, byte_col) -> u32`              | Byte column to UTF-16 code units                                             |
| `from_utf16_col_checked(source, line, col) -> Option<u32>` | Checked UTF-16 code units to byte column                                     |

### Lexer diagnostics

Both lexers emit typed `DiagnosticKind` variants in one pass
(`REQ-1505`) with a byte range and stable code (`REQ-1506`, `REQ-8020`)
rather than collapsing all lexical errors into one generic `ERROR`
token, so the parser (such as Java's `ErrorFrontier`) and editor
extensions can distinguish malformed numbers, unterminated literals,
invalid escapes, and illegal characters without string-matching
diagnostic text. Recovery preserves nominal literal kinds (`REQ-1507`),
wraps unrecognizable characters in one-character `ERROR` tokens
(`REQ-1508`), advances one character past invalid escapes, and
terminates unclosed single-line strings at line end (`REQ-8021`).

`vlie-diagnostics` defines a `DiagnosticKind` for each lexical fault.
Each lexer chooses recovery by fault category. Java classifies the
faults in `lexer::java::lexer_faults`.

#### Java lexer diagnostics

| Code     | Variant                      | Condition                                                               |
| -------- | ---------------------------- | ----------------------------------------------------------------------- |
| `J00001` | `JUnexpectedChar`            | Character that cannot begin any token                                   |
| `J00002` | `JIllegalChar`               | NUL or illegal control character between tokens (not `U+000C`)          |
| `J00003` | `JIllegalNonAsciiDigit`      | Non-ASCII digit anywhere in a numeric literal                           |
| `J00004` | `JUnterminatedString`        | String or char literal unclosed before line end or EOF                  |
| `J00005` | `JUnterminatedBlockComment`  | `/*` or `/**` unclosed before EOF                                       |
| `J00006` | `JInvalidEscape`             | Unrecognized escape sequence                                            |
| `J00007` | `JInvalidUnicodeEscape`      | `\u` with zero hex digits (reported anywhere, comments included)        |
| `J00008` | `JEmptyCharLiteral`          | `''`                                                                    |
| `J00009` | `JIllegalLineEndInCharLit`   | Line terminator immediately after opening `'`                           |
| `J00010` | `JMultipleSurrogates`        | Supplementary code point (> U+FFFF) in a char literal                   |
| `J00011` | `JInvalidNumericLiteral`     | `0x`/`0b` with no base digits                                           |
| `J00012` | `JExpectedHexDigit`          | Non-hex character directly after `0x`                                   |
| `J00013` | `JExpectedDigit`             | Missing exponent digits after `e`/`E`/`p`/`P`                           |
| `J00014` | `JNumericUnderscoreSequence` | Leading, trailing, or misplaced underscore in a number                  |
| `J00015` | `JIllegalBinaryDigit`        | Digit `2`–`9` in a binary literal                                       |
| `J00016` | `JIllegalOctalDigit`         | Digit `8` or `9` in a leading-zero octal integer                        |
| `J00017` | `JMalformedFpLit`            | Malformed floating-point literal (e.g., extra `.`)                      |
| `J00018` | `JUnterminatedTextBlock`     | `"""` text block unclosed before EOF                                    |
| `J00019` | `JIllegalTextBlockOpen`      | Non-whitespace content on the opening `"""` line                        |
| `J00021` | `JHexFloatWithoutExponent`   | Hexadecimal floating-point literal missing `p`/`P` exponent             |
| `J00022` | `JIllegalLineContinuation`   | `\<newline>` inside a regular string literal                            |
| `J00024` | `JUnsupportedHexEscape`      | `\x` escape                                                             |
| `J00027` | `JLexerInvalidHexDigits`     | `\u` followed by 1–3 hex digits                                         |
| `J00033` | `IllegalCharForEncoding`     | Unmappable byte sequence from VFS decode (`queries::lexer_diagnostics`) |
| `J01102` | `JIllegalDot`                | Two consecutive dots `..` (`stage = Lexer`)                             |

`J00020` is an unassigned numbering gap: the first unescaped `"""`
closes a text block, so no distinct diagnostic exists for it.

#### Kotlin lexer diagnostics

| Code     | Variant                           | Condition                                                              |
| -------- | --------------------------------- | ---------------------------------------------------------------------- |
| `K00001` | `KUnexpectedChar`                 | Character that cannot begin any token, `U+2028` and `U+2029` included  |
| `K00002` | `KIllegalChar`                    | NUL or control character outside a literal, except tab, LF, CR, and FF |
| `K00003` | `KIllegalNonAsciiDigit`           | Decimal digit (Nd) outside ASCII starting its own `ERROR` token        |
| `K00004` | `KUnterminatedString`             | Single-line string or char literal unclosed before line end or EOF     |
| `K00005` | `KUnterminatedBlockComment`       | `/*` or `/**` unclosed before EOF                                      |
| `K00006` | `KInvalidEscape`                  | Unrecognized escape sequence, or `\` at the end of a line              |
| `K00007` | `KInvalidUnicodeEscape`           | `\u` with zero hex digits                                              |
| `K00008` | `KEmptyCharLiteral`               | `''`                                                                   |
| `K00009` | `KIllegalLineEndInCharLit`        | Line break inside a char literal followed by closing `'`               |
| `K00010` | `KMultipleSurrogates`             | Supplementary code point in a char literal                             |
| `K00011` | `KInvalidNumericLiteral`          | Empty `0b` with any follower or empty `0x` before a delimiter or EOF   |
| `K00012` | `KExpectedHexDigit`               | `0x` with no hex digits followed by an alphanumeric character          |
| `K00013` | `KExpectedDigit`                  | Missing digits after `e`/`E`                                           |
| `K00014` | `KNumericUnderscoreSequence`      | Integer digits that start or end with an underscore                    |
| `K00015` | `KIllegalBinaryDigit`             | Digit `2`–`9` in a binary literal                                      |
| `K00017` | `KMalformedFpLit`                 | Floating-point part that starts or ends with an underscore             |
| `K00024` | `KUnsupportedHexEscape`           | `\x` escape                                                            |
| `K00026` | `KLexerInvalidUnicodeOverflow`    | Extra hex digits after a character literal's Unicode escape            |
| `K00027` | `KLexerInvalidHexDigits`          | `\u` followed by 1–3 hex digits                                        |
| `K00028` | `KUnterminatedInterpolation`      | `${` not closed before EOF                                             |
| `K00030` | `KUnterminatedMultilineString`    | `"""` not closed before EOF                                            |
| `K00031` | `KUnterminatedBacktickIdentifier` | Backtick identifier not closed before EOF                              |
| `K00032` | `KEmptyBacktickIdentifier`        | Empty backticks ` ` ``                                                 |
| `K00033` | `KNewlineInBacktickIdentifier`    | Newline inside a backtick identifier                                   |
| `K00034` | `KWrongLongSuffix`                | Lowercase `l` long suffix (e.g., `1l`, `1ul`)                          |
| `K00035` | `KLeadingZeroInDecimalLiteral`    | Integer with a leading zero and more digits (e.g., `0123`)             |

Notes on Java vs. Kotlin lexical differences:

- `J00003` vs. `K00003`: Java consumes non-ASCII digits inside the
  literal and flags the literal; Kotlin stops before non-ASCII digits
  and flags them as one-character `ERROR` tokens.
- A Kotlin binary prefix with no digits or underscores emits `K00011`
  regardless of what follows. In `0bz` and `0Bfoo`, the prefix forms an
  `INT_LITERAL` and the full identifier starts the next token. An empty
  hex prefix emits `K00011` at EOF or before a character other than a
  letter, digit, or `_`. In `0xg`, the prefix emits `K00012` and `g`
  forms an `IDENT`. Both `0x_` and `0b_` emit `K00014`.

### Testing

- The `layers` harness runs lexer snapshots under
  `tests/layers/lexer/<lang>/`. The `diagnostics` harness runs lexical
  fixtures under `tests/diagnostics/<lang>/00-lexical/`. Lexer layer
  snapshots pin token kinds, original byte lengths and lexical
  diagnostic codes, kinds and byte ranges. Each fixture also asserts
  losslessness and token progress. The Java comment and Kotlin shebang
  fixtures pin their language-specific boundaries.
- The `files_lexed` and `tokens_lexed` work counters (`SPC-0830`) are
  pinned on the counting fixture by
  `tests/crates/vlie-testsuite/tests/counts.rs`, so a change that lexes
  more fails CI (`REQ-8934`). Lexing time is measured locally with
  `cargo xtask bench`.
- `tests/crates/vlie-gold/src/lex_parse.rs::format_lexer_section` writes
  the lexer golds in the aligned `KIND LEN "text"` format and asserts
  that each token advances and the tokens hold every byte of the source
  (`REQ-8931`).
- Property tests in
  `tests/crates/vlie-parser-tests/tests/it/{java_lexer_error_recovery_diagnostics,kotlin_lexer_errors}.rs`
  generate arbitrary UTF-8 scalar values mixed with ASCII delimiters and
  check that lexing never panics, every token is nonempty, and token
  lengths sum to the input length. `parser_properties.rs` generates the
  same mixed UTF-8 inputs alongside token mixtures to verify full and
  diet parse losslessness (`REQ-8930`). `lexer_properties.rs` checks
  that every token and every diagnostic range starts and ends at a
  character boundary, and lexes hundreds of thousands of repetitions of
  each unfinished construct.
- Unit tests in both lexer modules inject stalled token dispatches to
  check recovery, byte ranges, and the next token, including Java
  Unicode escapes and Kotlin string templates.
- Lossless libFuzzer targets in
  `fuzz/fuzz_targets/{java_parser,kotlin_parser}.rs` exercise both Java
  and Kotlin lexers and parsers. Each runs for an hour at night in CI
  (`REQ-8935`, `SPC-0790`) and can be run locally (`REQ-9442`). Corpus
  verification holds zero panics and the lossless token-length invariant
  across >50,000 corpus files.

## Failure paths

Malformed or incomplete source tokens produce error nodes and recovery
diagnostics without panicking; deeply nested syntax respects parser
recursion limits and emits structured diagnostics rather than exhausting
the stack. Salsa cancellation unwinds cleanly out of parse queries
without corrupting cached syntax trees.
