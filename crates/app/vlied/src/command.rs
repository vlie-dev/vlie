// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Dispatches parsed commands after the engine has established its launch
//! environment. Daemon sessions use the same dispatch as standalone calls.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::PathBuf;

use vlie::cli::{
    BenchScenario, BuildSystem, CaptureArg, Commands, OutputFormat, SeverityFloor, SourceLanguage,
};
use vlie::handoff::Handoff;
use vlie::terminal::ColorChoice;

use crate::streams::{emit, report};
use crate::{
    EXIT_ON_PANIC, allocator, check_failure_exit, doctor, fix_cli, invocation, list_groups, mcp,
    project_cli, query_cli, rename_cli, run_watch_command, script_cli, terminal_state, timings,
};
use vlied::bench;

fn build_system(arg: BuildSystem) -> vlie_sync_dispatch::BuildSystemOverride {
    match arg {
        BuildSystem::Gradle => vlie_sync_dispatch::BuildSystemOverride::Gradle,
        BuildSystem::Maven => vlie_sync_dispatch::BuildSystemOverride::Maven,
        BuildSystem::Bazel => vlie_sync_dispatch::BuildSystemOverride::Bazel,
    }
}

fn capture_mode(arg: CaptureArg) -> vlie_sync_dispatch::CaptureMode {
    vlie_sync_dispatch::CaptureMode::from_enabled(arg == CaptureArg::On)
}

fn severity(floor: SeverityFloor) -> vlie_diagnostics::Severity {
    match floor {
        SeverityFloor::Error => vlie_diagnostics::Severity::Error,
        SeverityFloor::Warning => vlie_diagnostics::Severity::Warning,
        SeverityFloor::Information => vlie_diagnostics::Severity::Information,
        SeverityFloor::Hint => vlie_diagnostics::Severity::Hint,
    }
}

