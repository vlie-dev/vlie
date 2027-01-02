// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Extension host declaration adapter, API model, and Kotlin serialization synthesis contract tests.

use vlie_declarations_kotlin as _;
use vlie_extension_declarations as _;
use vlie_test_support as _;

#[global_allocator]
static ALLOCATOR: vlie_test_support::allocations::CountingAllocator =
    vlie_test_support::allocations::CountingAllocator;

mod api_class_model;
mod api_type_model;
mod declaration_views;
mod extension_declaration_views;
mod extension_model_name_scope;
mod java_extension_host_contract;
mod model_agreement;
mod plugin_application;
mod plugin_configuration;
mod plugin_conversion;
mod plugin_generated_outputs;
mod plugin_hosting;
mod plugin_merge;
mod plugin_provenance;
mod serialization_rules;
mod serialization_synthesis;
mod support;
