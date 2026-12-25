// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! User configuration shared with the thin client.

pub use vlie_config::{
    ConfigError, DEFAULT_IDLE_TIMEOUT_SECS, DaemonConfig, LogLevel, USER_CONFIG_FILE_NAME,
    UserConfig, load,
};
