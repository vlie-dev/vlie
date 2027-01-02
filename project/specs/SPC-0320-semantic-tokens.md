---
id: SPC-0320
artifact: spec
status: live
revised: 2026-12-31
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
    REQ-8547,
  ]
---

# Semantic tokens

## Status

| Field                   | Value                                                                                                                                                                                      |
| ----------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Implementation state    | **Implemented**                                                                                                                                                                            |
| Owning crates / modules | `crates/ide/vlie-ide-semantic-tokens/src/lib.rs`, `crates/app/vlie-lsp/src/semantic.rs`, `crates/app/vlie-lsp-protocol/src/registration.rs`, `crates/app/vlie-lsp-delivery/src/refresh.rs` |

The service returns no tokens at `Lexical`. Full, delta and range
requests receive lexical classification at `OpenFilesParsed`, outline
declarations at `FullyParsed` and resolved references at `FullSemantic`.
Dynamic registration occurs at `OpenFilesParsed`.

## Scope

LSP 3.18 wire definitions:
[semantic tokens](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_semanticTokens),
[workspace/semanticTokens/refresh](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#semanticTokens_refreshRequest).

This specification defines Java and Kotlin semantic highlighting: the
LSP legend (`tokenTypes` and `tokenModifiers`), lexical and semantic
classification in `vlie_ide_semantic_tokens::semantic_tokens`, and
relative 5-tuple encoding, `full/delta` diffing, `range` filtering, and
refresh triggers in `vlie_lsp::semantic`.

LSP framing belongs to `SPC-0260`, shared reference indexing
(`file_references`) belongs to `SPC-0290`, and library document
presentation belongs to `SPC-0280`.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

### Legend and LSP options

`vlie_lsp::semantic::options` advertises `"full": {"delta": true}`,
`"range": true`, and the legend from
`vlie_ide_semantic_tokens::TOKEN_TYPES` and
`vlie_ide_semantic_tokens::TOKEN_MODIFIERS`:

| Index | Token type      | Current use                                                                 | Source fact                                           |
| ----- | --------------- | --------------------------------------------------------------------------- | ----------------------------------------------------- |
| 0     | `namespace`     | Package segments and Java module declarations                               | The tree; `DefKind::Package`                          |
| 1     | `type`          | Type aliases                                                                | The outline; the resolved declaration's kind          |
| 2     | `class`         | Classes, records, objects, value classes, constructor call sites            | The outline; `TypeDecl` kind                          |
| 3     | `enum`          | Enum classes                                                                | The outline; `TypeDecl` kind                          |
| 4     | `interface`     | Interfaces and Kotlin `fun interface`                                       | The outline; `TypeDecl` kind                          |
| 5     | `typeParameter` | Type parameter declarations and matching single-segment type references     | The tree; `DefKind::TypeParam`                        |
| 6     | `parameter`     | Method, function and lambda parameters                                      | The tree; the body's binding                          |
| 7     | `variable`      | Local variables, Kotlin `for` loop variables, destructured locals           | The tree; the body's binding                          |
| 8     | `property`      | Java fields and Kotlin properties                                           | The outline; the member's kind                        |
| 9     | `enumMember`    | Enum constants and entries                                                  | The outline; the member's kind                        |
| 10    | `function`      | Top-level and local Kotlin functions                                        | The member of a file facade; a local function binding |
| 11    | `method`        | Instance and static methods, constructor declarations                       | The outline; the member's kind                        |
| 12    | `keyword`       | Keywords, `true`/`false`/`null`, Kotlin modifier-list identifiers           | The tree                                              |
| 13    | `comment`       | Line, block and doc comments                                                | The tree                                              |
| 14    | `string`        | String, character and string-template literal tokens                        | The tree                                              |
| 15    | `number`        | Numeric literals                                                            | The tree                                              |
| 16    | `operator`      | The operators of Kotlin calls by convention                                 | An operator reference of `file_references`            |
| 17    | `decorator`     | Annotation `@` tokens, annotation names, annotation declarations            | The tree; `TypeDecl` kind                             |
| 18    | `label`         | Java statement labels and Kotlin labels (`loop@`, `break@loop`, `REQ-9879`) | The tree                                              |

| Bit | Modifier         | Current use                                                                                                                                                                  | Source fact                                                       |
| --- | ---------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------- |
| 0   | `declaration`    | Declaration sites                                                                                                                                                            | The outline, the body's bindings, the tree                        |
| 1   | `definition`     | A declaration that is its definition too: every one but an abstract, interface, `native`, `external` or `expect` function or property without a body, value or accessor body | The declaration's syntax                                          |
| 2   | `readonly`       | `final` and `const` fields, `val` properties and locals, enum constants, final or effectively final Java locals and parameters, Kotlin parameters                            | The member or binding declaration; `not_effectively_final_locals` |
| 3   | `static`         | `static` members, `object` and companion types and members, top-level Kotlin declarations, enum constants                                                                    | The member's modifiers and its owner's kind                       |
| 4   | `deprecated`     | Types and members annotated `@Deprecated`, at declarations and references                                                                                                    | The declaration's annotations                                     |
| 5   | `abstract`       | `abstract` and `sealed` types, `abstract` members                                                                                                                            | The declaration's modifiers                                       |
| 6   | `async`          | Kotlin `suspend` functions                                                                                                                                                   | The declaration's modifiers                                       |
| 7   | `modification`   | Writes                                                                                                                                                                       | `ReferenceKind::Write`                                            |
| 8   | `documentation`  | Doc comments                                                                                                                                                                 | `DOC_COMMENT` tokens                                              |
| 9   | `defaultLibrary` | Non-source declarations in `java.*`, `javax.*` or `kotlin.*`                                                                                                                 | The declaration's origin and package                              |
| 10  | `smartCast`      | A Kotlin use that a smart cast narrows (`REQ-9946`)                                                                                                                          | `InferenceResult::smart_casts`                                    |
| 11  | `mutable`        | A Kotlin `var` (local or property), a Java local or parameter that is reassigned, at declarations and uses (`REQ-9946`)                                                      | The declaration; `not_effectively_final_locals`                   |
| 12  | `extension`      | A Kotlin extension function or property                                                                                                                                      | The declaration's receiver type                                   |
| 13  | `nullable`       | A Kotlin use whose value, or whose call's result, has a nullable type where it stands                                                                                        | The inferred expression type                                      |
| 14  | `platformType`   | A Kotlin use whose value, or whose call's result, has a Java platform type                                                                                                   | The inferred expression type                                      |

### Two-pass classification pipeline

```mermaid
flowchart TD
 DOC["SyntaxDocument (Workspace or Library)"] --> LEX["Pass 1: lexical over CST tokens"]
 LEX --> LIB{"Library document?"}
 LIB -- "yes" --> OUTL["document_symbols outline (DECLARATION, DEFINITION, DEPRECATED)"]
 LIB -- "workspace below FullyParsed" --> SORT
 LIB -- "workspace at FullyParsed or above" --> SYM["Pass 2a: file_symbols outline (DECLARATION, DEFINITION, DEPRECATED, def_class modifiers)"]
 SYM -- "FullyParsed" --> SORT
 SYM -- "FullSemantic" --> REF["Pass 2b: file_references + def_class, locals, operators, smart casts, nullness"]
 OUTL --> SORT["Sort by range + dedup overlapping ranges"]
 REF --> SORT
 SORT --> ENC["vlie-lsp: encode 5-tuples / range split / SemanticCache delta"]
```

`vlie_ide_semantic_tokens::semantic_tokens(db, document, within)` is a
plain (non-Salsa) function returning non-overlapping
`Vec<SemanticToken>` in source order: those that overlap `within`, or
all of them. A token overlaps when it shares text with `within`, and it
is returned whole, so the result for a range equals the full result
restricted to such tokens, and an empty range gets none. The passes
cover the whole tokens at the range's edges and the result is filtered
after ordering, so a short template entry, `"$name"`, splits the same
way as in a full result. For a range, the lexical pass walks only the
CST subtrees that share text with it, the outline overlays only the
declarations whose selection range does, `def_class` runs only for
symbols with a reference range that does and for the functions an
operator calls, because a closing bracket is written outside the range
its call is recorded at, and the finality query runs only for bodies
with a local named there, so a range request builds no control-flow
graph for any other body. `file_symbols`, `file_references` and a
library document's `document_symbols` outline still cover the whole
file, so Salsa dependencies are the same with and without a range.
Splitting lexical CST classification from the semantic overlay enables
progressive highlighting as soon as `full_cst` exists while letting
resolved semantic facts refine identifiers after indexing.

1. **Pass 1 — Lexical (`lexical`)**: walks every token in
   `document.root(db)` (with `within`, every token that overlaps it)
   from the CST alone (`REQ-1384`). Classifies comments (doc comments
   with `DOCUMENTATION`), numeric literals, string/char/template
   literals, keywords (`bool`/`null` literals and `KT_MODIFIER_LIST`
   identifiers included), each annotation's own `@` and names
   (`Decorator`), Java/Kotlin labels (`Label`, `REQ-9879`), including
   labels inside annotation argument expressions, package segments
   (`Namespace`), type parameter declarations and matching
   single-segment type references (`TypeParameter`), parameters
   (`Parameter`), including plain Kotlin primary constructor parameters;
   Kotlin primary constructor `val` and `var` declarations are
   properties with `READONLY` and `MUTABLE` respectively, including
   body-local classes omitted by the outline. Kotlin `for`-loop
   variables (`Variable` + `READONLY`), Kotlin local `val`/`var`, the
   subject of a `when` and destructured locals (`Variable`, + `READONLY`
   for `val`), Java local `DECLARATOR` names (`Variable`), and Java
   constructor names (`Method`, + `DEPRECATED` when annotated so), which
   no later pass classifies in a workspace file. Each of these
   declarations also takes `DECLARATION` and `DEFINITION`. Annotation
   argument labels and unresolved values do not inherit the annotation
   name class. A contextual keyword outside a modifier list, such as
   Java's `record` or Kotlin's `import`, has no token.
2. **Library documents**: `SyntaxDocument::Library` skips body analysis,
   overlays outline declarations from `document_symbols(db, document)`
   with `DECLARATION`, `DEFINITION` where the declaration has its body,
   and `DEPRECATED` when flagged, and returns the sorted tokens. A
   Kotlin constructor has no name of its own and gets no token. A
   declaration whose name isn't written is not in the outline
   (`SPC-0270`), so no token spans one.
3. **Pass 2 — Semantic (workspace files)**:

- **Outline declarations**: at `FullyParsed` and above, overlays
  `file_symbols(db, file)` with `symbol_class(symbol.kind)`,
  `DECLARATION`, `DEFINITION` where the declaration has its body, and
  `DEPRECATED`. Each declared name then takes the modifiers `def_class`
  gives its uses (`declarations::modifiers`, which finds every name in
  one walk, `declared_names`), each declarator of a Java field among
  them. A module's dotted name is one name of the outline and gives a
  token for each of its segments, so a comment or line break between two
  segments keeps its own token and no token covers more than one line.
  `DEFINITION` and `async` read the declaration's own modifier keywords,
  not an annotation's arguments. A script has no file facade, so its
  top-level declarations take `readonly`, `mutable`, `async` and
  `extension` from what they write, and a use of one is not classified.
  Names in a script's top-level statements are not resolved
  (`SPC-0215`). A library document's outline carries `DECLARATION`,
  `DEFINITION` and `DEPRECATED` only.
- **Locals (`REQ-9943`, `REQ-9946`)**: at `FullSemantic`,
  `locals::declarations` walks every body of the file and gives each
  named local's declaration (locals of a declarator, parameters, lambda
  parameters, `for` variables, `catch`, resource and pattern variables,
  Kotlin local functions) `DECLARATION`, `DEFINITION` and what its uses
  carry. A local is `readonly` or else `mutable`: a Kotlin one as it is
  declared, a Java one when it is declared `final` or is effectively
  final (JLS 4.12.4), which
  `vlie_cfg_queries::not_effectively_final_locals(db, body_owner)`
  (`SPC-0620`) decides. A local function takes `async` and `extension`
  as it writes them. A record component's name keeps its property class.
  A Kotlin use whose binding names no syntax node gets no semantic
  class.
