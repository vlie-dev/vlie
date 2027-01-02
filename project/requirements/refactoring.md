---
artifact: requirements
topic: refactoring
revised: 2027-01-02
---

# Refactoring requirements

## REQ-0640

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [tests/crates/vlie-script-tests/tests/it/edits.rs]
- imposed: the owner's instruction of 2026-12-06

A user MUST be able to write a Starlark script that transforms Java and
Kotlin code across multiple files, selecting targets using resolved
declarations, types, and call targets.

Text-based rewrites cannot reliably distinguish overloaded methods or
import aliases without semantic resolution, so multi-file refactoring
scripts require access to resolved symbols, types, and call targets
rather than single-file syntax alone.

## REQ-0641

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Vlie MUST refuse a Starlark script's edits as a whole when any two edits
overlap, when any touched file changed after the edits were computed, or
when applying the edits would leave a syntax error.

Script edits modify the same workspace files as built-in refactorings
and therefore enforce the same non-overlap, freshness, and
syntax-validity gates before anything is applied.

## REQ-0642

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [tests/crates/vlie-script-tests/tests/it/edits.rs]

A rename or package move performed by a Starlark script MUST pass the
same naming-conflict and shadowing checks as an interactive editor
rename.

A rename that causes a local declaration to shadow a field or collide
with an existing symbol can still compile while silently changing
program meaning, so scripted renames and package moves cannot bypass
conflict and shadowing validation.

## REQ-0643

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session_gates.rs,
  tests/crates/vlie-script-execution-tests/tests/it/edit_merge.rs,
  tests/crates/vlie-script-execution-tests/tests/it/semantic.rs,
  tests/crates/vlied-tests/tests/it/editor_script/gate.rs,
  tests/crates/vlied-tests/tests/it/script.rs]

Vlie MUST refuse a Starlark script's edits when applying them would
introduce any new error-level diagnostic in any file they touch or in a
dependent file.

Syntax-only transaction validation does not catch semantic breakage
introduced by arbitrary user scripts, so Vlie verifies that edited and
dependent files gain no new error-level diagnostics before accepting the
edits. Admission and before-state diagnostics MUST read the warm
workspace. A draft MUST be constructed only for changed trial inputs;
empty, unchanged, and inadmissible transactions require none.

## REQ-0644

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/commands/script/staging_modes.json,
  tests/commands/script/transform_cross_language.json,
  tests/commands/script/transform_large_diff.json,
  tests/crates/vlie-tests/tests/it/script_cli/transform_mcp.rs,
  tests/crates/vlie-tests/tests/it/script_cli/transform.rs,
  tests/crates/vlied-tests/tests/it/script.rs,
  tests/crates/vlied-tests/tests/it/script_cli_contract.rs]
- imposed: the owner's instruction of 2026-12-06

A user MUST be able to preview a Starlark script's edits as a per-file
unified diff before any file on disk is modified.

A dry-run unified diff lets both humans and automated callers inspect
every planned change file by file without mutating the workspace.

## REQ-0645

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [tests/crates/vlie-script-tests/tests/it/edits.rs]

The import block left by a Starlark script's edits MUST match the
imports and per-language ordering that Vlie's own import-organization
fixes produce.

Using a single canonical import ordering per language ensures script
output agrees with organize imports and is not churned on the next
import-organization run.

## REQ-0646

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Generated Java or Kotlin code produced by a Starlark script's edits MUST
remain unchanged when Vlie's formatter formats the edited range under
the target file's formatting configuration.

Conforming generated edits to the file's configured formatting style
prevents style drift and avoids diffs that a reviewer must reformat by
hand.

## REQ-0647

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [tests/crates/vlie-script-tests/tests/it/edits.rs]

A rename or move performed by a Starlark script MUST update the
declaration's references across both Java and Kotlin through the JVM
names each language observes, or refuse the operation.

