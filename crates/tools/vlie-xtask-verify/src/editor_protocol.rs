// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask check-editor-protocol`: require an editor protocol bump for
//! changes to its Rust wire surface.

pub mod ranges;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Seek as _, Write as _};
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::sync::LazyLock;

use anyhow::{Context, Result, anyhow, bail};
use regex::{Captures, Regex};

use ranges::{LEGACY_LSP, LEGACY_PROTOCOL, LSP_ROOTS, PROTOCOL, RANGES};

use vlie_xtask_core::filesystem::{
    OsFiles,
    effects::{EntryKind, FileSystem},
};
use vlie_xtask_core::universal_newlines;
use vlie_xtask_core::workspace::workspace_root;

static VERSION: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"pub const EDITOR_PROTOCOL: u32 = (\d+);"));
static CUSTOM: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"Lsp(?:Request|Notification)Method::Custom\(\s*(?:[^_\s)]|_\w)"));
static METHOD: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#"Lsp(?:Request|Notification)Method::Custom\(\s*("[^"\n]+")"#));
static METHOD_IMPL: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r#"(?s)\bimpl\s+(?:Request|Notification)\s+for\s+(\w+)\s*\{[^}]*?\bconst METHOD:[^=]+?=\s*Lsp(?:Request|Notification)Method::Custom\(\s*("[^"\n]+")"#,
    )
});
static METHOD_REF_OR_STRING: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#""(?:\\.|[^"\\])*"|(?:\b\w+::)*(\w+)::METHOD\.as_str\(\)"#));
static STRING_CONST: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#"(?m)^pub const (\w+): &str = ("[^"\n]+");"#));
static IDENT_OR_STRING: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#"\b[A-Z][A-Z_0-9]*\b|"(?:\\.|[^"\\])*""#));
static COMMAND_NAME: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?m)^\s*name: ([^,\n]+),"));
static OWNER_ALIAS_OR_STRING: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r#""(?:\\.|[^"\\])*"|crate::actions::EXPLAIN_KIND|crate::workspace::(?:settings::)?SETTINGS|crate::commands::options\(\)\.commands|pubfnoptions\(|serde::(?:Serialize|Deserialize)|vlie_common::ContentHash"#,
    )
});
static RUNTIME_OWNER_OR_STRING: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r#""(?:\\.|[^"\\])*"|vlie_common::(?:memory|phase_spans)::|usecrate::diagnostics::Shown;|Shown::of\("#,
    )
});
static COMMENT_LINE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?m)^\s*//[^\n]*"));
static SPACE_OR_STRING: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#"\s+|"(?:\\.|[^"\\])*"|\bpub\((?:crate|super|self)\)"#));
static DECLARATION: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^pub(?:\([^)]*\))? (?:struct|enum) "));

/// A comment, or a string or character literal. A `'` that starts a lifetime
/// has no other one a character later. Raw strings have up to three `#`.
static NO_CODE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?s)//[^\n]*|/\*.*?\*/",
        r####"|r"[^"]*"|r#".*?"#|r##".*?"##|r###".*?"###"####,
        r#"|"(?:\\.|[^"\\])*"|'(?:\\[^\n][^'\n]*|[^\\'\n])'"#,
    ))
});
fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("a constant pattern compiles")
}

/// Arguments for `cargo xtask check-editor-protocol`.
#[derive(clap::Args)]
pub struct CheckEditorProtocolArgs {
    /// Git revision before the change.
    #[arg(long)]
    base: String,
}

/// Source text by repository-relative path, with `/` separators.
pub type Sources = BTreeMap<String, String>;

#[derive(PartialEq, Eq)]
pub enum Surface {
    /// A file that declares a custom method outside the listed ranges.
    Whole(Vec<String>),
    /// The listed ranges of a file, `None` where the start marker is absent.
    Ranges(Vec<Option<String>>),
    Methods(Vec<(String, String)>),
}

