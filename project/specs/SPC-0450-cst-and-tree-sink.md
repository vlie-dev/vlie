---
id: SPC-0450
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-1770,
    REQ-1771,
    REQ-1772,
    REQ-1773,
    REQ-1774,
    REQ-1775,
    REQ-1776,
    REQ-1777,
    REQ-1778,
    REQ-1779,
    REQ-1780,
    REQ-1781,
    REQ-8002,
    REQ-8053,
    REQ-8054,
    REQ-8128,
    REQ-8129,
    REQ-8130,
    REQ-8131,
    REQ-8132,
    REQ-9008,
  ]
---

# TreeSink and the lossless Rowan CST

## Status

| Aspect         | Current state                                                                                                                                                                                                                                               |
| -------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation | `TreeSink`, lossless green/red Rowan CST, hex-aligned `SyntaxKind`, identifier model, auxiliary nodes, and diet CST stubs are implemented; only Kotlin `const val` initializers parse in full in diet mode, and Kotlin scripts parse under `KT_SOURCE_FILE` |
| Owning crates  | `vlie-syntax` (`parser/tree_sink.rs`, `parser/mod.rs`), `vlie-syntax-kind` (`syntax_kind/mod.rs`, `syntax_kind/kind_impl.rs`)                                                                                                                               |
| Related specs  | `SPC-0120` (Salsa database), `SPC-0190` (pipeline invariants), `SPC-0340` (formatter), `SPC-0350` (refactoring), `SPC-0400` (parsing pipeline), `SPC-0430` (parser), `SPC-0440` (parser error recovery), `SPC-0470` (parse queries), `SPC-0480` (typed AST) |

## Scope

This specification defines `TreeSink`—the pass that converts flat parser
events and raw lexer tokens into an immutable Rowan green tree—and the
structure of Vlie's lossless CST: green/red tree conventions,
`SyntaxKind` numbering, the identifier model, auxiliary nodes, omitted
kinds, and diet-mode stubbing. Grammar rules belong to `SPC-0430`,
generated typed wrappers belong to `SPC-0480`, and Salsa parse queries
belong to `SPC-0470`.

## Boundary

`TreeSink<'t>` (`crates/syntax/vlie-syntax/src/parser/tree_sink.rs`)
consumes the parser's `Vec<Event>`, a `TokenSource<'t>`, and the
original `&'t str`:

```rust
pub(crate) struct TreeSink<'t> {
 source: TokenSource<'t>,
 text: &'t str,
 events: Vec<Event>,
 children: Vec<GreenElement>,
 parents: Vec<Option<(rowan::SyntaxKind, usize)>>,
 open: usize,
 height: usize,
 errors: Vec<Diagnostic>,
 raw_pos: usize,
 text_pos: rowan::TextSize,
}
```

`TreeSink::finish(self) -> (GreenNode, Vec<Diagnostic>)` returns the
root of the reference-counted, position-independent green tree alongside
every materialized parse diagnostic (`REQ-1781`); `finish_measured` adds
the height of the tree, which body-level reparsing reads (`SPC-0170`).
Nodes and tokens are constructed directly with `GreenNode::new` and
`GreenToken::new`, bypassing Rowan's `NodeCache` because profiles show
`NodeCache` recursively re-hashing subtrees on every `HashMap` resize,
accounting for ~94% of Java parse time. Because identical tokens and
subtrees are allocated per occurrence rather than interned, green trees
use more memory and `GreenNode`/`ParseResult` equality is structural
rather than pointer-based (allowing Salsa backdating without shared
nodes; see `SPC-0470`).

## Behaviour

### Event replay

- **Forward parents**: on `Event::Start`, `finish` follows the
  `forward_parent` offset chain inner-to-outer into a reusable buffer,
  opens the chain outer-to-inner onto `parents`, and overwrites each
  visited later `Start` slot with `Event::Placeholder` so the event
  vector is never shifted or reallocated. Each event is moved out of its
  slot, never cloned.
