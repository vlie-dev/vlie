---
id: SPC-0284
artifact: spec
status: live
revised: 2026-12-19
states: [REQ-9853, REQ-9854, REQ-1358]
---

# Inline values

## Status

| Aspect            | State                                                                                                                                                                                                 |
| ----------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Owning crates     | `crates/ide/vlie-ide-decorations/src/inline_values.rs`, `crates/app/vlie-lsp/src/inline_values.rs`, `crates/app/vlie-lsp-delivery/src/refresh.rs`, `crates/app/vlie-lsp-protocol/src/registration.rs` |
| Provided requests | `textDocument/inlineValue` (`REQ-9853`, `REQ-1358`), `workspace/inlineValue/refresh` (`REQ-9854`)                                                                                                     |

## Scope

LSP 3.18 wire definitions:
[textDocument/inlineValue](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_inlineValue),
[workspace/inlineValue/refresh](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_inlineValue_refresh).

This specification owns the LSP inline-value feature
(`textDocument/inlineValue` and `workspace/inlineValue/refresh`), which
identifies local variables and parameters in scope for a debugger to
evaluate inline while execution is paused in Java or Kotlin code.

Vlie evaluates no expressions and starts no JVM; it returns
`InlineValueVariableLookup` entries for local variables and parameters
only and never emits `InlineValueEvaluatableExpression` for arbitrary
subexpressions. Because the debugger evaluates every returned
expression, evaluating an arbitrary expression with side effects (such
as a method call) would execute user code and mutate program state;
restricting results to variable lookups leaves value inspection safely
to the client's debugger. Request execution, snapshot cancellation,
position encoding, and latency budgets are specified by `SPC-0260`.

## Boundary

`vlie_ide_decorations::inline_values` exposes the protocol-agnostic
lookup API:

```rust
pub struct InlineLookup {
 pub range: TextRange,
 pub name: SmolStr,
}

pub fn inline_values(
 db: &VlieDatabase,
 file: SourceFile,
 range: TextRange,
 stopped: TextRange,
) -> Vec<InlineLookup>
```

In `crates/app/vlie-lsp`:

- `registration.rs` registers `textDocument/inlineValue`
  (`inlineValueProvider: true`) at `AvailabilityLevel::FullSemantic`,
  because resolving local uses requires HIR scopes and type inference.
- `inline_values.rs` handles `textDocument/inlineValue` through
  `executor::on_document` on a Salsa snapshot:
- Unknown document URIs return `null`.
- Read-only `LibraryDocument`s return `[]`, because a library document
  has no live debug frame in the workspace.
- For workspace `SourceFile`s, `params.range` and
  `params.context.stopped_location` convert to UTF-8 byte ranges through
  `PositionCodec` (normalizing inverted endpoints). Each `InlineLookup`
  becomes an LSP `InlineValueVariableLookup` with
  `caseSensitiveLookup: true` and `variableName` set to `lookup.name`.
  `params.context.frame_id` is unused.

## Behaviour

### Stop-line anchoring and variable lookup

`vlie_ide_decorations::inline_values::inline_values` computes lookups in
four steps (`REQ-9853`, `REQ-1358`):

1. **Anchor on the stop line (`stop_line`)**: Computes the byte range of
   the single line where `stopped.end` falls (clamped to file length,
   stepping back one byte if `stopped.end > stopped.start` and the slice
   ends with `\r` or `\n`), recognizing LF, CRLF and CR as line
   terminators, with CRLF as one terminator. The range excludes the line
   break. An empty stopped range at the next line's start anchors there.
   Even when `stopped_location` spans multiple lines starting in an
   earlier method, anchoring at its end line locates the paused line
   (`REQ-1358`).
2. **Locate the paused statement**. The service narrows item-tree
   declarations by their CST ranges before lowering. It follows local
   and anonymous class members inside matching bodies and chooses the
   smallest enclosing body. The earliest statement or expression on the
   line supplies its scope. A stop at a closing brace or on a blank line
   uses the last completed statement of the innermost block, falling
   back to the block scope for an empty block.
3. **Determine visible bindings**. Walk parent scopes from the stop,
   keeping each name once, innermost first. A binding must precede the
   statement start, excluding a variable stopped at its own declaration.
   Parameters declared earlier on the same line remain visible. Inferred
   references to captured locals use the owning outer function and its
   binding arena, and do not replace visible inner names.
4. **Collect declarations and uses**. Emit visible declarations inside
   the requested range. Emit single-token uses inside that range through
   the stopped line when inference resolves both the body owner and the
   binding to a visible variable. Sort by start offset and deduplicate.
   The LSP handler constructs typed variable lookups directly.

### Refresh dispatch

`crates/app/vlie-lsp-delivery/src/refresh.rs` coalesces invalidation
causes over a 50 ms window and sends `workspace/inlineValue/refresh` to
clients that declared `workspace.inlineValue.refreshSupport`
(`Negotiated::inline_value_refresh`, `REQ-9854`).
`Feature::InlineValues` is marked stale by:

- `Cause::DocumentEdited` (every edit to an open document)
- `Cause::ConfigurationChanged` (`.vlie.toml` changes on disk)
- `Cause::FilesChanged` (files created, modified, or deleted on disk)
- `Cause::DeclarationsChanged` (a declaration hash change in an open
  document)
- `Cause::Indexed` (completion of workspace indexing, reload, or sync)

## Failure paths

| Condition                                        | Result                                            |
| ------------------------------------------------ | ------------------------------------------------- |
| Unknown document URI                             | `null`                                            |
| Library document (`vlie-lib:` or extracted copy) | `[]`                                              |
| Stopped line outside an executable body          | `[]`                                              |
| Body with unresolved names                       | Lookups emitted for resolved in-scope locals only |
