// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Symbol identity, references, usage indexes, monikers, implementation
//! and hierarchy queries, source structure, and navigation primitives.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Folding preserves exact block, import and comment bounds in Java and Kotlin. | a pure data structure or algorithm | REQ-8802 | `tests/crates/vlie-ide-tests/tests/it/core_folding.rs::folding_covers_bodies_imports_and_comments` |
//! | A declaration is selected by its own name in the outline, never by a type or an annotation spelled the same. | a pure data structure or algorithm | REQ-8752 | `tests/crates/vlie-ide-tests/tests/it/core_structure.rs::a_declaration_is_selected_by_its_own_name` |
//! | The body that lowers a call is found at the call's node, without lowering the file's other bodies. | a pure data structure or algorithm | REQ-1366 | `tests/crates/vlie-ide-tests/tests/it/core_cursor_owners.rs::the_body_of_every_call_is_found_at_its_node` |
//! | A file's declaration ranges are read again after an edit of the file and kept after one of another file. | incremental recomputation | REQ-9422 | `tests/crates/vlie-ide-tests/tests/it/core_cursor_owners.rs::an_edit_of_the_file_moves_its_owner_ranges` |
//! | A private member of a class in a body is visible in the top-level class around it in Java, and in the class alone in Kotlin. | a pure data structure or algorithm | REQ-2527 | `tests/crates/vlie-ide-tests/tests/core/access_tests.rs::a_private_member_of_a_body_class_is_visible_where_its_language_says` |
//! | A restart resolves again only the usage lists a change can reach, and answers as a cold start. | incremental recomputation | REQ-8305 | `tests/crates/vlie-ide-tests/tests/it/usage_freshness.rs::every_change_answers_as_a_cold_start` |
//! | An overload a class file declares over workspace types follows their hierarchy. | incremental recomputation | REQ-8305 | `tests/crates/vlie-ide-tests/tests/it/usage_freshness.rs::an_overload_over_types_only_a_library_names_follows_them` |
//! | A module-only reassignment makes the lists it changes stale. | incremental recomputation | REQ-8305 | `tests/crates/vlie-ide-tests/tests/it/usage_freshness.rs::moving_a_file_to_another_module_reaches_its_users` |
//! | In one database, a remote declaration edit reaches a two-level subtype, and a body edit no other file. | incremental recomputation | REQ-8305 | `tests/crates/vlie-ide-tests/tests/it/usage_freshness.rs::an_edit_in_one_database_answers_as_a_cold_start` |
//! | A type with an implicit workspace supertype is its subtype, cold and warm. | incremental recomputation | REQ-9850 | `tests/crates/vlie-ide-tests/tests/core/hierarchy_tests.rs::an_implicit_supertype_in_the_workspace_has_its_subtypes` |
//! | JVM-signature usage keys distinguish overloads and match across library copies. | a pure data structure or algorithm | REQ-9920 | `crates/ide/vlie-ide-symbol-queries/src/symbol.rs::library_usage_keys_distinguish_jvm_and_metadata_overloads` |
//! | A source alias has a serialized identity that selects its declaration. | a pure data structure or algorithm | REQ-9920 | `tests/crates/vlie-ide-tests/tests/it/core_symbol_ids.rs::a_type_alias_symbol_id_selects_the_alias` |
//! | A method overrides a generic one by its erasure alone, and a Java box by a Kotlin primitive. | a pure data structure or algorithm | REQ-8604, REQ-8608 | `tests/crates/vlie-ide-tests/tests/core/implementation_tests.rs::a_generic_method_is_overridden_by_its_erasure_alone` |
//! | A method overrides by the erased parameter types of a raw supertype. | a pure data structure or algorithm | REQ-8604, REQ-8608 | `tests/crates/vlie-ide-tests/tests/it/core_implementation_signatures.rs::a_raw_supertype_gives_the_erasure_of_the_parameter` |
//! | A method overrides by the type arguments that its class gives the supertype. | a pure data structure or algorithm | REQ-8604, REQ-8608 | `tests/crates/vlie-ide-tests/tests/it/core_implementation_signatures.rs::a_type_variable_argument_is_compared_by_its_identity_and_its_bound` |
//! | A Java method implements a `suspend` function by its continuation. | a pure data structure or algorithm | REQ-8604, REQ-8608 | `tests/crates/vlie-ide-tests/tests/it/core_implementation_parameters.rs::a_java_method_implements_a_suspend_function` |
//! | Context parameters come before the others in the signature that a method implements. | a pure data structure or algorithm | REQ-8604, REQ-8608 | `tests/crates/vlie-ide-tests/tests/it/core_implementation_parameters.rs::context_parameters_come_before_the_others` |
//! | The body of an enum constant implements its enum and the interfaces of that. | a pure data structure or algorithm | REQ-8604, REQ-8608 | `tests/crates/vlie-ide-tests/tests/core/implementation_tests.rs::an_enum_constant_body_implements_its_enum` |
//! | An alias use retains the expanded class for hierarchy, implementation and monikers. | a pure data structure or algorithm | REQ-8608, REQ-9852 | `tests/crates/vlie-ide-tests/tests/core/navigation_tests.rs::alias_uses_keep_the_expanded_class_editor_requests` |
//! | A shared source alias has one declaration in refining views. | a pure data structure or algorithm | REQ-9920 | `tests/crates/vlie-ide-tests/tests/it/multiplatform_contract.rs::a_type_alias_has_one_identity_in_refining_views` |
//! | Declaration-part ranges align Java field declarators, enum constants and record components. | a pure data structure or algorithm | REQ-0724 | `tests/crates/vlie-ide-tests/tests/it/core_declaration_parts.rs::java_declarator_and_record_component_parts_align_with_declaration_nodes` |
//! | Kotlin header property and parameter annotations retain distinct declaration-part roles. | a pure data structure or algorithm | REQ-0724 | `tests/crates/vlie-ide-tests/tests/it/core_declaration_parts.rs::declaration_part_splits_kotlin_class_parameter_annotation_roles` |
//! | Kotlin JVM monikers expand typealiases, arrays, named function types, and high-arity FunctionN descriptors. | a pure data structure or algorithm | REQ-9852 | `tests/crates/vlie-ide-tests/tests/it/core_moniker.rs::kotlin_arrays_typealiases_and_function_arity_match_jvm_descriptors` |
//! | A `suspend` function and one with context parameters have the moniker of their class file. | bytecode decoding | REQ-9852 | `tests/crates/vlie-ide-tests/tests/it/core_moniker_compiled.rs::a_member_function_has_the_moniker_of_its_class_file` |
//! | Generic `kotlin.Array<T>` overrides match substituted element erasures. | a pure data structure or algorithm | REQ-8608 | `tests/crates/vlie-ide-tests/tests/core/implementation_tests.rs::kotlin_overrides_match_substituted_generic_array_parameters` |
//! | Typealias usage freshness resolves alias targets in the declaring scope rather than the using file's imports. | incremental recomputation | REQ-8305 | `tests/crates/vlie-ide-tests/tests/it/usage_freshness.rs::type_alias_dependency_resolves_in_declaring_scope_not_using_scope` |
//! | Private, internal, nested, and friend Kotlin typealiases narrow reference candidates and keep deterministic reference and usage tie ordering. | a pure data structure or algorithm | REQ-1335 | `tests/crates/vlie-ide-tests/tests/core/references_tests.rs::nested_and_friend_type_alias_visibility_narrows_candidates` |

#[cfg(test)]
use vlie_test_support as _;

pub mod access;
pub mod archive;
pub mod callables;
pub mod cursor_scope;
pub mod declaration_parts;
pub mod document;
pub mod expression_types;
pub mod hierarchy;
pub mod identifier;
pub mod implementation;
pub mod moniker;
pub mod navigation;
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
        if let Some(confirmed_cap) = budget.capacity(4096, 64) {
            usages::set_memo_capacity(db, cap, confirmed_cap);
        }
    }
}

pub use declaration_parts::{Part, PartKind, declaration_part, part_at};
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
