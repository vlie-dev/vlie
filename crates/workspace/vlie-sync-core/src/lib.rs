// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared build-sync runtime, classpath resolution, capture kit, and
//! nested build merging.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Capture collection adapters agree on file and record operations | port contract using a shared substitute | REQ-6950 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/capture_collect.rs::disk_and_memory_capture_collection_share_file_and_record_contract` |
//! | Capture exchange adapters agree on unreadable requests and published replies | port contract using a shared substitute | REQ-6950 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/capture_exchange.rs::disk_and_memory_capture_exchange_share_request_and_reply_contract` |
//! | Wrapper adapters agree on regular launcher candidates | port contract using a shared substitute | REQ-8721 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/tool.rs::disk_and_memory_wrapper_sources_agree_on_regular_candidates` |
//! | A versioned JDK home requires a readable version and compiler | port contract using a shared substitute | REQ-1131 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/jdk.rs::observed_jdk_release_and_compiler_home_require_valid_regular_inputs` |
//! | A capture is collected per compilation, preserving only the new diagnostics for repeated compilations | port contract using a shared substitute | REQ-6950 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/capture_collection.rs::a_compilation_that_ran_again_is_kept_once` |
//! | Truncated captures and distinct failed capture reasons remain visible | port contract using a shared substitute | REQ-6950 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/capture_collection.rs::reasons_are_reported_once_and_lost_lines_never_silently` |
//! | A linked capture artifact cannot supply diagnostics or failure reasons from outside its capture directory | an error path that no source file can reach | REQ-6950 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/capture_collection.rs::capture_collection_refuses_a_substituted_capture_file_link` |
//! | A linked retry capture cannot discard an earlier capture | an error path that no source file can reach | REQ-6950 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/capture_collection.rs::a_linked_retry_header_cannot_discard_the_earlier_capture` |
//! | Captured positions cannot wrap into smaller valid positions | port contract using a shared substitute | REQ-6950 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/capture_collect.rs::a_position_too_large_for_the_record_is_dropped` |
//! | Source hashes are observed once for all diagnostics of a source | port contract using a shared substitute | REQ-6950 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/capture_collect.rs::a_source_is_read_once_for_all_its_diagnostics` |
//! | The innermost matching module owns a capture | port contract using a shared substitute | REQ-6950 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/capture_collect.rs::a_compilation_belongs_to_the_innermost_module` |
//! | A linked capture request is rejected and answered without reading its target | an error path that no source file can reach | REQ-6950 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/capture_exchange.rs::linked_capture_request_is_answered_without_reading_its_target` |
//! | Unanswered and unreadable capture requests get an empty answer | an error path that no source file can reach | REQ-6950 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/capture_exchange.rs::an_unreadable_request_is_answered_without_a_plugin` |
//! | Answering ends when the build ends | concurrency or cancellation | REQ-6950 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/capture_exchange.rs::answering_ends_with_the_build` |
//! | An in-place JDK upgrade has a different plugin cache entry | configuration, project-model or command-line parsing | REQ-6950 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/capture_kit.rs::a_jdk_upgraded_in_place_gets_its_own_plugin` |
//! | The capture record distinguishes failed capture from explicit disablement | configuration, project-model or command-line parsing | REQ-6951 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/capture_policy.rs::a_disabled_capture_is_not_a_failed_one` |
//! | Capture disabled creates no kit, including a supplied kit | configuration, project-model or command-line parsing | REQ-6951 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/capture_policy.rs::capture_off_makes_and_keeps_no_kit` |
//! | A Bazel sync removes stale captured diagnostics while preserving disablement | configuration, project-model or command-line parsing | REQ-6951 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/capture_policy.rs::bazel_sync_removes_stale_captured_record` |
//! | Download reports retain each failure kind and its own host | configuration, project-model or command-line parsing | REQ-1140 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/download_reports.rs::each_report_has_its_kind_and_host` |
//! | Trust and sync modes gate first extraction and lock creation | port contract | REQ-0756 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/driver.rs::driver_skips_extraction_for_disabled_or_untrusted_first_sync` |
//! | Changed build inputs cause a new snapshot and only the second attempt publishes | port contract | REQ-0678 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/driver.rs::driver_retries_a_changed_snapshot_and_publishes_only_the_second_attempt` |
//! | Repeatedly changed snapshots never publish a model | port contract | REQ-0678 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/driver.rs::driver_discards_both_attempts_when_inputs_keep_changing` |
//! | Failed runs are reused for the same inputs and retried after changes | port contract | REQ-0678 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/driver.rs::driver_caches_build_failures_and_retries_after_an_input_changes` |
//! | Cancellation of a nested extraction aborts the outer sync and releases both locks | concurrency or cancellation | REQ-0678 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/driver.rs::driver_nested_cancellation_aborts_publication_and_releases_both_locks` |
//! | The template path does not materialize while publication is locked | concurrency or cancellation | REQ-0678 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/driver.rs::driver_template_reuse_does_not_wait_for_a_held_lock` |
//! | The sync environment allows only configured and standard variables | configuration, project-model or command-line parsing | REQ-1145 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/environment_contract.rs::only_allowed_and_named_variables_pass` |
//! | Every build identity input changes the fingerprint | pure algorithm | REQ-6223 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/fingerprint.rs::each_input_of_a_build_changes_its_fingerprint` |
//! | First sync requires a supported descriptor and no published model | configuration, project-model or command-line parsing | REQ-9953 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/first_sync.rs::a_descriptor_without_a_model_needs_a_first_sync` |
//! | Missing tools and refused or cancelled runs are not failures of build inputs | pure algorithm | REQ-0678 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/flight.rs::only_a_failure_of_the_build_is_recorded` |
//! | Malformed optional writer version does not make the model unreadable | configuration, project-model or command-line parsing | REQ-0678 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/inspection.rs::a_malformed_writer_version_leaves_the_model_readable` |
//! | A JDK probe receives project context and maps process failures | port contract | REQ-1131 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/jdk.rs::jdk_probe_maps_port_failures_and_sends_the_project_context` |
//! | Publication reports invalid models distinctly from I/O failures and preserves working sets | an error path that no source file can reach | REQ-9907 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/model_file.rs::publication_maps_invalid_model_and_filesystem_errors` |
//! | Included directories canonicalize aliases and reject the root itself | configuration, project-model or command-line parsing | REQ-9762 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/nested_discovery.rs::symlink_aliases_do_not_duplicate_nested_builds` |
//! | Sibling directories included through parent paths, aliases and absolute spellings share one canonical build identity. | port contract using a shared substitute | REQ-9762 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/nested_discovery.rs::sibling_included_build_paths_and_aliases_share_canonical_identity` |
//! | A build mounted on another drive or share retains absolute paths. | pure algorithm | REQ-9762 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/nested_paths.rs::a_mount_on_another_root_keeps_its_paths_absolute` |
//! | Nested modules without explicit directories inherit their build's mount boundary for confinement. | pure algorithm | REQ-9762 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/nested_merge.rs::nested_modules_without_directories_inherit_the_mount_boundary` |
//! | A failed nested build makes affected outer compilations incomplete | configuration, project-model or command-line parsing | REQ-7067 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/nested_discovery.rs::failed_nested_build_marks_outer_compilations_under_its_path_incomplete` |
//! | Nested archive pooling preserves shared archives only once | configuration, project-model or command-line parsing | REQ-9762 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/nested_merge.rs::an_archive_both_builds_use_is_pooled_once` |
//! | A distinct nested compilation gets its own view | configuration, project-model or command-line parsing | REQ-9906 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/nested_ownership.rs::distinct_nested_compilation_view_is_preserved_for_multi_target_analysis` |
//! | Rooted UNC paths preserve their share boundary under lexical normalization | pure algorithm | REQ-9762 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/nested_paths.rs::unc_normalization_never_climbs_above_the_share` |
//! | Nested UNC boundaries agree for Windows separator and case spellings | pure algorithm | REQ-9762 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/nested_paths.rs::unc_roots_match_both_separator_spellings` |
//! | Only the outer Gradle module supplying a dependency survives and wires after nested extraction | port contract | REQ-9759 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/nested_merge.rs::driver_wires_a_retained_outer_gradle_module_after_nested_extraction` |
//! | Maven sibling insertion cursors advance independently for each compilation | port contract using a shared substitute | REQ-9995 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/wire.rs::mixed_absent_archive_and_omitted_transitive_preserves_sibling_order` |
//! | Direct Maven dependencies enter distinct classpath positions and export cycles contribute each compilation once | configuration, project-model or command-line parsing | REQ-9995 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/wire.rs::separate_maven_insertion_points_preserve_order_through_an_export_cycle` |
//! | Transitive Maven scopes include only dependencies admitted by the narrower scope | pure algorithm | REQ-9759 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/wire_graph.rs::a_transitive_dependency_takes_the_narrower_scope` |
//! | Circular or broken local POM ancestry terminates | configuration, project-model or command-line parsing | REQ-9759 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/wire_pom.rs::a_broken_or_circular_pom_chain_ends` |
//! | Gradle properties merge by their documented per-name precedence | configuration, project-model or command-line parsing | REQ-1140 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/network_settings.rs::gradle_layers_merge_by_precedence` |
//! | Caller options override configured workspace settings for one sync | configuration, project-model or command-line parsing | REQ-3300 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/options.rs::configured_sync_options_are_overridden_for_one_run` |
//! | Gradle home fallback preserves explicitly supplied settings and writable defaults | configuration, project-model or command-line parsing | REQ-1140 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/process.rs::gradle_fallback_respects_explicit_env_and_writable_default` |
//! | Maven repository fallback preserves explicit and dynamically computed settings | configuration, project-model or command-line parsing | REQ-1140 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/process.rs::maven_fallback_respects_env_settings_and_unwritable_repo` |
//! | Javac option values survive filtering of source operands | pure algorithm | REQ-9518 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/raw_files.rs::javac_option_values_survive_source_operand_filtering` |
//! | Raw model cleanup removes exactly the raw artifact and sidecar, reporting deletion failures | an error path that no source file can reach | REQ-0678 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/raw_files.rs::cleanup_removes_exactly_the_raw_model_and_its_sidecar` |
//! | Credentials are redacted across environment, options and settings | configuration, project-model or command-line parsing | REQ-1140 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/redact.rs::credentials_leave_every_form_they_take` |
//! | A missing archive is reported with its path | an error path that no source file can reach | REQ-8661 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/resolve.rs::a_missing_archive_is_reported_with_its_path` |
//! | A recorded failure cannot answer beside unreadable inputs | an error path that no source file can reach | REQ-0678 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/run_contract.rs::a_failure_does_not_answer_beside_an_unreadable_input` |
//! | Directories named like descriptors do not select a tool | configuration, project-model or command-line parsing | REQ-8721 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/selection.rs::directory_named_pom_or_build_gradle_is_not_selected_as_build_system` |
//! | Old-feature templates cannot materialize | configuration, project-model or command-line parsing | REQ-6223 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/template.rs::an_old_feature_level_cannot_materialize_a_template` |
//! | The process port maps timeout, cancellation and unavailable JVM separately from ordinary failed builds | port contract | REQ-1130 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/tool_execution.rs::build_process_requests_map_port_failures_and_launcher_errors` |
//! | Local sync waiters keep arrival order and a cancelled waiter leaves the queue. | concurrency or cancellation | REQ-0678 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/run.rs::local_waiters_keep_arrival_order_and_leave_when_cancelled` |
//! | Invalid sync settings given by the caller name no file | configuration, project-model or command-line parsing | REQ-3302 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/options.rs::invalid_settings_given_by_the_caller_name_no_file` |
//! | Download classification recognizes Bazel fatal offline/404 errors and multiline Gradle search locations while ignoring warnings | an error path that no source file can reach | REQ-1140 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/download_reports.rs::bazel_404_offline_and_gradle_multiline_search_locations_are_classified` |
//! | Empty `SyncEnvironment` does not leak the daemon host home directory and accepts tab-delimited `export` lines | an error path that no source file can reach | REQ-1140 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/environment_contract.rs::empty_sync_environment_does_not_leak_host_home_and_supports_export_tab` |
//! | Credential redaction hides secret assignments, proxy passwords with `/`, and proxy auth headers without corrupting JSON keys or Maven coordinates | an error path that no source file can reach | REQ-1140 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/redact.rs::redacts_key_assignments_json_colons_proxy_at_in_path_and_non_secret_property_urls` |
//! | Maven settings selection honors first-flag precedence, proxy parsing handles `/` in passwords and `@` in paths, and plain Gradle URL properties keep hosts visible | configuration, project-model or command-line parsing | REQ-1140 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/network_settings.rs::maven_settings_uses_first_flag_and_variable_proxy_handles_slash_in_password_and_at_in_path` |
//! | Repeated POSIX root separators remain POSIX, and verbatim Windows roots preserve their volume boundary. | pure data structure or algorithm | REQ-6222 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/nested_paths.rs::repeated_posix_root_separators_do_not_create_a_unc_share` |
//! | A non-UTF-8 path serialization error leaves the previous published model intact. | an error path that no source file can reach | REQ-1127 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/model_file.rs::publication_maps_unserializable_paths_and_keeps_the_previous_model` |
//! | A process request replaces or removes inherited capture variables | pure data structure or algorithm | REQ-6951 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/capture_kit.rs::capture_requests_replace_or_remove_an_inherited_capture_directory` |
//! | Process-port and command outputs have the same failure reports | pure data structure or algorithm | REQ-1142 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/tool_execution.rs::report_parsers_accept_process_port_output_without_losing_status_or_streams` |
//! | The timed adapter preserves caller overrides and environment removals | port contract using a shared substitute | REQ-1145 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/tool_execution.rs::timed_process_adapter_preserves_request_environment_edits` |
//! | Download diagnostics classify the same byte streams from both adapters | pure data structure or algorithm | REQ-1140 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/download_reports.rs::download_reports_match_for_process_port_and_os_command_outputs` |
//! | Every archive reference shape is resolved and duplicate paths preserve source metadata | port contract using a shared substitute | REQ-8701 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/resolve.rs::archive_resolution_includes_export_only_entries_and_merges_source_metadata` |
//! | Every invalid pool reference and unreadable or missing archive is reported once at its own boundary | port contract using a shared substitute | REQ-8661 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/resolve.rs::archive_resolution_reports_every_distinct_missing_or_unreadable_input` |
//! | Only unanalyzed compiler output directories enter the binary classpath | port contract using a shared substitute | REQ-9993 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/resolve.rs::archive_resolution_reads_only_existing_unanalyzed_compiler_directories` |
//! | The disk fingerprint adapter agrees with the in-memory classpath source contract | port contract using a shared substitute | REQ-8660 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/resolve.rs::classpath_disk_and_memory_sources_agree_on_archive_observations` |
//! | An observed output directory that cannot be fingerprinted reports its I/O error once | an error path that no source file can reach | REQ-8661 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/resolve.rs::a_compiler_directory_that_cannot_be_fingerprinted_reports_its_error_once` |
//! | Unreadable snapshots cannot establish publication freshness | port contract using a shared substitute | REQ-0678 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/driver.rs::driver_never_publishes_an_unreadable_build_snapshot` |
//! | A newly named input modified at the attempt instant triggers retry and is then compared by digest | port contract using a shared substitute | REQ-0678 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/driver.rs::driver_newly_named_input_at_attempt_boundary_causes_one_retry` |
//! | A record that cannot be written prevents extraction | port contract using a shared substitute | REQ-0678 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/driver.rs::driver_record_write_failure_prevents_extraction_until_fixed` |
//! | A transient I/O failure during publication preserves the previous model without caching a build failure | port contract using a shared substitute | REQ-0678 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/driver.rs::driver_publication_io_failure_preserves_old_model_and_is_not_cached` |
//! | A terminal record failure removes the unusable record but retains a published model | port contract using a shared substitute | REQ-0678 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/driver.rs::driver_removes_unwritable_terminal_record_after_publication` |
//! | Only a matching fresh model from a newly completed run stands for a waiting caller | port contract using a shared substitute | REQ-0678 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/run_contract.rs::a_waiter_reuses_only_an_equal_completed_request_with_current_publication` |
//! | A cacheable failure needs readable and unchanged build inputs | port contract using a shared substitute | REQ-0678 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/run_contract.rs::a_waiter_reuses_failure_only_for_readable_unchanged_inputs` |
//! | A substituted run-record symlink cannot stand for a published run | an error path that no source file can reach | REQ-0678 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/run_contract.rs::a_substituted_run_record_link_is_not_read` |
//! | Memory and disk stores share one publication, record and lease contract | port contract using a shared substitute | REQ-0678 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/storage.rs::disk_and_memory_attempt_stores_implement_the_same_publication_contract` |
//! | Both storage adapters remove the raw model and its companion sidecar | port contract using a shared substitute | REQ-0678 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/storage.rs::disk_and_memory_attempt_stores_remove_the_raw_model_and_sidecar` |
//! | Explicit tools override the last supported tool and descriptor precedence | port contract using a shared substitute | REQ-0678 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/selection.rs::sync_selection_prefers_named_tool_then_recorded_supported_tool_then_descriptors` |
//! | Wrappers are fallback candidates and Bazel descriptor spelling remains exact | port contract using a shared substitute | REQ-8721 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/selection.rs::sync_selection_distinguishes_wrapper_fallback_from_descriptor_detection` |
//! | Disk and memory selection agree on descriptor and wrapper precedence | port contract using a shared substitute | REQ-8721 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/selection.rs::disk_and_memory_selection_agree_on_descriptor_and_wrapper_precedence` |
//! | Maven takes the nearest options directory and its active proxy uses complete XML field text | port contract using a shared substitute | REQ-1140 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/network_settings.rs::settings_discovery_uses_the_nearest_maven_options_and_complete_proxy_fields` |
//! | Java properties decode CR, LF and surrogate pairs and read only regular UTF-8 files | port contract using a shared substitute | REQ-1140 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/network_settings.rs::properties_decode_java_line_endings_and_surrogate_pairs_from_regular_files_only` |
//! | Maven settings internal entities are parsed for proxy and credential discovery | port contract using a shared substitute | REQ-1140 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/network_settings.rs::maven_settings_internal_entities_supply_proxy_and_redaction_secrets` |
//! | A trailing path at-sign cannot replace a URL host without userinfo | pure data structure or algorithm | REQ-1140 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/network_settings.rs::a_proxy_path_at_sign_does_not_replace_an_authority_without_userinfo` |
//! | Redaction hides credentials split by XML comments and represented by UTF-16 escapes | port contract using a shared substitute | REQ-1140 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/redact.rs::settings_redaction_combines_xml_text_and_escaped_utf16_credentials` |
//! | A download report points to the file supplying its proxy or trust store setting | port contract using a shared substitute | REQ-1140 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/download_reports.rs::download_reports_name_the_file_responsible_for_each_network_setting` |
//! | Wrapper discovery skips directories and tries later regular launchers | an error path that no source file can reach | REQ-1139 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/tool_execution.rs::find_wrapper_rejects_directory_candidates_before_trying_regular_files` |
//! | Wrapper discovery skips linked directories and nonregular socket candidates | an error path that no source file can reach | REQ-1139 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/tool_execution.rs::find_wrapper_rejects_links_to_directories_and_socket_candidates` |
//! | Wrapper discovery preserves candidate order, resolved identity and nested wrapper trust | port contract using a shared substitute | REQ-8721 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/tool_execution.rs::find_wrapper_from_preserves_order_identity_and_nested_trust` |
//! | Nested POM ancestry stops at nonregular, external or non-project XML | port contract using a shared substitute | REQ-9759 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/wire_pom.rs::a_pom_chain_does_not_read_special_external_or_nonproject_parents` |
//! | Inherited dependency identity preserves type, classifier, scope, properties and exclusions | pure data structure or algorithm | REQ-9759 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/wire_pom.rs::pom_dependency_identity_and_metadata_are_preserved_across_inheritance` |
//! | Both fallback cache roots are tried in creation and write-probe order | port contract using a shared substitute | REQ-1140 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/process.rs::cache_fallback_tries_creation_and_write_probe_in_precedence_order` |
//! | Broken symbolic links, denied entries and non-directories are not writable cache paths | port contract using a shared substitute | REQ-1140 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/process.rs::cache_probe_never_uses_a_broken_link_or_non_directory_ancestor` |
//! | The filesystem write probe leaves missing cache directories and probe files absent | an error path that no source file can reach | REQ-1140 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/process.rs::disk_cache_probe_leaves_missing_directories_and_no_probe_files` |
//! | Nested discovery excludes non-project reactors and canonical self aliases | port contract using a shared substitute | REQ-9762 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/nested_discovery.rs::nested_discovery_ignores_nonproject_reactors_and_canonical_self_aliases` |
//! | Only a regular binary jar satisfies a nested build reference to its outer Maven output | port contract using a shared substitute | REQ-9762 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/nested.rs::only_a_regular_binary_jar_satisfies_a_referenced_maven_output_directory` |
//! | An absolute alias of an outer source is attributed to its outer compilation | port contract using a shared substitute | REQ-9906 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/nested_ownership.rs::a_borrowed_absolute_source_alias_resolves_to_its_outer_compilation` |
//! | A checkout-dependent marker that arrives during a template read wins | port contract using a shared substitute | REQ-6223 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/template.rs::checkout_dependent_marker_written_during_template_read_wins` |
//! | Failed atomic template writes keep the previous verdict and malformed templates are ignored | port contract using a shared substitute | REQ-6223 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/template.rs::template_cache_write_errors_and_malformed_files_do_not_publish_a_verdict` |
//! | Disk and memory template caches implement checkout-dependent marker precedence | port contract using a shared substitute | REQ-6223 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/template.rs::disk_and_memory_template_caches_agree_on_marker_precedence` |
//! | Materialization requires source files, archives, matching layout and fresh build inputs | port contract using a shared substitute | REQ-6223 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/template.rs::template_materialization_requires_sources_archives_layout_and_current_inputs` |
//! | Capture reply errors signal waiting tasks and cancellation records no warning | port contract using a shared substitute | REQ-6950 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/capture_exchange.rs::capture_reply_failure_signals_waiters_and_cancelled_kits_are_not_warned` |
//! | A substituted capture part link cannot redirect the reply write | an error path that no source file can reach | REQ-6950 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/capture_exchange.rs::capture_answer_never_writes_through_a_substituted_part_link` |
//! | A JDK kit or its failure is reused once for all requests naming it | port contract using a shared substitute | REQ-6950 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/capture_exchange.rs::a_running_build_gets_the_kit_of_each_jdk_it_names` |
//! | Canonical source aliases share the first source bytes and hash for every diagnostic | port contract using a shared substitute | REQ-6950 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/capture_collect.rs::canonical_source_aliases_share_the_first_capture_observation` |
//! | A capture with no compilation preserves an enabled record and replaces a disabled record | port contract using a shared substitute | REQ-6951 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/capture_collection.rs::capture_collection_preserves_enabled_previous_record_on_no_compile_and_replaces_disabled_record` |
//! | Capture listing and publication failures clean the kit without replacing the prior record | port contract using a shared substitute | REQ-6950 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/capture_collection.rs::capture_collection_discards_kit_on_listing_or_write_failure_without_publishing` |
//! | A retry must supply a real compilation header before replacing an earlier capture | port contract using a shared substitute | REQ-6950 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/capture_collection.rs::malformed_retry_header_cannot_discard_the_earlier_capture` |
//! | Capture collection validates diagnostics, deduplicates generated classes, and attributes the compilation to its output module | port contract using a shared substitute | REQ-6950 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/capture_collection.rs::capture_collection_keeps_valid_diagnostics_and_deduplicates_generated_classes` |
//! | Build fingerprints observe configured and convention language levels and require recorded hashes to match. | port contract using a shared substitute | REQ-6223 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/fingerprint.rs::observed_fingerprint_reads_conventions_config_and_exact_model_hashes` |
//! | Model inspection distinguishes first, invalid, stale and current models without starting sync. | port contract using a shared substitute | REQ-1132 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/inspection.rs::observed_model_inspection_distinguishes_first_stale_invalid_and_current_models` |
//! | Read-only launcher inspection applies Maven Daemon opt-in before wrapper and system precedence. | port contract using a shared substitute | REQ-1141 | `tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/inspection.rs::launcher_inspection_prefers_opted_in_daemon_then_wrapper_then_system` |

