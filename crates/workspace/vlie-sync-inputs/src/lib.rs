// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build input discovery, content snapshots, and model freshness
//! checks.

#[cfg(test)]
use vlie_test_support as _;

pub mod build_inputs;
pub mod freshness;
pub mod hashes;
pub mod input_hash;
pub mod inputs;

pub use build_inputs::{BuildInputs, build_file_for, folder_holding, resolved as build_input_path};
pub use freshness::{Freshness, StaleInput, check_model, model_freshness, stale_anchors};
pub use hashes::{collect_build_file_hashes, is_build_input, referenced_build_inputs};
pub use input_hash::{BuildInput, InputChange, hash_build_input};
