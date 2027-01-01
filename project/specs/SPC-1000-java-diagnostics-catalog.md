---
id: SPC-1000
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-5353,
    REQ-5354,
    REQ-4001,
    REQ-7200,
    REQ-7909,
    REQ-9714,
    REQ-9715,
    REQ-9720,
    REQ-9725,
    REQ-9783,
  ]
---

# Java diagnostics catalog

## Status

| Field                         | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| ----------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implemented codes (`kind.rs`) | **704** total (**557** `Error`, **143** `Warning`, **2** `Information`, **2** `Hint`): 687 in compiler-rule themes `00`–`33`, 6 in advisory theme `43` (`J43001`–`J43006`), 3 in advisory theme `50` (`J50001`–`J50003`), 6 in advisory theme `54` (`J54001`–`J54006`), and 2 in internal band `90` (`J90001`, `J90002`)                                                                                                                                                                                      |
| Populated themes              | 29 compiler-rule themes (`00`–`11`, `13`–`15`, `19`–`25`, `27`–`33`), advisory themes `43` (`J43001`–`J43006`), `50` (`J50001`–`J50003`) and `54` (`J54001`–`J54006`), and internal band `90` (`J90001`, `J90002`); theme `12` is empty for Java (`REQ-9743`), and advisory themes `40`–`42`, `44`–`49`, `51`–`53`, `60`–`63`, `70`–`74`, and `80`–`83` hold 0 built-in Java codes                                                                                                                            |
| Emitting crates               | `vlie-parse-queries` (lexer, parser, CST syntax analysis, version gates), `vlie-name-resolution` (import map, name resolution), `vlie-inference-bodies` (type inference, call resolution), `vlie-cfg-queries` (control flow, dataflow, exhaustiveness), `vlie-analysis` (semantic analysis, JPMS module graph, compilation options, class-file checks, extension diagnostics, panic and depth recovery); `J33063` alone comes from the `vlie` CLI and `vlie-lsp`, on `vlie-sync-dispatch`'s freshness verdict |

