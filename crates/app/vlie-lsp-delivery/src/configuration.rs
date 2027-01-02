// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Descriptorless configuration diagnostics and notice deduplication.

use rustc_hash::FxHashSet;
use std::collections::BTreeMap;
use std::path::PathBuf;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_salsa::VlieDatabase;

use crate::descriptors::drop_baselined;

/// Configuration diagnostics without a build descriptor to attach them to,
/// less those a baseline records. The command line reports each on the
/// `.vlie/project.json` of the root it is about, or of the first folder when
/// it is about no one root, so a baseline records it there (REQ-1269).
pub fn descriptorless_configuration(db: &VlieDatabase) -> Vec<Diagnostic> {
    let default_root = db
        .diagnostics_configs()
        .first()
        .map(|(root, _)| vlie_core::path_from_logical(root.as_str()));
    let mut by_fallback: BTreeMap<PathBuf, Vec<(usize, Diagnostic)>> = BTreeMap::new();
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
        // The first argument of both kinds is the root they are about. A
        // workspace of several roots, or of none, has a label there instead.
        let root = match found.diagnostic.kind {
            DiagnosticKind::IncompleteClasspath | DiagnosticKind::MissingPlatformLibrary => found
                .diagnostic
                .args
                .first()
                .map(|root| vlie_core::path_from_logical(root))
                .filter(|root| root.is_absolute()),
            _ => None,
        };
        let fallback_root = root.or_else(|| default_root.clone());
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
        drop_baselined(db, &fallback, &mut items, |(_, diagnostic)| diagnostic);
        kept.extend(items);
    }
    kept.sort_unstable_by_key(|(position, _)| *position);
    kept.into_iter().map(|(_, diagnostic)| diagnostic).collect()
}

/// Descriptorless configuration diagnostics captured by an analysis job.
pub struct ConfigurationNotices(pub Vec<Diagnostic>);

/// Keep each active configuration fault and return the newly observed ones.
pub(crate) fn newly_active_configuration(
    active_notices: &mut FxHashSet<String>,
    notices: ConfigurationNotices,
) -> Vec<Diagnostic> {
    let mut active = FxHashSet::default();
    let new = notices
        .0
        .into_iter()
        .filter(|diagnostic| {
            let root = diagnostic.args.first().map_or("", |s| s.as_str());
            let detail = if diagnostic.kind == DiagnosticKind::MissingPlatformLibrary {
                diagnostic.args.get(1).map_or("", |s| s.as_str())
            } else {
                ""
            };
            let key = format!("{}:{root}:{detail}", diagnostic.code());
            active.insert(key.clone()) && !active_notices.contains(&key)
        })
        .collect();
    *active_notices = active;
    new
}
