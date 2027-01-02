// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reviewed changelog notes and release preparation.

mod skill;
use super::commands::{self, Commands, SystemCommands};
use super::{universal_newlines, version};
use anyhow::{Context, Result, bail, ensure};
use clap::{Args, Subcommand, ValueEnum};
use regex::Regex;
use semver::{Prerelease, Version};
use serde_json::Value;
use std::io::{ErrorKind, Write as _};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    process::Command,
};
use vlie_xtask_core::filesystem::{
    OsFiles, ReadFileSystem,
    effects::{EntryKind, FileSystem},
};

const SECTIONS: [&str; 7] = [
    "Breaking",
    "Added",
    "Changed",
    "Deprecated",
    "Removed",
    "Fixed",
    "Security",
];

/// Arguments for `cargo xtask release-notes`.
#[derive(Args)]
pub struct NotesArgs {
    #[command(subcommand)]
    command: NotesCommand,
}

#[derive(Subcommand)]
enum NotesCommand {
    Prepare(Prepare),
}

/// Version number to advance when no explicit version is given.
#[derive(Clone, Copy, ValueEnum)]
pub enum Bump {
    /// Advance the patch number.
    Patch,
    /// Advance the minor number.
    Minor,
    /// Advance the major number.
    Major,
}
/// Expected release channel.
#[derive(Clone, Copy, ValueEnum)]
pub enum Channel {
    /// A prerelease version.
    PreRelease,
    /// A stable release version.
    Release,
}

/// Options for preparing a release's reviewed changelog and manifests.
#[derive(Args)]
pub struct Prepare {
    /// Update the workspace instead of printing the proposed entry.
    #[arg(long)]
    pub apply: bool,
    /// Version number to advance automatically.
    #[arg(long, default_value = "patch")]
    pub next: Bump,
    /// Explicit next version, if supplied.
    #[arg(long)]
    pub version: Option<String>,
    /// Expected release channel, if supplied.
    #[arg(long)]
    pub channel: Option<Channel>,
}

/// Prepares release notes or prints an existing release's changelog entry.
pub fn run(args: NotesArgs) -> Result<()> {
    let root = vlie_xtask_core::workspace::workspace_root()?;
    match args.command {
        NotesCommand::Prepare(args) => prepare(&root, &args),
    }
}

pub fn notes(changelog: &str, version: &str) -> Result<String> {
    let changelog = universal_newlines(changelog);
    let v = regex::escape(version);
    let heading = Regex::new(&format!(r"(?m)^## (?:\[{v}\]|{v})(?: - [\d-]+)?$"))?;
    let mut found = heading.find_iter(&changelog);
    let first = found
        .next()
        .with_context(|| format!("CHANGELOG.md has no release section for {version}"))?;
    ensure!(
        found.next().is_none(),
        "CHANGELOG.md has duplicate release sections for {version}"
    );
    let body = changelog[first.end()..]
        .split("\n## ")
        .next()
        .unwrap_or_default()
        .trim();
    ensure!(
        !body.is_empty(),
        "CHANGELOG.md has an empty release section for {version}"
    );
    Ok(body.to_owned())
}

pub fn verification(tag: &str, repo: &str, run_url: &str) -> String {
    format!(
        "### Verify this release\n\nEvery archive, VSIX and Linux package has a CycloneDX SBOM (`.cdx.json`; a `.deb` or `.rpm` shares its glibc archive's) and signed attestations from [this workflow run]({run_url}), listed at https://github.com/{repo}/attestations.\n\nVerify one download (GitHub CLI 2.68 or later):\n\n\x60\x60\x60sh\ngh attestation verify <asset> --repo {repo} --source-ref refs/tags/{tag}\n\x60\x60\x60\n\nVerify every asset, its checksum and its SBOM from a directory holding all of them and `SHA256SUMS`:\n\n\x60\x60\x60sh\ntools/verify-release.sh {tag} <directory> {repo}\n\x60\x60\x60"
    )
}

