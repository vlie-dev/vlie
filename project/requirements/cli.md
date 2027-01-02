---
artifact: requirements
topic: cli
revised: 2027-01-02
---

# CLI requirements

## REQ-0658

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-mcp-tests/tests/it/bounded_results.rs,
  tests/crates/vlie-tests/tests/it/mcp_process.rs,
  tests/crates/vlie-mcp-tests/tests/it/scripts.rs,
  tests/crates/vlie-mcp-tests/tests/it/conformance.rs]

Under MCP protocol revision 2026-07-28, the server MUST NOT send a log
message notification for a request that carries no log level.

A client that requested no logs has no destination for unsolicited log
notifications.

## REQ-0659

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-mcp-tests/tests/it/rate_limits.rs,
  tests/crates/vlie-mcp-tests/tests/it/session_admission.rs,
  tests/crates/vlie-mcp-tests/tests/it/call_lifecycle.rs,
  tests/crates/vlie-mcp-tests/tests/it/conformance.rs]

Every custom JSON-RPC error code defined by the MCP server MUST lie in
the inclusive range `-32000` to `-32019`.

MCP protocol revision 2026-07-28 reserves `-32020` through `-32099` for
protocol-defined errors, so using codes in that range risks colliding
with future protocol meanings.

## REQ-0660

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-mcp-tests/tests/it/wire_metadata.rs,
  tests/crates/vlie-mcp-tests/tests/it/conformance.rs]

When a tool call fails for a reason the model can correct, such as a
target that matches no declaration or an invalid script argument, the
MCP server MUST return a tool result marked as an error
(`isError: true`) rather than a JSON-RPC protocol error.

A model sees tool results and can retry with corrected input, whereas a
JSON-RPC protocol error reaches only the client host.

## REQ-0661

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/daemon/address/mcp.rs,
  tests/crates/vlie-tests/tests/it/mcp_process.rs]

`vlie mcp` MUST serve the Model Context Protocol over standard input and
standard output (`stdio`).

Local agent hosts launch MCP servers as child processes communicating
over stdio, while the `vlied` daemon IPC channel remains a private
transport solely between Vlie processes.

## REQ-0662

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-mcp-tests/tests/it/bounded_results.rs,
  tests/crates/vlie-mcp-tests/tests/it/conformance.rs]

Every discovery, listing, and resource-read result returned by the MCP
server MUST state its cache lifetime and scope (`ttlMs` and
`cacheScope`).

MCP protocol revision 2026-07-28 requires `ttlMs` and `cacheScope` on
`server/discover`, list responses, and `resources/read` so clients know
how long and for whom each result may be cached.

## REQ-0668

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/commands/check_cli/overlay_dependents.json,
  tests/commands/check_cli/overlay_excluded_discovery.json,
  tests/commands/check_cli/overlay_invalid_inputs.json,
  tests/commands/check_cli/overlay_oversize.json,
  tests/commands/check_cli/overlay_repeated_proposals.json,
  tests/commands/check_cli/overlay_working_set.json,
  tests/commands/check_cli/stdin_invalid_utf8.json,
  tests/commands/check_cli/stdin_module_compilation.json,
  tests/commands/check_cli/stdin_relative_workspace.json,
  tests/crates/vlie-script-execution-tests/tests/it/execution_boundaries.rs,
  tests/crates/vlie-script-execution-tests/tests/it/run.rs,
  tests/crates/vlie-script-execution-tests/tests/it/snapshot.rs,
  tests/crates/vlie-script-execution-tests/tests/it/staged_contracts.rs,
  tests/crates/vlie-script-tests/tests/it/answers.rs,
  tests/crates/vlie-script-tests/tests/it/edits.rs,
  tests/crates/vlie-script-tests/tests/it/owner_contracts.rs,
  tests/crates/vlie-tests/tests/it/daemon.rs,
  tests/crates/vlie-tests/tests/it/daemon/address/mapped.rs,
  tests/crates/vlie-tests/tests/it/daemon/address/mcp.rs,
  tests/crates/vlie-tests/tests/it/daemon/mcp.rs,
  tests/crates/vlie-tests/tests/it/lsp_process/overlays.rs,
  tests/crates/vlie-tests/tests/it/script_surfaces.rs,
  tests/crates/vlied-tests/tests/it/editor_script/gate.rs,
  tests/crates/vlied-tests/tests/it/overlay_engine.rs,
  tests/crates/vlied-tests/tests/it/overlay_validation_contract.rs,
  tests/crates/vlied-tests/tests/it/staged_overlay_contract.rs]

An agent MUST be able to obtain, through both the CLI and MCP, the
diagnostics a source file would produce for caller-supplied text without
writing that text to disk.

Evaluating proposed edits in memory avoids leaving broken or partially
edited files on disk when a candidate change introduces errors.

## REQ-0670

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/check_limit/no_limit_changes_the_exit_code.json,
  tests/commands/check_limit/the_default_limit_keeps_the_most_severe_in_report_order.json]

A command's exit code MUST reflect every diagnostic found at or above
the configured failure threshold, including diagnostics omitted from
printed output by a result limit.

Omitting diagnostics to keep output bounded must never mask errors or
turn a failing run into a passing exit code.

## REQ-0671

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [tests/crates/vlie-mcp-tests/tests/it/result_encoding.rs,
  tests/crates/vlie-mcp-tests/tests/it/call_lifecycle.rs,
  tests/crates/vlie-mcp-tests/tests/it/conformance.rs,
  tests/crates/vlie-mcp-tests/tests/it/scripts.rs,
  tests/crates/vlie-mcp-tests/tests/it/wire_metadata.rs,
  tests/crates/vlie-tests/tests/it/script_surfaces.rs]

When an MCP request is invalid, the MCP server MUST answer it with a
JSON-RPC error response.

Invalid requests—such as malformed payloads, unknown methods, or invalid
parameters—must be rejected as protocol-level JSON-RPC errors rather
than tool success responses, keeping invalid-request failure semantics
consistent with CLI usage errors (exit code 2).

## REQ-0675

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/check_all_and_dot_report_same_whole_workspace_diagnostics.json]
- imposed: the owner's instruction of 2026-12-06

`vlie check` MUST check the entire workspace when the caller passes
`--all`.

Providing an explicit whole-workspace flag guarantees that CI jobs and
full-project audits analyze every source file in the workspace
regardless of the default check scope.

## REQ-0720

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/commands/inspection/hover.json,
  tests/commands/inspection/library_declarations.json,
  tests/commands/inspection/listing_limits.json,
  tests/commands/inspection/outline_commands.json,
  tests/commands/inspection/parent_paths.json,
  tests/commands/inspection/shared_sources.json,
  tests/commands/inspection/type_at.json,
  tests/commands/inspection/unnamed_companion.json,
  tests/commands/inspection/workspace_symbols.json,
  tests/commands/navigation/implicit_and_anonymous.json,
  tests/commands/navigation/mixed_workspace.json,
  tests/commands/rename/git_dirty_cross_language.json,
  tests/commands/rename/path_targets.json,
  tests/commands/rename/record_members.json,
  tests/commands/rename/refused_targets.json,
  tests/commands/rename/relative_candidates.json,
  tests/crates/vlie-tests/tests/it/navigation_cli.rs,
  tests/crates/vlie-tests/tests/it/inspection_cli.rs]
- imposed: the owner's instruction of 2026-12-06

Every service-layer query for definitions, references, implementations,
symbols, hover text and inferred types, call and type hierarchies, and
rename previews MUST be reachable from the CLI.

Exposing the full navigation, inspection, and refactoring-preview
capabilities on the command line enables headless workflows and agents
without an active editor session to use the same semantic engine as the
language server.

## REQ-0721

- class: non-functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/top_level_help_fits_within_1200_characters.json]

`vlie --help` MUST print at most 1,200 characters.

Keeping top-level help output concise (targeting roughly 300 tokens at
approximately four characters per token) lets automated callers inspect
the full CLI overview with minimal context overhead while delegating
detailed flag documentation to each subcommand's `--help` output.

## REQ-0722

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/daemon.rs,
  tests/crates/vlie-tests/tests/it/daemon/parity.rs,
  tests/crates/vlie-tests/tests/it/daemon/ends.rs,
  tests/crates/vlie-tests/tests/it/lsp_process.rs,
  tests/crates/vlie-tests/tests/it/lsp_process/overlays.rs,
  tests/crates/vlie-tests/tests/it/client_relay.rs,
  tests/crates/vlie-tests/tests/it/mcp_process.rs,
  tests/crates/vlie-tests/tests/it/daemon_e2e.rs,
  tests/crates/vlie-tests/tests/it/daemon/mcp.rs,
  tests/crates/vlie-tests/tests/it/navigation_cli.rs,
  tests/crates/vlie-tests/tests/it/daemon/address/mapped.rs,
  tests/crates/vlie-tests/tests/it/daemon/address/mcp.rs,
  tests/crates/vlie-tests/tests/it/inspection_cli.rs]

