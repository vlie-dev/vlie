// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use vlie_lsp::session::TextSource;
use vlie_mcp::{Code, EvalContext, EvalError, EvalHost, EvalItem, EvalOptions, EvalOutcome};
use vlie_runtime::evaluation::EvalMode;
use vlie_script::{Arguments, Attached, RunOutput, RunResult, Script, ScriptError};
use vlie_vfs::Vfs;
use vlied_output::project_cli::{SyncReporting, ensure_model_current, format_error_chain, plain};
use vlied_output::streams::report;

use crate::script::{OpenError, ScriptLookupError, ScriptWorkspace};

/// Answers a session's calls. `answer` runs a script over a workspace, which
/// is all that differs between a server's process and the daemon.
pub struct ScriptHost<A, P> {
    reference: String,
    answer: A,
    print: P,
}

/// What a script gave.
pub struct Answer {
    /// Output produced by evaluating the script.
    pub output: RunOutput,
    /// The files whose text in an editor differs from the disk.
    pub unsaved: Vec<PathBuf>,
}

/// Why a script gave no answer.
pub enum Failure {
    /// The user hasn't trusted the workspace.
    Untrusted(String),
    /// Anything else, which the call's result says.
    Tool(String),
}

impl Failure {
    /// Records a tool-visible failure message.
    pub fn tool(message: impl std::fmt::Display) -> Self {
        Self::Tool(plain(&message.to_string()))
    }

    /// Records cancellation as a tool failure.
    pub fn cancelled() -> Self {
        Self::tool(ScriptError::Cancelled)
    }

    /// The panic hook has printed the panic.
    pub fn panicked() -> Self {
        Self::tool("internal failure; the analysis panicked")
    }
}

impl From<OpenError> for Failure {
    fn from(error: OpenError) -> Self {
        Self::tool(format_error_chain(&error))
    }
}

impl<A, P> ScriptHost<A, P>
where
    A: Fn(&Script, &EvalOptions, &Arc<AtomicBool>) -> Result<Answer, Failure> + Sync,
    P: Fn(&str) + Sync,
{
    /// Constructs a host backed by `answer` for script runs and `print` for
    /// script output.
    pub fn new(answer: A, print: P) -> Self {
        Self {
            reference: vlie_script::resource_text(),
            answer,
            print,
        }
    }
}

/// The text a call reads where an editor holds an unsaved buffer.
pub fn text_source(options: &EvalOptions) -> TextSource {
    if options.disk {
        TextSource::Disk
    } else {
        TextSource::Overlay
    }
}

/// Brings the project model of `root` up to date in this process.
pub fn ensure_synced(root: &Path, cancelled: &Arc<AtomicBool>) -> Result<(), Failure> {
    ensure_model_current(root, false, SyncReporting::Silent, Some(cancelled))
        .map(drop)
        .map_err(|e| match e.refusal_message() {
            Some(refusal) => Failure::Untrusted(format!(
                "{}; run 'vlie sync --trust' to trust it, or pass the argument `no_sync` to use \
                 the last synced model",
                plain(&refusal)
            )),
            None => Failure::tool(format_error_chain(&e)),
        })
}

#[cfg(test)]
thread_local! {
    static SOURCE_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Index provenance by relative path, retaining explicit overlay records
/// ahead of the default text source for divergent editor files.
fn merge_text_sources<'a>(
    overlays: &'a [(String, String)],
    divergent: &'a [String],
    source: TextSource,
) -> BTreeMap<&'a str, &'a str> {
    let source = if overlays.is_empty() {
        source.name()
    } else {
        TextSource::Disk.name()
    };
    let mut merged = BTreeMap::new();
    for (file, source) in overlays {
        merged.entry(file.as_str()).or_insert(source.as_str());
    }
    for file in divergent {
        merged.entry(file.as_str()).or_insert(source);
    }
    merged
}

