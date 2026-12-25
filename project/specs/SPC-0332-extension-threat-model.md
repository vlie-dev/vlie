---
id: SPC-0332
artifact: spec
status: live
revised: 2026-12-24
states:
  [
    REQ-0792,
    REQ-8810,
    REQ-8811,
    REQ-8812,
    REQ-8813,
    REQ-8814,
    REQ-8815,
    REQ-8816,
    REQ-8817,
    REQ-8818,
    REQ-1399,
    REQ-1402,
    REQ-1448,
  ]
---

# Extension threat model

## Status

| Aspect               | Current state                                                                                                                                                                                              |
| -------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | **Implemented** for Starlark processor plugins; no other extension kind executes                                                                                                                           |
| Owning crates        | `crates/vlie-starlark` (sandbox), `crates/vlie-def/src/extensions.rs` (query boundary and failure), `crates/vlie-workspace/src/extensions.rs` (discovery and configuration reads), `extensions/` (bundled) |

## Scope

This specification states what extension code may reach, who might abuse
it, how each limit is enforced, and which test checks it. The engine
itself is in `SPC-0330`; the bundled Lombok plugin is in `SPC-0331`.

## Assets

| Asset                                                             | Why it matters                                                      |
| ----------------------------------------------------------------- | ------------------------------------------------------------------- |
| Source files and workspaces outside the analyzed one              | Contain code the user never asked the extension to see              |
| The user's home directory, environment variables, and credentials | Reading them from a cloned repository leaks secrets                 |
| Network, processes                                                | Let code send data out or run native code on a developer or CI host |
| The extension cache and stub cache                                | A shared, persistent store that other analyses trust                |
| Other workspace folders in one process                            | Sources and results of an unrelated project                         |
| Availability of analysis for other files                          | A hang or crash in one extension call must not stop the rest        |

## Actors

| Actor                                       | Capability                                                                                                        |
| ------------------------------------------- | ----------------------------------------------------------------------------------------------------------------- |
| A rule or plugin in the analyzed repository | Ships `.vlie/extensions/<dir>/` with arbitrary `.star` source that the host evaluates on the repository's classes |
| A downloaded pack                           | Third-party code obtained outside the repository                                                                  |
| A tampered package or cache entry           | Replaces an artifact after it was published or stored                                                             |
| A malicious workspace in a shared process   | Tries to read or influence another workspace's analysis                                                           |

## Extension kinds

Starlark processor plugins are the only extension kind the host runs.
The host loads no Starlark rule or script entry point, WebAssembly
(WASI) component, or downloaded package, and it keeps no extension
download, `.cwasm`, or remote-source cache. Each command and each
language server session owns one Salsa database. The immutable extension
host belongs to that database, alongside structural extension inputs
(`ActiveExtensions`, `ExtensionConfigFiles`). The background daemon runs
commands in processes of their own and may serve several language server
sessions in one process (`SPC-0755`), whose databases share no extension
host, input, or result. `vlie lsp` serves several workspace folders from
one database and takes extension selection from the first folder, so an
`always = true` plugin of that folder also runs on the other folders'
Java classes and reads the configuration files found for them. The
extension requirements (`REQ-8810` to `REQ-8817`) apply to every kind.

## Rules for a Starlark processor plugin

