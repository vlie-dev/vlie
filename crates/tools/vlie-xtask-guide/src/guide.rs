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
//! command. Each scratch project is built once, in a copy of its own, before
//! the pages run.
//!
//! The home of a page's run holds editor configuration the user already has,
//! which the page must leave in place.
//!
//! `VLIE_SOURCE` names the checkout, for the commands that install from it.
//! A block marked `needs=PROGRAM` is skipped when `PROGRAM` is not on `PATH`,
//! unless `VLIE_TEST_REQUIRE` is set. CI runs no block: it only checks the pages
//! (`--pages-only`).

use std::env;
use std::ffi::{OsStr, OsString};
use std::io::Write as _;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};
use regex::Regex;

/// Supported-platform and editor-page consistency checks.
pub mod support;

use vlie_xtask_core::filesystem::OsFiles;
use vlie_xtask_core::filesystem::effects::{EntryKind, FileSystem};
use vlie_xtask_core::process::{find_in_path, wait_until};
use vlie_xtask_core::workspace::workspace_root;

/// The scratch projects every page runs in, under `guide/projects/`, each with
/// the command that shows it compiles.
const PROJECTS: &[(&str, &str)] = &[
    ("maven", "mvn -B -q compile"),
    ("gradle", "gradle -q classes"),
];

/// The configuration files a user may already have, in the home of a page's
/// run, each with a comment in its language.
const USER_FILES: &[(&str, &str)] = &[
    (".vimrc", "\" An existing setting.\n"),
    (".config/emacs/init.el", ";; An existing setting.\n"),
    (".config/nvim/init.lua", "-- An existing setting.\n"),
    (".config/helix/languages.toml", "# An existing setting.\n"),
];

/// The words that may follow the language of a shell fence.
const SHELLS: &[&str] = &["console", "sh", "bash", "shell"];

/// How long one command may take, including a first dependency download.
const TIMEOUT: Duration = Duration::from_secs(600);

/// Arguments for `cargo xtask guide-test`.
#[derive(Args)]
pub struct GuideTestArgs {
    /// The `vlie` binary the pages run, with `vlied` beside it
    /// [default: `target/debug/vlie`].
    #[arg(long)]
    vlie: Option<PathBuf>,
    /// Only check that the pages are listed and agree with their sources, and
    /// run no command.
    #[arg(long)]
    pages_only: bool,
}

/// One verified block of a page.
#[derive(Debug, PartialEq, Eq)]
pub struct Block {
    /// The line of the opening fence, from 1.
    pub line: usize,
    /// The exit status of the last command.
    pub exit: i32,
    /// The programs the block runs besides the shell and `vlie`.
    pub needs: Vec<String>,
    /// Commands in execution order.
    pub commands: Vec<Step>,
}

/// One command of a verified block.
#[derive(Debug, PartialEq, Eq)]
pub struct Step {
    /// The shell command as written.
    pub command: String,
    /// The marked output, one entry per line.
    pub output: Vec<String>,
}

/// Runs the verified shell blocks from the user guide.
///
/// # Errors
/// Returns an error when the sources, project preparation, or a guide command fail.
pub fn run(args: GuideTestArgs) -> Result<()> {
    let root = workspace_root()?;
    check_command(args, &root, &OsFiles, |binary| {
        let required = env::var_os("VLIE_TEST_REQUIRE").is_some_and(|value| !value.is_empty());
        let scratch = tempfile::Builder::new()
            .prefix("vlie-guide-")
            .tempdir()
            .context("creating the guide scratch directory")?;
        let binary = std::path::absolute(binary)?;
        let inherited_path = env::var_os("PATH").unwrap_or_default();
        let pathext = env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_owned());
        let maven_args = env::var_os("MAVEN_ARGS").unwrap_or_default();
        run_guide(
            &mut SystemGuideHost::default(),
            GuideRun {
                root: &root,
                scratch: scratch.path(),
                binary: &binary,
                projects: PROJECTS,
                required,
                inherited_path: &inherited_path,
                pathext: &pathext,
                maven_args: &maven_args,
            },
        )
    })
}

/// Validates the guide pages before selecting the binary to test. A pages-only
/// invocation stops after checking the sources and never requests execution.
///
/// # Errors
/// Returns a support-source check or command execution error.
pub fn check_command(
    args: GuideTestArgs,
    root: &Path,
    files: &dyn FileSystem,
    verify: impl FnOnce(PathBuf) -> Result<()>,
) -> Result<()> {
    support::check(root, files)?;
    if args.pages_only {
        return Ok(());
    }
    let binary = args
        .vlie
        .unwrap_or_else(|| root.join("target/debug").join(exe_name("vlie")));
    verify(binary)
}

