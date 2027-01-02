// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pure javac and kotlinc option parsers with injectable PathProbe
//! checks.
//!
//! Pure `javac` and `kotlinc` compiler option parsers with an injectable
//! [`PathProbe`] port so compiler-option resolution requires no direct
//! filesystem access in unit tests.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Javac option parsing reads separate and inline option spellings identically. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-compiler-options-tests/tests/javac_options.rs::separate_and_inline_values_read_alike` |
//! | Each javac option takes its value in the forms javac takes, and no other. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-compiler-options-tests/tests/javac_option_forms.rs::a_value_follows_as_the_next_word_or_after_a_long_option_s_equals_sign` |
//! | The last occurrence of a single-valued option counts, across its spellings. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-compiler-options-tests/tests/javac_option_forms.rs::the_last_occurrence_of_a_single_value_counts_across_spellings` |
//! | The occurrences of an option that lists add up in order. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-compiler-options-tests/tests/javac_option_forms.rs::the_occurrences_of_an_option_that_lists_add_up_in_order` |
//! | An option at the end without its value sets nothing and doesn’t panic. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-compiler-options-tests/tests/javac_option_forms.rs::an_option_without_its_value_ends_the_arguments` |
//! | `-Xlint` options decide a category as javac’s root `Lint` does, per release and preview mode. | configuration, project-model or command-line parsing | REQ-1289 | `tests/crates/vlie-compiler-options-tests/tests/javac_options.rs::lint_categories_follow_javacs_root_lint` |
//! | `-Xdoclint` options enable a group only where javac checks every declaration for it. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-compiler-options-tests/tests/javac_option_forms.rs::doclint_checks_every_declaration_only_where_javac_does` |
//! | Doclint package selectors honor javac's wildcard, exclusion and dollar-anchor rules. | configuration, project-model or command-line parsing | REQ-1293 | `tests/crates/vlie-compiler-options-tests/tests/javac_option_forms.rs::doclint_package_selectors_follow_javac_dollar_anchors` |
//! | A hidden `-XD` option sets its own switch alone. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-compiler-options-tests/tests/javac_option_forms.rs::each_hidden_option_sets_its_own_switch` |
//! | A `--module-source-path` javac rejects records the rejection and takes no effect. | configuration, project-model or command-line parsing | REQ-6913 | `tests/crates/vlie-compiler-options-tests/tests/javac_options.rs::a_module_source_path_javac_rejects_takes_no_effect` |
//! | A module source path is judged, and its first rejected path named, as javac does by writing out every path. | property over generated input | REQ-6913 | `tests/crates/vlie-compiler-options-tests/tests/module_source_path.rs::any_pattern_is_answered_as_writing_out_its_paths_answers_it` |
//! | A pattern of any width or depth is judged without writing out its paths. | pure data structure or algorithm | REQ-6913 | `tests/crates/vlie-compiler-options-tests/tests/module_source_path.rs::a_deep_or_wide_pattern_is_decided_in_linear_space` |
//! | A path element that doesn’t exist is reported once for each option that names it. | port contract or isolated crate boundary using `vlie-test-mocks` | REQ-6960 | `tests/crates/vlie-compiler-options-tests/tests/javac_option_forms.rs::a_missing_element_is_reported_once_for_each_option_that_names_it` |
//! | A patched file is found through the real path of its directory. | port contract or isolated crate boundary using `vlie-test-mocks` | — | `tests/crates/vlie-compiler-options-tests/tests/javac_option_forms.rs::a_patched_file_is_found_through_a_link` |
//! | Each kotlinc argument takes its value in the forms kotlinc takes, and no other. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-compiler-options-tests/tests/kotlinc_options.rs::a_value_follows_as_the_next_word_or_after_an_equals_sign` |
//! | A kotlinc switch takes `=true` and `=false`, and the last occurrence counts. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-compiler-options-tests/tests/kotlinc_options.rs::a_switch_takes_true_or_false_and_keeps_the_last` |
//! | A plugin collects its options under its id in the order given. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-compiler-options-tests/tests/kotlinc_options.rs::a_plugin_collects_its_options_under_its_id` |
//!
//! Left out are the [`PathProbe`] of the real file system, which the crate
//! that runs it owns, and what each option means for a diagnostic, which the
//! gold fixtures state through their `//! compilation:` headers.

use std::path::{Path, PathBuf};

mod javac_options;
mod kotlinc_options;

pub use javac_options::{
    AddExports, DiagsForm, DoclintOptions, HiddenOptions, JavacOptions, JavacPlugin, LintOptions,
    Profile, is_java_name,
};
pub use kotlinc_options::{KotlinPluginConfig, KotlincOptions};

/// Port for probing path existence and canonicalization during compiler option
/// resolution without direct filesystem access.
pub trait PathProbe: Send + Sync {
    /// Whether `path` exists in the underlying filesystem.
    fn exists(&self, path: &Path) -> bool;

    /// Returns the canonical form of `path`.
    ///
    /// # Errors
    ///
    /// Returns an I/O error if `path` cannot be canonicalized.
    fn canonicalize(&self, path: &Path) -> std::io::Result<PathBuf>;
}