All 29 populated compiler-rule themes (`00`–`11`, `13`–`15`, `19`–`25`,
`27`–`33`), advisory themes `43` (`J43001`–`J43006`), `50`
(`J50001`–`J50003`) and `54` (`J54001`–`J54006`), and the internal band
(`J90001`–`J90002`) have active descriptors in
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs`. Automated tests
in `tests/crates/vlie-diagnostics-tests/tests/it/model.rs` and
`tests/crates/vlie-testsuite/tests/it/` enforce code uniqueness,
theme-language alignment, `javac` lint category rules, per-code
requirements, condition coverage, and `javac` counterpart and range
agreement.

## Scope

This parent specification defines the whole-catalog contract for every
Java diagnostic Vlie emits, organized into user-toggleable semantic
themes. Each populated theme has a child specification (`SPC-1020`
through `SPC-1480`, `SPC-1828` through `SPC-1833`, `SPC-1843`,
`SPC-1850`, and `SPC-1854`) that defines its individual implemented
codes and rule conditions; unpopulated advisory themes (`40`–`42`,
`44`–`49`, `51`–`53`, `60`–`63`, `70`–`74`, `80`–`83`) gain a child
specification when their first codes ship. The cross-language code
scheme lives in `SPC-0780`.

## Boundary

- Java (`J`) and Kotlin (`K`) diagnostics are completely separate sets;
  `SPC-1500` holds the Kotlin catalog (`REQ-4001`).
- Themes `16` (Delegation), `17` (Smart casts), `18` (Operators and
  conventions), `26` (Multiplatform expect/actual), and `64` (Idiomatic
  library calls) are Kotlin-only in `Category`
  (`crates/base/vlie-diagnostics/src/diagnostics/category.rs`) and have
  no Java members.
- Theme `12` (Nullability) has no Java members because Java has no
  null-safety type system of its own (`REQ-9743`).
- Every built-in Java diagnostic is defined once in the `diagnostics!`
  table in `crates/base/vlie-diagnostics/src/diagnostics/kind.rs`.
- Apart from `J33063`, the project-model notice the CLI and the language
  server emit on build files outside any query (`SPC-0160`), each Java
  diagnostic is emitted inside its stage's existing memoized per-file
  query (`syntax_diagnostics`, `resolution_diagnostics`,
  `type_diagnostics`, `flow_diagnostics`, or `semantic_diagnostics`),
  reading facts owned by other layers through their memoized queries
  without recomputation and returning owned data only (never a `rowan`
  syntax node).
- Each Java compiler-mirror descriptor and its theme specification
  record the `javac` 25 diagnostic key(s) reported for the input the
  code's rule describes (`REQ-9783`). In `kind.rs`, the counterpart sits
  beside the code (for example,
  `TypeMismatch = "J08001" => javac["prob.found.req"]`), and
  `tests/crates/vlie-testsuite/tests/it/counterparts.rs` verifies both
  the descriptor and every theme specification's `javac ref:` entries
  against the recorded fixture verdicts.
- Every Java descriptor states its compiler counterpart explicitly in
  `kind.rs` (`REQ-3417`): 672 descriptors map to `Counterpart::Javac`,
  and 21 descriptors map to `Counterpart::VlieOnly` — `J33058`,
  `J33061`, and `J33062` (Vlie-only warnings in compilation theme `33`),
  `J33063` (the stale project-model notice in theme `33`),
  `J43001`–`J43006` in advisory theme `43`, `J54001`–`J54006` in
  advisory theme `54`, `J50001` (`UnusedImport`), `J50002`
  (`UnusedLocalVariable`) and `J50003` (`DeadStore`) in advisory theme
  `50`, and the internal-band diagnostics `J90001` (`JInternalError`)
  and `J90002` (`JInternalLimit`).
- Codes `J00023`, `J00025`, and `J00026` (inputs `javac` accepts),
  `J03004` (two single-static imports of one name, which `javac`
  accepts), `J00020` (the first unescaped `"""` closes a text block, and
  `J00019` and `J00004` own its `javac` keys), and `J14007` (`J01075`
  owns the `class.not.allowed` key) are permanently unassigned and never
  reused.

## Behaviour

### Code shape

Java codes use `J<MM><NNN>`, as in `J13006`. The two theme digits and
three sequence digits stay fixed at assignment. The descriptor in
`kind.rs` determines the current theme and level.

The same `MM` denotes the same theme in both Java and Kotlin
(`REQ-4001`). Codes in the `90`–`99` band (`Category::Internal`) report
Vlie's own failures (`J90001 JInternalError`, `J90002 JInternalLimit`)
and sit outside the user-facing theme catalog.

### Numbering state

The final three-digit sequence `NNN` is assigned when a diagnostic is
implemented and finalized. A theme specification card with a complete
code (such as `J03001`) represents an implemented code; a card with the
pending marker (such as `J03NNN`) represents a deferred rule with no
descriptor in `kind.rs` and no requirement.

### Themes

A numbered theme holds either compiler rules (`00`–`33`, mirroring
`javac` errors and warnings) or advisory checks (`40`–`83`, no compiler
counterpart), with Vlie-only compilation advisories `J33058`, `J33061`,
and `J33062` in theme `33`. Themes `16`, `17`, `18`, `26`, and `64` are
Kotlin-only and have no Java members.

| `MM` | Theme                                | Kind          | Spec       | Implemented codes (`kind.rs`)                  |
| ---- | ------------------------------------ | ------------- | ---------- | ---------------------------------------------- |
| `00` | Lexical                              | compiler rule | `SPC-1020` | 29 (27 `Error`, 2 `Warning`)                   |
| `01` | Syntax                               | compiler rule | `SPC-1040` | 101 (100 `Error`, 1 `Warning`)                 |
| `02` | Modifiers and declaration shape      | compiler rule | `SPC-1060` | 17 (16 `Error`, 1 `Warning`)                   |
| `03` | Imports and packages                 | compiler rule | `SPC-1080` | 6 (6 `Error`)                                  |
| `04` | Visibility and access                | compiler rule | `SPC-1100` | 12 (11 `Error`, 1 `Warning`)                   |
| `05` | Redeclaration and conflicts          | compiler rule | `SPC-1120` | 16 (15 `Error`, 1 `Warning`)                   |
| `06` | Resolution                           | compiler rule | `SPC-1140` | 10 (10 `Error`)                                |
| `07` | Context and receivers                | compiler rule | `SPC-1160` | 19 (17 `Error`, 2 `Warning`)                   |
| `08` | Type compatibility                   | compiler rule | `SPC-1180` | 43 (42 `Error`, 1 `Warning`)                   |
| `09` | Generics and type arguments          | compiler rule | `SPC-1200` | 21 (12 `Error`, 9 `Warning`)                   |
| `10` | Type inference                       | compiler rule | `SPC-1220` | 8 (8 `Error`)                                  |
| `11` | Call application                     | compiler rule | `SPC-1240` | 17 (15 `Error`, 2 `Warning`)                   |
| `12` | Nullability                          | compiler rule | `SPC-1260` | 0 (no Java members, `REQ-9743`)                |
| `13` | Overriding and inheritance           | compiler rule | `SPC-1280` | 30 (25 `Error`, 5 `Warning`)                   |
| `14` | Class-kind semantics                 | compiler rule | `SPC-1300` | 39 (39 `Error`)                                |
| `15` | Annotations                          | compiler rule | `SPC-1320` | 44 (41 `Error`, 3 `Warning`)                   |
| `19` | Control-flow jumps                   | compiler rule | `SPC-1340` | 9 (8 `Error`, 1 `Warning`)                     |
| `20` | Reachability and returns             | compiler rule | `SPC-1360` | 8 (7 `Error`, 1 `Warning`)                     |
| `21` | Definite assignment and finality     | compiler rule | `SPC-1380` | 10 (10 `Error`)                                |
| `22` | Exhaustiveness                       | compiler rule | `SPC-1400` | 19 (19 `Error`)                                |
| `23` | Exceptions                           | compiler rule | `SPC-1420` | 10 (8 `Error`, 2 `Warning`)                    |
| `24` | Initialization and construction      | compiler rule | `SPC-1440` | 15 (11 `Error`, 4 `Warning`)                   |
| `25` | Modules / JPMS                       | compiler rule | `SPC-1460` | 47 (35 `Error`, 12 `Warning`)                  |
| `27` | Language-version and feature gates   | compiler rule | `SPC-1480` | 24 (17 `Error`, 7 `Warning`)                   |
| `28` | Documentation comment syntax         | compiler rule | `SPC-1828` | 33 (28 `Error`, 5 `Warning`)                   |
| `29` | Unused and redundant code warnings   | compiler rule | `SPC-1829` | 6 (6 `Warning`)                                |
| `30` | Deprecation and opt-in               | compiler rule | `SPC-1830` | 5 (1 `Error`, 4 `Warning`)                     |
| `31` | Serialization rules                  | compiler rule | `SPC-1831` | 19 (19 `Warning`)                              |
| `32` | Suspicious construct warnings        | compiler rule | `SPC-1832` | 6 (6 `Warning`)                                |
| `33` | Compilation                          | compiler rule | `SPC-1833` | 64 (27 `Error`, 36 `Warning`, 1 `Information`) |
| `40` | Equality and comparison              | advisory      | —          | 0                                              |
| `41` | Numeric pitfalls                     | advisory      | —          | 0                                              |
| `42` | Strings, formats and patterns        | advisory      | —          | 0                                              |
| `43` | Collections, arrays and optionals    | advisory      | `SPC-1843` | 6 (5 `Warning`, 1 `Hint`)                      |
| `44` | Control flow and conditions          | advisory      | —          | 0                                              |
| `45` | Ignored results and API misuse       | advisory      | —          | 0                                              |
| `46` | Nullness                             | advisory      | —          | 0                                              |
| `47` | Shadowing and hiding                 | advisory      | —          | 0                                              |
| `48` | Inheritance and initialization order | advisory      | —          | 0                                              |
| `49` | Exception handling                   | advisory      | —          | 0                                              |
| `50` | Unused code                          | advisory      | `SPC-1850` | 3 (2 `Warning`, 1 `Information`)               |
| `51` | Redundant declarations               | advisory      | —          | 0                                              |
| `52` | Redundant syntax and qualifiers      | advisory      | —          | 0                                              |
| `53` | Simplifiable expressions             | advisory      | —          | 0                                              |
| `54` | Simplifiable library calls           | advisory      | `SPC-1854` | 6 (5 `Warning`, 1 `Hint`)                      |
| `60` | Naming conventions                   | advisory      | —          | 0                                              |
| `61` | Formatting and declaration style     | advisory      | —          | 0                                              |
| `62` | Discouraged constructs               | advisory      | —          | 0                                              |
| `63` | Idiomatic alternatives               | advisory      | —          | 0                                              |
| `70` | Performance                          | advisory      | —          | 0                                              |
| `71` | Concurrency                          | advisory      | —          | 0                                              |
| `72` | Resources                            | advisory      | —          | 0                                              |
| `73` | Serialization                        | advisory      | —          | 0                                              |
| `74` | Security                             | advisory      | —          | 0                                              |
| `80` | Legacy API migration                 | advisory      | —          | 0                                              |
| `81` | Platform and API usage               | advisory      | —          | 0                                              |
| `82` | Documentation comments               | advisory      | —          | 0                                              |
| `83` | Design                               | advisory      | —          | 0                                              |

Outside the numbered themes, the internal band (`90`) holds 2 `Error`
codes (`J90001 JInternalError`, `J90002 JInternalLimit`), bringing the
total in `crates/base/vlie-diagnostics/src/diagnostics/kind.rs` to
**704** Java descriptors.

### Compiler parity

The default reference compiler is `javac` 25 at the project's language
level. Explicit Java 26 and 27 diagnostic fixtures use the corresponding
release pins in `tests/oracle/reference.toml` (SPC-0790).

- **Clean-room reference rule**: `javac` serves only as an observable
  reference for program verdicts; Vlie implements its own semantic model
  without a JVM at analysis time (`REQ-7080`) and never copies compiler
  code.
- **Spec-vs-compiler exception rule**: A disagreement with `javac` is a
  Vlie defect unless the compiler verdict contradicts the Java Language
  Specification and users rely on the specification's reading, in which
  case that single condition is carved out into its own requirement.
- Vlie reports no `Error`-level diagnostic on a Java source file `javac`
  25 compiles without error (`REQ-9714`), and reports an `Error`-level
  diagnostic on every line where `javac` 25 reports an in-scope error
  (`REQ-9715`).
- Every Vlie Java error code mapped to a `javac` error key fires on the
  line of each of `javac`'s own diagnostic examples for that key, except
  an example this catalog lists as out of reach with its reason
  (`REQ-9725`). `javac`'s diagnostic examples run isolated, one input
  per oracle invocation, and act as a floor: when a theme passes
  examples yet still gets false positives or misses on real corpus
  projects, corpus-reduced hand-written fixtures become the primary
  input. If a newer `javac` release changes keys enough to require
  rework across themes, the reference compiler target moves as a whole.
  A theme's error rows are complete when every code they map to fires on
  `javac`'s examples, every code has a requirement in force, condition
  fixtures, and a compiler counterpart in its descriptor, every
  hand-written case in its theme specification agrees with its pinned
  reference javac, and its codes report zero false positives on corpus
  projects; each theme specification records its status.
- The catalog carries no code for an error that `javac` never emits for
  Java 8 and later sources, such as `type.var.more.than.once`
  (`REQ-7909`). A retired pre-Java-8 `javac` diagnostic such as
  `type.var.more.than.once` is introduced only if Vlie adds support for
  a source level older than Java 8 whose inference emits it, or if a
  supported modern `javac` release (Java 8+) is shown to emit it for an
  input not already covered by `J10002` or `J10003`.

Each distinct `javac` 25 error gets its own `Error`-level code in the
subject theme whose rules it enforces—rather than folding unrelated
rules into an existing or generic code, so counterpart tests and
`quickfix` code actions stay exact; two codes merge only if `javac` merges them
under one key. Each error is emitted from the earliest pipeline stage
that has the facts to decide it: CST syntax analysis handles syntactic
shapes so syntax errors do not wait on inference, while semantic or
inference checks run when resolved names or types are needed so semantic
errors are not guessed from syntax.

Each `javac` warning is a `Warning`-level diagnostic—one descriptor per
distinct condition—that Vlie reports on the line where `javac` 25
reports it (`REQ-9720`):

- Every Java warning descriptor that mirrors `javac` names the `javac`
  lint category that switches it (`lint = "..."`), `always` for a key
  `javac` prints with no category, or an explicit compiler-flag string
  starting with `-` for diagnostics gated by a dedicated option
  (`-Xdoclint` for theme `28`, and hidden `-XD` flags such as
  `-XDfind=diamond`, `-XDfind=local`, `-XDfind=lambda`,
  `-XDfind=method`, `-XDuseBeforeDeclarationWarning`, and
  `-XDwarnOnAccessToMembers`).
- Default-on state is declared directly on each descriptor in
  `crates/base/vlie-diagnostics/src/diagnostics/kind.rs` via
  `default = off` (`REQ-3415`, `REQ-9720`) and verified against
  `javac_default_lint` in
  `crates/base/vlie-diagnostics/src/diagnostics/meta/mod.rs`, tracking
  `javac`'s measured defaults rather than advisory-tier default-off
  rules: enabled by default for `dep-ann` (from Java 9), `strictfp`
  (from Java 17), `requires-transitive-automatic`, `opens`, `module`,
  `removal`, `preview` (while preview is off; the preview-only warnings
  `J27022` and `J33052` declare `default = off`), `identity`,
  `incubating`, `always`, and `options`; disabled by default for every
  other category and for `-Xdoclint` and `-XD*` option-gated
  diagnostics.
- Off-by-default compiler-mirror warning checks gate their work
  structurally (`check_enabled`), so disabled warnings incur zero
  analysis cost on a default run.
- Diagnostics gated by an option starting with `-` (including theme
  `28`'s 28 `-Xdoclint` `Error` diagnostics) remain configurable because
  `javac` compiles the source without that option.
- An overriding method's extra `throws` clause covered after erasure
  reports the warning `J13015 UncheckedOverrideThrows` in category
  `unchecked` (off by default); the uncovered case reports the error
  `J13006 OverrideThrowsBroaderChecked`.
- Hidden `-XD` options passed to a compilation reach Vlie through its
  compiler arguments, including `-XDforcePreview`,
  `-XDprocess.packages`, `-XDfind=*`, `-XDuseBeforeDeclarationWarning`,
  and `-XDwarnOnAccessToMembers`.

### Conformance

`cargo xtask oracle --javac-examples` (`SPC-0815`) checks Vlie against
`javac` 25's diagnostic examples:

- **Out of reach (driver-simulated I/O failures)**: `ClassCantWrite` and
  `ErrorReadingFile` are skipped because their driver mode simulates a
  file manager that fails to write or read, which no source tree
  reproduces.
- **Skipped source files**: `ModuleNotFoundInModuleSourcePath` emits
  `J25046` on a file `javac` skips because `-m` names a module absent
  from its module source path, which the oracle leaves unjudged.
- **Annotation-processor diagnostics**: Examples with annotation
  processors compare against the diagnostics `vlie sync` captures from
  the build's `javac`, matching `proc.messager` and `Filer` keys.
- **Processor-generated bad class files (`InvalidDefaultInterface`,
  `InvalidStaticInterface`)**: `J33047 GeneratedClassFileUnreadable`
  (`SPC-1833`) reports `cant.access(bad.class.file.header)` from the
  build capture recorded during `vlie sync`; a source-only run without a
  capture cannot observe a class file written only by a running
  processor.
- **Command-line class and package operands**:
  `J33044 ProcClassNamesWithoutProcessing`
  (`proc.no.explicit.annotation.processing.requested`),
  `J33045 ProcCantFindClass` (`proc.cant.find.class`), and
  `J33046 ProcPackageDoesNotExist` (`proc.package.does.not.exist`) cover
  forked `javac` invocations that pass class or package name operands
  (`SPC-1833`).

### Ranges

A Java diagnostic whose code has a `javac` counterpart covers the
erroneous construct, and the position `javac` 25 reports the same error
at lies inside its range, at its start when the range is empty, or is
the position recorded in `Diagnostic::reported_at` (`REQ-5353`):

- **Declaration-level errors**: apply to class, interface, enum, record,
  annotation type, module, method, constructor, field, and variable
  declarations; cover the declaration's header from its first modifier
  or declaration keyword to the end of its name, excluding annotations
  because annotations are constructs of their own and `javac` never
  reports a declaration error at one (`REQ-5354`).
- **Annotation errors**: cover the entire annotation starting at `@`.
- **Clause errors**: cover a single-type `catch` clause from `catch`
  through `)` (for example, `catch (Ex2 e)`), a `case` label from `case`
  through its last label (for example, `case 1`), and an `extends`,
  `implements`, `permits`, or `throws` clause from its keyword through
  the offending type or type list.
- **Member selection errors**: cover `.` and the selected member name.
- **Missing tokens**: use an empty range at `javac`'s reported position
  (`Diagnostic::at_point`).

When a construct does not contain `javac`'s reported
position—specifically for modifiers that `javac` reports at the
declaration's name, and for syntax errors that `javac` reports after
reading past the construct—the diagnostic records `javac`'s position in
`Diagnostic::reported_at`, the gold file prints a `reported` line, and
the theme specification documents the exception. If wider
declaration-header ranges prove noisy in editors, those codes narrow to
the declaration's name while recording `javac`'s position in
`Diagnostic::reported_at`.
`tests/crates/vlie-testsuite/tests/it/counterparts.rs` checks every Java
gold row with a recorded `javac` verdict against this invariant.

### Card fields

Each code card in a Java theme specification carries a header with the
code and name, a description of the trigger condition, an example, a
`Message`, a `Detection` rule (with a trailing `javac ref:` clause for
compiler mirrors), an `Emission` line naming the owning stage, and a
`Recovery` line. Cards whose default severity differs from `Error` state
their severity and lint category explicitly.

## Failure paths

- **Counterpart coverage**: All 704 Java descriptors carry an explicit
  counterpart — 683 `Counterpart::Javac` descriptors and 21
  `Counterpart::VlieOnly` descriptors (`J33058`, `J33061`, `J33062`,
  `J33063`, `J43001`–`J43006`, `J50001`–`J50003`, `J54001`–`J54006`,
  `J90001`, `J90002`).
- **Permanent sequence holes**: Retired or unused numbers—including
  `J00020`, `J00023`, `J00025`, `J00026`, `J01013`, `J01014`, `J01055`,
  `J01067`, `J01074`, `J01096`, `J03004`, `J08035`–`J08039`, `J14007`,
  and `J14014`—remain unassigned permanent holes.
- **Per-code requirement coverage**: Every Java `Error` descriptor other
  than `Counterpart::VlieOnly` internal codes (`J90001`, `J90002`) has
  at least one requirement in force naming its code, enforced by
  `tests/crates/vlie-testsuite/tests/it/requirements.rs`.
