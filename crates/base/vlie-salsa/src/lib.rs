// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! VlieDatabase, Db trait, Salsa inputs, interned IDs, and AvailabilityLevel.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Reading an unset singleton handle records a dependency and re-runs once set or replaced. | incremental recomputation | REQ-0400 | `tests/crates/vlie-salsa-tests/tests/it/database.rs::a_query_follows_the_workspace_handle_it_read` |
//! | Every singleton handle starts unset and stores handles written through its setter. | incremental recomputation | REQ-0400 | `tests/crates/vlie-salsa-tests/tests/it/database.rs::singleton_handles_start_none_and_store_values` |
//! | A query that found a singleton unset runs again once it is set, whichever singleton it is. | incremental recomputation | REQ-0400 | `tests/crates/vlie-salsa-tests/tests/it/database.rs::a_query_follows_each_singleton_from_unset_to_set` |
//! | The file map is one through the `Db` trait and through the database. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/database.rs::the_file_map_is_one_through_the_trait_and_the_database` |
//! | Reapplying equal rename or extract-local options leaves cached queries verified without bumping the revision. | incremental recomputation | — | `tests/crates/vlie-salsa-tests/tests/it/database.rs::equal_rename_options_do_not_revalidate_queries` |
//! | `set_extension_host` writes `ActiveExtensions` at `HIGH` durability and skips equal writes. | incremental recomputation | REQ-1033 | `tests/crates/vlie-salsa-tests/tests/it/database.rs::set_extension_host_updates_at_high_durability_and_skips_equal_writes` |
//! | The extension host and the identities queries read change together in the database, its later clones and its rebuild. | incremental recomputation | REQ-1033 | `tests/crates/vlie-salsa-tests/tests/it/database.rs::the_extension_host_changes_with_the_identities_it_lists` |
//! | Stale lazy-load tracking is scoped to the current Salsa revision and `gc_sweep` preserves query results. | incremental recomputation | REQ-9897 | `tests/crates/vlie-salsa-tests/tests/it/database.rs::stale_load_is_scoped_to_current_revision_and_gc_sweep_preserves_results` |
//! | Availability level advances monotonically through all four levels and never regresses. | pure data structure or algorithm | REQ-9910 | `tests/crates/vlie-salsa-tests/tests/it/database.rs::set_availability_monotonic_rejects_regression` |
//! | A stored availability byte past the last level reads as full availability, with a warning. | pure data structure or algorithm | REQ-9910 | `tests/crates/vlie-salsa-tests/tests/it/database.rs::an_unknown_availability_byte_reads_as_full_availability` |
//! | Database clones share the live file map without duplicating registered handles. | concurrency or cancellation | REQ-8302 | `tests/crates/vlie-salsa-tests/tests/it/database.rs::clone_shares_files` |
//! | Raising the availability level neither waits for a snapshot nor cancels its query. | concurrency or cancellation | REQ-7920 | `tests/crates/vlie-salsa-tests/tests/it/database.rs::raising_availability_leaves_a_snapshot_running` |
//! | Database clones share availability updates immediately. | concurrency or cancellation | REQ-8302 | `tests/crates/vlie-salsa-tests/tests/it/database.rs::clone_shares_availability` |
//! | A library cache lease lasts as long as any handle on the database or its rebuild. | concurrency or cancellation | — | `tests/crates/vlie-salsa-tests/tests/it/database.rs::a_library_cache_lease_lasts_as_long_as_the_handles_that_read_it` |
//! | Self-referential queries with `cycle_initial` converge via fixpoint iteration without panicking. | incremental recomputation | REQ-7921 | `tests/crates/vlie-salsa-tests/tests/it/database.rs::cycle_recovery_converges_without_panic` |
//! | A writer cancels a concurrent worker snapshot and completes once the worker drops its handle. | concurrency or cancellation | REQ-1031 | `tests/crates/vlie-salsa-tests/tests/it/database.rs::writer_cancels_concurrent_snapshot_and_completes_once_dropped` |
//! | A rebuilt database answers queries identically to the original database. | incremental recomputation | — | `tests/crates/vlie-salsa-tests/tests/it/rebuild.rs::a_rebuilt_database_answers_as_the_original` |
//! | Rebuilding preserves each source file's recorded durability tier. | incremental recomputation | REQ-1033 | `tests/crates/vlie-salsa-tests/tests/it/rebuild.rs::a_rebuild_keeps_each_files_durability` |
//! | Rebuilding preserves the conservative minimum file durability after mixed-tier field writes. | incremental recomputation | REQ-1033 | `tests/crates/vlie-salsa-tests/tests/it/rebuild.rs::a_rebuild_preserves_mixed_tier_conservative_file_durability` |
//! | Rebuilding keeps the event callback installed on the target database. | incremental recomputation | — | `tests/crates/vlie-salsa-tests/tests/it/rebuild.rs::a_rebuild_keeps_the_event_callback_of_its_target` |
//! | Rebuilding copies every singleton handle, including `DiagnosticsConfig::baseline`. | incremental recomputation | — | `tests/crates/vlie-salsa-tests/tests/it/rebuild.rs::a_rebuild_copies_every_singleton_handle` |
//! | Rebuilt singleton inputs retain their `HIGH` and `MEDIUM` durability fast paths against `LOW` and `MEDIUM` writes. | incremental recomputation | REQ-1033 | `tests/crates/vlie-salsa-tests/tests/it/rebuild.rs::rebuilt_singleton_inputs_keep_durability_fast_path` |
//! | Rebuilding after a query failure preserves open editor overlay text and `LOW` durability. | error path that no source file can reach | — | `tests/crates/vlie-salsa-tests/tests/it/rebuild.rs::a_rebuild_after_query_failure_preserves_editor_text` |
//! | Database clones count as outstanding snapshots until dropped. | concurrency or cancellation | REQ-1031 | `tests/crates/vlie-salsa-tests/tests/it/rebuild.rs::clones_count_as_outstanding_snapshots` |
//! | A closure hook hears its database and the clones, and no draft or rebuild. | incremental recomputation | — | `tests/crates/vlie-salsa-tests/tests/it/drafts.rs::a_closure_hook_hears_one_database_and_its_clones` |
//! | Independent trial storages have independent query logs. | incremental recomputation | — | `tests/crates/vlie-salsa-tests/tests/it/drafts.rs::independent_drafts_have_independent_query_logs` |
//! | A rebuilt database retains its own event observer. | incremental recomputation | — | `tests/crates/vlie-salsa-tests/tests/it/drafts.rs::a_rebuilt_workspace_keeps_its_own_hook` |
//! | An edit of a draft runs again only the queries that read the file. | incremental recomputation | — | `tests/crates/vlie-salsa-tests/tests/it/drafts.rs::an_edit_of_a_draft_reruns_only_what_read_the_file` |
//! | A draft writes nothing to its workspace and holds no snapshot of it. | incremental recomputation | — | `tests/crates/vlie-salsa-tests/tests/it/drafts.rs::a_draft_leaves_its_workspace_as_it_was` |
//! | A draft stops with the call that took it, and with no other. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-salsa-tests/tests/it/drafts.rs::a_draft_belongs_to_the_call_that_takes_it` |
//! | Creating a held `FileId` updates its single `SourceFile` in place without minting a second handle. | incremental recomputation | REQ-1032 | `tests/crates/vlie-salsa-tests/tests/it/vfs_bridge.rs::create_of_a_held_file_updates_its_input_in_place` |
//! | Creating a held `FileId` clears stale `raw_undecodable` and `reparse_base` fields. | incremental recomputation | REQ-1032 | `tests/crates/vlie-salsa-tests/tests/it/vfs_bridge.rs::create_of_a_held_file_clears_undecodable_and_reparse_base` |
//! | Creating a held `FileId` at a higher durability restores the fast path across every field. | incremental recomputation | REQ-1033 | `tests/crates/vlie-salsa-tests/tests/it/vfs_bridge.rs::create_of_a_held_file_at_higher_durability_restores_fast_path` |
//! | Disk reloads retain the durability fast path for every field they write, including `shared`. | incremental recomputation | REQ-1033 | `tests/crates/vlie-salsa-tests/tests/it/vfs_bridge.rs::written_fields_keep_disk_durability_after_modify` |
//! | A durability-only raise restores the fast path for every field without changing equal lower-durability writes. | incremental recomputation | REQ-1033 | `tests/crates/vlie-salsa-tests/tests/it/vfs_bridge.rs::the_same_text_is_written_again_only_to_raise_its_durability` |
//! | Lowering `raw_undecodable` durability and raising it back restores the durability fast path. | incremental recomputation | REQ-1033 | `tests/crates/vlie-salsa-tests/tests/it/vfs_bridge.rs::lowering_undecodable_durability_then_raising_restores_fast_path` |
//! | Unrelated overlay edits keep saved-file memos on the durability fast path. | incremental recomputation | REQ-1033 | `tests/crates/vlie-salsa-tests/tests/it/vfs_bridge.rs::successive_overlay_modifications_keep_unrelated_disk_memos_on_the_fast_path` |
//! | Deletion clears the old input, reparse base, persisted reader, and shared handle before recreation registers a fresh input. | incremental recomputation | REQ-1097 | `tests/crates/vlie-salsa-tests/tests/it/vfs_bridge.rs::deletion_clears_the_old_handle_before_recreation` |
//! | `VfsChange::writes` reports true only when a change mutates database state. | incremental recomputation | — | `tests/crates/vlie-salsa-tests/tests/it/vfs_bridge.rs::a_change_writes_only_what_differs` |
//! | Shared artifacts last as long as the text they were made from. | incremental recomputation | REQ-1033 | `tests/crates/vlie-salsa-tests/tests/it/vfs_bridge.rs::shared_artifacts_last_as_long_as_the_text_they_were_made_from` |
//! | Only a change that carries text carries an undecodable record. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/vfs_bridge.rs::a_change_without_text_takes_no_undecodable_record` |
//! | After any sequence of changes each file holds what the last change to it gave. | incremental recomputation | REQ-1032 | `tests/crates/vlie-salsa-tests/tests/it/vfs_bridge.rs::a_sequence_of_changes_leaves_what_the_last_change_to_each_file_gave` |
//! | `VfsChange`'s `Debug` representation redacts source text to its byte length. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/vfs_bridge.rs::vfs_change_debug_redacts_source_text_to_length` |
//! | Entering an independent scheduler lane clears any inherited call cancellation. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-salsa-tests/tests/it/cancellation_scope_contract.rs::entering_an_independent_scheduler_lane_clears_the_call` |
//! | An interrupt that arrives after a call finished doesn't stop the next one. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-salsa-tests/tests/it/call_cancellation.rs::cancellation_is_local_and_late_interrupts_do_not_cancel_the_next_call` |
//! | A cancelled call interrupts all cloned and rebuilt handles without affecting unrelated databases. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-salsa-tests/tests/it/call_cancellation.rs::clones_and_rebuilt_databases_receive_only_their_calls_interrupt` |
//! | Attaching a database after cancellation interrupts it immediately, and `finish` clears registered tokens. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-salsa-tests/tests/it/call_cancellation.rs::attach_after_cancel_cancels_immediately_and_finish_clears_tokens` |
//! | Independent compilations declare their own files directly, and adding a refinement edge updates their declaration ownership. | incremental recomputation | REQ-2547 | `tests/crates/vlie-salsa-tests/tests/it/declaring.rs::skips_declaring_files_until_a_compilation_refines_another` |
//! | A file several source sets compile is declared in the least refined one. | pure data structure or algorithm | REQ-2547 | `tests/crates/vlie-salsa-tests/tests/it/declaring.rs::every_view_is_declared_in_the_least_refined_source_set` |
//! | Compilations that don't refine each other each declare a file they share. | pure data structure or algorithm | REQ-2547 | `tests/crates/vlie-salsa-tests/tests/it/declaring.rs::unrelated_compilations_of_one_file_each_declare_it` |
//! | Views that refine each other in a circle each declare the file. | pure data structure or algorithm | REQ-2547 | `tests/crates/vlie-salsa-tests/tests/it/declaring.rs::views_that_refine_each_other_in_a_circle_each_declare_the_file` |
//! | A view of two unrelated sets is declared by the first in workspace order. | pure data structure or algorithm | REQ-2547 | `tests/crates/vlie-salsa-tests/tests/it/declaring.rs::a_view_of_two_unrelated_sets_is_declared_by_the_first` |
//! | A file is shared only among the workspace's files of its path. | pure data structure or algorithm | REQ-2547 | `tests/crates/vlie-salsa-tests/tests/it/declaring.rs::a_file_is_shared_only_among_the_files_of_the_workspace` |
//! | A text edit leaves the views and declaring files memoized, and a move doesn't. | incremental recomputation | REQ-2547 | `tests/crates/vlie-salsa-tests/tests/it/declaring.rs::only_a_move_of_a_file_changes_what_views_it_has` |
//! | A type keeps one identity until its views stop refining the common set. | incremental recomputation | REQ-2547 | `tests/crates/vlie-salsa-tests/tests/it/declaring.rs::a_type_has_one_identity_until_its_views_stop_refining_the_common_set` |
//! | A compilation reads its own source path, then its build module's, and the default only when no build module owns it. | pure data structure or algorithm | REQ-9509 | `tests/crates/vlie-salsa-tests/tests/it/inputs.rs::a_compilation_of_no_build_module_reads_the_default_source_path` |
//! | A file of no compilation reads its module's source path. | pure data structure or algorithm | REQ-9509 | `tests/crates/vlie-salsa-tests/tests/it/compilations.rs::a_file_of_no_compilation_reads_its_modules_source_path` |
//! | The nearest owner that states options compiles a file: its compilation, its module, then the default. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/compilations.rs::a_file_compiles_with_the_options_of_its_nearest_owner` |
//! | A root-qualified module key reads as the model's own ID. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/compilations.rs::a_module_key_reads_as_the_models_own_id` |
//! | A processor path is known only when each entry of it is. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/compilations.rs::a_processor_path_is_known_only_when_each_entry_is` |
//! | A compact profile limits language level 8 and lower alone. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/compilations.rs::a_compact_profile_limits_language_level_8_and_lower` |
//! | A file without versions of its own has the workspace's. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/compilations.rs::a_file_without_an_override_has_the_default_versions` |
//! | Only a compilation the model marks compiles tests. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/compilations.rs::only_a_marked_compilation_compiles_tests` |
//! | A module is known by a file or by its stated dependencies. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/compilations.rs::a_module_is_known_by_a_file_or_by_its_dependencies` |
//! | A root holds only whole path segments below it. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/compilations.rs::a_root_holds_only_whole_path_segments_below_it` |
//! | An archive is identified by what its stubs depend on. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/compilations.rs::an_archive_is_identified_by_what_its_stubs_depend_on` |
//! | Observing a file's trace path adds no query dependency. | incremental recomputation | REQ-8875 | `tests/crates/vlie-salsa-tests/tests/it/inputs.rs::tracing_path_does_not_add_a_query_dependency` |
//! | Editing a `[[lint.overrides]]` entry re-executes only the checks of files whose matching settings changed. | incremental recomputation | REQ-6227 | `tests/crates/vlie-salsa-tests/tests/it/lint_scope.rs::an_override_edit_reruns_only_the_files_whose_bucket_changed` |
//! | A configuration judges a file by the settings of that file's path. | configuration, project-model or command-line parsing | REQ-6227 | `tests/crates/vlie-salsa-tests/tests/it/lint_scope.rs::a_configuration_judges_a_file_by_its_own_path_settings` |
//! | A level below the run's floor turns its check off, and the build isn't asked. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-salsa-tests/tests/it/lint_scope.rs::a_level_below_the_floor_turns_its_check_off` |
//! | A check over compilations follows the settings of every file in them. | configuration, project-model or command-line parsing | REQ-6227 | `tests/crates/vlie-salsa-tests/tests/it/lint_scope.rs::a_compilation_check_follows_the_buckets_of_its_files` |
//! | A check over compilations without files reads the folder of the first one's module. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-salsa-tests/tests/it/lint_scope.rs::compilations_without_files_read_their_modules_folder` |
//! | Changing one rule's parameters does not re-execute a query reading another rule's parameters. | incremental recomputation | — | `tests/crates/vlie-salsa-tests/tests/it/rule_params.rs::rule_params_accessor_reads_configured_value_and_isolates_invalidation` |
//! | A lazy source file skips disk I/O for hash-only queries and loads at most once across concurrent readers and rebuilds. | incremental recomputation | REQ-1160 | `tests/crates/vlie-salsa-tests/tests/it/text_source.rs::lazy_file_loads_once_across_concurrent_readers_and_skips_disk_for_hash_only_queries` |
//! | Replacing a lazy slot (`LazyText` hand-written `PartialEq`) or transitioning an equal-hash lazy file to loaded text invalidates dependent queries. | incremental recomputation | REQ-8304 | `tests/crates/vlie-salsa-tests/tests/it/text_source.rs::new_lazy_slot_and_equal_hash_lazy_to_loaded_replacement_invalidate_queries` |
//! | A lazy load hash mismatch or failure unwinds without caching and marks the revision stale. | error path that no source file can reach | REQ-8304 | `tests/crates/vlie-salsa-tests/tests/it/text_source.rs::hash_mismatch_and_failures_unwind_without_caching_and_mark_stale_load` |
//! | Cancellation during a lazy load leaves the source input consistent. | concurrency or cancellation | REQ-8304 | `tests/crates/vlie-salsa-tests/tests/it/text_source.rs::cancellation_during_lazy_load_leaves_input_consistent` |
//! | A reader that waited for another one's load takes its text. | concurrency or cancellation | REQ-8304 | `tests/crates/vlie-salsa-tests/tests/it/text_source.rs::a_reader_that_waited_for_a_load_takes_its_text` |
//! | A stopped call starts no load. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-salsa-tests/tests/it/text_source.rs::a_stopped_call_starts_no_load` |
//! | `SourceText` and `LazyText` constructors and `Debug` redact source content. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/text_source.rs::source_text_and_lazy_text_constructors_and_debug_redact_content` |
//! | A lazy handle equals its clones alone. | pure data structure or algorithm | REQ-8304 | `tests/crates/vlie-salsa-tests/tests/it/text_source.rs::a_lazy_handle_equals_its_clones_alone` |
//! | Hand-written `PartialEq` proxies on `Persisted` and `SharedContent` compare every key field plus pointer identity and guard corrupt/unknown inputs. | pure data structure or algorithm | REQ-8307 | `tests/crates/vlie-salsa-tests/tests/it/inputs.rs::persisted_and_shared_content_equality_and_guards` |
//! | The `Debug` form of a shared or persisted handle names its key alone. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/inputs.rs::a_handles_debug_form_names_its_key_alone` |
//! | Generated-source checks follow `[lint].generated` while fixed errors always run. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-salsa-tests/tests/it/inputs.rs::generated_files_run_configurable_checks_only_when_the_setting_is_on` |
//! | Conventional generated directories are matched only below the workspace root. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-salsa-tests/tests/it/inputs.rs::generated_directories_are_matched_below_the_workspace_root` |
//! | `enable_all` turns every configurable check on over a restrictive configuration. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-salsa-tests/tests/it/inputs.rs::enable_all_turns_every_configurable_check_on_over_a_restrictive_config` |
//! | `ClassOutputDirectory`, `is_test_source`, `is_source_path_file`, `compact_profile_of`, `CompilerOptions`, `JarEntry`, and placement inputs answer per compilation. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-salsa-tests/tests/it/inputs.rs::class_output_directory_and_helper_queries` |
//! | A configured level decides before the build's options and the check's own default, and nothing turns a compiler error off. | configuration, project-model or command-line parsing | REQ-3915 | `tests/crates/vlie-salsa-tests/tests/it/diagnostic_policy_contract.rs::check_enabled_asks_the_configuration_before_the_build` |
//! | Doclint package selection respects configuration precedence and compiler flags, resolving the declared package only when needed. | configuration, project-model or command-line parsing | REQ-1293 | `tests/crates/vlie-salsa-tests/tests/it/diagnostic_policy_contract.rs::doclint_package_gate_respects_configuration_and_compiler_precedence` |
//! | Each kotlinc warning option switches only the warnings kotlinc reports under it. | configuration, project-model or command-line parsing | REQ-3915 | `tests/crates/vlie-salsa-tests/tests/it/diagnostic_policy_contract.rs::kotlinc_options_switch_only_the_warnings_kotlinc_reports` |
//! | Each Java warning runs under the option javac reports it under, and `-nowarn` leaves the mandatory ones. | configuration, project-model or command-line parsing | REQ-3915 | `tests/crates/vlie-salsa-tests/tests/it/diagnostic_policy_contract.rs::a_java_check_follows_the_option_javac_reports_it_under` |
//! | A category's level leaves a code that is off by default off. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-salsa-tests/tests/it/diagnostic_policy_contract.rs::a_configured_state_leaves_a_default_off_code_to_its_default` |
//! | `compilation_level` and `check_enabled` follow javac `-Xlint`/`-nowarn` and kotlinc `-Wextra` flags. | configuration, project-model or command-line parsing | REQ-3915 | `tests/crates/vlie-salsa-tests/tests/it/database_queries.rs::compilation_level_and_check_enabled_follow_compiler_flags` |
//! | `javac_reads_class_file` distinguishes bytecode and cross-compilation sources from same-compilation sources. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/database_queries.rs::javac_reads_class_file_distinguishes_bytecode_same_and_cross_compilation` |
//! | `memo_usage` reports Salsa memo, byte, and struct counts across queries. | pure data structure or algorithm | REQ-3914 | `tests/crates/vlie-salsa-tests/tests/it/database_queries.rs::memo_usage_counts_salsa_structs_and_memos` |
//! | Folder diagnostic configuration picks the deepest matching workspace folder, ignores empty roots, and falls back to the first. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-salsa-tests/tests/it/database_queries.rs::folder_config_selection_picks_deepest_folder_and_falls_back_to_first` |
//! | `diagnostic_level`, `resolve_target_versions`, `source_origin` and `is_generated_path` follow a file's own versions, options and path. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-salsa-tests/tests/it/diagnostic_policy_contract.rs::a_files_versions_and_options_decide_its_levels` |
//! | `FqName::display` omits a leading dot for the default package. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/core_types.rs::fq_name_display_omits_leading_dot_for_default_package` |
//! | `FqName` handles heap-allocated long segments and `DeclOrigin` distinguishes every variant. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/core_types.rs::fq_name_handles_long_segments_and_decl_origin_distinguishes_variants` |
//! | Interned handles (`Name`, `InternedPath`, `JarId`, `TypeId`) deduplicate by identity and release/source-set keys. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/interned.rs::interned_handles_deduplicate_by_identity` |
//! | Every well-known type and annotation name maps back to its variant uniquely. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/well_known.rs::every_well_known_name_maps_back_to_its_variant` |
//! | `FqName` and `TypeId` match well-known types and annotations across package and nested paths. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/well_known.rs::fq_name_and_type_id_match_well_known_types_and_annotations` |
//! | Observational slow-parse timings are shared across clones, preserved across rebuilds, and cleared on file removal. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/parse_observation_contract.rs::parse_observations_records_slow_parses_and_survives_fast_reparse` |
//! | `DeclOrigin::in_declaring_file` rewrites every source-bearing origin variant to its declaring file. | pure data structure or algorithm | REQ-2547 | `tests/crates/vlie-salsa-tests/tests/it/declaring.rs::decl_origin_in_declaring_file_rewrites_every_source_variant` |
//! | KMP refinement ancestors are transitive and exclude non-refining compilations. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/refinement.rs::ancestors_are_transitive_and_plain_compilations_stay_out` |
//! | A reader is covered by the shared source sets compiled for all of its targets. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/refinement.rs::a_reader_is_covered_by_the_shared_sets_compiled_for_all_its_targets` |
//! | A target reads its counterpart by name, then platform, then any other JVM one. | pure data structure or algorithm | REQ-2547 | `tests/crates/vlie-salsa-tests/tests/it/refinement.rs::a_target_reads_its_closest_counterpart` |
//! | An edge to an undescribed source set counts, and one from a set to itself doesn't. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/refinement.rs::an_edge_to_an_undescribed_set_counts_and_one_to_itself_does_not` |
//! | Cyclic `kmp_depends_on` edges terminate without hanging and empty graphs stay empty. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-salsa-tests/tests/it/refinement.rs::cyclic_kmp_depends_on_terminates_and_empty_graph_stays_empty` |
//! | Rule parameter lookup selects the configuration of the file's owning workspace folder. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-salsa-tests/tests/it/rule_params.rs::rule_params_accessor_respects_workspace_folder_selection` |
//! | A rule without parameters, and any rule before a configuration, reads empty ones. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-salsa-tests/tests/it/rule_params.rs::a_rule_without_parameters_reads_empty_ones` |
//! | Kotlinc array options normalize empty comma items, honor `-Xjsr305-annotations`, and reject missing or invalid `-Xexplicit-api` operands. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-salsa-tests/tests/it/kotlinc_options.rs::empty_comma_items_jsr305_aliases_and_explicit_api_operands_are_handled` |
//! | Kotlinc `-Wextra` enables extra warnings while `-nowarn` suppresses warnings. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-salsa-tests/tests/it/kotlinc_options.rs::wextra_turns_on_extra_warnings` |
//! | Kotlin Java-nullability settings are read once per file, and again only when the compiler's options change. | incremental recomputation | — | `tests/crates/vlie-salsa-tests/tests/it/kotlinc_options.rs::java_nullability_settings_are_read_once_per_file_and_change_of_options` |
//! | A compiler plugin's annotations come only from the options under its exact id. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-salsa-tests/tests/it/kotlinc_options.rs::plugin_annotations_come_only_from_the_plugin_kotlinc_loads` |
//! | `can_read_internal` follows friend archives and KMP refinements without transitivity. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-salsa-tests/tests/it/kotlinc_options.rs::can_read_internal_follows_friends_and_refinement_without_transitivity` |
//! | A compilation reads the internals its table grants, and only its own without one. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/kotlinc_options.rs::a_compilation_reads_the_internals_its_table_grants` |
//! | The build module decides whose internals a file without a compilation reads. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/kotlinc_options.rs::internals_of_a_file_without_a_compilation_follow_the_build_module` |
//! | A file the database holds no text for reads its compilation's settings. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/kotlinc_options.rs::a_file_without_text_reads_its_compilations_settings` |
//! | The Kotlin API version defaults to the language version and follows its option. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-salsa-tests/tests/it/kotlinc_options.rs::kotlin_api_version_defaults_to_language_version_and_tracks_overrides` |
//! | Kotlinc target-platform and remaining option flags parse into structured fields. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-salsa-tests/tests/it/kotlinc_options.rs::target_platform_and_remaining_kotlinc_flags_are_parsed` |
//! | Every specification names only the four `AvailabilityLevel` variants in rising order. | pure data structure or algorithm | REQ-9891 | `tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs::specifications_name_only_the_four_levels` |
//! | An input is found at any depth and with any attribute arguments, and one with no assertion is reported. | pure data structure or algorithm | REQ-1044 | `tests/crates/vlie-salsa-tests/tests/it/input_handle_guard.rs::an_input_with_no_assertion_is_reported` |
//! | Every `#[salsa::input]` handle is asserted `Send` and `Sync`. | pure data structure or algorithm | REQ-1044 | `tests/crates/vlie-salsa-tests/tests/it/input_handle_guard.rs::every_input_handle_is_asserted_send_and_sync` |
//! | A hand-written `PartialEq` is found however its header is written, and a bound or another type's comparison is not. | pure data structure or algorithm | REQ-1038 | `tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs::a_hand_written_partial_eq_is_found_however_its_header_is_written` |
//! | Every hand-written `impl PartialEq` across the workspace is listed in `REVIEWED` with no stale entries. | pure data structure or algorithm | REQ-1038 | `tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs::hand_written_partial_eq_impls_are_reviewed` |
//! | Every `SalsaValue` opt-out carries a standalone `// SAFETY:` blocker comment. | pure data structure or algorithm | REQ-1040 | `tests/crates/vlie-salsa-tests/tests/it/salsa_value_guard.rs::every_salsa_value_opt_out_names_its_blocker` |
//! | `vlie-core` and `vlie-diagnostics` stay free of `salsa`. | pure data structure or algorithm | — | `tests/crates/vlie-salsa-tests/tests/it/salsa_value_guard.rs::vlie_core_and_diagnostics_do_not_depend_on_salsa` |
//!
//! The table leaves out the tests that hold a smaller case of a rule it
//! names. The `Send`, `Sync` and `Clone` bounds of the database and its
//! inputs are constant assertions, so the compiler checks them. The parsing
//! of compiler arguments and the matching of a baseline belong to
//! `vlie-compiler-options` and `vlie-diagnostics`, whose tables hold their
//! tests.

