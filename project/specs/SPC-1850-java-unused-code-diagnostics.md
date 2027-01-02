---
id: SPC-1850
artifact: spec
status: live
revised: 2026-12-31
states: [REQ-6594, REQ-6595, REQ-9918]
---

# Java unused code diagnostics (theme 50)

## Status

| Field                         | Value                                                                                                                                                                                                                                                               |
| ----------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Theme metadata                | Theme `50` (`Category::UnusedCode`), slug `unused-code`, directory `50-unused-code`, kind `ThemeKind::Advisory` (`crates/base/vlie-diagnostics/src/diagnostics/category.rs`), languages `[Java, Kotlin]`                                                            |
| Implemented codes (`kind.rs`) | `3` (`J50001 UnusedImport`: `REQ-9918`, `16` gold fixtures; `J50002 UnusedLocalVariable`: `REQ-6594`, `17` gold fixtures; `J50003 DeadStore`: `REQ-6595`, `11` gold fixtures)                                                                                       |
| Emitting crates               | `vlie-analysis-declarations-java` (`unused_imports.rs`) for `J50001`; `vlie-cfg-model` (`liveness.rs`) and `vlie-cfg-queries` (`unused_locals.rs`) for `J50002` and `J50003`; `quickfix` code action and source-action consumers in `vlie-ide-extract` (`fixes.rs`) |

## Scope

Theme `50` (`Category::UnusedCode`, `ThemeKind::Advisory`) holds Java
advisory diagnostics about unused code, implementing
`J50001 UnusedImport` for unused single-type and single-static imports
(`REQ-9918`), `J50002 UnusedLocalVariable` for locals nothing reads
(`REQ-6594`), and `J50003 DeadStore` for writes no read sees
(`REQ-6595`). The theme's Kotlin code, `K50001 KUnusedImport`, is in
`SPC-1950`. Compiler-parity unused and redundant code warnings that
mirror `javac` live in theme `29` (`SPC-1829`). The whole-catalog
contract lives in `SPC-1000`, and configurable lint mechanics live in
`SPC-0250`.

## Boundary

- `Category::UnusedCode` maps to theme number `50`, kebab-case slug
  `unused-code`, directory name `50-unused-code`, and
  `ThemeKind::Advisory` in
  `crates/base/vlie-diagnostics/src/diagnostics/category.rs`.
- A user disables or re-levels the whole theme in `.vlie.toml` under
  `[lint.categories]` using its kebab-case slug `unused-code`
  (`SPC-0770`).
- A user overrides individual diagnostics by code (`J50001`, `J50002`,
  `J50003`) under `[lint.rules]` (`SPC-0770`); naming a default-off code
  there with a level turns it on (`SPC-0250`). A category level turns
  neither `J50002` nor `J50003` on, and a code turned on keeps its own
  level over its category's.
- Setting `[lint].enabled = false` disables all `Counterpart::VlieOnly`
  diagnostics in this theme unless overridden (`SPC-0250`).
- Turning theme `50` off silences no compiler-parity diagnostic because
  advisory themes (`40`–`83`) are disjoint from compiler-rule themes
  (`00`–`33`).
- Individual configurable diagnostics can be suppressed inline with
  `@SuppressWarnings("J50001")` or `// noinspection J50001`
  (`SPC-0240`). Same-line `// vlie:ignore` and foreign markers also
  apply according to the descriptor's declared names. `J50001` declares
  the Checkstyle `UnusedImports` check.

## Behaviour

### Kind and defaults

Every diagnostic in theme `50` is an advisory (`ThemeKind::Advisory`,
`Counterpart::VlieOnly`) with no `javac` counterpart (`SPC-0250`):

- Each diagnostic is configurable in `.vlie.toml`
  (`DiagnosticKind::configurable == true`) and skipped structurally
  before running when disabled (`vlie_salsa::check_enabled`, `REQ-3915`,
  `REQ-7420`).
- Each diagnostic carries `DiagnosticTag::Unnecessary` so editors can
  fade the marked code (`SPC-0230`, `REQ-3421`).

### J50001 UnusedImport

