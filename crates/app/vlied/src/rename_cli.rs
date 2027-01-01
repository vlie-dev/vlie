// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Preview and atomic application of a declaration rename.

use std::path::Path;

use vlie::cli::{OutputFormat, QueryWorkspace};
use vlie_ide_edit::transaction::admit;
use vlie_ide_navigation_targets::target::{TargetError, resolve_target_in_root};
use vlie_ide_rename::rename::rename_declaration;
use vlie_workspace_writes::write::WriteOptions;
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
    let named = resolve_dir(workspace.root);
    if !named.is_dir() {
        return report_failure(format_args!("{} is not a directory", named.display()));
    }
    // The search for a configuration goes upward from the path the caller
    // names the root by, so that path keeps its links.
    let (named, root) = match std::path::absolute(&named)
        .and_then(|named| named.canonicalize().map(|root| (named, root)))
    {
        Ok(paths) => paths,
        Err(error) => return report_failure(error),
    };
    if let Err(error) = ensure_model_current(
        &named,
        workspace.no_sync,
        SyncReporting::for_cli(options.quiet, options.format, options.stderr_terminal),
        None,
    ) {
        return report_sync_failure(&error);
    }
    let session = match Session::open(&named, options.config, None, |warning| {
        report(format_args!("warning: {warning}"));
    }) {
        Ok(session) => session,
        Err(error) => return report_failure(format_error_chain(&error)),
    };
    let db = session.database();
    for finding in vlie_analysis::configuration_diagnostics(db) {
        if finding.diagnostic.kind == vlie_diagnostics::DiagnosticKind::MissingPlatformLibrary {
            report(format_args!(
                "warning: {}; rename may miss library overrides",
                finding.diagnostic.message()
            ));
        }
    }
    let declaration = match resolve_target_in_root(db, &vlie_core::logical_path(&root), target) {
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

    /// REQ-8853: the configuration above a linked workspace applies to a
    /// rename too, so a malformed one refuses it.
    #[cfg(unix)]
    #[test]
    fn run_reads_the_configuration_above_a_linked_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        let links = dir.path().join("links");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&links).unwrap();
        std::fs::write(root.join("A.java"), "class A {}\n").unwrap();
        let link = links.join("link");
        std::os::unix::fs::symlink(&root, &link).unwrap();
        let rename = || {
            let workspace = QueryWorkspace {
                root: link.clone(),
                no_sync: true,
            };
            let options = Options {
                config: None,
                quiet: true,
                format: OutputFormat::Text,
                stderr_terminal: false,
            };
            run("A.java::A", "B", false, false, workspace, options)
        };
        assert_eq!(rename(), 0);
        std::fs::write(links.join(".vlie.toml"), "not toml").unwrap();
        assert_eq!(rename(), 2);
    }
}