A rename in one JVM language that misses callers in the other can
compile in one module while breaking the other, so scripted renames and
moves must project cross-language JVM names consistently.

## REQ-0648

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests:
  [tests/crates/vlie-workspace-writes-tests/tests/confined_writer.rs,
  tests/crates/vlie-workspace-writes-tests/tests/it/workspace_write_recovery_contract.rs,
  tests/crates/vlie-workspace-writes-tests/tests/it/write.rs,
  tests/crates/vlie-workspace-writes-tests/tests/it/write_batch.rs]

When any part of applying a Starlark script's edits is refused or fails,
Vlie MUST leave every file touched by the script unchanged on disk.

All-or-nothing application prevents partially applied multi-file
edits—such as half-completed renames—from leaving the workspace in a
broken, uncompilable state.

## REQ-0649

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/crates/vlie-workspace-writes-tests/tests/confined_writer.rs,
  tests/crates/vlie-workspace-writes-tests/tests/it/write.rs,
  tests/crates/vlie-workspace-writes-tests/tests/it/write_batch.rs,
  tests/crates/vlied-tests/tests/it/transaction_engine.rs,
  tests/crates/vlied-tests/tests/it/script.rs]

Vlie MUST refuse to write any file whose contents on disk changed after
the Starlark script's edits were computed.

Checking the current on-disk content at write time prevents concurrent
filesystem modifications made between preview and apply from being
silently overwritten.

## REQ-0650

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/unsaved_buffers.rs,
  tests/crates/vlie-tests/tests/it/unsaved_buffers/transactions.rs,
  tests/crates/vlie-tests/tests/it/unsaved_buffers/transactions/snapshots.rs,
  tests/crates/vlie-workspace-writes-tests/tests/it/write.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_actor_contracts.rs,
  tests/crates/vlied-tests/tests/it/daemon_editors_contract.rs,
  tests/crates/vlied-tests/tests/it/editor_buffer_query_contract.rs]

Applying edits from the CLI or MCP MUST NOT overwrite a file that a
running Vlie language server reports as having unsaved changes in an
open editor buffer. A daemon-hosted commit MUST apply text changes to
version-capable attached open buffers through versioned editor requests
before writing other files to disk, and MUST refuse unsupported or
independent unsaved buffers. Saved buffers of unsupported clients use
the ordinary disk path. On rejection or timeout it MUST leave disk files
unchanged. If writing the remainder fails, it MUST restore accepted
editor edits and disk changes, reporting incomplete restoration if
either cannot be safely reversed.

Writing disk-computed edits over a file with unsaved editor state risks
silently losing the user's work on the next save. Vlie can detect
unsaved buffers only through a running Vlie language server; for editors
not connected to it, on-disk content verification at write time remains
the sole safeguard.

## REQ-0651

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [crates/ide/vlie-ide-edit/src/transaction.rs,
  tests/commands/fix/generated_files.json,
  tests/commands/rename/generated_references.json,
  tests/crates/vlie-ide-tests/tests/it/edit_transactions.rs]

Vlie MUST refuse any Starlark script edit targeting a library,
decompiled, or generated file, regardless of which operation produced
the edit.

Library and decompiled files have no editable project source to update,
and changes to generated source files are overwritten on the next build.

## REQ-0652

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [crates/ide/vlie-ide-edit/src/transaction.rs,
  tests/crates/vlie-ide-tests/tests/it/edit_transactions.rs,
  tests/crates/vlie-script-execution-tests/tests/it/semantic.rs]

Vlie MUST refuse any file created by a Starlark script if the created
file fails any validation check required of an edited file, including
syntax validity, error-level diagnostic checks, and import and
formatting checks.

Applying the same validation gates to newly created files prevents a
script from bypassing correctness checks by writing new files instead of
editing existing ones.

## REQ-0653

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugin.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugins.rs,
  tests/crates/vlie-script-tests/tests/it/answers.rs,
  tests/crates/vlie-tests/tests/it/script_cli.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/script_discovery.rs]

