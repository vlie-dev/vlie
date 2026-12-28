// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Apply baseline counts to diagnostics in their presentation order.

use std::path::Path;

use crate::FileDiagnostic;

use super::{labelled_message, limit, path_to_json_string, path_translation};

/// Removes recorded occurrences in the same deterministic order as reports.
/// Each call starts with the original baseline counts. Match the same path
/// and message spelling as the JSON report, including client path mapping.
///
/// # Errors
/// Returns an error if the worker's attachment policy cannot be decoded.
pub fn suppress_baseline(
    diagnostics: &mut Vec<FileDiagnostic>,
    baseline: &vlie_workspace::Baseline,
) -> std::io::Result<()> {
    let prefixes = vlie_project::path_map::SessionPaths::in_worker()?
        .map(|session| path_translation::prefixes(session.map()))
        .unwrap_or_default();
    let mut remaining = baseline.clone();
    diagnostics.sort_by(limit::report_order);
    diagnostics.retain(|d| {
        let message = labelled_message(d);
        if prefixes.is_empty() {
            !remaining.suppress(&d.path, d.diagnostic.code(), &message)
        } else {
            let file = path_translation::translate_text(&path_to_json_string(&d.path), &prefixes);
            let message = path_translation::translate_text(&message, &prefixes);
            !remaining.suppress(Path::new(&file), d.diagnostic.code(), &message)
        }
    });
    Ok(())
}
