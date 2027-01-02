---
id: SPC-1833
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-1448,
    REQ-1487,
    REQ-1488,
    REQ-5710,
    REQ-6901,
    REQ-6902,
    REQ-6903,
    REQ-6904,
    REQ-6906,
    REQ-6907,
    REQ-6908,
    REQ-6909,
    REQ-6911,
    REQ-6913,
    REQ-6914,
    REQ-6915,
    REQ-6916,
    REQ-6917,
    REQ-6918,
    REQ-6919,
    REQ-6920,
    REQ-6921,
    REQ-6922,
    REQ-6923,
    REQ-6924,
    REQ-6925,
    REQ-6926,
    REQ-6927,
    REQ-6954,
    REQ-6930,
    REQ-6931,
    REQ-6932,
    REQ-6933,
    REQ-6934,
    REQ-6935,
    REQ-6936,
    REQ-6952,
    REQ-6956,
    REQ-6958,
    REQ-6937,
    REQ-6938,
    REQ-9473,
    REQ-5682,
    REQ-6968,
    REQ-6970,
    REQ-6940,
    REQ-6941,
    REQ-6942,
    REQ-6943,
    REQ-6944,
    REQ-6945,
    REQ-6946,
    REQ-6947,
    REQ-6948,
    REQ-6949,
    REQ-6950,
    REQ-6951,
    REQ-6962,
    REQ-7514,
  ]
---

# Java compilation diagnostics (theme 33)

## Status

- **Implemented codes:** 64 (`J33001`–`J33064`) — 27 `Error` codes, 36
  `Warning` codes (7 `options`, 12 `always`, 9 `processing`, 3
  `classfile`, 1 `preview`, 1 `path`, and 3 `vlie_only` warnings
  `J33058`, `J33061`, and `J33062`), and 1 `vlie_only` `Information`
  notice `J33063`.
- **Reserved codes:** 0.
- **Emitting crate (`vlie-analysis-compilation`):**
- `crates/analysis/vlie-analysis-compilation/src/configuration.rs`
  (`J33061`–`J33062`).
- `crates/analysis/vlie-analysis-compilation/src/compilation.rs`
  (`J33002`), which runs the checks of the files under `compilation/`
  once for each group of compilations that `compilation/groups.rs`
  gives, and merges their findings by `compilation/findings.rs`.
- `crates/analysis/vlie-analysis-compilation/src/compilation/levels.rs`
  (`J33005`–`J33009`).
- `crates/analysis/vlie-analysis-compilation/src/compilation/options.rs`
  (`J33001`, `J33003`–`J33004`, `J33010`–`J33018`, `J33022`, `J33024`,
  `J33047`, `J33054`–`J33055`, `J33064`).
- `crates/analysis/vlie-analysis-compilation/src/compilation/module_options.rs`
  (`J33019`–`J33021`, `J33023`).
- `crates/analysis/vlie-analysis-compilation/src/external.rs`
  (`J33025`–`J33035`, `J33039`–`J33043`).
- `crates/analysis/vlie-analysis-compilation/src/processing.rs`
  (`J33036`–`J33042`, `J33044`–`J33046`, `J33053`).
- `crates/analysis/vlie-analysis-compilation/src/class_files.rs`, which
  gives the class files a file completes, with
  `class_files/source_notes.rs` for the class files of source classes.
- `crates/analysis/vlie-analysis-compilation/src/class_files/findings.rs`
  (`J33048`–`J33052`, `J33056`–`J33057`), over the class files that
  `class_files/accumulator.rs` records for each compilation.
- `crates/analysis/vlie-analysis-compilation/src/extensions.rs`
  (`J33058`–`J33060`).

## Scope

Theme `33` holds the Java diagnostics (`J33001`–`J33060`, `J33064`) that
javac reports about a compilation as a whole — options, platform
classes, `-Werror`, patched modules, obsolete language levels, option
validation, annotation processor discovery and captured processor
messages, completed class files, and bundled processor plugins.
`J33025`–`J33035` and `J33043` come from the build's javac capture
during `vlie sync`; `J33039`–`J33042` are computed live from processor
class files where possible and fall back to the capture otherwise;
`J33048`–`J33052`, `J33056`, and `J33057` come from completed class
files; and `J33058`–`J33060` come from bundled processor plugins. The
Vlie configuration advisories `J33061` and `J33062` also cover Kotlin
sources, and so does the stale project-model notice `J33063`; javac has
no counterpart for these three. The whole-catalog contract is defined in
`SPC-1000`.

## Boundary

- **Ownership and reporting surface:** Positionless compiler diagnostics
  (`J33001`–`J33024`, `J33036`–`J33057`, `J33064`, and positionless
  captured diagnostics) belong to the build module whose compilation
  javac runs (and its build descriptor) rather than being duplicated
  onto every source file or attached to an arbitrary first file, because
  the build descriptor is where options such as `-encoding` and
  `-Werror` are fixed. `vlie check` prints them against the module's
  build descriptor with no line (`SPC-0760`), the language server
  publishes them on that descriptor (`SPC-0262`), and the oracle pairs
  them with javac's positionless diagnostics (`SPC-0815`). Configuration
  diagnostics `J33061` and `J33062` are positionless and belong to the
  workspace root and workspace respectively. A positionless javac
  diagnostic scoped finer than a compilation (such as a single source
  root) would require finer ownership than the build module. A
  convention-detected module without synced options produces no
  option-based compilation diagnostics. Captured processor diagnostics
  with a source position (`vlie_analysis::external::file_diagnostics`)
  and processor-plugin diagnostics (`J33058`–`J33060` in
  `vlie-analysis`) attach to their source positions.
- **Entry points:**
- `vlie_analysis::compilation_diagnostics` reports configuration,
  option, level, discovery, and generated-class-file diagnostics from
  Salsa inputs (`CompilerOptions`, `ModuleAssignments`, and related
  inputs) without reading source file text, other than the structural
  descriptor catalog from `module_graph/build.rs` and whether each
  descriptor has a syntax error, so ordinary source text edits,
  including package changes, never invalidate it. Descriptor trivia
  backdates both. Configuration checks also read workspace membership
  and installed classpath archives.
- `vlie_analysis::werror_diagnostic` stays a plain function over
  caller-collected findings and reports `J33002` from the diagnostics
  collected across a compilation's files, so the language server (which
  analyzes open files only) is never forced to analyze unopened files in
  `-Werror` modules. In single-file `vlie check --file`,
  `werror_diagnostic` runs over that file's findings alone.
- `vlie_analysis::class_file_diagnostics` reports `J33048`–`J33052`,
  `J33056`, and `J33057` over the union of `class_files_completed`
  across semantically available files of a compilation (`SPC-0240`), so
  only `vlie check` and the gold suite run it.
- **Gold fixtures:** A gold fixture declares compilation-level codes in
  its `//! compilation:` header, passes triggering javac arguments in
  `//! options:`, and records results under
  `## Compilation diagnostics`.

## Behaviour

### Kind

Compiler rule (`SPC-1000`). Across the 64 descriptors:

- **Errors (27):** `J33001`–`J33004`, `J33010`–`J33015`, `J33017`,
  `J33019`, `J33020`, `J33022`–`J33025`, `J33036`, `J33037`, `J33044`,
  `J33045`, `J33047`, `J33051`, `J33053`, `J33054`, `J33059`, and
  `J33064`.
- **Warnings in `options` (7, on by default, off under `-Xlint:-options`
  or `-Xlint:none`):** `J33005`–`J33009`, `J33016`, and `J33021`.
- **Warnings in `always` (12, on by default):** `J33018`, `J33026`,
  `J33027`, `J33032`, `J33035`, `J33038`, `J33039`, `J33042`, `J33046`,
  `J33048`, `J33050`, and `J33060`.
- **Warnings in `processing` (9, off by default):** `J33028`–`J33031`,
  `J33033`, `J33034`, `J33040`, `J33041`, and `J33043`.
- **Warnings in `classfile` (3, off by default):** `J33049`, `J33056`,
  and `J33057`. A javac before 27 reports the last two with no option,
  so they are in `always`, and on by default, in its compilations.
- **Warnings in `preview` (1, `default = off`, mandatory):** `J33052`.
- **Warnings in `path` (1, off by default):** `J33055`.
- **Vlie advisories (3, on by default, `Counterpart::VlieOnly`):**
  `J33058`, `J33061`, and `J33062`.
- **Project model notice (1, `Information`, not configurable,
  `Counterpart::VlieOnly`):** `J33063`.

In the condition tables below, the verdict column is the recorded
verdict of the javac each fixture's release pins: javac 27.0.1.1, or
javac 25.0.5 for a fixture at `//! release: 25`.

### J33001 UnsupportedEncoding

A build module whose javac arguments pass `-encoding` with a name that
matches neither a canonical name nor an alias of a character set in the
reference JDK (case-insensitively, matching `Charset.forName`) reports
`J33001` with that name (REQ-6901). The charset table is generated from
`Charset.availableCharsets` of JDK 25.0.5 into
`crates/base/vlie-core/src/java_charsets_table.rs`. Level: Error. javac
ref: `compiler.err.unsupported.encoding`. Message:
`"The compiler option '-encoding {0}' names a character set the Java platform doesn't support, so javac reads no source file of this module. Name a supported encoding, such as UTF-8."`

