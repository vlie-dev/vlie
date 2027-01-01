// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Determines candidate parameters and owner arguments as seen by the caller.

use std::sync::Arc;

use vlie_hir_queries::MemberId;
use vlie_item_tree::TypeRef;
use vlie_name_resolution::FileImportMap;
use vlie_salsa::TypeId;
use vlie_type_model::{Type, TypeArg, TypeKind};

use vlie_inference_context::ChangedSignatures;
use vlie_inference_context::context::InferenceContext;
use vlie_type_relations::member_parameters::DeclaredSignature;

/// The receiver of a call through an expression or a type, as the class
/// whose member is looked up sees it.
use vlie_inference_context::state::CandidateResult;

/// Where a declaration's type names resolve.
pub enum Scope<'db> {
    /// A source class's member, in its declaring file.
    Source(Arc<FileImportMap<'db>>),
    /// A class file's member, whose names are qualified.
    ClassFile,
    /// A local or anonymous class's member, in the class's body scope.
    Body,
}

/// The inferred result of a source method, with its declaring function.
pub fn expression_body_result<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<CandidateResult<'db>> {
    let member = vlie_hir_queries::MemberId {
        owner,
        index: member_index,
    };
    let callee = vlie_inference_context::utils::member_function(ctx.db, ctx.view, member)?;
    let sf = ctx.db.lookup_file(callee.file(ctx.db))?;
    Some(CandidateResult::inferred(ctx, sf, callee))
}

/// The type arguments `receiver` gives the class `owner`, through its
/// supertype chain when `owner` is an ancestor; `None` when it gives none.
pub fn owner_arguments<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    receiver: Type<'db>,
) -> Option<Vec<TypeArg<'db>>> {
    let args = match receiver.kind(ctx.db) {
        TypeKind::Applied { base, args, .. } if *base == owner => args.to_vec(),
        TypeKind::Applied { .. } => {
            vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, receiver)
                .iter()
                .find_map(|s| match s.kind(ctx.db) {
                    TypeKind::Applied { base, args, .. } if *base == owner => Some(args.to_vec()),
                    _ => None,
                })?
        }
        _ => return None,
    };
    (!args.is_empty()).then_some(args)
}

/// `ty`, a parameter type that a signature change gives `member`, as a call
/// reads it, `variadic` for the array of a variable-arity one.
pub fn parameter_seen_by_caller<'db>(
    ctx: &InferenceContext<'db>,
    member: MemberId<'db>,
    ty: Type<'db>,
    variadic: bool,
) -> Type<'db> {
    let ty = ChangedSignatures::seen_by_caller(ctx, member, ty);
    if variadic {
        vlie_type_views::kotlin_view::vararg_array(ctx.db, ctx.view, ty)
    } else {
        ty
    }
}

/// The bare names in the `throws` clause of `signature`, among them each type
/// variable it throws.
pub fn thrown_names(signature: &DeclaredSignature) -> impl Iterator<Item = &str> {
    signature
        .throws
        .iter()
        .filter_map(|t| match t.unannotated() {
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                ..
            } if qualifier.is_empty() && type_args.is_empty() => Some(name.as_str()),
            TypeRef::TypeVariable { name, .. } => Some(name.as_str()),
            _ => None,
        })
}
