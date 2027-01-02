---
artifact: requirements
topic: lexer
revised: 2026-12-29
---

# Lexer requirements

## REQ-1500

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/java_lexer_error_recovery_diagnostics.rs,
  tests/crates/vlie-parser-tests/tests/it/kotlin_lexer_errors.rs,
  tests/layers/lexer/java/lex_unexpected_characters.java,
  tests/layers/lexer/kotlin/lex_unexpected_characters.kt,
  tests/crates/vlie-parser-tests/tests/it/lexer_properties.rs]

The sum of the byte lengths of the tokens the lexer returns MUST equal
the byte length of the source text, so every source byte belongs to
exactly one token.

## REQ-1501

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/java_lexer_error_recovery_diagnostics.rs,
  tests/crates/vlie-parser-tests/tests/it/kotlin_lexer_errors.rs,
  tests/layers/lexer/java/lex_literal_escapes.java,
  tests/layers/lexer/kotlin/lex_interpolation_expr_eof.kt,
  tests/crates/vlie-parser-tests/tests/it/lexer_properties.rs]

For any valid UTF-8 input, the lexer MUST return tokens and diagnostics
without panicking, representing invalid source as `ERROR` tokens.

## REQ-1502

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/syntax/vlie-lexing/src/lexer/java/mod.rs,
  tests/crates/vlie-parser-tests/tests/it/lexing_api/java_lexer.rs,
  crates/syntax/vlie-lexing/src/lexer/kotlin/mod.rs,
  tests/crates/vlie-parser-tests/tests/it/java_lexer_error_recovery_diagnostics.rs,
  tests/crates/vlie-parser-tests/tests/it/kotlin_lexer_errors.rs]

Each Java and Kotlin lexer driver MUST consume at least one byte before
emitting a token. If dispatch stalls, debug builds MUST assert and
release builds MUST consume one character as an error token and report a
diagnostic.

## REQ-1503

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/lexing_api/java_tokens.rs,
  tests/crates/vlie-parser-tests/tests/it/lexing_api/kotlin_tokens.rs,
  tests/layers/lexer/java/lex_contextual_keywords.java,
  tests/layers/lexer/kotlin/lex_soft_keywords.kt]

The lexer MUST classify Java contextual keywords (`var`, `record`,
`sealed`, `permits`, `yield`, `when`) and Kotlin soft keywords as
`IDENT`, leaving their keyword role to the parser.

## REQ-1504

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/lexing_api/core_and_edits.rs,
  tests/crates/vlie-parser-tests/tests/it/lexing_api/java_cursor.rs,
  tests/layers/lexer/java/lex_unicode_escapes.java]

Each Java token length MUST count the original source bytes, including
the bytes of any `\uXXXX` escape, and never the count of decoded
characters.

## REQ-1505

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/layers/lexer/java/lex_literal_escapes.java,
  tests/layers/lexer/kotlin/lex_numeric_shapes.kt]

The lexer MUST emit all of its diagnostics during tokenization, in one
pass over the source.

## REQ-1506

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/lexer/java/lex_literal_escapes.java,
  tests/layers/lexer/java/lex_numeric_boundaries.java,
  tests/layers/lexer/kotlin/lex_numeric_shapes.kt]

Each lexer diagnostic MUST carry a `DiagnosticKind`, a byte range in the
source, and a stable alphanumeric code.

## REQ-1507

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/lexer/java/lex_string_eof.java,
  tests/layers/lexer/java/lex_string_newline.java,
  tests/layers/lexer/kotlin/lex_multiline_eof.kt,
  tests/layers/lexer/kotlin/lex_string_eof.kt]

When a string literal is unterminated, the lexer MUST keep the token's
nominal kind (`STRING_LITERAL` or the matching template token) and
report the error only in the diagnostics list.

## REQ-1508

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/lexer/java/lex_unexpected_characters.java,
  tests/layers/lexer/kotlin/lex_unexpected_characters.kt]

When a character cannot begin any token, the lexer MUST emit it as an
`ERROR` token.

## REQ-1510

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/lexing_api/core_and_edits.rs,
  tests/crates/vlie-parser-tests/tests/it/lexing_api/java_cursor.rs,
  tests/layers/lexer/java/lex_unicode_escapes.java]

The Java lexer MUST decode `\uXXXX` escapes, including forms with
several `u` characters and surrogate pairs, before tokenization, as JLS
section 3.3 specifies.

## REQ-1511

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/lexing_api/core_and_edits.rs,
  tests/layers/lexer/java/lex_backslash_pairing_prevents_escape.java,
  tests/layers/lexer/java/lex_unicode_escapes.java]

When two literal backslashes are consecutive, the Java lexer MUST treat
neither as starting a `\u` escape, matching the JDK behavior recorded in
JDK-8269150.

