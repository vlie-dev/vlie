// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Receiver compatibility and postponed constraint contracts.

#[cfg(test)]
use vlie_test_support as _;

#[cfg(test)]
mod convention_receiver_types;
#[cfg(test)]
mod extension_receiver_match;
#[cfg(test)]
mod postponed_bindings;
#[cfg(test)]
mod receiver_call_constraints;

#[cfg(test)]
fn context<'db>(
    db: &'db dyn vlie_salsa::Db,
    source: vlie_salsa::SourceFile,
) -> vlie_inference_context::context::InferenceContext<'db> {
    let function = vlie_hir_queries::file_functions(db, source)[0];
    let body = vlie_hir_queries::function_body(db, function);
    let imports = vlie_name_resolution::file_import_map(db, source);
    vlie_inference_context::context::InferenceContext::new(db, function, body, imports)
}
