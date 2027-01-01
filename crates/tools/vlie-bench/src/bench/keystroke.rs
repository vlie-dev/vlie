// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask bench keystroke`: how long one keystroke's reparse takes
//! (ADR-0431, REQ-9883, REQ-9912).
//!
//! An open document reparses only the body an edit falls inside. This
//! times that reparse on its own, in process, for the full tree and the
//! diet tree of a Java and a Kotlin file, beside a whole parse of the same
//! text, so the figure is the parser's and not the server's: `bench lsp`
//! times the keystroke as a client waits for it. Each edit types a space at
//! the start of a line in a method body and deletes it again.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use clap::Args;
use rowan::{TextRange, TextSize};
use vlie_parse_queries::token_cache::{Edit, TokenCache};
use vlie_parse_queries::{Language, ParseMode, TextEdit};

use vlie_bench_harness::record::{Bound, Conditions, Figure, ProjectRecord, Record, Unit};

/// Each method has a declaration, 39 local initializers, a return, and a
/// closing brace. With the class delimiters this gives 5,000 lines.
const METHODS: usize = 119;
const LOCALS_PER_METHOD: usize = 39;

/// The budget of the keystrokes that fall back to a whole parse.
const NONE_DECLINED: Bound = Bound::at_most(0.0);

#[derive(Args)]
pub(crate) struct KeystrokeArgs {
    /// The files to edit; defaults to generated 5,000-line Java and Kotlin files.
    #[arg(long)]
    file: Vec<PathBuf>,
    /// Where to find the Java file.
    #[arg(long)]
    java: Option<PathBuf>,
    /// Where to find the Kotlin file.
    #[arg(long)]
    kotlin: Option<PathBuf>,
    /// Keystrokes per tree and file.
    #[arg(long, default_value_t = 200)]
    keystrokes: usize,
    /// Fail when any file and tree mode has a minimum reparse above 5 ms, or
    /// a keystroke the parser declines to reparse.
    #[arg(long)]
    check: bool,
    /// The name the results are saved under in `target/bench/`.
    #[arg(long)]
    label: Option<String>,
}

pub(crate) fn run(args: KeystrokeArgs) -> Result<()> {
    let root = super::probe::workspace_root()?;
    let mut files = args.file;
    for (dir, extension) in [(&args.java, "java"), (&args.kotlin, "kt")] {
        if let Some(dir) = dir {
            let Some(file) = vlie_bench_interactive::lsp::measured_file(dir, extension)? else {
                bail!(
                    "no .{extension} file of up to 5,000 lines outside build/ under {}",
                    dir.display()
                );
            };
            files.push(file);
        }
    }
    let inputs = if files.is_empty() {
        reference_inputs()
    } else {
        files
            .iter()
            .map(|file| {
                let text = std::fs::read_to_string(file)
                    .with_context(|| format!("reading {}", file.display()))?;
                let language = language_for_path(file)?;
                Ok((name_of(file), language, text))
            })
            .collect::<Result<Vec<_>>>()?
    };
    let conditions = Conditions::current(&super::probe::own_profile(), None, false);
    let mut projects = Vec::new();
    for (name, language, text) in inputs {
        let mut figures = Vec::new();
        for mode in [ParseMode::Full, ParseMode::Diet] {
            figures.extend(measure(&text, language, mode, args.keystrokes)?);
        }
        projects.push(ProjectRecord {
            name,
            figures,
            invalid_reason: None,
            language: None,
        });
    }
    let record = Record {
        kind: "keystroke".to_string(),
        label: args.label.unwrap_or_else(|| "keystroke".to_string()),
        gated: args.check,
        conditions,
        projects,
    };
    report(&record);
    let path = record.save(&root)?;
    println!();
    println!("saved {}", path.display());
    if args.check {
        check_budget(&record.projects)?;
    }
    Ok(())
}

