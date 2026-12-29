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
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use anyhow::{Context, Result};
use rayon::prelude::*;
use serde::Serialize;
use vlie_project::sync::capture::CaptureKit;
use vlie_project::sync::{
    CompilerConfig, DependencyConfig, JavaModulePlacement, ModuleConfig, ModuleDepConfig,
    PROJECT_CONFIG_VERSION, ProjectConfig, SourceRootConfig, write_project_config,
};
use walkdir::WalkDir;

use super::parse::{ToolDiagnostic, parse_vlie_line};
use super::{KeyMap, check_command};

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
struct Options {
    /// javac's arguments, as the driver passes them.
    javac: Vec<String>,
    /// The `--release` the example compiles at.
    release: Option<u8>,
    /// The `-source` the example compiles at.
    source: Option<u8>,
    preview: bool,
    /// The javac lint categories the example turns off, `-Xlint:-removal`.
    disabled_lints: Vec<String>,
    /// The javac options it passes that turn diagnostics on, `-Xdoclint`,
    /// which turn on the Vlie codes whose lint category names the option.
    option_lints: Vec<String>,
}

/// Parses an example's `// options:` words, with `${jdk.version}` replaced
/// by the pinned release, as the driver replaces it with its own.
fn parse_options(words: &[&str], jdk_major: &str) -> Options {
    let mut options = Options::default();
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
struct Example {
    name: String,
    /// The example's directory, or the directory holding a one-file example.
    root: PathBuf,
    /// The Java files outside every role directory, relative to `root`.
    sources: Vec<PathBuf>,
    /// The ones among `sources` that hold a declaration, which the driver
    /// compiles beside a module source path or a patch.
    declaring: Vec<PathBuf>,
    /// Each role directory, relative to `root`, with its Java files.
    roles: BTreeMap<&'static str, (PathBuf, Vec<PathBuf>)>,
    /// The error and warning keys its comments name, bare, as
    /// `cant.resolve.location`.
    keys: BTreeSet<String>,
    /// The words of its last `// options:` line.
    options: Vec<String>,
    /// The words of its `// run:` line.
    run: Vec<String>,
}

impl Example {
    /// Why the oracle doesn't run the example, if it doesn't: a driver mode
    /// that compiles through a file manager simulating a read or write
    /// failure, which no source tree reproduces. An example with a hidden
    /// `-XD` option runs, with the option passed to javac and to Vlie's
    /// project as a compiler argument (REQ-6808).
    fn skip_reason(&self) -> Option<String> {
        let mode = self.run.first().map(String::as_str);
        (mode == Some("jsr199") && self.run.iter().any(|w| w == "-filemanager"))
            .then(|| format!("// run: {}", self.run.join(" ")))
    }
}

/// Reads every example under `dir`, in name order.
fn read_examples(dir: &Path) -> Result<Vec<Example>> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir() || p.extension().is_some_and(|x| x == "java"))
        .collect();
    entries.sort();
    let mut examples = Vec::new();
    for entry in entries {
        let (root, files) = if entry.is_dir() {
            let files: Vec<PathBuf> = WalkDir::new(&entry)
                .sort_by_file_name()
                .into_iter()
                .filter_map(Result::ok)
                .filter(|e| e.file_type().is_file())
                .map(|e| e.into_path())
                .filter(|p| p.extension().is_some_and(|x| x == "java"))
                .filter_map(|p| p.strip_prefix(&entry).ok().map(Path::to_path_buf))
                .collect();
            (entry.clone(), files)
        } else {
            let name = entry.file_name().map(PathBuf::from).unwrap_or_default();
            (dir.to_path_buf(), vec![name])
        };
        if files.is_empty() {
            continue;
        }
        let mut example = Example {
            name: entry
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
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
fn role_of(file: &Path) -> Option<(&'static str, PathBuf)> {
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
fn read_header(text: &str, example: &mut Example) {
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
fn declares(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.trim_start();
        line.starts_with(|c: char| c.is_ascii_alphabetic())
            || line
                .strip_prefix('@')
                .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_alphabetic()))
    })
}

/// What Vlie reports on the line of one javac diagnostic.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Verdict {
    /// A Vlie diagnostic on the line has a code whose descriptor names the
    /// key, and marks javac's position.
    Match,
    /// A Vlie diagnostic on the line has a code whose descriptor names the
    /// key, but none such marks javac's position, and none of them marks
    /// another javac diagnostic of its codes there instead (ADR-0531).
    Misplaced,
    /// Vlie reports on the line, with no code that names the key.
    WrongCode,
    /// A descriptor names the key, but Vlie reports nothing on the line, or
    /// reports it there only where it answers another javac diagnostic.
    Missed,
    /// Vlie reports nothing on the line, and no descriptor names the key.
    NoCode,
}

/// One javac diagnostic and what Vlie reported on its line.
#[derive(Debug, Serialize)]
struct Line {
    file: String,
    line: u32,
    key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    fragment: Option<String>,
    verdict: Verdict,
    vlie: Vec<String>,
}

/// One example's comparison.
#[derive(Debug, Serialize)]
struct ExampleReport {
    name: String,
    /// The keys the example's comments name.
    declared: Vec<String>,
    /// Declared keys javac didn't report, which say the comparison compiled
    /// the example otherwise than javac's test does.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    not_reported: Vec<String>,
    /// A step before the comparison that javac failed, such as compiling a
    /// processor, with its output.
    #[serde(skip_serializing_if = "Option::is_none")]
    setup_failure: Option<String>,
    lines: Vec<Line>,
    /// Vlie's diagnostics on lines javac reports nothing on.
    vlie_only: Vec<String>,
    /// Vlie's diagnostics of files javac never parsed, because it stopped
    /// at its options, which no javac line judges (ADR-0590).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    unjudged: Vec<String>,
}

