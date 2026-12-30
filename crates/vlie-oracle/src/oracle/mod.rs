// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask oracle` — compare `vlie check` with `javac` and `kotlinc`
//! on the same files (ADR-0395).
//!
//! The oracle copies the given Java and Kotlin files into a scratch
//! directory under `target/oracle`, compiles them in one `javac -Xlint:all`
//! run per set of distinct file names and one `kotlinc` run, runs
//! `vlie check` at warning level on the copy inside a generated
//! `.vlie/project.json`, and writes one report that pairs the errors and
//! warnings by file and line. It reads its inputs where they are and copies
//! nothing into the repository.

mod examples;
mod keymap;
mod kotlin_testdata;
mod parse;
mod project;
mod report;
mod test_dependencies;
mod type_records;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use vlie_common::inferred_types::TypeRecord;

use anyhow::{Context, Result, bail};
use clap::Args;
use rayon::prelude::*;
use vlie_common::{FixtureCompiler, KotlinVersion, ReferencePins, fixture_header_line};
use vlie_project::sync::{
    CompilerConfig, DependencyConfig, ModuleConfig, PROJECT_CONFIG_VERSION, ProjectConfig,
    SourceRootConfig, write_project_config,
};
use walkdir::WalkDir;

use crate::kotlinc::reference_kotlinc;

pub(crate) use keymap::KeyMap;
pub(crate) use parse::{Level, parse_kotlinc_line};
use parse::{ToolDiagnostic, parse_javac_line, parse_vlie_line};

/// The `-Xdiags:` option that gives a javac run of the oracle the form of
/// method resolution errors javac gives under `args`, the compilation's own
/// arguments: the build's, or an example's options. `Resolve`'s constructor
/// sets `compactMethodDiags` under `-Xdiags:compact`, or with no `-Xdiags:`
/// and no `-XDrawDiagnostics`; the oracle's runs print diagnostics in a form
/// of their own, `-XDrawDiagnostics` in a project's run, so each run names
/// the form explicitly, read by the rule the analysis reads it by
/// (`vlie_salsa::JavacOptions`), and javac and Vlie compare the same form
/// (SPC-0815, ADR-0586).
pub(crate) fn diagnostics_form(args: &[String]) -> &'static str {
    if vlie_salsa::JavacOptions::parse(args).compact_method_diags() {
        "-Xdiags:compact"
    } else {
        "-Xdiags:verbose"
    }
}

/// The `.vlie.toml` each generated project carries. It turns every lint on,
/// so each warning that mirrors a compiler warning is reported, and the
/// oracle passes it with `--config` so no `.vlie.toml` above the scratch
/// directory changes what Vlie reports. The file names every javac warning
/// at its default level, as `-Xlint:all` turns on each category, because
/// only a `[lint.rules]` entry turns a warning on whatever the compilation's
/// own `-Xlint` options and release say (ADR-0670). A diagnostic javac reports only
/// under an option of its own names that option as its category, such as
/// `-XDfind=diamond` or `-Xdoclint`, and stays off, because `-Xlint:all`
/// doesn't turn it on.
fn all_lints_toml() -> String {
    lints_toml(&[], &[])
}

/// [`all_lints_toml`] with the javac lint categories in `disabled` off, as
/// `-Xlint:-<category>` turns one off after `-Xlint:all`, and each
/// diagnostic whose category is one of the javac `options` on, as javac
/// reports it under that option or the option with a value,
/// `-Xdoclint:all/private`.
fn lints_toml(disabled: &[String], options: &[String]) -> String {
    let mut toml = String::from("[lint]\nenabled = true\n\n[lint.rules]\n");
    for kind in vlie_common::DiagnosticKind::ALL {
        let Some(category) = kind.javac_lint() else {
            continue;
        };
        let passed = options
            .iter()
            .any(|o| o == category || o.starts_with(&format!("{category}:")));
        if disabled.iter().any(|d| d == category) || (category.starts_with('-') && !passed) {
            if kind.configurable() {
                toml.push_str(&format!("{} = \"off\"\n", kind.code()));
            }
        } else if kind.configurable() {
            let level = match kind.default_severity() {
                vlie_common::Severity::Error => "error",
                vlie_common::Severity::Warning => "warning",
                vlie_common::Severity::Information => "information",
                vlie_common::Severity::Hint => "hint",
            };
            toml.push_str(&format!("{} = \"{level}\"\n", kind.code()));
        }
    }
    toml
}

