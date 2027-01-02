// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build input discovery, content snapshots, and model freshness
//! checks.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A build input is read only as a regular file, its deleted, changed and unreadable states differ, and an unreadable one makes the model stale | an error path that no source file can reach | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/input_hash.rs::freshness_finds_an_unreadable_build_input_stale` |
//! | Bare `.gradle` and bare `settings` prefixes are not matched as Gradle build inputs | configuration, project-model or command-line parsing | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/contracts/hashes.rs::dot_gradle_and_bare_settings_prefix_are_not_build_inputs` |
//! | Named build inputs normalize parent references, including missing files. | configuration, project-model or command-line parsing | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/hashes.rs::referenced_build_inputs_normalizes_parent_references_for_existing_and_missing_files` |
//! | Named build inputs retain symlink aliases for delta comparisons and notice directory link removal. | configuration, project-model or command-line parsing | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/hashes.rs::referenced_build_inputs_preserve_symlink_aliases_and_watch_removal` |
//! | Empty input indices admit nothing and have no watch trees. | pure algorithm | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/build_inputs.rs::empty_build_inputs_admit_no_paths_or_watch_trees` |
//! | Input lookup distinguishes declared files, future named files, ancestor changes and pruned VCS trees. | configuration, project-model or command-line parsing | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/build_inputs.rs::build_inputs_distinguish_named_future_files_from_ancestors_and_pruned_trees` |
//! | Bazel packages may lie in conventionally pruned Gradle output or source directories. | configuration, project-model or command-line parsing | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/build_inputs.rs::build_inputs_admit_bazel_packages_under_ordinary_output_names` |
//! | Explicit plugin trees admit arbitrary names while excluding build artifacts. | configuration, project-model or command-line parsing | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/build_inputs.rs::discovered_plugin_trees_admit_arbitrary_names_but_exclude_build_artifacts` |
//! | Root and descriptor selection respect folder depth and descriptor priority. | configuration, project-model or command-line parsing | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/build_inputs.rs::build_file_for_respects_folder_and_descriptor_precedence` |
//! | Root selection preserves an alias of the physical folder. | configuration, project-model or command-line parsing | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/build_inputs.rs::build_file_for_preserves_the_linked_folder_spelling` |
//! | A missing intermediate directory preserves resolved physical root ownership. | configuration, project-model or command-line parsing | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/build_inputs.rs::folder_holding_resolves_parent_after_missing_directory` |
//! | Bazel WORKSPACE detection requires an exact regular descriptor name. | configuration, project-model or command-line parsing | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/build_inputs.rs::build_file_for_requires_exact_workspace_file` |
//! | Every known input name is both collected by the hasher and covered by the watcher. | configuration, project-model or command-line parsing | REQ-0678 | `tests/crates/vlie-sync-inputs-tests/tests/hashes.rs::every_input_with_a_known_name_is_hashed_and_recognized` |
//! | Build file discovery covers referenced scripts, catalogs, Maven and included builds. | configuration, project-model or command-line parsing | REQ-0678 | `tests/crates/vlie-sync-inputs-tests/tests/hashes.rs::collects_gradle_maven_buildsrc_included_catalogs_and_applied_scripts` |
//! | Nested unreferenced VCS roots are excluded. | configuration, project-model or command-line parsing | REQ-0678 | `tests/crates/vlie-sync-inputs-tests/tests/hashes.rs::unreferenced_nested_vcs_clone_is_pruned_from_outer_build_file_hashes` |
//! | Gradle script cycles terminate and include each referenced file. | pure algorithm | REQ-0678 | `tests/crates/vlie-sync-inputs-tests/tests/hashes.rs::cyclic_apply_from_scripts_terminate_cleanly` |
//! | Sources of plugin projects are build inputs, ordinary library sources are excluded. | configuration, project-model or command-line parsing | REQ-0678 | `tests/crates/vlie-sync-inputs-tests/tests/hashes.rs::the_sources_of_an_included_plugin_project_are_hashed` |
//! | Only the nearest Maven project options outside the workspace are hashed. | configuration, project-model or command-line parsing | REQ-0678 | `tests/crates/vlie-sync-inputs-tests/tests/hashes.rs::only_the_nearest_maven_options_are_hashed` |
//! | Bazel options imports are included transitively and watched when missing. | configuration, project-model or command-line parsing | REQ-0678 | `tests/crates/vlie-sync-inputs-tests/tests/hashes.rs::the_option_files_a_bazelrc_imports_are_hashed` |
//! | A model-declared module outside a walk retains conventional file names and plugin inputs. | configuration, project-model or command-line parsing | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/contracts/hashes.rs::a_new_script_in_a_module_no_walk_reaches_is_an_input` |
//! | Build paths distinguish output pruning from plugin package paths. | pure algorithm | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/contracts/hashes.rs::build_input_places_distinguish_build_outputs_and_plugin_sources` |
//! | Gradle applied paths resolve with the proper root and script directory. | configuration, project-model or command-line parsing | REQ-0678 | `tests/crates/vlie-sync-inputs-tests/tests/contracts/references.rs::applied_scripts_are_found_in_every_form_a_script_writes_them` |
//! | Maven POM references include profile modules and honor disabled local parents. | configuration, project-model or command-line parsing | REQ-0678 | `tests/crates/vlie-sync-inputs-tests/tests/contracts/references.rs::a_pom_names_its_parent_and_the_modules_of_every_profile` |
//! | Known Gradle plugin IDs determine which source trees are build inputs. | configuration, project-model or command-line parsing | REQ-0678 | `tests/crates/vlie-sync-inputs-tests/tests/contracts/references.rs::a_plugin_project_is_recognized_by_every_id_of_its_plugin` |
//! | Maven file options ignore comments and options without values. | configuration, project-model or command-line parsing | REQ-0678 | `tests/crates/vlie-sync-inputs-tests/tests/maven_options.rs::maven_options_name_files_outside_comments` |
//! | All observed input states compare distinctly with recorded content. | pure algorithm | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/input_hash.rs::input_change_distinguishes_all_read_states_without_io` |
//! | Freshness differences are reported in recorded key order. | pure algorithm | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/input_hash.rs::freshness_compares_recorded_states_in_key_order_without_io` |
//! | Only regular reads contribute content digests. | pure algorithm | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/input_hash.rs::only_successful_input_reads_contribute_digests` |
//! | Content digests stream inputs using bounded memory. | pure algorithm | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/contracts/input_hash.rs::a_large_input_is_hashed_through_a_bounded_buffer` |
//! | A streamed content digest retries interruption and propagates other read errors. | port contract using a shared substitute | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/contracts/input_hash.rs::digest_retries_interrupted_reads_and_propagates_other_errors` |
//! | A build snapshot vouches for file paths by their digests and detects changes. | pure algorithm | REQ-0678 | `tests/crates/vlie-sync-inputs-tests/tests/inputs.rs::a_snapshot_holds_its_files_and_differs_once_one_changes` |
//! | Snapshots preserve successfully read digests and report unreadability. | port contract using a shared substitute | REQ-0678 | `tests/crates/vlie-sync-inputs-tests/tests/inputs.rs::a_snapshot_retains_only_successful_digests_and_marks_unreadable_inputs` |
//! | Unheld files must be strictly older than the attempt and unreadable times are refused. | port contract using a shared substitute | REQ-0678 | `tests/crates/vlie-sync-inputs-tests/tests/inputs.rs::snapshot_age_requires_strictly_older_unheld_files_and_never_probes_held_files` |
//! | The disk and memory snapshot adapters agree on observed content and time boundaries. | port contract using a shared substitute | REQ-0678 | `tests/crates/vlie-sync-inputs-tests/tests/inputs.rs::disk_and_memory_snapshot_sources_agree_on_observed_content_and_time` |
//! | Gradle reference cycles terminate, plugin inputs are collected and missing named paths remain watched. | port contract using a shared substitute | REQ-0678 | `tests/crates/vlie-sync-inputs-tests/tests/hashes.rs::discovery_port_follows_gradle_cycles_included_plugins_and_missing_inputs` |
//! | External Maven inputs are followed while unreadable and special input states remain distinct. | port contract using a shared substitute | REQ-0678 | `tests/crates/vlie-sync-inputs-tests/tests/hashes.rs::discovery_port_keeps_distinct_file_states_and_references_outside_the_root` |
//! | Bazel imports are followed recursively and reference-only discovery does not walk packages. | port contract using a shared substitute | REQ-0678 | `tests/crates/vlie-sync-inputs-tests/tests/hashes.rs::discovery_port_follows_bazel_imports_and_only_named_references_without_a_walk` |
//! | Disk and memory build discovery agree on digests and watched paths. | port contract using a shared substitute | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/hashes.rs::disk_and_memory_discovery_agree_on_hash_states_and_watch_paths` |
//! | Directory links resolve parent references through their physical target in both sources. | port contract using a shared substitute | REQ-0678 | `tests/crates/vlie-sync-inputs-tests/tests/hashes.rs::linked_build_inputs_follow_the_filesystem_without_walking_linked_directories` |
//! | Watch queries share the collector's directory pruning and canonical file identities. | port contract using a shared substitute | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/build_inputs.rs::watch_queries_use_the_same_source_for_directory_pruning_and_aliases` |
//! | Freshness distinguishes absent, legacy and current recorded models. | port contract using a shared substitute | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/freshness.rs::freshness_distinguishes_unknown_legacy_and_current_models_before_hash_drift` |
//! | Undiscovered recorded inputs report their actual current read state. | port contract using a shared substitute | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/freshness.rs::a_recorded_input_no_longer_discovered_reports_its_actual_read_state` |
//! | Stale anchors retain read failures and select existing exact descriptors for removal. | port contract using a shared substitute | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/freshness.rs::stale_anchors_keep_read_failures_and_choose_existing_exact_descriptors_for_removals` |
//! | Initial admission recognizes Bazel names from a marker or a published model and refuses nested repository paths. | port contract using a shared substitute | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/build_inputs.rs::initial_admission_includes_bazel_names_only_for_a_marker_or_published_model` |
//! | Only a valid Maven project document contributes reactor input references. | pure algorithm | REQ-0678 | `tests/crates/vlie-sync-inputs-tests/tests/contracts/references.rs::only_project_documents_declare_reactor_build_inputs` |
//! | Disk and memory walks agree on single-file roots, pruned directories and directory links. | port contract using a shared substitute | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/hashes.rs::discovery_walk_contract_holds_for_root_entries_and_directory_links` |

pub mod build_inputs;
pub mod freshness;
pub mod hashes;
pub mod input_hash;
pub mod inputs;

pub use build_inputs::{BuildInputs, build_file_for, folder_holding, resolved as build_input_path};
pub use freshness::{Freshness, StaleInput, check_model, model_freshness, stale_anchors};
pub use hashes::{collect_build_file_hashes, is_build_input, referenced_build_inputs};
pub use input_hash::{BuildInput, InputChange, hash_build_input};
