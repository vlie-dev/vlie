// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask bench format`: how long formatting one file takes, from
//! parse to printed text (REQ-3902, REQ-8200).
//!
//! The budget is 100 ms for a 1,000-line file. This times
//! `vlie_formatter::format_source` in process, and a `format_range` request
//! at a statement that needs formatting (the `range` figure, REQ-1424). By
//! default it formats a generated 1,000-line Java file and a Kotlin one,
//! where every method needs an edit. With `--file` it formats the files given
//! instead. Wall time on a shared machine isn't deterministic, so the figure
//! is reported against the budget and gates nothing.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use clap::Args;
use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_formatter::{FormatOptions, format_range, format_source};
use vlie_parse_queries::{ParseMode, SyntaxNode};

use super::keystroke::{language_for_path, name_of};
use vlie_bench_harness::record::{Conditions, Figure, ProjectRecord, Record, Unit};

/// The budget for formatting a 1,000-line file, in seconds (REQ-3902).
const BUDGET: f64 = vlie_bench_harness::budgets::Budget::Formatting.seconds();

/// The methods each generated file holds: seven lines each, which with the
/// class around them makes just over 1,000 lines.
const METHODS: usize = 165;

#[derive(Args)]
pub(crate) struct FormatArgs {
    /// The `.java`, `.kt` or `.kts` files to format; by default a generated
    /// 1,000-line Java file and a Kotlin one.
    #[arg(long)]
    file: Vec<PathBuf>,
    /// Timed formatting passes per file, after one untimed pass.
    #[arg(long, default_value_t = 20)]
    runs: usize,
    /// The name the results are saved under in `target/bench/`.
    #[arg(long)]
    label: Option<String>,
}

/// One file to format: its name in the report, its text, its language and
/// the byte offset a range request is made at.
struct Workload {
    name: String,
    text: String,
    language: Language,
    target: usize,
}

/// A generated workload, with its range request in the middle method's
/// statement that needs an edit.
fn generated_workload(name: &str, language: Language) -> Workload {
    let text = generated(language).0;
    let target = text
        .match_indices("a  +  b")
        .nth(METHODS / 2)
        .map_or(text.len() / 2, |(offset, _)| offset);
    Workload {
        name: name.to_string(),
        text,
        language,
        target,
    }
}

pub(crate) fn run(args: FormatArgs) -> Result<()> {
    if args.runs == 0 {
        bail!("--runs must be at least 1");
    }
    let root = super::probe::workspace_root()?;
    let workloads = if args.file.is_empty() {
        vec![
            generated_workload("generated 1,000-line Java file", Language::Java),
            generated_workload("generated 1,000-line Kotlin file", Language::Kotlin),
        ]
    } else {
        args.file
            .iter()
            .map(|file| load(file))
            .collect::<Result<_>>()?
    };
    let conditions = Conditions::current(&super::probe::own_profile(), None, false);
    let mut projects = Vec::new();
    for workload in workloads {
        projects.push(ProjectRecord {
            language: None,
            invalid_reason: None,
            figures: measure(&workload, args.runs)?,
            name: workload.name,
        });
    }
    let record = Record {
        kind: "format".to_string(),
        label: args.label.unwrap_or_else(|| "format".to_string()),
        gated: false,
        conditions,
        projects,
    };
    report(&record);
    let path = record.save(&root)?;
    println!();
    println!("saved {}", path.display());
    Ok(())
}

/// The file at `path`, in the language its extension names.
fn load(path: &Path) -> Result<Workload> {
    let language = language_for_path(path)?;
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let target = text.floor_char_boundary(text.len() / 2);
    Ok(Workload {
        name: name_of(path),
        text,
        language,
        target,
    })
}

/// A generated file of `language` that needs formatting in every method,
/// and the text the formatter prints for it.
fn generated(language: Language) -> (String, String) {
    let mut formatted = match language {
        Language::Java => String::from("package perf;\n\npublic class Large {\n"),
        _ => String::from("package perf\n\nclass Large {\n"),
    };
    for i in 0..METHODS {
        let _ = match language {
            Language::Java => writeln!(
                formatted,
                concat!(
                    "    public int method{i}(int a, int b) {{\n",
                    "        int sum = a + b + {i};\n",
                    "        if (sum > 10) {{\n",
                    "            return sum * 2;\n",
                    "        }}\n",
                    "        return sum;\n",
                    "    }}",
                ),
                i = i,
            ),
            _ => writeln!(
                formatted,
                concat!(
                    "    fun method{i}(a: Int, b: Int): Int {{\n",
                    "        val sum = a + b + {i}\n",
                    "        if (sum > 10) {{\n",
                    "            return sum * 2\n",
                    "        }}\n",
                    "        return sum\n",
                    "    }}",
                ),
                i = i,
            ),
        };
    }
    formatted.push_str("}\n");
    (formatted.replace("a + b", "a  +  b"), formatted)
}

/// The tree of `text` in `language`, as a range request parses it: a script's
/// is a script's, not a source file's with errors.
fn tree(text: &str, language: Language) -> SyntaxNode {
    let parsed = vlie_parse_queries::parse_text("", text, language, ParseMode::Full);
    SyntaxNode::new_root(parsed.green().clone())
}