/// The version `args` asks for after `base`, unless a tag of `tagged` has it.
fn select(base: &Version, tagged: &[Version], args: &Prepare) -> Result<Version> {
    let v = if let Some(text) = &args.version {
        version::parse(text)?
    } else {
        ensure!(
            !(matches!(args.next, Bump::Major) && !base.pre.is_empty()
                || matches!(args.next, Bump::Minor) && base.pre.as_str() == "pre-alpha"),
            "Select the next stage explicitly with --version after {base}"
        );
        let mut v = base.clone();
        match args.next {
            Bump::Patch => {
                v.patch = v.patch.checked_add(1).context("patch overflow")?;
                if matches!(base.to_string().as_str(), "0.0.0" | "0.0.1") {
                    v.pre = Prerelease::new("pre-alpha")?;
                }
            }
            Bump::Minor => {
                v.minor = v.minor.checked_add(1).context("minor overflow")?;
                v.patch = 0;
            }
            Bump::Major => {
                v.major = v.major.checked_add(1).context("major overflow")?;
                v.minor = 0;
                v.patch = 0;
            }
        }
        v
    };
    version::check_reuse(&v, tagged)?;
    ensure!(
        version::numbers(&v) > version::numbers(base),
        "Release version {v} must be greater than {base}"
    );
    let starts_pre_alpha =
        matches!(base.to_string().as_str(), "0.0.0" | "0.0.1") && v.pre.as_str() == "pre-alpha";
    ensure!(
        (v.major, v.minor) != (base.major, base.minor) || v.pre == base.pre || starts_pre_alpha,
        "Release version {v} must retain the stage of {base}"
    );
    if let Some(channel) = args.channel {
        let expected = if v.pre.is_empty() {
            "release"
        } else {
            "pre-release"
        };
        let actual = match channel {
            Channel::Release => "release",
            Channel::PreRelease => "pre-release",
        };
        ensure!(
            expected == actual,
            "Version {v} requires the {expected} channel, got {actual}"
        );
    }
    Ok(v)
}

fn draft(log: &str, existing: &str) -> Result<String> {
    let commit =
        Regex::new(r"^(feat|fix|perf|docs|refactor|test|build|ci|chore)\([^)]+\)(!)?: (.+)$")?;
    let breaking = Regex::new(r"(?m)^BREAKING[ -]CHANGE:")?;
    let reference = Regex::new(r"#\d+")?;
    let trailing = Regex::new(r" \(#\d+\)$")?;
    let headings =
        Regex::new(r"(?m)^### (Breaking|Added|Changed|Deprecated|Removed|Fixed|Security)\s*$")?;
    let listed: BTreeSet<&str> = reference
        .find_iter(existing)
        .map(|found| found.as_str())
        .collect();
    let mut entries: [Vec<String>; 7] = Default::default();
    for record in log.split('\x1e') {
        let (subject, body) = record
            .trim()
            .split_once('\0')
            .unwrap_or((record.trim(), ""));
        let Some(m) = commit.captures(subject) else {
            continue;
        };
        let section = if m.get(2).is_some() || breaking.is_match(body) {
            0
        } else {
            match &m[1] {
                "feat" => 1,
                "perf" => 2,
                "fix" => 5,
                _ => continue,
            }
        };
        let mut refs = Vec::new();
        for line in body.lines().filter(|line| line.starts_with("Refs: ")) {
            for found in reference.find_iter(line) {
                if !refs.contains(&found.as_str()) {
                    refs.push(found.as_str());
                }
            }
        }
        if refs.iter().any(|r| listed.contains(r)) {
            continue;
        }
        let desc = trailing.replace(&m[3], "");
        let mut chars = desc.chars();
        let Some(first) = chars.next() else { continue };
        let links = if refs.is_empty() {
            String::new()
        } else {
            format!(" ({})", refs.join(", "))
        };
        entries[section].push(format!(
            "- {}{}{links}",
            first.to_uppercase(),
            chars.as_str()
        ));
    }
    let mut parts = Vec::new();
    let mut start = 0;
    let mut section = None;
    for m in headings.captures_iter(existing.trim()) {
        let found = m.get(0).context("changelog heading")?;
        let text = existing.trim()[start..found.start()].trim();
        insert_section(&mut entries, &mut parts, section, text);
        section = SECTIONS.iter().position(|s| *s == &m[1]);
        start = found.end();
    }
    insert_section(
        &mut entries,
        &mut parts,
        section,
        existing.trim()[start..].trim(),
    );
    for (heading, items) in SECTIONS.iter().zip(entries) {
        if !items.is_empty() {
            parts.push(format!("### {heading}\n\n{}", items.join("\n")));
        }
    }
    Ok(parts.join("\n\n"))
}

