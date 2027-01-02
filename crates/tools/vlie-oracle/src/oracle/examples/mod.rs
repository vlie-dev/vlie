// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask oracle --javac-examples`: Vlie on javac's own diagnostic
//! examples (ADR-0394 outcome 4, ADR-0395).
//!
//! javac's test tree keeps one example per diagnostic key under
//! `test/langtools/tools/javac/diags/examples`: a file or a directory whose
//! comments name the keys it produces, `// key: compiler.err.…`, the options
//! it is compiled with, `// options: …`, and the way javac's example driver
//! runs it, `// run: …`. This mode builds each example the way that driver
//! does, with the pinned javac at its options plus `-Xlint:all`, runs
//! `vlie check` on a generated project that holds the same sources and
//! classpath at the same language level with every lint on, and, for each
//! diagnostic javac reports, says whether Vlie reports a code whose
//! descriptor names javac's key on the same line.
//!
//! The driver gives some subdirectories of an example a role: `processors`
//! holds annotation processors compiled onto the class path,
//! `modulesourcepath` a module source path, `modulepath` modules or automatic
//! modules compiled onto the module path, `classpath` classes compiled onto
//! the class path, `sourcepath` a source path, `patchmodule` the sources
//! patched into a module, and `additional` classes compiled before the
//! example. Each becomes the javac argument the driver passes and the module
//! or dependency the generated project needs for Vlie to see the same
//! declarations. An example whose driver mode simulates a file system failure
//! is skipped, because no source tree reproduces it, and the report lists
//! each skipped example with its reason, apart from the figures. A hidden
//! `-XD` option reaches both javac and Vlie's project, as a build passes it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use anyhow::{Context, Result, bail};
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use vlie_sync_dispatch::sync::capture::CaptureKit;
use vlie_sync_dispatch::sync::{
    CompilerConfig, DependencyConfig, JavaModulePlacement, ModuleConfig, ModuleDepConfig,
    PROJECT_CONFIG_VERSION, ProjectConfig, SourceRootConfig, SyncOptions, write_project_config,
};
use walkdir::WalkDir;

pub mod pair;

use super::KeyMap;
use super::check::{abnormal_exit, check_command, check_diagnostics, first_line};
use super::parse::{Level, ToolDiagnostic};
use super::report::FailedRun;
use pair::{ExampleReport, Verdict, pair, tally_report};

/// The subdirectories javac's example driver gives a role beyond holding a
/// package, at any depth of the example.
const ROLES: &[&str] = &[
    "processors",
    "sourcepath",
    "modulesourcepath",
    "patchmodule",
    "additional",
    "modulepath",
    "classpath",
];

/// The javac module options, each taking the next word as its value.
const MODULE_OPTIONS: &[&str] = &[
    "--add-exports",
    "--add-modules",
    "--add-reads",
    "--add-opens",
    "--limit-modules",
];

/// What an example's `// options:` line asks of each tool.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// javac's arguments, as the driver passes them.
    pub javac: Vec<String>,
    /// The `--release` the example compiles at.
    pub release: Option<u8>,
    /// The `-source` the example compiles at.
    pub source: Option<u8>,
    pub preview: bool,
    /// The javac lint categories the example turns off, `-Xlint:-removal`.
    pub disabled_lints: Vec<String>,
    /// The javac options it passes that turn diagnostics on, `-Xdoclint`,
    /// which turn on the Vlie codes whose lint category names the option.
    pub option_lints: Vec<String>,
    /// The pinned javac, whose version decides each warning's lint category.
    pub compiler: vlie_core::JavaVersion,
}

/// Parses an example's `// options:` words, with `${jdk.version}` replaced
/// by the pinned release, as the driver replaces it with its own.
pub fn parse_options(words: &[&str], jdk_major: &str) -> Options {
    let mut options = Options {
        compiler: parse_level(jdk_major).map_or(vlie_core::JavaVersion::LATEST, |level| {
            vlie_core::JavaVersion(level)
        }),
        ..Options::default()
    };
    let words: Vec<String> = words
        .iter()
        .map(|w| w.replace("${jdk.version}", jdk_major))
        .collect();
    let mut words = words.into_iter().peekable();
    let mut doc_comment_processor = false;
    while let Some(word) = words.next() {
        match word.as_str() {
            "-Xmaxwarns" | "-Xmaxerrs" => {
                // The oracle reports every diagnostic; a cap would hide
                // javac's lines and leave Vlie's unpaired.
                words.next();
            }
            "-source" | "--source" | "--release" => {
                let value = words.next().unwrap_or_default();
                let level = parse_level(&value);
                if word == "--release" {
                    options.release = level;
                } else {
                    options.source = level;
                }
                options.javac.extend([word, value]);
            }
            "--enable-preview" => {
                options.preview = true;
                options.javac.push(word);
            }
            "-processor" => {
                let value = words.next().unwrap_or_default();
                let others: Vec<&str> = value
                    .split(',')
                    .filter(|p| *p != "DocCommentProcessor")
                    .collect();
                doc_comment_processor |= others.len() < value.split(',').count();
                if !others.is_empty() {
                    options.javac.extend([word, others.join(",")]);
                }
            }
            w if MODULE_OPTIONS.contains(&w) => {
                let value = words.next().unwrap_or_default();
                options.javac.extend([word, value]);
            }
            w if w.starts_with("-Xlint:") => {
                options.disabled_lints.extend(
                    w["-Xlint:".len()..]
                        .split(',')
                        .filter_map(|c| c.strip_prefix('-'))
                        .map(str::to_string),
                );
                options.javac.push(word);
            }
            w if w.starts_with("-Xdoclint") || w.starts_with("-XD") => {
                // A hidden option takes its value after `=`, never as the
                // next word.
                options.option_lints.push(word.clone());
                options.javac.push(word);
            }
            _ => {
                // Any other option is javac's alone, such as `-proc:only`,
                // `--debug=…` or `-Werror`; one taking a value takes the next
                // word, which isn't an option.
                options.javac.push(word);
                if words.peek().is_some_and(|next| !next.starts_with('-'))
                    && let Some(value) = words.next()
                {
                    options.javac.push(value);
                }
            }
        }
    }
    // The driver's `DocCommentProcessor` reports each problem javac finds in
    // a documentation comment as a note with no position; javac's own
    // `-Xdoclint` reports the same problems with their positions, over every
    // declaration as the processor scans them, so the example runs with it.
    if doc_comment_processor {
        options.javac.retain(|o| o != "-proc:only");
        let doclint = "-Xdoclint:all/private".to_string();
        options.option_lints.push(doclint.clone());
        options.javac.push(doclint);
    }
    options
}

