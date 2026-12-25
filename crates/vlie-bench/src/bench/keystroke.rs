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

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use clap::Args;
use rowan::{TextRange, TextSize};
use vlie_parser::{Language, ParseMode, TextEdit};

use super::record::{Conditions, Figure, ProjectRecord, Record, Unit};

#[derive(Args)]
pub(crate) struct KeystrokeArgs {
    /// The files to edit; by default the largest Java file of up to 5,000
    /// lines under `--java` and the largest Kotlin one under `--kotlin`.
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
    /// The name the results are saved under in `target/bench/`.
    #[arg(long)]
    label: Option<String>,
}

pub(crate) fn run(args: KeystrokeArgs) -> Result<()> {
    let root = super::probe::workspace_root()?;
    let mut files = args.file.clone();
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
    if files.is_empty() {
        bail!("no file to edit: pass --file, --java or --kotlin");
    }
    let conditions = Conditions::current(&super::probe::own_profile(), None, false);
    let mut projects = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file)
            .with_context(|| format!("reading {}", file.display()))?;
        let language = if file.extension().is_some_and(|e| e == "kt") {
            Language::Kotlin
        } else {
            Language::Java
        };
        let mut figures = Vec::new();
        for mode in [ParseMode::Full, ParseMode::Diet] {
            figures.extend(measure(&text, language, mode, args.keystrokes)?);
        }
        projects.push(ProjectRecord {
            name: name_of(&file),
            figures,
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
    Ok(())
}

fn name_of(file: &Path) -> String {
    file.file_name().map_or_else(
        || file.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// The whole parse's time and each keystroke's reparse time of `text`.
fn measure(
    text: &str,
    language: Language,
    mode: ParseMode,
    keystrokes: usize,
) -> Result<Vec<Figure>> {
    let parse = |source: &str| match language {
        Language::Kotlin => {
            let parse = vlie_parser::parse_kotlin(source, mode);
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
    let mut current = text.to_string();
    let mut reparses = Vec::new();
    let mut declined = 0;
    for k in 0..keystrokes {
        let at = TextSize::from(lines[k / 2 % lines.len()] as u32);
        let edit = if k % 2 == 0 {
            TextEdit::new(TextRange::empty(at), " ")
        } else {
            TextEdit::new(TextRange::at(at, TextSize::from(1)), "")
        };
        let mut next = current.clone();
        next.replace_range(std::ops::Range::<usize>::from(edit.range), &edit.new_text);
        // A reparse the parser declines falls back to a whole parse, as
        // `full_cst` does, and the keystroke costs both.
        let started = Instant::now();
        let reparsed = std::hint::black_box(vlie_parser::incremental_reparse(
            &green, &errors, &current, &edit, language, mode,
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
        current = next;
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
}
