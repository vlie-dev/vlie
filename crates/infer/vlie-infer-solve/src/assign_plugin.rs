// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `assign_plugin` in `vlie-infer-solve`.


use vlie_infer_resolve::assign_plugin::resolve_nested_binary_tail;

/// Resolve binary type in view.
pub fn resolve_binary_type_in_view<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    binary_name: &str,
) -> Option<vlie_salsa::TypeId<'db>> {
    let (package, simple) = binary_name.rsplit_once('.').unwrap_or(("", binary_name));
    if let Some(tid) = vlie_def::resolve_type_id_in_view(db, view, package, simple) {
        return Some(tid);
    }
    for (idx, ch) in simple.char_indices() {
        if ch != '$' || idx == 0 || idx + 1 >= simple.len() {
            continue;
        }
        let top = &simple[..idx];
        let rest = &simple[idx + 1..];
        let Some(owner) = vlie_def::resolve_type_id_in_view(db, view, package, top) else {
            continue;
        };
        if let Some(nested) = resolve_nested_binary_tail(db, view, owner, rest) {
            return Some(nested);
        }
    }
    None
}

