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

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use vlie_parse_queries::AstNode as _;
use vlie_runtime::counters::WorkCount;
use vlie_syntax_kind::SyntaxKind;

use super::probe::{self, Selected};
use vlie_bench_harness::record::{Bound, Conditions, Figure, ProjectRecord, Record, Unit};

#[derive(Args)]
pub struct EditArgs {
    /// Measure one corpus project, by name, instead of the probe set.
    #[arg(long)]
    pub project: Option<String>,
    /// Runs of each measurement; the minimum is reported.
    #[arg(long, default_value_t = 3)]
    pub runs: usize,
    /// Clear the stub cache before every open, measuring cold start.
    #[arg(long)]
    pub cold: bool,
    /// Analysis workers for the loaded project; the default lets `vlie`
    /// choose.
    #[arg(long)]
    pub jobs: Option<usize>,
    /// Enable every diagnostic before the project is analyzed, so the edit is
    /// measured with the whole advisory catalog (REQ-7112).
    #[arg(long)]
    pub all_diagnostics: bool,
    /// Exit non-zero when a project's body edit takes longer than the 50 ms
    /// budget.
    #[arg(long)]
    pub check: bool,
    /// The name the results are saved under in `target/bench/`, after the
    /// revision.
    #[arg(long)]
    pub label: Option<String>,
    /// Retain the edit work counters and memory without timing the edits.
    #[arg(long, conflicts_with = "check")]
    pub checks_only: bool,
}

/// The time a body edit may take to its file's current diagnostics
/// (REQ-7112).
pub const EDIT_BUDGET: Bound = Bound::at_most(0.050);

/// The two edits an editor sees most.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum EditKind {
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

pub fn run(args: EditArgs) -> Result<()> {
    ensure!(args.runs > 0, "--runs must be at least 1");
    let root = probe::workspace_root()?;
    // Opening runs the `vlie` binary and editing runs the analyzer linked into
    // this one, so both come from this build's profile: a run measures one
    // build (REQ-9463).
    let profile = probe::own_profile();
    let binary = root.join("target").join(&profile).join("vlie");
    if !binary.exists() {
        bail!("{}", missing_binary(&binary, &profile));
    }
    let selected = probe::select(&root, args.project.as_deref())?;
    let conditions = Conditions::current(&profile, args.jobs, args.cold);

    let mut projects = Vec::new();
    let mut edited_files = Vec::new();
    for project in &selected {
        let Some((edited_file, record)) = measure_project(
            project,
            |file| {
                writeln!(
                    std::io::stderr(),
                    "editing {} ({} runs, {})...",
                    project.name,
                    args.runs,
                    file.strip_prefix(&project.dir).unwrap_or(file).display()
                )
                .expect("failed printing to stderr");
                if args.checks_only {
                    Ok(Vec::new())
                } else {
                    open_figures(&binary, project, file, &args)
                }
            },
            |file| edit_figures(project, file, &args),
        )?
        else {
            writeln!(
                std::io::stderr(),
                "skipping {} — no Java or Kotlin source with a block body",
                project.name
            )
            .expect("failed printing to stderr");
            continue;
        };
        edited_files.push((project.name.clone(), edited_file));
        projects.push(record);
    }
    if projects.is_empty() {
        bail!("no project had a file to edit");
    }

    let label = args
        .label
        .unwrap_or_else(|| default_label(&conditions.cache, args.all_diagnostics));
    let mut record = Record {
        kind: "edit".to_string(),
        label,
        gated: args.check,
        conditions,
        projects,
    };
    if args.checks_only {
        record.retain_checks();
        record.write_checks(&mut std::io::stdout().lock());
    } else {
        write!(
            std::io::stdout(),
            "{}",
            render_report(&record, args.all_diagnostics)
        )
        .expect("failed printing to stdout");
    }
    let path = record.save(&root)?;
    writeln!(std::io::stdout()).expect("failed printing to stdout");
    writeln!(std::io::stdout(), "saved {}", path.display()).expect("failed printing to stdout");
    if args.check {
        let over = over_budget(&record, &edited_files);
        if !over.is_empty() {
            bail!(
                "body edit over the budget or not measured:\n{}",
                over.join("\n")
            );
        }
    }
    Ok(())
}

