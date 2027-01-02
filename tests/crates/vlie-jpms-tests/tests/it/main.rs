// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public JPMS graph, module access, and query tests.

use vlie_test_mocks::jpms::{archives, graphs};
use vlie_test_support as _;
mod project {
    pub(crate) use vlie_test_mocks::jpms::Project;
}

mod directive_syntax;
mod generated_readability;
mod graph_directives;
mod graph_packages;
mod module_descriptors;
mod module_graph_build;
mod module_graph_readability;
mod module_membership;
mod module_observability;
mod module_path_requires_closure;
mod module_path_resolution;
mod module_projected_requires;
mod module_query_reuse;
mod module_resolution;
mod module_views_concurrent;
mod module_visibility;
mod package_ownership;
