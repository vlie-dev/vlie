---
id: SPC-0332
artifact: spec
status: live
revised: 2026-12-31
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

| Aspect               | Current state                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| -------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | **Implemented** for Starlark processor plugins, transaction-staging scripts, file-filtered transforms with explicit host-controlled application, and admitted WebAssembly components; library discovery and sandboxed loading exist for repository rule files (`vlie check` and `vlie lsp` do not run them)                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| Owning crates        | `crates/ext/vlie-extension-starlark` (sandbox, rule evaluation), `crates/ext/vlie-extension-wasm` (component admission and runtime), `crates/frontend/vlie-extension-declarations/src/extensions.rs` (query boundary and failure), `crates/workspace/vlie-workspace-extensions/src/extensions.rs` (discovery and configuration reads), `crates/workspace/vlie-workspace-extensions/src/rules.rs` (repository rule discovery), `crates/workspace/vlie-workspace-extensions/src/scripts.rs` (script discovery), `crates/ext/vlie-script` (script host and bindings), `crates/ext/vlie-script-api` (binding declarations and documentation), `crates/ext/vlie-script-execution` (run state, limits, staged editing and validation), `extensions/` (bundled) |

## Scope

Confined daemon attachments treat workspace-provided scripts and
extensions as untrusted and refuse changes to the daemon trust list
(`SPC-0755`). The worker reads script files through authorized
regular-file handles (SPC-0140).

This specification states what extension code may reach, who might abuse
it, how each limit is enforced, and which test checks it. The engine and
the script host are in `SPC-0330`; the bundled Lombok plugin is in
`SPC-0331`. The WebAssembly host is in `SPC-0333`.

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

| Actor                                                                      | Capability                                                                                                                            |
| -------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------- |
| A plugin, script, transform, or repository rule in the analyzed repository | Ships `.vlie/extensions/<dir>/` or `*.star` files under `[starlark].rule_dirs` (default `.vlie/rules/`) with arbitrary `.star` source |
| A downloaded pack                                                          | Third-party code obtained outside the repository                                                                                      |
| A tampered package or cache entry                                          | Replaces an artifact after it was published or stored                                                                                 |
| A malicious workspace in a shared process                                  | Tries to read or influence another workspace's analysis                                                                               |

## Extension kinds

The host runs Starlark processor plugins, which analysis calls, and
scripts and transforms, which a caller runs on demand. The rules for a
script also apply to transforms. A transform's `applies_to` narrows file
candidates but is not an access boundary. Repository rule-file discovery
(`vlie-workspace-extensions::rules`) and sandboxed module loading
(`vlie-extension-starlark::RuleModule`) exist as library functions that
share the plugin sandbox, but neither `vlie check` nor `vlie lsp`
invokes them and a repository rule file produces no diagnostics. The
host also admits WebAssembly components bound to the import-only
`vlie:ext` world (`SPC-0333`). Workspace discovery reads Starlark
manifests and sources. `WasmHost::load` accepts pinned binary components
from its caller and caches compiled `.cwasm` artifacts under the
configured private user cache directory
(`<configured_user_cache_dir>/wasm/`, `SPC-0333`), failing closed to
uncached compilation when no private cache root is configured. The host
keeps no extension download or remote-source cache. Each command-only
workspace and language server session owns a Salsa database. A
compatible finite check or query attached to an editor reads its
revision after verifying configuration and trust. A command with
incompatible settings uses its own disk revision and extension host. The
immutable extension host belongs to the database, alongside structural
extension inputs (`ActiveExtensions`, `ExtensionConfigFiles`). The
background daemon serves compatible finite calls on retained workspace
revisions and may serve several language server sessions in one process
(`SPC-0755`). Databases of unrelated workspaces share no extension host,
input, or result. `vlie lsp` serves several workspace folders from one
database and takes extension selection from the first folder, so an
`always = true` plugin of that folder also runs on the other folders'
Java classes and reads the configuration files found for them. The
extension requirements (`REQ-8810` to `REQ-8817`) apply to every kind.

