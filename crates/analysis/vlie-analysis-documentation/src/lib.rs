// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Documentation link and target resolution.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | `doc_reference_targets` follows the signatures it reads, in its file and others, and reruns for no edit of a body. | incremental recomputation | REQ-9843 | `tests/crates/vlie-analysis-documentation-tests/tests/it/javadoc_references.rs::an_edit_of_another_files_body_leaves_the_table_as_it_was` |
//! | The targets change with the declarations, the imports and the other files they depend on. | incremental recomputation | REQ-9650 | `tests/crates/vlie-analysis-documentation-tests/tests/it/javadoc_targets.rs::targets_follow_edits_of_declarations_imports_and_other_files` |
//! | The memo capacity bounds how many files' tables outlive a revision. | incremental recomputation | — | `tests/crates/vlie-analysis-documentation-tests/tests/it/javadoc_references.rs::the_memo_capacity_bounds_the_tables_kept` |
//! | A KDoc link follows an edit of its import and of the declaration it names. | incremental recomputation | REQ-9843 | `tests/crates/vlie-analysis-documentation-tests/tests/it/documentation_references.rs::quoted_kdoc_tracks_import_and_declaration_edits` |
//! | Of several overloads a Javadoc reference names the one javac takes. | a pure data structure or algorithm | REQ-9650 | `tests/crates/vlie-analysis-documentation-tests/tests/it/javadoc_members.rs::overloads_are_taken_in_the_order_javac_meets_them` |
//! | A written type variable matches only itself and the types its bounds allow. | a pure data structure or algorithm | REQ-9650 | `tests/crates/vlie-analysis-documentation-tests/tests/it/javadoc_members.rs::a_type_variable_is_taken_by_itself_and_by_what_bounds_it` |
//! | A reference that a missing type could explain is never called unresolved. | a pure data structure or algorithm | REQ-9650 | `tests/crates/vlie-analysis-documentation-tests/tests/it/javadoc_members.rs::a_supertype_that_resolves_to_nothing_leaves_a_missing_member_unknown` |
//! | A class that a body declares is searched before the class around it. | a pure data structure or algorithm | REQ-9650 | `tests/crates/vlie-analysis-documentation-tests/tests/it/javadoc_body_classes.rs::a_named_class_in_an_anonymous_one_is_read_first` |
//! | The comment of a declaration in a body is read where the declaration stands. | a pure data structure or algorithm | REQ-9650 | `tests/crates/vlie-analysis-documentation-tests/tests/it/javadoc_body_classes.rs::the_comment_of_a_declaration_in_a_body_is_read_around_it` |
//! | Type arguments fit the class they follow, or the type they are in names nothing. | a pure data structure or algorithm | REQ-9650 | `tests/crates/vlie-analysis-documentation-tests/tests/it/javadoc_scopes.rs::the_type_arguments_of_a_qualifier_are_checked_where_they_are_written` |
//! | A static declaration hides type variables and the inner classes of a generic class, and nothing further out takes their place. | a pure data structure or algorithm | REQ-9650 | `tests/crates/vlie-analysis-documentation-tests/tests/it/javadoc_declarations.rs::a_hidden_name_is_that_of_no_class_around` |
//! | A qualified name after a module is of a package that module sees. | configuration, project-model or command-line parsing | REQ-9660 | `tests/crates/vlie-analysis-documentation-tests/tests/it/javadoc_scopes.rs::a_qualified_name_after_a_module_is_of_a_package_it_reads` |
//! | Every tag that takes a reference gives it, and no other text does. | a pure data structure or algorithm | REQ-9843 | `tests/crates/vlie-analysis-documentation-tests/tests/it/javadoc_references.rs::each_tag_that_takes_a_reference_gives_it` |
//! | A malformed reference gives no range and leaves the next one intact. | a pure data structure or algorithm | REQ-9843 | `tests/crates/vlie-analysis-documentation-tests/tests/it/javadoc_references.rs::a_malformed_reference_gives_nothing_and_leaves_the_next_intact` |
//! | A range counts bytes from the start of the file, whatever text comes before. | a pure data structure or algorithm | REQ-9843 | `tests/crates/vlie-analysis-documentation-tests/tests/it/javadoc_references.rs::a_range_counts_bytes_from_the_start_of_the_file` |
//! | A bracketed KDoc name is a link, and text that spells no name is none. | a pure data structure or algorithm | REQ-9843 | `tests/crates/vlie-analysis-documentation-tests/tests/it/kdoc_links.rs::a_bracketed_name_is_a_link` |
//! | A KDoc link reads explicit imports, then the package, then star imports. | a pure data structure or algorithm | REQ-9843 | `tests/crates/vlie-analysis-documentation-tests/tests/it/kdoc_links.rs::an_explicit_import_hides_the_package_and_the_package_a_star_import` |
//! | A KDoc link with parameter types names the overload of the same types before one of the same erasure. | a pure data structure or algorithm | REQ-9843 | `tests/crates/vlie-analysis-documentation-tests/tests/it/kdoc_parameters.rs::the_same_type_is_taken_before_one_of_the_same_erasure` |
//! | A parameter type that resolves is never taken by its simple name alone. | a pure data structure or algorithm | REQ-9843 | `tests/crates/vlie-analysis-documentation-tests/tests/it/kdoc_parameters.rs::a_type_that_resolves_is_not_taken_by_its_simple_name` |
//! | Overloads of a library are told apart as those of source are. | a pure data structure or algorithm | REQ-9843 | `tests/crates/vlie-analysis-documentation-tests/tests/it/kdoc_parameters.rs::a_library_overload_is_taken_as_a_source_one_is` |

pub mod documentation;
