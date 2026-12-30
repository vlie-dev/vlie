// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask bench edit`: the editor path, opening one file and editing
//! it.
//!
//! Checking a whole project answers how long a batch run takes. An editor user
//! asks two other questions, and this measures both:
//!
//! - **Opening a file.** The project is synced and one file is opened: how
//!   long until its diagnostics show? That is dominated by everything before
//!   analysis can start — indexing the workspace, registering the classpath,
//!   forcing the shared queries, decoding stubs — so it runs as a fresh
//!   `vlie check --file` process per run, the way an editor starts, and a cold
//!   run clears the stub cache before every run (REQ-7061). Two projects
//!   separate its two axes: jenkins carries 237 archives against modest
//!   source, elasticsearch 29,614 files against almost no classpath.
//! - **Editing it.** The project stays loaded and analyzed in this process,
//!   as an editor holds it, and one line changes: how long until the
//!   diagnostics are current again, and which queries re-ran in each phase
//!   (REQ-3913)? A body edit should re-run only that body's work; a signature
//!   edit reaches its callers. The re-executed work is counted, not inferred,
//!   from each layer's counters.
//!
//! `vlie sync` is not measured: it shells out to Maven or Gradle, takes
//! minutes and runs once per project, and the corpus projects are synced.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use vlie_common::SyntaxKind;
use vlie_common::counters::WorkCount;
use vlie_parser::AstNode as _;

use super::probe::{self, Selected};
use super::record::{Conditions, Figure, ProjectRecord, Record, Unit};

#[derive(Args)]
pub(crate) struct EditArgs {
    /// Measure one corpus project, by name, instead of the probe set.
    #[arg(long)]
    project: Option<String>,
    /// Runs of each measurement; the minimum is reported.
    #[arg(long, default_value_t = 3)]
    runs: usize,
    /// Clear the stub cache before every open, measuring cold start.
    #[arg(long)]
    cold: bool,
    /// Analysis workers for the loaded project; the default lets `vlie`
    /// choose.
    #[arg(long)]
    jobs: Option<usize>,
    /// Enable every diagnostic before the project is analyzed, so the edit is
    /// measured with the whole advisory catalog (REQ-7112).
    #[arg(long)]
    all_diagnostics: bool,
    /// Exit non-zero when a project's body edit takes longer than the 50 ms
    /// budget.
    #[arg(long)]
    check: bool,
    /// The name the results are saved under in `target/bench/`, after the
    /// revision.
    #[arg(long)]
    label: Option<String>,
}

/// The time a body edit may take to its file's current diagnostics
/// (REQ-7112), in seconds.
const EDIT_BUDGET: f64 = 0.050;

/// The two edits an editor sees most.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum EditKind {
    /// A statement added inside a method body.
    Body,
    /// A method renamed, which changes the file's declarations.
    Signature,
}

impl EditKind {
    fn name(self) -> &'static str {
        match self {
            EditKind::Body => "body",
            EditKind::Signature => "signature",
        }
    }
}

pub(crate) fn run(args: EditArgs) -> Result<()> {
    ensure!(args.runs > 0, "--runs must be at least 1");
    let root = probe::workspace_root()?;
    // Opening runs the `vlie` binary and editing runs the analyzer linked into
    // this one, so both come from this build's profile: a run measures one
    // build (REQ-9463).
    let profile = probe::own_profile();
    let binary = root.join("target").join(&profile).join("vlie");
    if !binary.exists() {
        bail!(
            "no vlie binary at {}; build it with the profile this benchmark runs in: \
             cargo build --profile {} -p vlie -p vlied",
            binary.display(),
            if profile == "debug" { "dev" } else { &profile }
        );
    }
    let selected = probe::select(&root, args.project.as_deref())?;
    let conditions = Conditions::current(&profile, args.jobs, args.cold);

    let mut projects = Vec::new();
    let mut edited_files = Vec::new();
    for project in &selected {
        let Some(file) = representative_file(&project.dir) else {
            eprintln!(
                "skipping {} — no Java or Kotlin source with a block body",
                project.name
            );
            continue;
        };
        eprintln!(
            "editing {} ({} runs, {})...",
            project.name,
            args.runs,
            file.strip_prefix(&project.dir).unwrap_or(&file).display()
        );
        let mut figures = open_figures(&binary, project, &file, &args)?;
        figures.extend(edit_figures(project, &file, &args)?);
        edited_files.push((
            project.name.clone(),
            file.strip_prefix(&project.dir)
                .unwrap_or(&file)
                .display()
                .to_string(),
        ));
        projects.push(ProjectRecord {
            language: project.language,
            invalid_reason: None,
            name: project.name.clone(),
            figures,
        });
    }
    if projects.is_empty() {
        bail!("no project had a file to edit");
    }

    let label = args
        .label
        .unwrap_or_else(|| default_label(&conditions.cache, args.all_diagnostics));
    let record = Record {
        kind: "edit".to_string(),
        label,
        conditions,
        projects,
    };
    report(&record, args.all_diagnostics);
    let path = record.save(&root)?;
    println!();
    println!("saved {}", path.display());
    if args.check {
        let over = over_budget(&record, &edited_files);
        if !over.is_empty() {
            bail!("body edit over the budget:\n{}", over.join("\n"));
        }
    }
    Ok(())
}

