---
id: SPC-0282
artifact: spec
status: live
revised: 2027-01-02
states: [REQ-9842, REQ-9843, REQ-9846, REQ-9851]
---

# Document structure requests

## Status

| Aspect            | State                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Owning crates     | `crates/ide/vlie-ide-symbol-queries/src/structure.rs`, `crates/ide/vlie-ide-symbol-queries/src/structure/selection.rs`, `crates/ide/vlie-ide-symbol-queries/src/structure/labels.rs`, `crates/ide/vlie-ide-navigation-targets/src/structure_links.rs`, `crates/analysis/vlie-analysis-documentation/src/documentation.rs`, `crates/ide/vlie-ide-symbol-queries/src/document.rs`, `crates/app/vlie-lsp/src/structure.rs`, `crates/app/vlie-lsp-protocol/src/registration.rs`, `crates/app/vlie-lsp-editor-state/src/document.rs` |
| Provided requests | `textDocument/selectionRange` (`REQ-9846`), `textDocument/linkedEditingRange` (`REQ-9851`), `textDocument/documentLink` (`REQ-9842`, `REQ-9843`), `documentLink/resolve` (`REQ-9843`)                                                                                                                                                                                                                                                                                                                                           |

## Scope

LSP 3.18 wire definitions:
[textDocument/selectionRange](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_selectionRange),
[textDocument/linkedEditingRange](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_linkedEditingRange),
[textDocument/documentLink](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_documentLink),
[documentLink/resolve](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#documentLink_resolve).

This specification owns the LSP document-structure requests backed by a
single document's syntax tree: `textDocument/selectionRange`,
`textDocument/linkedEditingRange`, `textDocument/documentLink`, and
`documentLink/resolve`.

Although `vlie-ide-symbol-queries/src/structure.rs` and
`vlie-lsp/src/structure.rs` also host `textDocument/documentSymbol`,
`textDocument/foldingRange`, and `textDocument/documentHighlight`, those
requests are specified by `SPC-0260` and `SPC-0270`. Request execution,
Salsa snapshot cancellation, position encoding (`PositionCodec`), and
latency budgets are specified by `SPC-0260`.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

### Registration and document resolution

All three provider capabilities register at `AvailabilityLevel::Lexical`
in `crates/app/vlie-lsp-protocol/src/registration.rs`, so the server
always advertises them in the `initialize` result rather than waiting
for workspace indexing:

| LSP method                        | Server capability            | Advertised value                   |
| --------------------------------- | ---------------------------- | ---------------------------------- |
| `textDocument/selectionRange`     | `selectionRangeProvider`     | `true`                             |
| `textDocument/linkedEditingRange` | `linkedEditingRangeProvider` | `true`                             |
| `textDocument/documentLink`       | `documentLinkProvider`       | `{"resolveProvider": true}`        |
| `documentLink/resolve`            | —                            | Resolves a documentation reference |

Every handler runs through `vlie_lsp::executor::on_document` on a Salsa
snapshot and adapts the resolved `vlie_lsp::document::Document` into a
`vlie_ide_symbol_queries::document::SyntaxDocument`:

- For a workspace `SourceFile`, `SyntaxDocument::root` reads
  `vlie_parse_queries::queries::full_cst(db, file)`.
- For a read-only `LibraryDocument` (opened via a `vlie-lib:` URI or an
  extracted copy under `library_root`), `SyntaxDocument::root` parses
  the document text on demand with `ParseMode::Full` for the document's
  language.
- When a URI resolves to neither a workspace file nor a library
  document, the LSP handler returns `null`.

```mermaid
flowchart LR
 Req["LSP Request"] --> Exec["vlie_lsp::executor::on_document"]
 Exec --> Doc["vlie_lsp::document::Document::resolve"]
 Doc --> WS["Workspace SourceFile (full_cst)"]
 Doc --> Lib["LibraryDocument (on-demand Full parse)"]
 WS --> SD["vlie_ide_symbol_queries::document::SyntaxDocument"]
 Lib --> SD
 SD --> Svc["vlie_ide_symbol_queries::structure"]
 Svc --> Codec["PositionCodec (UTF-8 / UTF-16 / UTF-32)"]
```

### Selection range (`textDocument/selectionRange`)

`vlie_ide_symbol_queries::selection_ranges` computes one strictly nested
chain of `TextRange` values per requested offset (`REQ-9846`):

1. Each LSP position converts to a UTF-8 byte offset via
   `PositionCodec`.
2. The service looks up
   `vlie_parse_queries::positioning::token_at_offset(root, offset).right_biased`.

   - If the token is non-trivia or a comment (`LINE_COMMENT`,
     `BLOCK_COMMENT`, `DOC_COMMENT`), its range is pushed as the
     innermost selection, and the ancestor walk starts at
     `token.parent`.
   - If the offset falls in whitespace or has no right-biased token
     (such as EOF or an empty file), the walk starts at the enclosing
     node (or `root`).

3. Each non-root ancestor contributes its trivia-trimmed range, expanded
   to include the preceding range or the cursor. The root always
   contributes the entire file, including leading and trailing trivia.
   Equal ranges appear only once.
4. `vlie-lsp` wraps each chain from outermost to innermost into nested
   `SelectionRange` structs.

### Linked editing range (`textDocument/linkedEditingRange`)

`linked_label_ranges` binds a Java `break` or `continue`, and a Kotlin
`break@label`, `continue@label`, `return@label` or `this@label`, to the
nearest enclosing labeled statement or expression of that name
(`REQ-9851`). The search follows lexical control-flow nesting, including
labels inside initializers, compact constructors, accessors, anonymous
functions and lambdas. A sibling label, a shadowed declaration and a
jump across a Java lambda or method boundary belong to separate scopes;
the nearest of several nested Kotlin labels of one name binds. A value
expression that merely shares the label's name, as `x` in `return@x x`,
is not a use. `this@label` links to a labeled lambda across the
functions and classes between them, and a `this@` with no labeled lambda
around it, which names a class or extension receiver, links nothing.

Labels on the top-level statements of a Kotlin script bind the same way.

The handler returns `LinkedEditingRanges` only when the declaration and
at least one use share the same target. Other positions return `null`.

### Document links (`textDocument/documentLink` and `documentLink/resolve`)

`document_links` scans comments, string literals, template parts and
Java text blocks for HTTP and HTTPS URLs (`REQ-9842`). The URL must
extend past the matched scheme. Whitespace, quotes, markup delimiters
and the backslash of an escape sequence terminate it, and trailing
punctuation is stripped. Web links carry their URI immediately.

In workspace documentation, the references of a Javadoc comment,
`/** */` or `///`, and KDoc bracket references produce a range with
versioned `ResolveData` containing the source URI and content hash
(`REQ-9843`). Resolve checks the hash and verifies that the range still
denotes a documentation reference. The resolver is in
`vlie-analysis-documentation` (`SPC-0290`). The references of a Java
comment are the ones its parser reads, so code and literal text hold
none. The shared target table follows the compilation's javac version
(`SPC-1828`). A reference can name a type, a field, or a method or
constructor matched by its parameter types. A member of a class that a
body declares leads to its declaration, and one that the compiler adds
to the class, or to the record component it comes from. A parameter's
name alone names nothing.

KDoc pairs each closing bracket with the most recent opener in one pass.
It skips the label of a Markdown link. Empty segments, unpaired
backticks and incomplete signatures do not produce links. Lookup removes
backticks around each identifier and keeps the original spelling and
range for display. A KDoc name first identifies a parameter of the
documented declaration or a type through the file's imports and
enclosing classes. The resolver looks for a member or constructor on the
named type, enclosing types from the innermost out, and their
supertypes. It also looks for Kotlin top-level functions or properties,
of source and libraries, in a named package or through the file's
explicit imports, then its own package, then its star imports and the
default imports of Kotlin, restricted to those the file's compilation
sees where it sees any.

A KDoc link with a parameter list, such as `[f(String, Int)]`, names a
function or constructor with as many parameters, of a member, a
constructor or a top-level function alike.
`vlie_analysis_documentation::documentation::resolve_reference` decides
it for document links, hover and the reference index. Among the
overloads of the first class or place that has one which fits, it takes
the one whose parameters fit best: each of the same type, else of the
same erasure without regard to nullability, else of the same simple name
where one of the two types is a type variable or doesn't resolve. The
first declared of several equal ones wins. A `vararg` parameter fits its
array and its element, and the receiver of an extension is no parameter.
A property takes no list, and a list that holds something other than
types names nothing. Without a list, a name leads to the first
declaration of it.

The resolver then converts the navigation destination to a URI with a
one-based line and column fragment. Unresolved, stale and malformed
links retain their original target.

## Failure paths

| Condition                                                  | Result                                                   |
| ---------------------------------------------------------- | -------------------------------------------------------- |
| Unknown document URI                                       | `null`                                                   |
| Position inside an `ERROR` node                            | Selection ranges of the token and enclosing syntax nodes |
| Position not on a label, or label with only one occurrence | `null` (`textDocument/linkedEditingRange`)               |