/// Checks that changes to the editor wire protocol bump its version.
///
/// # Errors
/// Reports Git, workspace, or source-read failures.
pub fn run(args: &CheckEditorProtocolArgs) -> Result<ExitCode> {
    let root = workspace_root()?;
    let (base, current) = source_snapshots_with(
        &root,
        &args.base,
        &OsFiles,
        |args| vlie_xtask_core::workspace::git(&root, args.iter().copied()),
        |requests| git_batch(&root, requests),
    )?;
    Ok(match check(&base, &current) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "{error}");
            ExitCode::FAILURE
        }
    })
}

/// Drops comment-only lines and formatting, keeping string contents.
fn normalize(source: &str) -> String {
    let code = COMMENT_LINE.replace_all(source, "");
    SPACE_OR_STRING
        .replace_all(&code, |token: &Captures| {
            if token[0].starts_with('"') {
                token[0].to_owned()
            } else if token[0].starts_with("pub(") {
                "pub".to_owned()
            } else {
                String::new()
            }
        })
        .into_owned()
}

fn unversioned(source: &str) -> String {
    normalize(&VERSION.replace_all(source, ""))
}

/// A conditional item whose configuration cannot be enabled in the shipped
/// build. Whitespace is immaterial, but strings inside source literals are
/// excluded by the caller's masked code.
fn test_only_attribute(line: &str, code: &str) -> bool {
    if !code.trim_start().starts_with("#[cfg(") {
        return false;
    }
    let compact: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    matches!(
        compact.as_str(),
        "#[cfg(test)]"
            | "#[cfg(feature=\"test-utils\")]"
            | "#[cfg(any(test,feature=\"test-utils\"))]"
            | "#[cfg(any(feature=\"test-utils\",test))]"
    )
}

/// The code outside items that only test builds compile. Preserve the code
/// following a gated item, including one in a trait or another module.
pub fn production(source: &str) -> String {
    let code = NO_CODE.replace_all(source, |found: &Captures| {
        let blank = |c| if c == '\n' { c } else { ' ' };
        found[0].chars().map(blank).collect::<String>()
    });
    let mut kept = String::with_capacity(source.len());
    let mut lines = source.split_inclusive('\n').zip(code.split_inclusive('\n'));
    while let Some((line, code)) = lines.next() {
        if !test_only_attribute(line, code) {
            kept.push_str(line);
            continue;
        }
        let mut open = 0_i32;
        for (_, line) in lines.by_ref() {
            for c in line.chars() {
                open += i32::from(matches!(c, '{' | '(' | '['))
                    - i32::from(matches!(c, '}' | ')' | ']'));
            }
            let line = line.trim_end();
            if open == 0 && line.ends_with([';', '}', ',']) {
                break;
            }
        }
    }
    kept
}

/// Whether `path` holds only a test module, whose methods no client sees:
/// `tests.rs`, `*_tests.rs` or a file under `tests/`.
fn test_module(path: &str) -> bool {
    path.split('/').any(|part| {
        matches!(part, "tests" | "tests.rs" | "wire_tests") || part.ends_with("_tests.rs")
    })
}

pub fn range(source: &str, start: &str, end: &str) -> Option<String> {
    let mut index = source.find(start)?;
    let after = index + start.len();
    let stop = source[after..]
        .find(end)
        .map_or(source.len(), |at| after + at);
    if DECLARATION.is_match(start) {
        // The declaration's adjacent derives and serde attributes describe
        // its wire shape as much as the fields do.
        index = source[..index].rfind("\n\n").map_or(0, |at| at + 2);
    }
    Some(unversioned(&source[index..stop]))
}

