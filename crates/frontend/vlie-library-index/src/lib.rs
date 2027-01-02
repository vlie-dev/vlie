// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tracked library indexes, archive lookup, cache lifecycle, and
//! prefetch.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Supplied archive bytes and directories obey the index, stub, reference, module and service contracts of disk archives. | port contract or isolated crate boundary | REQ-3108 | `tests/crates/vlie-test-mocks-tests/tests/it/ports.rs::archive_source_holds_the_same_zip_and_directory_contracts_as_disk` |
//! | Changing source availability invalidates warmed archive queries at unchanged keys and preserves unrelated queries and rebuilt snapshots. | incremental recomputation | REQ-9422 | `tests/crates/vlie-test-mocks-tests/tests/it/ports.rs::archive_source_snapshots_backdate_unchanged_paths_and_survive_rebuild` |
//! | The archive service reader preserves descriptor order and handles absent services and archives. | port contract or isolated crate boundary | REQ-6952 | `tests/crates/vlie-test-mocks-tests/tests/it/ports.rs::archive_service_reader_contract_holds_for_mock_and_indexed_adapter` |
//! | Source-set keys retain the actual archive index and distinguish equal but separate indexes. | pure data structure or algorithm | REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/library_query_cache_identity.rs::source_set_keys_keep_their_archive_index_alive_and_distinct` |
//! | Generated files use their individual digests. | bytecode decoding | REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/library_query_cache_identity.rs::generated_class_hash_skips_directory_snapshot_and_caches_the_stub` |
//! | Stale directory probes share verification without cache admission. | bytecode decoding | REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/library_query_cache_identity.rs::stale_directory_reads_verify_one_tree_without_publishing` |
//! | Runtime images bypass archive module and service scans. | bytecode decoding | REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/library_index_queries.rs::runtime_images_skip_zip_metadata_reads` |
//! | A verified negative module answer is reusable. | bytecode decoding | REQ-3110 | `tests/crates/vlie-binary-library-tests/tests/it/library_index_queries.rs::proven_absent_module_uses_one_archive_read` |
//! | An unreadable archive or class adds no wildcard dependencies. | bytecode decoding | REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/library_index_queries.rs::unreadable_inputs_do_not_invent_external_references` |
//! | Platform archive resolution maps `ct.sym` and runtime images by target release. | bytecode decoding | REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/library_index_cache_coverage.rs::jdk_module_archive_resolution_handles_platform_and_release_overrides` |
//! | A scheduled prefetch uses only admitted shared background workers. | concurrency or cancellation | REQ-3121 | `tests/crates/vlie-binary-library-tests/tests/it/library_prefetch_workers.rs::shared_prefetch_uses_only_admitted_workers` |
//! | Ambiguous facade declarations retain their structural methods in the package name index. | pure data structure or algorithm | REQ-3102 | `tests/crates/vlie-binary-library-tests/tests/it/library_callable_table_contract.rs::ambiguous_facade_methods_stay_visible_in_index` |
//! | GC clears both stub memo generations and preserves concurrent decode locks. | concurrency or cancellation | — | `tests/crates/vlie-binary-library-tests/tests/it/library_stub_memo_contract.rs::stub_memo_compaction_preserves_flights_and_clears_both_generations` |
//! | A symbol index build stores its index and no class stub; a lookup stores the stub it asks for. | pure data structure or algorithm | REQ-8624 | `tests/crates/vlie-binary-library-tests/tests/it/library_query_cache_identity.rs::a_symbol_index_build_stores_no_stub_until_a_lookup_asks_for_it` |
//! | The stub memo remembers that a stub was stored across its generations. | pure data structure or algorithm | REQ-8624 | `tests/crates/vlie-binary-library-tests/tests/it/library_stub_memo_contract.rs::a_stored_stub_stays_stored` |
//! | Class entry paths retain the binary name across archive formats. | bytecode decoding | REQ-6040 | `tests/crates/vlie-binary-library-tests/tests/it/library_query_cache_identity.rs::archive_entry_binary_names_preserve_class_identity` |
//! | The stub and archive index formats match their versioned wire snapshot. | pure data structure or algorithm | REQ-3526 | `tests/crates/vlie-binary-library-tests/tests/it/library_disk_cache_contract.rs::wire_snapshot` |
//! | A cached archive index locates a stub with all class, member and parameter annotations intact. | pure data structure or algorithm | REQ-3526 | `tests/crates/vlie-binary-library-tests/tests/it/library_disk_cache_contract.rs::an_archive_index_locates_the_complete_annotated_stub` |
//! | Unreadable stubs retain their failure kind and reason in the persistent cache. | pure data structure or algorithm | REQ-3526 | `tests/crates/vlie-binary-library-tests/tests/it/library_disk_cache_contract.rs::unreadable_class_stubs_round_trip` |
//! | A missing first class still exposes an archive replacement before cache admission. | bytecode decoding | REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/library_query_cache_identity.rs::replacement_bytes_never_fill_the_stub_cache_for_the_old_archive` |
//! | Partial module descriptor lists are never admitted to the shared cache. | bytecode decoding | REQ-9779 | `tests/crates/vlie-binary-library-tests/tests/it/jdk_module_descriptor_cache.rs::incomplete_ct_sym_descriptor_list_is_not_cached` |
//! | A Kotlin metadata presence result is specific to one release view of an archive. | pure data structure or algorithm | REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/library_index_queries.rs::kotlin_presence_in_a_multi_release_jar_is_keyed_by_release` |
//! | Failed indexes remain transient while the warning is shared per path and caller context. | error path that no source file can reach | REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/library_query_cache_identity.rs::transient_index_failures_share_the_warning_for_one_path` |
//! | Service descriptor changes select a new class-directory identity, including restored-mtime replacement. | incremental recomputation | REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/library_directory_indexes.rs::directory_service_changes_select_a_new_jar_identity` |
//! | Vacated workers count against the cap until completion; queued shared workers use the replacement list or abandon it on cancellation. | concurrency or cancellation | REQ-3121 | `tests/crates/vlie-binary-library-tests/tests/it/library_prefetch_workers.rs::replacement_does_not_stack_workers_that_have_vacated_but_not_exited` |
//! | A saturated joiner runs its own prefetch and checks cancellation between archives. | concurrency or cancellation | REQ-3121 | `tests/crates/vlie-binary-library-tests/tests/it/library_prefetch.rs::a_scheduler_worker_can_join_when_its_other_workers_are_occupied` |
//! | A runtime join avoids blocking receives. | concurrency or cancellation | REQ-3121 | `tests/crates/vlie-binary-library-tests/tests/it/library_prefetch.rs::joining_shared_prefetch_in_runtime_context_does_not_panic` |
//! | A stopped join abandons unclaimed archives. | concurrency or cancellation | REQ-3121 | `tests/crates/vlie-binary-library-tests/tests/it/library_prefetch.rs::a_stopped_join_abandons_its_unclaimed_queue` |
//! | Library cache leases keep the shared store open for readers and retire it when dropped. | concurrency or cancellation | REQ-6214 | `tests/crates/vlie-binary-library-tests/tests/it/library_disk_cache_contract.rs::library_cache_lease_retires_when_dropped_and_reopens_cleanly` |
//! | Delayed queued publishers keep retired archive stubs rejected and prune markers on commit. | concurrency or cancellation | REQ-1155 | `tests/crates/vlie-binary-library-tests/tests/it/library_cache_writer_contract.rs::delayed_queued_stub_stays_retired_and_prunes_marker_on_commit` |
//! | A stale `JarId` lookup after archive retirement and marker pruning stores nothing under the old hash. | concurrency or cancellation | REQ-1155, REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/library_query_cache_identity.rs::stale_jar_id_lookup_after_retirement_and_pruning_stores_nothing_under_old_hash` |
//! | Prefetch holds a library cache lease only while workers are active and releases it on cancel or unwind. | concurrency or cancellation | REQ-3121 | `tests/crates/vlie-binary-library-tests/tests/it/library_prefetch_workers.rs::prefetch_holds_library_cache_lease_while_active_and_releases_on_cancel_and_unwind` |
//! | A class directory without a hash is read by each database. | configuration, project-model or command-line parsing | REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/library_directory_indexes.rs::a_class_directory_without_a_hash_is_not_remembered` |
//! | Replacing a JAR at the same path produces a new stub in the memo and on disk. | incremental recomputation | REQ-3108, REQ-3114 | `tests/crates/vlie-binary-library-tests/tests/it/library_index_cache_coverage.rs::changed_jar_under_same_path_produces_new_stub_on_disk_and_in_memo` |
//! | Stale cache invalidation drops stale stubs and indexes while keeping cached JDK module descriptors. | pure data structure or algorithm | REQ-1155 | `tests/crates/vlie-binary-library-tests/tests/it/library_index_cache_coverage.rs::invalidate_stale_cache_preserves_jdk_module_descriptors` |
//! | Proprietary JDK packages are decoded from the runtime image's `ct` resource bundle. | bytecode decoding | REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/library_index_cache_coverage.rs::proprietary_packages_decode_from_synthetic_runtime_image` |
//! | Foreground stub decodes advance decode timing while background decodes are excluded. | concurrency or cancellation | — | `tests/crates/vlie-binary-library-tests/tests/it/library_index_cache_coverage.rs::measure_decode_charges_foreground_and_skips_background` |
//! | Symbol and reference cache reads verify integrity and key by release and source set. | pure data structure or algorithm | REQ-1322, REQ-3526 | `tests/crates/vlie-binary-library-tests/tests/it/library_index_symbols_coverage.rs::symbol_cache_references_kotlin_presence_and_verification` |
//! | Library symbol names, kinds, and callables filter internal packages and classify every declaration kind. | pure data structure or algorithm | REQ-3102 | `tests/crates/vlie-binary-library-tests/tests/it/library_index_symbols_coverage.rs::library_symbols_and_callables_cover_filters_receivers_and_default_verification` |