#[derive(Args)]
pub struct OracleArgs {
    /// Files or directories holding the Java and Kotlin sources to compare,
    /// or with `--project` the synced projects to compare whole.
    #[arg(required = true)]
    paths: Vec<PathBuf>,
    /// Compare each path as a whole project: every module compilation its
    /// `.vlie/project.json` names, with javac run as the build runs it, at
    /// javac's default lints and at `-Xlint:all` (ADR-0416).
    #[arg(long, conflicts_with_all = ["kotlin_testdata", "isolate"])]
    project: bool,
    /// The JDK home whose javac `--project` and `--javac-examples` run. It
    /// must be the version
    /// `tests/oracle/reference.toml` pins; without it, the oracle finds one
    /// installed or downloads it into the user cache.
    #[arg(long, conflicts_with = "kotlin_testdata")]
    java: Option<PathBuf>,
    /// Treat the one path as javac's diagnostic examples directory,
    /// `test/langtools/tools/javac/diags/examples`, and compile each example
    /// at the options its comments name (ADR-0394, ADR-0395).
    #[arg(long, conflicts_with_all = ["project", "kotlin_testdata", "isolate"])]
    javac_examples: bool,
    /// Treat the inputs as Kotlin compiler diagnostic tests: strip their
    /// `<!NAME!>` markers, split `// FILE:` / `// MODULE:` bundles (including
    /// mixed `.kt` and `.java` tests), and honor compiler directives
    /// (REQ-9707, REQ-9713).
    #[arg(long)]
    kotlin_testdata: bool,
    /// Which subset of `--kotlin-testdata` tests to run: `all`, `kotlin`
    /// (pure Kotlin), or `mixed` (tests holding both `.kt` and `.java` files).
    #[arg(long, value_enum, default_value_t = kotlin_testdata::KotlinSuite::All, requires = "kotlin_testdata")]
    suite: kotlin_testdata::KotlinSuite,
    /// With `--kotlin-testdata`, run only shard `K` of `N` (`K/N`): every
    /// `N`th matching test, starting with the `K`th, in file-name order, so
    /// `N` runs on separate machines cover the suite once between them.
    #[arg(long, default_value_t = kotlin_testdata::Shard::ALL, requires = "kotlin_testdata")]
    shard: kotlin_testdata::Shard,
    /// Analyze each file on its own: one generated project per file for Vlie
    /// and one compiler run per file. On by default with `--kotlin-testdata`,
    /// because each compiler test is written to compile alone.
    #[arg(long)]
    isolate: bool,
    /// The `vlie` binary to run. Defaults to `target/release/vlie`, then
    /// `target/debug/vlie`.
    #[arg(long)]
    vlie: Option<PathBuf>,
    /// Where to write the JSON report, by default
    /// `target/oracle/report.json`, or with `--javac-examples`
    /// `target/oracle/examples/report.json`. With `--project`, the directory
    /// that takes each project's reports, by default
    /// `target/oracle/project`. A relative path is read against the
    /// workspace root.
    #[arg(long)]
    out: Option<PathBuf>,
}

impl OracleArgs {
    /// Where the chosen mode writes: `--out`, or else the mode's default,
    /// under `root` when relative.
    fn report_path(&self, root: &Path) -> PathBuf {
        let default = if self.project {
            "target/oracle/project"
        } else if self.javac_examples {
            "target/oracle/examples/report.json"
        } else {
            "target/oracle/report.json"
        };
        root.join(self.out.as_deref().unwrap_or(Path::new(default)))
    }
}

/// One input file copied into the scratch directory.
struct Staged {
    /// The name the report uses, relative to the scratch source root.
    name: String,
    /// The copy's absolute path.
    path: PathBuf,
    /// The generated project the copy belongs to.
    project: PathBuf,
    /// The source root of the copy's module: one module per input, so an
    /// input sees no other input's types (ADR-0387).
    root: PathBuf,
    java: bool,
    /// The Kotlin language version the file's `//! language-version:` header
    /// states, which selects its compiler and its module's version.
    language_version: Option<KotlinVersion>,
}

