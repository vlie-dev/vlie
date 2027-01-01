// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public binary declarations, class-file decoding, Kotlin metadata,
//! archive, and library index tests.

use vlie_test_support as _;

mod class_reader_properties;
mod jar_integration;
mod jimage;
mod kotlin_reader_properties;
mod library_symbols;
mod mutation;

mod binary_model_defaults;
mod binary_class_model;
mod kotlin_name_keys;
mod kotlin_module_mapping;
mod binary_module_descriptor;
mod class_reference_index;
mod kotlin_project_structure;
mod jdk_discovery;
mod automatic_module_names;
mod klib_archive;
mod jimage_public;
mod jar_archive_reads;
mod jdk_module_queries;
mod library_class_names;
mod class_file_reads;

mod library_index_queries;
mod library_directory_indexes;
mod library_prefetch;
mod kotlin_builtins_public;
mod kotlin_metadata_public;
mod metadata_wire;
mod kotlin_relocated_classes;
