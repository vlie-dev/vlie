// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declaration lookup through written scope, imports, and inheritance.

mod enclosing_types;
pub mod file_imports;
mod kotlin_availability;
pub mod kotlin_scopes;
pub mod member_closure;
pub mod member_shape;
pub mod shared;
pub mod visibility;

pub use enclosing_types::enclosing_type_ids;
pub use file_imports::{
    ImportLookup, java_file_scope, resolve_callable_type_name, resolve_name_via_import_map,
};
pub use kotlin_availability::{
    is_kotlin_callable_available, is_kotlin_callable_available_at, is_kotlin_member_available,
};
pub use kotlin_scopes::{package_callable_class, package_class};
pub(crate) use member_closure::members_over_type_closure_keyed;
pub use member_closure::{
    is_inherited, is_inherited_by, members_over_type_closure, members_over_type_closure_any,
};
pub(crate) use member_shape::ParamKeys;
pub use shared::{is_visible, without_functions};
pub use visibility::visible_by_origin;
pub(crate) use visibility::{
    is_java_static_importable, is_static_imported_member, java_import_reaches,
};

pub(crate) fn set_memo_capacity(db: &mut dyn vlie_salsa::Db, budget: vlie_core::MemoBudget) {
    member_closure::set_memo_capacity(db, budget);
}