/// A catalog can spell its method names as literals or as local string
/// constants shared with other handlers. Compare the values advertised on
/// the wire in either representation, retaining the rest of the source.
fn protocol_catalog(files: &Sources, source: &str) -> String {
    let mut methods = BTreeMap::<String, BTreeSet<String>>::new();
    for (_, text) in files.iter().filter(|(path, _)| !test_module(path)) {
        // The name is scoped by its type declaration; a conflicting short
        // name is unresolved rather than selecting one of the declarations.
        for found in METHOD_IMPL.captures_iter(&production(text)) {
            let (_, [name, method]) = found.extract();
            methods
                .entry(name.to_owned())
                .or_default()
                .insert(method.to_owned());
        }
    }
    let resolved = METHOD_REF_OR_STRING.replace_all(source, |found: &Captures| {
        found
            .get(1)
            .and_then(|name| methods.get(name.as_str()))
            .filter(|names| names.len() == 1)
            .and_then(|names| names.first())
            .map_or_else(|| found[0].to_owned(), String::clone)
    });
    let names: BTreeMap<&str, &str> = STRING_CONST
        .captures_iter(&resolved)
        .map(|found| {
            let (_, [name, value]) = found.extract();
            (name, value)
        })
        .collect();
    IDENT_OR_STRING
        .replace_all(&resolved, |found: &Captures| {
            names
                .get(&found[0])
                .copied()
                .unwrap_or(&found[0])
                .to_owned()
        })
        .into_owned()
}

/// Internal names whose owners moved while the wire values stayed the same.
/// Their declarations and encoders are still compared by the listed ranges.
fn canonical_wire_range(owner: &str, value: String) -> String {
    let replaced = OWNER_ALIAS_OR_STRING.replace_all(&value, |found: &Captures| {
        match (&found[0], owner) {
            ("crate::actions::EXPLAIN_KIND", PROTOCOL) => {
                "crate::registration_features::EXPLAIN_KIND"
            }
            ("crate::workspace::settings::SETTINGS" | "crate::workspace::SETTINGS", PROTOCOL) => {
                "crate::settings::SETTINGS"
            }
            ("crate::commands::options().commands", PROTOCOL) => {
                "execute_command_options().commands"
            }
            ("pubfnoptions(", "crates/app/vlie-lsp-protocol/src/registration_features.rs") => {
                "pubfnactions_options("
            }
            ("serde::Serialize", _) => "Serialize",
            ("serde::Deserialize", _) => "Deserialize",
            ("vlie_common::ContentHash", _) => "vlie_core::ContentHash",
            (other, _) => other,
        }
        .to_owned()
    });
    match replaced {
        std::borrow::Cow::Borrowed(_) => value,
        std::borrow::Cow::Owned(replaced) => replaced,
    }
}

fn canonical_custom_source(source: &str, migration: bool) -> String {
    let value = unversioned(source);
    if migration {
        RUNTIME_OWNER_OR_STRING
            .replace_all(&value, |found: &Captures| match &found[0] {
                "usecrate::diagnostics::Shown;" => String::new(),
                "Shown::of(" => "crate::server::shown_of(".to_owned(),
                other => other.strip_prefix("vlie_common::").map_or_else(
                    || other.to_owned(),
                    |module| format!("vlie_runtime::{module}"),
                ),
            })
            .into_owned()
    } else {
        value
    }
}

