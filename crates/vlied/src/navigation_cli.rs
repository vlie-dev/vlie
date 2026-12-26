// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! CLI rendering for semantic navigation.

use std::collections::BTreeSet;
use std::path::Path;

use vlie::cli::{NavigationArgs, NavigationOperation, OutputFormat};

use crate::project_cli::{ensure_model_current, report_failure, report_sync_failure, resolve_dir};
use crate::streams::{emit, report};

pub(crate) fn run(
    operation: NavigationOperation,
    query: NavigationArgs,
    config: Option<&Path>,
    quiet: bool,
    format: OutputFormat,
    workspace: Option<(&mut vlied::WorkspaceSession, &Path)>,
    daemon_process: Option<u32>,
) -> i32 {
    let mut standalone = vlied::WorkspaceSession::default();
    let (session, root, config) = match workspace {
        Some((session, directory)) => (
            session,
            directory.join(query.workspace.root),
            config.map(|path| directory.join(path)),
        ),
        None => (
            &mut standalone,
            resolve_dir(query.workspace.root),
            config.map(Path::to_path_buf),
        ),
    };
    if !root.is_dir() {
        return report_failure(format_args!(
            "workspace directory {} is not a directory",
            root.display()
        ));
    }
    if let Err(error) = ensure_model_current(&root, query.workspace.no_sync, quiet, format, None) {
        return report_sync_failure(&error);
    }
    let mut answer = match session.navigate(
        &root,
        config.as_deref(),
        operation,
        &query.target,
        &mut |warning| {
            report(format_args!("warning: {warning}"));
        },
    ) {
        Ok(answer) => answer,
        Err(error) => return report_failure(crate::project_cli::format_error_chain(&error)),
    };
    match vlied::worker_text_sources(daemon_process, &root) {
        Ok(sources) => answer
            .disk_sources
            .extend(sources.into_iter().map(|(path, _)| path)),
        Err(error) => {
            return report_failure(format_args!(
                "could not obtain editor buffer provenance: {error}"
            ));
        }
    }
    answer.disk_sources.sort();
    answer.disk_sources.dedup();
    for path in &answer.disk_sources {
        report(format_args!("{}: text_source=disk", path.display()));
    }
    let count = answer.locations.len();
    let shown = if answer.code == 0 {
        vlied::output::limit::result_limit(query.limit, format)
            .map_or(count, |limit| count.min(limit.get()))
    } else {
        count
    };
    for location in answer.locations.iter().take(shown) {
        let line = match format {
            OutputFormat::Json | OutputFormat::Agent => match serde_json::to_string(location) {
                Ok(line) => line,
                Err(error) => return report_failure(error),
            },
            _ => format!(
                "{}:{}:{} {}",
                location.path, location.line, location.column, location.target
            ),
        };
        if let Err(code) = emit(format_args!("{line}\n")) {
            return code;
        }
    }
    if shown < count {
        let files = answer.locations[shown..]
            .iter()
            .map(|location| &location.path)
            .collect::<BTreeSet<_>>()
            .len();
        report(format_args!(
            "vlie: {} more result{} in {} file{} not shown; pass --limit 0 or narrow the target",
            count - shown,
            if count - shown == 1 { "" } else { "s" },
            files,
            if files == 1 { "" } else { "s" }
        ));
    }
    if let Some(error) = answer.error {
        report(format_args!("vlie: {error}: {}", query.target));
    }
    answer.code
}