For identical input file texts, a command MUST produce the same output
and exit code whether answered by the `vlied` daemon or executed
standalone in process.

Because callers cannot observe which process served a request,
daemon-backed and in-process executions must be observationally
equivalent on identical file state; when disk-backed queries touch files
with unsaved editor buffers, the response must clearly state that it
reflects disk text rather than silently diverging.

## REQ-0723

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/commands/inspection/ambiguous.json,
  tests/commands/navigation/mixed_workspace.json,
  tests/commands/rename/relative_candidates.json,
  tests/crates/vlie-ide-tests/tests/it/target.rs,
  tests/crates/vlie-tests/tests/it/navigation_cli.rs,
  tests/crates/vlie-tests/tests/it/inspection_cli.rs]

When a caller-supplied target matches more than one declaration, the
command MUST NOT answer for any single match and MUST instead list every
matching candidate, each paired with an unambiguous target that uniquely
identifies it.

Returning disambiguated candidates instead of guessing among overloads
or duplicate names prevents callers from inspecting or editing the wrong
declaration.

## REQ-0724

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/commands/inspection/parent_paths.json,
  tests/commands/navigation/implicit_and_anonymous.json,
  tests/commands/navigation/mixed_workspace.json,
  tests/commands/rename/path_targets.json,
  tests/crates/vlie-ide-tests/tests/it/target.rs,
  tests/crates/vlied-tests/tests/it/navigation_locations_contract.rs,
  tests/crates/vlie-tests/tests/it/navigation_cli.rs,
  tests/crates/vlied-tests/tests/it/navigation_inspection_contract.rs,
  tests/crates/vlied-tests/tests/it/navigation_listing_contract.rs,
  tests/crates/vlie-tests/tests/it/inspection_cli.rs]

Every declaration target printed by the CLI or MCP MUST resolve back to
the exact same declaration when passed unchanged against the same file
text.

Because callers chain operations by copying printed targets from one
response into the next request, every emitted target form must be
accepted by the target parser and resolve unambiguously to the
declaration it was printed for.

## REQ-0725

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06
- tests: [tests/crates/vlie-ide-tests/tests/it/target.rs]

Callers MUST be able to address a declaration without a line number
using its qualified name, its simple name where unique, or its file path
together with its simple name.

Supporting line-independent target forms ensures that references to a
declaration stay valid across edits that shift line numbers elsewhere in
the file.

## REQ-0726

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/target.rs]

A Kotlin top-level function or property MUST be addressable both through
its Kotlin package path and through the JVM file facade class visible to
Java callers (including custom names declared with `@file:JvmName`).

For example, a top-level declaration in `Users.kt` must resolve to the
same symbol whether addressed as `com.acme.findUser` or through its JVM
facade `com.acme.UsersKt#findUser`, so callers working from either Java
or Kotlin reach the same declaration.

## REQ-0727

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/commands/check/limit_usage.json,
  tests/commands/check_limit/a_cut_keeps_the_fixes_of_what_it_keeps.json,
  tests/commands/check_limit/an_output_file_holds_the_cut_report.json,
  tests/commands/check_limit/code_scanning_formats_are_cut_only_by_an_explicit_limit.json,
  tests/commands/check_limit/the_default_limit_keeps_the_most_severe_in_report_order.json,
  tests/commands/inspection/library_declarations.json,
  tests/commands/inspection/listing_limits.json,
  tests/commands/inspection/outline_commands.json,
  tests/commands/inspection/shared_sources.json,
  tests/commands/inspection/workspace_symbols.json,
  tests/crates/vlie-tests/tests/it/check_limit.rs,
  tests/crates/vlied-tests/tests/it/output_limit_property.rs,
  tests/crates/vlied-tests/tests/it/output_limit.rs,
  tests/crates/vlie-tests/tests/it/navigation_cli.rs,
  tests/crates/vlie-tests/tests/it/inspection_cli.rs]
- imposed: the owner's instruction of 2026-12-06

Every command that lists results MUST cap its output at 50 results by
default (including in `text`, `compact`, `json`, and `agent` formats)
unless the caller sets another limit or explicitly lifts it, except in
the code-scanning formats `sarif`, `github`, and `gitlab`, which MUST
include every result unless the caller explicitly sets a limit.

Bounding default output prevents cascading diagnostics from a single
root cause from flooding terminal or agent context, while keeping
code-scanning uploads complete so scanning platforms do not auto-close
omitted alerts. Applying a result limit must not omit available
`quickfix` code actions from any diagnostic included in JSON output and
must not alter the command's exit code.

## REQ-0728

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/check_limit/no_limit_changes_the_exit_code.json,
  tests/commands/check_limit/the_default_limit_keeps_the_most_severe_in_report_order.json,
  tests/crates/vlied-tests/tests/it/output_limit_property.rs,
  tests/crates/vlied-tests/tests/it/output_limit.rs]
- imposed: the owner's instruction of 2026-12-06

When a result limit truncates a list of diagnostics, the retained
diagnostics MUST be selected by highest severity first (error before
warning before information before hint), with ties broken by the
deterministic output order of file path, line, column, and diagnostic
code, and MUST be emitted in that deterministic order.

Selecting by severity ensures critical errors are never displaced by
lower-severity findings, while emitting the retained set in
deterministic file-position order preserves reproducible output.

## REQ-0729

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06
- tests: [tests/commands/exit_codes/check_project_path.json,
  tests/commands/exit_codes/format_usage.json,
  tests/commands/exit_codes/panic_and_version.json,
  tests/commands/inspection/ambiguous.json,
  tests/commands/inspection/hover.json,
  tests/commands/inspection/outline_commands.json,
  tests/commands/inspection/type_at.json,
  tests/commands/inspection/workspace_symbols.json,
  tests/commands/navigation/mixed_workspace.json,
  tests/commands/script/eval_output.json,
  tests/commands/smoke/check_config_flag_reports_exit_2_for_a_missing_file.json,
  tests/commands/smoke/check_fix_flag_conflicts_and_dependencies_exit_2.json,
  tests/commands/smoke/check_halts_with_exit_2_on_a_newer_schema_version.json,
  tests/commands/smoke/check_halts_with_exit_2_on_malformed_vlie_toml.json,
  tests/commands/smoke/check_output_flag_writes_file_and_exits_2_on_unwritable_path.json,
  tests/commands/smoke/check_rejects_an_unknown_format_value.json,
  tests/commands/smoke/check_scope_option_pairs_exit_2.json,
  tests/commands/smoke/check_watch_exits_2_when_output_path_is_unwritable.json,
  tests/commands/smoke/check_watch_rejects_fail_on.json,
  tests/commands/sync/missing_or_invalid_model.json,
  tests/commands/sync/settings_gradle.json,
  tests/commands/sync/settings_maven.json,
  tests/commands/sync/usage.json,
  tests/commands/sync/usage_does_not_run_wrapper.json,
  tests/commands/sync/wrapper_failure_exit.json,
  tests/commands/trust/build_file_invalidation.json,
  tests/commands/trust/cached_build_failure.json,
  tests/commands/trust/errors.json, tests/commands/trust/lifecycle.json,
  tests/commands/trust/listing_config.json,
  tests/commands/trust/nested_clone_wrapper.json,
  tests/commands/trust/piped_sync_output.json,
  tests/commands/trust/refuse_real_wrappers.json,
  tests/commands/trust/stale_model_diagnostic.json,
  tests/commands/trust/untrusted_sync.json,
  tests/crates/vlie-tests/tests/it/trust_cli.rs,
  tests/crates/vlie-tests/tests/it/exit_codes.rs,
  tests/crates/vlie-tests/tests/it/usage_public.rs,
  tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs,
  tests/crates/vlied-tests/tests/it/refactor_transaction_contract.rs,
  tests/crates/vlie-tests/tests/it/cli_public.rs,
  tests/crates/vlie-tests/tests/it/navigation_cli.rs,
  tests/crates/vlie-tests/tests/it/inspection_cli.rs]

For every CLI command other than the LSP server, the process exit code
alone MUST distinguish a clean run (`0`), a run that found diagnostics
at or above the failure threshold (`1`), a failed run such as a usage,
configuration, trust, or internal error (`2`), and a target that matches
no declaration (`3`). A target that matches more than one declaration
exits `3` for script commands and `2` for direct navigation commands,
which list every candidate under REQ-0723.

Callers and automated agents retry after a failed run, fix source code
after diagnostics, and refine the target after a miss. Direct navigation
commands pair the ambiguous-target failure with the candidate list so
the caller can refine its target.

