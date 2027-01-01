// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The environment a sync and its build tools run with: the one of the client
//! that asked for the sync, plus what the client imports from a file or its
//! login shell, filtered to the variables that pass.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use thiserror::Error;

/// How long a login shell may take to print its environment. A shell that
/// reads slow profile scripts takes a few seconds; one that waits for input
/// would otherwise hang the sync.
const LOGIN_SHELL_TIMEOUT: Duration = Duration::from_secs(20);

/// What separates the noise a shell's profile scripts print from the
/// environment listing that follows it.
const LOGIN_SHELL_START: &[u8] = b"__VLIE_ENVIRONMENT__\0";

/// What ends the listing, so that reading it needs no end of the shell's
/// output, which a process the profile left running may hold open.
const LOGIN_SHELL_END: &[u8] = b"__VLIE_ENVIRONMENT_END__\0";

/// The script a login shell runs: the listing between its two markers.
const LOGIN_SHELL_SCRIPT: &str =
    "printf '__VLIE_ENVIRONMENT__\\0'; env -0; printf '__VLIE_ENVIRONMENT_END__\\0'";

/// The variables that pass to a build tool by their exact name.
const ALLOWED: &[&str] = &[
    // What a process needs from the system.
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LANGUAGE",
    "TZ",
    "TERM",
    "TMPDIR",
    "TMP",
    "TEMP",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "WINDIR",
    "COMSPEC",
    "PATHEXT",
    "USERPROFILE",
    "USERNAME",
    "USERDOMAIN",
    "COMPUTERNAME",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "ALLUSERSPROFILE",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "PROGRAMW6432",
    "COMMONPROGRAMFILES",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
    "OS",
    "CI",
    // Proxies and certificates.
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "ALL_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "all_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "SSH_AUTH_SOCK",
    // The JVM and the build tools, their homes and their options.
    "JAVA_HOME",
    "JDK_HOME",
    "JAVA_OPTS",
    "JAVA_TOOL_OPTIONS",
    "JDK_JAVA_OPTIONS",
    "_JAVA_OPTIONS",
    "MAVEN_HOME",
    "M2_HOME",
    "M2",
    "MAVEN_OPTS",
    "MAVEN_ARGS",
    "MAVEN_CONFIG",
    "MAVEN_USER_HOME",
    "MVNW_REPOURL",
    "MVNW_USERNAME",
    "MVNW_PASSWORD",
    "MVNW_VERBOSE",
    "GRADLE_HOME",
    "GRADLE_USER_HOME",
    "GRADLE_OPTS",
    "GRADLE_RO_DEP_CACHE",
    "ANDROID_HOME",
    "ANDROID_SDK_ROOT",
    "ANDROID_NDK_HOME",
    "ANDROID_USER_HOME",
    "KOTLIN_HOME",
    "KONAN_DATA_DIR",
    "USE_BAZEL_VERSION",
    "BAZELISK_HOME",
    "BAZELISK_BASE_URL",
];

/// The families of variables that pass by their prefix: locales, XDG
/// directories, Gradle project properties, and the version managers whose
/// shims start `java` and the build tools.
const ALLOWED_PREFIXES: &[&str] = &[
    "LC_",
    "XDG_",
    "ORG_GRADLE_PROJECT_",
    "MISE_",
    "ASDF_",
    "SDKMAN_",
    "JENV_",
];

/// Where a client takes more of its sync environment from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EnvironmentImport {
    /// A file of `NAME=value` lines, relative to the workspace root unless
    /// absolute or starting with `~/`.
    pub file: Option<PathBuf>,
    /// Take the environment of the user's login shell.
    pub login_shell: bool,
}