/// The name a run is saved under when `--label` gives none. It names the
/// diagnostic mode, so a run with every diagnostic on never overwrites one
/// with the project's configuration.
fn default_label(cache: &str, all_diagnostics: bool) -> String {
    let mode = if all_diagnostics {
        "-all-diagnostics"
    } else {
        ""
    };
    format!("edit-{cache}{mode}")
}

/// Whether `minimum` seconds is within [`EDIT_BUDGET`].
fn within_budget(minimum: f64) -> bool {
    minimum <= EDIT_BUDGET
}

/// One line per project whose `body:file` minimum exceeds [`EDIT_BUDGET`],
/// naming the project, the edited file and the figure.
fn over_budget(record: &Record, edited: &[(String, String)]) -> Vec<String> {
    record
        .projects
        .iter()
        .filter_map(|project| {
            let minimum = project.figure("body:file").and_then(Figure::stats)?.min;
            (!within_budget(minimum)).then(|| {
                let file = edited
                    .iter()
                    .find(|(name, _)| *name == project.name)
                    .map_or("?", |(_, file)| file.as_str());
                format!(
                    "{} ({file}): body:file {:.1} ms, budget {:.0} ms",
                    project.name,
                    minimum * 1000.0,
                    EDIT_BUDGET * 1000.0
                )
            })
        })
        .collect()
}

/// The Java or Kotlin file of median size with a block body to edit, ties broken by
/// path, so two runs edit the same file. Median rather than first, because
/// sort order tends to select a tiny `package-info.java` that understates the
/// work an edit causes.
fn representative_file(project: &Path) -> Option<std::path::PathBuf> {
    let mut sources: Vec<(u64, std::path::PathBuf)> = walkdir::WalkDir::new(project)
        .into_iter()
        .filter_entry(|entry| entry.depth() == 0 || entry.file_name() != "build")
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_type().is_file())
        .filter(|entry| {
            entry
                .path()
                .extension()
                .is_some_and(|e| e == "java" || e == "kt")
        })
        .filter_map(|entry| Some((entry.metadata().ok()?.len(), entry.into_path())))
        .collect();
    sources.sort();
    // Walk outward from the median until a file has a method body to edit.
    let mid = sources.len() / 2;
    (0..sources.len())
        .map(|step| {
            if step % 2 == 0 {
                mid + step / 2
            } else {
                mid.wrapping_sub(step / 2 + 1)
            }
        })
        .filter_map(|i| sources.get(i))
        .find(|(_, path)| {
            std::fs::read_to_string(path)
                .ok()
                .is_some_and(|text| edit(path, &text, EditKind::Body).is_some())
        })
        .map(|(_, path)| path.clone())
}

