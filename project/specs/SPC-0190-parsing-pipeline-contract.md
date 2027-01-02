---
id: SPC-0190
artifact: spec
status: live
revised: 2027-01-02
states:
  [REQ-1185, REQ-1186, REQ-1187, REQ-1188, REQ-1189, REQ-1190, REQ-1191]
---

# Parsing pipeline contract (vlie-parse-queries)

## Status

| Attribute      | Value                                                                                                                                                                                                                                                                                                                                |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Implementation | **Implemented** — full Java and Kotlin pipelines, diet/full modes, subtree incremental reparse, and CST validation are live                                                                                                                                                                                                          |
| Owning crates  | `vlie-syntax` (`lexer/`, `analysis/`), `vlie-parse-queries` (`src/parser.rs`, `src/queries.rs`), `vlie-parser-java`, `vlie-parser-kotlin`, `vlie-syntax-check-java`, `vlie-syntax-check-kotlin`, `vlie-ast-java` (`src/`), `vlie-syntax-kind` (`syntax_kind/`), `vlie-diagnostics` (`src/diagnostics/`), `vlie-runtime` (`depth.rs`) |

## Scope

This specification defines the whole-pipeline contract for turning Java
and Kotlin source text into a lossless Rowan CST and phase-0 syntax
diagnostics: public entry points, parse modes, stage boundaries,
pipeline-wide invariants (`REQ-1185`–`REQ-1191`), and failure bounds.
Internal details of each stage are delegated to the child specifications
under `SPC-0400`: lexer (`SPC-0410`), token cache (`SPC-0420`), parser
(`SPC-0430`), error recovery (`SPC-0440`), `TreeSink` and CST shape
(`SPC-0450`), generated typed AST (`SPC-0460`), Salsa parse queries
(`SPC-0470`), CST validator (`SPC-0480`), and version gates
(`SPC-0490`). Higher-level script semantics live in `SPC-0215`, and
protocol-agnostic diagnostic orchestration belongs to `SPC-0220`.

## Boundary

### Synchronous entry points

The parser entry points are defined in
`crates/syntax/vlie-syntax/src/parser/mod.rs` and re-exported from
`crates/syntax/vlie-parse-queries/src/lib.rs`. The shared file-name
predicate `is_java_module_info_path` is defined in
`crates/base/vlie-core/src/language.rs` and re-exported by the parser:

```rust
pub fn parse_java(source: &str, mode: ParseMode) -> Parse<ast::java::SourceFile>
pub fn parse_java_at(path: &str, source: &str, mode: ParseMode) -> Parse<ast::java::SourceFile>
pub fn parse_java_module(source: &str) -> Parse<ast::java::SourceFile>
pub fn is_java_module_info_path(path: &str) -> bool
pub fn parse_kotlin(source: &str, mode: ParseMode) -> Parse<ast::kotlin::KtSourceFile>
pub fn parse_kotlin_script(source: &str, mode: ParseMode) -> Parse<ast::kotlin::KtSourceFile>

pub struct Parse<T: AstNode> {
 green: GreenNode,
 errors: Arc<[Diagnostic]>,
 _phantom: PhantomData<fn -> T>,
}
```

- `parse.tree` wraps the green tree in a red `SyntaxNode` and casts the
  root to `T` (`ast::java::SourceFile` for `SOURCE_FILE`,
  `ast::kotlin::KtSourceFile` for `KT_SOURCE_FILE`).
- `parse.green` returns `&GreenNode` (position-independent,
  `Send + Sync`) for Salsa storage and incremental reparse.
- `parse.errors` returns parser diagnostics collected by `TreeSink`;
  `parse.ok` reports whether `errors` is empty. Lexer diagnostics are
  returned separately on `LexOutput::diagnostics`, and syntax-analysis
  diagnostics come from `analysis::run_enabled_checks`; the Salsa layer
  merges all three in `queries::syntax_diagnostics`.
- `parse_java(source, mode)` always parses an ordinary compilation unit.
  `parse_java_at(path, source, mode)` parses the Java file at the
  logical `/`-separated `path`: a file whose last segment is exactly
  `module-info.java` (`is_java_module_info_path`) takes
  `parse_java_module(source)`, the dedicated module grammar, in
  `ParseMode::Full` whatever `mode` asks (`REQ-9002`, `REQ-1682`,
  `REQ-1778`); every other path, including an empty one and the same
  text under another name, takes `parse_java`. The file name alone
  decides, because `module` and every directive word are contextual
  `IDENT` tokens that no lookahead could tell from identifiers. Every
  Java and Kotlin entry point ends in one driver (grammar, unread-token
  drain, tree sink), which records `PARSE_EVENTS` and the parser's check
  counters once per parse. The Java entry points give it the lexer's
  faults and the fault frontier.