## REQ-0730

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/check_limit/an_output_file_holds_the_cut_report.json,
  tests/commands/check_limit/the_default_limit_keeps_the_most_severe_in_report_order.json,
  tests/commands/inspection/library_declarations.json,
  tests/commands/inspection/listing_limits.json,
  tests/commands/inspection/outline_commands.json,
  tests/commands/inspection/shared_sources.json,
  tests/commands/inspection/workspace_symbols.json,
  tests/crates/vlie-mcp-tests/tests/it/conformance.rs,
  tests/crates/vlied-tests/tests/it/navigation_locations_contract.rs,
  tests/crates/vlied-tests/tests/it/navigation_listing_contract.rs,
  tests/crates/vlie-tests/tests/it/check_limit.rs,
  tests/crates/vlied-tests/tests/it/output_limit_property.rs,
  tests/crates/vlied-tests/tests/it/output_limit.rs,
  tests/crates/vlie-tests/tests/it/navigation_cli.rs,
  tests/crates/vlie-tests/tests/it/inspection_cli.rs]
- imposed: the owner's instruction of 2026-12-06

When a result limit or size bound omits results, the CLI command or MCP
tool MUST report how many results were omitted and across how many files
on a channel separate from the results themselves (such as standard
error for CLI commands or a dedicated summary field or block for MCP).

Without an omission count, a caller or automated agent cannot
distinguish a truncated list from a complete one, and mixing truncation
notices into the primary result payload breaks machine-readable output
formats.

## REQ-0731

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/commands/exit_codes/format_usage.json,
  tests/commands/smoke/check_fix_flag_conflicts_and_dependencies_exit_2.json,
  tests/commands/smoke/check_rejects_an_unknown_format_value.json,
  tests/commands/smoke/check_scope_option_pairs_exit_2.json,
  tests/commands/smoke/global_flags_work_before_and_after_subcommand.json,
  tests/crates/vlie-tests/tests/it/exit_codes.rs,
  tests/crates/vlie-tests/tests/it/usage_public.rs,
  tests/crates/vlie-tests/tests/it/cli_public.rs,
  tests/crates/vlied-tests/tests/it/main.rs]

Every CLI command MUST report a usage error by printing
`vlie: <what was wrong>` and the command's one-line usage to standard
error with no diagnostic code and exiting with code `2`. The shared
argument parser and usage-error renderer MUST support calls from a 1 MiB
stack on every supported platform, including debug builds.

Reporting usage errors uniformly across all commands (including
`vlie check`, `vlie sync`, and all other subcommands) lets callers
distinguish invalid invocations from diagnostic findings without parsing
command-specific text, and omitting a diagnostic code keeps the `J`/`K`
diagnostic code space reserved for source diagnostics.

## REQ-0732

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/commands/fix/add_import.json,
  tests/commands/fix/missing_fix.json,
  tests/commands/fix/no_auto_sync.json,
  tests/commands/fix/organize_and_fix_all.json,
  tests/commands/smoke/check_fixes_carry_stable_identifiers_in_json_and_agent.json,
  tests/commands/smoke/script_fixes_carry_stable_identifiers.json,
  tests/crates/vlie-ide-tests/tests/it/code_action_harness.rs,
  tests/crates/vlied-tests/tests/it/fix_selection_contract.rs,
  tests/crates/vlied-tests/tests/it/single_fix_engine.rs,
  tests/crates/vlied-tests/tests/it/fix_edit_commands_contract.rs,
  tests/crates/vlie-tests/tests/it/fix_cli.rs]

Every offered diagnostic fix MUST carry a stable identifier that remains
identical across runs and releases for the same kind of fix on the same
diagnostic.

Callers and automated agents apply a fix in a subsequent invocation
after inspecting diagnostics, so identifying fixes by a stable
machine-readable key rather than a human-readable title prevents wording
changes from breaking fix application.

## REQ-0733

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [tests/commands/fix/add_import.json,
  tests/crates/vlied-tests/tests/it/output_formats.rs,
  tests/crates/vlied-tests/tests/it/output_rendering_contract.rs,
  tests/crates/vlie-tests/tests/it/fix_cli.rs]
- imposed: the owner's instruction of 2026-12-06

The CLI's default `text` output format MUST display, underneath each
diagnostic, the complete shell-safe command to apply each offered fix
(showing up to three fix lines per diagnostic and summarizing any
overflow), while the `compact` format MUST remain one line per
diagnostic with no fix lines.

Showing ready-to-run fix commands directly beneath each diagnostic lets
a caller or automated agent resolve the diagnostic in its next call
without an extra round trip to discover available fixes.

## REQ-0734

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/check_default_scope_checks_changed_files_and_dependents.json,
  tests/commands/smoke/check_whole_workspace_fallbacks_print_reason_on_stderr.json,
  tests/commands/trust/bare_check_sync_fallback.json,
  tests/crates/vlie-workspace-git-tests/tests/it/git_scope_command_recovery.rs,
  tests/crates/vlie-workspace-git-tests/tests/it/git_scope.rs,
  tests/crates/vlie-ide-tests/tests/it/core_each_declaration.rs,
  tests/crates/vlie-ide-tests/tests/it/core_dependents.rs,
  tests/crates/vlie-ide-tests/tests/it/core_dependents/spellings.rs,
  tests/crates/vlie-ide-tests/tests/it/core_dependents/widening.rs]
- imposed: the owner's instruction of 2026-12-06

When `vlie check` is invoked with no path arguments and no scope option,
it MUST report diagnostics for every source file changed in the working
tree relative to `HEAD` together with every dependent workspace file
whose diagnostics those changes can alter.

Editing a declaration signature can break untouched callers, subtypes,
or inferred types elsewhere in the workspace, so checking only edited
files misses errors introduced by the edit. Explicit whole-workspace
analysis remains available via `--all` or path arguments, whereas
`--changed-since` continues to scope analysis strictly to the changed
files without dependent expansion.

Dependent expansion MUST reach transitive workspace subtypes, direct
subtypes of sealed supertypes when a subtype appears, disappears, or
changes its supertypes, users of workspace members whose declared type
spells a type with a changed header (without expanding member-only edits
of that type), lambda callers of methods and constructors taking changed
functional interfaces, and users of Kotlin declarations whose inferred
types can change, including Java references that spell internal Kotlin
members with their JVM module suffix. These routes MUST compose
transitively and terminate even on cyclic declarations.

## REQ-0735

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/commands/check_cli/stdin_invalid_utf8.json,
  tests/commands/check_cli/stdin_module_compilation.json,
  tests/commands/check_cli/stdin_relative_workspace.json,
  tests/commands/check_cli/stdin_usage.json,
  tests/commands/trust/build_file_invalidation.json,
  tests/commands/trust/refuse_real_wrappers.json,
  tests/crates/vlie-tests/tests/it/smoke.rs,
  tests/crates/vlie-tests/tests/it/terminal_public.rs,
  tests/crates/vlie-tests/tests/it/cli_public.rs]
- imposed: the owner's instruction of 2026-12-06

When its standard input or output is not a terminal, a command MUST NOT
wait for an answer from the user.

An agent runs commands through a shell with no one to answer, so a
prompt hangs its session until a timeout (the owner's instruction of
2026-12-06).

## REQ-0736

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/check_output_file_is_colored_only_on_request.json,
  tests/commands/smoke/color_flag_and_no_color_control_piped_check_output.json,
  tests/commands/smoke/piped_commands_write_no_escape_sequences.json,
  tests/commands/trust/piped_sync_output.json,
  tests/crates/vlie-tests/tests/it/terminal_public.rs]
- imposed: the owner's instruction of 2026-12-06

When standard output is not a terminal and the caller has not explicitly
requested color (such as via `--color always`), a CLI command MUST NOT
emit ANSI color codes, progress bars, or box-drawing characters.

Decorative terminal sequences add noise and consume tokens when output
is piped to scripts, logs, or automated agents without conveying
semantic information.

## REQ-0742

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-mcp-tests/tests/it/bounded_results.rs,
  tests/crates/vlie-mcp-tests/tests/it/wire_metadata.rs,
  tests/crates/vlie-mcp-tests/tests/it/conformance.rs]

The MCP server MUST serve clients speaking MCP protocol revision
`2026-07-28` and clients speaking revision `2025-11-25`.

Protocol revision `2026-07-28` removes the mandatory `initialize`
handshake required by `2025-11-25`, so the server MUST accept
handshake-free `2026-07-28` requests while still answering `initialize`
from `2025-11-25` clients.

## REQ-0743

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/mcp_process.rs,
  tests/crates/vlie-tests/tests/it/daemon/address/mcp.rs]

When running over the stdio transport, the MCP server MUST write nothing
to standard output other than valid MCP protocol messages, directing all
logs and diagnostics to standard error.

The MCP stdio transport uses standard output exclusively for framed
protocol messages, so even a single stray log line corrupts client
framing.

## REQ-0744

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-mcp-tests/tests/it/bounded_results.rs,
  tests/crates/vlie-mcp-tests/tests/it/wire_metadata.rs,
  tests/crates/vlie-mcp-tests/tests/it/conformance.rs]

The result of an MCP tool call MUST NOT depend on implicit
per-connection state; it MUST depend solely on the target workspace
state and the call's own arguments.

MCP protocol revision `2026-07-28` has no protocol-level session, so any
state that spans calls must be passed as an explicit handle, while
sharing warm analysis caches across calls and clients remains permitted.

