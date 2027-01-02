// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Helix client's checks.

use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context, Result, ensure};
use toml::Value;

use super::{Cases, ClientTestArgs, EditorHost, Outcome, read, required};

/// Runs the selected Helix configuration checks.
///
/// # Errors
/// Returns an error when the command cannot initialize its checks.
pub fn run_tests(
    host: &mut dyn EditorHost,
    root: &Path,
    args: &ClientTestArgs,
) -> Result<ExitCode> {
    let mut output = std::io::stdout();
    let mut error = std::io::stderr();
    let mut cases = Cases::new(args, required(host), &mut output, &mut error);
    cases.case("HelixClient.test_configuration", || {
        check_configuration(&read(host, &root.join("editors/helix/languages.toml"))?)?;
        Ok(Outcome::Passed)
    });
    Ok(cases.finish())
}

/// The server and the languages `languages.toml` configures.
/// Validates the checked-in client configuration without launching the editor.
///
/// # Errors
/// Reports malformed TOML or missing or conflicting language-server
/// configuration.
pub fn check_configuration(source: &str) -> Result<()> {
    let config: Value = toml::from_str(source).context("parsing languages.toml")?;
    let server = config
        .get("language-server")
        .and_then(|servers| servers.get("vlie"))
        .context("languages.toml has no [language-server.vlie]")?;
    ensure!(
        server.get("command").and_then(Value::as_str) == Some("vlie")
            && server
                .get("args")
                .and_then(Value::as_array)
                .is_some_and(|args| args.len() == 1 && args[0].as_str() == Some("lsp"))
            && server.as_table().is_some_and(|table| table.len() == 2),
        "[language-server.vlie] must be exactly `vlie lsp`, not {server}"
    );
    let languages = config
        .get("language")
        .and_then(Value::as_array)
        .context("languages.toml has no [[language]]")?;
    let mut names: Vec<&str> = languages
        .iter()
        .filter_map(|language| language.get("name")?.as_str())
        .collect();
    names.sort_unstable();
    ensure!(
        names == ["java", "kotlin"],
        "the languages must be java and kotlin, not {names:?}"
    );
    for language in languages {
        let servers = language.get("language-servers").and_then(Value::as_array);
        ensure!(
            servers
                .is_some_and(|servers| servers.len() == 1 && servers[0].as_str() == Some("vlie")),
            "{language} must use the server vlie alone"
        );
    }
    let java = languages
        .iter()
        .find(|language| language.get("name").and_then(Value::as_str) == Some("java"))
        .context("java is configured")?;
    ensure!(java.get("formatter").is_some(), "java has no formatter");
    Ok(())
}
