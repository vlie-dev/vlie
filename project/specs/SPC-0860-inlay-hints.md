---
id: SPC-0860
artifact: spec
status: live
revised: 2026-12-24
states: [REQ-8481, REQ-8482, REQ-8483, REQ-9935, REQ-9936, REQ-9937, REQ-9938]
---

# Inlay hints

## Status

| Field                   | Value                                                                                                                                                                                                                        |
| ----------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state    | **Partially implemented**                                                                                                                                                                                                    |
| Owning crates / modules | `crates/vlie-service/src/inlay_hints.rs`, `crates/vlie-lsp/src/inlay.rs`, `crates/vlie-lsp/src/workspace.rs`, `crates/vlie-lsp/src/registration.rs`, `crates/vlie-lsp/src/refresh.rs`, `crates/vlie-lsp/src/capabilities.rs` |

## Scope

This specification defines `textDocument/inlayHint` and `inlayHint/resolve` for Java and Kotlin: inferred type hints on untyped declarations, parameter-name hints before literal arguments, per-kind editor settings, lazy vs. eager resolution of label-part locations and tooltips, and `workspace/inlayHint/refresh`.

Hover and signature help belong to `SPC-0310`, type inference belongs to `SPC-0540`, and LSP transport/capability filtering belong to `SPC-0260` and `SPC-0262`.

## Boundary

`crates/vlie-service/src/inlay_hints.rs` provides the protocol-agnostic API:

- `inlay_hints(db: &dyn Db, file: SourceFile, range: TextRange, kinds: HintKinds) -> Vec<InlayHint>`
- `resolve_hint(db: &dyn Db, parts: &[Option<SymbolId>], language: Language) -> ResolvedHint`
- Data types: `InlayHint { offset, kind, parts }`, `HintKind` (`Type`, `Parameter`), `HintPart { text, names: Option<SymbolId> }`, `HintKinds { types, parameter_names }`, `ResolvedHint { destinations, tooltip }`

To stay within the `REQ-9882` 50 ms p95 latency budget and avoid re-inferring untouched functions on viewport scrolls, `inlay_hints` iterates `file_bodies(db, file)` and checks `touches(&body, range)` before calling the Salsa-tracked helper `body_hints(db, func) -> Arc<[InlayHint]>`. Each body computes both kinds once per revision; `inlay_hints` filters by `kinds` and `range.contains_inclusive(hint.offset)`, sorts by `offset`, and deduplicates. Chained-call type hints are out of scope.

## Behaviour

### Type hints (`HintKind::Type`)

A declaration with an inferred type receives a type hint after its name (`: <Type>`, `REQ-8481`, `REQ-8482`):

