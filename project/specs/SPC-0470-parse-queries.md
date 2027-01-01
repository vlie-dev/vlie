---
id: SPC-0470
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-1830,
    REQ-1831,
    REQ-1832,
    REQ-1833,
    REQ-1273,
    REQ-1835,
    REQ-1837,
    REQ-1838,
    REQ-1839,
    REQ-6215,
    REQ-8153,
    REQ-9883,
    REQ-9884,
    REQ-9912,
  ]
---

# Salsa parse and syntax-diagnostic queries

## Status

| Aspect         | Current state                                                                                                                                                                                                                                                 |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation | **Implemented** — the shared lex, all 8 Salsa parse and syntax-diagnostic queries, `edit_open_document` incremental reparse, LRU scaling, `JavacStage` tagging, and caller-side open-file gating                                                              |
| Owning crates  | `vlie-parser` (`crates/vlie-parser/src/queries.rs`, `src/counters.rs`), `vlie-common` (`memo_capacity`)                                                                                                                                                       |
| Related specs  | `SPC-0110` (database), `SPC-0170` (subtree reparse), `SPC-0175` (persistent store), `SPC-0200` (pipeline), `SPC-0220` (service layer), `SPC-0400` (parsing pipeline), `SPC-0430` (parser), `SPC-0450` (TreeSink and lossless CST), `SPC-0480` (CST validator) |

## Scope

`crates/vlie-parser/src/queries.rs` owns the Salsa-tracked parse
queries, the `ParseResult` value type, the open-document incremental
edit bridge, memo-capacity tuning, and the five Phase 0
syntax-diagnostic queries. Tree structure belongs to `SPC-0450`, CST
validation rules belong to `SPC-0480`, and body-level reparse mechanics
belong to `SPC-0430` and `SPC-0170`.

## Boundary

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseResult {
 green: Arc<rowan::GreenNode>,
 pub errors: Arc<[Diagnostic]>,
}