/// A level as javac's options spell it, `8`, `1.8` or `25`.
fn parse_level(value: &str) -> Option<u8> {
    value.strip_prefix("1.").unwrap_or(value).parse().ok()
}

/// One example: its name, its files by role and what its comments declare.
pub struct Example {
    pub name: String,
    /// The example's directory, or the directory holding a one-file example.
    pub root: PathBuf,
    /// The Java files outside every role directory, relative to `root`.
    pub sources: Vec<PathBuf>,
    /// The ones among `sources` that hold a declaration, which the driver
    /// compiles beside a module source path or a patch.
    pub declaring: Vec<PathBuf>,
    /// Each role directory, relative to `root`, with its Java files.
    pub roles: BTreeMap<&'static str, (PathBuf, Vec<PathBuf>)>,
    /// The error and warning keys its comments name, bare, as
    /// `cant.resolve.location`.
    pub keys: BTreeSet<String>,
    /// The words of its last `// options:` line.
    pub options: Vec<String>,
    /// The words of its `// run:` line.
    pub run: Vec<String>,
}

impl Example {
    /// Why the oracle doesn't run the example, if it doesn't: a driver mode
    /// that compiles through a file manager simulating a read or write
    /// failure, which no source tree reproduces. An example with a hidden
    /// `-XD` option runs, with the option passed to javac and to Vlie's
    /// project as a compiler argument (REQ-6808).
    pub fn skip_reason(&self) -> Option<String> {
        let mode = self.run.first().map(String::as_str);
        (mode == Some("jsr199") && self.run.iter().any(|w| w == "-filemanager"))
            .then(|| format!("// run: {}", self.run.join(" ")))
    }
}

/// The entries of the directory `dir`, in name order.
fn entries(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut entries = fs::read_dir(dir)
        .and_then(|entries| {
            entries
                .map(|entry| entry.map(|entry| entry.path()))
                .collect::<std::io::Result<Vec<_>>>()
        })
        .with_context(|| format!("reading {}", dir.display()))?;
    entries.sort();
    Ok(entries)
}

/// The last component of `path`, as text.
fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Reads every example under `dir`, in name order. A directory with no Java
/// file is no example.
fn read_examples(dir: &Path) -> Result<Vec<Example>> {
    let entries = entries(dir)?
        .into_iter()
        .filter(|p| p.is_dir() || p.extension().is_some_and(|x| x == "java"));
    let mut examples = Vec::new();
    for entry in entries {
        let (root, files) = if entry.is_dir() {
            let mut files = Vec::new();
            for file in WalkDir::new(&entry).sort_by_file_name() {
                let file = file.with_context(|| format!("reading {}", entry.display()))?;
                if file.file_type().is_file()
                    && file.path().extension().is_some_and(|x| x == "java")
                    && let Ok(relative) = file.path().strip_prefix(&entry)
                {
                    files.push(relative.to_path_buf());
                }
            }
            (entry.clone(), files)
        } else {
            let name = entry.file_name().map(PathBuf::from).unwrap_or_default();
            (dir.to_path_buf(), vec![name])
        };
        if files.is_empty() {
            continue;
        }
        let mut example = Example {
            name: file_name(&entry),
            root,
            sources: Vec::new(),
            declaring: Vec::new(),
            roles: BTreeMap::new(),
            keys: BTreeSet::new(),
            options: Vec::new(),
            run: Vec::new(),
        };
        for file in files {
            match role_of(&file) {
                Some((role, role_dir)) => {
                    example
                        .roles
                        .entry(role)
                        .or_insert_with(|| (role_dir, Vec::new()))
                        .1
                        .push(file);
                }
                None => {
                    let text = fs::read_to_string(example.root.join(&file))
                        .with_context(|| format!("reading {}", file.display()))?;
                    read_header(&text, &mut example);
                    if declares(&text) {
                        example.declaring.push(file.clone());
                    }
                    example.sources.push(file);
                }
            }
        }
        examples.push(example);
    }
    Ok(examples)
}

/// The role directory `file` lies in, if any, and that directory's path.
pub fn role_of(file: &Path) -> Option<(&'static str, PathBuf)> {
    let mut dir = PathBuf::new();
    for component in file.parent()?.components() {
        let name = component.as_os_str().to_string_lossy();
        dir.push(component);
        if let Some(role) = ROLES.iter().find(|r| **r == name) {
            return Some((role, dir));
        }
    }
    None
}