/// One generated project and the staged files in it.
struct Project<'a> {
    dir: &'a Path,
    /// The source root of each module, one per input and language version,
    /// in staging order.
    roots: Vec<(&'a Path, Option<KotlinVersion>)>,
    files: Vec<&'a Staged>,
}

pub fn run(args: &OracleArgs) -> Result<()> {
    let root = workspace_root()?;
    let vlie = find_vlie(&root, args.vlie.as_deref())?;
    let out = args.report_path(&root);
    if args.project {
        let version = crate::jdk::pinned_version(&root)?;
        let jdk = crate::jdk::reference_jdk(args.java.as_deref(), &version)?;
        return project::run(&args.paths, &jdk, &version, &vlie, &out);
    }
    if args.javac_examples {
        let [dir] = args.paths.as_slice() else {
            bail!("--javac-examples takes one directory, javac's diags/examples");
        };
        let version = crate::jdk::pinned_version(&root)?;
        let jdk = crate::jdk::reference_jdk(args.java.as_deref(), &version)?;
        let work = root.join("target/oracle/examples/run");
        let helper = root.join(crate::verdict::HELPER);
        return examples::run(dir, &jdk, &version, &vlie, &helper, &work, &out);
    }
    if args.kotlin_testdata {
        let work = root.join("target/oracle/kotlin-testdata");
        let version = crate::jdk::pins(&root)?.kotlinc.version;
        let kotlinc = reference_kotlinc(&version)?;
        return kotlin_testdata::run(
            &args.paths,
            args.suite,
            args.shard,
            &kotlinc,
            &vlie,
            &work,
            &out,
        );
    }
    let work = root.join("target/oracle/run");
    if work.exists() {
        fs::remove_dir_all(&work).with_context(|| format!("clearing {}", work.display()))?;
    }
    fs::create_dir_all(&work)?;

    let isolate = args.isolate;
    let staged = stage_inputs(&args.paths, &work, isolate)?;
    if staged.is_empty() {
        bail!("no .java or .kt files under the given paths");
    }
    let pins = crate::jdk::pins(&root)?;
    let stdlib = if staged.iter().any(|s| !s.java) {
        Some(kotlin_stdlib(&reference_kotlinc(&pins.kotlinc.version)?)?)
    } else {
        None
    };
    let projects = group_projects(&staged);
    for project in &projects {
        write_project(project, stdlib.as_ref())?;
    }

    let version = crate::jdk::pinned_version(&root)?;
    let javac = if staged.iter().any(|s| s.java) {
        Some(crate::jdk::javac(&crate::jdk::reference_jdk(
            args.java.as_deref(),
            &version,
        )?))
    } else {
        None
    };
    let (compiler, compiler_types) =
        run_compilers(&work, &staged, isolate, javac.as_deref(), &pins)?;
    let (vlie_diagnostics, vlie_types) =
        run_vlie(&vlie, &projects, stdlib.as_ref().map(|s| s.jar.as_path()))?;

    let mut versions = BTreeMap::new();
    versions.insert(
        "javac".to_string(),
        if javac.is_some() {
            version
        } else {
            "not run".to_string()
        },
    );
    versions.insert(
        "kotlinc".to_string(),
        kotlin_version_for_report(stdlib.as_ref()),
    );

    let key_map = KeyMap::from_descriptors();
    let names: Vec<String> = staged.iter().map(|s| s.name.clone()).collect();
    let mut report = report::compare(&names, &compiler, &vlie_diagnostics, &key_map, versions);
    report.inferred_types = report::compare_file_types(&names, &compiler_types, &vlie_types);

    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&out, serde_json::to_string_pretty(&report)?)
        .with_context(|| format!("writing {}", out.display()))?;

    let s = &report.summary;
    println!(
        "oracle: {} file(s); javac {}; kotlinc {}",
        names.len(),
        report
            .versions
            .get("javac")
            .map_or("unknown", String::as_str),
        report
            .versions
            .get("kotlinc")
            .map_or("unknown", String::as_str)
    );
    println!(
        "acceptance: {} agree, {} false positive, {} false negative ({} file(s) the compiler accepts form the false-positive measure)",
        s.acceptance_agree,
        s.acceptance_false_positive,
        s.acceptance_false_negative,
        s.files_compiler_accepts
    );
    println!(
        "position: {} paired, {} compiler only, {} Vlie only",
        s.position_paired, s.position_compiler_only, s.position_vlie_only
    );
    println!(
        "code: {} match, {} differ, {} unmapped ({} distinct compiler key(s) no descriptor names)",
        s.code_match,
        s.code_differ,
        s.code_unmapped,
        report.unmapped_keys.len()
    );
    println!(
        "level: {} agree, {} false positive (compiler warns, Vlie errs), {} false negative (compiler errs, Vlie warns)",
        s.level_agree, s.level_false_positive, s.level_false_negative
    );
    println!(
        "vlie-only: {} diagnostic(s) with no compiler counterpart, outside every figure",
        report.vlie_only.len()
    );
    println!("report: {}", out.display());
    Ok(())
}