/// Why a client's environment import failed. No variant carries the content
/// of a file or a shell's output, which may hold a credential.
#[derive(Debug, Error)]
pub enum EnvironmentError {
    /// The environment file couldn't be read.
    #[error("couldn't read the environment file {}: {source}", path.display())]
    File {
        /// The file.
        path: PathBuf,
        /// Why reading failed.
        #[source]
        source: std::io::Error,
    },
    /// A line of the environment file is no assignment.
    #[error("line {line} of the environment file {} is not NAME=value", path.display())]
    Line {
        /// The file.
        path: PathBuf,
        /// The line's number, from 1.
        line: usize,
    },
    /// The login shell's environment couldn't be taken.
    #[error("couldn't import the environment of the login shell: {0}")]
    LoginShell(String),
}

/// The variables a sync sees, which its own lookups read and its build tools
/// get.
#[derive(Clone, PartialEq, Eq)]
pub struct SyncEnvironment {
    /// Each variable's name and value, keyed by the name as the system
    /// compares it.
    variables: Arc<BTreeMap<OsString, (OsString, OsString)>>,
    /// Whether names that differ in case only are one variable, as Windows
    /// has them.
    case_blind: bool,
}

/// Prints the number of variables only, because a value may be a credential.
impl std::fmt::Debug for SyncEnvironment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SyncEnvironment({} variables)", self.variables.len())
    }
}

/// An environment of exactly these variables, a later one of a name replacing
/// an earlier one.
impl<K: Into<OsString>, V: Into<OsString>> FromIterator<(K, V)> for SyncEnvironment {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(variables: I) -> Self {
        Self::collect(variables, cfg!(windows))
    }
}

impl SyncEnvironment {
    fn collect<K: Into<OsString>, V: Into<OsString>>(
        variables: impl IntoIterator<Item = (K, V)>,
        case_blind: bool,
    ) -> Self {
        let empty = Self {
            variables: Arc::default(),
            case_blind,
        };
        empty.overlaid(
            variables
                .into_iter()
                .map(|(name, value)| (name.into(), value.into())),
        )
    }

    /// This environment with `variables` over it.
    fn overlaid(&self, variables: impl IntoIterator<Item = (OsString, OsString)>) -> Self {
        let mut all = (*self.variables).clone();
        for (name, value) in variables {
            all.insert(self.key(&name), (name, value));
        }
        Self {
            variables: Arc::new(all),
            case_blind: self.case_blind,
        }
    }

    /// `name` as the system compares it.
    fn key(&self, name: &OsStr) -> OsString {
        if self.case_blind {
            name.to_ascii_uppercase()
        } else {
            name.to_owned()
        }
    }

    /// The environment of this process, which is the client's: a daemon
    /// serves a call itself only for a client with its own environment, and
    /// otherwise runs it in a process given the client's (`REQ-0768`).
    pub fn of_process() -> Self {
        std::env::vars_os().collect()
    }

    /// This environment with the login shell's variables and then the
    /// file's over it, as `import` asks.
    ///
    /// # Errors
    ///
    /// [`EnvironmentError`] when the file or the shell gives no environment.
    pub fn import(
        &self,
        import: &EnvironmentImport,
        root: &Path,
    ) -> Result<Self, EnvironmentError> {
        let mut imported = self.clone();
        if import.login_shell {
            imported = imported.overlaid(self.login_shell_variables(root, LOGIN_SHELL_TIMEOUT)?);
        }
        if let Some(file) = &import.file {
            let path = match file.strip_prefix("~") {
                Ok(rest) => {
                    let home = self.home().ok_or_else(|| EnvironmentError::File {
                        path: file.clone(),
                        source: std::io::Error::new(
                            std::io::ErrorKind::NotFound,
                            "home directory is not set in the sync environment",
                        ),
                    })?;
                    vlie_core::join_path(&home, rest)
                }
                Err(_) => vlie_core::join_path(root, file),
            };
            let text = std::fs::read_to_string(&path).map_err(|source| EnvironmentError::File {
                path: path.clone(),
                source,
            })?;
            let parsed = parse_file(&text).map_err(|line| EnvironmentError::Line { path, line })?;
            imported = imported.overlaid(parsed);
        }
        Ok(imported)
    }