/// Records the keys, options and driver mode `text`'s comments declare.
pub fn read_header(text: &str, example: &mut Example) {
    // The driver's patterns, ` *// *key: *`, allow no space after `//`, as
    // `//options:` in `NotDefAccessDoesNotReadUnnamed` writes it.
    let value = |line: &str, name: &str| -> Option<String> {
        line.trim_start()
            .strip_prefix("//")?
            .trim_start_matches(' ')
            .strip_prefix(name)?
            .strip_prefix(':')
            .map(str::to_string)
    };
    for line in text.lines() {
        if let Some(rest) = value(line, "key") {
            let key = rest.trim();
            // `error`, `warning` and `lintOption` are the prefixes javac's
            // printed format puts before a message, not diagnostics.
            if let Some(bare) = key
                .strip_prefix("compiler.err.")
                .or_else(|| key.strip_prefix("compiler.warn."))
                .filter(|k| !matches!(*k, "error" | "warning" | "lintOption"))
            {
                example.keys.insert(bare.to_string());
            }
        } else if let Some(rest) = value(line, "options") {
            example.options = rest.split_whitespace().map(str::to_string).collect();
        } else if let Some(rest) = value(line, "run") {
            example.run = rest.split_whitespace().map(str::to_string).collect();
        }
    }
}

/// Whether `text` holds a declaration: a line that starts with a letter or an
/// annotation, as the driver tells a source file from a file of comments.
pub fn declares(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.trim_start();
        line.starts_with(|c: char| c.is_ascii_alphabetic())
            || line
                .strip_prefix('@')
                .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_alphabetic()))
    })
}

/// The tools and inputs every example's run shares.
pub struct Tools<'a> {
    pub jdk: &'a Path,
    pub javac: PathBuf,
    pub jar: PathBuf,
    pub vlie: &'a Path,
    pub key_map: KeyMap,
    pub jdk_major: String,
    /// The `java` launcher that runs the verdict helper.
    pub java: PathBuf,
    /// The verdict helper, which compiles through javac's compiler interface
    /// as the driver does and prints each diagnostic with its file's full path.
    pub helper: &'a Path,
    /// The capture plugin an example with processors compiles with once
    /// more, as `vlie sync` compiles a build (ADR-0592), or why the JDK
    /// couldn't build it, which fails each such example.
    pub capture: Result<CaptureKit, String>,
}

/// Runs the comparison over the examples in `dir` and writes the report to
/// `out`.
pub fn run(
    dir: &Path,
    jdk: &Path,
    version: &str,
    vlie: &Path,
    helper: &Path,
    work: &Path,
    out: &Path,
) -> Result<()> {
    let _lock = super::clear_work(work)?;
    let examples = read_examples(dir)?;
    if examples.is_empty() {
        bail!("no example in {}", dir.display());
    }
    let tools = Tools {
        jdk,
        javac: crate::jdk::javac(jdk),
        jar: jdk.join("bin").join("jar"),
        vlie,
        key_map: KeyMap::from_descriptors(),
        jdk_major: version.split('.').next().unwrap_or(version).to_string(),
        java: jdk.join("bin").join("java"),
        helper,
        capture: CaptureKit::prepare(jdk, &SyncOptions::new(work.to_path_buf()))
            .map_err(|error| format!("preparing the capture plugin: {error}")),
    };

    let mut skipped = BTreeMap::new();
    let runnable: Vec<&Example> = examples
        .iter()
        .filter(|e| match e.skip_reason() {
            Some(reason) => {
                skipped.insert(e.name.clone(), reason);
                false
            }
            None => true,
        })
        .collect();

    let outcomes: Vec<Result<ExampleReport, Vec<FailedRun>>> = runnable
        .par_iter()
        .map(|example| compare_example(example, &tools, work))
        .collect::<Result<_>>()?;
    let mut compared = Vec::with_capacity(outcomes.len());
    let mut failed_runs = Vec::new();
    for outcome in outcomes {
        match outcome {
            Ok(report) => compared.push(report),
            Err(failed) => failed_runs.extend(failed),
        }
    }
    let report = tally_report(version, examples.len(), skipped, failed_runs, compared);
    super::report::write_json_report(out, &report)?;

    let mut totals: BTreeMap<Verdict, usize> = BTreeMap::new();
    for tally in report.keys.values() {
        for (verdict, n) in &tally.verdicts {
            *totals.entry(*verdict).or_default() += n;
        }
    }
    let keys_with = |v: Verdict| {
        report
            .keys
            .values()
            .filter(|t| t.verdicts.contains_key(&v))
            .count()
    };
    let setup_failures = report
        .results
        .iter()
        .filter(|r| r.setup_failure.is_some())
        .count();
    writeln!(
        std::io::stdout(),
        "oracle: {} example(s), {} compared, {} skipped, {} with a failed setup step; javac {}; kotlinc not run",
        report.examples,
        report.results.len(),
        report.skipped.len(),
        setup_failures,
        report.javac
    )
    .expect("writing oracle output");
    super::report::print_failed_runs(&report.failed_runs);
    for verdict in [
        Verdict::Match,
        Verdict::Misplaced,
        Verdict::WrongCode,
        Verdict::Missed,
        Verdict::NoCode,
    ] {
        writeln!(
            std::io::stdout(),
            "{verdict:?}: {} javac diagnostic(s) over {} key(s)",
            totals.get(&verdict).copied().unwrap_or(0),
            keys_with(verdict)
        )
        .expect("writing oracle output");
    }
    writeln!(
        std::io::stdout(),
        "level: {} agree, {} false positive (javac warns, Vlie errs), {} false negative (javac errs, Vlie warns); {} warning-only line(s) with a Vlie error",
        report.level_agree,
        report.level_false_positive,
        report.level_false_negative,
        report.warning_only_lines_with_vlie_error
    )
    .expect("writing oracle output");
    writeln!(
        std::io::stdout(),
        "vlie-only: {} diagnostic(s) on lines javac reports nothing on",
        report.vlie_only.values().sum::<usize>()
    )
    .expect("writing oracle output");
    writeln!(
        std::io::stdout(),
        "unjudged: {} diagnostic(s) on files javac stopped before reading",
        report.unjudged.values().sum::<usize>()
    )
    .expect("writing oracle output");
    writeln!(
        std::io::stdout(),
        "outside every figure: {} Vlie diagnostic(s) with no compiler counterpart, {} naming a file outside the example, {} javac diagnostic(s) with a key outside the comparison",
        report.no_counterpart.values().sum::<usize>(),
        report.unplaced.values().sum::<usize>(),
        report.outside_comparison.values().sum::<usize>()
    )
    .expect("writing oracle output");
    let type_results = report
        .results
        .iter()
        .flat_map(|result| &result.inferred_types);
    let (compared, equal, differing) = type_results.fold((0, 0, 0), |(c, e, d), file| {
        (
            c + file.comparison.compared,
            e + file.comparison.equal,
            d + file.differing,
        )
    });
    let type_failures = report
        .results
        .iter()
        .filter(|result| result.type_capture_error.is_some())
        .count();
    writeln!(
        std::io::stdout(),
        "types: {compared} compared, {equal} equal, {differing} differing; {type_failures} failed capture(s)"
    )
    .expect("writing oracle output");
    for (name, reason) in &report.skipped {
        writeln!(std::io::stdout(), "skipped: {name} ({reason})").expect("writing oracle output");
    }
    writeln!(std::io::stdout(), "report: {}", out.display()).expect("writing oracle output");
    if report.results.is_empty() && !report.failed_runs.is_empty() {
        bail!("no example's runs gave a verdict, so nothing was compared");
    }
    Ok(())
}

