---
id: SPC-0286
artifact: spec
status: live
revised: 2026-12-31
states: [REQ-9844, REQ-9845]
---

# Document colors

## Status

| Aspect            | State                                                                                                                                    |
| ----------------- | ---------------------------------------------------------------------------------------------------------------------------------------- |
| Owning crates     | `crates/ide/vlie-ide-decorations/src/colors.rs`, `crates/app/vlie-lsp/src/colors.rs`, `crates/app/vlie-lsp-protocol/src/registration.rs` |
| Provided requests | `textDocument/documentColor` (`REQ-9844`), `textDocument/colorPresentation` (`REQ-9845`)                                                 |

## Scope

LSP 3.18 wire definitions:
[textDocument/documentColor](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_documentColor),
[textDocument/colorPresentation](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_colorPresentation).

This specification owns `textDocument/documentColor` and
`textDocument/colorPresentation` for Java and Kotlin source files.

Colors in XML resources are out of scope. Request execution, snapshot
cancellation, position encoding, and latency budgets are specified by
`SPC-0260`.

## Boundary

`vlie_ide_decorations::colors` exposes the protocol-agnostic color
detection and presentation API:

```rust
pub enum ColorForm {
 Packed,
 Channels {
 alpha_first: bool,
 alpha: bool,
 float: bool,
 },
}

pub struct DocumentColor {
 pub call: TextRange,
 pub arguments: Vec<(TextRange, usize)>,
 pub rgba: [f64; 4],
 pub form: ColorForm,
}

pub fn document_colors(db: &VlieDatabase, file: SourceFile) -> Vec<DocumentColor>;
pub fn color_presentation(
 db: &VlieDatabase,
 file: SourceFile,
 call: TextRange,
 rgba: [f64; 4],
) -> Option<(TextRange, String, String)>;
```

In `crates/app/vlie-lsp`:

- `registration.rs` registers `textDocument/documentColor`
  (`colorProvider: true`, gated on client capability
  `textDocument.colorProvider`) at `AvailabilityLevel::FullSemantic`,
  because recognizing color calls requires call resolution from type
  inference.
- `colors.rs` handles `textDocument/documentColor` and
  `textDocument/colorPresentation` through `executor::on_document` on a
  Salsa snapshot:
- Unknown document URIs and read-only `LibraryDocument`s return `[]`.
- `textDocument/documentColor` returns one `ColorInformation` per
  `DocumentColor` covering `color.call`.
- `textDocument/colorPresentation` normalizes inverted ranges, converts
  LSP `Color` channels (`f32` to `f64`), and returns a single-element
  list containing the `ColorPresentation` (or `[]` if no matching call
  exists at that range).

## Behaviour

### Color detection (`textDocument/documentColor`)

`vlie_ide_decorations::colors::document_colors` matches only resolved
Compose and Android color calls and never bare hexadecimal literals,
because most hex literals in JVM code are not colors, so matching raw
literals would produce false swatches. It scans executable declarations,
including Java field initializers, Kotlin top-level and member property
initializers, and local and anonymous class bodies. Each executable body
is scanned once, even when separate source ranges belong to the same
initializer. Colors are sorted by `call.start` (`REQ-9844`):

- **Call matching**: Inspects `Expr::Call` expressions with positional
  or named arguments whose `inference.call_resolutions` resolves to
  `DefKind::Function(member)` matching either:
- Package `androidx.compose.ui.graphics` with `method_name == "Color"`,
  or
- Package `android.graphics`, class path `["Color"]`, with `method_name`
  equal to `"rgb"` or `"argb"`.
- **Constant evaluation**:
- **Java**: Evaluates each argument through
  `vlie_resolve::constant::constant_value(db, func, arg)`, accepting
  `Byte`, `Short`, `Char`, `Int`, `Long`, `Float`, and `Double`
  constants (including `static final` constant variables and constant
  expressions). Integer channels widen to float when the resolved
  Android overload takes float channels.
- **Kotlin / KotlinScript**: Evaluates arguments through
  `vlie_resolve::constant::kotlin_constant_value`. It reads `const val`
  references from source and classpath libraries and folds signed and
  unsigned numeric expressions, including unsigned literals, companion
  limits, arithmetic, bitwise functions, and explicit conversions. All
  four unsigned widths contribute integer values. Cyclic constant
  references produce no value.
- **Accepted argument forms (`color_of`)**:
- **Packed (`ColorForm::Packed`)**: A single integer value unpacked as
  `0xAARRGGBB` into `[r, g, b, a]` channels divided by `255.0`.
- **Channels (`ColorForm::Channels`)**: Three or four channels that are
  either all integers in `0..=255` or all floats in `0.0..=1.0`. Order
  is `[r, g, b]` or `[r, g, b, a]` unless `method_name == "argb"`
  (`alpha_first = true`), which expects `[a, r, g, b]`. Omitted alpha
  defaults to `1.0`. Named arguments are placed in channel order before
  evaluation.
- **Ranges**: `call` and each argument strip leading trivia via
  `inline_values::identifier_start`. `arguments` lists the range of each
  value as written, without its name, with the place of that value in
  channel order.

### Color presentation (`textDocument/colorPresentation`)

`vlie_ide_decorations::colors::color_presentation` narrows declarations
by the requested range, evaluates only the call with that exact span,
and formats replacement arguments in the call's original `ColorForm`
(`REQ-9845`):

- **`ColorForm::Packed`**: Formats `0xAARRGGBB` as uppercase 8-digit
  hexadecimal, appending an `L` suffix for Java (`0xFFFF0000L`) and no
  suffix for Kotlin (`0xFFFF0000`).
- **`ColorForm::Channels`**: Formats integer channels as clamped
  `0..=255` decimals and float channels as clamped `0.0..=1.0` values
  rounded to three decimal places with a trailing `f` suffix, preserving
  the call's alpha presence and `alpha_first` order.
- **Edit and label**: The returned `textEdit` covers the text from the
  first value to the last and changes the values alone, so the argument
  names, their order, the comments and the layout stay as written.
  `label` is the full call text with that edit applied.

## Failure paths

| Condition                                                      | Result           |
| -------------------------------------------------------------- | ---------------- |
| Unknown URI or library document                                | `[]`             |
| Unresolved call or `Color` in another package                  | No color emitted |
| Non-constant, out-of-range, or invalid channel argument        | No color emitted |
| `colorPresentation` range does not match a detected color call | `[]`             |
| A presentation channel is non-finite                           | `[]`             |
