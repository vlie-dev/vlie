// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compilation and module visibility, source path ranking, archive
//! views, and JPMS export scope.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A reader searches its patches, then its platform, then its class path. | pure data structure or algorithm | REQ-7932 | `tests/crates/vlie-declaration-tests/tests/it/visibility_api/archive_views.rs::each_reader_searches_patches_then_its_platform_then_its_class_path` |
//! | Another class path recomputes no selection. | incremental recomputation | — | `tests/crates/vlie-declaration-tests/tests/it/visibility_api/archive_views.rs::another_class_path_recomputes_no_selection` |
//! | The distance between compilations counts the shortest way. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-tests/tests/it/visibility_api/compilation_scope.rs::distances_are_the_shortest` |
//! | A source set reads the sets compiled for all its targets. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-tests/tests/it/visibility_api/compilation_scope.rs::a_source_set_reads_the_sets_compiled_for_all_its_targets` |
//! | Transitive requires are followed breadth first, each once. | pure data structure or algorithm | REQ-9751 | `tests/crates/vlie-declaration-tests/tests/it/visibility_api/module_imports.rs::transitive_requires_are_followed_breadth_first` |
//! | An automatic module brings the other automatic modules. | pure data structure or algorithm | REQ-9751 | `tests/crates/vlie-declaration-tests/tests/it/visibility_api/module_archives.rs::an_automatic_module_brings_the_other_automatic_modules` |
//! | Automatic closure excludes modules shadowed by a source or first explicit archive. | pure data structure or algorithm | REQ-9751 | `tests/crates/vlie-declaration-tests/tests/it/visibility_api/module_archives.rs::a_shadowed_automatic_archive_cannot_add_an_explicit_module` |
//! | Both module paths and archive fallback exclude non-JAR archives and nonmodular directories. | pure data structure or algorithm | REQ-6928, REQ-6964 | `tests/crates/vlie-declaration-tests/tests/it/visibility_api/module_archives.rs::only_library_archives_and_class_directories_are_modules` |
//! | A compilation's descriptor owns its files. | pure data structure or algorithm | REQ-2858 | `tests/crates/vlie-declaration-tests/tests/it/visibility_api/module_ownership.rs::a_compilations_descriptor_owns_its_files` |
//! | Same-module reachability visits each adjacency row and edge once. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-type-tests/tests/it/type_model/graph.rs::breadth_first_reads_each_reachable_row_and_edge_once` |
//! | Module-path selection follows path order and first identity per name. | pure data structure or algorithm | REQ-6964 | `tests/crates/vlie-declaration-tests/tests/it/visibility_api/module_path.rs::a_module_path_selects_first_names_and_orders_directory_children` |
//! | Initial graph allocations grow proportionally with the module count. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-tests/tests/visibility_allocations.rs::initial_graph_allocations_grow_with_the_module_count` |

mod archive_views;
mod compilation_scope;
pub mod module_imports;
pub mod module_path;
pub mod source_path;

pub use archive_views::{
    ArchiveSet, ClassView, ClassViewKey, ClassViews, CompilationView, SourceView, ViewDependence,
    archives_in, class_copy_named, class_view, class_views,
};
pub use compilation_scope::{
    compilation_distance, compilation_id_distance, compilation_of_file, compilation_sees,
    filter_module_visible,
};
pub use module_imports::{
    archive_module_named, module_import_packages, owning_module_info_file, package_info_file,
};
pub use source_path::reads_from_source;

/// The archive location of a particular copy of a class.
pub type ClassCopy = vlie_library_index::ClassLocation;

/// A compilation, interned so archive views and same-module visibility closures share one Salsa key.
#[salsa::interned(debug)]
struct CompilationKey {
    #[returns(ref)]
    id: vlie_salsa::CompilationId,
}
