// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Run the verified shell blocks of the user guide against scratch projects.
//!
//! A fenced block marked `console verified` holds commands, each on a line
//! that starts with `$ ` and continues while it ends with `\`. The lines after
//! a command are its marked output, matched against everything it writes to
//! stdout and stderr; `...` matches any text, and a line of only `...` any
//! number of lines. A command with no marked output may print anything. Every
//! command exits 0, except that `exit=N` states the status of the block's last
//! command.

use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};
use regex::Regex;

use crate::release::{canonical_path, copy_dir_all, wait_until};
use crate::workspace::workspace_root;

#[cfg(test)]
mod tests;

/// The scratch projects every page runs in, under `guide/projects/`.
const PROJECTS: &[&str] = &["maven", "gradle"];

/// How long one command may take, including a first dependency download.
const TIMEOUT: Duration = Duration::from_secs(600);

#[derive(Args)]
pub(crate) struct GuideTestArgs {
    /// The `vlie` binary the pages run, with `vlied` beside it
    /// [default: `target/debug/vlie`].
    #[arg(long)]
    vlie: Option<PathBuf>,
}

/// One verified block of a page.
#[derive(Debug, PartialEq, Eq)]
struct Block {
    /// The line of the opening fence, from 1.
    line: usize,
    /// The exit status of the last command.
    exit: i32,
    commands: Vec<Step>,
}

/// One command of a verified block.
#[derive(Debug, PartialEq, Eq)]
struct Step {
    command: String,
    /// The marked output, one entry per line.
    output: Vec<String>,
}

pub(crate) fn run(args: GuideTestArgs) -> Result<()> {
    let root = workspace_root()?;
    let binary = args
        .vlie
        .unwrap_or_else(|| root.join("target/debug").join(exe_name("vlie")));
    let binary = canonical_path(&binary).with_context(|| {
        format!(
            "no vlie at {}; build it with `cargo build -p vlie -p vlied`",
            binary.display()
        )
    })?;
    let pages = verified_pages(&root.join("guide/src"))?;
    ensure!(!pages.is_empty(), "no guide page has a verified block");

    let scratch = tempfile::Builder::new()
        .prefix("vlie-guide-")
        .tempdir()
        .context("creating the guide scratch directory")?;
    let path = search_path(&binary)?;
    let mut failures = Vec::new();
    for (index, (page, blocks)) in pages.iter().enumerate() {
        let name = page.strip_prefix(&root).unwrap_or(page).display();
        for project in PROJECTS {
            let run = scratch.path().join(format!("{index}-{project}"));
            let dir = run.join("project");
            copy_dir_all(&root.join("guide/projects").join(project), &dir)?;
            let environment = environment(&run, scratch.path(), &path)?;
            println!("{name} ({project})");
            if let Err(error) = run_page(blocks, &dir, &environment) {
                failures.push(format!("{name} ({project}): {error:#}"));
            }
        }
    }
    ensure!(failures.is_empty(), "{}", failures.join("\n\n"));
    Ok(())
}

fn exe_name(name: &str) -> String {
    format!("{name}{}", env::consts::EXE_SUFFIX)
}

/// `PATH` with the directory of the binary under test first.
fn search_path(binary: &Path) -> Result<OsString> {
    let directory = binary.parent().context("the binary has no directory")?;
    let rest = env::var_os("PATH").unwrap_or_default();
    let entries = std::iter::once(directory.to_path_buf()).chain(env::split_paths(&rest));
    Ok(env::join_paths(entries)?)
}

/// The variables of one run: a home of its own, so no trust grant, model or
/// configuration of the caller reaches it, and the dependency caches of the
/// whole guide run, so each dependency downloads once.
fn environment(run: &Path, shared: &Path, path: &OsStr) -> Result<Vec<(&'static str, OsString)>> {
    let home = run.join("home");
    fs::create_dir_all(&home)?;
    let mut maven = env::var_os("MAVEN_ARGS").unwrap_or_default();
    maven.push(" -Dmaven.repo.local=");
    maven.push(shared.join("m2"));
    let mut variables = vec![
        ("PATH", path.to_owned()),
        ("MAVEN_ARGS", maven),
        ("GRADLE_USER_HOME", shared.join("gradle").into_os_string()),
        ("GRADLE_OPTS", "-Dorg.gradle.daemon=false".into()),
        // No background server outlives the run.
        ("VLIE_NO_DAEMON", "1".into()),
    ];
    for (name, directory) in [
        ("HOME", ""),
        ("XDG_CONFIG_HOME", ".config"),
        ("XDG_CACHE_HOME", ".cache"),
        ("XDG_DATA_HOME", ".local/share"),
        ("XDG_STATE_HOME", ".local/state"),
    ] {
        variables.push((name, home.join(directory).into_os_string()));
    }
    Ok(variables)
}

/// The pages under `directory` that have verified blocks, in path order.
fn verified_pages(directory: &Path) -> Result<Vec<(PathBuf, Vec<Block>)>> {
    let mut pending = vec![directory.to_path_buf()];
    let mut files = Vec::new();
    while let Some(directory) = pending.pop() {
        for entry in
            fs::read_dir(&directory).with_context(|| format!("reading {}", directory.display()))?
        {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                pending.push(path);
            } else if path.extension() == Some(OsStr::new("md")) {
                files.push(path);
            }
        }
    }
    files.sort();
    let mut pages = Vec::new();
    for file in files {
        let text =
            fs::read_to_string(&file).with_context(|| format!("reading {}", file.display()))?;
        let blocks = verified_blocks(&text).with_context(|| file.display().to_string())?;
        if !blocks.is_empty() {
            pages.push((file, blocks));
        }
    }
    Ok(pages)
}

