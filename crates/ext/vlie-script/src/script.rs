// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A script and one run of it.

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use smol_str::SmolStr;
use starlark::PrintHandler;
use starlark::environment::{Globals, GlobalsBuilder, LibraryExtension, Module};
use starlark::eval::Evaluator;
use starlark::typing::Ty;
use starlark::values::{Value, ValueLike};
use vlie_core::FileId;
use vlie_extension_abi::FilePrecondition;
use vlie_extension_starlark::args::{ArgSchema, ArgValues};
use vlie_extension_starlark::{Budget, PluginFailure, Stability, sandbox};
use vlie_ide_edit::transaction::RefactoringTransaction;
use vlie_runtime::evaluation::{EvalMode, Verify};
use vlie_salsa::VlieDatabase;

use crate::api;
use crate::arguments::{self, Arguments};
use crate::diagnostic;
use crate::render::render;
use crate::top_level::{ARGS, MAIN, TopLevel};
use crate::workspace::{self, WorkspaceValue};
use vlie_script_api::PackagedScripts;
use vlie_script_execution::DiagnosticsDelta;
use vlie_script_execution::error::ScriptError;
use vlie_script_execution::limits::{Limits, MAX_LOG_BYTES};
use vlie_script_execution::run::{READ_ONLY_REFUSAL, Run, Stop};
use vlie_script_execution::snapshot::{Analysis, CodeActionMode, Snapshot};
use vlie_script_execution::watch::watched;

/// A script ready to run.
#[derive(Clone, Debug)]
pub struct Script {
    name: String,
    source: Arc<str>,
    stability: Stability,
    /// The manifest's declaration, or `None` for a script that declares its
    /// arguments itself.
    schema: Option<ArgSchema>,
    preconditions: Option<Vec<FilePrecondition>>,
    evaluation: Option<(EvalMode, Verify)>,
    allow_dirty: bool,
}

impl Script {
    /// A packaged script: the `entry` file of the extension whose manifest
    /// declares `schema` and admits `stability`.
    pub fn packaged(
        name: impl Into<String>,
        entry: Arc<str>,
        schema: ArgSchema,
        stability: Stability,
    ) -> Script {
        Script {
            name: name.into(),
            source: entry,
            stability,
            schema: Some(schema),
            preconditions: None,
            evaluation: None,
            allow_dirty: false,
        }
    }

    /// Whether the manifest declares a transform, which always gives the
    /// file preconditions an ordinary script can't have.
    fn is_transform(&self) -> bool {
        self.preconditions.is_some()
    }

    /// Restricts the packaged script's file candidates to these preconditions.
    pub fn with_preconditions(mut self, preconditions: Vec<FilePrecondition>) -> Self {
        self.preconditions = Some(preconditions);
        self
    }

    /// Select the transaction mode and verification for an evaluator call.
    pub fn with_evaluation(mut self, mode: EvalMode, verify: Verify) -> Self {
        self.evaluation = Some((mode, verify));
        self
    }

    /// Permit a commit to modify uncommitted source files.
    pub fn with_allow_dirty(mut self, allow: bool) -> Self {
        self.allow_dirty = allow;
        self
    }

    /// Whether this call explicitly allows writing dirty source.
    pub fn allow_dirty(&self) -> bool {
        self.allow_dirty
    }

    /// Mode of a CLI or MCP evaluation, if selected.
    pub fn evaluation(&self) -> Option<(EvalMode, Verify)> {
        self.evaluation
    }

    /// Inline text or a single file, which runs against this Vlie's own
    /// script API, experimental calls included (REQ-0791).
    pub fn text(name: impl Into<String>, source: impl Into<Arc<str>>) -> Script {
        Script {
            name: name.into(),
            source: source.into(),
            stability: Stability::Experimental,
            schema: None,
            preconditions: None,
            evaluation: None,
            allow_dirty: false,
        }
    }
}

/// What a run gives its caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunOutput {
    /// What the script printed, one line per `print`, apart from its result
    /// (REQ-0790).
    pub log: String,
    /// The result, or why there is none.
    pub result: Result<RunResult, ScriptError>,
}