/// Per key, how many javac diagnostics with it got each verdict.
#[derive(Debug, Default, Serialize)]
struct KeyTally {
    verdicts: BTreeMap<Verdict, usize>,
    examples: BTreeSet<String>,
}

#[derive(Debug, Serialize)]
struct Report {
    javac: String,
    examples: usize,
    skipped: BTreeMap<String, String>,
    keys: BTreeMap<String, KeyTally>,
    vlie_only: BTreeMap<String, usize>,
    /// Vlie's diagnostics of files javac never parsed, by code.
    unjudged: BTreeMap<String, usize>,
    results: Vec<ExampleReport>,
}

/// The tools and inputs every example's run shares.
struct Tools<'a> {
    jdk: &'a Path,
    javac: PathBuf,
    jar: PathBuf,
    vlie: &'a Path,
    key_map: KeyMap,
    jdk_major: String,
    /// The `java` launcher that runs the verdict helper.
    java: PathBuf,
    /// The verdict helper, which compiles through javac's compiler interface
    /// as the driver does and prints each diagnostic with its file's full path.
    helper: &'a Path,
    /// The capture plugin an example with processors compiles with once
    /// more, as `vlie sync` compiles a build (ADR-0592); `None` when the JDK
    /// couldn't build it.
    capture: Option<CaptureKit>,
}

/// Runs the comparison over the examples in `dir` and writes the report to
/// `out`.
pub(crate) fn run(
    dir: &Path,
    jdk: &Path,
    version: &str,
    vlie: &Path,
    helper: &Path,
    work: &Path,
    out: &Path,
) -> Result<()> {
    if work.exists() {
        fs::remove_dir_all(work).with_context(|| format!("clearing {}", work.display()))?;
    }
    fs::create_dir_all(work)?;
    let examples = read_examples(dir)?;
    let tools = Tools {
        jdk,
        javac: crate::jdk::javac(jdk),
        jar: jdk.join("bin").join("jar"),
        vlie,
        key_map: KeyMap::from_descriptors(),
        jdk_major: version.split('.').next().unwrap_or(version).to_string(),
        java: jdk.join("bin").join("java"),
        helper,
        capture: CaptureKit::prepare(jdk),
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

    let results: Vec<Result<ExampleReport>> = runnable
        .par_iter()
        .map(|example| compare_example(example, &tools, work))
        .collect();
    let mut report = Report {
        javac: version.to_string(),
        examples: examples.len(),
        skipped,
        keys: BTreeMap::new(),
        vlie_only: BTreeMap::new(),
        unjudged: BTreeMap::new(),
        results: Vec::new(),
    };
    for result in results {
        let result = result?;
        for line in &result.lines {
            let tally = report.keys.entry(line.key.clone()).or_default();
            *tally.verdicts.entry(line.verdict).or_default() += 1;
            tally.examples.insert(result.name.clone());
        }
        for code in &result.vlie_only {
            *report.vlie_only.entry(code.clone()).or_default() += 1;
        }
        for code in &result.unjudged {
            *report.unjudged.entry(code.clone()).or_default() += 1;
        }
        report.results.push(result);
    }

    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(out, serde_json::to_string_pretty(&report)?)
        .with_context(|| format!("writing {}", out.display()))?;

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
    println!(
        "oracle: {} example(s), {} run, {} skipped, {} with a failed setup step; javac {}",
        report.examples,
        report.results.len(),
        report.skipped.len(),
        setup_failures,
        report.javac
    );
    for verdict in [
        Verdict::Match,
        Verdict::Misplaced,
        Verdict::WrongCode,
        Verdict::Missed,
        Verdict::NoCode,
    ] {
        println!(
            "{verdict:?}: {} javac diagnostic(s) over {} key(s)",
            totals.get(&verdict).copied().unwrap_or(0),
            keys_with(verdict)
        );
    }
    println!(
        "vlie-only: {} diagnostic(s) on lines javac reports nothing on",
        report.vlie_only.values().sum::<usize>()
    );
    println!(
        "unjudged: {} diagnostic(s) on files javac stopped before reading",
        report.unjudged.values().sum::<usize>()
    );
    for (name, reason) in &report.skipped {
        println!("skipped: {name} ({reason})");
    }
    println!("report: {}", out.display());
    Ok(())
}

/// javac with the flags every run of the oracle passes, run from `dir`.
fn javac_command(javac: &Path, dir: &Path) -> Command {
    let mut command = Command::new(javac);
    command.current_dir(dir).args([
        "-XDrawDiagnostics",
        "-Xmaxerrs",
        "1000",
        "-Xmaxwarns",
        "1000",
    ]);
    command
}

/// The javac and Vlie inputs one example's driver layout produces.
#[derive(Default)]
struct Build {
    /// Class path entries for the main compilation.
    class_path: Vec<PathBuf>,
    /// Module path entries for the main compilation.
    module_path: Vec<PathBuf>,
    /// The arguments the layout adds to the main compilation.
    javac_args: Vec<String>,
    /// The files the main compilation compiles, staged.
    files: Vec<PathBuf>,
    /// Class directories and jars the generated project puts on the example
    /// module's classpath.
    dependencies: Vec<PathBuf>,
    /// Source modules beside the example's own: one module per directory of
    /// a module source path, each with its module. A source path is no
    /// module: its `-sourcepath` argument reaches the generated project's
    /// compiler arguments with the layout's other arguments (ADR-0570).
    source_modules: Vec<(String, PathBuf, Option<JavaModulePlacement>)>,
    /// Each patched module's directory, a source root of the example's own
    /// module, because javac compiles it with the example's files.
    patch_roots: Vec<PathBuf>,
    /// A step before the main compilation that javac failed.
    failure: Option<String>,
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
        build
            .failure
            .get_or_insert_with(String::new)
            .push_str(&format!("{step}: {text}\n"));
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
            for module in fs::read_dir(&target)?.filter_map(Result::ok) {
                build.dependencies.push(module.path());
            }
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
        for module in fs::read_dir(roles.join(dir))?.filter_map(Result::ok) {
            if module.path().is_dir() {
                let name = module.file_name().to_string_lossy().into_owned();
                let placement = JavaModulePlacement::SourcePath { name: name.clone() };
                build
                    .source_modules
                    .push((name, module.path(), Some(placement)));
            }
        }
    }
    if let Some((dir, files)) = example.roles.get("patchmodule") {
        for module in fs::read_dir(roles.join(dir))?.filter_map(Result::ok) {
            let name = module.file_name().to_string_lossy().into_owned();
            build.javac_args.push("--patch-module".to_string());
            build
                .javac_args
                .push(format!("{name}={}", module.path().to_string_lossy()));
            // The `--patch-module` argument places the module's files, as
            // it does javac's (ADR-0547), and javac compiles them with the
            // example's own files, in one compilation (ADR-0545).
            build.patch_roots.push(module.path());
        }
        build.files = staged(files);
        build.files.extend(own(&example.declaring));
    }
    Ok(build)
}