## REQ-0745

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-mcp-tests/tests/it/conformance.rs,
  tests/crates/vlie-tests/tests/it/mcp_process.rs]

The MCP server MUST determine its target workspace from its launch
configuration or from an explicit tool argument, and MUST NOT derive its
workspace from MCP client roots.

MCP protocol revision `2026-07-28` deprecates client roots in favor of
explicit server configuration or per-call directory arguments.

## REQ-0746

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-mcp-tests/tests/it/bounded_results.rs,
  tests/crates/vlie-mcp-tests/tests/it/conformance.rs,
  tests/crates/vlie-mcp-tests/tests/it/result_encoding.rs,
  tests/crates/vlie-script-tests/tests/it/owner_contracts.rs,
  tests/crates/vlie-tests/tests/it/script_surfaces.rs]

An MCP tool that returns diagnostics MUST include in its structured
content the same diagnostic objects produced by the CLI's JSON output
format, accompanied by a text rendering of the same results.

Returning both structured content and a corresponding text block ensures
schema-validating MCP clients and text-displaying model clients receive
identical diagnostic information.

## REQ-0747

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/script_surfaces.rs,
  tests/crates/vlie-script-tests/tests/it/edits.rs]

An MCP tool capable of modifying workspace files MUST NOT write or
mutate any file on disk unless the tool call explicitly requests
applying changes via `mode: "commit"`, defaulting to read-only mode.

Because MCP clients treat tool annotations as untrusted hints rather
than enforced access controls, server-side refusal is the only reliable
safeguard against unintended file modifications.

## REQ-0748

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-mcp-tests/tests/it/conformance.rs]

An MCP tool that can change files MUST declare itself destructive
(`destructiveHint: true`) and not read-only (`readOnlyHint: false`).

MCP tool annotations are client-facing hints rather than an enforcement
boundary, so marking a writing tool as read-only misleads clients and
users about its side effects; actual write protection is enforced
server-side by refusing writes unless the caller explicitly requests
them.

## REQ-0749

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-mcp-tests/tests/it/rate_limits.rs,
  tests/crates/vlie-mcp-tests/tests/it/session_admission.rs,
  tests/crates/vlie-mcp-tests/tests/it/call_lifecycle.rs,
  tests/crates/vlie-mcp-tests/tests/it/conformance.rs,
  tests/crates/vlie-mcp-tests/tests/it/eval_context.rs,
  tests/crates/vlie-tests/tests/it/script_surfaces.rs]

When a client cancels an MCP request, the server MUST stop that
request's work and send no response to it.

Stopping the in-flight work promptly releases workspace analysis
resources that subsequent requests wait on, and suppressing the response
conforms to MCP cancellation semantics.

## REQ-0750

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-mcp-tests/tests/it/rate_limits.rs,
  tests/crates/vlie-mcp-tests/tests/it/session_admission.rs,
  tests/crates/vlie-mcp-tests/tests/it/call_lifecycle.rs,
  tests/crates/vlie-mcp-tests/tests/it/eval_context.rs,
  tests/crates/vlie-mcp-tests/tests/it/conformance.rs]

A long-running MCP tool MUST send progress notifications only for a
request that carries a progress token, and MUST NOT send progress
notifications after delivering the request's result. An active token
MUST be reserved until the request completes or is cancelled.

Clients that do not provide a progress token have no channel to
associate or display unsolicited progress updates, and notifications
sent after the final result violate MCP progress ordering.

## REQ-0751

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-mcp-tests/tests/it/result_encoding.rs,
  tests/crates/vlie-mcp-tests/tests/it/bounded_results.rs,
  tests/crates/vlie-mcp-tests/tests/it/conformance.rs]

Every MCP tool result MUST fit within a server-enforced output size
bound.

MCP pagination does not cover tool-call responses and clients impose
their own hard output caps, so bounding responses on the server keeps
results usable while allowing the server to report how many omitted
items were excluded.

## REQ-0752

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-mcp-tests/tests/it/conformance.rs]

The MCP server MUST list its tools in the same deterministic order on
every `tools/list` call for the same set of tools.

Deterministic tool ordering satisfies the MCP protocol specification and
avoids spurious client diffing or prompt-cache invalidation across
repeated listings.

## REQ-0753

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-mcp-tests/tests/it/conformance.rs]

Every MCP tool name MUST be 1 to 128 characters drawn exclusively from
`A-Z`, `a-z`, `0-9`, `_`, `-`, and `.`, and MUST be unique within the
server.

Tool names outside the MCP specification's allowed length or character
set risk being rejected or renamed unpredictably by MCP clients.

## REQ-0754

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [tests/crates/vlie-mcp-tests/tests/it/result_encoding.rs,
  tests/crates/vlie-tests/tests/it/script_surfaces.rs,
  tests/crates/vlied-tests/tests/it/transaction_engine.rs]

When an MCP tool that can change files is asked to stage changes without
an explicit request to write (`mode: "dry_run"`), it MUST return the
edits it would make as a diff without modifying files on disk.

Returning a diff lets the caller review the exact proposed edits and
decide whether to apply them without re-reading the target source files.

## REQ-3200

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/session_diagnostics_tests.rs,
  tests/crates/vlie-ide-tests/tests/it/diagnostics_contract.rs,
  tests/crates/vlied-tests/tests/it/diagnostic_reporting_parity_contract.rs,
  tests/crates/vlied-tests/tests/it/diagnostics_engine.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs]

Every `vlie` CLI subcommand MUST delegate analysis to the same shared
analysis and service-layer entry points—hosted by `vlied` or invoked
directly through `vlie-analysis` and the IDE owner crates—that the LSP
server uses, with no separate CLI-only analysis implementation.

Sharing one analysis pipeline between CLI subcommands, the LSP server,
and the `vlied` daemon guarantees that diagnostics, navigation, and
refactorings produce identical results across editors, CI, and scripts
without behavioral drift.

## REQ-3201

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests:
  [tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs]

Configuration loading, file discovery, and output formatting MUST run
without a JVM.

## REQ-3203

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/fmt_formats_recursively_respects_gitignore_and_supports_check_and_diff.json,
  tests/commands/smoke/fmt_stdin_formats_java_and_kotlin_and_exits_2_on_usage_error.json,
  tests/crates/vlied-tests/tests/it/fmt_engine.rs]

`vlie fmt` MUST exit with `0` on success or when check mode finds
nothing to change, `1` when `--check` finds unformatted files, and `2`
on an error.

## REQ-3204

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/commands/smoke/sync_without_a_build.json,
  tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs]

When `vlie sync` fails to extract the project model, it MUST exit with a
non-zero code; on success it writes `.vlie/project.json`.

## REQ-3205

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-tests/tests/it/driver_jobs_resolution.rs,
  tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs]

`vlie check` MUST take its analysis worker count from the first of
`--jobs`, `VLIE_JOBS`, `[analysis] jobs`, and auto-detection that is
set.

## REQ-3206

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs]

A job count of `0` on any surface MUST mean auto-detect, so a
higher-precedence surface can override a fixed lower-precedence value
with "detect it".

## REQ-3207

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs]

A job count of `1` MUST run analysis on a serial path, not on a pool of
one worker.

## REQ-3208

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs]

Job-count auto-detection MUST honor cgroup CPU quotas and thread
affinity, so a 2-CPU container on a 64-core host does not start 64
workers.

## REQ-3209

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs]

`vlie check` MUST report the job count it chose and the surface that set
it, for example `analysis: 8 jobs (--jobs)`.

## REQ-3210

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/check_paths_filters_subtree_and_rejects_missing_or_outside_paths.json,
  tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs]

When `vlie check` receives `--file <PATH>`, it MUST index the whole
workspace and run analysis only for the file `<PATH>` names.

## REQ-3211

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/check_limit/no_limit_changes_the_exit_code.json,
  tests/commands/check_limit/the_counts_by_severity_precede_the_floor_and_the_limit.json,
  tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs,
  tests/crates/vlied-tests/tests/it/output_severity_contract.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs]

When `vlie check` receives `--min-severity <SEVERITY>`, it MUST drop
every diagnostic below that severity before formatting, so nothing below
the floor is serialized or written.

## REQ-3212

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/check_format_json_emits_one_valid_ndjson_object_per_diagnostic.json,
  tests/commands/trust/workspace_extensions.json,
  tests/crates/vlie-corpus-tests/tests/project_contracts_api.rs,
  tests/crates/vlied-tests/tests/it/output_formats.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs]

The `json` output format MUST keep its diagnostic object schema
unchanged across minor versions, with one diagnostic object per line.
When workspace extensions are skipped for lack of trust, it MUST also
emit one notice object with a `skipped_extensions` array of directory
paths and a `message`. Consumers MUST recognize the notice by the
`skipped_extensions` field rather than interpreting it as a diagnostic.

## REQ-3213

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/check_format_json_relates_a_redeclaration_to_the_first_declaration.json,
  tests/commands/smoke/check_format_json_relates_an_override_to_the_overridden_method.json,
  tests/crates/vlied-tests/tests/it/output_formats.rs,
  tests/crates/vlied-tests/tests/it/agent_output.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs]

