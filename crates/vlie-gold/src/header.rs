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
//! - `release:` sets the Java release, such as `17`.
//! - `language-version:` sets the Kotlin language version, such as `2.1`.
//! - `api-version:` sets the Kotlin API version, such as `2.0` (defaults to
//!   the language version when omitted).
//! - `options:` accepts Kotlin `-XXLanguage:+Feature` and `-XXLanguage:-Feature`
//!   switches for features in [`vlie_common::KOTLIN_FEATURES`], their opt-in
//!   flags, `-Wextra`, which turns on the Kotlin warnings kotlinc reports
//!   only under it, and `-Xuse-fir-experimental-checkers`, which turns on the
//!   warnings only kotlinc's experimental checkers report, and
//!   `-Xreturn-value-checker=`, under which kotlinc accepts `val _`.
//! - `kotlin-module-name:` sets the Kotlin JVM module name and enables a
//!   recorded javac verdict against the compiled Kotlin sources in a Java fixture.
//! - `preview: true` compiles the fixture's Java with `--enable-preview`.
//! - `verdict:` holds the reference compiler's recorded verdict, written by
//!   `cargo xtask verdict` in the grammar of [`vlie_common::Verdict`].
//! - `from:` names the upstream test a reduced fixture came from.
//! - `varies:` states what a second fixture for one condition varies when its
//!   other `//!` headers, file layout or name suffix do not already show it.
//! - `xlint:` turns on javac lint categories, separated by commas or spaces,
//!   such as `unchecked`: the harness's compiler options and the verdict's
//!   javac both take `-Xlint:<category>`, so the warnings in them that are
//!   off by default are reported as a build's options turn them on
//!   (ADR-0394, ADR-0670). A hidden `-XD` option among them is passed as
//!   itself, and another option, such as `-Xdoclint`, turns its warnings on
//!   through the configuration. `options:` takes `-Xlint` and `-Xlint:`
//!   words for any other setting, such as `-Xlint:none` or
//!   `-Xlint:-dep-ann`.
//! - `class-output: none` omits the verdict's automatic `-d` and the
//!   corresponding default output location for `-m` in the harness.
//! - `module-source-path: none` compiles a fixture that holds a
//!   `module-info.java` below a directory without a module source path: the
//!   verdict passes every file to one javac run in its single-module mode,
//!   and the harness places no file in a module source path's directory, so
//!   two such descriptors are two modules of one compilation.
//! - `options:` passes javac's options that a fixture can't state with
//!   another key, [`VALUE_OPTIONS`] with their values, `-Werror`, `-nowarn`
//!   and the
//!   options of [`OWN_WORD_OPTIONS`], such as `-Xbootclasspath:`, `-Xdiags:`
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
//! - `processors:` names the bundled processor plugins whose processor the
//!   fixture's compilation runs, such as `lombok`: the harness enables each,
//!   and the verdict's javac runs the processor from the archive
//!   `tests/oracle/reference.toml` pins (ADR-0686).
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
//! An unknown key, a malformed entry or a repeated single-valued key fails the
//! fixture, because a header that silently drops a line states less than its
//! author meant.

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use vlie_common::{
    Category, DiagnosticGroup, DiagnosticKind, JavaVersion, KotlinVersion, LevelTable, PathGlobs,
    PathLints, PathOverride, Severity, Verdict, fixture_header_line,
};

use crate::annotations::Expectation;

/// The prefix every header line starts with.
const PREFIX: &str = "//!";