/// Compiles one example with javac and Vlie and pairs their lines.
fn compare_example(example: &Example, tools: &Tools<'_>, work: &Path) -> Result<ExampleReport> {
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
    if processors && let Some(kit) = &tools.capture {
        let mut args = javac_args.clone();
        args.push("-d".into());
        args.push(out.join("captured-classes").into());
        args.extend(build.files.iter().map(Into::into));
        fs::create_dir_all(out.join("captured-classes"))?;
        capture(kit, &project, &config, &args)?;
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
    let (compiler, parsed) = parse_helper(&String::from_utf8_lossy(&verdict.stdout), &staged_files);

    let checked = check_command(tools.vlie)
        .args(["--jobs", "1", "--config"])
        .arg(project.join(".vlie.toml"))
        .arg("--project")
        .arg(&project)
        .current_dir(&project)
        .env("JAVA_HOME", tools.jdk)
        .env("VLIE_NO_DAEMON", "1")
        .output()
        .with_context(|| format!("running {}", tools.vlie.display()))?;
    let canonical_project = project.canonicalize().unwrap_or(project.clone());
    let relative = |file: &str| -> Option<String> {
        let path = PathBuf::from(file);
        let path = if path.is_absolute() {
            path
        } else {
            project.join(path)
        };
        let path = path.canonicalize().unwrap_or(path);
        Some(
            path.strip_prefix(&canonical_project)
                .ok()?
                .to_string_lossy()
                .replace('\\', "/"),
        )
    };
    let ours: Vec<ToolDiagnostic> = String::from_utf8_lossy(&checked.stdout)
        .lines()
        .filter_map(parse_vlie_line)
        .filter_map(|mut d| {
            d.file = relative(&d.file)?;
            d.related.retain_mut(|r| match relative(&r.file) {
                Some(file) => {
                    r.file = file;
                    true
                }
                None => false,
            });
            Some(d)
        })
        .collect();

    // javac that parsed no file stopped at its options and judged no file
    // (ADR-0590).
    let judged_files = parsed != Some(0);
    let mut report = pair(example, &compiler, &ours, &tools.key_map, judged_files);
    report.setup_failure = build.failure;
    if !verdict.status.success() && compiler.is_empty() {
        report
            .setup_failure
            .get_or_insert_with(String::new)
            .push_str(&format!(
                "helper: {}\n",
                String::from_utf8_lossy(&verdict.stderr).trim()
            ));
    }
    Ok(report)
}

/// The verdict helper's diagnostics, each naming its staged file by the name
/// the report uses. One that names no file, such as an option's warning, has
/// no position, so it gets an empty file name and line 0, which a
/// compilation-level Vlie diagnostic pairs with (REQ-9998).
fn parse_helper(text: &str, staged: &[(String, PathBuf)]) -> (Vec<ToolDiagnostic>, Option<u32>) {
    let mut diagnostics = Vec::new();
    let mut parsed = None;
    for line in text.lines() {
        let cells: Vec<&str> = line.split('\t').collect();
        let [source, row, column, kind, key, fragment, symbol] = cells[..] else {
            continue;
        };
        if key == "vlie.verdict.parsed" {
            parsed = fragment.parse().ok();
            continue;
        }
        let level = match kind {
            "ERROR" => super::parse::Level::Error,
            "WARNING" | "MANDATORY_WARNING" => super::parse::Level::Warning,
            _ => continue,
        };
        let file = staged.iter().find(|(_, path)| {
            let canonical = path.canonicalize().unwrap_or(path.clone());
            Path::new(source) == path.as_path() || Path::new(source) == canonical
        });
        let row: u32 = if file.is_some() {
            row.parse().unwrap_or(0)
        } else {
            0
        };
        let column: u32 = column.parse().unwrap_or(0);
        // All pairing paths consume UTF-16 columns, including related
        // locations and other keys on the same line.
        let column = file
            .and_then(|(_, path)| fs::read_to_string(path).ok())
            .and_then(|source| {
                let line = source.lines().nth(row.checked_sub(1)? as usize)?;
                let offset = vlie_common::javac_column_offset(line, column as usize);
                u32::try_from(line[..offset].encode_utf16().count() + 1).ok()
            })
            .unwrap_or(column);
        let present = |s: &str| (s != "-").then(|| s.to_string());
        let mut diagnostic = ToolDiagnostic::new(
            file.map(|(name, _)| name.clone()).unwrap_or_default(),
            row,
            column,
            key.to_string(),
            level,
        );
        diagnostic.fragment = present(fragment);
        diagnostic.kind = present(symbol).map(|k| k.trim_start_matches("kindname.").to_string());
        diagnostics.push(diagnostic);
    }
    (diagnostics, parsed)
}

fn join_paths(paths: &[PathBuf]) -> Result<std::ffi::OsString> {
    std::env::join_paths(paths).context("joining a path list")
}

/// Pairs javac's diagnostics with Vlie's by file and line.
fn pair(
    example: &Example,
    compiler: &[ToolDiagnostic],
    ours: &[ToolDiagnostic],
    key_map: &KeyMap,
    judged_files: bool,
) -> ExampleReport {
    // Line 0 is no position: javac's diagnostic of a compilation as a whole,
    // which pairs with Vlie's of the module whatever file each names
    // (REQ-9998).
    let same_place =
        |o: &ToolDiagnostic, file: &str, line: u32| o.line == line && (line == 0 || o.file == file);
    let at = |file: &str, line: u32| -> Vec<String> {
        let mut codes: Vec<String> = ours
            .iter()
            .filter(|d| same_place(d, file, line))
            .map(|d| d.key.clone())
            .collect();
        codes.sort();
        codes.dedup();
        codes
    };
    let mut lines = Vec::new();
    let mut reported = BTreeSet::new();
    for d in compiler {
        let bare = d
            .key
            .strip_prefix("compiler.err.")
            .or_else(|| d.key.strip_prefix("compiler.warn."))
            .unwrap_or(&d.key)
            .to_string();
        reported.insert(bare.clone());
        let vlie = at(&d.file, d.line);
        let codes = key_map.codes_of(d);
        let marks = |codes: &[String]| {
            ours.iter().any(|o| {
                o.file == d.file
                    && o.line == d.line
                    && codes.contains(&o.key)
                    && o.marks((d.line, d.column))
            })
        };
        // A diagnostic of a matching code that marks another javac
        // diagnostic of its codes on the line answers that one, so this one
        // is missed, not misplaced: javac reported two there and Vlie one.
        let answers_another = |o: &ToolDiagnostic| {
            compiler.iter().any(|c| {
                !std::ptr::eq(c, d)
                    && c.file == d.file
                    && c.line == d.line
                    && o.marks((c.line, c.column))
                    && key_map
                        .codes_of(c)
                        .is_some_and(|other| other.contains(&o.key))
            })
        };
        let misplaced = |codes: &[String]| {
            ours.iter().any(|o| {
                o.file == d.file
                    && o.line == d.line
                    && codes.contains(&o.key)
                    && !answers_another(o)
            })
        };
        // A code whose descriptor names two javac keys answers javac's
        // diagnostic of the other key on the line, where javac follows one
        // error with a second that a Vlie diagnostic doesn't repeat, such as
        // `illegal.qual.not.icls` after `qualified.new.of.static.class`. A
        // second diagnostic of the same key stays missed, because it may be
        // an independent error.
        let follows_another_key = |codes: &[String]| {
            ours.iter().any(|o| {
                o.file == d.file
                    && o.line == d.line
                    && codes.contains(&o.key)
                    && compiler.iter().any(|c| {
                        !std::ptr::eq(c, d)
                            && c.file == d.file
                            && c.line == d.line
                            && c.key != d.key
                            && o.marks((c.line, c.column))
                            && key_map
                                .codes_of(c)
                                .is_some_and(|other| other.contains(&o.key))
                    })
            })
        };
        // javac reports some locations a warning follows as diagnostics of
        // their own key, such as `possible.this.escape.location` after
        // `possible.this.escape`, where Vlie gives one diagnostic related
        // locations. A related location answers such a diagnostic when the
        // Vlie diagnostic answers javac's diagnostic of another key at its
        // own position; a second diagnostic of the same key, such as a second
        // `already.defined`, needs a Vlie diagnostic of its own.
        let related_marks = |codes: &[String]| {
            ours.iter().any(|o| {
                codes.contains(&o.key)
                    && o.related
                        .iter()
                        .any(|r| r.marks(&d.file, (d.line, d.column)))
                    && compiler.iter().any(|c| {
                        c.key != d.key
                            && c.file == o.file
                            && o.marks((c.line, c.column))
                            && key_map
                                .codes_of(c)
                                .is_some_and(|other| other.contains(&o.key))
                    })
            })
        };
        let verdict = match codes {
            // javac gives no place to compare, as when it reports a bad
            // class file a processor generated in a later round, so a Vlie
            // diagnostic of the code anywhere answers it (REQ-9998).
            Some(codes) if d.line == 0 && ours.iter().any(|o| codes.contains(&o.key)) => {
                Verdict::Match
            }
            Some(codes) if marks(codes) => Verdict::Match,
            Some(codes) if follows_another_key(codes) => Verdict::Match,
            Some(codes) if related_marks(codes) => Verdict::Match,
            Some(codes) if misplaced(codes) => Verdict::Misplaced,
            Some(codes) if vlie.iter().any(|c| codes.contains(c)) => Verdict::Missed,
            // Every position-less diagnostic shares line 0, so another code
            // there answers another of them, not this one.
            _ if !vlie.is_empty() && d.line != 0 => Verdict::WrongCode,
            Some(_) => Verdict::Missed,
            None => Verdict::NoCode,
        };
        lines.push(Line {
            file: d.file.clone(),
            line: d.line,
            key: bare,
            fragment: d.fragment.clone(),
            verdict,
            vlie,
        });
    }
    let (unjudged, vlie_only): (Vec<&ToolDiagnostic>, Vec<&ToolDiagnostic>) = ours
        .iter()
        .filter(|o| {
            !compiler.iter().any(|c| {
                same_place(o, &c.file, c.line)
                    || (c.line == 0
                        && key_map
                            .codes_of(c)
                            .is_some_and(|codes| codes.contains(&o.key)))
            })
        })
        .partition(|o| !judged_files && !o.file.is_empty() && o.line != 0);
    ExampleReport {
        name: example.name.clone(),
        declared: example.keys.iter().cloned().collect(),
        not_reported: example.keys.difference(&reported).cloned().collect(),
        setup_failure: None,
        lines,
        vlie_only: vlie_only.iter().map(|o| o.key.clone()).collect(),
        unjudged: unjudged.iter().map(|o| o.key.clone()).collect(),
    }
}

/// Writes the generated project: the example's own sources as one module at
/// the example's language level and javac arguments with its module path
/// and the arguments its layout adds, which Vlie reads as javac does
/// (ADR-0535, ADR-0547), each source module of its layout beside it, the
/// classes and jars it built on the module's classpath, and every lint on.
/// Every module shares the arguments, because javac compiles them in one
/// run: the example's own files compile in the multi-module mode a module
/// source path selects, as javac compiles them.
fn write_project(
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
        super::lints_toml(&options.disabled_lints, &options.option_lints),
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
    let mut command = Command::new(&kit.wrapper);
    kit.apply(&mut command);
    command
        .current_dir(project.join("src"))
        .args(command_args)
        .output()
        .with_context(|| format!("running {}", kit.wrapper.display()))?;
    vlie_project::sync::capture::collect(project, config, &kit);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An example's model states that its module edges are all recorded.
    #[test]
    fn an_examples_model_states_edge_completeness() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".vlie")).unwrap();
        let options = parse_options(&[], "25");

        let config = write_project(dir.path(), dir.path(), &options, &Build::default()).unwrap();

        assert_eq!(config.module_edges_complete, Some(true));
    }

    #[test]
    fn options_keep_the_level_preview_and_lints() {
        let options = parse_options(
            &[
                "-source",
                "1.8",
                "-Xlint:-options",
                "--enable-preview",
                "-Xdoclint:all",
                "-Xmaxwarns",
                "1",
            ],
            "25",
        );
        assert_eq!(options.source, Some(8));
        assert!(options.preview);
        assert_eq!(options.disabled_lints, ["options"]);
        assert_eq!(options.option_lints, ["-Xdoclint:all"]);
        assert_eq!(
            options.javac,
            [
                "-source",
                "1.8",
                "-Xlint:-options",
                "--enable-preview",
                "-Xdoclint:all"
            ]
        );
    }

    fn example(name: &str, keys: &[&str], options: &[&str], run: &[&str]) -> Example {
        Example {
            name: name.into(),
            root: PathBuf::new(),
            sources: Vec::new(),
            declaring: Vec::new(),
            roles: BTreeMap::new(),
            keys: keys.iter().map(|k| k.to_string()).collect(),
            options: options.iter().map(|o| o.to_string()).collect(),
            run: run.iter().map(|r| r.to_string()).collect(),
        }
    }

    /// An example with a hidden `-XD` option runs, and passes the option on
    /// as a compiler argument and an option lint; only a file manager's
    /// simulated failure is skipped.
    #[test]
    fn a_header_line_needs_no_space_after_its_slashes() {
        let mut read = example("A", &[], &[], &[]);
        read_header(
            "//key: compiler.warn.preview.feature.use\n//options: -Xlint:preview -XDforcePreview\n",
            &mut read,
        );
        assert_eq!(read.options, ["-Xlint:preview", "-XDforcePreview"]);
        assert!(read.keys.contains("preview.feature.use"));
    }

    #[test]
    fn an_example_with_a_hidden_option_runs() {
        let forced = example(
            "PreviewFilename",
            &[],
            &["-XDforcePreview", "--enable-preview"],
            &[],
        );
        assert_eq!(forced.skip_reason(), None);
        let options = parse_options(
            &["-XDfind=diamond", "-XDprocess.packages", "Unknown.Package"],
            "25",
        );
        assert_eq!(
            options.javac,
            ["-XDfind=diamond", "-XDprocess.packages", "Unknown.Package"]
        );
        assert_eq!(
            options.option_lints,
            ["-XDfind=diamond", "-XDprocess.packages"]
        );
        let file_manager = example("A", &[], &[], &["jsr199", "-filemanager", "X"]);
        assert_eq!(
            file_manager.skip_reason().as_deref(),
            Some("// run: jsr199 -filemanager X")
        );
        let plain = example("B", &[], &["-Xlint:all", "-source", "8"], &[]);
        assert_eq!(plain.skip_reason(), None);
    }

    #[cfg(unix)]
    fn scripted_example(source: &str, java: &str, vlie: &str) -> ExampleReport {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let tool = |name: &str, body: &str| {
            let path = root.join(name);
            fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        fs::write(root.join("A.java"), source).unwrap();
        let mut example = example("Example", &["already.defined"], &[], &[]);
        example.root = root.clone();
        example.sources.push("A.java".into());
        let vlie = tool("vlie", vlie);
        let tools = Tools {
            jdk: &root,
            javac: root.join("javac"),
            jar: root.join("jar"),
            vlie: &vlie,
            key_map: KeyMap::from_entries(&[("already.defined", &["J05014"])], &[], &[]),
            jdk_major: "25".into(),
            java: tool("java", java),
            helper: &root.join("JavacVerdict.java"),
            capture: None,
        };
        compare_example(&example, &tools, &root.join("work")).unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn failed_helper_is_reported_when_vlie_succeeds() {
        let report = scripted_example(
            "class A {}\n",
            "echo 'verdict startup failed' >&2; exit 1",
            "exit 0",
        );
        assert_eq!(
            report.setup_failure.as_deref(),
            Some("helper: verdict startup failed\n")
        );
    }

    #[cfg(unix)]
    #[test]
    fn failed_vlie_is_not_reported_as_helper_failure() {
        let report = scripted_example(
            "class A {}\n",
            "printf '%s\\t0\\t0\\tNOTE\\tvlie.verdict.parsed\\t1\\t-\\n' -",
            "echo 'vlie check failed' >&2; exit 1",
        );
        assert_eq!(report.setup_failure, None);
    }

    #[cfg(unix)]
    #[test]
    fn javac_columns_pair_after_tabs_and_multibyte_characters() {
        let report = scripted_example(
            "class A {\n\tint x, x;\n\tint é, é;\n}\n",
            r#"printf '%s\t2\t16\tERROR\tcompiler.err.already.defined\t-\t-\n' "$PWD/A.java"
printf '%s\t3\t16\tERROR\tcompiler.err.already.defined\t-\t-\n' "$PWD/A.java"
printf '%s\t0\t0\tNOTE\tvlie.verdict.parsed\t1\t-\n' -"#,
            r#"printf '%s\n' '{"file":"src/A.java","severity":"error","code":"J05014","range":{"start":{"line":1,"character":8},"end":{"line":1,"character":9}}}' '{"file":"src/A.java","severity":"error","code":"J05014","range":{"start":{"line":2,"character":8},"end":{"line":2,"character":9}}}'
exit 1"#,
        );
        let verdicts: Vec<Verdict> = report.lines.iter().map(|line| line.verdict).collect();
        assert_eq!(verdicts, [Verdict::Match, Verdict::Match]);
    }

    #[test]
    fn supplementary_characters_pair_using_utf16_columns() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("A.java");
        fs::write(&path, "/*😀*/\tint y;\nf(\"😀😀\", y\n\tf(\"😀😀\", y\n").unwrap();
        let staged = [("A.java".to_string(), path.clone())];
        let text = format!(
            "{0}\t1\t13\tERROR\tcompiler.err.already.defined\t-\t-\n{0}\t2\t11\tERROR\tcompiler.err.already.defined\t-\t-\n{0}\t3\t19\tERROR\tcompiler.err.already.defined\t-\t-\n",
            path.display()
        );
        let (compiler, _) = parse_helper(&text, &staged);
        let columns: Vec<u32> = compiler.iter().map(|d| d.column).collect();
        assert_eq!(columns, [12, 11, 12]);
        let report = pair(
            &example("A", &["already.defined"], &[], &[]),
            &compiler,
            &[
                diagnostic(1, 12, "J05014", Some((1, 13))),
                diagnostic(2, 11, "J05014", Some((2, 12))),
                diagnostic(3, 12, "J05014", Some((3, 13))),
            ],
            &KeyMap::from_entries(&[("already.defined", &["J05014"])], &[], &[]),
            true,
        );
        let verdicts: Vec<Verdict> = report.lines.iter().map(|line| line.verdict).collect();
        assert_eq!(verdicts, [Verdict::Match, Verdict::Match, Verdict::Match]);
    }

    fn diagnostic(line: u32, column: u32, key: &str, end: Option<(u32, u32)>) -> ToolDiagnostic {
        let mut d = ToolDiagnostic::new(
            "A.java".into(),
            line,
            column,
            key.into(),
            super::super::parse::Level::Error,
        );
        d.span = end.map(|end| super::super::parse::Span {
            end,
            reported: None,
        });
        d
    }

    /// Two javac diagnostics of one key on a line, and a Vlie diagnostic at
    /// each position: each pairs with its own.
    #[test]
    fn two_diagnostics_of_one_key_on_a_line_pair_by_position() {
        let map = KeyMap::from_entries(&[("already.defined", &["J05014"])], &[], &[]);
        let report = pair(
            &example("KindnameRecord", &["already.defined"], &[], &[]),
            &[
                diagnostic(1, 21, "compiler.err.already.defined", None),
                diagnostic(1, 10, "compiler.err.already.defined", None),
            ],
            &[
                diagnostic(1, 21, "J05014", Some((1, 22))),
                diagnostic(1, 10, "J05014", Some((1, 11))),
            ],
            &map,
            true,
        );
        let verdicts: Vec<Verdict> = report.lines.iter().map(|l| l.verdict).collect();
        assert_eq!(verdicts, [Verdict::Match, Verdict::Match]);
        assert!(report.vlie_only.is_empty());
    }

    /// javac reports a warning's location as a diagnostic of another key;
    /// Vlie's related location there answers it, and an unanswered location
    /// stays missed.
    #[test]
    fn a_related_location_answers_javacs_location_diagnostic() {
        let map = KeyMap::from_entries(
            &[
                ("possible.this.escape", &["J24011"]),
                ("possible.this.escape.location", &["J24011"]),
            ],
            &[],
            &[],
        );
        let mut ours = diagnostic(9, 20, "J24011", Some((9, 22)));
        ours.related.push(super::super::parse::Related {
            file: "A.java".into(),
            start: (13, 9),
            end: (13, 24),
        });
        let report = pair(
            &example("ThisEscape", &["possible.this.escape"], &[], &[]),
            &[
                diagnostic(9, 20, "compiler.warn.possible.this.escape", None),
                diagnostic(13, 22, "compiler.warn.possible.this.escape.location", None),
                diagnostic(17, 22, "compiler.warn.possible.this.escape.location", None),
            ],
            &[ours],
            &map,
            true,
        );
        let verdicts: Vec<Verdict> = report.lines.iter().map(|l| l.verdict).collect();
        assert_eq!(verdicts, [Verdict::Match, Verdict::Match, Verdict::Missed]);
    }

    /// A related location never answers a second diagnostic of the key its
    /// own diagnostic answers, which needs a Vlie diagnostic of its own.
    #[test]
    fn a_related_location_does_not_answer_the_same_key() {
        let map = KeyMap::from_entries(&[("already.defined", &["J05014"])], &[], &[]);
        let mut ours = diagnostic(1, 21, "J05014", Some((1, 22)));
        ours.related.push(super::super::parse::Related {
            file: "A.java".into(),
            start: (1, 10),
            end: (1, 11),
        });
        let report = pair(
            &example("KindnameRecord", &["already.defined"], &[], &[]),
            &[
                diagnostic(1, 21, "compiler.err.already.defined", None),
                diagnostic(1, 10, "compiler.err.already.defined", None),
            ],
            &[ours],
            &map,
            true,
        );
        let verdicts: Vec<Verdict> = report.lines.iter().map(|l| l.verdict).collect();
        assert_eq!(verdicts, [Verdict::Match, Verdict::Missed]);
    }

    #[test]
    fn the_release_property_and_module_options_reach_both_tools() {
        let options = parse_options(
            &[
                "--source",
                "${jdk.version}",
                "--add-exports",
                "java.base/jdk.internal.misc=ALL-UNNAMED",
                "-processor",
                "DocCommentProcessor",
                "-proc:only",
            ],
            "25",
        );
        assert_eq!(options.source, Some(25));
        assert!(
            options
                .javac
                .windows(2)
                .any(|w| w == ["--add-exports", "java.base/jdk.internal.misc=ALL-UNNAMED"])
        );
        // The driver's comment processor gives way to javac's own doclint.
        assert!(
            !options
                .javac
                .iter()
                .any(|o| o == "-processor" || o == "-proc:only")
        );
        assert_eq!(options.option_lints, ["-Xdoclint:all/private"]);
    }

    #[test]
    fn a_helper_line_names_its_staged_file_or_has_no_position() {
        let staged = vec![("src/A.java".to_string(), PathBuf::from("/s/src/A.java"))];
        let text = "/s/src/A.java\t3\t5\tERROR\tcompiler.err.dc.bad.entity\t-\t-\n\
                    -\t-1\t-1\tWARNING\tcompiler.warn.option.obsolete.source\t-\t-\n\
                    /s/src/A.java\t4\t1\tNOTE\tcompiler.note.unchecked.filename\t-\t-\n\
                    -\t0\t0\tNOTE\tvlie.verdict.parsed\t1\t-\n";
        let (diagnostics, parsed) = parse_helper(text, &staged);
        assert_eq!(parsed, Some(1));
        assert_eq!(diagnostics.len(), 2);
        assert_eq!(diagnostics[0].file, "src/A.java");
        assert_eq!(diagnostics[0].key, "compiler.err.dc.bad.entity");
        assert_eq!((diagnostics[1].file.as_str(), diagnostics[1].line), ("", 0));
    }

    /// REQ-9998: javac's diagnostic with no position pairs with Vlie's
    /// compilation-level diagnostic of a code naming its key, whatever file
    /// each names, and the Vlie one is then no Vlie-only line.
    #[test]
    fn a_position_less_javac_line_pairs_with_a_compilation_diagnostic() {
        let example = example("UnsupportedEncoding", &["unsupported.encoding"], &[], &[]);
        let javac = [diagnostic(0, 0, "compiler.err.unsupported.encoding", None)];
        let mut ours = diagnostic(0, 0, "J33001", None);
        ours.file = ".vlie/project.json".to_string();
        let report = pair(&example, &javac, &[ours], &KeyMap::from_descriptors(), true);
        assert_eq!(report.lines[0].verdict, Verdict::Match);
        assert!(report.vlie_only.is_empty());
    }

    #[test]
    fn a_role_directory_is_found_at_any_depth() {
        assert_eq!(
            role_of(Path::new("modulesourcepath/m/module-info.java")),
            Some(("modulesourcepath", PathBuf::from("modulesourcepath")))
        );
        assert_eq!(role_of(Path::new("p/A.java")), None);
    }

    #[test]
    fn a_file_of_comments_declares_nothing() {
        assert!(!declares("// key: compiler.err.x\n/* note */\n"));
        assert!(declares("// key: compiler.err.x\n@Deprecated class A {}\n"));
    }

    /// The driver reads `//key:` and `//options:` with no space after `//`.
    #[test]
    fn a_header_line_needs_no_space_after_the_slashes() {
        let mut example = Example {
            name: "E".into(),
            root: PathBuf::new(),
            sources: Vec::new(),
            declaring: Vec::new(),
            roles: BTreeMap::new(),
            keys: BTreeSet::new(),
            options: Vec::new(),
            run: Vec::new(),
        };
        read_header(
            "//key: compiler.err.x.y\n//options:--add-reads=a=ALL-UNNAMED\n  // run: simple\n",
            &mut example,
        );
        assert_eq!(example.keys, ["x.y".to_string()].into());
        assert_eq!(example.options, ["--add-reads=a=ALL-UNNAMED"]);
        assert_eq!(example.run, ["simple"]);
    }

    /// A code naming two javac keys, javac reporting both on a line and one
    /// Vlie diagnostic marking the first: the code answers the second too.
    #[test]
    fn a_code_naming_two_keys_answers_javacs_second_diagnostic_on_a_line() {
        let map = KeyMap::from_entries(
            &[
                ("qualified.new.of.static.class", &["J07004"]),
                ("illegal.qual.not.icls", &["J07004"]),
            ],
            &[],
            &[],
        );
        let example = Example {
            name: "Qualified.java".into(),
            root: PathBuf::new(),
            sources: Vec::new(),
            declaring: Vec::new(),
            roles: BTreeMap::new(),
            keys: [
                "qualified.new.of.static.class".to_string(),
                "illegal.qual.not.icls".to_string(),
            ]
            .into(),
            options: Vec::new(),
            run: Vec::new(),
        };
        let at = |column, key: &str| {
            ToolDiagnostic::new(
                "A.java".into(),
                1,
                column,
                key.into(),
                super::super::parse::Level::Error,
            )
        };
        let mut ours = at(11, "J07004");
        ours.span = Some(super::super::parse::Span {
            end: (1, 12),
            reported: None,
        });
        let report = pair(
            &example,
            &[
                at(11, "compiler.err.qualified.new.of.static.class"),
                at(21, "compiler.err.illegal.qual.not.icls"),
            ],
            &[ours],
            &map,
            true,
        );
        let verdicts: Vec<Verdict> = report.lines.iter().map(|l| l.verdict).collect();
        assert_eq!(verdicts, [Verdict::Match, Verdict::Match]);
    }

    /// Two javac diagnostics of one code on a line, and one Vlie diagnostic
    /// marking the first: the second is missed, not misplaced.
    #[test]
    fn a_second_javac_diagnostic_on_a_line_is_missed() {
        let map = KeyMap::from_entries(&[("already.defined", &["J05014"])], &[], &[]);
        let example = Example {
            name: "Twice.java".into(),
            root: PathBuf::new(),
            sources: Vec::new(),
            declaring: Vec::new(),
            roles: BTreeMap::new(),
            keys: ["already.defined".to_string()].into(),
            options: Vec::new(),
            run: Vec::new(),
        };
        let at = |column, key: &str| {
            ToolDiagnostic::new(
                "A.java".into(),
                1,
                column,
                key.into(),
                super::super::parse::Level::Error,
            )
        };
        let mut ours = at(21, "J05014");
        ours.span = Some(super::super::parse::Span {
            end: (1, 22),
            reported: None,
        });
        let report = pair(
            &example,
            &[
                at(21, "compiler.err.already.defined"),
                at(10, "compiler.err.already.defined"),
            ],
            &[ours],
            &map,
            true,
        );
        let verdicts: Vec<Verdict> = report.lines.iter().map(|l| l.verdict).collect();
        assert_eq!(verdicts, [Verdict::Match, Verdict::Missed]);
    }

    #[test]
    fn a_line_pairs_by_the_key_its_codes_name() {
        let map = KeyMap::from_entries(&[("cant.resolve", &["J06001"])], &[], &[]);
        let example = Example {
            name: "CantResolve.java".into(),
            root: PathBuf::new(),
            sources: Vec::new(),
            declaring: Vec::new(),
            roles: BTreeMap::new(),
            keys: ["cant.resolve".to_string()].into(),
            options: Vec::new(),
            run: Vec::new(),
        };
        let javac = |line, key: &str| {
            ToolDiagnostic::new(
                "A.java".into(),
                line,
                1,
                format!("compiler.err.{key}"),
                super::super::parse::Level::Error,
            )
        };
        let vlie = |line, code: &str| {
            ToolDiagnostic::new(
                "A.java".into(),
                line,
                1,
                code.into(),
                super::super::parse::Level::Error,
            )
        };
        let report = pair(
            &example,
            &[
                javac(1, "cant.resolve"),
                javac(2, "cant.resolve"),
                javac(3, "cant.resolve"),
                javac(4, "not.stmt"),
            ],
            &[vlie(1, "J06001"), vlie(2, "J01001"), vlie(9, "J01001")],
            &map,
            true,
        );
        let verdicts: Vec<Verdict> = report.lines.iter().map(|l| l.verdict).collect();
        assert_eq!(
            verdicts,
            [
                Verdict::Match,
                Verdict::WrongCode,
                Verdict::Missed,
                Verdict::NoCode
            ]
        );
        assert_eq!(report.vlie_only, ["J01001"]);
        assert!(report.not_reported.is_empty());
    }
}