The `json` output format MUST express `range` as 0-indexed line and
character offsets, following the LSP convention.

## REQ-3214

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/check_format_compact_emits_one_indexed_plain_lines.json,
  tests/crates/vlied-tests/tests/it/output_formats.rs,
  tests/crates/vlied-tests/tests/it/output_cli_surface_contract.rs]

The `compact` output format MUST print one diagnostic per line as
`file:startLine:startCol:endLine:endCol: severity: code: message`, with
1-indexed values and no ANSI sequences.

## REQ-3216

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/check_two_runs_are_byte_identical_across_all_formats.json,
  tests/crates/vlied-tests/tests/it/output_formats.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs]

Every output format MUST be deterministic: no timestamps, diagnostics
sorted by `(file, line, col, code)`, and SARIF `partialFingerprints`
derived from a hash of file, range, and code instead of a random
identifier.

## REQ-3217

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlied-tests/tests/it/diagnostics_engine.rs,
  tests/crates/vlied-tests/tests/it/output_severity_contract.rs,
  tests/crates/vlied-tests/tests/it/output_formats.rs]

Every output format MUST print file paths relative to the project root,
or as `<stdin>` in stdin mode.

## REQ-3218

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/check_format_agent_emits_one_valid_object_per_diagnostic.json,
  tests/crates/vlied-tests/tests/it/agent_output.rs]

Every line of the `agent` output format MUST carry
`"schema_version": 1`, so a consumer can detect a breaking change
without an out-of-band contract.

## REQ-3219

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [tests/crates/vlied-tests/tests/it/agent_output.rs]

The `agent` format's `partial_ast` MUST stop recursing at 8 levels and
mark a node at the cap with `"truncated": true` and no children.

## REQ-3220

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/commands/check_cli/cst_deep_chain.json,
  tests/commands/check_cli/cst_error_nodes.json,
  tests/commands/check_cli/cst_read_failures.json,
  tests/commands/check_cli/cst_root.json,
  tests/commands/check_cli/cst_usage.json,
  tests/crates/vlied-tests/tests/it/cst_dump_engine.rs]

When `vlie check` receives `--dump-cst`, it MUST emit the CST as a JSON
tree of node kinds and byte ranges, run no analysis, and exit with `0`.

## REQ-3221

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/commands/baseline/captured_across_checkouts.json,
  tests/commands/baseline/checkout_occurrences.json,
  tests/commands/baseline/safe_fix.json,
  tests/commands/check/baseline_errors.json,
  tests/crates/vlie-workspace-tests/tests/it/workspace_baseline_reads.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/baseline.rs,
  tests/crates/vlie-tests/tests/it/baseline_cli.rs,
  tests/crates/vlie-tests/tests/it/daemon/address/mapped.rs]

Baseline suppression MUST match a diagnostic to a baseline entry by
`(file, code, message)`, not by line number, so an unrelated refactor
does not invalidate the baseline. Each entry MUST suppress at most one
matching diagnostic in deterministic file and position order. Files
under the project root MUST be matched by project-relative paths.

## REQ-3222

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/check_changed_since_checks_only_merge_base_changes.json,
  tests/crates/vlie-workspace-git-tests/tests/it/git_scope.rs]

When `vlie check` receives `--changed-since <REF>`, it MUST analyze only
the `.java` and `.kt` files changed between `git merge-base HEAD <REF>`
and `HEAD`.

## REQ-3223

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/fmt_formats_recursively_respects_gitignore_and_supports_check_and_diff.json,
  tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs]

When no paths are given, file discovery MUST skip files that a
`.gitignore` excludes.

## REQ-3224

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/commands/check/severity.json,
  tests/commands/check_limit/no_limit_changes_the_exit_code.json,
  tests/crates/vlie-tests/tests/it/smoke.rs]

`vlie check --fail-on <SEVERITY>` MUST exit non-zero exactly when a
diagnostic at or above that severity is reported, with `error` as the
default threshold.

## REQ-3225

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/commands/check_cli/stdin_code_actions.json,
  tests/commands/check_cli/stdin_errors.json,
  tests/commands/check_cli/stdin_formats.json,
  tests/commands/check_cli/stdin_isolation.json,
  tests/commands/check_cli/stdin_relative_workspace.json]

In stdin mode (`--stdin --language <lang>`), `vlie check` MUST report
`"<stdin>"` as the `file` field of every diagnostic.

## REQ-3226

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/commands/check_cli/stdin_exit_codes.json,
  tests/commands/check_cli/stdin_invalid_utf8.json,
  tests/commands/check_cli/stdin_language_level.json,
  tests/commands/check_cli/stdin_module_compilation.json,
  tests/commands/check_cli/stdin_relative_workspace.json]

In stdin mode (`--stdin --language <lang>`), `vlie check` MUST use the
exit codes of file-based mode.

## REQ-3227

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [crates/base/vlie-runtime/src/filesystem/publish.rs,
  tests/commands/check_cli/cst_read_failures.json,
  tests/commands/exit_codes/check_project_path.json,
  tests/commands/smoke/check_config_flag_reports_exit_2_for_a_missing_file.json,
  tests/commands/smoke/check_fix_flag_conflicts_and_dependencies_exit_2.json,
  tests/commands/smoke/check_halts_with_exit_2_on_a_newer_schema_version.json,
  tests/commands/smoke/check_halts_with_exit_2_on_malformed_vlie_toml.json,
  tests/commands/smoke/check_output_flag_writes_file_and_exits_2_on_unwritable_path.json,
  tests/commands/smoke/check_rejects_an_unknown_format_value.json,
  tests/commands/smoke/check_scope_option_pairs_exit_2.json,
  tests/commands/smoke/check_stops_on_an_invalid_format_setting.json,
  tests/commands/smoke/check_watch_exits_2_when_output_path_is_unwritable.json,
  tests/crates/vlie-runtime-tests/tests/it/publication.rs,
  tests/crates/vlied-tests/tests/it/check_engine.rs,
  tests/crates/vlied-tests/tests/it/daemon_command_contract.rs,
  tests/crates/vlied-tests/tests/it/daemon_mcp_host_contract.rs,
  tests/crates/vlied-tests/tests/it/transport_streams.rs,
  tests/crates/vlied-tests/tests/it/load_error_contract.rs,
  tests/crates/vlied-tests/tests/it/load_engine.rs,
  tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs,
  tests/crates/vlied-tests/tests/it/output_streams.rs,
  tests/crates/vlied-tests/tests/it/watch_start_contract.rs,
  tests/crates/vlied-tests/tests/it/watch_engine.rs,
  tests/crates/vlied-tests/tests/it/watch_output_engine.rs,
  tests/crates/vlied-tests/tests/it/waves_engine.rs,
  tests/crates/vlie-tests/tests/it/daemon/management.rs,
  tests/crates/vlie-tests/tests/it/exit_codes.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs]

`vlie check` MUST exit with `2` on a configuration error, invalid
arguments, a missing required file, an unreadable workspace source file
or directory, or an internal failure (including analysis canceled before
every file was checked), or a failure to publish an output report, so a
caller can tell a run that failed from a run that found diagnostics.
Confirmed absence during source discovery MUST leave the path out of the
workspace.

## REQ-3228

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/check_format_sarif_emits_a_valid_sarif_log.json,
  tests/crates/vlied-tests/tests/it/output_formats.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs]

The `sarif` output format MUST emit a SARIF 2.1.0 document with one rule
per distinct diagnostic code and one result per diagnostic, mapping
severity `error` to level `error`, `warning` to `warning`, and both
`suggestion` and `hint` to `note`.

## REQ-3230

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/check_format_agent_emits_one_valid_object_per_diagnostic.json,
  tests/crates/vlied-tests/tests/it/output_formats.rs,
  tests/crates/vlied-tests/tests/it/output_agent_index.rs,
  tests/crates/vlied-tests/tests/it/agent_output.rs]

`vlie check --format agent` MUST write the `agent` output format, one
JSON object per diagnostic carrying `partial_ast`, `enclosing_scope`,
`expected_tokens`, and `recovery`.

