---
artifact: requirements
topic: service-layer
revised: 2026-12-27
---

# Service Layer requirements

## REQ-1225

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-ide-tests/tests/it/sweep.rs]

Service-layer functions MUST NOT accept or return LSP-specific types
such as `Uri`, `Position`, or LSP `TextEdit`.

## REQ-1226

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/view_signature.rs,
  crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_hover.rs,
  tests/crates/vlie-ide-semantic-tokens-tests/src/semantic_tokens_contract.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/registration_tests.rs]

A service function MUST NOT block waiting for a higher availability
level; it degrades to what the current level supports.

## REQ-1227

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/view_signature.rs,
  crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_hover.rs,
  tests/crates/vlie-ide-semantic-tokens-tests/src/semantic_tokens_contract.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/registration_tests.rs]

When semantic data is not ready, a service function MUST return its
partial result as a success value, reserving errors for invalid
requests, cancellation, and internal failures.

## REQ-1228

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-tests/tests/it/driver_longest_execution.rs,
  tests/crates/vlie-analysis-tests/tests/it/driver_unit_failures.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_delivery_contracts.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_delivery_push.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_diagnostics_tests.rs,
  tests/crates/vlie-ide-diagnostic-reports-tests/tests/it/diagnostic_cache_source_path.rs,
  tests/crates/vlie-ide-diagnostic-reports-tests/tests/it/diagnostic_cache_contract.rs,
  tests/crates/vlied-tests/tests/it/diagnostics_engine.rs,
  tests/crates/vlied-tests/tests/it/waves_engine.rs,
  tests/crates/vlied-tests/tests/it/format_organization.rs,
  tests/crates/vlied-tests/tests/it/fmt_engine.rs,
  tests/crates/vlied-tests/tests/it/output_formats.rs,
  tests/crates/vlied-tests/tests/it/watch_session_engine.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_diagnostic_reports.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_diagnostic_wire.rs]

When one diagnostic category panics, the service layer MUST return the
diagnostics of the categories that completed and mark the response
partial.

## REQ-1229

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

The service API MUST stay protocol-agnostic, so the LSP and MCP each
adapt the same functions to their own transport.

## REQ-1230

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

An IDE feature MUST NOT mutate analysis state; it reads the Salsa graph
only.

## REQ-8740

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a root-cause diagnostic such as an unresolved import is shown, the
diagnostics pipeline SHOULD hide the consequence diagnostics it causes,
such as unknown types and missing methods on that type.

## REQ-8742

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-tests/tests/it/diagnostic_availability_contract.rs,
  tests/crates/vlie-analysis-tests/tests/it/diagnostic_composition.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_delivery_contracts.rs,
  tests/crates/vlied-tests/tests/it/wave_order_contract.rs,
  tests/diagnostics/java/01-syntax/ExpectedExpr_empty_initializer_many_declarators.java,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInExpression_saturated_parse.kt]

The pipeline SHOULD cap a file at the parse availability level when it
has more than 100 parse errors, and at the syntax level when parsing
took more than 5 seconds.

## REQ-8743

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The diagnostics pipeline SHOULD record each stage's success rate and
panic frequency.

## REQ-8751

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-ide-tests/tests/it/edit_formatting.rs,
  tests/crates/vlie-ide-tests/tests/it/sweep.rs]

The service layer MUST expose completion, navigation, hover, symbols,
signature help, and formatting as protocol-agnostic APIs that delegate
to the semantic queries and formatter.

## REQ-8752

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-symbol-queries-tests/tests/it/archive_document.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/core_structure.rs]

Document symbols MUST be returned as a hierarchical tree built from the
file's ItemTree.

## REQ-8754

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_textual_occurrences_contract.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_public.rs]

Rename MUST edit the declaration and every reference across files,
renaming a Java constructor with its class and the file of a renamed
top-level class.

## REQ-8755

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/sweep.rs,
  tests/crates/vlied-tests/tests/it/transaction_engine.rs,
  tests/crates/vlied-tests/tests/it/refactor_transaction_contract.rs]