use std::path::Path;

use smol_str::SmolStr;
use vlie_diagnostics::SourceOrigin;

mod cancellation;
mod core_types;
mod db;
mod draft;
pub use cancellation::CallCancellation;
mod declaring;
mod inputs;
mod interned;
mod kotlinc_options;
mod lint_scope;
mod parse_observations;
mod refinement;
mod rule_params;
pub use kotlinc_options::{
    KotlinPluginConfig, KotlincOptions, can_read_internal, can_read_internal_from,
    java_nullability_settings_of, kotlin_api_version, kotlinc_options_of,
    sam_with_receiver_annotations_of, target_platform_of,
};
pub use vlie_compiler_options::{
    AddExports, DiagsForm, HiddenOptions, JavacOptions, JavacPlugin, LintOptions, PathProbe,
    Profile, is_java_name,
};
pub use vlie_core::TargetPlatform;
mod text_source;
mod vfs_bridge;
mod well_known;

pub use core_types::{
    Annotated, BodyOwner, DeclOrigin, FqName, InnerClass, InnerMember, InnerStep, SchemaLocation,
};
pub use db::VlieDatabase;
pub use declaring::{declaring_file, physical_views, same_declaring_file};
pub use draft::AnalysisDraft;
pub use inputs::{
    ClassOutputDirectory, ClasspathCompleteness, ClasspathInput, Compilation, CompilationId,
    CompilerOptions, CompletionStats, DefaultBuild, DiagnosticsConfig, ExtensionConfigFile,
    ExtensionConfigFiles, ExternalDiagnostic, ExternalDiagnostics, ExternalPosition,
    FileCompilations, GeneratedClassFile, JarEntry, LanguageVersions, MavenCoordinates,
    ModuleAssignments, ModulePlacement, ModulePlacements, OptionsOwner, PatchArchive, Persisted,
    PersistedReader, PlatformArchive, Producer, ReparseBase, SharedArtifacts, SharedContent,
    SourceFile, SourcePaths, TokenCacheSnapshot, UsageCounts, Workspace,
};
pub use inputs::{compact_profile_of, is_source_path_file, is_test_source, javac_options_of};
pub use interned::{InternedPath, JarId, Name, TypeId};
pub use lint_scope::{CheckedFiles, FileDiagnosticsConfig};
pub use parse_observations::FullParseObservations;
pub use refinement::Refinement;
pub use rule_params::{RuleParams, rule_params, rule_params_for_code};
pub use salsa::{Cancelled, Durability};
pub use text_source::{LazyText, LazyTextError, SourceText, TextLoad, TextLoader};
pub use vfs_bridge::{VfsChange, apply_vfs_changes};
pub use vlie_core::{ContentHash, FileId, JvmString, Language};
pub use vlie_diagnostics::{Baseline, Category, FileBaseline, RuleParamValue, Severity};
pub use vlie_extension_abi::{ActiveExtensions, ExtensionHost};
pub use vlie_runtime::alloc_stats;
pub use well_known::{WellKnownAnnotation, WellKnownType};

