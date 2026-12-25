// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The accepted initialization options and their defaults.

use serde_json::Value;
use vlie_project::TrustPolicy;

/// The validated options the server uses during initialization.
#[derive(Default)]
pub(crate) struct Options {
    /// Requested session analysis job limit.
    pub(crate) jobs: Option<usize>,
    /// Whether telemetry messages are enabled.
    pub(crate) telemetry: bool,
    /// Workspace trust policy declared by the client.
    pub(crate) trust: TrustPolicy,
}

/// One accepted key and the parser that applies its value.
struct OptionEntry {
    key: &'static str,
    apply: fn(&mut Options, &Value),
}

// Both the advertised keys and the parser use this registry. Adding a key
// requires adding its parser here. A malformed value leaves its default.
const OPTIONS: &[OptionEntry] = &[
    OptionEntry {
        key: "jobs",
        apply: |options, value| {
            options.jobs = value.as_u64().and_then(|jobs| usize::try_from(jobs).ok());
        },
    },
    OptionEntry {
        key: "telemetry",
        apply: |options, value| {
            options.telemetry = value.as_bool().unwrap_or(false);
        },
    },
    OptionEntry {
        key: "trusted",
        apply: |options, value| {
            options.trust = match value.as_bool() {
                Some(true) => TrustPolicy::ClientTrusted,
                Some(false) => TrustPolicy::ClientUntrusted,
                None => TrustPolicy::UserList,
            };
        },
    },
];

impl Options {
    /// Read the supported keys, ignoring missing or malformed values.
    pub(crate) fn read(input: Option<&Value>) -> Self {
        let mut options = Self::default();
        for entry in OPTIONS {
            if let Some(value) = input.and_then(|input| input.get(entry.key)) {
                (entry.apply)(&mut options, value);
            }
        }
        options
    }
}

/// The initialization keys accepted by the server's parser.
pub(super) fn keys() -> Vec<&'static str> {
    OPTIONS.iter().map(|entry| entry.key).collect()
}
