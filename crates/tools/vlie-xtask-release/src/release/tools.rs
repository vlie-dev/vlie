// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask release check-tools`: whether each tool that a release job
//! installs has a build for the job's runner.
//!
//! A publisher can stop building for a platform, as Temurin did with JDK 27 for
//! Intel Macs, and a job finds out only when it installs the tool, which for a
//! release is after the tag. `mise lock` records the platforms of each tool, so
//! the lock files answer without installing anything. The tools and the runners
//! come from the workflows themselves.

use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use regex::Regex;
use serde_json::Value;

use super::passes::Passes;
use super::platforms::PLATFORMS;
use vlie_xtask_core::filesystem::{OsFiles, ReadFileSystem};
use vlie_xtask_core::workspace::workspace_root;

const WORKFLOWS: [&str; 8] = [
    "release-prepare",
    "release-acceptance",
    "release",
    "release-build",
    "release-package",
    "release-verify",
    "first-use",
    "release-publish",
];
/// The action that installs the tools that a step names.
const SETUP: &str = "./.github/actions/setup-mise";
/// The action that installs the editor that a step names, with [`SETUP`].
const SETUP_EDITOR: &str = "./.github/actions/setup-editor";

#[derive(Args)]
pub struct CheckToolsArgs {
    /// The passes of the release build, whose training needs tools of its own.
    #[command(flatten)]
    passes: Passes,
}

/// A tool that a job installs on a runner.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Install {
    /// The workflow, the job, and its matrix row.
    pub job: String,
    /// The runner's platform, as mise names it.
    pub platform: &'static str,
    pub tool: String,
    /// The folder whose `mise.toml` pins the tool.
    pub directory: String,
}

pub fn run(args: &CheckToolsArgs) -> Result<()> {
    let installs = check(&workspace_root()?, args.passes)?;
    let tools: BTreeSet<_> = installs
        .iter()
        .map(|install| (&install.tool, install.platform))
        .collect();
    for (tool, platform) in tools {
        let _ = writeln!(std::io::stdout(), "{tool}: {platform}");
    }
    Ok(())
}

/// Every install of the release workflows with these passes, or all that have
/// no build.
///
/// # Errors
///
/// A workflow or pinned tool is invalid or unreadable.
pub fn check(root: &Path, passes: Passes) -> Result<Vec<Install>> {
    check_with(&OsFiles, root, passes)
}