/// What a script answered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunResult {
    /// The value as compact JSON.
    pub text: String,
    /// With [`Attached::Diagnostics`], each diagnostic the value holds as
    /// `vlie check --format json` prints it, its fixes included.
    pub diagnostics: Vec<serde_json::Value>,
    /// Text provenance `(relative_path, source_name)` recorded by overlay
    /// diagnostic calls during this run (REQ-0767, SPC-0760).
    pub overlay_text_sources: Vec<(String, String)>,
    /// A returned edit set, validated on the run's snapshot.
    pub transaction: Option<Box<RefactoringTransaction>>,
    /// Whether the transform requests another pass on its staged output.
    pub next_pass: bool,
    /// Whether a transform's staging run returned `ctx.edits`, whose
    /// [`Self::transaction`] the host still has to admit and pass through
    /// [`crate::SemanticGate`] before it previews or writes it. A host that
    /// does so clears this and sets [`Self::transaction_report`].
    pub gate_pending: bool,
    /// Outcome of previewing or writing the transaction.
    pub transaction_report: Option<Box<TransactionReport>>,
}

/// The run as a global function reaches it, without a host value receiver.
#[derive(starlark::any::ProvidesStaticType)]
pub(crate) struct Host(pub(crate) Arc<Run>);

/// A transaction's reported outcome after validation and optional writing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransactionReport {
    /// The outcome name.
    pub status: &'static str,
    /// Number of changed source files (a rename counts once).
    pub files_changed: usize,
    /// Unified diff of the validated edits.
    pub diff: String,
    /// Failure or recovery information, when present.
    pub error: Option<String>,
    /// Semantic diagnostic delta when verified with `no_new_errors`.
    pub diagnostics_delta: Option<DiagnosticsDelta>,
}

/// What a run gives apart from its result's text.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Attached {
    /// Nothing.
    Nothing,
    /// The diagnostics the result holds.
    Diagnostics,
}

/// One call of a script.
#[derive(Copy, Clone, Debug)]
pub struct Invocation<'a> {
    /// The script.
    pub script: &'a Script,
    /// The values for the arguments it declares.
    pub arguments: Arguments<'a>,
    /// What bounds the run.
    pub limits: Limits,
    /// What the caller reads next to the text.
    pub attached: Attached,
}

/// Collects `print`, up to [`MAX_LOG_BYTES`]. The first line past the bound
/// ends the log, so what is kept is always its beginning.
#[derive(Default)]
struct Log {
    text: RefCell<String>,
    full: Cell<bool>,
}

impl PrintHandler for Log {
    fn println(&self, line: &str) -> starlark::Result<()> {
        if self.full.get() {
            return Ok(());
        }
        let mut text = self.text.borrow_mut();
        if text.len() + line.len() < MAX_LOG_BYTES {
            text.push_str(line);
            text.push('\n');
        } else {
            self.full.set(true);
            text.push_str("(the rest of the log is dropped)\n");
        }
        Ok(())
    }
}

/// Runs a script on a snapshot from `snapshots` until it ends or `cancelled`
/// is set (REQ-0665, REQ-0788).
///
/// A write that waits for the snapshot cancels the run. The snapshot is
/// released. Read-only runs start once more on a new snapshot, while staging
/// runs end with a conflict. The calling thread needs the analysis stack (`vlie_runtime::depth::stack_size`).
///
/// # Panics
///
/// Re-raises the panic of a query the run waited for on another thread, once
/// the evaluator is gone.
pub fn run(
    invocation: Invocation<'_>,
    cancelled: &AtomicBool,
    snapshots: &mut dyn FnMut() -> Snapshot,
) -> RunOutput {
    let Ok(output) = try_run(invocation, cancelled, &mut || {
        Ok::<_, std::convert::Infallible>(snapshots())
    });
    output
}

/// [`run`] on snapshots that may be missing, such as those of a workspace
/// another owner can close. It asks for one, and for a second when a write
/// cancels a read-only run.
///
/// # Errors
///
/// Returns the error of `snapshots`. Nothing of a run that gets no second
/// snapshot is kept.
///
/// # Panics
///
/// As [`run`] does.
pub fn try_run<E>(
    invocation: Invocation<'_>,
    cancelled: &AtomicBool,
    snapshots: &mut dyn FnMut() -> Result<Snapshot, E>,
) -> Result<RunOutput, E> {
    for _ in 0..2 {
        match attempt(invocation, cancelled, snapshots()?, false) {
            Attempt::Done(output) => return Ok(output),
            // A staged transaction cannot continue after a workspace change.
            Attempt::Changed
                if invocation
                    .script
                    .evaluation
                    .is_some_and(|(mode, _)| mode != EvalMode::ReadOnly) =>
            {
                return Ok(RunOutput {
                    log: String::new(),
                    result: Err(ScriptError::Conflict),
                });
            }
            Attempt::NeedsWorkspace | Attempt::Changed => {}
        }
    }
    Ok(RunOutput {
        log: String::new(),
        result: Err(ScriptError::ChangedTwice),
    })
}

