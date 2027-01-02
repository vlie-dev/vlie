---
artifact: requirements
topic: java-diagnostics-compilation
revised: 2027-01-02
---

# Java Diagnostics Compilation requirements

## REQ-5682

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/class_file_findings.rs,
  tests/diagnostics/java/33-compilation/PreviewClassFileDisabled.java,
  tests/diagnostics/java/33-compilation/PreviewClassFileUse.java,
  tests/diagnostics/java/33-compilation/PreviewClassFileUse_without_lint_negative.java]

For each class file with the preview minor version that a compilation's
analysis completes, Vlie MUST report once, as a diagnostic of that
compilation with no source position, the error J33051
PreviewClassFileDisabled (`preview.feature.disabled.classfile`) when the
compilation doesn't enable preview and the warning J33052
PreviewClassFileUse (`preview.feature.use.classfile`) in the `preview`
lint category when it does, because javac 25's
`ClassReader.readClassBuffer` reports `Preview.disabledError` or
`Preview.warnPreview` there.

## REQ-5710

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/33-compilation/SourceLevelWithoutSystemModules.java,
  tests/diagnostics/java/33-compilation/SourceLevelWithoutSystemModules_source_27_negative.java,
  tests/diagnostics/java/33-compilation/SourceLevelWithoutSystemModules_release_17_negative.java]

When every compilation of a Java build module compiles at a level of 9
or later against the platform of a build toolchain JDK other than the
workspace's, the module's javac options MUST read as passing that JDK as
`--system`, so J33009 SourceLevelWithoutSystemModules is not reported
for its source level, because Java 25's javac compiles against another
JDK's modules only through `--system`, the conformance oracle runs a
build on another toolchain that way, and javac 25's `Arguments.validate`
gives `source.no.system.modules.path` only when
`BaseFileManager.isDefaultSystemModulesPath` holds.

## REQ-6901

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/option_diagnostics.rs,
  tests/crates/vlie-analysis-compilation-tests/tests/it/option_precedence.rs,
  tests/diagnostics/java/33-compilation/UnsupportedEncoding.java,
  tests/diagnostics/java/33-compilation/UnsupportedEncoding_alias_negative.java]

When a build module's javac arguments pass `-encoding` with a name that
is not a character set the Java platform supports, the compilation
analysis MUST report J33001 UnsupportedEncoding for the module, naming
the encoding.

javac 25's `BaseFileManager.decode` looks the name up with
`Charset.forName` and reports `compiler.err.unsupported.encoding` with
no position when it throws `IllegalCharsetNameException` or
`UnsupportedCharsetException`, so no source file of the compilation is
read.

## REQ-6902

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/compilation_diagnostics.rs,
  tests/crates/vlie-analysis-compilation-tests/tests/it/compiled_class_diagnostics.rs,
  tests/crates/vlied-tests/tests/it/watch_session_engine.rs,
  tests/diagnostics/java/33-compilation/WarningsWithWerror.java,
  tests/diagnostics/java/33-compilation/WarningsWithWerror_default_warning.java,
  tests/diagnostics/java/33-compilation/WarningsWithWerror_error_in_another_file_negative.java,
  tests/diagnostics/java/33-compilation/WarningsWithWerror_no_warning_negative.java]

When a compilation's javac arguments pass `-Werror` and the
compilation's files report at least one warning that mirrors a javac
warning and no error, the compilation analysis MUST report J33002
WarningsWithWerror for the compilation's build module, judging each
compilation of a module, such as its `main` and its `test`, on its own
files and options.

javac 25's `JavaCompiler.errorCount` reports
`compiler.err.warnings.and.werror` with no position when `-Werror` is
set, `log.nerrors` is 0, and `log.nwarnings` is above 0, counted over
one javac run; a compilation that already has an error gets no second
one, and a non-mandatory javac warning suppressed by `-nowarn` (any
warning that REQ-1292 doesn't list as mandatory) is not counted.

## REQ-6903

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests: [tests/diagnostics/java/33-compilation/NoJavaLang.java,
  tests/diagnostics/java/33-compilation/NoJavaLang_source_8_negative.java]

When a build module's javac arguments set the boot class path, by
`-Xbootclasspath:`, `-bootclasspath` or `--boot-class-path`, to a path
list that names no entry, the compilation analysis MUST report J33003
NoJavaLang for the module.

javac 25's `TypeEnter.implicitImports` reports
`compiler.err.no.java.lang` with no position and aborts when package
`java.lang` has no members and doesn't exist, which an empty boot class
path guarantees at source levels up to 8, the only ones that accept the
option.

## REQ-6904

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/option_groups.rs,
  tests/diagnostics/java/05-redeclaration-and-conflicts/DuplicateClass_second_copy.java,
  tests/diagnostics/java/33-compilation/TooManyPatchedModules.java,
  tests/diagnostics/java/33-compilation/TooManyPatchedModules_one_module_negative.java]

When a build module compiles without a module source path and its files
are patched, by `--patch-module` or the project model, into more than
one module, the compilation analysis MUST report J33004
TooManyPatchedModules for the module, naming the patched modules.

javac 25's `Modules.singleModuleOverride` collects the module each
compiled file's patch location names and reports
`compiler.err.too.many.patched.modules` with no position when it finds
more than one, because single-module mode compiles one module.

## REQ-6906

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/option_diagnostics.rs,
  tests/diagnostics/java/06-resolution/UnresolvedTypeRef_var_below_release_10.java,
  tests/diagnostics/java/06-resolution/UnresolvedTypeRef_var_class_below_release_10_negative.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_lombok_var.java]

When a compilation's Java level is 8, by `-source 8` or `--release 8`,
the compilation MUST report the warning J33005 ObsoleteSourceLevel with
the level, in javac's lint category `options`, on unless turned off,
because javac 25's `Arguments.validate` reports
`compiler.warn.option.obsolete.source` for a source level equal to
`Source.MIN`.

A module compiled at `--release 8` gets the warning, and one at
`--release 9` doesn't.

## REQ-6907

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/option_diagnostics.rs,
  tests/diagnostics/java/06-resolution/UnresolvedTypeRef_var_below_release_10.java,
  tests/diagnostics/java/06-resolution/UnresolvedTypeRef_var_class_below_release_10_negative.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_lombok_var.java,
  tests/diagnostics/java/33-compilation/ObsoleteTargetLevel_newer_explicit_target_negative.java]

When a compilation's effective target is 8, the compilation MUST report
the warning J33006 ObsoleteTargetLevel with the level, in javac's lint
category `options`, on unless turned off, because javac 25's
`Arguments.validate` reports `compiler.warn.option.obsolete.target` for
a target equal to `Target.MIN`, and the target is the source level where
no `-target` names another.

`-source 8` with its default target and `--release 8` get the warning.
An explicit newer target does not get it.

