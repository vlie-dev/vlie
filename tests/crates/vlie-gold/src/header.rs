// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `//!` header a diagnostics fixture opens with (ADR-0401, ADR-0407).
//!
//! A person writes the header and regeneration never touches it, so it is a
//! statement in a fixture that Vlie's own output can't overwrite (REQ-9403,
//! REQ-9405). The header is the run of lines starting with `//!` at the very
//! top of the fixture, before any source or file marker; each line is
//! `//! <key>: <value>`:
//!
//! - `expect: none` states that the fixture expects no diagnostic. Expected
//!   diagnostics are annotations beside their lines (`crate::annotations`).
//! - `at:` lists a diagnostic no line can carry an annotation for, as
//!   `<code>@<line>:<column>`, separated by commas or spaces, where the
//!   position is the one-based start of its range in the whole fixture.
//! - `tests:` names a code and the condition of its rule the fixture targets
//!   without expecting the diagnostic, as `J05002 same-name-in-different-bodies`
//!   on a near miss. A fixture that expects the diagnostic names its condition
//!   in the annotation instead.
//! - `cst:` selects `full`, `diet`, or `both` CSTs with parser diagnostics.
//! - `release:` sets the Java release, such as `17`.
//! - `language-version:` sets the Kotlin language version, such as `2.1`.
//! - `api-version:` sets the Kotlin API version, such as `2.0` (defaults to
//!   the language version when omitted).
//! - `kotlin-compiler:` names the kotlinc release that builds the fixture,
//!   such as `2.4.20`, whose verdict it then records. A fixture without it has
//!   an unknown compiler version.
//! - `options:` accepts Kotlin `-XXLanguage:+Feature` and `-XXLanguage:-Feature`
//!   switches for features in [`vlie_core::KOTLIN_FEATURES`], their opt-in
//!   flags, `-Wextra`, which turns on the Kotlin warnings kotlinc reports
//!   only under it, and `-Xuse-fir-experimental-checkers`, which turns on the
//!   warnings only kotlinc's experimental checkers report, and
//!   `-Xreturn-value-checker=`, under which kotlinc accepts `val _`.
//! - `kotlin-module-name:` sets the Kotlin JVM module name and enables a
//!   recorded javac verdict against the compiled Kotlin sources in a Java fixture.
//! - `preview: true` compiles the fixture's Java with `--enable-preview`.
//! - `verdict:` holds the reference compiler's recorded verdict, written by
//!   `cargo xtask verdict` in the grammar of [`vlie_fixtures::Verdict`].
//! - `types: recorded` requires the compiler type sidecar beside the fixture.
//! - `from:` names the upstream test a reduced fixture came from.
//! - `varies:` states what a second fixture for one condition varies when its
//!   other `//!` headers, file layout or name suffix do not already show it.
//! - `xlint:` turns on javac lint categories, separated by commas or spaces,
//!   such as `unchecked`: the harness's compiler options and the verdict's
//!   javac both take `-Xlint:<category>`, so the warnings in them that are
//!   off by default are reported as a build's options turn them on
//!   (ADR-0394, ADR-0670). A hidden `-XD` option among them and `-Xdoclint`
//!   are passed as themselves. `options:` takes `-Xlint` and `-Xlint:` words
//!   for any other setting, such as `-Xlint:none` or `-Xlint:-dep-ann`.
//! - `class-output: none` omits the verdict's automatic `-d` and the
//!   corresponding default output location for `-m` in the harness.
//! - `module-source-path: none` compiles a fixture that holds a
//!   `module-info.java` below a directory without a module source path: the
//!   verdict passes every file to one javac run in its single-module mode,
//!   and the harness places no file in a module source path's directory, so
//!   two such descriptors are two modules of one compilation.
//! - `options:` passes javac's options that a fixture can't state with
//!   another key, `VALUE_OPTIONS` with their values, `-Werror`, `-nowarn`,
//!   `-deprecation`, `-warnunchecked` and the
//!   options of `OWN_WORD_OPTIONS`, such as `-Xbootclasspath:`, `-Xdiags:`
//!   and the hidden `-XD` ones, to the verdict's javac and to the harness's
//!   compiler options (ADR-0535, ADR-0545, ADR-0549, ADR-0550, ADR-0586,
//!   ADR-0590), and the class names javac takes as operands (ADR-0606).
//! - `source:` sets the Java source level, such as `8`, compiled with
//!   `-source` and `-target` and no `--release`; it excludes `release:`.
//! - `module-options:` names a build module, as a `// MODULE:` line names
//!   it, and the javac options its compilation takes besides `options:`, in
//!   `options:`'s grammar, so a fixture whose files each name a build module
//!   holds one compilation per module, each with its own options; the
//!   verdict compiles each module apart, with its options. It also takes
//!   `-sourcepath`, a directory such as `sourcepath/app` that the module
//!   reads in place of `sourcepath/`.
//! - `test-modules:` names the build modules, as `// MODULE:` lines name
//!   them and separated by commas or spaces, whose compilation compiles
//!   tests, as a project model marks a `test` source set: the harness gives
//!   each build module of the fixture a compilation of its own and marks
//!   these. The verdict compiles them as it does any other build module, so
//!   every file states its build module and its dependencies, and neither
//!   `module-source-path: none` nor a `patcharchive/` file joins the header.
//! - `no-stdlib-modules:` names the build modules, as `// MODULE:` lines name
//!   them and separated by commas or spaces, whose compilation sees no
//!   classpath archives (an empty `archives` list), modeling a common source
//!   set compiled without `kotlin-stdlib` beside a refining platform
//!   compilation that sees the full classpath.
//! - `kotlin-output:` names a build module and a fixture classpath JAR
//!   to record as one of its Kotlin compiler outputs.
//! - `processors:` names the bundled processor plugins whose processor the
//!   fixture's compilation runs, such as `lombok`: the harness enables each,
//!   and the verdict's javac runs the processor from the archive
//!   `tests/oracle/reference.toml` pins (ADR-0686).
//! - `workspace-classpath:` hides part of the class path from Vlie alone:
//!   `incomplete` marks it as known to lack entries, `no-jdk` leaves out the
//!   JDK, and `no-stdlib` the Kotlin standard library.
//! - `compilation:` lists the codes the fixture's compilation reports as a
//!   whole, with no position, separated by commas or spaces (ADR-0545).
//! - `enable:` lists the codes of configurable diagnostics that are off by
//!   default and that no javac lint category switches, separated by commas or
//!   spaces, such as `J50002`: the harness turns each on through the
//!   configuration at its own level, as a `.vlie.toml` rule naming it does.
//! - `disable:` lists configurable diagnostics to turn off through the
//!   per-rule configuration, such as `K46001`.
//! - `lint-exclude:` lists the globs of `[lint].exclude`, separated by
//!   spaces, such as `src/test/**`, matched against the paths of the
//!   fixture's file markers.
//! - `lint-override:` is one `[[lint.overrides]]` entry, and a fixture can
//!   state several, in order: a glob, then what it sets for the files it
//!   selects, as `<name>=<level>` words. A name is a code, a theme slug or a
//!   diagnostic group, and a level is `off`, `hint`, `information`,
//!   `warning` or `error`, such as `src/test/** unused=off J50002=warning`.
//!
//! An unknown key, a key without a value, a malformed entry or a repeated
//! single-valued key fails the fixture, because a header that silently drops a
//! line states less than its author meant.

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use vlie_core::{JavaVersion, KotlinCompilerVersion, KotlinVersion};
use vlie_diagnostics::{
    Category, DiagnosticGroup, DiagnosticKind, LevelTable, PathGlobs, PathLints, PathOverride,
    Severity,
};
use vlie_fixtures::{Verdict, fixture_header_line};

