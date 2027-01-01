// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Daemon connection settings of an existing or generated MCP entry.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::agents::EntryShape;

/// The daemon target extracted from one configured MCP entry.
pub enum EntryDaemon {
    /// The entry explicitly disables daemon forwarding.
    Disabled,
    /// The entry connects to the local per-user daemon (started on demand).
    Local {
        /// An explicit per-user daemon socket directory.
        daemon_dir: Option<PathBuf>,
    },
    /// The entry connects to an explicit daemon address.
    Addressed {
        /// Address configured by the agent.
        address: String,
        /// Token file resolved relative to the project.
        token_file: Option<PathBuf>,
        /// Raw token already present in the supplied environment.
        env_token: Option<String>,
    },
}

impl EntryDaemon {
    /// The daemon connection target for a rendered or on-disk entry value.
    pub fn from_entry(shape: EntryShape, project_root: &Path, value: &Value) -> Self {
        let args = shape
            .launch(value)
            .map(|(_, args)| args)
            .unwrap_or_default();
        let env = shape.env(value);
        let no_daemon_flag = args.iter().any(|arg| arg == "--no-daemon");
        let no_daemon_env = env
            .get("VLIE_NO_DAEMON")
            .is_some_and(|value| !value.is_empty() && value != "0");
        let disabled_env = env
            .get("VLIE_DAEMON_ENABLED")
            .is_some_and(|value| value == "false" || value == "0");
        if no_daemon_flag || no_daemon_env || disabled_env {
            return Self::Disabled;
        }
        let arg_value = |flag: &str| -> Option<String> {
            let prefix = format!("{flag}=");
            let mut iter = args.iter();
            while let Some(arg) = iter.next() {
                if arg == flag {
                    return iter.next().cloned();
                }
                if let Some(value) = arg.strip_prefix(&prefix) {
                    return Some(value.to_owned());
                }
            }
            None
        };
        let env_non_empty = |key: &str| env.get(key).filter(|value| !value.is_empty()).cloned();
        // A set address (even empty) takes precedence over aliases and the local daemon.
        let address = arg_value("--daemon-addr")
            .or_else(|| env.get(vlie_ipc::ADDRESS_VAR).cloned())
            .or_else(|| env.get(vlie_ipc::ADDRESS_ALIAS_VAR).cloned());
        if let Some(address) = address {
            let token_file = arg_value("--token-file")
                .or_else(|| env_non_empty(vlie_ipc::TOKEN_FILE_VAR))
                .map(|raw| {
                    let path = PathBuf::from(raw);
                    if path.is_relative() {
                        project_root.join(path)
                    } else {
                        path
                    }
                });
            let env_token = env_non_empty(vlie_ipc::TOKEN_VAR);
            return Self::Addressed {
                address,
                token_file,
                env_token,
            };
        }
        let daemon_dir = env_non_empty(vlie_ipc::DIRECTORY_VAR).map(PathBuf::from);
        Self::Local { daemon_dir }
    }
}