pub(crate) fn workspace_root() -> Result<PathBuf> {
    Ok(Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .context("locating workspace root from CARGO_MANIFEST_DIR")?
        .to_path_buf())
}

/// Finds the `vlie` binary. A given path is made absolute against the
/// current directory, because `vlie` runs from each generated project's
/// directory and a relative path would name a file there.
fn find_vlie(root: &Path, given: Option<&Path>) -> Result<PathBuf> {
    if let Some(path) = given {
        return fs::canonicalize(path)
            .with_context(|| format!("no vlie binary at {}", path.display()));
    }
    for candidate in ["target/release/vlie", "target/debug/vlie"] {
        let path = root.join(candidate);
        if path.exists() {
            return Ok(path);
        }
    }
    bail!("no vlie binary found — run `cargo build -p vlie -p vlied` first, or pass --vlie")
}

/// Copies every Java and Kotlin file under `paths` into a generated project
/// under `work`, keeping each file's path relative to the input it came
/// from. Without `isolate`, every file goes into one project at `work`; with
/// it, each file gets a project of its own, because a module in a shared
/// project still sees its sibling modules, and an input written to compile
/// alone would then resolve names from another input.
fn stage_inputs(paths: &[PathBuf], work: &Path, isolate: bool) -> Result<Vec<Staged>> {
    let mut staged = Vec::new();
    for (index, input) in paths.iter().enumerate() {
        let base = if input.is_file() {
            input.parent().unwrap_or(Path::new("."))
        } else {
            input.as_path()
        };
        for entry in WalkDir::new(input).sort_by_file_name() {
            let entry = entry.with_context(|| format!("reading {}", input.display()))?;
            let path = entry.path();
            let java = match path.extension().and_then(|e| e.to_str()) {
                Some("java") => true,
                Some("kt") => false,
                _ => continue,
            };
            let text =
                fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
            let rel = path.strip_prefix(base).unwrap_or(path);
            let rel = if paths.len() > 1 {
                Path::new(&index.to_string()).join(rel)
            } else {
                rel.to_path_buf()
            };
            let project = if isolate {
                work.join("projects").join(format!("p{}", staged.len()))
            } else {
                work.to_path_buf()
            };
            let target = project.join("src").join(&rel);
            let root = if !isolate && paths.len() > 1 {
                project.join("src").join(index.to_string())
            } else {
                project.join("src")
            };
            let language_version = if java {
                None
            } else {
                language_version_header(&text)
                    .with_context(|| format!("reading {}", path.display()))?
            };
            // Files of another language version are a module of their own.
            let (target, root) = match language_version {
                Some(level) => {
                    let below = format!("kotlin-{level}");
                    let target = project.join(&below).join(&rel);
                    (target, project.join(&below))
                }
                None => (target, root),
            };
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&target, text)?;
            staged.push(Staged {
                name: rel.to_string_lossy().replace('\\', "/"),
                path: target,
                project,
                root,
                java,
                language_version,
            });
        }
    }
    Ok(staged)
}

/// The Kotlin language version a source's `//!` header states, as a fixture
/// states it.
fn language_version_header(text: &str) -> Result<Option<KotlinVersion>> {
    text.lines()
        .take_while(|line| line.starts_with("//!"))
        .filter_map(fixture_header_line)
        .find(|(key, _)| *key == "language-version")
        .map(|(_, value)| value.parse().map_err(anyhow::Error::from))
        .transpose()
}

