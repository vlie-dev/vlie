// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Neovim client's checks: the headless specs, what the published plugin
//! copies from the repository, the grammar build and the end-to-end run.
//!
//! `VLIE_TEST_NVIM` names the Neovim to test, `VLIE_TEST_BINARY` the `vlie`
//! (default: the workspace's debug or release build).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::LazyLock;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use regex::Regex;
use serde_json::{Map, Value};

use super::{
    Cases, ClientTestArgs, EditorHost, Outcome, Prerequisites, missing, path_with_first, read,
    required,
};

/// The kinds the LSP itself defines, which need no highlight link.
const LSP_TOKEN_TYPES: &str = "namespace type class enum interface struct typeParameter \
    parameter variable property enumMember event function method macro keyword modifier comment \
    string number regexp operator decorator";
const LSP_TOKEN_MODIFIERS: &str = "declaration definition readonly static deprecated abstract \
    async modification documentation defaultLibrary";

/// What `editors/neovim/e2e.lua` prints once every step of it passed.
const E2E_DONE: &str = "Vlie dependency navigation and the deliberate diagnostic arrived";

fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("a constant pattern compiles")
}

fn env_path(host: &dyn EditorHost, name: &str) -> Option<PathBuf> {
    host.env(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn nvim(host: &dyn EditorHost) -> Option<PathBuf> {
    env_path(host, "VLIE_TEST_NVIM").or_else(|| host.find("nvim"))
}

/// The built `vlie` to test, if there is one.
fn server(host: &mut dyn EditorHost, root: &Path) -> Result<Option<PathBuf>> {
    if let Some(binary) = env_path(host, "VLIE_TEST_BINARY") {
        return Ok(Some(host.absolute(&binary)?));
    }
    let name = if cfg!(windows) { "vlie.exe" } else { "vlie" };
    Ok(["debug", "release"]
        .iter()
        .map(|profile| root.join("target").join(profile).join(name))
        .find(|binary| host.files().file_len(binary).is_some()))
}

/// The JDK `java` runs, found before a spec gets its own XDG directories.
fn java_home(host: &mut dyn EditorHost) -> Result<Option<OsString>> {
    if let Some(home) = host.env("JAVA_HOME").filter(|home| !home.is_empty()) {
        return Ok(Some(home));
    }
    let Some(java) = host.find("java") else {
        return Ok(None);
    };
    let mut command = Command::new(java);
    command.args(["-XshowSettings:properties", "-version"]);
    let shown = host.execute(&mut command, Duration::from_secs(60))?;
    ensure!(shown.status.success(), "java -version: {}", shown.stderr);
    Ok(pattern(r"(?m)^\s*java\.home = (.+)$")
        .captures(&shown.stderr)
        .map(|found| found[1].trim().to_owned())
        .filter(|home| !home.is_empty())
        .map(OsString::from))
}

/// The tools the specs need, found before any case runs. Looking costs no
/// process.
pub struct Tools {
    /// Neovim executable, when available.
    pub nvim: Option<PathBuf>,
    /// Built Vlie server, when available.
    pub server: Option<PathBuf>,
}

/// Runs the selected Neovim specs and manifest checks.
///
/// # Errors
/// Returns an error when the command cannot initialize its checks.
pub fn run_specs(
    host: &mut dyn EditorHost,
    root: &Path,
    args: &ClientTestArgs,
) -> Result<ExitCode> {
    let mut output = std::io::stdout();
    let mut error = std::io::stderr();
    let mut cases = Cases::new(args, required(host), &mut output, &mut error);
    let required = cases.prerequisites();
    let tools = Tools {
        nvim: nvim(host),
        server: server(host, root)?,
    };
    let parsers = host.env("VLIE_TEST_PARSERS").filter(|p| !p.is_empty());
    let plugins = host
        .env("VLIE_TEST_PLUGINS")
        .is_some_and(|plugins| !plugins.is_empty());
    let mut spec = |name: &str, needs_server: bool, extra: &[(&str, &OsString)]| {
        run_spec(
            host,
            root,
            required,
            &tools,
            Spec {
                name,
                needs_server,
                extra,
            },
        )
    };
    cases.case("Specs.test_units", || spec("unit", false, &[]));
    cases.case("Specs.test_input", || spec("input", false, &[]));
    cases.case("Specs.test_client", || spec("client", true, &[]));
    cases.case("Specs.test_trust", || spec("trust", true, &[]));
    cases.case("Specs.test_workspace", || spec("workspace", true, &[]));
    cases.case("Specs.test_completion", || spec("completion", true, &[]));
    cases.case("Specs.test_treesitter", || {
        let Some(parsers) = &parsers else {
            return missing(
                required,
                "VLIE_TEST_PARSERS (cargo xtask editor-test neovim-parsers)",
            );
        };
        if !plugins {
            return missing(required, "VLIE_TEST_PLUGINS (nvim-treesitter)");
        }
        spec("treesitter", false, &[("VLIE_TEST_PARSERS", parsers)])
    });
    cases.case("Manifests.test_grammar_pins", || {
        check_grammar_pins(
            &read(host, &root.join("grammars/tree-sitter/pins.toml"))?,
            &read(host, &root.join("editors/neovim/lua/vlie/pins.lua"))?,
        )?;
        Ok(Outcome::Passed)
    });
    cases.case("Manifests.test_version", || {
        check_version(
            &read(host, &root.join("Cargo.toml"))?,
            &read(host, &root.join("editors/neovim/lua/vlie/version.lua"))?,
        )?;
        Ok(Outcome::Passed)
    });
    cases.case("Manifests.test_settings_schema", || {
        let Some(binary) = &tools.server else {
            return missing(required, "a built vlie");
        };
        let mut command = Command::new(binary);
        command
            .args(["lsp", "--settings-schema"])
            .env("VLIE_NO_DAEMON", "1");
        let shown = host.execute(&mut command, Duration::from_secs(60))?;
        ensure!(
            shown.status.success(),
            "vlie lsp --settings-schema: {}",
            shown.stderr
        );
        check_settings(SettingsSources {
            server: &shown.stdout,
            vscode_schema: &read(
                host,
                &root.join("editors/vscode/schema/settings.schema.json"),
            )?,
            lua: &read(host, &root.join("editors/neovim/lua/vlie/settings.lua"))?,
            manifest: &read(host, &root.join("editors/vscode/package.json"))?,
        })?;
        Ok(Outcome::Passed)
    });
    cases.case("Manifests.test_semantic_legend", || {
        check_semantic_legend(
            &read(
                host,
                &root.join("crates/ide/vlie-ide-semantic-tokens/src/lib.rs"),
            )?,
            &read(host, &root.join("editors/neovim/lua/vlie/highlights.lua"))?,
            &read(host, &root.join("editors/neovim/doc/vlie.txt"))?,
        )?;
        Ok(Outcome::Passed)
    });
    Ok(cases.finish())
}

/// One Neovim test case and its additional environment entries.
#[derive(Copy, Clone)]
pub struct Spec<'a> {
    /// Basename of the Lua spec file.
    pub name: &'a str,
    /// Whether a built Vlie server is required.
    pub needs_server: bool,
    /// Additional environment entries for this spec.
    pub extra: &'a [(&'a str, &'a OsString)],
}

/// Runs one spec in a fresh Neovim. The JDK is looked up only once its
/// prerequisites are there.
///
/// # Errors
/// Returns an error on prerequisite, startup, or spec failure.
pub fn run_spec(
    host: &mut dyn EditorHost,
    root: &Path,
    required: Prerequisites,
    tools: &Tools,
    spec: Spec<'_>,
) -> Result<Outcome> {
    let Spec {
        name,
        needs_server,
        extra,
    } = spec;
    let Some(nvim) = &tools.nvim else {
        return missing(required, "Neovim");
    };
    let binary = &tools.server;
    if needs_server && binary.is_none() {
        return missing(required, "a built vlie");
    }
    let java_home = java_home(host)?;
    let client = root.join("editors/neovim");
    let scratch = host.scratch("vlie-nvim-")?;
    let work = scratch.path();
    let mut command = Command::new(nvim);
    command
        .args(["--headless", "-u", "NONE", "-i", "NONE", "-l"])
        .arg(client.join("test/spec").join(format!("{name}.lua")))
        .current_dir(work)
        .env("VLIE_TEST_ROOT", &client)
        .env("VLIE_TEST_WORK", work)
        .env("VLIE_NO_DAEMON", "1")
        .env("VLIE_TEST_XTASK", host.current_exe()?);
    for kind in ["config", "data", "state", "cache"] {
        command.env(format!("XDG_{}_HOME", kind.to_uppercase()), work.join(kind));
    }
    for (key, value) in extra {
        command.env(key, value);
    }
    if let Some(home) = java_home {
        command.env("JAVA_HOME", home);
    }
    if let Some(binary) = binary {
        command.env("VLIE_TEST_BINARY", binary);
        let directory = binary.parent().context("the server has a directory")?;
        command.env("PATH", path_with_first(host, directory)?);
    }
    let finished = host.execute(&mut command, Duration::from_secs(600))?;
    // Checked while `work` still exists, so a failure to remove it can't hide
    // the spec's own.
    let completed = finished
        .stdout
        .lines()
        .chain(finished.stderr.lines())
        .any(|line| line.split_whitespace().next() == Some("SPEC-DONE"));
    ensure!(
        finished.status.success() && completed,
        "{name}.lua exited {}\n{}\n{}",
        finished.status,
        finished.stdout,
        finished.stderr
    );
    Ok(Outcome::Passed)
}

fn load_toml(host: &mut dyn EditorHost, path: &Path) -> Result<toml::Table> {
    toml::from_str(&read(host, path)?).with_context(|| format!("parsing {}", path.display()))
}

/// `lua/vlie/pins.lua` repeats `grammars/tree-sitter/pins.toml`.
/// Checks that the plugin repeats the pinned grammar revisions.
///
/// # Errors
/// Reports malformed pins or an inconsistent Lua grammar declaration.
pub fn check_grammar_pins(pins: &str, lua: &str) -> Result<()> {
    let pins: toml::Table = toml::from_str(pins).context("parsing pins.toml")?;
    for (language, pin) in pins_of(&pins)? {
        let language_pattern = regex::escape(language);
        let block = Regex::new(&format!(r"(?s)\b{language_pattern} = \{{(.*?)\n  \}}"))?
            .captures(lua)
            .with_context(|| format!("pins.lua has no block for {language}"))?;
        let block = &block[1];
        for (key, field) in [("url", "repository"), ("revision", "commit")] {
            let value = pin_field(pin, field)?;
            ensure!(
                block
                    .lines()
                    .map(str::trim)
                    .any(|line| line.trim_end_matches(',') == format!("{key} = '{value}'")),
                "pins.lua's {language} block lacks {key} = '{value}'"
            );
        }
    }
    Ok(())
}

fn pins_of(pins: &toml::Table) -> Result<&toml::Table> {
    pins.get("grammars")
        .and_then(toml::Value::as_table)
        .context("pins.toml has no [grammars]")
}

fn pin_field<'a>(pin: &'a toml::Value, field: &str) -> Result<&'a str> {
    pin.get(field)
        .and_then(toml::Value::as_str)
        .with_context(|| format!("a pin has no {field}"))
}