/// Language supported for keystroke reparsing from a path or URI extension.
fn supported_language(path: &Path) -> Option<Language> {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(Language::from_extension)?
    {
        language @ (Language::Java | Language::Kotlin | Language::KotlinScript) => Some(language),
        _ => None,
    }
}

pub(super) fn language_for_path(file: &Path) -> Result<Language> {
    supported_language(file)
        .with_context(|| format!("{} is not a .java, .kt or .kts file", file.display()))
}

/// Ensure `byte_len` plus one inserted keystroke byte fits in `u32` (`TextSize`).
fn validate_input_len(byte_len: usize) -> Result<()> {
    byte_len
        .checked_add(1)
        .and_then(|len| u32::try_from(len).ok())
        .context("input exceeds 4 GiB TextSize limit")?;
    Ok(())
}

pub(super) fn name_of(file: &Path) -> String {
    file.file_name().map_or_else(
        || file.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// Generate exactly 5,000 lines per language, with 119 separate bodies
/// of 40 statements each and a final class delimiter.
fn reference_inputs() -> Vec<(String, Language, String)> {
    [Language::Java, Language::Kotlin]
        .into_iter()
        .map(|language| {
            let (name, mut text) = match language {
                Language::Java => ("Keystroke.java", String::from("class Keystroke {\n")),
                _ => ("Keystroke.kt", String::from("class Keystroke {\n")),
            };
            for method in 0..METHODS {
                let _ = match language {
                    Language::Java => writeln!(text, "    int method{method}(int value) {{"),
                    _ => writeln!(text, "    fun method{method}(value: Int): Int {{"),
                };
                for local in 0..LOCALS_PER_METHOD {
                    let constant = method * LOCALS_PER_METHOD + local;
                    let _ = match language {
                        Language::Java => writeln!(
                            text,
                            "        int local{local} = (value + {constant}) * (value - {local});"
                        ),
                        _ => writeln!(
                            text,
                            "        val local{local} = (value + {constant}) * (value - {local})"
                        ),
                    };
                }
                let last_local = LOCALS_PER_METHOD - 1;
                let _ = match language {
                    Language::Java => writeln!(text, "        return local{last_local};"),
                    _ => writeln!(text, "        return local{last_local}"),
                };
                text.push_str("    }\n");
            }
            text.push_str("}\n");
            (name.to_string(), language, text)
        })
        .collect()
}

fn reparse_figure(mode: ParseMode) -> &'static str {
    match mode {
        ParseMode::Full => "full: minimum keystroke reparse",
        ParseMode::Diet => "diet: minimum keystroke reparse",
    }
}

fn declined_figure(mode: ParseMode) -> &'static str {
    match mode {
        ParseMode::Full => "full: declined reparses",
        ParseMode::Diet => "diet: declined reparses",
    }
}

/// Fails when a file's fastest reparse in either mode is over the budget, or
/// when the parser declined a keystroke. Every edited line was seen to
/// reparse incrementally before the run, so a declined one is a defect that
/// the minimum of the other samples would hide.
fn check_budget(projects: &[ProjectRecord]) -> Result<()> {
    let mut failures = Vec::new();
    for project in projects {
        for mode in [ParseMode::Full, ParseMode::Diet] {
            for (name, budget) in [
                (
                    reparse_figure(mode),
                    vlie_bench_interactive::lsp::KEYSTROKE_BUDGET,
                ),
                (declined_figure(mode), NONE_DECLINED),
            ] {
                let figure = project.figure(name);
                let (unit, measured) = figure
                    .and_then(|figure| Some((figure.unit, figure.measured()?)))
                    .with_context(|| format!("{}: missing {name} samples", project.name))?;
                if !budget.admits(measured) {
                    failures.push(format!(
                        "{}: {name} {} exceeds {}",
                        project.name,
                        unit.show(measured),
                        unit.show(budget.limit)
                    ));
                }
            }
        }
    }
    if !failures.is_empty() {
        bail!("{}", failures.join("\n"));
    }
    Ok(())
}