/// The options that keep javac from cutting its list of diagnostics, which
/// would leave Vlie's later ones unpaired.
const EVERY_DIAGNOSTIC: [&str; 4] = ["-Xmaxerrs", "1000000", "-Xmaxwarns", "1000000"];

/// javac with the flags every run of the oracle passes, run from `dir`.
fn javac_command(javac: &Path, dir: &Path) -> Command {
    let mut command = Command::new(javac);
    command
        .current_dir(dir)
        .arg("-XDrawDiagnostics")
        .args(EVERY_DIAGNOSTIC);
    command
}

/// The javac and Vlie inputs one example's driver layout produces.
#[derive(Default)]
pub struct Build {
    /// Class path entries for the main compilation.
    pub class_path: Vec<PathBuf>,
    /// Module path entries for the main compilation.
    pub module_path: Vec<PathBuf>,
    /// The arguments the layout adds to the main compilation.
    pub javac_args: Vec<String>,
    /// The files the main compilation compiles, staged.
    pub files: Vec<PathBuf>,
    /// Class directories and jars the generated project puts on the example
    /// module's classpath.
    pub dependencies: Vec<PathBuf>,
    /// Source modules beside the example's own: one module per directory of
    /// a module source path, each with its module. A source path is no
    /// module: its `-sourcepath` argument reaches the generated project's
    /// compiler arguments with the layout's other arguments (ADR-0570).
    pub source_modules: Vec<(String, PathBuf, Option<JavaModulePlacement>)>,
    /// Each patched module's directory, a source root of the example's own
    /// module, because javac compiles it with the example's files.
    pub patch_roots: Vec<PathBuf>,
    /// A step before the main compilation that javac failed.
    pub failure: Option<String>,
}

/// Compiles `files` with javac into `out`, from `dir`, with `args` first,
/// and records a failure on `build`.
fn precompile(
    tools: &Tools<'_>,
    dir: &Path,
    out: &Path,
    args: &[String],
    files: &[PathBuf],
    step: &str,
    build: &mut Build,
) -> Result<()> {
    fs::create_dir_all(out)?;
    let output = javac_command(&tools.javac, dir)
        .args(args)
        .arg("-d")
        .arg(out)
        .args(files)
        .output()
        .with_context(|| format!("running {}", tools.javac.display()))?;
    record_failure(step, &output, build);
    Ok(())
}

fn record_failure(step: &str, output: &Output, build: &mut Build) {
    if !output.status.success() {
        let text = String::from_utf8_lossy(&output.stdout).into_owned()
            + &String::from_utf8_lossy(&output.stderr);
        let failure = build.failure.get_or_insert_default();
        writeln!(failure, "{step}: {text}").ok();
    }
}

