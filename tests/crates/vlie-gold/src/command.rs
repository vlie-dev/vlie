// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gold trials for command-line behavior in isolated working directories.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use libtest_mimic::{Failed, Trial};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    #[serde(default)]
    unix_only: bool,
    #[serde(default)]
    files: BTreeMap<PathBuf, String>,
    #[serde(default)]
    cases: Vec<Case>,
    #[serde(default)]
    scenarios: Vec<Vec<Case>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    args: Vec<String>,
    exit: i32,
    #[serde(default)]
    stdout: OutputExpectation,
    #[serde(default)]
    stderr: OutputExpectation,
    #[serde(default)]
    files: BTreeMap<PathBuf, String>,
    #[serde(default)]
    generated_files: BTreeMap<PathBuf, RepeatedText>,
    #[serde(default)]
    byte_files: BTreeMap<PathBuf, Vec<u8>>,
    #[serde(default)]
    template_files: BTreeMap<PathBuf, String>,
    #[serde(default)]
    executable_files: BTreeMap<PathBuf, String>,
    #[serde(default)]
    copy_config_files: BTreeMap<PathBuf, PathBuf>,
    #[serde(default)]
    remove_files: Vec<PathBuf>,
    #[serde(default)]
    json_files: BTreeMap<PathBuf, serde_json::Value>,
    #[serde(default)]
    git_before: Vec<Vec<String>>,
    #[serde(default)]
    hard_links: BTreeMap<PathBuf, PathBuf>,
    #[serde(default)]
    expected_files: BTreeMap<PathBuf, FileExpectation>,
    #[serde(default)]
    home_files: BTreeMap<PathBuf, String>,
    #[serde(default)]
    config_files: BTreeMap<PathBuf, String>,
    #[serde(default)]
    expected_home_files: BTreeMap<PathBuf, FileExpectation>,
    #[serde(default)]
    expected_config_files: BTreeMap<PathBuf, FileExpectation>,
    #[serde(default)]
    unchanged: bool,
    cwd: Option<PathBuf>,
    stdout_file: Option<PathBuf>,
    path: Option<PathMode>,
    stdin: Option<String>,
    stdin_bytes: Option<Vec<u8>>,
    #[serde(default)]
    env: BTreeMap<String, Option<String>>,
    #[serde(default)]
    files_exclude: Vec<String>,
    #[serde(default)]
    stderr_contains_stdout_json_fields: Vec<String>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum PathMode {
    Empty,
    Client,
}

mod expect;
use expect::{OutputExpectation, expanded_json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RepeatedText {
    #[serde(default)]
    prefix: String,
    repeat: String,
    count: usize,
    #[serde(default)]
    suffix: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileExpectation {
    #[serde(default)]
    absent: bool,
    content: Option<OutputExpectation>,
    // JSON null denotes an absent dotted TOML key.
    toml_fields: Option<BTreeMap<String, serde_json::Value>>,
    #[serde(default)]
    toml_present: Vec<String>,
    #[serde(default)]
    toml_empty: bool,
}

fn fixture_path(workspace: &Path, relative: &Path) -> Result<PathBuf, Failed> {
    if relative.as_os_str().is_empty()
        || !relative
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err(Failed::from(format!("invalid fixture path {relative:?}")));
    }
    let mut path = workspace.to_owned();
    for component in relative.components() {
        path.push(component.as_os_str());
        match std::fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(Failed::from(format!(
                    "fixture path traverses a symlink {path:?}"
                )));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(Failed::from(format!("{path:?}: {error}"))),
        }
    }
    Ok(path)
}

