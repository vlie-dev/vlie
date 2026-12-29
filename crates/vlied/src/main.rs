// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod allocator;
mod bench;
mod daemon;
mod doctor;
mod fix_cli;
mod invocation;
mod list_groups;
mod logging;
mod mcp;
mod project_cli;
mod query_cli;
mod rename_cli;
mod script_cli;
mod streams;
mod timings;

use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::PathBuf;
#[cfg(not(all(windows, feature = "pgo-train")))]
use std::process::exit;

use vlie::BUILD_ID;
use vlie::cli::{
    BenchScenario, BuildSystem, CaptureArg, Commands, OutputFormat, SeverityFloor, SourceLanguage,
};
use vlie::handoff::Handoff;
use vlie::terminal::{ColorChoice, TerminalState};

use crate::invocation::Invocation;
use crate::streams::{emit, report};

/// Whether a panic on any thread ends the process with exit code 2. Every
/// command but `vlie lsp` sets it; the language server recovers from the
/// panics of its request handlers and keeps the protocol's exit codes.
static EXIT_ON_PANIC: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Serves as the daemon, and returns the process's exit code.
fn be_daemon(
    foreground: bool,
    verbose: bool,
    log_format: vlie::cli::LogFormat,
    listen: Option<&daemon::Listen>,
) -> i32 {
    vlie_common::memory::set_purge(allocator::purge);
    let config = vlie_project::config::DaemonConfig::effective(|warning| {
        report(format_args!("{warning}"));
    });
    let log_notice = logging::init_daemon(verbose, log_format, config.log_level);
    if std::env::var_os("VLIE_PHASES").is_some() {
        vlie_common::phase_spans::enable();
    }
    daemon::serve(&config, log_notice, foreground, listen)
}