/// The whole parse's time and each keystroke's reparse time of `text`.
fn measure(
    text: &str,
    language: Language,
    mode: ParseMode,
    keystrokes: usize,
) -> Result<Vec<Figure>> {
    if keystrokes == 0 {
        bail!("keystrokes must be greater than zero");
    }
    validate_input_len(text.len())?;
    let mut whole = Vec::new();
    for _ in 0..5 {
        let started = Instant::now();
        std::hint::black_box(vlie_parse_queries::parse_text(
            "",
            std::hint::black_box(text),
            language,
            mode,
        ));
        whole.push(started.elapsed().as_secs_f64());
    }
    let lines: Vec<usize> = reparseable_body_lines(text, language, Some(keystrokes.div_ceil(2)))
        .into_iter()
        .map(|(_, offset)| offset)
        .collect();
    if lines.is_empty() {
        bail!("no line inside a body to edit");
    }
    let initial = vlie_parse_queries::parse_text("", text, language, mode);
    let mut green = initial.green().clone();
    let mut errors = initial.errors.to_vec();
    let mut tokens = TokenCache::new(language, text.into());
    let mut reparses = Vec::new();
    let mut declined = 0;
    for k in 0..keystrokes {
        let offset = lines[k / 2 % lines.len()];
        let at = TextSize::try_from(offset).context("file exceeds 4 GiB TextSize limit")?;
        let edit = if k % 2 == 0 {
            TextEdit::new(TextRange::empty(at), " ")
        } else {
            TextEdit::new(TextRange::at(at, TextSize::from(1)), "")
        };
        let current = tokens.snapshot().source_arc().clone();
        let next: std::sync::Arc<str> =
            vlie_parse_queries::apply_edits(&current, std::slice::from_ref(&edit)).into();
        let token_edit = Edit::of(&edit).context("the edit is too long")?;
        // A keystroke updates the file's tokens and reparses the body they are
        // in. A reparse the parser declines falls back to a whole parse, as
        // `full_cst` does, and the keystroke costs both.
        let started = Instant::now();
        tokens.edit(next.clone(), &[token_edit]);
        let reparsed = std::hint::black_box(vlie_parse_queries::incremental_reparse(
            &green,
            &errors,
            &current,
            &edit,
            tokens.snapshot(),
            mode,
        ));
        let (new_green, new_errors) = match reparsed {
            Some(found) => found,
            None => {
                declined += 1;
                let parsed = vlie_parse_queries::parse_text("", &next, language, mode);
                (parsed.green().clone(), parsed.errors.to_vec())
            }
        };
        reparses.push(started.elapsed().as_secs_f64());
        green = new_green;
        errors = new_errors;
    }
    let tree = match mode {
        ParseMode::Full => "full",
        ParseMode::Diet => "diet",
    };
    Ok(vec![
        Figure::new(format!("{tree}: whole parse"), Unit::Seconds, whole),
        Figure::new(
            format!("{tree}: p95 keystroke reparse"),
            Unit::Seconds,
            vec![vlie_bench_interactive::lsp::percentile(&reparses, 0.95)],
        ),
        Figure::new(
            format!("{tree}: p50 keystroke reparse"),
            Unit::Seconds,
            vec![vlie_bench_interactive::lsp::percentile(&reparses, 0.5)],
        ),
        Figure::new(reparse_figure(mode), Unit::Seconds, reparses)
            .with_budget(vlie_bench_interactive::lsp::KEYSTROKE_BUDGET),
        Figure::new(declined_figure(mode), Unit::Count, vec![declined as f64])
            .with_budget(NONE_DECLINED),
    ])
}

