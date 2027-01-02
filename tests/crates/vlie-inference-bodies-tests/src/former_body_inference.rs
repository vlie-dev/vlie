// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory body-query contracts using Java and Kotlin inputs.

use vlie_hir_queries::{DefKind, FunctionLoc, InferenceResult, function_body, validate_body};
use vlie_inference_bodies::*;
use vlie_salsa::{Db, DeclOrigin};
use vlie_test_mocks::TestDb;
use vlie_type_model::{PrimitiveType, TypeKind};
use vlie_type_views::kotlin_view;

fn func_loc<'db>(db: &'db dyn Db, sf: vlie_salsa::SourceFile) -> FunctionLoc<'db> {
    FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    )
}

fn func_loc_at<'db>(
    db: &'db dyn Db,
    sf: vlie_salsa::SourceFile,
    top_level: u32,
    member_index: u32,
) -> FunctionLoc<'db> {
    FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(top_level),
        member_index,
    )
}

/// Find the `Applied` type's base `TypeId` for an inferred expression,
/// for tests that need to compare against a locally-declared class's
/// own `TypeId` (avoids depending on unregistered stdlib types in
/// `TestDb`, which has no JDK stubs).
fn applied_base<'db>(
    db: &'db dyn Db,
    result: &InferenceResult<'db>,
    predicate: impl Fn(&vlie_type_model::Type<'db>) -> bool,
) -> Option<vlie_salsa::TypeId<'db>> {
    result.expr_types.iter().find_map(|(_, ty)| {
        if !predicate(&ty) {
            return None;
        }
        match ty.kind(db) {
            TypeKind::Applied { base, .. } => Some(*base),
            _ => None,
        }
    })
}

mod body_shapes;
mod generic_inference;
mod java_calls;
mod kotlin_diagnostics;
mod mixed_language;
mod nested_classes;
mod overloads_and_callbacks;
mod receiver_types;
