---
id: SPC-0333
artifact: spec
status: live
revised: 2026-12-26
states: [REQ-1432]
---

# Extension interface

## Status

| Field                   | Value                                                                                                       |
| ----------------------- | ----------------------------------------------------------------------------------------------------------- |
| Implementation state    | **Implemented** as a contract: the WIT package and the compatibility rule. No host loads a WebAssembly pack |
| Owning crates / modules | `wit/vlie-ext.wit`, `vlie-ext-abi` (data model, `bridge.rs`, `version.rs`), and its check `tests/it/wit.rs` |

## Scope

This specification defines the WebAssembly binding of the extension
interface: the WIT package a pack is built against, how it mirrors the
`vlie-ext-abi` model, its version, and which versions are accepted. The
model and the Starlark runtime that reads it are in `SPC-0330`, and what
extension code may reach is in `SPC-0332`.

## Boundary

`wit/vlie-ext.wit` and the public types of `vlie-ext-abi` are one
contract in two forms. A pack sees the WIT form, and Vlie's crates see
the Rust form; no semantic crate sees generated bindings. The host
contract (`ExtensionHost`, its descriptors and failures) and the version
types are not part of the binding.

## Behaviour

### Package

The binding is one WIT package, `vlie:ext@2.0.0`, whose version is
`API_VERSION`. It holds:

- `interface types`: the data model.
- `interface semantic`: the host functions a pack may call.
- `world pack`: imports the two interfaces and exports nothing.

### Data model

Names are the Rust names in kebab case, escaped with `%` where WIT
reserves them.

| Rust                            | WIT                                       |
| ------------------------------- | ----------------------------------------- |
| Struct with named fields        | `record`                                  |
| One-field tuple struct          | Type alias                                |
| Enum without payloads           | `enum`                                    |
| Any other enum                  | `variant`                                 |
| Variant case with named fields  | A case holding the record `<case>-<enum>` |
| `SmolStr`, `String`, `Arc<str>` | `string`                                  |
| `Vec`, `Option`, tuple          | `list`, `option`, `tuple`                 |
| `Box<T>`                        | `T`                                       |
| `Type`                          | `type-id`                                 |
| `AnnotationValue`               | `value-id`                                |
| `NestedClassOut.members`        | `list<member-id>`                         |

WIT has no recursive types, so the last three rows are indexes into an
`arena` of types, annotation values and members that travels with the
message holding them. An arena entry names only entries before it, so a
message holds no cycle.

### Host functions

Every function returns `none` when the host can't answer. A syntax node
is an opaque `node-id` that is valid during the call that received it,
and a resolved declaration is its qualified name.

| Function       | Takes                     | Answers                                     |
| -------------- | ------------------------- | ------------------------------------------- |
| `resolve`      | The node of a reference   | The qualified name of the declaration       |
| `resolve-path` | A dotted path             | The qualified name of the declaration       |
| `type-of`      | The node of an expression | Its type, with the arena                    |
| `annotations`  | The node of a declaration | Its annotations, with the arena             |
| `supertypes`   | An arena and a type in it | The direct supertypes, with their arena     |
| `dependencies` | Nothing                   | The group, artifact and version of each one |

No host implements these functions.

### Versioning and compatibility

`API_VERSION` follows SemVer. A minor version adds a field, a kind, a
constructor or a host function; a major version may remove or rename
one. `vlie_ext_abi::compatible(pack)` accepts the version a pack was
built for when its major version equals `API_VERSION`'s and its minor
version is not newer (`REQ-1432`). The patch version doesn't count. A
newer minor version is refused because the pack may use a part this
interface lacks, and an upgrade within a major version keeps every
accepted pack accepted.

A Starlark manifest states a SemVer range instead, which `SPC-0330`
defines.

## Failure paths

A version `compatible` refuses has no other effect: no host loads packs,
so nothing reports it.

## Verification

| Behavior                                                                | Test                                  |
| ----------------------------------------------------------------------- | ------------------------------------- |
| The WIT types and the Rust model match, in both directions              | `crates/vlie-ext-abi/tests/it/wit.rs` |
| The package version is `API_VERSION`                                    | `crates/vlie-ext-abi/tests/it/wit.rs` |
| The world's host functions are a pinned list, with no export            | `crates/vlie-ext-abi/tests/it/wit.rs` |
| Same major and older minor accepted; newer minor or other major refused | `crates/vlie-ext-abi/src/version.rs`  |
| A change under `wit/` selects the `vlie-ext-abi` tests                  | `crates/vlie-xtask/src/verify.rs`     |