/// Filesystem and shell effects of a guide run. Commands execute against the
/// same filesystem in which projects and configuration files are prepared.
pub trait GuideHost {
    /// The project and home directories available to the commands.
    fn files(&mut self) -> &mut dyn FileSystem;

    /// Runs one shell command in a prepared project, returning combined output.
    ///
    /// # Errors
    /// Refuses unstartable commands, expired deadlines, or unreadable output.
    fn execute(&mut self, command: &mut Command, limit: Duration) -> Result<(Option<i32>, String)>;
}

/// Adapter that prepares real scratch projects and executes shell commands.
pub struct SystemGuideHost(OsFiles);

impl Default for SystemGuideHost {
    fn default() -> Self {
        Self(OsFiles)
    }
}

impl GuideHost for SystemGuideHost {
    fn files(&mut self) -> &mut dyn FileSystem {
        &mut self.0
    }

    fn execute(&mut self, command: &mut Command, limit: Duration) -> Result<(Option<i32>, String)> {
        run_shell(command, limit)
    }
}

/// Inputs shared across all the projects and pages of a guide run.
#[derive(Copy, Clone)]
pub struct GuideRun<'a> {
    /// Source checkout containing the guide and project fixtures.
    pub root: &'a Path,
    /// Fresh scratch directory owned by the invocation.
    pub scratch: &'a Path,
    /// Absolute path of the binary under test.
    pub binary: &'a Path,
    /// Project names and their build commands.
    pub projects: &'a [(&'a str, &'a str)],
    /// Whether absent optional programs fail a run.
    pub required: bool,
    /// Inherited executable search path.
    pub inherited_path: &'a OsStr,
    /// Executable suffixes on Windows, from PATHEXT.
    pub pathext: &'a str,
    /// Inherited Maven arguments.
    pub maven_args: &'a OsStr,
}

/// Builds each project, then runs every verified page in fresh copies in
/// path order.
///
/// # Errors
/// Returns a source, preparation, build, prerequisite, or page failure.
pub fn run_guide(host: &mut dyn GuideHost, run: GuideRun<'_>) -> Result<()> {
    let pages = verified_pages(host.files(), &run.root.join("guide/src"))?;
    ensure!(!pages.is_empty(), "no guide page has a verified block");
    checked_binary(host.files(), run.binary)?;
    let path = search_path(run.binary, run.inherited_path)?;

    for (project, build) in run.projects {
        let _ = writeln!(std::io::stdout(), "building the {project} project");
        let (dir, environment) = prepare(
            host.files(),
            &run,
            &format!("build-{project}"),
            project,
            &path,
        )?;
        let (status, output) = invoke(host, build, &dir, &environment)?;
        ensure!(
            status == Some(0),
            "the {project} project does not build: `$ {build}` exit status {status:?}\n{output}"
        );
    }

    let mut failures = Vec::new();
    let pages = runnable(run.root, pages, run.required, |program| {
        find_in_path(program, &path, run.pathext, |candidate| {
            host.files().executable(candidate)
        })
        .is_some()
    })?;
    for (index, (page, blocks)) in pages.iter().enumerate() {
        let name = page.strip_prefix(run.root).unwrap_or(page).display();
        for (project, _) in run.projects {
            let (dir, environment) = prepare(
                host.files(),
                &run,
                &format!("{index}-{project}"),
                project,
                &path,
            )?;
            let _ = writeln!(std::io::stdout(), "{name} ({project})");
            let home = dir.with_file_name("home");
            seed_user_files(host.files(), &home)?;
            let result = run_page(blocks, |command| invoke(host, command, &dir, &environment))
                .and_then(|()| user_files_kept(host.files(), &home));
            if let Err(error) = result {
                failures.push(format!("{name} ({project}): {error:#}"));
            }
        }
    }
    ensure!(failures.is_empty(), "{}", failures.join("\n\n"));
    Ok(())
}