/// Groups the staged files by their generated project, in staging order.
fn group_projects(staged: &[Staged]) -> Vec<Project<'_>> {
    let mut projects: Vec<Project<'_>> = Vec::new();
    for file in staged {
        match projects.iter_mut().find(|p| p.dir == file.project) {
            Some(project) => {
                let root = (file.root.as_path(), file.language_version);
                if !project.roots.contains(&root) {
                    project.roots.push(root);
                }
                project.files.push(file);
            }
            None => projects.push(Project {
                dir: &file.project,
                roots: vec![(&file.root, file.language_version)],
                files: vec![file],
            }),
        }
    }
    projects
}

/// The Kotlin standard library of the `kotlinc` the oracle runs.
struct KotlinStdlib {
    /// The launcher of the compiler the library belongs to.
    kotlinc: PathBuf,
    jar: PathBuf,
    version: String,
    /// The `annotations-13.0.jar` the install ships beside the standard
    /// library, when present: the `org.jetbrains.annotations` definitions
    /// that Kotlin compiler tests' Java sources import.
    annotations: Option<PathBuf>,
}

/// The standard library in the `lib` directory of the kotlinc installed at
/// `home`, so Vlie analyzes each Kotlin input against the standard library
/// kotlinc compiles it against (REQ-9723).
fn kotlin_stdlib(home: &Path) -> Result<KotlinStdlib> {
    let jar = home.join("lib").join("kotlin-stdlib.jar");
    if !jar.is_file() {
        bail!("no Kotlin standard library at {}", jar.display());
    }
    let version = crate::kotlinc::installed_version(home).unwrap_or_else(|| "unknown".to_string());
    let annotations = Some(home.join("lib").join("annotations-13.0.jar")).filter(|p| p.is_file());
    Ok(KotlinStdlib {
        kotlinc: crate::kotlinc::launcher(home),
        jar,
        version,
        annotations,
    })
}

/// The version of the Kotlin installation the run compiles with.
fn kotlin_version_for_report(stdlib: Option<&KotlinStdlib>) -> String {
    stdlib.map_or_else(
        || "not run".to_string(),
        |stdlib| format!("kotlinc-jvm {}", stdlib.version),
    )
}

/// Writes a project model so `vlie check` treats the copy as a project with
/// a complete classpath; a bare directory hides resolution errors. The
/// project has one module per input, holding its source root, with no edge
/// between them, so one run reports what a run per input reports
/// (ADR-0387), with kotlinc's standard library on each module's classpath
/// when the run has Kotlin inputs, and a `.vlie.toml` that turns every lint
/// on.
fn write_project(project: &Project<'_>, stdlib: Option<&KotlinStdlib>) -> Result<()> {
    let source_root = |root: &Path, language: &str| SourceRootConfig {
        path: root.to_string_lossy().into_owned(),
        kind: "source".to_string(),
        language: Some(language.to_string()),
        generated: false,
        package_prefix: None,
        excludes: Vec::new(),
    };
    let dependencies: Vec<DependencyConfig> = stdlib
        .map(|stdlib| DependencyConfig {
            id: format!("org.jetbrains.kotlin:kotlin-stdlib:{}", stdlib.version),
            group: "org.jetbrains.kotlin".to_string(),
            artifact: "kotlin-stdlib".to_string(),
            version: stdlib.version.clone(),
            classifier: None,
            path: stdlib.jar.to_string_lossy().into_owned(),
            source_path: None,
            scope: "compile".to_string(),
            direct: true,
        })
        .into_iter()
        .collect();
    let config = ProjectConfig {
        model_features: 0,
        module_edges_complete: Some(true),
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        build_files: None,
        version: PROJECT_CONFIG_VERSION,
        synced_at: None,
        build_system: Some("oracle".to_string()),
        working_set: Vec::new(),
        modules: project
            .roots
            .iter()
            .enumerate()
            .map(|(index, &(root, language_version))| ModuleConfig {
                id: format!(":oracle{index}"),
                display_name: Some(format!("oracle{index}")),
                path: Some(root.to_string_lossy().into_owned()),
                source_roots: vec![source_root(root, "java"), source_root(root, "kotlin")],
                dependencies: dependencies.clone(),
                dependency_refs: Vec::new(),
                module_deps: Vec::new(),
                compiler: language_version.map(|level| CompilerConfig {
                    java_release: None,
                    java_source: None,
                    java_target: None,
                    kotlin_version: None,
                    kotlin_api_version: None,
                    kotlin_language_version: Some(level.to_string()),
                    kotlin_plugin_ids: Vec::new(),
                    annotation_processors: Vec::new(),
                    java_compiler_args: Vec::new(),
                    java_compiler_command_line: false,
                    kotlin_compiler_args: Vec::new(),
                }),
                compilations: Vec::new(),
                java_module: None,
                declared_java_module: None,
                coordinates: None,
                exported_classpath: Vec::new(),
                exported_classpath_incomplete: false,
                unresolved_dependencies: Vec::new(),
            })
            .collect(),
        jar_pool: Vec::new(),
    };
    write_project_config(project.dir, &config).context("writing .vlie/project.json")?;
    let toml = project.dir.join(".vlie.toml");
    fs::write(&toml, all_lints_toml()).with_context(|| format!("writing {}", toml.display()))
}

