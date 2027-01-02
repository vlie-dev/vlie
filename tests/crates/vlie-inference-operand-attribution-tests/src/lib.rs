// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java and Kotlin operand attribution contracts.

#[cfg(test)]
use vlie_test_support as _;

#[cfg(test)]
mod numeric_and_condition_attribution;
#[cfg(test)]
mod operator_argument_shapes;
#[cfg(test)]
mod switch_check_case_label;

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

#[cfg(test)]
mod walk;