- **Rule**: A Java single-type import (`import a.b.C;`) or single-static
  import (`import static a.B.m;`) that resolves in the file's import map
  (`FileImportMap::resolved_java_singles` contains its own position)
  fires when no identifier or comment spells its simple name
  (`REQ-9918`). Import and module-import identifiers do not count.
  Package declarations contribute only identifiers within annotations.
  Identifier uses and import names share the Java semantic identifier
  key, including Unicode escape translation and removal of identifier-
  ignorable characters (`SPC-0410`). Comments count everywhere,
  including inside declarations, both in written and translated
  spelling. Comment words consist of alphanumeric characters, `_` and
  `$`.
- **Exclusions**: On-demand imports (`import a.b.*;`,
  `import static a.B.*;`) never fire because their brought names cannot
  be checked without full resolution. Module imports
  (`import module M;`) never fire because they are not entries of
  `FileImportMap::explicit`. Unresolved imports never fire because
  `J03001 UnresolvedImport` already reports them and removing them would
  hide the error.
- **Emission**: Semantic analysis check `UnusedImportCheck`
  (`crates/analysis/vlie-analysis-declarations-java/src/unused_imports.rs`),
  registered in `vlie_analysis::semantic_diagnostics`, runs at
  `SOURCE_FILE` when enabled. One token walk removes used names from the
  resolved candidates. Only unused declarations need formatted paths and
  import spans.
- **Level and metadata**: `Information`
  (`LevelRule::Fixed(Severity::Information)`), enabled by default
  because an unused import is a leftover in nearly every case,
  configurable, `Counterpart::VlieOnly`, tagged
  `DiagnosticTag::Unnecessary`.
- **Range**: The `IMPORT_DECL` node's significant token range.
- **Message**: `"Import '{0}' is never used. Remove it."` (for example,
  `"Import 'a.b.C' is never used. Remove it."`), where `{0}` is the
  import's dotted identifier path.
- The preferred Java `quickfix` code action
  `Remove unused import '<path>'` deletes the declaration through
  `ImportBlock`, including the entire line when nothing shares it
  (`SPC-0370`, `REQ-8771`). Organize imports and Fix All also remove
  imports reported by shown J50001 UnusedImport diagnostics. Fix All
  combines these removals with import additions in one block edit before
  merging non-overlapping use-site edits.
- **Recovery**: Report `J50001` and keep the import declaration
  unchanged; analysis of sibling imports, declarations, and bodies
  proceeds normally.

### Liveness candidates

`J50002` and `J50003` read the backward liveness analysis over a body's
CFG (`vlie_cfg_queries::liveness`, `SPC-0620`), run by
`flow_diagnostics` only when at least one of them is enabled for the
file and the body parses cleanly. A local is a candidate when all of
these hold:

- A `Stmt::Let` binding a plain name with no subpattern declares it,
  from a `LOCAL_VAR_DECL` or a `DECLARATOR` in one, in a block reachable
  from the body's entry or the entry of a lambda reachable from it. A
  for-each variable, a catch parameter, a pattern binding, a resource of
  a `try`-with-resources statement and a parameter are never candidates.
- Its name doesn't start with `_`, which marks a local unused on
  purpose.
- No local or anonymous class body inside the function spells its name
  as an identifier (`BodySourceMap::unlowered_capture_names`), because
  such a class's methods may read it.

### J50002 UnusedLocalVariable

- **Rule**: A candidate local that no `CfgOp::Read` of its body, its
  lambdas or its unreachable blocks reads fires on the local's name
  (`REQ-6594`). A compound assignment and an increment read the local. A
  method reference `local::m` reads its receiver where it appears (JLS
  15.13.3), a qualified creation `local.new Inner()` its outer instance
  before its arguments (JLS 15.9.4), and an array assignment `a[i] = e`
  its array and index before `e` (JLS 15.26.1). A for-each loop's
  iterator is a synthetic binding no name resolves to, so a source local
  named `$iter` is a local like any other.