- **Resolved references**: at `FullSemantic`, iterates
  `file_references(db, file)` (`SPC-0290`) and classifies each resolved
  `DefKind` via `def_class`, including `DefKind::Package` as
  `Namespace`, and adds `MODIFICATION` on writes. Members of local and
  anonymous classes read their HIR body declarations and use the same
  modifier rules as members of file-level classes, including enum
  constants. A local generic class type parameter that shadows an outer
  type is classified as `TypeParameter`. A reference range without
  `DECLARATION` overwrites its lexical token (`REQ-1382`). Unresolved
  identifiers keep their lexical classification or emit no token
  (`REQ-8809`). A resolved name in a short template entry, `"$name"`, is
  classified like any other use, and the lexical `string` token keeps
  the `$` before it. A Kotlin expression, annotation, type or import
  name that names a `typealias` (`DefKind::TypeAlias`) is a `type`, with
  only the `DEPRECATED` of the type it stands for. Constructing a
  `@Deprecated` class is `deprecated`, as naming the class is. A name of
  several declarations, as an import of a class and a function or of
  overloads is, takes the first of their types in the legend's order and
  the modifiers that all declarations of that type have, with
  `MODIFICATION` when any use of it writes, so the result does not
  depend on the order the index lists symbols in.
- **Operators**: a `ReferenceKind::Operator` reference classifies what
  the source writes to call the function as `operator`, with the
  function's modifiers: the operator token (`+`, `in`, `..`, `+=`), both
  brackets of an index, or the parentheses of a call that calls a
  value's `invoke`. A name there keeps its own class. An operator of a
  primitive that calls no function, and every Java operator, has no
  token. Where two functions are called at the same brackets, as
  `a[0] += 1` calls `get` and `set`, the token carries the modifiers of
  both.
