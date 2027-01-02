// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Generation of source type syntax, member declarations, import text, and formatting of generated source.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Generated edits normalize spacing, indentation, and line endings only inside the replaced span and leave invalid ranges untouched. | a pure data structure or algorithm | REQ-9931 | `tests/crates/vlie-ide-source-generation-tests/tests/it/formatting_edge_cases.rs::crlf_in_new_text_is_preserved_in_java` |
//! | Import path validation accepts only single-type and wildcard paths of the target language. | a pure data structure or algorithm | REQ-9930 | `tests/crates/vlie-ide-source-generation-tests/tests/it/imports_api.rs::valid_path_accepts_well_formed_java_type_and_wildcard_paths` |
//! | Ordering an import block preserves code and comment ownership across Java and Kotlin layouts. | a pure data structure or algorithm | REQ-9931 | `tests/crates/vlie-ide-source-generation-tests/tests/it/edit_imports.rs::a_comment_after_the_last_import_stops_organize` |
//! | Repathing and replacing imports preserve sections, comments, aliases, wildcards, and module declarations without overlapping edits. | a pure data structure or algorithm | REQ-1442 | `tests/crates/vlie-ide-source-generation-tests/tests/it/imports_matrix.rs::simultaneous_remove_add_and_repath_across_all_three_java_groups` |
//! | File headers end after shebangs, `@file:` annotations, and blank-line-separated comment blocks without detaching declaration comments. | a pure data structure or algorithm | REQ-9934 | `tests/crates/vlie-ide-source-generation-tests/tests/it/imports_header_and_lines.rs::header_end_recognizes_multiline_spdx_line_comment_header_with_blank_line` |
//! | On-demand import thresholds expand and collapse Java imports only when every simple name keeps the same meaning. | a pure data structure or algorithm | REQ-9931 | `tests/crates/vlie-ide-source-generation-tests/tests/it/imports_organize.rs::organized_edit_collapses_type_imports_at_exact_threshold` |
//! | Import resolution compares Type and Value namespaces and tracks unqualified identifiers and documentation references. | a pure data structure or algorithm | REQ-9930 | `tests/crates/vlie-ide-source-generation-tests/tests/it/imports_resolution.rs::map_of_and_same_meaning_compare_type_and_value_namespaces` |
//! | An override stub writes the inherited signature as the overriding class and its language read it, renaming captured type parameters and invalid identifiers. | a pure data structure or algorithm | REQ-8774 | `tests/crates/vlie-ide-source-generation-tests/tests/it/member_stub_semantic_and_types.rs::method_type_parameter_shadowing_and_t2_t3_collision_renaming` |
//! | Reading inherited declarations handles source, local, anonymous, and bytecode members across Java and Kotlin views. | a pure data structure or algorithm | REQ-8774 | `tests/crates/vlie-ide-source-generation-tests/tests/it/member_stub_declared.rs::declared_read_synthesizes_bytecode_parameter_names_and_uses_sources_jar_when_present` |
//! | Writing a semantic type rolls back imports and package heads on failure and respects Java release keywords and Kotlin projections. | a pure data structure or algorithm | REQ-8774 | `tests/crates/vlie-ide-source-generation-tests/tests/it/types_writer_and_java.rs::type_writer_rolls_back_imports_when_a_nested_argument_fails` |
//! | Lexical type scopes enforce static-context barriers, companion vs named object rules, and visibility boundaries. | a pure data structure or algorithm | REQ-8774 | `tests/crates/vlie-ide-source-generation-tests/tests/it/types_scope.rs::java_static_initializer_and_static_contexts_block_outer_type_parameters` |

pub mod formatting;
pub mod imports;
pub mod member_stub;
pub mod types;
