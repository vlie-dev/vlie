// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the method of a functional interface may throw.

use vlie_hir_queries::{FunctionLoc, function_body};
use vlie_salsa::Db;
use vlie_type_model::Type;

use vlie_inference_context::context::InferenceContext;

/// The types in the `throws` clause of the method that a lambda or method
/// reference of the type `interface` implements (JLS 9.9), as the code of
/// `func` sees them, or `None` where `interface` has no such method.
pub fn function_type_throws<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    interface: Type<'db>,
) -> Option<Vec<Type<'db>>> {
    let file = db.lookup_file(func.file(db))?;
    let imports = vlie_name_resolution::file_import_map(db, file);
    let ctx = InferenceContext::new(db, func, function_body(db, func), imports);
    vlie_inference_overload_applicability::functional_descriptors::function_type(interface, &ctx)
        .map(|function| function.thrown)
}
