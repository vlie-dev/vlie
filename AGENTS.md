---
id: constitution
artifact: constitution
status: live
revised: 2026-12-30
---

# Agent instructions

## Start with the record

Read [project/README.md](project/README.md) and identify the area in
scope. Before implementation, read the linked issue, the relevant
current specification, and its requirements. Use
[WORKFLOW.md](WORKFLOW.md) for shared contribution and release
instructions, [CODING_GUIDELINES.md](CODING_GUIDELINES.md) for Rust and
architecture, and [TESTING_GUIDELINES.md](TESTING_GUIDELINES.md) for
verification. Load the sections that apply to the change.

Requirements define the obligations. Specifications describe implemented
behavior. Open decisions, unimplemented features, and verified defects
live in GitHub issues. Update the record and test links when behavior
changes. Use American English.

## Own the mechanism

Trace a defect to the layer that owns its invariant. Fix that layer and
cover the relevant Java and Kotlin paths. Preserve the parser, HIR,
semantic, LSP, and Starlark boundaries and remove paths that a change
replaces. Record a decision in the issue when the design or ownership
changes. Link any deferral.

- Preserve Salsa dependencies and cancellation. Return an `AstPtr` and
  owned data across query boundaries. Resolve syntax handles in the
  consuming query.
- Keep useful parser recovery and stable green-tree output.
- Validate VFS, LSP, configuration, project model, and Starlark inputs.
- Keep script host code in `vlie-script`, above the IDE owner crates,
  `vlie-workspace`, and `vlie-analysis`. A host value owns its data, and
  each host call has a stability mark in `HOST_CALLS`.
- Keep diagnostic codes, severity, and emitters consistent with the
  relevant language theme specification and the table in
  `vlie-diagnostics`.
- Give each diagnostic and `quickfix` code action what "What a
  diagnostic and a `quickfix` code action ship with" in
  TESTING_GUIDELINES.md lists, also when the issue doesn't repeat it.
- Preserve recorded compiler verdicts and write a focused regression
  fixture. The corpus accepts zero known false positives.

## Worktree and checks

Use a branch and keep unrelated user changes. Prefer the harness's
native file tools when available. Run one Cargo test invocation at a
time per worktree. Use the local verification tiers in
[WORKFLOW.md](WORKFLOW.md). Before tagging or queueing, verify the exact
candidate and report completed, failed, and skipped checks. Keep release
and migration publication within the scope approved by the maintainer.
Obtain explicit owner approval before deleting a specification or an
approved requirement.

Do not lower a lint, narrow a harness filter, raise a timeout, or
rewrite a baseline to make a run pass. Report a missing tool and the
check it prevented. Run a full corpus check only when asked. Remove
worktrees you created after their branch lands.

## Contributions

Write signing, DCO, and issue trailers according to
[WORKFLOW.md](WORKFLOW.md), and follow the
[clean-room policy](CLEAN_ROOM.md) and [AI usage policy](AI_POLICY.md).
The human contributor owns the DCO certification and signs off using
their approved Git identity. Keep commit bodies brief and reserve
extensive test output for the PR. Keep issue, PR, and commit wording
focused on the project and its change.
