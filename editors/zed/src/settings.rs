// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the extension takes from the user's `lsp.vlie` settings.

use std::collections::BTreeMap;

use zed_extension_api::{
    Command,
    serde_json::Value,
    settings::{CommandSettings, LspSettings},
};

use crate::release::Os;

/// The installation selection requested in `lsp.vlie.settings.vlie.server.source`.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum SourceMode {
    #[default]
    Auto,
    System,
    Bundled,
}

/// Reads the editor-side source setting from the merged Zed configuration.
pub(crate) fn source_mode(settings: Option<&LspSettings>) -> SourceMode {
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
const DEFAULT_ARGUMENTS: [&str; 1] = ["lsp"];

const BUNDLED_SERVER_ENV: &str = "VLIE_BUNDLED_SERVER";

fn env_key_matches(left: &str, right: &str, os: Os) -> bool {
    match os {
        Os::Windows => left.eq_ignore_ascii_case(right),
        Os::Mac | Os::Linux => left == right,
    }
}

/// The command that starts the extension-managed server at `program`. The arguments are the
/// user's `lsp.vlie.binary.arguments` or `lsp`, and the environment is the
/// worktree's shell environment with the user's `lsp.vlie.binary.env` over it.
/// Managed releases suppress the server's own release notices.
pub(crate) fn command(
    program: String,
    binary: Option<CommandSettings>,
    mut env: Vec<(String, String)>,
    os: Os,
) -> Command {
    let binary = binary.unwrap_or(CommandSettings {
        path: None,
        arguments: None,
        env: None,
    });
    let args = binary
        .arguments
        .unwrap_or_else(|| DEFAULT_ARGUMENTS.map(str::to_string).to_vec());
    if let Some(raw_overrides) = binary.env {
        let mut overrides = BTreeMap::new();
        for (key, value) in raw_overrides {
            if !env_key_matches(&key, BUNDLED_SERVER_ENV, os) {
                overrides.insert(key, value);
            }
        }
        env.retain(|(key, _)| {
            !env_key_matches(key, BUNDLED_SERVER_ENV, os)
                && !overrides
                    .keys()
                    .any(|override_key| env_key_matches(key, override_key, os))
        });
        env.extend(overrides);
    } else {
        env.retain(|(key, _)| !env_key_matches(key, BUNDLED_SERVER_ENV, os));
    }
    env.push((BUNDLED_SERVER_ENV.into(), "1".into()));
    Command {
        command: program,
        args,
        env,
    }
}

/// The `initializationOptions` the server receives: `lsp.vlie.initialization_options`
/// as is, so the user sets `telemetry` and `trusted` there.
pub(crate) fn initialization_options(settings: Option<LspSettings>) -> Option<Value> {
    settings.and_then(|settings| settings.initialization_options)
}

/// The workspace configuration Zed answers `workspace/configuration` from:
/// `lsp.vlie.settings` as is, holding the server's `vlie` section.
pub(crate) fn workspace_configuration(settings: Option<LspSettings>) -> Option<Value> {
    settings.and_then(|settings| settings.settings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zed_extension_api::serde_json::json;

    fn user_settings() -> LspSettings {
        serde_json_from(json!({
            "settings": { "vlie": { "sync": "automatic", "inlayHints": { "types": false }, "custom": 1 } },
            "initialization_options": { "trusted": true, "telemetry": false }
        }))
    }

    fn serde_json_from(value: Value) -> LspSettings {
        zed_extension_api::serde_json::from_value(value).unwrap()
    }

    #[test]
    fn source_mode_reads_only_the_requested_setting() {
        for (value, expected) in [
            (json!("auto"), SourceMode::Auto),
            (json!("system"), SourceMode::System),
            (json!("bundled"), SourceMode::Bundled),
            (json!("invalid"), SourceMode::Auto),
            (json!("System"), SourceMode::Auto),
            (json!(123), SourceMode::Auto),
            (json!(true), SourceMode::Auto),
            (json!(null), SourceMode::Auto),
        ] {
            let settings =
                serde_json_from(json!({"settings": {"vlie": {"server": {"source": value}}}}));
            assert_eq!(source_mode(Some(&settings)), expected, "value={value}");
        }
        assert_eq!(source_mode(None), SourceMode::Auto);
        assert_eq!(source_mode(Some(&LspSettings::default())), SourceMode::Auto);
    }

    #[test]
    fn the_server_starts_with_lsp_by_default() {
        let command = command("/bin/vlie".into(), None, vec![], Os::Linux);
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
            command("vlie".into(), Some(binary), vec![], Os::Linux).args,
            ["lsp", "-v"]
        );

        let empty = CommandSettings {
            path: None,
            arguments: Some(vec![]),
            env: None,
        };
        assert!(
            command("vlie".into(), Some(empty), vec![], Os::Linux)
                .args
                .is_empty()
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
                    ("VLIE_BUNDLED_SERVER".into(), "0".into()),
                ]
                .into_iter()
                .collect(),
            ),
        };
        let shell = vec![
            ("PATH".to_string(), "/bin".to_string()),
            ("VLIE_LOG".to_string(), "warn".to_string()),
            ("VLIE_BUNDLED_SERVER".to_string(), "0".to_string()),
        ];
        assert_eq!(
            command("vlie".into(), Some(binary), shell, Os::Linux).env,
            [
                ("PATH".to_string(), "/bin".to_string()),
                ("JAVA_HOME".to_string(), "/jdk".to_string()),
                ("VLIE_LOG".to_string(), "debug".to_string()),
                ("VLIE_BUNDLED_SERVER".to_string(), "1".to_string()),
            ]
        );
    }

    #[test]
    fn windows_env_overrides_deduplicate_case_insensitively() {
        let binary = CommandSettings {
            path: None,
            arguments: None,
            env: Some(
                [
                    ("PATH".into(), "C:\\bin".into()),
                    ("vlie_bundled_server".into(), "0".into()),
                ]
                .into_iter()
                .collect(),
            ),
        };
        let shell = vec![
            ("Path".to_string(), "C:\\Windows".to_string()),
            ("Vlie_Bundled_Server".to_string(), "0".to_string()),
        ];
        assert_eq!(
            command("vlie.exe".into(), Some(binary), shell, Os::Windows).env,
            [
                ("PATH".to_string(), "C:\\bin".to_string()),
                ("VLIE_BUNDLED_SERVER".to_string(), "1".to_string()),
            ]
        );
    }

    #[test]
    fn settings_reach_the_server_unchanged() {
        let configuration = workspace_configuration(Some(user_settings())).unwrap();
        assert_eq!(
            configuration,
            json!({ "vlie": { "sync": "automatic", "inlayHints": { "types": false }, "custom": 1 } })
        );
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
