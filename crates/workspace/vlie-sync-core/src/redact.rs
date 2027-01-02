// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Removing credentials from what a build tool printed, before any message,
//! record or log takes it.

use std::borrow::Cow;
use std::path::Path;
use std::sync::{Arc, LazyLock};

use regex_lite::Regex;
use rustc_hash::FxHashSet;
use vlie_sync_inputs::hashes::{BuildDiscoverySource, DiskBuildDiscoverySource};

use super::environment::SyncEnvironment;
use super::network;
use super::options::BuildTool;

/// What stands in a text for a credential.
pub const HIDDEN: &str = "***";

/// The shortest value hidden wherever it appears. A shorter one, and `true`
/// or `false`, is hidden where it stands as a word of its own, so that it
/// doesn't blank the letters of other words.
const MIN_SUBSTRING_LEN: usize = 4;

/// The user and password of a URL, in group 2.
static URL_USERINFO: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r#"([A-Za-z][A-Za-z0-9+.\-]*://)([^/\s'"]*)@"#).ok());

/// An assignment to a name that says it holds a secret, the value in group 2.
///
/// Colons require trailing whitespace (or a quoted key before `:`) so Maven
/// coordinates like `com.acme:token-lib:1.0` stay intact, and bare `key` is
/// excluded so structured JSON like Bazel `aquery` `{"key": "PATH"}` is never
/// corrupted.
static ASSIGNMENT: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(concat!(
        r#"(?i)([\w.\-]*(?:pass|pwd|secret|token|credential|apikey|api_key|api-key|accesskey|access_key|access-key|privatekey|private_key|private-key|signingkey|signing_key|signing-key|secretkey|secret_key|secret-key|authkey|auth_key|auth-key)"#,
        r#"[\w.\-]*(?:[ \t]*=[ \t]*|["']?[ \t]*:[ \t]+))("[^"\n]*"|'[^'\n]*'|[^\s,;&'"\]\}]+)"#,
    ))
    .ok()
});

/// An HTTP authorization header, its credential in group 2.
static AUTHORIZATION: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i)((?:proxy-)?authorization[ \t]*[:=][ \t]*(?:basic|bearer|token)[ \t]+)([^\s,\]]+)",
    )
    .ok()
});

/// The credentials one sync knows of.
#[derive(Clone, Default)]
pub struct Redactor {
    /// Longest first, so that a secret that holds another is hidden whole.
    secrets: Arc<[String]>,
}

/// Prints no secret.
impl std::fmt::Debug for Redactor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Redactor(..)")
    }
}

/// The values to hide, each with every form it is printed in.
#[derive(Default)]
struct Secrets(FxHashSet<String>);

impl Secrets {
    /// `value`, and each line of one that spans several, since a tool prints
    /// and a report quotes a line at a time.
    fn add(&mut self, value: &str) {
        let lines = value.lines().map(str::trim);
        for form in std::iter::once(value.trim()).chain(lines) {
            if !form.is_empty() {
                self.0.insert(form.to_owned());
            }
        }
    }

    /// A URL's `user:password`, and the password as written and decoded.
    fn add_login(&mut self, login: &str) {
        self.add(login);
        if let Some((_, password)) = login.split_once(':') {
            self.add(password);
            self.add(&percent_decoded(password));
        }
    }

    /// What the URLs and assignments inside `value` carry.
    fn add_assigned(&mut self, value: &str) {
        for found in URL_USERINFO.iter().flat_map(|p| p.captures_iter(value)) {
            if let Some(login) = found.get(2) {
                self.add_login(login.as_str());
            }
        }
        for found in ASSIGNMENT.iter().flat_map(|p| p.captures_iter(value)) {
            if let Some(secret) = found.get(2) {
                self.add(secret.as_str().trim_matches(['"', '\'']));
            }
        }
    }
}

