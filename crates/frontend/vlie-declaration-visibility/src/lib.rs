// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compilation and module visibility, source path ranking, archive
//! views, and JPMS export scope.

#[cfg(test)]
use vlie_test_support as _;

pub mod archive_views;
pub mod compilation_scope;
pub mod module_imports;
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