/// `lua/vlie/version.lua` returns the workspace version.
/// Checks that the plugin reports the workspace version.
///
/// # Errors
/// Reports a malformed workspace manifest or different plugin version.
pub fn check_version(cargo: &str, lua: &str) -> Result<()> {
    let cargo: toml::Table = toml::from_str(cargo).context("parsing Cargo.toml")?;
    let version = cargo
        .get("workspace")
        .and_then(|workspace| workspace.get("package"))
        .and_then(|package| package.get("version"))
        .and_then(toml::Value::as_str)
        .context("Cargo.toml has no workspace version")?;
    ensure!(
        lua.lines()
            .map(str::trim)
            .filter(|line| line.starts_with("return "))
            .eq([format!("return '{version}'")]),
        "version.lua doesn't return '{version}'"
    );
    Ok(())
}

/// The type of a setting and the values it allows.
pub type Kind = (String, Option<Vec<String>>);

/// The kinds of a Lua table of `settings.lua`, as JSON schema says them.
///
/// # Errors
/// Reports a missing table or invalid or duplicate setting.
pub fn lua_table(lua: &str, name: &str) -> Result<BTreeMap<String, Kind>> {
    static ENTRY: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"^\['([\w.]+)'\]\s*=\s*('\w+'|\{[^}]*\})\s*,?$"));
    let name_pattern = regex::escape(name);
    let body = Regex::new(&format!(r"(?ms)^M\.{name_pattern} = \{{(.*?)^\}}"))?
        .captures(lua)
        .with_context(|| format!("settings.lua has no M.{name}"))?;
    let mut found = BTreeMap::new();
    for line in body[1]
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("--"))
    {
        let entry = ENTRY
            .captures(line)
            .with_context(|| format!("invalid setting declaration `{line}`"))?;
        let value = &entry[2];
        let kind = if let Some(list) = value
            .strip_prefix('{')
            .and_then(|value| value.strip_suffix('}'))
        {
            let values: Option<Vec<String>> = list
                .split(',')
                .map(str::trim)
                .map(|value| {
                    value
                        .strip_prefix('\'')
                        .and_then(|value| value.strip_suffix('\''))
                        .map(str::to_owned)
                })
                .collect();
            (
                "string".to_owned(),
                Some(values.context("invalid setting enum")?),
            )
        } else {
            let kind = value.trim_matches('\'');
            (
                if kind == "table" { "object" } else { kind }.to_owned(),
                None,
            )
        };
        let key = entry[1].to_owned();
        ensure!(
            found.insert(key, kind).is_none(),
            "a duplicate setting {}",
            &entry[1]
        );
    }
    Ok(found)
}