fn prepare(
    files: &mut dyn FileSystem,
    run: &GuideRun<'_>,
    name: &str,
    project: &str,
    path: &OsStr,
) -> Result<(PathBuf, Vec<(&'static str, OsString)>)> {
    let directory = run.scratch.join(name);
    let project_directory = directory.join("project");
    files.copy_tree(
        &run.root.join("guide/projects").join(project),
        &project_directory,
    )?;
    let mut variables = environment(files, &directory, run.scratch, path, run.maven_args)?;
    variables.push(("VLIE_SOURCE", run.root.as_os_str().to_owned()));
    Ok((project_directory, variables))
}

fn seed_user_files(files: &mut dyn FileSystem, home: &Path) -> Result<()> {
    for (file, text) in USER_FILES {
        let file = home.join(file);
        let directory = file.parent().context("a user file has a directory")?;
        files.create_dir_all(directory)?;
        files.write(&file, text.as_bytes())?;
    }
    Ok(())
}

/// Fails when a user file no longer starts with what it held.
fn user_files_kept(files: &dyn FileSystem, home: &Path) -> Result<()> {
    for (file, text) in USER_FILES {
        let kept = files
            .read_text(&home.join(file))
            .is_ok_and(|now| now.starts_with(text));
        ensure!(kept, "the page overwrites the user's `~/{file}`");
    }
    Ok(())
}

/// `pages` without the blocks whose programs are unavailable, each reported, and
/// without the pages left with none. With `required`, a lacking program fails.
///
/// # Errors
/// Reports unavailable required programs.
pub fn runnable(
    root: &Path,
    pages: Vec<(PathBuf, Vec<Block>)>,
    required: bool,
    mut available: impl FnMut(&str) -> bool,
) -> Result<Vec<(PathBuf, Vec<Block>)>> {
    let mut kept = Vec::new();
    for (page, blocks) in pages {
        let name = page
            .strip_prefix(root)
            .unwrap_or(&page)
            .display()
            .to_string();
        let mut run = Vec::new();
        for block in blocks {
            let lacking = block.needs.iter().find(|program| !available(program));
            match lacking {
                None => run.push(block),
                Some(program) if required => {
                    bail!("{name}: line {}: `{program}` is required", block.line)
                }
                Some(program) => {
                    let _ = writeln!(
                        std::io::stdout(),
                        "skip {name}: line {}: no `{program}`",
                        block.line
                    );
                }
            }
        }
        if !run.is_empty() {
            kept.push((page, run));
        }
    }
    Ok(kept)
}

/// Validates the binary, which the pages reach by the name `vlie`:
/// it must be an executable of that name with `vlied` beside it, or a command
/// would find another `vlie` on `PATH`.
///
/// # Errors
/// Reports a misnamed or unrunnable Vlie binary or missing companion
/// executable.
pub fn checked_binary(files: &dyn FileSystem, binary: &Path) -> Result<()> {
    let name = exe_name("vlie");
    ensure!(
        binary.file_name() == Some(OsStr::new(&name)),
        "the binary under test must be named `{name}`: {}",
        binary.display()
    );
    for file in [binary, &binary.with_file_name(exe_name("vlied"))] {
        ensure!(
            files.executable(file),
            "no executable at {}; build both with `cargo build -p vlie -p vlied`",
            file.display()
        );
    }
    Ok(())
}

fn exe_name(name: &str) -> String {
    format!("{name}{}", env::consts::EXE_SUFFIX)
}

/// `PATH` with the directory of the binary under test first.
fn search_path(binary: &Path, inherited: &OsStr) -> Result<OsString> {
    let directory = binary.parent().context("the binary has no directory")?;
    let entries = std::iter::once(directory.to_path_buf()).chain(env::split_paths(inherited));
    Ok(env::join_paths(entries)?)
}

/// The variables of one run: a home of its own, so no trust grant, model or
/// configuration of the caller reaches it, and the dependency caches of the
/// whole guide run, so each dependency downloads once.
fn environment(
    files: &mut dyn FileSystem,
    run: &Path,
    shared: &Path,
    path: &OsStr,
    maven_args: &OsStr,
) -> Result<Vec<(&'static str, OsString)>> {
    let home = run.join("home");
    files.create_dir_all(&home)?;
    let mut maven = maven_args.to_owned();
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
fn verified_pages(source: &dyn FileSystem, directory: &Path) -> Result<Vec<(PathBuf, Vec<Block>)>> {
    let mut pending = vec![directory.to_path_buf()];
    let mut files = Vec::new();
    while let Some(directory) = pending.pop() {
        for path in source
            .children(&directory)
            .with_context(|| format!("reading {}", directory.display()))?
        {
            if source.entry_kind(&path)? == EntryKind::Directory {
                pending.push(path);
            } else if path.extension() == Some(OsStr::new("md")) {
                files.push(path);
            }
        }
    }
    files.sort();
    let mut pages = Vec::new();
    for file in files {
        let text = source
            .read_text(&file)
            .with_context(|| format!("reading {}", file.display()))?;
        let blocks = verified_blocks(&text).with_context(|| file.display().to_string())?;
        if !blocks.is_empty() {
            pages.push((file, blocks));
        }
    }
    Ok(pages)
}

/// Parse the verified console blocks of a Markdown page.
///
/// # Errors
/// Reports an invalid verified fence, marker, or command.
pub fn verified_blocks(markdown: &str) -> Result<Vec<Block>> {
    let mut blocks = Vec::new();
    let mut open: Option<(usize, Marker, String)> = None;
    for (event, range) in Parser::new(markdown).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
                let line = markdown
                    .get(..range.start)
                    .map_or(1, |before| before.matches('\n').count() + 1);
                if let Some(marker) =
                    marker(&info).with_context(|| format!("line {line}: `{info}`"))?
                {
                    open = Some((line, marker, String::new()));
                }
            }
            Event::Text(text) => {
                if let Some((_, _, body)) = &mut open {
                    body.push_str(&text);
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some((line, Marker { exit, needs }, body)) = open.take() {
                    let commands = commands(&body).with_context(|| format!("line {line}"))?;
                    blocks.push(Block {
                        line,
                        exit,
                        needs,
                        commands,
                    });
                }
            }
            _ => {}
        }
    }
    Ok(blocks)
}

