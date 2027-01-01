// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compilation configuration, class-file availability, annotation
//! processing, and extension failures.

pub mod class_files;
pub mod compilation;
pub mod configuration;
pub mod external;
pub mod processing;

pub use compilation::{CompilationDiagnostic, options_module};
pub use configuration::configuration_diagnostics;

pub mod extensions;
