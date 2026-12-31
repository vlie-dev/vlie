// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The service layer (SPC-0220): Vlie's IDE features as protocol-agnostic
//! functions over the Salsa database.
//!
//! Every function takes a database snapshot and file and offset types the
//! core uses, and returns plain structs with byte ranges, never protocol
//! types (REQ-1225), so the LSP server, the MCP server and tests adapt the
//! same answers (REQ-1229). A function reads queries and never changes the
//! database (REQ-1230).
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Schema completion and definition use the typed generated property and its source anchor. | pure data structure or algorithm | REQ-8491 | `completion::top_level_tests::dataframe_schema_column_completion_and_navigation` |
//! | Cursor recovery within a method agrees with a full placeholder parse. | a pure data structure or algorithm | REQ-8758 | `completion::cursor::tests::marker_splice_matches_whole_cursor_parse` |
//! | Folding preserves exact block, import and comment bounds in Java and Kotlin. | a pure data structure or algorithm | REQ-8802 | `structure::folding::tests::folding_covers_bodies_imports_and_comments` |
//! | Java and Kotlin position targets round-trip CR, CRLF and Unicode scalar coordinates. | a pure data structure or algorithm | REQ-0724 | `target::tests::position_targets_follow_cr_and_unicode_boundaries` |
//! | Declaration targets uniquely round-trip or list every match | a pure data structure or algorithm | REQ-0723, REQ-0724, REQ-0725 | `target::tests::java_targets_round_trip_and_disambiguate` |
//! | Kotlin top-level declarations resolve through package and facade names | a pure data structure or algorithm | REQ-0726 | `target::tests::kotlin_package_and_facade_targets_agree` |
//! | Duplicate qualified declarations have distinct file targets | a pure data structure or algorithm | REQ-0723, REQ-0724 | `target::tests::duplicate_qualified_names_have_independent_file_targets` |
//! | Fields and extension properties have independent targets | a pure data structure or algorithm | REQ-0723, REQ-0724 | `target::tests::library_field_and_record_accessor_targets_round_trip` |
//! | Library Kotlin package names and multi-file facades agree | a pure data structure or algorithm | REQ-0726 | `target::tests::kotlin_library_package_and_multifile_facade_targets_agree` |
//! | Records, escaped names, and extension properties resolve | a pure data structure or algorithm | REQ-0724, REQ-0725 | `target::tests::source_records_and_extension_properties_have_distinct_targets` |
//! | Library overload targets round-trip | a pure data structure or algorithm | REQ-0724 | `target::tests::binary_library_targets_round_trip` |
//! | Replacing a library source attachment refreshes the documentation. | incremental recomputation | REQ-8490 | `library::docs::tests::kotlin_facade_reads_source_file_and_attachment_changes` |
//! | Merged diagnostics retain the winning view's fixes. | a pure data structure or algorithm | REQ-3200 | `diagnostics::tests::merging_preserves_the_most_severe_views_payload` |
//! | The severity floor applies after rule and origin resolution. | configuration, project-model or command-line parsing | REQ-3200 | `diagnostics::tests::reporting_applies_the_floor_after_the_override` |
//! | Every full diagnostic demand preserves the report’s partial flag. | an error path that no source file can reach | REQ-1228 | `diagnostics::tests::open_requested_and_reported_files_get_full_cst_diagnostics` |
//! | Every registered fix provider has a harness fixture in each language it serves. | a pure data structure or algorithm | REQ-9802 | `fixes::harness::every_registered_provider_has_its_fixtures` |
//! | A diagnostic’s range and the written ranges follow every edit of a file. | a pure data structure or algorithm | REQ-9806 | `fixes::correspond::tests::a_range_moves_with_the_edits_around_and_inside_it` |
//! | A diagnostic that only touches an edit does not stand at it. | a pure data structure or algorithm | REQ-9410 | `fixes::correspond::tests::a_neighbor_does_not_stand_at_the_edited_position` |
//! | A finding an edit moves to another site is new, though their count stays. | a pure data structure or algorithm | REQ-9802 | `fixes::correspond::tests::exchanged_sites_are_new_across_edits_and_within_one` |
//! | A fix that repairs one parse error and makes another fails the harness. | an error path that no source file can reach | REQ-9802 | `fixes::harness::a_fix_that_exchanges_parse_errors_fails` |
//! | A fix that introduces a feature-gated error fails the harness. | an error path that no source file can reach | REQ-9802 | `fixes::harness::a_fix_that_introduces_a_feature_gated_error_fails` |
//! | A fix that leaves its diagnostic fails the harness. | an error path that no source file can reach | REQ-9806 | `fixes::harness::a_fix_that_leaves_its_diagnostic_fails` |
//! | A component's fingerprint changes with exactly the nodes it reaches, in one pass with no sort. | a pure data structure or algorithm | REQ-8305 | `dependencies::graph::tests::a_fingerprint_follows_exactly_what_a_node_reaches` |
//! | Extension content and activation changes invalidate usage fingerprints. | incremental recomputation | REQ-8305 | `declarations::tests::an_extension_changes_the_fingerprint` |
//! | Types named by extensions or their configuration invalidate all dependent usage fingerprints. | incremental recomputation | REQ-8305 | `declarations::tests::extension_named_declarations_are_implicit_dependencies` |
//! | The per-declaration hashes change exactly when the file's hash does, and name what changed. | a pure data structure or algorithm | REQ-0734 | `declarations::each::tests::an_edit_changes_the_hashes_of_what_it_declares` |
//! | Declarations are listed in source order, so moving one changes the list as it changes the file's hash. | a pure data structure or algorithm | REQ-0734 | `declarations::each::tests::declarations_are_listed_in_source_order` |
//! | The idle flush of the memo budget evicts the per-declaration hashes. | incremental recomputation | — | `declarations::each::tests::a_memo_flush_evicts_the_hashes` |
//! | An import counts for the declarations that spell the name it binds. | a pure data structure or algorithm | REQ-0734 | `declarations::each::tests::an_import_counts_for_the_declarations_that_use_it` |
//! | A body edit keeps a file's per-declaration hashes and a signature edit replaces them. | incremental recomputation | REQ-0734 | `declarations::each::tests::an_edit_in_one_database_hashes_the_new_text` |
//! | A caller depends on a changed signature, and no file on a changed block body. | incremental recomputation | REQ-0734 | `dependents::tests::a_caller_depends_on_a_signature_and_not_on_a_body` |
//! | A changed declaration is found by every name another file can spell it by. | a pure data structure or algorithm | REQ-0734 | `src/dependents/tests/spellings.rs::a_declaration_is_found_by_each_of_its_spellings` |
//! | Name widening reaches transitive workspace subtypes. | a pure data structure or algorithm | REQ-0734 | `src/dependents/tests/widening.rs::widening_follows_subtypes` |
//! | SAM parameter widening reaches lambda callers through JVM spellings. | a pure data structure or algorithm | REQ-0734 | `src/dependents/tests/widening.rs::widening_follows_functional_interface_parameters` |
//! | Projected setters inherit functional-interface parameter bounds from their class. | a pure data structure or algorithm | REQ-0734 | `src/dependents/tests/widening.rs::widening_follows_generic_projected_setter_parameters` |
//! | Projected JVM setters reach lambda callers through their parameter types. | a pure data structure or algorithm | REQ-0734 | `src/dependents/tests/widening.rs::widening_follows_projected_setter_parameters` |
//! | Deleting a SAM reaches callers through Kotlin aliases. | a pure data structure or algorithm | REQ-0734 | `src/dependents/tests/widening.rs::widening_follows_deleted_interfaces_through_aliases` |
//! | Delegated properties propagate inferred types through convention names. | a pure data structure or algorithm | REQ-0734 | `src/dependents/tests/widening.rs::widening_follows_delegated_inferred_types` |
//! | Inferred Kotlin declarations propagate through the name worklist. | a pure data structure or algorithm | REQ-0734 | `src/dependents/tests/widening.rs::widening_follows_inferred_types` |
//! | SAM parameter and inferred-type routes compose. | a pure data structure or algorithm | REQ-0734 | `src/dependents/tests/widening.rs::widening_composes_parameter_and_inferred_routes` |
//! | Cyclic hierarchies and mutually inferred declarations reach a fixed point. | a pure data structure or algorithm | REQ-0734 | `src/dependents/tests/widening.rs::widening_terminates_on_cycles` |
//! | A changed declaration that syntax reaches without a word asks for the whole workspace. | a pure data structure or algorithm | REQ-0734 | `dependents::tests::a_declaration_reached_by_syntax_takes_the_whole_workspace` |
//! | A deep supertype chain uses no stack, and a coverage question about it ends early. | a pure data structure or algorithm | REQ-9889 | `dependencies::graph::tests::a_deep_chain_uses_no_stack_and_no_unbounded_walk` |
//! | A restart resolves again only the usage lists a change can reach, and answers as a cold start. | incremental recomputation | REQ-8305 | `tests/it/usage_freshness.rs::every_change_answers_as_a_cold_start` |
//! | An overload a class file declares over workspace types follows their hierarchy. | incremental recomputation | REQ-8305 | `tests/it/usage_freshness.rs::an_overload_over_types_only_a_library_names_follows_them` |
//! | A module-only reassignment makes the lists it changes stale. | incremental recomputation | REQ-8305 | `tests/it/usage_freshness.rs::moving_a_file_to_another_module_reaches_its_users` |
//! | In one database, a remote declaration edit reaches a two-level subtype, and a body edit no other file. | incremental recomputation | REQ-8305 | `tests/it/usage_freshness.rs::an_edit_in_one_database_answers_as_a_cold_start` |
//! | Validating a workspace's stored usage lists stays within its time budget. | incremental recomputation | REQ-8305 | `tests/scale.rs::stored_usages_are_validated_without_a_walk_per_file` |
//! | A type with an implicit workspace supertype is its subtype, cold and warm. | incremental recomputation | REQ-9850 | `hierarchy::tests::an_implicit_supertype_in_the_workspace_has_its_subtypes` |
//! | JVM-signature usage keys distinguish overloads and match across library copies. | a pure data structure or algorithm | REQ-9920 | `symbol::tests::library_usage_keys_distinguish_jvm_and_metadata_overloads` |
//! | A source alias has a serialized identity that selects its declaration. | a pure data structure or algorithm | REQ-9920 | `symbol::tests::a_type_alias_symbol_id_selects_the_alias` |
//! | An alias use retains the expanded class for hierarchy, implementation and monikers. | a pure data structure or algorithm | REQ-8608, REQ-9852 | `navigation::alias_editor_tests::alias_uses_keep_the_expanded_class_editor_requests` |
//! | A shared source alias has one declaration in refining views. | a pure data structure or algorithm | REQ-9920 | `multiplatform_tests::a_type_alias_has_one_identity_in_refining_views` |
//! | A nested metadata alias has a location, target and deprecation annotation. | bytecode decoding | REQ-9920 | `library::tests::a_nested_library_type_alias_has_a_location_and_target` |
//! | Transaction target reservation unifies Windows verbatim, ordinary, and drive-case spellings while keeping relative paths distinct. | a pure data structure or algorithm | REQ-9919 | `transaction::targets::tests::validate_targets_handles_windows_verbatim_moves_and_cross_spelling_collisions` |
//! | Idle memo flushes evict per-file usages and confirmed reference queries. | incremental recomputation | REQ-8305 | `usages::tests::memo_flush_evicts_file_usages_and_confirmed_references` |
//! | Camel-case matching runs linearly on long repeated humps and folds expanding Unicode humps consistently. | a pure data structure or algorithm | REQ-1344 | `workspace_symbols::tests::camel_case_handles_adversarial_humps_without_backtracking` |
//! | Shared source-set files appear once across multi-compilation workspace symbol queries. | a pure data structure or algorithm | REQ-8600 | `workspace_symbols::tests::shared_file_across_compilations_appears_once_in_workspace_symbols` |
//! | Declaration-part ranges align Java field declarators, enum constants and record components. | a pure data structure or algorithm | REQ-0724 | `declaration_parts::tests::java_declarator_and_record_component_parts_align_with_declaration_nodes` |
//! | Kotlin header property and parameter annotations retain distinct declaration-part roles. | a pure data structure or algorithm | REQ-0724 | `declaration_parts::tests::declaration_part_splits_kotlin_class_parameter_annotation_roles` |
//! | Kotlin JVM monikers expand typealiases, arrays, named function types, and high-arity FunctionN descriptors. | a pure data structure or algorithm | REQ-9852 | `moniker::tests::kotlin_arrays_typealiases_and_function_arity_match_jvm_descriptors` |
//! | Generic `kotlin.Array<T>` overrides match substituted element erasures. | a pure data structure or algorithm | REQ-8608 | `implementation::tests::kotlin_overrides_match_substituted_generic_array_parameters` |
//! | Type definition resolves multidimensional arrays, top-level/inferred Kotlin declarations, and body-class fields without enclosing-expression shadowing. | a pure data structure or algorithm | REQ-8607 | `implementation::tests::type_definition_handles_multidimensional_arrays_and_top_level_kotlin` |
//! | Default-package library targets emit no leading slash and library-index fallback filters workspace duplicates deterministically. | a pure data structure or algorithm | REQ-0723, REQ-0724 | `target::tests::default_package_target_has_no_leading_slash_form` |
//! | Library source text search preserves release suffixes across shared source archives with disjoint class views. | a pure data structure or algorithm | REQ-8609 | `text_search::tests::shared_source_zip_with_disjoint_classpath_views_preserves_both_prefixes` |
//! | Outer SAM type-parameter widening respects lexical shadowing and chained enclosing bounds. | a pure data structure or algorithm | REQ-0734 | `src/dependents/tests/widening.rs::widening_respects_shadowed_and_chained_enclosing_sam_bounds` |
//! | Typealias usage freshness resolves alias targets in the declaring scope rather than the using file's imports. | incremental recomputation | REQ-8305 | `tests/it/usage_freshness.rs::type_alias_dependency_resolves_in_declaring_scope_not_using_scope` |
//! | Kotlin generic extension-property rename conflicts compare erased receiver bounds. | a pure data structure or algorithm | REQ-1452 | `rename::kotlin_spelling_tests::kotlin_generic_extension_property_conflicts_by_erased_receiver` |
//! | Rename validates primary identifiers before accessor checks, supports Windows path separators, and handles nested scope shadowing. | a pure data structure or algorithm | REQ-1440, REQ-1452 | `rename::tests::invalid_name_rejected_before_accessor_override_check` |
//! | Private, internal, nested, and friend Kotlin typealiases narrow reference candidates and keep deterministic reference and usage tie ordering. | a pure data structure or algorithm | REQ-1335 | `references::tests::nested_and_friend_type_alias_visibility_narrows_candidates` |
//! | Expect/actual and definition navigation deduplicate shared targets while preserving order. | a pure data structure or algorithm | REQ-8608, REQ-9834 | `multiplatform_tests::expect_actual_navigation_deduplicates_shared_source_set_views` |

