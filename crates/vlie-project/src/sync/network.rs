// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The build tools' own network configuration: the settings layers that
//! apply in their order of precedence, the proxy and trust store they name,
//! and the credentials they hold.

use std::path::{Path, PathBuf};

use super::environment::SyncEnvironment;
use super::options::BuildTool;

/// The proxy variables, in the order a report takes the first.
const PROXY_VARIABLES: [&str; 6] = [
    "HTTPS_PROXY",
    "https_proxy",
    "HTTP_PROXY",
    "http_proxy",
    "ALL_PROXY",
    "all_proxy",
];

/// A proxy a sync's download goes through, or would.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proxy {
    /// `host:port`, without any credential.
    pub address: String,
    /// The settings file or variable that names it.
    pub source: String,
}

/// The arguments `text` holds: whitespace separates them, and quotes group
/// one that holds whitespace, as a launch script reads an options variable.
fn words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = None::<String>;
    let mut quote = None;
    for character in text.chars() {
        match (quote, character) {
            (Some(open), _) if character == open => quote = None,
            (None, '\'' | '"') => {
                quote = Some(character);
                word.get_or_insert_default();
            }
            (None, _) if character.is_whitespace() => words.extend(word.take()),
            _ => word.get_or_insert_default().push(character),
        }
    }
    words.extend(word);
    words
}

/// The flags of Maven that take a path as the next argument.
const SETTINGS_FLAGS: [&str; 4] = ["-s", "--settings", "-gs", "--global-settings"];

/// The arguments of `.mvn/maven.config`, where Maven 3.9 takes a line as one
/// argument and earlier releases split it at whitespace.
fn config_words(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let unquoted = |value: &str| value.trim_matches(['"', '\'']).to_owned();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let after_flag = found
            .last()
            .is_some_and(|last| SETTINGS_FLAGS.contains(&last.as_str()));
        match line.split_once(' ') {
            _ if after_flag && !line.starts_with('-') => found.push(unquoted(line)),
            Some((flag, value)) if SETTINGS_FLAGS.contains(&flag) && !value.contains(" -") => {
                found.extend([flag.to_owned(), unquoted(value.trim())]);
            }
            _ => found.extend(words(line)),
        }
    }
    found
}

fn variable_words(environment: &SyncEnvironment, name: &str) -> Vec<String> {
    environment
        .var(name)
        .map(|value| words(&value.to_string_lossy()))
        .unwrap_or_default()
}

/// The options `tool` and its JVM are given at `root` outside its settings
/// files, each with where it stands, the weakest first.
pub(super) fn options(
    tool: BuildTool,
    environment: &SyncEnvironment,
    root: &Path,
) -> Vec<(String, Vec<String>)> {
    let variable = |name: &str| (name.to_owned(), variable_words(environment, name));
    let file = |name: &str, read: fn(&str) -> Vec<String>| {
        let base = crate::trust::strip_verbatim_prefix(
            &root.canonicalize().unwrap_or_else(|_| root.to_path_buf()),
        );
        let path = super::hashes::maven_base(&base).unwrap_or(&base).join(name);
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        (path.display().to_string(), read(&text))
    };
    match tool {
        BuildTool::Maven => vec![
            variable("JAVA_TOOL_OPTIONS"),
            variable("MAVEN_OPTS"),
            file(".mvn/jvm.config", words),
            file(".mvn/maven.config", config_words),
            variable("MAVEN_ARGS"),
        ],
        BuildTool::Gradle => vec![
            variable("JAVA_TOOL_OPTIONS"),
            variable("JAVA_OPTS"),
            variable("GRADLE_OPTS"),
        ],
        BuildTool::Bazel => Vec::new(),
    }
}