## REQ-6908

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/option_diagnostics.rs,
  tests/diagnostics/java/06-resolution/UnresolvedTypeRef_var_below_release_10.java,
  tests/diagnostics/java/06-resolution/UnresolvedTypeRef_var_class_below_release_10_negative.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_lombok_var.java]

When a compilation reports J33005 or J33006, it MUST also report the
warning J33007 ObsoleteLevelSuppression, in javac's lint category
`options`, because javac 25's `Arguments.validate` follows an obsolete
source or target with `compiler.warn.option.obsolete.suppression`, which
says how to turn the warnings off.

A module at `--release 8` reports J33005, J33006 and J33007, one each.

## REQ-6909

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/option_diagnostics.rs,
  tests/diagnostics/java/30-deprecation-and-opt-in/InternalProprietaryApiUse_source_8.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/InternalProprietaryApiUse_source_8_negative.java,
  tests/diagnostics/java/33-compilation/NoJavaLang_source_8_negative.java]

When a compilation's Java level is 8 or lower, given as a source level
and not by `--release`, and its options set no boot class path, the
compilation MUST report the warning J33008
SourceLevelWithoutBootClassPath with the level, in javac's lint category
`options`, because javac 25's `Arguments.validate` reports
`compiler.warn.source.no.bootclasspath` when the default boot class path
serves a source level up to 8.

`-source 8` gets the warning, `--release 8` and
`-source 8 -Xbootclasspath:` don't.

## REQ-6911

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/option_diagnostics.rs,
  tests/diagnostics/java/33-compilation/SourceLevelWithoutSystemModules.java,
  tests/diagnostics/java/33-compilation/SourceLevelWithoutSystemModules_release_17_negative.java,
  tests/diagnostics/java/33-compilation/SourceLevelWithoutSystemModules_source_27_negative.java]

When a compilation's Java level is at least 9 and below the compiling
JDK's feature version, given as a source level and not by `--release`,
and its options give no `--system`, the compilation MUST report the
warning J33009 SourceLevelWithoutSystemModules with the level, in
javac's lint category `options`, because javac 25's `Arguments.validate`
reports `compiler.warn.source.no.system.modules.path` when a source
level below `Source.DEFAULT` runs with the default system modules path.

`-source 17` gets the warning; `--release 17`,
`-source 17 --system <jdk>` and the compiling JDK's own source level
don't. The project model records a build's `--release` apart from its
source level: Maven's `maven.compiler.release` or `<release>` and
Gradle's `options.release` give `java_release`, and a module with both
compiles with `--release`.

## REQ-6913

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/option_diagnostics.rs,
  tests/diagnostics/java/33-compilation/IllegalArgumentForOption.java,
  tests/diagnostics/java/33-compilation/IllegalArgumentForOption_mismatched_braces.java,
  tests/diagnostics/java/33-compilation/IllegalArgumentForOption_valid_pattern_negative.java]

When a compilation's `--module-source-path` is a pattern with a `*` that
isn't a whole path segment after a separator, with two `*` in one
segment, or with unbalanced `{` and `}`, the compilation MUST report
J33010 IllegalArgumentForOption with the option and javac's reason,
because javac 25's
`Locations.ModuleSourcePathLocationHandler.initFromPattern` and
`expandBraces` throw for that pattern, and
`BaseFileManager.handleOptions` reports
`compiler.err.illegal.argument.for.option` and leaves the location
unset. The rejected pattern takes no effect, so no file is placed on
that module source path.

## REQ-6914

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/option_diagnostics.rs,
  tests/diagnostics/java/33-compilation/ModuleSourcePathRequiredWithModule.java,
  tests/diagnostics/java/33-compilation/ModuleSourcePathRequiredWithModule_rejected_source_path.java,
  tests/diagnostics/java/33-compilation/OutputDirRequiredWithModule_with_output_negative.java]

When a compilation's javac options pass `-m` or `--module` with a class
output directory and no accepted `--module-source-path`, the compilation
MUST report J33011 ModuleSourcePathRequiredWithModule, because javac
25's `Arguments.validate` reports
`compiler.err.modulesourcepath.must.be.specified.with.dash.m.option`
when the module source path location is unset and the class output is
set, including when a module source path value was rejected.

## REQ-6915

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/option_diagnostics.rs,
  tests/diagnostics/java/33-compilation/ModuleNotFoundInModuleSourcePath.java,
  tests/diagnostics/java/33-compilation/ModuleNotFoundInModuleSourcePath_found_negative.java]

When a compilation passes `-m` with a class output directory and a
module source path, each module `-m` names that no workspace file is
placed in on that module source path MUST be reported as J33012
ModuleNotFoundInModuleSourcePath with the module's name, because javac
25's `Arguments.validate` asks
`getLocationForModule(MODULE_SOURCE_PATH, module)` for each and reports
`compiler.err.module.not.found.in.module.source.path` for one it doesn't
find.

## REQ-6916

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/compilation_diagnostics.rs,
  tests/crates/vlie-analysis-compilation-tests/tests/it/option_diagnostics.rs,
  tests/crates/vlied-tests/tests/it/toolchain_engine.rs,
  tests/diagnostics/java/33-compilation/OptionRemovedSource.java,
  tests/diagnostics/java/33-compilation/OptionRemovedSource_legacy.java]

When `-source` or a model source level without `--release` falls below
the compiling JDK's minimum, Vlie MUST report J33013 OptionRemovedSource
with the level and the minimum. The minimum is 3 through JDK 8, 6 on JDK
9–11, 7 on JDK 12–19, and 8 from JDK 20 or by default. A Maven or Gradle
model source below 8 without a compiler home, explicit `-source`, or
`--release` MUST use the JDK 8 compatibility floor for removed-level
checks alone.

## REQ-6917

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/compilation_diagnostics.rs,
  tests/crates/vlie-analysis-compilation-tests/tests/it/option_diagnostics.rs,
  tests/crates/vlied-tests/tests/it/toolchain_engine.rs,
  tests/diagnostics/java/33-compilation/OptionRemovedSource.java,
  tests/diagnostics/java/33-compilation/OptionRemovedSource_legacy.java,
  tests/diagnostics/java/33-compilation/OptionRemovedTarget_below_source_negative.java]

When `-target` falls below the compiler minimum defined in REQ-6916 and
is at least the source level, Vlie MUST report J33014
OptionRemovedTarget with the target and that minimum. This includes
Maven's `<target>` or `maven.compiler.target` and Gradle's
`targetCompatibility` without `--release`. A source-target conflict
takes precedence.

## REQ-6918

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/option_diagnostics.rs,
  tests/diagnostics/java/33-compilation/ProcessorPathWithProcessorModulePath.java,
  tests/diagnostics/java/33-compilation/ProcessorPathWithProcessorModulePath_one_negative.java]

