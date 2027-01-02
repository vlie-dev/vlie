// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public compilation configuration, class-file availability, annotation
//! processing, and extension failure tests.

use vlie_test_support as _;

mod annotation_processor_contract;
mod captured_diagnostics;
mod class_dirs;
mod class_file_annotations;
mod class_file_closure;
mod class_file_findings;
mod class_files_by_compilation;
mod compilation_diagnostics;
mod compilation_finding_merge;
mod compiled_class_diagnostics;
mod completed_class_file_accumulator;
mod configuration_diagnostics;
mod extension_reports;
mod extensions;
mod external_diagnostics;
mod module_option_diagnostics;
mod option_diagnostics;
mod option_groups;
mod option_precedence;
mod processor_discovery;
mod project;
mod source_class_notes;