fn insert_section(
    entries: &mut [Vec<String>; 7],
    parts: &mut Vec<String>,
    section: Option<usize>,
    text: &str,
) {
    if !text.is_empty() {
        if let Some(i) = section {
            entries[i].insert(0, text.to_owned());
        } else {
            parts.push(text.to_owned());
        }
    }
}

fn prepare(root: &Path, args: &Prepare) -> Result<()> {
    let today = jiff::Timestamp::now()
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .date();
    let text = prepare_with(&mut OsFiles, &mut SystemCommands, root, args, today)?;
    let _ = writeln!(std::io::stdout(), "{text}");
    Ok(())
}

/// Drafts release notes and optionally stamps all manifests through supplied filesystem and command effects.
///
/// # Errors
/// Tags, changelog, version or manifests are invalid, the tree is dirty, or applying the changes fails.
pub fn prepare_with(
    files: &mut dyn FileSystem,
    io: &mut impl Commands,
    root: &Path,
    args: &Prepare,
    today: jiff::civil::Date,
) -> Result<String> {
    let tagged = version::tagged(&git(io, root, &["tag", "--list", "v*"])?);
    let latest = tagged.iter().filter(|v| version::is_release(v)).max();
    let v = select(latest.unwrap_or(&Version::new(0, 0, 0)), &tagged, args)?;
    let log = if let Some(latest) = latest {
        let tag = format!("v{latest}");
        git(io, root, &["merge-base", "--is-ancestor", &tag, "HEAD"])?;
        git(
            io,
            root,
            &[
                "log",
                "--first-parent",
                "--format=%s%x00%b%x1e",
                &format!("{tag}..HEAD"),
            ],
        )?
    } else {
        String::new()
    };
    let original = read_text(files, &root.join("CHANGELOG.md"))?;
    let heading = Regex::new(r"(?m)^## \[Unreleased\]$")?;
    let mut headings = heading.find_iter(&original);
    let found = headings
        .next()
        .context("CHANGELOG.md has no Unreleased heading")?;
    ensure!(
        headings.next().is_none(),
        "CHANGELOG.md has duplicate Unreleased headings"
    );
    let (prefix, rest) = (&original[..found.start()], &original[found.end()..]);
    let (current, history) = rest.split_once("\n## ").map_or((rest, ""), |(a, b)| (a, b));
    ensure!(
        !Regex::new(&format!(
            r"(?m)^## \[?{}\]?(?:\s|$)",
            regex::escape(&v.to_string())
        ))?
        .is_match(&original),
        "CHANGELOG.md already has a section for {v}"
    );
    let proposed = if latest.is_some() {
        draft(&log, current)?
    } else {
        current.trim().to_owned()
    };
    ensure!(!proposed.is_empty(), "No user-facing changes found for {v}");
    let entry = format!("## [{v}] - {today}\n\n{proposed}");
    if !args.apply {
        return Ok(entry);
    }
    ensure!(
        git(io, root, &["status", "--porcelain"])?.trim().is_empty(),
        "Prepare release changes from a clean working tree"
    );
    let skills = skill_paths(files, root)?;
    let mut updated = manifests(&|path| read_text(files, &root.join(path)), &skills, &v)?;
    let history = if history.is_empty() {
        String::new()
    } else {
        format!("\n## {history}")
    };
    updated.push((
        PathBuf::from("CHANGELOG.md"),
        format!(
            "{}\n",
            format!("{prefix}## [Unreleased]\n\n{entry}\n{history}").trim_end()
        ),
    ));
    // Cargo may write its lockfile before reporting failure. Restore every attempted write and the lockfile on error.
    let mut originals = updated
        .iter()
        .map(|(path, _)| {
            let path = root.join(path);
            let bytes = files.read_bytes(&path)?;
            Ok((path, Some(bytes)))
        })
        .collect::<Result<Vec<_>>>()?;
    let lock = root.join("Cargo.lock");
    let lock_bytes = match files.entry_kind(&lock) {
        Ok(EntryKind::File) => Some(
            files
                .read_bytes(&lock)
                .with_context(|| format!("reading {}", lock.display()))?,
        ),
        Ok(_) => bail!("{} is not a regular file", lock.display()),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => return Err(error).with_context(|| format!("reading {}", lock.display())),
    };
    let mut attempted = 0;
    let mut cargo_attempted = false;
    let result = (|| -> Result<()> {
        for (path, text) in &updated {
            attempted += 1;
            files.write(&root.join(path), text.as_bytes())?;
        }
        cargo_attempted = true;
        commands::run(
            io,
            "cargo update",
            Command::new("cargo")
                .args(["update", "--workspace", "--offline"])
                .current_dir(root),
        )
    })();
    if let Err(error) = result {
        originals.truncate(attempted);
        if cargo_attempted {
            originals.push((lock, lock_bytes));
        }
        let mut failures = Vec::new();
        for (path, bytes) in originals {
            let restored = match bytes {
                Some(bytes) => files.write(&path, &bytes),
                None => match files.remove_file(&path) {
                    Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
                    result => result,
                },
            };
            if let Err(failure) = restored {
                failures.push(format!("{}: {failure}", path.display()));
            }
        }
        ensure!(
            failures.is_empty(),
            "{error:#}; restoring release preparation failed: {}",
            failures.join(", ")
        );
        return Err(error);
    }
    Ok(format!(
        "Prepared {v}. Review the changelog and manifests before tagging."
    ))
}