#[cfg(test)]
use vlie_test_support as _;

mod access;
mod add_override;
pub mod api_types;
pub mod callables;
pub mod colors;
pub mod completion;
mod cursor_scope;
mod declaration_parts;
pub mod declarations;
mod dependencies;
pub mod dependents;
pub mod diagnostics;
pub mod document;
mod expression_types;
pub mod file_moves;
pub mod fixes;
pub mod formatting;
pub mod hierarchy;
pub mod hover;
pub mod implementation;
mod importable;
pub mod imports;
pub mod inlay_hints;
pub mod inline_values;
pub mod lenses;
pub mod library;
mod member_stub;
pub mod moniker;
pub mod navigation;
pub mod on_type;
mod portable;
pub mod refactor;
pub mod references;
pub mod rename;
mod render;
mod replace_text;
pub mod scope;
pub mod semantic_tokens;
pub mod signature;
pub mod spelling;
pub mod structure;
pub mod symbol;
pub mod target;
pub mod text_search;
pub mod transaction;
pub mod usages;
pub mod workspace_symbols;

/// Whether `db` is at `FullSemantic`, where expression inference, the
/// reference indexes and the classpath answer. An entry point that needs
/// them answers its empty value below it, a success with nothing in it
/// (REQ-1227), so no caller runs inference on a database that can't answer
/// it yet. It reads the untracked level, so only untracked entry points
/// call it, never a tracked query.
pub(crate) fn semantic(db: &dyn vlie_salsa::Db) -> bool {
    db.availability() >= vlie_salsa::AvailabilityLevel::FullSemantic
}