    /// The value of the variable `name`, whatever its case on Windows.
    pub fn var(&self, name: &str) -> Option<&OsStr> {
        self.variables
            .get(&self.key(OsStr::new(name)))
            .map(|(_, value)| value.as_os_str())
    }

    /// The user's home directory from this environment alone (never leaking
    /// the host process's environment).
    pub fn home(&self) -> Option<PathBuf> {
        let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        self.var(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    }

    /// Where the `PATH` of this environment finds the program `name`.
    pub fn which(&self, name: &str, cwd: &Path) -> Option<PathBuf> {
        which::which_in(name, self.var("PATH"), cwd).ok()
    }

    /// The variables, by name.
    pub fn iter(&self) -> impl Iterator<Item = (&OsString, &OsString)> {
        self.variables.values().map(|(name, value)| (name, value))
    }

    /// Only the variables that pass to a sync: the allowed ones and those
    /// `named` lists, as `[sync] environment` does.
    pub fn allowed(&self, named: &[String]) -> Self {
        let exact: rustc_hash::FxHashSet<OsString> = ALLOWED
            .iter()
            .copied()
            .chain(named.iter().map(String::as_str))
            .map(|name| self.key(OsStr::new(name)))
            .collect();
        let prefixes: Vec<OsString> = ALLOWED_PREFIXES
            .iter()
            .map(|prefix| self.key(OsStr::new(prefix)))
            .collect();
        let passes = |key: &OsString| {
            exact.contains(key)
                || prefixes.iter().any(|prefix| {
                    key.as_encoded_bytes()
                        .starts_with(prefix.as_encoded_bytes())
                })
        };
        Self {
            variables: Arc::new(
                self.variables
                    .iter()
                    .filter(|(key, _)| passes(key))
                    .map(|(key, variable)| (key.clone(), variable.clone()))
                    .collect(),
            ),
            case_blind: self.case_blind,
        }
    }

    /// A digest of every variable, so that a sync doesn't take the result of
    /// a run in another environment: any of them may reach the build.
    pub fn digest(&self) -> String {
        let mut hasher = blake3::Hasher::new();
        for (key, (_, value)) in self.variables.iter() {
            for part in [key, value] {
                let bytes = part.as_encoded_bytes();
                hasher.update(&bytes.len().to_le_bytes());
                hasher.update(bytes);
            }
        }
        hasher.finalize().to_hex().to_string()
    }

    /// Give `command` this environment in place of this process's, keeping
    /// what the caller set or removed on it.
    pub fn apply(&self, command: &mut Command) {
        let set: Vec<(OsString, Option<OsString>)> = command
            .get_envs()
            .map(|(name, value)| (name.to_owned(), value.map(OsStr::to_owned)))
            .collect();
        command.env_clear().envs(self.iter());
        for (name, value) in set {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
    }

    /// The variables the user's login shell has at `root`, taken within
    /// `timeout`. The shell and what its profile started are killed then.
    fn login_shell_variables(
        &self,
        root: &Path,
        timeout: Duration,
    ) -> Result<Vec<(OsString, OsString)>, EnvironmentError> {
        let runner = TimedLoginShellRunner { env: self, timeout };
        self.login_shell_variables_with(root, &runner)
    }

    /// Reads the login shell's environment variables at `root` through a
    /// [`vlie_core::ProcessRunner`] port so unit tests can substitute a mock
    /// without spawning a shell.
    pub fn login_shell_variables_with(
        &self,
        root: &Path,
        runner: &dyn vlie_core::ProcessRunner,
    ) -> Result<Vec<(OsString, OsString)>, EnvironmentError> {
        let fail = |why: String| EnvironmentError::LoginShell(why);
        if cfg!(windows) {
            return Err(fail("Windows has no login shell".into()));
        }
        let shell = self
            .var("SHELL")
            .filter(|shell| !shell.is_empty())
            .map_or_else(|| PathBuf::from("/bin/sh"), PathBuf::from);
        let request = vlie_core::ProcessRequest::new(&shell)
            .arg("-l")
            .arg("-c")
            .arg(LOGIN_SHELL_SCRIPT)
            .current_dir(root);
        let output = runner.output(&request).map_err(|e| {
            let message = e.to_string();
            if e.kind() == std::io::ErrorKind::TimedOut {
                fail(format!("{} {message}", shell.display()))
            } else if let Some(rest) = message.strip_prefix("reading failed: ") {
                fail(format!("reading {} failed: {rest}", shell.display()))
            } else if let Some(rest) = message.strip_prefix("didn't start: ") {
                fail(format!("{} didn't start: {rest}", shell.display()))
            } else {
                fail(format!("{} didn't start: {message}", shell.display()))
            }
        })?;
        let listing = extract_listing(&output.stdout).ok_or_else(|| {
            if !output.success {
                match output.code {
                    Some(code) => fail(format!(
                        "{} ended with exit status: {code}",
                        shell.display()
                    )),
                    None => fail(format!("{} ended with signal", shell.display())),
                }
            } else {
                fail(format!("{} printed no environment", shell.display()))
            }
        })?;
        Ok(listing
            .split(|byte| *byte == 0)
            .filter_map(listed_variable)
            .collect())
    }
}

/// Extracts the bytes between [`LOGIN_SHELL_START`] and [`LOGIN_SHELL_END`].
fn extract_listing(bytes: &[u8]) -> Option<&[u8]> {
    let start = bytes
        .windows(LOGIN_SHELL_START.len())
        .position(|w| w == LOGIN_SHELL_START)?;
    let rest = &bytes[start + LOGIN_SHELL_START.len()..];
    let end = rest
        .windows(LOGIN_SHELL_END.len())
        .position(|w| w == LOGIN_SHELL_END)?;
    Some(&rest[..end])
}

/// Process-group-aware timed [`vlie_core::ProcessRunner`] adapter used by
/// [`SyncEnvironment::login_shell_variables`].
struct TimedLoginShellRunner<'a> {
    env: &'a SyncEnvironment,
    timeout: Duration,
}

impl vlie_core::ProcessRunner for TimedLoginShellRunner<'_> {
    fn output(
        &self,
        request: &vlie_core::ProcessRequest,
    ) -> std::io::Result<vlie_core::ProcessOutput> {
        let mut command = Command::new(&request.program);
        command
            .args(&request.args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(dir) = &request.current_dir {
            command.current_dir(dir);
        }
        own_process_group(&mut command);
        self.env.apply(&mut command);
        let mut child = command
            .spawn()
            .map_err(|e| std::io::Error::new(e.kind(), format!("didn't start: {e}")))?;
        let listing = read_listing(&mut child, self.timeout);
        kill_process_group(&mut child);
        let status = child.wait()?;
        match listing {
            Ok(body) => {
                let mut stdout = Vec::with_capacity(
                    LOGIN_SHELL_START.len() + body.len() + LOGIN_SHELL_END.len(),
                );
                stdout.extend_from_slice(LOGIN_SHELL_START);
                stdout.extend_from_slice(&body);
                stdout.extend_from_slice(LOGIN_SHELL_END);
                Ok(vlie_core::ProcessOutput {
                    success: status.success(),
                    code: status.code(),
                    stdout,
                    stderr: Vec::new(),
                })
            }
            Err(ListingError::Late) => Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                format!("did not end within {} s", self.timeout.as_secs()),
            )),
            Err(ListingError::Read(e)) => Err(std::io::Error::new(
                e.kind(),
                format!("reading failed: {e}"),
            )),
            Err(ListingError::Missing) => Ok(vlie_core::ProcessOutput {
                success: status.success(),
                code: status.code(),
                stdout: Vec::new(),
                stderr: Vec::new(),
            }),
        }
    }
}