## Rules for a Starlark processor plugin

| Rule                                                                                                                             | Enforcing mechanism                                                                                                                                                                                                                                                                                                                                | Checking test                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| -------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Reads only the `ClassDecl` passed to `members`, the configuration files the host reads for it, and the host globals (`REQ-8810`) | `sandbox::globals_builder` over the standard globals with `LibraryExtension::StructType`, plus the prelude imported in `evaluate()`; `convert::class_value` is the one value passed in                                                                                                                                                             | `a_plugin_reads_the_class_and_returns_members`, `the_exposed_symbols_are_a_reviewed_documented_list`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| No file-system, network, clock, randomness, environment, or process name is bound (`REQ-8810`, `REQ-1399`)                       | No such function is in the global set; an unbound name fails when the entry file or rule file loads                                                                                                                                                                                                                                                | `a_plugin_names_no_ambient_capability`, `the_exposed_symbols_are_a_reviewed_documented_list`, `rule_file_globals_expose_no_ambient_capabilities`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| No `load` of another file (`REQ-8812`)                                                                                           | `Dialect { enable_load: false }`                                                                                                                                                                                                                                                                                                                   | `a_plugin_that_loads_another_file_does_not_load`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| No state survives a call (`REQ-8811`)                                                                                            | Each call evaluates in a fresh module heap over the frozen plugin module, so a mutation of module-level data raises `Immutable`                                                                                                                                                                                                                    | `a_plugin_cannot_keep_state_between_calls`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| Bounded loop iterations, calls, heap, and call depth, counted deterministically (`REQ-8813`, `REQ-1398`, `REQ-1402`)             | The evaluator's tick limit (calls and loop and comprehension iterations) and heap limit (peak plus frozen heap) are checked every 1,000 ticks and when a call ends; a cancellation probe stops a call without recording a failure; `MAX_CALL_STACK = 200`                                                                                          | `a_plugin_stops_at_its_tick_budget_the_same_way_each_run`, `a_plugin_stops_at_its_heap_budget`, `a_comprehension_stops_at_the_heap_budget`, `a_comprehension_that_allocates_nothing_stops_at_the_step_budget`, `a_comprehension_loop_stops_identically_on_repeated_runs`, `a_single_statement_past_the_heap_budget_fails`, `a_large_return_value_is_measured_when_the_call_ends`, `a_cancelled_call_is_not_a_plugin_failure`, `a_cancelled_plugin_call_is_not_memoized_as_a_failure`, `a_pending_write_stops_an_in_flight_plugin_call`, `an_entry_file_past_a_budget_does_not_load`, `a_zero_budget_runs_nothing`, `a_plugin_that_recurses_without_bound_fails_instead_of_overflowing` |
| Bounded entry source: size and expression depth (`REQ-8813`)                                                                     | `Extension::load` refuses a source over `MAX_SOURCE_BYTES` (1 MiB) and one that nests more than `MAX_EXPRESSION_DEPTH` (500) tokens deep (tokens since the last separator, summed over the enclosing brackets, lambdas, `elif` branches and blocks) or holds an f-string before the parser runs, because deeper nesting overflows the native stack | `an_entry_file_past_the_size_limit_is_refused`, `an_entry_file_with_a_deep_expression_is_refused_before_parsing`, `nesting_without_brackets_is_refused_before_parsing`, `a_continued_string_hides_no_nesting`, `an_f_string_is_refused_before_parsing`, `line_continuations_and_deep_blocks_are_refused_before_parsing`                                                                                                                                                                                                                                                                                                                                                                |
| Bounded output (`REQ-8813`)                                                                                                      | `convert::output` refuses a result of more than `MAX_OUTPUT_ITEMS` (10,000) members and facts (including nested members) or more than `MAX_OUTPUT_NODES` (100,000) visited values (stopping DAG amplification); nesting depth and report messages are capped in `convert.rs`; string and list sizes fall under the heap budget                     | `a_result_past_the_output_cap_fails_the_plugin`, `an_invalid_member_fails_the_plugin`, `dag_amplification_and_nested_members_are_capped_in_conversion`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| No grant of trust, sync, or build (`REQ-8815`)                                                                                   | The host global and prelude surface is a reviewed list; a name outside it fails the test                                                                                                                                                                                                                                                           | `starlark_host_api_exposes_no_trust_grant_or_sync_capability`, `the_exposed_symbols_are_a_reviewed_documented_list`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| A failed call fails that class only (`REQ-8814`, `REQ-1448`)                                                                     | `ExtensionFailure` in the tracked query discards the plugin's members and facts for the class; `ExtensionFailedCheck` reports `J33058` at the class name                                                                                                                                                                                           | `a_failing_extension_reports_at_its_class_and_nothing_else_changes`, `a_failing_plugin_adds_nothing_and_records_its_failure`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| A failed load refuses that extension only (`REQ-8814`)                                                                           | `collect_extensions` evaluates each entry file and returns a `RefusedExtension` naming the directory and the reason; `vlie check` prints it as a warning and `vlie lsp` logs it                                                                                                                                                                    | `an_extension_that_fails_to_evaluate_is_refused_and_named`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |

## Rules for a WebAssembly component

| Rule                                                                            | Enforcing mechanism                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    | Checking test                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| :------------------------------------------------------------------------------ | :----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | :----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| No filesystem, network, clock, random, environment or process access (REQ-8810) | Generated WIT-only linker, no WASI, validated interface name and version                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | `capability_imports_and_runtime_loading_are_refused_at_admission`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| No state lives beyond a call (REQ-8811, REQ-8817)                               | Fresh store and instance per call, workspace-owned host, and cancellation probe scoped to the calling thread                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           | `every_call_starts_with_fresh_state_and_repeatable_fuel`, `cancellation_from_an_import_unwinds_after_guest_execution`, `a_pack_cannot_observe_a_same_named_pack_in_another_workspace`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| No runtime loading (REQ-8812)                                                   | No module or component loader import, binary-only admission before execution                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           | `capability_imports_and_runtime_loading_are_refused_at_admission`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| Metered deterministic execution, bounded sources and growth (REQ-8813)          | Engine settings, source, nesting and expanded-instantiation checks, fuel, aggregate memory and table limits, entity and handle counts, per-import and aggregate lifting fuel, and guest stack bound in SPC-0333. The import-only world returns no declaration data                                                                                                                                                                                                                                                                                                                                                                                     | `engine_settings_are_deterministic`, `exhausted_calls_are_repeatable_and_other_packs_continue`, `tampered_and_oversized_components_are_refused_before_compilation`, `shared_memory_is_refused`, `recursive_calls_and_table_allocations_are_bounded`, `excessively_nested_binary_code_is_refused_before_compilation`, `expanded_instantiations_are_bounded_before_compilation`, `repeated_component_input_is_bounded_before_compilation`, `admitted_component_values_travel_through_arguments_and_aliases`, `core_instance_count_is_bounded`, `memory_count_is_bounded`, `table_count_is_bounded`, `memory_is_charged_across_all_core_instances`, `host_import_lifting_is_bounded`, `total_host_import_input_is_bounded`, `data_initialization_has_a_portable_exact_fuel_count` |
| An isolated, named failure (REQ-8814)                                           | `LoadError` names the pack and rejected import, recorded by `CollectedExtensions::admit_pack` in `RefusedExtension`. A failed invocation discards its store and returns a rule-specific `PluginFailure`, reported as `J33058`                                                                                                                                                                                                                                                                                                                                                                                                                          | `failed_wasm_calls_report_warnings_and_other_extensions_continue`, `a_refused_pack_is_reported_by_the_workspace_with_its_import`, `capability_imports_and_runtime_loading_are_refused_at_admission`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| Reviewed host surface (REQ-8815)                                                | Bindings generated from WIT. The ABI test pins every import, parameter and result in SPC-0333                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | `the_world_imports_the_semantic_functions_and_exports_nothing`, `capability_imports_and_runtime_loading_are_refused_at_admission`, `every_semantic_import_polls_cancellation_and_returns_none`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| Pinned artifact (REQ-8816)                                                      | SHA-256 verification before Wasmtime compiles the bytes, and admission accepts only binary components                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  | `tampered_and_oversized_components_are_refused_before_compilation`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| Compiled-pack disk cache isolation, key binding, and integrity                  | Private user cache root with no `/tmp` fallback; Unix owner-only-writable (`geteuid()`, no group/world write bits, created `0700`/`0600`) checks and `O_NOFOLLOW` and `O_NONBLOCK` open, and Windows reparse-point refusal (`FILE_FLAG_OPEN_REPARSE_POINT` and `FILE_FLAG_BACKUP_SEMANTICS`); key binds pack SHA-256, `wasmtime` version, and engine configuration hash; 64 MiB cap on both reads and writes and envelope magic/key/length/SHA-256 check before `Component::deserialize`; atomic temp-file rename only after import validation; post-deserialization import re-validation; unsafe or corrupt entries fail closed to source compilation | `cached_pack_deserializes_on_second_load_without_compiling`, `changing_wasmtime_version_or_engine_config_hash_misses_cache`, `truncated_and_tampered_cache_files_fall_back_to_compiling_and_replace_entry`, `unreadable_mismatched_and_deserialization_error_cache_entries_fall_back`, `unsafe_and_unwritable_cache_directories_fail_closed`, `concurrent_cache_loads_never_observe_partial_files`, `refused_pack_is_never_cached_and_symlink_cache_entry_is_ignored`                                                                                                                                                                                                                                                                                                          |

