---
id: SPC-0420
artifact: spec
status: live
revised: 2026-12-19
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

| Aspect         | Current state                                                                                      |
| -------------- | -------------------------------------------------------------------------------------------------- |
| Implementation | Standalone module with unit tests; unused by Salsa parse queries, `parse_java`, and `parse_kotlin` |
| Owning crate   | `vlie-parser` (`crates/vlie-parser/src/token_cache/mod.rs`)                                        |
| Related specs  | `SPC-0400` (parsing pipeline), `SPC-0410` (lexer), `SPC-0170` (subtree reparse)                    |

## Scope

`TokenCache` provides checkpointed incremental re-lexing of edited
source regions and splicing into a cached token stream. It is a pure
performance optimization: every path that cannot safely re-lex
incrementally falls back to a full re-lex (`REQ-1650`). Full-file
lexical rules belong to `SPC-0410`, the parse pipeline and Salsa queries
belong to `SPC-0400`, and CST subtree reparsing belongs to `SPC-0170`.

In the current parse pipeline, open-document incremental edits use
body-level CST subtree reparsing
(`crates/vlie-parser/src/parser/reparse.rs`) rather than `TokenCache`;
no crate or module outside `vlie_parser::token_cache` constructs or
updates a `TokenCache`.

### Design boundary and validity conditions

Short-circuiting trivia-only edits avoids full-file re-lexing when
changes touch only whitespace or comments, which alter no syntactic
structure. Retaining `TokenCache` and its trivia fast path depends on
two empirical conditions:

- Profiling shows incremental trivia detection and cache bookkeeping
  cost less than a full re-lex of a typical open file.
- Parsing remains non-incremental at the token level rather than
  adopting fully incremental parsing whose own reuse makes a separate
  token cache redundant.

## Boundary

`TokenCache`, `Edit`, `EditResult`, `CHECKPOINT_INTERVAL`, and
`token_stream_in_range` are exposed from `vlie_parser::token_cache`.

```rust
pub const CHECKPOINT_INTERVAL: usize = 128;

pub struct TokenCache {
 tokens: Vec<Token>,
 offsets: Vec<u32>, // cumulative byte offset of each token
 checkpoints: Vec<Checkpoint>, // one every CHECKPOINT_INTERVAL tokens
 language: Language,
 source: Arc<str>,
}

pub struct Edit {
 pub old_start: u32,
 pub old_end: u32,
 pub new_start: u32,
 pub new_len: u32,
}
```

`TokenCache::edit(&mut self, new_source: Arc<str>, edits: &[Edit]) -> EditResult`
returns one of four outcomes:

| `EditResult` variant                | Meaning                                                                                                                                                        |
| ----------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `Unchanged`                         | No edits were supplied                                                                                                                                         |
| `Trivial`                           | The re-lexed window has the same non-trivia tokens as before; the cache holds the new source, tokens, and offsets and no parser invalidation runs (`REQ-1653`) |
| `FallbackFullLex`                   | Incremental re-lex cannot proceed safely (string boundary, large edit, or unsupported language) (`REQ-1650`, `REQ-1651`, `REQ-1652`, `REQ-7602`)               |
| `Replaced { old_range, new_range }` | Incremental re-lex completed and returned the old and new dirty byte ranges                                                                                    |

Additional read accessors on `TokenCache`:

- `tokens(&self) -> &[Token]`, `offsets(&self) -> &[u32]`,
  `language(&self) -> Language`, `source(&self) -> &str`
- `token_at_offset(&self, offset: u32) -> Option<(usize, &Token)>` —
  binary-searches `offsets` via `partition_point` to find the token
  covering `offset`
- `token_offset(&self, idx: usize) -> u32` — returns the byte start of
  token `idx`
- `byte_range(&self) -> Range<u32>` — returns `0..total_len` across the
  cached token stream

## Behaviour

### Checkpoints

`TokenCache::new` and `rebuild_checkpoints` place one
`Checkpoint { token_index }` every `CHECKPOINT_INTERVAL` (128) tokens
(clamped to `tokens.len.max(1)`). Checkpoints store only `token_index`
and carry no lexer mode, nested brace-depth stack, or Unicode escape
state.