| Language | Emitted declarations                                                                                                                                                                                                                 |
| -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Java     | `var` locals, `var` loop variables, bare or `var` lambda parameters                                                                                                                                                                  |
| Kotlin   | Local `val` / `var`, top-level and member properties, loop variables, destructuring entries, lambda parameters (and `it: <Type>` after a lambda's `{` when inference records a single-parameter `TypeKind::Function` for the lambda) |

Inference, formatting, and suppression rules:

- Local type hints read `InferenceResult::binding_types`, which records declaration types for unread locals as well as locals that have a smart-cast type at a use.
- Property type hints use the cycle-safe type of the initializer, delegate value, or expression-bodied getter (SPC-0560). The property name range in HIR anchors the hint, including when the requested range reaches the name alone. A getter-only property with a written getter return type has no inferred hint.
- Kotlin body lowering resolves written types through `vlie_def::kotlin_type_ref`, preserving function types and generic arguments so nested lambda parameters receive inferred types.
- Types render through `vlie_infer::TypePrinter::new(db).with_kotlin_style(kotlin).with_max_depth(6)` via `display_parts`, which shares `display_type`'s formatting so hints match hover while keeping each named type part navigable via its `SymbolId`. Adjacent punctuation parts without a `SymbolId` are coalesced.
- Any type containing `TypeKind::Error` or `TypeKind::InferVar` is suppressed (`shown`).
- In `vlie-lsp`, type hints encode as LSP `InlayHintKind::TYPE` (`1`) with `paddingLeft: false` and `paddingRight: false`.

### Parameter hints (`HintKind::Parameter`)

A call (`Expr::Call`) or constructor (`Expr::New`) argument that is a literal (including negated literals `UnaryOp::Neg` and non-template Kotlin `Expr::StringConcat` strings), or `null` (excluding `LiteralKind::Unit`), receives `<paramName>:` immediately before the argument (`REQ-9935`):

- Restricting parameter hints to literals and `null` avoids repeating names already present in source (for example, `copy(source, target)`), keeping informative hints easy to scan.
- Parameter matching maps positional arguments by index against the callee's parameter list, following Java JLS 15.12.4.2 positional matching and Kotlin positional arguments before the first named argument.
- `argument_start` verifies that the preceding non-trivia token is `(` or `,`, so desugared operators and index calls emit no hint.
- The shared `hover::parameters` lookup reads source declarations in the caller’s view, including Kotlin’s JVM projection, and library signatures with names from `MethodParameters`, a class file's `LocalVariableTable`, `@kotlin.Metadata`, or the class's attached source archive (`SPC-0310`). Missing names leave empty slots and produce no hint. A Kotlin constructor call with only a constructed type uses the unique constructor matching the argument count.
- Each parameter hint's `HintPart` carries the callee's `SymbolId` (resolved via `declared_symbol`).
- Kotlin named arguments, arguments past the parameter list, and vararg arguments after the first vararg argument receive no hint.
- In `vlie-lsp`, parameter hints encode as LSP `InlayHintKind::PARAMETER` (`2`) with `paddingLeft: false` and `paddingRight: true`.

### LSP wiring, settings, refresh, and resolve

- **Registration (`crates/vlie-lsp/src/registration.rs`)**: `textDocument/inlayHint` registers at `AvailabilityLevel::FullSemantic` with `{"resolveProvider": true}`. Library documents (`Document::Library`) return an empty array `[]`.
- **Settings (`crates/vlie-lsp/src/workspace.rs`)**: `vlie.inlayHints.types` and `vlie.inlayHints.parameterNames` default to `true` (`REQ-9937`). Toggling either updates `ServerState.settings.inlay_hints` and triggers a refresh; the editor's own inlay-hint toggle hides all hints (`REQ-8483`).
- **Refresh (`crates/vlie-lsp/src/refresh.rs`)**: sends `workspace/inlayHint/refresh` (coalesced over 50 ms) on `Cause::Indexed`, `InlayHintSettingsChanged`, `ConfigurationChanged`, `FilesChanged`, and `DeclarationsChanged` when the client declares `workspace.inlayHint.refreshSupport` (`REQ-9936`).
- **Resolve (`crates/vlie-lsp/src/inlay.rs`, `REQ-9938`)**:
- Every hint carries `ResolveData` with `ResolveItem::InlayHint { parts }`, storing `SymbolId`s rather than source offsets because `SymbolId` does not depend on document text, so `inlayHint/resolve` after an edit still resolves to the same declarations.
- `inlayHint/resolve` calls `resolve_hint` to populate `label[i].location` for each named part and `tooltip` with CommonMark documentation of the first named symbol (via `hover::symbol_documentation` against `ClassViewKey::POOL`).
- When the client does not advertise both `"tooltip"` and `"label.location"` under `textDocument.inlayHint.resolveSupport.properties`, `textDocument/inlayHint` resolves both eagerly in the list response.
- `CapabilityFilter::apply` downgrades tooltip Markdown to plain text using `textDocument.hover.contentFormat`.

## Failure paths

- `body_hints` wraps per-body inference and walking in `catch_unwind`: `salsa::Cancelled` is resumed immediately for normal request cancellation (`SPC-0260`), while any other panic logs a warning and returns an empty slice for that body so other bodies in the file still produce hints.
- An undecodable `ResolveData` payload returns the hint unchanged; any `SymbolId` that does not resolve in the current revision simply omits its `location`.