/// Names the text each file in `sources` was read from in each of its
/// diagnostics, and returns a record for each, which also names a file
/// without any (REQ-0767).
fn name_text_sources(items: &mut [EvalItem], sources: &BTreeMap<&str, &str>) -> String {
    for item in items {
        if let EvalItem::Diagnostic { object, .. } = item
            && let Some(file) = object["file"].as_str()
        {
            #[cfg(test)]
            SOURCE_LOOKUPS.with(|count| count.set(count.get() + 1));
            if let Some(source) = sources.get(file) {
                object["text_source"] = serde_json::json!(source);
            }
        }
    }
    sources
        .iter()
        .map(|(file, source)| {
            let record = serde_json::json!({"file": file, "text_source": source});
            format!("{record}\n")
        })
        .collect()
}

/// Reports an operational MCP warning on stderr.
pub fn warn(warning: &str) {
    report(format_args!("warning: {warning}"));
}

/// The line `vlie run` prints, its end included, and then each diagnostic
/// the result holds, as an object and as text (REQ-0746).
fn items(result: RunResult) -> Vec<EvalItem> {
    let diagnostics = result.diagnostics.into_iter().map(|object| {
        let text = crate::output::text_of_json(&object);
        EvalItem::Diagnostic { object, text }
    });
    std::iter::once(EvalItem::Result(format!("{}\n", result.text)))
        .chain(diagnostics)
        .collect()
}

/// Render a scoped worker path in the client's coordinates.
fn client_text(text: &str) -> String {
    match vlie_sync_dispatch::path_map::SessionPaths::in_worker() {
        Ok(Some(paths)) => crate::output::path_translation::translate(text, paths.map()),
        _ => text.to_owned(),
    }
}

fn client_value(value: &mut serde_json::Value) {
    if let Ok(Some(paths)) = vlie_sync_dispatch::path_map::SessionPaths::in_worker() {
        crate::output::path_translation::translate_json(value, paths.map());
    }
}

/// A run as the protocol answers it, over the files `sources` names, read
/// from `source`.
fn outcome(
    output: RunOutput,
    sources: &[String],
    source: TextSource,
) -> Result<EvalOutcome, EvalError> {
    let mut evaluation = crate::script::evaluation_result(&output);
    // The preview already names files relative to the workspace. Its source
    // lines must keep their exact bytes, including text that looks like a path.
    let diff = evaluation["tx"]["diff"].take();
    client_value(&mut evaluation);
    evaluation["tx"]["diff"] = diff;
    let outcome = match output.result {
        Ok(mut result) => {
            result.text = client_text(&result.text);
            for diagnostic in &mut result.diagnostics {
                client_value(diagnostic);
            }
            for (path, _) in &mut result.overlay_text_sources {
                *path = client_text(path);
            }
            let error = result
                .transaction_report
                .as_ref()
                .and_then(|report| report.error.clone());
            let overlay_sources = std::mem::take(&mut result.overlay_text_sources);
            let merged = merge_text_sources(&overlay_sources, sources, source);
            let mut items = items(result);
            if let Some(error) = error {
                items.push(EvalItem::Text(client_text(&error)));
            }
            let records = name_text_sources(&mut items, &merged);
            let success = EvalOutcome::success(items);
            if records.is_empty() {
                success
            } else {
                success.with_text_sources(records)
            }
        }
        Err(ScriptError::InvalidOverlay(message)) => {
            return Err(EvalError::InvalidParams {
                message: client_text(&message),
                log: client_text(&output.log),
            });
        }
        Err(e) => EvalOutcome::error(client_text(&e.to_string())),
    };
    Ok(outcome
        .with_log(client_text(&output.log))
        .with_evaluation(evaluation))
}

fn tool_error(message: String) -> Result<EvalOutcome, EvalError> {
    outcome(
        RunOutput {
            log: String::new(),
            result: Err(ScriptError::Raised(message)),
        },
        &[],
        TextSource::Disk,
    )
}