/// Splits the files into compiler runs and runs them in parallel.
///
/// With `isolate`, each file is its own run. Otherwise Java files share runs
/// as far as their file names allow, because `-XDrawDiagnostics` prints a
/// file name without its directory, and Kotlin files of one language version
/// share one run.
fn run_compilers(
    work: &Path,
    staged: &[Staged],
    isolate: bool,
    javac: Option<&Path>,
    pins: &ReferencePins,
) -> Result<(Vec<ToolDiagnostic>, Vec<TypeRecord>)> {
    let mut batches: Vec<(bool, Vec<&Staged>)> = Vec::new();
    for file in staged {
        let shared = (!isolate).then(|| {
            batches.iter().position(|(java, batch)| {
                *java == file.java
                    && batch
                        .iter()
                        .all(|other| other.language_version == file.language_version)
                    && (!file.java
                        || batch
                            .iter()
                            .all(|other| other.path.file_name() != file.path.file_name()))
            })
        });
        match shared.flatten() {
            Some(index) => batches[index].1.push(file),
            None => batches.push((file.java, vec![file])),
        }
    }

    // Each pinned compiler is found, or downloaded, once before the runs.
    let mut kotlincs = BTreeMap::new();
    for file in staged.iter().filter(|file| !file.java) {
        let version = pins.version_for(FixtureCompiler::Kotlinc(file.language_version));
        if !kotlincs.contains_key(version) {
            kotlincs.insert(version, reference_kotlinc(version)?);
        }
    }

    let mut plugins = BTreeMap::new();
    for (version, home) in &kotlincs {
        let scratch = work.join("type-plugins").join(version);
        fs::create_dir_all(&scratch)?;
        plugins.insert(*version, type_records::kotlin_plugin(home, &scratch)?);
    }
    let results: Vec<Result<(Vec<ToolDiagnostic>, Vec<TypeRecord>)>> = batches
        .par_iter()
        .enumerate()
        .map(|(index, (java, batch))| {
            let classes = work.join("classes").join(index.to_string());
            fs::create_dir_all(&classes)?;
            if *java {
                run_javac(javac.context("a Java batch needs javac")?, &classes, batch)
            } else {
                let level = batch.first().and_then(|file| file.language_version);
                let version = pins.version_for(FixtureCompiler::Kotlinc(level));
                let home = kotlincs.get(version).context("no kotlinc for a batch")?;
                let plugin = plugins
                    .get(version)
                    .context("no Kotlin type plugin for batch")?;
                run_kotlinc(home, level, &classes, batch, plugin)
            }
        })
        .collect();
    let mut diagnostics = Vec::new();
    let mut types = Vec::new();
    for result in results {
        let (reported, records) = result?;
        diagnostics.extend(reported);
        types.extend(records);
    }
    Ok((diagnostics, types))
}

