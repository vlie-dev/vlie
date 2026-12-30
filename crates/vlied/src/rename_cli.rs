// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Preview and atomic application of a declaration rename.

use std::path::Path;

use vlie::cli::{OutputFormat, QueryWorkspace};
use vlie_service::rename::rename_declaration;
use vlie_service::target::{TargetError, resolve_target_in_root};
use vlie_service::transaction::admit;
use vlie_workspace::write::WriteOptions;
use vlied::Session;
use vlied::transaction::{render_unified_diff, to_write_batch_with_reader, write_batch};

use crate::project_cli::{
    SyncReporting, ensure_model_current, format_error_chain, report_failure, report_sync_failure,
    resolve_dir,
};
use crate::script_cli::TARGET_MISS;
use crate::streams::{emit, report};

/// Global options for a rename command.
#[derive(Copy, Clone)]
pub(crate) struct Options<'a> {
    pub(crate) config: Option<&'a Path>,
    pub(crate) quiet: bool,
    pub(crate) format: OutputFormat,
    pub(crate) stderr_terminal: bool,
}

pub(crate) fn run(
    target: &str,
    new_name: &str,
    apply: bool,
    allow_dirty: bool,
    workspace: QueryWorkspace,
    options: Options<'_>,
) -> i32 {
    let root = resolve_dir(workspace.root);
    if !root.is_dir() {
        return report_failure(format_args!("{} is not a directory", root.display()));
    }
    let root = match root.canonicalize() {
        Ok(root) => root,
        Err(error) => return report_failure(error),
    };
    if let Err(error) = ensure_model_current(
        &root,
        workspace.no_sync,
        SyncReporting::for_cli(options.quiet, options.format, options.stderr_terminal),
        None,
    ) {
        return report_sync_failure(&error);
    }
    let session = match Session::open(&root, options.config, None, |warning| {
        report(format_args!("warning: {warning}"));
    }) {
        Ok(session) => session,
        Err(error) => return report_failure(format_error_chain(&error)),
    };
    let db = session.database();
    for finding in vlie_analysis::configuration_diagnostics(db) {
        if finding.diagnostic.kind == vlie_common::DiagnosticKind::MissingPlatformLibrary {
            report(format_args!(
                "warning: {}; rename may miss library overrides",
                finding.diagnostic.message()
            ));
        }
    }
    let declaration = match resolve_target_in_root(db, &vlie_common::logical_path(&root), target) {
        Ok(declaration) => declaration,
        Err(error) => {
            report_failure(format_args!("{target}: {error}"));
            if let TargetError::Ambiguous(candidates) = &error {
                for candidate in candidates {
                    report(format_args!("  {}", candidate.target));
                }
            }
            return match error {
                TargetError::NotFound | TargetError::Ambiguous(_) => TARGET_MISS,
                _ => 2,
            };
        }
    };
    let transaction = match rename_declaration(db, declaration, new_name) {
        Ok(transaction) => transaction,
        Err(error) => return report_failure(error),
    };
    if !apply {
        return match render_unified_diff(db, &transaction, Some(&root)) {
            Ok(diff) => emit(format_args!("{diff}")).err().unwrap_or(0),
            Err(error) => report_failure(error),
        };
    }
    let transaction = match transaction.validate(db) {
        Ok(transaction) => transaction,
        Err(error) => return report_failure(error),
    };
    if let Err(error) = admit(db, &transaction) {
        return report_failure(error);
    }
    let batch = match to_write_batch_with_reader(db, &transaction, &session.disk_reader()) {
        Ok(batch) => batch,
        Err(error) => return report_failure(error),
    };
    match write_batch(
        &root,
        &batch,
        &WriteOptions {
            allow_dirty,
            ..WriteOptions::default()
        },
    ) {
        Ok(_) => 0,
        Err(error) => report_failure(format_error_chain(&error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_returns_exit_2_for_non_directory_root() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("no-such-workspace");
        let code = run(
            "Foo",
            "Bar",
            false,
            false,
            QueryWorkspace {
                root: missing,
                no_sync: true,
            },
            Options {
                config: None,
                quiet: true,
                format: OutputFormat::Text,
                stderr_terminal: false,
            },
        );
        assert_eq!(code, 2);
    }
}