use crate::annotations::Expectation;

/// The prefix every header line starts with.
const PREFIX: &str = "//!";

/// The javac options an `options:` header takes with a value in the next
/// word or after `=`.
const VALUE_OPTIONS: &[&str] = &[
    "--add-modules",
    "--limit-modules",
    "--add-exports",
    "--add-reads",
    "--add-opens",
    "-d",
    "-encoding",
    "-profile",
    "-Xmaxerrs",
    "-m",
    "--module",
    "--module-source-path",
    "-processor",
    "-processorpath",
    "--processor-path",
    "--processor-module-path",
    "-target",
    // A fixture's own class path, for a rule about the option itself, such
    // as a missing element; a fixture with jar files gets its class path from
    // the harness and states none.
    "-classpath",
    "-cp",
    "--class-path",
];

/// The options `module-options:` alone takes: a build module's own source
/// path, a directory below the fixture's `sourcepath/`, in place of
/// `sourcepath/` itself.
const MODULE_VALUE_OPTIONS: &[&str] = &["-sourcepath", "--source-path"];

/// The prefixes of the javac options an `options:` header takes with their
/// value in their own word.
const OWN_WORD_OPTIONS: &[&str] = &[
    "-Xbootclasspath:",
    "-XD",
    "-Xdiags:",
    "-Xdoclint",
    "-Xlint",
    "-Xplugin:",
    "-proc:",
    "-A",
];

