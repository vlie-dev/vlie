// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public project model, configuration, trust, and convention
//! contracts.

use vlie_test_support as _;

mod editorconfig_parser_contract;
mod model_api;
mod path_map;
mod project_config_loading_contract;
mod project_format_cache_contract;
mod project_mapped_model;
mod project_model_relocation;
mod project_path_mapping_grammar;
mod project_repo_filesystem_boundary;
mod project_rule_schema;
mod project_trust_canonicalization;
mod project_trust_path_helpers;
mod readers;
mod repo_group;
