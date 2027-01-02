// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fixture splitting, verdict hashing, reference compiler pins, and
//! testdata utilities shared by conformance tools.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Multi-file fixture splitting preserves names, languages, line endings, and module edges. | a pure data structure or algorithm | REQ-9423 | `tests/it/fixture.rs::split_multi_file_same_and_mixed_languages_tracks_names_and_first_lines` |
//! | Splitting multi-file fixtures preserves every file name and line offset for generated inputs. | a property over generated input | REQ-9423 | `tests/it/fixture.rs::split_multi_file_preserves_every_file_name_and_line_count` |
//! | A comment in `module-info.java` declares no module and adds no `requires` edge. | a pure data structure or algorithm | REQ-9424 | `tests/it/fixture.rs::declared_module_ignores_line_and_block_comments_and_handles_modifiers` |
//! | Archive, classpath, patch-module, and project-file classifiers keep non-source artifacts separate. | a pure data structure or algorithm | REQ-9423 | `tests/it/fixture_archives.rs::is_project_file_excludes_sources_classfiles_kotlin_modules_archives_and_prebuilt_jars` |
//! | Rendered verdicts parse back identically and malformed entries are rejected. | a property over generated input | REQ-9423 | `tests/it/verdict.rs::verdict_render_then_parse_is_identity` |
//! | Javac tab-expanded UTF-16 column resolution is monotonic and always lands on a UTF-8 boundary. | a property over generated input | REQ-5353 | `tests/it/verdict.rs::javac_column_offset_is_always_monotonic_and_a_utf8_boundary` |
//! | Every compiler-input header line and raw body byte is part of a verdict's hash across ASCII and UTF-16. | a pure data structure or algorithm | REQ-9425 | `tests/it/verdict_encoding.rs::source_hash_covers_every_one_of_the_thirteen_compiler_input_keys` |
//! | Reference compiler pins select per-level versions, processor coordinates, and detect stale verdicts. | configuration, project-model or command-line parsing | REQ-9425 | `tests/it/reference.rs::stale_verdict_checks_compiler_name_version_and_source_hash_in_order` |
//! | Structural type JSON decoding handles deep arrays up to 512 levels and rejects deeper nesting. | error path that no source file can reach | REQ-9423 | `tests/it/inferred_types.rs::decode_type_json_decodes_shallow_deep_and_256_dim_arrays_and_rejects_excess_depth` |
//! | Type comparison and snapshot disagreement checks report untracked, resolved, duplicate, and invalid entries. | a pure data structure or algorithm | REQ-9423 | `tests/it/inferred_types.rs::type_snapshot_disagreements_reports_untracked_resolved_duplicate_and_invalid_known` |
//! | Compact type snapshot serialization round-trips arbitrary normalized semantic types. | a property over generated input | REQ-9423 | `tests/it/inferred_types_compact.rs::compact_json_round_trips_arbitrary_normalized_semantic_types` |
//! | Compact type snapshot decoding rejects malformed envelopes, ranges, roles, projections, and noncanonical types. | error path that no source file can reach | REQ-9423 | `tests/it/inferred_types_compact_errors.rs::compact_parser_rejects_malformed_envelope_files_rows_ranges_and_known_differences` |
//! | Kotlin `testData` marker stripping preserves line numbers across arbitrary generated lines. | a property over generated input | REQ-6043 | `tests/it/kotlin_testdata.rs::stripping_single_line_markers_never_changes_line_count` |
//! | Kotlin `testData` parsing extracts directives, multi-module dependency groups, and non-JVM fragment tags. | configuration, project-model or command-line parsing | REQ-6043 | `tests/it/kotlin_testdata_modules.rs::has_non_jvm_platform_fragment_recognizes_every_non_jvm_token_and_boundary` |

mod fixture;
/// Semantic compiler type records and comparison.
pub mod inferred_types;
pub mod kotlin_testdata;
mod reference;
mod verdict;

pub use fixture::{
    FixtureFile, JAR_MANIFEST, SOURCE_PATH_DIR, build_modules, carries_javac_verdict,
    class_path_jars, declared_module, module_path_jars, patch_archives, patch_module_args,
    split_multi_file_fixture,
};
pub use kotlin_testdata::{
    KotlinTestBundle, KotlinTestDirectives, KotlinTestFile, KotlinTestModule, KotlinTestSection,
    KotlinTestSectionKind, parse_kotlin_testdata, split_kotlin_testdata_sections,
    strip_kotlin_diagnostic_markers,
};
pub use reference::{
    CompilerPins, FixtureCompiler, ProcessorPins, ReferencePins, ReferencePinsError,
};
pub use verdict::{
    FixtureHeaderEncoding, FixtureHeaderSplit, Verdict, VerdictDiagnostic, fixture_header_line,
    fixture_source_hash, is_kotlin_fixture_option, javac_column_offset,
};