/// Builds the inputs of `example`'s layout, staged under `stage`, the way
/// javac's example driver builds them.
fn prepare(
    example: &Example,
    tools: &Tools<'_>,
    stage: &Path,
    roles: &Path,
    out: &Path,
) -> Result<Build> {
    let mut build = Build::default();
    let own = |files: &[PathBuf]| -> Vec<PathBuf> { files.iter().map(|f| stage.join(f)).collect() };
    let staged =
        |files: &[PathBuf]| -> Vec<PathBuf> { files.iter().map(|f| roles.join(f)).collect() };

    if let Some((dir, files)) = example.roles.get("modulepath") {
        let target = out.join("modulepath");
        fs::create_dir_all(&target)?;
        let has_descriptor = files
            .iter()
            .any(|f| f.file_name().is_some_and(|n| n == "module-info.java"));
        if has_descriptor {
            let args = vec![
                "--module-source-path".to_string(),
                roles.join(dir).to_string_lossy().into_owned(),
            ];
            precompile(
                tools,
                roles,
                &target,
                &args,
                &staged(files),
                "modulepath",
                &mut build,
            )?;
            build.module_path.push(target.clone());
            build.dependencies.extend(entries(&target)?);
        } else {
            // Each first-level directory is an automatic module, a jar named
            // after it.
            let mut modules: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
            for file in files {
                if let Some(first) = file
                    .strip_prefix(dir)
                    .ok()
                    .and_then(|rel| rel.components().next())
                {
                    modules
                        .entry(first.as_os_str().to_string_lossy().into_owned())
                        .or_default()
                        .push(file.clone());
                }
            }
            for (name, files) in modules {
                let classes = out.join("automatic").join(&name);
                precompile(
                    tools,
                    roles,
                    &classes,
                    &[],
                    &staged(&files),
                    "modulepath",
                    &mut build,
                )?;
                let jar = target.join(format!("{name}.jar"));
                let output = Command::new(&tools.jar)
                    .arg("--create")
                    .arg("--file")
                    .arg(&jar)
                    .arg("-C")
                    .arg(&classes)
                    .arg(".")
                    .output()
                    .with_context(|| format!("running {}", tools.jar.display()))?;
                record_failure("modulepath jar", &output, &mut build);
                build.dependencies.push(jar);
            }
            build.module_path.push(target);
        }
    }

    if let Some((_, files)) = example.roles.get("classpath") {
        let target = out.join("classpath");
        precompile(
            tools,
            roles,
            &target,
            &[],
            &staged(files),
            "classpath",
            &mut build,
        )?;
        build.class_path.push(target.clone());
        build.dependencies.push(target);
    }

    if let Some((_, files)) = example.roles.get("processors") {
        let target = out.join("processors");
        precompile(
            tools,
            roles,
            &target,
            &[],
            &staged(files),
            "processors",
            &mut build,
        )?;
        let services = target.join("META-INF").join("services");
        fs::create_dir_all(&services)?;
        let names: Vec<String> = files
            .iter()
            .filter_map(|f| f.file_stem().map(|s| s.to_string_lossy().into_owned()))
            .collect();
        fs::write(
            services.join("javax.annotation.processing.Processor"),
            names.join("\n"),
        )?;
        // The class files the processors generate are on javac's class
        // output when the main compilation reads them, so Vlie, which runs
        // no processor, reads them from a class directory of its own: one
        // run of the processors alone stages them there. A processor that
        // reports an error is the example's subject, which the main
        // compilation reports, so this run's failure is no setup failure.
        let generated = out.join("generated");
        let args = vec![
            "-proc:only".to_string(),
            "-processorpath".to_string(),
            target.to_string_lossy().into_owned(),
            "-processor".to_string(),
            names.join(","),
        ];
        precompile(
            tools,
            stage,
            &generated,
            &args,
            &own(&example.sources),
            "processors output",
            &mut Build::default(),
        )?;
        build.dependencies.push(generated);
        // javac finds the processors on its class path, and so does Vlie's
        // processor discovery (ADR-0591).
        build.dependencies.push(target.clone());
        build.class_path.push(target);
    }

    if let Some((_, files)) = example.roles.get("additional") {
        let target = out.join("additional");
        precompile(
            tools,
            roles,
            &target,
            &[],
            &staged(files),
            "additional",
            &mut build,
        )?;
        build.class_path.push(target.clone());
        build.dependencies.push(target);
    }

    build.files = own(&example.sources);
    if let Some((dir, _)) = example.roles.get("sourcepath") {
        build.javac_args.push("-sourcepath".to_string());
        build
            .javac_args
            .push(roles.join(dir).to_string_lossy().into_owned());
    }
    if let Some((dir, files)) = example.roles.get("modulesourcepath") {
        build.javac_args.push("--module-source-path".to_string());
        build
            .javac_args
            .push(roles.join(dir).to_string_lossy().into_owned());
        build.files = staged(files);
        build.files.extend(own(&example.declaring));
        for module in entries(&roles.join(dir))? {
            if module.is_dir() {
                let name = file_name(&module);
                let placement = JavaModulePlacement::SourcePath { name: name.clone() };
                build.source_modules.push((name, module, Some(placement)));
            }
        }
    }
    if let Some((dir, files)) = example.roles.get("patchmodule") {
        for module in entries(&roles.join(dir))? {
            let name = file_name(&module);
            build.javac_args.push("--patch-module".to_string());
            build
                .javac_args
                .push(format!("{name}={}", module.to_string_lossy()));
            // The `--patch-module` argument places the module's files, as
            // it does javac's (ADR-0547), and javac compiles them with the
            // example's own files, in one compilation (ADR-0545).
            build.patch_roots.push(module);
        }
        build.files = staged(files);
        build.files.extend(own(&example.declaring));
    }
    Ok(build)
}

