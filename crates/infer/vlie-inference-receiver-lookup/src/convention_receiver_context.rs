// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Determines the body context for conventional receiver and member lookup.

use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::FunctionLoc;
use vlie_item_tree::MemberItem;
use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// A context for questions about the body of `func`, which knows no type of a
/// local.
pub fn body_context<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Option<InferenceContext<'db>> {
    let file = db.lookup_file(func.file(db))?;
    let body = vlie_hir_queries::function_body(db, func);
    let imports = vlie_name_resolution::file_import_map(db, file);
    Some(InferenceContext::new(db, func, body, imports))
}

/// Whether `ty` is a `Boolean` that is known not to be null. The boxed type
/// that a Java method declares isn't, unless an annotation says so.
pub fn is_boolean<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    match ty.kind(ctx.db) {
        TypeKind::Primitive(primitive) => *primitive == PrimitiveType::Boolean,
        TypeKind::Applied { base, .. } => {
            ty.nullability(ctx.db) == Nullability::NotNull
                && (base.is(ctx.db, WellKnownType::KotlinBoolean)
                    || base.is(ctx.db, WellKnownType::JavaLangBoolean))
        }
        _ => false,
    }
}

/// Whether member `member_index` of `owner` is a method named `name`.
pub fn member_is_method_named<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    name: &str,
) -> bool {
    if let Some(members) = vlie_hir_queries::local_or_anon_members(ctx.db, owner) {
        return matches!(
            members.get(member_index as usize),
            Some(MemberItem::Method(method)) if method.name.as_str() == name
        );
    }
    ctx.type_decl(owner)
        .member(ctx.db, member_index)
        .is_some_and(|member| {
            matches!(member.kind, MemberDeclKind::Method { .. }) && member.name.as_str() == name
        })
}