/// Parse modes requested by a CST layer fixture.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CstMode {
    /// Full tree and parser diagnostics.
    Full,
    /// Diet tree and parser diagnostics.
    Diet,
    /// Both full and diet trees and their parser diagnostics.
    Both,
}

/// The parsed `//!` header of a fixture.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FixtureHeader {
    /// Whether the fixture states `expect: none`.
    pub expect_none: bool,
    /// CST layer parse mode and diagnostic dump selection.
    pub cst: Option<CstMode>,
    /// The diagnostics stated by position with `at:`, sorted.
    pub at: Vec<Expectation>,
    /// Each `tests:` line's code and condition.
    pub tests: Vec<(String, String)>,
    /// The Java release from `release:`.
    pub release: Option<JavaVersion>,
    /// The Java source level from `source:`, which compiles with
    /// `-source N -target N` and the running JDK's classes in place of a
    /// `--release`, as an option that javac refuses beside `--release`
    /// needs.
    pub source: Option<JavaVersion>,
    /// The compilation-level codes `compilation:` states, sorted
    /// (ADR-0545).
    pub compilation: Vec<String>,
    /// Simulated workspace classpath fault for configuration advisories.
    pub workspace_classpath: Option<String>,
    /// The Kotlin language version from `language-version:`.
    pub language_version: Option<KotlinVersion>,
    /// The Kotlin API version from `api-version:`.
    pub api_version: Option<KotlinVersion>,
    /// The kotlinc release from `kotlin-compiler:`, as it is written.
    pub kotlin_compiler: Option<String>,
    /// Kotlin compiler arguments from `options:` (feature switches and
    /// `-Wextra`), kept separate from javac's options.
    pub kotlin_args: Vec<String>,
    /// Kotlin JVM module name from `kotlin-module-name:`.
    pub kotlin_module_name: Option<String>,
    /// Whether `preview: true` enables Java preview features.
    pub preview: bool,
    /// The recorded compiler verdict from `verdict:`.
    pub verdict: Option<Verdict>,
    /// Whether a compiler type sidecar is required.
    pub types_recorded: bool,
    /// The upstream test named by `from:`.
    pub from: Option<String>,
    /// What a second fixture for one condition varies, from `varies:`.
    pub varies: Option<String>,
    /// The javac lint categories `xlint:` turns on, as `-Xlint:<category>`
    /// turns them on for javac.
    pub xlint: Vec<String>,
    /// Whether `module-source-path: none` compiles a fixture holding a
    /// `module-info.java` below a directory without a module source path,
    /// every file in javac's single-module mode.
    pub no_module_source_path: bool,
    /// Whether `class-output: none` omits the automatic javac `-d`.
    pub no_class_output: bool,
    /// The javac module options `options:` passes, such as
    /// `--add-modules api`, word by word (ADR-0535).
    pub options: Vec<String>,
    /// The javac options `module-options:` passes one build module's
    /// compilation besides `options:`, each with the module's `// MODULE:`
    /// id, so a fixture holds several compilations with options of their own.
    pub module_options: Vec<(String, Vec<String>)>,
    /// The build modules `test-modules:` marks as test compilations, each by
    /// its `// MODULE:` id.
    pub test_modules: Vec<String>,
    /// The build modules `no-stdlib-modules:` compiles with an empty archive
    /// list (`archives: Some([])`), modeling a common source set with no
    /// standard library beside a platform compilation that sees the pool.
    pub no_stdlib_modules: Vec<String>,
    /// Kotlin compiler output archives, as (build module, classpath JAR name).
    pub kotlin_outputs: Vec<(String, String)>,
    /// The bundled processor plugins `processors:` names, whose processor
    /// the fixture's compilation runs: the harness enables them, and the
    /// verdict's javac puts the processor on its processor path (ADR-0686).
    pub processors: Vec<String>,
    /// The diagnostics `enable:` turns on through the configuration, each at
    /// its own level: configurable ones off by default that no javac lint
    /// category switches, such as an advisory or a kotlinc `-Wextra`
    /// warning.
    pub enable: Vec<DiagnosticKind>,
    /// The configurable diagnostics `disable:` turns off by code.
    pub disable: Vec<DiagnosticKind>,
    /// The globs `lint-exclude:` lists.
    pub lint_exclude: Vec<String>,
    /// The entry each `lint-override:` line states, in order.
    pub lint_overrides: Vec<PathOverride>,
    /// How many lines the header spans.
    pub line_count: usize,
}

