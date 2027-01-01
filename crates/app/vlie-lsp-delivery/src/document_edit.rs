// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Diagnostic report invalidation across document edits.

use parking_lot::Mutex;
use vlie_core::FileId;
use vlie_ide_diagnostic_reports::DiagnosticCache;
use vlie_salsa::VlieDatabase;

/// Capture the pre-edit [`vlie_ide_diagnostic_reports::CrossFileSurface`] of
/// each view in `views` when the diagnostic cache holds entries, without
/// ever holding the cache mutex across a Salsa query.
pub fn capture_surfaces_for_edit(
    db: &VlieDatabase,
    diagnostics: &Mutex<DiagnosticCache>,
    views: &[FileId],
) -> Option<Vec<(FileId, vlie_ide_diagnostic_reports::CrossFileSurface)>> {
    let (cached, missing): (Vec<_>, Vec<_>) = {
        let cache = diagnostics.lock();
        if cache.is_empty() {
            return None;
        }
        let mut cached = Vec::with_capacity(views.len());
        let mut missing = Vec::new();
        for &id in views {
            if let Some(surface) = cache.surface_of(id) {
                cached.push((id, surface.clone()));
            } else {
                missing.push(id);
            }
        }
        (cached, missing)
    };
    let mut surfaces = cached;
    for id in missing {
        if let Some(sf) = db.lookup_file(id) {
            surfaces.push((
                id,
                vlie_ide_diagnostic_reports::file_cross_file_surface(db, sf),
            ));
        }
    }
    Some(surfaces)
}

/// Compare each view's post-edit cross-file surface against `before` and
/// invalidate either the edited views (plus related/`J06010` dependents)
/// or the entire diagnostic cache.
pub fn finish_diagnostic_cache_edit(
    db: &VlieDatabase,
    diagnostics: &Mutex<DiagnosticCache>,
    views: &[FileId],
    before: Option<&[(FileId, vlie_ide_diagnostic_reports::CrossFileSurface)]>,
) {
    let Some(before) = before else {
        // The cache was empty when the edit began; clear any report a
        // concurrent workspace pull worker may have inserted before
        // `before_db_mutation(Update::DocumentEdit)` bumped the generation.
        diagnostics.lock().clear();
        return;
    };
    let surface_changed = before.len() != views.len()
        || before.iter().any(|(id, prior)| {
            db
                .lookup_file(*id)
                .map(|sf| {
                    vlie_ide_diagnostic_reports::file_cross_file_surface(db, sf)
                })
                .as_ref()
                != Some(prior)
        });
    diagnostics
        .lock()
        .invalidate_after_batch(views, surface_changed);
}