/// Checks all release workflows and their pinned tool downloads through the
/// supplied filesystem.
///
/// # Errors
///
/// A workflow, matrix, runner, tool configuration, or lock entry is invalid.
pub fn check_with(
    files: &impl ReadFileSystem,
    root: &Path,
    passes: Passes,
) -> Result<Vec<Install>> {
    let mut installs = Vec::new();
    for name in WORKFLOWS {
        let path = root.join(format!(".github/workflows/{name}.yml"));
        let text = files
            .read_text(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let workflow: Value =
            oneyaml::from_str(&text).with_context(|| format!("parsing {name}.yml"))?;
        if name == "release-build" {
            every_trained_platform_has_a_jdk(&workflow, passes)?;
        }
        installs.extend(workflow_installs(name, &workflow, passes)?);
    }
    let mut problems = Vec::new();
    for install in &installs {
        if let Err(problem) = available_with(files, root, install) {
            problems.push(format!("{}: {problem:#}", install.job));
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(installs)
}

/// Fails unless each platform whose engine is trained installs a JDK: all of a
/// release with PGO, and those of BOLT without it.
fn every_trained_platform_has_a_jdk(workflow: &Value, passes: Passes) -> Result<()> {
    let installs = workflow_installs("release-build", workflow, passes)?;
    let rows = rows(&workflow["jobs"]["build"]);
    let has_bolt = |name: &str| {
        rows.iter()
            .any(|row| row["platform"] == name && row["bolt"] == true)
    };
    for platform in &PLATFORMS {
        if !passes.pgo && !(passes.bolt && has_bolt(platform.name)) {
            continue;
        }
        ensure!(
            installs.iter().any(|install| install.tool == "java"
                && install.job == format!("release-build/build ({})", platform.name)),
            "the build of {} installs no JDK to train with",
            platform.name
        );
    }
    Ok(())
}

fn workflow_installs(name: &str, workflow: &Value, passes: Passes) -> Result<Vec<Install>> {
    let mut installs = Vec::new();
    for (id, job) in workflow["jobs"].as_object().context("jobs")? {
        let mut steps = Vec::new();
        for step in job["steps"].as_array().into_iter().flatten() {
            if let Some((tools, directory)) = step_tools(step)? {
                steps.push((step, tools, directory));
            }
        }
        if steps.is_empty() {
            continue;
        }
        for row in rows(job) {
            let label = row["platform"]
                .as_str()
                .map_or_else(|| format!("{name}/{id}"), |p| format!("{name}/{id} ({p})"));
            let runner = resolve(job["runs-on"].as_str().context("runs-on")?, &row)?;
            for (step, tools, directory) in &steps {
                if step["if"]
                    .as_str()
                    .is_some_and(|condition| !passes.allow(condition, &row))
                {
                    continue;
                }
                let tools = resolve(tools, &row)?;
                let directory = resolve(directory, &row)?;
                for tool in tools.split_whitespace() {
                    installs.push(Install {
                        job: label.clone(),
                        platform: mise_platform(&runner)?,
                        tool: tool.to_owned(),
                        directory: directory.clone(),
                    });
                }
            }
        }
    }
    Ok(installs)
}

/// The tools that a step installs, and the folder whose `mise.toml` pins them.
fn step_tools(step: &Value) -> Result<Option<(String, String)>> {
    let with = &step["with"];
    if step["uses"] == SETUP {
        let directory = with["directory"].as_str().unwrap_or(".");
        return Ok(with["tools"]
            .as_str()
            .map(|tools| (tools.to_owned(), directory.to_owned())));
    }
    if step["uses"] != SETUP_EDITOR {
        return Ok(None);
    }
    let editor = with["editor"]
        .as_str()
        .context("a step sets up no editor")?;
    let tool = match editor {
        "emacs" | "vim" => format!("conda:{editor}"),
        "neovim" => editor.to_owned(),
        _ => bail!("no pinned editor {editor}"),
    };
    Ok(Some((tool, format!("editors/{editor}"))))
}

/// The rows of a job's matrix, or one empty row.
fn rows(job: &Value) -> Vec<Value> {
    let matrix = &job["strategy"]["matrix"];
    if let Some(rows) = matrix["include"].as_array() {
        return rows.clone();
    }
    matrix["runner"].as_array().map_or_else(
        || vec![Value::Null],
        |runners| {
            runners
                .iter()
                .map(|runner| serde_json::json!({ "runner": runner }))
                .collect()
        },
    )
}

/// Replaces each `${{ matrix.<key> }}`, and refuses any other expression.
fn resolve(text: &str, row: &Value) -> Result<String> {
    let expression = Regex::new(r"\$\{\{\s*matrix\.([\w-]+)\s*\}\}")?;
    let mut resolved = String::new();
    let mut end = 0;
    for found in expression.captures_iter(text) {
        let whole = found.get(0).context("the expression")?;
        let value = row[&found[1]]
            .as_str()
            .with_context(|| format!("no matrix value for {}", whole.as_str()))?;
        resolved.push_str(&text[end..whole.start()]);
        resolved.push_str(value);
        end = whole.end();
    }
    resolved.push_str(&text[end..]);
    ensure!(!resolved.contains("${{"), "can't resolve {text}");
    Ok(resolved)
}

fn mise_platform(runner: &str) -> Result<&'static str> {
    Ok(match runner {
        "ubuntu-22.04" | "ubuntu-24.04" => "linux-x64",
        "ubuntu-22.04-arm" | "ubuntu-24.04-arm" => "linux-arm64",
        "macos-15-intel" => "macos-x64",
        "macos-15" => "macos-arm64",
        "windows-2025" => "windows-x64",
        "windows-11-arm" => "windows-arm64",
        _ => bail!("no platform is known for the runner {runner}"),
    })
}

/// Fails unless the lock file has a checked download of each pinned version of
/// the tool for the runner.
///
/// # Errors
///
/// The tool is unpinned, unlocked, or has no checked download.
pub fn available(root: &Path, install: &Install) -> Result<()> {
    available_with(&OsFiles, root, install)
}

/// Checks a tool's nearest configuration and lock against its runner.
///
/// # Errors
///
/// The tool is unpinned, unlocked, outside the workspace, or lacks a download.
pub fn available_with(files: &impl ReadFileSystem, root: &Path, install: &Install) -> Result<()> {
    let folder = Path::new(&install.directory);
    ensure!(
        folder
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir)),
        "tool configuration is outside the workspace: {}",
        install.directory
    );
    let directory = root.join(folder);
    // A job can name one of the versions that the folder pins. The `@` of an
    // npm scope is no version.
    let (tool, version) = match install.tool.rsplit_once('@') {
        Some((tool, version)) if !version.contains('/') => (tool, Some(version)),
        _ => (install.tool.as_str(), None),
    };
    let (folder, mut pins) = pins(files, root, &directory, tool)?;
    if let Some(version) = version {
        pins.retain(|pin| pin == version);
        ensure!(
            !pins.is_empty(),
            "{} doesn't pin {tool} {version}",
            folder.join("mise.toml").display()
        );
    }
    let path = folder.join("mise.lock");
    let lock = read_toml(files, &path)?;
    let entries: Vec<&toml::Table> = lock
        .get("tools")
        .and_then(|tools| tools.get(tool)?.as_array())
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_table)
        .collect();
    for pin in pins {
        let entry = entries
            .iter()
            .find(|entry| {
                entry.get("version").and_then(toml::Value::as_str) == Some(&pin)
                    || entry
                        .get("specifiers")
                        .and_then(toml::Value::as_array)
                        .is_some_and(|all| all.iter().any(|one| one.as_str() == Some(&pin)))
            })
            .with_context(|| format!("{} doesn't lock {tool} {pin}", path.display()))?;
        // npm and Cargo packages are the same on each platform.
        let backend = entry.get("backend").and_then(toml::Value::as_str);
        if backend.is_some_and(|name| name.starts_with("npm:") || name.starts_with("cargo:")) {
            continue;
        }
        let download = entry
            .get("platforms")
            .and_then(|platforms| platforms.get(install.platform))
            .or_else(|| entry.get(&format!("platforms.{}", install.platform)))
            .with_context(|| {
                format!(
                    "{tool} {pin} has no build for {}, and {} pins it",
                    install.platform,
                    folder.join("mise.toml").display()
                )
            })?;
        for field in ["url", "checksum"] {
            ensure!(
                download.get(field).is_some_and(toml::Value::is_str),
                "{} has no {field} of {tool} {pin} for {}",
                path.display(),
                install.platform
            );
        }
    }
    Ok(())
}