/// Every per-file index the workspace store holds (ADR-0452), which `vlie
/// check` and the language server both load on start and write back, so a
/// warm start of either reads what the other wrote.
pub fn workspace_indexes() -> [&'static dyn vlie_def::persist::StoredIndex; 8] {
    let [a, b, c, d, e, f, g] = content_indexes();
    [
        a,
        b,
        c,
        d,
        e,
        f,
        g,
        vlie_def::persist::erased::<usages::UsageIndex>(),
    ]
}

/// Size this crate's memo capacities for `budget`, as
/// `vlie_analysis::set_memo_capacity` sizes the analysis crates'.
pub fn set_memo_capacity(db: &mut dyn vlie_salsa::Db, budget: vlie_common::MemoBudget) {
    if let Some(cap) = budget.capacity(128, 8) {
        cursor_scope::set_memo_capacity(db, cap);
        declarations::set_memo_capacity(db, cap);
        hover::set_memo_capacity(db, cap);
        library::set_memo_capacity(db, cap);
        inlay_hints::set_memo_capacity(db, cap);
        lenses::set_memo_capacity(db, cap);
        if let Some(confirmed_cap) = budget.capacity(4096, 64) {
            usages::set_memo_capacity(db, cap, confirmed_cap);
        }
    }
    if let Some(cap) = budget.capacity(32, 2) {
        workspace_symbols::set_memo_capacity(db, cap);
    }
}

