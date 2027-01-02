---
id: SPC-0520
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-2100,
    REQ-2101,
    REQ-2102,
    REQ-2103,
    REQ-2104,
    REQ-2105,
    REQ-2106,
    REQ-2152,
  ]
---

# The type printer

## Status

| Field                   | Value                                                                                                                                                                                        |
| ----------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| State                   | Implemented                                                                                                                                                                                  |
| Owning crate and module | `vlie-type-display`: `crates/infer/vlie-type-display/src/type_printer.rs` (re-exported as `vlie_type_display::{TypePrinter, TypePart}` and `vlie_inference_bodies::{TypePrinter, TypePart}`) |
| Parent specification    | `SPC-0500` (type representation)                                                                                                                                                             |
| Related specifications  | `SPC-0530` (Kotlin core and JVM mapped types), `SPC-0310` (hover and signature help), `SPC-0860` (inlay hints)                                                                               |

`TypePrinter` and structured `TypePart` rendering cover all 13
`TypeKind` variants, Kotlin and Java styles, nullability suffixes,
parenthesization, short and qualified `FqName` formatting, mapped-type
spelling in the requesting file's language, capture numbering and
self-placeholder decoding, and depth truncation.

## Scope

This specification defines `TypePrinter` and `TypePart`, which render
interned `Type` and `TypeArg` values as human-readable text (or
clickable declaration-linked parts) for diagnostics, hover, signature
help, and inlay hints in Kotlin or Java style. It is a child of
`SPC-0500`.

## Boundary

- `TypePrinter` and `TypePart` live in `vlie-type-display`
  (`type_printer.rs`) and are re-exported at the crate roots of
  `vlie-type-display` and `vlie-inference-bodies`.
- `Type` does not implement `std::fmt::Display` because rendering a
  Salsa-interned type requires `&dyn Db` (to resolve class and
  type-parameter names) together with a caller-selected language style,
  which `Display` cannot accept without hidden global state or guessing.
- One `TypePrinter` owns formatting for both Kotlin and Java rather than
  separate per-language formatters, so diagnostics, hover, signature
  help, and inlay hints share one traversal, depth-truncation policy,
  name-formatting rule, and `TypePart` merging pass while varying
  surface syntax through `use_kotlin_style`.
- Type-parameter names are resolved through
  `vlie_hir_queries::class_type_params(db, ClassViewKey::POOL, owner)`
  (which covers source classes, bytecode classes, local classes, and
  method type-parameter owners), falling back to `T<index>` when
  unavailable.
- `TypePrinter` does not take a compilation `ClassViewKey`; it always
  reads parameter names from `ClassViewKey::POOL`.

```rust
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypePart<'db> {
 pub text: String,
 pub names: Option<vlie_salsa::TypeId<'db>>,
}

pub struct TypePrinter<'db> {
 db: &'db dyn Db,
 max_depth: usize, // default: 3
 use_kotlin_style: bool, // default: true
 use_short_names: bool, // default: true
 captures: RefCell<CaptureState<'db>>,
}

impl<'db> TypePrinter<'db> {
 pub fn new(db: &'db dyn Db) -> Self;
 pub fn with_max_depth(mut self, depth: usize) -> Self;
 pub fn with_kotlin_style(mut self, yes: bool) -> Self;
 pub fn with_short_names(mut self, yes: bool) -> Self;

 pub fn display_type(&self, ty: Type<'db>) -> String;
 pub fn display_parts(&self, ty: Type<'db>) -> Vec<TypePart<'db>>;
 pub fn display_type_arg(&self, arg: &TypeArg<'db>) -> String;
}
```

## Behaviour

### Defaults and structured output

- `TypePrinter::new(db)` defaults to `max_depth = 3`,
  `use_kotlin_style = true`, and `use_short_names = true` (REQ-2100).
- `display_parts` returns `Vec<TypePart<'db>>`, merging adjacent unnamed
  text chunks and attaching `names: Some(type_id)` to each rendered
  `Applied` class name so editor features (hover, inlay hints) can link
  rendered types to their declarations. `display_type` concatenates
  `display_parts`.