/// The error for a build profile whose `vlie` binary is missing.
pub fn missing_binary(binary: &Path, profile: &str) -> String {
    format!(
        "no vlie binary at {}; build it with the profile this benchmark runs in: \
         cargo build --profile {} -p vlie -p vlied",
        binary.display(),
        if profile == "debug" { "dev" } else { profile }
    )
}

/// The name a run is saved under when `--label` gives none. It names the
/// diagnostic mode, so a run with every diagnostic on never overwrites one
/// with the project's configuration.
pub fn default_label(cache: &str, all_diagnostics: bool) -> String {
    let mode = if all_diagnostics {
        "-all-diagnostics"
    } else {
        ""
    };
    format!("edit-{cache}{mode}")
}

/// One line per project whose `body:file` minimum exceeds [`EDIT_BUDGET`] or
/// wasn't measured, naming the project, the edited file and the figure.
pub fn over_budget(record: &Record, edited: &[(String, String)]) -> Vec<String> {
    record
        .projects
        .iter()
        .filter_map(|project| {
            let minimum = project.figure("body:file").and_then(Figure::measured);
            let measured = match minimum {
                Some(minimum) if EDIT_BUDGET.admits(minimum) => return None,
                Some(minimum) => format!("{:.1} ms", minimum * 1000.0),
                None => "missing".to_string(),
            };
            let file = edited
                .iter()
                .find(|(name, _)| *name == project.name)
                .map_or("?", |(_, file)| file.as_str());
            Some(format!(
                "{} ({file}): body:file {measured}, budget {:.0} ms",
                project.name,
                EDIT_BUDGET.limit * 1000.0
            ))
        })
        .collect()
}

/// Select one project's representative file via workspace source discovery,
/// measure fresh-process opens before loading the in-process analysis session,
/// and return the edited relative path alongside its [`ProjectRecord`].
pub fn measure_project(
    project: &Selected,
    measure_open: impl FnOnce(&Path) -> Result<Vec<Figure>>,
    measure_edit: impl FnOnce(&Path) -> Result<Vec<Figure>>,
) -> Result<Option<(String, ProjectRecord)>> {
    let Some(file) = representative_file(&project.dir)? else {
        return Ok(None);
    };
    let mut figures = measure_open(&file)?;
    figures.extend(measure_edit(&file)?);
    let relative = file
        .strip_prefix(&project.dir)
        .unwrap_or(&file)
        .display()
        .to_string();
    Ok(Some((
        relative,
        ProjectRecord {
            language: project.language,
            invalid_reason: None,
            name: project.name.clone(),
            figures,
        },
    )))
}

/// The Java or Kotlin file of median size in the workspace's discovered source
/// files with a block body to edit, ties broken by path, so two runs edit the
/// same file. Uses [`vlie_workspace::discover_workspace`] without opening an
/// analysis session, so classpath prefetch and stub-cache writes cannot overlap
/// with the timed fresh-process open runs (REQ-7061).
///
/// # Errors
///
/// Returns `Err` when a source can't be read, because a choice from the others
/// edits another file, and its figures don't compare with an earlier run's.
pub fn representative_file(project: &Path) -> Result<Option<PathBuf>> {
    let vfs = vlie_vfs::Vfs::new();
    let root = vlie_vfs::Vfs::canonical_path(project);
    let discovered = vlie_workspace::discover_workspace(&root, &vfs.disk_reader());
    let sources = discovered
        .source_files()
        .filter(|path| path.extension().is_some_and(|e| e == "java" || e == "kt"))
        .map(|path| {
            let size = std::fs::metadata(path)
                .with_context(|| format!("reading {}", path.display()))?
                .len();
            Ok((size, path.to_path_buf()))
        })
        .collect::<Result<Vec<_>>>()?;
    median_with_a_body(sources, |path| std::fs::read_to_string(path))
}

