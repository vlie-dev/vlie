// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cross-crate public editor contracts spanning symbol queries and edits.

use vlie_test_support as _;

mod prelude {
    pub use rowan::{TextRange, TextSize};
    pub use smol_str::SmolStr;
    pub use vlie_core::{FileId, Language};
    pub use vlie_hir_queries::DefKind;
    pub use vlie_ide_symbol_queries::navigation::{Destination, NavTarget, symbol_view};
    pub use vlie_ide_symbol_queries::references::{
        ReferenceKind, candidate_files, file_references_with_contexts, may_spell,
    };
    pub use vlie_ide_symbol_queries::spelling::Spellings;
    pub use vlie_ide_symbol_queries::structure::SymbolKind;
    pub use vlie_ide_symbol_queries::symbol_at;
    pub use vlie_ide_symbol_queries::usages::archived;
    pub use vlie_item_tree::Visibility;
    pub use vlie_item_tree::persist::PerFileIndex;
    pub use vlie_salsa::{Db, SourceFile, VlieDatabase};
    pub use vlie_store::Table;
}

#[path = "core/access_tests.rs"]
mod access_tests;
#[path = "core/add_override_tests.rs"]
mod add_override_tests;
#[path = "core/hierarchy_tests.rs"]
mod hierarchy_tests;
#[path = "core/implementation_tests.rs"]
mod implementation_tests;
#[path = "core/imports_rewrite_tests.rs"]
mod imports_rewrite_tests;
#[path = "core/member_stub_shadowing_tests.rs"]
mod member_stub_shadowing_tests;
#[path = "core/member_stub_tests.rs"]
mod member_stub_tests;
#[path = "core/navigation_tests.rs"]
mod navigation_tests;
#[path = "core/references_index_tests.rs"]
mod references_index_tests;
#[path = "core/references_tests.rs"]
mod references_tests;
#[path = "core/spelling_tests.rs"]
mod spelling_tests;
#[path = "core/usages_tests.rs"]
mod usages_tests;