### Display per kind

All 13 `TypeKind` variants render as follows (REQ-2101):

| `TypeKind`                               | Kotlin style (`use_kotlin_style = true`)                                                                          | Java style (`use_kotlin_style = false`)                                                                           |
| ---------------------------------------- | ----------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------- |
| `Error`                                  | `<error>`                                                                                                         | `<error>`                                                                                                         |
| `Never`                                  | `Nothing`                                                                                                         | `<never>`                                                                                                         |
| `Unit`                                   | `Unit`                                                                                                            | `void`                                                                                                            |
| `Primitive(Int)`                         | `Int`, or `kotlin.Int` when `use_short_names` is `false`                                                          | `int`                                                                                                             |
| `IntegerLiteral(_)`                      | `Int`, or `UInt` for an unsigned constant                                                                         | `Int`, or `UInt` for an unsigned constant                                                                         |
| `Applied { base, args, outer: None }`    | `List<String>`                                                                                                    | `List<String>`                                                                                                    |
| `Applied { base, args, outer: Some(o) }` | `<outer>.Inner<Args>` (inner uses simple name)                                                                    | `<outer>.Inner<Args>` (inner uses simple name)                                                                    |
| `Array(T)`                               | `Array<T>` (`IntArray`, `kotlin.IntArray` for a primitive `T`)                                                    | `T[]`                                                                                                             |
| `Function`                               | `Recv.(P1, P2) -> R` (optional `suspend ` prefix and `Recv.` receiver)                                            | `Recv.(P1, P2) -> R` (optional `suspend ` prefix and `Recv.` receiver)                                            |
| `TypeParam { owner, index }`             | Declared parameter name, else `T<index>`                                                                          | Declared parameter name, else `T<index>`                                                                          |
| `Intersection([A, B])`                   | `A & B`                                                                                                           | `A & B`                                                                                                           |
| `Flexible { lower, .. }`                 | Renders `lower`'s kind (suffix comes from outer `Nullability`)                                                    | Renders `lower`'s kind                                                                                            |
| `InferVar { .. }`                        | `<postponed>` (fixup turns leaked vars into `Error` -> `<error>`)                                                 | `<postponed>`                                                                                                     |
| `Captured { upper, lower, .. }`          | `capture#<n> of ?`, `capture#<n> of ? extends U`, or `capture#<n> of ? super L` (`capture#<n>` on self-reference) | `capture#<n> of ?`, `capture#<n> of ? extends U`, or `capture#<n> of ? super L` (`capture#<n>` on self-reference) |

`Captured` assigns each distinct capture (keyed by its identity
`(owner, index, site)`) a 1-based number (`capture#1`, `capture#2`, ...)
in order of first appearance across all `display_*` calls on the same
`TypePrinter` instance, so distinct captures within a single diagnostic
message stay distinguishable while repeated occurrences of the same
capture — including one read through the bound of a capture it is
mutually bounded with — keep the same number. Outside its own bound, a
capture renders from its bounds as `capture#<n> of ? super L` when
`lower` is `Some(L)`, `capture#<n> of ?` when `lower` is `None` and
`upper` is `java.lang.Object`, and `capture#<n> of ? extends U`
otherwise. While rendering a capture's bound, `TypePrinter` pushes
`((owner, index, site), n)` onto an active-capture stack; any recursive
reference to an active capture — either directly by matching
`(owner, index, site)` or through a capture self-placeholder decoded
with `Type::decode_capture_placeholder` — renders as `capture#<n>` (for
example, `capture#1 of ? extends Enum<capture#1>`). A decoded
placeholder with no matching enclosing capture falls back to
`display_type_param` for its underlying parameter index. In Kotlin
style, `Array(Primitive(Int))` renders as `IntArray` (`kotlin.IntArray`
when `use_short_names` is `false`), `Array(Primitive)` stands only for a
JVM `int[]`; a Kotlin array of `Int` elements, a literal `[1, 2, 3]` or
`T[]` with `T` solved to `Int`, is `Array(kotlin.Int)` and renders as
`Array<Int>`. The other primitive arrays render likewise as
`BooleanArray`, `ByteArray`, `ShortArray`, `LongArray`, `FloatArray`,
`DoubleArray`, and `CharArray`.

