---
name: Bug
about: Verified defect in Vlie (replaces bug record files)
labels: type:bug
assignees: retran
---

<!--
Title: a plain sentence stating what is broken, with no BUG/type/scope prefix.
Apply all five orthogonal labels (see WORKFLOW.md):
  type:bug | area:<subsystem> | lang:<java|kotlin|polyglot> | priority:<level> | track:<track>
-->

> **Roadmap:** Wave TBD  
> **Dependencies:** (list blocking issues as `#N, #M`, or remove if none)  
> **Violates:** `REQ-NNNN`

---

## Reproduction

<!-- Minimal self-contained reproducer (Java/Kotlin snippet, fixture path, CLI command, or scratch project). -->

## Workspace report

<!-- For workspace problems, attach the output of `vlie doctor --project <dir> --format json`. Review local paths and build error messages before sharing. -->

## Daemon log

<!-- For daemon or editor problems, attach the output of `vlie daemon logs --lines 200`. Review local paths before sharing. -->

## What the system does

<!-- Exact current behavior, diagnostic output, panic trace, or wrong file/line in `crates/...`. -->

## What it should do, and why

<!-- Expected behavior per `project/specs/`, `project/requirements/`, JLS/KLS, or `javac`/`kotlinc` oracle verdict. -->

## Triage

<!-- Owning crate/layer, broken invariant/mechanism, severity, and why the defect occurs. -->

## Plan

1. Add a failing regression test or gold fixture reproducing the defect.
2. Fix the owning mechanism (not a call-site workaround).
3. Update `project/specs/` or `project/requirements/` if needed and verify with `mise run verify`.
