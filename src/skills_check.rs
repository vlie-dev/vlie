// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Verifies the repository's Agent Skill documents against the CLI and script host.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use clap::CommandFactory;
use clap::error::ErrorKind;
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use vlie_common::{FileId, Language};
use vlie_salsa::{TestDb, VlieDatabase};
use vlie_script::{Analysis, Arguments, Attached, Fixes, Invocation, Limits, Script, Snapshot};
use yaml_rust2::YamlLoader;

use crate::cli::Cli;

/// Keeps the skill loaded by default short enough to leave room for task context.
const BODY_LINE_LIMIT: usize = 120;
/// Keeps the trigger description short when an agent lists available skills.
const DESCRIPTION_WORD_LIMIT: usize = 60;

#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Shell,
    Console,
    Starlark,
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

    fn executor(self) -> fn(&Block, &mut Report) {
        match self {
            Self::Shell => |block, report| report.check_commands(Self::Shell, block),
            Self::Console => |block, report| report.check_commands(Self::Console, block),
            Self::Starlark => check_starlark,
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

/// Supplies a deterministic diagnostic for the Kotlin source in the fixture.
struct FixtureAnalysis;

impl Analysis for FixtureAnalysis {
    fn diagnostics(
        &self,
        db: &VlieDatabase,
        files: &[FileId],
        _: Fixes,
    ) -> Option<Vec<serde_json::Value>> {
        Some(
            files
                .iter()
                .filter_map(|&id| {
                    let file = db.lookup_file(id)?;
                    (file.path(db) == "/w/src/q/Use.kt").then(|| {
                        serde_json::json!({
                            "file": "src/q/Use.kt", "severity": "error", "code": "K1",
                            "message": "Fixture diagnostic", "fixes": [],
                            "range": {"start": {"line": 1, "character": 0},
                                      "end": {"line": 1, "character": 3}},
                        })
                    })
                })
                .collect(),
        )
    }

    fn overlay_diagnostics(
        &self,
        overlays: &[(std::path::PathBuf, Arc<str>)],
        paths: Option<&dyn Fn(&str) -> bool>,
        _: Arc<vlie_salsa::CallCancellation>,
    ) -> Result<vlie_script::OverlayDiagnostics, vlie_script::OverlayError> {
        let mut diagnostics = Vec::new();
        let mut text_sources = Vec::new();
        for (path, _) in overlays {
            let path = path.to_string_lossy().into_owned();
            text_sources.push((path.clone(), "overlay".to_owned()));
            if paths.is_none_or(|matches| matches(&path)) {
                diagnostics.push(serde_json::json!({
                    "file": path, "severity": "error", "code": "J1",
                    "message": "Fixture overlay diagnostic", "fixes": [],
                    "range": {"start": {"line": 0, "character": 0},
                              "end": {"line": 0, "character": 5}},
                }));
            }
        }
        Ok(vlie_script::OverlayDiagnostics {
            diagnostics,
            text_sources,
        })
    }
}

fn check_starlark(block: &Block, report: &mut Report) {
    let mut db = TestDb::new();
    db.add_file_at(
        "/w/src/p/Shape.java",
        "package p; class Shape {\n    int area() { return 1; }\n    int twice() { return area() * 2; }\n}",
        Language::Java,
    );
    db.add_file_at(
        "/w/src/q/Use.kt",
        "package q\nfun use() = missing()",
        Language::Kotlin,
    );
    db.seal_workspace();
    let script = Script::text("skill example", block.source.as_str());
    let invocation = Invocation {
        script: &script,
        arguments: Arguments::Text(&[]),
        limits: Limits::default(),
        attached: Attached::Nothing,
    };
    let output = vlie_script::run(invocation, &AtomicBool::new(false), &mut || Snapshot {
        db: (*db).clone(),
        root: "/w".into(),
        analysis: Arc::new(FixtureAnalysis),
        scripts: vlie_script::packaged_scripts(Vec::new),
    });
    if let Err(error) = output.result {
        report.error(&block.path, block.line, error);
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

fn check_skills(root: &Path, expected_version: &str) -> io::Result<Report> {
    let mut report = Report::default();
    let mut blocks = BTreeMap::new();
    let page = root.join("README.md");
    if page.try_exists()? {
        collect_blocks(&page, &fs::read_to_string(&page)?, 1, &mut blocks);
    }
    for skill in read_entries(root)? {
        if !skill.file_type()?.is_dir() {
            continue;
        }
        let directory = skill.path();
        let skill_path = directory.join("SKILL.md");
        if skill_path.try_exists()? {
            let source = fs::read_to_string(&skill_path)?;
            let (body, first_line) = check_frontmatter(
                &skill_path,
                &skill.file_name(),
                &source,
                expected_version,
                &mut report,
            );
            check_reference_lists(&skill_path, body, first_line, &mut report);
            collect_blocks(&skill_path, body, first_line, &mut blocks);
        }
        for reference in read_entries(&directory.join("references"))? {
            let path = reference.path();
            if path.extension() == Some(OsStr::new("md")) && reference.file_type()?.is_file() {
                let source = fs::read_to_string(&path)?;
                check_reference_lists(&path, &source, 1, &mut report);
                collect_blocks(&path, &source, 1, &mut blocks);
            }
        }
    }

    for (kind, blocks) in blocks {
        let execute = kind.executor();
        for block in &blocks {
            execute(block, &mut report);
        }
    }
    Ok(report)
}

fn check_frontmatter<'a>(
    path: &Path,
    directory: &OsStr,
    source: &'a str,
    expected_version: &str,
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
            check_metadata(
                path,
                directory,
                &source[opening.len()..offset],
                expected_version,
                report,
            );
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

fn check_metadata(
    path: &Path,
    directory: &OsStr,
    yaml: &str,
    expected_version: &str,
    report: &mut Report,
) {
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
    if !metadata["keywords"].as_vec().is_some_and(|keywords| {
        !keywords.is_empty()
            && keywords
                .iter()
                .all(|keyword| keyword.as_str().is_some_and(|word| !word.trim().is_empty()))
    }) {
        report.error(path, 1, "frontmatter needs a nonempty keywords string list");
    }
    let version = &metadata["vlie-skill-version"];
    if version.is_badvalue()
        || version.is_null()
        || version.as_str().is_some_and(|v| v.trim().is_empty())
    {
        report.error(path, 1, "frontmatter is missing `vlie-skill-version`");
    } else if version.as_str() != Some(expected_version) {
        report.error(
            path,
            1,
            format_args!(
                "frontmatter `vlie-skill-version` must match workspace version `{expected_version}`"
            ),
        );
    } else if !has_canonical_skill_version(yaml, expected_version) {
        report.error(
            path,
            1,
            format_args!(
                "frontmatter `vlie-skill-version` must be a single unquoted top-level line `vlie-skill-version: {expected_version}`"
            ),
        );
    }
}

/// Ensures `vlie-skill-version` uses the canonical single-line form that
/// `tools/release-notes.py prepare --apply` stamps on release.
fn has_canonical_skill_version(yaml: &str, expected_version: &str) -> bool {
    let expected_line = format!("vlie-skill-version: {expected_version}");
    let lines: Vec<&str> = yaml.lines().collect();
    let mut matches = 0;
    for (index, raw_line) in lines.iter().enumerate() {
        let line = raw_line.trim_end_matches('\r');
        if let Some((key, _)) = line.split_once(':')
            && !line.starts_with([' ', '\t'])
            && matches!(
                key.trim_end(),
                "vlie-skill-version" | "\"vlie-skill-version\"" | "'vlie-skill-version'"
            )
        {
            if line != expected_line {
                return false;
            }
            if lines
                .get(index + 1)
                .is_some_and(|next| next.starts_with([' ', '\t']) && !next.trim().is_empty())
            {
                return false;
            }
            matches += 1;
        }
    }
    matches == 1
}

/// A Markdown construct that can contain a duplicated reference entry.
#[derive(Copy, Clone, PartialEq, Eq)]
enum InventoryBlock {
    Heading,
    Item,
    Cell,
    Paragraph,
    Code,
}

impl InventoryBlock {
    fn ends(self, tag: TagEnd) -> bool {
        matches!(
            (self, tag),
            (Self::Heading, TagEnd::Heading(_))
                | (Self::Item, TagEnd::Item)
                | (Self::Cell, TagEnd::TableCell)
                | (Self::Paragraph, TagEnd::Paragraph)
                | (Self::Code, TagEnd::CodeBlock)
        )
    }
}

fn inventory_heading(text: &str) -> bool {
    let lowercase = text.trim().to_ascii_lowercase();
    let heading = lowercase.trim_end_matches(':');
    [
        "flags",
        "options",
        "flag list",
        "signatures",
        "type definitions",
        "type list",
        "types",
        "api reference",
    ]
    .iter()
    .any(|suffix| {
        heading == *suffix
            || heading
                .strip_suffix(suffix)
                .is_some_and(|prefix| prefix.ends_with(' '))
    })
}

fn identifier(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '.'))
}

/// A signature has a callable name, parameter list and return type.
fn signature(text: &str) -> bool {
    let Some((name, parameters)) = text.split_once('(') else {
        return false;
    };
    identifier(name.trim())
        && parameters
            .split_once(')')
            .is_some_and(|(_, tail)| tail.trim_start().starts_with("->"))
}

/// A list entry starts with a flag or a named typed field.
fn inventory_entry(text: &str) -> bool {
    let text = text.trim().trim_start_matches(['`', '*', '_']);
    let flag = text.starts_with("--")
        || text.strip_prefix('-').is_some_and(|rest| {
            rest.chars()
                .next()
                .is_some_and(|ch| ch.is_ascii_alphabetic())
                && rest
                    .chars()
                    .nth(1)
                    .is_none_or(|ch| ch.is_whitespace() || matches!(ch, ':' | ',' | '`'))
        });
    let field = text.split_once(':').is_some_and(|(name, ty)| {
        identifier(name.trim_end_matches('`'))
            && ty.split_whitespace().next().is_some_and(|ty| {
                let ty = ty.trim_matches(['`', '*', '_']);
                matches!(
                    ty,
                    "str"
                        | "string"
                        | "int"
                        | "float"
                        | "bool"
                        | "any"
                        | "None"
                        | "list"
                        | "dict"
                        | "tuple"
                        | "struct"
                ) || ty.contains('[')
                    || ty.chars().next().is_some_and(char::is_uppercase)
            })
    });
    flag || field || signature(text)
}

/// Code fences can hold literal inventories. Strip list markers within
/// them, but leave shell comments and complete command examples alone.
fn literal_inventory(line: &str) -> bool {
    let line = line.trim();
    let line = line
        .strip_prefix("- ")
        .or_else(|| line.strip_prefix("+ "))
        .or_else(|| line.strip_prefix("* "))
        .unwrap_or(line);
    let line = line
        .split_once(". ")
        .filter(|(number, _)| !number.is_empty() && number.chars().all(|ch| ch.is_ascii_digit()))
        .map_or(line, |(_, entry)| entry);
    inventory_entry(line)
}

/// Scan structural Markdown events rather than interpreting prose or
/// comments inside runnable examples as headings or inventory entries.
fn check_reference_lists(path: &Path, body: &str, first_line: usize, report: &mut Report) {
    let mut active = Vec::new();
    for (event, range) in Parser::new_ext(body, Options::ENABLE_TABLES).into_offset_iter() {
        let start = match &event {
            Event::Start(Tag::Heading { .. }) => Some(InventoryBlock::Heading),
            Event::Start(Tag::Item) => Some(InventoryBlock::Item),
            Event::Start(Tag::TableCell) => Some(InventoryBlock::Cell),
            Event::Start(Tag::CodeBlock(_)) => Some(InventoryBlock::Code),
            Event::Start(Tag::Paragraph) if active.is_empty() => Some(InventoryBlock::Paragraph),
            _ => None,
        };
        if let Some(kind) = start {
            active.push((kind, range.start, String::new()));
            continue;
        }
        let Some((kind, _, text)) = active.last_mut() else {
            continue;
        };
        match event {
            Event::Text(content) | Event::Code(content) => text.push_str(&content),
            Event::SoftBreak | Event::HardBreak => text.push(' '),
            Event::End(tag) if kind.ends(tag) => {
                let (kind, offset, text) = active.pop().expect("invariant: active Markdown block");
                let prohibited = match kind {
                    InventoryBlock::Heading => inventory_heading(&text),
                    InventoryBlock::Item | InventoryBlock::Cell => inventory_entry(&text),
                    InventoryBlock::Paragraph => signature(text.trim()),
                    InventoryBlock::Code => text.lines().any(literal_inventory),
                };
                if prohibited {
                    let line = first_line + body[..offset].bytes().filter(|&b| b == b'\n').count();
                    report.error(
                        path,
                        line,
                        "use live API or CLI help for signature, type and flag lists",
                    );
                }
            }
            _ => {}
        }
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
    let report = check_skills(root, env!("CARGO_PKG_VERSION"))
        .unwrap_or_else(|error| panic!("{}: {error}", root.display()));
    assert!(report.errors.is_empty(), "\n{}", report.errors.join("\n"));
}

/// The shipped skills have a tighter budget than the general contract.
#[test]
fn shipped_skill_bodies_are_at_most_120_lines() {
    for name in ["vlie-cli", "vlie-mcp"] {
        let path = PathBuf::from("skills").join(name).join("SKILL.md");
        let source = fs::read_to_string(&path).unwrap();
        let mut report = Report::default();
        let (body, _) = check_frontmatter(
            &path,
            OsStr::new(name),
            &source,
            env!("CARGO_PKG_VERSION"),
            &mut report,
        );
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert!(
            body.lines().count() <= 120,
            "{name}: {}",
            body.lines().count()
        );
    }
}

#[test]
fn valid_fixture_skills_pass() {
    let report = check_skills(Path::new("tests/fixtures/skills/valid"), "0.0.1").unwrap();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
}

#[test]
fn invalid_fixture_skills_report_file_and_line() {
    let root = Path::new("tests/fixtures/skills/invalid");
    let report = check_skills(root, "0.0.1").unwrap();
    let expected = [
        ("long-description/SKILL.md", 1, "under 60 words"),
        (
            "missing-version/SKILL.md",
            1,
            "missing `vlie-skill-version`",
        ),
        ("oversized/SKILL.md", 127, "body exceeds 120 lines"),
        ("unknown-flag/SKILL.md", 11, "--not-a-real-flag"),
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
        (
            "wrong-version/SKILL.md",
            1,
            "must match workspace version `0.0.1`",
        ),
        (
            "unknown-flag/references/commands.md",
            9,
            "unknown_fixture_binding",
        ),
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
        "---\nname: example\ndescription: {}\nkeywords: [example]\nvlie-skill-version: 0.0.1\n---\n{}",
        ["word"; DESCRIPTION_WORD_LIMIT - 1].join(" "),
        "Body line\n".repeat(BODY_LINE_LIMIT),
    );
    let mut report = Report::default();
    let (body, first_line) = check_frontmatter(
        Path::new("example/SKILL.md"),
        OsStr::new("example"),
        &source,
        "0.0.1",
        &mut report,
    );
    assert_eq!(body.lines().count(), BODY_LINE_LIMIT);
    assert_eq!(first_line, 7);
    assert!(report.errors.is_empty(), "{:?}", report.errors);
}

#[test]
fn missing_keywords_and_reference_inventories_are_rejected() {
    let mut report = Report::default();
    let path = Path::new("example/SKILL.md");
    let source = "---\nname: example\ndescription: example\nvlie-skill-version: 0.0.1\n---\n## Flags\n## Type definitions\n`find(target) -> Page`\n";
    let (body, first_line) =
        check_frontmatter(path, OsStr::new("example"), source, "0.0.1", &mut report);
    check_reference_lists(path, body, first_line, &mut report);
    assert_eq!(report.errors.len(), 4, "{:?}", report.errors);
}

#[test]
fn rejects_reference_inventories_in_markdown_constructs() {
    for source in [
        "1. `--format`: x",
        "+ `--format` x",
        "- **`--format`** x",
        "- --format x",
        "- `limit: int`",
        "## Available flags",
        "## Function signatures",
        "| Flag | Meaning |\n| --- | --- |\n| `--format` | x |",
        "| Field | Meaning |\n| --- | --- |\n| `limit: int` | x |",
        "```text\n--format x\n```",
        "```text\nfind(target: str) -> Page\n```",
        "```text\nlimit: int\n```",
        "- `find(target: str) -> Page`",
    ] {
        let mut report = Report::default();
        check_reference_lists(Path::new("reference.md"), source, 1, &mut report);
        assert!(!report.errors.is_empty(), "accepted {source}");
    }
}

#[test]
fn rejects_noncanonical_skill_version_frontmatter_forms() {
    for (source, expected) in [
        (
            "---\nname: example\ndescription: example\nkeywords: [example]\n\"vlie-skill-version\": 0.0.1\n---\nBody.\n",
            "single unquoted top-level line",
        ),
        (
            "---\nname: example\ndescription: example\nkeywords: [example]\n'vlie-skill-version': 0.0.1\n---\nBody.\n",
            "single unquoted top-level line",
        ),
        (
            "---\nname: example\ndescription: example\nkeywords: [example]\nvlie-skill-version: >-\n  0.0.1\n---\nBody.\n",
            "single unquoted top-level line",
        ),
        (
            "---\nname: example\ndescription: example\nkeywords: [example]\nvlie-skill-version: \"0.0.1\"\n---\nBody.\n",
            "single unquoted top-level line",
        ),
        (
            "---\nname: example\ndescription: example\nkeywords: [example]\nvlie-skill-version: 0.0.1\nvlie-skill-version: 0.0.1\n---\nBody.\n",
            "duplicated key in mapping",
        ),
    ] {
        let mut report = Report::default();
        check_frontmatter(
            Path::new("example/SKILL.md"),
            OsStr::new("example"),
            source,
            "0.0.1",
            &mut report,
        );
        assert!(
            report.errors.iter().any(|error| error.contains(expected)),
            "expected {expected:?} for {source:?}, got {:?}",
            report.errors,
        );
    }
}

#[test]
fn accepts_workflow_mentions_and_shell_comments() {
    let source = "## Choose the output\n- Use `--format` to choose output.\n\nRead `api(\"find\")` for the signature.\n\n```sh\n# options\nvlie check --format json\n```";
    let mut report = Report::default();
    check_reference_lists(Path::new("reference.md"), source, 1, &mut report);
    assert!(report.errors.is_empty(), "{:?}", report.errors);
}