/// Compiles one example with javac and Vlie and pairs their lines, or gives
/// each run that left no verdict (REQ-9701).
pub fn compare_example(
    example: &Example,
    tools: &Tools<'_>,
    work: &Path,
) -> Result<Result<ExampleReport, Vec<FailedRun>>> {
    let options = parse_options(
        &example
            .options
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        &tools.jdk_major,
    );
    let project = work.join(&example.name);
    // The example's own sources and its role directories are staged side by
    // side, so no source root of the generated project holds another.
    let stage = project.join("src");
    let roles = project.join("roles");
    let out = project.join("out");
    let role_files: Vec<&PathBuf> = example
        .roles
        .values()
        .flat_map(|(_, files)| files)
        .collect();
    let staged_files: Vec<(String, PathBuf)> = example
        .sources
        .iter()
        .map(|f| (stage.join(f), "src", f))
        .chain(role_files.iter().map(|f| (roles.join(f), "roles", *f)))
        .map(|(target, dir, f)| {
            let name = format!("{dir}/{}", f.to_string_lossy().replace('\\', "/"));
            (name, target)
        })
        .collect();
    for (file, (_, target)) in example
        .sources
        .iter()
        .chain(role_files.iter().copied())
        .zip(&staged_files)
    {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(example.root.join(file), target)
            .with_context(|| format!("copying {}", file.display()))?;
    }

    let build = prepare(example, tools, &stage, &roles, &out)?;
    let config = write_project(&project, &stage, &options, &build)?;

    // The main compilation runs through javac's compiler interface, as the
    // driver's default mode does, in the verdict helper, which names each
    // diagnostic's file by its full path.
    let classes = out.join("classes");
    fs::create_dir_all(&classes)?;
    let mut javac_args: Vec<std::ffi::OsString> = vec!["-Xlint:all".into()];
    javac_args.extend(EVERY_DIAGNOSTIC.map(Into::into));
    let processors = example.roles.contains_key("processors");
    if !processors {
        javac_args.push("-proc:none".into());
    }
    if !build.class_path.is_empty() {
        javac_args.push("-classpath".into());
        javac_args.push(join_paths(&build.class_path)?);
    }
    if !build.module_path.is_empty() {
        javac_args.push("--module-path".into());
        javac_args.push(join_paths(&build.module_path)?);
    }
    // The example's options give the form of its method resolution errors,
    // as javac's example driver compiles it, and the generated project reads
    // the same options.
    javac_args.push(super::diagnostics_form(&options.javac).into());
    javac_args.extend(build.javac_args.iter().map(Into::into));
    javac_args.extend(options.javac.iter().map(Into::into));
    let mut failed = Vec::new();
    let failure = |tool, reason| FailedRun {
        bundle: example.name.clone(),
        tool,
        reason,
    };
    if processors {
        let mut args = javac_args.clone();
        args.push("-d".into());
        args.push(out.join("captured-classes").into());
        args.extend(build.files.iter().map(Into::into));
        fs::create_dir_all(out.join("captured-classes"))?;
        let captured = match &tools.capture {
            Ok(kit) => capture(kit, &project, &config, &args).map_err(|e| format!("{e:#}")),
            Err(reason) => Err(reason.clone()),
        };
        failed.extend(captured.err().map(|reason| failure("javac", reason)));
    }
    let mut command = Command::new(&tools.java);
    for export in crate::verdict::EXPORTS {
        command.arg("--add-exports").arg(export);
    }
    let verdict = command
        .current_dir(&stage)
        .arg(tools.helper)
        .args(&javac_args)
        .arg("-d")
        .arg(&classes)
        .arg("--")
        .args(&build.files)
        .output()
        .with_context(|| format!("running {}", tools.java.display()))?;
    let verdict = read_verdict(&verdict, &staged_files)
        .map_err(|reason| failed.push(failure("javac", format!("{reason:#}"))));

    let type_output = project.join("oracle-types.json");
    let mut check = check_command(tools.vlie);
    super::type_records::configure_vlie(&mut check, &type_output)?;
    let checked = check
        .args(["--jobs", "1", "--config"])
        .arg(project.join(".vlie.toml"))
        .arg("--project")
        .arg(&project)
        .current_dir(&project)
        .env("JAVA_HOME", tools.jdk)
        .env("VLIE_NO_DAEMON", "1")
        .output()
        .with_context(|| format!("running {}", tools.vlie.display()))?;
    let reported = check_diagnostics(&checked)
        .map_err(|reason| failed.push(failure("vlie", format!("{reason:#}"))));
    let (Ok((compiler, judged)), Ok(reported), true) = (verdict, reported, failed.is_empty())
    else {
        return Ok(Err(failed));
    };

    let canonical_project = project.canonicalize().unwrap_or(project.clone());
    let relative = |file: &str| -> Option<String> {
        let path = project.join(file);
        let path = path.canonicalize().unwrap_or(path);
        Some(
            path.strip_prefix(&canonical_project)
                .ok()?
                .to_string_lossy()
                .replace('\\', "/"),
        )
    };
    let mut unplaced = Vec::new();
    let mut ours = Vec::new();
    for mut diagnostic in reported {
        let Some(file) = relative(&diagnostic.file) else {
            unplaced.push(diagnostic.key);
            continue;
        };
        diagnostic.file = file;
        diagnostic
            .related
            .retain_mut(|related| match relative(&related.file) {
                Some(file) => {
                    related.file = file;
                    true
                }
                None => false,
            });
        ours.push(diagnostic);
    }

    let mut report = pair(example, &compiler, &ours, &tools.key_map, judged);
    report.setup_failure = build.failure;
    report.unplaced = unplaced;
    // Attribute with the identical compiler options, classpath and working
    // directory. The helper keeps type capture independent of diagnostics.
    let mut type_args = javac_args;
    type_args.push("-d".into());
    type_args.push(classes.into());
    let capture = (|| -> Result<_> {
        let captured = crate::verdict::capture_javac_types_at(
            &tools.java,
            tools.helper,
            &type_args,
            &build.files,
            Some(&stage),
        )?;
        let files: Vec<_> = staged_files
            .iter()
            .map(|(name, path)| (path.clone(), name.clone()))
            .collect();
        let compiler_types = super::type_records::compiler_records(captured.rows, &files)?;
        let vlie_type_model: Vec<_> = super::type_records::read_vlie(&type_output)?
            .into_iter()
            .filter_map(|mut record| {
                record.range.file = relative(&record.range.file)?;
                Some(record)
            })
            .collect();
        // The layout can contain sources compiled in setup steps only.
        // Compare the main compilation's files and files it attributed
        // implicitly through a source path.
        let names: BTreeSet<_> = staged_files
            .iter()
            .filter(|(_, file)| build.files.contains(file))
            .map(|(name, _)| name.clone())
            .chain(
                compiler_types
                    .iter()
                    .map(|record| record.range.file.clone()),
            )
            .collect();
        let comparisons = super::report::compare_file_types(
            &names.into_iter().collect::<Vec<_>>(),
            compiler_types,
            vlie_type_model,
        );
        Ok((comparisons, captured.notes))
    })();
    match capture {
        Ok((comparisons, notes)) => {
            report.inferred_types = comparisons;
            report.type_capture_notes = notes;
        }
        Err(error) => report.type_capture_error = Some(format!("{error:#}")),
    }
    Ok(Ok(report))
}

