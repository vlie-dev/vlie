# Diagnostics gold suite

Each fixture here tests the diagnostics Vlie reports on one source, and
its gold records only that source and those diagnostics, so a reviewer
reads a diagnostics change without a token or tree diff around it (#82).
The discovery runner in
[`crates/vlie-testsuite/tests/diagnostics.rs`](../../crates/vlie-testsuite/tests/diagnostics.rs)
runs every fixture as its own test.

## Layout

```text
tests/diagnostics/<lang>/<MM-slug>/<Name>.<lang>[.gold]
```

- `<lang>` is `java` or `kotlin`, the two separate diagnostic sets.
- `<MM-slug>` is the theme directory, such as `00-lexical` or
  `14-class-kind-semantics`. The theme is the semantic area a fixture
  exercises, not the stage that detects it, so a valid enum and an enum
  error both live under `14-class-kind-semantics`.
- `<Name>.<lang>` is the fixture and `<Name>.<lang>.gold` its sidecar.

Layer dumps such as tokens, the CST, HIR, scopes, inferred types and the
import map live in the layer trees under `tests/layers/<layer>/<lang>/`,
each run by the crate that owns the layer, so a change to one layer
rewrites only that layer's golds.

## What a fixture expects

State each diagnostic you expect in a comment beside the line it marks.
Regeneration never writes these, so a regression can't bless itself in
one command, and an edit elsewhere in the file never moves them (#83):

```java
//! release: 17
class T {
    void f() {
        final int x = 1;
        x = 2;
//      ^ J21006 assign-to-final-local
    }
}
```

- A caret line, `// ^^^ CODE [condition]`, marks the column of its first
  caret on the nearest line above it that isn't an annotation. The
  condition names the rule condition the fixture targets, as a lowercase
  hyphenated word.
- `//~^ CODE` marks the line above (`//~^^` two above), `//~v CODE` the
  line below, and a trailing `//~ CODE` after code its own line; these
  match any column.
- `//! at: CODE@line:column` states a diagnostic no line can carry a
  marker for, such as one at the end of the file.
- `//! expect: none` states that the fixture expects no diagnostic, as a
  near miss does.

The harness fails the fixture when Vlie reports a diagnostic the fixture
doesn't state or misses one it does, whatever the gold says. It also
fails a fixture that states nothing, because a fixture with no
expectation would accept any diagnostic a regeneration wrote into its
gold.

A multi-file fixture splits at `// ===== file: <name> =====` markers,
and the harness analyzes only its last file, so put the file that
carries the expectations last; a caret in an earlier file fails the
fixture with a message saying so. A file's extension gives its language,
and a `.kts` file is analyzed as a Kotlin script.

Every fixture is also an edit test, `edit::<path>`: the harness edits it
in the database it analyzed and requires the result to equal a fresh
analysis of the edited text. To test one invalidation path, state the
edit after the fixture's text:

```java
// ===== file: A.java =====
class A { void m() {} }
// ===== file: B.java =====
class B { void f() { new A().m(); } }
// ===== after edit: A.java =====
class A { void n() {} }
```

The gold then shows the diagnostics before and after the edit.

The fixture can also open with `//!` header lines:

- `//! release:` sets the Java release, `//! language-version:` the
  Kotlin language version, and `//! api-version:` the Kotlin API version
  the fixture is analyzed at.
- `//! kotlin-compiler:` names the kotlinc release that builds the
  fixture, such as `2.4.20`, and that release judges it. Without it the
  Kotlin compiler is unknown.
- `//! verdict:` holds javac's verdict on the fixture, which
  `cargo xtask verdict` records with the JDK
  `tests/oracle/reference.toml` pins: accept or reject, a hash of the
  source and each key javac reports at its line and column. Every Java
  fixture carries one, and the harness fails a Java fixture whose
  verdict is missing, was captured on other source text or with another
  javac, so editing a Java fixture means recording its verdict again. A
  Kotlin fixture's recorded verdict is kotlinc's, of the version that
  file pins for its language version; the harness fails a stale one too.
- `//! kotlin-module-name: core-lib` specifies a Kotlin JVM module name
  for the fixture's Kotlin compilation. A mixed fixture ending in Java
  records javac's verdict against classes compiled by kotlinc with that
  module name.
- `//! from:` names the upstream test a reduced fixture came from.
- `//! varies:` states what a second fixture for one condition varies
  when its other `//!` headers, file layout or name suffix do not
  already show it. Leaves the verdict hash unchanged.
- `//! enable:` turns on configurable codes that are off by default,
  such as `J50002`. Separate codes with commas or spaces. For a code
  with a javac lint category, use `//! xlint:` instead; for the Kotlin
  warnings kotlinc reports only under `-Wextra` (`K29001` to `K29006`),
  use `//! options: -Wextra`, and
  `//! options: -Xuse-fir-experimental-checkers` for `K32002`.
- `//! disable:` turns off configurable codes by their diagnostic code,
  as a per-rule configuration entry does. A code cannot appear in both
  `enable:` and `disable:`.
- `//! lint-exclude:` lists the globs of `[lint].exclude`, separated by
  spaces, matched against the paths of the fixture's file markers.
- `//! lint-override:` is one `[[lint.overrides]]` entry: a glob, then
  what it sets as `<name>=<level>` words, such as
  `src/test/** unused=off J50002=warning`. A name is a code, a theme
  slug or a diagnostic group, and a level is `off`, `hint`,
  `information`, `warning` or `error`. Repeat the line for more entries,
  which apply in order.
- In Kotlin fixtures, place `// MODULE: app -> lib` after the file
  marker for an ordinary dependency. Use `friend:lib` for direct friend
  access or `refines:lib` for source-set refinement in the dependency
  list.
- `//! class-output: none` omits the automatic `-d` for the recorded
  compiler verdict and default output location for `-m` in the harness.
  An explicit `-d` still sets the location.
- `//! module-options: :app <options>` gives the build module a
  `// MODULE: :app -> …` line names javac options of its own, after the
  fixture's `options:`, so a fixture whose files each name their build
  module and its dependencies holds one compilation per module; the
  verdict compiles each module apart with its options. Its
  `-sourcepath sourcepath/app` gives the module that directory as its
  source path in place of `sourcepath/`.
- `//! test-modules: :a-test` names the build modules, as `// MODULE:`
  lines name them and separated by commas or spaces, whose compilation
  compiles tests, as a project model marks a `test` source set. The
  harness gives each build module of the fixture a compilation of its
  own; the verdict compiles them as it does any other build module. The
  analysis classifies a source in one of these compilations through
  `is_test_source`, using the same membership predicate as the project
  model.
- `//! no-stdlib-modules: commonMain` names the build modules, as
  `// MODULE:` lines name them and separated by commas or spaces, whose
  compilation gets an empty archive list (`archives: Some([])`), so a
  common source set can be tested without `kotlin-stdlib` beside a
  refining platform compilation that sees the full classpath. Every file
  needs a `// MODULE: :id -> :dep` line, and the harness rejects the key
  beside `//! module-source-path: none`, a `patcharchive/` file, an
  unknown build module or a dependency cycle.

- `//! processors: lombok` names the bundled processor plugins whose
  processor the fixture's compilation runs: the harness enables each
  one, and `cargo xtask verdict` compiles the fixture with `-proc:full`
  and the processor's archive on the processor path, the version
  `tests/oracle/reference.toml` pins under `[processors]`, or under
  `[processors.releases.<release>]` for the fixture's release. A fixture
  declares the processor's annotation types it uses as source files of
  its own, such as `lombok/Getter.java`, because the harness's class
  path holds only the JDK and the Kotlin standard library; Lombok also
  needs `lombok/Generated.java`, which it puts on every member it
  generates. A file whose name doesn't end in `.java`, `.kt` or `.kts`,
  such as `// ===== file: p/lombok.config =====`, is a project file: the
  harness gives it to the enabled extensions as a configuration file of
  its directory, and `cargo xtask verdict` writes it beside the sources,
  where the processor reads it, without compiling it.

The header is the run of `//!` lines at the very top, before any source
or file marker. An unknown key or a malformed entry fails the fixture,
because a header that drops a line states less than its author meant.

## Gold format

A gold holds two sections, shown here with the message and the related
text shortened:

```text
## Source
class A {}
class A {}
//    ^ J05002 duplicate-top-level-type

## Diagnostics
  (count: 1)
J05002    TypeAlreadyDefinedInUnit  Type 'A' is ...  3:7..3:8  "A"
          related  2:7..2:8  "..."
```

- `## Source` is the fixture verbatim, header and annotations included.
- `## Diagnostics` comes from `vlie_analysis::all_diagnostics`, sorted
  by start position. Each row shows the code, the name, the message, the
  range as `line:column..line:column` and the text it covers. Lines and
  columns are one-based and count from the top of the whole fixture, so
  they match what you see in the editor; the end is exclusive, and a
  column counts characters.
- A `related` line follows its diagnostic for each related location,
  with that location's range and message.

The harness also fails a fixture with a diagnostic whose range starts on
whitespace or a comment, because a marker that starts on a blank
misplaces the error for every reader.

## Running and updating

```bash
cargo test --workspace --test diagnostics                 # check
UPDATE_EXPECT=1 cargo test --workspace --test diagnostics # regenerate every .gold
cargo test --workspace --test diagnostics -- 01-syntax    # one theme
cargo xtask verdict --java "$JAVA27/bin/java" tests/diagnostics/java/01-syntax  # record javac's verdicts
```

Spell the commands with `--workspace`, because `-p vlie-testsuite`
resolves other dependency features than the workspace build and compiles
a second dependency tree. Only `vlie-testsuite` has a `diagnostics`
target, so the filter still selects its fixtures.

To add a test, drop a `<Name>.<lang>` file with its annotations in the
right theme folder, record its verdict, and regenerate. The verdict
command needs the JDK version `tests/oracle/reference.toml` pins for the
fixture’s target and refuses another. A fixture at `//! release: 25` or
`//! release: 26` needs javac 25 or 26, so pass `--java` with that JDK's
launcher. Pin a fixture to 25 when javac 27 reports something Vlie
doesn't follow yet, with an issue for the difference, and to 26 for its
preview features. Every other fixture uses the default reference
compiler, javac 27. The runner is a custom `libtest_mimic` harness that
names each test by the fixture's path, so one broken fixture never hides
another, and a substring filter scopes a run to one theme.

## Coverage

No test counts a code's fixtures, because a fixed count measures files,
not what they prove. A theme specification lists each condition of each
code's rule in a `### Conditions` table, and the coverage test
(`crates/vlie-testsuite/tests/it/coverage.rs`) fails on a listed
condition no fixture targets and on a fixture naming a condition its
code's list lacks. Tables with a `Kind` column also require every kind
owed by the diagnostic under `TESTING_GUIDELINES.md`. A dash in the
`Condition` column needs a reason why the kind cannot apply. A
`near-miss`, `unknown`, or `configured` condition must be named by a
`//! tests: CODE condition` header. The counterpart test
(`crates/vlie-testsuite/tests/it/counterparts.rs`) fails when a Java
code's descriptor or theme specification names a javac key other than
the one the fixtures' verdicts show javac reporting for it.

## Adding a diagnostic

When a diagnostic is implemented and final:

1. Implement detection and recovery in the stage that emits it.
2. Assign the final theme code (`J<MM><NNN>` or `K<MM><NNN>`).
3. Add a fixture for each condition the theme specification lists for
   the code's rule, each annotating the code with the condition it
   targets, and a near miss that states `//! expect: none`; record each
   Java fixture's verdict, and list a condition only where javac's
   verdict agrees.
4. Give the descriptor its javac key beside the code, `=> javac["key"]`.
5. Replace the pending marker with the full code in the code's entry in
   its theme specification.

Use `//! workspace-classpath: incomplete`, `no-jdk`, or `no-stdlib` to
simulate a workspace configuration fault in a diagnostic fixture.
Declare the expected positionless advisory in `//! compilation:`.