/// The path the first of `flags` in Maven's highest-precedence argument source names.
fn maven_argument(environment: &SyncEnvironment, root: &Path, flags: [&str; 2]) -> Option<PathBuf> {
    let mut found = None;
    for (_, arguments) in options(BuildTool::Maven, environment, root) {
        let mut arguments = arguments.into_iter();
        while let Some(argument) = arguments.next() {
            let value = if flags.contains(&argument.as_str()) {
                arguments.next()
            } else {
                argument
                    .split_once('=')
                    .filter(|(flag, _)| flags.contains(flag))
                    .map(|(_, value)| value.to_owned())
            };
            if let Some(value) = value.filter(|value| !value.is_empty()) {
                found = Some(vlie_common::join_path(root, Path::new(&value)));
                break;
            }
        }
    }
    found
}

/// Gradle's user home.
fn gradle_user_home(environment: &SyncEnvironment) -> Option<PathBuf> {
    environment
        .var("GRADLE_USER_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| environment.home().map(|home| home.join(".gradle")))
}

/// The settings files `tool` reads at `root`, the one that wins first. A file
/// may not exist.
pub(super) fn settings_layers(
    tool: BuildTool,
    environment: &SyncEnvironment,
    root: &Path,
) -> Vec<PathBuf> {
    let home = environment.home();
    let installed = |name: &str, file: &str| {
        environment
            .var(name)
            .filter(|value| !value.is_empty())
            .map(|home| Path::new(home).join(file))
    };
    let layers = match tool {
        BuildTool::Maven => [
            maven_argument(environment, root, ["-s", "--settings"])
                .or_else(|| home.map(|home| home.join(".m2/settings.xml"))),
            maven_argument(environment, root, ["-gs", "--global-settings"])
                .or_else(|| installed("MAVEN_HOME", "conf/settings.xml"))
                .or_else(|| installed("M2_HOME", "conf/settings.xml")),
            None,
        ],
        BuildTool::Gradle => [
            gradle_user_home(environment).map(|home| home.join("gradle.properties")),
            Some(root.join("gradle.properties")),
            installed("GRADLE_HOME", "gradle.properties"),
        ],
        BuildTool::Bazel => [
            Some(root.join(".bazelrc")),
            home.map(|home| home.join(".bazelrc")),
            None,
        ],
    };
    layers.into_iter().flatten().collect()
}

/// The settings file that decides how `tool` reaches its repositories when it
/// builds `root`: the strongest of its layers that exists, else the user's,
/// where the credentials and the trust store go. It may not exist yet.
pub fn settings_file(
    tool: BuildTool,
    environment: &SyncEnvironment,
    root: &Path,
) -> Option<PathBuf> {
    let layers = settings_layers(tool, environment, root);
    let user = match tool {
        // Bazel's first layer is the project's.
        BuildTool::Bazel => layers.last(),
        BuildTool::Maven | BuildTool::Gradle => layers.first(),
    };
    layers.iter().find(|path| path.is_file()).or(user).cloned()
}

/// The properties of a Java properties file: comments, line continuations,
/// escapes, and `=`, `:` or blank between a key and its value.
pub(super) fn properties(path: &Path) -> Vec<(String, String)> {
    parse_properties(&std::fs::read_to_string(path).unwrap_or_default())
}

fn parse_properties(text: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let mut line = line.trim_start().to_owned();
        if line.starts_with(['#', '!']) || line.is_empty() {
            continue;
        }
        while line.chars().rev().take_while(|c| *c == '\\').count() % 2 == 1 {
            line.pop();
            let Some(next) = lines.next() else { break };
            line.push_str(next.trim_start());
        }
        let mut escaped = false;
        let split = line.find(|c: char| {
            let ends = !escaped && (c == '=' || c == ':' || c.is_whitespace());
            escaped = !escaped && c == '\\';
            ends
        });
        let (key, rest) = line.split_at(split.unwrap_or(line.len()));
        let rest = rest.trim_start();
        let value = rest.strip_prefix(['=', ':']).unwrap_or(rest).trim_start();
        found.push((unescaped(key), unescaped(value)));
    }
    found
}