/// Compare the advertised command names even when the catalog and its
/// registry live in separate crates. Resolve the names from the declarations
/// rather than accepting a new catalog simply because the registry moved.
pub fn command_catalog(files: &Sources, legacy: bool) -> Option<Vec<String>> {
    let registry = files.get(if legacy {
        "crates/vlie-lsp/src/commands.rs"
    } else {
        "crates/app/vlie-lsp/src/commands.rs"
    });
    let declarations: Vec<_> = files
        .values()
        .flat_map(|source| STRING_CONST.captures_iter(source))
        .map(|found| {
            let (_, [name, value]) = found.extract();
            (name, value)
        })
        .collect();
    let name = |expression: &str| {
        let expression = expression.trim();
        if expression.starts_with('"') && expression.ends_with('"') {
            return Some(expression.to_owned());
        }
        let key = expression.rsplit("::").next()?;
        let mut values = declarations
            .iter()
            .filter(|(candidate, _)| *candidate == key)
            .map(|(_, value)| *value);
        let value = values.next()?;
        values.all(|other| other == value).then(|| value.to_owned())
    };
    let registry = registry.and_then(|source| {
        let (_, source) = source.split_once("static COMMANDS")?;
        let (source, _) = source.split_once("\n];")?;
        COMMAND_NAME
            .captures_iter(source)
            .map(|found| name(&found[1]))
            .collect::<Option<Vec<_>>>()
    });
    if legacy {
        return registry;
    }
    let source = files.get(PROTOCOL)?;
    let (_, source) = source.split_once("pub const COMMAND_NAMES")?;
    let (_, source) = source.split_once("= [")?;
    let (source, _) = source.split_once("];")?;
    let catalog: Vec<_> = source
        .split(',')
        .filter(|item| !item.trim().is_empty())
        .map(name)
        .collect::<Option<_>>()?;
    (registry.as_ref() == Some(&catalog)).then_some(catalog)
}

pub fn surface(files: &Sources, migration: bool) -> BTreeMap<String, Surface> {
    let mut result = BTreeMap::new();
    let mut methods = Vec::new();
    let legacy = files.contains_key(LEGACY_PROTOCOL) && !files.contains_key(PROTOCOL);
    for (path, source) in files.iter().filter(|(path, _)| !test_module(path)) {
        let source = &production(source);
        let logical = LSP_ROOTS
            .iter()
            .copied()
            .chain(std::iter::once(LEGACY_LSP))
            .find_map(|prefix| path.strip_prefix(prefix))
            .unwrap_or(path);
        methods.extend(
            METHOD
                .captures_iter(source)
                .map(|found| (logical.to_owned(), found[1].to_owned())),
        );
        let mut listed = false;
        for owner in RANGES
            .iter()
            .filter(|owner| path == if legacy { owner.legacy } else { owner.path })
        {
            listed = true;
            let catalog;
            let source = if owner.path == PROTOCOL {
                catalog = protocol_catalog(files, source);
                &catalog
            } else {
                source
            };
            let ranges = if migration && owner.path == PROTOCOL {
                // The command options builder and standard workspace capability
                // moved into the protocol module. Compare the custom catalog,
                // experimental payload and registry independently of that move.
                [
                    ("pub const CUSTOM_REQUESTS", "];"),
                    ("pub const SERVER_REQUESTS", "];"),
                    ("pub fn experimental()", "#[cfg(test)]"),
                ]
                .into_iter()
                .map(|(start, end)| {
                    range(source, start, end).map(|value| canonical_wire_range(owner.path, value))
                })
                .collect()
            } else {
                owner
                    .ranges
                    .iter()
                    .map(|markers| {
                        let (start, end) = if legacy {
                            markers.legacy
                        } else {
                            markers.current
                        };
                        range(source, start, end)
                            .map(|value| canonical_wire_range(owner.path, value))
                    })
                    .collect()
            };
            result.insert(owner.path.to_owned(), Surface::Ranges(ranges));
        }
        // Includes serde declarations and the wire-facing implementation.
        if !listed && CUSTOM.is_match(source) {
            let key = format!("custom method file {logical}");
            let entry = result
                .entry(key)
                .or_insert_with(|| Surface::Whole(Vec::new()));
            if let Surface::Whole(sources) = entry {
                sources.push(canonical_custom_source(source, migration));
                sources.sort();
            }
        }
    }
    methods.sort();
    result.insert(
        "custom method declarations".to_owned(),
        Surface::Methods(methods),
    );
    if migration {
        result.insert(
            "advertised command names".to_owned(),
            Surface::Ranges(
                command_catalog(files, legacy)
                    .map(|names| names.into_iter().map(Some).collect())
                    .unwrap_or_else(|| vec![None]),
            ),
        );
    }
    result
}