/// Database trait for the Vlie platform.
///
/// Extends [`salsa::Database`] with the file map and the input singletons.
/// Every tracked function in the workspace takes `db: &dyn Db`, so whatever
/// this trait offers can become part of a memoized result. The availability
/// level is no Salsa input, and a query that read it would keep an answer
/// that a later level makes wrong. It is therefore a method of
/// [`VlieDatabase`] alone, and a query can't reach it:
///
/// ```compile_fail,E0599
/// fn level(db: &dyn vlie_salsa::Db) -> vlie_salsa::AvailabilityLevel {
///     db.availability()
/// }
/// ```
///
/// An entry point outside Salsa takes the concrete database and reads it:
///
/// ```
/// fn level(db: &vlie_salsa::VlieDatabase) -> vlie_salsa::AvailabilityLevel {
///     db.availability()
/// }
/// ```
#[salsa::db]
pub trait Db: salsa::Database {
    /// Whether a finite call using this handle has been stopped.
    fn call_cancelled(&self) -> bool;
    /// Record that a lazy source-text load detected a stale hash or load
    /// failure in the current Salsa revision, so concurrent blocked workers
    /// classify a resulting `PropagatedPanic` as cancellation.
    fn mark_stale_load(&self);
    /// Whether a lazy source-text load marked the current Salsa revision stale.
    fn has_stale_load(&self) -> bool;
    /// Look up the Salsa input for the given file ID.
    fn lookup_file(&self, id: FileId) -> Option<SourceFile>;
    /// Observational full-parse timings, shared outside Salsa across snapshots.
    fn full_parse_observations(&self) -> &FullParseObservations;
    /// Register or update a file handle in the database's file map.
    fn insert_file(&mut self, id: FileId, file: SourceFile);
    /// The conservative minimum durability recorded across `id`'s fields, or
    /// `None` for a file the database doesn't hold.
    fn file_durability(&self, id: FileId) -> Option<salsa::Durability>;
    /// Record the conservative minimum `durability` across `id`'s fields,
    /// which VFS durability raises compare against and a rebuild of the
    /// database gives the file again (ADR-0871).
    fn set_file_durability(&mut self, id: FileId, durability: salsa::Durability);
    /// Remove a file handle from the database's file map.
    fn remove_file(&mut self, id: &FileId);
    /// Returns the workspace input singleton, if one has been set.
    fn workspace(&self) -> Option<Workspace>;
    /// Store or replace the workspace input singleton.
    fn set_workspace(&mut self, w: Workspace);
    /// Returns the per-file target-version overrides input, if one has been set.
    ///
    /// Until set, all files resolve to [`vlie_core::TargetVersions::default`]
    /// (latest/latest) — see `project/specs/SPC-0180-target-language-versions.md`.
    fn language_versions(&self) -> Option<LanguageVersions>;
    /// Options for a workspace rename.
    fn rename_options(&self) -> vlie_core::config_defaults::RenameOptions;
    /// Options for extract local variable.
    fn extract_local_options(&self) -> vlie_core::config_defaults::ExtractLocalOptions;
    /// Returns the classpath input singleton (JDK + dependency JARs), if set.
    fn classpath(&self) -> Option<ClasspathInput>;
    /// Returns the per-file module-identity input singleton, if one has been set.
    ///
    /// `vlie_workspace::bootstrap_workspace` sets it from the synced or
    /// convention modules, and gold fixtures from their `// MODULE:` lines.
    fn module_assignments(&self) -> Option<ModuleAssignments>;
    /// Returns the per-file compilation input singleton, if one has been set.
    /// Unset means every file has an unknown compilation (ADR-0437).
    fn file_compilations(&self) -> Option<FileCompilations>;
    /// Returns the usage-counts input singleton, if a collection has set
    /// one. Unset means completion ranks with no usage statistics.
    fn completion_stats(&self) -> Option<CompletionStats>;
    /// Returns the per-file classpath-completeness input singleton, if one has
    /// been set. Unset means every file is treated as classpath-complete.
    fn classpath_completeness(&self) -> Option<ClasspathCompleteness>;
    /// Returns the default-build input singleton, if one has been set. Unset
    /// means the default build compiles every file.
    fn default_build(&self) -> Option<DefaultBuild>;
    /// Returns the module-placements input singleton, if one has been set.
    /// Unset means no file is compiled with a module source path or patched
    /// into a module.
    fn module_placements(&self) -> Option<ModulePlacements>;
    /// Returns the source-paths input singleton, if one has been set. Unset
    /// means no file compiles with a source path (ADR-0570).
    fn source_paths(&self) -> Option<SourcePaths>;
    /// Returns the compiler-options input singleton, if one has been set.
    /// Unset means every file compiles with javac's default options.
    fn compiler_options(&self) -> Option<CompilerOptions>;
    /// Returns the outside diagnostics input singleton, if one has been set
    /// (ADR-0592). Unset means no outside producer has reported.
    fn external_diagnostics(&self) -> Option<ExternalDiagnostics>;
    /// Ordered folder configurations; an empty list uses the unconfigured levels.
    fn diagnostics_configs(&self) -> &[(SmolStr, DiagnosticsConfig)];
    /// The structural extension identities and activation configuration.
    fn active_extensions(&self) -> &ActiveExtensions;
    /// The immutable runtime host paired with the structural input.
    fn extension_host(&self) -> &dyn ExtensionHost;
    /// Returns the extensions' configuration files input, if one has been
    /// set (ADR-0687). Unset means no configuration file applies.
    fn extension_config_files(&self) -> Option<ExtensionConfigFiles>;
    /// Retain or replace an opaque library-cache lease alongside this database
    /// and its snapshots until dropped.
    fn set_library_cache_lease(
        &mut self,
        lease: Option<std::sync::Arc<dyn std::any::Any + Send + Sync>>,
    );
}

