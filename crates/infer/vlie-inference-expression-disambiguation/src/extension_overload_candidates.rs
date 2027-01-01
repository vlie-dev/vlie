// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finds overload candidates from extension function declarations.

use vlie_hir_queries::{ExprId, FunctionLoc, MemberId};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::Db;
use vlie_type_model::Type;

use vlie_inference_context::context::InferenceContext;

/// The function a source file declares as `name`, with that file.
use vlie_inference_candidate_mapping::extension_overload_mapping::ExtensionOverload;
use vlie_inference_candidate_mapping::extension_overload_mapping::overload;

/// The extensions named `name` that the Kotlin call `expr` of the body of
/// `func` can select through a receiver of type `receiver`, whatever the
/// call's arguments: those a class in scope declares, as inference finds
/// them, and then those of `top_level`, extension functions of file facades,
/// in their order. Each takes the receiver, by its declared receiver type,
/// its type parameters and their bounds. One whose receiver type can't be
/// told takes any.
pub fn extension_overloads<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
    top_level: Vec<MemberId<'db>>,
) -> Vec<ExtensionOverload<'db>> {
    let Some(file) = db.lookup_file(func.file(db)) else {
        return Vec::new();
    };
    let body = vlie_hir_queries::function_body(db, func);
    let ctx = InferenceContext::new(
        db,
        func,
        body,
        vlie_name_resolution::file_import_map(db, file),
    );
    let of_classes =
        crate::qualified_call_candidates::extensions_in_scope(&ctx, expr, name, receiver)
            .into_iter()
            .filter_map(|found| match found.name {
                ResolvedName::Member {
                    owner,
                    member_index,
                }
                | ResolvedName::Extension {
                    receiver: owner,
                    member_index,
                } => Some(MemberId::new(owner, member_index)),
                _ => None,
            })
            .filter(|member| !ctx.type_decl(member.owner).is_kotlin_file_facade(db));
    of_classes
        .chain(top_level)
        .filter_map(|member| overload(&ctx, member, receiver))
        .collect()
}
