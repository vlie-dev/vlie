// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `assign_plugin` in `vlie-inference-functional`.

use vlie_inference_type_attribution::assign_plugin::resolve_binary_type_in_view;

/// Binary annotation matches in view.
pub fn binary_annotation_matches_in_view<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    binary_ann: &str,
    target: &str,
) -> bool {
    if binary_ann == target {
        return true;
    }
    if !binary_ann.contains('$') {
        return false;
    }
    match resolve_binary_type_in_view(db, view, binary_ann) {
        Some(tid) => tid.fqn(db).display() == target,
        None => binary_ann.replace('$', ".") == target,
    }
}