A refactoring MUST be able to return its edits as a preview without
applying them.

## REQ-8756

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_registry_contracts.rs,
  tests/crates/vlie-ide-tests/tests/it/diagnostic_code_actions_public.rs]

Code actions SHOULD be returned lightweight, with their edits computed
on `codeAction/resolve`, each reporting its code action kind.

## REQ-8758

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs,
  crates/ide/vlie-ide-completion/src/completion/cursor.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_unclosed.rs,
  crates/ide/vlie-ide-completion/src/completion/unlowered.rs,
  crates/ide/vlie-ide-completion/src/completion/unlowered/chain.rs]

Completion MUST work on incomplete code at the cursor, parsing the
broken expression with a placeholder.

## REQ-8761

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session_edits_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/session/file_ops.rs,
  tests/crates/vlie-lsp-tests/tests/it/session/file_ops/physical.rs,
  crates/ide/vlie-ide-rename/src/file_moves.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_file_moves/physical_tests.rs,
  tests/crates/vlie-ide-tests/tests/it/sweep.rs]

Refactoring edits sent to the client MUST be LSP `WorkspaceEdit`
document changes carrying document versions. A file-move transaction
MUST merge compatible edits from compilation views into a single
document change per physical source and refuse incompatible edits.

## REQ-8765

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

A suppression whose rule does not match a diagnostic MUST NOT suppress
it.

## REQ-8766

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_hover.rs,
  tests/crates/vlie-ide-tests/tests/it/sweep.rs]

Hovering a local variable MUST show its inferred type.

## REQ-8767

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-declaration-rendering-tests/tests/it/documentation_markup_work_contract.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/render_contract.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_documentation.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_hover.rs]

Hovering a method call or a class name MUST show the method's full
signature or the class declaration together with its Javadoc or KDoc
comment, rendering `@param` and `@return` tags.

## REQ-8768

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-declaration-rendering-tests/tests/it/documentation_markup_work_contract.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_documentation.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_hover.rs]

Hover content MUST be valid CommonMark markdown.

## REQ-8769

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/sweep.rs]

When no documentation source exists for a JDK or library symbol, hover
MUST still show its signature.

## REQ-8770

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/ide/vlie-ide-code-actions/src/code_actions.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_registry_contracts.rs,
  tests/crates/vlie-ide-tests/tests/it/diagnostic_code_actions_public.rs,
  tests/crates/vlie-ide-tests/tests/core/add_override_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/session/diagnostic_code_actions.rs]

For an unresolved type name in Java, Kotlin, or a Kotlin script, the
server MUST offer one action per importable workspace, JDK or classpath
candidate in qualified name order. Each action inserts a sorted import
or qualifies the use when the import conflicts (REQ-1466).

## REQ-8771

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/ide/vlie-ide-code-actions/src/code_actions.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_registry_contracts.rs,
  tests/crates/vlie-ide-tests/tests/it/diagnostic_code_actions_public.rs,
  tests/crates/vlie-ide-tests/tests/core/add_override_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

For a shown J50001 UnusedImport diagnostic, the server MUST offer
removal of the Java import without leaving a stray blank line or
deleting other text on the same line.

## REQ-8772

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/ide/vlie-ide-code-actions/src/code_actions.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_registry_contracts.rs,
  tests/crates/vlie-ide-tests/tests/it/diagnostic_code_actions_public.rs,
  tests/crates/vlie-ide-tests/tests/core/add_override_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/session/diagnostic_code_actions.rs]

For a cursor or selection in the header of a Java method that overrides
a supertype method and lacks `java.lang.Override`, the server MUST offer
a `refactor.rewrite` action that inserts the annotation before the
declaration. The action MUST use the qualified spelling when a different
type binds `Override`.

## REQ-8773

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_members.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_member_signatures.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_postfix_libraries.rs,
  crates/ide/vlie-ide-completion/src/completion/unlowered.rs,
  crates/ide/vlie-ide-completion/src/completion/unlowered/chain.rs]