- **Smart casts**: at `FullSemantic`, adds `SMART_CAST` at each range in
  `FileReferences::smart_casts`, which `file_references` reads from
  `InferenceResult::smart_casts` (`SPC-0560`), so tokens and diagnostics
  share one flow analysis. The implicit `it` names no symbol, so a
  narrowed one is emitted as a `readonly` `parameter`; one that isn't
  narrowed has no token. A call of a local value, `g()`, is a use of the
  local and takes its modifiers.
- **Nullness**: `FileReferences::nullness` holds, for each Kotlin name
  of a local, field, property or function, whether the type inference
  gave its expression is nullable or a platform type; the pass adds
  `NULLABLE` or `PLATFORM_TYPE`. The callee of a call of a value has
  neither, and Java files have neither.

1. **Ordering**: sorts by `(range.start, range.end)` and deduplicates
   any token contained inside an earlier range so emitted ranges never
   overlap.

### LSP encoding, delta caching, range splitting, and refresh

- **Registration (`crates/app/vlie-lsp-protocol/src/registration.rs`)**:
  `textDocument/semanticTokens` registers dynamically at
  `OpenFilesParsed` with full, delta, and range support. An explicit
  `textDocument.semanticTokens.formats` list without `relative` leaves
  the provider unregistered, suppresses semantic refresh requests, and
  makes all three semantic token requests fail with `RequestFailed`. A
  client that omits the capability keeps the legacy relative provider.