fn git(io: &mut impl Commands, root: &Path, args: &[&str]) -> Result<String> {
    commands::capture(io, Command::new("git").args(args).current_dir(root))
}

// Match text-file reads with universal newline handling on every host.
fn read_text(files: &dyn ReadFileSystem, path: &Path) -> Result<String> {
    let text = files
        .read_text(path)
        .with_context(|| format!("reading {}", path.display()))?;
    Ok(universal_newlines(&text))
}

/// The `text` of the file `name` with the first `count` matches of `pattern`
/// replaced. Fewer would leave the file at another version.
fn replace(
    name: &str,
    text: &str,
    pattern: &str,
    replacement: &str,
    count: usize,
) -> Result<String> {
    let pattern = Regex::new(pattern)?;
    let found = pattern.find_iter(text).take(count).count();
    ensure!(
        found == count,
        "{name} has {found} of the {count} versions to update"
    );
    Ok(pattern.replacen(text, count, replacement).into_owned())
}

/// The manifest whose numeric `version` stands beside the full `vlieVersion`.
const EXTENSION: &str = "editors/vscode/package.json";

fn manifests(
    read: &impl Fn(&Path) -> Result<String>,
    skills: &[PathBuf],
    v: &Version,
) -> Result<Vec<(PathBuf, String)>> {
    let mut updated = Vec::new();
    for name in [
        EXTENSION,
        "editors/vscode/package-lock.json",
        "editors/vim/coc-vlie/package.json",
        "editors/vim/coc-vlie/package-lock.json",
        "editors/sublime/package.json",
        "grammars/package.json",
        "grammars/package-lock.json",
    ] {
        let path = PathBuf::from(name);
        let text = read(&path)?;
        let data: Value = serde_json::from_str(&text)?;
        let old = data["version"]
            .as_str()
            .context("missing manifest version")?;
        let value = if name.starts_with("editors/vscode/") {
            version::numeric(v)
        } else {
            v.to_string()
        };
        let mut text = replace(
            name,
            &text,
            &format!(r#"("version": "){}(")"#, regex::escape(old)),
            &format!("${{1}}{value}${{2}}"),
            1,
        )?;
        // A lock file repeats the version for its root package.
        if name.ends_with("package-lock.json") {
            ensure!(
                data["packages"][""]["version"].is_string(),
                "{name} declares no version of its root package"
            );
            text = replace(
                name,
                &text,
                r#"("packages": \{\s*"": \{[^{}]*?"version": ")[^"]+(")"#,
                &format!("${{1}}{value}${{2}}"),
                1,
            )?;
        }
        if name == EXTENSION {
            ensure!(
                data["vlieVersion"].is_string(),
                "{name} declares no vlieVersion"
            );
            text = replace(
                name,
                &text,
                r#"("vlieVersion": ")[^"]+(")"#,
                &format!("${{1}}{v}${{2}}"),
                1,
            )?;
            let description = data["description"]
                .as_str()
                .context("missing description")?;
            let base = description
                .split(" Vlie version ")
                .next()
                .unwrap_or_default();
            let old = serde_json::to_string(description)?;
            ensure!(text.contains(&old), "{name} escapes its description");
            text = text.replacen(
                &old,
                &serde_json::to_string(&format!("{base} Vlie version {v}."))?,
                1,
            );
        }
        updated.push((path, text));
    }
    for (name, pattern) in [
        (
            "Cargo.toml",
            r#"(\[workspace\.package\]\n[^\[]*?\bversion = ")[^"]+(")"#,
        ),
        (
            "editors/zed/extension.toml",
            r#"(?m)^(version = ")[^"]+(")"#,
        ),
        ("editors/zed/Cargo.toml", r#"(?m)^(version = ")[^"]+(")"#),
        (
            "editors/zed/Cargo.lock",
            r#"(name = "vlie-zed"\nversion = ")[^"]+(")"#,
        ),
        (
            "editors/neovim/lua/vlie/version.lua",
            r"(?m)^(return ')[^']+(')",
        ),
    ] {
        let path = PathBuf::from(name);
        let text = read(&path)?;
        let text = replace(name, &text, pattern, &format!("${{1}}{v}${{2}}"), 1)?;
        updated.push((path, text));
    }
    ensure!(!skills.is_empty(), "No skills/*/SKILL.md files found");
    for path in skills {
        let text = skill::update(path, &read(path)?, &v.to_string())?;
        updated.push((path.to_owned(), text));
    }
    Ok(updated)
}

/// The skill paths relative to the workspace containing the manifest files.
fn skill_paths(files: &dyn ReadFileSystem, root: &Path) -> Result<Vec<PathBuf>> {
    let mut skills = Vec::new();
    for entry in files
        .children(&root.join("skills"))
        .context("No skills/*/SKILL.md files found")?
    {
        let path = entry.join("SKILL.md");
        if files.file_len(&path).is_some() {
            skills.push(path.strip_prefix(root)?.to_owned());
        }
    }
    skills.sort();
    Ok(skills)
}

pub(super) fn check_workspace(root: &Path, v: &Version) -> Result<()> {
    let files = OsFiles;
    let skills = skill_paths(&files, root)?;
    check(|path| files.read_text(&root.join(path)), &skills, v)
}

/// Fails unless every file that carries the version has this one, and the
/// changelog has its notes. The reader accepts workspace-relative paths and
/// `skills` contains the discovered skill manifest paths.
///
/// # Errors
///
/// A required file is unreadable, malformed, missing the version, or stale.
pub fn check(
    read: impl Fn(&Path) -> std::io::Result<String>,
    skills: &[PathBuf],
    v: &Version,
) -> Result<()> {
    let read = |path: &Path| {
        let text = read(path).with_context(|| format!("reading {}", path.display()))?;
        Ok(universal_newlines(&text))
    };
    let mut stale = Vec::new();
    for (path, expected) in manifests(&read, skills, v)? {
        let text = read(&path)?;
        let name = path.display().to_string();
        if text != expected || (name.ends_with(".json") && !package_carries(&text, v)?) {
            stale.push(name);
        }
    }
    if !lock_carries(&read(Path::new("Cargo.lock"))?, v)? {
        stale.push("Cargo.lock".to_owned());
    }
    ensure!(
        stale.is_empty(),
        "these files don't carry the workspace version {v}: {}",
        stale.join(", ")
    );
    notes(&read(Path::new("CHANGELOG.md"))?, &v.to_string())?;
    Ok(())
}

/// Whether the root package of a lock file has the version of the file, and the
/// extension's manifest the full version.
fn package_carries(text: &str, v: &Version) -> Result<bool> {
    let data: Value = serde_json::from_str(text)?;
    let root = &data["packages"][""];
    let full = &data["vlieVersion"];
    Ok((root.is_null() || root["version"] == data["version"])
        && (full.is_null() || *full == v.to_string()))
}

/// Whether `Cargo.lock` has this version of every workspace crate. These are
/// its packages without a source, and all of them inherit the version.
fn lock_carries(text: &str, v: &Version) -> Result<bool> {
    let lock: toml::Table = toml::from_str(text).context("parsing Cargo.lock")?;
    let packages = lock.get("package").and_then(toml::Value::as_array);
    let mut crates = packages
        .into_iter()
        .flatten()
        .filter(|package| package.get("source").is_none())
        .peekable();
    ensure!(
        crates.peek().is_some(),
        "Cargo.lock names no crate of the workspace"
    );
    let version = v.to_string();
    Ok(crates.all(|package| {
        package.get("version").and_then(toml::Value::as_str) == Some(version.as_str())
    }))
}