/// The per-file indexes that depend on no other file, which any
/// front end that has parsed the workspace writes cheaply. The language
/// server collects semantic usage lists for open files separately.
pub fn content_indexes() -> [&'static dyn vlie_def::persist::StoredIndex; 7] {
    [
        vlie_def::persist::erased::<vlie_def::persist::ItemTreeIndex>(),
        vlie_def::persist::erased::<vlie_def::persist::TypeIndexPersist>(),
        vlie_def::persist::erased::<vlie_resolve::word_filter::WordFilterIndex>(),
        vlie_def::persist::erased::<text_search::TrigramIndex>(),
        vlie_def::persist::erased::<workspace_symbols::OutlineIndex>(),
        vlie_def::persist::erased::<declarations::DeclarationHashIndex>(),
        vlie_def::persist::erased::<vlie_resolve::subtype_edges::SubtypeEdgesIndex>(),
    ]
}

pub use api_types::{declaration_type, type_at_offset, type_text};
pub use declaration_parts::{Part, PartKind, declaration_part, part_at};
pub use declarations::{
    DeclarationHash, declaration_hashes, file_declaration_hash, workspace_declaration_fingerprint,
};
pub use dependents::{ChangedFile, Dependents, WholeWorkspaceReason, dependent_files};
pub use rename::{RenameError, prepare_rename, rename};
pub use scope::SearchScope;
pub use semantic_tokens::{
    SemanticToken, TOKEN_MODIFIERS, TOKEN_TYPES, TokenType, semantic_tokens,
};
pub use signature::{Signature, SignatureHelp, signature_help};
pub use workspace_symbols::{
    FileSymbol, FileSymbols, FoundSymbol, LibrarySymbol, SymbolMatches, all_symbol_matches,
    file_symbols, symbol_matches, workspace_symbols,
};