- `parse_java_type` parses a type on its own, such as one a
  documentation comment names, and unit tests parse other fragments
  (`parse_java_type_params`, `parse_java_expr`, `parse_kotlin_type`,
  `parse_kotlin_expr`). They leave tokens after the fragment bare in the
  root and wrap the fragment in `SOURCE_FILE` or `KT_SOURCE_FILE` and
  return `Parse<ast::java::SourceFile>` or
  `Parse<ast::kotlin::KtSourceFile>`.
- Generated typed AST wrappers (`ast::java::SourceFile`,
  `ast::kotlin::KtSourceFile`, and all child nodes) live in
  `crates/syntax/vlie-ast-java/src/` and
  `crates/syntax/vlie-ast-kotlin/src/`.

### Parse modes

| Mode   | Behavior                                                                                                                                                                                                                                                               | Consumers                                                                                                      |
| ------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------- |
| `Full` | Expands every declaration and body into CST nodes                                                                                                                                                                                                                      | `full_cst`, `syntax_check_diagnostics`, `syntax_diagnostics`, HIR lowering, formatting, open-file IDE features |
| `Diet` | Parses declarations in full; wraps skipped method, constructor, initializer, non-inline Kotlin function, non-`const` Kotlin property initializer, and accessor/delegate bodies in flat composite `BLOCK_STUB` or `EXPRESSION_BODY_STUB` nodes holding their raw tokens | `diet_cst`, `parser_diagnostics`, `ItemTree` (`vlie-declaration-index`), cross-file indexing                   |

A Kotlin expression stub ends where the full parser ends the expression.
An unclosed `(` or `[` in one ends at the declaration it runs into, so
the declarations after it stay in the diet tree. The first trailing
lambda after call arguments can begin on the next line, including an
annotated or labeled lambda. Full and diet mode use the same lookahead
for this form. The diet scan reads nested generic arguments iteratively
and delegates ambiguous expression boundaries and expressions beyond the
scan's link or nesting limits to the full grammar. Postfix operators end
the special first-trailing-lambda continuation after call arguments. A
selector's identifier is read as a name even if it is also a soft
modifier keyword, such as `value`.

In `Diet` mode, Kotlin `inline fun` bodies remain parsed in full, as do
Java `static final` field initializers, Kotlin `const val` initializers
(a non-`const` property initializer is stubbed), annotation arguments,
`package-info.java`, and `module-info.java`.

### Salsa query boundary

`crates/syntax/vlie-parse-queries/src/queries.rs` (detailed in
`SPC-0470`) exposes the pipeline to the rest of the workspace through
`ParseResult` (`Arc<GreenNode>` plus `Arc<[Diagnostic]>`) and eight
tracked queries: `lexed`, `diet_cst`, `full_cst`, `lexer_diagnostics`,
`parser_diagnostics`, `full_parser_diagnostics`,
`syntax_check_diagnostics`, and `syntax_diagnostics`. Full-CST
diagnostics (`syntax_check_diagnostics`, `syntax_diagnostics`) are
computed only for files a `DiagnosticScope` (the IDE owner crates,
`SPC-0220`) admits. `SyntaxNode` values are never stored across Salsa
query boundaries.

## Behaviour

### Pipeline stages

```mermaid
flowchart LR
 Source["Source &str"] --> Lexer["Lexer (java / kotlin)"]
 Lexer -->|"LexOutput (tokens, lexer diagnostics)"| TS1["TokenSource"]
 TS1 -->|"Meaningful tokens + trivia queries"| Parser["Parser (Full / Diet)"]
 Parser -->|"Vec of Events"| Sink["TreeSink"]
 Lexer -->|"Raw tokens via second TokenSource"| Sink
 Sink -->|"GreenNode + parser diagnostics"| CST["Lossless Rowan CST"]
 CST -->|"Full CST only"| Validator["CST Validator (SyntaxCheck)"]
 Validator -->|"Validation diagnostics"| Agg["queries::syntax_diagnostics"]
```

