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
    Cases, ClientTestArgs, Outcome, copy_tree, find_on_path, missing, path_with_first, read,
    run_within,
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

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn nvim() -> Option<PathBuf> {
    env_path("VLIE_TEST_NVIM").or_else(|| find_on_path("nvim"))
}

/// The built `vlie` to test, if there is one.
fn server(root: &Path) -> Result<Option<PathBuf>> {
    if let Some(binary) = env_path("VLIE_TEST_BINARY") {
        return Ok(Some(std::path::absolute(binary)?));
    }
    let name = if cfg!(windows) { "vlie.exe" } else { "vlie" };
    Ok(["debug", "release"]
        .iter()
        .map(|profile| root.join("target").join(profile).join(name))
        .find(|binary| binary.is_file()))
}

/// The JDK `java` runs, found before a spec gets its own XDG directories.
fn java_home() -> Result<Option<OsString>> {
    if let Some(home) = std::env::var_os("JAVA_HOME").filter(|home| !home.is_empty()) {
        return Ok(Some(home));
    }
    let Some(java) = find_on_path("java") else {
        return Ok(None);
    };
    let mut command = Command::new(java);
    command.args(["-XshowSettings:properties", "-version"]);
    let shown = run_within(&mut command, Duration::from_secs(60), true)?;
    Ok(pattern(r"java\.home = (.+)")
        .captures(&shown.stderr)
        .map(|found| OsString::from(found[1].trim())))
}

/// The tools the specs need, found before any case runs. Looking costs no
/// process.
struct Tools {
    nvim: Option<PathBuf>,
    server: Option<PathBuf>,
}

pub(super) fn run_specs(root: &Path, args: &ClientTestArgs) -> Result<ExitCode> {
    let mut cases = Cases::new(args);
    let required = cases.required();
    let tools = Tools {
        nvim: nvim(),
        server: server(root)?,
    };
    let spec = |name: &str, needs_server: bool, extra: &[(&str, &OsString)]| {
        run_spec(root, required, &tools, java_home, name, needs_server, extra)
    };
    cases.case("Specs.test_units", || spec("unit", false, &[]));
    cases.case("Specs.test_input", || spec("input", false, &[]));
    cases.case("Specs.test_client", || spec("client", true, &[]));
    cases.case("Specs.test_trust", || spec("trust", true, &[]));
    cases.case("Specs.test_workspace", || spec("workspace", true, &[]));
    cases.case("Specs.test_completion", || spec("completion", true, &[]));
    cases.case("Specs.test_treesitter", || {
        let Some(parsers) = std::env::var_os("VLIE_TEST_PARSERS").filter(|p| !p.is_empty()) else {
            return missing(
                required,
                "VLIE_TEST_PARSERS (cargo xtask editor-test neovim-parsers)",
            );
        };
        if std::env::var_os("VLIE_TEST_PLUGINS").is_none_or(|plugins| plugins.is_empty()) {
            return missing(required, "VLIE_TEST_PLUGINS (nvim-treesitter)");
        }
        spec("treesitter", false, &[("VLIE_TEST_PARSERS", &parsers)])
    });
    cases.case("Manifests.test_grammar_pins", || {
        check_grammar_pins(root)?;
        Ok(Outcome::Passed)
    });
    cases.case("Manifests.test_version", || {
        check_version(root)?;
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
        let shown = run_within(&mut command, Duration::from_secs(60), true)?;
        ensure!(
            shown.status.success(),
            "vlie lsp --settings-schema: {}",
            shown.stderr
        );
        check_settings(root, &shown.stdout)?;
        Ok(Outcome::Passed)
    });
    cases.case("Manifests.test_semantic_legend", || {
        check_semantic_legend(root)?;
        Ok(Outcome::Passed)
    });
    Ok(cases.finish())
}

