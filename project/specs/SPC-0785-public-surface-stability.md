---
id: SPC-0785
artifact: spec
status: live
revised: 2026-12-26
states:
  [
    REQ-0800,
    REQ-0801,
    REQ-0802,
    REQ-0803,
    REQ-0804,
    REQ-0805,
    REQ-0806,
    REQ-3400,
    REQ-8860,
  ]
---

# Public surface stability

## Status

| Field          | Value                                                                                                                                                              |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| State          | **Live** as a rule set that contributors apply to every change of a public surface. The guards named under Behaviour verify parts of it.                           |
| Owning modules | Policy only. The surfaces are owned by `SPC-0230`, `SPC-0750`, `SPC-0760`, `SPC-0770`, `SPC-0330`, `SPC-0333`, `SPC-0260`, `SPC-0268`, `SPC-0880`, and `SPC-0780`. |

## Scope

This specification defines which user-facing surfaces Vlie keeps stable
between releases and how a change to one is announced: diagnostic codes,
`.vlie.toml`, the command line, the machine-readable output schemas, the
extension APIs, and the LSP custom requests and commands.

## Boundary

The policy states obligations on changes. It adds no runtime mechanism.
Each surface's content lives in its owning specification.

## Behaviour

### Surfaces and rules

Each row is an obligation on whoever changes the surface. The last
column states what the surface offers today.

| Surface                          | Obligation                                                                                                                                                                    | Requirement            | Owner                              | Today                                                                                                                                                                                                    |
| :------------------------------- | :---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | :--------------------- | :--------------------------------- | :------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Diagnostic codes                 | A released code keeps its meaning and a retired code is never reused. A change that renames a code adds the old code as an alias and keeps it for at least one minor release. | `REQ-0800`, `REQ-3400` | `SPC-0230`, `SPC-0780`             | Retired Java codes stay unassigned (`SPC-1000`). Splits and merges keep the old code as deprecated (`REQ-3406`). No generic alias table exists.                                                          |
| `.vlie.toml`                     | A change does not remove or redefine a key in a minor release. A change that deprecates a key adds a warning and keeps the key for at least one minor release.                | `REQ-0801`             | `SPC-0770`                         | `schema_version` rejects a newer file. Unknown keys are ignored without a warning.                                                                                                                       |
| Subcommands, flags, exit codes   | Same obligation as `.vlie.toml` keys.                                                                                                                                         | `REQ-0802`             | `SPC-0750`                         | Defined in `SPC-0750`.                                                                                                                                                                                   |
| JSON, SARIF, agent schemas       | Same obligation as the command surface.                                                                                                                                       | `REQ-0803`, `REQ-8860` | `SPC-0760`                         | Field-key snapshot tests guard the keys.                                                                                                                                                                 |
| Starlark API                     | The API stays SemVer-versioned and an extension names the version it needs. A change that adds a new major version keeps the previous major version loading.                  | `REQ-0804`             | `SPC-0330`                         | The manifest `extension.api` range must match either API 2.0.0 or 1.5.0. The script API has its own version, 0.1.0, and marks each call stable or experimental.                                          |
| WebAssembly extension binding    | The `vlie:ext` WIT package stays SemVer-versioned. A release accepts a pack of its major version whose minor version is not newer than its own.                               | `REQ-1432`             | `SPC-0333`                         | `vlie:ext@2.0.0` in `wit/vlie-ext.wit`. The Wasmtime host admits compatible pinned binary components and executes the import-only world.                                                                 |
| LSP custom requests and commands | Every observable custom surface change raises the Vlie client protocol; replacements overlap for one protocol version.                                                        | `REQ-0805`             | `SPC-0260`, `SPC-0268`, `SPC-0880` | The server advertises protocol 13 and feature lists under `experimental.vlie`; `cargo xtask check-editor-protocol` checks wire declarations, argument mappings, and payload encoders and decoders in CI. |

### Release classification

The editor protocol guard identifies the wire ranges by their current
owners and also reads their former locations when the base revision uses
the unsplit crates. It compares the advertised request and command
catalogs and the custom payload definitions across that move. The
advertised command names must agree with the dispatch registry. Request
and notification method references are resolved to the literal wire
names. A method compiled only for tests or the `test-utils` feature is
excluded, while subsequent production declarations remain part of the
comparison.

- A contributor classifies each change to a surface in this table as
  compatible or breaking when proposing it.
- Before 1.0, a release (a `0.0.N-pre-alpha` pre-alpha release or a
  minor release) may break a surface only with an entry under a
  `Breaking` heading in its `CHANGELOG.md` section (`REQ-0806`). The
  heading comes first, before `Added`. `cargo xtask release-notes`
  places a breaking commit there. This is the only exception to the
  obligations above, and it never permits reusing a retired diagnostic
  code.
- From 1.0, a breaking change ships in a major release.

## Failure paths

A change that breaks a surface without the required `Breaking` entry, or
that reuses a retired diagnostic code, is rejected in review.