When a compilation's javac options pass both `-processorpath` or
`--processor-path` and `--processor-module-path`, the compilation MUST
report J33015 ProcessorPathWithProcessorModulePath, because javac 25's
`Arguments.validate` reports
`compiler.err.processorpath.no.processormodulepath` when both locations
are set.

## REQ-6919

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/option_diagnostics.rs,
  tests/diagnostics/java/33-compilation/AddOpensIgnored.java,
  tests/diagnostics/java/33-compilation/AddOpensIgnored_absent_negative.java]

When a compilation's javac options pass `--add-opens`, the compilation
MUST report the warning J33016 AddOpensIgnored, in javac's lint category
`options`, because javac 25's `Arguments.validate` reports
`compiler.warn.addopens.ignored` when the option is set and the
`options` lint is on.

## REQ-6920

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/module_option_diagnostics.rs,
  tests/crates/vlie-analysis-compilation-tests/tests/it/option_diagnostics.rs,
  tests/crates/vlie-analysis-compilation-tests/tests/it/option_precedence.rs,
  tests/diagnostics/java/33-compilation/BadModuleNameForOption.java,
  tests/diagnostics/java/33-compilation/BadModuleNameForOption_all_default.java,
  tests/diagnostics/java/33-compilation/BadModuleNameForOption_type_error_in_a_file.java,
  tests/diagnostics/java/33-compilation/BadNameForOption_empty_item_negative.java,
  tests/diagnostics/java/33-compilation/BadNameForOption_valid_negative.java]

Each name in a compilation's `--add-modules` other than `ALL-SYSTEM` and
`ALL-MODULE-PATH`, and each name in its `--limit-modules`, that isn't
empty and isn't a qualified name of identifiers none of which is a
keyword or a literal MUST be reported as J33017 BadModuleNameForOption
with the option and the name, because javac 25's
`Arguments.validateAddModules` and `validateLimitModules` report
`compiler.err.bad.name.for.option` for a name `SourceVersion.isName`
rejects.

## REQ-6921

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/module_option_diagnostics.rs,
  tests/crates/vlie-analysis-compilation-tests/tests/it/option_diagnostics.rs,
  tests/crates/vlie-analysis-compilation-tests/tests/it/option_precedence.rs,
  tests/diagnostics/java/33-compilation/BadNameForOptionIgnored.java]

Each source module, package and target module of a compilation's
`--add-exports`, and each source and target module of its `--add-reads`,
other than `ALL-UNNAMED`, that isn't a qualified name
`SourceVersion.isName` accepts MUST be reported as the warning J33018
BadNameForOptionIgnored with the option and the name, because javac 25's
`Arguments.validateAddExports` and `validateAddReads` report
`compiler.warn.bad.name.for.option` for it and `Modules` then skips the
entry.

## REQ-6922

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/module_option_diagnostics.rs,
  tests/diagnostics/java/33-compilation/AddExportsWithRelease.java,
  tests/diagnostics/java/33-compilation/AddExportsWithRelease_without_release_negative.java]

When a compilation compiles with `--release` and its `--add-exports`
names a known system module as the exporting module and a valid package,
the compilation MUST report J33019 AddExportsWithRelease with the
module, because javac 25's `Modules.initAddExports` reports
`compiler.err.add.exports.with.release` when access into the system
modules isn't allowed.

## REQ-6923

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/module_option_diagnostics.rs,
  tests/diagnostics/java/33-compilation/AddReadsWithRelease.java]

When a compilation compiles with `--release` and its `--add-reads` names
a known system module as the reading module, the compilation MUST report
J33020 AddReadsWithRelease with the module, because javac 25's
`Modules.initAddReads` reports `compiler.err.add.reads.with.release`
when access into the system modules isn't allowed.

## REQ-6924

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/module_option_diagnostics.rs,
  tests/crates/vlie-jpms-tests/tests/it/module_resolution.rs,
  tests/diagnostics/java/33-compilation/ModuleForOptionNotFound.java,
  tests/diagnostics/java/33-compilation/ModuleForOptionNotFound_module_not_required.java,
  tests/diagnostics/java/33-compilation/ModuleForOptionNotFound_module_not_required_at_release.java,
  tests/diagnostics/java/33-compilation/ModuleForOptionNotFound_module_of_another_compilation.java,
  tests/diagnostics/java/33-compilation/ModuleForOptionNotFound_module_required_negative.java,
  tests/diagnostics/java/33-compilation/ModuleForOptionNotFound_module_the_compilation_compiles_negative.java,
  tests/diagnostics/java/33-compilation/ModuleForOptionNotFound_outside_limit_modules.java,
  tests/diagnostics/java/33-compilation/ModuleForOptionNotFound_within_limit_modules_negative.java,
  tests/diagnostics/java/33-compilation/ModuleNotFound_add_modules.java,
  tests/diagnostics/java/33-compilation/ModuleNotFound_add_modules_negative.java,
  tests/diagnostics/java/33-compilation/ModuleNotFound_limit_modules.java,
  tests/diagnostics/java/33-compilation/ModuleNotFound_limit_modules_negative.java]

Each validly named module that a compilation's `--add-exports` or
`--add-reads` names as its source or a target, other than `ALL-UNNAMED`,
and that the compilation doesn't resolve MUST be reported once per
option as the warning J33021 ModuleForOptionNotFound, in javac's lint
category `options`, because javac 27's `Modules.isKnownModule` and
`initAddReads` report `compiler.warn.module.for.option.not.found` for a
module outside `allModules`. `Modules.setupAllModules` fills that set
with the closure over `requires` of the modules being compiled, or of
the unnamed module's default roots, and of the modules `--add-modules`
names, within `--limit-modules`. A source module not resolved leaves its
entry's targets unread, as javac's does, and is reported in place of
J33019 and J33020.

Each validly named module that a compilation's `--limit-modules` or
`--add-modules` names, and that is none of the system modules, the
modules of the compilation's module path and the named modules the
compilation itself compiles, MUST be reported once for both options as
the error J25001 ModuleNotFound with no position in a file, because
javac 27's `Modules.computeTransitiveClosure` reports
`compiler.err.module.not.found` for it. A workspace module another
compilation compiles is found only through this compilation's module
path. Where a compilation of a named module adds such a module and its
module path lacks it, the module may be one that isn't built yet, and
`--add-modules` MUST NOT report it.

## REQ-6925

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/module_option_diagnostics.rs,
  tests/crates/vlie-analysis-compilation-tests/tests/it/option_diagnostics.rs,
  tests/diagnostics/java/33-compilation/AllModulePathInvalid.java,
  tests/diagnostics/java/33-compilation/AllModulePathInvalid_unfinished_descriptor_negative.java,
  tests/diagnostics/java/33-compilation/AllModulePathInvalid_unnamed_negative.java]