| Condition                       | Fixture                                   | verdict         |
| ------------------------------- | ----------------------------------------- | --------------- |
| unknown-encoding-name           | `UnsupportedEncoding.java`                | reports the key |
| an-alias-of-a-supported-charset | `UnsupportedEncoding_alias_negative.java` | accepts         |

javac reads every source file of such a compilation as empty and reports
nothing else; Vlie still analyzes the source text as UTF-8 so editors
remain responsive while fixing the option.

### J33002 WarningsWithWerror

A compilation whose javac arguments pass `-Werror`, whose files report
at least one warning whose descriptor names a javac key, and whose files
report no error reports `J33002` for its build module — with each
compilation of a module (`main`, `test`, and so on) judged on its own
files and options (REQ-6902). An off-by-default warning counts only when
its lint is enabled, and warnings suppressed by `-nowarn` do not count.
Only reported warnings count: a configurable warning in a generated file
does not run or report unless `[lint].generated` is on, so by default it
raises no `J33002` (`SPC-0250`), and neither does a warning that
`[lint].exclude` or `[[lint.overrides]]` turns off in its file. Level:
Error. javac ref: `compiler.err.warnings.and.werror`. Message:
`"This module's compilation reports warnings, and '-Werror' makes javac fail on them. Fix the warnings, or drop '-Werror'."`

| Condition                                 | Fixture                                                  | verdict         |
| ----------------------------------------- | -------------------------------------------------------- | --------------- |
| a-lint-warning-and-no-error               | `WarningsWithWerror.java`                                | reports the key |
| a-warning-on-by-default                   | `WarningsWithWerror_default_warning.java`                | reports the key |
| no-warning                                | `WarningsWithWerror_no_warning_negative.java`            | accepts         |
| a-warning-beside-an-error                 | `WarningsWithWerror_with_error_negative.java`            | no `J33002`     |
| a-warning-beside-an-error-in-another-file | `WarningsWithWerror_error_in_another_file_negative.java` | no `J33002`     |
| a-warning-without-werror                  | `WarningsWithWerror_without_werror_negative.java`        | accepts         |
| a-lint-warning-and-no-error               | `WarningsWithWerror_nowarn_negative.java`                | accepts         |
| a-mandatory-warning-under-nowarn          | `WarningsWithWerror_nowarn_mandatory_warning.java`       | reports the key |

### J33003 NoJavaLang

A build module whose javac arguments set the boot class path
(`-Xbootclasspath:`, `-bootclasspath`, or `--boot-class-path`) to an
empty list reports `J33003` (REQ-6903). javac accepts these options only
at source levels up to 8. Level: Error. javac ref:
`compiler.err.no.java.lang`. Message:
`"The boot class path of this module names no entry, so javac finds no package 'java.lang'. Give it the platform's classes, or drop the boot class path option."`

| Condition                          | Fixture                             | verdict         |
| ---------------------------------- | ----------------------------------- | --------------- |
| empty-boot-class-path              | `NoJavaLang.java`                   | reports the key |
| source-8-without-a-boot-class-path | `NoJavaLang_source_8_negative.java` | accepts         |

### J33004 TooManyPatchedModules

A build module whose javac arguments name no `--module-source-path` and
whose files are patched into more than one module (via `--patch-module`
or project-model placement, read from `ModulePlacements`) reports
`J33004` with the module names (REQ-6904). Level: Error. javac ref:
`compiler.err.too.many.patched.modules`. Message:
`"This module's compilation holds files patched into several modules, {0}, and without a module source path javac compiles one module. Compile each patched module apart, or use a module source path."`

| Condition                    | Fixture                                          | verdict         |
| ---------------------------- | ------------------------------------------------ | --------------- |
| files-of-two-patched-modules | `TooManyPatchedModules.java`                     | reports the key |
| files-of-one-patched-module  | `TooManyPatchedModules_one_module_negative.java` | accepts         |

The oracle compiles an example's `patchmodule/` directories as source
roots of the example's own build module, matching javac's single
compilation.

### J33005 to J33009 — language level warnings

`vlie_analysis::compilation_diagnostics` reads each compilation's Java
level from `LanguageVersions` (using the first file of the compilation,
or the workspace level when `CompilerOptions` is absent). When no
`-target` overrides it, the target level equals the source level. All
five codes are `Warning` diagnostics in javac's `options` lint category
(on by default). The stage applies `compilation_level` to the files of
the compilations it checks (`SPC-0250`).

- **Level 8 (`Source.MIN` / `Target.MIN` in javac 27):** Reports
  `J33005 ObsoleteSourceLevel` for source 8 and
  `J33006 ObsoleteTargetLevel` for effective target 8. Reports
  `J33007 ObsoleteLevelSuppression` when either level is obsolete
  (REQ-6906, REQ-6907, REQ-6908). javac refs:
  `compiler.warn.option.obsolete.source`,
  `compiler.warn.option.obsolete.target`,
  `compiler.warn.option.obsolete.suppression`. Messages:
  `"Source level {0} is obsolete, and a future javac will refuse it. Compile at a newer level."`,
  `"Target level {0} is obsolete, and a future javac will refuse it. Compile for a newer release."`,
  `"This module compiles at an obsolete level. Turn off the 'options' lint to silence the warnings about it."`
- **Source 8 without `--release` or boot class path:** Reports
  `J33008 SourceLevelWithoutBootClassPath` with the level (REQ-6909).
  javac ref: `compiler.warn.source.no.bootclasspath`. Message:
  `"Source level {0} without '--release' compiles against this JDK's classes, not those of Java {0}, so the code may call an API the older release lacks. Use '--release {0}'."`
- **Source 9 or later, below the compiling JDK’s release, without
  `--release` or `--system`:** Reports
  `J33009 SourceLevelWithoutSystemModules` with the level (REQ-6911).
  The project model records `--release` (`java_release` from Maven
  `maven.compiler.release` / `<release>` or Gradle `options.release`)
  separately from source level; a module with `--release` never fires
  `J33009`. A module whose compilations all target Java 9 or newer
  against a build toolchain JDK other than the workspace JDK
  (`REQ-9985`) uses that JDK as `--system` (matching how the conformance
  oracle runs javac 27 for such builds, `REQ-7063`) and also never fires
  `J33009` (REQ-5710; covered by bootstrap test
  `a_toolchain_platform_is_the_modules_system`). javac ref:
  `compiler.warn.source.no.system.modules.path`. Message:
  `"Source level {0} without '--release' compiles against this JDK's modules, not those of Java {0}, so the code may call an API the older release lacks. Use '--release {0}'."`

| Code     | Condition                 | Fixture                                                    | verdict          |
| -------- | ------------------------- | ---------------------------------------------------------- | ---------------- |
| `J33005` | source-8-without-release  | `ObsoleteSourceLevel.java`                                 | reports the key  |
| `J33006` | source-8-without-release  | `ObsoleteSourceLevel.java`                                 | reports the key  |
| `J33007` | source-8-without-release  | `ObsoleteSourceLevel.java`                                 | reports the key  |
| `J33008` | source-8-without-release  | `ObsoleteSourceLevel.java`                                 | reports the key  |
| `J33005` | release-8                 | `ObsoleteSourceLevel_release_8.java`                       | reports the key  |
| `J33006` | release-8                 | `ObsoleteSourceLevel_release_8.java`                       | reports the key  |
| `J33007` | release-8                 | `ObsoleteSourceLevel_release_8.java`                       | reports the key  |
| `J33006` | newer-explicit-target     | `ObsoleteTargetLevel_newer_explicit_target_negative.java`  | accepts silently |
| `J33005` | release-9                 | `ObsoleteSourceLevel_release_9_negative.java`              | accepts silently |
| `J33005` | options-lint-turned-off   | `ObsoleteSourceLevel_options_lint_off_negative.java`       | accepts silently |
| `J33006` | options-lint-turned-off   | `ObsoleteSourceLevel_options_lint_off_negative.java`       | accepts silently |
| `J33007` | options-lint-turned-off   | `ObsoleteSourceLevel_options_lint_off_negative.java`       | accepts silently |
| `J33009` | source-17-without-release | `SourceLevelWithoutSystemModules.java`                     | reports the key  |
| `J33009` | release-17                | `SourceLevelWithoutSystemModules_release_17_negative.java` | accepts silently |
| `J33009` | source-27-without-release | `SourceLevelWithoutSystemModules_source_27_negative.java`  | accepts silently |

Every other fixture compiled with both source and target at level 8
lists these three or four codes in its `//! compilation:` header to
match javac's recorded verdict.

### J33010 to J33024, J33054, J33055, and J33064 — javac option checks

javac validates options before parsing files (`Arguments.validate`, file
manager `handleOptions`, and `Modules`), terminating compilation on
error. Unlike javac, Vlie still analyzes the compilation's source files
when an option error fires so editors remain responsive while the build
is misconfigured. The descriptors of the codes javac reports there
(`J33005`–`J33018`, `J33054`, and `J33064`) name `JavacStage::Options`,
so the comparison with a recorded verdict reads no answer about the
files from an Error of theirs. `vlie_salsa::JavacOptions` parses every
option checked here, and all option checks stay inside the single
`compilation_diagnostics` query (reading `CompilerOptions`,
`module_graph`, module-path descriptors, and `vlie_stubs::jar_services`
without reading non-`module-info.java` source texts) rather than
splitting module-reading checks into a second query. Rejected option
values take no effect (for example, a rejected `--module-source-path`
places no files and emits no `J25046`).