/// 0-based `(line_index, byte_offset)` pairs where inserting and deleting a
/// leading space reparses incrementally inside a body in both `Full` and
/// `Diet` parse modes, ordered from the midpoint of `text` outward and capped
/// at `limit` matches when provided.
fn reparseable_body_lines(
    text: &str,
    language: Language,
    limit: Option<usize>,
) -> Vec<(usize, usize)> {
    let mut starts = Vec::new();
    let mut offset = 0usize;
    for line in text.split_inclusive('\n') {
        starts.push(offset);
        offset += line.len();
    }
    if starts.is_empty() || limit == Some(0) {
        return Vec::new();
    }

    let full = vlie_parse_queries::parse_text("", text, language, ParseMode::Full);
    let diet = vlie_parse_queries::parse_text("", text, language, ParseMode::Diet);
    let base_tokens = TokenCache::new(language, text.into());
    let midpoint = starts.len() / 2;
    let mut order: Vec<usize> = (0..starts.len()).collect();
    order.sort_by_key(|&idx| (idx.abs_diff(midpoint), idx));

    let mut found = Vec::new();
    for idx in order {
        let line_offset = starts[idx];
        let Ok(at) = TextSize::try_from(line_offset) else {
            continue;
        };
        let insert = TextEdit::new(TextRange::empty(at), " ");
        let delete = TextEdit::new(TextRange::at(at, TextSize::from(1)), "");
        let Some(insert_token_edit) = Edit::of(&insert) else {
            continue;
        };
        let after_insert: std::sync::Arc<str> =
            vlie_parse_queries::apply_edits(text, std::slice::from_ref(&insert)).into();
        let mut inserted_tokens = base_tokens.clone();
        inserted_tokens.edit(after_insert.clone(), &[insert_token_edit]);
        let reparses = |parsed: &vlie_parse_queries::queries::ParseResult, mode: ParseMode| {
            let (green, errors) = vlie_parse_queries::incremental_reparse(
                parsed.green(),
                &parsed.errors,
                text,
                &insert,
                inserted_tokens.snapshot(),
                mode,
            )?;
            vlie_parse_queries::incremental_reparse(
                &green,
                &errors,
                &after_insert,
                &delete,
                base_tokens.snapshot(),
                mode,
            )
        };
        if reparses(&full, ParseMode::Full).is_some() && reparses(&diet, ParseMode::Diet).is_some()
        {
            found.push((idx, line_offset));
            if limit.is_some_and(|cap| found.len() >= cap) {
                break;
            }
        }
    }
    found
}

/// Pick the 0-based line nearest the middle of `text` where inserting and
/// deleting a leading space reparses incrementally inside a method or function
/// body in both `Full` and `Diet` parse modes, falling back to the midpoint
/// only when the file contains no reparseable body.
pub(super) fn keystroke_line(uri: &str, text: &str) -> usize {
    let lines = text.split_inclusive('\n').count();
    let midpoint = lines / 2;
    if lines == 0 {
        return 0;
    }
    let language = supported_language(Path::new(uri)).unwrap_or(Language::Java);
    reparseable_body_lines(text, language, Some(1))
        .first()
        .map_or(midpoint, |&(line, _)| line)
}