### Nullability suffix and parenthesization

- **Kotlin style** appends a nullability suffix after the rendered kind
  (REQ-2102):

| `Nullability` | Suffix   | Example   |
| ------------- | -------- | --------- |
| `NotNull`     | _(none)_ | `String`  |
| `Nullable`    | `?`      | `String?` |
| `Unknown`     | `!`      | `String!` |

- **Java style** suppresses all nullability suffixes (`""`), because
  Java surface syntax has no `?` or `!` markers.
- **Parenthesization** (REQ-2104): When a non-empty nullability suffix
  is present (Kotlin style only), `Function` and `Intersection` types
  are wrapped in parentheses so `((Int) -> Unit)?` and `(A & B)?` stay
  distinct from `(Int) -> Unit?` and `A & B?`. A non-empty nullable
  `Intersection` whose every component is already `Nullable` (`I? & J?`)
  suppresses the redundant outer `(...)?`.

### Type argument display

`display_type_arg` renders `TypeArg` variants according to style
(REQ-2103):

| `TypeArg`          | Kotlin style | Java style    |
| ------------------ | ------------ | ------------- |
| `Invariant(T)`     | `T`          | `T`           |
| `Covariant(T)`     | `out T`      | `? extends T` |
| `Contravariant(T)` | `in T`       | `? super T`   |
| `Star`             | `*`          | `?`           |

### Short vs. qualified names

When `use_short_names` is `true`, a class name is the last segment of
`FqName::class_path` (`String`, or `<empty>` if the path is empty)
(REQ-2106). When `false`, it is `package.Outer.Inner` (omitting the
leading dot when `package` is empty). For
`Applied { outer: Some(outer), .. }`, `outer` is rendered recursively
and the inner class always appends `.SimpleName`. With `use_short_names`
set to `false`, a Kotlin primitive renders as `kotlin.Int`. Java style
always emits `int`.

### Mapped-type spelling

The class name of an `Applied` base is spelled in the language of the
requesting file (REQ-2152):

- **Kotlin style** renders a mapped JVM class by its Kotlin name, using
  `vlie_metadata_kotlin::kotlin_mapped_name`:
  `java.util.List<java.lang.String>` reads `List<String>` (short) or
  `kotlin.collections.List<kotlin.String>` (qualified).
- **Java style** renders a mapped Kotlin class by its JVM name, using
  `vlie_declaration_types::jvm_mapped_name` for the JVM platform:
  `kotlin.collections.List<kotlin.String>` reads `List<String>` (short)
  or `java.util.List<java.lang.String>` (qualified).
- A class that is not mapped renders its stored `FqName` in both styles.
- `TypePart::names` stays the underlying `TypeId`, so a link targets the
  declaration the type holds, whichever spelling the text shows.

### Depth truncation

Whenever `write_type` enters with `depth >= max_depth`, it emits `...`
instead of recursing further (REQ-2105). Depth increments by 1 when
descending into:

- `Applied` type arguments and `Applied.outer`,
- `Array` element type,
- `Function` receiver, parameter types, and return type,
- `Intersection` components,
- `Captured` upper or lower bound,
- `Flexible.lower`: the flexible type emits `...` when
  `depth + 1 >= max_depth` and otherwise renders `lower`'s kind at
  `depth + 1`, so a leaf `lower` never renders past `max_depth`.

## Failure paths

Unresolved names, cyclic type definitions, and malformed signatures
lower to `TypeKind::Error`, which suppresses cascading type-mismatch
diagnostics while preserving downstream inference progress. Recursive
type traversal and constraint solving enforce bounded depth and cycle
guards, and Salsa cancellation unwinds cleanly.
