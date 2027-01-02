---
id: SPC-0400
artifact: spec
status: live
revised: 2027-01-02
states: [REQ-1525, REQ-9000, REQ-6215]
---

# The parsing pipeline from source text to validated CST

## Status

| Attribute      | Value                                                                                                                                                                                                                                                                                                                                                                                                   |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation | **Implemented (Java and Kotlin)** — Java and Kotlin lexers, event parsers, lossless Rowan CST, generated typed AST wrappers, Salsa parse queries, and CST validators are live                                                                                                                                                                                                                           |
| Owning crates  | `vlie-syntax-kind` (`syntax_kind/`), `vlie-lexing` (`lexer/`, `token_cache/`), `vlie-syntax` (`parser/`, `analysis/`, `line_index.rs`, `positioning.rs`), `vlie-parser-java`, `vlie-parser-kotlin`, `vlie-syntax-check-java`, `vlie-syntax-check-kotlin`, `vlie-ast-java`, `vlie-ast-kotlin`, `vlie-parse-queries` (`src/parser.rs`, `src/queries.rs`), `vlie-diagnostics`, `vlie-runtime` (`depth.rs`) |

## Scope

This is the parent specification for the syntax layer of
`vlie-parse-queries`: how Java and Kotlin source text becomes tokens,
parser events, a lossless Rowan CST, generated typed AST wrappers, and
phase-0 syntax diagnostics. It owns the `SyntaxKind` range layout shared
across the syntax layer (`REQ-1525`, `REQ-9000`) and indexes the nine
child specifications that detail each subsystem. Whole-pipeline entry
points, parse modes, and cross-stage invariants (`REQ-1185`–`REQ-1191`)
live in `SPC-0190`; name resolution, type inference, flow analysis, and
`ItemTree` construction are out of scope and consume this layer's
outputs.

### Child specifications

| Spec       | Subsystem                                           | Owning modules                                                                                                                                                            |
| ---------- | --------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `SPC-0410` | Lexer, `LineIndex`, and lexer diagnostics           | `crates/syntax/vlie-lexing/src/lexer/`, `crates/syntax/vlie-syntax/src/line_index.rs`                                                                                     |
| `SPC-0420` | Token cache (incremental re-lexing)                 | `crates/syntax/vlie-lexing/src/token_cache/`                                                                                                                              |
| `SPC-0430` | Event-based parser, grammar, diet mode, reparse     | `crates/syntax/vlie-syntax/src/parser/`, `crates/syntax/vlie-parser-java/src/`, `crates/syntax/vlie-parser-kotlin/src/`, `crates/syntax/vlie-parse-queries/src/parser.rs` |
| `SPC-0440` | Parser error recovery and budgets                   | `crates/syntax/vlie-syntax/src/parser/core/`, `crates/syntax/vlie-parser-java/src/recovery.rs`                                                                            |
| `SPC-0450` | `TreeSink` and lossless Rowan CST                   | `crates/syntax/vlie-syntax/src/parser/tree_sink.rs`, `crates/syntax/vlie-syntax-kind/src/syntax_kind/`                                                                    |
| `SPC-0460` | Typed AST wrappers and Java/Kotlin CST construction | `crates/syntax/vlie-ast-java/src/`, `crates/syntax/vlie-ast-kotlin/src/`                                                                                                  |
| `SPC-0470` | Salsa parse and syntax-diagnostic queries           | `crates/syntax/vlie-parse-queries/src/queries.rs`                                                                                                                         |
| `SPC-0480` | CST validator (syntax analysis)                     | `crates/syntax/vlie-syntax/src/analysis/`, `crates/syntax/vlie-syntax-check-java/src/`, `crates/syntax/vlie-syntax-check-kotlin/src/`                                     |
| `SPC-0490` | Language-version gates in the CST validator         | `crates/syntax/vlie-syntax-check-java/src/version_gates.rs`, `crates/syntax/vlie-syntax-check-kotlin/src/version_gates.rs`                                                |

## Boundary

