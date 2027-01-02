// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public unit tests for source type rendering, member stubs, import blocks, and generated edit normalization.

use vlie_test_support as _;

mod edit_formatting;
mod edit_import_comments;
mod edit_imports;
mod edit_types;
mod formatting_edge_cases;
mod imports_api;
mod imports_header_and_lines;
mod imports_matrix;
mod imports_organize;
mod imports_repath_and_anchors;
mod imports_resolution;
mod member_stub_and_types_regressions;
mod member_stub_declared;
mod member_stub_java;
mod member_stub_kotlin;
mod member_stub_matrix;
mod member_stub_semantic_and_types;
mod types_kotlin;
mod types_matrix;
mod types_scope;
mod types_writer_and_java;