/// The kinds of the settings `keys` name in a JSON schema's `properties`.
fn json_kinds<'a>(
    properties: &Map<String, Value>,
    keys: impl IntoIterator<Item = &'a String>,
) -> Result<BTreeMap<String, Kind>> {
    keys.into_iter()
        .map(|key| {
            let property = properties
                .get(&format!("vlie.{key}"))
                .with_context(|| format!("the schema has no vlie.{key}"))?;
            let kind = property
                .get("type")
                .and_then(Value::as_str)
                .with_context(|| format!("vlie.{key} has no type"))?;
            let allowed = property
                .get("enum")
                .and_then(Value::as_array)
                .map(|values| {
                    values
                        .iter()
                        .map(|value| value.as_str().map(str::to_owned))
                        .collect::<Option<Vec<_>>>()
                        .with_context(|| format!("vlie.{key} has a non-string enum"))
                })
                .transpose()?;
            Ok((key.clone(), (kind.to_owned(), allowed)))
        })
        .collect()
}

fn properties_of(schema: &Value) -> Result<&Map<String, Value>> {
    schema
        .get("properties")
        .and_then(Value::as_object)
        .context("a schema without properties")
}

/// The four source texts whose settings definitions must agree.
#[derive(Copy, Clone)]
pub struct SettingsSources<'a> {
    /// The schema returned by the running server.
    pub server: &'a str,
    /// VS Code's checked-in copy of the server schema.
    pub vscode_schema: &'a str,
    /// Neovim's settings tables.
    pub lua: &'a str,
    /// VS Code's client manifest.
    pub manifest: &'a str,
}