Input is a `SourceFile`'s UTF-8 text (`Arc<str>`) and `Language`.
Through the Salsa queries in
`crates/syntax/vlie-parse-queries/src/queries.rs` (`SPC-0470`), the
syntax layer produces `ParseResult` (`Arc<GreenNode>` plus
`Arc<[Diagnostic]>`) in `Diet` or `Full` mode along with
`lexer_diagnostics`, `parser_diagnostics`, `syntax_check_diagnostics`,
and `syntax_diagnostics`. A Java file's path picks the grammar entry
point: the file named `module-info.java` is parsed by the
module-declaration grammar and every other Java file as an ordinary
compilation unit (`SPC-0190`, `SPC-0470`). Unsupported languages
(`Unknown`, `Scala`, `Groovy`, `Clojure`) return `ParseResult::empty`
and empty diagnostic slices.

Downstream readers are `vlie-item-tree` (`ItemTree`, reading `diet_cst`
only), `vlie-hir-queries` (`full_cst`), `vlie-analysis` (`module_graph`
via `diet_cst`, `syntax_diagnostics`, `full_cst`),
`vlie-ide-invalidation` (declaration hashes via `diet_cst`, IDE features
over CST and semantic queries), and `vlie-lsp`. Every offset inside the
syntax layer is a UTF-8 byte offset; `vlie-lsp/src/position.rs`
(`PositionCodec`) converts byte offsets at the protocol boundary into
the client's negotiated encoding (`UTF-8`, `UTF-32`, or `UTF-16`,
defaulting to `UTF-16`).

## Behaviour

### Stage flow and shared invariants

Stage boundaries, synchronous entry points, parse modes (`Full` and
`Diet`), incremental body reparse, and the seven pipeline-wide
invariants (lossless text, no panics, finite time, determinism, typed
diagnostics, phase separation, and no synthetic tokens) are specified in
`SPC-0190`. Each child specification (`SPC-0410`–`SPC-0490`) defines how
its component upholds them.

### `SyntaxKind` layout

`SyntaxKind` (`crates/syntax/vlie-syntax-kind/src/syntax_kind/mod.rs`)
is a single shared `#[repr(u16)]` enum in `vlie-syntax-kind` (2 bytes,
473 variants) used across tokens and composite CST nodes rather than
per-crate discriminants, avoiding explicit cross-crate conversion layers
between lexer, parser, and AST consumers. The `syntax_kinds!` macro
generates `SyntaxKind::from_raw(u16) -> Option<SyntaxKind>` from the
same variant table so gaps between hex-aligned blocks return `None`.

| Range           | Purpose                                             | Current variants / status                                                                                         |
| --------------- | --------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------- |
| `0x0000–0x00FF` | Trivia, special/meta tokens, diet stubs, synthetics | `WHITESPACE`..`ERROR`, `BLOCK_STUB`, `EXPRESSION_BODY_STUB`, plus unused `INDENT`/`OUTDENT`/`SIGNIFICANT_NEWLINE` |
| `0x0100–0x01FF` | Literals (`is_literal`)                             | Shared Java/Kotlin literals and string-template tokens, plus unused Groovy/Clojure literal kinds                  |
| `0x0200–0x02FF` | Identifiers, delimiters, and structural punctuation | `IDENT`..`DOUBLE_SEMICOLON`, plus unused Clojure reader-macro tokens (`0x0280–0x028C`)                            |
| `0x0300–0x03FF` | Shared operators                                    | Java/Kotlin operators, plus unused Scala/Groovy operators                                                         |
| `0x0400–0x04FF` | Java keywords                                       | `ABSTRACT_KW` (`0x0400`)..`WHILE_KW` (`0x0431`)                                                                   |
| `0x0500–0x05FF` | Kotlin hard keywords                                | `KT_AS_KW` (`0x0500`)..`KT_AS_SAFE_KW` (`0x051C`)                                                                 |
| `0x0600–0x06FF` | Scala keywords                                      | `SC_ABSTRACT_KW`..`SC_YIELD_KW` (declared; no Scala frontend)                                                     |
| `0x0700–0x07FF` | Groovy keywords                                     | `GR_AS_KW`..`GR_WHILE_KW` (declared; no Groovy frontend)                                                          |
| `0x0800–0x08FF` | Clojure special tokens                              | Reserved empty block (included in `is_keyword` range `0x0400..=0x08FF`)                                           |
| `0x1000–0x1FFF` | Java composite nodes                                | `SOURCE_FILE` (`0x1000`)..`MODULE_BODY` (`0x1099`)                                                                |
| `0x2000–0x2FFF` | Kotlin composite nodes                              | `KT_SOURCE_FILE` (`0x2000`)..`KT_BACKING_FIELD` (`0x20B0`); `is_kotlin_node` checks `0x2000..=0x2FFF`             |
| `0x3000–0x5FFF` | Scala, Groovy, and Clojure composite nodes          | Reserved comments only; no variants defined                                                                       |