/// The diagnostics of the verdict helper's run, and whether javac judged the
/// example's files.
///
/// # Errors
///
/// The run holds no verdict when the helper failed or
/// [`crate::verdict::helper_failure`] finds none in what it printed.
fn read_verdict(
    output: &Output,
    staged: &[(String, PathBuf)],
) -> Result<(Vec<ToolDiagnostic>, bool)> {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if let Some(exit) = abnormal_exit(output.status, &[0]) {
        bail!("the verdict helper {exit}{}", first_line(&stderr));
    }
    if let Some(reason) = crate::verdict::helper_failure(&stdout, &stderr) {
        bail!(reason);
    }
    parse_helper(&stdout, staged)
}

/// The verdict helper's diagnostics, each naming its staged file by the name
/// the report uses, and whether javac judged the files, rather than stopping
/// at its options (ADR-0590). One that names no file, such as an option's
/// warning, has no position, so it gets an empty file name and line 0, which a
/// compilation-level Vlie diagnostic pairs with (REQ-9998).
pub fn parse_helper(
    text: &str,
    staged: &[(String, PathBuf)],
) -> Result<(Vec<ToolDiagnostic>, bool)> {
    let mut files: FxHashMap<PathBuf, usize> = FxHashMap::default();
    for (index, (_, path)) in staged.iter().enumerate() {
        if let Ok(canonical) = path.canonicalize() {
            files.insert(canonical, index);
        }
        files.insert(path.clone(), index);
    }
    // Each file's text, read when its first diagnostic needs a column.
    let mut sources: FxHashMap<usize, Option<String>> = FxHashMap::default();
    let mut diagnostics = Vec::new();
    let mut judged = None;
    for line in text.lines() {
        let cells: Vec<&str> = line.split('\t').collect();
        let [source, row, column, kind, key, fragment, symbol] = cells[..] else {
            // An annotation processor prints to the same stream.
            if cells.len() == 1 {
                continue;
            }
            bail!("unexpected line {line:?} of the verdict helper");
        };
        if key == "vlie.verdict.parsed" {
            judged = Some(fragment != "0");
            continue;
        }
        let level = match kind {
            "ERROR" => Level::Error,
            "WARNING" | "MANDATORY_WARNING" => Level::Warning,
            _ => continue,
        };
        let file = files.get(Path::new(source)).copied();
        let row: u32 = if file.is_some() {
            row.parse().unwrap_or(0)
        } else {
            0
        };
        let column: u32 = column.parse().unwrap_or(0);
        // All pairing paths consume UTF-16 columns, including related
        // locations and other keys on the same line.
        let column = file
            .and_then(|index| {
                let text = sources.entry(index).or_insert_with(|| {
                    let bytes = fs::read(&staged[index].1).ok()?;
                    Some(String::from_utf8_lossy(&bytes).into_owned())
                });
                let line = text.as_ref()?.lines().nth(row.checked_sub(1)? as usize)?;
                let offset = vlie_fixtures::javac_column_offset(line, column as usize);
                u32::try_from(line[..offset].encode_utf16().count() + 1).ok()
            })
            .unwrap_or(column);
        let present = |s: &str| (s != "-").then(|| s.to_string());
        let mut diagnostic = ToolDiagnostic::new(
            file.map(|index| staged[index].0.clone())
                .unwrap_or_default(),
            row,
            column,
            key.to_string(),
            level,
        );
        diagnostic.fragment = present(fragment);
        diagnostic.kind = present(symbol).map(|k| k.trim_start_matches("kindname.").to_string());
        diagnostics.push(diagnostic);
    }
    let judged = judged.context("the verdict helper doesn't say whether javac judged the files")?;
    Ok((diagnostics, judged))
}

fn join_paths(paths: &[PathBuf]) -> Result<std::ffi::OsString> {
    std::env::join_paths(paths).context("joining a path list")
}

