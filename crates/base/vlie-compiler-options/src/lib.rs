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
//! | A `--module-source-path` javac rejects records the rejection and takes no effect. | configuration, project-model or command-line parsing | REQ-6913 | `tests/crates/vlie-compiler-options-tests/tests/javac_options.rs::a_module_source_path_javac_rejects_takes_no_effect` |
//! | Named Maven and Gradle compilations select their effective module path from captured options and archive metadata. | configuration, project-model or command-line parsing | REQ-6962, REQ-6964 | `tests/crates/vlie-compiler-options-tests/tests/javac_options.rs::a_modular_maven_compilation_infers_its_module_path` |

use std::path::{Path, PathBuf};

mod javac_options;
mod kotlinc_options;

pub use javac_options::{
    AddExports, DiagsForm, HiddenOptions, JavacOptions, JavacPlugin, LintOptions, Profile,
    is_java_name,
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
