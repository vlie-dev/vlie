// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Descriptorless configuration diagnostics delivered as notices.

use std::collections::BTreeMap;

use rustc_hash::FxHashSet;
use vlie_salsa::VlieDatabase;

use crate::router::Router;
use crate::server::ServerState;

/// Notify the client once per active configuration fault without a descriptor.
pub fn configuration_notices(state: &mut ServerState) {
    if state.workspace.db.availability() < vlie_salsa::AvailabilityLevel::FullSemantic {
        return;
    }
    crate::executor::spawn_job(
        state,
        "configuration diagnostics",
        vlie_lsp_scheduling::revisions::Reruns::ALWAYS,
        |db| ConfigurationNotices(descriptorless_configuration(db)),
    );
}

/// Configuration diagnostics without a build descriptor to attach them to.
pub fn descriptorless_configuration(db: &VlieDatabase) -> Vec<vlie_diagnostics::Diagnostic> {
    let default_root = db
        .diagnostics_configs()
        .first()
        .map(|(root, _)| vlie_core::path_from_logical(root.as_str()));
    let mut by_fallback: BTreeMap<std::path::PathBuf, Vec<(usize, vlie_diagnostics::Diagnostic)>> =
        BTreeMap::new();
    let mut unattributed = Vec::new();
    for (position, found) in vlie_analysis::configuration_diagnostics(db)
        .into_iter()
        .enumerate()
    {
        let has_descriptor = found.module.as_ref().is_some_and(|module| {
            db.compiler_options()
                .is_some_and(|options| options.descriptors(db).contains_key(module))
        });
        if has_descriptor {
            continue;
        }
        let fallback_root = match found.diagnostic.kind {
            vlie_diagnostics::DiagnosticKind::IncompleteClasspath
            | vlie_diagnostics::DiagnosticKind::MissingPlatformLibrary => {
                found.diagnostic.args.first().map(std::path::PathBuf::from)
            }
            _ => None,
        }
        .or_else(|| default_root.clone());
        match fallback_root {
            Some(root) => {
                let fallback = root.join(".vlie/project.json");
                by_fallback
                    .entry(fallback)
                    .or_default()
                    .push((position, found.diagnostic));
            }
            None => unattributed.push((position, found.diagnostic)),
        }
    }
    let mut kept = unattributed;
    for (fallback, mut items) in by_fallback {
        if let Some(mut remaining) = vlie_salsa::diagnostics_config_for_path(db, &fallback)
            .and_then(|config| config.baseline(db))
            .and_then(|baseline| baseline.file_matcher(&fallback))
        {
            let mut order: Vec<usize> = (0..items.len()).collect();
            order.sort_by(|&a, &b| {
                let (da, db_diag) = (&items[a].1, &items[b].1);
                da.code()
                    .cmp(db_diag.code())
                    .then_with(|| da.message().cmp(&db_diag.message()))
            });
            let mut keep = vec![true; items.len()];
            for index in order {
                let diagnostic = &items[index].1;
                if remaining.suppress(diagnostic.code(), &diagnostic.message()) {
                    keep[index] = false;
                }
            }
            let mut keep = keep.into_iter();
            items.retain(|_| keep.next() == Some(true));
        }
        kept.extend(items);
    }
    kept.sort_unstable_by_key(|(position, _)| *position);
    kept.into_iter().map(|(_, diagnostic)| diagnostic).collect()
}

/// Descriptorless configuration diagnostics captured by an analysis job.
pub struct ConfigurationNotices(pub Vec<vlie_diagnostics::Diagnostic>);

/// Keep each active configuration fault and return the newly observed ones.
pub fn newly_active_configuration(
    active_notices: &mut FxHashSet<String>,
    notices: ConfigurationNotices,
) -> Vec<vlie_diagnostics::Diagnostic> {
    let mut active = FxHashSet::default();
    let new = notices
        .0
        .into_iter()
        .filter(|diagnostic| {
            let detail =
                if diagnostic.kind == vlie_diagnostics::DiagnosticKind::MissingPlatformLibrary {
                    diagnostic.args[1].as_str()
                } else {
                    ""
                };
            let key = format!("{}:{}:{detail}", diagnostic.code(), diagnostic.args[0]);
            active.insert(key.clone()) && !active_notices.contains(&key)
        })
        .collect();
    *active_notices = active;
    new
}

fn show_configuration_notices(state: &mut ServerState, notices: ConfigurationNotices) {
    if state.workspace.db.availability() < vlie_salsa::AvailabilityLevel::FullSemantic {
        return;
    }
    for diagnostic in newly_active_configuration(&mut state.delivery.configuration_notices, notices)
    {
        crate::window::show_warning(
            &state.client,
            format!("{}: {}", diagnostic.code(), diagnostic.message()),
        );
    }
}

pub(super) fn register(router: &mut Router<ServerState>) {
    crate::executor::on_job::<ConfigurationNotices>(router, show_configuration_notices);
}