- **Trivia attachment**: before each `Event::Token`, `emit_trivia`
  advances `raw_pos` across raw tokens satisfying
  `SyntaxKind::is_trivia` (`WHITESPACE`, `NEWLINE`, `LINE_COMMENT`,
  `BLOCK_COMMENT`, `DOC_COMMENT`) and attaches them as children of the
  current open node so trivia leads the next significant token
  (`REQ-1771`). When `Event::Finish` closes the root
  (`parents.len() == 1`), `emit_trivia` runs once more to attach
  trailing trivia (`REQ-1772`).
- **Tree height (`REQ-9889`)**: at most `MAX_TREE_HEIGHT = 12_000` nodes
  stand open inside each other, because dropping a green tree recurses
  once per level. `open` counts the nodes on `parents` that will be
  built and `height` is the most there have been. A node past the limit
  goes onto `parents` as `None`: its children are left in `children` for
  the nearest open node, in source order, so the tree stays lossless.
  The first such node reports `KInternalLimit` in a Kotlin file and
  `JInternalLimit` in a Java file, as a point at `text_pos`, in event
  order with the parse errors; later ones report nothing.
- **Error materialization (`REQ-1773`)**: `Event::Error` holds the
  error's start offset, and `finish` builds a `Diagnostic` according to
  `ErrorSpan`:
- `ErrorSpan::Over(end)` (with `end > start`): range `start..end`.
- `ErrorSpan::Point`: zero-length point diagnostic at `start`
  (`Diagnostic::at_point`, used for missing tokens and Java EOF).
- `ErrorSpan::NextToken` (or degenerate `Over`): uses the length of the
  next non-trivia raw token. When no such token remains,
  `Diagnostic::at_point` emits a zero-length range at the end of the
  source after any trailing trivia.
- Non-empty `expected` token slices attach via `with_expected_tokens`,
  and `reported_at` attaches via `with_reported_at`.
- **Split tokens**: `Event::Token { kind, n_raw_tokens: 0 }` slices the
  consumed prefix of the current raw token (`split_consumed_len`: 1 byte
  for `>`, 2 bytes for `>>` out of `>>>`) and advances `text_pos`
  without advancing `raw_pos`. A subsequent `n_raw_tokens >= 1` emits
  the remaining slice up to the raw token's end offset and advances
  `raw_pos`.
- **Abandoned markers**: `Event::Placeholder` is skipped as a no-op.

### Tree model and `SyntaxKind` layout

- **Green vs. red trees**: `GreenNode` / `GreenToken` are immutable,
  `Send + Sync`, and position-independent (safe to store across Salsa
  queries). `SyntaxNode` / `SyntaxToken` (`rowan::SyntaxNode<VlieLang>`)
  pair green trees with absolute `TextRange` offsets and are built
  transiently via `SyntaxNode::new_root(green_node)` with `.parent`,
  `.children`, `.children_with_tokens`, `.text_range`, `.text`, and
  `.ancestors`. The token at an offset comes from
  `vlie_parse_queries::positioning::token_at_offset`, which descends by
  binary search over each node's children; `clippy.toml` disallows
  rowan's `SyntaxNode::token_at_offset`, which scans them (`SPC-0830`).
- **Lossless invariant (`REQ-1770`)**: every byte of source input
  appears in exactly one leaf token in both full and diet parses. Vlie
  uses a lossless Rowan red-green CST (wrapping invalid regions in
  `ERROR` nodes that retain their original text) rather than a
  trivia-dropping AST because formatting (`SPC-0340`), refactoring
  (`SPC-0350`), and source conversion require byte-exact reproduction of
  unchanged source alongside full error recovery. The larger memory
  footprint relative to an AST is mitigated by storing position-free
  `GreenNode` values in Salsa (never `SyntaxNode`), LRU-evicting
  `full_cst` for closed files (`SPC-0120`, `SPC-0470`), and stubbing
  bodies in diet mode for cross-file indexing.
- **Safe raw conversion (`REQ-9008`)**: `syntax_kinds!`
  (`crates/syntax/vlie-syntax-kind/src/syntax_kind/mod.rs`) generates
  `SyntaxKind::from_raw(u16) -> Option<SyntaxKind>` from the enum
  declaration so unassigned raw values fail explicitly in
  `VlieLang::kind_from_raw`. The same declaration generates
  `SyntaxKind::name` and `SyntaxKind::from_name` for exact,
  case-sensitive event-stream names. Unknown names return `None`.
