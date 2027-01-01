// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! CLI diagnostic formatters (text, compact, json, sarif, agent,
//! github, gitlab), streams, init, and doctor.
//!
//! Diagnostic output formatters, agent context rendering, thread-local stream
//! redirection, `vlie doctor`, `vlie init`, `vlie list-groups`, and shared CLI
//! reporting helpers for `vlied`.

#[cfg(test)]
use vlie_test_support as _;

pub mod agent;
mod diagnostics_types;
pub mod doctor;
pub mod init;
pub mod list_groups;
pub mod output;
pub mod project_cli;
pub mod streams;

pub use diagnostics_types::{
    FileDiagnostic, RelatedLocation, STDIN_NAME, relativize, stale_model_diagnostic,
};
pub use vlie::version;
