// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Raw source type identities, Kotlin facade groups and top-level callable tables.
//! Resolved class visibility and receiver classification belong to declaration-index.

pub mod workspace_types;
pub mod source_facades;
pub mod source_callables;

pub use workspace_types::{TypeIndex, workspace_type_index};
pub use source_facades::{source_facade, source_facade_name, source_facade_parts_for_file};
pub use source_callables::{
    SourceCallable, SourceTopLevel, SourceTypeAlias, source_callables_in, source_callables_named,
    source_callables_without_receiver, source_declares_top_level_under, source_files_for_facade,
    source_members_in_unit, source_package_aliases, source_package_members,
};