/// Whether the check that reports `kind` runs on `file`.
///
/// A stage asks this before it runs a configurable check, so a check that
/// is off costs nothing (REQ-3915). A check that can't be turned off returns
/// `true` without reading anything, so it records no dependency. A
/// configurable one reads the configuration, and a javac lint warning also
/// the options of `file`'s compilation, and a kotlinc `-Wextra` warning its
/// kotlinc arguments, inside the calling query, which is
/// what makes a change to either re-run exactly the queries whose checks it
/// switches. Whether a check can be turned off follows `kind`'s level in
/// `file` ([`diagnostic_level`]), which only a descriptor whose level depends
/// on a language feature reads from `file`'s versions.
///
/// The settings `.vlie.toml` gives `file` by path decide first: a file
/// `[lint].exclude` selects runs no configurable check, and a matching
/// `[[lint.overrides]]` entry outranks every project setting.
///
/// The project configuration decides next: a `[lint.rules]` entry decides its code
/// whatever the build says, a level turning it on and `"off"` turning it off;
/// a category the configuration turns off then turns off its remaining codes;
/// then `[lint.groups]` applies by specificity (language-scoped or `xlint:` >
/// tier > broad, with more severe winning on same-tier overlap and `"off"`
/// losing to any level), where a winning level turns on its members and `"off"`
/// turns them off regardless of build flags. Otherwise a
/// javac lint warning is on where javac's `Lint` for the compilation enables
/// its category, built from the compilation's `-Xlint` options, its release
/// and its preview setting as javac builds it; a warning javac reports only
/// under a hidden `-XD` option is on where the compilation passes that
/// option; a doclint diagnostic is on where the compilation's `-Xdoclint`
/// options enable its group for every access level; and a warning that isn't
/// mandatory is off under `-nowarn`.
///
/// This entry point serves package-independent checks. For a doclint group,
/// compiler package selectors require package context and an unavailable
/// package cannot establish inclusion. Generic source-stage dispatch and
/// delivery use [`check_enabled_in_package`] with the source's declared package.
pub fn check_enabled(db: &dyn Db, file: FileId, kind: vlie_diagnostics::DiagnosticKind) -> bool {
    check_enabled_by_package(db, file, kind, || None::<&str>)
}