impl FileExpectation {
    fn verify(
        &self,
        path: &Path,
        expand: impl Fn(&str) -> String,
        workspace: Option<&Path>,
    ) -> Result<(), Failed> {
        if self.absent {
            return match std::fs::symlink_metadata(path) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                _ => Err(Failed::from(format!("expected absent file {path:?}"))),
            };
        }
        let bytes = std::fs::read(path).map_err(|error| format!("{path:?}: {error}"))?;
        if let Some(content) = &self.content {
            content.verify(&path.display().to_string(), &bytes, expand, workspace)?;
        }
        if self.toml_fields.is_some() || !self.toml_present.is_empty() || self.toml_empty {
            let text = std::str::from_utf8(&bytes).map_err(|error| error.to_string())?;
            let table: toml::Table = text
                .parse::<toml::Table>()
                .map_err(|error| error.to_string())?;
            if self.toml_empty && !table.is_empty() {
                return Err(Failed::from(format!("{path:?}: expected empty TOML table")));
            }
            let root = toml::Value::Table(table);
            let field = |key: &str| {
                key.split('.')
                    .try_fold(&root, |value, part| value.get(part))
            };
            for (key, expected) in self.toml_fields.iter().flatten() {
                let actual = field(key)
                    .map(serde_json::to_value)
                    .transpose()
                    .map_err(|error| error.to_string())?
                    .unwrap_or(serde_json::Value::Null);
                if &actual != expected {
                    return Err(Failed::from(format!(
                        "{path:?}: {key}: expected {expected}, got {actual}"
                    )));
                }
            }
            for key in &self.toml_present {
                if field(key).is_none() {
                    return Err(Failed::from(format!("{path:?}: missing TOML key {key}")));
                }
            }
        }
        Ok(())
    }
}

fn write_fixture_bytes(root: &Path, relative: &Path, bytes: &[u8]) -> Result<(), Failed> {
    let path = fixture_path(root, relative)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    std::fs::write(path, bytes).map_err(|error| error.to_string())?;
    Ok(())
}

fn write_files(root: &Path, files: &BTreeMap<PathBuf, String>) -> Result<(), Failed> {
    for (relative, text) in files {
        write_fixture_bytes(root, relative, text.as_bytes())?;
    }
    Ok(())
}

fn snapshot(root: &Path) -> Result<BTreeMap<PathBuf, Option<Vec<u8>>>, Failed> {
    fn walk(path: &Path, entries: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) -> std::io::Result<()> {
        for entry in std::fs::read_dir(path)? {
            let entry = entry?;
            let path = entry.path();
            let kind = entry.file_type()?;
            if kind.is_dir() {
                entries.insert(path.clone(), None);
                walk(&path, entries)?;
            } else if kind.is_file() {
                entries.insert(path.clone(), Some(std::fs::read(path)?));
            } else {
                return Err(std::io::Error::other(format!(
                    "unsupported snapshot entry {path:?}"
                )));
            }
        }
        Ok(())
    }
    let mut entries = BTreeMap::new();
    walk(root, &mut entries).map_err(|error| error.to_string())?;
    Ok(entries)
}

fn expand_version(text: &str) -> String {
    text.replace("${version}", env!("CARGO_PKG_VERSION"))
}

struct Sandbox {
    _directory: tempfile::TempDir,
    workspace: PathBuf,
    home: PathBuf,
    config: PathBuf,
    cache: PathBuf,
}

impl Sandbox {
    fn new(files: &BTreeMap<PathBuf, String>) -> Result<Self, Failed> {
        let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let root = directory
            .path()
            .canonicalize()
            .map_err(|error| error.to_string())?;
        let workspace = root.join("project");
        let home = root.join("home");
        let config = root.join("config");
        let cache = root.join("cache");
        for path in [&workspace, &home, &config, &cache] {
            std::fs::create_dir(path).map_err(|error| error.to_string())?;
        }
        write_files(&workspace, files)?;
        Ok(Self {
            _directory: directory,
            workspace,
            home,
            config,
            cache,
        })
    }

    fn expand(&self, text: &str) -> String {
        let mut expanded = expand_version(text)
            .replace("${workspace}", &self.workspace.to_string_lossy())
            .replace("${home}", &self.home.to_string_lossy())
            .replace("${config}", &self.config.to_string_lossy());
        for (marker, root) in [
            ("${workspace_path:", &self.workspace),
            ("${home_path:", &self.home),
            ("${config_path:", &self.config),
            ("${workspace_slash_path:", &self.workspace),
        ] {
            let mut cursor = 0;
            while let Some(offset) = expanded[cursor..].find(marker) {
                let start = cursor + offset;
                let Some(length) = expanded[start + marker.len()..].find('}') else {
                    break;
                };
                let end = start + marker.len() + length;
                let mut path = root.to_path_buf();
                for component in expanded[start + marker.len()..end].split('/') {
                    path.push(component);
                }
                let replacement = if marker == "${workspace_slash_path:" {
                    path.to_string_lossy().replace('\\', "/")
                } else {
                    path.to_string_lossy().into_owned()
                };
                expanded.replace_range(start..=end, &replacement);
                cursor = start + replacement.len();
            }
        }
        expanded
    }