fn verified_blocks(markdown: &str) -> Result<Vec<Block>> {
    let mut blocks = Vec::new();
    let mut open: Option<(usize, i32, String)> = None;
    for (event, range) in Parser::new(markdown).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
                let line = markdown
                    .get(..range.start)
                    .map_or(1, |before| before.matches('\n').count() + 1);
                if let Some(exit) =
                    block_exit(&info).with_context(|| format!("line {line}: `{info}`"))?
                {
                    open = Some((line, exit, String::new()));
                }
            }
            Event::Text(text) => {
                if let Some((_, _, body)) = &mut open {
                    body.push_str(&text);
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some((line, exit, body)) = open.take() {
                    let commands = commands(&body).with_context(|| format!("line {line}"))?;
                    blocks.push(Block {
                        line,
                        exit,
                        commands,
                    });
                }
            }
            _ => {}
        }
    }
    Ok(blocks)
}

/// The exit status a fence's info string expects, or `None` for a block that
/// is not verified. A misspelled marker is an error, so a block can't drop out
/// of the run unnoticed.
fn block_exit(info: &str) -> Result<Option<i32>> {
    let mut words = info.split_whitespace();
    let language = words.next();
    let words: Vec<&str> = words.collect();
    if !words.contains(&"verified") {
        ensure!(
            !words.iter().any(|word| word.starts_with("exit=")),
            "`exit=` needs `verified`"
        );
        return Ok(None);
    }
    ensure!(
        language == Some("console"),
        "a verified block is a `console` block"
    );
    let mut exit = 0;
    for word in words {
        if let Some(status) = word.strip_prefix("exit=") {
            exit = status.parse().context("reading the exit status")?;
        } else {
            ensure!(word == "verified", "unknown marker `{word}`");
        }
    }
    Ok(Some(exit))
}

fn commands(body: &str) -> Result<Vec<Step>> {
    let mut steps: Vec<Step> = Vec::new();
    let mut lines = body.lines();
    while let Some(line) = lines.next() {
        if let Some(first) = line.strip_prefix("$ ") {
            let mut command = first.to_owned();
            while command.ends_with('\\') {
                let next = lines.next().context("a command ends in `\\`")?;
                command.push('\n');
                command.push_str(next);
            }
            steps.push(Step {
                command,
                output: Vec::new(),
            });
        } else {
            let step = steps
                .last_mut()
                .context("a verified block starts with a `$ ` command")?;
            step.output.push(line.to_owned());
        }
    }
    ensure!(!steps.is_empty(), "a verified block has no command");
    Ok(steps)
}

fn run_page(blocks: &[Block], project: &Path, environment: &[(&str, OsString)]) -> Result<()> {
    for block in blocks {
        for (index, step) in block.commands.iter().enumerate() {
            let expected = if index + 1 == block.commands.len() {
                block.exit
            } else {
                0
            };
            let (status, output) = execute(&step.command, project, environment)?;
            let context = || format!("line {}: `$ {}`", block.line, step.command);
            if status != Some(expected) {
                bail!(
                    "{}: exit status {status:?}, expected {expected}\n{output}",
                    context()
                );
            }
            if !step.output.is_empty() && !output_matches(&step.output, &output)? {
                bail!(
                    "{}: the output changed\n--- marked\n{}\n--- printed\n{output}",
                    context(),
                    step.output.join("\n")
                );
            }
        }
    }
    Ok(())
}

/// Runs `command` in a shell and returns its exit status and its output, both
/// streams in the order they were written.
fn execute(
    command: &str,
    project: &Path,
    environment: &[(&str, OsString)],
) -> Result<(Option<i32>, String)> {
    // A file, not a pipe: a process the command leaves behind can't hold the
    // read open.
    let mut log = tempfile::tempfile()?;
    let mut shell = Command::new("sh");
    shell
        .arg("-c")
        .arg(command)
        .current_dir(project)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log.try_clone()?);
    for name in [
        "VLIE_DAEMON_ADDRESS",
        "VLIE_DAEMON_ADDR",
        "VLIE_PATH_MAP",
        "VLIE_LOG",
        "RUST_LOG",
    ] {
        shell.env_remove(name);
    }
    shell.envs(environment.iter().map(|(name, value)| (name, value)));
    let mut child = shell.spawn().context("starting `sh`")?;
    let status = wait_until(&mut child, Instant::now() + TIMEOUT)
        .with_context(|| format!("`$ {command}`"))?;
    log.rewind()?;
    let mut output = Vec::new();
    log.read_to_end(&mut output)?;
    Ok((status.code(), String::from_utf8_lossy(&output).into_owned()))
}

fn output_matches(marked: &[String], printed: &str) -> Result<bool> {
    let mut pattern = String::from(r"\A");
    for line in marked {
        if line.trim() == "..." {
            pattern.push_str(r"(?:[^\n]*\n)*?");
        } else {
            let parts: Vec<String> = line.trim_end().split("...").map(regex::escape).collect();
            pattern.push_str(&parts.join(r"[^\n]*"));
            pattern.push('\n');
        }
    }
    pattern.push_str(r"\z");
    let printed: String = printed
        .trim_end()
        .lines()
        .map(|line| format!("{}\n", line.trim_end()))
        .collect();
    Ok(Regex::new(&pattern)?.is_match(&printed))
}
