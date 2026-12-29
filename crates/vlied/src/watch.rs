// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie check --watch`: an initial full check, then a full check of what
//! each change batch affects, until Ctrl+C (REQ-8265).

mod interrupt;
mod session;

use std::path::{Path, PathBuf};

use vlie_vfs::{BackgroundScanner, DiskReader, DiskSender, NativeWatcher, ScannerHandle};

use self::session::WatchSession;
use crate::{Loaded, WatchOptions, emit_watch_output, load_with_baseline, stale_model_diagnostic};

/// Why `vlie check --watch` stopped.
#[derive(Debug, thiserror::Error)]
pub enum WatchError {
    /// A strict check failed structural verification.
    #[error(transparent)]
    Strict(#[from] crate::CheckError),
    /// A source file or directory could not be read during discovery.
    #[error("could not read workspace source or directory: {0}")]
    IncompleteSources(PathBuf),
    /// `.vlie.toml` is malformed or holds an invalid value.
    #[error(transparent)]
    Config(#[from] vlie_project::ConfigError),
    /// The configured baseline file could not be opened or decoded.
    #[error(transparent)]
    Baseline(#[from] vlie_workspace::BaselineError),
    /// Analysis was canceled before every file was checked.
    #[error(transparent)]
    Analysis(#[from] vlie_analysis::DriverError),
    /// A worker could not obtain the attached editors' text provenance.
    #[error("could not obtain editor buffer provenance: {0}")]
    Provenance(String),
    /// Writing formatted diagnostics to `--output` failed.
    #[error("could not write output to {}: {source}", path.display())]
    Output {
        /// Destination file path that could not be written.
        path: PathBuf,
        /// Underlying I/O error returned by the filesystem write.
        source: std::io::Error,
    },
    /// A diagnostics batch or status line couldn't be written to `stdout` or
    /// `stderr`, so the watch stops rather than go on delivering nothing.
    #[error("failed to write the check's output: {0}")]
    Stream(#[from] std::io::Error),
    /// Neither the native watcher nor the background scanner started, so no
    /// change would ever be seen.
    #[error(
        "no change source could start: the file watcher failed ({watcher}) and the background scanner failed ({scanner})"
    )]
    NoChangeSource {
        /// Why the native watcher failed.
        watcher: String,
        /// Why the background scanner's thread failed to start.
        scanner: std::io::Error,
    },
    /// Ctrl+C could not be caught, so the watch could not end cleanly.
    #[error("could not install the Ctrl+C handler: {0}")]
    Interrupt(std::io::Error),
}

impl From<crate::LoadConfigError> for WatchError {
    fn from(error: crate::LoadConfigError) -> Self {
        match error {
            crate::LoadConfigError::Config(error) => Self::Config(error),
            crate::LoadConfigError::Baseline(error) => Self::Baseline(error),
        }
    }
}

/// Bootstraps a Salsa workspace at `project_dir`, runs an initial full
/// diagnostic check, then watches source roots with [`NativeWatcher`] and
/// [`BackgroundScanner`] and re-runs full diagnostics on each change batch.
///
/// Runs until Ctrl+C (`SIGINT` on Unix, the console's Ctrl+C or Ctrl+Break
/// on Windows) ends the loop cleanly, which it does from the moment the
/// watch starts: a Ctrl+C during loading or the initial analysis ends it
/// before readiness is announced, as cleanly as one afterward.
/// `config_path` is an explicit `.vlie.toml` location (`--config`); `None`
/// searches upward from `project_dir`. Each batch's diagnostics, a batch
/// that only removes files included, are rendered via `format` (`color`
/// applies only to [`vlie::cli::OutputFormat::Text`]) and flushed to stdout
/// or atomically published to `options.output_path`. SARIF and GitLab on
/// stdout emit a compact JSON line per batch.
/// `options.limit` cuts each batch, and `stderr` says what it left out.
///
/// When only one of the native watcher and the background scanner starts,
/// the watch runs on it alone and says so on stderr.
///
/// # Errors
///
/// Returns [`WatchError::Config`] if a `.vlie.toml` in effect fails to
/// parse, [`WatchError::IncompleteSources`] if source discovery cannot
/// read a source or directory, [`WatchError::Interrupt`] if Ctrl+C can't be caught, and
/// [`WatchError::NoChangeSource`] if neither change source starts.
pub fn run_check_watch(
    project_dir: &Path,
    options: &WatchOptions<'_>,
    stdout: &mut dyn std::io::Write,
    stderr: &mut dyn std::io::Write,
) -> Result<(), WatchError> {
    // Catch Ctrl+C before anything else, so one at any point ends the watch
    // cleanly; it is checked after loading, between analysis waves and
    // before readiness is announced.
    let interrupt = interrupt::Guard::install().map_err(WatchError::Interrupt)?;
    let interrupted = || interrupt.is_interrupted();
    let mut output_error = None;
    let loaded = load_for_watch(project_dir, options, &mut |warning| {
        if output_error.is_none()
            && let Err(error) = writeln!(stderr, "warning: {warning}")
        {
            output_error = Some(error);
        }
    });
    if let Some(error) = output_error {
        return Err(error.into());
    }
    let loaded = loaded?;
    if interrupted() {
        return Ok(());
    }
    if let Some(path) = loaded.layout.unread_paths().next() {
        return Err(WatchError::IncompleteSources(path.to_path_buf()));
    }
    let source_roots = loaded.source_roots.clone();
    let files_indexed = loaded.files_indexed.clone();
    let skipped_extensions = loaded.skipped_extensions.clone();
    let effective_baseline = loaded.config.baseline(&loaded.db);
    let (mut session, senders) = WatchSession::new(loaded, project_dir, options.scope.clone());

    let (initial_files, initial_scope_report) =
        session.initial_targets(&files_indexed, options.synced);
    if options.strict && !session.validate_structure(&initial_files, &interrupted)? {
        return Ok(());
    }
    let Some(mut initial) = session.check(&initial_files, &interrupted)? else {
        return Ok(());
    };
    initial.extend(stale_model_diagnostic(
        project_dir,
        options.stale_build_files,
        options.min_severity,
    ));

    // Arm both change sources before announcing readiness, so an edit right
    // afterward is never missed.
    let reader = session.pipeline.vfs().disk_reader();
    let watcher = start_watcher(&source_roots, senders.disk.clone(), reader.clone());
    let discover = vlie_workspace::discover_sources(vec![session.project_dir.clone()], reader);
    let scanner = BackgroundScanner::new(discover, senders.disk, senders.snapshot_request_tx)
        .with_roots(vec![session.project_dir.clone()])
        .spawn();
    let (watcher, scanner) = change_sources(watcher, scanner, stderr)?;
    if interrupted() {
        stop(watcher, scanner);
        return Ok(());
    }

    if let Some(baseline) = effective_baseline.as_deref() {
        crate::output::suppress_baseline(&mut initial, baseline)?;
    }
    let omitted = crate::output::limit::cut(&mut initial, options.limit);
    emit_watch_output(
        &crate::output::render_watch_check(
            options,
            &initial,
            &skipped_extensions,
            &crate::worker_text_sources(options.daemon_process, project_dir)
                .map_err(WatchError::Provenance)?,
        ),
        options.output_path,
        stdout,
    )?;
    if let Some(omitted) = omitted {
        writeln!(stderr, "{omitted}")?;
    }
    if !options.quiet
        && let Some(report) = &initial_scope_report
    {
        writeln!(stderr, "{report}")?;
    }
    if !options.quiet {
        writeln!(
            stderr,
            "Indexed {} file(s) under {}. Watching for changes. Press Ctrl+C to stop.",
            files_indexed.len(),
            project_dir.display()
        )?;
    }

    while !interrupted() {
        let changes = session.pipeline.process();
        if interrupted() {
            break;
        }
        if changes.is_empty() {
            continue;
        }
        let batch = session.apply(changes);
        if let Some(path) = batch.unread.into_iter().next() {
            return Err(WatchError::IncompleteSources(path));
        }
        if batch.affected.is_empty() && batch.removed.is_empty() && !batch.reverted {
            continue;
        }
        // A batch that only removes or reverts files still renders, so a consumer
        // reading each batch's report, as SARIF ones do, sees the removed
        // files' diagnostics gone.
        if options.strict && !session.validate_structure(&batch.affected, &interrupted)? {
            break;
        }
        let Some(mut diagnostics) = session.check(&batch.affected, &interrupted)? else {
            break;
        };
        if let Some(baseline) = effective_baseline.as_deref() {
            crate::output::suppress_baseline(&mut diagnostics, baseline)?;
        }
        let omitted = crate::output::limit::cut(&mut diagnostics, options.limit);
        emit_watch_output(
            &crate::output::render_watch_check(
                options,
                &diagnostics,
                &[],
                &crate::worker_text_sources(options.daemon_process, project_dir)
                    .map_err(WatchError::Provenance)?,
            ),
            options.output_path,
            stdout,
        )?;
        if let Some(omitted) = omitted {
            writeln!(stderr, "{omitted}")?;
        }
        if !options.quiet
            && let Some(report) = &batch.scope_report
        {
            writeln!(stderr, "{report}")?;
        }
        if options.quiet {
            continue;
        }
        let vfs = session.pipeline.vfs();
        for file in batch
            .removed
            .into_iter()
            .filter(|&id| vfs.file_of(id) == id)
        {
            writeln!(
                stderr,
                "File removed from workspace: {}",
                vfs.file_path(file).display()
            )?;
        }
    }

    stop(watcher, scanner);
    vlie_stubs::flush_stub_cache();
    Ok(())
}

/// Loads the workspace for a watch with the flags `options` carries: the same
/// `--jobs` and `--min-severity` a batch check loads with.
fn load_for_watch(
    project_dir: &Path,
    options: &WatchOptions<'_>,
    on_warning: &mut dyn FnMut(&str),
) -> Result<Loaded, crate::LoadConfigError> {
    let baseline_load = match options.baseline {
        Some(baseline) => crate::BaselineLoad::Override(std::sync::Arc::new(baseline.clone())),
        None => crate::BaselineLoad::Configured,
    };
    load_with_baseline(
        project_dir,
        options.config_path,
        options.jobs,
        options.min_severity,
        baseline_load,
        on_warning,
    )
    .map(|(loaded, _)| loaded)
}

fn stop(watcher: Option<NativeWatcher>, scanner: Option<ScannerHandle>) {
    if let Some(scanner) = scanner {
        scanner.stop();
    }
    drop(watcher);
}

/// The change sources a watch runs on: both when both started, the one that
/// did when only one did, named on stderr, and
/// [`WatchError::NoChangeSource`] when neither did.
fn change_sources<W, S>(
    watcher: Result<W, String>,
    scanner: std::io::Result<S>,
    stderr: &mut dyn std::io::Write,
) -> Result<(Option<W>, Option<S>), WatchError> {
    match (watcher, scanner) {
        (Err(watcher), Err(scanner)) => Err(WatchError::NoChangeSource { watcher, scanner }),
        (Ok(watcher), Err(scanner)) => {
            writeln!(
                stderr,
                "warning: the background scanner didn't start ({scanner}), so only the file watcher reports changes."
            )?;
            Ok((Some(watcher), None))
        }
        (Err(watcher), Ok(scanner)) => {
            writeln!(
                stderr,
                "warning: the file watcher didn't start ({watcher}), so changes are found by the background scanner's passes alone."
            )?;
            Ok((None, Some(scanner)))
        }
        (Ok(watcher), Ok(scanner)) => Ok((Some(watcher), Some(scanner))),
    }
}

/// The native watcher over every root of `source_roots`, or why it didn't
/// start: it fails to create, or it watches none of the roots. A root it
/// can't watch is named on stderr.
pub(crate) fn start_watcher(
    source_roots: &[PathBuf],
    disk: DiskSender,
    reader: DiskReader,
) -> Result<NativeWatcher, String> {
    if source_roots.is_empty() {
        return Err("the workspace has no source roots to watch".into());
    }
    let mut watcher =
        NativeWatcher::forwarding(disk, passed_on(reader)).map_err(|e| e.to_string())?;
    watch_roots(source_roots, |root| watcher.watch(root))?;
    Ok(watcher)
}

/// Which paths' events the native watcher passes on: those `reader`, the
/// workspace's own, admits, so an edit under a root the synced build names
/// as source reaches validation whatever exclusion covers the root, with or
/// without the background scanner (REQ-8259).
fn passed_on(reader: DiskReader) -> impl Fn(&Path) -> bool + Send + Sync + 'static {
    move |path| reader.concerns(path)
}

/// Register each of `roots` with `watch`, naming each that fails on stderr,
/// and fail when roots were given and none registered, because a watcher
/// over no root reports no change.
fn watch_roots<E: std::fmt::Display>(
    roots: &[PathBuf],
    mut watch: impl FnMut(&Path) -> Result<(), E>,
) -> Result<(), String> {
    let mut registered = 0usize;
    let mut last_error = None;
    for root in roots {
        match watch(root) {
            Ok(()) => registered += 1,
            Err(e) => {
                tracing::warn!(root = %root.display(), error = %e, "could not watch a source root");
                last_error = Some(e.to_string());
            }
        }
    }
    match last_error {
        Some(error) if registered == 0 => Err(format!(
            "none of the {} source root(s) could be watched, the last because {error}",
            roots.len()
        )),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `--jobs` reaches the watch's loaded session and wins over
    /// `[analysis].jobs` in `.vlie.toml`.
    #[test]
    fn the_jobs_flag_sets_the_session_worker_count() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("A.java"), "class A {}\n").unwrap();
        std::fs::write(tmp.path().join(".vlie.toml"), "[analysis]\njobs = 3\n").unwrap();
        let threads = |jobs| {
            let options = WatchOptions {
                strict: false,
                baseline: None,
                daemon_process: None,
                stale_build_files: &[],
                config_path: None,
                format: vlie::cli::OutputFormat::Text,
                color: false,
                output_path: None,
                quiet: true,
                jobs,
                scope: crate::WatchScope::All,
                synced: false,
                min_severity: None,
                limit: None,
            };
            load_for_watch(tmp.path(), &options, &mut |_| {})
                .unwrap()
                .jobs
                .threads()
        };
        assert_eq!(threads(None), 3);
        assert_eq!(threads(Some(1)), 1);
    }

    /// A watcher that registers no root is no change source, while one that
    /// registers any root is.
    #[test]
    fn a_watcher_over_no_registered_root_fails() {
        let roots = vec![PathBuf::from("/a"), PathBuf::from("/b")];
        let error = watch_roots(&roots, |_| Err("denied")).unwrap_err();
        assert!(error.contains("none of the 2"), "{error}");
        assert!(
            watch_roots(&roots, |root| if root.ends_with("a") {
                Err("denied")
            } else {
                Ok(())
            })
            .is_ok()
        );
        assert!(watch_roots::<String>(&[], |_| unreachable!()).is_ok());
    }

    /// When the watcher watches no root and the scanner's thread fails too,
    /// the watch has no change source and says why for each.
    #[test]
    fn both_change_sources_failing_is_no_change_source() {
        let roots = vec![PathBuf::from("/a")];
        let watcher: Result<(), String> = watch_roots(&roots, |_| Err("denied"));
        let scanner: std::io::Result<()> = Err(std::io::Error::other("no thread"));
        match change_sources(watcher, scanner, &mut std::io::sink()) {
            Err(WatchError::NoChangeSource { watcher, scanner }) => {
                assert!(watcher.contains("denied"), "{watcher}");
                assert_eq!(scanner.to_string(), "no thread");
            }
            other => panic!("expected NoChangeSource, got {:?}", other.map(|_| ())),
        }
        assert!(matches!(
            change_sources(
                Ok(()),
                Err::<(), _>(std::io::Error::other("no thread")),
                &mut std::io::sink()
            ),
            Ok((Some(()), None))
        ));
        assert!(matches!(
            change_sources(
                Err::<(), _>("denied".to_string()),
                Ok(()),
                &mut std::io::sink()
            ),
            Ok((None, Some(())))
        ));
    }
}
