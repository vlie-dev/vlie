// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LSP document identity, connection-owned buffers, read selection, and versioned editor
//! edits.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Non-increasing document versions preserve the accepted text and revision. | incremental recomputation | REQ-8798 | `tests/crates/vlie-lsp-tests/tests/it/wire/document_tests.rs::stale_document_changes_do_not_replace_newer_text` |
//! | Reload preserves another connection's editor-owned overlay. | concurrency or cancellation | REQ-1085 | `tests/crates/vlie-lsp-session-tests/tests/it/workspace_replay.rs::resync_after_indexing_preserves_another_connections_overlay` |
//! | A buffer is read back only by the connection that holds it, and the latest unsaved one supplies the workspace's text. | a pure data structure or algorithm | REQ-0767 | `tests/crates/vlie-lsp-editor-state-tests/tests/it/overlays.rs::the_latest_unsaved_buffer_supplies_the_workspace_text` |
//! | A change that doesn't finish leaves the document's text unknown until a later open finishes. | concurrency or cancellation | REQ-9942 | `tests/crates/vlie-lsp-editor-state-tests/tests/it/poison.rs::closing_an_unknown_text_keeps_it_unknown_until_an_open` |
//! | Only the views whose text, undecodable record or durability differs are written. | incremental recomputation | REQ-1033 | `tests/crates/vlie-lsp-editor-state-tests/tests/it/document_text.rs::an_equal_text_is_written_only_to_raise_its_durability` |
//! | A read of the text the workspace shows shares its storage. | incremental recomputation | REQ-1031 | `tests/crates/vlie-lsp-editor-state-tests/tests/it/read_selection.rs::a_read_of_the_shown_text_shares_the_workspaces_storage` |
//! | A private read holds no snapshot that a writer waits for. | concurrency or cancellation | REQ-1031 | `tests/crates/vlie-lsp-editor-state-tests/tests/it/read_selection.rs::a_private_read_does_not_hold_up_the_writer` |
//! | A saved text that can't be read fails a read from disk and no read of the editor's text. | an error path that no source file can reach | REQ-0767 | `tests/crates/vlie-lsp-editor-state-tests/tests/it/read_selection.rs::an_unreadable_saved_text_fails_only_a_disk_read` |
//! | No buffer, an empty one included, equals a saved text over the size limit. | an error path that no source file can reach | REQ-0767 | `tests/crates/vlie-lsp-editor-state-tests/tests/it/read_selection.rs::an_emptied_buffer_of_an_oversized_file_keeps_its_precedence` |
//! | A versioned edit carries whole-document ranges in the editor's encoding. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-0650 | `tests/crates/vlie-lsp-editor-state-tests/tests/it/versioned_edits.rs::one_request_replaces_each_whole_document_at_its_version` |
//! | An edit outside one capable connection is refused before anything is sent. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-0650 | `tests/crates/vlie-lsp-editor-state-tests/tests/it/versioned_edits.rs::an_edit_outside_one_capable_connection_is_not_sent` |
//! | An editor that leaves while a commit waits fails the edit at once, and one that is silent does after five seconds. | concurrency or cancellation | REQ-0650 | `tests/crates/vlie-lsp-editor-state-tests/tests/it/versioned_edits.rs::an_editor_has_five_seconds_to_answer` |
//! | A buffer that changed or was opened again is another revision. | a pure data structure or algorithm | REQ-0650 | `tests/crates/vlie-lsp-editor-state-tests/tests/it/versioned_edits.rs::a_changed_or_reopened_buffer_is_another_revision` |
//! | A late daemon-table notice cannot replace a newer observation. | a pure data structure or algorithm | REQ-3316 | `tests/crates/vlie-lsp-editor-state-tests/tests/it/format_configs.rs::a_late_observation_replaces_no_newer_one` |
//! | The nearest configuration supplies the section, and a malformed one is an error until it is repaired. | configuration, project-model or command-line parsing | REQ-3313 | `tests/crates/vlie-lsp-editor-state-tests/tests/it/format_configs.rs::a_malformed_configuration_is_an_error_until_it_is_repaired` |
//! | The served-document table gives up the document served longest ago. | a pure data structure or algorithm | REQ-9875 | `tests/crates/vlie-lsp-editor-state-tests/tests/it/library_documents.rs::a_full_table_gives_up_the_document_served_longest_ago` |
//! | Concurrent writers of one library copy leave one whole text. | concurrency or cancellation | REQ-9874 | `tests/crates/vlie-lsp-editor-state-tests/tests/it/library_documents.rs::two_writes_of_one_copy_both_succeed` |
//! | A library document whose name or directory leads out of the cache gets no copy. | an error path that no source file can reach | REQ-9874 | `tests/crates/vlie-lsp-editor-state-tests/tests/it/library_documents.rs::a_name_that_leaves_the_library_root_gets_no_copy` |
//! | A library address and the path of its extracted copy name one document. | a pure data structure or algorithm | REQ-9874 | `tests/crates/vlie-lsp-editor-state-tests/tests/it/document.rs::a_uri_names_a_workspace_file_a_library_document_or_nothing` |
//! | The deepest workspace root decides whether a file is in the working set, in either folder order. | configuration, project-model or command-line parsing | REQ-9907 | `tests/crates/vlie-lsp-editor-state-tests/tests/it/working_set.rs::the_deepest_root_decides_in_either_folder_order` |
//! | A file created after the scan follows the claims of its root's source layout. | configuration, project-model or command-line parsing | REQ-9907 | `tests/crates/vlie-lsp-editor-state-tests/tests/it/working_set.rs::a_file_created_after_the_scan_follows_the_layouts_claims` |

pub mod document;
pub mod document_text;
pub mod format_configs;
pub mod library_documents;
pub mod overlays;
pub mod poison;
pub mod read_selection;
pub mod versioned_edits;
pub mod working_set;