- **Emission**: `unused_locals::collect` in
  `crates/analysis/vlie-cfg-queries/src/unused_locals.rs`, called from
  `flow_diagnostics`, gated on
  `vlie_salsa::check_enabled(DiagnosticKind::UnusedLocalVariable)`.
- **Level and metadata**: `Warning`
  (`LevelRule::Fixed(Severity::Warning)`), off by default
  (`default = off`) because javac reports nothing for an unused local,
  configurable, `Counterpart::VlieOnly`, tagged
  `DiagnosticTag::Unnecessary`.
- **Range**: The local's name.
- **Message**:
  `"Local variable '{0}' is never read. Remove it, or use its value."`,
  where `{0}` is the local's name.

### J50003 DeadStore

- **Rule**: A reachable `CfgOp::Write` to a candidate local that some
  expression reads fires when the local is dead right after the write in
  every reachable copy of the write's block, so every path overwrites
  the value or leaves the local's scope before reading it (`REQ-6595`).
  A local that a read in unreachable code or in a lambda (or a write in
  a lambda) touches is never reported, because such an access may see
  any of its values. A write in a block with an exception handler kills
  only the values that handler doesn't read, so a value a `catch` or
  `finally` may read after a later operation throws stays live, while
  one only the normal path could read is overwritten as anywhere else. A
  `finally` block lowered once per exit reports its write only when
  every copy leaves it unread.
- **Emission**: `unused_locals::collect` in
  `crates/analysis/vlie-cfg-queries/src/unused_locals.rs`, called from
  `flow_diagnostics`, gated on
  `vlie_salsa::check_enabled(DiagnosticKind::DeadStore)`.
- **Level and metadata**: `Warning`, off by default, configurable,
  `Counterpart::VlieOnly`, tagged `DiagnosticTag::Unnecessary`.
- **Range**: The assigned local of an assignment, compound assignment or
  increment, or the initializer expression of a declaration. In
  `int y = x = 1`, a dead store to `x` marks `x`, and a redundant
  initializer of `y` marks `x = 1`.
- **Message**:
  `"The value assigned to '{0}' here is never read: every path overwrites it or leaves its scope first. Remove the assignment."`,
  where `{0}` is the local's name.

### Conditions