## Rules for a script

A script runs in the plugin sandbox: the same dialect, the same absence
of file-system, network, clock, and process names, the same bounds on
source size and expression depth, and the same tick and heap metering.
These rules differ:

| Rule                                                                                                                  | Enforcing mechanism                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              | Test                                                                                                                                                                            |
| --------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Reads the loaded workspace and its libraries; writes require an explicit trusted transaction (`REQ-8810`, `REQ-8815`) | The calls are those declared in the `vlie-script-api` catalog, which `api()` and the published `crates/ext/vlie-script-api/reference.md` list; `every_binding_is_declared_with_its_signature` fails for an undeclared one. A call that reads is a query over a snapshot. `rename_preview` and `codeActions` return edits as data, and `ctx.edits` and `tx` stage validated transactions without writing files; only an explicit trusted `commit` invokes the host writer after the script ends (SPC-0350)                                        | `crates/ext/vlie-script-api/src/lib.rs`, `tests/crates/vlie-script-tests/tests/it/api.rs`                                                                                       |
| No value outlives the run (`REQ-0783`, `REQ-8811`)                                                                    | Host values own their data and share the run's handle; the evaluator's heap is dropped with the run                                                                                                                                                                                                                                                                                                                                                                                                                                              | `tests/crates/vlie-script-tests/tests/it/limits.rs`                                                                                                                             |
| Bounded ticks, heap, wall-clock time, and result size (`REQ-8813`, `REQ-0784`, `REQ-0785`)                            | `Limits`: host calls and the items they return are charged as ticks, including edits and their replacement bytes, and the sum with the evaluator's own is compared at each host call and at the end; a watching thread cancels the run's queries and its analysis workers at the deadline, which covers the run and not the load before it; a result over 60,000 characters fails with its exact rendered size (memoizing shared compound values and large scalars by identity so shared DAGs and repeated payloads do not expand exponentially) | `tests/crates/vlie-script-tests/tests/it/limits.rs`, `tests/crates/vlie-script-tests/tests/it/cancellation.rs`                                                                  |
| No code of a script runs in a refused invocation (`REQ-0789`)                                                         | The host finds the one `ARGS` declaration in the syntax tree and evaluates that statement alone, without `workspace`; a packaged script's declaration is its manifest's                                                                                                                                                                                                                                                                                                                                                                          | `tests/crates/vlie-script-tests/tests/it/arguments.rs`                                                                                                                          |
| A script file named on the command line is a regular file of at most 1 MiB (`REQ-8813`)                               | `vlie_workspace_extensions::read_source_file` opens a regular-file handle through the common filesystem boundary and reads no more than the bound                                                                                                                                                                                                                                                                                                                                                                                                | `tests/crates/vlie-tests/tests/it/script_cli.rs`                                                                                                                                |
| A repository's `.vlie.toml` can't lift the bounds without end                                                         | `[starlark]` budgets have maximum values (`SPC-0770`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            | `crates/workspace/vlie-project-model/src/config.rs`                                                                                                                             |
| A repository's script doesn't run before the user trusts the workspace (`REQ-0792`)                                   | `collect_scripts` skips an untrusted workspace's directories unread; `vlie run` refuses a `.star` file inside one                                                                                                                                                                                                                                                                                                                                                                                                                                | `tests/crates/vlie-tests/tests/it/script_cli.rs`                                                                                                                                |
| Exploring the API reaches no workspace and names no script of an untrusted one (`REQ-0792`)                           | A script that only calls `api` or `skills` runs over an empty database and ends at its first read; `list_scripts` reads manifests alone and skips an untrusted workspace's directories unread                                                                                                                                                                                                                                                                                                                                                    | `tests/crates/vlie-script-tests/tests/it/api.rs`, `tests/crates/vlie-workspace-extensions-tests/tests/it/script_discovery.rs`, `tests/crates/vlie-tests/tests/it/script_cli.rs` |
| A script a repository ships can't pose as a bundled one                                                               | A project script that takes a bundled script's name is refused, unless its extension replaces the bundled one by `id`, which needs trust                                                                                                                                                                                                                                                                                                                                                                                                         | `tests/crates/vlie-workspace-extensions-tests/tests/it/script_discovery.rs`                                                                                                     |

A returned transform transaction gives the caller edits as data. The CLI
previews the diff by default and changes source files only when its
caller supplies `--apply` (`REQ-0644`, `REQ-0667`). The host admits
written source, runs the semantic gate, and passes the validated
physical transaction to the atomic writer. That writer enforces disk
hashes, the dirty-file guard and the unsaved-buffer refusal
(`SPC-0350`). Only the caller can request a complete diff file using
`--diff` or waive the dirty-file guard with `--allow-dirty`. An MCP
caller of a transform gets the same admission, gate and writer in its
`dry_run` and `commit` modes in an unconfined attachment, writes only
with `commit` in a trusted workspace, and is refused in `read_only`
(`REQ-6221`). Confined MCP sessions accept read-only evaluation and
dry-run previews, and refuse commits per call. Confined workers publish
a `--diff` file relative to an authorized workspace parent handle, and
resolve transaction paths under the workspace root while the writer
authorizes its handles. The tests in `tests/it/script_cli/transform.rs`,
`tests/it/script_cli/transform_mcp.rs`, `tests/it/unsaved_buffers.rs`,
`tests/it/daemon/address/mapped.rs`, `tests/it/daemon/address/mcp.rs`,
and `tests/crates/vlied-tests/tests/it/script.rs` exercise these
boundaries.

The skill catalog read by `skills()` is built solely from embedded Vlie
documents. Listing, reading and searching skills never consults
workspace files, including in trusted workspaces (REQ-0792). The CLI and
MCP test in `tests/crates/vlie-tests/tests/it/script_cli.rs` checks that
boundary.

Inline text and files outside the workspace come from the caller, so
they run in an untrusted workspace too. Their reads stay inside the
loaded workspace.

## Trust and selection

Workspace-supplied Starlark requires explicit workspace trust before
evaluation (REQ-0792). A plugin is disabled by `[extensions].disable`
and activated by the rules in `SPC-0330`; a trusted in-project extension
replaces a bundled one with the same `id`. Repository rule-file
discovery (`collect_rule_files`) records user rule paths in `skipped`
unread when the workspace is untrusted, and refuses symbolic links
(files, subdirectories, or directory components), non-directory rule
paths, non-UTF-8 files, and files over `MAX_SOURCE_BYTES` in
`RefusedRuleFile`.

## Accepted exposures

- **Compilation and native allocation cost.** A binary component is
  capped at 1 MiB before Wasmtime validates and compiles it. Fuel meters
  execution, and the store bounds live linear memory and tables. Native
  compilation and Wasmtime metadata allocate outside the linear memory
  count. Admission bounds source size, container and expression nesting,
  expanded instance declarations (128), and expanded component input (8
  MiB), which constrain compilation work without measuring native heap
  allocation. Hostcall fuel bounds lifting per import (1 MiB) and the
  aggregate input allowance bounds variable-size lifting across an
  invocation (17 MiB including the last refused import). The guest stack
  is limited in native bytes.

- **Compiled-pack disk cache trust boundary.** Source binary components
  are always verified against their pinned SHA-256 digest (`REQ-8816`)
  before cache lookup or compilation. `vlie-extension-wasm` calls
  `unsafe { Component::deserialize }` only on cached `.cwasm` files in a
  configured private user cache directory (never falling back to the
  shared system temporary directory). On Unix, reads and writes fail
  closed to source compilation if the cache directory or opened file is
  a symlink (`O_NOFOLLOW | O_NONBLOCK`), is not owned by the current
  effective UID, or grants any group or world write permission bit
  (newly created cache directories use `0700` and files use `0600`); on
  Windows, reads open with `FILE_FLAG_OPEN_REPARSE_POINT` and
  `FILE_FLAG_BACKUP_SEMANTICS` and refuse reparse points while relying
  on the private `%LOCALAPPDATA%` directory permissions. On all
  platforms, a 64 MiB cap on both reads and writes and an envelope
  carrying the key digest and payload SHA-256 reject truncation,
  accidental corruption, and mismatched entries before deserialization.
  The disk cache does not establish independent cryptographic provenance
  against a compromised same-user local account: an attacker who already
  holds the current user's write privileges can modify files in the
  user's private cache directory just as they can modify the user's
  binaries or environment.

- **A script's result carries source text.** A script can return any
  text of the workspace, up to the result bound, to the caller that ran
  it. An agent that reads the result reads whatever the repository's
  author wrote there.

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

- **A rule is broken in a script run**: that run returns an error naming
  the rule and no result, and later runs are unaffected.

- **A rule is broken in a call**: the call fails, none of its output
  applies, `J33058 ExtensionFailed` is reported at the class name, and
  other classes, files, and extensions are unaffected.
- **A rule is broken while the entry file loads** (an unbound name,
  `load`, a budget overrun, nesting or size over the limit): the
  extension is refused, `RefusedExtension` names its directory and the
  reason, `vlie check` prints a warning on stderr, `vlie lsp` logs it,
  and the other extensions load.
- **A rule file fails discovery or loading**: a symlink, unsafe path,
  non-directory rule path, unreadable/non-UTF-8 file, or file over
  `MAX_SOURCE_BYTES` is omitted and recorded in `RefusedRuleFile`; a
  syntax error, `load`, unbound name, depth overrun, or budget overrun
  in `RuleModule::load` returns `LoadError` and leaves other rule files
  unaffected.
- **An invalid manifest**: the extension is refused before any of its
  code runs, in the same way.
