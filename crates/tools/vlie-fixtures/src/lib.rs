// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fixture splitting, verdict hashing, reference compiler pins, and
//! testdata utilities shared by conformance tools.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Every compiler-input header line is part of a verdict's hash. | a pure data structure or algorithm | REQ-9425 | `tests/crates/vlie-oracle-tests/tests/it/fixture_verdict.rs::the_source_hash_covers_the_compiler_input_header_lines` |
//! | A comment in a fixture's file declares no module. | a pure data structure or algorithm | REQ-9424 | `tests/crates/vlie-oracle-tests/tests/it/fixture_fixture.rs::a_comment_names_no_module` |

#[cfg(test)]
use vlie_test_support as _;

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
    CompilerPins, FixtureCompiler, ProcessorPins, REFERENCE_PINS, ReferencePins, ReferencePinsError,
};
pub use verdict::{
    FixtureHeaderEncoding, FixtureHeaderSplit, Verdict, VerdictDiagnostic, fixture_header_line,
    fixture_source_hash, is_kotlin_fixture_option, javac_column_offset,
};
