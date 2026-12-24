// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Verifies the repository's Agent Skill documents against the binary's CLI.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use clap::CommandFactory;
use clap::error::ErrorKind;
use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};
use yaml_rust2::YamlLoader;

use crate::cli::Cli;

/// Keeps the skill loaded by default short enough to leave room for task context.
const BODY_LINE_LIMIT: usize = 250;
/// Keeps the trigger description short when an agent lists available skills.
const DESCRIPTION_WORD_LIMIT: usize = 60;

#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Shell,
    Console,
    Starlark,
}

impl std::fmt::Display for Kind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Shell => "sh",
            Self::Console => "console",
            Self::Starlark => "starlark",
        })
    }
}

impl Kind {
    fn from_info(info: &str) -> Option<Self> {
        match info.split_whitespace().next()? {
            "sh" => Some(Self::Shell),
            "console" => Some(Self::Console),
            "starlark" => Some(Self::Starlark),
            _ => None,
        }
    }

    fn executor(self) -> Option<fn(&Block, &mut Report)> {
        match self {
            Self::Shell => Some(|block, report| report.check_commands(Self::Shell, block)),
            Self::Console => Some(|block, report| report.check_commands(Self::Console, block)),
            Self::Starlark => None,
        }
    }
}

struct Block {
    path: PathBuf,
    line: usize,
    source: String,
}

#[derive(Default)]
struct Report {
    errors: Vec<String>,
    skipped: Vec<String>,
}

impl Report {
    fn error(&mut self, path: &Path, line: usize, message: impl std::fmt::Display) {
        self.errors
            .push(format!("{}:{line}: {message}", path.display()));
    }

    fn check_commands(&mut self, kind: Kind, block: &Block) {
        for (index, line) in block.source.lines().enumerate() {
            let line = line.trim_start();
            let command = match kind {
                Kind::Console => line
                    .strip_prefix('$')
                    .filter(|text| text.starts_with(char::is_whitespace))
                    .map_or(line, str::trim_start),
                _ => line,
            };
            if command.split_whitespace().next() != Some("vlie") {
                continue;
            }

            let line = block.line + index + 1;
            let Some(args) = shlex::split(command) else {
                self.error(
                    &block.path,
                    line,
                    "invalid shell quoting in vlie invocation",
                );
                continue;
            };
            if let Err(error) = Cli::command().try_get_matches_from(args)
                && !matches!(
                    error.kind(),
                    ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
                )
            {
                self.error(&block.path, line, error.to_string().trim_end());
            }
        }
    }
}

fn read_entries(path: &Path) -> io::Result<Vec<fs::DirEntry>> {
    let entries = match fs::read_dir(path) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut entries = entries.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    Ok(entries)
}

fn check_skills(root: &Path) -> io::Result<Report> {
    let mut report = Report::default();
    let mut blocks = BTreeMap::new();
    for skill in read_entries(root)? {
        if !skill.file_type()?.is_dir() {
            continue;
        }
        let directory = skill.path();
        let skill_path = directory.join("SKILL.md");
        if skill_path.try_exists()? {
            let source = fs::read_to_string(&skill_path)?;
            let (body, first_line) =
                check_frontmatter(&skill_path, &skill.file_name(), &source, &mut report);
            collect_blocks(&skill_path, body, first_line, &mut blocks);
        }
        for reference in read_entries(&directory.join("references"))? {
            let path = reference.path();
            if path.extension() == Some(OsStr::new("md")) && reference.file_type()?.is_file() {
                collect_blocks(&path, &fs::read_to_string(&path)?, 1, &mut blocks);
            }
        }
    }

    for (kind, blocks) in blocks {
        if let Some(execute) = kind.executor() {
            for block in &blocks {
                execute(block, &mut report);
            }
        } else {
            report.skipped.extend(blocks.iter().map(|block| {
                format!(
                    "{}:{}: {kind} block (no executor registered)",
                    block.path.display(),
                    block.line,
                )
            }));
        }
    }
    Ok(report)
}

fn check_frontmatter<'a>(
    path: &Path,
    directory: &OsStr,
    source: &'a str,
    report: &mut Report,
) -> (&'a str, usize) {
    let mut lines = source.split_inclusive('\n');
    let Some(opening) = lines.next().filter(|line| line.trim_end() == "---") else {
        report.error(path, 1, "expected YAML frontmatter starting with `---`");
        return (source, 1);
    };
    let mut offset = opening.len();
    for (index, line) in lines.enumerate() {
        if line.trim_end() == "---" {
            check_metadata(path, directory, &source[opening.len()..offset], report);
            let body = &source[offset + line.len()..];
            let first_line = index + 3;
            if body.lines().count() > BODY_LINE_LIMIT {
                report.error(
                    path,
                    first_line + BODY_LINE_LIMIT,
                    format_args!("skill body exceeds {BODY_LINE_LIMIT} lines"),
                );
            }
            return (body, first_line);
        }
        offset += line.len();
    }

    report.error(path, 1, "expected closing `---` for YAML frontmatter");
    (source, 1)
}

