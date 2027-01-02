// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask oracle` — compare `vlie check` with `javac` and `kotlinc`
//! on the same files (ADR-0395).
//!
//! By default the oracle copies the given Java and Kotlin files into a scratch
//! directory under `target/oracle`, one module per input, compiles each module
//! with kotlinc and javac, runs `vlie check` on the copy, and writes one report
//! that pairs the errors and warnings by file and line (`files`). It reads its
//! inputs where they are and copies nothing into the repository. The other
//! modes compare whole projects, javac's examples and Kotlin's compiler tests.

mod check;
pub mod examples;
pub mod files;
pub mod javac;
pub mod keymap;
pub mod kotlin_testdata;
pub mod parse;
pub mod project;
pub mod report;
pub mod staged;
pub mod test_dependencies;
pub mod type_records;

use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::Args;

use crate::kotlinc::reference_kotlinc;

pub use keymap::KeyMap;
pub use parse::{Level, parse_kotlinc_line};

/// The `-Xdiags:` option that gives a javac run of the oracle the form of
/// method resolution errors javac gives under `args`, the compilation's own
/// arguments: the build's, or an example's options. `Resolve`'s constructor
/// sets `compactMethodDiags` under `-Xdiags:compact`, or with no `-Xdiags:`
/// and no `-XDrawDiagnostics`; the oracle's runs print diagnostics in a form
/// of their own, `-XDrawDiagnostics` in a project's run, so each run names
/// the form explicitly, read by the rule the analysis reads it by
/// (`vlie_salsa::JavacOptions`), and javac and Vlie compare the same form
/// (SPC-0815, ADR-0586).
pub fn diagnostics_form(args: &[String]) -> &'static str {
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
    lints_toml(&[], &[], vlie_core::JavaVersion::LATEST)
}

/// `all_lints_toml` with the javac lint categories in `disabled` off, as
/// `-Xlint:-<category>` turns one off after `-Xlint:all`, and each
/// diagnostic whose category is one of the javac `options` on, as javac
/// reports it under that option or the option with a value,
/// `-Xdoclint:all/private`. A category is the one the javac of version
/// `compiler` gives the diagnostic.
pub fn lints_toml(
    disabled: &[String],
    options: &[String],
    compiler: vlie_core::JavaVersion,
) -> String {
    let mut toml = String::from("[lint]\nenabled = true\n\n[lint.rules]\n");
    for kind in vlie_diagnostics::DiagnosticKind::ALL {
        let Some(category) = kind.javac_lint_at(compiler) else {
            continue;
        };
        let passed = options
            .iter()
            .any(|o| o == category || o.starts_with(&format!("{category}:")));
        if disabled.iter().any(|d| d == category) || (category.starts_with('-') && !passed) {
            if kind.configurable() {
                writeln!(toml, "{} = \"off\"", kind.code()).ok();
            }
        } else if kind.configurable() {
            let level = match kind.default_severity() {
                vlie_diagnostics::Severity::Error => "error",
                vlie_diagnostics::Severity::Warning => "warning",
                vlie_diagnostics::Severity::Information => "information",
                vlie_diagnostics::Severity::Hint => "hint",
            };
            writeln!(toml, "{} = \"{level}\"", kind.code()).ok();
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
    /// (REQ-9707, REQ-6044).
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
    /// Write named CI subject groups and their exact fixture manifests without running compilers.
    #[arg(long, requires = "kotlin_testdata", conflicts_with = "only_tests")]
    subject_plan: Option<PathBuf>,
    /// Run exactly the report names in a compiler subject manifest.
    #[arg(long, requires = "kotlin_testdata")]
    only_tests: Option<PathBuf>,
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
    pub fn report_path(&self, root: &Path) -> PathBuf {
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

pub fn run(args: &OracleArgs) -> Result<()> {
    if let Some(out) = &args.subject_plan {
        kotlin_testdata::subjects::plan(&args.paths, out)?;
        return Ok(());
    }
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
        let only = args
            .only_tests
            .as_deref()
            .map(kotlin_testdata::subjects::read_selection)
            .transpose()?;
        let selection = kotlin_testdata::Selection {
            suite: args.suite,
            shard: args.shard,
            only: only.as_ref(),
        };
        return kotlin_testdata::run_selected(&args.paths, selection, &kotlinc, &vlie, &work, &out);
    }
    files::run(args, &root, &vlie, &out)
}

/// Locate the active Vlie workspace root via
/// [`vlie_xtask_core::workspace::workspace_root`], preferring the caller's
/// checkout from the current working directory, then the running executable,
/// and falling back to the compile-time manifest directory.
pub fn workspace_root() -> Result<PathBuf> {
    vlie_xtask_core::workspace::workspace_root()
}

/// Empties the staging directory `work` and holds it until the returned lock
/// is dropped: another comparison of the same mode waits, because clearing the
/// directory under a run would take the files its tools are reading.
pub fn clear_work(work: &Path) -> Result<fs::File> {
    let context = || format!("clearing {}", work.display());
    if let Some(parent) = work.parent() {
        fs::create_dir_all(parent).with_context(context)?;
    }
    let mut lock = work.as_os_str().to_owned();
    lock.push(".lock");
    let lock = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(lock)
        .with_context(context)?;
    lock.lock().with_context(context)?;
    if work.exists() {
        fs::remove_dir_all(work).with_context(context)?;
    }
    fs::create_dir_all(work).with_context(context)?;
    Ok(lock)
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

/// The Kotlin standard library of the `kotlinc` the oracle runs.
pub struct KotlinStdlib {
    /// The launcher of the compiler the library belongs to.
    pub kotlinc: PathBuf,
    pub jar: PathBuf,
    pub version: String,
    /// The `annotations-13.0.jar` the install ships beside the standard
    /// library, when present: the `org.jetbrains.annotations` definitions
    /// that Kotlin compiler tests' Java sources import.
    pub annotations: Option<PathBuf>,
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

/// The report's text for the kotlincs of `versions`, each version once.
pub fn kotlinc_versions<'a>(versions: impl IntoIterator<Item = &'a str>) -> String {
    let versions: Vec<&str> = versions.into_iter().collect();
    if versions.is_empty() {
        "not run".to_string()
    } else {
        format!("kotlinc-jvm {}", versions.join(", "))
    }
}