/// Execute a transform until it returns an edit set without requesting another
/// pass. `snapshots` stages the preceding pass's transaction in a private
/// workspace and returns a snapshot of its result. On the first request and
/// on a retry of the same pass, it receives `None`; staging happens once.
/// The embedding application owns this private workspace and discards it on
/// error. No files are written by the host. Each pass has its own evaluator,
/// limits, locations, and transaction.
///
/// # Errors
/// Returns the first script, staging, or pass-limit error. A pass that asks
/// for another pass must return a nonempty transaction.
///
/// # Panics
/// Re-raises a query panic as [`run`] does.
pub fn run_passes(
    invocation: Invocation<'_>,
    cancelled: &AtomicBool,
    max_passes: usize,
    snapshots: &mut dyn FnMut(Option<&RefactoringTransaction>) -> Result<Snapshot, ScriptError>,
) -> Result<Vec<RunOutput>, ScriptError> {
    let mut outputs: Vec<RunOutput> = Vec::new();
    for _ in 0..max_passes {
        let mut previous = outputs
            .last()
            .and_then(|output| output.result.as_ref().ok())
            .and_then(|result| result.transaction.as_deref());
        let output = try_run(invocation, cancelled, &mut || snapshots(previous.take()))?;
        let result = output.result.as_ref().map_err(Clone::clone)?;
        let tx = result
            .transaction
            .as_ref()
            .ok_or_else(|| ScriptError::Raised("a transform must return ctx.edits".to_owned()))?;
        let next = result.next_pass;
        if next && tx.is_empty() {
            return Err(ScriptError::Raised(
                "another pass requires a nonempty edit set".to_owned(),
            ));
        }
        outputs.push(output);
        if !next {
            return Ok(outputs);
        }
    }
    Err(ScriptError::Raised(format!(
        "the transform exceeded its {max_passes}-pass limit"
    )))
}

/// Runs a script that explores the API or embedded skills without a workspace
/// loaded, so discovery needs no sync, trust or source reads.
///
/// Returns `None` for a staging script, a script that has no API exploration
/// or transaction call, or one that reads the workspace. The caller then
/// loads the workspace and runs it with [`run`].
///
/// # Panics
///
/// As [`run`] does.
pub fn run_without_workspace(
    invocation: Invocation<'_>,
    cancelled: &AtomicBool,
    scripts: PackagedScripts,
) -> Option<RunOutput> {
    if invocation
        .script
        .evaluation
        .is_some_and(|(mode, _)| mode != EvalMode::ReadOnly)
    {
        return None;
    }
    if !mentions_word(&invocation.script.source, "api")
        && !mentions_word(&invocation.script.source, "skills")
        && !mentions_word(&invocation.script.source, "tx")
    {
        return None;
    }
    let snapshot = Snapshot {
        db: VlieDatabase::default(),
        root: SmolStr::default(),
        analysis: Arc::new(NoAnalysis),
        scripts,
    };
    match attempt(invocation, cancelled, snapshot, true) {
        Attempt::Done(output) => Some(output),
        Attempt::NeedsWorkspace | Attempt::Changed => None,
    }
}

/// Whether `source` contains `word` bounded by non-identifier characters.
fn mentions_word(source: &str, word: &str) -> bool {
    let bytes = source.as_bytes();
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut start = 0;
    while let Some(offset) = source[start..].find(word) {
        let at = start + offset;
        let end = at + word.len();
        let left_ok = at == 0 || !is_ident(bytes[at - 1]);
        let right_ok = end == bytes.len() || !is_ident(bytes[end]);
        if left_ok && right_ok {
            return true;
        }
        start = at + 1;
    }
    false
}

/// The analysis of no workspace, which no run asks.
struct NoAnalysis;

impl Analysis for NoAnalysis {
    fn diagnostics(
        &self,
        _: &VlieDatabase,
        _: &[FileId],
        _: CodeActionMode,
    ) -> Option<Vec<serde_json::Value>> {
        None
    }
}

enum Attempt {
    Done(RunOutput),
    /// An actual workspace revision change cancelled the run.
    Changed,
    NeedsWorkspace,
}

