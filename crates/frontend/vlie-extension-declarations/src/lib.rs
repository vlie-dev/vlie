// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Runtime-neutral ExtensionHost declaration adapter, API model, and
//! Kotlin serialization synthesis.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Cancellation from an extension host propagates through declaration queries and permits retry. | concurrency or cancellation | — | `tests/crates/vlie-extension-declarations-tests/tests/it/java_extension_host_contract.rs::host_cancellation_propagates_through_declarations` |
//! | The extension class model preserves declared class kind and modality. | pure data structure or algorithm | — | `tests/crates/vlie-extension-declarations-tests/tests/it/api_class_model.rs::a_kotlin_class_has_the_kind_and_modality_its_header_gives` |
//! | Extension types retain Kotlin nullability and function shapes. | pure data structure or algorithm | — | `tests/crates/vlie-extension-declarations-tests/tests/it/api_type_model.rs::a_kotlin_type_keeps_its_nullability_and_function_shape` |
//! | Source and binary Java declaration views agree. | bytecode decoding | — | `tests/crates/vlie-extension-declarations-tests/tests/it/declaration_views.rs::a_java_class_file_has_the_declarations_of_its_source` |
//! | Source members have corresponding library declaration models. | bytecode decoding | — | `tests/crates/vlie-extension-declarations-tests/tests/it/model_agreement.rs::every_member_of_a_source_is_in_its_library` |
//! | Invalid extension outputs are rejected atomically. | port contract or isolated crate boundary | — | `tests/crates/vlie-extension-declarations-tests/tests/it/plugin_application.rs::an_invalid_output_applies_nothing_of_it` |
//! | Plugin configuration search stops at the project root. | configuration | — | `tests/crates/vlie-extension-declarations-tests/tests/it/plugin_configuration.rs::the_project_root_bounds_the_search` |
//! | Unsupported extension function types fail conversion at every nesting position. | pure data structure or algorithm | — | `tests/crates/vlie-extension-declarations-tests/tests/it/plugin_conversion.rs::a_function_type_fails_wherever_a_plugin_writes_it` |
//! | Declaration readers observe generated extension members. | port contract or isolated crate boundary | — | `tests/crates/vlie-extension-declarations-tests/tests/it/plugin_generated_outputs.rs::a_reader_sees_the_members_a_plugin_gave` |
//! | An explicit processor path controls extension processor discovery. | port contract or isolated crate boundary | — | `tests/crates/vlie-extension-declarations-tests/tests/it/plugin_hosting.rs::a_processor_path_replaces_the_class_path` |
//! | Each supported serializable class kind receives its serializer. | pure data structure or algorithm | — | `tests/crates/vlie-extension-declarations-tests/tests/it/serialization_rules.rs::each_serializable_kind_of_class_gets_a_serializer` |
//! | Nested constructor initialization validates the output atomically. | port contract or isolated crate boundary | REQ-1448 | `tests/crates/vlie-extension-declarations-tests/tests/it/plugin_provenance.rs::nested_constructor_initialization_is_validated_and_recorded` |
//! | Merged members erase in their enclosing declaration scopes. | pure data structure or algorithm | — | `tests/crates/vlie-extension-declarations-tests/tests/it/plugin_merge.rs::nested_merge_erasure_uses_imports_and_enclosing_type_parameters` |
//! | Inherited static annotation imports identify the declaring type. | port contract or isolated crate boundary | — | `tests/crates/vlie-extension-declarations-tests/tests/it/extension_model_name_scope.rs::a_plugin_matches_an_inherited_annotation_import_by_its_declaring_type` |
//! | The plugin prefilter invokes the host only for matching classes. | port contract or isolated crate boundary | — | `tests/crates/vlie-extension-declarations-tests/tests/it/java_extension_host_contract.rs::a_plugin_reads_only_the_classes_that_may_mention_its_annotations` |
//! | Merged methods respect Java header and body classifier scopes. | pure data structure or algorithm | REQ-1492 | `tests/crates/vlie-extension-declarations-tests/tests/it/plugin_merge.rs::nested_merge_erasure_respects_each_java_classifier_scope` |
//! | Generated nested classifiers participate in merge erasure. | pure data structure or algorithm | REQ-1492 | `tests/crates/vlie-extension-declarations-tests/tests/it/plugin_merge.rs::nested_merge_erasure_sees_generated_classifiers` |
//! | The raw declaration query reuses unrelated body edits and invalidates declaration changes. | incremental recomputation | — | `tests/crates/vlie-extension-declarations-tests/tests/it/extension_model_name_scope.rs::raw_declaration_query_reuses_body_edits_and_invalidates_changed_members` |

pub(crate) use vlie_declarations_kotlin::{source_alias_item, type_aliases};

mod api_declarations;
mod api_model;
pub mod extensions;
mod serialization;

pub use api_declarations::{alias_declaration, class_declaration, declared_member_declaration};

inventory::submit! {
    vlie_declaration_index::SourceDeclarationsPort {
        source_declarations: extensions::source_declarations,
    }
}
