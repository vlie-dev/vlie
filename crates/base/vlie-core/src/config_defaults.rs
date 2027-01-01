// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The values `.vlie.toml` settings take when a key is unset, shared by the
//! code that applies them and by `vlie init`'s template test, so a change
//! to one fails the other (`SPC-0770`).

/// `[lint].enabled`.
pub const LINT_ENABLED: bool = true;
/// `[lint].generated`.
pub const LINT_GENERATED: bool = false;
/// `[analysis].jobs`: `0` detects the worker count.
pub const ANALYSIS_JOBS: usize = 0;
/// `[analysis].memo_scale`.
pub const MEMO_SCALE: usize = 1;
/// `[analysis].diet_trees`: the diet tree memo's capacity.
pub const DIET_TREES: usize = 1024;
/// `[analysis].memory_limit`, in MiB of resident memory. The largest whole
/// MiB below the 2 GB server target (REQ-1476).
pub const MEMORY_LIMIT_MIB: usize = 1907;

/// `[starlark].rule_dirs`: the default directory searched for repository
/// Starlark rule files (`SPC-0330`, `SPC-0770`).
pub const STARLARK_RULE_DIRS: &[&str] = &[".vlie/rules"];

/// `[starlark].script_ticks`: the work one script run may do, in calls, loop
/// iterations and the host's charge for each host call. Raising it lets a
/// script that walks a large workspace finish and a runaway one run longer.
pub const SCRIPT_TICKS: u64 = 10_000_000;

/// `[starlark].script_heap_mb`: the MiB one script run may allocate. The
/// evaluator collects no garbage inside a call, so this counts every
/// temporary, not only what is live.
pub const SCRIPT_HEAP_MIB: u64 = 64;

/// `[starlark].script_deadline_seconds`: how long one script run may last.
/// It stops a native call that runs between two tick checks, so a script
/// that stays in its other budgets rarely meets it.
pub const SCRIPT_DEADLINE_SECONDS: u64 = 60;

/// Workspace-wide options for a symbol rename.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct RenameOptions {
    /// Include the trivial Java accessors of a renamed field.
    pub rename_accessors: bool,
    /// Include whole-word matches in strings and comments.
    pub rename_in_strings_and_comments: bool,
}

impl Default for RenameOptions {
    fn default() -> Self {
        Self {
            rename_accessors: true,
            rename_in_strings_and_comments: false,
        }
    }
}

/// Workspace-wide options for extract local variable.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ExtractLocalOptions {
    /// Replace all safe equivalent occurrences by default.
    pub replace_all_occurrences: bool,
    /// Declare Java locals final.
    pub declare_final: bool,
    /// Permit Java var when an explicit type cannot be written.
    pub use_var: bool,
}

impl Default for ExtractLocalOptions {
    fn default() -> Self {
        Self {
            replace_all_occurrences: false,
            declare_final: true,
            use_var: true,
        }
    }
}
