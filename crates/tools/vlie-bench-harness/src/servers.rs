// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Server descriptions: everything the comparison knows about a language
//! server, read from `crates/vlie-bench/servers/<id>.toml` (ADR-0486,
//! SPC-0831).
//!
//! No code path names a server (REQ-3970). A description says how the
//! server is installed and launched, what it is told, what it persists,
//! how its build is imported and which notifications mark each milestone,
//! and [`Description::validate`] refuses one whose license isn't on the
//! Open Source Initiative's list or whose download carries no SHA-256
//! (REQ-3975, REQ-3972).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::Value;

/// The file in the descriptions directory that pins the shared JDK rather
/// than describing a server.
pub const JDK_FILE: &str = "jdk.toml";

/// The SPDX identifiers on the Open Source Initiative's list a description
/// may name. A server under any other license isn't compared.
const OSI_LICENSES: &[&str] = &[
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "EPL-1.0",
    "EPL-2.0",
    "GPL-2.0-only",
    "GPL-2.0-only WITH Classpath-exception-2.0",
    "GPL-3.0-only",
    "LGPL-2.1-only",
    "LGPL-3.0-only",
    "MIT",
    "MPL-2.0",
];

/// The six milestones a run times from spawn (REQ-3933).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Milestone {
    /// The answer to `initialize`.
    Initialize,
    /// The first answer that needs only the syntax tree.
    Syntax,
    /// The first answer that needs name resolution.
    Semantic,
    /// The first diagnostics.
    Diagnostics,
    /// The workspace is indexed.
    Indexed,
    /// The server has nothing left to do.
    Settled,
}

/// One server's description.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Description {
    /// The file stem, such as `jdtls`.
    #[serde(skip)]
    pub id: String,
    /// The server's name, such as `Eclipse JDT LS`.
    pub name: String,
    /// The version the comparison pins.
    pub version: String,
    /// The server's SPDX license identifier.
    pub license: String,
    /// Where the server comes from and how it is built.
    pub install: Install,
    /// Whether the server runs on the JVM, and so on the shared JDK with
    /// the shared heap and collector (REQ-3940).
    pub jvm: bool,
    /// The command line and environment.
    pub launch: Launch,
    /// How the client talks to the server.
    pub transport: Transport,
    /// What the server is told.
    pub settings: Settings,
    /// What the server persists between runs.
    pub state: State,
    /// How the build is imported (REQ-3939).
    pub import: Import,
    /// For each milestone, the notifications that must have arrived
    /// (REQ-3934).
    #[serde(default)]
    pub readiness: BTreeMap<Milestone, Vec<Matcher>>,
    /// The server's stated diagnostic scheduling, quoted with its source.
    pub diagnostics_delay: String,
}

/// Where a server comes from, how it is built and what starts it.
#[derive(Clone, Debug, Deserialize)]
#[serde(try_from = "InstallTable")]
pub struct Install {
    /// The download, or the checkout for a server built in place.
    pub source: Source,
    /// Commands run in the installation after unpacking, each an argument
    /// list, with the shared JDK as `JAVA_HOME`.
    pub build: Vec<Vec<String>>,
    /// The file that starts the server, relative to the installation; its
    /// last component may hold `*`, which must match one file.
    pub entry: String,
}

/// The `[install]` table as written, with the keys of every kind.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InstallTable {
    kind: Kind,
    commit: Option<String>,
    url: Option<String>,
    sha256: Option<String>,
    strip: Option<u32>,
    #[serde(default)]
    build: Vec<Vec<String>>,
    entry: String,
}

/// The `kind` of an `[install]` table.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Archive,
    Vsix,
    Git,
    Workspace,
}

impl TryFrom<InstallTable> for Install {
    type Error = String;

