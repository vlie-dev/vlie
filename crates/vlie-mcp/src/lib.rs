// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Vlie's MCP transport and evaluator boundary.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Both protocol revisions expose exactly one tool and one resource. | configuration, project-model or command-line parsing | REQ-0742 | `tests/it/conformance.rs::discovery_and_one_tool_in_both_revisions` |
//! | Cancelling an evaluation stops its work and suppresses its result. | concurrency or cancellation | REQ-0749 | `tests/it/conformance.rs::cancellation_reaches_the_host_and_suppresses_its_reply` |
//! | A change of the script set reaches a client of either revision once, and only one that asked for it in the modern one. | concurrency or cancellation | REQ-0663 | `tests/it/scripts.rs::a_changed_script_set_is_announced_to_the_clients_that_listen` |
//! | A printed line reaches the log a client asked for and never the result. | configuration, project-model or command-line parsing | REQ-0790 | `tests/it/scripts.rs::printed_text_goes_to_the_log_the_client_asked_for` |
//! | UTF-8 output bounds preserve complete diagnostic pairs and count omissions. | a pure data structure or algorithm | REQ-0751 | `tests/it/conformance.rs::bounded_results_keep_diagnostic_objects_and_text_in_sync` |
//! | Transaction diff truncation preserves the status and counts. | a pure data structure or algorithm | REQ-0754 | `result::tests::transaction_result_keeps_status_under_the_byte_limit` |
//! | Any line leaves the session serving the next request. | error path that no source file can reach | — | `tests/it/conformance.rs::any_line_leaves_the_session_serving` |

#[cfg(test)]
use vlie_test_support as _;

mod notify;
mod protocol;
mod result;
mod session;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Map, Value};
use vlie_common::evaluation::{EvalMode, Verify};

pub use protocol::{MAX_OUTPUT_BYTES, MIN_OUTPUT_BYTES};
pub use result::bound_evaluation;

pub use session::serve;

/// A workspace evaluator supplied by the embedding application.
pub trait EvalHost: Sync {
    /// Returns the reference text for the bindings this host exposes.
    fn api_reference(&self) -> &str;

    /// Returns the scripts a caller may run by name, in name order.
    ///
    /// The session asks on every listing and at a fixed interval while a
    /// client waits for changes, so the host reads only what lists them.
    fn scripts(&self, root: &Path) -> Vec<PackagedScript>;

    /// Evaluates a script in the requested mode with fresh per-call state.
    ///
    /// The host must refuse commits in untrusted workspaces, enforce the step
    /// and verification options, and stop work
    /// promptly when the context reports cancellation. It must leave the
    /// protocol's byte streams to the session. Report correctable failures as
    /// tool outcomes. An unwind escaping the evaluator terminates the worker
    /// and abandons its pending evaluations. Hosts using query-level
    /// cancellation must handle it at their own evaluation boundary.
    ///
    /// # Errors
    ///
    /// Returns [`EvalError::Untrusted`] when the call needs the user's trust in
    /// the workspace, or [`EvalError::InvalidParams`] when the call passes
    /// invalid parameters (REQ-0671); the session answers both as JSON-RPC
    /// errors.
    fn eval(
        &self,
        code: &Code,
        options: &EvalOptions,
        context: &EvalContext<'_>,
    ) -> Result<EvalOutcome, EvalError>;
}

/// What a call evaluates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Code {
    /// The script text itself.
    Inline(String),
    /// The name of a script the host lists.
    Packaged(String),
}

/// One script a caller may run by name, listed as `vlie://scripts/<name>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackagedScript {
    /// Its name, of characters a URI path holds unescaped.
    pub name: String,
    /// What it does, in one line.
    pub description: String,
    /// The JSON Schema of its arguments, the resource's content.
    pub arguments: Value,
}