    fn snapshot(&self) -> Result<BTreeMap<PathBuf, Option<Vec<u8>>>, Failed> {
        let mut entries = BTreeMap::new();
        for root in [&self.workspace, &self.home, &self.config] {
            entries.extend(snapshot(root)?);
        }
        Ok(entries)
    }

    fn command(&self, case: &Case, executable: &Path) -> Result<Command, Failed> {
        let cwd = case
            .cwd
            .as_ref()
            .map(|relative| fixture_path(&self.workspace, relative))
            .transpose()?
            .unwrap_or_else(|| self.workspace.clone());
        let mut command = Command::new(executable);
        for name in [
            "VLIE_DAEMON_ADDRESS",
            "VLIE_DAEMON_ADDR",
            "VLIE_PATH_MAP",
            "VLIE_DAEMON_TOKEN",
            "VLIE_DAEMON_TOKEN_FILE",
            "VLIE_DAEMON_DIR",
            "VLIE_DAEMON_ENABLED",
            "VLIE_LOG",
            "RUST_LOG",
            "VLIE_PHASES",
            "VLIE_TIMINGS",
            "VLIE_MEMORY",
            "VLIE_ALLOC_STATS",
            "NO_COLOR",
        ] {
            command.env_remove(name);
        }
        command
            .current_dir(cwd)
            .args(case.args.iter().map(|arg| self.expand(arg)))
            .env("VLIE_NO_DAEMON", "1")
            .env("VLIE_NO_RELEASE_CHECK", "1")
            .env("VLIE_STORE", "0")
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("XDG_CACHE_HOME", &self.cache)
            .env("XDG_CONFIG_HOME", &self.config)
            .env("APPDATA", &self.config)
            .stdin(Stdio::null());
        for (name, value) in &case.env {
            if value.is_none() {
                command.env_remove(name);
            }
        }
        for (name, value) in &case.env {
            if let Some(value) = value {
                command.env(name, self.expand(value));
            }
        }
        match case.path {
            Some(PathMode::Empty) => {
                command.env("PATH", "");
            }
            Some(PathMode::Client) => {
                command.env("PATH", executable.parent().expect("executable has parent"));
            }
            None => {}
        }
        Ok(command)
    }

    fn verify_file_exclusions(&self, excludes: &[String]) -> Result<(), Failed> {
        if excludes.is_empty() {
            return Ok(());
        }
        for (path, contents) in self.snapshot()? {
            if let Some(bytes) = contents {
                let text = String::from_utf8_lossy(&bytes);
                for forbidden in excludes {
                    if text.contains(&self.expand(forbidden)) {
                        return Err(Failed::from(format!(
                            "{path:?}: contains forbidden fixture text"
                        )));
                    }
                }
            }
        }
        Ok(())
    }

    fn setup_git(&self, case: &Case) -> Result<(), Failed> {
        if case.git_before.is_empty() {
            return Ok(());
        }
        let cwd = case
            .cwd
            .as_ref()
            .map(|relative| fixture_path(&self.workspace, relative))
            .transpose()?
            .unwrap_or_else(|| self.workspace.clone());
        for args in &case.git_before {
            let output = Command::new("git")
                .current_dir(&cwd)
                .args([
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "core.hooksPath=.no-hooks",
                    "-c",
                    "core.autocrlf=false",
                ])
                .args(args.iter().map(|arg| self.expand(arg)))
                .env("HOME", &self.home)
                .env("GIT_CONFIG_GLOBAL", self.home.join(".gitconfig"))
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_TERMINAL_PROMPT", "0")
                .env_remove("GIT_DIR")
                .env_remove("GIT_WORK_TREE")
                .env_remove("GIT_INDEX_FILE")
                .env_remove("GIT_CONFIG_COUNT")
                .env_remove("GIT_CONFIG_PARAMETERS")
                .output()
                .map_err(|error| format!("git fixture setup {args:?}: {error}"))?;
            if !output.status.success() {
                return Err(Failed::from(format!(
                    "git fixture setup {args:?}: {}",
                    String::from_utf8_lossy(&output.stderr)
                )));
            }
        }
        Ok(())
    }