## REQ-6221

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [crates/base/vlie-core/src/path.rs,
  tests/commands/refactor/change_signature.json,
  tests/commands/refactor/extract_list_and_unknown_kind.json,
  tests/commands/refactor/extract_options.json,
  tests/commands/refactor/extract_preview_apply.json,
  tests/commands/refactor/quoted_list_commands.json,
  tests/commands/rename/generated_references.json,
  tests/commands/rename/git_dirty_cross_language.json,
  tests/commands/rename/missing_platform_library.json,
  tests/commands/rename/path_targets.json,
  tests/commands/rename/relative_candidates.json,
  tests/commands/rename/script_synthetic.json,
  tests/commands/rename/synthetic_members.json,
  tests/commands/script/staging_modes.json,
  tests/commands/script/transform_cross_language.json,
  tests/commands/script/transform_large_diff.json,
  tests/commands/script/transform_library_edit.json,
  tests/commands/script/transform_refusals.json,
  tests/commands/smoke/check_fix_applies_safe_fixes_and_second_run_changes_nothing.json,
  tests/commands/smoke/check_fix_defers_overlapping_site_fixes_and_second_run_changes_nothing.json,
  tests/commands/smoke/check_fix_dirty_tracked_git_file_requires_allow_dirty.json,
  tests/commands/smoke/check_fix_dry_run_prints_diff_and_exits_nonzero_without_writing.json,
  tests/commands/smoke/check_fix_flag_conflicts_and_dependencies_exit_2.json,
  tests/commands/smoke/check_fix_honors_include_and_exclude_globs.json,
  tests/commands/smoke/check_fix_include_exclude_precedence_repeatability_and_literal_separator.json,
  tests/commands/smoke/check_fix_quiet_output_formats_dry_run_threshold_and_config_error.json,
  tests/commands/smoke/check_fix_skips_generated_and_syntax_error_files_and_guards_dirty_tree.json,
  tests/commands/smoke/check_fix_summary_and_exit_code_distinguish_all_fixed_from_remaining.json,
  tests/commands/smoke/fmt_organize_imports_ignores_lint_rules_and_refuses_stdin.json,
  tests/commands/smoke/fmt_organize_imports_keeps_the_imports_of_files_with_unresolved_names.json,
  tests/commands/smoke/fmt_organize_imports_organizes_copies_and_resources.json,
  tests/commands/smoke/fmt_organize_imports_organizes_then_formats_java_and_kotlin.json,
  tests/commands/smoke/fmt_organize_imports_skips_files_that_do_not_parse.json,
  tests/crates/vlie-lsp-tests/tests/it/session_actor_contracts.rs,
  tests/crates/vlie-mcp-tests/tests/it/conformance.rs,
  tests/crates/vlie-mcp-tests/tests/it/result_encoding.rs,
  tests/crates/vlie-script-execution-tests/tests/it/semantic.rs,
  tests/crates/vlie-script-tests/tests/it/edits.rs,
  tests/crates/vlie-script-tests/tests/it/limits.rs,
  tests/crates/vlie-tests/tests/it/daemon/address/mcp.rs,
  tests/crates/vlie-tests/tests/it/daemon/mcp.rs,
  tests/crates/vlie-tests/tests/it/daemon_e2e.rs,
  tests/crates/vlie-tests/tests/it/refactor_cli.rs,
  tests/crates/vlie-tests/tests/it/script_cli/transform.rs,
  tests/crates/vlie-tests/tests/it/script_cli/transform_mcp.rs,
  tests/crates/vlie-tests/tests/it/script_surfaces.rs,
  tests/crates/vlie-tests/tests/it/unsaved_buffers.rs,
  tests/crates/vlie-tests/tests/it/unsaved_buffers/transactions.rs,
  tests/crates/vlie-tests/tests/it/unsaved_buffers/transactions/snapshots.rs,
  tests/crates/vlie-workspace-writes-tests/tests/it/workspace_write_recovery_contract.rs,
  tests/crates/vlie-workspace-writes-tests/tests/it/write.rs,
  tests/crates/vlied-tests/tests/it/editor_script.rs,
  tests/crates/vlied-tests/tests/it/editor_script/gate.rs,
  tests/crates/vlied-tests/tests/it/editor_transaction_revision_contract.rs,
  tests/crates/vlied-tests/tests/it/refactor_transaction_contract.rs,
  tests/crates/vlied-tests/tests/it/script.rs,
  tests/crates/vlied-tests/tests/it/script_staged_analysis_contract.rs,
  tests/crates/vlied-tests/tests/it/script_transaction_contract.rs,
  tests/crates/vlied-tests/tests/it/single_fix_engine.rs,
  tests/crates/vlied-tests/tests/it/staged_overlay_contract.rs,
  tests/crates/vlied-tests/tests/it/transaction_engine.rs]

Vlie MUST provide both direct fast CLI subcommands (including atomic
batch fix, refactor, and rename) and a single-tool Starlark MCP server
(`vlie_eval` paired with an API reference resource) backed by an atomic
transactional edit engine supporting `read_only`, `dry_run`, and
`commit` modes with in-memory Salsa overlay verification and
compare-and-swap rollback. The `no_new_errors` delta MUST use the warm
workspace's before-state diagnostics and only draft changed trial
inputs. The direct subcommands MUST include
`vlie fmt --organize-imports`, which organizes the imports of each
selected Java and Kotlin file before formatting it and reports both
changes under `--check` and `--diff`.

## REQ-6225

- class: usability
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/commands/agent/dry_run_refusal.json,
  tests/commands/agent/manual_entry_and_hooks.json,
  tests/commands/agent/project_changed_entries.json,
  tests/commands/agent/project_setup.json,
  tests/commands/agent/setup_lifecycle.json,
  tests/commands/agent/shared_skills.json,
  tests/commands/agent/usage.json, tests/commands/agent/user_state.json,
  tests/commands/agent_daemon/empty_primary.json,
  tests/commands/agent_daemon/passthrough_shapes.json,
  tests/commands/agent_daemon/raw_token.json,
  tests/crates/vlied-tests/tests/it/workspace_recovery_contract.rs,
  tests/crates/vlie-salsa-tests/tests/it/call_cancellation.rs,
  tests/crates/vlied-tests/tests/it/workspace_session_engine.rs,
  tests/crates/vlie-agent-setup-tests/tests/it/patch_contract.rs,
  tests/crates/vlie-agent-setup-tests/tests/it/patch_faults.rs,
  tests/crates/vlie-agent-setup-tests/tests/it/setup_records.rs,
  tests/crates/vlie-agent-setup-tests/tests/it/skill_store.rs,
  tests/crates/vlie-agent-setup-tests/tests/it/adapter_contract.rs,
  tests/crates/vlie-agent-setup-tests/tests/it/command_contract.rs,
  tests/crates/vlie-agent-setup-tests/tests/it/command_lifecycle.rs,
  tests/crates/vlie-agent-setup-tests/tests/it/daemon_passthrough.rs,
  tests/crates/vlie-agent-setup-tests/tests/it/skills_faults.rs,
  tests/crates/vlie-agent-setup-tests/tests/it/skills_contract.rs,
  tests/crates/vlie-agent-setup-tests/tests/it/agent_setup_patch.rs,
  tests/crates/vlie-agent-setup-tests/tests/it/agent_setup_agents.rs,
  tests/crates/vlie-agent-setup-tests/tests/it/agent_setup_skills.rs,
  tests/crates/vlie-agent-setup-tests/tests/it/command_branches.rs,
  tests/crates/vlie-tests/tests/it/agent_cli.rs,
  tests/crates/vlie-tests/tests/it/agent_daemon.rs,
  tests/crates/vlie-tests/tests/it/agent_daemon_status.rs,
  tests/crates/vlie-tests/tests/it/daemon.rs,
  tests/crates/vlie-tests/tests/it/daemon/address/mcp.rs,
  tests/crates/vlie-tests/tests/it/hook_events.rs]

Vlie MUST provide `vlie agent setup`, `update`, `status`, and
`uninstall` commands that detect, configure, and update Vlie MCP wiring
and installed Agent Skills idempotently across supported AI coding
agents. Vlie MUST optionally install post-edit hooks for supported
agents, preview and report them, and uninstall its hook entries
reversibly. The hook MUST check edited files and dependent errors
introduced by the edit through the daemon, report only bounded
error-level diagnostics, and return silently for a clean, untrusted,
never-synced or timed-out workspace. Its default deadline MUST be two
seconds, and it MUST never start a sync or build.

## REQ-6226

- class: usability
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [crates/tools/vlie-xtask-verify/src/verify.rs,
  tests/crates/vlie-agent-setup-tests/tests/it/agent_setup_skills.rs,
  tests/crates/vlie-agent-setup-tests/tests/it/skills_contract.rs,
  tests/crates/vlie-script-api-tests/tests/it/skills.rs,
  tests/crates/vlie-script-tests/tests/it/api.rs,
  tests/crates/vlie-tests/tests/it/agent_page.rs,
  tests/crates/vlie-tests/tests/it/script_cli.rs,
  tests/crates/vlie-tests/tests/it/skills_check.rs,
  tests/crates/vlie-xtask-tests/tests/it/release.rs]

Vlie MUST ship and test canonical Agent Skill documents (`vlie-cli`,
`vlie-mcp`, and `vlie-starlark`) teaching agents how to use the CLI,
single-tool Starlark MCP idioms, and transactional editing workflows.
The CLI skill MUST teach daemon inspection and sibling-worktree
attachment with reusable analysis and build models. Vlie MUST let a
script list, read and search the Agent Skills of the running binary.

