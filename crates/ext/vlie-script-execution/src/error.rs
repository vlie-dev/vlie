// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Why a script gave no result.

use vlie_extension_starlark::LoadError;
use vlie_extension_starlark::args::{ArgDeclError, ArgError};

/// Why a run ended without a result.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ScriptError {
    /// The text isn't a script the sandbox accepts.
    #[error("{0}")]
    Load(String),
    /// The script's own `ARGS` is refused.
    #[error("the script's `ARGS` is invalid: {0}")]
    Declaration(String),
    /// The invocation doesn't match the script's declaration.
    #[error("{0}")]
    Args(#[from] ArgError),
    /// A `target` argument names no single declaration.
    #[error("argument `{name}`: {reason}")]
    Target {
        /// The argument.
        name: String,
        /// Why its value selects no declaration.
        reason: String,
    },
    /// The script raised an error, with where it did.
    #[error("{0}")]
    Raised(String),
    /// An overlay passed to `workspace.diagnostics` failed validation.
    #[error("{0}")]
    InvalidOverlay(String),
    /// The run used its tick budget up.
    #[error("script ran more than {} ticks{}", grouped(*.ticks), at_call(.call.as_deref()))]
    Ticks {
        /// The budget.
        ticks: u64,
        /// The host call that was refused, or `None` when the evaluator
        /// stopped the script's own code.
        call: Option<String>,
    },
    /// The run allocated its heap budget.
    #[error("script's heap grew past {} bytes", grouped(*.bytes as u64))]
    Heap {
        /// The budget.
        bytes: usize,
    },
    /// The run passed its wall-clock deadline.
    #[error(
        "script ran past its {seconds}-second deadline{}",
        if *.single_call { " in a single native call" } else { "" }
    )]
    Deadline {
        /// The deadline.
        seconds: u64,
        /// Whether one native call took most of that time.
        single_call: bool,
    },
    /// The rendered result is over the bound.
    #[error(
        "script result is {} characters, over the {}-character bound",
        grouped(*.chars as u64),
        grouped(*.bound as u64)
    )]
    ResultSize {
        /// The result's length.
        chars: usize,
        /// The most a result may have.
        bound: usize,
    },
    /// The result holds a value JSON has no form for.
    #[error("the script's result can't be written as JSON: {0}")]
    Unrenderable(String),
    /// The thread that keeps the run's deadline didn't start.
    #[error("the thread that watches the run's deadline didn't start: {0}")]
    Watch(String),
    /// The caller cancelled the run.
    #[error("the run was cancelled")]
    Cancelled,
    /// A staged evaluation lost the snapshot it must commit against.
    #[error("the workspace changed during the transaction")]
    Conflict,
    /// Two edits in a row cancelled the run.
    #[error("the workspace changed twice during the run; rerun when edits settle")]
    ChangedTwice,
}

impl ScriptError {
    /// A target argument selected multiple declarations, optionally naming
    /// examples of the candidates.
    pub fn ambiguous_target(name: &str, target: &str, count: usize, targets: &[String]) -> Self {
        let reason = if targets.is_empty() {
            format!("`{target}` selects {count} declarations")
        } else {
            format!(
                "`{target}` selects {count} declarations, such as {}",
                targets.join(", ")
            )
        };
        Self::Target {
            name: name.to_owned(),
            reason,
        }
    }
}

impl From<LoadError> for ScriptError {
    fn from(error: LoadError) -> Self {
        ScriptError::Load(error.to_string())
    }
}

impl From<ArgDeclError> for ScriptError {
    fn from(error: ArgDeclError) -> Self {
        ScriptError::Declaration(error.to_string())
    }
}

fn at_call(call: Option<&str>) -> String {
    call.map_or_else(String::new, |call| format!(" at its call to `{call}`"))
}

/// `number` with a comma between groups of three digits.
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}
