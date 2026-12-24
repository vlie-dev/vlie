// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod bench;
mod doctor;
mod mcp;
mod project_cli;
mod streams;

use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::PathBuf;

use vlie::BUILD_ID;
use vlie::cli::{
    BenchScenario, BuildSystem, CaptureArg, Commands, Invocation, OutputFormat, SeverityFloor,
};
use vlie::handoff::Handoff;
use vlie::terminal::ColorChoice;

use crate::streams::{emit, report};

/// Parsing, HIR lowering and type inference are allocation-dominated: every
/// phase builds and drops large graphs of small, short-lived nodes. The system
/// allocator is a poor fit for that shape, and a worse one once analysis runs
/// on several threads, where its cross-thread contention shows up exactly where
/// parallel speedup is supposed to appear. `mimalloc` is sized for many small
/// allocations with per-thread heaps, so the gain grows with the thread count
/// instead of shrinking.
#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc(mimalloc::MiMalloc);

/// Return `mimalloc`'s free pages to the operating system, which a
/// long-running server asks for after it drops memos (ADR-0871).
///
/// `mi_collect` reaches the calling thread's heap and the segments the heaps
/// of exited threads abandoned, not the free pages a live thread's heap
/// keeps, and `mimalloc` has no call that collects another thread's heap. The
/// language server's analysis threads exit after a second idle, before its
/// soft flush calls this, so the pages they freed are abandoned by then; a
/// thread still alive keeps its free pages until it collects or exits.
fn purge_allocator() {
    // SAFETY: `mi_collect` takes no pointer and only walks `mimalloc`'s own
    // heaps, which is safe from any thread at any time.
    unsafe { libmimalloc_sys::mi_collect(true) }
}

/// `mimalloc`, plus a counter, so "is this workload allocation-bound?" can be
/// answered with a number instead of a guess.
///
/// The parallel-analysis plan proposes a bump arena per inferred body (item
/// C4), on the reasoning that inference allocates heavily into short-lived
/// scratch. That is plausible and expensive to act on — it means a new
/// dependency and rewriting several hundred allocation sites — and three
/// unmeasured predictions have already failed on this workload. Counting first
/// costs a few atomic increments and settles it.
///
/// `VLIE_ALLOC_STATS=1` prints the totals on exit; otherwise the counters are
/// written and never read, which is a relaxed atomic add per allocation.
struct CountingAlloc(mimalloc::MiMalloc);

// SAFETY: every method forwards directly to `mimalloc`'s own implementation
// with the layout and pointer it was given, adding only relaxed counter
// arithmetic. The counters touch no allocator state, so the wrapper upholds
// exactly the contract the inner allocator does.
unsafe impl std::alloc::GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        vlie_common::alloc_stats::record_alloc(layout.size());
        // SAFETY: the caller upholds `alloc`'s contract for `layout`, and it is
        // passed on unchanged.
        unsafe { self.0.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
        vlie_common::alloc_stats::record_dealloc(layout.size());
        // SAFETY: `ptr` came from this allocator's `alloc` with `layout`, as
        // the caller guarantees, and both are passed on unchanged.
        unsafe { self.0.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: std::alloc::Layout, new_size: usize) -> *mut u8 {
        vlie_common::alloc_stats::record_realloc(layout.size(), new_size);
        // SAFETY: the caller upholds `realloc`'s contract for `ptr`, `layout`
        // and `new_size`, and all three are passed on unchanged.
        unsafe { self.0.realloc(ptr, layout, new_size) }
    }
}

/// Print allocation totals when `VLIE_ALLOC_STATS=1`.
fn report_alloc_stats() {
    use vlie_common::alloc_stats;
    if std::env::var("VLIE_ALLOC_STATS").as_deref() != Ok("1") {
        return;
    }
    let count = alloc_stats::allocations();
    let bytes = alloc_stats::allocated_bytes();
    report(format_args!(
        "Allocations: {count} calls, {:.1} MiB requested, {:.0} B mean.",
        bytes as f64 / (1024.0 * 1024.0),
        if count == 0 {
            0.0
        } else {
            bytes as f64 / count as f64
        }
    ));
    // Spans overlap by design — a call resolution contains overload selection —
    // so these are shares of the total, never addends.
    for (name, span) in alloc_stats::spans() {
        if span.entries == 0 {
            continue;
        }
        report(format_args!(
            "  {name:<16} {:>12} allocs ({:>5.1}%) {:>12} retained ({:>5.1}% of span) over {:>8} entries",
            span.allocations,
            100.0 * span.allocations as f64 / count.max(1) as f64,
            span.retained,
            100.0 * span.retained as f64 / span.allocations.max(1) as f64,
            span.entries
        ));
    }
}