fn attempt(
    invocation: Invocation<'_>,
    cancelled: &AtomicBool,
    snapshot: Snapshot,
    detached: bool,
) -> Attempt {
    if cancelled.load(Ordering::Acquire) {
        return Attempt::Done(RunOutput {
            log: String::new(),
            result: Err(ScriptError::Cancelled),
        });
    }
    let limits = invocation.limits;
    let stability = invocation.script.stability;
    let selection = match invocation
        .script
        .preconditions
        .as_deref()
        .map(vlie_script_execution::selection::Selection::new)
        .transpose()
    {
        Ok(selection) => selection,
        Err(error) => {
            return Attempt::Done(RunOutput {
                log: String::new(),
                result: Err(ScriptError::Load(error.to_string())),
            });
        }
    };
    let run = Arc::new(Run::new(
        snapshot,
        stability,
        limits,
        detached,
        selection,
        invocation.script.evaluation,
    ));
    let log = Log::default();
    let started = Instant::now();
    let look = || {
        if run.is_stopped() {
            run.cancel_queries();
        } else if cancelled.load(Ordering::Acquire) {
            run.stop(Stop::Cancelled);
        } else if started.elapsed() >= limits.deadline {
            run.stop_for_deadline();
        } else if run.is_outdated() {
            run.stop(Stop::Changed);
        }
    };
    let result = watched(look, || {
        // The evaluator and its heap are gone when this returns, so `run`
        // holds the last handle to the snapshot.
        Module::with_temp_heap(|module| evaluate(invocation, &run, &module, &log))
    })
    .and_then(|result| result);
    if !run.is_stopped()
        && let Ok(result) = &result
        && let Some(tx) = result.transaction.as_deref()
        && (result.gate_pending
            || invocation.script.is_transform()
            || invocation
                .script
                .evaluation()
                .is_some_and(|(_, verify)| verify == Verify::NoNewErrors))
    {
        run.retain_staged_trial(tx);
    }
    let stop = run.stop_reason();
    drop(run);
    let result = match stop {
        None => result,
        Some(Stop::Changed) => return Attempt::Changed,
        Some(Stop::NeedsWorkspace) => return Attempt::NeedsWorkspace,
        Some(Stop::Panicked) => {
            std::panic::resume_unwind(Box::new(salsa::Cancelled::PropagatedPanic))
        }
        Some(Stop::Cancelled) => Err(ScriptError::Cancelled),
        Some(Stop::Deadline { single_call }) => Err(ScriptError::Deadline {
            seconds: limits.deadline.as_secs(),
            single_call,
        }),
        Some(Stop::Ticks(call)) => Err(ScriptError::Ticks {
            ticks: limits.ticks,
            call: Some(call.to_owned()),
        }),
        Some(Stop::InvalidOverlay(message)) => Err(ScriptError::InvalidOverlay(message)),
        Some(Stop::Raised(message)) => Err(ScriptError::Raised(message)),
    };
    Attempt::Done(RunOutput {
        log: log.text.into_inner(),
        result,
    })
}

/// The functions and types every script sees: a plugin's, and the host's.
fn globals() -> Globals {
    GlobalsBuilder::extended_by(&[LibraryExtension::StructType, LibraryExtension::Print])
        .with(workspace::globals)
        .with(api::globals)
        .with_namespace("arg", arguments::arg_types)
        .build()
}

/// The declaration in the statement `source`, the script's `ARGS = ...`.
///
/// It runs in a module of its own with the `arg` namespace alone, so an
/// invocation it refuses has run nothing else of the script (REQ-0789). What
/// it spends counts toward the run.
fn declared_schema(
    script: &Script,
    source: &str,
    budget: Budget,
    run: &Run,
) -> Result<ArgSchema, ScriptError> {
    let ast = sandbox::parse(&script.name, source)?;
    let globals = GlobalsBuilder::standard()
        .with_namespace("arg", arguments::arg_types)
        .build();
    Module::with_temp_heap(|module| {
        let mut eval = Evaluator::new(&module);
        sandbox::limit(&mut eval, budget).map_err(|over| failure(over, budget.ticks))?;
        eval.set_check_cancelled(Box::new(|| run.must_stop()));
        let evaluated = eval.eval_module(ast, &globals).map(|_| ());
        run.charge_items(eval.get_total_tick_count());
        evaluated.map_err(|e| match sandbox::budget_failure(&eval, budget) {
            Some(over) => failure(over, budget.ticks),
            None => ScriptError::Declaration(format!(
                "it is read before the script runs, so it may name only `arg` and the \
                 language's own functions: {e}"
            )),
        })?;
        let value = module
            .get(ARGS)
            .ok_or_else(|| ScriptError::Declaration("it has no value".to_owned()))?;
        arguments::declared(value)
    })
}