/// Run `vlie init`: write `.vlie.toml` in the current directory, never over
/// an existing one. Exits 2 on failure (REQ-0729).
fn run_init(options: vlied_output::init::InitOptions, quiet: bool) -> i32 {
    let dir = match std::env::current_dir() {
        Ok(dir) => dir,
        Err(e) => {
            report(format_args!("vlie: cannot read the current directory: {e}"));
            return 2;
        }
    };
    match vlied_output::init::write(&dir, options) {
        Ok(()) => {
            if !quiet {
                let created = emit(format_args!(
                    "Created {}\n",
                    vlie_sync_dispatch::config::CONFIG_FILE_NAME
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
                vlie_sync_dispatch::config::CONFIG_FILE_NAME
            ));
            2
        }
        Err(e) => {
            report(format_args!(
                "vlie: cannot write {}: {e}",
                vlie_sync_dispatch::config::CONFIG_FILE_NAME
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
) -> std::io::Result<(PathBuf, vlied_check::TextInput)> {
    let language = match language {
        Some(SourceLanguage::Java) => vlie_vfs::FileLanguage::Java,
        Some(SourceLanguage::Kotlin) => vlie_vfs::FileLanguage::Kotlin,
        None => return Err(std::io::Error::other("--stdin needs --language")),
    };
    let content = vlied_check::read_source(std::io::stdin().lock())?;
    // A named project directory is the workspace. The default is the one the
    // current directory lies in, if any.
    let found = if project_dir.as_os_str() == "." {
        vlie_sync_dispatch::enclosing_workspace(directory)
    } else {
        Some(directory.join(project_dir))
    };
    let surroundings = if found.is_some() {
        vlied_check::Surroundings::Workspace
    } else {
        vlied_check::Surroundings::Alone
    };
    let root = found.unwrap_or_else(|| directory.to_path_buf());
    // The text takes the module of the directory it is checked in.
    let at = if directory.starts_with(&root) {
        directory
    } else {
        &root
    };
    let input = vlied_check::TextInput {
        path: at.join(vlied_output::STDIN_NAME),
        language,
        content,
        surroundings,
    };
    Ok((root, input))
}

/// Runs the command for a daemon session or a standalone caller.
pub fn run_command(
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

            if trust && let Err(e) = vlie_sync_dispatch::trust_workspace(&project_dir) {
                return project_cli::report_failure(project_cli::format_error_chain(&e));
            }

            let mut options = vlie_sync_dispatch::SyncOptions::new(project_dir.clone())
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

            if !quiet && vlie_sync_dispatch::is_workspace_trusted(&project_dir) {
                report(format_args!(
                    "Syncing project at {}...",
                    project_dir.display()
                ));
            }

            match vlie_sync_dispatch::sync(&project_dir, &options) {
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
                    if let Some(captured) =
                        vlie_sync_dispatch::sync::capture::load_captured(&project_dir)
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
            vlied_output::init::InitOptions {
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
                count_severities,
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
                let result = vlied_check::cst_dump::dump_cst(file, &mut out);
                // A flush failure (a closed pipe) is as fatal as a write one.
                let result = result.and_then(|()| {
                    std::io::Write::flush(&mut out)
                        .map_err(vlied_check::cst_dump::DumpCstError::Write)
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
                    || !vlie_sync_dispatch::is_workspace_trusted(&project_dir)
                    || !matches!(
                        vlie_sync_dispatch::load_project_config(&project_dir),
                        Ok(Some(_))
                    ))
            {
                return 0;
            }
            let overlays = match vlied_script_commands::read_overlays(
                &project_dir,
                directory,
                &overlay,
                std::io::stdin(),
            ) {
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
                vlie_sync_dispatch::ModelSyncOutcome::Synced { .. }
                    | vlie_sync_dispatch::ModelSyncOutcome::FirstSynced { .. }
            );

            let limit = vlied_output::output::limit::result_limit(limit, format);
            let phases = std::env::var_os("VLIE_PHASES").is_some();
            if watch {
                let watch_scope = if let Some(file) = file {
                    vlied_check::WatchScope::File(file)
                } else if all {
                    vlied_check::WatchScope::All
                } else if !paths.is_empty() {
                    vlied_check::WatchScope::Paths(paths)
                } else {
                    vlied_check::WatchScope::Changed
                };
                let watch_options = vlied_watch::WatchOptions {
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
                vlie_runtime::phase_spans::enable();
            }
            let measure = vlied_check::Measure {
                memos: std::env::var("VLIE_MEMORY").as_deref() == Ok("1"),
            };
            if daemon_call || handoff.daemon_process.is_some() {
                session.set_probe(session_probe);
            }
            session.set_text_source(if disk {
                vlie_lsp_protocol::text_source::TextSource::Disk
            } else {
                vlie_lsp_protocol::text_source::TextSource::Overlay
            });
            session.set_baseline_override(baseline.map(std::sync::Arc::new));
            let prior_buffers = if agent_hook {
                session.hook_before_buffers(&project_dir, &paths, &overlays)
            } else {
                Vec::new()
            };
            let scope = if agent_hook {
                vlied_check::CheckScope::Hook {
                    paths: &paths,
                    before: &prior_buffers,
                }
            } else if let Some(text) = &text {
                vlied_check::CheckScope::Text(text)
            } else if let Some(file) = file.as_deref() {
                vlied_check::CheckScope::File(file)
            } else if all {
                vlied_check::CheckScope::WorkingSet
            } else if !paths.is_empty() {
                vlied_check::CheckScope::Paths(&paths)
            } else if let Some(reference) = changed_since.as_deref() {
                vlied_check::CheckScope::ChangedSince(reference)
            } else if staged {
                vlied_check::CheckScope::Changed {
                    mode: vlied_check::ChangedMode::Staged,
                    synced,
                }
            } else if base.is_some() || !overlays.is_empty() {
                vlied_check::CheckScope::WorkingSet
            } else {
                vlied_check::CheckScope::Changed {
                    mode: vlied_check::ChangedMode::WorkingTree,
                    synced,
                }
            };
            let floor = min_severity.map(severity);
            // A check below the floor doesn't run, so there is nothing to count
            // unless the floor applies after the count.
            let analysis_floor = floor.filter(|_| !count_severities);
            let check_request = vlied_check::CheckRequest {
                project_dir: &project_dir,
                config_path: config.as_deref(),
                jobs_flag: jobs,
                scope,
                min_severity: analysis_floor,
                reporting: vlied_check::CheckReporting {
                    measure,
                    format,
                    strict,
                },
            };
            let (mut outcome, fix_summary) = if fix {
                let fix_outcome = match session.check_fix(
                    check_request,
                    vlied_edit_commands::check_fix::CheckFixOptions {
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
                                return check_failure_exit(
                                    &e,
                                    &mut vlie_lsp_protocol::logging::Stderr,
                                );
                            }
                        }
                    }
                    None if !overlays.is_empty() && !agent_hook => {
                        match session.check_overlays(check_request, &overlays, |warning| {
                            report(format_args!("warning: {warning}"));
                        }) {
                            Ok(outcome) => outcome,
                            Err(e) => {
                                return check_failure_exit(
                                    &e,
                                    &mut vlie_lsp_protocol::logging::Stderr,
                                );
                            }
                        }
                    }
                    None => match session.check(check_request, |warning| {
                        report(format_args!("warning: {warning}"));
                    }) {
                        Ok(outcome) => outcome,
                        Err(e) => {
                            return check_failure_exit(&e, &mut vlie_lsp_protocol::logging::Stderr);
                        }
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
                    let baseline_request = vlied_check::CheckRequest {
                        scope: vlied_check::CheckScope::Paths(&dependent_paths),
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
                    .retain(|d| d.severity == vlie_diagnostics::Severity::Error);
                let _ = vlied_output::output::limit::cut(&mut outcome.diagnostics, limit);
                let rendered = vlied_output::output::format_compact(&outcome.diagnostics);
                if let Err(code) = emit(format_args!("{rendered}")) {
                    return code;
                }
                return i32::from(!outcome.diagnostics.is_empty());
            }
            if base.is_none() {
                match vlied_check::worker_text_sources(handoff.daemon_process, &project_dir) {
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
            outcome
                .diagnostics
                .extend(vlied_output::stale_model_diagnostic(
                    &project_dir,
                    sync_outcome.stale_build_files(),
                    analysis_floor,
                ));
            // A report about the text's workspace or compilation, such as a
            // stale model, is one about the text (REQ-3225).
            if text.is_some() {
                for diagnostic in &mut outcome.diagnostics {
                    diagnostic.path = PathBuf::from(vlied_output::STDIN_NAME);
                }
            }
            if let Some(baseline) = outcome.baseline.as_deref()
                && let Err(error) =
                    vlied_output::output::suppress_baseline(&mut outcome.diagnostics, baseline)
            {
                return project_cli::report_failure(error);
            }
            let severities = count_severities
                .then(|| vlied_output::output::severity::SeverityCounts::of(&outcome.diagnostics));
            if let Some(floor) = floor.filter(|_| count_severities) {
                vlied_output::output::severity::drop_below(&mut outcome.diagnostics, floor);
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

            // Asked for by name, so `--quiet` keeps this line.
            if let Some(severities) = severities {
                report(format_args!("{severities}"));
            }

            if !quiet && let Some(scope_report) = &outcome.scope_report {
                report(format_args!("{scope_report}"));
            }

            if !quiet {
                if let Some((fixed_count, _)) = &fix_summary {
                    report(format_args!(
                        "{}",
                        vlied_edit_commands::check_fix::summary_line(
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
                let out = vlied_edit_commands::check_fix::render_fix_output(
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
                let omitted = vlied_output::output::limit::cut(&mut outcome.diagnostics, limit);
                let rendered = vlied_output::output::render_check_in_project(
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
                    if let Err(e) = vlied_output::output::write_report(&path, &rendered) {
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
            let project_root =
                match vlied_edit_commands::refactor::resolve_workspace_root(range, root.as_deref())
                {
                    Ok(dir) => dir,
                    Err(err) => return project_cli::report_failure(err),
                };
            if let Err(err) =
                project_cli::ensure_model_current(&project_root, no_sync, sync_reporting, None)
            {
                return project_cli::report_sync_failure(&err);
            }
            let request = vlied_edit_commands::refactor::RefactorRequest {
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
            match vlied_edit_commands::refactor::run_refactor(&request, |warning| {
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
                Err(vlied_edit_commands::refactor::RefactorError::Write(err)) => {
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
            let options = vlied_format::FmtOptions {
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
            match vlied_format::run_fmt_with_buffers(&options, std::io::stdin().lock(), |paths| {
                vlied_edit_commands::editor_session::unsaved_buffers(
                    &vlie::daemon::endpoint()?,
                    paths,
                )
            }) {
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
                Err(vlied_format::FmtError::Usage(message)) => {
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
                vlie_runtime::phase_spans::enable();
            }
            let served = match handoff.daemon_process {
                Some(daemon) => vlied_edit_commands::editor_session::serve_worker(daemon),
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
                    let recovered = vlie_runtime::isolation::catch(|| panic!("panic-probe"));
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
                vlie_lsp_protocol::text_source::TextSource::Disk
            } else {
                vlie_lsp_protocol::text_source::TextSource::Overlay
            });
            match session.query(&root, operation, file.as_deref(), offset) {
                Ok(vlied::QueryResult {
                    count,
                    warm,
                    mut text_sources,
                }) => {
                    match vlied_check::worker_text_sources(handoff.daemon_process, &root) {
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