mod cache_lifecycle;
/// Cache writer component.
pub mod cache_writer;
/// Disk cache component.
pub mod disk_cache;
/// Jdk modules component.
pub mod jdk_modules;
/// Library callables component.
pub mod library_callables;
/// Library symbols component.
pub mod library_symbols;
/// Prefetch component.
pub mod prefetch;
mod proprietary;
pub mod queries;
mod service_reader;
/// Stub memo component.
pub mod stub_memo;
/// Symbol cache component.
pub mod symbol_cache;
/// Timing component.
pub mod timing;

pub use cache_writer::{drain_stub_cache, flush_stub_cache};
pub use disk_cache::{
    CacheError, LibraryCacheLease, clear_library_cache, compact_library_cache, default_cache_dir,
    invalidate_stale_cache, library_cache_status, open_stub_cache, open_stub_cache_at,
    record_archives,
};
pub use jdk_modules::{
    jdk_module_archive_for_file, jdk_module_archive_for_platform, jdk_module_archive_for_release,
    jdk_module_descriptors_for_archive, jdk_module_descriptors_for_file,
    jdk_module_descriptors_for_release,
};
pub use library_callables::{ANY_RECEIVER, LibraryCallable, LibraryCallableKind, LibraryCallables};
pub use library_symbols::{
    LibraryClassName, LibrarySymbolEntry, LibrarySymbolIndex, LibrarySymbolKind, library_class_name,
};
pub use prefetch::{Prefetch, prefetch_archives};
pub use proprietary::jdk_proprietary_packages;
pub use queries::{
    ClassLocation, IndexBuilds, MergedClassIndex, archive_service_providers, classpath_class_index,
    classpath_class_references, classpath_jar_indexes, has_kotlin_metadata, index_builds,
    jar_callable_index, jar_class_index, jar_class_references, jar_module, jar_module_name,
    jar_services, jar_symbol_index, jdk_has_class_at, jdk_has_class_at_in, jdk_release_view,
    lookup_class_stub, service_providers, set_memo_capacity,
};
pub use service_reader::{ArchiveServiceReader, IndexedArchiveServiceReader};
pub use stub_memo::{clear_stub_memo, evict_cold_stub_archives, stub_memo_size};
pub use timing::stub_decode_elapsed;
