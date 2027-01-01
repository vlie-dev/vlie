// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolves binary types named by the Kotlin assignment plugin.

use vlie_inference_receiver_lookup::assignment_plugin_configuration::resolve_nested_binary_tail;

/// Resolve binary type in view.
pub fn resolve_binary_type_in_view<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    binary_name: &str,
) -> Option<vlie_salsa::TypeId<'db>> {
    let (package, simple) = binary_name.rsplit_once('.').unwrap_or(("", binary_name));
    if let Some(tid) = vlie_declaration_index::resolve_type_id_in_view(db, view, package, simple) {
        return Some(tid);
    }
    for (idx, ch) in simple.char_indices() {
        if ch != '$' || idx == 0 || idx + 1 >= simple.len() {
            continue;
        }
        let top = &simple[..idx];
        let rest = &simple[idx + 1..];
        let Some(owner) = vlie_declaration_index::resolve_type_id_in_view(db, view, package, top)
        else {
            continue;
        };
        if let Some(nested) = resolve_nested_binary_tail(db, view, owner, rest) {
            return Some(nested);
        }
    }
    None
}