/// The one of `sources`, each with its size, nearest the median size that has a
/// block body to edit, as `read` gives its text. A file that isn't UTF-8 has
/// none, as a session can't edit it.
pub fn median_with_a_body(
    mut sources: Vec<(u64, PathBuf)>,
    mut read: impl FnMut(&Path) -> std::io::Result<String>,
) -> Result<Option<PathBuf>> {
    sources.sort_unstable();
    // Walk outward from the median until a file has a method body to edit.
    let mid = sources.len() / 2;
    for step in 0..sources.len() {
        let index = if step % 2 == 0 {
            mid + step / 2
        } else {
            mid.wrapping_sub(step / 2 + 1)
        };
        let Some((_, path)) = sources.get(index) else {
            continue;
        };
        let text = match read(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::InvalidData => continue,
            Err(error) => {
                return Err(error).with_context(|| format!("reading {}", path.display()));
            }
        };
        if edit(path, &text, EditKind::Body).is_some() {
            return Ok(Some(path.clone()));
        }
    }
    Ok(None)
}

/// `text` with one edit of `kind` applied to its first method: a local
/// declaration after the body's opening brace, or a suffix on the method's
/// name. `None` when the file has no method with a body.
pub fn edit(path: &Path, text: &str, kind: EditKind) -> Option<String> {
    let kotlin = path.extension().is_some_and(|extension| extension == "kt");
    let (root, declaration, block, name) = if kotlin {
        let parse = vlie_parse_queries::parse_kotlin(text, vlie_parse_queries::ParseMode::Full);
        (
            parse.tree().syntax().clone(),
            SyntaxKind::KT_FUN_DECL,
            SyntaxKind::KT_BLOCK,
            SyntaxKind::KT_NAME,
        )
    } else {
        let parse = vlie_parse_queries::parse_java(text, vlie_parse_queries::ParseMode::Full);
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
    let token_end = |node: &vlie_parse_queries::SyntaxNode, kind: SyntaxKind| {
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
    let mut runs = Vec::with_capacity(args.runs);
    for _ in 0..args.runs {
        if args.cold {
            probe::clear_stub_cache()?;
        }
        let mut command = std::process::Command::new(binary);
        configure_open(&mut command, file, &project.dir, args.jobs);
        let out = command.output().with_context(|| {
            format!("running {} on {}", binary.display(), project.dir.display())
        })?;
        let stderr = String::from_utf8_lossy(&out.stderr);
        runs.push(parse_open(&stderr).with_context(|| {
            format!(
                "could not parse the timing for {}; stderr:\n{stderr}",
                project.name
            )
        })?);
    }
    Ok(open_run_figures(&runs))
}

/// Add the arguments of one timed `vlie check --file` run to `command`.
pub fn configure_open(
    command: &mut std::process::Command,
    file: &Path,
    project: &Path,
    jobs: Option<usize>,
) {
    command
        .args(["check", "--file"])
        .arg(file)
        .arg("--project")
        .arg(project)
        .env("VLIE_NO_DAEMON", "1");
    if let Some(jobs) = jobs {
        command.arg("--jobs").arg(jobs.to_string());
    }
}

/// The open figures of `runs`, each the whole time and the analysis time. The
/// fixed part of a run is what's left, never negative.
pub fn open_run_figures(runs: &[(Duration, Duration)]) -> Vec<Figure> {
    let seconds = |pick: fn(&(Duration, Duration)) -> Duration| -> Vec<f64> {
        runs.iter().map(|run| pick(run).as_secs_f64()).collect()
    };
    vec![
        Figure::new("open:total", Unit::Seconds, seconds(|run| run.0)),
        Figure::new(
            "open:fixed",
            Unit::Seconds,
            seconds(|run| run.0.saturating_sub(run.1)),
        ),
        Figure::new("open:analysis", Unit::Seconds, seconds(|run| run.1)),
    ]
}

/// The whole run and its analysis phase, from `vlie check`'s `Cold run` line.
pub fn parse_open(stderr: &str) -> Option<(Duration, Duration)> {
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
    let mut session = vlied_check::Session::open(&project.dir, None, args.jobs, |warning| {
        writeln!(std::io::stderr(), "warning: {warning}").expect("failed printing to stderr");
    })
    .with_context(|| format!("loading {}", project.dir.display()))?;
    if args.all_diagnostics {
        session.enable_all_diagnostics();
    }
    let canonical = vlie_vfs::Vfs::canonical_path(file);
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
    let started = (!args.checks_only).then(Instant::now);
    session.diagnostics(&all)?;
    let mut figures = Vec::new();
    if let Some(started) = started {
        figures.push(Figure::new(
            "edit:initial",
            Unit::Seconds,
            vec![started.elapsed().as_secs_f64()],
        ));
    }

    for kind in [EditKind::Body, EditKind::Signature] {
        let text = edit(file, &original, kind).context("the chosen file has no method to edit")?;
        let text: Arc<str> = Arc::from(text);
        let (mut to_file, mut to_project) = (Vec::new(), Vec::new());
        let (mut file_work, mut project_work) = (Vec::new(), Vec::new());
        for _ in 0..args.runs {
            let before = vlie_analysis::counters::work_counts();
            let started = (!args.checks_only).then(Instant::now);
            session.set_text(edited, text.clone());
            session.diagnostics(&[edited])?;
            if let Some(started) = started {
                to_file.push(started.elapsed().as_secs_f64());
            }
            let after_file = vlie_analysis::counters::work_counts();
            session.diagnostics(&all)?;
            if let Some(started) = started {
                to_project.push(started.elapsed().as_secs_f64());
            }
            let after_project = vlie_analysis::counters::work_counts();
            file_work = vlie_runtime::counters::delta(&before, &after_file);
            project_work = vlie_runtime::counters::delta(&after_file, &after_project);
            // Put the file back and bring the project current again, untimed,
            // so the next run starts from the same state.
            session.set_text(edited, original.clone());
            session.diagnostics(&all)?;
        }
        let name = kind.name();
        let budget = (kind == EditKind::Body).then_some(EDIT_BUDGET);
        figures
            .push(Figure::new(format!("{name}:file"), Unit::Seconds, to_file).with_budget(budget));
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
pub fn rerun_figures(edit: &str, scope: &str, work: &[WorkCount]) -> Vec<Figure> {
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

/// The table of a run, each body edit's verdict and the work each edit re-ran.
pub fn render_report(record: &Record, all_diagnostics: bool) -> String {
    let mut out = String::new();
    let _ = writeln!(out);
    let _ = writeln!(out, "Editor path — minimum of runs");
    let _ = writeln!(out, "{}", record.conditions.describe());
    let _ = writeln!(
        out,
        "diagnostics: {}",
        if all_diagnostics {
            "every one enabled"
        } else {
            "as the project configures them"
        }
    );
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "{:<18} {:>9} {:>9} {:>9} {:>11} {:>11} {:>11} {:>11}",
        "project", "open", "fixed", "analysis", "body file", "body proj", "sig file", "sig proj"
    );
    let min = |p: &ProjectRecord, name: &str| {
        p.figure(name)
            .and_then(Figure::stats)
            .map_or_else(|| "-".to_string(), |s| format!("{:.4}s", s.min))
    };
    for p in &record.projects {
        let _ = writeln!(
            out,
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
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "Body edit to the file's diagnostics against the {:.0} ms budget:",
        EDIT_BUDGET.limit * 1000.0
    );
    for p in &record.projects {
        let Some(stats) = p.figure("body:file").and_then(Figure::stats) else {
            let _ = writeln!(out, "  {:<18} missing", p.name);
            continue;
        };
        let verdict = if EDIT_BUDGET.admits(stats.min) {
            "within"
        } else {
            "OVER"
        };
        let _ = writeln!(
            out,
            "  {:<18} {:.1} ms, {verdict}",
            p.name,
            stats.min * 1000.0
        );
    }
    let _ = writeln!(out);
    let _ = writeln!(out, "Work re-run per phase after each edit:");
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
                let _ = writeln!(out, "  {:<18} {:<17} {}", p.name, label, line.join("; "));
            }
        }
    }
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "`fixed` is everything before the opened file can be analyzed, which an editor \
         pays once per session; `file` is the time to the edited file's diagnostics and \
         `proj` to every file's."
    );
    out
}
