---
id: SPC-0420
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-1650,
    REQ-1651,
    REQ-1652,
    REQ-1653,
    REQ-7602,
    REQ-8017,
    REQ-8018,
    REQ-8019,
  ]
---

# The token cache for incremental re-lexing

## Status

| Aspect         | Current state                                                                                                                                                                |
| -------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation | **Implemented** — wired into `edit_open_document` and the shared `lexed` Salsa query via `ReparseBase::tokens`, with unit, integration, and property tests                   |
| Owning crates  | `vlie-parser` (`crates/vlie-parser/src/token_cache/`, `src/queries.rs`), `vlie-salsa` (`crates/vlie-salsa/src/inputs.rs`), `vlie-common` (`crates/vlie-common/src/token.rs`) |
| Related specs  | `SPC-0110` (database), `SPC-0170` (subtree reparse), `SPC-0400` (parsing pipeline), `SPC-0410` (lexer), `SPC-0470` (parse queries)                                           |

## Scope

`TokenCache` provides snapshot-based incremental re-lexing of edited
source regions using stateful lexer checkpoints and suffix splicing. It
is a pure performance optimization: whenever incremental reuse cannot be
proved, `TokenCache::edit` lexes the new source once from scratch and
installs the resulting snapshot (`REQ-1650`). Full-file lexical rules
belong to `SPC-0410`, the parse pipeline belongs to `SPC-0400`, Salsa
parse and lex queries belong to `SPC-0470`, and CST subtree reparsing
belongs to `SPC-0170`.

In the parse pipeline, single ranged open-document edits
(`edit_open_document` in `crates/vlie-parser/src/queries.rs`) update the
previous revision's `TokenSnapshot` via `TokenCache::edit` and store the
resulting snapshot as owned, parser-independent data
(`vlie_salsa::TokenCacheSnapshot`) on `SourceFile::reparse_base`
(`REQ-6215`). The shared `lexed` query (`SPC-0470`) reuses that snapshot
when its base matches the previous revision's content hash and current
inputs, including the language of the base and snapshot, and falls back
to a full lex otherwise. Body-level CST subtree reparsing
(`crates/vlie-parser/src/parser/reparse.rs`) reads the edited body's
tokens from it.

### Design boundary and validity conditions

Short-circuiting trivia-only edits and splicing unchanged token suffixes
avoids full-file re-lexing when edits touch a local region. Retaining
`TokenCache` depends on two empirical conditions:

- Profiling on large open files shows incremental splicing and snapshot
  bookkeeping cost less per keystroke than a full re-lex.
- Parsing remains non-incremental at the token level rather than
  adopting fully incremental parsing whose own reuse makes a separate
  token cache redundant.

## Boundary

`Edit::of(&TextEdit)` describes one text edit on its own.
`TokenSnapshot`, `TokenCache`, `Edit`, `EditResult`,
`CHECKPOINT_INTERVAL`, and `token_stream_in_range` are exposed from
`vlie_parser::token_cache`.

```rust
pub const CHECKPOINT_INTERVAL: usize = 128;

pub struct TokenSnapshot {
    language: Language,
    source: Arc<str>,
    tokens: Arc<[Token]>,
    offsets: Arc<[u32]>,         // cumulative byte start offset per token
    diagnostics: Arc<[Diagnostic]>,
    checkpoints: Arc<[Checkpoint]>, // stateful lexer restart state every 128 tokens
}

pub struct TokenCache {
    snapshot: Arc<TokenSnapshot>,
}

pub struct Edit {
    pub old_start: u32,
    pub old_end: u32,
    pub new_start: u32,
    pub new_len: u32,
}
```

`TokenCache::new(language, source)` lexes `source` once via
`TokenSnapshot::lex(language, source)` and wraps the resulting immutable
`Arc<TokenSnapshot>`. `TokenCache::from_snapshot` wraps an existing
snapshot, and `TokenCache::snapshot` returns `&Arc<TokenSnapshot>`.

`TokenCache::edit(&mut self, new_source: Arc<str>, edits: &[Edit]) -> EditResult`
returns one of four outcomes:

