// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public Kotlin declaration, generics, resolution, receiver, redeclaration, delegation, and visibility check tests.

use vlie_test_support as _;

mod ambiguous_classifiers;
mod cyclic_nodes;
mod declaration_modifiers;
mod delegated_properties;
mod exposed_visibility;
mod inaccessible_types;
mod kotlin_bound_graph;
mod kotlin_package_collisions;
mod kotlin_receiver_diagnostics;
mod marked;
mod overload_signatures;
mod projections;
mod receiver_scopes;
mod redundant_types;
mod return_labels;
mod scope_redeclarations;
mod super_access;
mod type_argument_bounds;
mod type_argument_counts;
mod type_parameter_bounds;
mod type_parameter_uses;
mod type_references;
mod written_forms;
