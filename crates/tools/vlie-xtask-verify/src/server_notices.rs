// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask server-notices`: generate the server notices for locked
//! release targets.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::LazyLock;

use anyhow::{Context, Result, bail};
use regex::Regex;

use vlie_xtask_core::filesystem::{
    OsFiles,
    effects::{EntryKind, FileSystem},
};
use vlie_xtask_core::universal_newlines;
use vlie_xtask_core::workspace::workspace_root;

const SUPPLEMENTS: &str = "tools/third-party/server-notices";
/// The engine depends on the `vlie` client package, so its graph covers both
/// binaries.
const ENGINE_MANIFEST: &str = "crates/app/vlied/Cargo.toml";
/// These standard texts have no dependency-specific copyright field. Separate
/// NOTICE and COPYRIGHT files are collected independently.
const STANDARD_TEXT: [&str; 2] = ["Apache-2.0", "BSL-1.0"];
const SEPARATOR: &str =
    "===============================================================================";

static LICENSE_FILE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)^(?:LICENSE|LICENCE|COPYING)",
        r"(?:[-_][a-z0-9_-]+(?:\.\d+[a-z0-9_-]*)*)?(?:\.(?:txt|md|markdown|rst))?$",
    ))
});
static NOTICE_FILE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?i)^(NOTICE|COPYRIGHT)([._-]|$)"));
static LINKED: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?m)^(\S+) v(\S+)"));
static FALLBACK: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?m)^  SPDX fallback: (\S+) (\S+) (\S+)$"));
static FALLBACK_LINE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?m)^  SPDX fallback: .*\n"));
static COVERED: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?m)^  Crate: (\S+) (\S+)$"));

fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("a constant pattern compiles")
}

/// Arguments for `cargo xtask server-notices`.
#[derive(clap::Args)]
pub struct ServerNoticesArgs {
    /// Rust target triple.
    #[arg(long = "target", required = true)]
    targets: Vec<String>,
    /// Use installed Cargo dependencies.
    #[arg(long)]
    offline: bool,
}

/// A crate's name and version.
type Crate = (String, String);

/// Generates or verifies third-party license notices for locked release targets.
///
/// # Errors
/// Reports an unavailable workspace or failure writing the notices.
pub fn run(args: &ServerNoticesArgs) -> Result<ExitCode> {
    let root = workspace_root()?;
    let cargo = |arguments: &[&str]| run_cargo(&root, args.offline, arguments);
    let generated = generate(&root, &OsFiles, &args.targets, args.offline, cargo);
    Ok(match generated {
        Ok(text) => {
            std::io::stdout()
                .write_all(text.as_bytes())
                .context("writing the notices")?;
            ExitCode::SUCCESS
        }
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "server notices: {error:#}");
            ExitCode::FAILURE
        }
    })
}

fn run_cargo(root: &Path, offline: bool, args: &[&str]) -> Result<String> {
    let mut command = Command::new("cargo");
    command
        .args(args)
        .current_dir(root)
        .stderr(Stdio::inherit());
    if offline {
        command.env("CARGO_NET_OFFLINE", "true");
    }
    let output = command.output().context("running cargo")?;
    if !output.status.success() {
        bail!(
            "Command 'cargo {}' returned non-zero exit status {}.",
            args.join(" "),
            output.status.code().unwrap_or(-1)
        );
    }
    let text = String::from_utf8(output.stdout).context("cargo printed non-UTF-8 text")?;
    Ok(universal_newlines(&text))
}

fn read(path: &Path, fs: &impl FileSystem) -> Result<String> {
    let text = fs
        .read_text(path)
        .with_context(|| format!("reading {}", path.display()))?;
    Ok(universal_newlines(&text))
}

fn read_toml(path: &Path, fs: &impl FileSystem) -> Result<toml::Table> {
    toml::from_str(&read(path, fs)?).with_context(|| format!("parsing {}", path.display()))
}

/// The list of license names at `key`, refusing any other shape.
fn licenses<'a>(table: &'a toml::Table, key: &str, owner: &str) -> Result<BTreeSet<&'a str>> {
    table
        .get(key)
        .and_then(toml::Value::as_array)
        .with_context(|| format!("{owner} has no `{key}` list"))?
        .iter()
        .map(|license| {
            license
                .as_str()
                .with_context(|| format!("{owner} has a `{key}` entry that is not a string"))
        })
        .collect()
}

