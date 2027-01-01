// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Core IDE services: symbol identity, navigation primitives, monikers,
//! structure, references, implementation resolution, type hierarchy, usages,
//! declaration hashing, and incremental dependency tracking.

#[cfg(test)]
use vlie_test_support as _;

pub mod access;
pub mod api_types;
pub mod archive;
pub mod callables;
pub mod cursor_scope;
pub mod declaration_parts;
pub mod declarations;
pub mod dependencies;
pub mod dependents;
pub mod document;
pub mod expression_types;
pub mod hierarchy;
pub mod identifier;
pub mod implementation;
pub mod moniker;
pub mod navigation;
pub mod portable;
pub mod range_tree;
pub mod references;
pub mod scope;
pub mod spelling;
pub mod structure;
pub mod symbol;
pub mod type_text;
pub mod usages;

/// Whether `db` is at `FullSemantic`, where expression inference, the
/// reference indexes and the classpath answer.
pub fn semantic(db: &vlie_salsa::VlieDatabase) -> bool {
    db.availability() >= vlie_salsa::AvailabilityLevel::FullSemantic
}

/// Size this crate's memo capacities for `budget`.
pub fn set_memo_capacity(db: &mut dyn vlie_salsa::Db, budget: vlie_core::MemoBudget) {
    if let Some(cap) = budget.capacity(128, 8) {
        cursor_scope::set_memo_capacity(db, cap);
        declarations::set_memo_capacity(db, cap);
        if let Some(confirmed_cap) = budget.capacity(4096, 64) {
            usages::set_memo_capacity(db, cap, confirmed_cap);
        }
    }
}

pub use api_types::{declaration_type, type_at_offset, type_text as api_type_text};
pub use declaration_parts::{Part, PartKind, declaration_part, part_at};
pub use declarations::{DeclarationHash, file_declaration_hash};
pub use dependents::{ChangedFile, Dependents, WholeWorkspaceReason, dependent_files};
pub use hierarchy::{
    HierarchyItem, anonymous_at, body_class_at, callables_at, subtypes, supertypes, type_at,
};
pub use implementation::{implementation, implementations, overriders, type_definition_type};
pub use moniker::{MONIKER_SCHEME, Moniker, MonikerKind, MonikerUnique, moniker};
pub use navigation::{Destination, NavTarget, name_at, symbol_at, symbols_at};
pub use references::{
    FileReferences, Reference, ReferenceKind, file_references, find_references,
    find_references_by_file_in,
};
pub use scope::SearchScope;
pub use structure::{
    FoldKind, FoldingRange, Symbol, SymbolKind, document_symbols, folding_ranges, highlights,
    linked_label_ranges, selection_ranges,
};
pub use vlie_hir_queries::DefKind;
pub use vlie_source_index::word_filter::{WordFilter, file_word_filter, may_spell};

/// Shared test helpers for loading fixture JARs and sample Java/Kotlin
/// snippets across `vlie-ide-*` crate tests.
#[cfg(any(test, feature = "test-utils"))]
pub mod test_fixtures {
    use std::path::PathBuf;

    use vlie_salsa::{ClasspathInput, JarEntry, TestDb};

    /// Sample Java source exercising annotation element values across
    /// navigation, hover, rename, and reference tests.
    pub const ELEMENT_VALUES: &str = "package q;\n\
        @interface A { Class<?> x() default Object.class; int y() default 0; E z() default E.V; }\n\
        enum E { V, W }\n\
        class Outer { static class Inner { static final int K = 1; } }\n\
        class C {}\n\
        @A(z = E.W)\n\
        class U {\n  @A(x = C.class) int f;\n  \
        @A(y = Outer.Inner.K) void m(@A(y = Outer.Inner.K) int p) {}\n}";

    fn fixture(name: &str) -> PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../tests/crates/vlie-binary-library-tests/tests/fixtures")
            .join(name)
    }

    /// Put the slice of the standard library and the archive of top-level
    /// declarations on the classpath of `db`.
    pub fn use_fixture_archives(db: &mut TestDb) {
        use_archives(
            db,
            ["stdlib-slice.jar", "kotlin-callables.jar"].map(fixture),
        );
    }

    /// Put the archives at `paths` on the classpath of `db`.
    pub fn use_archives(db: &mut TestDb, paths: impl IntoIterator<Item = PathBuf>) {
        let entry = |path: PathBuf| {
            let hash = vlie_runtime::hash_archive(&path)
                .expect("invariant: test fixture archive is readable");
            JarEntry::new(path, *hash.as_bytes())
        };
        let jars: Vec<JarEntry> = paths.into_iter().map(entry).collect();
        let classpath = ClasspathInput::new(db.db(), jars.into());
        db.db_mut().set_classpath(classpath);
    }
}
