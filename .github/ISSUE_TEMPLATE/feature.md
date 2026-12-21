---
name: Feature
about: Track a capability or design from research through implementation and tests
labels: type:design
assignees: retran
---

<!--
Title: a plain sentence stating the capability, with no type/scope prefix.
Apply all five orthogonal labels (see WORKFLOW.md):
  type:design | area:<subsystem> | lang:<java|kotlin|polyglot> | priority:<level> | track:<track>
-->

> **Roadmap:** Wave TBD  
> **Dependencies:** (list blocking issues as `#N, #M`, or remove if none)  
> **Addresses:** `REQ-NNNN`

---

## Research

<!-- State the user need, relevant evidence and sources, and the unknowns to resolve. -->

## Decision

<!-- What capability is added and which crate/layer owns it. -->

## Why

<!-- User need and what stays broken or incomplete without it. -->

## Alternatives

| Alternative | Better at | Why it lost |
| :---------- | :-------- | :---------- |
| Do nothing  | No work   |             |

## What it costs

<!-- Record tradeoffs, including maintenance and verification. -->

## What would reverse it

<!-- Describe evidence that would reopen the decision. -->

## Consequences

<!-- Identify affected callers, requirements, specifications, and rollout. -->

## How I will know it was realised

- [ ] Observable behavior verified by automated tests / gold fixtures
- [ ] Live specification in `project/specs/` and requirement `- tests:` in `project/requirements/` updated

## Plan

<!-- Record implementation, regression coverage, and verification steps. -->