/// Why a shell gave no whole listing.
enum ListingError {
    /// It wasn't there in time.
    Late,
    /// The shell's output couldn't be read.
    Read(std::io::Error),
    /// The output ended without one.
    Missing,
}

/// Maximum bytes buffered from a login shell before giving up (8 MiB).
const MAX_LOGIN_SHELL_BYTES: usize = 8 * 1024 * 1024;

/// What `child` prints between the listing's markers, waiting at most
/// `timeout`.
fn read_listing(child: &mut Child, timeout: Duration) -> Result<Vec<u8>, ListingError> {
    let mut stdout = child.stdout.take().ok_or(ListingError::Missing)?;
    let (send, receive) = std::sync::mpsc::channel();
    // A process outside the shell's group may keep the pipe open, so nothing
    // waits for this thread.
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let mut chunk = [0; 8192];
        let mut start_pos: Option<usize> = None;
        let mut scan_from = 0usize;
        let find = |haystack: &[u8], needle: &[u8]| {
            haystack.windows(needle.len()).position(|w| w == needle)
        };
        let listing = loop {
            if let Some(start) = start_pos {
                let search_at = scan_from.max(start);
                if let Some(rel_end) = find(&bytes[search_at..], LOGIN_SHELL_END) {
                    break Ok(bytes[start..search_at + rel_end].to_vec());
                }
                scan_from = bytes.len().saturating_sub(LOGIN_SHELL_END.len());
            } else if let Some(rel_start) = find(&bytes[scan_from..], LOGIN_SHELL_START) {
                let start = scan_from + rel_start + LOGIN_SHELL_START.len();
                start_pos = Some(start);
                if let Some(rel_end) = find(&bytes[start..], LOGIN_SHELL_END) {
                    break Ok(bytes[start..start + rel_end].to_vec());
                }
                scan_from = bytes.len().saturating_sub(LOGIN_SHELL_END.len());
            } else {
                // Keep only enough tail bytes to match a split start marker,
                // preventing unbounded growth from noisy login profiles.
                let keep = LOGIN_SHELL_START.len().saturating_sub(1);
                if bytes.len() > keep {
                    let drop_n = bytes.len() - keep;
                    bytes.drain(..drop_n);
                }
                scan_from = 0;
            }
            if bytes.len() >= MAX_LOGIN_SHELL_BYTES {
                break Err(ListingError::Missing);
            }
            match stdout.read(&mut chunk) {
                Ok(0) => break Err(ListingError::Missing),
                Ok(read) => bytes.extend_from_slice(chunk.get(..read).unwrap_or_default()),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => break Err(ListingError::Read(e)),
            }
        };
        send.send(listing).ok();
    });
    receive
        .recv_timeout(timeout)
        .unwrap_or(Err(ListingError::Late))
}

