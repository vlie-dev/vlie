---
id: index
artifact: index
status: live
revised: 2026-12-30
---

# Vlie project record

What Vlie is obliged to do and how its implemented subsystems behave.
Code lives under `crates/`, `editors/`, and `grammars/`, repository
guidelines live at the root (`AGENTS.md`, `AI_POLICY.md`,
`CLEAN_ROOM.md`, `CODING_GUIDELINES.md`, `TESTING_GUIDELINES.md`,
`WORKFLOW.md`), and all open design decisions, unimplemented diagnostic
catalogs, and live defects are tracked as
[GitHub issues](https://github.com/vlie-dev/vlie/issues).

Specifications describe only the currently implemented system;
requirements state what must hold across the platform.

| Kind            | Where                                                              | Identifier | Lifetime |
| :-------------- | :----------------------------------------------------------------- | :--------- | :------- |
| Vision          | [`vision.md`](vision.md)                                           | named      | living   |
| Specification   | `specs/SPC-NNNN-<topic>.md`                                        | `SPC-NNNN` | living   |
| Requirement     | `requirements/<topic>.md`                                          | `REQ-NNNN` | record   |
| Open work       | [GitHub Issues](https://github.com/vlie-dev/vlie/issues)           | `#N`       | tracker  |
| Gold-test guide | [`../tests/diagnostics/README.md`](../tests/diagnostics/README.md) | named      | living   |

A requirement is a `## REQ-NNNN` section inside its topic file under
`requirements/`. Implemented non-judgement requirements record the
repository paths of the automated tests that verify them in their
`- tests: [...]` field.
