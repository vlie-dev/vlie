---
id: SPC-0320
artifact: spec
status: live
revised: 2026-12-24
states:
  [
    REQ-1380,
    REQ-1381,
    REQ-1382,
    REQ-1383,
    REQ-1384,
    REQ-8385,
    REQ-8387,
    REQ-8809,
    REQ-9879,
    REQ-9943,
    REQ-9946,
    REQ-8546,
  ]
---

# Semantic tokens

## Status

| Field                   | Value                                                                                                                                                    |
| ----------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state    | **Implemented**                                                                                                                                          |
| Owning crates / modules | `crates/vlie-service/src/semantic_tokens.rs`, `crates/vlie-lsp/src/semantic.rs`, `crates/vlie-lsp/src/registration.rs`, `crates/vlie-lsp/src/refresh.rs` |

The service returns no tokens at `Lexical`. Full, delta and range
requests receive lexical classification at `OpenFilesParsed`, outline
declarations at `FullyParsed` and resolved references at `FullSemantic`.
Dynamic registration occurs at `OpenFilesParsed`.

## Scope

This specification defines Java and Kotlin semantic highlighting: the
LSP legend (`tokenTypes` and `tokenModifiers`), lexical and semantic
classification in `vlie_service::semantic_tokens`, and relative 5-tuple
encoding, `full/delta` diffing, `range` filtering, and refresh triggers
in `vlie_lsp::semantic`.

LSP framing belongs to `SPC-0260`, shared reference indexing
(`file_references`) belongs to `SPC-0290`, and library document
presentation belongs to `SPC-0280`.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `crates/vlie-testsuite/tests/layers.rs`.

## Behaviour

### Legend and LSP options

`vlie_lsp::semantic::options` advertises `"full": {"delta": true}`,
`"range": true`, and the legend from `vlie_service::TOKEN_TYPES` and
`vlie_service::TOKEN_MODIFIERS`:

| Index | Token type      | Current use                                                                 |
| ----- | --------------- | --------------------------------------------------------------------------- |
| 0     | `namespace`     | Package segments and Java module declarations                               |
| 1     | `type`          | Type aliases and fallback types                                             |
| 2     | `class`         | Classes, records, objects, value classes, constructor call sites            |
| 3     | `enum`          | Enum classes                                                                |
| 4     | `interface`     | Interfaces and Kotlin `fun interface`                                       |
| 5     | `typeParameter` | Type parameter declarations and matching single-segment type references     |
| 6     | `parameter`     | Method, function, and lambda parameters                                     |
| 7     | `variable`      | Local variables, Kotlin `for` loop variables, destructured locals           |
| 8     | `property`      | Java fields and Kotlin properties                                           |
| 9     | `enumMember`    | Enum constants / entries                                                    |
| 10    | `function`      | Top-level Kotlin functions (`is_kotlin_file_facade`)                        |
| 11    | `method`        | Instance/static methods and constructor declarations                        |
| 12    | `keyword`       | Keywords, `true`/`false`/`null`, Kotlin modifier-list identifiers           |
| 13    | `comment`       | Line, block, and doc comments                                               |
| 14    | `string`        | String, character, and string-template literal tokens                       |
| 15    | `number`        | Numeric literals                                                            |
| 16    | `operator`      | Declared in legend; not emitted                                             |
| 17    | `decorator`     | Annotation `@` tokens, annotation names, annotation declarations            |
| 18    | `label`         | Java statement labels and Kotlin labels (`loop@`, `break@loop`, `REQ-9879`) |

| Bit | Modifier         | Current use                                                                                                                                                                |
| --- | ---------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0   | `declaration`    | Declaration sites (outline symbols, parameters, locals, type parameters)                                                                                                   |
| 1   | `definition`     | Declared in legend; not emitted                                                                                                                                            |
| 2   | `readonly`       | `final` / `const` fields, non-`var` properties, enum constants, Java `final` or effectively final locals/parameters, Kotlin `val` / `for`-loop / destructured `val` locals |
| 3   | `static`         | `static` members, `object`/`companion object` types and their members, enum constants                                                                                      |
| 4   | `deprecated`     | Declarations and member references annotated `@Deprecated`                                                                                                                 |
| 5   | `abstract`       | `abstract` / `sealed` types and `abstract` members at reference sites                                                                                                      |
| 6   | `async`          | Kotlin `suspend` functions at reference sites                                                                                                                              |
| 7   | `modification`   | Write references (`ReferenceKind::Write` from `file_references`)                                                                                                           |
| 8   | `documentation`  | `DOC_COMMENT` tokens                                                                                                                                                       |
| 9   | `defaultLibrary` | Non-source declarations in `java.*`, `javax.*`, or `kotlin.*` packages                                                                                                     |
| 10  | `smartCast`      | A Kotlin name use that a smart cast narrows at that use (`REQ-9946`)                                                                                                       |
| 11  | `mutable`        | Uses of a Kotlin `var` local (`REQ-9946`)                                                                                                                                  |