| `EditResult` variant                | Meaning                                                                                                                                                                                                                                                                                                                                                        |
| ----------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `Unchanged`                         | Source text did not change; the existing snapshot is retained                                                                                                                                                                                                                                                                                                  |
| `Trivial`                           | Non-trivia tokens (kind, length, and exact source bytes) and lexer diagnostics in the replaced region are unchanged; the cache holds the updated snapshot (`REQ-1653`). The CST is lossless, so parsing still runs—reusing the updated snapshot both on whole-file parses via `lexed` and on query-driven body reparses via `ReparseBase::tokens` (`REQ-8017`) |
| `FallbackFullLex`                   | Incremental reuse could not be proved or was disallowed by a guard; the file was lexed once from scratch and installed in the cache (`REQ-1650`, `REQ-1651`, `REQ-1652`, `REQ-7602`, `REQ-8018`)                                                                                                                                                               |
| `Replaced { old_range, new_range }` | Incremental re-lexing updated the cache and returned the replaced old and new byte ranges                                                                                                                                                                                                                                                                      |

On every `EditResult` variant—including `FallbackFullLex`—the cache's
source, tokens, offsets, and lexer diagnostics equal a fresh lex of
`new_source`. Prior `Arc<TokenSnapshot>` handles obtained before the
edit remain immutable.

Additional read accessors on both `TokenSnapshot` and `TokenCache`:

- `tokens(&self) -> &[Token]`, `offsets(&self) -> &[u32]`,
  `diagnostics(&self) -> &[Diagnostic]`, `language(&self) -> Language`,
  `source(&self) -> &str`
- `token_at_offset(&self, offset: u32) -> Option<(usize, &Token)>` —
  binary-searches `offsets` via `partition_point` to find the token
  covering `offset`
- `token_offset(&self, idx: usize) -> u32` — returns the byte start of
  token `idx`
- `byte_range(&self) -> Range<u32>` — returns `0..total_len` across the
  cached token stream
- `TokenSnapshot::source_arc(&self) -> &Arc<str>` and
  `TokenSnapshot::checkpoint_count(&self) -> usize`

`vlie_common::Token` is shared across `vlie-common`, `vlie-salsa`, and
`vlie-parser`, so `TokenSnapshot` converts to and from
`vlie_salsa::TokenCacheSnapshot` without copying `source`, `tokens`,
`offsets`, or `diagnostics`; stateful checkpoints are encoded as a
versioned, bounds-checked byte slice so `vlie-salsa` stays independent
of Java and Kotlin lexer internals. Any structural or checkpoint
validation failure during decoding returns `None` and triggers a full
lex in `lexed` (`SPC-0470`).

Full-file lexes (`TokenSnapshot::lex`, standalone `token_stream`, and a
token-0-to-EOF pass without suffix reuse) record
`AnalysisPhase::Lexing`, `FILES_LEXED`, `TOKENS_LEXED`, and the language
lexer check counters (`crates/vlie-parser/src/counters.rs`). Incremental
single-token and checkpoint-window re-lexes record
`AnalysisPhase::Lexing`, `TOKENS_LEXED`, and the language lexer check
counters without incrementing `FILES_LEXED` (`REQ-8017`).

## Behaviour

### Stateful checkpoints

`TokenSnapshot::lex` records a
`Checkpoint { token_index, byte_offset, state }` every
`CHECKPOINT_INTERVAL` (128) tokens starting at token index `0`. Each
checkpoint captures the complete language-specific lexer restart state
at that token boundary:

- **Java (`JavaLexerState`)**: JLS §3.3 backslash-pairing state
  (`was_backslash`), Unicode-escape provenance (`was_unicode_escape`),
  and `in_escape_tail` (true when an active malformed `\u` escape or
  lone high surrogate `\uD800..=\uDBFF` started before the boundary and
  reaches or crosses it). Boundaries with `in_escape_tail` set are never
  used as restart or resync points.