fn report(record: &Record) {
    println!("{}", record.conditions.describe());
    for project in &record.projects {
        println!();
        println!("{}", project.name);
        for figure in &project.figures {
            let Some(stats) = figure.stats() else {
                continue;
            };
            match figure.unit {
                Unit::Count => println!("  {:<32} {:>9.0}", figure.name, stats.min),
                _ => println!("  {:<32} {:>7.2} ms", figure.name, stats.min * 1000.0),
            }
        }
    }
    println!();
    println!(
        "budget: a keystroke's reparse under {:.0} ms (ADR-0431), none declined",
        vlie_bench_interactive::lsp::KEYSTROKE_BUDGET.limit * 1000.0
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reparseable_body_lines_select_incremental_body_lines_for_all_indentations() {
        let java = "class A {\n    void f() {\n        int a = 1;\n        int b = 2;\n    }\n}\n";
        let java_indices: Vec<usize> = reparseable_body_lines(java, Language::Java, None)
            .into_iter()
            .map(|(idx, _)| idx)
            .collect();
        assert_eq!(java_indices, [3, 2, 4]);

        let tabbed = "class A {\n\tvoid f() {\n\t\tint a = 1;\n\t}\n}\n";
        let tabbed_indices: Vec<usize> = reparseable_body_lines(tabbed, Language::Java, None)
            .into_iter()
            .map(|(idx, _)| idx)
            .collect();
        assert_eq!(tabbed_indices, [2, 3]);

        // Top-level Kotlin function with two-space indentation: the parser
        // boundary rule finds it without an indentation heuristic.
        let kotlin = "fun f(): Int {\n  val a = 1\n  return a\n}\n";
        let kotlin_indices: Vec<usize> = reparseable_body_lines(kotlin, Language::Kotlin, None)
            .into_iter()
            .map(|(idx, _)| idx)
            .collect();
        assert_eq!(kotlin_indices, [2, 1, 3]);
    }

    #[test]
    fn every_keystroke_reparses_a_java_body() {
        let text = "class A {\n    void f() {\n        int a = 1;\n        int b = 2;\n    }\n}\n";
        let figures = measure(text, Language::Java, ParseMode::Full, 20).unwrap();
        let declined = figures
            .iter()
            .find(|f| f.name == "full: declined reparses")
            .unwrap();
        assert_eq!(declined.samples, [0.0]);
    }

    #[test]
    fn keystroke_gate_reference_inputs() {
        let lines_per_method = LOCALS_PER_METHOD + 3;
        let midpoint = 5_000 / 2;
        let mut expected_line_indices: Vec<usize> = (1..4_999)
            .filter(|&idx| (idx - 1) % lines_per_method != 0)
            .collect();
        expected_line_indices.sort_by_key(|&idx| (idx.abs_diff(midpoint), idx));
        expected_line_indices.truncate(100);

        for (_, language, text) in reference_inputs() {
            assert_eq!(text.lines().count(), 5_000);
            let body_statements = text
                .lines()
                .filter(|line| line.starts_with("        ") && !line.trim().is_empty())
                .count();
            assert_eq!(body_statements, METHODS * (LOCALS_PER_METHOD + 1));

            let mut line_starts = Vec::with_capacity(5_000);
            let mut offset = 0usize;
            for line in text.split_inclusive('\n') {
                line_starts.push(offset);
                offset += line.len();
            }
            let expected: Vec<(usize, usize)> = expected_line_indices
                .iter()
                .map(|&idx| (idx, line_starts[idx]))
                .collect();
            assert_eq!(reparseable_body_lines(&text, language, Some(100)), expected);

            let return_line = match language {
                Language::Java => "        return local38;\n",
                _ => "        return local38\n",
            };
            assert_eq!(text.matches(return_line).count(), METHODS);
            for mode in [ParseMode::Full, ParseMode::Diet] {
                let figures = measure(&text, language, mode, 20).unwrap();
                assert_eq!(
                    figures
                        .iter()
                        .find(|f| f.name.ends_with("declined reparses"))
                        .unwrap()
                        .samples,
                    [0.0]
                );
                assert_eq!(
                    figures
                        .iter()
                        .find(|f| f.name == reparse_figure(mode))
                        .unwrap()
                        .samples
                        .len(),
                    20
                );
            }
        }
    }

    #[test]
    fn keystroke_gate_checks_minimum_per_file_and_mode() {
        let budget = vlie_bench_interactive::lsp::KEYSTROKE_BUDGET.limit;
        let mut projects = ["Keystroke.java", "Keystroke.kt"].map(|name| ProjectRecord {
            language: None,
            invalid_reason: None,
            name: name.to_string(),
            figures: [ParseMode::Full, ParseMode::Diet]
                .into_iter()
                .flat_map(|mode| {
                    [
                        Figure::new(
                            reparse_figure(mode),
                            Unit::Seconds,
                            vec![budget * 2.0, budget],
                        ),
                        Figure::new(declined_figure(mode), Unit::Count, vec![0.0]),
                    ]
                })
                .collect(),
        });
        assert!(check_budget(&projects).is_ok());
        projects[0].figures[0].samples = vec![budget * 2.0];
        projects[1].figures[2].samples = vec![budget * 3.0];
        let error = check_budget(&projects).unwrap_err().to_string();
        assert_eq!(
            error,
            "Keystroke.java: full: minimum keystroke reparse 10.000 ms exceeds 5.000 ms\n\
             Keystroke.kt: diet: minimum keystroke reparse 15.000 ms exceeds 5.000 ms"
        );
        projects[1].figures[2].samples.clear();
        assert!(
            check_budget(&projects)
                .unwrap_err()
                .to_string()
                .contains("missing")
        );
        assert!(measure("", Language::Java, ParseMode::Full, 0).is_err());
    }

    /// A declined keystroke fails the gate however fast the others are, and
    /// so does a record that doesn't count them.
    #[test]
    fn keystroke_gate_rejects_a_declined_reparse() {
        let source = "class A {\n    void f() {\n        int a = 1;\n    }\n}\n";
        let mut project = ProjectRecord {
            language: None,
            invalid_reason: None,
            name: "A.java".to_string(),
            figures: [ParseMode::Full, ParseMode::Diet]
                .into_iter()
                .flat_map(|mode| measure(source, Language::Java, mode, 2).unwrap())
                .collect(),
        };
        for figure in &mut project.figures {
            let budget = if figure.name.ends_with("minimum keystroke reparse") {
                // The clock isn't under test here.
                figure.samples = vec![0.001];
                Some(vlie_bench_interactive::lsp::KEYSTROKE_BUDGET)
            } else if figure.name.ends_with("declined reparses") {
                Some(NONE_DECLINED)
            } else {
                None
            };
            assert_eq!(figure.budget, budget, "{}", figure.name);
        }
        assert!(check_budget(std::slice::from_ref(&project)).is_ok());

        let declined = project
            .figures
            .iter()
            .position(|figure| figure.name == declined_figure(ParseMode::Diet))
            .unwrap();
        project.figures[declined].samples = vec![3.0];
        assert_eq!(
            check_budget(std::slice::from_ref(&project))
                .unwrap_err()
                .to_string(),
            "A.java: diet: declined reparses 3 exceeds 0"
        );
        project.figures.remove(declined);
        assert!(check_budget(&[project]).is_err());
    }

    #[test]
    fn language_for_path_handles_java_kt_kts_and_rejects_other() {
        assert_eq!(
            language_for_path(Path::new("A.java")).unwrap(),
            Language::Java
        );
        assert_eq!(
            language_for_path(Path::new("A.kt")).unwrap(),
            Language::Kotlin
        );
        assert_eq!(
            language_for_path(Path::new("build.gradle.kts")).unwrap(),
            Language::KotlinScript
        );
        assert!(language_for_path(Path::new("notes.txt")).is_err());
    }

    #[test]
    fn validate_input_len_bounds_before_parsing() {
        assert!(validate_input_len(0).is_ok());
        assert!(validate_input_len(u32::MAX as usize - 1).is_ok());
        assert!(validate_input_len(u32::MAX as usize).is_err());
        assert!(validate_input_len(usize::MAX).is_err());
    }

    #[test]
    fn every_keystroke_reparses_a_kotlin_script() {
        let script = "fun task() {\n        val a = 1\n        val b = a + 2\n}\n";
        let figures = measure(script, Language::KotlinScript, ParseMode::Full, 4).unwrap();
        let declined = figures
            .iter()
            .find(|f| f.name == "full: declined reparses")
            .unwrap();
        assert_eq!(declined.samples, [0.0]);
    }
}
