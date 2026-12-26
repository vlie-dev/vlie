// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::path::Path;

use vlie::cli::OutputFormat;
use vlie_lsp::session::TextSource;
use vlie_mcp::{Code, EvalContext, EvalHost, EvalItem, EvalOptions, EvalOutcome, Untrusted};
use vlie_script::{Arguments, Attached, RunOutput, RunResult, Script};
use vlie_vfs::Vfs;
use vlied::script::{ScriptLookupError, ScriptWorkspace};

use crate::project_cli::{ensure_model_current, format_error_chain, plain};
use crate::streams::report;

/// Runs scripts over the workspace the server was started for.
struct ScriptHost {
    reference: String,
    /// The daemon that started this process, whose editors' unsaved buffers
    /// a call reads (REQ-0767).
    daemon_process: Option<u32>,
}

/// Names the text each file in `sources` was read from in each of its
/// diagnostics, and returns a record for each, which also names a file
/// without any (REQ-0767).
fn name_text_sources(items: &mut [EvalItem], sources: &[String], source: TextSource) -> String {
    for item in items {
        if let EvalItem::Diagnostic { object, .. } = item
            && sources.iter().any(|file| object["file"] == file.as_str())
        {
            object["text_source"] = serde_json::json!(source.name());
        }
    }
    sources
        .iter()
        .map(|file| {
            let record = serde_json::json!({"file": file, "text_source": source.name()});
            format!("{record}\n")
        })
        .collect()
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

/// A run as the protocol answers it, over the files `sources` names, read
/// from `source`.
fn outcome(output: RunOutput, sources: &[String], source: TextSource) -> EvalOutcome {
    let outcome = match output.result {
        Ok(result) => {
            let mut items = items(result);
            let records = name_text_sources(&mut items, sources, source);
            let success = EvalOutcome::success(items);
            if records.is_empty() {
                success
            } else {
                success.with_text_sources(records)
            }
        }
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
            return Ok(outcome(output, &[], TextSource::Disk));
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
        let buffers = match vlied::worker_editor_buffers(self.daemon_process, root) {
            Ok(buffers) => buffers,
            Err(e) => {
                return Ok(EvalOutcome::error(format!(
                    "can't ask the daemon for unsaved editor buffers: {e}"
                )));
            }
        };
        let root_path = Vfs::canonical_path(root);
        let divergent: Vec<String> = buffers
            .iter()
            .map(|(path, _)| {
                let relative = vlied::relativize(path, &root_path);
                vlied::output::path_to_json_string(&relative)
            })
            .collect();
        let (source, overlays) = if options.disk {
            (TextSource::Disk, &[][..])
        } else {
            (TextSource::Overlay, buffers.as_slice())
        };
        let workspace = match ScriptWorkspace::open(root, None, overlays, cancelled, warn) {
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
        Ok(outcome(output, &divergent, source))
    }
}

pub(super) fn run(root: &Path, daemon_process: Option<u32>) -> i32 {
    // MCP reports closed pipes through its transport error path.
    #[cfg(unix)]
    // SAFETY: SIGPIPE is a valid signal and SIG_IGN is a predefined
    // disposition, so libc does not call a Rust signal handler.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    }
    let host = ScriptHost {
        reference: vlie_script::resource_text(),
        daemon_process,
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