/// Whether a panic on any thread ends the process with exit code 2. Every
/// command but `vlie lsp` sets it; the language server recovers from the
/// panics of its request handlers and keeps the protocol's exit codes.
static EXIT_ON_PANIC: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The engine's own line when it is started without a command to run.
const USAGE: &str = "usage: vlied --oneshot <command> ... | vlied --build-id";

/// Reports [`USAGE`] and returns the exit code of a usage error.
fn refuse_invocation() -> i32 {
    report(format_args!("{USAGE}"));
    2
}

fn main() {
    let mut args: Vec<OsString> = std::env::args_os().collect();
    let handoff = match args.get(1).and_then(|arg| arg.to_str()) {
        // Answered before anything else starts: `vlie` asks it of its
        // sibling ahead of every command (REQ-0768).
        Some("--build-id") if args.len() == 2 => {
            std::process::exit(match emit(format_args!("{BUILD_ID}\n")) {
                Ok(()) => 0,
                Err(code) => code,
            });
        }
        Some("--oneshot") => {
            let mut command_line = args.split_off(2);
            let handoff = Handoff::take(&mut command_line);
            if command_line.is_empty() {
                std::process::exit(refuse_invocation());
            }
            // The client checked this file before starting it, and it may
            // have been replaced since (REQ-0768).
            if let Some(client) = &handoff.client_build_id
                && client != BUILD_ID
            {
                let engine = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("vlied"));
                report(format_args!(
                    "{}",
                    vlie::handoff::mismatch(&engine, BUILD_ID, client)
                ));
                std::process::exit(2);
            }
            // Help, usage errors and re-runs all name the command the user
            // typed, which is `vlie`'s.
            args = std::iter::once(OsString::from("vlie"))
                .chain(command_line)
                .collect();
            handoff
        }
        _ => std::process::exit(refuse_invocation()),
    };
    // The default hook prints the panic message; then a panic that no
    // isolation boundary catches ends the process with exit code 2 like every
    // other failed run, never Rust's panic status 101 (REQ-0729). A panic the
    // analysis driver or the fix offers catch stays a diagnostic or a skipped
    // provider (REQ-9888, REQ-1460).
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default_hook(info);
        if EXIT_ON_PANIC.load(std::sync::atomic::Ordering::Relaxed)
            && !vlie_common::isolation::is_isolated()
        {
            std::process::exit(2);
        }
    }));
    reset_sigpipe();
    vlie_common::memory::set_purge(purge_allocator);
    // The work runs on a thread with the analysis stack, which the depth
    // budget is sized against and `VLIE_STACK_SIZE` sets (REQ-9954).
    let stack = vlie_common::depth::stack_size();
    if let Some(warning) = vlie_common::depth::stack_size_warning() {
        report(format_args!("{warning}"));
    }
    let spawned = std::thread::Builder::new()
        .stack_size(stack)
        .spawn(move || run(&args, &handoff));
    let worker = match spawned {
        Ok(worker) => worker,
        Err(e) => {
            // A failed start is a failed run, which exits 2 (REQ-3227).
            report(format_args!(
                "Error: the analysis thread with a {} MiB stack didn't start: {e}",
                stack / (1024 * 1024)
            ));
            std::process::exit(2);
        }
    };
    std::process::exit(worker_exit_code(&worker.join()));
}

/// The process exit code once the worker thread has finished. A panic is an
/// internal failure, which exits 2 like every other failed run (REQ-3227);
/// the panic hook has already printed the panic message.
fn worker_exit_code(result: &std::thread::Result<i32>) -> i32 {
    worker_exit_code_with(result, &mut std::io::stderr())
}

fn worker_exit_code_with(
    result: &std::thread::Result<i32>,
    stderr: &mut dyn std::io::Write,
) -> i32 {
    match result {
        Ok(code) => *code,
        Err(_) => {
            let _ = writeln!(stderr, "Error: internal failure; the analysis panicked");
            2
        }
    }
}

/// The exit code of a `vlie check` that produced no answer: a configuration
/// error or analysis canceled before every file was checked. Both exit 2
/// (REQ-3227), so a caller can tell a failed run from a clean one.
fn check_failure_exit(error: &vlied::CheckError, stderr: &mut dyn std::io::Write) -> i32 {
    let _ = writeln!(stderr, "Error: {error}");
    2
}

fn run_watch_command(
    project_dir: &std::path::Path,
    options: vlied::WatchOptions<'_>,
    stdout: &mut dyn std::io::Write,
    stderr: &mut dyn std::io::Write,
) -> i32 {
    if let Err(e) = vlied::run_check_watch(project_dir, options, stdout, stderr) {
        let _ = writeln!(stderr, "Error: {e}");
        return 2;
    }
    0
}