/// `text` with one edit of `kind` applied to its first method: a local
/// declaration after the body's opening brace, or a suffix on the method's
/// name. `None` when the file has no method with a body.
fn edit(path: &Path, text: &str, kind: EditKind) -> Option<String> {
    let kotlin = path.extension().is_some_and(|extension| extension == "kt");
    let (root, declaration, block, name) = if kotlin {
        let parse = vlie_parser::parse_kotlin(text, vlie_parser::ParseMode::Full);
        (
            parse.tree().syntax().clone(),
            SyntaxKind::KT_FUN_DECL,
            SyntaxKind::KT_BLOCK,
            SyntaxKind::KT_NAME,
        )
    } else {
        let parse = vlie_parser::parse_java(text, vlie_parser::ParseMode::Full);
        (
            parse.tree().syntax().clone(),
            SyntaxKind::METHOD_DECL,
            SyntaxKind::BLOCK,
            SyntaxKind::NAME,
        )
    };
    let method = root
        .descendants()
        .find(|node| node.kind() == declaration && node.children().any(|c| c.kind() == block))?;
    // Offsets come from tokens, not nodes: a node's range starts at the trivia
    // the tree attaches in front of it.
    let token_end = |node: &vlie_parser::SyntaxNode, kind: SyntaxKind| {
        node.children_with_tokens()
            .filter_map(|element| element.into_token())
            .find(|token| token.kind() == kind)
            .map(|token| usize::from(token.text_range().end()))
    };
    let offset = match kind {
        EditKind::Body => {
            let block = method.children().find(|c| c.kind() == block)?;
            token_end(&block, SyntaxKind::L_BRACE)?
        }
        EditKind::Signature => {
            let name = method.children().find(|c| c.kind() == name)?;
            let end = token_end(&name, SyntaxKind::IDENT)?;
            if kotlin && text.get(..end)?.ends_with('`') {
                end - 1
            } else {
                end
            }
        }
    };
    let insert = match kind {
        EditKind::Body if kotlin => " val vlieBenchEdit = 0;",
        EditKind::Body => " int vlieBenchEdit = 0;",
        EditKind::Signature => "VlieBench",
    };
    let mut edited = String::with_capacity(text.len() + insert.len());
    edited.push_str(text.get(..offset)?);
    edited.push_str(insert);
    edited.push_str(text.get(offset..)?);
    Some(edited)
}

/// Time to the opened file's first diagnostics, one fresh process per run.
fn open_figures(
    binary: &Path,
    project: &Selected,
    file: &Path,
    args: &EditArgs,
) -> Result<Vec<Figure>> {
    let (mut total, mut fixed, mut analysis) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..args.runs {
        if args.cold {
            probe::clear_stub_cache()?;
        }
        let mut command = std::process::Command::new(binary);
        command
            .args(["check", "--file"])
            .arg(file)
            .arg("--project")
            .arg(&project.dir)
            .env("VLIE_NO_DAEMON", "1");
        if let Some(jobs) = args.jobs {
            command.arg("--jobs").arg(jobs.to_string());
        }
        let out = command.output().with_context(|| {
            format!("running {} on {}", binary.display(), project.dir.display())
        })?;
        let stderr = String::from_utf8_lossy(&out.stderr);
        let (run_total, run_analysis) = parse_open(&stderr).with_context(|| {
            format!(
                "could not parse the timing for {}; stderr:\n{stderr}",
                project.name
            )
        })?;
        total.push(run_total.as_secs_f64());
        analysis.push(run_analysis.as_secs_f64());
        fixed.push(run_total.saturating_sub(run_analysis).as_secs_f64());
    }
    Ok(vec![
        Figure::new("open:total", Unit::Seconds, total),
        Figure::new("open:fixed", Unit::Seconds, fixed),
        Figure::new("open:analysis", Unit::Seconds, analysis),
    ])
}

/// The whole run and its analysis phase, from `vlie check`'s `Cold run` line.
fn parse_open(stderr: &str) -> Option<(Duration, Duration)> {
    stderr.lines().find_map(|line| {
        let rest = line.trim().strip_prefix("Cold run ")?;
        let total = probe::parse_secs(rest)?;
        let analysis = probe::after(rest, "+ analysis ").and_then(probe::parse_secs)?;
        Some((total, analysis))
    })
}