/// Checks `given` against what `script` declares, before any of the script
/// runs, and returns the declaration with the values.
fn checked_arguments(
    script: &Script,
    given: Arguments<'_>,
    top_level: &TopLevel,
    budget: Budget,
    run: &Run,
) -> Result<(ArgSchema, ArgValues), ScriptError> {
    let schema = match &script.schema {
        Some(_) if top_level.declares_args() => {
            return Err(ScriptError::Declaration(
                "the manifest already declares the script's arguments".to_owned(),
            ));
        }
        Some(schema) => schema.clone(),
        None => match top_level.args_statement(&script.source)? {
            Some(statement) => declared_schema(script, &statement, budget, run)?,
            None => ArgSchema::default(),
        },
    };
    let values = given.check(&schema, run)?;
    let declares = script.schema.is_some() || top_level.declares_args();
    if declares && !top_level.has_main() {
        return Err(without_main(script));
    }
    Ok((schema, values))
}

fn without_main(script: &Script) -> ScriptError {
    ScriptError::Load(format!(
        "{}: a script with declared arguments must define `{MAIN}(args)`",
        script.name
    ))
}

/// The actual callable bound to `main` determines its calling convention.
/// Read only the two parameter names and their passing modes, avoiding
/// evaluation or rendering of their default values.
fn context_main(main: Value<'_>) -> bool {
    let Some(spec) = main.parameters_spec().filter(|spec| spec.len() == 2) else {
        return false;
    };
    let params = spec.documentation_with_default_value_formatter(
        vec![Ty::any(); 2],
        Default::default(),
        |_| String::new(),
    );
    let mut positional = params.pos_only.iter().chain(&params.pos_or_named);
    positional.next().is_some_and(|param| param.name == "ctx") && positional.next().is_some()
}

