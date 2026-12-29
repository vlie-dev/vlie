// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the extension takes from the user's `lsp.vlie` settings.

use std::collections::BTreeMap;

use zed_extension_api::{
    Command,
    serde_json::Value,
    settings::{CommandSettings, LspSettings},
};

/// The installation selection requested in `lsp.vlie.settings.vlie.server.source`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SourceMode {
    #[default]
    Auto,
    System,
    Bundled,
}

/// Reads the editor-side source setting from the merged Zed configuration.
pub fn source_mode(settings: Option<&LspSettings>) -> SourceMode {
    match settings
        .and_then(|settings| settings.settings.as_ref())
        .and_then(|settings| settings.pointer("/vlie/server/source"))
        .and_then(Value::as_str)
    {
        Some("system") => SourceMode::System,
        Some("bundled") => SourceMode::Bundled,
        _ => SourceMode::Auto,
    }
}

/// The server's arguments when the user sets none.
pub const DEFAULT_ARGUMENTS: [&str; 1] = ["lsp"];

/// The command that starts the extension-managed server at `program`. The arguments are the
/// user's `lsp.vlie.binary.arguments` or `lsp`, and the environment is the
/// worktree's shell environment with the user's `lsp.vlie.binary.env` over it.
/// Managed releases suppress the server's own release notices.
pub fn command(
    program: String,
    binary: Option<CommandSettings>,
    mut env: Vec<(String, String)>,
) -> Command {
    let binary = binary.unwrap_or(CommandSettings {
        path: None,
        arguments: None,
        env: None,
    });
    let args = binary
        .arguments
        .unwrap_or_else(|| DEFAULT_ARGUMENTS.map(str::to_string).to_vec());
    let overrides: BTreeMap<String, String> = binary.env.unwrap_or_default().into_iter().collect();
    env.retain(|(key, _)| !overrides.contains_key(key));
    env.extend(overrides);
    env.retain(|(key, _)| key != "VLIE_BUNDLED_SERVER");
    env.push(("VLIE_BUNDLED_SERVER".into(), "1".into()));
    Command {
        command: program,
        args,
        env,
    }
}

/// The `initializationOptions` the server receives: `lsp.vlie.initialization_options`
/// as is, so the user sets `telemetry` and `trusted` there.
pub fn initialization_options(settings: Option<LspSettings>) -> Option<Value> {
    settings.and_then(|settings| settings.initialization_options)
}

/// The workspace configuration Zed answers `workspace/configuration` from:
/// `lsp.vlie.settings` as is, holding the server's `vlie` section.
pub fn workspace_configuration(settings: Option<LspSettings>) -> Option<Value> {
    settings.and_then(|settings| settings.settings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zed_extension_api::serde_json::json;

    fn user_settings() -> LspSettings {
        serde_json_from(json!({
            "settings": { "vlie": { "sync": "automatic", "inlayHints": { "types": false } } },
            "initialization_options": { "trusted": true, "telemetry": false }
        }))
    }

    fn serde_json_from(value: Value) -> LspSettings {
        zed_extension_api::serde_json::from_value(value).unwrap()
    }

    #[test]
    fn source_mode_reads_only_the_requested_setting() {
        for (value, expected) in [
            ("auto", SourceMode::Auto),
            ("system", SourceMode::System),
            ("bundled", SourceMode::Bundled),
            ("invalid", SourceMode::Auto),
        ] {
            let settings =
                serde_json_from(json!({"settings": {"vlie": {"server": {"source": value}}}}));
            assert_eq!(source_mode(Some(&settings)), expected);
        }
        assert_eq!(source_mode(None), SourceMode::Auto);
    }

    #[test]
    fn the_server_starts_with_lsp_by_default() {
        let command = command("/bin/vlie".into(), None, vec![]);
        assert_eq!(command.command, "/bin/vlie");
        assert_eq!(command.args, ["lsp"]);
        assert_eq!(
            command.env,
            [("VLIE_BUNDLED_SERVER".to_string(), "1".to_string())]
        );
    }

    #[test]
    fn configured_arguments_replace_the_default() {
        let binary = CommandSettings {
            path: None,
            arguments: Some(vec!["lsp".into(), "-v".into()]),
            env: None,
        };
        assert_eq!(
            command("vlie".into(), Some(binary), vec![]).args,
            ["lsp", "-v"]
        );
    }

    #[test]
    fn configured_env_overrides_the_shell_environment() {
        let binary = CommandSettings {
            path: None,
            arguments: None,
            env: Some(
                [
                    ("VLIE_LOG".into(), "debug".into()),
                    ("JAVA_HOME".into(), "/jdk".into()),
                ]
                .into_iter()
                .collect(),
            ),
        };
        let shell = vec![
            ("PATH".to_string(), "/bin".to_string()),
            ("VLIE_LOG".to_string(), "warn".to_string()),
        ];
        assert_eq!(
            command("vlie".into(), Some(binary), shell).env,
            [
                ("PATH".to_string(), "/bin".to_string()),
                ("JAVA_HOME".to_string(), "/jdk".to_string()),
                ("VLIE_LOG".to_string(), "debug".to_string()),
                ("VLIE_BUNDLED_SERVER".to_string(), "1".to_string()),
            ]
        );
    }

    #[test]
    fn settings_reach_the_server_as_the_vlie_section() {
        let configuration = workspace_configuration(Some(user_settings())).unwrap();
        assert_eq!(configuration["vlie"]["sync"], "automatic");
        assert_eq!(configuration["vlie"]["inlayHints"]["types"], false);
    }

    #[test]
    fn initialization_options_carry_trusted() {
        let options = initialization_options(Some(user_settings())).unwrap();
        assert_eq!(options, json!({ "trusted": true, "telemetry": false }));
    }

    #[test]
    fn unset_or_unreadable_settings_forward_nothing() {
        assert_eq!(workspace_configuration(None), None);
        assert_eq!(initialization_options(None), None);
        assert_eq!(initialization_options(Some(LspSettings::default())), None);
    }
}
