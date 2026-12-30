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
use vlie_parser::token_cache::{Edit, TokenCache};
use vlie_parser::{Language, ParseMode, TextEdit};

use super::record::{Conditions, Figure, ProjectRecord, Record, Unit};

/// Each method has a declaration, 39 local initializers, a return, and a
/// closing brace. With the class delimiters this gives 5,000 lines.
const METHODS: usize = 119;
const LOCALS_PER_METHOD: usize = 39;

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
    /// Fail when any file and tree mode has a minimum reparse above 5 ms.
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
            let Some(file) = super::lsp::measured_file(dir, extension)? else {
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

fn language_for_path(file: &Path) -> Result<Language> {
    match file.extension().and_then(|e| e.to_str()) {
        Some("java") => Ok(Language::Java),
        Some("kt") => Ok(Language::Kotlin),
        Some("kts") => Ok(Language::KotlinScript),
        _ => bail!("{} is not a .java, .kt or .kts file", file.display()),
    }
}

/// Ensure `byte_len` plus one inserted keystroke byte fits in `u32` (`TextSize`).
fn validate_input_len(byte_len: usize) -> Result<()> {
    byte_len
        .checked_add(1)
        .and_then(|len| u32::try_from(len).ok())
        .context("input exceeds 4 GiB TextSize limit")?;
    Ok(())
}

fn name_of(file: &Path) -> String {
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

fn check_budget(projects: &[ProjectRecord]) -> Result<()> {
    let mut failures = Vec::new();
    for project in projects {
        for mode in [ParseMode::Full, ParseMode::Diet] {
            let name = reparse_figure(mode);
            let stats = project
                .figure(name)
                .and_then(Figure::stats)
                .with_context(|| format!("{}: missing {name} samples", project.name))?;
            if stats.min > super::lsp::KEYSTROKE_BUDGET {
                failures.push(format!(
                    "{}: {name} {:.3} ms exceeds {:.0} ms",
                    project.name,
                    stats.min * 1000.0,
                    super::lsp::KEYSTROKE_BUDGET * 1000.0
                ));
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
    let parse = |source: &str| match language {
        Language::Kotlin => {
            let parse = vlie_parser::parse_kotlin(source, mode);
            (parse.green().clone(), parse.errors().to_vec())
        }
        Language::KotlinScript => {
            let parse = vlie_parser::parse_kotlin_script(source, mode);
            (parse.green().clone(), parse.errors().to_vec())
        }
        _ => {
            let parse = vlie_parser::parse_java(source, mode);
            (parse.green().clone(), parse.errors().to_vec())
        }
    };
    let mut whole = Vec::new();
    for _ in 0..5 {
        let started = Instant::now();
        std::hint::black_box(parse(std::hint::black_box(text)));
        whole.push(started.elapsed().as_secs_f64());
    }
    let lines = body_lines(text);
    if lines.is_empty() {
        bail!("no line inside a body to edit");
    }
    let (mut green, mut errors) = parse(text);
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
            vlie_parser::apply_edits(&current, std::slice::from_ref(&edit)).into();
        let token_edit = Edit::of(&edit).context("the edit is too long")?;
        // A keystroke updates the file's tokens and reparses the body they are
        // in. A reparse the parser declines falls back to a whole parse, as
        // `full_cst` does, and the keystroke costs both.
        let started = Instant::now();
        tokens.edit(next.clone(), &[token_edit]);
        let reparsed = std::hint::black_box(vlie_parser::incremental_reparse(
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
                parse(&next)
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
            vec![super::lsp::percentile(&reparses, 0.95)],
        ),
        Figure::new(
            format!("{tree}: p50 keystroke reparse"),
            Unit::Seconds,
            vec![super::lsp::percentile(&reparses, 0.5)],
        ),
        Figure::new(reparse_figure(mode), Unit::Seconds, reparses),
        Figure::new(
            format!("{tree}: declined reparses"),
            Unit::Count,
            vec![declined as f64],
        ),
    ])
}

/// The offsets of line starts inside method bodies: each non-blank line
/// indented by eight spaces or two tabs or more, where a space typed at
/// the start stays inside the body in Java and Kotlin alike.
fn body_lines(text: &str) -> Vec<usize> {
    let mut found = Vec::new();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let indented = line.starts_with("        ") || line.starts_with("\t\t");
        if indented && !line.trim().is_empty() {
            found.push(offset);
        }
        offset += line.len();
    }
    found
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
        "budget: a keystroke's reparse under {:.0} ms (ADR-0431)",
        super::lsp::KEYSTROKE_BUDGET * 1000.0
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_lines_are_the_lines_indented_into_a_body() {
        let text = "class A {\n    void f() {\n        int a = 1;\n        int b = 2;\n    }\n}\n";
        let lines: Vec<&str> = body_lines(text)
            .into_iter()
            .map(|at| text[at..].lines().next().unwrap().trim())
            .collect();
        assert_eq!(lines, ["int a = 1;", "int b = 2;"]);
    }

    #[test]
    fn body_lines_accept_tab_indentation() {
        let text = "class A {\n\tvoid f() {\n\t\tint a = 1;\n\t}\n}\n";
        let lines: Vec<&str> = body_lines(text)
            .into_iter()
            .map(|at| text[at..].lines().next().unwrap().trim())
            .collect();
        assert_eq!(lines, ["int a = 1;"]);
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
        for (_, language, text) in reference_inputs() {
            assert_eq!(text.lines().count(), 5_000);
            assert_eq!(body_lines(&text).len(), METHODS * (LOCALS_PER_METHOD + 1));
            let return_line = match language {
                Language::Java => "        return local38;\n",
                _ => "        return local38\n",
            };
            assert_eq!(text.matches(return_line).count(), METHODS);
            for mode in [ParseMode::Full, ParseMode::Diet] {
                let figures = measure(&text, language, mode, 2).unwrap();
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
                    2
                );
            }
        }
    }

    #[test]
    fn keystroke_gate_checks_minimum_per_file_and_mode() {
        let budget = super::super::lsp::KEYSTROKE_BUDGET;
        let mut projects = ["Keystroke.java", "Keystroke.kt"].map(|name| ProjectRecord {
            language: None,
            invalid_reason: None,
            name: name.to_string(),
            figures: [ParseMode::Full, ParseMode::Diet]
                .map(|mode| {
                    Figure::new(
                        reparse_figure(mode),
                        Unit::Seconds,
                        vec![budget * 2.0, budget],
                    )
                })
                .to_vec(),
        });
        assert!(check_budget(&projects).is_ok());
        projects[0].figures[0].samples = vec![budget * 2.0];
        projects[1].figures[1].samples = vec![budget * 3.0];
        let error = check_budget(&projects).unwrap_err().to_string();
        assert!(error.contains("Keystroke.java: full: minimum keystroke reparse 10.000 ms"));
        assert!(error.contains("Keystroke.kt: diet: minimum keystroke reparse 15.000 ms"));
        projects[1].figures[1].samples.clear();
        assert!(
            check_budget(&projects)
                .unwrap_err()
                .to_string()
                .contains("missing")
        );
        assert!(measure("", Language::Java, ParseMode::Full, 0).is_err());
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