### Two-pass classification pipeline

```mermaid
flowchart TD
 DOC["SyntaxDocument (Workspace or Library)"] --> LEX["Pass 1: lexical over CST tokens"]
 LEX --> LIB{"Library document?"}
 LIB -- "yes" --> OUTL["document_symbols outline (DECLARATION + DEPRECATED)"]
 LIB -- "workspace below FullyParsed" --> SORT
 LIB -- "workspace at FullyParsed or above" --> SYM["Pass 2a: file_symbols outline (DECLARATION + DEPRECATED)"]
 SYM -- "FullyParsed" --> SORT
 SYM -- "FullSemantic" --> REF["Pass 2b: file_references + def_class (adds MODIFICATION on writes)"]
 OUTL --> SORT["Sort by range + dedup overlapping ranges"]
 REF --> SORT
 SORT --> ENC["vlie-lsp: encode 5-tuples / range split / SemanticCache delta"]
```

`vlie_service::semantic_tokens(db, document, within)` is a plain
(non-Salsa) function returning non-overlapping `Vec<SemanticToken>` in
source order: those that overlap `within`, or all of them. A token
overlaps when it shares text with `within`, and it is returned whole, so
the result for a range equals the full result restricted to such tokens,
and an empty range gets none. The passes cover the whole tokens at the
range's edges and the result is filtered after ordering, so a short
template entry, `"$name"`, splits the same way as in a full result. For
a range, the lexical pass walks only the CST subtrees that share text
with it, the outline overlays only the declarations whose selection
range does, `def_class` runs only for symbols with a reference range
that does, and the finality query runs only for bodies with a local
named there, so a range request builds no control-flow graph for any
other body. `file_symbols`, `file_references` and a library document's
`document_symbols` outline still cover the whole file, so Salsa
dependencies are the same with and without a range. Splitting lexical
CST classification from the semantic overlay enables progressive
highlighting as soon as `full_cst` exists while letting resolved
semantic facts refine identifiers after indexing.

1. **Pass 1 — Lexical (`lexical`)**: walks every token in
   `document.root(db)` (with `within`, every token that overlaps it)
   from the CST alone (`REQ-1384`). Classifies comments (doc comments
   with `DOCUMENTATION`), numeric literals, string/char/template
   literals, keywords (`bool`/`null` literals and `KT_MODIFIER_LIST`
   identifiers included), annotation `@` and names (`Decorator`),
   Java/Kotlin labels (`Label`, `REQ-9879`), package segments
   (`Namespace`), type parameter declarations and matching
   single-segment type references (`TypeParameter`), parameters
   (`Parameter`), Kotlin `for`-loop variables (`Variable` +
   `DECLARATION | READONLY`), Kotlin local `val`/`var` and destructured
   locals (`Variable` + `DECLARATION` + `READONLY` for `val`), and Java
   local `DECLARATOR` names (`Variable` + `DECLARATION`).
2. **Library documents**: `SyntaxDocument::Library` skips body analysis,
   overlays outline declarations from `document_symbols(db, document)`
   with `DECLARATION` (and `DEPRECATED` when flagged), and returns the
   sorted tokens.
3. **Pass 2 — Semantic (workspace files)**:

- **Outline declarations**: at `FullyParsed` and above, overlays
  `file_symbols(db, file)` with `symbol_class(symbol.kind)`,
  `DECLARATION`, and `DEPRECATED`.
- **Java local readonly (`REQ-9943`)**: a Java local or parameter is
  `readonly` when it is declared `final` (a multi-`catch` parameter is
  implicitly) or is effectively final (JLS 4.12.4).
  `vlie_cfg::not_effectively_final_locals(db, body_owner)` (`SPC-0620`)
  decides the latter: a write in the body, in a lambda or in a class
  declared in it counts. The capture diagnostics read the same judgement
  (`SPC-0620`). At `FullSemantic`, `locals::declarations` walks every
  body of the file and gives each named local's declaration (locals of a
  single or multiple declarator, parameters, lambda parameters,
  `for`-each, `catch`, resource and pattern variables) `DECLARATION`,
  plus `READONLY` when it qualifies, and `def_class` gives each use the
  same `READONLY`. A record component's name keeps its property class.
  Below `FullSemantic` a Java local or parameter carries no `readonly`.
  A Kotlin local is `readonly` when it is declared so, and a Kotlin use
  whose binding names no syntax node, such as a destructured lambda
  parameter's, gets no semantic class.
