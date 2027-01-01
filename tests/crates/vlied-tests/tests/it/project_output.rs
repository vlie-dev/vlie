// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use vlied_output::project_cli::{SyncReporting, format_error_chain, sync_timing_note};

#[test]
fn sync_timing_note_reflects_each_model_sync_outcome() {
    use vlie_sync_dispatch::ModelSyncOutcome;

    assert_eq!(
        sync_timing_note(&ModelSyncOutcome::Skipped(
            vlie_sync_dispatch::Freshness::Unknown
        )),
        "No build-system invocation."
    );
    assert_eq!(
        sync_timing_note(&ModelSyncOutcome::NotSynced),
        "No build-system invocation."
    );
    assert_eq!(
        sync_timing_note(&ModelSyncOutcome::UntrustedUnsynced {
            build_tool: "Maven",
        }),
        "No build-system invocation."
    );
    assert_eq!(
        sync_timing_note(&ModelSyncOutcome::FirstSynced { modules: 2 }),
        "Synced build model before check."
    );
    assert_eq!(
        sync_timing_note(&ModelSyncOutcome::Current),
        "No build-system invocation."
    );
    assert_eq!(
        sync_timing_note(&ModelSyncOutcome::FailedSyncCached {
            error: "broken".into(),
            stale: Vec::new()
        }),
        "No build-system invocation."
    );
    assert_eq!(
        sync_timing_note(&ModelSyncOutcome::Synced { modules: 2 }),
        "Synced build model before check."
    );
    assert_eq!(
        sync_timing_note(&ModelSyncOutcome::SyncFailed {
            error: "broken".into(),
            stale: Vec::new()
        }),
        "Build-model sync attempted and failed before check."
    );
}

#[test]
fn format_error_chain_includes_underlying_trust_error_sources() {
    let io_err = vlie_sync_dispatch::TrustError::Io(std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        "read-only config dir",
    ));
    assert_eq!(
        format_error_chain(&io_err),
        "trust list I/O error: read-only config dir"
    );

    let root_err = vlie_sync_dispatch::TrustError::InvalidRoot {
        path: PathBuf::from("/missing/workspace"),
        source: std::io::Error::new(std::io::ErrorKind::NotFound, "no such directory"),
    };
    assert_eq!(
        format_error_chain(&root_err),
        "cannot resolve workspace root `/missing/workspace`: no such directory"
    );
}

#[test]
fn sync_reporting_for_cli_covers_format_quiet_and_tty_matrix() {
    use vlie::cli::OutputFormat;

    assert_eq!(
        SyncReporting::for_cli(false, OutputFormat::Agent, true),
        SyncReporting::Agent { quiet: false }
    );
    assert_eq!(
        SyncReporting::for_cli(true, OutputFormat::Agent, false),
        SyncReporting::Agent { quiet: true }
    );
    assert_eq!(
        SyncReporting::for_cli(true, OutputFormat::Text, true),
        SyncReporting::Silent
    );
    assert_eq!(
        SyncReporting::for_cli(false, OutputFormat::Text, true),
        SyncReporting::FullProgress
    );
    assert_eq!(
        SyncReporting::for_cli(false, OutputFormat::Text, false),
        SyncReporting::StartAndEnd
    );
    assert_eq!(
        SyncReporting::for_cli(false, OutputFormat::Json, false),
        SyncReporting::StartAndEnd
    );
}

#[test]
fn format_error_chain_deduplicates_trailing_source_message() {
    #[derive(Debug)]
    struct Leaf(&'static str);
    impl std::fmt::Display for Leaf {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(self.0)
        }
    }
    impl std::error::Error for Leaf {}

    #[derive(Debug)]
    struct Wrapper {
        message: &'static str,
        source: Leaf,
    }
    impl std::fmt::Display for Wrapper {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(self.message)
        }
    }
    impl std::error::Error for Wrapper {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            Some(&self.source)
        }
    }

    let duplicate = Wrapper {
        message: "outer failed: inner cause",
        source: Leaf("inner cause"),
    };
    assert_eq!(format_error_chain(&duplicate), "outer failed: inner cause");

    let distinct = Wrapper {
        message: "outer failed",
        source: Leaf("inner cause"),
    };
    assert_eq!(format_error_chain(&distinct), "outer failed: inner cause");
}
