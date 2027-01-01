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
mod examples;
mod files;
mod javac;
mod keymap;
mod kotlin_testdata;
mod parse;
mod project;
mod report;
mod staged;
mod test_dependencies;
mod type_records;

use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::Args;

use crate::kotlinc::reference_kotlinc;

pub(crate) use keymap::KeyMap;
pub(crate) use parse::{Level, parse_kotlinc_line};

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
    lints_toml(&[], &[], vlie_core::JavaVersion::LATEST)
}

/// [`all_lints_toml`] with the javac lint categories in `disabled` off, as
/// `-Xlint:-<category>` turns one off after `-Xlint:all`, and each
/// diagnostic whose category is one of the javac `options` on, as javac
/// reports it under that option or the option with a value,
/// `-Xdoclint:all/private`. A category is the one the javac of version
/// `compiler` gives the diagnostic.
fn lints_toml(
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
    files::run(args, &root, &vlie, &out)
}

pub(crate) fn workspace_root() -> Result<PathBuf> {
    Ok(Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .context("locating workspace root from CARGO_MANIFEST_DIR")?
        .to_path_buf())
}

/// Empties the staging directory `work` and holds it until the returned lock
/// is dropped: another comparison of the same mode waits, because clearing the
/// directory under a run would take the files its tools are reading.
fn clear_work(work: &Path) -> Result<fs::File> {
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

/// The report's text for the kotlincs of `versions`, each version once.
fn kotlinc_versions<'a>(versions: impl IntoIterator<Item = &'a str>) -> String {
    let versions: Vec<&str> = versions.into_iter().collect();
    if versions.is_empty() {
        "not run".to_string()
    } else {
        format!("kotlinc-jvm {}", versions.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lock sits beside the whole name of the directory it guards, so two
    /// directories whose names differ after a dot don't share one.
    #[test]
    fn a_staging_directory_is_locked_beside_its_whole_name() {
        let root = tempfile::tempdir().unwrap();
        let work = root.path().join("oracle.v1");
        fs::create_dir(&work).unwrap();
        fs::write(work.join("old"), "").unwrap();

        let _lock = clear_work(&work).unwrap();

        assert!(root.path().join("oracle.v1.lock").is_file());
        assert_eq!(fs::read_dir(&work).unwrap().count(), 0);
    }

    /// REQ-9704: the report names every kotlinc that gave a verdict.
    #[test]
    fn the_report_names_every_kotlinc_that_ran() {
        assert_eq!(kotlinc_versions([]), "not run");
        assert_eq!(kotlinc_versions(["2.4.20"]), "kotlinc-jvm 2.4.20");
        assert_eq!(
            kotlinc_versions(["2.1.0", "2.4.20"]),
            "kotlinc-jvm 2.1.0, 2.4.20"
        );
    }

    #[derive(clap::Parser)]
    struct Cli {
        #[command(flatten)]
        args: OracleArgs,
    }

    /// An example's `-Xlint:-classfile` turns off what the pinned javac has in
    /// that category: the notes on a missing enum constant from 27 on.
    #[test]
    fn a_disabled_lint_turns_off_what_its_javac_has_in_the_category() {
        use vlie_core::JavaVersion;
use vlie_diagnostics::DiagnosticKind;
        let missing_constant = DiagnosticKind::UnknownEnumConstantReason.code();
        let future_attribute = DiagnosticKind::ClassFileFutureAttribute.code();
        for (compiler, disabled, level) in [
            (JavaVersion::V25, &["classfile".to_owned()][..], "warning"),
            (JavaVersion::V27, &["classfile".to_owned()], "off"),
            (JavaVersion::V27, &[], "warning"),
        ] {
            let toml = lints_toml(disabled, &[], compiler);
            let line = format!("{missing_constant} = \"{level}\"\n");
            assert!(toml.contains(&line), "{compiler:?} {disabled:?}");
            let off = toml.contains(&format!("{future_attribute} = \"off\"\n"));
            assert_eq!(off, !disabled.is_empty(), "{compiler:?} {disabled:?}");
        }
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
}