When a compilation's `--add-modules` names `ALL-MODULE-PATH` and the
compilation compiles a named module, because it holds a
`module-info.java` without a syntax error, has a module source path or
patches a module, the compilation MUST report J33022
AllModulePathInvalid, because javac 25's `Modules.checkNoAllModulePath`
reports `compiler.err.addmods.all.module.path.invalid` on each path that
enters a named root module.

## REQ-6926

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/module_option_diagnostics.rs,
  tests/diagnostics/java/33-compilation/PackageClashFromRequiresInUnnamed.java,
  tests/diagnostics/java/33-compilation/PackageClashFromRequiresInUnnamed_automatic.java,
  tests/diagnostics/java/33-compilation/PackageClashFromRequiresInUnnamed_automatic_without_jdk.java,
  tests/diagnostics/java/33-compilation/PackageClashFromRequiresInUnnamed_distinct_negative.java]

When a compilation compiles the unnamed module and two modules it reads,
of the system modules and the module path's modules it resolves, both
export one package to the unnamed module, the compilation MUST report
J33023 PackageClashFromRequiresInUnnamed with the package and the two
modules, because javac 25's `Modules.addVisiblePackages` reports
`compiler.err.package.clash.from.requires.in.unnamed` when a package is
already visible from another module. An automatic module exports every
package it holds. Valid `--add-exports` to `ALL-UNNAMED` contribute
additional visible packages.

## REQ-6927

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/processor_discovery.rs,
  tests/diagnostics/java/33-compilation/PluginNotFound.java,
  tests/diagnostics/java/33-compilation/PluginNotFound_named_plugin.java,
  tests/diagnostics/java/33-compilation/PluginNotFound_named_plugin_negative.java]

When a compilation passes `-Xplugin:` with no processor path and no
processor module path, and every provider of
`com.sun.source.util.Plugin` its class path lists in `META-INF/services`
gives its name in its class file, the compilation MUST report J33024
PluginNotFound for each `-Xplugin:` name no provider gives, because
javac 25's `BasicJavacTask.initPlugins` loads plugins through a service
loader over the class path, starts the ones whose `getName()` a
`-Xplugin:` names, and reports `compiler.err.plugin.not.found` for each
name left. A provider gives its name in its class file when its own
`getName()`, or the nearest superclass's, returns one string constant
and does nothing else; a provider whose name only running it tells could
answer to any name, so then nothing is reported.

## REQ-6930

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- elaborates: [REQ-1481]
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/jdk.rs,
  tests/crates/vlie-project-tests/tests/it/sync_dispatch_contracts/jdk_sync.rs]

When `vlie sync` runs a build's compile with capture on (REQ-6951), it
MUST record every diagnostic the build's javac reports in that compile,
with its key, its level, its file, line, column and character position
where it has one, javac's message, and the annotation processor whose
call reported it, in `.vlie/captured.json` by the build module whose
compilation reported it, because a processor's `Messager` and `Filer`
diagnostics exist only while the processor runs, which only the build
does, using the JDK the build runs on (a `JAVA_HOME` with a javac, else
the JDK of the `java` on the path as that `java` gives it in the build
root, else the JDK of the `javac` on the path, so a version manager's
shim never stands for a JDK) and naming each discovery step that failed
when it finds none: javac's `JavacMessager.printMessage` reports
`proc.messager` at the tree `JavacElements.getTreeAndTopLevel` finds,
and `JavacProcessingEnvironment.callProcessor` is the frame below the
processor on the stack.

## REQ-6931

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-6930]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/external_diagnostics.rs]

A captured diagnostic with a position MUST be reported only while its
file's text hashes to the hash the sync recorded for it, through a query
that reads the outside-diagnostics input and the file's text, because a
position computed against an older text points at the wrong code, and
Salsa then drops the entry on the edit that changes the text.

## REQ-6932

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-6930]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/captured_diagnostics.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/java/33-compilation]

Each captured `proc.messager` diagnostic MUST be reported as J33025
ProcessorError when javac reported it as an error and as J33026
ProcessorWarning otherwise, with javac's message, the processor and the
sync that captured it, at its position or, with none, as a diagnostic of
its compilation, because javac 25's `JavacMessager` reports
`compiler.err.proc.messager` for `Kind.ERROR` and
`compiler.warn.proc.messager` for a warning or a mandatory warning.

## REQ-6933

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-6930]
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

A captured diagnostic line MUST be dropped where it enters unless its
key is javac's `compiler.err.`, `compiler.warn.`, or `compiler.note.`
followed by lowercase words, its level is one javac uses, its file lies
inside the synced project with a line inside the file's text, and its
processor is a binary name, because the capture is the output of a
build's code and must be validated as untrusted input at the trust
boundary. A kept line's message MUST be truncated to 4096 characters
with control characters removed.

## REQ-6934

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-6930]
- tests: [tests/diagnostics/java/33-compilation,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

Each captured diagnostic of a key only a running processor produces,
`proc.file.create.last.round`, `proc.file.reopening`,
`proc.illegal.file.name`, `proc.suspicious.class.name`,
`proc.type.recreate`, `proc.unclosed.type.files`,
`proc.duplicate.option.name`, `proc.duplicate.supported.annotation` and
`proc.use.implicit`, MUST be reported under its code, J33027 to J33035,
because javac 25's `JavacFiler`, `ProcessorState` and
`JavaCompiler.reportDeferredDiagnostics` report these only while or
after a processor runs. A captured key a live check of Vlie owns reaches
no code, because a live finding is current where a captured one may be
stale.

## REQ-6935

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-1481]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/processor_discovery.rs,
  tests/diagnostics/java/33-compilation/ProcessorWrongType.java]

When a compilation requests annotation processing with no processor path
and no processor module path, and the first processor it names with
`-processor` is a class on the class path none of whose supertypes, read
from the class files, is `javax.annotation.processing.Processor`, the
compilation MUST report J33036 ProcessorWrongType with the class's name,
because javac 25's
`JavacProcessingEnvironment.NameProcessIterator.getNextProcessor` casts
the instance it loads to `Processor` and reports
`compiler.err.proc.processor.wrong.type` on the `ClassCastException`.

## REQ-6936

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-1481]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/processor_discovery.rs,
  tests/diagnostics/java/33-compilation/ProcessorCantInstantiate.java,
  tests/diagnostics/java/33-compilation/ProcessorCantInstantiate_public_negative.java]

When a compilation requests annotation processing with no processor path
and no processor module path, and the first processor named by
`-processor` resolves to a class on the class path that implements
`javax.annotation.processing.Processor` but is not a public, concrete
class with a public no-argument constructor, the compilation MUST report
J33037 ProcessorCantInstantiate with the class's name, because javac
25's `NameProcessIterator.getNextProcessor` calls
`getConstructor().newInstance()` and reports
`compiler.err.proc.processor.cant.instantiate` on the resulting
exception.