impl<A, P> EvalHost for ScriptHost<A, P>
where
    A: Fn(&Script, &EvalOptions, &Arc<AtomicBool>) -> Result<Answer, Failure> + Sync,
    P: Fn(&str) + Sync,
{
    fn api_reference(&self) -> &str {
        &self.reference
    }

    fn scripts(&self, root: &Path) -> Vec<vlie_mcp::PackagedScript> {
        // A refused extension is reported when a call names a script that
        // isn't there; this runs over and over.
        let scripts = crate::script::scripts(root, |_| {});
        scripts
            .into_iter()
            .map(|script| vlie_mcp::PackagedScript {
                name: script.manifest.name.into(),
                description: script.manifest.description,
                arguments: script.manifest.args.to_json_schema(),
            })
            .collect()
    }

    fn script_output(&self, text: &str) {
        (self.print)(text);
    }

    fn eval(
        &self,
        code: &Code,
        options: &EvalOptions,
        context: &EvalContext<'_>,
    ) -> Result<EvalOutcome, EvalError> {
        let root = &options.root;
        let confined = vlie_runtime::filesystem::is_confined();
        if confined {
            if options.base.is_some() {
                return tool_error("base is unavailable in a confined attachment".to_owned());
            }
            if options.mode == EvalMode::Commit {
                return tool_error("commit is unavailable in a confined attachment".to_owned());
            }
        }
        if options.mode == EvalMode::Commit && !vlie_sync_dispatch::is_workspace_trusted(root) {
            return Err(EvalError::Untrusted(
                "workspace is not trusted; run 'vlie trust --grant' to trust it".to_owned(),
            ));
        }
        let script = match code {
            Code::Inline(text) => Script::text("eval", text.as_str()),
            Code::Packaged(name) => match crate::script::packaged(root, name, warn) {
                Ok(script) => script,
                Err(e @ ScriptLookupError::Untrusted(_)) => {
                    return Err(EvalError::Untrusted(e.to_string()));
                }
                Err(e @ ScriptLookupError::Unknown { .. }) => {
                    return tool_error(e.to_string());
                }
            },
        };
        let script = script
            .with_evaluation(options.mode, options.verify)
            .with_allow_dirty(options.allow_dirty);
        // stdout carries the protocol, and this writes to stderr alone.
        let cancelled = context.cancelled();
        // API exploration can run detached. Confined calls need the workspace
        // host even during exploration to translate declared path arguments.
        let explored = if confined {
            None
        } else {
            crate::script::explore(
                root,
                &script,
                Arguments::Json(&options.args),
                options.max_steps,
                Attached::Diagnostics,
                cancelled,
            )
        };
        if let Some(output) = explored {
            return outcome(output, &[], TextSource::Disk);
        }
        if let Some(reference) = options.base.as_deref() {
            let workspace = match ScriptWorkspace::open_base(root, None, reference, cancelled, warn)
            {
                Ok(workspace) => workspace,
                Err(crate::script::OpenError::Load(crate::CheckError::Git(
                    vlie_workspace_git::GitFallback::Untrusted,
                ))) => {
                    return Err(EvalError::Untrusted(
                        "workspace is not trusted; run 'vlie trust --grant' to trust it".to_owned(),
                    ));
                }
                Err(e) => return tool_error(format_error_chain(&e)),
            };
            let output = workspace.run(
                &script,
                Arguments::Json(&options.args),
                options.max_steps,
                Attached::Diagnostics,
                cancelled,
            );
            return outcome(output, &[], TextSource::Disk);
        }
        match (self.answer)(&script, options, cancelled) {
            Ok(Answer { output, unsaved }) => {
                let root = Vfs::canonical_path(root);
                let divergent: Vec<String> = unsaved
                    .iter()
                    .map(|path| crate::output::path_to_json_string(&crate::relativize(path, &root)))
                    .collect();
                outcome(output, &divergent, text_source(options))
            }
            Err(Failure::Untrusted(message)) => Err(EvalError::Untrusted(message)),
            Err(Failure::Tool(message)) => tool_error(message),
        }
    }
}