/// Writes the generated project: the example's own sources as one module at
/// the example's language level and javac arguments with its module path
/// and the arguments its layout adds, which Vlie reads as javac does
/// (ADR-0535, ADR-0547), each source module of its layout beside it, the
/// classes and jars it built on the module's classpath, and every lint on.
/// Every module shares the arguments, because javac compiles them in one
/// run: the example's own files compile in the multi-module mode a module
/// source path selects, as javac compiles them.
pub fn write_project(
    project: &Path,
    stage: &Path,
    options: &Options,
    build: &Build,
) -> Result<ProjectConfig> {
    let mut java_compiler_args = options.javac.clone();
    java_compiler_args.extend(build.javac_args.iter().cloned());
    if !build.module_path.is_empty() {
        java_compiler_args.push("--module-path".to_string());
        java_compiler_args.push(
            join_paths(&build.module_path)?
                .to_string_lossy()
                .into_owned(),
        );
    }
    let compiler = CompilerConfig {
        java_release: options.release,
        java_source: options.source,
        java_target: None,
        kotlin_version: None,
        kotlin_api_version: None,
        kotlin_language_version: None,
        kotlin_plugin_ids: Vec::new(),
        annotation_processors: Vec::new(),
        java_compiler_args,
        java_compiler_command_line: false,
        kotlin_compiler_args: Vec::new(),
    };
    let source_root = |path: &Path| SourceRootConfig {
        path: path.to_string_lossy().into_owned(),
        kind: "source".to_string(),
        language: Some("java".to_string()),
        generated: false,
        package_prefix: None,
        excludes: Vec::new(),
    };
    let dependencies: Vec<DependencyConfig> = build
        .dependencies
        .iter()
        .enumerate()
        .map(|(i, path)| DependencyConfig {
            id: format!("oracle:dep{i}"),
            group: "oracle".to_string(),
            artifact: format!("dep{i}"),
            version: "0".to_string(),
            classifier: None,
            path: path.to_string_lossy().into_owned(),
            source_path: None,
            scope: "compile".to_string(),
            direct: true,
        })
        .collect();
    let edge = |id: &str| ModuleDepConfig {
        id: id.to_string(),
        scope: "compile".to_string(),
        exported: false,
        compilation: None,
    };
    let source_ids: Vec<String> = build
        .source_modules
        .iter()
        .map(|(name, _, _)| format!(":{name}"))
        .collect();
    let module = |id: String,
                  roots: Vec<SourceRootConfig>,
                  deps: Vec<ModuleDepConfig>,
                  java_module: Option<JavaModulePlacement>| ModuleConfig {
        display_name: Some(id.trim_start_matches(':').to_string()),
        path: roots.first().map(|r| r.path.clone()),
        id,
        source_roots: roots,
        dependencies: dependencies.clone(),
        dependency_refs: Vec::new(),
        module_deps: deps,
        compiler: Some(compiler.clone()),
        compilations: Vec::new(),
        java_module,
        declared_java_module: None,
        coordinates: None,
        exported_classpath: Vec::new(),
        exported_classpath_incomplete: false,
        unresolved_dependencies: Vec::new(),
    };
    let mut modules = vec![module(
        ":example".to_string(),
        std::iter::once(stage)
            .chain(build.patch_roots.iter().map(PathBuf::as_path))
            .map(source_root)
            .collect(),
        source_ids.iter().map(|id| edge(id)).collect(),
        None,
    )];
    for ((_, path, placement), id) in build.source_modules.iter().zip(&source_ids) {
        let deps = source_ids
            .iter()
            .filter(|other| *other != id)
            .map(|other| edge(other))
            .collect();
        modules.push(module(
            id.clone(),
            vec![source_root(path)],
            deps,
            placement.clone(),
        ));
    }
    let config = ProjectConfig {
        model_features: 0,
        module_edges_complete: Some(true),
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        build_files: None,
        // The current schema, whose `java_release` is a `--release` level: a
        // version-1 file loads it as `-source`, and the JDK's `ct.sym` view
        // of the release would go unread.
        version: PROJECT_CONFIG_VERSION,
        synced_at: None,
        build_system: Some("oracle".to_string()),
        working_set: Vec::new(),
        modules,
        jar_pool: Vec::new(),
    };
    write_project_config(project, &config).context("writing .vlie/project.json")?;
    fs::write(
        project.join(".vlie.toml"),
        super::lints_toml(
            &options.disabled_lints,
            &options.option_lints,
            options.compiler,
        ),
    )
    .with_context(|| format!("writing {}", project.join(".vlie.toml").display()))?;
    Ok(config)
}

/// Runs an example's compilation with processors once more through the
/// capture plugin, as `vlie sync` runs a build's, and writes the project's
/// `.vlie/captured.json`, so Vlie reports what only a running processor
/// produces from the captured path (ADR-0592).
fn capture(
    kit: &CaptureKit,
    project: &Path,
    config: &ProjectConfig,
    command_args: &[std::ffi::OsString],
) -> Result<()> {
    let kit = CaptureKit {
        dir: project.join("capture"),
        ..kit.clone()
    };
    fs::create_dir_all(&kit.dir)?;
    let mut command = CaptureKit::apply_or_clear_request(
        Some(&kit),
        vlie_core::ProcessRequest::new(&kit.wrapper),
    )
    .command();
    command
        .current_dir(project.join("src"))
        .args(command_args)
        .output()
        .with_context(|| format!("running {}", kit.wrapper.display()))?;
    vlie_sync_dispatch::sync::capture::collect(project, config, &kit)
        .with_context(|| format!("collecting the capture of {}", project.display()))?;
    Ok(())
}