/// The server's schema must equal VS Code's, and the settings tables of
/// `settings.lua` must agree with it and with the VS Code manifest.
///
/// # Errors
/// Returns a parse error or the first settings mismatch.
pub fn check_settings(sources: SettingsSources<'_>) -> Result<()> {
    let schema: Value = serde_json::from_str(sources.server).context("the server's schema")?;
    let vscode: Value = serde_json::from_str(sources.vscode_schema)?;
    ensure!(
        schema == vscode,
        "the server's schema differs from VS Code's"
    );
    let lua = sources.lua;
    let server_properties = properties_of(&schema)?;
    let keys: Vec<String> = server_properties
        .keys()
        .map(|key| key.strip_prefix("vlie.").unwrap_or(key).to_owned())
        .collect();
    ensure!(
        lua_table(lua, "schema")? == json_kinds(server_properties, &keys)?,
        "M.schema differs from the server's schema"
    );
    let manifest: Value = serde_json::from_str(sources.manifest)?;
    let contributed = manifest
        .pointer("/contributes/configuration")
        .context("package.json contributes no configuration")?;
    let mut properties = Map::new();
    for section in contributed
        .as_array()
        .map_or_else(|| vec![contributed], |sections| sections.iter().collect())
    {
        properties.extend(properties_of(section)?.clone());
    }
    let client = lua_table(lua, "client_schema")?;
    ensure!(
        client == json_kinds(&properties, client.keys())?,
        "M.client_schema differs from the VS Code manifest"
    );
    Ok(())
}