Literals, punctuation, and operators share ranges below `0x0400` across
languages, while Java and Kotlin keywords occupy separate ranges
(`0x0400–0x04FF` and `0x0500–0x05FF`) so a keyword from one language
never matches in the other (`REQ-1525`). As a consequence, keywords
spelled the same in both languages (such as `class` and `if`)
intentionally have distinct `SyntaxKind` variants (`CLASS_KW` vs.
`KT_CLASS_KW`), so shared code must match both variants (or use
`is_keyword`) (`SPC-0430`).

Each language's keywords and composite nodes sit in a disjoint
hex-aligned range that no other language uses (`REQ-9000`), preventing
discriminant collisions and making Kotlin node membership
(`is_kotlin_node`) a single O(1) range comparison. Because all languages
share one enum, every Kotlin keyword and composite node carries a `KT_`
prefix so unprefixed Kotlin spec names never collide with Java composite
kinds defined at `0x1000`, making language membership unambiguous at
every call site. This introduces intentional naming asymmetry—Java kinds
carry no prefix while Kotlin kinds carry `KT_` (reflected in CST and
ungrammar names such as `KT_NAME` and `KT_NAME_REF`, and `Kt*` typed AST
structs in `SPC-0460`). Adding a `SyntaxKind` variant for any language
recompiles every crate matching on `SyntaxKind`, and each language is
bounded by its reserved hex block. Reconsider the single-enum layout and
`KT_` prefix only if a language exhausts its reserved hex range or if
Rowan and the typed AST adopt separate per-language kind enums or
namespaces so Java and Kotlin names cannot collide.

Classification helpers in
`crates/syntax/vlie-syntax-kind/src/syntax_kind/kind_impl.rs`:

- `is_trivia`: matches `WHITESPACE`, `NEWLINE`, `LINE_COMMENT`,
  `BLOCK_COMMENT`, and `DOC_COMMENT` (not `BOM` or `SHEBANG`).
- `is_literal`: `0x0100..=0x01FF`.
- `is_keyword`: `0x0400..=0x08FF`.
- `is_kotlin_node`: `0x2000..=0x2FFF`, the full reserved Kotlin
  composite block.
- `owns_type_param_list`: matches Java and Kotlin declaration kinds that
  can carry a type-parameter list.

### Diagnostic phases

| Phase      | Codes                                                                                                                    | Emitted by                                                        |
| ---------- | ------------------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------- |
| Lex        | `J00NNN`, `K00NNN` (including Java undecodable-bytes `J00033` in `queries::lexer_diagnostics`)                           | Lexers (`SPC-0410`) and `queries::lexer_diagnostics` (`SPC-0470`) |
| Parse      | Mostly `J01NNN`, `K01NNN`, plus structural/limit codes (`J02016`, `K02024`, `K12012`, `JInternalLimit`/`KInternalLimit`) | Parsers (`SPC-0430`, `SPC-0440`)                                  |
| Validation | Theme-scoped structural codes (e.g., themes `02`, `14`, `15`, `19`) and `J27NNN`/`K27NNN` version gates                  | CST validator (`SPC-0480`, `SPC-0490`)                            |

## Failure paths

Pipeline-wide failure paths (unexpected-token wrapping, Java fault
frontier, Kotlin deduplication, fuel/depth exhaustion, and the 100-error
cap) are stated in `SPC-0190`; stage-specific failure handling lives in
the corresponding child specification (`SPC-0410`–`SPC-0490`).