- **Computation time (`REQ-8385`)**: after each
  `textDocument/semanticTokens/full` answer is computed, the server logs
  `semantic tokens <result_id> computed in <n> us` at `debug` under the
  target `vlie_lsp::semantic`. The time covers classification and
  encoding, not the wait for the request or the protocol.
- **Relative 5-tuple encoding (`crates/app/vlie-lsp/src/semantic.rs`)**:
  converts each token into
  `[deltaLine, deltaStartChar, length, tokenType, tokenModifiers]` in
  the negotiated position encoding, each `length` being the code units
  of the token's own text, line breaks included. Multi-line tokens are
  split at LF, CRLF or bare CR breaks (`text.line_pieces`), excluding
  the break itself, unless the client negotiates `multilineTokenSupport`
  and the token lies completely inside the requested range.
- **Range requests (`textDocument/semanticTokens/range`)**: asks the
  service for the tokens that overlap the requested range, splits tokens
  that cross the requested range boundary into per-line pieces, and
  returns pieces intersecting the requested range, including ones only
  partly overlapping its boundary (`REQ-8546`).
- **Delta caching (`textDocument/semanticTokens/full/delta`,
  `REQ-8387`)**: `ServerState.semantic` (`SemanticCache`, kept outside
  Salsa) retains the single last `full` or `full/delta`
  `(result_id, Arc<[u32]>)` entry per document URI (library URIs with
  either spelling of the empty authority share an entry). It evicts
  oldest results until at most 128 documents and 4,000,000 encoded
  integers remain. An individual result larger than that bound is
  returned without retaining it. Closing a document forgets its result.
  A delta request shares the retained array without copying it under the
  mutex. `edit` computes an O(n) longest common prefix and suffix over
  whole 5-number groups and returns either no edits (when unchanged) or
  one middle `SemanticTokensEdit`. Vlie uses this single-span diff
  rather than a Myers/patience diff or resending full arrays because
  most edits modify a single contiguous region (such as one function
  body), for which one middle edit is optimal and simple, accepting
  larger single-edit payloads on scattered edits (such as a rename or
  type change reclassifying identifiers across a file). An unknown or
  stale `previous_result_id` returns a full `SemanticTokens` payload.
- **Refresh (`crates/app/vlie-lsp-delivery/src/refresh.rs`)**: sends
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