### Edit pipeline

`TokenCache::edit(new_source, edits)` runs the following steps in order:

1. **Empty batch**: return `EditResult::Unchanged` when `edits` is
   empty.
2. **Edit batching (`REQ-8019`)**: sort edits by `old_start` and
   coalesce entries whose old ranges touch or overlap with
   `combine_edits` (the merged edit extends `old_end`). A batch that
   does not coalesce into one edit, and a cache with no tokens, return
   `EditResult::FallbackFullLex`.
3. **String boundary guard (`REQ-1651`)**: check with
   `edit_crosses_string_boundary(dirty_range)` whether
   `dirty_range.start` or `dirty_range.end` falls inside a token for
   which `is_stateful_token` holds (`STRING_LITERAL`, `TEXT_BLOCK`,
   `STRING_TEMPLATE_START`, `STRING_TEMPLATE_END`, `STRING_REF`,
   `TEMPLATE_ENTRY_START`, `TEMPLATE_ENTRY_END`); if so, return
   `EditResult::FallbackFullLex`.
4. **Large-edit threshold (`REQ-1652`)**: locate
   `[affected_start, affected_end)` in `offsets` via `partition_point`;
   if more than one token is affected and the count exceeds
   `total_tokens / 2`, return `EditResult::FallbackFullLex`.
5. **Window re-lex (`REQ-1650`, `REQ-1653`)**: the window starts at the
   checkpoint at or before the token that precedes the edited token
   (saturating at the first token) and ends `4` tokens past the first
   token at or after `dirty_range.end`. The edit must describe
   `new_source` (old and new lengths agree with `old_end - old_start`
   and `new_len`); otherwise return `EditResult::FallbackFullLex`.
   Return `EditResult::FallbackFullLex` as well when the window or its
   re-lexed tokens contain a stateful token, when the tokens before the
   window leave a Kotlin template entry open, or when the lexer reports
   a diagnostic for the window's span in `new_source`.
6. **Resynchronization**: lex the window's span in `new_source` (new
   coordinates, including the inserted text). Unless the window reaches
   the end of the file, drop the last lexed token (the cut may truncate
   it) and require a lexed token that, with its successor, equals two
   consecutive old tokens at their offsets shifted by the edit's length
   change; the old tokens before that pair are replaced. When no pair
   matches, return `EditResult::FallbackFullLex`, so an insertion such
   as `//` that changes the lexing of the rest of the line never leaves
   a stale tail.
7. **Splice**: replace the old tokens and offsets with the lexed ones,
   shift later offsets, rebuild checkpoints, set `self.source`, and
   return `EditResult::Trivial` when the replaced and the lexed tokens
   have the same non-trivia tokens (`REQ-1653`), otherwise
   `EditResult::Replaced` with the old and new byte ranges of the
   window.

Every result other than `FallbackFullLex` leaves `self.source`,
`self.tokens`, and `self.offsets` equal to a fresh lex of `new_source`.
After `FallbackFullLex` the cache is unchanged and the caller rebuilds
it with a full lex.

### Range lexing and language fallback

`token_stream_in_range(language, source, range) -> Option<LexOutput>`
slices `&source[range]` and dispatches to the language lexer:

| `Language`                              | Result                                        |
| --------------------------------------- | --------------------------------------------- |
| `Java`                                  | `Some(lexer::java::token_stream(input))`      |
| `Kotlin`, `KotlinScript`                | `Some(lexer::kotlin::token_stream(input))`    |
| `Unknown`, `Groovy`, `Scala`, `Clojure` | `None` (no panic; triggers `FallbackFullLex`) |

Both `try_single_token_fast_path` and `incremental_relex` treat `None`
as a clean fallback to `EditResult::FallbackFullLex`, satisfying
`REQ-7602` and `REQ-1650`.

## Failure paths

Malformed or incomplete source tokens produce error nodes and recovery
diagnostics without panicking; deeply nested syntax respects parser
recursion limits and emits structured diagnostics rather than exhausting
the stack. Salsa cancellation unwinds cleanly out of parse queries
without corrupting cached syntax trees.
