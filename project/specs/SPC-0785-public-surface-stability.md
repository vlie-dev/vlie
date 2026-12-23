---
id: SPC-0785
artifact: spec
status: live
revised: 2026-12-23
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

| Field          | Value |
| -------------- | ----- |
| State          | **Live** as a rule set that contributors apply to every change of a public surface. The guards named under Behaviour verify parts of it. |
| Owning modules | Policy only. The surfaces are owned by `SPC-0230`, `SPC-0750`, `SPC-0760`, `SPC-0770`, `SPC-0330`, and `SPC-0260`. |

## Scope

This specification defines which user-facing surfaces Vlie keeps stable between releases and how a change to one is announced: diagnostic codes, `.vlie.toml`, the command line, the machine-readable output schemas, the extension APIs, and the LSP custom requests and commands.

## Boundary

The policy states obligations on changes. It adds no runtime mechanism. Each surface's content lives in its owning specification.

## Behaviour

### Surfaces and rules

| Surface | Rule | Requirement | Owner |
| :--- | :--- | :--- | :--- |
| Diagnostic codes | A released code keeps its meaning. A retired code is never reused. A renamed code keeps the old code as an alias for at least one minor release. | `REQ-0800`, `REQ-3400` | `SPC-0230`, `SPC-0780` |
| `.vlie.toml` | A key is not removed or redefined in a minor release. A deprecated key warns for at least one minor release before removal. | `REQ-0801` | `SPC-0770` |
| Subcommands, flags, exit codes | Same rule as `.vlie.toml` keys. | `REQ-0802` | `SPC-0750` |
| JSON, SARIF, agent schemas | Same rule as the command surface; the field-key snapshot tests guard the keys. | `REQ-0803`, `REQ-8860` | `SPC-0760` |
| Starlark API, WASI interface | SemVer-versioned. An extension names the version it needs. Vlie supports the current and the previous major version. | `REQ-0804` | `SPC-0330` |
| LSP custom requests and commands | Versioned by the declared client protocol. | `REQ-0805` | `SPC-0260` |

### Release classification

- Before 1.0, a minor release may break a surface only with an entry under a `Breaking` heading in `CHANGELOG.md` (`REQ-0806`). The heading sits in the release section next to `Added`, `Changed`, and `Fixed`.
- From 1.0, a breaking change ships in a major release.
- A contributor classifies each change to a surface in this table as compatible or breaking when proposing it.

### Existing guards

- The field-key snapshot tests in `src/output/tests.rs` and `src/agent.rs` fail when an output key changes.
- `vlie_starlark::API_VERSION` and the manifest `extension.api` range gate extension loading (`SPC-0330`).
- `.vlie.toml` carries `schema_version`, and a newer value is a configuration error (`SPC-0770`).
- `SPC-1000` lists the permanently unassigned Java codes, which stay unassigned.

## Failure paths

A change that breaks a surface without the required `Breaking` entry, or that reuses a retired diagnostic code, is rejected in review.