/// Restore the default (terminate) disposition for `SIGPIPE`.
///
/// Rust's runtime ignores `SIGPIPE` by default, so a write to a closed pipe
/// (piping `vlie check`'s output into `less`/`head` and quitting early) comes
/// back as an `Err` instead of killing the process — and `println!`/`print!`
/// unconditionally panic on that `Err`. Every well-behaved Unix CLI (`cat`,
/// `grep`, ...) instead lets `SIGPIPE` terminate the process directly, so a
/// closed reader ends the writer silently rather than panicking. A no-op on
/// non-Unix targets, which have no `SIGPIPE` to reset.
#[cfg(unix)]
fn reset_sigpipe() {
    // SAFETY: `signal` with `SIG_DFL` for `SIGPIPE` only restores libc's own
    // default disposition; it has no preconditions beyond running before any
    // I/O that could trigger the signal, which this call, at the very start
    // of `main`, satisfies.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
}

#[cfg(not(unix))]
fn reset_sigpipe() {}

/// Install `vlie sync`'s log: the sync's warnings, and under `--verbose`
/// what it did, as plain lines on stderr beside its progress.
fn install_sync_log(verbose: bool) {
    let level = if verbose {
        tracing::Level::INFO
    } else {
        tracing::Level::WARN
    };
    let subscriber = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .with_target(false)
        .without_time()
        .with_max_level(level)
        .finish();
    if let Err(e) = tracing::subscriber::set_global_default(subscriber) {
        report(format_args!("The sync's log isn't installed: {e}"));
    }
}

/// Send driver errors to stderr even when phase reporting is disabled.
fn install_check_log() -> bool {
    use tracing_subscriber::filter::Targets;
    use tracing_subscriber::layer::SubscriberExt;

    let stderr = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .with_target(false)
        .with_level(false)
        .without_time();
    let phases = std::env::var_os("VLIE_PHASES").is_some();
    let mut filter = Targets::new().with_target("vlie_analysis::driver", tracing::Level::ERROR);
    if phases {
        filter = filter.with_target(vlie_analysis::PHASE_TARGET, tracing::Level::INFO);
    }
    let subscriber = tracing_subscriber::registry().with(filter).with(stderr);
    if let Err(e) = tracing::subscriber::set_global_default(subscriber) {
        report(format_args!("The check log isn't installed: {e}"));
    }
    phases
}

/// Install the language server's log: plain text on stderr, because stdout
/// carries the protocol, and every kept event in the client's trace
/// (ADR-0469, REQ-9955, REQ-9956). `VLIE_LOG`, else `RUST_LOG`, holds the
/// filter directive, as REQ-8874 names them, and `warn` holds when neither
/// is set or the directive doesn't parse, because a typo in a variable must
/// not stop the editor's server.
fn install_lsp_log() {
    use tracing_subscriber::EnvFilter;
    use tracing_subscriber::Layer as _;
    use tracing_subscriber::layer::SubscriberExt;

    let directive = std::env::var("VLIE_LOG")
        .or_else(|_| std::env::var("RUST_LOG"))
        .unwrap_or_default();
    let filter = if directive.trim().is_empty() {
        EnvFilter::new("warn")
    } else {
        EnvFilter::try_new(&directive).unwrap_or_else(|e| {
            report(format_args!(
                "Ignoring the log filter {directive:?}, which doesn't parse: {e}"
            ));
            EnvFilter::new("warn")
        })
    };
    // An event the client receives typed, with its severity, isn't written
    // here too: the client labels every stderr line an error.
    let stderr = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .with_filter(tracing_subscriber::filter::dynamic_filter_fn(
            |metadata, _| !vlie_lsp::logging::sent_typed(metadata),
        ));
    let subscriber = tracing_subscriber::registry()
        .with(filter)
        .with(stderr)
        .with(vlie_lsp::logging::ClientLog);
    if let Err(e) = tracing::subscriber::set_global_default(subscriber) {
        report(format_args!(
            "The language server's log isn't installed: {e}"
        ));
    }
}

fn build_system(arg: BuildSystem) -> vlie_project::BuildSystemOverride {
    match arg {
        BuildSystem::Gradle => vlie_project::BuildSystemOverride::Gradle,
        BuildSystem::Maven => vlie_project::BuildSystemOverride::Maven,
    }
}

fn capture_mode(arg: CaptureArg) -> vlie_project::CaptureMode {
    vlie_project::CaptureMode::from_enabled(arg == CaptureArg::On)
}

fn severity(floor: SeverityFloor) -> vlie_common::Severity {
    match floor {
        SeverityFloor::Error => vlie_common::Severity::Error,
        SeverityFloor::Warning => vlie_common::Severity::Warning,
        SeverityFloor::Information => vlie_common::Severity::Information,
        SeverityFloor::Hint => vlie_common::Severity::Hint,
    }
}