/// A header line the parser rejects, with its one-based line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeaderError {
    /// The one-based fixture line of the rejected header line.
    pub line: usize,
    /// What is wrong with it.
    pub message: String,
}

impl fmt::Display for HeaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "fixture header line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for HeaderError {}

impl FixtureHeader {
    /// The settings by path that `lint-exclude:` and `lint-override:` state,
    /// whose globs match a whole logical path.
    pub fn path_lints(&self) -> PathLints {
        let exclude = PathGlobs::compile(self.lint_exclude.clone())
            .expect("invariant: `parse` rejects an invalid glob");
        PathLints::new(
            "".into(),
            "".into(),
            exclude,
            self.lint_overrides.clone().into(),
        )
    }

    /// Parse the header at the top of `source`. A fixture with no header
    /// parses to the empty header.
    pub fn parse(source: &str) -> Result<Self, HeaderError> {
        let mut header = FixtureHeader::default();
        for (index, line) in source.lines().enumerate() {
            if !line.starts_with(PREFIX) {
                break;
            }
            header.line_count = index + 1;
            let error = |message: String| HeaderError {
                line: index + 1,
                message,
            };
            let (key, value) = fixture_header_line(line)
                .ok_or_else(|| error(format!("expected `//! <key>: <value>`, found {line:?}")))?;
            if value
                .split(|c: char| c == ',' || c.is_whitespace())
                .all(str::is_empty)
            {
                return Err(error(format!("`{key}:` has no value")));
            }
            match key {
                "expect" if value == "none" => {
                    set_flag(&mut header.expect_none, "expect").map_err(error)?;
                }
                "expect" => {
                    return Err(error(
                        "`expect:` takes only `none`; annotate each expected diagnostic beside \
                         its line, or state it with `at:` where no line can carry it"
                            .into(),
                    ));
                }
                "at" => {
                    for entry in value.split([',', ' ']).filter(|e| !e.is_empty()) {
                        header.at.push(parse_at(entry).map_err(error)?);
                    }
                }
                "tests" => {
                    let (code, condition) = value.split_once(' ').ok_or_else(|| {
                        error(format!(
                            "expected `tests: <code> <condition>`, found {value:?}"
                        ))
                    })?;
                    if DiagnosticKind::from_code(code).is_none() {
                        return Err(error(format!("no diagnostic has the code {code:?}")));
                    }
                    header
                        .tests
                        .push((code.to_string(), condition.trim().to_string()));
                }
                "cst" => {
                    let mode = match value {
                        "full" => CstMode::Full,
                        "diet" => CstMode::Diet,
                        "both" => CstMode::Both,
                        _ => return Err(error(format!("invalid CST mode {value:?}"))),
                    };
                    set_once(&mut header.cst, mode, "cst").map_err(error)?;
                }
                "release" => {
                    let release = value
                        .parse::<u8>()
                        .map_err(|_| error(format!("invalid Java release {value:?}")))?;
                    set_once(&mut header.release, JavaVersion(release), "release")
                        .map_err(error)?;
                }
                "preview" => match value {
                    "true" => set_flag(&mut header.preview, "preview").map_err(error)?,
                    _ => {
                        return Err(error(format!(
                            "`preview:` takes only `true`, found {value:?}"
                        )));
                    }
                },
                "language-version" => {
                    let version =
                        KotlinVersion::from_str(value).map_err(|e| error(e.to_string()))?;
                    set_once(&mut header.language_version, version, "language-version")
                        .map_err(error)?;
                }
                "api-version" => {
                    let version =
                        KotlinVersion::from_str(value).map_err(|e| error(e.to_string()))?;
                    set_once(&mut header.api_version, version, "api-version").map_err(error)?;
                }
                "kotlin-compiler" => {
                    if KotlinCompilerVersion::of_release(value).is_none() {
                        return Err(error(format!("invalid Kotlin compiler version {value:?}")));
                    }
                    set_once(
                        &mut header.kotlin_compiler,
                        value.to_string(),
                        "kotlin-compiler",
                    )
                    .map_err(error)?;
                }
                "kotlin-module-name" => {
                    set_once(
                        &mut header.kotlin_module_name,
                        value.to_string(),
                        "kotlin-module-name",
                    )
                    .map_err(error)?;
                }
                "verdict" => {
                    let verdict = Verdict::parse(value).map_err(error)?;
                    set_once(&mut header.verdict, verdict, "verdict").map_err(error)?;
                }
                "types" => {
                    if value != "recorded" {
                        return Err(error(format!(
                            "`types:` takes only `recorded`, found {value:?}"
                        )));
                    }
                    set_flag(&mut header.types_recorded, "types").map_err(error)?;
                }
                "from" => set_once(&mut header.from, value.to_string(), "from").map_err(error)?,
                "varies" => {
                    set_once(&mut header.varies, value.to_string(), "varies").map_err(error)?;
                }
                "class-output" => match value {
                    "none" => {
                        set_flag(&mut header.no_class_output, "class-output").map_err(error)?;
                    }
                    _ => {
                        return Err(error(format!(
                            "`class-output:` takes only `none`, found {value:?}"
                        )));
                    }
                },
                "module-source-path" => match value {
                    "none" => set_flag(&mut header.no_module_source_path, "module-source-path")
                        .map_err(error)?,
                    _ => {
                        return Err(error(format!(
                            "`module-source-path:` takes only `none`, found {value:?}"
                        )));
                    }
                },
                "xlint" => {
                    for category in value.split([',', ' ']).filter(|c| !c.is_empty()) {
                        if !DiagnosticKind::ALL
                            .iter()
                            .any(|kind| kind.javac_lint() == Some(category))
                        {
                            return Err(error(format!(
                                "no diagnostic has the javac lint category {category:?}"
                            )));
                        }
                        header.xlint.push(category.to_string());
                    }
                }
                "source" => {
                    let source = value
                        .parse::<u8>()
                        .map_err(|_| error(format!("invalid Java source level {value:?}")))?;
                    set_once(&mut header.source, JavaVersion(source), "source").map_err(error)?;
                }
                "workspace-classpath" => {
                    if !matches!(value, "incomplete" | "no-jdk" | "no-stdlib") {
                        return Err(error(format!(
                            "`workspace-classpath:` takes `incomplete`, `no-jdk` or \
                             `no-stdlib`, found {value:?}"
                        )));
                    }
                    set_once(
                        &mut header.workspace_classpath,
                        value.to_string(),
                        "workspace-classpath",
                    )
                    .map_err(error)?;
                }
                "compilation" => {
                    for code in value.split([',', ' ']).filter(|c| !c.is_empty()) {
                        if DiagnosticKind::from_code(code).is_none() {
                            return Err(error(format!("no diagnostic has the code {code:?}")));
                        }
                        header.compilation.push(code.to_string());
                    }
                    header.compilation.sort();
                }
                "enable" | "disable" => {
                    for code in value.split([',', ' ']).filter(|c| !c.is_empty()) {
                        let kind = DiagnosticKind::from_code(code)
                            .ok_or_else(|| error(format!("no diagnostic has the code {code:?}")))?;
                        if key == "disable" {
                            if !kind.configurable() {
                                return Err(error(format!("{code} is not configurable")));
                            }
                            if !header.disable.contains(&kind) {
                                header.disable.push(kind);
                            }
                            continue;
                        }
                        if kind.enabled_by_default() || !kind.configurable() {
                            return Err(error(format!(
                                "`enable:` turns on a configurable diagnostic that is off by \
                                 default, which {code} isn't"
                            )));
                        }
                        if let Some(lint) = kind.javac_lint() {
                            return Err(error(format!(
                                "{code} is a javac lint warning: turn it on with `xlint: {lint}`"
                            )));
                        }
                        if !header.enable.contains(&kind) {
                            header.enable.push(kind);
                        }
                    }
                }
                "lint-exclude" => {
                    header
                        .lint_exclude
                        .extend(value.split_whitespace().map(str::to_string));
                    PathGlobs::compile(header.lint_exclude.clone())
                        .map_err(|e| error(e.to_string()))?;
                }
                "lint-override" => {
                    header
                        .lint_overrides
                        .push(parse_override(value).map_err(error)?);
                }
                "processors" => {
                    use vlie_salsa::ExtensionHost;

                    let host = crate::config::bundled_host()
                        .map_err(|message| error(message.to_owned()))?;
                    for id in value.split([',', ' ']).filter(|c| !c.is_empty()) {
                        if !host.extensions().iter().any(|info| info.id == id) {
                            return Err(error(format!("no bundled extension has the id {id:?}")));
                        }
                        header.processors.push(id.to_string());
                    }
                }
                "options" => {
                    let words = parse_options("options", value, Some(&mut header.kotlin_args))
                        .map_err(error)?;
                    header.options.extend(words);
                }
                "module-options" => {
                    let mut words = value.split_whitespace();
                    let Some(module) = words.next().filter(|m| m.starts_with(':')) else {
                        return Err(error(
                            "`module-options:` starts with the build module it gives options \
                             to, as a `// MODULE:` line names it, such as `:app`"
                                .into(),
                        ));
                    };
                    if header.module_options.iter().any(|(m, _)| m == module) {
                        return Err(error(format!(
                            "`module-options:` is given more than once for {module:?}"
                        )));
                    }
                    let rest = words.collect::<Vec<_>>().join(" ");
                    let words = parse_options("module-options", &rest, None).map_err(error)?;
                    if words.is_empty() {
                        return Err(error(format!(
                            "`module-options:` gives {module:?} no option"
                        )));
                    }
                    header.module_options.push((module.to_string(), words));
                }
                "test-modules" => {
                    for module in value.split([',', ' ']).filter(|m| !m.is_empty()) {
                        if !module.starts_with(':') {
                            return Err(error(format!(
                                "`test-modules:` names build modules, as a `// MODULE:` line \
                                 names them, such as `:test`, found {module:?}"
                            )));
                        }
                        header.test_modules.push(module.to_string());
                    }
                }
                "kotlin-output" => {
                    let words: Vec<_> = value.split_whitespace().collect();
                    let [module, archive] = words.as_slice() else {
                        return Err(error(
                            "`kotlin-output:` takes a build module and a JAR name".into(),
                        ));
                    };
                    if archive.contains(['/', '\\'])
                        || !archive.ends_with(".jar")
                        || *archive == ".jar"
                    {
                        return Err(error(format!(
                            "invalid `kotlin-output:` JAR name {archive:?}"
                        )));
                    }
                    if header
                        .kotlin_outputs
                        .iter()
                        .any(|(_, name)| name.as_str() == *archive)
                    {
                        return Err(error(format!("`kotlin-output:` repeats JAR {archive:?}")));
                    }
                    header
                        .kotlin_outputs
                        .push((module.to_string(), archive.to_string()));
                }
                "no-stdlib-modules" => {
                    header.no_stdlib_modules.extend(
                        value
                            .split([',', ' '])
                            .filter(|m| !m.is_empty())
                            .map(str::to_string),
                    );
                }
                other => return Err(error(format!("unknown header key {other:?}"))),
            }
        }
        header.at.sort();
        if header
            .enable
            .iter()
            .any(|kind| header.disable.contains(kind))
        {
            return Err(HeaderError {
                line: header.line_count,
                message: "`enable:` and `disable:` name the same diagnostic".into(),
            });
        }
        if header.release.is_some() && header.source.is_some() {
            return Err(HeaderError {
                line: header.line_count,
                message: "`release:` and `source:` exclude each other, as javac's options do"
                    .into(),
            });
        }
        Ok(header)
    }
}