pub trait ParseDb: Db {
 fn diet_cst(&self, file: SourceFile) -> ParseResult;
 fn full_cst(&self, file: SourceFile) -> ParseResult;
 fn expanded_cst(&self, file: SourceFile) -> ParseResult;
 fn lexer_diagnostics(&self, file: SourceFile) -> Arc<[Diagnostic]>;
 fn parser_diagnostics(&self, file: SourceFile) -> Arc<[Diagnostic]>;
 fn syntax_check_diagnostics(&self, file: SourceFile) -> Arc<[Diagnostic]>;
 fn syntax_diagnostics(&self, file: SourceFile) -> Arc<[Diagnostic]>;
}
```

- **Crate ownership (`REQ-9101`)**: All tracked parse and Phase 0
  diagnostic queries live in `vlie-parser` rather than `vlie-salsa` so
  `vlie-salsa` has no upward dependency on parser, HIR, or semantic
  crates (`SPC-0110`). `ParseDb` has a blanket implementation for every
  `T: vlie_salsa::Db`. This means `vlie-parser` depends directly on
  `vlie-salsa` and `salsa` (so `vlie-parser` cannot be built
  independently of Salsa) and callers needing database-backed parses
  depend on `vlie-parser` rather than `vlie-salsa` alone.
- **Rowan and Salsa query boundary (`REQ-1801`)**: `ParseResult` stores
  a `Send + Sync` `Arc<rowan::GreenNode>` rather than a `!Send + !Sync`
  `Rc`-backed `SyntaxNode`; Salsa enforces this boundary at compile time
  for tracked queries and inputs. Callers transiently re-root the tree
  via `.cst`, cast typed AST wrappers inside the consuming query, and
  pass only stable owned data (`FileAstId`, `CstPtr`, text, ranges,
  `ItemTree`) across query boundaries, accepting the cost of re-rooting
  and re-resolving pointers on each consuming query.
- **Additional entry points in `queries.rs`**:
  `edit_open_document(db, file, edit)` for single open-document edits,
  `set_diet_capacity(db, trees)` for `[analysis] diet_trees` overrides,
  and `set_memo_capacity(db, budget)` for worker-pool LRU scaling.

## Behaviour

### Shared lex

The tracked query `lexed(db, file)` is private to `queries.rs` and
returns an `Arc<TokenSnapshot>` (`SPC-0420`) holding the tokens, the
byte start offset of each token, the lexer diagnostics, and the stateful
restart checkpoints, each in an `Arc` (`REQ-6215`). `lexer_diagnostics`
reads its diagnostics, and a full run of `diet_cst` or `full_cst`
borrows its tokens and offsets without copying, so the three consumers
together lex the text once per revision. A language with no lexer gives
an empty snapshot.

When `file.reparse_base(db)` carries a `vlie_salsa::TokenCacheSnapshot`,
`lexed` validates that both the base and snapshot languages match
`file.language(db)`, its `content_hash` is known and matches
`file.content_hash(db)`, its `base_content_hash` is known and matches
`ContentHash::of(&base.old_text)`, its `source` matches `content`,
applying `base.edit_range` and `base.inserted` to `base.old_text`
produces `content`, and its token spans and encoded checkpoints pass
validation. When all checks pass, `lexed` reconstructs and returns the
`Arc<TokenSnapshot>` directly without re-lexing. Whenever the base is
absent, stale, or mismatched, `lexed` lexes `content` from scratch via
`TokenSnapshot::lex`. The query reads `content`, `content_hash`,
`language`, and `reparse_base`, so the `J00033` `undecodable` overlay
remains outside its value and is applied by `lexer_diagnostics`. A
query-driven body reparse (`SPC-0430`, `SPC-0170`) slices the edited
body's tokens and rebased Java lexer diagnostics directly from
`ReparseBase::tokens` when aligned, re-lexing only its own slice when no
aligned token snapshot is available.

`parse_java`, `parse_java_at`, `parse_java_module`, `parse_kotlin`,
`parse_kotlin_script` and `parse_text` take a string: each lexes it and
runs the same parser entry that takes a finished lex.

`text_error_count` counts the errors that the lexer and a full parse
report in a string, and `file_error_count` those of a file. The parser
reports none where the lexer reported a fault, so an edit is checked
against the sum (`SPC-0350`).

Its default is `lru = 128`, scaled by
`max(128, 8 * threads) * max(scale, 1)`. An evicted value is lexed again
on demand.

### Parse queries

Diet and full parsing run on the same Java and Kotlin parser
implementations, distinguished by a `ParseMode` flag (`ParseMode::Diet`
vs. `ParseMode::Full`) rather than separate parsers. Storing
position-free `GreenNode` values in Salsa, LRU-evicting `full_cst` for
closed files, and stubbing bodies in `ParseMode::Diet` for cross-file
indexing mitigate the memory footprint of Vlie's lossless CST
(`SPC-0450`).

| Query          | Mode | Default LRU | Scaled capacity (`set_memo_capacity`)     | Purpose                                                                                                   |
| -------------- | ---- | ----------- | ----------------------------------------- | --------------------------------------------------------------------------------------------------------- |
| `diet_cst`     | Diet | `1024`      | `max(1024, 64 * threads) * max(scale, 1)` | Declaration-only CST for `ItemTree` (`REQ-1832`); persisted item trees outlive evicted memos (`SPC-0175`) |
| `full_cst`     | Full | `64`        | `max(64, 4 * threads) * max(scale, 1)`    | Complete CST with all bodies for open or requested files and semantic dependencies (`REQ-1833`)           |
| `expanded_cst` | Diet | `1024`      | Same bound and overrides as `diet_cst`    | Passthrough to `diet_cst`, returning the diet parse result unchanged                                      |

- **Structural equality and backdating (`REQ-1830`)**: `ParseResult`
  derives structural `PartialEq`/`Eq` over `Arc<rowan::GreenNode>` and
  `Arc<[Diagnostic]>` rather than pointer equality. Because `TreeSink`
  constructs green nodes directly without a shared `NodeCache`
  (`SPC-0450`), independent parses of identical text allocate distinct
  `Arc` instances; structural equality lets them compare equal so Salsa
  backdates downstream queries, trading O(file size) tree comparison on
  reparse for avoiding downstream recomputation.
- **Diet vs. full consumers (`REQ-1831`, `REQ-1832`)**: `ItemTree`
  (`vlie_def::queries::item_tree`) reads only `diet_cst` (via
  `expanded_cst`, `REQ-1832`). The declaration hash and the subtype
  edges, declaration links included (`SPC-0270`), in `vlie-service` and
  `module_graph` pass 1 in `vlie-analysis` for `module-info.java` read
  `diet_cst`. The word filter lexes source text directly. These
  background index builders execute no `full_cst` queries. Post-index
  `usages::collect` in `vlie-lsp` reads current archived usages and
  resolves missing or stale usage lists only for open document views
  (`REQ-1007`). No closed file is selected as a usage collection target.
  When resolving an open Kotlin body, `implicit_return` can demand
  `function_body` and `full_cst` of a closed file that supplies an
  inferred return or property type. With no open files, collection
  executes no `full_cst` queries.
- **Language dispatch**: `diet_cst` and `full_cst` read `file.path(db)`
  beside the content and language, so a rename re-runs them.
  `parse_text` dispatches `Language::Java` to `parse_java_at` with that
  path: a file whose last `/`-separated segment is exactly
  `module-info.java` takes `parse_java_module` in `ParseMode::Full` in
  both queries (`REQ-9002`, `REQ-1778`), so its `diet_cst` and
  `full_cst` hold the same module tree; the same text under any other
  name, an empty path included, is an ordinary compilation unit whose
  module declaration is a misplaced one. A Kotlin file named
  `module-info.java` is still Kotlin. Both entry points record their
  parser counters alike. `parse_text` dispatches `Language::Kotlin` to
  `parse_kotlin`, `Language::KotlinScript` to `parse_kotlin_script`, and
  `Language::Unknown`, `Scala`, `Groovy`, and `Clojure` to
  `ParseResult::empty`.
- **LRU tuning (`vlie_common::memo_capacity`)**: `set_memo_capacity`
  skips calling Salsa's `set_lru_capacity` whenever the computed value
  equals the declared default attribute, avoiding allocation overhead on
  default runs. `set_diet_capacity(db, trees)` updates both `diet_cst`
  and `expanded_cst` (`0` = unbounded). Evicted memos are rebuilt on
  demand (`REQ-1833`).

### Incremental open-document reparse

`edit_open_document(db, file, edit)` requires a range within the current
text on UTF-8 character boundaries and asserts this before mutating
inputs. It snapshots the open document's current `full_cst`, `diet_cst`,
and `lexed` results, applies the single `TextEdit` to the text, and
updates the `TokenSnapshot` via `TokenCache::edit` (`SPC-0420`) when the
previous revision's `content_hash` matches `old_text` and the edit fits
in `u32`. It stores the trees, language, edit span, and updated
`vlie_salsa::TokenCacheSnapshot` in `vlie_salsa::ReparseBase`, writes
`reparse_base`, `content_hash`, and `content` at `Durability::LOW`,
clears an existing `undecodable` record at the same durability, and
records the text as `LOW` (`REQ-1033`, `REQ-6215`, `REQ-8271`).

In `vlie-lsp`, `crates/vlie-lsp/src/document.rs::did_change` coalesces
the ranged changes of one notification into one edit and calls
`edit_open_document` with it on the primary `FileId` (`SPC-0260`). A
batch with a whole-document change, one that leaves the text unchanged
and an empty one replace the text through `VfsChange::modify` instead.
Secondary compilation views always take `VfsChange::modify`. A
replacement that changes a view's text clears its `reparse_base`, so its
next parse is a full one.

On the next query evaluation:

1. Both `full_cst` and `diet_cst` check `file.reparse_base(db)` via
   `reparse_from_base`, verifying that applying `base.edit_range` and
   `base.inserted` to `base.old_text` matches the current `content`.
2. `reparse_from_base` declines if the base language differs from the
   current file language, including a change between Kotlin and Kotlin
   Script. It also declines for a Java file named `module-info.java`,
   whose tree is the module entry point's and has no bodies to splice,
   and otherwise gives `incremental_reparse` the tokens of the shared
   `lexed` query (`SPC-0430`, `SPC-0170`):

- In `full_cst`, an edit strictly inside a method, constructor, or
  function body reparses only that body (`REQ-9883`, target under 5 ms
  on a 5,000-line file).
- In `diet_cst`, an edit strictly inside a `BLOCK_STUB` (or an `inline`
  Kotlin `KT_BLOCK`) reparses only that body (`REQ-9912`, target under 5
  ms), leaving the extracted `ItemTree` unchanged.

1. Any edit outside a reparse boundary, any failed delimiter or splice
   guard, or any reload or batch edit without a matching `ReparseBase`
   falls back to a full `run_parser` invocation over `lexed`. Every
   incremental parse matches a fresh parse of the edited text
   (`REQ-1039`).

The nightly run checks both targets with `mise run bench:keystroke`
(SPC-0830). The release benchmark checks the minimum reparse time per
language and tree mode on fixed 5,000-line Java and Kotlin inputs.

### Diagnostic queries

All five diagnostic queries are Salsa-tracked with default `lru = 128`,
scaled by `max(128, 8 * threads) * max(scale, 1)`:

| Query                      | Phase      | Inputs                                                                     | Notes                                              |
| -------------------------- | ---------- | -------------------------------------------------------------------------- | -------------------------------------------------- |
| `lexer_diagnostics`        | Lex        | `lexed` + `file.undecodable`                                               | `J00NNN` / `K00NNN`; safe for background indexing  |
| `parser_diagnostics`       | Parse      | `diet_cst`                                                                 | Diet parse errors, including `J02016` and `K02024` |
| `full_parser_diagnostics`  | Parse      | `full_cst` errors                                                          | Errors-only projection; body-level parser errors   |
| `syntax_check_diagnostics` | Validation | `full_cst`, `TargetVersions`, `check_enabled`                              | Theme-scoped structural rules (`SPC-0480`)         |
| `syntax_diagnostics`       | Aggregate  | `lexer_diagnostics`, `full_parser_diagnostics`, `syntax_check_diagnostics` | All Phase 0 diagnostics, sorted, never truncated   |

- **`lexer_diagnostics`**: reads the diagnostics of `lexed`, not either
  parse query's output, so it never parses. For Java files with
  undecodable byte sequences (`file.undecodable`), it prepends `J00033`
  (`IllegalCharForEncoding`) at each `U+FFFD` offset (`REQ-4074`) and
  suppresses `Error`-severity lexer findings at those same offsets
  (`REQ-4076`).
- **`parser_diagnostics`** returns `diet_cst(db, file).errors` and is
  safe for background indexing. It includes declaration errors such as a
  named Kotlin function missing its required body (`K02024`, `REQ-5674`)
  and a Java member body missing its closing brace before an access
  modifier (`J01004`, `SPC-0440`). Syntax errors inside skipped bodies
  require `syntax_diagnostics`, which reads the full parse for open and
  explicitly requested files.
- **`full_parser_diagnostics`** returns `full_cst(db, file).errors`,
  including body-level parser errors (`REQ-1839`, `REQ-9884`). It exists
  so the aggregate depends on the errors alone: an edit that changes the
  tree but yields equal errors backdates this query's value. It is for
  open and explicitly requested files only.
- **`syntax_check_diagnostics`**: runs `builtin_syntax_checks(language)`
  over `full_cst` with `ParentMap`, resolved `TargetVersions`, and
  `vlie_salsa::check_enabled` gating (`REQ-3915`).
- **`syntax_diagnostics`**: combines `lexer_diagnostics`,
  `full_parser_diagnostics` (ensuring body-level syntax errors surface
  for open files — `REQ-1839`, `REQ-9884`), and
  `syntax_check_diagnostics`. During aggregation it:
- Rewrites `JExtraneousSemicolon` to `JExtraneousSemicolonBeforeImport`
  when target Java `< JavaVersion::V21` (if enabled in config).
- Filters `KNullableTypeMultiple` (`K12012`) against
  `vlie_salsa::check_enabled` (`REQ-3915`) so `full_cst` stays
  configuration-independent.
- Drops `KDuplicateSuspendModifier` (`K02001`) and
  `KNullableTypeMultiple` (`K12012`) where the file's compiler doesn't
  have the change that reports them,
  `KotlincChange::RepeatedSuspendInType` and
  `KotlincChange::RedundantNullable` (`TargetVersions::kotlinc_has`,
  SPC-0180). The parse reports both, since it can't know the compiler.
- Stamps any Java diagnostic without an explicit stage with
  `JavacStage::{Lexer, Syntax, Attribution}`.
- Sorts by `(range.start, code)` (`REQ-1835`) and retains every
  diagnostic without truncation (`REQ-1273`).
- Reads the parse only through `full_parser_diagnostics`, never
  `full_cst` itself, so it depends on three values: the lexer findings,
  the parser errors, and the validator findings. An edit that leaves all
  three equal leaves the memoized result reused without re-execution
  (`REQ-8153`, `REQ-1830`). The configuration and target-version inputs
  it reads when rewriting `JExtraneousSemicolon` or gating
  `KDuplicateSuspendModifier` and `KNullableTypeMultiple` still re-run
  it when they change.
- **Caller-side open-file gating and consumer contract (`REQ-1837`,
  `REQ-1838`)**: Diagnostics live outside `vlie-service` (`SPC-0220`),
  and neither `syntax_check_diagnostics` nor `syntax_diagnostics` checks
  an open-file set inside Salsa. Instead, callers enforce open-file and
  explicit-request gating outside the parse queries: `vlie-lsp` tracks
  open documents in `ServerState.open` (`crates/vlie-lsp/src/server.rs`)
  and publishes push diagnostics (`crates/vlie-lsp/src/delivery.rs`) for
  open files, plus the closed files that still hold a nonempty report an
  edit elsewhere can change (`REQ-8804`, `SPC-0262`), whose recheck runs
  the validator on them, while pull requests (`textDocument/diagnostic`,
  `workspace/diagnostic`), code actions, and CLI commands (`vlie check`)
  evaluate only explicitly requested files. Consumers wanting only Phase
  0 syntax feedback call `syntax_diagnostics` directly, whereas
  `vlie check` and `vlie-lsp` consume `all_diagnostics` (`SPC-0200`) for
  unified cross-stage aggregation and suppression. Every `vlie-lsp`
  diagnostic target carries a `vlie_service::diagnostics::Demand`
  (`Open`, `Requested`, or `PriorReport`). A file that no request names
  gets it from a `DiagnosticScope`, and one the scope does not admit is
  no target (`SPC-0220`). Unopened files receive no full-CST structural
  diagnostics unless explicitly requested. Background indexing,
  including workspace scans, persisted-index loads, and usage
  collection, never runs either query, so
  `vlie_parser::counters::SYNTAX_CHECK_FILES` stays zero until a file is
  opened or requested.

## Failure paths

Malformed or incomplete source tokens produce error nodes and recovery
diagnostics without panicking; deeply nested syntax respects parser
recursion limits and emits structured diagnostics rather than exhausting
the stack. Salsa cancellation unwinds cleanly out of parse queries
without corrupting cached syntax trees.

Full CST execution records elapsed time as a database-owned observation
outside Salsa state (`SPC-0240`). Tracked parse results depend only on
source inputs; a memo hit keeps the existing observation and no tracked
query consults it.