/// The per-file decision using the declared Java package, including the
/// empty string for the unnamed package. The package is read only when
/// compiler doclint selectors decide inclusion after configuration, source
/// origin, and the compiler's other options have been considered.
pub fn check_enabled_in_package<P: AsRef<str>>(
    db: &dyn Db,
    file: FileId,
    kind: vlie_diagnostics::DiagnosticKind,
    package: impl FnOnce() -> P,
) -> bool {
    check_enabled_by_package(db, file, kind, || Some(package()))
}

fn check_enabled_by_package<P: AsRef<str>>(
    db: &dyn Db,
    file: FileId,
    kind: vlie_diagnostics::DiagnosticKind,
    package: impl FnOnce() -> Option<P>,
) -> bool {
    let base = diagnostic_level(db, file, kind);
    if !kind.configurable_at(base) {
        return true;
    }
    // Each is read only where it decides, so a check depends on no more.
    let origin = || source_origin(db, file);
    let lint_on = || {
        lint_on(
            kind,
            base,
            |options, group| options.enables_for_file(group, package),
            || kotlinc_options_of(db, file),
            || {
                (
                    javac_options_of(db, file),
                    resolve_target_versions(db, file),
                )
            },
        )
    };
    match diagnostics_config_for_file(db, file) {
        Some(config) => config.runs(db, kind, base, origin, lint_on),
        None => origin().unconfigured_level(kind, base).is_some() && lint_on(),
    }
}