A Starlark script MUST be able to declare file-selection preconditions
specifying which files it applies to so that Vlie skips all non-matching
files without analyzing them.

Narrowing execution to files that match a precondition avoids analyzing
unrelated files during targeted refactors, such as rewriting callers of
a single API.

## REQ-0654

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a Starlark script run exceeds its configured execution
bounds—whether in cumulative work across all calls, iterative passes
over its own output, or total edits—Vlie MUST halt the run, report which
bound was exceeded, and write nothing to disk.

Bounding cumulative work, fixpoint pass count, and edit volume prevents
multi-file or iterative scripts from running indefinitely or producing
runaway changes while guaranteeing an atomic no-write abort.

## REQ-0655

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

A script's author MUST be able to test it against before-and-after
fixtures, including a check that a second run on its own output produces
no further edits.

Testing against before-and-after fixtures catches script defects before
they touch a user's repository, and verifying idempotency ensures a
transform leaves its own output unchanged on repeated runs.

## REQ-0656

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [tests/crates/vlie-workspace-writes-tests/tests/it/write.rs,
  tests/crates/vlie-workspace-writes-tests/tests/it/workspace_write_git_status.rs,
  tests/crates/vlie-tests/tests/it/unsaved_buffers/transactions.rs]

Applying a script's edits from the CLI MUST NOT write to a file that has
uncommitted changes unless the user explicitly allows it.

Version control is the only undo mechanism the CLI relies on, and it can
restore only committed content. In a workspace with no version control,
every touched file counts as uncommitted.

## REQ-0657

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person
- imposed: the owner's instruction of 2026-12-06

The script API MUST describe a generated declaration using the same
constructors (`method`, `field`, `constructor`, and `nested_class`) that
Starlark extensions use to describe synthesized members.

Sharing a single declaration data model across Starlark extensions and
scripts keeps the API unified and prevents divergent declaration
schemas.

## REQ-0667

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/commands/script/staging_modes.json,
  tests/commands/script/transform_cross_language.json,
  tests/commands/script/transform_large_diff.json,
  tests/commands/script/transform_library_edit.json,
  tests/commands/script/transform_refusals.json,
  tests/crates/vlie-tests/tests/it/script_cli/transform_mcp.rs,
  tests/crates/vlie-tests/tests/it/script_cli/transform.rs,
  tests/crates/vlied-tests/tests/it/script.rs]

A script run from the CLI MUST NOT modify any file on disk unless the
invocation explicitly requests applying its edits.

Defaulting to preview-only behavior matches MCP's write guard and
prevents an agent or user from mutating files when intending only to
preview a proposed change.

## REQ-0677

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [crates/base/vlie-runtime/src/filesystem.rs,
  tests/crates/vlie-workspace-writes-tests/tests/it/write.rs,
  tests/crates/vlie-workspace-writes-tests/tests/confined_writer.rs,
  tests/crates/vlie-runtime-tests/tests/it/windows_filesystem.rs]

Vlie MUST refuse a script or refactoring transaction that attempts to
create a file at a path that already exists on disk.

File creation must enforce create-new semantics and reject colliding
target paths so an automated operation can never silently overwrite an
existing user file.

## REQ-1435

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/sweep.rs]

A refactoring MUST return either a complete, conflict-free workspace
edit or an error, never a partial edit.

## REQ-1436

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/sweep.rs]

When two edits of one file in a transaction overlap, validation MUST
reject the whole transaction with `ValidationError::OverlappingEdits`.

## REQ-1437

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/edit_file_edits.rs,
  tests/crates/vlie-ide-tests/tests/it/sweep.rs,
  tests/crates/vlie-script-execution-tests/tests/it/edit_merge.rs,
  tests/crates/vlie-script-execution-tests/tests/it/semantic.rs]

When a file changed between computing a transaction's edits and
validating them, validation MUST reject the whole transaction with
`TransactionError::StaleContent`. A merge of edits for one file from
different content hashes MUST refuse the transaction before combining
the incompatible edits.