fn check_metadata(path: &Path, directory: &OsStr, yaml: &str, report: &mut Report) {
    let documents = match YamlLoader::load_from_str(yaml) {
        Ok(documents) => documents,
        Err(error) => {
            report.error(path, error.marker().line() + 1, error.info());
            return;
        }
    };
    let [metadata] = documents.as_slice() else {
        report.error(path, 1, "frontmatter must contain one YAML mapping");
        return;
    };
    if metadata.as_hash().is_none() {
        report.error(path, 1, "frontmatter must contain one YAML mapping");
        return;
    }
    if metadata["name"].as_str().map(OsStr::new) != Some(directory) {
        report.error(
            path,
            1,
            format_args!("frontmatter `name` must match directory {directory:?}"),
        );
    }
    let words = metadata["description"]
        .as_str()
        .map_or(0, |text| text.split_whitespace().count());
    if !(1..DESCRIPTION_WORD_LIMIT).contains(&words) {
        report.error(
            path,
            1,
            format_args!(
                "frontmatter `description` must be a non-empty string under {DESCRIPTION_WORD_LIMIT} words"
            ),
        );
    }
    let version = &metadata["vlie-skill-version"];
    if version.is_badvalue()
        || version.is_null()
        || version.as_str().is_some_and(|v| v.trim().is_empty())
    {
        report.error(path, 1, "frontmatter is missing `vlie-skill-version`");
    }
}

fn collect_blocks(
    path: &Path,
    body: &str,
    first_line: usize,
    blocks: &mut BTreeMap<Kind, Vec<Block>>,
) {
    let mut lines = body.match_indices('\n').peekable();
    let mut line = first_line;
    let mut active = None;
    for (event, range) in Parser::new(body).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
                if let Some(kind) = Kind::from_info(&info) {
                    while lines.next_if(|(offset, _)| *offset < range.start).is_some() {
                        line += 1;
                    }
                    active = Some((
                        kind,
                        Block {
                            path: path.to_owned(),
                            line,
                            source: String::new(),
                        },
                    ));
                }
            }
            Event::Text(text) => {
                if let Some((_, block)) = &mut active {
                    block.source.push_str(&text);
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some((kind, block)) = active.take() {
                    blocks.entry(kind).or_default().push(block);
                }
            }
            _ => {}
        }
    }
}

#[test]
fn repository_agent_skills_follow_the_contract() {
    let root = Path::new("skills");
    let report = check_skills(root).unwrap_or_else(|error| panic!("{}: {error}", root.display()));
    for skipped in report.skipped {
        // Write to stderr directly so Cargo's test capture leaves skip messages visible.
        writeln!(io::stderr().lock(), "[SKIP] {skipped}").unwrap();
    }
    assert!(report.errors.is_empty(), "\n{}", report.errors.join("\n"));
}

/// The command-line skill has a tighter budget than the contract's limit.
#[test]
fn vlie_cli_skill_body_is_at_most_120_lines() {
    let source = fs::read_to_string("skills/vlie-cli/SKILL.md").unwrap();
    let mut report = Report::default();
    let path = Path::new("skills/vlie-cli/SKILL.md");
    let (body, _) = check_frontmatter(path, OsStr::new("vlie-cli"), &source, &mut report);
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert!(body.lines().count() <= 120, "{}", body.lines().count());
}

#[test]
fn valid_fixture_skills_pass_with_unregistered_blocks_reported_as_skipped() {
    let report = check_skills(Path::new("tests/fixtures/skills/valid")).unwrap();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    let [skipped] = report.skipped.as_slice() else {
        panic!(
            "expected one skipped Starlark block, got {:?}",
            report.skipped
        );
    };
    assert!(skipped.ends_with("commands.md:8: starlark block (no executor registered)"));
}

#[test]
fn invalid_fixture_skills_report_file_and_line() {
    let root = Path::new("tests/fixtures/skills/invalid");
    let report = check_skills(root).unwrap();
    let expected = [
        ("long-description/SKILL.md", 1, "under 60 words"),
        (
            "missing-version/SKILL.md",
            1,
            "missing `vlie-skill-version`",
        ),
        ("oversized/SKILL.md", 256, "body exceeds 250 lines"),
        ("unknown-flag/SKILL.md", 10, "--not-a-real-flag"),
        (
            "unknown-flag/references/commands.md",
            4,
            "no-such-subcommand",
        ),
        (
            "unknown-flag/references/commands.md",
            5,
            "invalid shell quoting",
        ),
        ("wrong-name/SKILL.md", 1, "must match directory"),
    ];
    assert_eq!(report.errors.len(), expected.len(), "{:?}", report.errors);
    for (relative, line, message) in expected {
        let mut path = root.to_path_buf();
        path.extend(relative.split('/'));
        let location = format!("{}:{line}: ", path.display());
        assert!(
            report.errors.iter().any(|error| {
                error
                    .strip_prefix(&location)
                    .is_some_and(|text| text.contains(message))
            }),
            "missing {location}{message:?} in {:?}",
            report.errors,
        );
    }
}

#[test]
fn accepts_the_maximum_body_and_description_sizes() {
    let source = format!(
        "---\nname: example\ndescription: {}\nvlie-skill-version: 1\n---\n{}",
        ["word"; DESCRIPTION_WORD_LIMIT - 1].join(" "),
        "Body line\n".repeat(BODY_LINE_LIMIT),
    );
    let mut report = Report::default();
    let (body, first_line) = check_frontmatter(
        Path::new("example/SKILL.md"),
        OsStr::new("example"),
        &source,
        &mut report,
    );
    assert_eq!(body.lines().count(), BODY_LINE_LIMIT);
    assert_eq!(first_line, 6);
    assert!(report.errors.is_empty(), "{:?}", report.errors);
}
