---
id: index
artifact: index
status: live
revised: 2026-12-19
---

# Vlie project record

What Vlie is obliged to do and how its implemented subsystems behave. Code lives under `crates/`, `editors/`, and `grammars/`, repository guidelines live at the root (`AGENTS.md`, `CODING_GUIDELINES.md`, `TESTING_GUIDELINES.md`, `WORKFLOW.md`), and all open design decisions, unimplemented diagnostic catalogs, and live defects are tracked as [GitHub issues](https://github.com/vlie-dev/vlie/issues).

Specifications describe only the currently implemented system; requirements state what must hold across the platform.

| Kind            | Where                                                              | Identifier | Lifetime |
| :-------------- | :----------------------------------------------------------------- | :--------- | :------- |
| Vision          | [`vision.md`](vision.md)                                           | named      | living   |
| Specification   | `specs/SPC-NNNN-<topic>.md`                                        | `SPC-NNNN` | living   |
| Requirement     | `requirements/<topic>.md`                                          | `REQ-NNNN` | record   |
| Open work       | [GitHub Issues](https://github.com/vlie-dev/vlie/issues)           | `#N`       | tracker  |
| Gold-test guide | [`../tests/diagnostics/README.md`](../tests/diagnostics/README.md) | named      | living   |

A requirement is a `## REQ-NNNN` section inside its topic file under `requirements/`. Implemented non-judgement requirements record the repository paths of the automated tests that verify them in their `- tests: [...]` field.

Record indexes are computed on demand from the tree rather than committed in `README.md` files:

- `paw index [<kind>]` prints the index of one kind (`specification` or `requirement`) or every populated kind.
- `paw status` shows requirement counts (`built` vs. `open`).
- `paw show <id>` prints one artifact, what it names, and what cites it.
- `paw find <query>` searches across specifications and requirements.
- `paw check` validates front matter, identifiers, relations, section shapes, and rules (including `tests-exist`).