pub fn version(source: &str) -> Option<u64> {
    VERSION.captures(source)?[1].parse().ok()
}

///
/// # Errors
/// Reports a missing or decreasing version or a changed surface without
/// a bump.
pub fn check(base: &Sources, current: &Sources) -> Result<()> {
    let old = base
        .get(PROTOCOL)
        .or_else(|| base.get(LEGACY_PROTOCOL))
        .and_then(|source| version(source));
    let source = current
        .get(PROTOCOL)
        .ok_or_else(|| anyhow!("Missing {PROTOCOL}"))?;
    let new = version(source)
        .filter(|&new| new >= 1)
        .ok_or_else(|| anyhow!("Missing positive editor protocol version"))?;
    let Some(old) = old else {
        return Ok(()); // Introduction of the protocol.
    };
    if new < old {
        bail!("Editor protocol version decreased");
    }
    let migration = base.contains_key(LEGACY_PROTOCOL) && !base.contains_key(PROTOCOL);
    if migration
        && command_catalog(base, true).is_some()
        && command_catalog(current, false).is_none()
    {
        bail!("The advertised command names must match the dispatch registry");
    }
    let previous = surface(base, migration);
    let candidate = surface(current, migration);
    let changed: BTreeSet<&str> = previous
        .keys()
        .chain(candidate.keys())
        .filter(|path| previous.get(*path) != candidate.get(*path))
        .map(String::as_str)
        .collect();
    if !changed.is_empty() && new == old {
        let changed: Vec<&str> = changed.into_iter().collect();
        bail!(
            "Raise EDITOR_PROTOCOL for custom surface changes in:\n{}",
            changed.join("\n")
        );
    }
    Ok(())
}

/// The LSP sources and the listed service sources of the worktree at `root`.
///
/// # Errors
/// Reports an unreadable directory or source file.
pub fn files_now(root: &Path) -> Result<Sources> {
    files_now_with(root, &OsFiles)
}

/// Discovers the current protocol sources, ignoring symlinks.
fn files_now_with(root: &Path, fs: &impl FileSystem) -> Result<Sources> {
    let mut paths: Vec<String> = RANGES
        .iter()
        .map(|owner| owner.path.to_owned())
        .filter(|path| !LSP_ROOTS.iter().any(|prefix| path.starts_with(prefix)))
        .collect();
    let mut directories: Vec<String> = LSP_ROOTS
        .iter()
        .map(|root| root.trim_end_matches('/').to_owned())
        .collect();
    while let Some(directory) = directories.pop() {
        let listing = || format!("listing {directory}");
        for entry in fs.children(&root.join(&directory)).with_context(listing)? {
            let name = entry
                .file_name()
                .context("missing source name")?
                .to_string_lossy();
            let path = format!("{directory}/{name}");
            let kind = fs.entry_kind(&entry)?;
            if kind == EntryKind::Directory {
                directories.push(path);
            } else if kind == EntryKind::File && path.ends_with(".rs") {
                paths.push(path);
            }
        }
    }
    let mut sources = Sources::new();
    for path in paths {
        let file = root.join(&path);
        match fs.entry_kind(&file) {
            Ok(EntryKind::File) => {
                let source = fs
                    .read_text(&file)
                    .with_context(|| format!("reading {path}"))?;
                sources.insert(path, universal_newlines(&source));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).with_context(|| format!("reading {path}")),
        }
    }
    Ok(sources)
}

/// Acquires both snapshots used by a protocol comparison through explicit
/// filesystem and Git effects.
///
/// # Errors
/// Refuses unreadable current sources and invalid or incomplete Git tree or
/// blob batch responses.
pub fn source_snapshots_with(
    root: &Path,
    revision: &str,
    fs: &impl FileSystem,
    list: impl FnOnce(&[&str]) -> Result<Vec<u8>>,
    batch: impl FnOnce(&[u8]) -> Result<Vec<u8>>,
) -> Result<(Sources, Sources)> {
    let current = files_now_with(root, fs)?;
    let base = files_at_with(revision, list, batch)?;
    Ok((base, current))
}