fn verify_policy(root: &Path, fs: &impl FileSystem) -> Result<()> {
    let deny = read_toml(&root.join("deny.toml"), fs)?;
    let about = read_toml(&root.join("about.toml"), fs)?;
    check_policy(&deny, &about)
}

/// Validates the consistency of the license allowlists used by Cargo Deny
/// and Cargo About, including their per-package exceptions.
///
/// # Errors
/// Rejects missing or malformed lists, or different accepted license sets.
pub fn check_policy(deny: &toml::Table, about: &toml::Table) -> Result<()> {
    let deny = deny
        .get("licenses")
        .and_then(toml::Value::as_table)
        .context("deny.toml has no [licenses]")?;
    let exceptions = deny
        .get("exceptions")
        .and_then(toml::Value::as_array)
        .context("deny.toml has no license exceptions list")?
        .iter()
        .map(|entry| {
            let name = entry
                .get("crate")
                .and_then(toml::Value::as_str)
                .context("a deny.toml license exception has no `crate` name")?;
            Ok((
                name,
                licenses(
                    entry
                        .as_table()
                        .context("a deny.toml license exception is not a table")?,
                    "allow",
                    "a deny.toml license exception",
                )?,
            ))
        })
        .collect::<Result<BTreeMap<_, _>>>()?;
    let overrides = about
        .iter()
        .filter(|(_, config)| config.get("accepted").is_some())
        .map(|(name, config)| {
            Ok((
                name.as_str(),
                licenses(
                    config
                        .as_table()
                        .context("an about.toml override is not a table")?,
                    "accepted",
                    "about.toml",
                )?,
            ))
        })
        .collect::<Result<BTreeMap<_, _>>>()?;
    if licenses(deny, "allow", "deny.toml")? != licenses(about, "accepted", "about.toml")?
        || exceptions != overrides
    {
        bail!("about.toml accepted licenses must match deny.toml");
    }
    Ok(())
}

/// Every file under `directory`, without following directory links.
fn files_under(directory: &Path, fs: &impl FileSystem) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut pending = vec![directory.to_path_buf()];
    while let Some(path) = pending.pop() {
        match fs.entry_kind(&path) {
            Ok(EntryKind::Directory) => pending.extend(
                fs.children(&path)
                    .with_context(|| format!("listing {}", path.display()))?,
            ),
            Ok(EntryKind::File) => files.push(path),
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).with_context(|| format!("reading {}", path.display())),
        }
    }
    files.sort();
    Ok(files)
}

fn file_name_matches(path: &Path, pattern: &Regex) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| pattern.is_match(name))
}

fn relative(path: &Path, base: &Path) -> String {
    let parts: Vec<_> = path
        .strip_prefix(base)
        .unwrap_or(path)
        .iter()
        .map(|part| part.to_string_lossy())
        .collect();
    parts.join("/")
}

fn has_content(path: &Path, fs: &impl FileSystem) -> bool {
    fs.entry_kind(path)
        .is_ok_and(|kind| kind == EntryKind::File)
        && fs.file_len(path).is_some_and(|len| len > 0)
}

struct Dependencies {
    linked: BTreeSet<Crate>,
    workspace: BTreeSet<Crate>,
    /// Each notice's heading and the file that holds its text.
    notices: Vec<(String, PathBuf)>,
}