fn unescaped(text: &str) -> String {
    let mut out = String::new();
    let mut characters = text.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            out.push(character);
            continue;
        }
        match characters.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('f') => out.push('\u{c}'),
            Some('u') => {
                let code: String = characters.by_ref().take(4).collect();
                out.extend(u32::from_str_radix(&code, 16).ok().and_then(char::from_u32));
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// The first active proxy of a Maven settings file.
fn maven_proxy(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let document = roxmltree::Document::parse(&text).ok()?;
    let child = |node: roxmltree::Node<'_, '_>, name: &str| {
        node.children()
            .find(|child| child.has_tag_name(name))
            .and_then(|child| child.text())
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
    };
    let proxy = document
        .descendants()
        .filter(|node| node.has_tag_name("proxies"))
        .flat_map(|proxies| proxies.children())
        .filter(|node| node.has_tag_name("proxy"))
        .find(|node| {
            child(*node, "active").is_none_or(|active| !active.eq_ignore_ascii_case("false"))
        })?;
    let host = child(proxy, "host")?;
    let port = child(proxy, "port").unwrap_or_else(|| "8080".to_owned());
    Some(format!("{host}:{port}"))
}

/// The Java system properties set for `tool` at `root`, each with where it is
/// set, a stronger setting after a weaker one of the same name.
fn system_properties(
    tool: BuildTool,
    environment: &SyncEnvironment,
    root: &Path,
) -> Vec<(String, String, String)> {
    let mut set = Vec::new();
    for (source, arguments) in options(tool, environment, root) {
        set.extend(arguments.iter().filter_map(|argument| {
            let (name, value) = argument.strip_prefix("-D")?.split_once('=')?;
            Some((name.to_owned(), value.to_owned(), source.clone()))
        }));
    }
    // Gradle sets what its property files say over its JVM's options.
    if tool == BuildTool::Gradle {
        for path in settings_layers(tool, environment, root).iter().rev() {
            set.extend(properties(path).into_iter().filter_map(|(key, value)| {
                let name = key.strip_prefix("systemProp.")?.to_owned();
                Some((name, value.trim().to_owned(), path.display().to_string()))
            }));
        }
    }
    set
}

/// The value of the system property `name` and where it is set.
fn last_set<'a>(set: &'a [(String, String, String)], name: &str) -> Option<(&'a str, &'a str)> {
    set.iter()
        .rev()
        .find(|(key, ..)| key == name)
        .map(|(_, value, source)| (value.as_str(), source.as_str()))
}

/// The proxy `tool` itself is configured with for `root`. Maven and Gradle
/// read their settings files and Java system properties, not the proxy
/// variables.
pub fn tool_proxy(tool: BuildTool, environment: &SyncEnvironment, root: &Path) -> Option<Proxy> {
    if tool == BuildTool::Maven {
        let settings = settings_layers(tool, environment, root);
        let found = settings.iter().find_map(|path| {
            Some(Proxy {
                address: maven_proxy(path)?,
                source: path.display().to_string(),
            })
        });
        if found.is_some() {
            return found;
        }
    }
    let set = system_properties(tool, environment, root);
    [("https", "443"), ("http", "80")]
        .into_iter()
        .find_map(|(scheme, port)| {
            let (host, source) = last_set(&set, &format!("{scheme}.proxyHost"))?;
            let port =
                last_set(&set, &format!("{scheme}.proxyPort")).map_or(port, |(port, _)| port);
            Some(Proxy {
                address: format!("{host}:{port}"),
                source: source.to_owned(),
            })
        })
}

/// Where the trust store of `tool`'s JVM is set, when something sets one.
pub(super) fn trust_store_source(
    tool: BuildTool,
    environment: &SyncEnvironment,
    root: &Path,
) -> Option<PathBuf> {
    let set = system_properties(tool, environment, root);
    let (_, source) = last_set(&set, "javax.net.ssl.trustStore")?;
    Some(PathBuf::from(source)).filter(|path| path.is_file())
}