/// The words of an `options:` or `module-options:` value: only the options a
/// fixture can't state with another key, because a file layout, a level or a
/// lint has its own.
fn parse_options(
    key: &str,
    value: &str,
    mut language_features: Option<&mut Vec<String>>,
) -> Result<Vec<String>, String> {
    let words: Vec<&str> = value.split_whitespace().collect();
    let mut out = Vec::new();
    let mut rest = words.iter();
    while let Some(word) = rest.next() {
        if let Some(features) = language_features.as_deref_mut()
            && let Some(setting) = word.strip_prefix("-XXLanguage:")
        {
            let Some(name) = setting.strip_prefix(['+', '-']) else {
                return Err(format!("expected a signed Kotlin feature, found {word:?}"));
            };
            if vlie_core::kotlin_feature(name).is_none() {
                return Err(format!("unknown Kotlin diagnostic feature {name:?}"));
            }
            features.push(word.to_string());
            continue;
        }
        // A kotlinc opt-in flag, as `-Xwhen-guards`, turns its feature on,
        // `-Wextra` turns on the warnings kotlinc reports only under it,
        // `-Xuse-fir-experimental-checkers` those only its experimental
        // checkers report, and `-Xjsr305`/`-Xjspecify-annotations`/
        // `-Xnullability-annotations` set Java nullability annotation modes.
        // `-Xreport-all-warnings` makes kotlinc print the warnings of a file
        // with an error too, as Vlie always does, so the verdict of such a
        // fixture can hold them. kotlinc accepts an unnamed local under
        // `-Xreturn-value-checker=`.
        if let Some(features) = language_features.as_deref_mut()
            && vlie_fixtures::is_kotlin_fixture_option(word)
        {
            features.push(word.to_string());
            continue;
        }
        let name = word.split_once('=').map_or(*word, |(n, _)| n);
        // `-Werror`, `-nowarn`, `-deprecation` and `-warnunchecked` take no
        // value, and the options below carry theirs in their own word. A word
        // that is no option is an operand, a class name annotation processing
        // reads.
        if matches!(
            *word,
            "-Werror" | "-nowarn" | "-deprecation" | "-warnunchecked"
        ) || OWN_WORD_OPTIONS.iter().any(|p| word.starts_with(p))
            || !word.starts_with('-')
        {
            out.push(word.to_string());
            continue;
        }
        let own_source_path = key == "module-options" && MODULE_VALUE_OPTIONS.contains(&name);
        if !own_source_path && !VALUE_OPTIONS.contains(&name) {
            return Err(format!(
                "`{key}:` takes {}, `-Werror`, `-nowarn`, `-deprecation`, `-warnunchecked` and options starting {}, found {word:?}",
                VALUE_OPTIONS.join(", "),
                OWN_WORD_OPTIONS.join(", ")
            ));
        }
        out.push(word.to_string());
        if !word.contains('=') {
            let Some(value) = rest.next() else {
                return Err(format!("{word:?} needs a value"));
            };
            out.push(value.to_string());
        }
    }
    Ok(out)
}