| Stage           | Owning module(s)                                                                          | Input                               | Output                                                            | Owns                                                                                                                                                             |
| --------------- | ----------------------------------------------------------------------------------------- | ----------------------------------- | ----------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Lexer           | `lexer/java/`, `lexer/kotlin/`                                                            | `&str`                              | `LexOutput`: `Vec<Token>`, `Vec<Diagnostic>`                      | Token classification, numeric/string literals, JLS §3.3 Unicode escapes, Kotlin string templates                                                                 |
| `TokenSource`   | `parser/token_source.rs`                                                                  | Raw `&[Token]` + `&str`             | Filtered meaningful-token view with byte offsets                  | Trivia skipping (`WHITESPACE`, `NEWLINE`, comments, `SHEBANG`, `BOM`), lookahead, adjacency and newline queries                                                  |
| Parser          | `parser/core.rs`, `parser/java/`, `parser/kotlin/`                                        | `TokenSource` + `ParseMode`         | `Vec<Event>` (`Start`, `Token`, `Finish`, `Placeholder`, `Error`) | Grammar rules, speculation checkpoints, diet body skipping, fuel/depth/error budgets, parser diagnostics                                                         |
| `TreeSink`      | `parser/tree_sink.rs`                                                                     | `Vec<Event>` + second `TokenSource` | `(GreenNode, Vec<Diagnostic>)`                                    | Direct `GreenNode::new`/`GreenToken::new` construction, trivia re-attachment, `forward_parent` resolution, split tokens (`>>`/`>>>`), error span materialization |
| Syntax analysis | `vlie-syntax-check-java`, `vlie-syntax-check-kotlin`, `queries::syntax_check_diagnostics` | Full `SyntaxNode` + target versions | `Vec<Diagnostic>`                                                 | Single-pass pre-order `SyntaxCheck` traversal, structural checks, and language-version gates                                                                     |

A speculative parse of Kotlin annotations reads their arguments, which
hold whole expressions, so one speculation holds others. The parser asks
once per place whether a declaration, a property accessor or a backing
field follows the annotations and modifiers of Kotlin source. It keeps
each answer across rollbacks, so nesting doesn't multiply the parsing
work. A place is the token position together with the parser state that
steers the parse, the taken share of the recursion budget included, so
an answer found past the budget isn't given within it. Property-part
lookahead proposes an accessor or backing field. The parser confirms the
head after reading modifiers and annotations. If recovery consumes a
different token sequence, it restores the property boundary and leaves
those modifiers to the next declaration or its recovery.

The first four stages run synchronously inside `parse_java`,
`parse_java_at`, `parse_java_module`, and `parse_kotlin`; `TreeSink`
constructs a second `TokenSource` over the same tokens to re-attach
trivia in source order. In the database queries, a cold or replaced file
is lexed once in `queries::lexed` (`SPC-0470`) and its tokens are shared
with `lexer_diagnostics` and the parser. On a single ranged
open-document edit (the language server coalesces the ranged changes of
a notification into one, `SPC-0260`), `queries::edit_open_document`
updates the token snapshot over only the affected range via
`TokenCache::edit` (`SPC-0420`) and stores it on
`SourceFile::reparse_base`, so `queries::lexed` returns that snapshot
without re-lexing when the base matches (and falls back to a full lex
otherwise). Diet parse is a `ParseMode`, not a separate stage. When the
edit also lies strictly inside an open document's body
(`BLOCK`/`KT_BLOCK` in full mode, `BLOCK_STUB` or inline `KT_BLOCK` in
diet mode), `parser/reparse.rs` re-lexes and reparses only that body and
splices it into the previous `GreenNode`, falling back to a full parse
over `queries::lexed` whenever the boundary check declines.

Stage separation holds across the pipeline: lexers classify bytes
without consulting grammar; the parser emits flat events without
allocating CST nodes; typed AST wrappers in `ast/` are zero-cost views
over `SyntaxNode`; and syntax analysis walks the finished full CST
before any name resolution or type inference runs.

### Pipeline invariants