fn is_host_port(s: &str, require_port: bool) -> bool {
    if s.is_empty()
        || s.bytes()
            .any(|b| b.is_ascii_whitespace() || b == b'@' || b == b'/')
    {
        return false;
    }
    if let Some(rest) = s.strip_prefix('[') {
        let Some((addr, after)) = rest.split_once(']') else {
            return false;
        };
        if addr.is_empty() {
            return false;
        }
        return if let Some(port) = after.strip_prefix(':') {
            !port.is_empty() && port.parse::<u16>().is_ok()
        } else {
            after.is_empty() && !require_port
        };
    }
    match s.split_once(':') {
        Some((host, port)) => !host.is_empty() && !port.is_empty() && port.parse::<u16>().is_ok(),
        None => !require_port,
    }
}

/// Split a proxy URL value (with or without `scheme://`) into optional
/// `user[:password]` userinfo and `host[:port]` authority, handling both `@`
/// in a trailing path and `/` inside a proxy password without leaking either.
pub(super) fn split_proxy_authority(raw: &str) -> (Option<&str>, &str) {
    let rest = raw.split_once("://").map_or(raw, |(_, rest)| rest);
    let first_seg = rest.split('/').next().unwrap_or_default();
    if let Some((login, host)) = first_seg.rsplit_once('@') {
        return (Some(login), host);
    }
    // Check whether a `/` occurred inside a proxy password before `@host[:port]`.
    if let Some(at) = rest.find('@') {
        let after_at = &rest[at + 1..];
        let host_end = after_at.find('/').unwrap_or(after_at.len());
        let authority_end = at + 1 + host_end;
        let candidate_authority = &rest[..authority_end];
        if let Some((login, host)) = candidate_authority.rsplit_once('@')
            && (!is_host_port(first_seg, false) || is_host_port(host, true))
        {
            return (Some(login), host);
        }
    }
    (None, first_seg)
}

/// The proxy the environment's proxy variables name, without credentials.
pub fn variable_proxy(environment: &SyncEnvironment) -> Option<Proxy> {
    PROXY_VARIABLES.iter().find_map(|&name| {
        let value = environment.var(name)?.to_string_lossy().into_owned();
        let (_, address) = split_proxy_authority(&value);
        if address.is_empty() {
            return None;
        }
        Some(Proxy {
            address: address.to_owned(),
            source: name.to_owned(),
        })
    })
}

/// The secrets the settings files of a build at `root` hold, where
/// `is_secret` says which names hold one.
pub(super) fn settings_secrets(
    environment: &SyncEnvironment,
    root: &Path,
    is_secret: impl Fn(&str) -> bool,
) -> Vec<String> {
    let mut secrets = Vec::new();
    for path in settings_layers(BuildTool::Maven, environment, root) {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        let Ok(document) = roxmltree::Document::parse(&text) else {
            continue;
        };
        for node in document.descendants() {
            let text = |node: roxmltree::Node<'_, '_>, name: &str| {
                node.children()
                    .find(|child| child.has_tag_name(name))
                    .and_then(|child| child.text())
                    .map(|text| text.trim().to_owned())
            };
            if node.has_tag_name("password") || node.has_tag_name("passphrase") {
                secrets.extend(node.text().map(|text| text.trim().to_owned()));
            // A server's HTTP header that carries a token.
            } else if let Some(name) = text(node, "name")
                && (is_secret(&name) || name.to_ascii_lowercase().contains("authorization"))
                && let Some(value) = text(node, "value")
            {
                secrets.extend(value.split_once(' ').map(|(_, token)| token.to_owned()));
                secrets.push(value);
            }
        }
    }
    for path in settings_layers(BuildTool::Gradle, environment, root) {
        for (key, value) in properties(&path) {
            if is_secret(&key) {
                secrets.push(value);
            } else if value.contains("://")
                && let (Some(login), _) = split_proxy_authority(&value)
            {
                // Keep the URL host visible for download failure reports
                // (REQ-1140); only hide the embedded userinfo/password.
                secrets.push(login.to_owned());
                if let Some((_, password)) = login.split_once(':') {
                    secrets.push(password.to_owned());
                }
            }
        }
    }
    // `machine h login u password p`, which Bazel and the Maven wrapper read.
    if let Some(home) = environment.home() {
        for name in [".netrc", "_netrc"] {
            let Ok(netrc) = std::fs::read_to_string(home.join(name)) else {
                continue;
            };
            secrets.extend(netrc_secrets(&netrc));
        }
    }
    secrets
}