/// Whether the build's compiler options, or `kind`'s own default where they
/// say nothing, turn `kind`'s check on. `base` is its level before any
/// configuration.
fn lint_on<K, J>(
    kind: vlie_diagnostics::DiagnosticKind,
    base: vlie_diagnostics::Severity,
    doclint_on: impl FnOnce(&vlie_compiler_options::DoclintOptions, &str) -> bool,
    kotlinc: impl FnOnce() -> Option<K>,
    javac: impl FnOnce() -> (J, vlie_core::TargetVersions),
) -> bool
where
    K: std::ops::Deref<Target = KotlincOptions>,
    J: std::ops::Deref<Target = JavacOptions>,
{
    if kind.kotlinc_extra_warning() {
        return kotlinc().is_some_and(|options| options.extra_warnings);
    }
    if kind.kotlinc_experimental_checker() {
        return kotlinc().is_some_and(|options| options.experimental_checkers);
    }
    if kind.javac_lint().is_none() {
        if matches!(
            kind.counterpart(),
            vlie_diagnostics::Counterpart::Kotlinc(_)
        ) && base == vlie_diagnostics::Severity::Warning
            && kotlinc().is_some_and(|options| options.nowarn)
        {
            return false;
        }
        return kind.enabled_by_default();
    }
    let (javac, versions) = javac();
    javac_lint_on(kind, &javac, &versions, doclint_on)
}