fn dependency_notices(
    supplements: &Path,
    targets: &[String],
    fallback: &BTreeSet<Crate>,
    cargo: &mut impl FnMut(&[&str]) -> Result<String>,
    fs: &impl FileSystem,
) -> Result<Dependencies> {
    let metadata: serde_json::Value =
        serde_json::from_str(&cargo(&["metadata", "--locked", "--format-version", "1"])?)
            .context("parsing cargo metadata")?;
    let mut in_tree = BTreeSet::new();
    for target in targets {
        let tree = cargo(&[
            "tree", "--locked", "-p", "vlied", "--target", target, "-e", "normal", "--prefix",
            "none", "--format", "{p}",
        ])?;
        if !LINKED.is_match(&tree) {
            bail!("cargo tree lists no crate for {target}");
        }
        in_tree.extend(
            LINKED
                .captures_iter(&tree)
                .map(|found| (found[1].to_owned(), found[2].to_owned())),
        );
    }

    let members = metadata["workspace_members"]
        .as_array()
        .context("cargo metadata lists no workspace members")?;
    let mut found = Dependencies {
        linked: BTreeSet::new(),
        workspace: BTreeSet::new(),
        notices: Vec::new(),
    };
    let packages = metadata["packages"]
        .as_array()
        .context("cargo metadata lists no packages")?;
    for package in packages {
        let text = |key: &str| {
            package[key]
                .as_str()
                .with_context(|| format!("a package has no {key}"))
        };
        let name = (text("name")?.to_owned(), text("version")?.to_owned());
        if !in_tree.contains(&name) {
            continue;
        }
        if members.contains(&package["id"]) {
            found.workspace.insert(name);
            continue;
        }
        let label = format!("{} v{}", name.0, name.1);
        let directory = Path::new(text("manifest_path")?)
            .parent()
            .context("a manifest path has no directory")?;
        let mut paths = files_under(directory, fs)?;
        paths.retain(|path| {
            file_name_matches(path, &LICENSE_FILE) || file_name_matches(path, &NOTICE_FILE)
        });
        if fallback.contains(&name) {
            let supplement = supplements.join(format!("{}-{}.txt", name.0, name.1));
            if has_content(&supplement, fs) {
                found
                    .notices
                    .push((format!("{label}/upstream notice"), supplement));
            } else if !paths
                .iter()
                .any(|path| file_name_matches(path, &LICENSE_FILE) && has_content(path, fs))
            {
                bail!("missing original license text for {} {}", name.0, name.1);
            }
        }
        for path in paths {
            let heading = format!("{label}/{}", relative(&path, directory));
            found.notices.push((heading, path));
        }
        found.linked.insert(name);
    }
    let unknown: Vec<String> = in_tree
        .iter()
        .filter(|&name| !found.linked.contains(name) && !found.workspace.contains(name))
        .map(|(name, version)| format!("{name} {version}"))
        .collect();
    if !unknown.is_empty() {
        bail!("cargo metadata doesn't list {}", unknown.join(", "));
    }
    found.notices.sort();
    Ok(found)
}

/// Generates locked release notices from the supplied source and Cargo effects.
///
/// # Errors
/// Reports license-policy, dependency inventory, Cargo, or notice-read
/// failures.
pub fn generate(
    root: &Path,
    fs: &impl FileSystem,
    targets: &[String],
    offline: bool,
    mut cargo: impl FnMut(&[&str]) -> Result<String>,
) -> Result<String> {
    verify_policy(root, fs)?;
    let mut about = vec!["about", "generate", "--locked", "--fail"];
    if offline {
        about.push("--offline");
    }
    for target in targets {
        about.extend(["--target", target]);
    }
    about.extend([
        "--config",
        "about.toml",
        "--manifest-path",
        ENGINE_MANIFEST,
        "tools/server-notices.hbs",
    ]);
    let text = cargo(&about)?;
    let fallback = FALLBACK
        .captures_iter(&text)
        .filter(|found| !STANDARD_TEXT.contains(&&found[3]))
        .map(|found| (found[1].to_owned(), found[2].to_owned()))
        .collect();
    let Dependencies {
        linked,
        workspace,
        mut notices,
    } = dependency_notices(&root.join(SUPPLEMENTS), targets, &fallback, &mut cargo, fs)?;
    let mut text = FALLBACK_LINE.replace_all(&text, "").into_owned();
    let covered: BTreeSet<Crate> = COVERED
        .captures_iter(&text)
        .map(|found| (found[1].to_owned(), found[2].to_owned()))
        .collect();
    let missing: Vec<String> = linked
        .difference(&covered)
        .map(|(name, version)| format!("{name} {version}"))
        .collect();
    if !missing.is_empty() {
        bail!("no license text generated for {}", missing.join(", "));
    }

    if !workspace.is_empty() {
        let names: Vec<String> = workspace
            .iter()
            .map(|(name, version)| format!("  Crate: {name} {version}"))
            .collect();
        notices.push((
            format!("Apache-2.0 — Vlie workspace crates\n{}", names.join("\n")),
            root.join("LICENSE"),
        ));
    }

    let grammars = root.join("grammars");
    let third_party = files_under(&grammars.join("third-party"), fs)?;
    if third_party.is_empty() {
        bail!("no third-party grammar notices found");
    }
    for path in std::iter::once(grammars.join("NOTICE")).chain(third_party) {
        notices.push((relative(&path, root), path));
    }
    for (heading, path) in notices {
        let body = read(&path, fs)?;
        // Writing to a `String` cannot fail.
        let _ = write!(text, "\n{SEPARATOR}\n{heading}\n\n{}\n", body.trim_end());
    }
    Ok(text)
}