/// Every entry of the server's legend past the LSP's has a highlight link.
/// Checks highlight mappings against the shared semantic legend.
///
/// # Errors
/// Reports a missing token, modifier, highlight link, or documented
/// kind.
pub fn check_semantic_legend(source: &str, highlights: &str, help: &str) -> Result<()> {
    let legend = |name: &str| -> Result<Vec<String>> {
        let body = Regex::new(&format!(r"(?s)pub const {name}: &\[&str\] = &\[(.*?)\];"))?
            .captures(source)
            .with_context(|| format!("semantic_tokens.rs has no {name}"))?;
        Ok(pattern(r#""(\w+)""#)
            .captures_iter(&body[1])
            .map(|word| word[1].to_owned())
            .collect())
    };
    let past = |names: Vec<String>, known: &str| -> Vec<String> {
        names
            .into_iter()
            .filter(|name| !known.split_whitespace().any(|known| known == name))
            .collect()
    };
    let groups = past(legend("TOKEN_TYPES")?, LSP_TOKEN_TYPES)
        .into_iter()
        .map(|name| format!("@lsp.type.{name}"))
        .chain(
            past(legend("TOKEN_MODIFIERS")?, LSP_TOKEN_MODIFIERS)
                .into_iter()
                .map(|name| format!("@lsp.mod.{name}")),
        );
    for group in groups {
        ensure!(
            highlights
                .lines()
                .map(str::trim)
                .any(|line| line.starts_with(&format!("['{group}'] = '"))),
            "highlights.lua has no link for {group}"
        );
        ensure!(help.contains(&group), "doc/vlie.txt doesn't name {group}");
    }
    Ok(())
}

/// Builds the pinned grammars into `<out>/parser/vlie_<language>.so`.
///
/// # Errors
/// Returns an error on invalid pins, filesystem, fetch, or build failure.
pub fn build_parsers(host: &mut dyn EditorHost, root: &Path, out: &Path) -> Result<()> {
    let out = host.absolute(out)?.join("parser");
    host.files().create_dir_all(&out)?;
    let pins = load_toml(host, &root.join("grammars/tree-sitter/pins.toml"))?;
    for (language, pin) in pins_of(&pins)? {
        let repository = pin_field(pin, "repository")?;
        let commit = pin_field(pin, "commit")?;
        let scratch = host.scratch(&format!("vlie-grammar-{language}-"))?;
        let source = scratch.path();
        let mut git = |arguments: &[&str]| -> Result<()> {
            let mut command = Command::new("git");
            command.arg("-C").arg(source).args(arguments);
            let status = host.status(&mut command)?;
            ensure!(status.success(), "git {} failed", arguments.join(" "));
            Ok(())
        };
        git(&["init", "-q"])?;
        git(&["fetch", "-q", "--depth", "1", repository, commit])?;
        git(&["checkout", "-q", "FETCH_HEAD"])?;
        let src = source.join("src");
        let parser = src.join("parser.c");
        ensure!(
            host.files().file_len(&parser).is_some(),
            "{language} grammar has no parser.c"
        );
        let mut units = vec![parser];
        let scanner = src.join("scanner.c");
        if host.files().file_len(&scanner).is_some() {
            units.push(scanner);
        }
        let mut command = Command::new("cc");
        command
            .args(["-shared", "-fPIC", "-O2"])
            .arg(format!("-I{}", src.display()))
            .args(&units)
            .arg("-o")
            .arg(out.join(format!("vlie_{language}.so")));
        let status = host.status(&mut command)?;
        ensure!(status.success(), "cc failed for {language}");
    }
    Ok(())
}

/// Runs the installed Neovim client against fresh copies of the shared
/// fixtures.
///
/// # Errors
/// Returns the first fixture or editor failure.
pub fn run_e2e(host: &mut dyn EditorHost, root: &Path) -> Result<()> {
    let client = root.join("editors/neovim");
    let fixtures =
        env_path(host, "VLIE_E2E_FIXTURES").unwrap_or_else(|| root.join("editors/vscode/test/e2e"));
    let binaries = match env_path(host, "VLIE_E2E_BINARY") {
        Some(binary) => binary
            .parent()
            .context("VLIE_E2E_BINARY has a directory")?
            .to_path_buf(),
        None => root.join("target/release"),
    };
    let nvim = env_path(host, "VLIE_TEST_NVIM").unwrap_or_else(|| PathBuf::from("nvim"));
    for name in ["maven", "gradle"] {
        run_e2e_project(host, &nvim, &client, &fixtures.join(name), &binaries)?;
    }
    Ok(())
}

/// Runs the end-to-end script of `client` in `nvim` on a fresh copy of
/// `fixture`, with the `vlie` of the directory `binaries`.
/// Runs an end-to-end fixture in an isolated editor process.
///
/// # Errors
/// Reports an unavailable fixture, editor error, or incomplete end-to-
/// end run.
pub fn run_e2e_project(
    host: &mut dyn EditorHost,
    nvim: &Path,
    client: &Path,
    fixture: &Path,
    binaries: &Path,
) -> Result<()> {
    let name = fixture
        .file_name()
        .context("a fixture has a name")?
        .to_string_lossy();
    let scratch = host.scratch(&format!("vlie-nvim-{name}-"))?;
    let directory = scratch.path();
    let workspace = directory.join("workspace");
    host.files().copy_tree(fixture, &workspace)?;
    let mut command = Command::new(nvim);
    command
        .args(["--headless", "-u", "NONE", "-i", "NONE", "-l"])
        .arg(client.join("e2e.lua"))
        .current_dir(&workspace)
        .env("VLIE_NVIM_CLIENT", client)
        .env("XDG_DATA_HOME", directory.join("data"))
        .env("XDG_STATE_HOME", directory.join("state"))
        .env("VLIE_E2E_PROJECT", &workspace)
        .env("PATH", path_with_first(host, binaries)?);
    let finished = host.execute(&mut command, Duration::from_secs(360))?;
    let completed = finished
        .stdout
        .lines()
        .chain(finished.stderr.lines())
        .any(|line| line.trim() == E2E_DONE);
    let output = format!("{}{}", finished.stdout, finished.stderr);
    let _ = writeln!(std::io::stdout(), "{}", output.trim_end());
    ensure!(
        finished.status.success() && completed,
        "the {name} end-to-end run ended with {} and {} its end",
        finished.status,
        if completed { "reached" } else { "didn't reach" }
    );
    Ok(())
}