fn evaluate<'v>(
    invocation: Invocation<'_>,
    run: &Arc<Run>,
    module: &Module<'v>,
    log: &Log,
) -> Result<RunResult, ScriptError> {
    let Invocation { script, limits, .. } = invocation;
    let budget = Budget {
        ticks: limits.ticks,
        heap_bytes: limits.heap_bytes,
    };
    let ast = sandbox::parse(&script.name, &script.source)?;
    let top_level = TopLevel::of(&ast);
    let (schema, values) =
        checked_arguments(script, invocation.arguments, &top_level, budget, run)?;
    let mode = script.evaluation.map(|(mode, _)| mode);
    // A transform exists to edit, so none of it runs without a mode that
    // says what happens to its edits.
    if script.is_transform() && mode == Some(EvalMode::ReadOnly) {
        return Err(ScriptError::Raised(READ_ONLY_REFUSAL.to_owned()));
    }

    let globals = globals();
    let host = Host(Arc::clone(run));
    let mut eval = Evaluator::new(module);
    let main_budget = Budget {
        ticks: budget.ticks.saturating_sub(run.charged_ticks()),
        heap_bytes: budget.heap_bytes,
    };
    if main_budget.ticks == 0 && limits.ticks > 0 {
        return Err(ScriptError::Ticks {
            ticks: limits.ticks,
            call: None,
        });
    }
    sandbox::limit(&mut eval, main_budget).map_err(|over| failure(over, limits.ticks))?;
    eval.set_check_cancelled(Box::new(|| run.must_stop()));
    eval.set_print_handler(log);
    eval.extra = Some(&host);
    let heap = module.heap();
    let workspace = heap.alloc(WorkspaceValue {
        run: Arc::clone(run),
    });
    module.set("workspace", workspace);
    // The short name `api` takes too.
    module.set("ws", workspace);
    module.set("ctx", workspace);
    module.set(
        "tx",
        heap.alloc(crate::edits::tx::TransactionValue {
            run: Arc::clone(run),
        }),
    );

    let args = arguments::alloc(run, heap, &schema, &values)?;
    let last = eval
        .eval_module(ast, &globals)
        .map_err(|e| raised(&eval, run, main_budget, limits.ticks, &e))?;
    let value: Value<'v> = match module.get(MAIN) {
        Some(main) if context_main(main) => eval
            .eval_function(main, &[workspace, args], &[])
            .map_err(|e| raised(&eval, run, main_budget, limits.ticks, &e))?,
        Some(main) => eval
            .eval_function(main, &[args], &[])
            .map_err(|e| raised(&eval, run, main_budget, limits.ticks, &e))?,
        // A script with declared arguments requires a main binding.
        None if script.schema.is_some() || top_level.declares_args() => {
            return Err(without_main(script));
        }
        None => last,
    };

    // The evaluator counts neither the host's charges nor what rendering
    // reads, so the whole run is measured once more at its end (REQ-0784).
    run.settle(eval.get_total_tick_count());
    let returned_edits = value.downcast_ref::<crate::edits::EditsValue>().is_some();
    let staging = mode.is_some_and(|mode| mode != EvalMode::ReadOnly);
    if staging && script.is_transform() && !returned_edits {
        return Err(ScriptError::Raised(
            "the script returned no edit set".to_owned(),
        ));
    }
    // An edit set with nothing in it is refused like any other.
    if returned_edits && mode == Some(EvalMode::ReadOnly) {
        return Err(ScriptError::Raised(READ_ONLY_REFUSAL.to_owned()));
    }
    let (transaction, next_pass) = if staging || returned_edits {
        // Only a packaged script declares a schema.
        if returned_edits && script.schema.is_some() && !script.is_transform() {
            return Err(ScriptError::Raised(
                "only a packaged transform may return ctx.edits".to_owned(),
            ));
        }
        let (transaction, next_pass) =
            crate::edits::finish(run).map_err(|e| ScriptError::Raised(e.to_string()))?;
        (Some(Box::new(transaction)), next_pass)
    } else {
        (None, false)
    };
    let rendered = render(
        run,
        heap,
        if returned_edits {
            Value::new_none()
        } else {
            value
        },
    );
    let result = rendered.and_then(|rendered| {
        let diagnostics = match invocation.attached {
            Attached::Nothing => Vec::new(),
            Attached::Diagnostics => diagnostic::complete(run, &rendered.diagnostics)
                .map_err(|e| ScriptError::Raised(e.to_string()))?,
        };
        if staging && next_pass {
            return Err(ScriptError::Raised(
                "another transform pass requires the transform runner".to_owned(),
            ));
        }
        let gate_pending = staging && script.is_transform();
        if let Some(over) = sandbox::budget_failure(&eval, main_budget) {
            return Err(failure(over, limits.ticks));
        }
        if run.is_over_budget() {
            return Err(ScriptError::Ticks {
                ticks: limits.ticks,
                call: None,
            });
        }
        // The gate may change the transaction, so it prepares what it admits.
        if staging
            && !gate_pending
            && let Some(tx) = transaction.as_deref()
        {
            run.read_base(|db| run.analysis().prepare_transaction(db, tx))
                .map_err(|e| ScriptError::Raised(e.to_string()))?
                .map_err(|e| ScriptError::Raised(e.to_string()))?;
        }
        Ok(RunResult {
            text: rendered.text,
            diagnostics,
            overlay_text_sources: run.take_overlay_text_sources(),
            transaction,
            next_pass,
            gate_pending,
            transaction_report: None,
        })
    });
    if let Some(over) = sandbox::budget_failure(&eval, main_budget) {
        return Err(failure(over, limits.ticks));
    }
    if run.is_over_budget() {
        return Err(ScriptError::Ticks {
            ticks: limits.ticks,
            call: None,
        });
    }
    result
}

/// The error of an evaluation that failed: a passed budget, or what the
/// script raised.
fn raised(
    eval: &Evaluator<'_, '_, '_>,
    run: &Run,
    budget: Budget,
    configured_ticks: u64,
    error: &starlark::Error,
) -> ScriptError {
    match sandbox::budget_failure(eval, budget) {
        Some(over) => failure(over, configured_ticks),
        None => ScriptError::Raised(match api::hint(error, run.refused_by()) {
            Some(hint) => format!("{error}\n{hint}"),
            None => error.to_string(),
        }),
    }
}

fn failure(failure: PluginFailure, configured_ticks: u64) -> ScriptError {
    match failure {
        PluginFailure::StepBudget(_) => ScriptError::Ticks {
            ticks: configured_ticks,
            call: None,
        },
        PluginFailure::HeapBudget(bytes) => ScriptError::Heap { bytes },
        PluginFailure::Error(text) | PluginFailure::Invalid(text) => ScriptError::Raised(text),
        // A run loads no plugin.
        PluginFailure::NotLoaded(id) => ScriptError::Raised(format!("`{id}` isn't loaded")),
    }
}