    fn run(&self, case: &Case, executable: &Path) -> Result<(), Failed> {
        for relative in &case.remove_files {
            let path = fixture_path(&self.workspace, relative)?;
            std::fs::remove_file(path).map_err(|error| error.to_string())?;
        }
        write_files(&self.workspace, &case.files)?;
        for (relative, text) in &case.template_files {
            let text = self.expand(text);
            write_fixture_bytes(&self.workspace, relative, text.as_bytes())?;
        }
        for (relative, bytes) in &case.byte_files {
            write_fixture_bytes(&self.workspace, relative, bytes)?;
        }
        for (relative, script) in &case.executable_files {
            write_fixture_bytes(&self.workspace, relative, script.as_bytes())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let path = fixture_path(&self.workspace, relative)?;
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
                    .map_err(|error| error.to_string())?;
            }
        }
        for (relative, text) in &case.generated_files {
            let data = format!(
                "{}{}{}",
                text.prefix,
                text.repeat.repeat(text.count),
                text.suffix
            );
            write_fixture_bytes(&self.workspace, relative, data.as_bytes())?;
        }
        for (relative, value) in &case.json_files {
            let data = expanded_json(value, &|text| self.expand(text)).to_string();
            write_fixture_bytes(&self.workspace, relative, data.as_bytes())?;
        }
        write_files(&self.home, &case.home_files)?;
        write_files(&self.config, &case.config_files)?;
        for (destination, source) in &case.copy_config_files {
            let source = fixture_path(&self.config, source)?;
            let bytes = std::fs::read(source).map_err(|error| error.to_string())?;
            write_fixture_bytes(&self.workspace, destination, &bytes)?;
        }
        for (destination, source) in &case.hard_links {
            let source = fixture_path(&self.workspace, source)?;
            let destination = fixture_path(&self.workspace, destination)?;
            if let Some(parent) = destination.parent() {
                std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
            std::fs::hard_link(source, destination).map_err(|error| error.to_string())?;
        }
        self.setup_git(case)?;
        let before = case.unchanged.then(|| self.snapshot()).transpose()?;
        let mut command = self.command(case, executable)?;
        if case.stdin.is_some() && case.stdin_bytes.is_some() {
            return Err(Failed::from(
                "fixture cannot specify stdin and stdin_bytes together",
            ));
        }
        let input = case
            .stdin
            .as_ref()
            .map(String::as_bytes)
            .or(case.stdin_bytes.as_deref());
        let output = if let Some(input) = input {
            let mut child = command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|error| error.to_string())?;
            let mut stdin = child.stdin.take().expect("piped stdin");
            // Write while the parent drains both output pipes, even for large inputs.
            std::thread::scope(|scope| {
                let writer = scope.spawn(move || stdin.write_all(input));
                let output = child
                    .wait_with_output()
                    .map_err(|error| error.to_string())?;
                match writer.join().expect("stdin writer") {
                    Ok(()) => Ok(output),
                    Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => Ok(output),
                    Err(error) => Err(error.to_string()),
                }
            })?
        } else {
            command.output().map_err(|error| error.to_string())?
        };
        if output.status.code() != Some(case.exit) {
            return Err(Failed::from(format!(
                "{:?}: expected exit {}, got {}\n{}",
                case.args,
                case.exit,
                output.status,
                String::from_utf8_lossy(&output.stderr)
            )));
        }
        let expand = |text: &str| self.expand(text);
        case.stdout
            .verify("stdout", &output.stdout, expand, Some(&self.workspace))?;
        case.stderr
            .verify("stderr", &output.stderr, expand, Some(&self.workspace))?;
        if !case.stderr_contains_stdout_json_fields.is_empty() {
            let stdout = std::str::from_utf8(&output.stdout).map_err(|error| error.to_string())?;
            let stderr = std::str::from_utf8(&output.stderr).map_err(|error| error.to_string())?;
            let document = serde_json::Value::Array(
                stdout
                    .lines()
                    .map(serde_json::from_str)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|error| error.to_string())?,
            );
            for pointer in &case.stderr_contains_stdout_json_fields {
                let text = document
                    .pointer(pointer)
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| format!("missing stdout JSON text at {pointer:?}"))?;
                if text.is_empty() || !stderr.contains(text) {
                    return Err(Failed::from(format!(
                        "stderr lacks stdout JSON text at {pointer:?}: {text:?}"
                    )));
                }
            }
        }
        for (root, files) in [
            (&self.workspace, &case.expected_files),
            (&self.home, &case.expected_home_files),
            (&self.config, &case.expected_config_files),
        ] {
            for (relative, expectation) in files {
                expectation.verify(
                    &fixture_path(root, relative)?,
                    expand,
                    Some(&self.workspace),
                )?;
            }
        }
        self.verify_file_exclusions(&case.files_exclude)?;
        if let Some(before) = before
            && before != self.snapshot()?
        {
            return Err(Failed::from(format!(
                "{:?}: command changed workspace, home or configuration",
                case.args
            )));
        }
        if let Some(relative) = &case.stdout_file {
            write_fixture_bytes(&self.workspace, relative, &output.stdout)?;
        }
        Ok(())
    }
}