/// A protocol-level refusal returned by [`EvalHost::eval`], answered as a
/// JSON-RPC error rather than a tool result.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EvalError {
    /// Lack of the user's trust in the workspace (`-32010`), with a message
    /// that names the command that grants it.
    #[error("{0}")]
    Untrusted(String),
    /// Invalid request parameters (`-32602`, REQ-0671), such as an invalid
    /// source overlay, along with any log printed before the failure.
    #[error("{message}")]
    InvalidParams {
        /// Validation error message.
        message: String,
        /// Text printed by the script before the invalid call (REQ-0790).
        log: String,
    },
}

/// Evaluation options validated by the session.
#[derive(Debug)]
pub struct EvalOptions {
    /// Workspace selected by the embedding application.
    pub root: PathBuf,
    /// Values for the script's declared arguments, by name.
    pub args: Map<String, Value>,
    /// Whether to skip bringing the project model up to date first.
    pub no_sync: bool,
    /// Whether to read saved files where an editor holds an unsaved buffer.
    pub disk: bool,
    /// Optional Git ref to analyze through a read-only overlay without a worktree.
    pub base: Option<String>,
    /// Transaction mode.
    pub mode: EvalMode,
    /// Verification of staged edits.
    pub verify: Verify,
    /// Explicit permission to edit uncommitted source.
    pub allow_dirty: bool,
    /// Maximum serialized tool-result bytes, including truncation metadata.
    pub max_output_bytes: usize,
    /// Step budget, or the host's default budget when absent.
    pub max_steps: Option<u64>,
}

/// Request-scoped cancellation and progress supplied to the evaluator.
pub struct EvalContext<'a> {
    cancelled: &'a Arc<AtomicBool>,
    progress: &'a dyn Fn(u64, Option<u64>),
}

impl EvalContext<'_> {
    /// Returns whether the client cancelled this evaluation.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    /// The flag [`Self::is_cancelled`] reads, for a host that hands it on.
    pub fn cancelled(&self) -> &Arc<AtomicBool> {
        self.cancelled
    }

    /// Reports completed work and an optional total to a subscribed caller.
    pub fn progress(&self, completed: u64, total: Option<u64>) {
        (self.progress)(completed, total);
    }
}

/// One result item, in the order supplied by the evaluator.
#[derive(Clone)]
pub enum EvalItem {
    /// A script's result, given whole or, when it doesn't fit the output
    /// bound, replaced by an error: a cut value would still look like one.
    Result(String),
    /// Plain script output or a user-facing error message.
    Text(String),
    /// A diagnostic rendered by the host using the CLI's diagnostic formats.
    Diagnostic {
        /// The unmodified CLI JSON diagnostic object, including its `file`.
        object: Value,
        /// The same diagnostic rendered as plain text.
        text: String,
    },
}

/// Evaluation output, including correctable script or host errors.
#[derive(Clone)]
pub struct EvalOutcome {
    items: Vec<EvalItem>,
    text_sources: Option<String>,
    is_error: bool,
    log: String,
    evaluation: Option<Value>,
}

impl EvalOutcome {
    /// Returns a successful evaluation's items.
    pub fn success(items: Vec<EvalItem>) -> Self {
        Self {
            items,
            text_sources: None,
            is_error: false,
            log: String::new(),
            evaluation: None,
        }
    }

    /// Returns an error message visible to the caller as tool output.
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            items: vec![EvalItem::Text(message.into())],
            text_sources: None,
            is_error: true,
            log: String::new(),
            evaluation: None,
        }
    }

    /// Adds where the text the answer reflects came from, as the last block
    /// of the result. The output bound never omits or cuts it: an answer
    /// that can't hold it becomes an error (REQ-0767).
    #[must_use]
    pub fn with_text_sources(mut self, records: String) -> Self {
        self.text_sources = Some(records);
        self
    }

    /// Attach the shared evaluation result and transaction status.
    #[must_use]
    pub fn with_evaluation(mut self, evaluation: Value) -> Self {
        self.is_error = evaluation["ok"] == false;
        self.evaluation = Some(evaluation);
        self
    }

    /// Adds what the script printed, which goes to the client's log and
    /// never into the result (REQ-0790).
    #[must_use]
    pub fn with_log(mut self, log: String) -> Self {
        self.log = log;
        self
    }
}