- **Resolved references**: at `FullSemantic`, iterates
  `file_references(db, file)` (`SPC-0290`) and classifies each resolved
  `DefKind` via `def_class`, including `DefKind::Package` as
  `Namespace`. It applies `DEFAULT_LIBRARY`, `STATIC`, `ABSTRACT`,
  `DEPRECATED`, `ASYNC`, and `READONLY` where applicable and adds
  `MODIFICATION` on writes. A reference range without `DECLARATION`
  overwrites its lexical token (`REQ-1382`). A `ReferenceKind::Operator`
  reference is skipped, so an operator keeps its lexical classification.
  Unresolved identifiers keep their lexical classification or emit no
  token (`REQ-8809`). A Kotlin `var` local also takes `MUTABLE` (a
  parameter does not).
- **Smart casts**: at `FullSemantic`, adds `SMART_CAST` at each range in
  `FileReferences::smart_casts`, which `file_references` reads from
  `InferenceResult::smart_casts` (`SPC-0560`), so tokens and diagnostics
  share one flow analysis. The implicit `it` names no symbol, so a
  narrowed one is emitted as a `readonly` `parameter`; one that isn't
  narrowed has no token. A call of a local value, `g()`, is a use of the
  local and takes its modifiers; a call of a local function is a
  `function` with neither. A resolved name in a short template entry,
  `"$name"`, is classified like any other use, and the lexical `string`
  token keeps the `$` before it.

1. **Ordering**: sorts by `(range.start, range.end)` and deduplicates
   any token contained inside an earlier range so emitted ranges never
   overlap.

### LSP encoding, delta caching, range splitting, and refresh

- **Registration (`crates/vlie-lsp/src/registration.rs`)**:
  `textDocument/semanticTokens` registers dynamically at
  `OpenFilesParsed` with full, delta, and range support.
- **Computation time (`REQ-8385`)**: after each
  `textDocument/semanticTokens/full` answer is computed, the server logs
  `semantic tokens <result_id> computed in <n> us` at `debug` under the
  target `vlie_lsp::semantic`. The time covers classification and
  encoding, not the wait for the request or the protocol.
- **Relative 5-tuple encoding (`crates/vlie-lsp/src/semantic.rs`)**:
  converts each token into
  `[deltaLine, deltaStartChar, length, tokenType, tokenModifiers]` in
  the negotiated position encoding. Multi-line tokens are split at line
  breaks (`text.line_pieces`) unless the client negotiates
  `multilineTokenSupport` and the token lies completely inside the
  requested range.
- **Range requests (`textDocument/semanticTokens/range`)**: asks the
  service for the tokens that overlap the requested range, splits tokens
  that cross the requested range boundary into per-line pieces, and
  returns only pieces wholly inside the requested range (`REQ-8546`).
- **Delta caching (`textDocument/semanticTokens/full/delta`,
  `REQ-8387`)**: `ServerState.semantic` (`SemanticCache`, kept outside
  Salsa) retains only the single last `full` or `full/delta`
  `(result_id, Vec<u32>)` entry per open document until replaced or
  evicted on `didClose` (`crates/vlie-lsp/src/document.rs:329`). `edit`
  computes an O(n) longest common prefix and suffix over whole 5-number
  groups and returns either no edits (when unchanged) or one middle
  `SemanticTokensEdit`. Vlie uses this single-span diff rather than a
  Myers/patience diff or resending full arrays because most edits modify
  a single contiguous region (such as one function body), for which one
  middle edit is optimal and simple, accepting larger single-edit
  payloads on scattered edits (such as a rename or type change
  reclassifying identifiers across a file). An unknown or stale
  `previous_result_id` returns a full `SemanticTokens` payload.
- **Refresh (`crates/vlie-lsp/src/refresh.rs`)**: sends
  `workspace/semanticTokens/refresh` (coalesced over 50 ms) on
  `Cause::LevelReached`, `Indexed`, `ConfigurationChanged`,
  `FilesChanged`, and `DeclarationsChanged` when the client declares
  `workspace.semanticTokens.refreshSupport` (`REQ-1383`).

## Failure paths

- Target latency budgets for a 1,000-line file are 30 ms p95 cold full
  semantic (`REQ-1380`), 5 ms p95 cached delta (`REQ-1381`), and a
  tighter 20 ms full-file goal (`REQ-8385`). `bench lsp` (`SPC-0830`)
  measures all three: the 30 ms and 5 ms budgets as latencies over the
  protocol, and the 20 ms goal as the time the computation alone takes.
  Nightly CI gates all three on the measured corpus document.
- Unresolved identifiers retain their lexical token (or emit none)
  without failing the request (`REQ-8809`).
