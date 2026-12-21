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

| Aspect         | Current state                                                                                                           |
| -------------- | ----------------------------------------------------------------------------------------------------------------------- |
| Implementation | Standalone module with unit tests; unused by Salsa parse queries, `parse_java`, and `parse_kotlin`                      |
| Owning crate   | `vlie-parser` (`crates/vlie-parser/src/token_cache/mod.rs`)                                                             |
| Related specs  | `SPC-0400` (parsing pipeline), `SPC-0410` (lexer), `SPC-0170` (subtree reparse)                                         |
| Open issues    | #1079 (trivia-only edit short-circuiting), #1042 (body-level CST subtree reparse in `parser/reparse.rs` for open edits) |

## Scope

`TokenCache` provides checkpointed incremental re-lexing of edited source regions and splicing into a cached token stream. It is a pure performance optimization: every path that cannot safely re-lex incrementally falls back to a full re-lex (`REQ-1650`). Full-file lexical rules belong to `SPC-0410`, the parse pipeline and Salsa queries belong to `SPC-0400`, and CST subtree reparsing belongs to `SPC-0170`.

In the current parse pipeline, open-document incremental edits use body-level CST subtree reparsing (`crates/vlie-parser/src/parser/reparse.rs`) rather than `TokenCache`; no crate or module outside `vlie_parser::token_cache` constructs or updates a `TokenCache`.

### Design boundary and validity conditions

Short-circuiting trivia-only edits avoids full-file re-lexing when changes touch only whitespace or comments, which alter no syntactic structure (#1079). Retaining `TokenCache` and its trivia fast path depends on two empirical conditions:

- Profiling shows incremental trivia detection and cache bookkeeping cost less than a full re-lex of a typical open file.
- Parsing remains non-incremental at the token level rather than adopting fully incremental parsing whose own reuse makes a separate token cache redundant.

## Boundary

`TokenCache`, `Edit`, `EditResult`, `CHECKPOINT_INTERVAL`, and `token_stream_in_range` are exposed from `vlie_parser::token_cache`.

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

`TokenCache::edit(&mut self, new_source: Arc<str>, edits: &[Edit]) -> EditResult` returns one of four outcomes:

| `EditResult` variant                | Meaning                                                                                                                                          |
| ----------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ |
| `Unchanged`                         | No edits were supplied                                                                                                                           |
| `Trivial`                           | Affected cached tokens are all trivia; no re-lex or parser invalidation runs (`REQ-1653`)                                                        |
| `FallbackFullLex`                   | Incremental re-lex cannot proceed safely (string boundary, large edit, or unsupported language) (`REQ-1650`, `REQ-1651`, `REQ-1652`, `REQ-7602`) |
| `Replaced { old_range, new_range }` | Incremental re-lex completed and returned the old and new dirty byte ranges                                                                      |

Additional read accessors on `TokenCache`:

- `tokens(&self) -> &[Token]`, `offsets(&self) -> &[u32]`, `language(&self) -> Language`, `source(&self) -> &str`
- `token_at_offset(&self, offset: u32) -> Option<(usize, &Token)>` — binary-searches `offsets` via `partition_point` to find the token covering `offset`
- `token_offset(&self, idx: usize) -> u32` — returns the byte start of token `idx`
- `byte_range(&self) -> Range<u32>` — returns `0..total_len` across the cached token stream

## Behaviour

### Checkpoints

`TokenCache::new` and `rebuild_checkpoints` place one `Checkpoint { token_index }` every `CHECKPOINT_INTERVAL` (128) tokens (clamped to `tokens.len.max(1)`). Checkpoints store only `token_index` and carry no lexer mode, nested brace-depth stack, or Unicode escape state.

### Edit pipeline

`TokenCache::edit(new_source, edits)` runs the following steps in order:

1. **Empty batch**: return `EditResult::Unchanged` when `edits` is empty.
2. **Edit batching (`REQ-8019`)**: sort edits by `old_start`, coalesce entries with `combine_edits`, and compute `dirty_range` as `first.old_start..last.old_end` so a batch for one file runs a single re-lex pass.
3. **Affected token window**: locate `[affected_start, affected_end)` in `offsets` via `partition_point` (`o < dirty_range.start` and `o < dirty_range.end`, clamped to `tokens.len`).
4. **Trivia short-circuit (`REQ-1653`)**: inspect `self.tokens[affected_start..affected_end]` with `is_trivia_only_change`; when every token in that slice is trivia, return `EditResult::Trivial` immediately without mutating `self.source`, `self.tokens`, or `self.offsets`.
5. **String boundary guard (`REQ-1651`)**: check with `edit_crosses_string_boundary(dirty_range)` whether `dirty_range.start` or `dirty_range.end` falls inside a token whose kind is `STRING_LITERAL`, `TEXT_BLOCK`, `STRING_TEMPLATE_START`, `STRING_TEMPLATE_END`, `STRING_REF`, `TEMPLATE_ENTRY_START`, or `TEMPLATE_ENTRY_END`; if so, return `EditResult::FallbackFullLex`.
6. **Large-edit threshold (`REQ-1652`)**: if `affected_end.saturating_sub(affected_start) > total_tokens / 2`, return `EditResult::FallbackFullLex`.
7. **Single-token fast path**: if `dirty_range` lies inside one cached token (`dirty_range.start >= token_start && dirty_range.end <= token_end`), call `token_stream_in_range` on `dirty_range`; if that yields a single token of the same `SyntaxKind`, update that token in place, shift offsets by the length delta, and return `EditResult::Replaced`. If the slice is empty and the cached and lexed tokens are trivia, return `EditResult::Trivial`.
8. **Checkpointed incremental re-lex**: find the nearest checkpoint at or before the token index for `dirty_range.start`, call `token_stream_in_range` on `new_dirty_start..(new_dirty_start + dirty_range.len)`, scan with `find_resync_point` for the first `SyntaxKind` mismatch, splice prefix, re-lexed, remaining, and suffix tokens into `self.tokens` and `self.offsets`, rebuild checkpoints, update `self.source` when returning `EditResult::Replaced`, and return `EditResult::Replaced`.

### Range lexing and language fallback

`token_stream_in_range(language, source, range) -> Option<LexOutput>` slices `&source[range]` and dispatches to the language lexer:

| `Language`                              | Result                                        |
| --------------------------------------- | --------------------------------------------- |
| `Java`                                  | `Some(lexer::java::token_stream(input))`      |
| `Kotlin`, `KotlinScript`                | `Some(lexer::kotlin::token_stream(input))`    |
| `Unknown`, `Groovy`, `Scala`, `Clojure` | `None` (no panic; triggers `FallbackFullLex`) |

Both `try_single_token_fast_path` and `incremental_relex` treat `None` as a clean fallback to `EditResult::FallbackFullLex`, satisfying `REQ-7602` and `REQ-1650`.

## Failure paths

Malformed or incomplete source tokens produce error nodes and recovery diagnostics without panicking; deeply nested syntax respects parser recursion limits and emits structured diagnostics rather than exhausting the stack. Salsa cancellation unwinds cleanly out of parse queries without corrupting cached syntax trees.
