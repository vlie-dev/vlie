// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public module visibility and module descriptor diagnostic tests.

use vlie_test_mocks::jpms::{archives, graphs};
use vlie_test_support as _;

mod descriptor_requires;
mod descriptor_warnings;
mod directive_rules;
mod directive_syntax;
mod explicit_constructors;
mod exported_api;
mod exported_api_origins;
mod member_access;
mod module_declarations;
mod module_descriptors;
mod module_diagnostics_query;
mod module_dotted_names;
mod module_exported_type_syntax;
mod module_graph_incremental;
mod module_graph_readability;
mod module_imports;
mod module_layouts;
mod module_membership;
mod module_observability;
mod module_placement;
mod module_query_reuse;
mod module_source_paths;
mod module_views_concurrent;
mod module_visibility;
mod package_ownership;
mod project;
mod provided_class_files;
mod service_access;
mod service_names;
mod service_providers;
mod service_repetitions;
mod spread_names;
mod visibility_sites;
mod visible_package_clashes;