fn netrc_secrets(text: &str) -> Vec<String> {
    let mut secrets = Vec::new();
    let mut tokens = netrc_tokens(text).into_iter();
    while let Some(token) = tokens.next() {
        match token.as_str() {
            "machine" | "login" => {
                // Consume the keyword's argument so `login password` does not
                // treat `password` as the next keyword.
                let _ = tokens.next();
            }
            "password" | "account" => {
                if let Some(secret) = tokens.next() {
                    secrets.push(secret);
                }
            }
            _ => {}
        }
    }
    secrets
}

fn netrc_tokens(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut chars = trimmed.chars().peekable();
        while let Some(&c) = chars.peek() {
            if c.is_whitespace() {
                chars.next();
                continue;
            }
            if c == '"' {
                chars.next();
                let mut token = String::new();
                while let Some(ch) = chars.next() {
                    if ch == '\\' {
                        if let Some(escaped) = chars.next() {
                            token.push(escaped);
                        }
                    } else if ch == '"' {
                        break;
                    } else {
                        token.push(ch);
                    }
                }
                if !token.is_empty() {
                    tokens.push(token);
                }
            } else {
                let mut token = String::new();
                while let Some(&ch) = chars.peek() {
                    if ch.is_whitespace() {
                        break;
                    }
                    token.push(ch);
                    chars.next();
                }
                if !token.is_empty() {
                    tokens.push(token);
                }
            }
        }
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn environment(variables: &[(&str, &str)]) -> SyncEnvironment {
        variables.iter().copied().collect()
    }

    fn proxy(tool: BuildTool, environment: &SyncEnvironment, root: &Path) -> (String, String) {
        let proxy = tool_proxy(tool, environment, root).expect("a proxy");
        (proxy.address, proxy.source)
    }

    /// REQ-1140: a user `gradle.properties` that sets no proxy doesn't hide
    /// the project's, and each name comes from the strongest layer with it.
    #[test]
    fn gradle_layers_merge_by_precedence() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        let user = dir.path().join("home/.gradle/gradle.properties");
        write(&user, "repoUser=me\n");
        write(
            &root.join("gradle.properties"),
            "systemProp.https.proxyHost = project-proxy\nsystemProp.https.proxyPort:2\n",
        );
        let environment = environment(&[
            ("HOME", dir.path().join("home").to_str().unwrap()),
            ("GRADLE_OPTS", "\"-Dhttps.proxyHost=option-proxy\" -Xmx1g"),
            ("HTTPS_PROXY", "http://u:p@env-proxy:3/"),
        ]);
        let project = root.join("gradle.properties").display().to_string();
        assert_eq!(
            proxy(BuildTool::Gradle, &environment, &root),
            ("project-proxy:2".into(), project)
        );
        assert_eq!(
            settings_file(BuildTool::Gradle, &environment, &root),
            Some(user.clone())
        );
        write(&user, "systemProp.https.proxyHost=user-proxy\n");
        assert_eq!(
            proxy(BuildTool::Gradle, &environment, &root).0,
            "user-proxy:2"
        );
        assert_eq!(
            variable_proxy(&environment).map(|p| p.address).as_deref(),
            Some("env-proxy:3")
        );
    }

    /// A quoted settings path with a space, and the global settings' proxy
    /// when the user's sets none.
    #[test]
    fn maven_arguments_keep_quoted_paths() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        let proxy_of = |host: &str| {
            format!(
                "<settings><proxies><proxy><host>{host}</host><port>1</port></proxy></proxies></settings>"
            )
        };
        write(&dir.path().join("my files/user.xml"), "<settings/>");
        write(
            &dir.path().join("maven/conf/settings.xml"),
            &proxy_of("global"),
        );
        let user = dir.path().join("my files/user.xml");
        let args = format!("-B -s \"{}\"", user.display());
        let environment = environment(&[
            ("HOME", dir.path().to_str().unwrap()),
            ("MAVEN_HOME", dir.path().join("maven").to_str().unwrap()),
            ("MAVEN_ARGS", &args),
        ]);
        assert_eq!(
            settings_file(BuildTool::Maven, &environment, &root),
            Some(user.clone())
        );
        assert_eq!(proxy(BuildTool::Maven, &environment, &root).0, "global:1");
        write(&user, &proxy_of("user"));
        assert_eq!(proxy(BuildTool::Maven, &environment, &root).0, "user:1");

        assert_eq!(
            config_words("-s\nsome dir/a.xml\n--global-settings other dir/b.xml\n-B -q"),
            [
                "-s",
                "some dir/a.xml",
                "--global-settings",
                "other dir/b.xml",
                "-B",
                "-q"
            ]
        );
    }

    #[test]
    fn properties_read_continuations_and_escapes() {
        assert_eq!(
            parse_properties("a=one\\\n   two\n# c\nb\\:c  d\\ne\nf : \\u0041\n"),
            [
                ("a".into(), "onetwo".into()),
                ("b:c".into(), "d\ne".into()),
                ("f".into(), "A".into()),
            ]
        );
    }

    #[test]
    fn maven_settings_uses_first_flag_and_variable_proxy_handles_slash_in_password_and_at_in_path()
    {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first.xml");
        let second = dir.path().join("second.xml");
        write(&first, "<settings/>");
        write(&second, "<settings/>");
        let args = format!("-s {} -s {}", first.display(), second.display());
        let env = environment(&[
            ("HOME", dir.path().to_str().unwrap()),
            ("MAVEN_ARGS", &args),
            ("HTTPS_PROXY", "http://u:p@proxy.corp:8080/path@with@at"),
        ]);
        assert_eq!(
            settings_file(BuildTool::Maven, &env, dir.path()),
            Some(first)
        );
        assert_eq!(
            variable_proxy(&env).map(|p| p.address),
            Some("proxy.corp:8080".to_owned())
        );

        let slash_pass = environment(&[(
            "HTTPS_PROXY",
            "http://alice:p/ass@proxy.corp:8080/path@with@at",
        )]);
        assert_eq!(
            variable_proxy(&slash_pass).map(|p| p.address),
            Some("proxy.corp:8080".to_owned())
        );
        assert_eq!(
            split_proxy_authority("http://alice:p/ass@proxy.corp:8080/path@with@at"),
            (Some("alice:p/ass"), "proxy.corp:8080")
        );

        // Plain URL property in gradle.properties must NOT be treated as a secret
        // so download reports still name the host (REQ-1140).
        write(
            &dir.path().join("gradle.properties"),
            "repoUrl=https://repo.example/maven\nauthUrl=https://bot:pw123@auth.example/maven\n",
        );
        let found = settings_secrets(&env, dir.path(), |_| false);
        assert!(
            !found.iter().any(|s| s.contains("repo.example")),
            "{found:?}"
        );
        assert!(found.iter().any(|s| s == "pw123"), "{found:?}");

        let secrets = netrc_secrets(
            "machine repo.example login password password \"my secret pass\" account acct1\n",
        );
        assert_eq!(secrets, vec!["my secret pass", "acct1"]);
    }
}
