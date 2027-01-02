// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

#[path = "wasm_contracts/admission.rs"]
mod admission;
#[path = "wasm_contracts/cache.rs"]
mod cache;
#[path = "wasm_contracts/execution_errors.rs"]
mod execution_errors;
#[path = "wasm_contracts/host.rs"]
mod host;
#[path = "wasm_contracts/semantic_imports.rs"]
mod semantic_imports;