/// Time to current diagnostics after each edit, in one loaded project, and
/// the work each phase re-ran.
fn edit_figures(project: &Selected, file: &Path, args: &EditArgs) -> Result<Vec<Figure>> {
    let mut session = vlied::Session::open(&project.dir, None, args.jobs, |warning| {
        eprintln!("warning: {warning}");
    })
    .with_context(|| format!("loading {}", project.dir.display()))?;
    if args.all_diagnostics {
        session.enable_all_diagnostics();
    }
    let canonical = file.canonicalize().unwrap_or_else(|_| file.to_path_buf());
    let edited = session
        .files()
        .iter()
        .copied()
        .find(|&id| session.path(id) == canonical)
        .with_context(|| format!("{} is not in the loaded workspace", file.display()))?;
    let all: Vec<_> = session.files().to_vec();
    let (_, original) = session
        .source(edited)
        .context("the edited file has no text in the database")?;

    // Analyze everything once, as an editor does after loading, so every edit
    // is measured against warm memos.
    let started = Instant::now();
    session.diagnostics(&all)?;
    let mut figures = vec![Figure::new(
        "edit:initial",
        Unit::Seconds,
        vec![started.elapsed().as_secs_f64()],
    )];

    for kind in [EditKind::Body, EditKind::Signature] {
        let text = edit(file, &original, kind).context("the chosen file has no method to edit")?;
        let text: Arc<str> = Arc::from(text);
        let (mut to_file, mut to_project) = (Vec::new(), Vec::new());
        let (mut file_work, mut project_work) = (Vec::new(), Vec::new());
        for _ in 0..args.runs {
            let before = vlie_analysis::counters::work_counts();
            let started = Instant::now();
            session.set_text(edited, text.clone());
            session.diagnostics(&[edited])?;
            to_file.push(started.elapsed().as_secs_f64());
            let after_file = vlie_analysis::counters::work_counts();
            session.diagnostics(&all)?;
            to_project.push(started.elapsed().as_secs_f64());
            let after_project = vlie_analysis::counters::work_counts();
            file_work = vlie_common::counters::delta(&before, &after_file);
            project_work = vlie_common::counters::delta(&after_file, &after_project);
            // Put the file back and bring the project current again, untimed,
            // so the next run starts from the same state.
            session.set_text(edited, original.clone());
            session.diagnostics(&all)?;
        }
        let name = kind.name();
        figures.push(Figure::new(format!("{name}:file"), Unit::Seconds, to_file));
        figures.push(Figure::new(
            format!("{name}:project"),
            Unit::Seconds,
            to_project,
        ));
        figures.extend(rerun_figures(name, "file", &file_work));
        figures.extend(rerun_figures(name, "project", &project_work));
    }
    figures.push(Figure::new(
        "memos",
        Unit::Bytes,
        vec![session.memo_usage().bytes as f64],
    ));
    Ok(figures)
}

/// The work each phase re-ran for one edit phase (`file` or `project`), as
/// `<edit>:<scope>:rerun:<phase>:<counter>`.
fn rerun_figures(edit: &str, scope: &str, work: &[WorkCount]) -> Vec<Figure> {
    work.iter()
        .map(|count| {
            Figure::new(
                format!("{edit}:{scope}:rerun:{}:{}", count.phase.name(), count.name),
                Unit::Count,
                vec![count.value as f64],
            )
        })
        .collect()
}