## REQ-1438

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/ide/vlie-ide-edit/src/transaction.rs,
  tests/crates/vlie-ide-tests/tests/it/edit_transactions.rs,
  tests/crates/vlie-ide-tests/tests/it/sweep.rs]

When applying a transaction's edits would leave a file with syntax
errors, validation MUST reject the whole transaction with
`ValidationError::SyntaxError`.

## REQ-1439

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/sweep.rs]

For an LSP-triggered refactoring, the server MUST NOT mutate its own
VFS; it returns a `WorkspaceEdit` that the client applies.

## REQ-1440

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/commands/refactor/change_signature.json,
  tests/commands/refactor/extract_list_and_unknown_kind.json,
  tests/commands/refactor/extract_options.json,
  tests/commands/refactor/extract_preview_apply.json,
  tests/commands/refactor/quoted_list_commands.json,
  tests/crates/vlie-ide-tests/tests/it/sweep.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_textual_occurrences_contract.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_public.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_options.rs,
  tests/crates/vlie-ide-tests/tests/it/parameter_edits/default_values.rs,
  tests/crates/vlie-ide-tests/tests/it/edit_placeholders.rs,
  tests/crates/vlie-ide-tests/tests/it/edit_types.rs,
  tests/crates/vlie-ide-tests/tests/it/extract_local.rs,
  tests/crates/vlie-ide-tests/tests/it/extract_local/constants.rs,
  tests/crates/vlie-ide-tests/tests/it/extract_local/constants.rs,
  tests/crates/vlie-ide-tests/tests/it/extract_local/movement.rs,
  tests/crates/vlie-ide-tests/tests/it/parameter_edits/refusals.rs,
  tests/crates/vlie-ide-tests/tests/it/parameter_edits/defaults.rs,
  tests/crates/vlie-ide-tests/tests/it/parameter_edits/defaults.rs,
  tests/crates/vlie-ide-tests/tests/it/change_signature_public/typed_contract.rs,
  tests/crates/vlie-ide-tests/tests/it/change_signature_public.rs,
  tests/crates/vlie-ide-tests/tests/it/change_signature_public/callers.rs,
  tests/crates/vlie-ide-tests/tests/it/change_signature_public/defaults.rs,
  tests/crates/vlie-ide-tests/tests/it/change_signature_public/typed_contract/rewrites.rs,
  tests/crates/vlie-ide-tests/tests/it/change_signature_public/thrown.rs,
  tests/crates/vlie-ide-tests/tests/it/change_signature_public/types.rs,
  tests/crates/vlie-lsp-tests/tests/it/session/refactor_options.rs,
  tests/crates/vlie-tests/tests/it/refactor_cli.rs]

A refactoring MUST detect conflicts before it computes any edit.

## REQ-1441

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/sweep.rs]

A refactoring MUST produce the same edits given the same semantic state.

## REQ-1442

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/edit_import_comments.rs,
  tests/crates/vlie-ide-tests/tests/it/splice.rs,
  tests/crates/vlie-ide-tests/tests/it/extract_local.rs,
  tests/crates/vlie-ide-tests/tests/it/change_signature_public/callers.rs,
  tests/crates/vlie-ide-tests/tests/it/parameter_edits/layout.rs,
  tests/crates/vlie-ide-tests/tests/it/change_signature_public/typed_contract/rewrites.rs]

A code transformation MUST preserve comments and formatting outside the
region it changes.

## REQ-1450

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/dataframe.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_textual_occurrences_contract.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_public.rs]

When the symbol at the cursor is a JDK or library symbol with no source
to edit, rename MUST fail with `NotRenamable`.

## REQ-1451

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/rename_java_names.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_textual_occurrences_contract.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_public.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_kotlin_spelling.rs]