fn percent_decoded(text: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        let decoded = (byte == b'%')
            .then(|| after.get(..2))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        if let Some(decoded) = decoded {
            bytes.push(decoded);
            rest = after.get(2..).unwrap_or_default();
        } else {
            bytes.push(byte);
            rest = after;
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// `text` with `secret` replaced where no letter or digit touches it.
fn replace_words(text: &str, secret: &str) -> String {
    let mut out = String::new();
    let mut copied = 0;
    for (at, _) in text.match_indices(secret) {
        let end = at + secret.len();
        let touches = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let before = text.get(..at).and_then(|head| head.chars().next_back());
        let after = text.get(end..).and_then(|tail| tail.chars().next());
        if !touches(before) && !touches(after) {
            out.push_str(text.get(copied..at).unwrap_or_default());
            out.push_str(HIDDEN);
            copied = end;
        }
    }
    out.push_str(text.get(copied..).unwrap_or_default());
    out
}

/// Whether a variable or property called `name` holds a secret.
fn names_a_secret(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [
        "pass",
        "pwd",
        "secret",
        "token",
        "credential",
        "apikey",
        "api_key",
        "api-key",
        "accesskey",
        "privatekey",
        "private_key",
        "signingkey",
    ]
    .iter()
    .any(|word| name.contains(word))
}

impl Redactor {
    /// The credentials of a sync at `root`: those the environment, the build
    /// tools' options and settings files, and the `properties` the sync
    /// passes hold. `named` lists the variables `[sync] environment` passes,
    /// which carry credentials.
    pub fn of<'a>(
        environment: &SyncEnvironment,
        named: &[String],
        properties: impl IntoIterator<Item = (&'a String, &'a String)>,
        root: &Path,
    ) -> Self {
        Self::of_from(
            &DiskBuildDiscoverySource,
            environment,
            named,
            properties,
            root,
        )
    }

    /// Collect all credentials using the supplied build file observations.
    pub fn of_from<'a>(
        source: &dyn BuildDiscoverySource,
        environment: &SyncEnvironment,
        named: &[String],
        properties: impl IntoIterator<Item = (&'a String, &'a String)>,
        root: &Path,
    ) -> Self {
        let mut secrets = Secrets::default();
        for (name, value) in environment.iter() {
            let (name, value) = (name.to_string_lossy(), value.to_string_lossy());
            let is_named = named.iter().any(|n| n.eq_ignore_ascii_case(&name));
            let url = value.split_once("://").map(|(_, rest)| rest);
            match url {
                // The host of a named URL stays, for a report to name it.
                Some(rest) if is_named => {
                    if let Some((_, path)) = rest.split_once('/') {
                        secrets.add(path);
                    }
                }
                None if is_named || names_a_secret(&name) => secrets.add(&value),
                _ => {}
            }
            // A proxy variable may give its user and password with no scheme,
            // and the password itself may contain `/` while a path may hold `@`.
            if name.to_ascii_lowercase().ends_with("_proxy")
                && let (Some(login), _) = network::split_proxy_authority(&value)
            {
                secrets.add_login(login);
            }
            secrets.add_assigned(&value);
        }
        for tool in [BuildTool::Maven, BuildTool::Gradle] {
            for (_, arguments) in network::options_from(source, tool, environment, root) {
                for argument in &arguments {
                    secrets.add_assigned(argument);
                    if let Some((name, value)) = argument.split_once('=')
                        && names_a_secret(name)
                    {
                        secrets.add(value);
                    }
                }
            }
        }
        for (name, value) in properties {
            if names_a_secret(name) {
                secrets.add(value);
            }
            secrets.add_assigned(value);
        }
        for secret in network::settings_secrets_from(source, environment, root, names_a_secret) {
            secrets.add(&secret);
            secrets.add_assigned(&secret);
        }
        let mut secrets: Vec<String> = secrets.0.into_iter().collect();
        secrets.sort_by_key(|secret| (std::cmp::Reverse(secret.len()), secret.clone()));
        Self {
            secrets: secrets.into(),
        }
    }

    /// `text` with every credential replaced.
    pub fn redact<'a>(&self, text: &'a str) -> Cow<'a, str> {
        let mut text = Cow::Borrowed(text);
        for secret in self.secrets.iter() {
            if !text.contains(secret.as_str()) {
                continue;
            }
            let word_only =
                secret.len() < MIN_SUBSTRING_LEN || secret == "true" || secret == "false";
            text = Cow::Owned(if word_only {
                replace_words(&text, secret)
            } else {
                text.replace(secret.as_str(), HIDDEN)
            });
        }
        for (pattern, replacement) in [
            (&URL_USERINFO, "${1}***@"),
            (&ASSIGNMENT, "${1}***"),
            (&AUTHORIZATION, "${1}***"),
        ] {
            let Some(pattern) = pattern.as_ref() else {
                continue;
            };
            let replaced = match pattern.replace_all(&text, replacement) {
                Cow::Borrowed(_) => None,
                Cow::Owned(replaced) => Some(replaced),
            };
            if let Some(replaced) = replaced {
                text = Cow::Owned(replaced);
            }
        }
        text
    }

    /// `bytes` of a tool's output with every credential replaced.
    pub fn redact_output(&self, bytes: Vec<u8>) -> Vec<u8> {
        let text = String::from_utf8_lossy(&bytes);
        match self.redact(&text) {
            Cow::Borrowed(_) => bytes,
            Cow::Owned(redacted) => redacted.into_bytes(),
        }
    }
}
