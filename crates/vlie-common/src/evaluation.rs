// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Options shared by the CLI, MCP and the script host.

/// How an evaluation handles staged edits.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum EvalMode {
    /// Reject edit calls.
    #[default]
    ReadOnly,
    /// Validate and preview the edits.
    DryRun,
    /// Validate and atomically write the edits.
    Commit,
}

impl std::str::FromStr for EvalMode {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "read_only" | "read-only" => Ok(Self::ReadOnly),
            "dry_run" | "dry-run" => Ok(Self::DryRun),
            "commit" => Ok(Self::Commit),
            _ => Err("mode must be read_only, dry_run or commit"),
        }
    }
}

/// Verification applied to the merged edit set.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Verify {
    /// Check targets, ranges, overlap and snapshot hashes.
    None,
    /// Also refuse additional syntax errors.
    #[default]
    ParseOk,
    /// Also refuse new error-level diagnostics in touched and dependent files.
    NoNewErrors,
}

impl std::str::FromStr for Verify {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "none" => Ok(Self::None),
            "parse_ok" | "parse-ok" => Ok(Self::ParseOk),
            "no_new_errors" | "no-new-errors" => Ok(Self::NoNewErrors),
            _ => Err("verify must be none, parse_ok or no_new_errors"),
        }
    }
}