When the new name is not a legal identifier in the declaration's
language, rename MUST fail with `InvalidName`. A Kotlin declaration may
take any name Kotlin can write in backticks.

## REQ-1452

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-tests/tests/it/rename_member_identity.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_textual_occurrences_contract.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_public.rs]

When the new name already exists in a scope that contains a reference,
rename MUST fail with `Conflict` naming the colliding declaration.

## REQ-1454

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-tests/tests/it/rename_textual_occurrences_contract.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_public.rs]

Rename MUST refuse a symbol named `main` or `toString`, because such
names commonly override library contracts.

## REQ-1455

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/rename_java_names.rs,
  tests/crates/vlie-ide-tests/tests/it/sweep.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_textual_occurrences_contract.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_public.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_member_identity.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_kotlin_spelling.rs]

Rename MUST replace the declaration name and every reference that find
references reports for the symbol. Textual replacements MUST preserve
escape sequences and documentation tag names and update parameter
references in the declaring callable’s documentation.

## REQ-1460

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-tests/tests/it/code_action_registry_contracts.rs,
  tests/crates/vlie-ide-tests/tests/it/diagnostic_code_actions_public.rs]

When one action provider fails or panics, the engine MUST still return
the other providers' actions without crashing.

## REQ-1461

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [tests/crates/vlie-ide-tests/tests/it/sweep.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

An action provider's applicability check SHOULD complete in under 1 ms.

## REQ-1462

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs]

A `quickfix` code action MUST be offered only when its trigger
diagnostic overlaps the requested cursor or selection.

## REQ-1463

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/handler_actions.rs]

When the client supports code action literals but neither lazy edit
resolution nor `workspace/applyEdit`, the server MUST include each
action's edit in the `textDocument/codeAction` response.

## REQ-1464

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/sweep.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

When the client requests only specific code-action kinds, the server
MUST skip providers whose category does not match.

## REQ-1465

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/ide/vlie-ide-code-actions/src/code_actions.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_registry_contracts.rs,
  tests/crates/vlie-ide-tests/tests/it/diagnostic_code_actions_public.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

When several public types match an unresolved simple name,
`vlie.add-import` MUST offer one code action per candidate FQN. This
includes lowercase names from both source files and the classpath.

## REQ-1466

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/ide/vlie-ide-code-actions/src/code_actions.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_harness/qualify.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_registry_contracts.rs,
  tests/crates/vlie-ide-tests/tests/it/diagnostic_code_actions_public.rs,
  tests/crates/vlie-ide-tests/tests/it/edit_imports.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/session/diagnostic_code_actions.rs]

When a candidate's simple name conflicts with a different explicit type
import, a Kotlin import alias or a top-level type declared in the file,
the server MUST offer to qualify the unresolved use with the candidate's
fully qualified name instead of adding the import, wherever that name
resolves to the candidate at the use.

## REQ-1467

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs]

The server MUST cross-reference the diagnostics a client sends in
`CodeActionContext` against its own current diagnostics, because the
client's copy may be stale.

## REQ-9800

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

A diagnostic whose problem has an edit that removes it without a choice
the user must make, such as removing an unused import or adding a
missing `@Override`, MUST carry that edit as a fix.

## REQ-9801

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [crates/app/vlied-output/src/output.rs,
  tests/commands/check_limit/a_cut_keeps_the_fixes_of_what_it_keeps.json,
  tests/commands/smoke/check_fixes_carry_stable_identifiers_in_json_and_agent.json,
  tests/commands/smoke/check_json_fixes_follow_the_projects_format_settings.json,
  tests/crates/vlie-tests/tests/it/smoke.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_registry_contracts.rs,
  tests/crates/vlie-ide-tests/tests/it/diagnostic_code_actions_public.rs,
  tests/crates/vlied-tests/tests/it/waves_engine.rs]

`vlie check --format json` MUST list, for each diagnostic, every fix the
diagnostic carries, with the WorkspaceEdit of TextEdits each fix makes.