/// What the info string of a verified fence states.
struct Marker {
    exit: i32,
    needs: Vec<String>,
}

/// The marker of a fence's info string, or `None` for a block that is not
/// verified. A shell fence takes no word but `verified`, `exit=N` and
/// `needs=PROGRAM`, so a misspelled marker is an error and a block can't drop
/// out of the run unnoticed.
fn marker(info: &str) -> Result<Option<Marker>> {
    let mut words = info
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|word| !word.is_empty());
    let language = words.next().unwrap_or_default();
    let mut verified = false;
    let mut exit = None;
    let mut needs = Vec::new();
    for word in words {
        if word == "verified" {
            ensure!(!verified, "a repeated `verified` marker");
            verified = true;
        } else if let Some(status) = word.strip_prefix("exit=") {
            ensure!(exit.is_none(), "a repeated `exit=` marker");
            exit = Some(status.parse().context("reading the exit status")?);
        } else if let Some(program) = word.strip_prefix("needs=") {
            ensure!(!program.is_empty(), "`needs=` names no program");
            needs.push(program.to_owned());
        } else {
            ensure!(!SHELLS.contains(&language), "unknown marker `{word}`");
        }
    }
    if !verified {
        ensure!(
            exit.is_none() && needs.is_empty(),
            "`exit=` and `needs=` need `verified`"
        );
        return Ok(None);
    }
    ensure!(
        language == "console",
        "a verified block is a `console` block"
    );
    Ok(Some(Marker {
        exit: exit.unwrap_or(0),
        needs,
    }))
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
            ensure!(!command.trim().is_empty(), "a verified command is empty");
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

/// Execute the verified blocks of a page using the prepared project's runner.
///
/// # Errors
/// Returns a command error or a mismatch in exit status or marked output.
pub fn run_page(
    blocks: &[Block],
    mut execute: impl FnMut(&str) -> Result<(Option<i32>, String)>,
) -> Result<()> {
    for block in blocks {
        for (index, step) in block.commands.iter().enumerate() {
            let expected = if index + 1 == block.commands.len() {
                block.exit
            } else {
                0
            };
            let (status, output) = execute(&step.command)?;
            let context = || format!("line {}: `$ {}`", block.line, step.command);
            if status != Some(expected) {
                bail!(
                    "{}: exit status {status:?}, expected {expected}\n{output}",
                    context()
                );
            }
            if !step.output.is_empty() && !step.matches_output(&output)? {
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

/// Builds the shell invocation with an isolated environment, then runs it.
fn invoke(
    host: &mut dyn GuideHost,
    command: &str,
    project: &Path,
    environment: &[(&str, OsString)],
) -> Result<(Option<i32>, String)> {
    let mut shell = Command::new("sh");
    shell
        .arg("-c")
        .arg(command)
        .current_dir(project)
        .stdin(Stdio::null());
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
    host.execute(&mut shell, TIMEOUT)
        .with_context(|| format!("`$ {command}`"))
}

/// Captures both streams in write order and bounds the shell's lifetime.
fn run_shell(shell: &mut Command, limit: Duration) -> Result<(Option<i32>, String)> {
    // A file, not a pipe: a process the command leaves behind can't hold the read open.
    let mut log = tempfile::tempfile()?;
    shell.stdout(log.try_clone()?).stderr(log.try_clone()?);
    let mut child = shell.spawn().context("starting `sh`")?;
    let status = wait_until(&mut child, Instant::now() + limit)?;
    log.rewind()?;
    let mut output = Vec::new();
    log.read_to_end(&mut output)?;
    Ok((status.code(), String::from_utf8_lossy(&output).into_owned()))
}

impl Step {
    /// Whether `printed` matches this command's marked output, including elisions.
    ///
    /// # Errors
    /// Reports an invalid or oversized output-matching regular
    /// expression.
    pub fn matches_output(&self, printed: &str) -> Result<bool> {
        output_matches(&self.output, printed)
    }
}

fn output_matches(marked: &[String], printed: &str) -> Result<bool> {
    let mut pattern = String::from(r"\A");
    let significant = marked
        .iter()
        .rposition(|line| !line.trim().is_empty())
        .map_or(0, |index| index + 1);
    for line in &marked[..significant] {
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