## REQ-6937

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-1481]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/processor_discovery.rs,
  tests/diagnostics/java/33-compilation/ProcOnlyWithoutProcessors.java]

When a compilation passes `-proc:only` with no processor path and no
processor module path, and no processor loads — because none is named
with `-processor` or listed on the class path, or the first named
processor fails to load because it does not implement
`javax.annotation.processing.Processor` or is not a public, concrete
class with a public no-argument constructor — the compilation MUST
report the warning J33038 ProcOnlyWithoutProcessors, because javac 25's
`JavaCompiler.processAnnotations` reports
`compiler.warn.proc.proc-only.requested.no.procs` when `-proc:only` is
set and no processor is available.

## REQ-6938

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- elaborates: [REQ-6930]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/captured_diagnostics.rs,
  tests/crates/vlie-analysis-compilation-tests/tests/it/compilation_diagnostics.rs,
  tests/crates/vlie-analysis-compilation-tests/tests/it/processor_discovery.rs,
  tests/diagnostics/java/33-compilation/ProcessorIncompatibleSourceVersion.java,
  tests/diagnostics/java/33-compilation/ProcessorIncompatibleSourceVersion_latest_negative.java,
  tests/diagnostics/java/33-compilation/ProcessorIncompatibleSourceVersion_overridden_negative.java]

Each captured diagnostic of `proc.processor.incompatible.source.version`
(J33039), `proc.redundant.types.with.wildcard` (J33040),
`proc.malformed.supported.string` (J33041),
`proc.unmatched.processor.options` (J33042), or
`proc.annotations.without.processors` (J33043) MUST be reported under
its corresponding code unless the compilation's live check decided the
same code for the same processor (or for the compilation where the code
names no processor), because javac 25's `ProcessorState` and
`JavacProcessingEnvironment` decide them from what a processor's
`getSupported*` and `process` methods return — which class-file
inspection alone can determine only for a processor that inherits
`AbstractProcessor`'s methods and that javac is guaranteed to initialize
or invoke — and a live answer is current where a capture may be stale.

## REQ-6940

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/diagnostics/java/33-compilation/ProcessorIncompatibleSourceVersion.java,
  tests/diagnostics/java/33-compilation/ProcessorIncompatibleSourceVersion_latest_negative.java,
  tests/diagnostics/java/33-compilation/ProcessorIncompatibleSourceVersion_overridden_negative.java]

When a compilation runs annotation processing with processors from its
class path, and a processor javac certainly initializes inherits
`AbstractProcessor.getSupportedSourceVersion`, the compilation MUST
report the warning J33039 ProcessorIncompatibleSourceVersion when the
processor class's own `@SupportedSourceVersion`, or `RELEASE_6` where it
carries none, is older than the compilation's source level, because
javac 25's `ProcessorState.checkSourceVersionCompatibility` reports
`compiler.warn.proc.processor.incompatible.source.version` for every
processor it initializes, and `AbstractProcessor` reads the annotation
of `getClass()`, which isn't `@Inherited`. javac initializes the first
processor in every case, and a later one certainly only when no earlier
one supports an annotation type that can match, because what an earlier
one claims depends on what its `process` returns
(`discoverAndRunProcs`).

## REQ-6941

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/processor_discovery.rs,
  tests/diagnostics/java/33-compilation/ProcessorRedundantTypesWithWildcard.java,
  tests/diagnostics/java/33-compilation/ProcessorRedundantTypesWithWildcard_alone_negative.java]

When a compilation runs annotation processing with processors from its
class path, and a processor that javac certainly initializes (the first
processor in every case, and any later processor only when no earlier
processor supports an annotation type that can match) inherits
`AbstractProcessor.getSupportedAnnotationTypes` and its class's
`@SupportedAnnotationTypes` holds `*` beside any other string, counted
after `AbstractProcessor` strips module prefixes at a source level of 8
or lower, the compilation MUST report the warning J33040
ProcessorRedundantTypesWithWildcard in javac's lint category
`processing`, because javac 25's `ProcessorState` constructor reports
`compiler.warn.proc.redundant.types.with.wildcard` when its patterns
hold the all-matching one and another, and every other string maps to a
pattern of its own or to the one no-match pattern.

## REQ-6942

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/annotation_processor_contract.rs,
  tests/crates/vlie-analysis-compilation-tests/tests/it/processor_discovery.rs,
  tests/diagnostics/java/33-compilation/ProcessorMalformedSupportedString.java,
  tests/diagnostics/java/33-compilation/ProcessorMalformedSupportedString_valid_negative.java]

When a compilation runs annotation processing with processors from its
class path, for each string of the `@SupportedAnnotationTypes` of a
processor that javac certainly initializes (the first processor in every
case, and any later processor only when no earlier processor supports an
annotation type that can match) that inherits
`AbstractProcessor.getSupportedAnnotationTypes`, the compilation MUST
report the warning J33041 ProcessorMalformedSupportedString in javac's
lint category `processing` when the string is not `*` and its module
part before a `/` is not a valid name or its remaining part is not a
valid import string (dot-separated identifiers with an optional final
`.*`), because javac 25's
`JavacProcessingEnvironment.importStringToPattern` checks
`SourceVersion.isName` for the module and
`MatchingUtils.isValidImportString` for the rest and reports
`compiler.warn.proc.malformed.supported.string` through
`warnAndNoMatches`.

## REQ-6943

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/annotation_processor_contract.rs,
  tests/crates/vlie-analysis-compilation-tests/tests/it/processor_discovery.rs,
  tests/diagnostics/java/33-compilation/ProcessorUnmatchedOptions.java,
  tests/diagnostics/java/33-compilation/ProcessorUnmatchedOptions_supported_negative.java]

When a compilation that runs annotation processing with processors from
its class path passes `-A` options, and every option either is supported
by no processor it discovers or is supported by its first processor
while that processor supports `*`, with each processor's options read
from its class's `@SupportedOptions` where it inherits
`AbstractProcessor.getSupportedOptions`, the compilation MUST report the
warning J33042 ProcessorUnmatchedOptions with the options no processor
supports, because javac 25's `warnIfUnmatchedOptions` reports
`compiler.warn.proc.unmatched.processor.options` for the `-A` keys no
processor it called removed, an option no processor supports is never
removed, and a first processor supporting `*` is always called. Where an
option depends on whether javac calls a later processor, which an
earlier processor's `process` decides, the live check gives no answer
and any captured `proc.unmatched.processor.options` diagnostic from the
build remains reported instead.

## REQ-6944

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/processor_discovery.rs,
  tests/diagnostics/java/33-compilation/ProcClassNamesWithoutProcessing.java,
  tests/diagnostics/java/33-compilation/ProcClassNamesWithoutProcessing_proc_none.java]