    /// Refuse a key the table's kind has no use for: one that is ignored
    /// leaves a reader believing it holds.
    fn try_from(table: InstallTable) -> Result<Self, String> {
        let kind = table.kind;
        let given = [
            ("commit", table.commit.is_some(), kind == Kind::Git),
            ("url", table.url.is_some(), kind != Kind::Workspace),
            ("sha256", table.sha256.is_some(), kind != Kind::Workspace),
            ("strip", table.strip.is_some(), kind != Kind::Workspace),
        ];
        if let Some((key, ..)) = given.iter().find(|(_, given, taken)| *given && !taken) {
            return Err(format!("an install of kind {kind:?} takes no `{key}`"));
        }
        let missing = |key: &str| format!("an install of kind {kind:?} needs `{key}`");
        let download = || {
            Ok::<_, String>(Download {
                url: table.url.ok_or_else(|| missing("url"))?,
                sha256: table.sha256,
                strip: table.strip.unwrap_or_default(),
            })
        };
        let source = match kind {
            Kind::Archive => Source::Archive(download()?),
            Kind::Vsix => Source::Vsix(download()?),
            Kind::Git => Source::Git {
                commit: table.commit.ok_or_else(|| missing("commit"))?,
                download: download()?,
            },
            Kind::Workspace => Source::Workspace,
        };
        Ok(Self {
            source,
            build: table.build,
            entry: table.entry,
        })
    }
}

/// Where an installation's files come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A `.tar.gz` or `.zip` release archive.
    Archive(Download),
    /// A VSIX package, which is a zip archive.
    Vsix(Download),
    /// A source archive of one Git commit, built by `build`.
    Git {
        /// The full commit hash the archive holds.
        commit: String,
        download: Download,
    },
    /// The Vlie checkout itself, built by `build` and never downloaded.
    Workspace,
}

/// A file to download and unpack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Download {
    pub url: String,
    /// The SHA-256 of the file, in lowercase hex. A download without one is
    /// refused by [`Description::validate`].
    pub sha256: Option<String>,
    /// How many leading directories to drop when unpacking.
    pub strip: u32,
}

impl Source {
    /// The download, for every source but the checkout.
    pub fn download(&self) -> Option<&Download> {
        match self {
            Source::Archive(download) | Source::Vsix(download) => Some(download),
            Source::Git { download, .. } => Some(download),
            Source::Workspace => None,
        }
    }
}

/// The command line and environment, with placeholders.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Launch {
    /// The program, then its arguments.
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

/// How the client reaches the server.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Transport {
    /// The server's standard input and output.
    Stdio,
    /// A TCP socket on a port the client picks, passed by `port_arg`, which
    /// is appended to the launch arguments and holds `{port}`.
    Socket { port_arg: String },
}

/// What the server is told.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// The `initializationOptions` of `initialize`.
    #[serde(default)]
    pub initialization_options: Value,
    /// The answers to `workspace/configuration`, by section.
    #[serde(default)]
    pub configuration: Value,
}

/// What the server persists between runs.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    /// Whether anything survives the process; a server that persists
    /// nothing gets its warm series in the same process (REQ-3937).
    pub persists: bool,
    /// The paths a cold run deletes, with placeholders (REQ-3935).
    #[serde(default)]
    pub paths: Vec<String>,
}

/// How a server's build is imported (REQ-3939).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Import {
    /// The server imports the build itself, at startup.
    #[serde(rename = "self")]
    SelfImport,
    /// A command prepares the model before the server starts.
    Model { command: Vec<String> },
}

/// A notification a milestone waits for: its method and, optionally, a
/// value at a JSON pointer into its `params`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Matcher {
    pub method: String,
    /// A JSON pointer into `params`, such as `/value/kind`. Without
    /// `equals`, the pointer only has to resolve.
    pub pointer: Option<String>,
    pub equals: Option<Value>,
}

impl Matcher {
    /// Whether `message`, a whole JSON-RPC message, is the notification or
    /// server request this matcher names.
    pub fn matches(&self, message: &Value) -> bool {
        if message.get("method").and_then(Value::as_str) != Some(self.method.as_str()) {
            return false;
        }
        let params = message.get("params").unwrap_or(&Value::Null);
        let at = match &self.pointer {
            Some(pointer) => match params.pointer(pointer) {
                Some(at) => at,
                None => return false,
            },
            None => params,
        };
        self.equals.as_ref().is_none_or(|equals| at == equals)
    }
}

/// The values a launch line's placeholders stand for.
#[derive(Clone, Debug)]
pub struct LaunchContext {
    /// `{install}`: the installation directory.
    pub install: PathBuf,
    /// `{jdk}`: the shared JDK's home, for a JVM server.
    pub jdk: Option<PathBuf>,
    /// `{heap}`: the maximum heap, such as `8g`.
    pub heap: String,
    /// `{collector}`: the collector flag, such as `-XX:+UseG1GC`.
    pub collector: String,
    /// `{state}`: the directory a run gives the server for its own state.
    pub state: PathBuf,
    /// `{project}`: the project's scratch clone.
    pub project: PathBuf,
    /// `{port}`: the socket port, for a socket transport.
    pub port: Option<u16>,
}