pub use completion::{
    CompletionItem, CompletionKind, Completions, InlineSuggestion, OverrideInsertion, completion,
    inline_completion, inline_suggestion, override_insertion,
};
pub use formatting::{
    FormatOptions, IndentStyle, TextEdit as FormatTextEdit, format, format_range,
};
pub use hierarchy::{
    Call, HierarchyItem, anonymous_at, body_class_at, callable_item, callables_at, declaration,
    incoming_calls, outgoing_calls, subtypes, supertypes, type_at, type_item,
};
pub use hover::{HoverResult, LinkUri, doc_to_markdown, hover, hover_linked, symbol_hover};
pub use implementation::{
    implementation, implementations, overridden, overriders, type_definition,
};
pub use imports::import_transaction;
pub use member_stub::MemberStub;
pub use moniker::{MONIKER_SCHEME, Moniker, MonikerKind, MonikerUnique, moniker};
pub use navigation::{
    Destination, NavTarget, definition, destination, name_at, symbol_at, symbols_at,
};
pub use references::{
    FileReferences, Reference, ReferenceKind, file_references, find_references,
    find_references_by_file_in,
};
pub use text_search::{TextMatch, TextSearch, TextSearchError, text_search};
/// The symbol a name declares or names, which the request families start
/// from.
pub use vlie_hir::DefKind;
pub use vlie_resolve::word_filter::{WordFilter, file_word_filter, may_spell};

