// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Sandboxed StarlarkHost runtime with deterministic tick and heap
//! budgets (SPC-0330).
//!
//! The Starlark runtime for Vlie's extensions (ADR-0686, SPC-0330).
//!
//! An extension is a directory with a `vlie-extension.toml` manifest and the
//! `.star` files it names. Its processor plugin adds the members an
//! annotation processor generates, such as Lombok's getters. This crate
//! reads the manifest, loads the plugin, calls its `members(cls)` on one
//! class under a deterministic tick and heap budget, and checks what
//! it returns. An extension's script runs in `vlie-script`, on this crate's
//! manifest, [`args`], [`sandbox`] and [`values`].
//!
//! The crate knows neither Salsa nor the item tree: [`vlie_extension_abi`] is the
//! data model a plugin reads and writes, this crate converts it to and from
//! Starlark values, and `vlie-extension-declarations` converts the item tree to and from it.
//!
//! The extensions Vlie ships live in the repository's `extensions/`
//! directory and are compiled in; [`bundled`] loads each one once per
//! process.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | The compiled-in plugins load with their declared activation and registration. | a pure data structure or algorithm | REQ-1456 | `tests/it/starlark_plugins.rs::every_bundled_plugin_loads` |
//! | A host descriptor records the validated manifest and registration, hashes content, orders installed extensions, and preserves them after a failed load. | a pure data structure or algorithm | REQ-1456 | `tests/it/starlark_plugins.rs::host_descriptor_matches_loaded_manifest_and_registration` |
//! | A duplicated id cannot replace its first evaluator or execute its entry file. | a pure data structure or algorithm | — | `tests/it/starlark_plugins.rs::a_host_refuses_a_second_source_with_the_same_id` |
//! | The host distinguishes evaluation failures and missing extensions. | an error path that no source file can reach | REQ-1448 | `tests/it/starlark_plugins.rs::a_host_returns_typed_failures` |
//! | A manifest refuses names outside its ASCII alphabet or length. | configuration, project-model or command-line parsing | REQ-1456 | `tests/it/starlark_manifest.rs::manifest_checks_names_at_ascii_length_boundary` |
//! | Generated manifest ids round-trip and reject an invalid character at the start, middle, or end. | property over generated input | REQ-1456 | `tests/it/starlark_manifest.rs::generated_manifest_ids_round_trip_and_reject_single_character_mutations` |
//! | Entry files stay relative to the extension and have the `.star` suffix. | configuration, project-model or command-line parsing | REQ-1456 | `tests/it/starlark_manifest.rs::manifest_requires_relative_star_entries` |
//! | Configuration file names and import words obey their lexical and length limits. | configuration, project-model or command-line parsing | REQ-1456 | `tests/it/starlark_manifest.rs::manifest_checks_config_file_names_and_import_word_limits` |
//! | Configuration name and import word size limits count UTF-8 bytes. | configuration, project-model or command-line parsing | REQ-1456 | `tests/it/starlark_manifest.rs::config_name_and_import_limits_count_utf8_bytes` |
//! | Processor activation and library version ranges have independent typed validation. | configuration, project-model or command-line parsing | REQ-1456 | `tests/it/starlark_manifest.rs::manifest_checks_activation_and_library_coordinates_independently` |
//! | Manifest kind tables must occur exactly for the declared kinds. | configuration, project-model or command-line parsing | REQ-0796 | `tests/it/starlark_manifest.rs::manifest_checks_required_and_stray_tables` |
//! | Versions and script stability distinguish an offered API from an invalid range. | configuration, project-model or command-line parsing | REQ-0795 | `tests/it/starlark_manifest.rs::manifest_version_and_script_stability_errors_are_typed` |
//! | Every table rejects unknown fields, including argument declarations. | configuration, project-model or command-line parsing | REQ-1456 | `tests/it/starlark_manifest.rs::manifest_rejects_unknown_fields_at_each_table_depth` |
//! | The manifest reports typed errors for invalid argument names, types, defaults and descriptions. | configuration, project-model or command-line parsing | REQ-0789 | `tests/it/starlark_manifest.rs::script_manifest_rejects_each_argument_declaration_with_a_typed_error` |
//! | A transform declares relative glob or dotted-name preconditions. | configuration, project-model or command-line parsing | — | `tests/it/starlark_plugins.rs::transform_manifest_declares_file_preconditions` |
//! | Script and transform kinds may coexist under distinct names. | configuration, project-model or command-line parsing | REQ-0796 | `tests/it/starlark_plugins.rs::script_and_transform_share_a_manifest_with_distinct_names` |
//! | Invalid manifests are refused before their entry executes. | an error path that no source file can reach | REQ-1456 | `tests/it/starlark_plugins.rs::a_manifest_for_another_api_is_refused_before_its_code_runs` |
//! | Argument declaration names, documentation and defaults are checked. | configuration, project-model or command-line parsing | REQ-0789 | `tests/it/starlark_argument_schema.rs::a_declaration_checks_its_name_its_line_and_its_default` |
//! | The schema keeps one declaration per name, sorted, and fills defaults. | a pure data structure or algorithm | REQ-0789 | `tests/it/starlark_argument_schema.rs::schema_deduplicates_names_and_keeps_first_declaration_in_sorted_order` |
//! | Generated integers round-trip from text and JSON and through schema defaults. | property over generated input | REQ-0789 | `tests/it/starlark_argument_schema.rs::text_and_json_integer_property_and_schema_defaults_agree` |
//! | The signed 64-bit bounds and exact boolean spellings are checked. | configuration, project-model or command-line parsing | REQ-0789 | `tests/it/starlark_argument_schema.rs::integer_invocations_have_exact_signed_64_bit_limits` |
//! | Path and target arguments reject invalid lexical forms on both surfaces. | configuration, project-model or command-line parsing | REQ-0789 | `tests/it/starlark_argument_schema.rs::path_and_target_invocations_enforce_their_lexical_contracts` |
//! | A list preserves item order and rejects JSON arrays of mixed types. | configuration, project-model or command-line parsing | REQ-0789 | `tests/it/starlark_argument_schema.rs::list_arguments_preserve_empty_items_and_refuse_mixed_json_arrays` |
//! | Text and JSON invocation surfaces report missing, unknown, repeated and invalid arguments. | configuration, project-model or command-line parsing | REQ-0789 | `tests/it/starlark_argument_schema.rs::a_mismatch_is_refused_on_both_surfaces` |
//! | An extension exposes only the reviewed symbols and has no ambient capabilities. | a pure data structure or algorithm | REQ-8815 | `tests/it/starlark_plugin.rs::the_exposed_symbols_are_a_reviewed_documented_list` |
//! | A plugin cannot grant trust or start a sync. | an error path that no source file can reach | REQ-0756 | `tests/it/starlark_plugin.rs::starlark_host_api_exposes_no_trust_grant_or_sync_capability` |
//! | Evaluation meters allocation and comprehension iterations. | a pure data structure or algorithm | REQ-8813 | `tests/it/starlark_plugins.rs::a_comprehension_stops_at_the_heap_budget` |
//! | Repeated evaluations stop at the same tick budget. | a pure data structure or algorithm | REQ-8813 | `tests/it/starlark_plugins.rs::a_plugin_stops_at_its_tick_budget_the_same_way_each_run` |
//! | Cancellation takes precedence over budgets and concurrent calls remain deterministic. | concurrency or cancellation | REQ-8814 | `tests/it/starlark_plugins.rs::cancellation_precedes_zero_budget_and_concurrent_host_calls_are_deterministic` |
//! | Cancellation after the initial probe stops work inside the evaluator and at call completion. | concurrency or cancellation | REQ-8814 | `tests/it/starlark_plugins.rs::a_cancelled_call_is_not_a_plugin_failure` |
//! | The parser admits exactly the source size limit. | configuration, project-model or command-line parsing | REQ-8813 | `tests/it/starlark_rules.rs::parser_source_size_limit_accepts_exactly_the_public_limit` |
//! | The parser counts expression and block nesting before parsing and handles continued lines and lambdas. | configuration, project-model or command-line parsing | REQ-8813 | `tests/it/starlark_plugins.rs::line_continuations_and_deep_blocks_are_refused_before_parsing` |
//! | Generated comment and string contents do not contribute code token nesting. | property over generated input | REQ-8813 | `tests/it/starlark_rules.rs::generated_comments_and_quoted_tokens_do_not_add_expression_depth` |
//! | Registration checks each list and its elements, and a member callback is callable. | an error path that no source file can reach | REQ-1456 | `tests/it/starlark_plugins.rs::registration_validates_every_list_and_member_callable_before_calls` |
//! | Every ABI type variant survives input projection and return conversion. | property over generated input | REQ-0780 | `tests/it/starlark_plugins.rs::every_type_variant_round_trips_through_member_output` |
//! | Type conversion rejects malformed tags and fields while accepting legacy array forms. | an error path that no source file can reach | REQ-1432 | `tests/it/starlark_plugins.rs::type_conversion_rejects_bad_tags_and_legacy_array_defaults_are_preserved` |
//! | Kotlin class, property and method projections share the same type and receiver model as returned members and facts. | a pure data structure or algorithm | REQ-0780 | `tests/it/starlark_plugins.rs::kotlin_api_round_trip` |
//! | Invalid members are refused with the failing field in the message. | an error path that no source file can reach | REQ-1448 | `tests/it/starlark_plugins.rs::member_conversion_names_invalid_fields_in_every_member_shape` |
//! | Parameter, constructor, method, enum constant and nested type payloads retain nondefault fields. | a pure data structure or algorithm | — | `tests/it/starlark_plugins.rs::complete_member_payloads_preserve_non_default_options` |
//! | Kotlin property and object names admit ordinary Unicode identifiers and reject reserved or malformed ones. | a pure data structure or algorithm | — | `tests/it/starlark_plugins.rs::kotlin_identifier_validation_handles_underscores_and_unicode` |
//! | Constant conversion respects field type, integer width, floating-point limits and special values. | a pure data structure or algorithm | — | `tests/it/starlark_plugins.rs::constant_conversion_checks_every_numeric_boundary` |
//! | Constants require an exact primitive or the qualified non-generic string type. | a pure data structure or algorithm | — | `tests/it/starlark_plugins.rs::field_constants_require_the_exact_non_generic_string_or_primitive_type` |
//! | Annotation conversion preserves nested literals and rejects invalid element shapes. | a pure data structure or algorithm | REQ-1485 | `tests/it/starlark_plugins.rs::annotation_values_convert_nested_shapes_and_preserve_order` |
//! | Facts preserve all unsigned ABI slot values and reject overflow or wrong kinds. | a pure data structure or algorithm | — | `tests/it/starlark_plugins.rs::facts_round_trip_unsigned_slots_and_reject_out_of_range_slots` |
//! | Facts validate supertypes, declarations and report messages against their limits. | an error path that no source file can reach | REQ-1490 | `tests/it/starlark_plugins.rs::fact_conversion_accepts_non_nullable_types_and_report_message_limit` |
//! | Legacy modify values may omit modality and fact lists preserve explicitly supplied types. | a pure data structure or algorithm | REQ-1432 | `tests/it/starlark_plugins.rs::optional_fact_fields_preserve_legacy_forms_and_nonempty_lists` |
//! | The output depth limit admits the boundary and rejects its next level. | a pure data structure or algorithm | REQ-8813 | `tests/it/starlark_plugins.rs::conversion_depth_has_a_near_miss_at_the_exact_boundary` |
//! | Expanded result node and member limits count nested and shared-reference values. | a pure data structure or algorithm | REQ-8813 | `tests/it/starlark_plugins.rs::dag_amplification_and_nested_members_are_capped_in_conversion` |
//! | Expanded result node and member limits admit their exact boundaries. | a pure data structure or algorithm | REQ-8813 | `tests/it/starlark_plugins.rs::output_caps_admit_exact_item_and_node_boundaries` |
//! | Class projection enumerates each nested declaration field and configuration value. | a pure data structure or algorithm | REQ-1485 | `tests/it/values.rs::class_projection_lists_each_field_and_its_nested_values` |
//! | Every annotation value variant has its documented Starlark encoding. | a pure data structure or algorithm | REQ-1485 | `tests/it/values.rs::annotation_projection_handles_every_value_kind` |
//! | Top-level declarations distinguish unknown fields, inferred types, and explicit types. | a pure data structure or algorithm | REQ-0780 | `tests/it/values.rs::top_level_values_distinguish_inferred_types_and_unknown_fields` |
//! | Repository rule files evaluate in isolation and export sorted public names. | a pure data structure or algorithm | REQ-1433 | `tests/it/starlark_rules.rs::rule_module_exports_public_names_and_reports_syntax_errors` |
//! | Repository rule files obey the same source, tick, and heap limits as plugins. | an error path that no source file can reach | REQ-8813 | `tests/it/starlark_rules.rs::rule_file_respects_size_depth_and_budget_limits` |
//! | Repository rules expose only reviewed globals, with no plugin prelude or ambient capabilities. | a pure data structure or algorithm | REQ-1399 | `tests/it/starlark_rule.rs::rule_file_globals_expose_no_ambient_capabilities` |
//!
//! These tests exercise public runtime entry points with owned in-memory
//! declarations and source strings. Workspace discovery, filesystem
//! confinement, activation by the project model, declaration application
//! and script host semantics belong to their respective owner crates.
//! The bundled prelude is fixed source, so its load failure depends on a
//! broken built-in artifact and is guarded by the bundled-load tests.