## REQ-1512

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/lexing_api/core_and_edits.rs,
  tests/crates/vlie-parser-tests/tests/it/lexing_api/java_tokens.rs,
  tests/layers/lexer/java/lex_text_block_close.java]

The Java lexer MUST close a text block at the first `"""` after the
opening delimiter, as JLS section 3.10.6 specifies.

## REQ-1513

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/lexing_api/kotlin_tokens.rs,
  tests/layers/lexer/kotlin/lex_comments.kt]

The Kotlin lexer MUST lex a nested block comment such as
`/* outer /* inner */ */` as one `BLOCK_COMMENT` token.

## REQ-1514

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/lexer/java/lex_block_comment_not_nested.java]

The Java lexer MUST NOT nest block comments, so the first `*/` closes a
`/*` comment.

## REQ-1515

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/lexing_api/kotlin_tokens.rs,
  tests/layers/lexer/kotlin/lex_shebang.kt]

When a Kotlin file starts with `#!`, the Kotlin lexer MUST emit the rest
of the first line as one `SHEBANG` token.

## REQ-1516

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/lexing_api/kotlin_tokens.rs,
  tests/layers/lexer/kotlin/lex_unexpected_characters.kt]

When a `$` appears in Kotlin code outside a string template, the Kotlin
lexer MUST emit it as an `ERROR` token rather than as part of an
identifier.

## REQ-1517

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/lexing_api/kotlin_tokens.rs,
  tests/layers/lexer/kotlin/expr_multi_dollar_interp.kt,
  tests/layers/lexer/kotlin/lex_interpolation_dollars.kt]

When a Kotlin string carries an interpolation prefix of N `$`
characters, the Kotlin lexer MUST start an interpolation only at N
consecutive `$` characters and lex fewer as literal text.

## REQ-1525

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-syntax-kind-tests/tests/taxonomy.rs,
  tests/layers/lexer/java/lex_contextual_keywords.java,
  tests/layers/lexer/kotlin/lex_soft_keywords.kt]

Java and Kotlin keywords MUST use separate `SyntaxKind` variants in
language-specific ranges (`0x0400-0x04FF` for Java, `0x0500-0x05FF` for
Kotlin), so a keyword of one language never matches in the other.

## REQ-1650

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/lexing_api/token_cache_details.rs,
  tests/crates/vlie-parser-tests/tests/it/syntax_contracts/lex_checkpoints.rs,
  tests/crates/vlie-parser-tests/tests/it/token_cache.rs]

When the incremental re-lex path of `TokenCache` fails, `TokenCache`
MUST fall back to a full re-lex, so an edit never leaves a wrong token
stream.

## REQ-1651

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/lexing_api/token_cache_details.rs,
  tests/crates/vlie-parser-tests/tests/it/syntax_contracts/lex_checkpoints.rs,
  tests/crates/vlie-parser-tests/tests/it/token_cache.rs]

When an edit touches a string, text-block, or template token,
`TokenCache::edit` MUST return `FallbackFullLex`.

## REQ-1652

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/lexing_api/token_cache_details.rs,
  tests/crates/vlie-parser-tests/tests/it/syntax_contracts/lex_checkpoints.rs,
  tests/crates/vlie-parser-tests/tests/it/token_cache.rs]

When an edit touches more than half of the cached tokens,
`TokenCache::edit` MUST return `FallbackFullLex`.

## REQ-1653

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/lexing_api/token_cache_details.rs,
  tests/crates/vlie-parser-tests/tests/it/syntax_contracts/lex_checkpoints.rs,
  tests/crates/vlie-parser-tests/tests/it/token_cache.rs]

`TokenCache::edit` MUST return `Trivial` only when a re-lex of the
edited span of the new source leaves the non-trivia tokens unchanged,
and the cache MUST then hold the new source, token lengths, and offsets;
an insertion of non-trivia text MUST NOT be classified `Trivial`.

## REQ-7606

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/lexing_api/kotlin_tokens.rs,
  tests/layers/lexer/kotlin/lex_numeric_shapes.kt]

The Kotlin lexer MUST NOT interpret a decimal literal with a leading
zero as octal.

## REQ-8001

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [tests/crates/vlie-bench-tests/tests/bench_api.rs]

The lexer SHOULD reach a throughput of at least 200 MB/s and lex a 100
KB file in under 0.5 ms.

## REQ-8002

- class: functional
- status: approved
- revised: 2027-01-02
- verification: static
- tests: [tests/crates/vlie-syntax-kind-tests/tests/reserved_ranges.rs,
  tests/crates/vlie-syntax-kind-tests/tests/taxonomy.rs]

The token kinds of different languages in `SyntaxKind` MUST NOT collide,
which the hex-aligned range per language guarantees.

## REQ-8003

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-parser-tests/tests/it/line_positions.rs]

The lexer output MUST convert a byte offset to a line and column and to
a UTF-16 position for LSP consumers.