/// Runs one spec in a fresh Neovim. The JDK is looked up only once the spec's
/// tools are there, so a missing tool skips it before Java is asked.
fn run_spec(
    root: &Path,
    required: bool,
    tools: &Tools,
    java_home: impl FnOnce() -> Result<Option<OsString>>,
    name: &str,
    needs_server: bool,
    extra: &[(&str, &OsString)],
) -> Result<Outcome> {
    let Some(nvim) = &tools.nvim else {
        return missing(required, "Neovim");
    };
    let binary = &tools.server;
    if needs_server && binary.is_none() {
        return missing(required, "a built vlie");
    }
    let java_home = java_home()?;
    let client = root.join("editors/neovim");
    let scratch = tempfile::Builder::new().prefix("vlie-nvim-").tempdir()?;
    let work = scratch.path().canonicalize()?;
    let mut command = Command::new(nvim);
    command
        .args(["--headless", "-u", "NONE", "-i", "NONE", "-l"])
        .arg(client.join("test/spec").join(format!("{name}.lua")))
        .current_dir(&work)
        .env("VLIE_TEST_ROOT", &client)
        .env("VLIE_TEST_WORK", &work)
        .env("VLIE_NO_DAEMON", "1")
        .env("VLIE_TEST_XTASK", std::env::current_exe()?);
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
        command.env("PATH", path_with_first(directory)?);
    }
    let finished = run_within(&mut command, Duration::from_secs(600), true)?;
    // Checked while `work` still exists, so a failure to remove it can't hide
    // the spec's own.
    let output = format!("{}{}", finished.stdout, finished.stderr);
    ensure!(
        finished.status.success() && output.contains("SPEC-DONE"),
        "{name}.lua exited {}\n{}\n{}",
        finished.status,
        finished.stdout,
        finished.stderr
    );
    Ok(Outcome::Passed)
}

fn load_toml(path: &Path) -> Result<toml::Table> {
    toml::from_str(&read(path)?).with_context(|| format!("parsing {}", path.display()))
}