/// Start `command` in a process group of its own, which ends as one.
fn own_process_group(command: &mut Command) {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    #[cfg(not(unix))]
    let _ = command;
}

fn kill_process_group(child: &mut Child) {
    // The shell isn't waited for yet, so its group's number is still its own.
    #[cfg(unix)]
    if let Some(group) = i32::try_from(child.id())
        .ok()
        .and_then(rustix::process::Pid::from_raw)
    {
        rustix::process::kill_process_group(group, rustix::process::Signal::KILL).ok();
    }
    child.kill().ok();
}

/// One `NAME=value` entry of a `env -0` listing.
#[cfg(unix)]
fn listed_variable(entry: &[u8]) -> Option<(OsString, OsString)> {
    use std::os::unix::ffi::OsStringExt as _;

    let at = entry
        .iter()
        .position(|byte| *byte == b'=')
        .filter(|at| *at > 0)?;
    let (name, value) = entry.split_at(at);
    Some((
        OsString::from_vec(name.to_vec()),
        OsString::from_vec(value.get(1..)?.to_vec()),
    ))
}

#[cfg(not(unix))]
fn listed_variable(_entry: &[u8]) -> Option<(OsString, OsString)> {
    None
}

/// The assignments of an environment file: `NAME=value` lines, each with an
/// optional `export`, a value optionally in single or double quotes, blank
/// lines and `#` comment lines. Nothing is expanded. The error is the number
/// of the first line that is none of these.
fn parse_file(text: &str) -> Result<Vec<(OsString, OsString)>, usize> {
    let mut variables = Vec::new();
    for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line
            .strip_prefix("export")
            .filter(|rest| rest.starts_with([' ', '\t']))
            .map_or(line, str::trim_start);
        let (name, value) = line.split_once('=').ok_or(index + 1)?;
        let name = name.trim_end();
        if !vlie_config::sync::valid_variable(name) {
            return Err(index + 1);
        }
        let value = value.trim_start();
        let value = match value.chars().next() {
            Some(quote @ ('\'' | '"')) => value
                .get(1..)
                .and_then(|rest| rest.strip_suffix(quote))
                .ok_or(index + 1)?,
            _ => value,
        };
        variables.push((name.into(), value.into()));
    }
    Ok(variables)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn environment(variables: &[(&str, &str)]) -> SyncEnvironment {
        variables.iter().copied().collect()
    }

    #[test]
    fn only_allowed_and_named_variables_pass() {
        let filtered = environment(&[
            ("PATH", "/bin"),
            ("https_proxy", "http://proxy:3128"),
            ("JAVA_HOME", "/jdk"),
            ("ORG_GRADLE_PROJECT_repoUser", "me"),
            ("NEXUS_PASSWORD", "secret"),
            ("AWS_SECRET_ACCESS_KEY", "other"),
        ])
        .allowed(&["NEXUS_PASSWORD".to_owned()]);
        for name in [
            "PATH",
            "https_proxy",
            "JAVA_HOME",
            "ORG_GRADLE_PROJECT_repoUser",
            "NEXUS_PASSWORD",
        ] {
            assert!(filtered.var(name).is_some(), "{name}");
        }
        assert_eq!(filtered.var("AWS_SECRET_ACCESS_KEY"), None);
        assert!(!format!("{filtered:?}").contains("secret"));
    }

    #[cfg(unix)]
    #[test]
    fn a_command_gets_the_environment_and_keeps_what_its_caller_set() {
        let mut command = Command::new("/usr/bin/env");
        command.env("JAVA_HOME", "/chosen").env_remove("HTTP_PROXY");
        environment(&[("JAVA_HOME", "/jdk"), ("HTTP_PROXY", "p"), ("PATH", "/bin")])
            .apply(&mut command);
        let output = command.output().unwrap();
        let mut lines: Vec<_> = std::str::from_utf8(&output.stdout)
            .unwrap()
            .lines()
            .collect();
        lines.sort_unstable();
        assert_eq!(lines, ["JAVA_HOME=/chosen", "PATH=/bin"]);
    }

    #[test]
    fn an_environment_file_overrides_and_reports_a_bad_line_without_its_text() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("sync.env"),
            "# proxy\nexport HTTPS_PROXY='http://proxy:3128'\n\nMAVEN_OPTS=\"-Xmx1g -Da=b\"\n",
        )
        .unwrap();
        let import = EnvironmentImport {
            file: Some("sync.env".into()),
            login_shell: false,
        };
        let imported = environment(&[("HTTPS_PROXY", "old")])
            .import(&import, dir.path())
            .unwrap();
        assert_eq!(imported.var("HTTPS_PROXY").unwrap(), "http://proxy:3128");
        assert_eq!(imported.var("MAVEN_OPTS").unwrap(), "-Xmx1g -Da=b");

        std::fs::write(dir.path().join("sync.env"), "A=1\nhunter2\n").unwrap();
        let error = environment(&[])
            .import(&import, dir.path())
            .unwrap_err()
            .to_string();
        assert!(error.starts_with("line 2 of"), "{error}");
        assert!(!error.contains("hunter2"), "{error}");
    }

    #[test]
    fn every_variable_is_part_of_the_digest() {
        let digest = |socket| environment(&[("PATH", "/bin"), ("SSH_AUTH_SOCK", socket)]).digest();
        assert_eq!(digest("a"), digest("a"));
        assert_ne!(digest("a"), digest("b"));
    }

    /// Windows compares names without case, so an import replaces the
    /// client's value however either spells the name.
    #[test]
    fn an_overlay_replaces_a_name_of_another_case() {
        let client = SyncEnvironment::collect([("Https_Proxy", "old"), ("Path", "/bin")], true);
        let merged = client.overlaid([("HTTPS_PROXY".into(), "new".into())]);
        assert_eq!(merged.var("https_proxy").unwrap(), "new");
        let passed = merged.allowed(&[]);
        let names: Vec<_> = passed.iter().map(|(name, _)| name.clone()).collect();
        assert_eq!(names, ["HTTPS_PROXY", "Path"]);
        assert_eq!(
            merged.digest(),
            SyncEnvironment::collect([("HTTPS_PROXY", "new"), ("PATH", "/bin")], true).digest()
        );

        let apart = SyncEnvironment::collect([("a", "1"), ("A", "2")], false);
        assert_eq!(apart.var("a").unwrap(), "1");
        assert_eq!(apart.var("A").unwrap(), "2");
    }

    /// A fake login shell running `profile` before the command it is given.
    #[cfg(unix)]
    fn shell(dir: &Path, profile: &str) -> SyncEnvironment {
        let shell = dir.join("shell");
        vlie_test_support::write_executable(
            &shell,
            format!("#!/bin/sh\n{profile}\nexec /bin/sh -c \"$3\"\n"),
        )
        .unwrap();
        environment(&[
            ("SHELL", shell.to_str().unwrap()),
            ("PATH", "/usr/bin:/bin"),
            ("A", "client"),
            ("B", "client"),
            ("C", "client"),
        ])
    }

    /// The client's value, then the shell's over it, then the file's, then
    /// the filter. A process the profile leaves running holds the pipe open.
    #[cfg(unix)]
    #[test]
    fn the_shell_and_then_the_file_override_the_client() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("sync.env"), "C=file\n").unwrap();
        let client = shell(
            dir.path(),
            "echo welcome\nexport B=shell C=shell D=shell\nsleep 600 &",
        );
        let imported = client
            .import(
                &EnvironmentImport {
                    file: Some("sync.env".into()),
                    login_shell: true,
                },
                dir.path(),
            )
            .unwrap()
            .allowed(&["A".into(), "B".into(), "C".into()]);
        assert_eq!(imported.var("A").unwrap(), "client");
        assert_eq!(imported.var("B").unwrap(), "shell");
        assert_eq!(imported.var("C").unwrap(), "file");
        assert_eq!(imported.var("D"), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_shell_that_fails_or_hangs_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let take = |profile: &str, timeout| {
            shell(dir.path(), profile)
                .login_shell_variables(dir.path(), timeout)
                .unwrap_err()
                .to_string()
        };
        let failed = take("echo hunter2; exit 3", Duration::from_secs(600));
        assert!(failed.contains("exit status: 3"), "{failed}");
        assert!(!failed.contains("hunter2"), "{failed}");
        let hung = take("sleep 600", Duration::from_millis(200));
        assert!(hung.contains("did not end within"), "{hung}");
    }

    #[test]
    fn an_unreadable_environment_file_names_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let error = environment(&[])
            .import(
                &EnvironmentImport {
                    file: Some("absent.env".into()),
                    login_shell: false,
                },
                dir.path(),
            )
            .unwrap_err()
            .to_string();
        assert!(error.contains("absent.env"), "{error}");
    }

    #[test]
    fn empty_sync_environment_does_not_leak_host_home_and_supports_export_tab() {
        let env = environment(&[]);
        assert_eq!(env.home(), None);
        let dir = tempfile::tempdir().unwrap();
        let err = env
            .import(
                &EnvironmentImport {
                    file: Some("~/secrets.env".into()),
                    login_shell: false,
                },
                dir.path(),
            )
            .unwrap_err();
        assert!(err.to_string().contains("secrets.env"), "{err}");
        let parsed = parse_file("export\tFOO=bar\n").unwrap();
        assert_eq!(parsed, vec![("FOO".into(), "bar".into())]);
    }
}