## REQ-6231

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- tests: [tests/crates/vlie-script-api-tests/tests/it/api_paging.rs,
  tests/crates/vlie-script-api-tests/tests/it/bounds.rs,
  tests/crates/vlie-script-api-tests/tests/it/describe.rs,
  tests/crates/vlie-script-api-tests/tests/it/hint.rs,
  tests/crates/vlie-script-api-tests/tests/it/reference_wrap.rs,
  tests/crates/vlie-script-tests/tests/it/api.rs,
  tests/crates/vlie-tests/tests/it/script_cli.rs]

The script host MUST let a script list and describe every function,
value type, field and packaged script available to it, in levels, from
the declarations that define them.

An agent pays for every line loaded before it is needed, and a copied
signature goes stale.

## REQ-6232

- class: usability
- status: approved
- revised: 2026-12-25
- verification: judgement

An Agent Skill MUST teach when to use Vlie and how to find details, and
MUST NOT repeat signatures, type definitions or flag lists that the
binary can report.

## REQ-8851

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/commands/check_cli/stdin_errors.json,
  tests/commands/check_cli/stdin_exit_codes.json,
  tests/commands/check_cli/stdin_formats.json,
  tests/commands/check_cli/stdin_invalid_utf8.json,
  tests/commands/check_cli/stdin_module_compilation.json,
  tests/commands/check_cli/stdin_relative_workspace.json,
  tests/commands/smoke/fmt_stdin_formats_java_and_kotlin_and_exits_2_on_usage_error.json,
  tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs,
  tests/crates/vlied-tests/tests/it/fmt_engine.rs]

Every CLI command SHOULD accept source on stdin with
`--stdin --language <lang>` and write results to stdout, so agents need
no temporary files. `vlie fmt --stdin` MUST also accept
`--stdin-filepath <PATH>`, resolving its settings against that path as
for a file on disk and taking the language from its extension unless
`--language` is given.

## REQ-8852

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/fmt_formats_recursively_respects_gitignore_and_supports_check_and_diff.json,
  tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs,
  tests/crates/vlied-tests/tests/it/fmt_engine.rs]

CLI file discovery MUST respect `.gitignore` and accept glob patterns.

## REQ-8853

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/check_config_flag_loads_an_explicit_vlie_toml_path.json,
  tests/commands/smoke/check_config_flag_reports_exit_2_for_a_missing_file.json,
  tests/commands/smoke/check_halts_with_exit_2_on_a_newer_schema_version.json,
  tests/commands/smoke/check_halts_with_exit_2_on_malformed_vlie_toml.json,
  tests/commands/smoke/configuration_discovery_check_precedence.json,
  tests/commands/smoke/configuration_discovery_explicit_check_and_standalone_fixes.json,
  tests/commands/smoke/configuration_discovery_fmt_precedence.json,
  tests/crates/vlie-project-tests/tests/it/project_config_loading_contract.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/config.rs,
  tests/crates/vlie-project-tests/tests/it/project_format_cache_contract.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/format.rs,
  tests/crates/vlie-lsp-tests/tests/it/watch_public.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_workspace_changes.rs,
  tests/crates/vlied-tests/tests/it/rename_cli_contract.rs,
  tests/crates/vlied-tests/tests/it/editor_transaction_revision_contract/sharing.rs,
  tests/crates/vlied-tests/tests/it/editor_script/sharing.rs]

The CLI MUST find its configuration by searching the workspace root,
then parent directories, then the user configuration file, unless
`--config <PATH>` names a file. `vlie fmt` MUST use the same search from
each target's directory. For `vlie check` and `vlie fmt`,
`--config <PATH>` MUST select the named file for the entire run.

## REQ-8854

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/check_changed_since_checks_only_merge_base_changes.json,
  tests/commands/smoke/fmt_changed_since_only_formats_files_changed_since_ref.json,
  tests/crates/vlie-workspace-git-tests/tests/it/git_scope.rs]

`vlie check --changed-since <ref>` and `vlie fmt --changed-since <ref>`
SHOULD process only the files changed since the git ref.

## REQ-8857

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/check_format_github_emits_workflow_commands.json,
  tests/commands/smoke/check_format_gitlab_emits_code_quality_json_array.json,
  tests/crates/vlied-tests/tests/it/output_github_property.rs,
  tests/crates/vlied-tests/tests/it/output_formats.rs,
  tests/crates/vlied-tests/tests/it/output_formats/ci_formats.rs,
  tests/crates/vlied-tests/tests/it/gitlab_output.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs]

`vlie check` SHOULD offer the GitHub Actions annotation format
(`::error file=...,line=...,col=...,endLine=...,endColumn=...::message`)
and the GitLab Code Quality report format.

## REQ-8860

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

The machine-readable output formats MUST keep a stable schema so
downstream consumers do not break.

## REQ-8861

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/fmt_formats_recursively_respects_gitignore_and_supports_check_and_diff.json]

`vlie fmt <path>` MUST recursively discover and format every `.java` and
`.kt` file under `<path>`.

## REQ-8862

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/commands/init/configuration.json,
  tests/crates/vlied-tests/tests/it/init_output.rs,
  tests/crates/vlie-tests/tests/it/init_cli.rs]

`vlie init` MUST write a commented default `.vlie.toml` in the current
directory.

## REQ-8863

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs]

`vlie lsp` MUST start the language server accepting JSON-RPC on stdio.

## REQ-8867

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/check_output_file_is_colored_only_on_request.json,
  tests/commands/smoke/color_flag_and_no_color_control_piped_check_output.json,
  tests/commands/smoke/piped_commands_write_no_escape_sequences.json,
  tests/crates/vlied-tests/tests/it/output_formats.rs]

The default text output MUST use colors on a terminal and plain text
when piped, with 1-indexed positions.

## REQ-8869

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/check_format_json_emits_one_valid_ndjson_object_per_diagnostic.json,
  tests/crates/vlied-tests/tests/it/output_formats.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs]

`vlie check --format text|json|sarif` MUST select the output format,
text by default, including in `--watch` mode.

## REQ-8870

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-corpus-tests/tests/project_contracts_api.rs]

`cargo xtask check-corpus` MUST compare `vlie check` output on real
projects against a committed baseline, fail on a crash or a new unknown
diagnostic, and rewrite the baseline under `--update-baseline`. The
baseline path MUST be relative to the workspace root.

## REQ-8871

- class: non-functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-corpus-tests/tests/project_contracts_api.rs,
  tests/crates/vlie-corpus-tests/tests/it/cli.rs,
  tests/crates/vlie-corpus-tests/tests/it/project_catalog.rs]

The check-corpus harness MUST download its real-world projects from
GitHub into cache directories under the workspace root.

## REQ-8872

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/fmt_applies_language_tables_and_editorconfig_per_file.json,
  tests/commands/smoke/fmt_reports_invalid_format_settings_and_falls_back_to_defaults.json,
  tests/commands/smoke/fmt_resolves_settings_for_parent_directory_operands.json,
  tests/commands/smoke/fmt_resolves_the_nearest_config_per_file.json,
  tests/commands/smoke/fmt_stdin_filepath_resolves_settings_for_the_logical_path.json,
  tests/commands/smoke/fmt_stdin_uses_the_working_directory_settings.json,
  tests/crates/vlie-formatter-tests/tests/it/formatting.rs,
  tests/crates/vlie-project-tests/tests/it/project_format_cache_contract.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/format.rs,
  tests/crates/vlied-tests/tests/it/fmt_engine.rs,
  tests/crates/vlied-tests/tests/it/format_cli_options_contract.rs,
  tests/crates/vlie-project-tests/tests/it/editorconfig_parser_contract.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/editorconfig.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

The formatter MUST apply `indent_size`, `indent_style`, `tab_width`,
`max_line_length`, `trim_trailing_whitespace`, and
`insert_final_newline` from the nearest applicable `.editorconfig`
sections, with `.vlie.toml` `[format]` keys taking precedence and
`[format].use_editorconfig = false` opting out. Whitespace properties
apply to whole-document formatting.

## REQ-8874

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/logging.rs,
  tests/crates/vlie-tests/tests/it/environment_public.rs,
  tests/crates/vlie-tests/tests/it/lsp_process.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs,
  tests/crates/vlied-tests/tests/it/logging_log_contract.rs,
  tests/crates/vlied-tests/tests/it/logging_runtime.rs]

The `vlie` binary MUST initialize a logging subscriber filtered by
`VLIE_LOG` or `RUST_LOG` before running any subcommand, raising the
level with `--verbose`.

## REQ-8875

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/logging.rs,
  tests/crates/vlie-tests/tests/it/daemon/trace.rs,
  tests/crates/vlie-lsp-tests/tests/it/invalidation.rs,
  tests/crates/vlie-testsuite/tests/counts.rs,
  tests/crates/vlie-vfs-tests/tests/scanner_trace.rs,
  tests/crates/vlie-salsa-tests/tests/it/inputs.rs,
  tests/crates/vlie-analysis-tests/tests/it/driver_pool_contract.rs,
  tests/crates/vlie-analysis-tests/tests/it/analysis_shared_workers.rs,
  tests/crates/vlie-analysis-tests/tests/it/jobs_invariance.rs]