- **Hex-aligned ranges (`REQ-8002`, `REQ-8054`)**:

| Hex range       | Contents                                                                                                                |
| --------------- | ----------------------------------------------------------------------------------------------------------------------- |
| `0x0000–0x00FF` | Trivia, `EOF`, `ERROR`, synthetic tokens (`BLOCK_STUB = 0x0023`, `EXPRESSION_BODY_STUB = 0x0024`)                       |
| `0x0100–0x01FF` | Shared literals (`is_literal`)                                                                                          |
| `0x0200–0x02FF` | Identifiers, delimiters, punctuation                                                                                    |
| `0x0300–0x03FF` | Shared operators (`is_operator`)                                                                                        |
| `0x0400–0x08FF` | Per-language keywords (`is_keyword`): Java `0x04xx`, Kotlin `0x05xx`, Scala `0x06xx`, Groovy `0x07xx`, Clojure `0x08xx` |
| `0x1000–0x1FFF` | Java composite nodes (`is_java_node`)                                                                                   |
| `0x2000–0x2FFF` | Kotlin `KT_`-prefixed composite nodes (`is_kotlin_node`)                                                                |

Every Java and Kotlin composite `SyntaxKind` variant carries a doc
comment (`REQ-8053`).

`SyntaxKind` is a single shared `#[repr(u16)]` enum in
`vlie-syntax-kind` (rather than per-crate discriminants) to avoid
explicit cross-crate conversion layers between lexer, parser, and AST
consumers, while hex-aligned per-language ranges prevent collisions and
make language membership (`is_java_node`, `is_kotlin_node`) a single
O(1) range comparison. Adding a `SyntaxKind` variant for any language
recompiles every crate matching on `SyntaxKind`, and each language is
bounded by its reserved hex block.

Every Kotlin composite `SyntaxKind` (and Kotlin keyword) carries a `KT_`
prefix because unprefixed Kotlin grammar names collide with Java
composite kinds defined at `0x1000` in the shared enum, and the prefix
makes language membership unambiguous at every call site. Naming is
intentionally asymmetric (Java kinds carry no prefix while Kotlin kinds
carry `KT_`, reflected in CST and ungrammar names such as `KT_NAME` and
`KT_NAME_REF` and `Kt*` typed AST structs in `SPC-0480`).

### Identifier model

Every identifier is wrapped in a single-token node: `NAME` / `KT_NAME`
at declaration or binding sites, and `NAME_REF` / `KT_NAME_REF` at
reference sites (`REQ-1774`). Dotted qualified paths are flat
`NameRef ('.' NameRef)*` siblings with no extra wrapper node
(`REQ-1775`). Wrapped sites include declaration names, statement/loop
labels, type segments, member access targets, annotation names and
argument keys, named call arguments, `package`/`import` path segments,
destructuring components, and lambda parameters.

Keeping dotted paths flat reflects parser emission without an outer
wrapper node. Consumers that need the full qualified path iterate the
`NAME_REF`/`KT_NAME_REF` children (for example via generated
`HasNameRefs::name_refs` in `SPC-0480`). Contextual and soft keywords
lexed as `IDENT` remain bare tokens when parsed in keyword position.

### Auxiliary structural nodes

| Node                  | Role                                                                                                                                                                                                         |
| --------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `DIMENSIONS`          | `('[' ']')*` run for array types and C-style declarator or parameter dimensions                                                                                                                              |
| `DECLARATOR`          | One per declared Java variable, including the first: `Declarator = Name Dimensions? ('=' Expr)?` (`REQ-1776`)                                                                                                |
| `MODULE_BODY`         | `module-info.java` directive block `'{' ModuleDirective* '}'`                                                                                                                                                |
| `MODULE_DECL`         | `ModifierList 'open'? 'module' NameRef ('.' NameRef)* MODULE_BODY`; the modifier list holds the annotations and the `open` word is a child of the node, in a descriptor and in a misplaced declaration alike |
| `SWITCH_RULE`         | Arrow-style Java switch arm, distinct from colon-style `SWITCH_CASE`                                                                                                                                         |
| `KT_ANNOTATION_ENTRY` | One Kotlin annotation use `KtNameRef ('.' KtNameRef)* KtValueArgList?`, grouped under `KT_ANNOTATION`                                                                                                        |