- **Kotlin (`KotlinLexerState`)**: template mode (`Normal`,
  `SingleLineString { dollar_count }`, or
  `MultiLineString { dollar_count }`), brace depth, nested interpolation
  stack `(Mode, u32)`, pending multi-dollar `INTERPOLATION_PREFIX` count
  (`pending_dollar_count`), and whether the boundary is byte offset `0`
  (`at_file_start`, governing `#!` shebang lexing). A checkpoint copies
  the whole interpolation stack, so none is recorded where more than
  `MAX_CHECKPOINT_TEMPLATE_DEPTH` (64) templates are open. Checkpoints
  then take memory in proportion to the text even when a file opens
  templates without end, and a restart inside such a nest starts from
  the last checkpoint outside it.

Both lexers implement `RestartableLexer`, so the whole-file lex and the
restart from a checkpoint each have one loop. The languages differ only
in how the restarted lexer's state is compared with the cached lex's
state at an old token.

### Edit pipeline

`TokenCache::edit(new_source, edits)` runs the following steps in order.
Every fallback installs `TokenSnapshot::lex(language, new_source)` and
returns `EditResult::FallbackFullLex`.

1. **Unsupported language guard (`REQ-7602`)**: languages without a
   lexer (`Unknown`, `Groovy`, `Scala`, `Clojure`) install an empty
   snapshot for `new_source` and return `FallbackFullLex`.
2. **Empty batch**: when `edits` is empty, return `Unchanged` if
   `new_source` equals the cached source; otherwise treat the batch as
   stale and fall back to a full lex.
3. **Edit normalization (`REQ-8019`)**: sort `edits` by
   `(old_start, old_end, new_start)` in original coordinates. Reject
   batches with out-of-bounds ranges, overlapping original spans,
   non-UTF-8 character boundaries, inconsistent cumulative deltas, or
   mismatched bytes in the prefix, any inter-edit gap, or the suffix
   (rejecting stale edits). Coalesce valid batches into one spanning
   edit `[first.old_start, last.old_end)` →
   `[first.new_start, last.new_end)`. Return `Unchanged` when the
   replaced old and new slices are byte-identical.
4. **Empty token stream**: if the previous snapshot has no tokens, fall
   back to a full lex.
5. **String, text-block, and template guard (`REQ-1651`)**: scan tokens
   overlapping, enclosed by, or touching the coalesced edit boundaries
   and fall back to a full lex if any has kind `STRING_LITERAL`,
   `TEXT_BLOCK`, `STRING_TEMPLATE_START`, `STRING_TEMPLATE_END`,
   `STRING_TEMPLATE_PART`, `STRING_REF`, `TEMPLATE_ENTRY_START`,
   `TEMPLATE_ENTRY_END`, or `INTERPOLATION_PREFIX`, except for pure
   horizontal-whitespace edits strictly outside a string/template token
   (a zero-length horizontal-whitespace insertion at an outer boundary,
   or lengthening/shortening an adjacent horizontal-whitespace token
   without deleting it to empty, never between two string/template
   tokens), which stay incremental (`REQ-8017`).
6. **Large-edit threshold (`REQ-1652`)**: count tokens touched by the
   coalesced edit (1 for a zero-length insertion, or the overlapping
   token count); if the count strictly exceeds `total_tokens / 2`
   (including any edit on a 1-token cache), fall back to a full lex.
7. **Single-token fast path (`REQ-8017`, `REQ-1653`)**: when the edit
   lies within a single token whose post-edit length is non-zero, no
   diagnostic touches the token or its end boundary, no earlier
   unbounded-lookahead diagnostic precedes it, and boundary isolation is
   provable (genuine horizontal whitespace with no adjacent `WHITESPACE`
   token and no Java EOF-sensitive `U+001A` Ctrl-Z, line comment body
   after `//`, closed block or doc comment interior between `/*` and
   `*/`, or a plain identifier or keyword between non-merging
   delimiter/whitespace barriers, with no Java backslashes and no
   preceding Kotlin `INTERPOLATION_PREFIX`), re-lex the edited token
   slice in place without counting a full-file lex in `FILES_LEXED`.
   Require a single diagnostic-free token of exact post-edit length and
   preserved category, shift offsets strictly from `start_idx + 1`,
   rebase suffix diagnostics and suffix checkpoints by the edit delta,
   and return `Trivial` when both old and new tokens are trivia or
   `Replaced` otherwise. A zero-length insertion at the start of a token
   attaches to an immediately preceding isolated `WHITESPACE` token (for
   horizontal whitespace) or `LINE_COMMENT` token (for non-newline
   text). Returning `Trivial` indicates that the non-trivia token stream
   is unchanged; it does not skip parsing, because the CST is lossless
   and updates to reflect the edited trivia (reusing the updated
   snapshot in both whole-file parses and query-driven body reparses).
