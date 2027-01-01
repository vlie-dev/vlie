// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Helix client's checks.

use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context, Result, ensure};
use toml::Value;

use super::{Cases, ClientTestArgs, Outcome, read};

pub(super) fn run_tests(root: &Path, args: &ClientTestArgs) -> Result<ExitCode> {
    let mut cases = Cases::new(args);
    cases.case("HelixClient.test_configuration", || {
        check_configuration(root)?;
        Ok(Outcome::Passed)
    });
    Ok(cases.finish())
}

/// The server and the languages `languages.toml` configures.
fn check_configuration(root: &Path) -> Result<()> {
    let path = root.join("editors/helix/languages.toml");
    let config: Value =
        toml::from_str(&read(&path)?).with_context(|| format!("parsing {}", path.display()))?;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn repository_root() -> std::path::PathBuf {
        vlie_xtask_core::workspace::find_workspace_root(Path::new(env!("CARGO_MANIFEST_DIR")))
            .expect("the crate is inside the workspace")
    }

    fn with_languages(text: &str) -> tempfile::TempDir {
        let directory = tempfile::tempdir().unwrap();
        let helix = directory.path().join("editors/helix");
        std::fs::create_dir_all(&helix).unwrap();
        std::fs::write(helix.join("languages.toml"), text).unwrap();
        directory
    }

    #[test]
    fn the_repository_configuration_passes() {
        check_configuration(&repository_root()).unwrap();
    }

    #[test]
    fn a_changed_server_command_fails() {
        let text = std::fs::read_to_string(repository_root().join("editors/helix/languages.toml"))
            .unwrap()
            .replace("args = [\"lsp\"]", "args = [\"serve\"]");
        let directory = with_languages(&text);
        assert!(check_configuration(directory.path()).is_err());
    }

    #[test]
    fn a_language_with_another_server_fails() {
        let text = std::fs::read_to_string(repository_root().join("editors/helix/languages.toml"))
            .unwrap()
            .replacen(
                "language-servers = [\"vlie\"]",
                "language-servers = [\"other\"]",
                1,
            );
        let directory = with_languages(&text);
        assert!(check_configuration(directory.path()).is_err());
    }

    #[test]
    fn a_missing_java_formatter_fails() {
        let text = std::fs::read_to_string(repository_root().join("editors/helix/languages.toml"))
            .unwrap()
            .lines()
            .filter(|line| !line.starts_with("formatter"))
            .collect::<Vec<_>>()
            .join("\n");
        let directory = with_languages(&text);
        let error = check_configuration(directory.path()).unwrap_err();
        assert!(error.to_string().contains("no formatter"));
    }
}