/// Runs `javac -Xlint:all` over files whose names are distinct, so every
/// warning javac can give is reported and compared.
fn run_javac(
    javac: &Path,
    classes: &Path,
    batch: &[&Staged],
) -> Result<(Vec<ToolDiagnostic>, Vec<TypeRecord>)> {
    let flags = [
        "-XDrawDiagnostics",
        "-Xlint:all",
        "-proc:none",
        "-Xmaxerrs",
        "1000000",
        "-Xmaxwarns",
        "1000000",
        "-d",
    ];
    let options: Vec<OsString> = flags
        .into_iter()
        .map(OsString::from)
        .chain(std::iter::once(classes.as_os_str().to_owned()))
        .collect();
    let output = Command::new(javac)
        .args(&options)
        .args(batch.iter().map(|s| &s.path))
        .output()
        .with_context(|| format!("running {}", javac.display()))?;
    if !matches!(output.status.code(), Some(0 | 1)) {
        bail!(
            "javac did not complete attribution: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let mut diagnostics = Vec::new();
    for line in String::from_utf8_lossy(&output.stderr).lines() {
        if let Some(mut diagnostic) = parse_javac_line(line)
            && let Some(file) = batch.iter().find(|s| {
                s.path
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy() == diagnostic.file)
            })
        {
            diagnostic.file = file.name.clone();
            diagnostics.push(diagnostic);
        }
    }
    if !output.status.success() && diagnostics.is_empty() {
        bail!(
            "javac rejected the compilation without a source diagnostic: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let files: Vec<_> = batch
        .iter()
        .map(|s| (s.path.clone(), s.name.clone()))
        .collect();
    let types = type_records::java(javac, &options, &files)?;
    Ok((diagnostics, types))
}

/// Runs the kotlinc installed at `home` with its default flags, at
/// `language_version` when the files state one.
fn run_kotlinc(
    home: &Path,
    language_version: Option<KotlinVersion>,
    classes: &Path,
    batch: &[&Staged],
    plugin: &Path,
) -> Result<(Vec<ToolDiagnostic>, Vec<TypeRecord>)> {
    let mut command = Command::new(crate::kotlinc::launcher(home));
    let type_output = classes.join("vlie-types.jsonl");
    type_records::configure_kotlin(&mut command, plugin, &type_output)?;
    if let Some(level) = language_version {
        command.args(["-language-version".to_string(), level.to_string()]);
    }
    let output = command
        .arg("-Xrender-internal-diagnostic-names")
        .arg("-d")
        .arg(classes)
        .args(batch.iter().map(|s| &s.path))
        .output()
        .context("running kotlinc")?;
    if !matches!(output.status.code(), Some(0 | 1)) {
        bail!(
            "kotlinc did not complete attribution: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let mut diagnostics = Vec::new();
    for line in String::from_utf8_lossy(&output.stderr).lines() {
        if let Some(mut diagnostic) = parse_kotlinc_line(line)
            && let Some(file) = find_staged(batch, &diagnostic.file)
        {
            diagnostic.file = file.name.clone();
            diagnostics.push(diagnostic);
        }
    }
    if !output.status.success() && diagnostics.is_empty() {
        bail!(
            "kotlinc rejected the compilation without a source diagnostic: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let files: Vec<_> = batch
        .iter()
        .map(|s| (s.path.clone(), s.name.clone()))
        .collect();
    let types = type_records::read_kotlin(&type_output, &files)?;
    Ok((diagnostics, types))
}

/// Finds the staged file a tool's printed path names. A tool may print the
/// path absolute, relative to its working directory or relative to the
/// project root, so a path is matched by its trailing components.
fn find_staged<'a>(staged: &[&'a Staged], printed: &str) -> Option<&'a Staged> {
    let printed = printed.replace('\\', "/");
    staged.iter().copied().find(|s| {
        s.path
            .to_string_lossy()
            .replace('\\', "/")
            .ends_with(&printed)
    })
}

/// Runs `vlie check` at warning level on each generated project, in
/// parallel, and names each diagnostic by its staged file.
///
/// `KOTLIN_STDLIB` points Vlie's own standard library detection at the jar
/// the project model names, so Vlie loads no second copy from elsewhere.
/// With several projects each run gets one analysis thread, because the runs
/// already execute in parallel.
fn run_vlie(
    vlie: &Path,
    projects: &[Project<'_>],
    stdlib: Option<&Path>,
) -> Result<(Vec<ToolDiagnostic>, Vec<TypeRecord>)> {
    let jobs = if projects.len() > 1 { "1" } else { "0" };
    let results: Vec<Result<(Vec<ToolDiagnostic>, Vec<TypeRecord>)>> = projects
        .par_iter()
        .map(|project| {
            let mut command = check_command(vlie);
            let type_output = project.dir.join(".vlie/oracle-types.json");
            type_records::configure_vlie(&mut command, &type_output)?;
            command
                .args(["--jobs", jobs])
                .arg("--config")
                .arg(project.dir.join(".vlie.toml"))
                .arg("--project")
                .arg(project.dir)
                .current_dir(project.dir)
                .env("VLIE_NO_DAEMON", "1");
            if let Some(stdlib) = stdlib {
                command.env("KOTLIN_STDLIB", stdlib);
            }
            let output = command
                .output()
                .with_context(|| format!("running {}", vlie.display()))?;
            if !matches!(output.status.code(), Some(0 | 1)) {
                bail!(
                    "vlie check did not complete attribution: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                );
            }
            let mut diagnostics = Vec::new();
            for line in String::from_utf8_lossy(&output.stdout).lines() {
                if let Some(mut diagnostic) = parse_vlie_line(line)
                    && let Some(file) = find_staged(&project.files, &diagnostic.file)
                {
                    diagnostic.file = file.name.clone();
                    diagnostics.push(diagnostic);
                }
            }
            if !output.status.success() && diagnostics.is_empty() {
                bail!(
                    "vlie check failed without a source diagnostic: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                );
            }
            let records = type_records::read_vlie(&type_output)?;
            let types = records
                .into_iter()
                .filter_map(|mut record| {
                    record.range.file = find_staged(&project.files, &record.range.file)?
                        .name
                        .clone();
                    Some(record)
                })
                .collect();
            Ok((diagnostics, types))
        })
        .collect();
    let mut diagnostics = Vec::new();
    let mut types = Vec::new();
    for result in results {
        let (reported, records) = result?;
        diagnostics.extend(reported);
        types.extend(records);
    }
    Ok((diagnostics, types))
}

/// The `vlie check` every oracle mode compares with its compiler: errors and
/// warnings as JSON. `--limit 0` lists them all, because a diagnostic cut
/// from the list would read as one `vlie` doesn't report.
fn check_command(vlie: &Path) -> Command {
    let mut command = Command::new(vlie);
    command.args(["check", "--all", "--format", "json"]);
    command.args(["--min-severity", "warning", "--limit", "0"]);
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kotlin_report_version_uses_the_selected_installation() {
        let stdlib = KotlinStdlib {
            kotlinc: PathBuf::from("kotlinc"),
            jar: PathBuf::from("kotlin-stdlib.jar"),
            version: "2.4.20".to_string(),
            annotations: None,
        };
        assert_eq!(
            kotlin_version_for_report(Some(&stdlib)),
            "kotlinc-jvm 2.4.20"
        );
        assert_eq!(kotlin_version_for_report(None), "not run");
    }

    #[derive(clap::Parser)]
    struct Cli {
        #[command(flatten)]
        args: OracleArgs,
    }

    /// Without `--out` each mode has its own default; a given path is read
    /// against the workspace root, and an absolute one stands.
    #[test]
    fn the_report_path_is_out_or_the_modes_default() {
        let path = |args: &[&str]| {
            let line = ["oracle", "input"].iter().chain(args);
            <Cli as clap::Parser>::try_parse_from(line)
                .unwrap()
                .args
                .report_path(Path::new("/root"))
        };
        for (args, expected) in [
            (&[][..], "/root/target/oracle/report.json"),
            (&["--kotlin-testdata"], "/root/target/oracle/report.json"),
            (&["--project"], "/root/target/oracle/project"),
            (
                &["--javac-examples"],
                "/root/target/oracle/examples/report.json",
            ),
            (&["--out", "r.json"], "/root/r.json"),
            (&["--project", "--out", "reports"], "/root/reports"),
            (&["--javac-examples", "--out", "/tmp/r.json"], "/tmp/r.json"),
        ] {
            assert_eq!(path(args), Path::new(expected), "{args:?}");
        }
    }

    /// The generated model states the current version and its module edge
    /// completeness, so no fallback for an older model has to fill them in.
    #[test]
    fn the_generated_model_states_the_current_version_and_edge_completeness() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("src");
        let project = Project {
            dir: dir.path(),
            roots: vec![(&root, None)],
            files: Vec::new(),
        };

        write_project(&project, None).unwrap();

        // The file as written: the loader brings an older version up to date.
        let text = fs::read_to_string(dir.path().join(".vlie/project.json")).unwrap();
        let config: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            (&config["version"], &config["module_edges_complete"]),
            (
                &serde_json::json!(PROJECT_CONFIG_VERSION),
                &serde_json::json!(true)
            )
        );
    }
}