impl LaunchContext {
    /// `text` with every placeholder this context has a value for replaced.
    /// `{jdk}` and `{port}` without a value stay as they are, so a launch
    /// that needs one fails naming it.
    fn expand(&self, text: &str, entry: Option<&Path>) -> String {
        let mut out = text
            .replace("{install}", &self.install.to_string_lossy())
            .replace("{heap}", &self.heap)
            .replace("{collector}", &self.collector)
            .replace("{state}", &self.state.to_string_lossy())
            .replace("{project}", &self.project.to_string_lossy())
            .replace("{home}", &home().to_string_lossy())
            .replace("{os}", os());
        if let Some(jdk) = &self.jdk {
            out = out.replace("{jdk}", &jdk.to_string_lossy());
        }
        if let Some(port) = self.port {
            out = out.replace("{port}", &port.to_string());
        }
        if let Some(entry) = entry {
            out = out.replace("{entry}", &entry.to_string_lossy());
        }
        out
    }
}

/// `{home}`: the user's home directory.
fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(std::env::temp_dir, PathBuf::from)
}

/// `{os}`: the operating system as Eclipse names its configurations,
/// `mac`, `linux` or `win`.
fn os() -> &'static str {
    match std::env::consts::OS {
        "macos" => "mac",
        "windows" => "win",
        _ => "linux",
    }
}

impl Description {
    /// Parse the description `text`, giving it the identifier `id`.
    pub fn parse(id: &str, text: &str) -> Result<Self> {
        let mut description: Description = toml::from_str(text)?;
        description.id = id.to_string();
        Ok(description)
    }

    /// Refuse a description the comparison mustn't run: a license off the
    /// Open Source Initiative's list (REQ-3975), a download with no
    /// SHA-256 or a malformed one (REQ-3972), or a JVM server whose launch
    /// ignores the shared JDK, heap or collector (REQ-3940, REQ-3974).
    pub fn validate(&self) -> Result<()> {
        let id = &self.id;
        if self.name.trim().is_empty() || self.version.trim().is_empty() {
            bail!("{id}: a description names its server and pinned version");
        }
        // It names the directory the installation is unpacked in.
        if self.version.bytes().all(|b| b == b'.') {
            bail!("{id}: version `{}` can't name a directory", self.version);
        }
        if !OSI_LICENSES.contains(&self.license.as_str()) {
            bail!(
                "{id}: license `{}` isn't an SPDX identifier on the Open Source Initiative's \
                 list this comparison accepts ({})",
                self.license,
                OSI_LICENSES.join(", ")
            );
        }
        if let Some(download) = self.install.source.download() {
            validate_download(id, download)?;
        }
        if let Source::Git { commit, download } = &self.install.source {
            if !is_hex(commit, 40) {
                bail!("{id}: a Git install names its full 40-character commit, not `{commit}`");
            }
            if !download.url.contains(commit.as_str()) {
                bail!(
                    "{id}: the install downloads {}, which doesn't name its commit {commit}",
                    download.url
                );
            }
        }
        if self.install.entry.trim().is_empty() {
            bail!("{id}: the install names the entry point inside the installation");
        }
        if self.launch.args.is_empty() {
            bail!("{id}: the launch has no program");
        }
        if self.jvm {
            let line = self.launch.args.join(" ");
            for needed in ["{jdk}", "{heap}", "{collector}"] {
                if !line.contains(needed) {
                    bail!(
                        "{id}: a JVM server's launch must use {needed}, so it runs on the \
                         shared JDK, heap and collector"
                    );
                }
            }
        }
        if let Transport::Socket { port_arg } = &self.transport
            && !port_arg.contains("{port}")
        {
            bail!("{id}: a socket transport's port argument must hold {{port}}");
        }
        for (milestone, matchers) in &self.readiness {
            for matcher in matchers {
                if matcher
                    .pointer
                    .as_ref()
                    .is_some_and(|p| !p.starts_with('/'))
                {
                    bail!(
                        "{id}: {milestone:?} pointer `{}` isn't a JSON pointer",
                        matcher.pointer.as_deref().unwrap_or_default()
                    );
                }
            }
        }
        if self.diagnostics_delay.trim().is_empty() {
            bail!("{id}: a description quotes the server's diagnostic scheduling");
        }
        // State anywhere else, such as a cache in the user's home, is shared
        // with every other process on the machine: a cold run would delete it
        // under them, and they would warm it during a cold run (REQ-3986).
        if let Some(path) = self.state.paths.iter().find(|p| !in_the_run(p)) {
            bail!(
                "{id}: state path `{path}` lies outside the run's `{{state}}` and the \
                 project's `{{project}}`, so other processes share it"
            );
        }
        Ok(())
    }