/// Reads a `lint-override:` value, `<glob> <name>=<level>...`.
fn parse_override(value: &str) -> Result<PathOverride, String> {
    let mut words = value.split_whitespace();
    let glob = words
        .next()
        .ok_or_else(|| "expected `lint-override: <glob> <name>=<level>`".to_string())?;
    let files = PathGlobs::compile(vec![glob.to_string()]).map_err(|e| e.to_string())?;
    let mut levels = LevelTable::default();
    for word in words {
        let (name, level) = word
            .split_once('=')
            .ok_or_else(|| format!("expected `<name>=<level>`, found {word:?}"))?;
        let level = match level {
            "off" => None,
            "hint" => Some(Severity::Hint),
            "information" => Some(Severity::Information),
            "warning" => Some(Severity::Warning),
            "error" => Some(Severity::Error),
            _ => return Err(format!("no level is named {level:?}")),
        };
        if DiagnosticKind::from_code(name).is_some_and(DiagnosticKind::configurable) {
            levels.rules.insert(name.to_string(), level);
        } else if let Some(theme) = Category::from_slug(name) {
            levels.categories.insert(theme, level);
        } else {
            let group = DiagnosticGroup::parse(name).map_err(|e| e.to_string())?;
            levels.groups.insert(group, level);
        }
    }
    if levels == LevelTable::default() {
        return Err(format!("the entry for {glob:?} sets nothing"));
    }
    Ok(PathOverride {
        files,
        levels: Arc::new(levels),
    })
}