/// What `config` makes of `kind` in a written file that no path glob selects,
/// of a build that passes no compiler option, at `versions`: its level, `None`
/// where its check doesn't run, and the tier that decided it. A code off by
/// default that no setting turns on is decided by
/// [`vlie_diagnostics::DecidingTier::Default`], whatever tier gave it a level.
pub fn configured_state(
    db: &dyn Db,
    config: DiagnosticsConfig,
    kind: vlie_diagnostics::DiagnosticKind,
    versions: &vlie_core::TargetVersions,
) -> vlie_diagnostics::SeverityDecision {
    let base = kind.level(|feature| versions.kotlin_feature_enabled(feature));
    let config = config.project_wide();
    let mut decision = config.decide(db, kind, base, SourceOrigin::Written);
    let runs = !kind.configurable_at(base)
        || config.runs(db, kind, base, SourceOrigin::default, || {
            lint_on(
                kind,
                base,
                vlie_compiler_options::DoclintOptions::enables_at_all_access_levels,
                || None::<&KotlincOptions>,
                || (Box::new(JavacOptions::default()), *versions),
            )
        });
    if !runs && decision.level.is_some() {
        decision = vlie_diagnostics::SeverityDecision {
            level: None,
            tier: vlie_diagnostics::DecidingTier::Default,
        };
    }
    decision
}

/// Whether a person wrote `file` or the build generated it ([`is_generated`]).
///
/// Only a configurable check asks, so a check that can't be turned off reads
/// nothing and records no dependency on the file's provenance.
pub fn source_origin(db: &dyn Db, file: FileId) -> SourceOrigin {
    if db
        .lookup_file(file)
        .is_some_and(|source| is_generated(db, source))
    {
        SourceOrigin::Generated
    } else {
        SourceOrigin::Written
    }
}

/// Whether the build generates `source`: it lies under a source root the
/// project model declares generated, or under a conventional generated-source
/// directory (`target/generated-sources/`, `build/generated/`, ...) below the
/// workspace root. A workspace checked out under such a directory is not
/// generated for that.
///
/// Generated source is indexed and its compilation errors are reported; its
/// configurable diagnostics run only where `[lint].generated` is on.
pub fn is_generated(db: &dyn Db, source: SourceFile) -> bool {
    generated_source(db, source)
}

#[salsa::tracked(returns(copy))]
fn generated_source(db: &dyn Db, source: SourceFile) -> bool {
    is_generated_path(db, source.path(db))
}

/// Whether the build generates the file at `path`, as [`is_generated`]
/// decides it for a workspace file: `path` need not name one, so a file
/// about to be created is judged by the same rule as one that exists.
pub fn is_generated_path(db: &dyn Db, path: &str) -> bool {
    let Some(ma) = db.module_assignments() else {
        return vlie_core::is_generated_source_path(path);
    };
    ma.is_declared_generated_path(db, path)
        || vlie_core::is_generated_source_path(ma.below_workspace_root(db, path))
}

/// The level `kind` has in `file` before any configuration: the level its
/// descriptor's rule gives for `file`'s Kotlin language features (REQ-3418).
/// A descriptor with a fixed level reads nothing, so asking records no
/// dependency; one whose level depends on a feature reads `file`'s versions.
pub fn diagnostic_level(
    db: &dyn Db,
    file: FileId,
    kind: vlie_diagnostics::DiagnosticKind,
) -> vlie_diagnostics::Severity {
    match kind.level_rule() {
        vlie_diagnostics::LevelRule::Fixed(level) => level,
        rule @ vlie_diagnostics::LevelRule::Gated { .. } => {
            let versions = resolve_target_versions(db, file);
            rule.resolve(|feature| versions.kotlin_feature_enabled(feature))
        }
    }
}

/// The deepest configured workspace folder containing `path`, using workspace
/// order to break ties and the first configuration for outside files.
pub fn diagnostics_config_for_path(db: &dyn Db, path: &Path) -> Option<DiagnosticsConfig> {
    diagnostics_config_for_logical_path(db, &vlie_core::logical_path(path))
}

/// Match the same slash-separated paths that the VFS stores on source inputs,
/// including Windows verbatim paths whose native separators differ.
fn diagnostics_config_index_for_logical_path(db: &dyn Db, path: &str) -> Option<usize> {
    let configs = db.diagnostics_configs();
    configs
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, (root, _))| {
            !root.is_empty() && vlie_core::below_logical_root(path, root).is_some()
        })
        .max_by_key(|(_, (root, _))| root.len())
        .map(|(index, _)| index)
        .or_else(|| (!configs.is_empty()).then_some(0))
}

fn diagnostics_config_for_logical_path(db: &dyn Db, path: &str) -> Option<DiagnosticsConfig> {
    let index = diagnostics_config_index_for_logical_path(db, path)?;
    db.diagnostics_configs()
        .get(index)
        .map(|(_, config)| *config)
}

/// The diagnostic configuration of a source file, including its compilation
/// views, with the settings the configuration gives the file by path.
pub fn diagnostics_config_for_file(db: &dyn Db, file: FileId) -> Option<FileDiagnosticsConfig> {
    db.lookup_file(file).map_or_else(
        || {
            let (_, config) = db.diagnostics_configs().first()?;
            Some(config.project_wide())
        },
        |source| source_diagnostics_config(db, source),
    )
}

#[salsa::tracked(returns(copy))]
pub(crate) fn source_diagnostics_config_index(db: &dyn Db, source: SourceFile) -> Option<usize> {
    let configs = db.diagnostics_configs();
    if configs.len() <= 1 {
        return (!configs.is_empty()).then_some(0);
    }
    diagnostics_config_index_for_logical_path(db, source.path(db))
}

/// Matches the configuration's path globs against `source` once, for every
/// check of the file, and keeps its value when an edit to them leaves the
/// file's settings as they were.
#[salsa::tracked(returns(clone))]
fn source_diagnostics_config(db: &dyn Db, source: SourceFile) -> Option<FileDiagnosticsConfig> {
    let index = source_diagnostics_config_index(db, source)?;
    let (_, config) = db.diagnostics_configs().get(index)?;
    Some(config.at_path(db, source.path(db)))
}