8. **Stateful checkpoint restart and suffix splice (`REQ-1650`,
   `REQ-8018`)**: step back two tokens before the first affected token
   (and past any contiguous Kotlin `$` `ERROR` run) and pick the last
   restartable checkpoint at or before that index. Fall back when an
   earlier unbounded-lookahead diagnostic (`JUnterminatedTextBlock`,
   `KUnterminatedBacktickIdentifier`, or `KNewlineInBacktickIdentifier`)
   precedes the restart byte. Lex incrementally from the checkpoint's
   byte offset and saved lexer state over `&new_source[restart_byte..]`,
   recording new checkpoints every `CHECKPOINT_INTERVAL` tokens. Once
   the lexer passes `edit.new_end`, resynchronize at the first old token
   where the mapped byte offset, token boundary, and complete lexer
   state all match (for Java, matching a stored checkpoint state or a
   provably clean `INITIAL` boundary after a token without `\` or
   leading `u`; for Kotlin, advancing a lightweight token-driven state
   tracker from the nearest preceding checkpoint). Fall back to a full
   lex if resynchronization fails to converge within `256` newly lexed
   tokens or `256` displaced old tokens past the edit—both while
   scanning toward a surviving suffix and when running to EOF without
   resynchronizing.
9. **Splice and rebase**: splice prefix tokens/offsets/diagnostics
   before `restart_byte`, newly lexed middle items, and suffix items
   from the resync point onward, shifting suffix offsets, suffix
   diagnostics (including `range`, `reported_at`, `checked_at`,
   `suppression_at`, and `replacement.range`), and suffix checkpoints by
   the edit deltas while dropping checkpoints at or beyond the final
   token count (yielding an empty checkpoint slice for an empty token
   stream) and dropping rebased checkpoints closer than
   `CHECKPOINT_INTERVAL / 2` to their predecessor. Return
   `FallbackFullLex` when restarting from token `0` ran to EOF without
   splicing a suffix. A non-initial checkpoint restart
   (`restart_token_idx > 0`) that reaches EOF within the `256`-token
   budget reuses the unchanged prefix `0..restart_token_idx` and returns
   `Trivial` when non-trivia tokens (kind, length, and exact source
   bytes) and middle diagnostics match (`REQ-1653`), or
   `Replaced { old_range: restart_byte..old_len, new_range: restart_byte..new_len }`
   otherwise. When a suffix is spliced, return `Trivial` under the same
   predicate or `Replaced` with the spliced window's old and new byte
   ranges.

### Range lexing and language fallback

`token_stream_in_range(language, source, range) -> Option<LexOutput>`
validates `source.get(range)` on UTF-8 boundaries and dispatches to the
language lexer:

| `Language`                              | Result                                        |
| --------------------------------------- | --------------------------------------------- |
| `Java`                                  | `Some(lexer::java::token_stream(input))`      |
| `Kotlin`, `KotlinScript`                | `Some(lexer::kotlin::token_stream(input))`    |
| `Unknown`, `Groovy`, `Scala`, `Clojure` | `None` (no panic; triggers `FallbackFullLex`) |

## Failure paths

Malformed or incomplete source tokens produce error tokens and lexer
diagnostics without panicking; invalid, stale, overlapping, or
non-UTF-8-boundary edits fall back cleanly to a full lex of `new_source`
so the cache never retains stale tokens or diagnostics.