## REQ-8004

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/lexer/java/lex_numeric_boundaries.java,
  tests/layers/lexer/java/lex_operators.java,
  tests/layers/lexer/java/lex_operators_assignment.java,
  tests/layers/lexer/java/lex_operators_comparison.java,
  tests/layers/lexer/java/lex_operators_increment.java,
  tests/layers/lexer/java/lex_operators_logical.java,
  tests/layers/lexer/java/lex_operators_shift.java,
  tests/layers/lexer/java/lex_text_block_close.java]

The Java lexer MUST lex every Java 21 token type, including text blocks,
hex floating-point literals, and all compound operators.

## REQ-8007

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/lexer/java/lex_string_cr.java,
  tests/layers/lexer/java/lex_string_newline.java]

When a string literal is unterminated, the Java lexer MUST end the
string token at the end of the line.

## REQ-8011

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/layers/lexer/kotlin/expr_string_template_complex_interpolation.kt,
  tests/layers/lexer/kotlin/expr_string_template_nested.kt,
  tests/layers/lexer/kotlin/expr_string_template_simple_interpolation.kt,
  tests/layers/lexer/kotlin/lex_interpolation_dollars.kt]

The Kotlin lexer MUST tokenize `$ident` and `${...}` string
interpolation, including strings nested inside an interpolation
expression.

## REQ-8012

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/layers/lexer/kotlin/expr_string_template_as_statement.kt,
  tests/layers/lexer/kotlin/lex_interpolation_dollars.kt,
  tests/layers/lexer/kotlin/lex_multiline_eof.kt]

The Kotlin lexer MUST tokenize multi-line `"""..."""` string templates.

## REQ-8013

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/lexer/kotlin/lex_interpolation_dollars.kt,
  tests/layers/lexer/kotlin/lex_shebang.kt]

The Kotlin lexer MUST lex backtick identifiers, including those inside
string interpolations, and shebang lines.

## REQ-8015

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/lexing_api/kotlin_literal.rs,
  tests/diagnostics/kotlin/00-lexical/InvalidEscape_raw_backslash.kt]

The Kotlin lexer MUST treat a backslash inside a raw string as a literal
character, not as an escape.

## REQ-8016

- class: functional
- status: approved
- revised: 2026-12-23
- verification: evaluation
- tests: [tests/crates/vlie-parser-tests/tests/it/parser_properties.rs,
  tests/crates/vlie-corpus-tests/tests/source_contracts_api.rs,
  tests/crates/vlie-corpus-tests/tests/it/source_check_public.rs]

The Kotlin lexer and parser MUST keep every token of every file of the
Kotlin compiler corpus in the syntax tree, so the tree's text equals the
source and `corpus check` reports no round-trip failure.

## REQ-8017

- class: non-functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/syntax_contracts/lex_checkpoints.rs,
  tests/crates/vlie-parser-tests/tests/it/token_cache.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/token_cache.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/trivia_edit.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

When an edit to an open file changes only trivia (whitespace or
comments), the lexer MUST NOT re-lex the whole file.

## REQ-8018

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/syntax_contracts/lex_checkpoints.rs,
  tests/crates/vlie-parser-tests/tests/it/token_cache.rs]

When an edit shifts token boundaries outside the edited range and
incremental re-lexing cannot resynchronize on matching mapped bytes,
token boundaries, and lexer state within its resync budget, the token
cache MUST fall back to a full re-lex.

## REQ-8019

- class: non-functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session/changes.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/document_tests.rs,
  tests/crates/vlie-parser-tests/tests/it/syntax_contracts/lex_checkpoints.rs,
  tests/crates/vlie-parser-tests/tests/it/token_cache.rs]

When several edits arrive for one file together, the lexer MUST coalesce
them before re-lexing.

## REQ-8020

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/lexer/java/lex_comment_eof.java,
  tests/layers/lexer/java/lex_literal_escapes.java,
  tests/layers/lexer/java/lex_numeric_boundaries.java,
  tests/layers/lexer/java/lex_text_block_eof.java,
  tests/layers/lexer/java/lex_unexpected_characters.java,
  tests/layers/lexer/kotlin/lex_comment_eof.kt,
  tests/layers/lexer/kotlin/lex_numeric_shapes.kt,
  tests/layers/lexer/kotlin/lex_string_eof.kt,
  tests/layers/lexer/kotlin/lex_unexpected_characters.kt]

The lexer MUST report a distinct diagnostic category for each of invalid
characters, malformed numeric literals, invalid escapes, and
unterminated strings, comments, and text blocks.

## REQ-8021

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/lexer/java/lex_string_newline.java,
  tests/layers/lexer/java/lex_unexpected_characters.java,
  tests/layers/lexer/kotlin/lex_string_line_recovery.kt,
  tests/layers/lexer/kotlin/lex_unexpected_characters.kt]

The lexer MUST apply a recovery strategy chosen by the lexical error
category, such as skipping one byte or consuming to the end of the line.