impl Fixture {
    fn run(&self, executable: &Path) -> Result<(), Failed> {
        if self.cases.is_empty() && self.scenarios.is_empty() {
            return Err(Failed::from("fixture has no cases or scenarios"));
        }
        for case in &self.cases {
            Sandbox::new(&self.files)?.run(case, executable)?;
        }
        for scenario in &self.scenarios {
            if scenario.is_empty() {
                return Err(Failed::from("fixture has an empty scenario"));
            }
            let sandbox = Sandbox::new(&self.files)?;
            for case in scenario {
                sandbox.run(case, executable)?;
            }
        }
        Ok(())
    }
}

/// Loads one trial per selected command fixture under `tests/commands/`.
/// The CLI and its sibling engine are built by the caller. A fixture is
/// checked exactly as recorded, with no expectation regeneration.
///
/// # Errors
/// Returns an error when the command fixture directory or selection is unreadable
/// or the selection names missing or repeated fixtures.
pub fn command_trials(executable: &Path) -> Result<Vec<Trial>, Failed> {
    let root = crate::layer::workspace_root();
    let directory = root.join("tests/commands");
    let selected = std::env::var_os("VLIE_GOLD_ONLY")
        .map(std::fs::read_to_string)
        .transpose()
        .map_err(|error| error.to_string())?;
    let fixtures = selected_fixtures(root, &directory, selected.as_deref())?;
    let mut trials = Vec::new();
    for (name, path) in fixtures {
        let executable = executable.to_owned();
        let fixture = std::fs::read(path)
            .map_err(|error| Failed::from(error.to_string()))
            .and_then(|bytes| {
                serde_json::from_slice::<Fixture>(&bytes)
                    .map_err(|error| Failed::from(error.to_string()))
            });
        let ignored = fixture
            .as_ref()
            .is_ok_and(|fixture| fixture.unix_only && !cfg!(unix));
        trials
            .push(Trial::test(name, move || fixture?.run(&executable)).with_ignored_flag(ignored));
    }
    Ok(trials)
}

fn selected_fixtures(
    root: &Path,
    directory: &Path,
    selected: Option<&str>,
) -> Result<Vec<(String, PathBuf)>, Failed> {
    let mut paths = Vec::new();
    collect_fixtures(directory, &mut paths).map_err(|error| error.to_string())?;
    paths.sort();
    let mut fixtures = Vec::new();
    for path in paths {
        let name = path
            .strip_prefix(root)
            .map_err(|error| error.to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        if selected.is_none_or(|list| list.lines().any(|line| line == name)) {
            fixtures.push((name, path));
        }
    }
    if let Some(list) = selected
        && list.lines().count() != fixtures.len()
    {
        return Err(Failed::from(
            "command fixture selection names unknown or repeated paths",
        ));
    }
    Ok(fixtures)
}

fn collect_fixtures(directory: &Path, fixtures: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            collect_fixtures(&path, fixtures)?;
        } else if path.extension().is_some_and(|ext| ext == "json") {
            fixtures.push(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