/// The level the check that reports `kind` runs at in compilations of `files`
/// whose javac options are `javac` and whose versions are `versions`, which
/// is the level its findings are reported at: the most severe one it has in a
/// file that [`check_enabled`] would run it in, whatever generates the file.
/// `None` where it runs in none, so the check is skipped.
pub fn compilation_level(
    db: &dyn Db,
    files: CheckedFiles<'_>,
    kind: vlie_diagnostics::DiagnosticKind,
    javac: &JavacOptions,
    versions: &vlie_core::TargetVersions,
) -> Option<vlie_diagnostics::Severity> {
    let base = kind.level(|feature| versions.kotlin_feature_enabled(feature));
    lint_scope::level_in(db, files, kind, base, || {
        javac_lint_on(
            kind,
            javac,
            versions,
            vlie_compiler_options::DoclintOptions::enables_at_all_access_levels,
        )
    })
}

/// [`compilation_level`] for a diagnostic whose level is its descriptor's
/// default, where `lint_on` says whether the compilation's javac enables
/// `kind`'s lint category. A diagnostic the build's own javac reported, which
/// its options already let through, passes `|| true`.
pub fn compilation_level_by(
    db: &dyn Db,
    files: CheckedFiles<'_>,
    kind: vlie_diagnostics::DiagnosticKind,
    lint_on: impl Fn() -> bool,
) -> Option<vlie_diagnostics::Severity> {
    lint_scope::level_in(db, files, kind, kind.default_severity(), lint_on)
}

/// Whether `kind` is enabled by default or by `javac`'s options at `versions`:
/// for a descriptor with no javac lint category, its own
/// `vlie_diagnostics::DiagnosticKind::enabled_by_default` decides; for `always`,
/// Vlie's category for a key javac prints with no `-Xlint` option, `true`; and
/// for a javac lint category, `-Xdoclint` or a hidden `-XD` option, `javac`'s
/// parsed options decide.
fn javac_lint_on(
    kind: vlie_diagnostics::DiagnosticKind,
    javac: &JavacOptions,
    versions: &vlie_core::TargetVersions,
    doclint_on: impl FnOnce(&vlie_compiler_options::DoclintOptions, &str) -> bool,
) -> bool {
    // `-nowarn`: javac's `Log` writes a warning only when it is mandatory
    // (`DefaultDiagnosticHandler.report`), and `Lint` still decides whether
    // a mandatory one is reported at all.
    if javac.nowarn
        && kind.javac_lint().is_some()
        && kind.default_severity() == vlie_diagnostics::Severity::Warning
        && !kind.mandatory_javac_warning()
    {
        return false;
    }
    match kind.javac_lint_at(versions.java_compiler) {
        None => kind.enabled_by_default(),
        Some("always") => true,
        Some(hidden) if hidden.starts_with("-XD") => javac.hidden.enables(hidden),
        Some("-Xdoclint") => kind
            .doclint_group()
            .is_some_and(|group| doclint_on(&javac.doclint, group)),
        Some(category) => javac
            .lint
            .enables(category, versions.java, versions.java_preview),
    }
}

/// The memory Salsa's memo tables hold, as its memory-usage report counts it.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct MemoUsage {
    /// Memoized query results.
    pub memos: usize,
    /// Bytes those memos occupy: each value's inline size plus Salsa's
    /// metadata, and heap size only for a query that declares how to measure
    /// it, which none does yet. The figure is a floor on what memos retain.
    pub bytes: usize,
    /// Salsa structs: inputs, tracked structs and interned values together,
    /// because Salsa's report names no kind. Interned types dominate, and
    /// Salsa never frees one (ADR-0871).
    pub structs: usize,
}

/// Measure what `db`'s memos hold (REQ-3914).
///
/// Walks every ingredient, so call it once analysis has finished.
pub fn memo_usage(db: &mut dyn salsa::Database) -> MemoUsage {
    let info = db.memory_usage();
    let mut usage = MemoUsage::default();
    for query in info.queries.values() {
        usage.memos += query.count();
        usage.bytes += query.size_of_fields()
            + query.size_of_metadata()
            + query.heap_size_of_fields().unwrap_or(0);
    }
    usage.structs = info
        .structs
        .iter()
        .map(|ingredient| ingredient.count())
        .sum();
    usage
}

/// Whether javac, compiling `file`, reads the class `class` from a class
/// file rather than from source: a class file's class, or a source class of
/// another known compilation, which the build compiles first and javac
/// reads from its output. A class read from a class file has what javac
/// records there, its deprecation known from the start and no varargs type
/// on a varargs parameter; a source class of the same compilation has them
/// only as javac enters it.
pub fn javac_reads_class_file(db: &dyn Db, class: TypeId<'_>, file: FileId) -> bool {
    match class.origin(db) {
        DeclOrigin::Bytecode => true,
        DeclOrigin::Source(declaring) => {
            let compilations = db.file_compilations();
            let of = |f| compilations.and_then(|c| c.compilation_of(db, f));
            let (own, theirs) = (of(file), of(declaring));
            own.is_some() && theirs.is_some() && own != theirs
        }
        _ => false,
    }
}

/// Resolves the target Java/Kotlin versions for `file`, consulting
/// [`Db::language_versions`] if set, or the default otherwise.
pub fn resolve_target_versions(db: &dyn Db, file: FileId) -> vlie_core::TargetVersions {
    let mut versions = db
        .language_versions()
        .map(|v| v.resolve(db, file))
        .unwrap_or_default();
    if let Some(options) = kotlinc_options_of(db, file) {
        versions.kotlin = options.language_version.unwrap_or(versions.kotlin);
        versions.kotlin_features = options.language_features;
        versions.kotlin_compiler = options.compiler_version;
    }
    versions
}

/// How much of the workspace the database can answer about, in the four
/// levels SPC-0100 names (REQ-9891). During startup the level only rises, in
/// declaration order (REQ-9910), and a change of level invalidates no
/// memoized result (REQ-1035).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AvailabilityLevel {
    /// The VFS is populated: lexical features, formatting and folding.
    Lexical = 0,
    /// Open files have a full tree and syntax diagnostics.
    OpenFilesParsed = 1,
    /// Every file has a diet tree and an item tree, and the indexes are built.
    FullyParsed = 2,
    /// Stubs are loaded, and resolution and inference are available.
    FullSemantic = 3,
}

/// The level a stored byte names.
impl From<u8> for AvailabilityLevel {
    fn from(val: u8) -> Self {
        match val {
            0 => Self::Lexical,
            1 => Self::OpenFilesParsed,
            2 => Self::FullyParsed,
            3 => Self::FullSemantic,
            // Values above 3 are not defined. Treat as FullSemantic but warn.
            other => {
                tracing::warn!(
                    value = other,
                    "unknown AvailabilityLevel byte; defaulting to FullSemantic"
                );
                Self::FullSemantic
            }
        }
    }
}