fn main() {
    let args: Vec<OsString> = std::env::args_os().collect();
    if args
        .get(1)
        .is_some_and(|arg| arg == vlie_config::release::WORKER_ARG)
    {
        if let Some(root) = args.get(2) {
            use std::io::{IsTerminal as _, Write as _};
            let root = std::path::Path::new(root);
            let config = args.get(3).map(std::path::Path::new);
            if std::io::stderr().is_terminal() && vlie_project::config::release_online(root, config)
            {
                vlie_config::release::check_and_notify(|message| {
                    writeln!(std::io::stderr(), "{message}").is_ok()
                });
            }
        }
        return;
    }
    let (args, handoff) = match Invocation::of_this_process() {
        // Answered before anything else starts: `vlie` asks it of its
        // sibling ahead of every command (REQ-0768).
        Ok(Invocation::BuildId) => {
            std::process::exit(match emit(format_args!("{BUILD_ID}\n")) {
                Ok(()) => 0,
                Err(code) => code,
            });
        }
        Ok(Invocation::EditorProtocol) => std::process::exit(invocation::report_editor_protocol()),
        Ok(Invocation::Background(handoff, listen)) => {
            std::process::exit(daemon::launch(&handoff, listen.as_ref()))
        }
        Ok(Invocation::Serve(listen)) => std::process::exit(be_daemon(
            false,
            false,
            vlie::cli::LogFormat::Human,
            listen.as_ref(),
        )),
        Ok(Invocation::Foreground {
            verbose,
            log_format,
            listen,
        }) => std::process::exit(be_daemon(true, verbose, log_format, listen.as_ref())),
        Ok(Invocation::LogRelay(path)) => std::process::exit(daemon::relay(&path)),
        Ok(Invocation::Oneshot(args, handoff)) => (args, handoff),
        Err(code) => std::process::exit(code),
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
    if let Some(umask) = handoff.umask {
        vlie::daemon::set_umask(umask);
    }
    vlie_common::memory::set_purge(allocator::purge);
    let mut invocation = match vlie::cli::parse(&args, terminal_state(&handoff)) {
        Ok(invocation) => invocation,
        Err(code) => std::process::exit(code),
    };
    if invocation.cli.command.is_none() {
        std::process::exit(invocation::refuse());
    }
    let startup_failure = if matches!(invocation.cli.command, Some(Commands::Lsp { .. })) {
        1
    } else {
        2
    };
    // Logging names the workspace from the invocation, so install the
    // worker's scope and translate its paths before initializing the log.
    let session_paths = match vlie_project::path_map::SessionPaths::in_worker() {
        Ok(Some(paths)) => {
            if let Err(error) = paths
                .install()
                .and_then(|()| daemon::translate_cli(&mut invocation.cli, paths))
            {
                project_cli::report_failure(error);
                std::process::exit(startup_failure);
            }
            Some(paths)
        }
        Ok(None) => None,
        Err(error) => {
            project_cli::report_failure(error);
            std::process::exit(startup_failure);
        }
    };
    let mode = if matches!(invocation.cli.command, Some(Commands::Lsp { .. })) {
        logging::LogMode::Lsp
    } else {
        logging::LogMode::Cli
    };
    logging::init_command(mode, &invocation.cli, handoff.daemon_log.as_deref());
    // The work runs on a thread with the analysis stack, which the depth
    // budget is sized against and `VLIE_STACK_SIZE` sets (REQ-9954).
    let stack = vlie_common::depth::stack_size();
    logging::stack_warning();
    let notice = (cfg!(unix)
        && handoff.daemon_process.is_none()
        && handoff.client_build_id.is_some()
        && terminal_state(&handoff).stderr_tty)
        .then(|| vlie::cli::release_notice_root(&invocation.cli))
        .flatten()
        .map(|root| (root.to_owned(), invocation.cli.config.clone()));
    let spawned = std::thread::Builder::new()
        .stack_size(stack)
        .spawn(move || {
            if let Some(paths) = session_paths
                && let Err(error) = vlie_project::load_project_config(paths.root())
            {
                project_cli::report_failure(error);
                return startup_failure;
            }
            run_command(&args, &handoff, invocation, None)
        });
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
    let code = worker_exit_code(&worker.join());
    if matches!(code, 0 | 1)
        && let Some((root, config)) = notice
    {
        vlie::release_notice::launch_terminal_worker(&root, config.as_deref());
    }
    exit(code);
}

/// Ends the training run through the C runtime, which writes the profile at
/// exit. On Windows `std::process::exit` ends the process past it.
#[cfg(all(windows, feature = "pgo-train"))]
fn exit(code: i32) -> ! {
    unsafe extern "C" {
        #[link_name = "exit"]
        fn c_exit(status: std::ffi::c_int) -> !;
    }
    // SAFETY: the C runtime every MSVC build links defines `exit` with this
    // signature, and any status is valid.
    unsafe { c_exit(code) }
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
    if matches!(error, vlied::CheckError::Baseline(_)) {
        let _ = writeln!(stderr, "Error: {}", project_cli::format_error_chain(error));
    } else {
        let _ = writeln!(stderr, "Error: {error}");
    }
    2
}

fn run_watch_command(
    project_dir: &std::path::Path,
    options: &vlied::WatchOptions<'_>,
    stdout: &mut dyn std::io::Write,
    stderr: &mut dyn std::io::Write,
) -> i32 {
    if let Err(e) = vlied::run_check_watch(project_dir, options, stdout, stderr) {
        if matches!(e, vlied::WatchError::Baseline(_)) {
            let _ = writeln!(stderr, "Error: {}", project_cli::format_error_chain(&e));
        } else {
            let _ = writeln!(stderr, "Error: {e}");
        }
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

fn build_system(arg: BuildSystem) -> vlie_project::BuildSystemOverride {
    match arg {
        BuildSystem::Gradle => vlie_project::BuildSystemOverride::Gradle,
        BuildSystem::Maven => vlie_project::BuildSystemOverride::Maven,
        BuildSystem::Bazel => vlie_project::BuildSystemOverride::Bazel,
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

/// Reads the source text of `check --stdin`, run in `directory` with
/// `project_dir` as named on the command line, and returns it with the root it
/// is checked in.
fn read_stdin_input(
    language: Option<SourceLanguage>,
    directory: &std::path::Path,
    project_dir: &std::path::Path,
) -> std::io::Result<(PathBuf, vlied::TextInput)> {
    let language = match language {
        Some(SourceLanguage::Java) => vlie_vfs::FileLanguage::Java,
        Some(SourceLanguage::Kotlin) => vlie_vfs::FileLanguage::Kotlin,
        None => return Err(std::io::Error::other("--stdin needs --language")),
    };
    let content = vlied::read_source(std::io::stdin().lock())?;
    // A named project directory is the workspace. The default is the one the
    // current directory lies in, if any.
    let found = if project_dir.as_os_str() == "." {
        vlie_project::enclosing_workspace(directory)
    } else {
        Some(directory.join(project_dir))
    };
    let surroundings = if found.is_some() {
        vlied::Surroundings::Workspace
    } else {
        vlied::Surroundings::Alone
    };
    let root = found.unwrap_or_else(|| directory.to_path_buf());
    // The text takes the module of the directory it is checked in.
    let at = if directory.starts_with(&root) {
        directory
    } else {
        &root
    };
    let input = vlied::TextInput {
        path: at.join(vlied::STDIN_NAME),
        language,
        content,
        surroundings,
    };
    Ok((root, input))
}

/// The terminal the command's streams end up on: the client's for a daemon's
/// worker, which itself writes to pipes.
fn terminal_state(handoff: &Handoff) -> TerminalState {
    let detected = (handoff.stdout_terminal.is_none() || handoff.stderr_terminal.is_none())
        .then(TerminalState::detect);
    let stdout_tty = handoff
        .stdout_terminal
        .unwrap_or_else(|| detected.is_some_and(|state| state.stdout_tty));
    let stderr_tty = handoff
        .stderr_terminal
        .unwrap_or_else(|| detected.is_some_and(|state| state.stderr_tty));
    TerminalState::new(stdout_tty, std::env::var_os("NO_COLOR").as_deref())
        .with_stderr_tty(stderr_tty)
}

/// The same check command body serves daemon and standalone callers.
fn run_command(
    args: &[OsString],
    handoff: &Handoff,
    invocation: vlie::cli::Invocation,
    workspace: Option<(&mut vlied::WorkspaceSession, &std::path::Path)>,
) -> i32 {
    let vlie::cli::Invocation {
        cli,
        color,
        color_choice,
    } = invocation;
    if workspace.is_none() {
        if matches!(cli.command, Some(Commands::Lsp { .. })) {
            EXIT_ON_PANIC.store(false, std::sync::atomic::Ordering::Relaxed);
        } else {
            EXIT_ON_PANIC.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let watch = matches!(cli.command, Some(Commands::Check(ref check)) if check.watch);
        if let Err(e) = vlie::handoff::follow_client(handoff, watch) {
            report(format_args!("Error: can't follow the vlie process: {e}"));
            return 2;
        }
        if let Some(request_id) = &handoff.request_id {
            tracing::debug!(
                target: "vlied::worker",
                request_id = %request_id,
                "handling daemon worker request"
            );
        }
    }
    tracing::info!("running command");
    let format = cli.format;
    let config = cli.config;
    let quiet = cli.quiet;
    let verbose = cli.verbose;
    let stderr_terminal = terminal_state(handoff).stderr_tty;
    let sync_reporting = project_cli::SyncReporting::for_cli(quiet, format, stderr_terminal);

    match cli.command {
        // `vlie` answers a line without a command itself.
        None => invocation::refuse(),
        Some(Commands::Version { json }) => {
            vlie::cli::print_version(
                json || format == OutputFormat::Json,
                Some(&vlie_lsp::protocol::experimental()["vlie"]),
                "unknown",
            );
            0
        }
        Some(Commands::Sync {
            project_dir,
            build_system,
            offline,
            online,
            timeout_secs,
            maven_profile,
            maven_property,
            gradle_property,
            gradle_init_script,
            bazel_target,
            build,
            resync,
            capture,
            trust,
            if_stale,
        }) => {
            let project_dir = if project_dir.as_os_str() == "." {
                std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
            } else {
                project_dir
            };

            if if_stale {
                return match project_cli::ensure_model_current(
                    &project_dir,
                    false,
                    project_cli::SyncReporting::Silent,
                    None,
                ) {
                    Ok(_) => 0,
                    Err(e) => project_cli::report_explicit_sync_failure(&e),
                };
            }

            if trust && let Err(e) = vlie_project::trust_workspace(&project_dir) {
                return project_cli::report_failure(project_cli::format_error_chain(&e));
            }

            let mut options = vlie_project::SyncOptions::new(project_dir.clone())
                .verbose_if(verbose)
                .resync_if(resync)
                .capture_mode(capture_mode(capture))
                .with_build_system(build_system.map(self::build_system))
                .with_progress(|line| report(format_args!("{}", project_cli::plain(line))));
            options.build = build;
            options = options.with_offline_override(if offline {
                Some(true)
            } else if online {
                Some(false)
            } else {
                None
            });
            options.settings.timeout_secs = timeout_secs;
            options.settings.maven.profiles = maven_profile;
            options.settings.maven.properties = maven_property.into_iter().collect();
            options.settings.gradle.properties = gradle_property.into_iter().collect();
            options.settings.gradle.init_scripts = gradle_init_script;
            options.settings.bazel.targets = bazel_target;

            if !quiet && vlie_project::is_workspace_trusted(&project_dir) {
                report(format_args!(
                    "Syncing project at {}...",
                    project_dir.display()
                ));
            }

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
                Err(e) => project_cli::report_explicit_sync_failure(&e),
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
        Some(Commands::Check(check)) => {
            let vlie::cli::CheckArgs {
                project,
                paths,
                all,
                changed_since,
                staged,
                watch,
                output,
                no_sync,
                jobs,
                file,
                overlay,
                stdin,
                language,
                min_severity,
                baseline,
                limit,
                disk,
                base,
                fail_on,
                strict,
                dump_cst,
                fix,
                dry_run,
                include,
                exclude,
                allow_dirty,
                session_probe,
                agent_hook,
                list_groups,
            } = *check;
            if list_groups {
                let directory = workspace.map(|(_, directory)| directory.to_path_buf());
                let directory = directory
                    .or_else(|| std::env::current_dir().ok())
                    .unwrap_or_else(|| PathBuf::from("."));
                let config = config.map(|path| directory.join(path));
                let project_dir = if project.as_os_str() == "." {
                    directory
                } else {
                    directory.join(project)
                };
                return list_groups::run(&project_dir, config.as_deref(), format);
            }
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
            let daemon_call = workspace.is_some();
            let mut oneshot = vlied::WorkspaceSession::default();
            let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            let (session, directory) = workspace.unwrap_or((&mut oneshot, &cwd));
            let explicit_project = (project.as_os_str() != ".").then(|| project.clone());
            let text = match stdin
                .then(|| read_stdin_input(language, directory, &project))
                .transpose()
            {
                Ok(text) => text,
                Err(e) => return project_cli::report_failure(format_args!("<stdin>: {e}")),
            };
            let (project_dir, project_display) = if let Some((root, _)) = &text {
                (root.clone(), root.clone())
            } else if project.as_os_str() == "." {
                (directory.to_path_buf(), directory.to_path_buf())
            } else {
                (directory.join(&project), project)
            };
            let text = text.map(|(_, input)| input);
            let config = config.map(|path| directory.join(path));
            let file = file.map(|path| directory.join(path));
            let raw_paths = paths;
            let paths: Vec<PathBuf> = raw_paths.iter().map(|path| directory.join(path)).collect();
            let output = output.map(|path| directory.join(path));
            let color = color && (output.is_none() || color_choice == ColorChoice::Always);
            // A missing or mistyped root would index nothing and pass as clean.
            if !project_dir.is_dir() {
                return project_cli::report_failure(format_args!(
                    "project directory {} is not a directory",
                    project_display.display()
                ));
            }
            let baseline = match baseline
                .map(|path| vlie_workspace::read_baseline(&directory.join(path), &project_dir))
                .transpose()
            {
                Ok(baseline) => baseline,
                Err(error) => {
                    return project_cli::report_failure(project_cli::format_error_chain(&error));
                }
            };
            if agent_hook
                && paths.iter().any(|path| {
                    path.is_dir()
                        || !matches!(
                            path.extension().and_then(|ext| ext.to_str()),
                            Some("java" | "kt" | "kts")
                        )
                })
            {
                return 0;
            }
            if !paths.is_empty() {
                let canonical_project = vlie_vfs::Vfs::canonical_path(&project_dir);
                for (raw, resolved) in raw_paths.iter().zip(&paths) {
                    if !resolved.exists() && !agent_hook {
                        return project_cli::report_failure(format_args!(
                            "path {} does not exist",
                            raw.display()
                        ));
                    }
                    let canonical = vlie_vfs::Vfs::canonical_path(resolved);
                    if !canonical.starts_with(&canonical_project) {
                        return project_cli::report_failure(format_args!(
                            "path {} is outside project directory {}",
                            raw.display(),
                            project_display.display()
                        ));
                    }
                }
            }
            if agent_hook
                && ((!daemon_call && handoff.daemon_process.is_none())
                    || !vlie_project::is_workspace_trusted(&project_dir)
                    || !matches!(vlie_project::load_project_config(&project_dir), Ok(Some(_))))
            {
                return 0;
            }
            let overlays =
                match vlied::read_overlays(&project_dir, directory, &overlay, std::io::stdin()) {
                    Ok(overlays) => overlays,
                    Err(error) => {
                        return project_cli::report_failure(format_args!("overlay: {error}"));
                    }
                };
            let sync_outcome = match project_cli::ensure_model_current(
                &project_dir,
                no_sync || base.is_some() || agent_hook,
                sync_reporting,
                None,
            ) {
                Ok(outcome) => outcome,
                Err(e) => return project_cli::report_sync_failure(&e),
            };
            let synced = matches!(
                sync_outcome,
                vlie_project::ModelSyncOutcome::Synced { .. }
                    | vlie_project::ModelSyncOutcome::FirstSynced { .. }
            );

            let limit = vlied::output::limit::result_limit(limit, format);
            let phases = std::env::var_os("VLIE_PHASES").is_some();
            if watch {
                let watch_scope = if let Some(file) = file {
                    vlied::WatchScope::File(file)
                } else if all {
                    vlied::WatchScope::All
                } else if !paths.is_empty() {
                    vlied::WatchScope::Paths(paths)
                } else {
                    vlied::WatchScope::Changed
                };
                let watch_options = vlied::WatchOptions {
                    strict,
                    daemon_process: handoff.daemon_process,
                    baseline: baseline.as_ref(),
                    config_path: config.as_deref(),
                    format,
                    color,
                    output_path: output.as_deref(),
                    quiet,
                    jobs,
                    scope: watch_scope,
                    synced,
                    min_severity: min_severity.map(severity),
                    limit,
                    stale_build_files: sync_outcome.stale_build_files(),
                };
                let mut stdout = std::io::stdout();
                let mut stderr = std::io::stderr();
                return run_watch_command(&project_dir, &watch_options, &mut stdout, &mut stderr);
            }

            // Phase spans cost time while on, so they run only when the phase
            // report is asked for, and from before the first query.
            if phases {
                vlie_common::phase_spans::enable();
            }
            let measure = vlied::Measure {
                memos: std::env::var("VLIE_MEMORY").as_deref() == Ok("1"),
            };
            if daemon_call || handoff.daemon_process.is_some() {
                session.set_probe(session_probe);
            }
            session.set_text_source(if disk {
                vlie_lsp::session::TextSource::Disk
            } else {
                vlie_lsp::session::TextSource::Overlay
            });
            session.set_baseline_override(baseline.map(std::sync::Arc::new));
            let prior_buffers = if agent_hook {
                session.hook_before_buffers(&project_dir, &paths, &overlays)
            } else {
                Vec::new()
            };
            let scope = if agent_hook {
                vlied::CheckScope::Hook {
                    paths: &paths,
                    before: &prior_buffers,
                }
            } else if let Some(text) = &text {
                vlied::CheckScope::Text(text)
            } else if let Some(file) = file.as_deref() {
                vlied::CheckScope::File(file)
            } else if all {
                vlied::CheckScope::WorkingSet
            } else if !paths.is_empty() {
                vlied::CheckScope::Paths(&paths)
            } else if let Some(reference) = changed_since.as_deref() {
                vlied::CheckScope::ChangedSince(reference)
            } else if staged {
                vlied::CheckScope::Changed {
                    mode: vlied::ChangedMode::Staged,
                    synced,
                }
            } else if base.is_some() || !overlays.is_empty() {
                vlied::CheckScope::WorkingSet
            } else {
                vlied::CheckScope::Changed {
                    mode: vlied::ChangedMode::WorkingTree,
                    synced,
                }
            };
            let check_request = vlied::CheckRequest {
                project_dir: &project_dir,
                config_path: config.as_deref(),
                jobs_flag: jobs,
                scope,
                min_severity: min_severity.map(severity),
                reporting: vlied::CheckReporting {
                    measure,
                    format,
                    strict,
                },
            };
            let (mut outcome, fix_summary) = if fix {
                let fix_outcome = match session.check_fix(
                    check_request,
                    vlied::check_fix::CheckFixOptions {
                        dry_run,
                        include: &include,
                        exclude: &exclude,
                        allow_dirty,
                    },
                    |warning| report(format_args!("warning: {warning}")),
                ) {
                    Ok(outcome) => outcome,
                    Err(e) => {
                        report(format_args!("Error: {e}"));
                        return 2;
                    }
                };
                (
                    fix_outcome.check,
                    Some((fix_outcome.fixed_count, fix_outcome.diff)),
                )
            } else {
                let outcome = match base.as_deref() {
                    Some(reference) => {
                        match session.check_base(check_request, reference, |warning| {
                            report(format_args!("warning: {warning}"));
                        }) {
                            Ok(outcome) => outcome,
                            Err(e) => {
                                return check_failure_exit(&e, &mut vlie_lsp::logging::Stderr);
                            }
                        }
                    }
                    None if !overlays.is_empty() && !agent_hook => {
                        match session.check_overlays(check_request, &overlays, |warning| {
                            report(format_args!("warning: {warning}"));
                        }) {
                            Ok(outcome) => outcome,
                            Err(e) => {
                                return check_failure_exit(&e, &mut vlie_lsp::logging::Stderr);
                            }
                        }
                    }
                    None => match session.check(check_request, |warning| {
                        report(format_args!("warning: {warning}"));
                    }) {
                        Ok(outcome) => outcome,
                        Err(e) => return check_failure_exit(&e, &mut vlie_lsp::logging::Stderr),
                    },
                };
                (outcome, None)
            };
            if agent_hook {
                let edited: Vec<_> = paths
                    .iter()
                    .map(|path| vlie_vfs::Vfs::canonical_path(path))
                    .collect();
                let dependent_paths: Vec<_> = outcome
                    .diagnostics
                    .iter()
                    .filter(|d| {
                        !edited.contains(&vlie_vfs::Vfs::canonical_path(&project_dir.join(&d.path)))
                    })
                    .map(|d| project_dir.join(&d.path))
                    .collect();
                if !dependent_paths.is_empty() {
                    let baseline_request = vlied::CheckRequest {
                        scope: vlied::CheckScope::Paths(&dependent_paths),
                        ..check_request
                    };
                    let baseline = session.check_hook_baseline(baseline_request, &prior_buffers);
                    outcome.diagnostics.retain(|d| {
                        edited.contains(&vlie_vfs::Vfs::canonical_path(&project_dir.join(&d.path)))
                            || baseline.as_ref().is_some_and(|before| {
                                !before
                                    .diagnostics
                                    .iter()
                                    .any(|old| old.path == d.path && old.diagnostic == d.diagnostic)
                            })
                    });
                }
                outcome
                    .diagnostics
                    .retain(|d| d.severity == vlie_common::Severity::Error);
                let _ = vlied::output::limit::cut(&mut outcome.diagnostics, limit);
                let rendered = vlied::output::format_compact(&outcome.diagnostics);
                if let Err(code) = emit(format_args!("{rendered}")) {
                    return code;
                }
                return i32::from(!outcome.diagnostics.is_empty());
            }
            if base.is_none() {
                match vlied::worker_text_sources(handoff.daemon_process, &project_dir) {
                    Ok(mut sources) => {
                        // The private check already identifies its proposals. A
                        // worker's editor paths supply only missing provenance.
                        let reported: rustc_hash::FxHashSet<_> = outcome
                            .text_sources
                            .iter()
                            .map(|(path, _)| path.as_path())
                            .collect();
                        sources.retain(|(path, _)| !reported.contains(path.as_path()));
                        outcome.text_sources.extend(sources);
                    }
                    Err(error) => {
                        return project_cli::report_failure(format_args!(
                            "could not obtain editor buffer provenance: {error}"
                        ));
                    }
                }
            }
            outcome.diagnostics.extend(vlied::stale_model_diagnostic(
                &project_dir,
                sync_outcome.stale_build_files(),
                min_severity.map(severity),
            ));
            // A report about the text's workspace or compilation, such as a
            // stale model, is one about the text (REQ-3225).
            if text.is_some() {
                for diagnostic in &mut outcome.diagnostics {
                    diagnostic.path = PathBuf::from(vlied::STDIN_NAME);
                }
            }
            if let Some(baseline) = outcome.baseline.as_deref()
                && let Err(error) =
                    vlied::output::suppress_baseline(&mut outcome.diagnostics, baseline)
            {
                return project_cli::report_failure(error);
            }
            if !quiet {
                report(format_args!(
                    "Indexed {} file(s) under {}",
                    outcome.files_indexed,
                    project_display.display()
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
                    "{} run {:.3}s = workspace {:.3}s + classpath {:.3}s + shared warmup {:.3}s \
                     + prefetch {:.3}s + analysis {:.3}s, {}. {sync_note}",
                    if t.warm { "Warm" } else { "Cold" },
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
                timings::report_file_timings(&outcome.file_timings, &dest);
            }
            if phases {
                timings::report_phases(&outcome);
            }
            if let Some(memos) = outcome.memos {
                report(format_args!(
                    "Memos: {} bytes in {} memo(s), inline size and metadata only.",
                    memos.bytes, memos.memos
                ));
            }

            allocator::report_stats();

            if !quiet && let Some(scope_report) = &outcome.scope_report {
                report(format_args!("{scope_report}"));
            }

            if !quiet {
                if let Some((fixed_count, _)) = &fix_summary {
                    report(format_args!(
                        "{}",
                        vlied::check_fix::summary_line(
                            dry_run,
                            *fixed_count,
                            outcome.diagnostics.len()
                        )
                    ));
                } else if outcome.diagnostics.is_empty() {
                    report(format_args!("No issues found."));
                } else {
                    report(format_args!(
                        "{} diagnostic(s) found.",
                        outcome.diagnostics.len()
                    ));
                }
            }

            // The exit code counts every diagnostic, so it is read before the
            // limit cuts the list (REQ-0670).
            let threshold = severity(fail_on);
            let (rendered, omitted, failed) = if let Some((fixed_count, diff)) = fix_summary {
                let out = vlied::check_fix::render_fix_output(
                    &mut outcome,
                    fixed_count,
                    diff,
                    dry_run,
                    threshold,
                    limit,
                    format,
                    color,
                    explicit_project.as_deref(),
                );
                (out.payload, out.omitted, out.failed)
            } else {
                let failed = outcome.diagnostics.iter().any(|d| d.severity <= threshold);
                let omitted = vlied::output::limit::cut(&mut outcome.diagnostics, limit);
                let rendered = vlied::output::render_check_in_project(
                    format,
                    &outcome.diagnostics,
                    color,
                    vlie::version(),
                    &outcome.skipped_extensions,
                    &outcome.text_sources,
                    explicit_project.as_deref(),
                );
                (rendered, omitted, failed)
            };
            match output {
                Some(path) => {
                    if let Err(e) = vlied::output::write_report(&path, &rendered) {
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

            // Reported data was left out, so `--quiet` keeps this line.
            if let Some(omitted) = omitted {
                report(format_args!("{omitted}"));
            }
            i32::from(failed)
        }
        Some(Commands::Rename {
            target,
            new_name,
            apply,
            allow_dirty,
            workspace,
        }) => rename_cli::run(
            &target,
            &new_name,
            apply,
            allow_dirty,
            workspace,
            rename_cli::Options {
                config: config.as_deref(),
                quiet,
                format,
                stderr_terminal,
            },
        ),
        Some(Commands::Run {
            script,
            args,
            workspace,
            transform,
            evaluation,
        }) => {
            let options = script_cli::Options {
                config: config.as_deref(),
                quiet,
                format,
                stderr_terminal,
                transform: Some(&transform),
                evaluation,
                editor: None,
            };
            script_cli::run(&script, &args, &workspace, options)
        }
        Some(Commands::Eval {
            code,
            workspace,
            evaluation,
        }) => {
            let options = script_cli::Options {
                config: config.as_deref(),
                quiet,
                format,
                stderr_terminal,
                transform: None,
                evaluation,
                editor: None,
            };
            script_cli::eval(&code, &workspace, options)
        }
        Some(
            command @ (Commands::Def(_)
            | Commands::TypeDef(_)
            | Commands::Impls(_)
            | Commands::Refs(_)
            | Commands::Hierarchy { .. }
            | Commands::Symbols(_)
            | Commands::Outline(_)
            | Commands::Hover(_)
            | Commands::TypeAt(_)),
        ) => {
            let context = query_cli::Context {
                config: config.as_deref(),
                quiet,
                format,
                stderr_terminal,
                workspace,
                daemon_process: handoff.daemon_process,
            };
            query_cli::dispatch(command, context)
        }
        Some(Commands::Refactor {
            list,
            apply,
            allow_dirty,
            options,
            root,
            no_sync,
            first,
            second,
        }) => {
            let (kind, range) = if list {
                (None, first.as_str())
            } else {
                let Some(range) = second.as_deref() else {
                    return project_cli::report_failure(
                        "expected <KIND> and <RANGE> (<path>:<line>:<col>[-<line>:<col>])",
                    );
                };
                (Some(first.as_str()), range)
            };
            let project_root = match vlied::refactor::resolve_workspace_root(range, root.as_deref())
            {
                Ok(dir) => dir,
                Err(err) => return project_cli::report_failure(err),
            };
            if let Err(err) =
                project_cli::ensure_model_current(&project_root, no_sync, sync_reporting, None)
            {
                return project_cli::report_sync_failure(&err);
            }
            let request = vlied::refactor::RefactorRequest {
                list,
                kind,
                range,
                apply,
                allow_dirty,
                options: &options,
                root: root.as_deref(),
                config_path: config.as_deref(),
                no_sync,
            };
            match vlied::refactor::run_refactor(&request, |warning| {
                report(format_args!("warning: {warning}"));
            }) {
                Ok(outcome) => {
                    if !outcome.stderr.is_empty() {
                        report(format_args!("{}", outcome.stderr.trim_end_matches('\n')));
                    }
                    if !outcome.stdout.is_empty()
                        && let Err(code) = emit(format_args!("{}", outcome.stdout))
                    {
                        return code;
                    }
                    outcome.exit_code
                }
                Err(vlied::refactor::RefactorError::Write(err)) => {
                    project_cli::report_failure(project_cli::format_error_chain(&err))
                }
                Err(err) => project_cli::report_failure(err),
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
                config,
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
                    vlie::cli::report_usage_error(args, message)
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
        Some(Commands::Fix {
            target,
            fix,
            apply,
            allow_dirty,
            restore,
            discard,
            project_dir,
            no_sync: _,
            inject_stop,
        }) => fix_cli::run(
            args,
            fix_cli::FixCliArgs {
                target,
                fix,
                apply,
                allow_dirty,
                restore,
                discard,
                project_dir,
                config,
                quiet,
                inject_stop,
            },
        ),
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
            // `vlie/metrics` reports phase times only with spans on (REQ-8261).
            if std::env::var_os("VLIE_PHASES").is_some() {
                vlie_common::phase_spans::enable();
            }
            let served = match handoff.daemon_process {
                Some(daemon) => vlied::editor_session::serve_worker(daemon),
                None => vlie_lsp::serve_stdio(),
            };
            match served {
                Ok(code) => code,
                Err(e) => {
                    report(format_args!("Error: {e}"));
                    1
                }
            }
        }
        Some(Commands::Daemon { .. } | Commands::Agent { .. }) => invocation::refuse(),
        Some(Commands::Mcp { root }) => mcp::run(&root, handoff.daemon_process),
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
                BenchScenario::Query {
                    project_dir,
                    operation,
                    file,
                    disk,
                    offset,
                },
        }) => {
            let mut oneshot = vlied::WorkspaceSession::default();
            let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            let (session, directory) = workspace.unwrap_or((&mut oneshot, &cwd));
            let root = directory.join(project_dir);
            let file = file.map(|file| directory.join(file));
            session.set_text_source(if disk {
                vlie_lsp::session::TextSource::Disk
            } else {
                vlie_lsp::session::TextSource::Overlay
            });
            match session.query(&root, operation, file.as_deref(), offset) {
                Ok(vlied::QueryResult {
                    count,
                    warm,
                    mut text_sources,
                }) => {
                    match vlied::worker_text_sources(handoff.daemon_process, &root) {
                        Ok(sources) => text_sources.extend(sources),
                        Err(error) => {
                            return project_cli::report_failure(format_args!(
                                "could not obtain editor buffer provenance: {error}"
                            ));
                        }
                    }
                    for (path, source) in text_sources {
                        report(format_args!(
                            "{}: text_source={}",
                            path.display(),
                            source.name()
                        ));
                    }
                    report(format_args!("{} run", if warm { "Warm" } else { "Cold" }));
                    emit(format_args!("{count}\n")).map_or_else(|code| code, |()| 0)
                }
                Err(error) => project_cli::report_failure(format_args!("{error}")),
            }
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
                None => bench::run_workspace(&project_dir, runs, sample, verbose, cli.log_format),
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
    fn strict_check_structural_failure_exits_2() {
        let mut stderr = Vec::new();
        let error = vlied::CheckError::Structural("A.java: broken: ExprId out of range".into());
        assert_eq!(check_failure_exit(&error, &mut stderr), 2);
        let stderr = String::from_utf8(stderr).unwrap();
        assert!(
            stderr.contains("A.java: broken: ExprId out of range"),
            "{stderr}"
        );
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
            strict: false,
            baseline: None,
            daemon_process: None,
            stale_build_files: &[],
            config_path: None,
            format: OutputFormat::Text,
            color: false,
            output_path: None,
            quiet: false,
            jobs: None,
            scope: vlied::WatchScope::All,
            synced: false,
            min_severity: None,
            limit: None,
        };

        let mut stderr = Vec::new();
        assert_eq!(
            run_watch_command(tmp.path(), &options, &mut FullDevice, &mut stderr),
            2
        );
        assert!(
            String::from_utf8(stderr).unwrap().starts_with("Error:"),
            "expected an Error line on healthy stderr when stdout fails"
        );

        let mut stdout = Vec::new();
        assert_eq!(
            run_watch_command(tmp.path(), &options, &mut stdout, &mut FullDevice),
            2
        );
    }
}
