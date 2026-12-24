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
//! | UTF-8 output bounds preserve complete diagnostic pairs and count omissions. | a pure data structure or algorithm | REQ-0751 | `tests/it/conformance.rs::bounded_results_keep_diagnostic_objects_and_text_in_sync` |

mod protocol;
mod result;
mod session;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;

pub use session::serve;

/// A workspace evaluator supplied by the embedding application.
pub trait EvalHost: Sync {
    /// Returns the reference text for the bindings this host exposes.
    fn api_reference(&self) -> &str;

    /// Evaluates a script in read-only mode with fresh per-call state.
    ///
    /// The host must enforce the step and verification options and stop work
    /// promptly when the context reports cancellation. It must leave the
    /// protocol's byte streams to the session. Report correctable failures as
    /// tool outcomes. An unwind escaping the evaluator terminates the worker
    /// and abandons its pending evaluations. Hosts using query-level
    /// cancellation must handle it at their own evaluation boundary.
    fn eval(&self, script: &str, options: &EvalOptions, context: &EvalContext<'_>) -> EvalOutcome;
}

/// Read-only evaluation options validated by the session.
#[derive(Debug)]
pub struct EvalOptions {
    /// Workspace selected by the embedding application.
    pub root: PathBuf,
    /// Whether to verify the result.
    pub verify: bool,
    /// Maximum serialized tool-result bytes, including truncation metadata.
    pub max_output_bytes: usize,
    /// Step budget, or the host's default budget when absent.
    pub max_steps: Option<u64>,
}

/// Request-scoped cancellation and progress supplied to the evaluator.
pub struct EvalContext<'a> {
    cancelled: &'a AtomicBool,
    progress: &'a dyn Fn(u64, Option<u64>),
}

impl EvalContext<'_> {
    /// Returns whether the client cancelled this evaluation.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    /// Reports completed work and an optional total to a subscribed caller.
    pub fn progress(&self, completed: u64, total: Option<u64>) {
        (self.progress)(completed, total);
    }
}

/// One result item, in the order supplied by the evaluator.
pub enum EvalItem {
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
pub struct EvalOutcome {
    items: Vec<EvalItem>,
    is_error: bool,
}

impl EvalOutcome {
    /// Returns a successful evaluation's items.
    pub fn success(items: Vec<EvalItem>) -> Self {
        Self {
            items,
            is_error: false,
        }
    }

    /// Returns an error message visible to the caller as tool output.
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            items: vec![EvalItem::Text(message.into())],
            is_error: true,
        }
    }
}