- **Class output:** `Arguments.validate` checks the class output
  location before the module source path and module lookup for `-m`.
  Class output locations distinguish a present directory, a confirmed
  absence, and unknown model data. An explicit `-d` with an empty
  operand names the working directory. Compilation option groups read
  the output presence from the compilation and group by that fact, not
  the path. Unknown locations leave these checks silent. Rejected option
  values do not suppress the output or module source path checks.
  `J33064` has no evident source edit.

- **Module visibility:** Module option checks query
  `module_graph::option_modules` for system modules, module-path
  modules, and named modules compiled by the compilation. A Gradle
  compilation with a `module-info.java` and no explicit `--module-path`
  receives the module path Gradle infers from class-path entries
  carrying a module descriptor (`module-info.class`, including
  multi-release `META-INF/versions/N/`) or manifest
  `Automatic-Module-Name` (`REQ-6962`); filename-only automatic modules
  remain on the class path, and inference does not detect
  `modularity.inferModulePath = false` or an ungenerated
  `module-info.java`. J33023 uses the same visible-package exports as
  J25007 and J25016 (SPC-0630), including automatic modules and valid
  additional exports to the unnamed compilation. Each resolved automatic
  module of the unnamed compilation has its own visible package map and
  receives a J25007 compilation finding for each clash, including its
  reading-module name. A known module-path conflict remains provable
  when JDK descriptors are unavailable.
- **Modules an option names:** `module_graph::option_modules` tells the
  modules a compilation finds from those it resolves (SPC-0630).
  `J33021` reports a source or target of `--add-exports` or
  `--add-reads` that isn't resolved, before the `--release` checks of
  its source (`J33019`, `J33020`). A name of `--limit-modules` or
  `--add-modules` that isn't found is an error with no position in a
  file, reported once for both options as `J25001` (SPC-1460). When a
  compilation of a named module adds a module that the workspace
  declares and the module path lacks, no finding is reported, because
  the module may not be built yet. Without JDK descriptors, `J33021` and
  this `J25001` are silent.
- **Descriptor with a syntax error.** After a syntax error javac hands
  `Modules` no file, so the compilation compiles the unnamed module. A
  `module-info.java` the lexer or the parser rejects therefore declares
  no module to these checks: `J33022` is silent unless the compilation
  has a module source path or patches a module, `J33021` reports an
  option that names the module, and `J33023` reads the packages of the
  unnamed module. The checks that come before the parse (`J33017`,
  `J33018`) and those that need no compiled module (`J33019`, `J33020`)
  don't change. A syntax error in another file of the compilation
  changes none of them, because `compilation_diagnostics` reads no
  source text but the descriptors'.
- **Source and target levels.** Sync records the source level in the
  model and passes the build target in `-target` (REQ-6948). `J33013`
  and `J33014` use the compiling JDK's minimum level. It is 3 through
  JDK 8, 6 on JDK 9–11, 7 on JDK 12–19, and 8 from JDK 20. The default
  is 8 when no compiler version is known. A synced Maven or Gradle
  compilation without `java_home` that declares a model source below 8
  and supplies neither `--release` nor explicit `-source` uses the JDK 8
  compatibility floor for these two checks. This leaves the class-file
  ceiling unchanged. An explicit source or a pinned compiler keeps the
  compiler's own floor. `J33054` takes precedence for a conflicting
  target. Each message names that minimum as the compilation's own
  javac's, so groups compiled by different JDKs report different
  minimums. The gold harness compiles each fixture with javac 27.0.1.1
  or an older release pin, which can't state an older compiler, so
  `tests/crates/vlied-tests/tests/it/toolchain_engine.rs` verifies the
  legacy rule on project models reduced from joda-time, cglib, and
  reactive-streams-jvm.
- **Per-compilation deduplication:** A build module is any module with
  entries in `CompilerOptions::by_module` or `by_compilation`, which
  bootstrap gives every module of a project model; each check reads the
  compilation's own arguments when recorded and falls back to the build
  module's otherwise. `vlie_analysis::options_module` gives the module a
  file's compilation reports for, and none for a file that compiles with
  the default options, which the default run checks at the level of
  those files. `-Werror` and class-file findings use the same rule.
  `option_groups` groups a module's compilations by javac options,
  target versions, compiler pinning, compiled modules, and patched
  modules. It skips compilations without Java files (REQ-6956). Findings
  across distinct groups merge by multiset maximum (`merge_findings`): a
  diagnostic found by two groups is reported once on the build module's
  descriptor, at the most severe level either group's files give it,
  whereas a diagnostic found twice within a single group keeps both
  occurrences. Class-path checks (`J33024`, `J33036`–`J33042`,
  `J33044`–`J33046`, and `J33053`) run once per compilation against that
  compilation's class view in search order, each finding at the level of
  that compilation's files, and deduplicate per module, with the default
  compilation and modules with no recorded compilations using
  `ClassViewKey::POOL`. Per-module merging on the build descriptor would
  change if compilation-level diagnostics were reported per compilation
  instead of per module.
- **Processor path and plugins:** Bootstrap resolves relative
  `-processorpath` entries against the build module's directory and
  fingerprints existing archives into
  `CompilerOptions::processor_archives`, kept outside `ClasspathInput`
  and `ClassView` so compilation analysis never sees processor-path
  classes on the compile class path. When `-processorpath` is given,
  processors and plugins load exclusively from those entries in order
  (with platform supertypes resolved first, matching
  `initProcessorLoader`); a missing entry on the processor path yields
  no answer (REQ-6958). `J33024` reads each plugin provider's name from
  the string constant returned by `getName` (or its nearest superclass
  implementation).

| Code     | Name                                 | Level   | Lint      | Fires when                                                                                                                                                                                                                                                                    | javac ref                                                                                    | Requirement        |
| -------- | ------------------------------------ | ------- | --------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------- | ------------------ |
| `J33010` | IllegalArgumentForOption             | Error   | —         | `--module-source-path` has a `*` that is not a whole segment after a separator, two `*` in one segment, or unbalanced braces; the value takes no effect                                                                                                                       | `compiler.err.illegal.argument.for.option`                                                   | REQ-6913           |
| `J33011` | ModuleSourcePathRequiredWithModule   | Error   | —         | `-m` is passed with a class output directory and without an accepted `--module-source-path`                                                                                                                                                                                   | `compiler.err.modulesourcepath.must.be.specified.with.dash.m.option`                         | REQ-6914           |
| `J33012` | ModuleNotFoundInModuleSourcePath     | Error   | —         | `-m` has a class output directory and names a module holding no workspace file on the module source path                                                                                                                                                                      | `compiler.err.module.not.found.in.module.source.path`                                        | REQ-6915           |
| `J33013` | OptionRemovedSource                  | Error   | —         | source is below the effective minimum                                                                                                                                                                                                                                         | `compiler.err.option.removed.source`                                                         | REQ-6916           |
| `J33014` | OptionRemovedTarget                  | Error   | —         | `-target` is below the effective minimum and at least the source level                                                                                                                                                                                                        | `compiler.err.option.removed.target`                                                         | REQ-6917           |
| `J33015` | ProcessorPathWithProcessorModulePath | Error   | —         | both `-processorpath` and `--processor-module-path` are passed                                                                                                                                                                                                                | `compiler.err.processorpath.no.processormodulepath`                                          | REQ-6918           |
| `J33016` | AddOpensIgnored                      | Warning | `options` | `--add-opens` is passed                                                                                                                                                                                                                                                       | `compiler.warn.addopens.ignored`                                                             | REQ-6919           |
| `J33017` | BadModuleNameForOption               | Error   | —         | `--add-modules` or `--limit-modules` names a value rejected by `SourceVersion.isName`                                                                                                                                                                                         | `compiler.err.bad.name.for.option`                                                           | REQ-6920           |
| `J33018` | BadNameForOptionIgnored              | Warning | `always`  | `--add-exports` or `--add-reads` names a module or package rejected by `SourceVersion.isName`                                                                                                                                                                                 | `compiler.warn.bad.name.for.option`                                                          | REQ-6921           |
| `J33019` | AddExportsWithRelease                | Error   | —         | `--release` is combined with `--add-exports` from a known system module                                                                                                                                                                                                       | `compiler.err.add.exports.with.release`                                                      | REQ-6922           |
| `J33020` | AddReadsWithRelease                  | Error   | —         | `--release` is combined with `--add-reads` for a known system module                                                                                                                                                                                                          | `compiler.err.add.reads.with.release`                                                        | REQ-6923           |
| `J33021` | ModuleForOptionNotFound              | Warning | `options` | `--add-exports` or `--add-reads` names a module the compilation doesn't resolve                                                                                                                                                                                               | `compiler.warn.module.for.option.not.found`                                                  | REQ-6924           |
| `J33022` | AllModulePathInvalid                 | Error   | —         | `--add-modules ALL-MODULE-PATH` is passed while compiling a named module                                                                                                                                                                                                      | `compiler.err.addmods.all.module.path.invalid`                                               | REQ-6925           |
| `J33023` | PackageClashFromRequiresInUnnamed    | Error   | —         | two resolved modules export the same package to the unnamed module, including automatic packages and valid option exports                                                                                                                                                     | `compiler.err.package.clash.from.requires.in.unnamed`                                        | REQ-6926           |
| `J33024` | PluginNotFound                       | Error   | —         | `-Xplugin:` names a plugin matched by no `com.sun.source.util.Plugin` provider on the processor path (or class path when no processor path is set)                                                                                                                            | `compiler.err.plugin.not.found`                                                              | REQ-6927           |
| `J33054` | SourceTargetConflict                 | Error   | —         | without `--release`, `-target` is below a source level of 8 or newer; `Arguments.validate` stops there so later option and level checks do not fire                                                                                                                           | `compiler.err.source.target.conflict`                                                        | REQ-6954           |
| `J33055` | PathElementNotFound                  | Warning | `path`    | an element of `--module-path`, `--patch-module`, `-classpath`, `-processorpath`, `-sourcepath`, or the boot class path does not exist (under `-Xlint:path` / `-Xlint:all`); bootstrap stats each element and archive manifest `Class-Path` entry into `missing_path_elements` | `compiler.warn.path.element.not.found`                                                       | REQ-6960, REQ-6966 |
| `J33064` | OutputDirRequiredWithModule          | Error   | —         | `-m` or `--module` is passed with a class output location known to be absent                                                                                                                                                                                                  | `compiler.err.output.dir.must.be.specified.with.dash.m.option`, `compiler.err.no.output.dir` | REQ-6970           |