/// The javac options an `options:` header takes with a value in the next
/// word or after `=`.
pub const VALUE_OPTIONS: &[&str] = &[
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
pub const OWN_WORD_OPTIONS: &[&str] = &[
    "-Xbootclasspath:",
    "-XD",
    "-Xdiags:",
    "-Xdoclint",
    "-Xlint",
    "-Xplugin:",
    "-proc:",
    "-A",
];

/// The parsed `//!` header of a fixture.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FixtureHeader {
    /// Whether the fixture states `expect: none`.
    pub expect_none: bool,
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
    /// Kotlin compiler arguments from `options:` (feature switches and
    /// `-Wextra`), kept separate from javac's options.
    pub kotlin_args: Vec<String>,
    /// Kotlin JVM module name from `kotlin-module-name:`.
    pub kotlin_module_name: Option<String>,
    /// Whether `preview: true` enables Java preview features.
    pub preview: bool,
    /// The recorded compiler verdict from `verdict:`.
    pub verdict: Option<Verdict>,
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
            match key {
                "expect" if value == "none" => header.expect_none = true,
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
                    if !DiagnosticKind::ALL.iter().any(|kind| kind.code() == code) {
                        return Err(error(format!("no diagnostic has the code {code:?}")));
                    }
                    header
                        .tests
                        .push((code.to_string(), condition.trim().to_string()));
                }
                "release" => {
                    let release = value
                        .parse::<u8>()
                        .map_err(|_| error(format!("invalid Java release {value:?}")))?;
                    set_once(&mut header.release, JavaVersion(release), "release")
                        .map_err(error)?;
                }
                "preview" => match value {
                    "true" => header.preview = true,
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
                "kotlin-module-name" => {
                    if value.is_empty() {
                        return Err(error("`kotlin-module-name:` needs a nonempty name".into()));
                    }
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
                "from" => set_once(&mut header.from, value.to_string(), "from").map_err(error)?,
                "varies" => {
                    if value.is_empty() {
                        return Err(error("`varies:` needs a nonempty description".into()));
                    }
                    set_once(&mut header.varies, value.to_string(), "varies").map_err(error)?;
                }
                "class-output" => match value {
                    "none" => header.no_class_output = true,
                    _ => {
                        return Err(error(format!(
                            "`class-output:` takes only `none`, found {value:?}"
                        )));
                    }
                },
                "module-source-path" => match value {
                    "none" => header.no_module_source_path = true,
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
                "workspace-classpath" if matches!(value, "incomplete" | "no-jdk" | "no-stdlib") => {
                    set_once(
                        &mut header.workspace_classpath,
                        value.to_string(),
                        "workspace-classpath",
                    )
                    .map_err(error)?;
                }
                "compilation" => {
                    for code in value.split([',', ' ']).filter(|c| !c.is_empty()) {
                        if !DiagnosticKind::ALL.iter().any(|kind| kind.code() == code) {
                            return Err(error(format!("no diagnostic has the code {code:?}")));
                        }
                        header.compilation.push(code.to_string());
                    }
                    header.compilation.sort();
                }
                "enable" | "disable" => {
                    for code in value.split([',', ' ']).filter(|c| !c.is_empty()) {
                        let kind = DiagnosticKind::ALL
                            .iter()
                            .copied()
                            .find(|kind| kind.code() == code)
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
                    for id in value.split([',', ' ']).filter(|c| !c.is_empty()) {
                        if vlie_starlark::bundled_named(id).is_none() {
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
                "no-stdlib-modules" => {
                    let mut count = 0;
                    for module in value.split([',', ' ']).filter(|m| !m.is_empty()) {
                        header.no_stdlib_modules.push(module.to_string());
                        count += 1;
                    }
                    if count == 0 {
                        return Err(error(
                            "`no-stdlib-modules:` needs at least one module name".into(),
                        ));
                    }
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
            if vlie_common::kotlin_feature(name).is_none() {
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
            && vlie_common::is_kotlin_fixture_option(word)
        {
            features.push(word.to_string());
            continue;
        }
        let name = word.split_once('=').map_or(*word, |(n, _)| n);
        // `-Werror` and `-nowarn` take no value, and the options below carry
        // theirs in their own word. A word that is no option is an operand,
        // a class name annotation processing reads.
        if *word == "-Werror"
            || *word == "-nowarn"
            || OWN_WORD_OPTIONS.iter().any(|p| word.starts_with(p))
            || !word.starts_with('-')
        {
            out.push(word.to_string());
            continue;
        }
        let own_source_path = key == "module-options" && MODULE_VALUE_OPTIONS.contains(&name);
        if !own_source_path && !VALUE_OPTIONS.contains(&name) {
            return Err(format!(
                "`{key}:` takes {}, `-Werror`, `-nowarn` and options starting {}, found {word:?}",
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
        if DiagnosticKind::ALL
            .iter()
            .any(|kind| kind.code() == name && kind.configurable())
        {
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
    if !DiagnosticKind::ALL.iter().any(|kind| kind.code() == code) {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn at(code: &str, line: usize, column: usize) -> Expectation {
        Expectation {
            code: code.to_string(),
            line,
            column: Some(column),
            condition: None,
        }
    }

    #[test]
    fn a_fixture_without_a_header_parses_to_the_empty_header() {
        let header = FixtureHeader::parse("class A {}\n").unwrap();
        assert_eq!(header, FixtureHeader::default());
    }

    #[test]
    fn positions_add_up_across_lines_and_sort() {
        let source = "//! at: J21006@4:9, J21006@2:3\n//! at: J05002@1:1\nclass A {}\n";
        let header = FixtureHeader::parse(source).unwrap();
        assert_eq!(
            header.at,
            vec![at("J05002", 1, 1), at("J21006", 2, 3), at("J21006", 4, 9)]
        );
        assert_eq!(header.line_count, 2);
    }

    #[test]
    fn tests_names_a_code_and_condition() {
        let header = FixtureHeader::parse(
            "//! tests: J05002 same-name-in-different-bodies\n//! expect: none\n",
        )
        .unwrap();
        assert_eq!(
            header.tests,
            vec![(
                "J05002".to_string(),
                "same-name-in-different-bodies".to_string()
            )]
        );
    }

    #[test]
    fn enable_names_default_off_diagnostics_once() {
        let header =
            FixtureHeader::parse("//! enable: J50002, K29001 J50002\nclass A {}\n").unwrap();
        assert_eq!(
            header.enable,
            [
                DiagnosticKind::UnusedLocalVariable,
                DiagnosticKind::KUnusedVariable
            ]
        );
    }

    #[test]
    fn enable_rejects_codes_it_cant_turn_on() {
        // An unknown code, one on by default, a compiler error, and a javac
        // lint warning, which `xlint:` turns on.
        for code in ["J50999", "J50001", "J08001", "J29001"] {
            let source = format!("//! enable: {code}\nclass A {{}}\n");
            assert!(FixtureHeader::parse(&source).is_err(), "{code}");
        }
    }

    #[test]
    fn disable_names_configurable_diagnostics_once() {
        let header = FixtureHeader::parse("//! disable: K46001, K29001 K46001\n").unwrap();
        assert_eq!(
            header.disable,
            [
                DiagnosticKind::KPlatformTypeCoercion,
                DiagnosticKind::KUnusedVariable
            ]
        );
        for source in [
            "//! disable: K46999\n",
            "//! disable: K24001\n",
            "//! enable: K29001\n//! disable: K29001\n",
        ] {
            assert!(FixtureHeader::parse(source).is_err(), "{source}");
        }
    }

    #[test]
    fn lint_headers_state_settings_by_path() {
        let header = FixtureHeader::parse(
            "//! lint-exclude: gen/** **/Old.java\n\
             //! lint-override: src/test/** unused=off unused-code=hint J50002=warning\n\
             //! lint-override: src/** J50002=off\nclass A {}\n",
        )
        .unwrap();
        assert_eq!(header.lint_exclude, ["gen/**", "**/Old.java"]);
        let [test, all] = &header.lint_overrides[..] else {
            panic!("{:?}", header.lint_overrides);
        };
        let unused = DiagnosticGroup::parse("unused").unwrap();
        assert_eq!(test.levels.groups, [(unused, None)].into());
        assert_eq!(
            test.levels.categories,
            [(Category::UnusedCode, Some(Severity::Hint))].into()
        );
        let code = "J50002".to_string();
        assert_eq!(
            test.levels.rules,
            [(code.clone(), Some(Severity::Warning))].into()
        );
        assert_eq!(all.levels.rules, [(code, None)].into());
        assert_eq!(
            header.path_lints().settings_for("a/Old.java"),
            vlie_common::PathSettings::Excluded
        );
    }

    #[test]
    fn lint_headers_reject_what_names_nothing() {
        for line in [
            "lint-exclude: a[",
            "lint-override: a/**",
            "lint-override: a/** J50001",
            "lint-override: a/** J50001=loud",
            "lint-override: a/** nothing=off",
            // A compiler error can't be configured.
            "lint-override: a/** J08001=off",
        ] {
            let source = format!("//! {line}\nclass A {{}}\n");
            assert!(FixtureHeader::parse(&source).is_err(), "{line}");
        }
    }

    #[test]
    fn expect_none_states_no_diagnostic() {
        let header = FixtureHeader::parse("//! expect: none\nclass A {}\n").unwrap();
        assert!(header.expect_none);
    }

    #[test]
    fn kotlin_features_are_separate_from_javac_options() {
        let header = FixtureHeader::parse(
            "//! options: -XXLanguage:+ForbidParenthesizedLhsInAssignments -nowarn\n",
        )
        .unwrap();
        assert_eq!(header.options, ["-nowarn"]);
        assert_eq!(
            header.kotlin_args,
            ["-XXLanguage:+ForbidParenthesizedLhsInAssignments"]
        );
        for invalid in ["+Unknown", "ForbidParenthesizedLhsInAssignments", "-"] {
            assert!(FixtureHeader::parse(&format!("//! options: -XXLanguage:{invalid}")).is_err());
        }
    }

    #[test]
    fn test_modules_names_build_modules() {
        let header = FixtureHeader::parse("//! test-modules: :a-test, :b-test\n").unwrap();
        assert_eq!(header.test_modules, [":a-test", ":b-test"]);
        let error = FixtureHeader::parse("//! test-modules: test\n").unwrap_err();
        assert!(error.message.contains("names build modules"), "{error}");
    }

    #[test]
    fn no_stdlib_modules_names_modules() {
        let header =
            FixtureHeader::parse("//! no-stdlib-modules: commonMain, commonTest\n").unwrap();
        assert_eq!(header.no_stdlib_modules, ["commonMain", "commonTest"]);
        assert!(FixtureHeader::parse("//! no-stdlib-modules:\n").is_err());
    }

    #[test]
    fn kotlin_module_name_is_an_explicit_compilation_input() {
        let header = FixtureHeader::parse("//! kotlin-module-name: core-lib\n").unwrap();
        assert_eq!(header.kotlin_module_name.as_deref(), Some("core-lib"));
        assert!(header.options.is_empty());
        assert!(FixtureHeader::parse("//! kotlin-module-name:\n").is_err());
        assert!(
            FixtureHeader::parse("//! kotlin-module-name: core\n//! kotlin-module-name: lib\n")
                .is_err()
        );
    }

    #[test]
    fn wextra_is_a_kotlin_argument() {
        let header = FixtureHeader::parse("//! options: -Wextra -nowarn\n").unwrap();
        assert_eq!(header.options, ["-nowarn"]);
        assert_eq!(header.kotlin_args, ["-Wextra"]);
    }

    #[test]
    fn levels_verdicts_and_origin_are_read() {
        let source = "//! release: 17\n//! language-version: 2.1\n//! verdict: javac 25.0.5 reject h=00 compiler.err.expected@3:5\n//! from: upstream/T.java\n";
        let header = FixtureHeader::parse(source).unwrap();
        assert_eq!(header.release, Some(JavaVersion(17)));
        assert_eq!(header.language_version, Some(KotlinVersion::new(2, 1)));
        let verdict = header.verdict.unwrap();
        assert!(!verdict.accepts);
        assert_eq!(verdict.diagnostics[0].key, "compiler.err.expected");
        assert_eq!(verdict.diagnostics[0].line, 3);
        assert_eq!(header.from.as_deref(), Some("upstream/T.java"));
    }

    #[test]
    fn varies_records_a_nonempty_description_once() {
        let header = FixtureHeader::parse("//! varies: nested generic receiver\n").unwrap();
        assert_eq!(header.varies.as_deref(), Some("nested generic receiver"));
        assert!(FixtureHeader::parse("//! varies:\n").is_err());
        assert!(FixtureHeader::parse("//! varies: a\n//! varies: b\n").is_err());
    }

    #[test]
    fn a_header_ends_at_the_first_other_line() {
        let source = "class A {}\n//! expect: none\n";
        assert!(!FixtureHeader::parse(source).unwrap().expect_none);
    }

    #[test]
    fn malformed_lines_are_rejected_with_their_line() {
        for (source, line) in [
            ("//! expect: J21006@1:1\n", 1),
            ("//! at: J21006\n", 1),
            ("//! at: J99999@1:1\n", 1),
            ("//! at: J21006@0:1\n", 1),
            ("//! release: seventeen\n", 1),
            ("//! release: 17\n//! release: 21\n", 2),
            ("//! verdict: javac 25.0.5 maybe h=00\n", 1),
            (
                "//! verdict: javac 25.0.5 accept h=00\n//! verdict: javac 25.0.5 accept h=00\n",
                2,
            ),
            ("//! expected: none\n", 1),
            ("//! no colon\n", 1),
        ] {
            let error = FixtureHeader::parse(source).unwrap_err();
            assert_eq!(error.line, line, "{source:?}: {error}");
        }
    }
}
