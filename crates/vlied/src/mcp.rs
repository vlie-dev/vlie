// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::path::Path;

use vlie::cli::OutputFormat;
use vlie_mcp::{Code, EvalContext, EvalHost, EvalItem, EvalOptions, EvalOutcome, Untrusted};
use vlie_script::{Arguments, Attached, RunOutput, RunResult, Script};
use vlied::script::{ScriptLookupError, ScriptWorkspace};

use crate::project_cli::{ensure_model_current, format_error_chain, plain};
use crate::streams::report;

/// Runs scripts over the workspace the server was started for.
struct ScriptHost {
    reference: String,
}

fn warn(warning: &str) {
    report(format_args!("warning: {warning}"));
}

/// The line `vlie run` prints, its end included, and then each diagnostic
/// the result holds, as an object and as text (REQ-0746).
fn items(result: RunResult) -> Vec<EvalItem> {
    let diagnostics = result.diagnostics.into_iter().map(|object| {
        let text = vlied::output::text_of_json(&object);
        EvalItem::Diagnostic { object, text }
    });
    std::iter::once(EvalItem::Result(format!("{}\n", result.text)))
        .chain(diagnostics)
        .collect()
}

/// A run as the protocol answers it.
fn outcome(output: RunOutput) -> EvalOutcome {
    let outcome = match output.result {
        Ok(result) => EvalOutcome::success(items(result)),
        Err(e) => EvalOutcome::error(e.to_string()),
    };
    outcome.with_log(output.log)
}

impl EvalHost for ScriptHost {
    fn api_reference(&self) -> &str {
        &self.reference
    }

    fn scripts(&self, root: &Path) -> Vec<vlie_mcp::PackagedScript> {
        // A refused extension is reported when a call names a script that
        // isn't there; this runs over and over.
        let scripts = vlied::script::scripts(root, |_| {});
        scripts
            .into_iter()
            .map(|script| vlie_mcp::PackagedScript {
                name: script.manifest.name.into(),
                description: script.manifest.description,
                arguments: script.manifest.args.to_json_schema(),
            })
            .collect()
    }

    fn eval(
        &self,
        code: &Code,
        options: &EvalOptions,
        context: &EvalContext<'_>,
    ) -> Result<EvalOutcome, Untrusted> {
        let root = &options.root;
        let script = match code {
            Code::Inline(text) => Script::text("eval", text.as_str()),
            Code::Packaged(name) => match vlied::script::packaged(root, name, warn) {
                Ok(script) => script,
                Err(e @ ScriptLookupError::Untrusted(_)) => return Err(Untrusted(e.to_string())),
                Err(e @ ScriptLookupError::Unknown { .. }) => {
                    return Ok(EvalOutcome::error(e.to_string()));
                }
            },
        };
        // stdout carries the protocol, and this writes to stderr alone.
        let cancelled = context.cancelled();
        // A script that only explores the API needs no workspace.
        let explored = vlied::script::explore(
            root,
            &script,
            Arguments::Json(&options.args),
            options.max_steps,
            Attached::Diagnostics,
            cancelled,
        );
        if let Some(output) = explored {
            return Ok(outcome(output));
        }
        let synced = ensure_model_current(
            root,
            options.no_sync,
            true,
            OutputFormat::Text,
            Some(cancelled),
        );
        if let Err(e) = synced {
            return match e.refusal_message() {
                Some(refusal) => Err(Untrusted(format!(
                    "{}; here that option is the argument `no_sync`",
                    plain(&refusal)
                ))),
                None => Ok(EvalOutcome::error(plain(&format_error_chain(&e)))),
            };
        }
        let workspace = match ScriptWorkspace::open(root, None, cancelled, warn) {
            Ok(workspace) => workspace,
            Err(e) => return Ok(EvalOutcome::error(format_error_chain(&e))),
        };
        let output = workspace.run(
            &script,
            Arguments::Json(&options.args),
            options.max_steps,
            Attached::Diagnostics,
            cancelled,
        );
        Ok(outcome(output))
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
    let host = ScriptHost {
        reference: vlie_script::resource_text(),
    };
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
            &host,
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