pub use structure::{
    FoldKind, FoldingRange, LinkTarget, Symbol, SymbolKind, document_links, document_symbols,
    folding_ranges, highlights, linked_label_ranges, selection_ranges,
};

#[cfg(test)]
#[path = "../tests/it/library_jar.rs"]
mod library_jar;
#[cfg(test)]
mod multiplatform_tests;
#[cfg(test)]
mod test_jar;
#[cfg(test)]
mod tests {
    use parking_lot::Mutex;
    use std::sync::Arc;

    use rowan::{TextRange, TextSize};
    use vlie_salsa::{AvailabilityLevel, TestDb};

    use super::*;

    /// REQ-1227: below `FullSemantic` an entry point that needs inference,
    /// called directly as any front end calls it, answers its empty value
    /// and runs no inference, in Java and Kotlin; at `FullSemantic` the
    /// same calls answer.
    #[test]
    fn semantic_entry_points_answer_empty_before_full_semantics() {
        let java =
            "class B {}\nclass A { void f() { var b = new B(); b.hashCode(); g(); } void g() {} }";
        let kotlin = "class B\nclass A { fun f() { val b = B(); b.hashCode(); g() }\n fun g() {} }";
        for (text, kotlin_file) in [(java, false), (kotlin, true)] {
            let logs = Arc::new(Mutex::new(None));
            let mut db = TestDb::with_logs_at(logs.clone(), AvailabilityLevel::FullyParsed);
            let (file, _) = if kotlin_file {
                db.add_kotlin(text)
            } else {
                db.add_java(text)
            };
            db.seal_workspace();
            let at = |needle: &str, nth: usize| {
                TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
            };
            let all = TextRange::up_to(TextSize::of(text));
            *logs.lock() = Some(Vec::new());
            let answers = |db: &TestDb| {
                let g = symbol_at(db.db(), file, at("g()", 1)).expect("a declaration resolves");
                let f = symbol_at(db.db(), file, at("f()", 0)).expect("a declaration resolves");
                (
                    type_definition(db.db(), file, at("b.", 0)).len(),
                    inlay_hints::inlay_hints(db.db(), file, all, Default::default()).len(),
                    find_references(db.db(), &g, true).len(),
                    lenses::code_lenses(db.db(), file).len(),
                    hierarchy::outgoing_calls(db.db(), &f).len(),
                    rename(db.db(), file, at("g()", 1), "h").is_ok(),
                )
            };
            assert_eq!(answers(&db), (0, 0, 0, 0, 0, false), "{text}");
            let queries = logs.lock().take().unwrap().join("\n");
            assert!(!queries.contains("inference("), "{text}:\n{queries}");
            db.set_availability(AvailabilityLevel::FullSemantic);
            let (types, _, references, _, calls, renamed) = answers(&db);
            assert!(
                types > 0 && references == 2 && calls > 0 && renamed,
                "{text}"
            );
        }
    }
}