### Omitted kinds

`SyntaxKind` declares no composite kind that the parser does not produce
(`REQ-1777`):

- `KT_ENUM_BODY` is represented by `KT_CLASS_BODY`.
- `KT_FUNCTION_BODY` does not exist (bodies are bare `KT_BLOCK`,
  `= expr`, `BLOCK_STUB`, or `EXPRESSION_BODY_STUB`).
- `KT_SCRIPT_FILE` does not exist (Kotlin scripts parse under
  `KT_SOURCE_FILE`).
- `KT_IMPORT_LIST` does not exist (imports are flat children of
  `KT_SOURCE_FILE`).
- `KT_COMPANION_OBJECT` is `KT_OBJECT_DECL` with a `companion` modifier.
- `KT_DELEGATION_SPECIFIER_LIST` is `KT_SUPER_TYPE_LIST`.
- Java `GUARDED_PATTERN` does not exist (guards are flat `when Expr`
  siblings).

Omitting declared-but-unproduced or duplicate composite kinds ensures
consumers never match on nodes that never arrive and gives enum bodies
the standard class-body node, keeps imports flat under `KT_SOURCE_FILE`,
and represents companions as object declarations with a `companion`
modifier. As a consequence, analyses that distinguish companion objects
or enum bodies inspect `KT_MODIFIER_LIST` (for `companion`/`enum`) or
the parent `KT_CLASS_DECL` rather than a dedicated node kind, and checks
on `KT_CLASS_BODY` (such as `MultipleCompanionObjects`) automatically
cover enum bodies as well. Reserved discriminants (`0x1072`, `0x2001`,
`0x2004`, `0x2012`, `0x207A`, `0x207E`, `0x208A`) remain unused gaps
rather than being renumbered.

### Diet CST

Diet mode replaces skipped bodies with lossless stub nodes (`BLOCK_STUB`
and `EXPRESSION_BODY_STUB`) spanning the full byte range of the skipped
tokens via brace-balanced or boundary-aware skipping (`REQ-8128`),
keeping the declaration tree identical to a full parse (`REQ-8131`). For
Java member bodies, the shared recovery boundary leaves the next
member’s annotations and modifiers outside the full block and the stub
alike (`SPC-0440`).

Java skip matrix (`REQ-8129`):

| Construct                                                                           | Diet behavior                                                                                          |
| ----------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------ |
| Method, constructor, static/instance initializer, compact record constructor bodies | `BLOCK_STUB`                                                                                           |
| Field initializers (including `static final`)                                       | Keep full expression (`REQ-1780`)                                                                      |
| Annotation arguments, annotation element defaults, enum constant arguments          | Keep full expression (`REQ-1779`)                                                                      |
| Enum constant class body                                                            | Keep member structure; stub method bodies                                                              |
| `package-info.java`, `module-info.java`                                             | Full parse (`REQ-1778`); a `module-info.java` takes the module entry point in either mode (`SPC-0190`) |

Kotlin skip matrix:

| Construct                                                                | Diet behavior                          |
| ------------------------------------------------------------------------ | -------------------------------------- |
| Non-inline function block body, secondary constructor body, `init` block | `BLOCK_STUB`                           |
| Non-inline function expression body, property `by` delegate expression   | `EXPRESSION_BODY_STUB`                 |
| Non-`const` property `= expr` initializer, including inferred types      | `EXPRESSION_BODY_STUB` (`REQ-8130`)    |
| Property `get`/`set` accessor body                                       | `BLOCK_STUB` or `EXPRESSION_BODY_STUB` |
| `inline fun` body, `typealias` right-hand side                           | Full parse                             |
| `const val` initializer                                                  | Keep full expression (`REQ-1780`)      |
| Default parameter values                                                 | Keep full expression                   |
| Annotation arguments, `@file:` annotations                               | Keep full expression (`REQ-1779`)      |

## Failure paths

Malformed or incomplete source tokens produce error nodes and recovery
diagnostics without panicking; deeply nested syntax respects parser
recursion limits and emits structured diagnostics rather than exhausting
the stack. Salsa cancellation unwinds cleanly out of parse queries
without corrupting cached syntax trees.