## REQ-9802

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-tests/tests/it/code_action_batch_imports.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_fixpoint.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_harness.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_harness/qualify.rs,
  tests/crates/vlie-ide-tests/tests/it/change_signature_public/typed_contract.rs,
  tests/crates/vlie-ide-tests/tests/it/change_signature_public.rs,
  tests/crates/vlie-ide-tests/tests/it/change_signature_public/callers.rs,
  tests/crates/vlie-ide-tests/tests/it/change_signature_public/defaults.rs,
  tests/crates/vlie-ide-tests/tests/it/change_signature_public/imports.rs,
  tests/crates/vlie-ide-tests/tests/it/change_signature_public/names.rs,
  tests/crates/vlie-ide-tests/tests/it/change_signature_public/overloads.rs,
  tests/crates/vlie-ide-tests/tests/it/change_signature_public/own_calls.rs,
  tests/crates/vlie-testsuite/tests/it/library_call_fixes.rs,
  tests/crates/vlie-ide-tests/tests/it/change_signature_public/types.rs,
  tests/crates/vlie-ide-tests/tests/it/change_signature_public/thrown.rs,
  tests/crates/vlie-ide-tests/tests/it/change_signature_public/typed_contract/rewrites.rs]

Applying a CodeAction, of kind `quickfix` or any other, MUST leave the
edited file with no error-level diagnostic it didn't have before.
Speculative validation MUST use a typed draft with independent database
inputs, released on every exit including panic and cancellation. The
first proposed change creates that draft; before-state diagnostics MUST
read the warm workspace, and later passes MUST reuse the draft.

## REQ-9803

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-tests/tests/it/code_action_registry_contracts.rs,
  tests/crates/vlie-ide-tests/tests/it/diagnostic_code_actions_public.rs,
  tests/crates/vlie-ide-tests/tests/it/change_signature_public/defaults.rs,
  tests/crates/vlie-ide-tests/tests/core/add_override_tests.rs]

A CodeAction, of kind `quickfix` or any other, whose result uses a
language feature MUST be offered only when the file's project has that
feature at its language level.

Converting a class to a record in a Java 11 project produces code its
build rejects.

## REQ-9804

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a client asks for code actions of given Language Server Protocol
kinds, the server MUST return only the actions of those kinds.

## REQ-9805

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Vlie MUST offer the baseline set of Java `quickfix` and
refactoring/generation `CodeAction` items:

- Diagnostic code actions (`quickfix`): implement unimplemented
  inherited abstract methods (`J13008`), add missing `switch` cases for
  uncovered enum constants or Java 21+ permitted sealed subtypes
  (`J22001`, `J22002`), and change a variable or field's declared type
  to match its assigned expression (`J08001`).
- Refactoring and source-generation actions: extract local variable
  (`refactor.extract`), extract method (`refactor.extract`), invert `if`
  statement (`refactor.rewrite`), swap binary or comparison operands
  (`refactor.rewrite`), surround a closeable declaration with
  `try`-with-resources on Java 7+ (`refactor.rewrite`), create and
  assign a field from a constructor or method parameter
  (`refactor.rewrite`), add a static import for a qualified member on
  Java 5+ (`refactor.rewrite`), encapsulate a field with generated
  getter and setter (`source.generate`), create a subclass or interface
  implementation (`source.generate`), and introduce a cast local
  variable from an `instanceof` check (`refactor.rewrite`).

These actions represent the universal Java editing baseline relied on
across major Java editors; additional Java actions may be offered beyond
this baseline.

## REQ-9806

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-tests/tests/it/code_action_harness/qualify.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_harness.rs]

Applying a `quickfix` CodeAction MUST remove the diagnostic the fix was
offered for.

## REQ-9807

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Vlie MUST offer a `quickfix` `CodeAction` for each of the following
Kotlin error-level diagnostics:

