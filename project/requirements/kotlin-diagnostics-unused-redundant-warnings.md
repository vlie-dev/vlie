---
artifact: requirements
topic: kotlin-diagnostics-unused-redundant-warnings
revised: 2026-12-20
---

# Kotlin Diagnostics Unused Redundant Warnings requirements

## REQ-6596

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/diagnostics/kotlin/29-unused-and-redundant-code-warnings, crates/vlie-cfg/tests/liveness.rs]

When K29001 UnusedVariable is enabled and a reachable Kotlin local variable or destructuring component is neither read nor assigned after its declaration, the flow analysis MUST report K29001 on its name.

The code mirrors kotlinc's `UNUSED_VARIABLE`, which kotlinc reports only under `-Wextra`, so it is off by default. A local named `_`, a catch parameter, a for-loop variable, a local function and a local a lambda, an object literal, a local class or a local function parameter default captures are never reported. Every `when` condition counts as a use of the locals it reads.

## REQ-6597

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/diagnostics/kotlin/29-unused-and-redundant-code-warnings, crates/vlie-cfg/tests/liveness.rs]

When K29002 VariableNeverRead is enabled and a reachable Kotlin local variable is assigned after its declaration but never read, the flow analysis MUST report K29002 on its name.

The code mirrors kotlinc's `VARIABLE_NEVER_READ`, which kotlinc reports only under `-Wextra`, so it is off by default. Each assignment of such a local reports K29003 when that code is enabled.

## REQ-6598

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/diagnostics/kotlin/29-unused-and-redundant-code-warnings, crates/vlie-cfg/tests/liveness.rs]

When K29003 AssignedValueIsNeverRead is enabled and a reachable assignment to a Kotlin local, including an increment or a compound assignment, writes a value no read sees, because every path overwrites it or leaves the local's scope first, the flow analysis MUST report K29003 on the assigned local.

The code mirrors kotlinc's `ASSIGNED_VALUE_IS_NEVER_READ`, which kotlinc reports only under `-Wextra`, so it is off by default. A handler's read keeps the values it may observe live. A capture by a lambda, object literal, local class or local function parameter default prevents a dead-store warning. Mutating a receiver through `plusAssign` writes no value to the local.

## REQ-6599

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/diagnostics/kotlin/29-unused-and-redundant-code-warnings, crates/vlie-cfg/tests/liveness.rs]

When K29004 VariableInitializerIsRedundant is enabled and the initializer of a reachable Kotlin local that some expression reads writes a value every path overwrites before any read, the flow analysis MUST report K29004 on the initializer.

The code mirrors kotlinc's `VARIABLE_INITIALIZER_IS_REDUNDANT`, which kotlinc reports only under `-Wextra`, so it is off by default.