/// Parse one `<code>@<line>:<column>` entry, checking the code exists.
fn parse_at(entry: &str) -> Result<Expectation, String> {
    let malformed = || format!("expected `<code>@<line>:<column>`, found {entry:?}");
    let (code, position) = entry.split_once('@').ok_or_else(malformed)?;
    let (line, column) = position.split_once(':').ok_or_else(malformed)?;
    let line: usize = line.parse().map_err(|_| malformed())?;
    let column: usize = column.parse().map_err(|_| malformed())?;
    if line == 0 || column == 0 {
        return Err(format!("{entry:?}: lines and columns are one-based"));
    }
    if DiagnosticKind::from_code(code).is_none() {
        return Err(format!("{entry:?}: no diagnostic has the code {code:?}"));
    }
    Ok(Expectation {
        code: code.to_string(),
        line,
        column: Some(column),
        condition: None,
    })
}

fn set_once<T>(slot: &mut Option<T>, value: T, key: &str) -> Result<(), String> {
    if slot.is_some() {
        return Err(format!("`{key}:` is given more than once"));
    }
    *slot = Some(value);
    Ok(())
}

/// Turns on the `flag` that `key` states, which a header states once.
fn set_flag(flag: &mut bool, key: &str) -> Result<(), String> {
    if std::mem::replace(flag, true) {
        return Err(format!("`{key}:` is given more than once"));
    }
    Ok(())
}
