---
id: SPC-0860
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-8481,
    REQ-8482,
    REQ-8483,
    REQ-9935,
    REQ-9936,
    REQ-9937,
    REQ-9938,
    REQ-8485,
    REQ-8493,
  ]
---

# Inlay hints

## Status

| Field                   | Value                                                                                                                                                                                                                                                                                                                                                        |
| ----------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Implementation state    | **Partially implemented**                                                                                                                                                                                                                                                                                                                                    |
| Owning crates / modules | `crates/ide/vlie-ide-decorations/src/inlay_hints.rs`, `crates/ide/vlie-ide-decorations/src/inlay_hints/lambda.rs`, `crates/app/vlie-lsp/src/inlay.rs`, `crates/app/vlie-lsp-session/src/workspace.rs`, `crates/app/vlie-lsp-protocol/src/registration.rs`, `crates/app/vlie-lsp-delivery/src/refresh.rs`, `crates/app/vlie-lsp-protocol/src/capabilities.rs` |

## Scope

LSP 3.18 wire definitions:
[inlay hints](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_inlayHint),
[inlayHint/resolve](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#inlayHint_resolve),
[workspace/inlayHint/refresh](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_inlayHint_refresh).

This specification defines `textDocument/inlayHint` and
`inlayHint/resolve` for Java and Kotlin: inferred type hints on untyped
declarations and Kotlin expression-bodied functions, parameter-name
hints before literal arguments, receiver and result hints in Kotlin
lambdas, per-kind editor settings, lazy vs. eager resolution of
label-part locations and tooltips, and `workspace/inlayHint/refresh`.

Hover and signature help belong to `SPC-0310`, type inference belongs to
`SPC-0540`, and LSP transport/capability filtering belong to `SPC-0260`
and `SPC-0262`.

## Boundary

`crates/ide/vlie-ide-decorations/src/inlay_hints.rs` provides the
protocol-agnostic API:

- `inlay_hints(db: &VlieDatabase, file: SourceFile, range: TextRange, kinds: HintKinds) -> Vec<InlayHint>`
- `resolve_hint(db: &dyn Db, parts: &[Option<SymbolId>], language: Language) -> ResolvedHint`
- Data types: `InlayHint { offset, kind, parts }`, `HintKind` (`Type`,
  `Parameter`, `Receiver`, `Return`),
  `HintPart { text, names: Option<SymbolId> }`,
  `HintKinds { types, parameter_names, lambda_receivers, lambda_returns }`,
  `ResolvedHint { destinations, tooltip }`

To stay within the `REQ-9882` 50 ms p95 latency budget and avoid
re-inferring untouched functions on viewport scrolls, `inlay_hints`
iterates `file_bodies(db, file)` and checks
`touches(&body, range, body_base)` before calling the Salsa-tracked
helper `body_hints(db, func) -> Arc<[InlayHint]>`. Each body computes
every kind once per revision. `body_syntax` projects the declaring green
subtree into its own coordinate system, and the hint memo stores offsets
relative to that body. An unchanged declaration shifted by whitespace,
comment, or length-changing code edits in an earlier body can reuse its
hint memo. The workspace decoration memo budget bounds these entries
together with reference-lens targets; a flush keeps one body memo and
restoration returns to the normal bounded capacity. `inlay_hints` adds
the current body base, then filters by `kinds` and
`range.contains_inclusive(hint.offset)`, sorts by `offset`, and
deduplicates. Chained-call type hints are out of scope.

## Behaviour

### Type hints (`HintKind::Type`)

A declaration with an inferred type receives a type hint (`: <Type>`,
`REQ-8481`, `REQ-8482`), after its name, or after its parameter list for
a function:

| Language | Emitted declarations                                                                                                                                                                                                                                                                                                                                                            |
| -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Java     | `var` locals, `var` loop variables, bare or `var` lambda parameters                                                                                                                                                                                                                                                                                                             |
| Kotlin   | Local `val` / `var`, class, object, and top-level properties, expression-bodied functions with no return type, loop variables, destructuring entries, lambda parameters (and `it: <Type>` after the `{` of a lambda with an implicit parameter, whether it is typed as a function type or as the functional interface it converts to, `InferenceResult::implicit_lambda_param`) |

Inference, formatting, and suppression rules:

- Local type hints read `InferenceResult::binding_types`, which records
  declaration types for unread locals as well as locals that have a
  smart-cast type at a use.
- Property type hints use the cycle-safe type of the initializer,
  delegate value, or expression-bodied getter (SPC-0560). The property
  name range in HIR anchors the hint, including when the requested range
  reaches the name alone. A getter-only property with a written getter
  return type has no inferred hint.
- A Kotlin function with an expression body and no written return type,
  whether top-level, member, extension, local, anonymous, or declared by
  a local or anonymous class, shows its return type after the `)` of its
  parameter list, ahead of any `where` clause. A declared function reads
  `vlie_inference_bodies::fn_inferred_return_type`, so a type that
  depends on itself shows no hint; a local or anonymous function reads
  the inferred type of its body. Lowering records the position in
  `BodySourceMap` (`implicit_return_anchor_at`,
  `implicit_return_functions_at`), so a requested range that reaches the
  signature alone includes the hint.
- Kotlin body lowering resolves written types through
  `vlie_def::kotlin_type_ref`, preserving function types and generic
  arguments so nested lambda parameters receive inferred types.
- Types render through
  `vlie_inference_bodies::TypePrinter::new(db).with_kotlin_style(kotlin).with_max_depth(6)`
  via `display_parts`, which shares `display_type`'s formatting so hints
  match hover while keeping each named type part navigable via its
  `SymbolId`. Adjacent punctuation parts without a `SymbolId` are
  coalesced.
- Any type containing `TypeKind::Error` or `TypeKind::InferVar` is
  suppressed (`shown`).
- In `vlie-lsp`, type hints encode as LSP `InlayHintKind::TYPE` (`1`)
  with `paddingLeft: false` and `paddingRight: false`.

### Parameter hints (`HintKind::Parameter`)

A call (`Expr::Call`) or constructor (`Expr::New`) argument that is a
literal (including negated literals `UnaryOp::Neg` and non-template
Kotlin `Expr::StringConcat` strings), or `null` (excluding
`LiteralKind::Unit`), receives `<paramName>:` immediately before the
argument, ahead of any parentheses around it (`REQ-9935`):

- Restricting parameter hints to literals and `null` avoids repeating
  names already present in source (for example, `copy(source, target)`),
  keeping informative hints easy to scan.
- Parameter matching maps positional arguments by index against the
  callee's parameter list, following Java JLS 15.12.4.2 positional
  matching and Kotlin positional arguments before the first named
  argument.
- `argument_start` verifies that the preceding non-trivia token is a `(`
  or `,` of the call's argument list, so desugared operators, index
  calls and infix calls emit no hint, around a parenthesized operand
  too.
- The shared `render::parameters` lookup reads source declarations in
  the caller’s view, including Kotlin’s JVM projection, and library
  signatures with names from `MethodParameters`, a class file's
  `LocalVariableTable`, `@kotlin.Metadata`, or the class's attached
  source archive (`SPC-0310`). Missing names leave empty slots and
  produce no hint. Kotlin constructor calls use the constructor that
  inference selects. Calls of local or anonymous class members read
  source parameters and the vararg slot from the owning HIR body.
- A parameter hint's `HintPart` carries the callee's `SymbolId` when it
  has one (resolved via `declared_symbol`).
- Kotlin named arguments, arguments past the parameter list, and vararg
  arguments after the first vararg argument receive no hint.
- In `vlie-lsp`, parameter hints encode as LSP
  `InlayHintKind::PARAMETER` (`2`) with `paddingLeft: false` and
  `paddingRight: true`.

### Lambda receiver hints (`HintKind::Receiver`)

A Kotlin lambda literal whose inferred type is a `TypeKind::Function`
with a receiver gets `this: <Type>` after its `{` (`REQ-8485`):

- The receiver renders and is suppressed as a type hint is, and its
  parts name their classes.
- A lambda that also has an implicit `it` shows the receiver hint before
  the `it` hint.
- A `fun` expression writes its receiver and gets no hint.
- A lambda converted to a functional interface has the interface's type
  and gets no hint.
- In `vlie-lsp`, the hint is `InlayHintKind::TYPE` (`1`) with
  `paddingLeft: true` and `paddingRight: true`.

### Lambda result hints (`HintKind::Return`)

A Kotlin lambda literal written over several lines gets `^<label>`
before the last expression of its body (`REQ-8493`):

- The label is the `label@` the lambda is written under, or the name of
  the call that takes the lambda as an argument
  (`Body::call_argument_labels`, the rule `return@name` follows). A
  lambda with neither gets no hint.
- A lambda that gives no value gets no hint: its function type or
  interface method returns `Unit` or `void`
  (`InferenceResult::discards_lambda_value`). For the lambda of a call
  resolved to construct an interface, such as `Runnable { }`, the
  interface's method decides, with the type arguments the call writes,
  or else those of the interface type it is expected to give; a factory
  function with the interface's name is an ordinary call.
- A body that ends in a declaration, `return`, `break`, `continue`,
  `throw` or an expression of type `Nothing` gets no hint.
- The label part names no declaration.
- In `vlie-lsp`, the hint has no LSP kind, with `paddingLeft: false` and
  `paddingRight: true`.

### LSP wiring, settings, refresh, and resolve

- **Registration (`crates/app/vlie-lsp-protocol/src/registration.rs`)**:
  `textDocument/inlayHint` registers at
  `AvailabilityLevel::FullSemantic` with `{"resolveProvider": true}`.
  Library documents (`Document::Library`) return an empty array `[]`.
- **Settings (`crates/app/vlie-lsp-session/src/workspace.rs`)**:
  `vlie.inlayHints.types`, `vlie.inlayHints.parameterNames`,
  `vlie.inlayHints.lambdaReceivers` and `vlie.inlayHints.lambdaReturns`
  default to `true` (`REQ-9937`). Toggling one updates
  `ServerState.settings.inlay_hints` and triggers a refresh; the
  editor's own inlay-hint toggle hides all hints (`REQ-8483`).
- **Refresh (`crates/app/vlie-lsp-delivery/src/refresh.rs`)**: sends
  `workspace/inlayHint/refresh` (coalesced over 50 ms) on
  `Cause::Indexed`, `InlayHintSettingsChanged`, `ConfigurationChanged`,
  `FilesChanged`, and `DeclarationsChanged` when the client declares
  `workspace.inlayHint.refreshSupport` (`REQ-9936`).
- **Resolve (`crates/app/vlie-lsp/src/inlay.rs`, `REQ-9938`)**:
- Every hint carries `ResolveData` with
  `ResolveItem::InlayHint { parts }`, storing `SymbolId`s rather than
  source offsets because `SymbolId` does not depend on document text, so
  `inlayHint/resolve` after an edit still resolves to the same
  declarations.
- `inlayHint/resolve` calls `resolve_hint` to populate
  `label[i].location` for each named part and `tooltip` with CommonMark
  documentation of the first named symbol (via
  `hover::symbol_documentation` in the archive view named by the symbol,
  or the pool view for a workspace declaration).
- When the client does not advertise both `"tooltip"` and
  `"label.location"` under
  `textDocument.inlayHint.resolveSupport.properties`,
  `textDocument/inlayHint` resolves both eagerly in the list response. A
  resolve request from such a client returns the incoming hint
  unchanged. A request reuses the converted locations and tooltip for
  hints with the same sequence of label identities. The list and the
  resolve response construct typed LSP hints directly, with each hint
  retaining its own label text, position, and resolve data.
- `CapabilityFilter::apply` downgrades tooltip Markdown to plain text
  using `textDocument.hover.contentFormat`.

## Failure paths

- `body_hints` wraps per-body inference and walking in `catch_unwind`:
  `salsa::Cancelled` is resumed immediately for normal request
  cancellation (`SPC-0260`), while any other panic logs a warning with
  the file's path and returns an empty slice for that body so other
  bodies in the file still produce hints.
- An undecodable `ResolveData` payload, a URI without a supported file
  language, or a label with a different number of parts returns the hint
  unchanged; any `SymbolId` that does not resolve in the current
  revision simply omits its `location`.