| Invariant           | Requirement | Current behavior                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| ------------------- | ----------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Lossless text       | `REQ-1185`  | Every source byte lands in one leaf token in both `Full` and `Diet` modes; invalid regions are wrapped in `ERROR` nodes that retain their original text. Verified by property tests in `tests/crates/vlie-parser-tests/tests/it/parser_properties.rs`.                                                                                                                                                                                                                                                                                                                                                           |
| No panics           | `REQ-1186`  | Lexers always advance on any valid UTF-8 input. Deep nesting is bounded by the thread-local recursion counter `vlie_syntax_kind::depth::MAX_DEPTH` (`2_000`) and its native counterpart `MAX_NATIVE_DEPTH` (`256`), which emit `JInternalLimit`/`KInternalLimit` via `Parser::depth_exceeded`, and by the tree height limit of `TreeSink` (`SPC-0440`).                                                                                                                                                                                                                                                          |
| Finite time         | `REQ-1187`  | Lexers advance by at least one byte per iteration. The parser enforces `DEFAULT_FUEL = 256` calls to `current` without `bump`, caps parser errors at `MAX_ERRORS_PER_FILE = 100`, and enforces `MAX_DEPTH = 2_000`.                                                                                                                                                                                                                                                                                                                                                                                              |
| Determinism         | `REQ-1188`  | All stages are pure, synchronous functions of source text, language, and parse mode; `ParseResult` uses structural `PartialEq`/`Eq` so Salsa backdates identical parses.                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| Typed diagnostics   | `REQ-1189`  | Every lexer, parser, and syntax-analysis diagnostic uses a stable `DiagnosticKind` variant from `crates/base/vlie-diagnostics/src/diagnostics/kind.rs`.                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| Phase separation    | `REQ-1190`  | Enforced by crate boundaries: `vlie-parse-queries` depends only on `crates/base/` (`vlie-core`, `vlie-compiler-options`, `vlie-diagnostics`, `vlie-runtime`, `vlie-salsa`) and `crates/syntax/` (`vlie-syntax-kind`, `vlie-syntax`, `vlie-ast-java`, `vlie-ast-kotlin`, `vlie-documentation-comment`, `vlie-parser-java`, `vlie-parser-kotlin`, `vlie-syntax-check-java`, `vlie-syntax-check-kotlin`), never on `vlie-declaration-index*`, `vlie-hir-queries*`, `vlie-name-resolution`, `vlie-type-model`, `vlie-inference-bodies*`, `vlie-cfg-queries*`, or `vlie-analysis*`. `SyntaxCheck` takes no `&dyn Db`. |
| No synthetic tokens | `REQ-1191`  | Neither parser inserts synthetic tokens into the CST for missing syntax. Neither Java nor Kotlin lexers emit `SIGNIFICANT_NEWLINE` (Kotlin lexes `NEWLINE` trivia and checks `has_newline_before` / `at_newline_boundary` in the parser). Java missing-token expectations and Kotlin `kt_expect` emit a point at the preceding token’s end. The missing Kotlin typealias `=` points at the current token.                                                                                                                                                                                                        |

Vlie uses a lossless Rowan red-green CST (wrapping invalid regions in
`ERROR` nodes that retain their original text) rather than a
trivia-dropping AST because formatting (`SPC-0340`), refactoring
(`SPC-0350`), and source conversion require byte-exact reproduction of
unchanged source alongside full error recovery. The larger memory
footprint relative to an AST is mitigated by storing position-free
`GreenNode` values in Salsa (never `SyntaxNode`), LRU-evicting
`full_cst` for closed files (`SPC-0120`, `SPC-0470`), and stubbing
bodies in `Diet` mode for cross-file indexing.

The parser never inserts synthetic tokens for missing syntax because
synthetic tokens would break the lossless round-trip invariant
(`REQ-1185`) and expose nonexistent tokens to editors, formatters, and
refactorings. The trade-off is that every typed-AST accessor and
downstream stage (lowering, inference, analysis) must handle
structurally incomplete nodes with absent (`None`) children.

Because `TreeSink` constructs `GreenNode` and `GreenToken` values
directly without a shared `NodeCache` (`SPC-0450`), independent parses
of identical text allocate distinct `Arc` values; `ParseResult` pairs
that direct construction with structural `PartialEq`/`Eq` so Salsa still
backdates downstream queries (`SPC-0470`).

## Failure paths

- **Unexpected tokens**: Grammar recovery skips unexpected tokens to a
  safe local boundary (statement, member, or top-level declaration) and
  wraps them in `ERROR` nodes that retain their original text. One
  recovery skip passes at most `MAX_RECOVERY_TOKENS = 50` tokens, and a
  skip that stops at that budget keeps the rest of the same fault silent
  until the parser passes a `;`, `{`, or `}`.
- **Kotlin package directives in statement position**: The parser
  reports the unexpected `package` and puts the directive text in one
  `ERROR` node, ending it at a newline, semicolon, closing brace, or end
  of file. Later stages see the directive's name as text inside that
  node.
- **Java fault frontier**: `parse_java` and `parse_java_module` enable
  `ErrorFrontier` (`report_one_error_per_fault`), suppressing cascading
  parser diagnostics at or before the furthest fault offset (including
  faults reported by the Java lexer).
- **Kotlin deduplication**: `parse_kotlin` uses `context_error_code` and
  `last_error_offset` to emit at most one parser error per byte offset
  when multiple expectations fail on the same token.
- **Fuel and depth exhaustion**: Consuming tokens or completing a Pratt
  expression that advanced the token position replenishes parser fuel,
  including during the unwind of deeply nested expressions. When fuel
  hits zero, `Parser::current` returns `SyntaxKind::EOF` to unwind stuck
  loops; `parse_java`, `parse_java_module`, `parse_kotlin`, and
  `parse_kotlin_script` then call `refuel` and drain any remaining
  tokens into `ERROR` nodes. When recursion depth hits `MAX_DEPTH`,
  `Parser::depth_exceeded` emits one internal-limit diagnostic and wraps
  the remaining balanced construct in an `ERROR` node.
- **Error cap**: Once `error_count` reaches `MAX_ERRORS_PER_FILE`
  (`100`), further parser `Event::Error` emissions are suppressed while
  tree construction continues to completion.
