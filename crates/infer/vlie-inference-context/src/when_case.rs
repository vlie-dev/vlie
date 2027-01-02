// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which value of a Kotlin `when` subject an expression names.

use vlie_hir_queries::{Expr, ExprId, LiteralKind, MemberId, WhenCase};
use vlie_salsa::{Db, FileId, TypeId};

use crate::context::InferenceContext;

/// The case that `expr`, an operand or a branch condition, names: a literal,
/// the enum entry `member` or the object `referenced`, each as `expr`
/// resolved. `None` for any other value, such as a constant or a variable.
pub fn when_case<'db>(
    db: &'db dyn Db,
    from: FileId,
    expr: &Expr<'db>,
    member: Option<(TypeId<'db>, u32)>,
    referenced: Option<TypeId<'db>>,
) -> Option<WhenCase<'db>> {
    if let Expr::Literal(literal) = expr {
        return match literal.kind {
            LiteralKind::Bool(value) => Some(WhenCase::Boolean(value)),
            LiteralKind::Null => Some(WhenCase::Null),
            _ => None,
        };
    }
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
    if let Some((owner, index)) = member {
        let owner = vlie_declaration_index::canonical_in_view(db, view, owner);
        let decl = vlie_declaration_index::type_decl_from(db, from, owner);
        return decl
            .member(db, index)
            .filter(|m| matches!(m.kind, vlie_declaration_types::MemberDeclKind::EnumConstant))
            .map(|_| WhenCase::Enum(MemberId::new(owner, index)));
    }
    let id = vlie_declaration_index::canonical_in_view(db, view, referenced?);
    matches!(
        vlie_declaration_index::type_decl_from(db, from, id).kind(db),
        vlie_declaration_types::DeclKind::Object
            | vlie_declaration_types::DeclKind::CompanionObject
    )
    .then_some(WhenCase::Class(id))
}

/// [`when_case`] of `expr` while its body is under inference.
pub fn case_in_progress<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<WhenCase<'db>> {
    use vlie_name_resolution::ResolvedName;
    if crate::refinements::is_null_value(ctx, expr) {
        return Some(WhenCase::Null);
    }
    let resolved = ctx.in_progress.path_resolutions.get(expr);
    let member = match resolved {
        Some(
            ResolvedName::Member {
                owner,
                member_index,
            }
            | ResolvedName::Extension {
                receiver: owner,
                member_index,
            },
        ) => Some((*owner, *member_index)),
        _ => ctx
            .in_progress
            .field_resolutions
            .get(expr)
            .copied()
            .flatten(),
    };
    let referenced = ctx.in_progress.type_name(expr).or_else(|| match resolved? {
        ResolvedName::Type(id) => ctx
            .table
            .peek_resolved(&ctx.expr_ty(expr), ctx.db)
            .and_then(|ty| match ty.kind(ctx.db) {
                vlie_type_model::TypeKind::Applied { base, .. } => Some(*base),
                _ => None,
            })
            .or(Some(*id)),
        _ => None,
    });
    when_case(
        ctx.db,
        ctx.file,
        &ctx.bwsm.body.exprs[expr],
        member,
        referenced,
    )
}
