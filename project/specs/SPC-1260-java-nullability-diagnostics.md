---
id: SPC-1260
artifact: spec
status: live
revised: 2027-01-02
states: [REQ-9743]
---

# Java nullability diagnostics (theme 12)

## Status

Theme `12` is **complete** and permanently empty for Java: **0**
implemented codes and **0** reserved codes (`REQ-9743`).

- **Emitting crates:** None for Java. `vlie-inference-type-attribution`
  (`application_diagnostics.rs::maybe_emit_platform_coercion`) enforces
  the Java exclusion by returning immediately for Java source.

## Scope

Theme `12` holds no Java diagnostic. Java source has no non-null types,
so a value of unknown nullability—such as one read from Java bytecode
with no nullability annotation—never triggers a platform-type coercion
diagnostic in Java source (`REQ-9743`).

## Boundary

- Kotlin's compiler-rule null-safety catalog lives in Kotlin theme `12`,
  and Kotlin reports a Java platform type coerced to non-null under the
  advisory code `K46001` `KPlatformTypeCoercion`.
- `maybe_emit_platform_coercion` in
  `crates/infer/vlie-inference-type-attribution/src/application_diagnostics.rs`
  returns immediately when `is_java(ctx)` holds, so platform-type
  coercion checking runs for Kotlin source alone.
- Advisory nullness checks for Java belong in advisory theme `46`
  (`nullness`), not compiler-rule theme `12`.

## Behaviour

A method call on a receiver of unknown nullability in Java source is
typed directly from the resolved candidate's return type and reports no
nullability diagnostic (`REQ-9743`).

## Failure paths

None: theme `12` emits no diagnostics for Java.