pub mod args;
mod convert;
pub mod engine;
mod host;
pub mod manifest;
pub mod rules;
pub mod values;

use std::sync::OnceLock;

use vlie_extension_abi as api;

pub use engine::{Budget, Extension, LoadError};
pub use host::{ExtensionOrigin, ExtensionSource, StarlarkHost};
pub use manifest::{MANIFEST_FILE, Manifest, ManifestError, Stability};
pub use rules::{BUNDLED_RULES, BundledRuleSource, RuleModule};
pub use vlie_extension_abi::PluginFailure;

/// The sandbox a script's host evaluates in: the same parser bounds, dialect
/// and limits a plugin's evaluation has (REQ-0780).
pub mod sandbox {
    pub use crate::engine::{budget_failure, limit, parse};
}

/// One bundled extension's manifest and entry file.
#[derive(Copy, Clone, Debug)]
pub struct BundledSource {
    pub manifest: &'static str,
    pub entry: &'static str,
}

/// The bundled extensions' sources, in a fixed order.
pub const BUNDLED: &[BundledSource] = &[BundledSource {
    manifest: include_str!("../../../../extensions/lombok/vlie-extension.toml"),
    entry: include_str!("../../../../extensions/lombok/lombok.star"),
}];

/// The bundled scripts' sources, in a fixed order. They are apart from
/// [`BUNDLED`] because no analysis loads them.
pub const BUNDLED_SCRIPTS: &[BundledSource] = &[
    BundledSource {
        manifest: include_str!("../../../../extensions/deprecated-callers/vlie-extension.toml"),
        entry: include_str!("../../../../extensions/deprecated-callers/deprecated_callers.star"),
    },
    BundledSource {
        manifest: include_str!(
            "../../../../extensions/replace-deprecated-call/vlie-extension.toml"
        ),
        entry: include_str!(
            "../../../../extensions/replace-deprecated-call/replace_deprecated_call.star"
        ),
    },
];

/// Every bundled extension that loads, in [`BUNDLED`]'s order. One that
/// fails is left out and logged; this crate's tests load each, so a broken
/// bundled extension fails the build's tests rather than a user's run.
pub fn bundled() -> &'static [Extension] {
    static LOADED: OnceLock<Vec<Extension>> = OnceLock::new();
    LOADED.get_or_init(|| {
        BUNDLED
            .iter()
            .filter_map(
                |source| match Extension::from_files(source.manifest, source.entry) {
                    Ok(extension) => Some(extension),
                    Err(e) => {
                        tracing::error!("a bundled extension failed to load: {e}");
                        None
                    }
                },
            )
            .collect()
    })
}

/// The bundled extension named `name`.
pub fn bundled_named(name: &str) -> Option<&'static Extension> {
    bundled().iter().find(|e| e.name() == name)
}