    /// The server's command line under `ctx`, with its environment, and the
    /// port argument for a socket transport.
    pub fn command(&self, ctx: &LaunchContext) -> Command {
        // An entry that doesn't resolve stays a pattern, so the spawn fails
        // naming the path it looked for.
        let entry = Some(
            self.entry(&ctx.install)
                .unwrap_or_else(|_| ctx.install.join(&self.install.entry)),
        );
        let mut args: Vec<String> = self
            .launch
            .args
            .iter()
            .map(|arg| ctx.expand(arg, entry.as_deref()))
            .collect();
        if let Transport::Socket { port_arg } = &self.transport {
            args.push(ctx.expand(port_arg, entry.as_deref()));
        }
        // A placeholder such as `{collector}` set to nothing drops its
        // argument rather than passing an empty one.
        args.retain(|arg| !arg.is_empty());
        let program = args.first().cloned().unwrap_or_default();
        let mut command = Command::new(program);
        command.args(args.iter().skip(1)).current_dir(&ctx.project);
        for (name, value) in &self.launch.env {
            command.env(name, ctx.expand(value, entry.as_deref()));
        }
        command
    }

    /// What of the installation at `install` a session reads, and so what
    /// the run reads into the page cache before it: the whole installation,
    /// or for a server built from this checkout only its entry, because the
    /// checkout's build output holds every other build too.
    pub fn installed_files(&self, install: &Path) -> PathBuf {
        match self.install.source {
            Source::Workspace => self
                .entry(install)
                .unwrap_or_else(|_| install.join(&self.install.entry)),
            _ => install.to_path_buf(),
        }
    }

    /// The paths a cold run deletes, under `ctx`. A path of the form
    /// `<dir>/**/<name>` stands for every file or directory named `<name>`
    /// under `<dir>`, such as the project metadata a server writes into
    /// each module of the build it imports.
    pub fn state_paths(&self, ctx: &LaunchContext) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        for path in &self.state.paths {
            let expanded = ctx.expand(path, None);
            match expanded.split_once("/**/") {
                Some((dir, name)) => paths.extend(named_under(Path::new(dir), name)),
                None => paths.push(PathBuf::from(expanded)),
            }
        }
        paths
    }

    /// The command that prepares the model, under `ctx`, for a `model`
    /// import.
    pub fn import_command(&self, ctx: &LaunchContext) -> Option<Command> {
        let Import::Model { command } = &self.import else {
            return None;
        };
        let args: Vec<String> = command.iter().map(|arg| ctx.expand(arg, None)).collect();
        let (program, rest) = args.split_first()?;
        let mut command = Command::new(program);
        command.args(rest).current_dir(&ctx.project);
        Some(command)
    }

    /// The answer to a `workspace/configuration` request, the whole message
    /// or its `params`: for each item, the value its section names in the
    /// description's `configuration`, the whole configuration for an item
    /// with no section, and `null` for a section the description lacks.
    pub fn configuration(&self, request: &Value) -> Value {
        let params = request.get("params").unwrap_or(request);
        let items = params
            .get("items")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        Value::Array(
            items
                .iter()
                .map(|item| match item.get("section").and_then(Value::as_str) {
                    Some(section) => section_value(&self.settings.configuration, section),
                    None => self.settings.configuration.clone(),
                })
                .collect(),
        )
    }

    /// The installed entry point inside `install`, with a `*` in its last
    /// component matched against the directory.
    pub fn entry(&self, install: &Path) -> Result<PathBuf> {
        let pattern = install.join(&self.install.entry);
        let name = pattern
            .file_name()
            .and_then(|name| name.to_str())
            .with_context(|| format!("{}: the entry has no file name", self.id))?;
        if !name.contains('*') {
            if !pattern.is_file() {
                bail!("{}: there is no {}", self.id, pattern.display());
            }
            return Ok(pattern);
        }
        let dir = pattern.parent().unwrap_or(install);
        let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
            .with_context(|| format!("reading {}", dir.display()))?
            .filter_map(|entry| entry.ok())
            .filter(|entry| wildcard(name, &entry.file_name().to_string_lossy()))
            .map(|entry| entry.path())
            .collect();
        match found.len() {
            1 => Ok(found.remove(0)),
            0 => bail!("{}: nothing in {} matches {name}", self.id, dir.display()),
            _ => bail!(
                "{}: {} files in {} match {name}, and the entry must name one",
                self.id,
                found.len(),
                dir.display()
            ),
        }
    }
}