When a compilation's javac arguments give class names as operands, and
the compilation runs no annotation processing because it passes
`-proc:none`, requests no processing explicitly, or finds no processor
in the `META-INF/services` entries and class files of its processor path
(when `-processorpath` or `--processor-path` is passed) or its class
path (otherwise), the compilation MUST report J33044
ProcClassNamesWithoutProcessing with the names, because javac 25's
`JavaCompiler.processAnnotations` reports
`compiler.err.proc.no.explicit.annotation.processing.requested` whenever
`processAnnotations` is false and `classnames` is not empty. A
compilation whose processors come from a processor module path, or from
a processor path with an entry the workspace did not read, gives no
answer.

## REQ-6945

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/processor_discovery.rs,
  tests/diagnostics/java/33-compilation/ProcCantFindClass.java,
  tests/diagnostics/java/33-compilation/ProcCantFindClass_dollar_negative.java,
  tests/diagnostics/java/33-compilation/ProcCantFindClass_existing_negative.java]

When a compilation runs annotation processing with processors from its
class path and is given, without `-XDprocess.packages`, a class name
operand with no module prefix for which no class exists in the workspace
or on the class path, by its binary name or by a canonical name whose
leading segments name a top-level class, the compilation MUST report
J33045 ProcCantFindClass with the name, because javac 25's
`JavaCompiler.processAnnotations` resolves each name with
`resolveBinaryNameOrIdent`, which falls back to attributing it as a
package name, and reports `compiler.err.proc.cant.find.class` for a name
that resolves to no class while packages aren't processed. A name with a
module prefix is left alone, because the model records no module to look
it up in.

## REQ-6946

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/processor_discovery.rs,
  tests/diagnostics/java/33-compilation/ProcPackageDoesNotExist.java,
  tests/diagnostics/java/33-compilation/ProcPackageDoesNotExist_dollar_negative.java,
  tests/diagnostics/java/33-compilation/ProcPackageDoesNotExist_existing_negative.java]

When a compilation runs annotation processing with processors from its
class path and is given, under `-XDprocess.packages`, a name operand
with no module prefix that names no class and no package holding a type
in the workspace or on the class path, the compilation MUST report the
warning J33046 ProcPackageDoesNotExist with the name, because javac 25's
`JavaCompiler.processAnnotations` completes the package symbol
`resolveBinaryNameOrIdent` gives for it and reports
`compiler.warn.proc.package.does.not.exist` when the package doesn't
exist, which `ClassFinder` decides by whether it or a subpackage holds a
class.

## REQ-6947

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-9720]
- tests: [tests/diagnostics/java/33-compilation,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

For each class file the last sync recorded as generated by an annotation
processor of a compilation in a round other than the last, the
compilation MUST report J33047 GeneratedClassFileUnreadable with the
class's name and the reason, and with no source position, when Vlie's
class-file reader finds a reason javac's `ClassReader` rejects the file
(such as an interface with a class file version older than 52.0 that
contains a method body), because javac 25's
`JavacProcessingEnvironment.Round` enters each generated class file as a
root of the next round and `findAnnotationsPresent` completes it,
causing `ClassReader` to report `compiler.err.cant.access` with
`compiler.misc.bad.class.file.header` and no source position.

## REQ-6948

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-9720]
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

`vlie sync` MUST record as each compilation's javac arguments the
arguments the build hands javac: for Maven's compiler plugin, its
`<compilerArgs>`, `-target` from `<target>` or `maven.compiler.target`
when no release is set, `-processorpath` for
`<annotationProcessorPaths>`, `-processor` for `<annotationProcessors>`,
and `-proc:` for `<proc>`, as `plexus-compiler-javac`'s
`JavacCompiler.buildCompilerArguments` passes them; for Gradle's
`JavaCompile`, its `compilerArgs`, `-target` from `targetCompatibility`
when no release is set, and `-proc:none` for an empty annotation
processor path or `-processorpath` with it, as Gradle's
`JavaCompilerArgumentsBuilder` passes them; and for a class name among
`<compilerArgs>` or `compilerArgs`, only those of a compile that runs
javac's command line—Maven's with `<fork>true</fork>` and Gradle's with
`options.fork` and a `forkOptions.executable`—which the sync records for
the compilation as `java_compiler_command_line`, because javac's
compiler interface, which an in-process or worker compile uses, rejects
a class name among its options.

## REQ-6949

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-6930]
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

The capture of a sync's compile MUST record, for each compilation, every
class file its annotation processors created through their `Filer` in a
round other than the last, by binary name and absolute path, and
validate each captured entry on ingestion to ensure the name is a valid
binary name and the path refers to an existing `.class` file inside the
project, because javac 25's `JavacFiler.getGeneratedClasses` holds a
round's class files until the next `Round` enters them as roots while
one created in the last round (which `JavacFiler` warns about with
`compiler.warn.proc.file.create.last.round`) is never read, and
build-emitted capture lines are untrusted input that must be checked at
the ingestion boundary.

## REQ-6950

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-6930]
- tests:
  [tests/crates/vlie-project-tests/tests/it/sync_core_api/contracts/capture_collect.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/capture_collection.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/contracts/capture_exchange.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/contracts/capture_kit.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/capture_kit.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/contracts/capture_tests.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

A sync with capture on whose compile ran without the capture MUST state
why, in `.vlie/captured.json`, in `vlie sync`'s output and in the
language server's log: the capture plugin couldn't be built, or it
turned itself off on a javac whose internals it couldn't reach, with
what it caught, or that capture was turned back on over a build that
compiled nothing, because a capture that quietly holds nothing reads as
a build whose javac reported nothing.

## REQ-6951

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-6930]
- tests:
  [tests/crates/vlie-project-tests/tests/it/sync_core_api/capture_policy.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/contracts/capture_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/compiler_tests.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/contracts/compilations.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/contracts/lifecycle.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/lifecycle_tests.rs,
  crates/workspace/vlie-sync-core/src/capture.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/contracts/capture_kit.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/capture_kit.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle.rs,
  crates/workspace/vlie-sync-core/src/options.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/contracts/run.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/run_contract.rs,
  tests/crates/vlie-project-tests/tests/it/capture_mode.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_workspace_settings.rs,
  tests/crates/vlie-tests/tests/it/sync_cli.rs]

A sync MUST take its capture policy apart from the model it imports:
`vlie sync --capture <on|off>` and the editor setting
`vlie.captureBuildDiagnostics` choose whether the sync captures the
diagnostics the build's javac reports, `on` being the default. A sync
with capture off MUST build no capture plugin, wrap no compile with one,
and produce the model a capturing sync produces, because the compile
that yields generated sources and processor output is the build's own
and the capture only observes it. It MUST replace the earlier
`.vlie/captured.json` with a record that says capture was turned off, so
an earlier sync's diagnostics are not presented as current, and that
record MUST be distinguishable from the failure REQ-6950 describes: the
sync reports no capture failure for it, and states that capture is off,
in `vlie sync`'s output and, at `Info`, in the language server's log. A
sync with capture on that compiles nothing MUST replace such a record
with one that names the failure and how to capture, and the sync
`vlie check` starts MUST keep the last sync's capture mode. Capture off
MUST NOT change what authorizes the build: an untrusted workspace's sync
is refused as REQ-0756 requires. A model import is the same request only
when its capture policy is, so a sync with one policy never takes the
result of a sync with the other.