/// `lua/vlie/pins.lua` repeats `grammars/tree-sitter/pins.toml`.
fn check_grammar_pins(root: &Path) -> Result<()> {
    let pins = load_toml(&root.join("grammars/tree-sitter/pins.toml"))?;
    let lua = read(&root.join("editors/neovim/lua/vlie/pins.lua"))?;
    for (language, pin) in pins_of(&pins)? {
        let block = Regex::new(&format!(r"(?s)\b{language} = \{{(.*?)\n  \}}"))?
            .captures(&lua)
            .with_context(|| format!("pins.lua has no block for {language}"))?;
        let block = &block[1];
        for (key, field) in [("url", "repository"), ("revision", "commit")] {
            let value = pin_field(pin, field)?;
            ensure!(
                block.contains(&format!("{key} = '{value}'")),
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
fn check_version(root: &Path) -> Result<()> {
    let cargo = load_toml(&root.join("Cargo.toml"))?;
    let version = cargo
        .get("workspace")
        .and_then(|workspace| workspace.get("package"))
        .and_then(|package| package.get("version"))
        .and_then(toml::Value::as_str)
        .context("Cargo.toml has no workspace version")?;
    let lua = read(&root.join("editors/neovim/lua/vlie/version.lua"))?;
    ensure!(
        lua.contains(&format!("return '{version}'")),
        "version.lua doesn't return '{version}'"
    );
    Ok(())
}

/// The type of a setting and the values it allows.
type Kind = (String, Option<Vec<String>>);

/// The kinds of a Lua table of `settings.lua`, as JSON schema says them.
fn lua_table(lua: &str, name: &str) -> Result<BTreeMap<String, Kind>> {
    static ENTRY: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"\['([\w.]+)'\] = ('\w+'|\{[^}]*\})"));
    static WORD: LazyLock<Regex> = LazyLock::new(|| pattern(r"'(\w+)'"));
    let body = Regex::new(&format!(r"(?s)M\.{name} = \{{(.*?)\n\}}"))?
        .captures(lua)
        .with_context(|| format!("settings.lua has no M.{name}"))?;
    let mut found = BTreeMap::new();
    for entry in ENTRY.captures_iter(&body[1]) {
        let values: Vec<String> = WORD
            .captures_iter(&entry[2])
            .map(|word| word[1].to_owned())
            .collect();
        let kind = if entry[2].starts_with('{') {
            ("string".to_owned(), Some(values))
        } else {
            let first = values.first().context("a setting without a kind")?;
            let kind = if first == "table" { "object" } else { first };
            (kind.to_owned(), None)
        };
        found.insert(entry[1].to_owned(), kind);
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

/// The server's schema, which `vlie lsp --settings-schema` printed, must
/// equal VS Code's, and the settings tables of `settings.lua` must agree with
/// it and with the VS Code manifest.
fn check_settings(root: &Path, server_schema: &str) -> Result<()> {
    let schema: Value = serde_json::from_str(server_schema).context("the server's schema")?;
    let vscode: Value = serde_json::from_str(&read(
        &root.join("editors/vscode/schema/settings.schema.json"),
    )?)?;
    ensure!(
        schema == vscode,
        "the server's schema differs from VS Code's"
    );
    let lua = read(&root.join("editors/neovim/lua/vlie/settings.lua"))?;
    let server_properties = properties_of(&schema)?;
    let keys: Vec<String> = server_properties
        .keys()
        .map(|key| key.strip_prefix("vlie.").unwrap_or(key).to_owned())
        .collect();
    ensure!(
        lua_table(&lua, "schema")? == json_kinds(server_properties, &keys)?,
        "M.schema differs from the server's schema"
    );
    let manifest: Value = serde_json::from_str(&read(&root.join("editors/vscode/package.json"))?)?;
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
    let client = lua_table(&lua, "client_schema")?;
    ensure!(
        client == json_kinds(&properties, client.keys())?,
        "M.client_schema differs from the VS Code manifest"
    );
    Ok(())
}

/// Every entry of the server's legend past the LSP's has a highlight link.
fn check_semantic_legend(root: &Path) -> Result<()> {
    let source = read(&root.join("crates/ide/vlie-ide-semantic-tokens/src/semantic_tokens.rs"))?;
    let legend = |name: &str| -> Result<Vec<String>> {
        let body = Regex::new(&format!(r"(?s)pub const {name}: &\[&str\] = &\[(.*?)\];"))?
            .captures(&source)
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
    let highlights = read(&root.join("editors/neovim/lua/vlie/highlights.lua"))?;
    let help = read(&root.join("editors/neovim/doc/vlie.txt"))?;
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
            highlights.contains(&format!("['{group}']")),
            "highlights.lua has no link for {group}"
        );
        ensure!(help.contains(&group), "doc/vlie.txt doesn't name {group}");
    }
    Ok(())
}

/// Builds the pinned grammars into `<out>/parser/vlie_<language>.so`.
pub(super) fn build_parsers(root: &Path, out: &Path) -> Result<()> {
    let out = std::path::absolute(out)?.join("parser");
    std::fs::create_dir_all(&out)?;
    let pins = load_toml(&root.join("grammars/tree-sitter/pins.toml"))?;
    for (language, pin) in pins_of(&pins)? {
        let source = tempfile::Builder::new()
            .prefix(&format!("vlie-grammar-{language}-"))
            .tempdir()?;
        let git = |arguments: &[&str]| -> Result<()> {
            let status = Command::new("git")
                .arg("-C")
                .arg(source.path())
                .args(arguments)
                .status()
                .context("starting git")?;
            ensure!(status.success(), "git {} failed", arguments.join(" "));
            Ok(())
        };
        git(&["init", "-q"])?;
        git(&[
            "fetch",
            "-q",
            "--depth",
            "1",
            pin_field(pin, "repository")?,
            pin_field(pin, "commit")?,
        ])?;
        git(&["checkout", "-q", "FETCH_HEAD"])?;
        let src = source.path().join("src");
        let units: Vec<PathBuf> = ["parser.c", "scanner.c"]
            .iter()
            .map(|unit| src.join(unit))
            .filter(|unit| unit.exists())
            .collect();
        let status = Command::new("cc")
            .args(["-shared", "-fPIC", "-O2"])
            .arg(format!("-I{}", src.display()))
            .args(&units)
            .arg("-o")
            .arg(out.join(format!("vlie_{language}.so")))
            .status()
            .context("starting cc")?;
        ensure!(status.success(), "cc failed for {language}");
    }
    Ok(())
}

/// Runs the installed Neovim client against fresh copies of the shared
/// fixtures.
pub(super) fn run_e2e(root: &Path) -> Result<()> {
    let client = root.join("editors/neovim");
    let fixtures =
        env_path("VLIE_E2E_FIXTURES").unwrap_or_else(|| root.join("editors/vscode/test/e2e"));
    let binaries = match env_path("VLIE_E2E_BINARY") {
        Some(binary) => binary
            .parent()
            .context("VLIE_E2E_BINARY has a directory")?
            .to_path_buf(),
        None => root.join("target/release"),
    };
    for name in ["maven", "gradle"] {
        run_e2e_project(Path::new("nvim"), &client, &fixtures.join(name), &binaries)?;
    }
    Ok(())
}

/// Runs the end-to-end script of `client` in `nvim` on a fresh copy of
/// `fixture`, with the `vlie` of the directory `binaries`.
fn run_e2e_project(nvim: &Path, client: &Path, fixture: &Path, binaries: &Path) -> Result<()> {
    let name = fixture
        .file_name()
        .context("a fixture has a name")?
        .to_string_lossy();
    let directory = tempfile::Builder::new()
        .prefix(&format!("vlie-nvim-{name}-"))
        .tempdir()?;
    let workspace = directory.path().join("workspace");
    copy_tree(fixture, &workspace)?;
    let mut command = Command::new(nvim);
    command
        .args(["--headless", "-u", "NONE", "-i", "NONE", "-l"])
        .arg(client.join("e2e.lua"))
        .current_dir(&workspace)
        .env("VLIE_NVIM_CLIENT", client)
        .env("XDG_DATA_HOME", directory.path().join("data"))
        .env("XDG_STATE_HOME", directory.path().join("state"))
        .env("VLIE_E2E_PROJECT", &workspace)
        .env("PATH", path_with_first(binaries)?);
    let finished = run_within(&mut command, Duration::from_secs(360), true)?;
    let output = format!("{}{}", finished.stdout, finished.stderr);
    let _ = writeln!(std::io::stdout(), "{}", output.trim_end());
    ensure!(
        finished.status.success() && output.contains(E2E_DONE),
        "the {name} end-to-end run ended with {} and {} its end",
        finished.status,
        if output.contains(E2E_DONE) {
            "reached"
        } else {
            "didn't reach"
        }
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repository_root() -> PathBuf {
        vlie_xtask_core::workspace::find_workspace_root(Path::new(env!("CARGO_MANIFEST_DIR")))
            .expect("the crate is inside the workspace")
    }

    fn unreachable_java() -> Result<Option<OsString>> {
        panic!("Java was asked before the spec's tools were found")
    }

    #[test]
    fn a_spec_without_neovim_skips_before_java_is_asked() {
        let tools = Tools {
            nvim: None,
            server: None,
        };
        let root = repository_root();
        let skipped = run_spec(&root, false, &tools, unreachable_java, "unit", false, &[]).unwrap();
        assert!(matches!(skipped, Outcome::Skipped(reason) if reason == "Neovim is required"));
        let refused = run_spec(&root, true, &tools, unreachable_java, "unit", false, &[]);
        assert_eq!(refused.unwrap_err().to_string(), "Neovim is required");
    }

    #[test]
    fn a_spec_that_needs_a_server_skips_without_one_and_before_java() {
        let tools = Tools {
            nvim: Some(PathBuf::from("nvim")),
            server: None,
        };
        let root = repository_root();
        let skipped =
            run_spec(&root, false, &tools, unreachable_java, "client", true, &[]).unwrap();
        assert!(
            matches!(skipped, Outcome::Skipped(reason) if reason == "a built vlie is required")
        );
        let refused = run_spec(&root, true, &tools, unreachable_java, "client", true, &[]);
        assert_eq!(refused.unwrap_err().to_string(), "a built vlie is required");
    }

    #[test]
    fn a_java_lookup_failure_fails_only_its_spec() {
        let tools = Tools {
            nvim: Some(PathBuf::from("nvim")),
            server: None,
        };
        let failing = || -> Result<Option<OsString>> { Err(anyhow::anyhow!("java didn't answer")) };
        let error = run_spec(
            &repository_root(),
            false,
            &tools,
            failing,
            "unit",
            false,
            &[],
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "java didn't answer");
    }

    #[cfg(unix)]
    #[test]
    fn an_end_to_end_run_passes_only_when_its_script_reached_the_end() {
        let directory = tempfile::tempdir().unwrap();
        let fixture = directory.path().join("maven");
        std::fs::create_dir(&fixture).unwrap();
        // What the script the job runs prints last.
        let script =
            std::fs::read_to_string(repository_root().join("editors/neovim/e2e.lua")).unwrap();
        let last = script
            .lines()
            .rev()
            .find_map(|line| line.trim().strip_prefix("print('")?.strip_suffix("')"))
            .expect("the script prints its result");
        for (body, passes) in [
            (format!("echo '{last}' >&2"), true),
            (format!("echo '{last}'"), true),
            ("echo 'Vlie project sync completed'".to_owned(), false),
            ("exit 0".to_owned(), false),
            (format!("echo '{last}'; exit 1"), false),
        ] {
            let nvim = directory.path().join("nvim");
            vlie_test_support::write_executable(&nvim, format!("#!/bin/sh\n{body}\n")).unwrap();
            let result = run_e2e_project(&nvim, directory.path(), &fixture, directory.path());
            assert_eq!(result.is_ok(), passes, "{body}: {result:?}");
        }
    }

    #[test]
    fn the_plugin_repeats_the_grammar_pins() {
        check_grammar_pins(&repository_root()).unwrap();
    }

    #[test]
    fn the_plugin_returns_the_workspace_version() {
        check_version(&repository_root()).unwrap();
    }

    #[test]
    fn the_legend_has_highlight_links() {
        check_semantic_legend(&repository_root()).unwrap();
    }

    #[test]
    fn the_settings_tables_match_the_schema_and_the_manifest() {
        let root = repository_root();
        let schema =
            std::fs::read_to_string(root.join("editors/vscode/schema/settings.schema.json"))
                .unwrap();
        check_settings(&root, &schema).unwrap();
    }

    /// A copy of what the checks read, with `file` rewritten by `edit`.
    fn edited(file: &str, edit: impl Fn(&str) -> String) -> tempfile::TempDir {
        let root = repository_root();
        let copy = tempfile::tempdir().unwrap();
        for path in [
            "Cargo.toml",
            "grammars/tree-sitter/pins.toml",
            "editors/neovim/lua/vlie/pins.lua",
            "editors/neovim/lua/vlie/version.lua",
            "editors/neovim/lua/vlie/settings.lua",
            "editors/neovim/lua/vlie/highlights.lua",
            "editors/neovim/doc/vlie.txt",
            "editors/vscode/package.json",
            "editors/vscode/schema/settings.schema.json",
            "crates/ide/vlie-ide-semantic-tokens/src/semantic_tokens.rs",
        ] {
            let target = copy.path().join(path);
            std::fs::create_dir_all(target.parent().unwrap()).unwrap();
            let text = std::fs::read_to_string(root.join(path)).unwrap();
            std::fs::write(target, if path == file { edit(&text) } else { text }).unwrap();
        }
        copy
    }

    #[test]
    fn a_moved_pin_or_version_fails() {
        let pins =
            std::fs::read_to_string(repository_root().join("grammars/tree-sitter/pins.toml"))
                .unwrap();
        let commit = pins
            .lines()
            .find_map(|line| line.strip_prefix("commit = \""))
            .expect("a pinned commit")
            .trim_end_matches('"')
            .to_owned();
        let moved = edited("grammars/tree-sitter/pins.toml", |text| {
            text.replace(&commit, &"0".repeat(40))
        });
        assert!(check_grammar_pins(moved.path()).is_err());
        let version = edited("editors/neovim/lua/vlie/version.lua", |text| {
            pattern(r"return '[^']+'")
                .replace(text, "return '0.0.0-other'")
                .into_owned()
        });
        assert!(check_version(version.path()).is_err());
    }

    #[test]
    fn a_changed_setting_kind_fails() {
        let changed = edited("editors/neovim/lua/vlie/settings.lua", |text| {
            text.replacen("'boolean'", "'string'", 1)
        });
        let schema = std::fs::read_to_string(
            changed
                .path()
                .join("editors/vscode/schema/settings.schema.json"),
        )
        .unwrap();
        assert!(check_settings(changed.path(), &schema).is_err());
    }

    #[test]
    fn a_legend_entry_without_a_link_fails() {
        let unlinked = edited("editors/neovim/lua/vlie/highlights.lua", |text| {
            pattern(r"\['@lsp\.(type|mod)\.[A-Za-z]+'\]")
                .replace_all(text, "['@lsp.gone']")
                .into_owned()
        });
        assert!(check_semantic_legend(unlinked.path()).is_err());
    }

    #[test]
    fn lua_tables_read_as_json_schema_kinds() {
        let lua =
            "M.schema = {\n  ['a.b'] = 'boolean',\n  ['c'] = 'table',\n  ['d'] = {'x', 'y'},\n}\n";
        let table = lua_table(lua, "schema").unwrap();
        assert_eq!(table["a.b"], ("boolean".to_owned(), None));
        assert_eq!(table["c"], ("object".to_owned(), None));
        assert_eq!(
            table["d"],
            (
                "string".to_owned(),
                Some(vec!["x".to_owned(), "y".to_owned()])
            )
        );
    }
}