Tracing spans carrying file, function, and query fields SHOULD cover
each major analysis stage (project detection, workspace bootstrap, VFS
scan, parse, item tree, resolution, lowering, inference, CFG, dataflow,
and diagnostic collection), so a debug run shows the full stage trace
for one file.

## REQ-8876

- class: non-functional
- status: approved
- revised: 2026-12-20
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/it/workspace_lints.rs]

Library crates MUST route diagnostic-channel output through `tracing`,
with no `log` dependency and no `println!` or `eprintln!` outside tests.

## REQ-8877

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- tests: [tests/crates/vlie-runtime-tests/tests/it/stage_spans.rs,
  tests/crates/vlie-tests/tests/it/logging.rs,
  tests/crates/vlie-testsuite/tests/counts.rs,
  tests/crates/vlie-tests/tests/it/lsp_process.rs,
  tests/crates/vlied-tests/tests/it/logging_runtime.rs,
  tests/crates/vlied-tests/tests/it/logging_trace_contract.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_log_registry.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_logging.rs,
  tests/crates/vlie-tests/tests/it/daemon/management.rs,
  tests/crates/vlie-tests/tests/it/daemon/address.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs,
  tests/crates/vlie-tests/tests/it/daemon/trace.rs,
  tests/crates/vlied-tests/tests/it/trace_recording.rs]

Logging SHOULD offer a human-readable default and a JSON format
(`--log-format json`), with timing events for expensive queries, with
disabled spans costing nothing on the hot path.

## REQ-8879

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [tests/crates/vlied-tests/tests/it/output_agent_index.rs,
  tests/crates/vlied-tests/tests/it/agent_output.rs,
  tests/crates/vlied-tests/tests/it/output_formats.rs]

When the agent output format is not requested, collecting its diagnostic
context MUST NOT change the output or performance of the other formats.

## REQ-8881

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/check_fix_applies_safe_fixes_and_second_run_changes_nothing.json,
  tests/commands/smoke/check_fix_defers_overlapping_site_fixes_and_second_run_changes_nothing.json,
  tests/crates/vlie-ide-tests/tests/it/code_action_batch_imports.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_fixpoint.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_batch.rs,
  tests/crates/vlied-tests/tests/it/check_fix_rebuild_contract.rs,
  tests/crates/vlied-tests/tests/it/check_fix_engine.rs,
  tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs]

`vlie check --fix` SHOULD apply every available fix for enabled,
non-suppressed diagnostics and rewrite the affected files, reporting
diagnostics whose codes have no fix. It MUST read the initial
diagnostics from the warm workspace and create one draft only when a
trial change is applied. A check with no proposed changes MUST create
none.

## REQ-8882

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/check_fix_applies_safe_fixes_and_second_run_changes_nothing.json,
  tests/commands/smoke/check_fix_defers_overlapping_site_fixes_and_second_run_changes_nothing.json,
  tests/crates/vlie-ide-tests/tests/it/code_action_batch_imports.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_fixpoint.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_batch.rs,
  tests/crates/vlied-tests/tests/it/check_fix_rebuild_contract.rs,
  tests/crates/vlied-tests/tests/it/check_fix_engine.rs,
  tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs]

`vlie check --fix` MUST NOT apply overlapping or conflicting edits in
one pass; it defers or reports the conflicts, and a second run on its
output changes nothing.

## REQ-8883

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/check_fix_summary_and_exit_code_distinguish_all_fixed_from_remaining.json,
  tests/crates/vlied-tests/tests/it/check_fix_rebuild_contract.rs,
  tests/crates/vlied-tests/tests/it/check_fix_engine.rs,
  tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs,
  tests/crates/vlied-tests/tests/it/fix_edit_commands_contract.rs]

The exit code and summary of `vlie check --fix` SHOULD distinguish the
number of diagnostics fixed from the number remaining without a fix.

## REQ-8884

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation

`vlie check` SHOULD wait for the classpath prefetch before analysis only
when source volume plainly dominates the classpath, and otherwise let it
run in the background.

## REQ-8885

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/smoke.rs,
  tests/crates/vlie-bench-tests/tests/bench_api.rs]

The phase report MUST state whether the classpath prefetch was joined
before analysis.

## REQ-9501

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [crates/base/vlie-runtime/src/filesystem/publish.rs,
  tests/commands/smoke/check_fix_quiet_output_formats_dry_run_threshold_and_config_error.json,
  tests/commands/smoke/check_output_flag_writes_file_and_exits_2_on_unwritable_path.json,
  tests/commands/smoke/check_watch_exits_2_when_output_path_is_unwritable.json,
  tests/crates/vlie-runtime-tests/tests/it/publication.rs,
  tests/crates/vlied-tests/tests/it/output_formats.rs,
  tests/crates/vlied-tests/tests/it/watch_session_engine.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs,
  tests/crates/vlie-tests/tests/it/check_limit.rs]

`vlie check` MUST write only the selected output format's payload to
stdout. With `--output`, it MUST atomically replace the destination with
its complete rendered payload and leave stdout empty. Every watch batch
of a document format written to stdout MUST be one compact JSON document
terminated by a newline.

## REQ-9952

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/lsp_prints_its_settings_schema_and_exits.json,
  tests/crates/vlie-lsp-tests/tests/it/session_workspace_settings.rs,
  tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs]

`vlie lsp --settings-schema` MUST print the LSP server's editor settings
schema—listing the exact `vlie.*` settings the server reads with each
setting's type, default value, and description—as a JSON Schema document
on stdout and exit with status 0 without starting the LSP protocol loop.

This lets an editor plugin's build or test suite invoke the binary
directly and compare its own settings declaration against the server's
schema without launching an editor or an LSP session.

## REQ-9962

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/commands/exit_codes/panic_and_version.json,
  tests/commands/smoke/version_json_emits_machine_readable_version.json,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/installer_smoke.rs,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/pair.rs,
  tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs]

`vlie version` and `vlie --version` MUST print exactly one line to
stdout, `vlie <version>`, where `<version>` is the workspace's SemVer
version with no prefix.

A plugin decides whether the server it found is one it supports by
parsing this line, so `vlie v0.1.0` from one command and `vlie 0.1.0`
from the other makes the plugin's parser depend on which command it ran.

## REQ-9996

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests: [tests/crates/vlied-tests/tests/it/toolchain_engine.rs,
  tests/crates/vlied-tests/tests/it/diagnostics_engine.rs,
  tests/crates/vlied-tests/tests/it/output_formats.rs]

When a build module's compilation has a diagnostic javac reports with no
source position, `vlie check` MUST print it once for the module, with
the module's build descriptor as its file and no line number, naming the
module.

javac's `unsupported.encoding`, `warnings.and.werror` and `no.java.lang`
concern a whole compilation, whose options the build descriptor states,
so the descriptor is the file the user edits to fix them.

## REQ-1985

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/doctor_cli.rs,
  tests/crates/vlied-tests/tests/it/output_cli_surface_contract.rs,
  tests/crates/vlied-tests/tests/it/output_doctor_project_contract.rs,
  crates/app/vlied-output/src/doctor.rs,
  tests/commands/doctor/configuration_selection.json,
  tests/commands/doctor/configured_proxy.json,
  tests/commands/doctor/effective_daemon_settings.json,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/inspection.rs]

The CLI MUST provide a read-only workspace report covering the analysis
and sync JDKs, Kotlin standard library, build launcher readiness, trust,
model freshness and failures, store locations and sizes, and
configuration. It MUST provide the same findings, statuses, and
applicable fix hints in text and JSON. The command MUST perform no
builds or filesystem writes.

## REQ-0797

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [crates/base/vlie-release-check/src/release.rs,
  tests/crates/vlie-release-check-tests/tests/it/release.rs,
  tests/crates/vlie-tests/tests/it/cli_public.rs,
  tests/crates/vlie-tests/tests/it/release_notice.rs,
  tests/crates/vlied-tests/tests/it/daemon_host_contract.rs,
  tests/crates/vlie-project-tests/tests/it/project_config_loading_contract.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/config.rs,
  tests/crates/vlie-tests/tests/it/windows_engine.rs,
  tests/crates/vlie-tests/tests/it/daemon/trace.rs,
  tests/crates/vlie-tests/tests/it/environment_public.rs,
  editors/vscode/test/activation.test.ts,
  editors/vim/coc-vlie/test/client.test.ts,
  editors/neovim/test/spec/unit.lua, editors/zed/src/settings.rs]

Vlie MUST check for a newer release in its own release channel at most
once per day per user, without sending an identifier, project data, or
the installed version. The check MUST run independently of analysis and
MUST preserve command output and exit status. A newer release MUST be
announced once per version on terminal stderr or through
`window/showMessage` in the language server, with its version, changelog
and installation instructions. Bundled editor servers, MCP, structured
output, CI, offline operation, `doctor`, quiet mode and user opt-outs
MUST suppress checks and notices. The check MUST default to enabled.
User configuration and the environment MUST permit disabling it.
Repository configuration MUST NOT enable a disabled check.