/// Run `vlie init`: write `.vlie.toml` in the current directory, never over
/// an existing one. Exits 2 on failure (REQ-0729).
fn run_init(options: vlied::init::InitOptions, quiet: bool) -> i32 {
    let dir = match std::env::current_dir() {
        Ok(dir) => dir,
        Err(e) => {
            report(format_args!("vlie: cannot read the current directory: {e}"));
            return 2;
        }
    };
    match vlied::init::write(&dir, options) {
        Ok(()) => {
            if !quiet {
                let created = emit(format_args!(
                    "Created {}\n",
                    vlie_project::config::CONFIG_FILE_NAME
                ));
                if let Err(code) = created {
                    return code;
                }
            }
            0
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            report(format_args!(
                "vlie: {} already exists; remove it to write a new one",
                vlie_project::config::CONFIG_FILE_NAME
            ));
            2
        }
        Err(e) => {
            report(format_args!(
                "vlie: cannot write {}: {e}",
                vlie_project::config::CONFIG_FILE_NAME
            ));
            2
        }
    }
}

fn run(args: &[OsString], handoff: &Handoff) -> i32 {
    let Invocation {
        cli,
        color,
        color_choice,
    } = match vlie::cli::parse(args) {
        Ok(invocation) => invocation,
        Err(code) => return code,
    };
    if matches!(cli.command, Some(Commands::Lsp { .. })) {
        EXIT_ON_PANIC.store(false, std::sync::atomic::Ordering::Relaxed);
    } else {
        EXIT_ON_PANIC.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    let watch = matches!(cli.command, Some(Commands::Check { watch: true, .. }));
    if let Err(e) = vlie::handoff::follow_client(handoff, watch) {
        report(format_args!("Error: can't follow the vlie process: {e}"));
        return 2;
    }
    let format = cli.format;
    let config = cli.config;
    let quiet = cli.quiet;
    let verbose = cli.verbose;

    match cli.command {
        // `vlie` answers a line without a command itself.
        None => refuse_invocation(),
        Some(Commands::Version { json }) => {
            vlie::cli::print_version(json || format == OutputFormat::Json);
            0
        }
        Some(Commands::Sync {
            project_dir,
            build_system,
            offline,
            build,
            resync,
            capture,
            trust,
        }) => {
            let project_dir = if project_dir.as_os_str() == "." {
                std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
            } else {
                project_dir
            };

            if trust && let Err(e) = vlie_project::trust_workspace(&project_dir) {
                return project_cli::report_failure(project_cli::format_error_chain(&e));
            }

            install_sync_log(verbose);
            let mut options = vlie_project::SyncOptions::new(project_dir.clone())
                .verbose_if(verbose)
                .offline_if(offline)
                .resync_if(resync)
                .capture_mode(capture_mode(capture))
                .with_build_system(build_system.map(self::build_system))
                .with_progress(|line| report(format_args!("{}", project_cli::plain(line))));
            options.build = build;

            if !quiet && vlie_project::is_workspace_trusted(&project_dir) {
                report(format_args!(
                    "Syncing project at {}...",
                    project_dir.display()
                ));
            }

            let sync_log = tracing_subscriber::fmt()
                .with_writer(std::io::stderr)
                .with_target(false)
                .without_time()
                .with_ansi(false)
                .with_level(false)
                .finish();
            let _log = tracing::subscriber::set_default(sync_log);
            match vlie_project::sync(&project_dir, &options) {
                Ok(config) => {
                    // A model some build of which failed is written but not
                    // complete, so it isn't reported as synced (REQ-8698);
                    // the sync still exits 0, because a usable model was
                    // written (REQ-1128, REQ-1129). `--quiet` drops the
                    // success line and keeps the failures, which are errors.
                    if config.is_complete() {
                        if !quiet {
                            report(format_args!(
                                "Success! Synced {} module(s) to .vlie/project.json",
                                config.modules.len()
                            ));
                        }
                    } else {
                        report(format_args!(
                            "Synced {} module(s) to .vlie/project.json with failures:",
                            config.modules.len()
                        ));
                        project_cli::report_incomplete(&config);
                        report(format_args!(
                            "The model may be incomplete; fix the failures and re-run \
                             `vlie sync --resync`."
                        ));
                    }
                    if let Some(captured) = vlie_project::sync::capture::load_captured(&project_dir)
                        .and_then(|captured| captured.report())
                    {
                        report(format_args!("Warning: {}", project_cli::plain(&captured)));
                    }
                    0
                }
                Err(e) => project_cli::report_sync_failure(&e),
            }
        }
        Some(Commands::Init {
            build_system,
            java_version,
            kotlin,
        }) => run_init(
            vlied::init::InitOptions {
                build_system: build_system.map(self::build_system),
                java_version,
                kotlin,
            },
            quiet,
        ),
        Some(Commands::Trust { revoke, grant }) => project_cli::trust(revoke, grant),
        Some(Commands::Doctor { project }) => doctor::run(&project, config.as_deref(), format),
        Some(Commands::Check {
            project_dir,
            watch,
            output,
            no_sync,
            jobs,
            file,
            min_severity,
            fail_on,
            dump_cst,
        }) => {
            if dump_cst {
                let Some(file) = file.as_deref() else {
                    return 2;
                };
                let mut out = std::io::BufWriter::new(std::io::stdout().lock());
                let result = vlied::cst_dump::dump_cst(file, &mut out);
                // A flush failure (a closed pipe) is as fatal as a write one.
                let result = result.and_then(|()| {
                    std::io::Write::flush(&mut out).map_err(vlied::cst_dump::DumpCstError::Write)
                });
                return match result {
                    Ok(()) => 0,
                    Err(e) => {
                        let mut message = format!("Error: {e}");
                        let mut cause = std::error::Error::source(&e);
                        while let Some(c) = cause {
                            // Writing into a `String` can't fail.
                            let _ = write!(message, ": {c}");
                            cause = c.source();
                        }
                        report(format_args!("{message}"));
                        2
                    }
                };
            }
            let project_dir = if project_dir.as_os_str() == "." {
                std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
            } else {
                project_dir
            };
            let color = color && (output.is_none() || color_choice == ColorChoice::Always);
            // A missing or mistyped root would index nothing and pass as clean.
            if !project_dir.is_dir() {
                return project_cli::report_failure(format_args!(
                    "project directory {} is not a directory",
                    project_dir.display()
                ));
            }
            let sync_outcome =
                match project_cli::ensure_model_current(&project_dir, no_sync, quiet, format) {
                    Ok(outcome) => outcome,
                    Err(e) => return project_cli::report_sync_failure(&e),
                };

            let phases = install_check_log();
            if watch {
                let watch_options = vlied::WatchOptions {
                    config_path: config.as_deref(),
                    format,
                    color,
                    output_path: output.as_deref(),
                    quiet,
                    jobs,
                    only: file.as_deref(),
                    min_severity: min_severity.map(severity),
                    stale_build_files: sync_outcome.stale_build_files(),
                };
                let mut stdout = std::io::stdout();
                let mut stderr = std::io::stderr();
                return run_watch_command(&project_dir, watch_options, &mut stdout, &mut stderr);
            }

            // Phase spans cost time while on, so they run only when the phase
            // report is asked for, and from before the first query.
            if phases {
                vlie_common::phase_spans::enable();
            }
            let measure = vlied::Measure {
                memos: std::env::var("VLIE_MEMORY").as_deref() == Ok("1"),
            };
            let mut outcome = match vlied::run_check_for_output(
                &project_dir,
                config.as_deref(),
                jobs,
                file.as_deref(),
                min_severity.map(severity),
                vlied::CheckReporting { measure, format },
                |warning| report(format_args!("warning: {warning}")),
            ) {
                Ok(outcome) => outcome,
                Err(e) => return check_failure_exit(&e, &mut std::io::stderr()),
            };
            outcome.diagnostics.extend(vlied::stale_model_diagnostic(
                &project_dir,
                sync_outcome.stale_build_files(),
                min_severity.map(severity),
            ));
            if !quiet {
                report(format_args!(
                    "Indexed {} file(s) under {}",
                    outcome.files_indexed,
                    project_dir.display()
                ));
                let sync_note = project_cli::sync_timing_note(&sync_outcome);
                let (t, s) = (&outcome.timings, &outcome.stats);
                report(format_args!(
                    "Analyzed {} file(s), {} line(s), {:.1} MiB source; {} classpath jar(s), \
                     {:.1} MiB.",
                    s.files,
                    s.lines,
                    s.bytes as f64 / (1024.0 * 1024.0),
                    s.jars,
                    s.jar_bytes as f64 / (1024.0 * 1024.0)
                ));
                report(format_args!(
                    "Cold run {:.3}s = workspace {:.3}s + classpath {:.3}s + shared warmup {:.3}s \
                     + prefetch {:.3}s + analysis {:.3}s, {}. {sync_note}",
                    t.total().as_secs_f64(),
                    t.workspace_bootstrap.as_secs_f64(),
                    t.classpath_bootstrap.as_secs_f64(),
                    t.shared_warmup.as_secs_f64(),
                    t.classpath_prefetch.as_secs_f64(),
                    t.analysis.as_secs_f64(),
                    if t.classpath_prefetch_joined {
                        "prefetch joined before analysis"
                    } else {
                        "prefetch left in the background"
                    }
                ));
                // Jar decoding is demand-driven, so it happens inside the analysis
                // phase. Reporting the two together makes a classpath-bound project
                // look like a slow analyzer: the throughput figure that matters is
                // lines per second of *source analysis*, not of the phase.
                if t.jobs > 1 {
                    // Decode runs on the workers, so its total is effort summed
                    // across threads and overlaps source analysis rather than
                    // preceding it. Subtracting it from the phase would report a
                    // near-zero; state both numbers instead and charge throughput
                    // to the phase's wall time.
                    report(format_args!(
                        "  analysis {:.3}s wall on {} workers; stub decode {:.3}s of thread time \
                         (effort, overlapping) + file analysis {:.3}s ({:.0} lines/s analyzed).",
                        t.analysis.as_secs_f64(),
                        t.jobs,
                        t.stub_decode.as_secs_f64(),
                        t.file_analysis().as_secs_f64(),
                        s.lines_per_second(t.file_analysis())
                    ));
                } else {
                    report(format_args!(
                        "  analysis {:.3}s = stub decode {:.3}s ({:.0}%) + file analysis {:.3}s \
                         ({:.0} lines/s analyzed).",
                        t.analysis.as_secs_f64(),
                        t.stub_decode.as_secs_f64(),
                        if t.analysis.is_zero() {
                            0.0
                        } else {
                            100.0 * t.stub_decode.as_secs_f64() / t.analysis.as_secs_f64()
                        },
                        t.file_analysis().as_secs_f64(),
                        s.lines_per_second(t.file_analysis())
                    ));
                }
                // State the worker count and where it came from. In CI this turns
                // "why was this run slow" into a line already in the log.
                report(format_args!(
                    "  analysis: {}",
                    outcome.jobs_source.describe(outcome.jobs)
                ));
            }
            // Per-file cost distribution, for telling apart "a few expensive
            // bodies" from "a term that grows with project size". Off unless
            // asked for: it is a diagnostic for performance work, not part of
            // the normal report.
            if let Ok(dest) = std::env::var("VLIE_TIMINGS") {
                report_file_timings(&outcome.file_timings, &dest);
            }
            if phases {
                report_phases(&outcome);
            }
            if let Some(memos) = outcome.memos {
                report(format_args!(
                    "Memos: {} bytes in {} memo(s), inline size and metadata only.",
                    memos.bytes, memos.memos
                ));
            }

            report_alloc_stats();

            if !quiet {
                if outcome.diagnostics.is_empty() {
                    report(format_args!("No issues found."));
                } else {
                    report(format_args!(
                        "{} diagnostic(s) found.",
                        outcome.diagnostics.len()
                    ));
                }
            }

            let rendered = vlied::output::render_with_skipped_extensions(
                format,
                &outcome.diagnostics,
                color,
                vlie::version(),
                &outcome.skipped_extensions,
            );
            match output {
                Some(path) => {
                    if let Err(e) = std::fs::write(&path, rendered.as_bytes()) {
                        report(format_args!(
                            "Error: could not write output to {}: {e}",
                            path.display()
                        ));
                        return 2;
                    }
                }
                None => {
                    if let Err(code) = emit(format_args!("{rendered}")) {
                        return code;
                    }
                }
            }

            let threshold = severity(fail_on);
            if outcome.diagnostics.iter().any(|d| d.severity <= threshold) {
                1
            } else {
                0
            }
        }
        Some(Commands::Fmt {
            paths,
            check,
            diff,
            organize_imports,
            no_cache,
            changed_since,
            stdin,
            language,
            stdin_filepath,
        }) => {
            let options = vlied::fmt::FmtOptions {
                paths,
                check,
                diff,
                organize_imports,
                no_cache,
                changed_since,
                stdin,
                language,
                stdin_filepath,
            };
            match vlied::fmt::run_fmt(&options, std::io::stdin().lock()) {
                Ok(outcome) => {
                    for warning in &outcome.warnings {
                        report(format_args!("warning: {warning}"));
                    }
                    if !outcome.stdout.is_empty()
                        && let Err(code) = emit(format_args!("{}", outcome.stdout))
                    {
                        return code;
                    }
                    if check && !diff && !stdin {
                        for path in &outcome.files_changed {
                            report(format_args!("Would reformat {}", path.display()));
                        }
                    }
                    outcome.exit_code
                }
                Err(vlied::fmt::FmtError::Usage(message)) => {
                    vlie::cli::usage_error(args, message).report()
                }
                Err(e) => {
                    report(format_args!(
                        "Error: {}",
                        project_cli::format_error_chain(&e)
                    ));
                    2
                }
            }
        }
        // A plugin checks its settings declaration against this (REQ-9952).
        Some(Commands::Lsp {
            settings_schema: true,
        }) => {
            let schema = vlie_lsp::workspace::settings_schema();
            match emit(format_args!("{schema:#}\n")) {
                Ok(()) => 0,
                Err(code) => code,
            }
        }
        // stdout carries the protocol, so every report goes to stderr.
        Some(Commands::Lsp {
            settings_schema: false,
        }) => {
            install_lsp_log();
            // `vlie/metrics` reports phase times only with spans on (REQ-8261).
            if std::env::var_os("VLIE_PHASES").is_some() {
                vlie_common::phase_spans::enable();
            }
            match vlie_lsp::serve_stdio() {
                Ok(code) => code,
                Err(e) => {
                    report(format_args!("Error: {e}"));
                    1
                }
            }
        }
        Some(Commands::Mcp { root }) => mcp::run(&root),
        Some(Commands::PanicProbe { caught }) => {
            let _ = std::thread::spawn(move || {
                if caught {
                    let recovered = vlie_common::isolation::catch(|| panic!("panic-probe"));
                    report(format_args!("recovered: {}", recovered.is_err()));
                } else {
                    panic!("panic-probe");
                }
            })
            .join();
            0
        }
        Some(Commands::Bench {
            scenario:
                BenchScenario::Workspace {
                    project_dir,
                    runs,
                    sample,
                    child,
                },
        }) => {
            let result = match child.as_deref() {
                Some(mode) => bench::run_child(&project_dir, mode, sample),
                None => bench::run_workspace(&project_dir, runs, sample),
            };
            if let Err(e) = result {
                report(format_args!("Error: {e}"));
                2
            } else {
                0
            }
        }
    }
}

/// Print each analysis phase's time and counted work as project totals, the
/// executions of every check that ran, and the forcing pass's estimate and
/// force records, under `VLIE_PHASES=1` (REQ-3912).
///
/// One line per phase, `phase <name> <seconds>s <counter>=<value>…`, so
/// `cargo xtask bench` can read it back. Time is self time summed over every
/// worker, so above one worker it is thread time; compare it at `--jobs 1`
/// (REQ-3917). The counts are the same at every worker count.
fn report_phases(outcome: &vlied::CheckOutcome) {
    report(format_args!("Phase totals (self time; counted work):"));
    let times = vlie_common::phase_spans::phase_times();
    for (phase, time) in times {
        let counts: Vec<String> = outcome
            .work
            .iter()
            .filter(|count| count.phase == phase)
            .map(|count| format!("{}={}", count.name, count.value))
            .collect();
        report(format_args!(
            "  phase {} {:.6}s {}",
            phase.name(),
            time.as_secs_f64(),
            counts.join(" ")
        ));
    }
    let executions: u64 = outcome.checks.iter().map(|&(_, count)| count).sum();
    report(format_args!(
        "Check executions: {executions} across {} diagnostic(s).",
        outcome.checks.len()
    ));
    for &(kind, count) in &outcome.checks {
        report(format_args!("  check {} {count}", kind.code()));
    }
    // The longest-first forcing pass, split so a serial estimate term and
    // parallel inference contention read apart.
    let forcing = vlie_analysis::forcing_totals();
    report(format_args!("Forcing pass (wall time; counted work):"));
    report(format_args!(
        "  forcing estimate {:.6}s bodies={}",
        forcing.estimate.as_secs_f64(),
        forcing.bodies
    ));
    report(format_args!(
        "  forcing force {:.6}s passes={} cycle_initials={}",
        forcing.force.as_secs_f64(),
        forcing.passes,
        forcing.cycle_initials
    ));
    // Not a `phase` row: whether the check waited for the classpath prefetch
    // before analysis (REQ-8885).
    report(format_args!(
        "  prefetch joined={}",
        outcome.timings.classpath_prefetch_joined
    ));
}

/// Report what each file cost, either as a summary on stderr (`VLIE_TIMINGS=1`)
/// or as JSON-lines to a path (`VLIE_TIMINGS=<path>`).
///
/// The summary answers one question: is the project's cost concentrated or
/// spread? Concentration points at per-body cost that scales super-linearly
/// with body size; an even spread across every file points at a term that
/// grows with project size instead — a symbol index, resolution candidate
/// sets, `DeclProvider` lookups. The two want completely different fixes, and
/// whole-project throughput cannot tell them apart.
fn report_file_timings(timings: &[vlied::FileTiming], dest: &str) {
    if timings.is_empty() {
        return;
    }

    if dest != "1" && !dest.is_empty() {
        use std::io::Write as _;
        match std::fs::File::create(dest) {
            Ok(f) => {
                let mut w = std::io::BufWriter::new(f);
                for t in timings {
                    let _ = writeln!(
                        w,
                        r#"{{"path":{:?},"lines":{},"bodies":{},"wall_ns":{}}}"#,
                        t.path.display().to_string(),
                        t.lines,
                        t.bodies,
                        t.wall.as_nanos(),
                    );
                }
            }
            Err(e) => report(format_args!("Could not write timings to {dest}: {e}")),
        }
        return;
    }

    let mut sorted: Vec<&vlied::FileTiming> = timings.iter().collect();
    sorted.sort_by_key(|t| std::cmp::Reverse(t.wall));

    let total: f64 = timings.iter().map(|t| t.wall.as_secs_f64()).sum();
    if total <= 0.0 {
        return;
    }
    let share = |n: usize| -> f64 {
        100.0
            * sorted
                .iter()
                .take(n)
                .map(|t| t.wall.as_secs_f64())
                .sum::<f64>()
            / total
    };

    report(format_args!(
        "Per-file analysis cost over {} file(s):",
        timings.len()
    ));
    report(format_args!(
        "  concentration: top 1 {:.1}%, top 10 {:.1}%, top 1% of files {:.1}%, top 10% {:.1}%",
        share(1),
        share(10),
        share((timings.len() / 100).max(1)),
        share((timings.len() / 10).max(1))
    ));
    report(format_args!("  slowest files:"));
    for t in sorted.iter().take(10) {
        let name = t
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        report(format_args!(
            "    {:>8.1}ms  {:>6} lines  {:>4} bodies  {:>7.0} lines/s  {}",
            t.wall.as_secs_f64() * 1000.0,
            t.lines,
            t.bodies,
            if t.wall.as_secs_f64() > 0.0 {
                t.lines as f64 / t.wall.as_secs_f64()
            } else {
                0.0
            },
            name
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_canceled_check_exits_2_with_an_error_line() {
        let mut stderr = Vec::new();
        let error = vlied::CheckError::Analysis(vlie_analysis::DriverError::Cancelled);
        assert_eq!(check_failure_exit(&error, &mut stderr), 2);
        let stderr = String::from_utf8(stderr).unwrap();
        assert!(stderr.starts_with("Error: "), "{stderr}");
    }

    #[test]
    fn check_logs_panics_with_and_without_phases() {
        // A fresh process exercises the global subscriber used by pool workers
        // and lets us assert on stderr without changing other tests' logging.
        const CHILD: &str = "VLIE_TEST_CHECK_LOG";
        if std::env::var_os(CHILD).is_some() {
            install_check_log();
            let stage = "forcing";
            let message = "body failed";
            tracing::error!(target: "vlie_analysis::driver::unit", file = "C.kt", stage, message, "analysis panicked");
            tracing::info!(target: vlie_analysis::PHASE_TARGET, "[phase] estimate");
            return;
        }
        for phases in [false, true] {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child
                .args([
                    "--exact",
                    "tests::check_logs_panics_with_and_without_phases",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .env_remove("VLIE_PHASES");
            if phases {
                child.env("VLIE_PHASES", "1");
            }
            let output = child.output().unwrap();
            let stderr = String::from_utf8(output.stderr).unwrap();
            assert!(output.status.success(), "{stderr}");
            for detail in ["analysis panicked", "C.kt", "forcing", "body failed"] {
                assert!(stderr.contains(detail), "missing {detail} in {stderr:?}");
            }
            assert_eq!(stderr.contains("[phase] estimate"), phases, "{stderr}");
        }
    }

    struct FullDevice;

    impl std::io::Write for FullDevice {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::from(std::io::ErrorKind::StorageFull))
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::from(std::io::ErrorKind::StorageFull))
        }
    }

    /// REQ-3227, issue #527: a panic in the worker is an internal failure,
    /// so the process exits 2, never Rust's panic status 101 — even when
    /// stderr itself fails on write.
    #[test]
    fn a_worker_panic_exits_2() {
        let result: std::thread::Result<i32> =
            std::thread::spawn(|| panic!("analysis failed")).join();

        assert_eq!(worker_exit_code(&result), 2);
        assert_eq!(worker_exit_code_with(&result, &mut FullDevice), 2);
    }

    #[test]
    fn a_worker_that_returns_exits_with_its_code() {
        assert_eq!(worker_exit_code(&std::thread::spawn(|| 0).join()), 0);
        assert_eq!(worker_exit_code(&std::thread::spawn(|| 1).join()), 1);
        assert_eq!(worker_exit_code(&std::thread::spawn(|| 2).join()), 2);
    }

    /// REQ-3227: `vlie check --watch` exits 2 without panicking when either
    /// stdout or stderr fails to write (such as `/dev/full`).
    #[test]
    fn watch_exits_2_when_either_output_stream_fails() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("Bad.java"), "class Bad {").unwrap();

        let options = vlied::WatchOptions {
            stale_build_files: &[],
            config_path: None,
            format: OutputFormat::Text,
            color: false,
            output_path: None,
            quiet: false,
            jobs: None,
            only: None,
            min_severity: None,
        };

        let mut stderr = Vec::new();
        assert_eq!(
            run_watch_command(tmp.path(), options, &mut FullDevice, &mut stderr),
            2
        );
        assert!(
            String::from_utf8(stderr).unwrap().starts_with("Error:"),
            "expected an Error line on healthy stderr when stdout fails"
        );

        let mut stdout = Vec::new();
        assert_eq!(
            run_watch_command(tmp.path(), options, &mut stdout, &mut FullDevice),
            2
        );
    }
}