## REQ-6952

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-1481]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/processor_discovery.rs,
  tests/crates/vlie-analysis-compilation-tests/tests/it/annotation_processor_contract.rs,
  tests/crates/vlie-test-mocks-tests/tests/it/ports.rs,
  tests/diagnostics/java/33-compilation/ProcessorBadConfigFile.java,
  tests/diagnostics/java/33-compilation/ProcessorBadConfigFile_abstract.java,
  tests/diagnostics/java/33-compilation/ProcessorBadConfigFile_no_public_constructor.java]

When a compilation requests annotation processing with no processor
path, no processor module path and no `-processor` option, and the first
class its class path's
`META-INF/services/javax.annotation.processing.Processor` entries list
is a class on the class path that, read from the class files, isn't a
subtype of `javax.annotation.processing.Processor`, has no public
constructor that takes no argument, or isn't a public concrete class,
the compilation MUST report J33053 ProcessorBadConfigFile with the
class's name and the reason, and no other processing finding, because
javac 25's `JavacProcessingEnvironment.ServiceIterator` reports the
`ServiceConfigurationError` that `ServiceLoader` throws for it as
`compiler.err.proc.bad.config.file` and aborts the compilation.

## REQ-6954

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-1481]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/option_diagnostics.rs,
  tests/crates/vlie-analysis-compilation-tests/tests/it/option_precedence.rs,
  tests/diagnostics/java/33-compilation/OptionRemovedTarget_below_source_negative.java,
  tests/diagnostics/java/33-compilation/SourceTargetConflict.java,
  tests/diagnostics/java/33-compilation/SourceTargetConflict_target_at_source_negative.java]

When a compilation without a `--release` level passes a `-target` whose
release is below its source level, its `-source` or else the level the
project model gives it, and that source level is 8 or newer, the
compilation MUST report J33054 SourceTargetConflict with the source
level and the target, and none of the option and level checks javac
makes after it, because javac 25's `Arguments.validate` reports
`compiler.err.source.target.conflict` when the target is below the
source's `Source.requiredTarget` and returns false, so javac validates
nothing more and compiles nothing.

## REQ-6956

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/module_option_diagnostics.rs,
  tests/crates/vlie-analysis-compilation-tests/tests/it/option_groups.rs,
  tests/crates/vlie-analysis-compilation-tests/tests/it/option_precedence.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/crates/vlied-tests/tests/it/toolchain_engine.rs]

Each compilation-level check of a build module, the option checks, the
level checks, processor discovery, what each processor supports, the
class names given as operands and the `-Xplugin:` check, MUST read the
javac options of the compilation it checks, its own where the project
model records arguments for that compilation and its build module's
otherwise, with the module reporting a finding two of its compilations
make once, because javac 25 checks each compile task's own arguments in
`Arguments.validate` and `JavacProcessingEnvironment`, and a Gradle
source set's compile task passes arguments of its own, as a `test` task
with a `-processorpath` its `main` task doesn't pass. A project-model
module without recorded arguments MUST be a build module with empty
options, so its compilations keep their own level, compiler, and build
descriptor. Checks MUST distinguish compilations with the same arguments
when their language levels, compiler versions, or compiler pinning
differ.

## REQ-6958

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-1481]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/processor_discovery.rs,
  tests/diagnostics/java/33-compilation/PluginNotFound.java,
  tests/diagnostics/java/33-compilation/PluginNotFound_named_plugin.java,
  tests/diagnostics/java/33-compilation/PluginNotFound_named_plugin_negative.java]

When a compilation passes `-processorpath` or `--processor-path` and no
processor module path, and the workspace read every entry of that path,
Vlie's plugin and annotation-processor discovery and loading checks
(J33024 PluginNotFound, J33036 ProcessorWrongType, J33037
ProcessorCantInstantiate, J33038 ProcOnlyWithoutProcessors, J33044
ProcClassNamesWithoutProcessing, and J33053 ProcessorBadConfigFile) MUST
resolve processors and plugins from the `META-INF/services` entries and
class files of the processor path's entries in order, and never from the
class path, resolving a processor's supertypes first from the platform's
classes and then from the processor path, and reporting nothing when any
processor-path entry was not read (such as an output produced by the
build itself). javac 25's
`JavacProcessingEnvironment.initProcessorLoader` loads processors, and
`getServiceLoader` loads plugins for `BasicJavacTask.initPlugins`, from
the processor path's class loader when the path is set and from the
class path's otherwise, and that loader's parent (javac's own) serves
the platform's classes first (`BaseFileManager.getClassLoader`): with a
service entry naming a non-processor on each path, javac 25.0.5 reports
`compiler.err.proc.bad.config.file` for the class path's entry without
`-processorpath` and for the processor path's entry with it.

## REQ-6960

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-1481]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/option_diagnostics.rs]

Vlie MUST report J33055 once for each element of a compilation's
`--module-path`, `--patch-module`, `-processorpath`, `-sourcepath` or
boot class path that doesn't exist, under `-Xlint:path` or `-Xlint:all`
without `-Xlint:-path`, because javac 25's file manager warns
`path.element.not.found` for each one there, and junit's
`--patch-module` names its empty `build/classes/kotlin/main`, which
`-Werror` then fails.

## REQ-6962

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-6924]
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

A Gradle compilation that compiles a `module-info.java` and whose javac
arguments name no `--module-path` MUST be analyzed with the module path
Gradle passes javac: each entry of its class path that holds a
`module-info.class` or whose manifest gives an `Automatic-Module-Name`,
in class path order, because Gradle's `JavaCompile` infers that module
path when it runs javac, and junit-framework's
`--add-modules de.siegmar.fastcsv` names a module only that path holds.

## REQ-6964

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-6924]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/module_observability.rs,
  tests/crates/vlie-jpms-tests/tests/it/module_observability.rs]

A `requires`, an `import module` or the target of a qualified `exports`
or `opens` MUST find a module of the workspace only when the build
module whose descriptor names it declares that module or depends on the
build module that does, directly or through another, and every module
when the project model states no dependencies for it, and a module of
the class path only when an archive the compilation's own class path
lists holds it, because javac compiling a build module sees the modules
it compiles and those its build puts on the module path, which holds the
build module's dependencies and never its dependents: mockito-core's
`exports org.mockito.internal.util to org.mockito.junit.jupiter` names a
module of a build module that depends on mockito-core, whose build
output the workspace's classpath pools, and javac 25 reports
`compiler.warn.module.not.found` there.

