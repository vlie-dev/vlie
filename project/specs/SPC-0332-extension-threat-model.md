---
id: SPC-0332
artifact: spec
status: live
revised: 2026-12-23
states: [REQ-8810, REQ-8811, REQ-8812, REQ-8813, REQ-8814, REQ-8815, REQ-8816, REQ-8817, REQ-8818, REQ-1399, REQ-1402, REQ-1448]
---

# Extension threat model

## Status

| Aspect               | Current state                                                                                                                                                                                         |
| -------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | **Implemented** for Starlark processor plugins; no other extension kind executes                                                                                                                      |
| Owning crates        | `crates/vlie-starlark` (sandbox), `crates/vlie-def/src/extensions.rs` (query boundary and failure), `crates/vlie-workspace/src/extensions.rs` (discovery and configuration reads), `extensions/` (bundled) |

## Scope

This specification states what extension code may reach, who might abuse it, how each limit is enforced, and which test checks it. The engine itself is in `SPC-0330`; the bundled Lombok plugin is in `SPC-0331`.

## Assets

| Asset                                                                                          | Why it matters                                                        |
| ---------------------------------------------------------------------------------------------- | --------------------------------------------------------------------- |
| Source files and workspaces outside the analyzed one                                           | Contain code the user never asked the extension to see                |
| The user's home directory, environment variables, and credentials                              | Reading them from a cloned repository leaks secrets                   |
| Network, processes                                                                             | Let code send data out or run native code on a developer or CI host   |
| The extension cache and stub cache                                                             | A shared, persistent store that other analyses trust                  |
| Other workspaces in one process                                                                | Sources and results of an unrelated project                           |
| Availability of analysis for other files                                                       | A hang or crash in one extension call must not stop the rest          |

## Actors

| Actor                                             | Capability                                                                                                          |
| ------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| A rule or plugin in the analyzed repository       | Ships `.vlie/extensions/<dir>/` with arbitrary `.star` source that the host evaluates on the repository's classes   |
| A downloaded pack                                 | Third-party code obtained outside the repository                                                                    |
| A tampered package or cache entry                 | Replaces an artifact after it was published or stored                                                               |
| A malicious workspace in a shared process         | Tries to read or influence another workspace's analysis                                                             |

## Extension kinds

Starlark processor plugins are the only extension kind the host runs. The host loads no Starlark rule or script entry point, WebAssembly (WASI) component, or downloaded package, and it keeps no extension download, `.cwasm`, or remote-source cache. It has no daemon process: one `vlie check` or `vlie lsp` process owns one workspace's Salsa database, and its extension inputs (`ExtensionSet`, `ExtensionConfigFiles`) are fields of that database. Any kind added later is bound by `REQ-8810` to `REQ-8817`, and this specification gains a row for it when it ships.

## Rules for a Starlark processor plugin

| Rule                                                                                                                                  | Enforcing mechanism                                                                                                                                     | Checking test                                                                                                       |
| ------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| Reads only the `ClassDecl` passed to `members`, the `ConfigFile` list its manifest names, and the host globals (`REQ-8810`)           | `engine::globals()` binds `LibraryExtension::StructType` and the prelude only; `convert::class_value` is the one value passed in                        | `a_plugin_reads_the_class_and_returns_members`, `starlark_host_api_exposes_no_trust_grant_or_sync_capability`        |
| No file system, network, clock, randomness, environment, or process name is bound (`REQ-8810`, `REQ-1399`)                            | The global set holds no such function; an unbound name fails at load                                                                                    | `a_plugin_names_no_ambient_capability`                                                                              |
| No `load` of another file (`REQ-8812`)                                                                                                | `Dialect { enable_load: false }`                                                                                                                        | `a_plugin_that_loads_another_file_does_not_load`                                                                     |
| No state survives a call (`REQ-8811`)                                                                                                 | Each call evaluates in a fresh module heap over a frozen plugin module, so a mutation of module-level data raises `Immutable`                           | `a_plugin_cannot_keep_state_between_calls`                                                                          |
| Bounded statements, heap, and call depth, counted deterministically (`REQ-8813`, `REQ-1402`)                                           | `Meter` stops at `Budget::default` (1,000,000 statements, 10 MiB) before a statement runs; `MAX_CALL_STACK = 200`                                        | `a_plugin_stops_at_its_statement_budget_the_same_way_each_run`, `a_plugin_stops_at_its_heap_budget`, `a_plugin_that_recurses_without_bound_fails_instead_of_overflowing` |
| Bounded entry source and output (`REQ-8813`)                                                                                          | `MAX_SOURCE_BYTES` (1 MiB) in the manifest loader; `MAX_DEPTH` and the report message cap in `convert.rs`                                               | `an_invalid_manifest_is_refused`, `an_invalid_member_fails_the_plugin`                                              |
| No grant of trust, sync, or build (`REQ-8815`)                                                                                        | The host global and prelude surface is enumerated and checked by name                                                                                   | `starlark_host_api_exposes_no_trust_grant_or_sync_capability`                                                       |
| A violation fails that class only (`REQ-8814`, `REQ-1448`)                                                                            | `ExtensionFailure` in the tracked query discards the plugin's members and facts for the class; `J33058` is reported at the class name                   | `an_error_fails_the_plugin`, `tests/diagnostics/java/33-compilation`                                                |

A plugin is disabled by `[extensions].disable` and activated by the rules in `SPC-0330`; an in-project extension replaces a bundled one with the same `id`.

## Accepted exposures

- **Repository-supplied code runs without a trust prompt.** A repository's `.vlie/extensions/` plugin evaluates on that repository's classes. The sandbox, not a prompt, bounds it: it reaches only the inputs above, and any result it gives is an in-process diagnostic or member.
- **Configuration imports read outside the project.** When a manifest sets `plugin.config_import`, the host itself reads imported files by absolute, `~/`, `<ENV>`, and `archive!/entry` path (`SPC-0330`). The plugin sees each file's text, and a plugin can place a snippet in a diagnostic message. The host bounds this to files of at most 64 KiB, 1,000 files, UTF-8 only, with cycles broken, and reads nothing unless an extension names `config_import`. The plugin never names a path itself.
- **Wall-clock time is not metered.** Statement counts bound work so results stay deterministic. Comprehension iterations and empty-body loops are not counted; the heap cap catches the allocating ones.
- **In-project plugin sources carry no digest.** Only bundled extensions are compiled in. An in-project `.star` file is read from disk as is, so a local tamper of the repository changes what runs; the sandbox bounds what it can do.

## Failure paths

- **A rule is broken in a call**: the call fails, none of its output applies, `J33058 ExtensionFailed` is reported at the class name, and other classes, files, and extensions are unaffected.
- **An invalid manifest or an entry over the size limit**: the extension is refused before any of its code runs, logged, and printed by `vlie check` as a warning.