After `expr.`, completion MUST offer the declared and inherited members
of the inferred type of `expr`, so `str.` on a `String` offers
`length()` and `substring()`, in Java and Kotlin files.

## REQ-8774

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_overrides.rs,
  tests/crates/vlie-ide-tests/tests/core/member_stub_shadowing_tests.rs,
  tests/crates/vlie-ide-tests/tests/core/member_stub_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_completion.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

Completion MUST offer workspace, JDK, and dependency type names in type
positions, qualified names in import statements, annotation types after
`@`, and overridable supertype methods in override position. In a Kotlin
call's argument list, it MUST offer the parameters not yet passed as
named arguments.

## REQ-8775

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/persisted_usages.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/references_and_usages.rs,
  tests/crates/vlie-ide-tests/tests/core/usages_tests.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_expected.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_inference_work_contract.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_top_level.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_types.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

Completion SHOULD rank candidates by locality, compatibility with the
expected type, and usage frequency. For a plain name the locality order
is: the keywords the typed prefix starts and the locals and parameters
in scope, then members (and the keywords while no prefix is typed), then
the types and Kotlin top-level declarations the file names without an
import (its own, its package's, imported and implicit ones), then those
that need an import or a qualified name (and the keywords the prefix
matches only by scattered letters). A type that a named import of the
same simple name shadows needs its qualified name. A nearer group ranks
before every candidate of a farther one, and the other criteria order
the candidates within a group.

## REQ-8776

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs]

A method completion SHOULD insert a snippet with a tab stop per
parameter, which shows the parameter's name where one is known and its
type where none is.

## REQ-8777

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/handler_assist.rs,
  tests/crates/vlie-lsp-tests/tests/it/signature_help.rs,
  tests/crates/vlie-ide-tests/tests/it/view_signature_arguments.rs,
  tests/crates/vlie-ide-tests/tests/it/view_signature_calls.rs,
  tests/crates/vlie-ide-tests/tests/it/view_signature.rs]

Inside a Java or Kotlin call, signature help MUST show every overload,
mark the best arity match as the active signature, and highlight the
parameter at the cursor's argument index.

## REQ-8778

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/view_signature.rs,
  tests/crates/vlie-ide-tests/tests/it/signature_help.rs]

When a generic method's type arguments can be inferred, signature help
SHOULD show the instantiated signature.

## REQ-9945

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

In a Kotlin call, signature help MUST mark as active the parameter a
named argument names, and the last function-typed parameter when the
cursor is in a trailing lambda, and label a parameter with a default
value as `name: Type = …`.

A Kotlin call passes arguments by name and outside the parentheses, so
counting commas marks the wrong parameter in `f(b = 1, a = 2)` and none
in `f(1) { … }`, and a user who can't see a default can't tell which
arguments may be left out.

## REQ-8706

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_memo_positions.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_rendering_contract.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/mocked_library_queries.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/render_contract.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_hover.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs,
  tests/crates/vlie-ide-tests/tests/it/view_library_documents.rs,
  tests/crates/vlie-ide-tests/tests/it/view_signature.rs]

A library method's or constructor's parameter names, shown by
completion, signature help and hover, MUST come from the class file's
`MethodParameters` or debug information where it has them, else from the
declaration in the class's attached source archive, and where neither
names a parameter it MUST show the parameter's type, never a synthesized
`argN`.

## REQ-9340

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/completion_postfix.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_postfix_libraries.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_completion.rs]

After `.` on a Kotlin expression, completion MUST offer the postfix
templates `let`, `also`, `apply`, `if`, `for`, `val` and `return` after
every real member, where accepting one replaces the expression, the dot
and the typed prefix with the template text as a snippet, with a text
edit on the cursor's line and the expression removed by an additional
edit. `if` MUST be offered only for a `Boolean` expression and `for`
only for an iterable one, and neither for a nullable expression.