/// Whether the state path `path` stays under the run's `{state}` or the
/// project's `{project}`, whichever it starts with.
fn in_the_run(path: &str) -> bool {
    let below = ["{state}", "{project}"]
        .iter()
        .find_map(|dir| path.strip_prefix(dir));
    below.is_some_and(|below| {
        (below.is_empty() || below.starts_with('/')) && !below.split('/').any(|part| part == "..")
    })
}

/// The value at `section` in `configuration`: the key itself, or the path
/// its dots spell, or `null`.
fn section_value(configuration: &Value, section: &str) -> Value {
    if let Some(value) = configuration.get(section) {
        return value.clone();
    }
    section
        .split('.')
        .try_fold(configuration, |value, key| value.get(key))
        .cloned()
        .unwrap_or(Value::Null)
}

/// Whether `name` matches `pattern`, where `*` matches any run of
/// characters.
fn wildcard(pattern: &str, name: &str) -> bool {
    let mut parts = pattern.split('*');
    let Some(first) = parts.next() else {
        return pattern == name;
    };
    let Some(mut rest) = name.strip_prefix(first) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        return rest.is_empty();
    };
    for part in middle {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

/// Refuse a download with no SHA-256, a malformed one, or no URL.
pub fn validate_download(id: &str, download: &Download) -> Result<()> {
    if download.url.trim().is_empty() {
        bail!("{id}: the install has no URL");
    }
    match &download.sha256 {
        None => bail!("{id}: the install of {} has no SHA-256", download.url),
        Some(sha) if !is_hex(sha, 64) => {
            bail!("{id}: the SHA-256 `{sha}` isn't 64 lowercase hexadecimal digits")
        }
        Some(_) => Ok(()),
    }
}

/// Whether `text` is `len` lowercase hexadecimal digits.
fn is_hex(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Every file or directory named `name` under `dir`, not descending into
/// one it found.
fn named_under(dir: &Path, name: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut walk = walkdir::WalkDir::new(dir).into_iter();
    while let Some(entry) = walk.next() {
        let Ok(entry) = entry else { continue };
        if entry.depth() > 0 && entry.file_name() == name {
            if entry.file_type().is_dir() {
                walk.skip_current_dir();
            }
            found.push(entry.into_path());
        }
    }
    found
}

/// LSP client capabilities sent during `initialize` by the server comparison harness.
pub const CLIENT_CAPABILITIES: &str = include_str!("../servers/client-capabilities.json");

/// `crates/tools/vlie-bench-harness/servers` under the repository `root`.
pub fn servers_dir(root: &Path) -> PathBuf {
    root.join("crates/tools/vlie-bench-harness/servers")
}

/// Every description in `dir`, validated and sorted by identifier.
pub fn load_all(dir: &Path) -> Result<Vec<Description>> {
    let mut descriptions = Vec::new();
    for entry in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("toml")
            || path.file_name().and_then(|n| n.to_str()) == Some(JDK_FILE)
        {
            continue;
        }
        let id = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .with_context(|| format!("{} has no UTF-8 name", path.display()))?;
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let description =
            Description::parse(id, &text).with_context(|| format!("parsing {}", path.display()))?;
        description.validate()?;
        descriptions.push(description);
    }
    descriptions.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(descriptions)
}

#[cfg(any(test, feature = "test-utils"))]
const MINIMAL: &str = include_str!(
    "../../../../tests/crates/vlie-bench-harness-tests/tests/fixtures/minimal_server.toml"
);

/// Minimal valid server [`Description`] fixture for unit tests.
#[cfg(any(test, feature = "test-utils"))]
pub fn minimal_description() -> Description {
    Description::parse("example", MINIMAL).expect("minimal server description parses")
}