fn report(record: &Record, all_diagnostics: bool) {
    println!();
    println!("Editor path — minimum of runs");
    println!("{}", record.conditions.describe());
    println!(
        "diagnostics: {}",
        if all_diagnostics {
            "every one enabled"
        } else {
            "as the project configures them"
        }
    );
    println!();
    println!(
        "{:<18} {:>9} {:>9} {:>9} {:>11} {:>11} {:>11} {:>11}",
        "project", "open", "fixed", "analysis", "body file", "body proj", "sig file", "sig proj"
    );
    let min = |p: &ProjectRecord, name: &str| {
        p.figure(name)
            .and_then(Figure::stats)
            .map_or_else(|| "-".to_string(), |s| format!("{:.4}s", s.min))
    };
    for p in &record.projects {
        println!(
            "{:<18} {:>9} {:>9} {:>9} {:>11} {:>11} {:>11} {:>11}",
            p.name,
            min(p, "open:total"),
            min(p, "open:fixed"),
            min(p, "open:analysis"),
            min(p, "body:file"),
            min(p, "body:project"),
            min(p, "signature:file"),
            min(p, "signature:project"),
        );
    }
    println!();
    println!(
        "Body edit to the file's diagnostics against the {:.0} ms budget:",
        EDIT_BUDGET * 1000.0
    );
    for p in &record.projects {
        if let Some(stats) = p.figure("body:file").and_then(Figure::stats) {
            let verdict = if within_budget(stats.min) {
                "within"
            } else {
                "OVER"
            };
            println!("  {:<18} {:.1} ms, {verdict}", p.name, stats.min * 1000.0);
        }
    }
    println!();
    println!("Work re-run per phase after each edit:");
    for p in &record.projects {
        for edit in [EditKind::Body, EditKind::Signature] {
            for scope in ["file", "project"] {
                let prefix = format!("{}:{scope}:rerun:", edit.name());
                let mut phases: Vec<(String, Vec<String>)> = Vec::new();
                for f in &p.figures {
                    let Some(rest) = f.name.strip_prefix(&prefix) else {
                        continue;
                    };
                    let Some((phase, counter)) = rest.split_once(':') else {
                        continue;
                    };
                    let value = f.samples.first().copied().unwrap_or(0.0);
                    if value == 0.0 {
                        continue;
                    }
                    let cell = format!("{counter}={value}");
                    match phases.iter_mut().find(|(name, _)| name == phase) {
                        Some((_, cells)) => cells.push(cell),
                        None => phases.push((phase.to_string(), vec![cell])),
                    }
                }
                let line: Vec<String> = phases
                    .into_iter()
                    .map(|(phase, cells)| format!("{phase}: {}", cells.join(" ")))
                    .collect();
                let label = format!("{}:{scope}", edit.name());
                println!("  {:<18} {:<17} {}", p.name, label, line.join("; "));
            }
        }
    }
    println!();
    println!(
        "`fixed` is everything before the opened file can be analyzed, which an editor \
         pays once per session; `file` is the time to the edited file's diagnostics and \
         `proj` to every file's."
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "class A {\n    int f() {\n        return 1;\n    }\n}\n";

    #[test]
    fn kotlin_probe_selects_and_edits_a_block_function() {
        let project = tempfile::tempdir().unwrap();
        let file = project.path().join("A.kt");
        let source = "fun expression() = 1\nfun `a name`() { return }\n";
        std::fs::write(&file, source).unwrap();
        assert_eq!(representative_file(project.path()), Some(file.clone()));
        assert_eq!(
            edit(&file, source, EditKind::Body).unwrap(),
            "fun expression() = 1\nfun `a name`() { val vlieBenchEdit = 0; return }\n"
        );
        assert!(
            edit(&file, source, EditKind::Signature)
                .unwrap()
                .contains("`a nameVlieBench`()")
        );
    }

    #[test]
    fn kotlin_member_function_edit_and_expression_only_file() {
        let member = "class Box {\n    fun value(): Int {\n        return 1\n    }\n}\n";
        assert_eq!(
            edit(Path::new("Box.kt"), member, EditKind::Body).unwrap(),
            "class Box {\n    fun value(): Int { val vlieBenchEdit = 0;\n        return 1\n    }\n}\n"
        );
        assert!(
            edit(Path::new("Box.kt"), member, EditKind::Signature)
                .unwrap()
                .contains("fun valueVlieBench(): Int")
        );
        assert_eq!(
            edit(
                Path::new("I.kt"),
                "interface I { fun f(): Int }\nfun g() = 1\n",
                EditKind::Body
            ),
            None
        );
    }

    #[test]
    fn representative_file_skips_nested_build_directories_and_bodiless_kotlin_files() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("build/project");
        std::fs::create_dir_all(project.join("build")).unwrap();
        std::fs::create_dir_all(project.join("src")).unwrap();
        std::fs::write(
            project.join("build/Generated.kt"),
            "fun generated() { return }\n",
        )
        .unwrap();
        std::fs::write(project.join("src/ExprOnly.kt"), "fun expr() = 42\n").unwrap();
        let app = project.join("src/App.kt");
        let source = "fun run() {\n    val x = 1\n}\n";
        std::fs::write(&app, source).unwrap();

        assert_eq!(representative_file(&project), Some(app.clone()));
        assert_eq!(
            edit(&app, source, EditKind::Body).unwrap(),
            "fun run() { val vlieBenchEdit = 0;\n    val x = 1\n}\n"
        );
    }

    #[test]
    fn a_body_edit_adds_a_statement_inside_the_first_body() {
        let edited = edit(Path::new("A.java"), SOURCE, EditKind::Body).unwrap();
        assert_eq!(
            edited,
            "class A {\n    int f() { int vlieBenchEdit = 0;\n        return 1;\n    }\n}\n"
        );
    }

    #[test]
    fn a_signature_edit_renames_the_first_method() {
        let edited = edit(Path::new("A.java"), SOURCE, EditKind::Signature).unwrap();
        assert!(edited.contains("int fVlieBench()"), "{edited}");
    }

    #[test]
    fn a_file_without_a_body_has_no_edit() {
        assert_eq!(
            edit(
                Path::new("I.java"),
                "interface I { void f(); }\n",
                EditKind::Body
            ),
            None
        );
    }

    #[test]
    fn a_figure_within_the_budget_passes_and_one_over_fails() {
        assert!(within_budget(0.049));
        assert!(within_budget(EDIT_BUDGET));
        assert!(!within_budget(0.051));
    }

    #[test]
    fn check_names_each_project_over_the_budget() {
        let project = |name: &str, seconds: f64| ProjectRecord {
            language: None,
            invalid_reason: None,
            name: name.to_string(),
            figures: vec![Figure::new("body:file", Unit::Seconds, vec![seconds])],
        };
        let record = Record {
            kind: "edit".to_string(),
            label: "t".to_string(),
            conditions: Conditions::current("debug", None, false),
            projects: vec![project("fast", 0.010), project("slow", 0.080)],
        };
        let edited = vec![
            ("fast".to_string(), "A.java".to_string()),
            ("slow".to_string(), "B.java".to_string()),
        ];
        assert_eq!(
            over_budget(&record, &edited),
            vec!["slow (B.java): body:file 80.0 ms, budget 50 ms".to_string()]
        );
    }

    #[test]
    fn the_default_label_names_the_diagnostic_mode() {
        assert_eq!(default_label("warm", false), "edit-warm");
        assert_eq!(default_label("warm", true), "edit-warm-all-diagnostics");
    }

    #[test]
    fn all_diagnostics_enables_an_off_by_default_kind() {
        let tmp = tempfile::TempDir::new().unwrap();
        let src = tmp.path().join("src/main/java");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("A.java"), SOURCE).unwrap();
        let kind = vlie_common::DiagnosticKind::ALL
            .iter()
            .copied()
            .find(|k| k.configurable() && !k.enabled_by_default() && k.javac_lint().is_none())
            .expect("an off-by-default kind");
        let mut session = vlied::Session::open(tmp.path(), None, Some(1), |_| {}).unwrap();
        let file = session.files()[0];
        let on =
            |session: &vlied::Session| vlie_salsa::check_enabled(session.database(), file, kind);
        assert!(!on(&session), "{}", kind.code());
        session.enable_all_diagnostics();
        assert!(on(&session), "{}", kind.code());
    }

    #[test]
    fn parse_open_reads_total_and_analysis() {
        let stderr = "Cold run 2.000s = workspace 0.5s + classpath 0.5s + shared warmup 0.1s + prefetch 0.1s + analysis 0.800s.";
        let (total, analysis) = parse_open(stderr).unwrap();
        assert_eq!(total, Duration::from_secs(2));
        assert_eq!(analysis, Duration::from_millis(800));
    }

    #[test]
    fn session_open_reports_missing_archive_warnings_to_bench_edit() {
        let tmp = tempfile::TempDir::new().unwrap();
        let src = tmp.path().join("src/main/java");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("A.java"), SOURCE).unwrap();
        let missing = tmp.path().join("libs/missing-1.0.jar");
        let model = serde_json::json!({
            "version": 2,
            "modules": [{
                "id": ":app",
                "path": ".",
                "source_roots": [{
                    "path": src.to_string_lossy(),
                    "kind": "source",
                    "language": "java",
                    "generated": false
                }],
                "dependencies": [{
                    "id": "g:missing:1.0",
                    "group": "g",
                    "artifact": "missing",
                    "version": "1.0",
                    "path": missing.to_string_lossy(),
                    "scope": "compile"
                }]
            }]
        });
        std::fs::create_dir_all(tmp.path().join(".vlie")).unwrap();
        std::fs::write(tmp.path().join(".vlie/project.json"), model.to_string()).unwrap();

        let mut warnings = Vec::new();
        let _session = vlied::Session::open(tmp.path(), None, Some(1), |warning| {
            warnings.push(format!("warning: {warning}"));
        })
        .unwrap();
        assert_eq!(
            warnings,
            vec![format!("warning: JAR not found: {}", missing.display())]
        );
    }

    #[test]
    fn rerun_figures_separate_file_and_project_scopes() {
        let count = WorkCount {
            phase: vlie_common::counters::AnalysisPhase::Inference,
            name: "bodies_inferred",
            value: 3,
        };
        let file = rerun_figures("body", "file", &[count]);
        let project = rerun_figures("body", "project", &[count]);
        assert_eq!(file[0].name, "body:file:rerun:inference:bodies_inferred");
        assert_eq!(
            project[0].name,
            "body:project:rerun:inference:bodies_inferred"
        );
    }

    #[test]
    fn run_rejects_zero_runs() {
        let args = EditArgs {
            project: None,
            runs: 0,
            cold: false,
            jobs: None,
            all_diagnostics: false,
            check: false,
            label: None,
        };
        assert!(run(args).unwrap_err().to_string().contains("--runs"));
    }
}