pub mod capture;
pub mod capture_policy;
pub use vlie_project_model::completeness;
pub mod download;
pub mod driver;
pub mod environment;
pub mod fingerprint;
pub mod first;
pub mod flight;
pub mod inspection;
pub mod jdk;
pub mod model_file;
pub mod nested;
pub mod network;
pub mod options;
pub mod process;
pub mod raw_files;
pub mod redact;
pub mod resolve;
pub mod run;
pub mod selection;
pub mod storage;
pub use selection::{detect_build_system, selected_build_system};
pub mod template;
pub mod tool;

pub use vlie_project_model::model as config;
pub use vlie_project_model::refinement;

pub use capture_policy::last_capture_mode;
pub use config::{
    ClasspathItem, CompilationConfig, CompilationReference, CompilerConfig, CompilerOutput,
    DependencyConfig, DependencyRef, FailedBuild, JavaModulePlacement, MODEL_FEATURES,
    ModuleConfig, ModuleCoordinates, ModuleDepConfig, PROJECT_CONFIG_VERSION, ProjectConfig,
    SourceFilter, SourceRootConfig, excluded_by,
};
pub use download::{DownloadFailure, DownloadFailureKind};
pub use driver::{
    Extracted, ModelSyncOutcome, SyncBackend, SyncCheckMode, build_nested_model,
    ensure_model_current_with, ensure_workspace_trusted, sync_locked, trust_grant_remedy,
    try_reuse_template, untrusted_refusal,
};
pub use environment::{EnvironmentError, EnvironmentImport, SyncEnvironment};
pub use first::needs_first_sync;
pub use flight::InFlight;
pub use inspection::{
    Launcher, LauncherInspection, ModelInspection, inspect_launcher, inspect_model,
    needs_automatic_sync,
};
pub use jdk::{LauncherJvm, inspect_launcher_jvm, inspect_launcher_jvm_in, selected_jdk_in};
pub use model_file::{ProjectConfigError, load_project_config, write_project_config};
pub use network::{Proxy, settings_file, tool_proxy, variable_proxy};
pub use options::BuildTool as BuildSystemOverride;
pub use options::{
    BuildTool, CaptureMode, DEFAULT_BUILD_TIMEOUT, SyncError, SyncOptions, SyncStart,
};
pub use raw_files::drop_operands;
pub use refinement::ModelViolation;
pub use resolve::{
    ResolveError, ResolvedClasspath, ResolvedJar, UnresolvedArchive, compute_jar_hash,
    resolve_classpath,
};