/// The temporary input file lets Git write a large batch without blocking on
/// the input pipe; its requests contain only object IDs from `ls-tree`.
fn git_batch(root: &Path, requests: &[u8]) -> Result<Vec<u8>> {
    let mut input = tempfile::tempfile().context("creating a Git blob request")?;
    input.write_all(requests)?;
    input.rewind()?;
    let output = Command::new("git")
        .args(["cat-file", "--batch"])
        .current_dir(root)
        .stdin(input)
        .stderr(Stdio::inherit())
        .output()
        .context("reading editor protocol Git blobs")?;
    if !output.status.success() {
        bail!("git cat-file --batch failed: {}", output.status);
    }
    Ok(output.stdout)
}

fn files_at_with(
    revision: &str,
    list: impl FnOnce(&[&str]) -> Result<Vec<u8>>,
    batch: impl FnOnce(&[u8]) -> Result<Vec<u8>>,
) -> Result<Sources> {
    let mut args = vec!["ls-tree", "-r", "-z", revision];
    args.extend(LSP_ROOTS);
    args.push(LEGACY_LSP);
    for owner in RANGES {
        args.extend([owner.path, owner.legacy]);
    }
    let listing = list(&args)?;
    let mut requests = Vec::new();
    let mut paths = Vec::new();
    for entry in listing
        .split(|&byte| byte == 0)
        .filter(|entry| !entry.is_empty())
    {
        let tab = entry
            .iter()
            .position(|&byte| byte == b'\t')
            .context("invalid Git tree entry")?;
        let path = std::str::from_utf8(&entry[tab + 1..]).context("non-UTF-8 Git source path")?;
        if !path.ends_with(".rs") {
            continue;
        }
        let metadata = std::str::from_utf8(&entry[..tab]).context("invalid Git tree metadata")?;
        let mut fields = metadata.split_ascii_whitespace();
        let _mode = fields.next().context("Git tree entry has no mode")?;
        ensure_blob(fields.next(), path)?;
        let object = fields.next().context("Git tree entry has no object ID")?;
        writeln!(requests, "{object}")?;
        paths.push((path.to_owned(), object.to_owned()));
    }
    let output = batch(&requests)?;
    let mut bytes = output.as_slice();
    let mut sources = Sources::new();
    for (path, object) in paths {
        let end = bytes
            .iter()
            .position(|&byte| byte == b'\n')
            .with_context(|| format!("missing Git blob header for {path}"))?;
        let header = std::str::from_utf8(&bytes[..end]).context("invalid Git blob header")?;
        bytes = &bytes[end + 1..];
        let mut fields = header.split_ascii_whitespace();
        if fields.next() != Some(object.as_str()) {
            bail!("Git returned the wrong blob for {path}");
        }
        ensure_blob(fields.next(), &path)?;
        let size: usize = fields
            .next()
            .context("Git blob has no size")?
            .parse()
            .context("invalid Git blob size")?;
        let body = bytes
            .get(..size)
            .with_context(|| format!("truncated Git blob for {path}"))?;
        if bytes.get(size) != Some(&b'\n') {
            bail!("unterminated Git blob for {path}");
        }
        let source =
            std::str::from_utf8(body).with_context(|| format!("non-UTF-8 Git source {path}"))?;
        sources.insert(path, universal_newlines(source));
        bytes = &bytes[size + 1..];
    }
    if !bytes.is_empty() {
        bail!("Git returned unexpected extra editor protocol blobs");
    }
    Ok(sources)
}

fn ensure_blob(kind: Option<&str>, path: &str) -> Result<()> {
    if kind != Some("blob") {
        bail!("Git source {path} is not a blob");
    }
    Ok(())
}