| Rule                                                                                                                             | Enforcing mechanism                                                                                                                                                                                                                                                                                    | Checking test                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| -------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Reads only the `ClassDecl` passed to `members`, the configuration files the host reads for it, and the host globals (`REQ-8810`) | `Globals::extended_by` over the standard globals with `LibraryExtension::StructType`, plus the prelude imported in `evaluate()`; `convert::class_value` is the one value passed in                                                                                                                     | `a_plugin_reads_the_class_and_returns_members`, `the_exposed_symbols_are_a_reviewed_documented_list`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| No file-system, network, clock, randomness, environment, or process name is bound (`REQ-8810`, `REQ-1399`)                       | No such function is in the global set; an unbound name fails when the entry file loads                                                                                                                                                                                                                 | `a_plugin_names_no_ambient_capability`, `the_exposed_symbols_are_a_reviewed_documented_list`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| No `load` of another file (`REQ-8812`)                                                                                           | `Dialect { enable_load: false }`                                                                                                                                                                                                                                                                       | `a_plugin_that_loads_another_file_does_not_load`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| No state survives a call (`REQ-8811`)                                                                                            | Each call evaluates in a fresh module heap over the frozen plugin module, so a mutation of module-level data raises `Immutable`                                                                                                                                                                        | `a_plugin_cannot_keep_state_between_calls`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| Bounded loop iterations, calls, heap, and call depth, counted deterministically (`REQ-8813`, `REQ-1398`, `REQ-1402`)             | The evaluator's tick limit (calls and loop and comprehension iterations) and heap limit (peak plus frozen heap) are checked every 1,000 ticks and when a call ends; a cancellation probe stops a call without recording a failure; `MAX_CALL_STACK = 200`                                              | `a_plugin_stops_at_its_tick_budget_the_same_way_each_run`, `a_plugin_stops_at_its_heap_budget`, `a_comprehension_stops_at_the_heap_budget`, `a_comprehension_that_allocates_nothing_stops_at_the_step_budget`, `a_comprehension_loop_stops_identically_on_repeated_runs`, `a_single_statement_past_the_heap_budget_fails`, `a_large_return_value_is_measured_when_the_call_ends`, `a_cancelled_call_is_not_a_plugin_failure`, `a_cancelled_plugin_call_is_not_memoized_as_a_failure`, `a_pending_write_stops_an_in_flight_plugin_call`, `an_entry_file_past_a_budget_does_not_load`, `a_zero_budget_runs_nothing`, `a_plugin_that_recurses_without_bound_fails_instead_of_overflowing` |
| Bounded entry source: size and expression depth (`REQ-8813`)                                                                     | `Extension::load` refuses a source over `MAX_SOURCE_BYTES` (1 MiB) and one holding an expression more than `MAX_EXPRESSION_DEPTH` (500) tokens deep (tokens since the last separator, summed over the enclosing brackets) before the parser runs, because deeper expressions overflow the native stack | `an_entry_file_past_the_size_limit_is_refused`, `an_entry_file_with_a_deep_expression_is_refused_before_parsing`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| Bounded output (`REQ-8813`)                                                                                                      | `convert::output` refuses a result of more than `MAX_OUTPUT_ITEMS` (10,000) members and facts; nesting depth and report messages are capped in `convert.rs`; string and list sizes fall under the heap budget                                                                                          | `a_result_past_the_output_cap_fails_the_plugin`, `an_invalid_member_fails_the_plugin`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| No grant of trust, sync, or build (`REQ-8815`)                                                                                   | The host global and prelude surface is a reviewed list; a name outside it fails the test                                                                                                                                                                                                               | `starlark_host_api_exposes_no_trust_grant_or_sync_capability`, `the_exposed_symbols_are_a_reviewed_documented_list`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| A failed call fails that class only (`REQ-8814`, `REQ-1448`)                                                                     | `ExtensionFailure` in the tracked query discards the plugin's members and facts for the class; `ExtensionFailedCheck` reports `J33058` at the class name                                                                                                                                               | `a_failing_extension_reports_at_its_class_and_nothing_else_changes`, `a_failing_plugin_adds_nothing_and_records_its_failure`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| A failed load refuses that extension only (`REQ-8814`)                                                                           | `collect_extensions` evaluates each entry file and returns a `RefusedExtension` naming the directory and the reason; `vlie check` prints it as a warning and `vlie lsp` logs it                                                                                                                        | `an_extension_that_fails_to_evaluate_is_refused_and_named`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |

Workspace-supplied Starlark requires explicit workspace trust before
evaluation (REQ-0792). A plugin is disabled by `[extensions].disable`
and activated by the rules in `SPC-0330`; a trusted in-project extension
replaces a bundled one with the same `id`.

## Accepted exposures

- **Trusted repository-supplied code influences analysis.** A trusted
  repository’s `.vlie/extensions/` plugin evaluates on that repository’s
  classes and can generate diagnostics and members. The sandbox bounds
  its inputs.
- **Configuration imports read outside the project.** When a manifest
  sets `plugin.config_import`, the host reads files that `import` lines
  name by absolute, `~/`, `<ENV>`, and `archive!/entry` path
  (`REQ-1498`). The repository's author writes both the plugin and the
  configuration file, so the plugin receives the text of any file the
  process can read, such as a file in the home directory, and can return
  it in `report` messages (1,000 bytes each, any number of them) that
  appear in output and CI logs. The host bounds the read, not the
  destination: at most 64 KiB per file and 1,000 files, UTF-8 only, with
  cycles broken; the read itself stops one byte past the cap; and a file
  whose content is not the length its metadata reports, such as a
  `/proc` file, is refused. Nothing is read unless an extension names
  `config_import`; the bundled Lombok plugin does.
- **Wall-clock time and single builtin allocations are not metered.**
  Tick counts (calls and loop iterations) and the peak Starlark heap
  bound work, so results stay deterministic. Both are checked every
  1,000 ticks and when a call ends, so allocation between two checks is
  not stopped as it happens: one builtin call, such as `"x" * n` or
  `[0] * n`, allocates its whole result first. Memory that values such
  as dicts and structs allocate on the native heap is outside the heap
  count.
- **Native recursion is bounded by a token count, not measured.** The
  expression-depth limit is a conservative upper bound on parser and
  compiler recursion; it counts tokens, so a long chain of short tokens
  inside it is refused even where the stack would hold it.
- **In-project plugin sources carry no digest.** Only bundled extensions
  are compiled in. An in-project `.star` file is read from disk as is,
  so a local tamper of the repository changes what runs; the sandbox
  bounds what it can do.

## Failure paths

- **A rule is broken in a call**: the call fails, none of its output
  applies, `J33058 ExtensionFailed` is reported at the class name, and
  other classes, files, and extensions are unaffected.
- **A rule is broken while the entry file loads** (an unbound name,
  `load`, a budget overrun, nesting or size over the limit): the
  extension is refused, `RefusedExtension` names its directory and the
  reason, `vlie check` prints a warning on stderr, `vlie lsp` logs it,
  and the other extensions load.
- **An invalid manifest**: the extension is refused before any of its
  code runs, in the same way.