In a confined daemon attachment (`SPC-0755`), the project model loader
translates and validates compiler path options before classpath
scanning. Manifest `Class-Path` traversal reports and skips entries
outside the workspace and mapped library grants. The remaining admitted
entries participate in the path-element diagnostics.

| Code     | Condition                                             | Fixture                                                                 | verdict               |
| -------- | ----------------------------------------------------- | ----------------------------------------------------------------------- | --------------------- |
| `J33010` | module-source-path-with-a-misplaced-star              | `IllegalArgumentForOption.java`                                         | reports the key       |
| `J33010` | module-source-path-with-mismatched-braces             | `IllegalArgumentForOption_mismatched_braces.java`                       | reports the key       |
| `J33010` | module-source-path-with-a-whole-star-segment          | `IllegalArgumentForOption_valid_pattern_negative.java`                  | no `J33010`           |
| `J33012` | module-option-names-no-module-on-the-path             | `ModuleNotFoundInModuleSourcePath.java`                                 | reports the key       |
| `J33012` | module-option-names-a-module-on-the-path              | `ModuleNotFoundInModuleSourcePath_found_negative.java`                  | no `J33012`           |
| `J33013` | source-and-target-7                                   | `OptionRemovedSource.java`                                              | reports the key       |
| `J33013` | source-and-target-6                                   | `OptionRemovedSource_legacy.java`                                       | reports the key       |
| `J33014` | source-and-target-7                                   | `OptionRemovedSource.java`                                              | reports the key       |
| `J33014` | source-and-target-6                                   | `OptionRemovedSource_legacy.java`                                       | reports the key       |
| `J33014` | target-below-the-source-level                         | `OptionRemovedTarget_below_source_negative.java`                        | no `J33014`, `J33054` |
| `J33015` | both-processor-paths                                  | `ProcessorPathWithProcessorModulePath.java`                             | reports the key       |
| `J33015` | processor-path-alone                                  | `ProcessorPathWithProcessorModulePath_one_negative.java`                | accepts silently      |
| `J33016` | add-opens-given                                       | `AddOpensIgnored.java`                                                  | reports the key       |
| `J33016` | no-add-opens                                          | `AddOpensIgnored_absent_negative.java`                                  | accepts silently      |
| `J33017` | add-modules-and-limit-modules-bad-names               | `BadModuleNameForOption.java`                                           | reports the key       |
| `J33017` | bad-module-name-with-a-type-error                     | `BadModuleNameForOption_type_error_in_a_file.java`                      | reports the key alone |
| `J33017` | valid-module-names                                    | `BadNameForOption_valid_negative.java`                                  | accepts silently      |
| `J33017` | add-modules-name-only-the-launcher-knows              | `BadModuleNameForOption_all_default.java`                               | reports the key       |
| `J33017` | empty-item-in-a-module-list                           | `BadNameForOption_empty_item_negative.java`                             | accepts silently      |
| `J33018` | add-exports-and-add-reads-bad-names                   | `BadNameForOptionIgnored.java`                                          | reports the key       |
| `J33019` | add-exports-from-a-system-module-with-release         | `AddExportsWithRelease.java`                                            | reports the key       |
| `J33019` | add-exports-from-a-system-module-without-release      | `AddExportsWithRelease_without_release_negative.java`                   | accepts silently      |
| `J33020` | add-reads-for-a-system-module-with-release            | `AddReadsWithRelease.java`                                              | reports the key       |
| `J33021` | module-options-name-unknown-modules                   | `ModuleForOptionNotFound.java`                                          | reports the key       |
| `J33021` | module-another-compilation-compiles                   | `ModuleForOptionNotFound_module_of_another_compilation.java`            | reports the key       |
| `J33021` | module-the-compilation-compiles                       | `ModuleForOptionNotFound_module_the_compilation_compiles_negative.java` | accepts silently      |
| `J33021` | system-module-not-resolved                            | `ModuleForOptionNotFound_module_not_required.java`                      | reports the key       |
| `J33021` | system-module-resolved                                | `ModuleForOptionNotFound_module_required_negative.java`                 | accepts silently      |
| `J33021` | system-module-not-resolved-at-release                 | `ModuleForOptionNotFound_module_not_required_at_release.java`           | reports the key       |
| `J33021` | module-outside-limit-modules                          | `ModuleForOptionNotFound_outside_limit_modules.java`                    | reports the key       |
| `J33021` | module-within-limit-modules                           | `ModuleForOptionNotFound_within_limit_modules_negative.java`            | accepts silently      |
| `J33022` | all-module-path-while-compiling-a-named-module        | `AllModulePathInvalid.java`                                             | reports the key       |
| `J33022` | all-module-path-in-the-unnamed-module                 | `AllModulePathInvalid_unnamed_negative.java`                            | accepts silently      |
| `J33022` | all-module-path-with-a-syntax-error-in-the-descriptor | `AllModulePathInvalid_unfinished_descriptor_negative.java`              | `J01001` alone        |
| `J33023` | two-path-modules-export-one-package                   | `PackageClashFromRequiresInUnnamed.java`                                | reports the key       |
| `J33023` | automatic-modules-export-one-package                  | `PackageClashFromRequiresInUnnamed_automatic.java`                      | reports the key       |
| `J33023` | automatic-modules-export-one-package-without-jdk      | `PackageClashFromRequiresInUnnamed_automatic_without_jdk.java`          | reports the key       |
| `J33023` | two-path-modules-export-distinct-packages             | `PackageClashFromRequiresInUnnamed_distinct_negative.java`              | accepts silently      |
| `J33024` | no-plugin-on-the-class-path                           | `PluginNotFound.java`                                                   | reports the key       |
| `J33024` | no-plugin-option                                      | `PluginNotFound_no_plugin_negative.java`                                | accepts silently      |
| `J33024` | no-plugin-of-the-name-on-the-class-path               | `PluginNotFound_named_plugin.java`                                      | reports the key       |
| `J33024` | plugin-of-the-name-on-the-class-path                  | `PluginNotFound_named_plugin_negative.java`                             | accepts silently      |
| `J33054` | target-below-the-source-level                         | `OptionRemovedTarget_below_source_negative.java`                        | reports the key       |
| `J33054` | supported-target-below-the-source-level               | `SourceTargetConflict.java`                                             | reports the key       |
| `J33054` | target-at-the-source-level                            | `SourceTargetConflict_target_at_source_negative.java`                   | accepts silently      |
| `J33055` | missing-path-element-under-xlint-path                 | `PathElementNotFound.java`                                              | reports the key       |
| `J33055` | missing-path-element-without-xlint-path               | `PathElementNotFound_lint_off_negative.java`                            | accepts silently      |
| `J33055` | missing-class-path-element-under-xlint-path           | `PathElementNotFound_class_path.java`                                   | reports the key       |

### J33064 OutputDirRequiredWithModule

`-m` or `--module` requires a class output directory. javac checks this
before module source path validation, reporting
`compiler.err.output.dir.must.be.specified.with.dash.m.option`. With a
module source path javac also reports `compiler.err.no.output.dir` for
the same missing directory, which `J33064` answers too.

### Conditions

| Code     | Condition                                  | Kind      | Fixture                                                                                                                                     |
| -------- | ------------------------------------------ | --------- | ------------------------------------------------------------------------------------------------------------------------------------------- |
| `J33064` | `missing-output-directory`                 | fires     | `OutputDirRequiredWithModule.java`                                                                                                          |
| `J33064` | `missing-output-and-module-source-path`    | recovery  | `OutputDirRequiredWithModule_no_source_path.java`                                                                                           |
| `J33064` | `output-directory-present`                 | near-miss | `OutputDirRequiredWithModule_with_output_negative.java`                                                                                     |
| `J33064` | `rejected-module-source-path`              | fires     | `OutputDirRequiredWithModule_rejected_source_path.java`                                                                                     |
| `J33064` | -                                          | unknown   | Older or incomplete models may not state the output location. `bootstrap_threads_class_output_dir_into_salsa_compilation` verifies silence. |
| `J33064` | -                                          | binary    | Reads compilation options and output presence only.                                                                                         |
| `J33064` | -                                          | gate      | The check has no language-level or feature gate.                                                                                            |
| `J33011` | `module-option-without-module-source-path` | fires     | `ModuleSourcePathRequiredWithModule.java`                                                                                                   |
| `J33011` | `rejected-module-source-path`              | recovery  | `ModuleSourcePathRequiredWithModule_rejected_source_path.java` reports both option errors and still analyzes the class body.                |
| `J33011` | `module-source-path-present`               | near-miss | `OutputDirRequiredWithModule_with_output_negative.java`                                                                                     |
| `J33011` | -                                          | unknown   | No symbol resolution is needed. An unknown class output location leaves module option validation silent.                                    |
| `J33011` | -                                          | gate      | The check has no language-level or feature gate.                                                                                            |
| `J33011` | -                                          | binary    | Reads compilation options and output presence only.                                                                                         |