/// The versions of `tool` in the nearest `mise.toml` at or above `directory`
/// that names it, and that file's folder.
fn pins(
    files: &impl ReadFileSystem,
    root: &Path,
    directory: &Path,
    tool: &str,
) -> Result<(PathBuf, Vec<String>)> {
    for folder in directory.ancestors() {
        let path = folder.join("mise.toml");
        if files.file_len(&path).is_some() {
            let config = read_toml(files, &path)?;
            if let Some(value) = config.get("tools").and_then(|tools| tools.get(tool)) {
                let versions = versions(value)
                    .with_context(|| format!("{} pins no version of {tool}", path.display()))?;
                return Ok((folder.to_path_buf(), versions));
            }
        }
        if folder == root {
            break;
        }
    }
    bail!(
        "no mise.toml at or above {} pins {tool}",
        directory.display()
    )
}

/// The JDKs that `<directory>/mise.toml` pins. The first runs the builds.
///
/// # Errors
///
/// The configuration is unreadable or has no valid JDK pin.
pub fn pinned_jdks(directory: &Path) -> Result<Vec<String>> {
    pinned_jdks_with(&OsFiles, directory)
}

/// Reads the pinned JDK versions from the toolchain configuration.
///
/// # Errors
///
/// The configuration is unreadable, malformed, or has no valid JDK pin.
pub fn pinned_jdks_with(files: &impl ReadFileSystem, directory: &Path) -> Result<Vec<String>> {
    let config = read_toml(files, &directory.join("mise.toml"))?;
    config
        .get("tools")
        .and_then(|tools| versions(tools.get("java")?))
        .with_context(|| format!("{} pins no JDK", directory.display()))
}

fn versions(value: &toml::Value) -> Option<Vec<String>> {
    match value {
        toml::Value::String(version) => Some(vec![version.clone()]),
        toml::Value::Table(options) => Some(vec![options.get("version")?.as_str()?.to_owned()]),
        toml::Value::Array(all) if !all.is_empty() => {
            let each: Option<Vec<_>> = all.iter().map(versions).collect();
            Some(each?.concat())
        }
        _ => None,
    }
}

fn read_toml(files: &impl ReadFileSystem, path: &Path) -> Result<toml::Table> {
    let text = files
        .read_text(path)
        .with_context(|| format!("reading {}", path.display()))?;
    toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))
}