Each condition the code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the rule accepts, tested by a
fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                     | What the fixture shows                                                                                                                                                                                                                                                                   |
| -------- | ----------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J50001` | `single-type-import-unused`   | `import java.util.List;` in a file that names no `List`                                                                                                                                                                                                                                  |
| `J50001` | `static-import-unused`        | `import static java.lang.Math.max;` in a file that names no `max`                                                                                                                                                                                                                        |
| `J50001` | `import-used`                 | near miss: each import's name in a type, a call and a qualifier                                                                                                                                                                                                                          |
| `J50001` | `import-used-in-comment`      | near miss: an import whose name only a Javadoc `{@link List}` spells                                                                                                                                                                                                                     |
| `J50001` | `on-demand-import`            | near miss: `import java.util.*;` in a file that names nothing it brings                                                                                                                                                                                                                  |
| `J50001` | `unresolved-import`           | near miss: `import java.util.Nope;`, which reports J03001 alone                                                                                                                                                                                                                          |
| `J50001` | `off-in-generated-source`     | near miss: an unused import in a generated file, whose hard error is still reported                                                                                                                                                                                                      |
| `J50001` | `off-in-excluded-file`        | near miss: an unused import in a file `[lint].exclude` selects, whose hard error is still reported                                                                                                                                                                                       |
| `J50001` | `off-by-path-override`        | near miss: an unused import in a file where a `[[lint.overrides]]` entry sets `java/unused` to `"off"`                                                                                                                                                                                   |
| `J50002` | `on-by-path-override`         | the rule setting of the same entry turns the code on, over its group setting                                                                                                                                                                                                             |
| `J50001` | `configured-nested-source`    | An unused import in a nested source directory alongside a local whose check the project configuration enables.                                                                                                                                                                           |
| `J50002` | `local-never-read`            | a local with an initializer, one only assigned, and a lambda's own local, none of them read                                                                                                                                                                                              |
| `J50002` | `local-read`                  | near miss: locals read by an expression, a lambda, an anonymous class, a method reference's receiver, a qualified creation's outer instance and a `try`-with-resources close, a `_`-prefixed local, a for-each variable, a catch parameter and a local named `$iter`                     |
| `J50002` | `local-read-by-statement`     | near miss: locals read by a `switch` selector, guard and `yield`, an `assert`, a `synchronized` lock, loop headers, a labeled jump's target, a `throw`, a `catch` and a `finally`, a local record and an inner class creation                                                            |
| `J50002` | `case-constant-read`          | Locals used only as case constants in stacked colon labels and single or grouped arrow labels stay live.                                                                                                                                                                                 |
| `J50002` | `off-by-default`              | near miss: an unread local and a dead store with neither code enabled                                                                                                                                                                                                                    |
| `J50002` | `clean-sibling-body`          | A body with a parse error reports nothing, while a clean sibling body in the same class reports its unread local.                                                                                                                                                                        |
| `J50002` | `unicode-name-range`          | The name of a local after a supplementary character, and one spelled with a Unicode escape, each mark their name's range.                                                                                                                                                                |
| `J50003` | `overwritten-before-read`     | an initializer both branches of an `if` overwrite, assignments the next assignment overwrites, and an initializer overwritten in a `try` whose `finally` reads nothing                                                                                                                   |
| `J50003` | `never-read-after`            | an increment whose value nothing reads before the body returns                                                                                                                                                                                                                           |
| `J50003` | `value-read`                  | near miss: values read after a branch, in the next loop iteration, by a `catch` after a call in the `try`, after a `finally`, and by an array index evaluated before the right-hand side writes it                                                                                       |
| `J50002` | `suppressed-by-foreign-names` | `@SuppressWarnings` with `unused`, `UnusedVariable`, `PMD.UnusedLocalVariable`, `PMD`, `java:S1481`, `squid:S1481`, `@SuppressLint`, and `// noinspection unused` silence `J50002` while leaving unrelated enabled diagnostics, wrong-case near misses, and outside-scope locals visible |
| `J50002` | `suppressed-by-all`           | `@SuppressWarnings("all")` silences `J50002` in scope while leaving javac warnings (`J32002`) and hard errors (`J08001`, also under declared foreign names) visible                                                                                                                      |
| `J50003` | `suppressed-by-foreign-names` | `@SuppressWarnings` with `UnusedVariable`, `DLS_DEAD_LOCAL_STORE`, `DLS`, `PMD.UnusedAssignment`, `java:S1854`, and `squid:S1854` silences `J50003` while leaving unrelated enabled diagnostics (`J50002`, `J32002`) and wrong-case near misses (`dls`) visible                          |
| `J50001` | `line-markers`                | Same-line and Checkstyle range markers silence eligible unused imports while adjacent and unrelated findings remain visible                                                                                                                                                              |
| `J50002` | `line-markers`                | Named PMD, SonarQube, and Vlie markers silence only the selected lines                                                                                                                                                                                                                   |

## Failure paths

- **Parse errors**: A Java file whose parse fails and whose availability
  remains full semantic (`SPC-0240`) still reports `J50001` on any
  resolved single import whose simple name appears nowhere else, because
  `UnusedImportCheck` reads tokens from the recovered CST and
  `vlie_analysis::all_diagnostics` retains `J50001` on Java syntax
  errors.
- **Unresolved or malformed imports**: An import declaration whose own
  position has no resolved binding, or that yields no identifier token
  after parse recovery, emits no `J50001` so it never masks
  `J03001 UnresolvedImport` or a syntax error.
- **Parse errors in a body**: A body holding an `Expr::Missing` reports
  neither `J50002` nor `J50003`, because recovery can drop the read that
  keeps a value live (`REQ-2723`). For uncapped files, both findings
  stay in other bodies because the diagnostic stages report
  independently (`SPC-0200`).
- **Conservative name matching**: `remove_used` removes a candidate when
  an identifier or comment word spells the imported simple name. A local
  variable, parameter, member or comment word can therefore keep an
  import even when the name denotes another symbol (`REQ-9207`).
