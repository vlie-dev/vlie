---
artifact: requirements
topic: java-diagnostics-catalog
revised: 2026-12-19
---

# Java Diagnostics Catalog requirements

## REQ-4001

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests:
  [tests/crates/vlie-diagnostics-tests/tests/it/diagnostic_descriptor_macros.rs]

A theme number `MM` MUST denote the same theme in the Java (`J`) and
Kotlin (`K`) code sets, while the two code sets stay fully separate.
