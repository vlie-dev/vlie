// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::path::Path;

use vlie_mcp::{EvalContext, EvalHost, EvalOptions, EvalOutcome};

use crate::streams::report;

/// The command exposes the protocol surface without a script evaluator.
struct UnavailableHost;

impl EvalHost for UnavailableHost {
    fn api_reference(&self) -> &str {
        "This build has no Starlark evaluator or Vlie script bindings."
    }

    fn eval(&self, _: &str, _: &EvalOptions, _: &EvalContext<'_>) -> EvalOutcome {
        EvalOutcome::error("Starlark evaluation is unavailable in this build")
    }
}

pub(super) fn run(root: &Path) -> i32 {
    // MCP reports closed pipes through its transport error path.
    #[cfg(unix)]
    // SAFETY: SIGPIPE is a valid signal and SIG_IGN is a predefined
    // disposition, so libc does not call a Rust signal handler.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    }
    let serve = || {
        let root = root.canonicalize()?;
        if !root.metadata()?.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                "expected a directory",
            ));
        }
        vlie_mcp::serve(
            io::stdin().lock(),
            io::stdout(),
            &UnavailableHost,
            &root,
            vlie::version(),
        )
    };
    match serve() {
        Ok(()) => 0,
        Err(error) => {
            report(format_args!(
                "Error: vlie mcp (root {}): {error}",
                root.display()
            ));
            2
        }
    }
}