- Resolution, visibility, and imports: import unresolved reference or
  type (`K06004`, `K06001`), and adjust declaration visibility to
  resolve invisible or exposed references (`K04002`, `K04001`).
- Nullability and smart casts: replace `.` with safe call `?.`
  (`K12004`, `K12009`, `K12011`), add non-null assertion `!!` (`K12004`,
  `K12001`), add Elvis default `?:` (`K12001`, `K12002`), wrap in a null
  check `if (x != null)` (`K12004`), and copy an unstable property into
  a local `val` to enable smart casting (`K17001`–`K17007`).
- Inheritance, classes, and constructors: implement unimplemented
  abstract members (`K13005`), make a class `abstract` (`K13005`,
  `K02019`, `K02022`), make an overridden member or superclass `open`
  (`K13004`), remove a stray `override` modifier (`K13003`), make an
  enum or sealed class constructor `private` or `protected` as permitted
  (`K14011`, `K14013`), and add a primary constructor with a property
  parameter to a `data class` (`K14004`, `K14006`).
- Control flow, `when`, and variables: add remaining `when` branches or
  an `else` branch (`K22006`), convert an expression-body function to a
  block body (`K20002`), add a labeled `return` inside a lambda
  (`K19009`), append a missing `return` expression in a block-bodied
  function (`K20001`), change a reassigned `val` to `var` (`K21002`),
  and initialize an uninitialized variable (`K21001`).
- Types, calls, modifiers, and language version: change a declared type
  to match the value or overridden member (`K08001`, `K13007`,
  `K13008`), add an explicit cast `as T` (`K08001`), adjust call
  arguments or unknown named arguments (`K11002`, `K11004`), convert an
  invalid `lateinit` property to a nullable `var` (`K02016`, `K02017`),
  add `inline` for `reified`, `noinline`, or `crossinline` (`K09001`,
  `K02029`), remove duplicate, conflicting, or inapplicable modifiers
  (`K02001`, `K02009`, `K02010`, `K02011`), remove an abstract
  property's initializer or abstract function's body or drop `abstract`
  (`K02015`, `K02020`), add a `const` initializer or remove `const`
  (`K02013`, `K02014`), and raise the module's configured Kotlin
  language version (`K27005`, `K27006`, `K27009`, `K27011`, `K27013`,
  `K27014`).

Every error-level `quickfix` code action gives users a direct,
single-step repair for compile errors they must resolve before the code
can build.

## REQ-9916

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-tests/tests/it/rename_textual_occurrences_contract.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_public.rs,
  tests/crates/vlie-ide-tests/tests/core/spelling_tests.rs]

Rename MUST edit each use of a symbol in the other language to the name
that use spells after the rename: renaming Kotlin `var size` to `count`
edits a Java `getSize()` to `getCount()` and `setSize(1)` to
`setCount(1)`. A JVM module suffix MUST be retained, and a name pinned
by `@JvmName` stays unchanged. A Kotlin call of the value of a Java
getter's property MUST take the new property's name and a call of the
getter the new getter's, also where one name spells both: renaming
`isCallback` to `getHandler` edits `j.isCallback(1)` to `j.handler(1)`
and `j.isCallback()` to `j.getHandler()`.

A rename that leaves cross-language uses unchanged breaks mixed
Java/Kotlin builds because Java then calls an accessor that kotlinc no
longer emits.

## REQ-1416

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/api_change.rs,
  tests/crates/vlie-script-tests/tests/it/edits.rs]

One `vlie_eval` call MUST be able to change the signature of a Java
method together with its Java and Kotlin overrides, calls, and method
and callable references, including Kotlin calls with named arguments and
calls that leave out default arguments. javac and kotlinc MUST accept
the committed result.

An agent that edits each file by itself finds overrides and overloads by
their text, and leaves the project broken between its edits.

## REQ-1417

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/api_change.rs]

When a signature change staged by a script would introduce an error, is
refused, or conflicts with another staged edit, Vlie MUST leave every
workspace file byte-identical.