/// Runs a script on a workspace of its own, with the unsaved text of the
/// editors `daemon_process` serves, the daemon that started this process
/// (REQ-0767).
fn answer(
    daemon_process: Option<u32>,
    script: &Script,
    options: &EvalOptions,
    cancelled: &Arc<AtomicBool>,
) -> Result<Answer, Failure> {
    let root = &options.root;
    let confined = vlie_runtime::filesystem::is_confined();
    if !confined && !options.no_sync {
        ensure_synced(root, cancelled)?;
    }
    let buffers = crate::worker_editor_buffers(daemon_process.filter(|_| !confined), root)
        .map_err(|e| {
            Failure::tool(format_args!(
                "can't ask the daemon for unsaved editor buffers: {e}"
            ))
        })?;
    let overlays = match text_source(options) {
        TextSource::Overlay => buffers.as_slice(),
        TextSource::Disk => &[],
    };
    let workspace = ScriptWorkspace::open(root, None, overlays, cancelled, warn)?;
    let output = workspace.run(
        script,
        Arguments::Json(&options.args),
        options.max_steps,
        Attached::Diagnostics,
        cancelled,
    );
    Ok(Answer {
        output,
        unsaved: buffers.into_iter().map(|(path, _)| path).collect(),
    })
}

/// The exit code of a server that served `root` until `served`, after a
/// report of what ended it early.
pub fn exit_code(served: io::Result<()>, root: &Path) -> i32 {
    match served {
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

/// Runs the standalone MCP stdio server over `root`.
pub fn run(root: &Path, daemon_process: Option<u32>) -> i32 {
    // MCP reports closed pipes through its transport error path.
    #[cfg(unix)]
    // SAFETY: SIGPIPE is a valid signal and SIG_IGN is a predefined
    // disposition, so libc does not call a Rust signal handler.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    }
    let host = ScriptHost::new(
        |script, options, cancelled| answer(daemon_process, script, options, cancelled),
        |text| {
            drop(vlie_lsp::logging::Stderr.write_all(text.as_bytes()));
        },
    );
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
    exit_code(serve(), root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn diagnostic_provenance_looks_up_each_file_once() {
        let sources: Vec<_> = (0..128)
            .map(|index| (format!("File{index:03}.java"), "overlay".to_owned()))
            .collect();
        let mut items: Vec<_> = sources
            .iter()
            .rev()
            .map(|(file, _)| EvalItem::Diagnostic {
                object: json!({"file": file}),
                text: file.clone(),
            })
            .collect();
        items.push(EvalItem::Diagnostic {
            object: json!({"file":"other.java"}),
            text: "other".into(),
        });
        SOURCE_LOOKUPS.with(|count| count.set(0));
        let divergent = vec![
            "File001.java".to_owned(),
            "disk.java".to_owned(),
            "disk.java".to_owned(),
        ];
        let merged = merge_text_sources(&sources, &divergent, TextSource::Overlay);
        assert_eq!(merged.get("File001.java"), Some(&"overlay"));
        assert_eq!(merged.get("disk.java"), Some(&"disk"));
        assert_eq!(merged.len(), sources.len() + 1);
        assert_eq!(
            merge_text_sources(&[], &divergent, TextSource::Overlay).get("disk.java"),
            Some(&"overlay")
        );
        let records = name_text_sources(&mut items, &merged);
        assert_eq!(records.lines().count(), sources.len() + 1);
        let paths: Vec<_> = records
            .lines()
            .map(|line| {
                serde_json::from_str::<serde_json::Value>(line).unwrap()["file"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect();
        assert!(paths.windows(2).all(|pair| pair[0] < pair[1]));
        SOURCE_LOOKUPS.with(|count| assert_eq!(count.get(), items.len()));
        for item in &items[..sources.len()] {
            let EvalItem::Diagnostic { object, .. } = item else {
                panic!("diagnostic");
            };
            assert_eq!(object["text_source"], "overlay");
        }
        let EvalItem::Diagnostic { object, .. } = items.last().unwrap() else {
            panic!("diagnostic");
        };
        assert!(object.get("text_source").is_none());
    }
}