/// The time each of `runs` formatting passes over `text` takes, after one
/// untimed pass that initializes the frontend, the time of a range request
/// at the workload's target (parse, whole-file print and trimming to the
/// enclosing statement, `REQ-1424`), and the file's line count.
fn measure(workload: &Workload, runs: usize) -> Result<Vec<Figure>> {
    let (text, language) = (workload.text.as_str(), workload.language);
    let options = FormatOptions::default();
    format_source(text, language, &options).context("formatting the file")?;
    let mut samples = Vec::with_capacity(runs);
    for _ in 0..runs {
        let started = Instant::now();
        let printed = format_source(std::hint::black_box(text), language, &options)
            .context("formatting the file")?;
        samples.push(started.elapsed().as_secs_f64());
        std::hint::black_box(printed);
    }
    let middle = TextSize::try_from(workload.target).context("the file is too large")?;
    let mut range_samples = Vec::with_capacity(runs);
    for _ in 0..runs {
        let started = Instant::now();
        let root = tree(text, language);
        let edit = format_range(
            &root,
            std::hint::black_box(text),
            TextRange::empty(middle),
            language,
            &options,
        )
        .context("formatting a range")?;
        range_samples.push(started.elapsed().as_secs_f64());
        std::hint::black_box(edit);
    }
    Ok(vec![
        Figure::new("format", Unit::Seconds, samples),
        Figure::new("range", Unit::Seconds, range_samples),
        Figure::new("lines", Unit::Count, vec![text.lines().count() as f64]),
    ])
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
                Unit::Count => println!("  {:<8} {:>9.0}", figure.name, stats.min),
                _ => println!(
                    "  {:<8} {:>7.2} ms  (spread {:.0}%)",
                    figure.name,
                    stats.min * 1000.0,
                    stats.spread() * 100.0
                ),
            }
        }
    }
    println!();
    println!(
        "budget: a 1,000-line file formatted in under {:.0} ms (REQ-3902, REQ-8200)",
        BUDGET * 1000.0
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The default workload is at least 1,000 lines, and the formatter
    /// rewrites every method of it, so a pass that returned its input
    /// unchanged would not be measured as formatting.
    #[test]
    fn the_generated_files_are_a_thousand_lines_that_need_formatting() {
        for language in [Language::Java, Language::Kotlin] {
            let (input, expected) = generated(language);
            assert!(input.lines().count() >= 1_000, "{language:?}");
            assert_eq!(input.matches("a  +  b").count(), METHODS, "{language:?}");
            let printed = format_source(&input, language, &FormatOptions::default()).unwrap();
            assert_eq!(printed.code, expected, "{language:?}");
        }
    }

    /// The range request of each default workload lands on a statement that
    /// needs formatting, so the `range` figure times a request that edits.
    #[test]
    fn the_range_request_of_a_generated_file_produces_an_edit() {
        for language in [Language::Java, Language::Kotlin] {
            let workload = generated_workload("generated", language);
            let target = TextSize::try_from(workload.target).unwrap();
            let root = tree(&workload.text, language);
            let edit = format_range(
                &root,
                &workload.text,
                TextRange::empty(target),
                language,
                &FormatOptions::default(),
            )
            .unwrap()
            .expect("the target statement needs formatting");
            assert!(edit.new_text.contains("a + b"), "{language:?}");
        }
    }

    /// A range request in a script edits the script's statement, which a
    /// source file has none of at its top level.
    #[test]
    fn a_range_request_in_a_script_edits_its_top_level_statement() {
        let text = "println(1  +  2)\n";
        let edit = format_range(
            &tree(text, Language::KotlinScript),
            text,
            TextRange::empty(TextSize::new(11)),
            Language::KotlinScript,
            &FormatOptions::default(),
        )
        .unwrap()
        .expect("the statement needs formatting");
        assert!(edit.new_text.contains("1 + 2"), "{}", edit.new_text);
    }

    #[test]
    fn measure_takes_one_sample_per_run() {
        let workload = Workload {
            name: "tiny".to_string(),
            text: "class A {}\n".to_string(),
            language: Language::Java,
            target: 0,
        };
        let figures = measure(&workload, 3).unwrap();
        assert_eq!(figures[0].samples.len(), 3);
        assert_eq!(figures[1].samples.len(), 3);
        assert_eq!(figures[2].samples, [1.0]);
    }

    #[test]
    fn a_file_is_formatted_in_the_language_its_extension_names() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("build.gradle.kts");
        std::fs::write(&script, "println(1)\n").unwrap();
        assert_eq!(load(&script).unwrap().language, Language::KotlinScript);
        let other = dir.path().join("notes.txt");
        std::fs::write(&other, "").unwrap();
        assert!(load(&other).is_err());
    }

    #[test]
    fn load_places_range_target_on_a_utf8_char_boundary() {
        let dir = tempfile::tempdir().unwrap();
        for (name, source) in [
            ("Utf8.java", "class A {String s=\"ééééééééééééééé\";}\n"),
            ("Utf8.kt", "val s = \"ééééééééééé\"\n"),
        ] {
            let file = dir.path().join(name);
            std::fs::write(&file, source).unwrap();
            let mid = source.len() / 2;
            assert!(
                !source.is_char_boundary(mid),
                "{name}: expected midpoint {mid} inside a multi-byte character"
            );
            let workload = load(&file).unwrap();
            assert!(workload.text.is_char_boundary(workload.target), "{name}");
            assert!(workload.target < mid, "{name}");
            assert!(measure(&workload, 1).is_ok(), "{name}");
        }
    }
}