### J33025 to J33035 — captured from the build's javac

A processor's `Messager` and `Filer` diagnostics exist only while the
processor runs, so Vlie captures them during `vlie sync` via
`tools/vlie-capture/VlieCapture.java` (REQ-6930). `VlieCapture`
attributes processor diagnostics by inspecting the stack frame above
`JavacProcessingEnvironment.callProcessor` inside a
`Log.DiagnosticHandler` installed during `ANNOTATION_PROCESSING_ROUND`
(before `Round`'s deferred handler flushes). Sync validates each entry
at the trust boundary (`capture::collect`, REQ-6933) — requiring javac
key grammar (`compiler.(err|warn|note).[a-z0-9._-]+`), a canonical file
path inside the workspace root, in-bounds 1-based line and UTF-16
offset, and control-character-stripped messages capped at 4,096
characters — writes `.vlie/captured.json` grouped by build module, and
bootstrap populates `ExternalDiagnostics` from it.
`vlie_analysis::external::file_diagnostics` emits positioned entries
while the file's content hash matches the recorded hash (REQ-6931), and
`compilation_diagnostics` emits positionless entries. Each message
includes javac's text, the processor (where applicable), and the sync
provenance. An entry is placed by its UTF-16 offset where the capture
has one and by its line and column otherwise. javac counts a column in
UTF-16 code units and takes a tab to the next multiple of eight, and
kotlinc counts a tab as one unit, so each entry's producer decides how
its column is read. Baseline matching omits the sync timestamp from this
provenance suffix (`SPC-0760`). Live Vlie checks always win over
captured entries: keys owned by live checks (such as `cant.resolve`) are
dropped, a live processor plugin claiming a processor's binary name
supersedes captured entries for that processor, and any key outside
Vlie's descriptor table is dropped at the boundary (REQ-6934).

| Code     | Name                                  | Level   | Lint         | javac ref                                           | Requirement |
| -------- | ------------------------------------- | ------- | ------------ | --------------------------------------------------- | ----------- |
| `J33025` | ProcessorError                        | Error   | —            | `compiler.err.proc.messager`                        | REQ-6932    |
| `J33026` | ProcessorWarning                      | Warning | `always`     | `compiler.warn.proc.messager`                       | REQ-6932    |
| `J33027` | ProcessorFileInLastRound              | Warning | `always`     | `compiler.warn.proc.file.create.last.round`         | REQ-6934    |
| `J33028` | ProcessorFileReopening                | Warning | `processing` | `compiler.warn.proc.file.reopening`                 | REQ-6934    |
| `J33029` | ProcessorIllegalFileName              | Warning | `processing` | `compiler.warn.proc.illegal.file.name`              | REQ-6934    |
| `J33030` | ProcessorSuspiciousClassName          | Warning | `processing` | `compiler.warn.proc.suspicious.class.name`          | REQ-6934    |
| `J33031` | ProcessorTypeRecreate                 | Warning | `processing` | `compiler.warn.proc.type.recreate`                  | REQ-6934    |
| `J33032` | ProcessorUnclosedTypeFiles            | Warning | `always`     | `compiler.warn.proc.unclosed.type.files`            | REQ-6934    |
| `J33033` | ProcessorDuplicateOptionName          | Warning | `processing` | `compiler.warn.proc.duplicate.option.name`          | REQ-6934    |
| `J33034` | ProcessorDuplicateSupportedAnnotation | Warning | `processing` | `compiler.warn.proc.duplicate.supported.annotation` | REQ-6934    |
| `J33035` | ProcessorUseImplicit                  | Warning | `always`     | `compiler.warn.proc.use.implicit`                   | REQ-6934    |

Gold fixtures do not run `vlie sync`, so these codes have no gold
fixtures; `vlie-sync-dispatch`'s
`a_processors_messager_error_is_captured_with_its_position`, the capture
plugin's own tests, and the conformance oracle cover them.

### J33036 to J33043 and J33053 — processor discovery

Vlie never executes user annotation-processor code (`REQ-1481`), so
diagnostics decidable purely from options, service entries, and class
files (`J33036`–`J33038`, `J33053`, and `J33039`–`J33042` for
certainly-initialized processors inheriting
`AbstractProcessor.getSupported*` untouched, since `@Supported*` are not
`@Inherited`) run live to stay current in editors, whereas diagnostics
requiring execution of `process` or an overridden `getSupported*`
(`J33043` requiring per-round `ComputeAnnotationSet`, `J33033`/`J33034`
since `AbstractProcessor.arrayToSet` deduplicates repeats, and later
processors after an earlier matching processor) remain capture-only.

`vlie_analysis::processing` inspects the first annotation processor
loaded by a compilation requesting processing — the first named by
`-processor` or else the first listed in
`META-INF/services/javax.annotation.processing.Processor` on the class
path (or `-processorpath` when specified, REQ-6958) — directly from its
class file. Compilations with `--processor-module-path` or a missing
`-processorpath` entry skip these live checks; sync records the build's
processor path and Gradle's `-proc:none` when empty (REQ-6948). Class
stubs preserve `@SupportedSourceVersion`, `@SupportedAnnotationTypes`,
and `@SupportedOptions` (which `AbstractProcessor` returns when not
overridden). Because javac always initializes the first processor and
only certainly initializes a later processor when no earlier processor
can match an annotation, `J33039`–`J33041` run live for those
processors, and `J33042` runs live when every `-A` option is unsupported
by all processors or matched by a first processor supporting `*`. Each
live answer supersedes captured entries for its module, code and
processor, or for the whole module when it names no processor. Other
cases and `J33043` come from capture (REQ-6938). Supported strings keep
their first occurrence after removal of module prefixes at Java 8.
Unmatched options keep command-line order. Discovery stops once no later
processor can affect the live answers.

| Code     | Name                                  | Level   | Lint         | Fires when                                                                                                                                                                                                                  | javac ref                                                  | Requirement        |
| -------- | ------------------------------------- | ------- | ------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------- | ------------------ |
| `J33036` | ProcessorWrongType                    | Error   | —            | the first processor named by `-processor` does not have `javax.annotation.processing.Processor` among its class-file supertypes                                                                                             | `compiler.err.proc.processor.wrong.type`                   | REQ-6935           |
| `J33037` | ProcessorCantInstantiate              | Error   | —            | the first processor named by `-processor` is not a public concrete class with a public no-argument constructor                                                                                                              | `compiler.err.proc.processor.cant.instantiate`             | REQ-6936           |
| `J33053` | ProcessorBadConfigFile                | Error   | —            | without `-processor`, the first service-file class is not a `Processor` subtype, is not public and concrete, or lacks a public no-argument constructor; javac's `ServiceIterator` aborts so no later processing check fires | `compiler.err.proc.bad.config.file`                        | REQ-6952           |
| `J33038` | ProcOnlyWithoutProcessors             | Warning | `always`     | `-proc:only` is passed and no processor loads                                                                                                                                                                               | `compiler.warn.proc.proc-only.requested.no.procs`          | REQ-6937           |
| `J33039` | ProcessorIncompatibleSourceVersion    | Warning | `always`     | an initialized processor's `@SupportedSourceVersion` (`RELEASE_6` if absent) is older than the source level; else captured                                                                                                  | `compiler.warn.proc.processor.incompatible.source.version` | REQ-6940, REQ-6938 |
| `J33040` | ProcessorRedundantTypesWithWildcard   | Warning | `processing` | an initialized processor supports `*` alongside another type; else captured                                                                                                                                                 | `compiler.warn.proc.redundant.types.with.wildcard`         | REQ-6941, REQ-6938 |
| `J33041` | ProcessorMalformedSupportedString     | Warning | `processing` | an initialized processor's supported type string is not a valid name or pattern; else captured                                                                                                                              | `compiler.warn.proc.malformed.supported.string`            | REQ-6942, REQ-6938 |
| `J33042` | ProcessorUnmatchedOptions             | Warning | `always`     | an `-A` option is supported by no processor (where all options are decidable from class files); else captured                                                                                                               | `compiler.warn.proc.unmatched.processor.options`           | REQ-6943, REQ-6938 |
| `J33043` | ProcessorAnnotationsWithoutProcessors | Warning | `processing` | captured from the build's javac                                                                                                                                                                                             | `compiler.warn.proc.annotations.without.processors`        | REQ-6938           |

| Code     | Condition                                                 | Fixture                                                       | verdict          |
| -------- | --------------------------------------------------------- | ------------------------------------------------------------- | ---------------- |
| `J33036` | named-processor-is-no-processor                           | `ProcessorWrongType.java`                                     | reports the key  |
| `J33037` | package-private-processor                                 | `ProcessorCantInstantiate.java`                               | reports the key  |
| `J33037` | public-processor-with-a-default-constructor               | `ProcessorCantInstantiate_public_negative.java`               | accepts silently |
| `J33053` | service-provider-is-no-processor                          | `ProcessorBadConfigFile.java`                                 | reports the key  |
| `J33053` | service-provider-without-a-public-no-argument-constructor | `ProcessorBadConfigFile_no_public_constructor.java`           | reports the key  |
| `J33053` | service-provider-that-cannot-be-instantiated              | `ProcessorBadConfigFile_abstract.java`                        | reports the key  |
| `J33053` | service-provider-is-a-processor                           | `ProcessorBadConfigFile_processor_negative.java`              | accepts silently |
| `J33038` | proc-only-with-no-processor                               | `ProcOnlyWithoutProcessors.java`                              | reports the key  |
| `J33039` | supported-source-version-below-the-source-level           | `ProcessorIncompatibleSourceVersion.java`                     | reports the key  |
| `J33039` | supported-source-version-at-the-source-level              | `ProcessorIncompatibleSourceVersion_latest_negative.java`     | accepts silently |
| `J33039` | overridden-source-version-is-not-read-from-the-annotation | `ProcessorIncompatibleSourceVersion_overridden_negative.java` | accepts silently |
| `J33040` | wildcard-beside-another-supported-type                    | `ProcessorRedundantTypesWithWildcard.java`                    | reports the key  |
| `J33040` | wildcard-alone                                            | `ProcessorRedundantTypesWithWildcard_alone_negative.java`     | accepts silently |
| `J33041` | supported-type-string-that-is-no-pattern                  | `ProcessorMalformedSupportedString.java`                      | reports the key  |
| `J33041` | supported-type-strings-that-are-patterns                  | `ProcessorMalformedSupportedString_valid_negative.java`       | accepts silently |
| `J33042` | option-no-processor-supports                              | `ProcessorUnmatchedOptions.java`                              | reports the key  |
| `J33042` | option-the-called-processor-supports                      | `ProcessorUnmatchedOptions_supported_negative.java`           | accepts silently |

### J33044 to J33047 — class-name operands and generated class files

javac treats non-option command-line words that are valid names (or
`module/name`) as class names for annotation processing
(`Option.SOURCEFILE`), checked by `JavaCompiler.processAnnotations`.
`vlie_core::javac_option_takes_value` is the shared table of javac
options taking a separate next-word value (`Option.hasSeparateArg`),
used by both `JavacOptions::parse` and sync's `drop_operands` so option
values are never misparsed as class-name operands.
`JavacOptions::class_names` extracts these operands, and
`JavacOptions::requests_processing` mirrors
`JavaCompiler.explicitAnnotationProcessingRequested` (`-processor`,
`-processorpath`, `--processor-module-path`, `-proc:only`/`-proc:full`,
`-A`, or `-Xprint`, where `-Xprint` runs javac's built-in printing
processor). Sync preserves bare class-name operands only for forked CLI
compiles (Maven `<fork>true</fork>`, Gradle `options.fork` with
`forkOptions.executable`, REQ-6948): in-process Maven and worker Gradle
compiles pass `compilerArgs` through `JavaCompiler.getTask` options
(where bare words fail as invalid flags rather than reaching `classes`),
whereas forked CLI compiles pass them on the command line where
`Option.SOURCEFILE` accepts them. Compilations using
`--processor-module-path` or a missing `-processorpath` entry skip these
checks, and module-qualified names are skipped.

The lookup tests the workspace index and visible archive copies for
class prefixes. A dot may end a package or a class. A dollar sign may
separate a binary member name but also belongs to a valid identifier.
The lookup preserves it in package and class names while testing
possible enclosing classes. This applies with or without
`-XDprocess.packages` (REQ-6945, REQ-6946).

A class file generated by a processor in a non-final round is a root of
javac's next round; one rejected by `ClassReader` fails the compilation
with positionless `cant.access`. Capture records
`JavacFiler.getGeneratedClasses` when each `ANNOTATION_PROCESSING_ROUND`
finishes (skipping any round that reported
`compiler.warn.proc.file.create.last.round`), rather than at the start
of the next round because an unreadable generated class file aborts
construction of the next round (REQ-6949). Vlie does not emit captured
`cant.access` directly: the capture supplies only which files processors
wrote, stored in `ExternalDiagnostics::generated_classes`
(`GeneratedClassFile`, keyed by each `.class` file's own content hash so
a resync that rewrites the file invalidates the stub cache), and
`compilation_diagnostics` validates them live via
`vlie_stubs::lookup_class_stub` and `ClassStub::rejected_at`, including
parse failures recorded on the unreadable stub. Generated class files
are never added to any compilation's class path, because adding `-d`
would duplicate compiled workspace source classes.

| Code     | Name                            | Level   | Lint     | Fires when                                                                               | javac ref                                                       | Requirement |
| -------- | ------------------------------- | ------- | -------- | ---------------------------------------------------------------------------------------- | --------------------------------------------------------------- | ----------- |
| `J33044` | ProcClassNamesWithoutProcessing | Error   | —        | class-name operands are passed while the compilation runs no annotation processing       | `compiler.err.proc.no.explicit.annotation.processing.requested` | REQ-6944    |
| `J33045` | ProcCantFindClass               | Error   | —        | a class-name operand names no class, without `-XDprocess.packages`                       | `compiler.err.proc.cant.find.class`                             | REQ-6945    |
| `J33046` | ProcPackageDoesNotExist         | Warning | `always` | under `-XDprocess.packages`, a name operand names neither a class nor a package          | `compiler.warn.proc.package.does.not.exist`                     | REQ-6946    |
| `J33047` | GeneratedClassFileUnreadable    | Error   | —        | a processor-generated class file fails stub-reader validation matching javac's rejection | `compiler.err.cant.access(bad.class.file.header)`               | REQ-6947    |

| Code     | Condition                                  | Fixture                                          | verdict          |
| -------- | ------------------------------------------ | ------------------------------------------------ | ---------------- |
| `J33044` | class-name-operand-without-processing      | `ProcClassNamesWithoutProcessing.java`           | reports the key  |
| `J33044` | class-name-operand-under-proc-none         | `ProcClassNamesWithoutProcessing_proc_none.java` | reports the key  |
| `J33045` | class-name-operand-that-names-no-class     | `ProcCantFindClass.java`                         | reports the key  |
| `J33045` | class-name-operands-that-name-classes      | `ProcCantFindClass_existing_negative.java`       | accepts silently |
| `J33045` | dollar-in-processor-operand                | `ProcCantFindClass_dollar_negative.java`         | accepts silently |
| `J33046` | dollar-in-processor-operand                | `ProcPackageDoesNotExist_dollar_negative.java`   | accepts silently |
| `J33046` | package-name-operand-that-names-no-package | `ProcPackageDoesNotExist.java`                   | reports the key  |
| `J33046` | package-name-operand-that-names-a-package  | `ProcPackageDoesNotExist_existing_negative.java` | accepts silently |

Gold fixtures do not run `vlie sync`, so `J33047` is verified by
`compilation::tests::a_generated_class_file_javac_cant_read_is_reported_for_its_compilation`
and `vlie-sync-dispatch`'s
`a_maven_compile_captures_a_processors_warning_and_generated_class`.

When a sync compile runs without the capture plugin, `vlie sync` and the
language server log the reason and record it in `.vlie/captured.json`
(REQ-6950) — either the plugin could not be built or it disabled itself
on a javac whose internals were unreachable
(`a_plugin_that_turns_itself_off_is_reported`).

A sync asked to capture nothing (`vlie sync --capture off`, the editor
setting `vlie.captureBuildDiagnostics` set to `false`) builds no plugin
and writes a `"disabled": true` record with no compilations in place of
the earlier capture, so no earlier diagnostic is shown as current, and
no processor diagnostic or generated-class check is reported until a
capturing sync compiles. A capturing Maven sync over a project built
since its last change compiles nothing and replaces the `disabled`
record with a failure reason that says so; changing a source file or
running a clean build then captures. That record is not a failure:
`vlie sync` and the language server print the capture warning only for a
plugin that failed (REQ-6951, `a_disabled_capture_is_not_a_failed_one`).

### J33048 to J33052, J33056, and J33057 — completed class files

javac's `ClassReader` reads each class file once per compilation upon
completing the class and emits positionless notes. The stub reader
captures these in `ClassStub::read_notes`: major/minor version,
attributes undefined for that version, non-modified-UTF-8 constant-pool
strings, and enum constants referenced by annotations (`ReadNotes` also
carries `annotation_types`, `retention`, and per-constant `annotation`
owner; changing its layout requires bumping the stub cache format). The
query traverses each interned expression type once across all bodies in
the file, including shared arguments and enclosing types.
`class_files_completed(file)` is a per-file Salsa query depending only
on the file's item tree, import map, and inference results so editing
one file recomputes only that file's set and backdates it when unchanged
(`vlie check` also accumulates per-wave via `CompletedClassFiles` so
`db.gc_sweep` does not trigger re-parsing). Completed classes are
derived from semantic analysis rather than by tracking raw Salsa stub
queries (which would over-report classes read for indexing or internal
purposes that javac never completes) or scanning all class-path archives
(which would warn on unused classes). A declaration completes the
classes its types name, type arguments, type parameter bounds and type
annotations included, and the interface of each annotation written on
it, whether or not the annotation gives a value; a name that a type
parameter in scope declares names no class. `class_files_completed`
closes transitively over supertypes, enclosing classes, and annotation
interfaces a class file gives at least one element value (nested
annotations included), as resolved by the reading compilation; a class
file's annotation with no element values (such as `@Marker`) completes
nothing because javac only completes the interface to find the element's
method (this relies on javac completing an annotation interface only
when attaching an annotation with element values). Java classes compiled
by another compilation (such as `main` read from `test` or another build
module) and every Kotlin source class — including one in the same build
module and compilation, because `kotlinc` compiles it before `javac`
reads its output — contribute their notes via
`source_class_notes(file)`. `source_class_notes(file)` reads declaration
annotations (and arrays and nested annotations, including Kotlin
call-form `Inner(...)`) on classes, fields, properties, methods,
constructors, parameters, and enum constants, plus Java annotation
element `default` values and Kotlin annotation-class primary-constructor
parameter defaults, finding each from its declaration's node through
`vlie_def::decl_syntax` (`SPC-0710`); reads annotations once per written
declaration, including Java fields with multiple declarators, record
components, and Kotlin constructor properties at their
primary-constructor parameters; resolves enum constants written both
qualified (`Mode.X`) and bare through the declaration's name resolution,
which gives single imports precedence over on-demand imports and retains
the enum member's declared identity for Kotlin aliases; gives them in
the order the class file holds them, which is the class's, the fields'
and then the methods', the annotations with runtime retention before the
others of a declaration, and an element's default before its method's
annotations; omits `SOURCE`-retention annotations, resolving the
standard retention meta-annotation and its enum value in the annotation
interface's own declaration scope; and does not distinguish which JVM
member (field, getter, setter) a Kotlin property annotation lands on.
`class_file_diagnostics` composes completed classes outside Salsa,
excluding capped source files, and unions them per compilation (whether
or not the module carries custom javac options) and reports each class
once in binary-name order.

- **Version ceiling (`J33048`):** Supported class-file versions follow
  the compiling JDK (`TargetVersions::java_compiler`, from the build
  toolchain or detected JDK). A class file one major version newer than
  the compiling JDK's maximum (70 for JDK 25, 72 for JDK 27) without the
  preview minor version reports `J33048 ClassFileBigMajorVersion`
  (`Warning`, lint `always`, REQ-9473) and still resolves at uses. javac
  ref: `compiler.warn.big.major.version`. Higher versions (or versions
  below 45.3) are unreadable and report `J06009` at each use
  (`REQ-6040, REQ-6042`).
- **Future attribute (`J33049`):** An attribute present in a class file
  whose version does not define it (such as `Record` in major
  version 52) reports `J33049 ClassFileFutureAttribute` once per
  attribute name (`Warning`, lint `classfile`, off by default,
  `REQ-9473`). javac ref: `compiler.warn.future.attr`.
- **Invalid UTF-8 (`J33050`):** A constant-pool string that is not valid
  modified UTF-8 reports `J33050 ClassFileInvalidUtf8` below source
  level 22 (`Warning`, lint `always`, `REQ-9473`); at level 22 and above
  javac rejects the class file, which reports `J06009` at each use.
  javac ref: `compiler.warn.invalid.utf8.in.classfile`.
- **Preview class files (`J33051`, `J33052`):** A class file carrying
  the preview minor version reports `J33051 PreviewClassFileDisabled`
  (`Error`) when preview is disabled, and `J33052 PreviewClassFileUse`
  (`Warning`, lint `preview` mandatory, `default = off`) when preview is
  enabled and `-Xlint:preview` is active (REQ-5682). javac refs:
  `compiler.err.preview.feature.disabled.classfile`,
  `compiler.warn.preview.feature.use.classfile`.
- **Unknown annotation enum constants (`J33056`, `J33057`):** Enum
  constants named in class-file annotations (on classes, fields,
  methods, parameters, types, or element defaults) are stored in
  `ReadNotes::annotation_enum_constants` (excluding the JDK's own
  markers under `jdk.internal`, such as `PreviewFeature`) and resolved
  during completion (REQ-6968). The binary name of the enum class is
  resolved with each `$` read both as a letter of a name and as the
  separator of a member class. With both codes off for the compilation,
  no constant is resolved. The first lookup for a missing enum class
  reports `J33056 UnknownEnumConstantReason`; every subsequent lookup
  for that missing enum class, as well as any missing constant on a
  found enum class, reports `J33057 UnknownEnumConstant`. Both are
  warnings in `always` for a javac before 27 and in `classfile` from
  javac 27 on (`DiagnosticKind::javac_lint_at`), so javac 27 reports
  them only under `-Xlint:classfile` or `-Xlint`. Each warning names the
  class file being read: the annotation interface's class file when
  found (including for an element's `default` value, where
  `AnnotationEnumConstant::annotation` is `None`), or the annotated
  class file otherwise. javac refs:
  `compiler.warn.unknown.enum.constant.reason`,
  `compiler.warn.unknown.enum.constant`.

| Code     | Condition                                                          | Fixture                                                                                                                                                                                                     | verdict          |
| -------- | ------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------- |
| `J33056` | enum-class-of-an-annotation-value-not-found                        | `UnknownEnumConstantReason.java`                                                                                                                                                                            | reports the key  |
| `J33056` | enum-constant-found                                                | `UnknownEnumConstantReason_enum_found_negative.java`                                                                                                                                                        | accepts silently |
| `J33057` | enum-class-already-not-found                                       | `UnknownEnumConstant.java`                                                                                                                                                                                  | reports the key  |
| `J33057` | enum-class-without-the-constant                                    | `UnknownEnumConstant_constant_missing.java`                                                                                                                                                                 | reports the key  |
| `J33056` | enum-class-in-a-completed-annotation-interface-not-found           | `UnknownEnumConstantReason_completed_annotation_interface.java`                                                                                                                                             | reports the key  |
| `J33056` | enum-class-of-an-annotation-value-in-another-compilation-not-found | `UnknownEnumConstantReason_another_compilation.java`, `UnknownEnumConstantReason_another_compilation_qualified_annotation.java`, `UnknownEnumConstantReason_another_compilation_without_the_interface.java` | reports the key  |
| `J33056` | enum-class-of-an-array-default-in-another-compilation-not-found    | `UnknownEnumConstantReason_another_compilation_array_default.java`                                                                                                                                          | reports the key  |
| `J33056` | array-default-without-a-constant-in-another-compilation            | `UnknownEnumConstantReason_another_compilation_empty_array_default_negative.java`                                                                                                                           | accepts silently |
| `J33056` | enum-class-with-a-dollar-in-its-name-found                         | `UnknownEnumConstantReason_enum_with_a_dollar_negative.java`                                                                                                                                                | accepts silently |
| `J33056` | enum-class-of-a-kotlin-class-annotation-value-not-found            | `kotlin/15-annotations/JavaReadsKotlinClassFileWithUnknownEnumConstant.kt`, with no verdict, as javac compiles no Kotlin                                                                                    | reports the key  |
| `J33056` | javac-27-with-the-classfile-lint                                   | `UnknownEnumConstantReason_javac27_classfile_lint.java`                                                                                                                                                     | reports the key  |
| `J33056` | javac-27-without-the-classfile-lint                                | `UnknownEnumConstantReason_javac27_negative.java`                                                                                                                                                           | accepts silently |
| `J33048` | class-file-one-major-version-newer                                 | `ClassFileBigMajorVersion.java`                                                                                                                                                                             | reports the key  |
| `J33048` | class-completed-by-type-import-on-demand                           | `ClassFileBigMajorVersion_type_import_on_demand.java`                                                                                                                                                       | reports the key  |
| `J33048` | class-not-completed-by-package-import-on-demand                    | `ClassFileBigMajorVersion_package_import_on_demand_negative.java`                                                                                                                                           | accepts silently |
| `J33048` | class-completed-by-a-type-parameter-bound                          | `ClassFileBigMajorVersion_type_parameter_bound.java`                                                                                                                                                        | reports the key  |
| `J33048` | type-parameter-with-the-name-of-the-class                          | `ClassFileBigMajorVersion_type_parameter_name_negative.java`                                                                                                                                                | accepts silently |
| `J33048` | class-completed-by-an-annotation                                   | `ClassFileBigMajorVersion_annotation_interface.java`                                                                                                                                                        | reports the key  |
| `J33048` | class-completed-by-a-member-class                                  | `ClassFileBigMajorVersion_enclosing_class.java`                                                                                                                                                             | reports the key  |
| `J33049` | attribute-newer-than-class-file-version                            | `ClassFileFutureAttribute.java`                                                                                                                                                                             | reports the key  |
| `J33050` | malformed-string-below-release-22                                  | `ClassFileInvalidUtf8.java`                                                                                                                                                                                 | reports the key  |
| `J33051` | preview-class-file-without-preview                                 | `PreviewClassFileDisabled.java`                                                                                                                                                                             | reports the key  |
| `J33052` | preview-class-file-with-preview                                    | `PreviewClassFileUse.java`                                                                                                                                                                                  | reports the key  |
| `J33052` | preview-class-file-without-lint                                    | `PreviewClassFileUse_without_lint_negative.java`                                                                                                                                                            | accepts silently |

### J33058 ExtensionFailed

When a processor plugin (such as Lombok, `SPC-0331`) fails on a class
due to a runtime error, an exceeded tick or heap budget, an invalid
synthesized member or fact, or a well-formed output the declaration
engine cannot apply (such as `add_supertype`), the class receives none
of that plugin's members and reports `J33058` at the class's name
(`REQ-1448`). Emitted by
`crates/analysis/vlie-analysis-compilation/src/extensions.rs` from
`vlie_def::extensions::java_declarations`'s failure table. It carries
`Counterpart::VlieOnly` (the one processor-extension failure warning in
compilation theme `33` without a `javac` counterpart). The fixture
`ExtensionFailed_lombok_tick_budget.java` reports it from the bundled
Lombok plugin passing its tick budget on a class javac accepts. Tests in
`tests/crates/vlie-analysis-compilation-tests/tests/it/extensions.rs`
pin the tick and heap budget messages and the attribution of unsupported
outputs. Tests in `vlie-extension-starlark` and
`tests/crates/vlie-workspace-extensions-tests/tests/it/extensions.rs`
cover the failure causes. A WebAssembly pack that exhausts fuel, exceeds
its linear memory cap or traps gives the same warning, with the pack and
rule in the failure message (REQ-1429, SPC-0333). The workspace test
`failed_wasm_calls_report_warnings_and_other_extensions_continue` checks
its attribution and isolation. Level: Warning. Message:
`"The extension '{0}' failed on class '{1}', so Vlie shows none of the members it adds there: {2}"`

### J33059 ExtensionError

A bundled processor plugin reports a processor error through
`report(message, cause, error = True)` (`SPC-0330`), emitted at the name
of the field variable or record component it is about, at the modifiers
of another declaration or its name when it has none, at the annotation
it names on any of them, or at a local variable or parameter
(`report_uses`, `REQ-1490`) (REQ-1487). For example, the Lombok plugin
emits `J33059` when `lombok.config` sets `flagUsage = ERROR` or when
`@Getter(lazy = true)` is applied to a non-`private final` field
(`SPC-0331`). Emitted by
`crates/analysis/vlie-analysis-compilation/src/extensions.rs` from
`vlie_def::extensions::java_declarations`'s side table. Level: Error.
javac ref: `compiler.err.proc.messager`. Message:
`"{1} (reported by the extension '{0}')"`

### J33060 ExtensionWarning

A bundled processor plugin reports a processor warning through
`report(message, cause, error = False)` (`SPC-0330`), emitted at the
name of the field variable or record component it is about, at the
modifiers of another declaration or its name when it has none, at the
annotation it names on any of them, or at a local variable or parameter
(`report_uses`, `REQ-1490`) (REQ-1488). For example, the Lombok plugin
emits `J33060` for `flagUsage = WARNING`, `@Accessors(prefix)`
mismatches, `callSuper`/`@With` warnings, and `@Jacksonized` version
warnings (`SPC-0331`). Emitted by
`crates/analysis/vlie-analysis-compilation/src/extensions.rs` from
`vlie_def::extensions::java_declarations`'s side table. Level: Warning.
Lint: `always` (on by default). javac ref:
`compiler.warn.proc.messager`. Message:
`"{1} (reported by the extension '{0}')"`

| Code     | Condition                             | Fixture                                                                                                        | verdict          |
| -------- | ------------------------------------- | -------------------------------------------------------------------------------------------------------------- | ---------------- |
| `J33059` | lombok-flag-usage-error               | `ExtensionError_lombok_flag_usage.java`                                                                        | reports an error |
| `J33060` | lombok-accessors-prefix-mismatch      | `ExtensionWarning_lombok_prefix_mismatch.java`, `ExtensionWarning_lombok_prefix_mismatch_of_one_variable.java` | warns            |
| `J33059` | lombok-lazy-requires-private-final    | `ExtensionError_lombok_lazy_requires_private_final.java`                                                       | reports an error |
| `J33060` | lombok-flag-usage-at-each-use         | `ExtensionWarning_lombok_flag_usage_everywhere.java`                                                           | warns            |
| `J33060` | lombok-call-super-and-with-warnings   | `ExtensionWarning_lombok_call_super_and_with.java`, `ExtensionWarning_lombok_to_string_call_super.java`        | warns            |
| `J33060` | lombok-jacksonized-asks-for-a-version | `ExtensionWarning_lombok_jacksonized_version.java`                                                             | warns            |

### J33061 IncompleteClasspath

One warning per workspace root counts distinct source paths marked
incomplete by `ClasspathCompleteness`, when that root's diagnostic
configuration enables the check. The message names the root and affected
file count and asks the user to sync or use a supported source layout.
The baseline matcher omits the workspace label and affected-file count
from the message key (`SPC-0760`). Unresolved-symbol suppression remains
active for these files (SPC-0150). Level: Warning. Counterpart:
Vlie-only. Fixture: `IncompleteClasspath.java` (`unknown-dependencies`).

### J33062 MissingPlatformLibrary

One warning per workspace names an absent JDK for a JVM target or Kotlin
standard library for Kotlin sources, aggregating faults across all
nonempty compilations including the default compilation. A compilation
whose recorded classpath excludes the stdlib contributes to the same
workspace advisory. When both libraries are absent, one warning names
both. The check reads installed archives visible to the compilations and
skips the check entirely when disabled. It uses the root build
descriptor of a single-root workspace when available; a multi-root
workspace receives one descriptorless advisory governed by the first
folder's configuration. Level: Warning. Counterpart: Vlie-only.
Fixtures: `MissingPlatformLibrary.java` (`missing-jdk`) and
`MissingKotlinStdlib.kt` (`missing-kotlin-stdlib`). In a compilation
whose classpath is otherwise complete, a missing JDK also leaves
`String` unresolved (`J06007`), as
`MissingPlatformLibrary_use_site.java` records. The configuration
warning identifies the cause; baseline matching omits the workspace
label and keeps the missing library names (`SPC-0760`). The use-site
finding follows the resolution rules (SPC-1140). Both advisories have no
compiler counterpart and no source position. The CLI reports them with
its compilation diagnostics and the LSP delivers them on the build
descriptor or through a once-per-active-fault notification when no
descriptor is available.

### J33063 ProjectModelStale

The published model is stale when build files changed since its last
sync, it lacks recorded hashes, or its `model_features` level is below
the running sync level (`REQ-1132`). When no sync brings it up to date,
the diagnostic goes on changed build files that still exist. If every
changed file was removed, it goes on the root build descriptor or
`.vlie/project.json`. If only model information is missing, it goes on
`.vlie/project.json`. `vlie-diagnostics`'s descriptor table is its only
analysis-side part. `vlie check` and the language server emit it from
`vlie-sync-dispatch`'s freshness verdict (`SPC-0160`). javac reports no
counterpart, so no gold fixture compiles it; `tests/it/trust_cli.rs`,
`tests/crates/vlie-lsp-tests/tests/it/session.rs` and
`tests/crates/vlie-project-tests/tests/it/freshness.rs` cover it. Level:
Information. Not configurable. Message:
`"Project model is stale. Run `vlie sync`."`

## Failure paths

- **Non-empty boot class path:** Archives listed in `-bootclasspath` are
  not read; Vlie analyzes against the detected JDK, so a non-empty list
  lacking `java.lang` does not emit `J33003`.
- **Version-1 `project.json`:** Version 1 stores `--release` and source
  level in one field, so it loads as a source level and reports `J33008`
  or `J33009` until `vlie sync` writes version 2.
- **Completed class-file approximation:** `class_files_completed`
  approximates javac's completion; a class javac completes only through
  a type inference does not record is missed and its notes go
  unreported.
- **Per-compilation level selection.** Each compilation takes its level
  from its first Java file. Files using default options share the first
  such file's level.
- **Unsupported decoder in Vlie:** A module naming an encoding javac
  recognizes that Vlie cannot decode reads source files as UTF-8.
- **Module-path filesystem checks:** A `--module-path` entry that does
  not exist or is neither a directory, `.jar`, nor `.jmod` is rejected
  by javac's filesystem checks outside Salsa; Vlie reports nothing for
  it.
- **Dynamic plugin names and processor module path:** A plugin whose
  `getName` does more than return a string constant cannot be matched
  statically, so `J33024` reports nothing; compilations with
  `--processor-module-path` are also skipped. The gold harness has no
  fixture form for `-processorpath`, so processor-path loading is tested
  by
  `tests/crates/vlie-analysis-compilation-tests/tests/it/processor_discovery.rs`.
- **Gradle `forkOptions.executable`:** A Gradle build setting
  `forkOptions.executable` without `options.fork` appears forked during
  capture (because capture forks compiles), so class-name operands are
  retained even though Gradle itself does not pass them.
- **Failed-parse generated round:** A round whose generated source fails
  to parse enters no class file in javac, while capture still records
  that round's class files, so `J33047` may report a class file javac
  did not read.
- **Source-backed service providers:** A service-file entry naming a
  class absent from the class-path index (where javac reports
  `proc.bad.config.file` / `Provider not found`) is skipped because a
  class-path entry mapped to a workspace source module may still define
  it.