## REQ-6966

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- elaborates: [REQ-6960]
- tests: [crates/frontend/vlie-binary-archives/src/automatic_module.rs,
  crates/frontend/vlie-binary-archives/src/jar.rs]

Under `-Xlint:path` or `-Xlint:all` without `-Xlint:-path`, Vlie MUST
report J33055 once for each missing local path named by a manifest
`Class-Path` attribute of an archive on a compilation's class path.
Resolve the file URI references against that archive's directory,
including decoded percent escapes, recursively following the entries
that do exist in order and skipping any entry the class path already
holds—because javac 25's `FSInfo.getJarClassPath` adds those manifest
entries to the class path and its `Locations` warns
`path.element.not.found` for any missing local entry (for example,
spring-jdbc's c3p0 JAR names `mchange-commons-java-0.2.15.jar` beside
it, which the Gradle cache does not hold, causing spring's
`-Xlint:path -Werror` build to fail javac).

## REQ-6968

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/class_file_annotations.rs,
  tests/crates/vlie-analysis-compilation-tests/tests/it/compiled_class_diagnostics.rs,
  tests/crates/vlie-analysis-compilation-tests/tests/it/source_class_notes.rs,
  tests/crates/vlie-analysis-compilation-tests/tests/it/class_file_findings.rs,
  tests/crates/vlie-analysis-compilation-tests/tests/it/class_files_by_compilation.rs,
  tests/diagnostics/java/33-compilation/UnknownEnumConstant.java,
  tests/diagnostics/java/33-compilation/UnknownEnumConstantReason.java,
  tests/diagnostics/java/33-compilation/UnknownEnumConstantReason_another_compilation.java,
  tests/diagnostics/java/33-compilation/UnknownEnumConstantReason_another_compilation_array_default.java,
  tests/diagnostics/java/33-compilation/UnknownEnumConstantReason_another_compilation_empty_array_default_negative.java,
  tests/diagnostics/java/33-compilation/UnknownEnumConstantReason_another_compilation_qualified_annotation.java,
  tests/diagnostics/java/33-compilation/UnknownEnumConstantReason_another_compilation_single_static_import.java,
  tests/diagnostics/java/33-compilation/UnknownEnumConstantReason_enum_with_a_dollar_negative.java,
  tests/diagnostics/java/33-compilation/UnknownEnumConstantReason_javac27_classfile_lint.java,
  tests/diagnostics/java/33-compilation/UnknownEnumConstantReason_javac27_negative.java,
  tests/diagnostics/kotlin/15-annotations/JavaReadsKotlinClassFileWithSourceRetentionAlias_negative.kt]

For each enum constant that an annotation in a class file a
compilation's analysis completes names, Vlie MUST report, as a
diagnostic of that compilation with no source position, J33056
UnknownEnumConstantReason (`unknown.enum.constant.reason`) when the
compilation holds no class for the enum and it is the compilation's
first look for that class, and J33057 UnknownEnumConstant
(`unknown.enum.constant`) at every later look for the same missing class
and for a constant the enum class the compilation finds doesn't declare,
because javac 25's `ClassReader` looks each constant up as it completes
the class file's annotations, logs why the first look for a missing
class fails, and marks the class missing for the rest of the
compilation. From javac 27 on, both are warnings of the lint category
`classfile`, so Vlie MUST report them in a compilation by javac 27 or
newer only where that category is on.

A compilation whose class path holds spotbugs' `NonNull.class`,
annotated `@Nonnull(when = When.ALWAYS)`, but not jsr305's
`javax.annotation.meta.When` gets the J33056 warning javac gives, and
one more `When` constant gets J33057.

## REQ-6970

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/option_diagnostics.rs,
  tests/crates/vlie-compiler-options-tests/tests/javac_options.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/model.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_model_discovery.rs,
  tests/diagnostics/java/33-compilation/OutputDirRequiredWithModule.java,
  tests/diagnostics/java/33-compilation/OutputDirRequiredWithModule_no_source_path.java,
  tests/diagnostics/java/33-compilation/OutputDirRequiredWithModule_rejected_source_path.java,
  tests/diagnostics/java/33-compilation/OutputDirRequiredWithModule_with_output_negative.java]

When javac options pass `-m` or `--module` and the class output location
is known to be absent, the compilation MUST report J33064
OutputDirRequiredWithModule before checking the module source path or
looking up the named modules, matching javac's `Arguments.validate`.
Rejected option values do not suppress this check. An empty `-d` operand
specifies the working directory. When the model cannot state the output
location, the check MUST remain silent.

## REQ-9473

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-compilation-tests/tests/it/class_file_closure.rs,
  tests/crates/vlie-analysis-compilation-tests/tests/it/class_file_findings.rs,
  tests/crates/vlie-analysis-compilation-tests/tests/it/class_files_by_compilation.rs,
  tests/crates/vlie-analysis-compilation-tests/tests/it/completed_class_file_accumulator.rs,
  tests/diagnostics/java/33-compilation/ClassFileBigMajorVersion.java,
  tests/diagnostics/java/33-compilation/ClassFileBigMajorVersion_annotation_interface.java,
  tests/diagnostics/java/33-compilation/ClassFileBigMajorVersion_enclosing_class.java,
  tests/diagnostics/java/33-compilation/ClassFileBigMajorVersion_package_import_on_demand_negative.java,
  tests/diagnostics/java/33-compilation/ClassFileBigMajorVersion_type_import_on_demand.java,
  tests/diagnostics/java/33-compilation/ClassFileBigMajorVersion_type_parameter_bound.java,
  tests/diagnostics/java/33-compilation/ClassFileBigMajorVersion_type_parameter_name_negative.java]

For each class file a compilation's analysis completes, Vlie MUST report
once, as a compilation-level diagnostic with no source position, each
warning `javac`'s `ClassReader` emits while reading that class file:

- J33048 ClassFileBigMajorVersion (`big.major.version`) for the major
  version one past the newest normal major version the compilation's
  compiling Java Development Kit (JDK) reads—specifically major version
  `N + 45` for a JDK of feature version `N`, without the preview minor
  version;
- J33049 ClassFileFutureAttribute (`future.attr`, in the `classfile`
  lint category) for each attribute name that the class file's version
  does not define; and
- J33050 ClassFileInvalidUtf8 (`invalid.utf8.in.classfile`) for a
  constant-pool string that is not valid modified UTF-8 in a compilation
  below source level 22 (at source level 22 and above, `javac` rejects
  the class file instead).

The compiling JDK is the toolchain JDK the build uses to compile the
compilation, or else the JDK Vlie detects (where a JDK of feature
version `N` reads major versions up to `N + 44`, plus `N + 45` without
the preview minor version); all other class-file diagnostic rules follow
`javac` 25. `javac` reads each class file once per compilation when
completing the class and logs these warnings without a source position.
