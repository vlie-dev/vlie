// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Expected-type and receiver-class context computation for body references.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::DefKind;
use vlie_salsa::{Db, SourceFile, TypeId};

/// The Kotlin value parameters of `member` in declaration order, for
/// [`vlie_item_tree::map_each_kotlin_argument`].
fn kotlin_value_params<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    member: vlie_hir_queries::MemberId<'db>,
) -> Option<Vec<vlie_binary_declarations::KotlinValueParam>> {
    let decl = vlie_declaration_index::type_decl_in(db, view, member.owner);
    if let Some(params) = decl.member_kotlin_value_params(db, member.index) {
        return Some(params);
    }
    if vlie_hir_queries::is_local_or_anonymous(db, member.owner) {
        let members = vlie_hir_queries::local_or_anon_members(db, member.owner)?;
        let params = match members.get(member.index as usize)? {
            vlie_item_tree::MemberItem::Method(f) => &f.params,
            vlie_item_tree::MemberItem::Constructor(c) => &c.params,
            _ => return None,
        };
        return Some(
            params
                .iter()
                .map(|p| vlie_binary_declarations::KotlinValueParam {
                    name: p.name.as_str().into(),
                    has_default: p.has_default(),
                    is_vararg: p.modifiers.contains(vlie_item_tree::Modifiers::VARARG),
                })
                .collect(),
        );
    }
    let member_decl = decl.member(db, member.index)?;
    let (vlie_declaration_types::MemberDeclKind::Method { params, .. }
    | vlie_declaration_types::MemberDeclKind::Constructor { params }) = member_decl.kind
    else {
        return None;
    };
    Some(
        params
            .iter()
            .map(|p| vlie_binary_declarations::KotlinValueParam {
                name: p.name.as_str().into(),
                has_default: p.has_default,
                is_vararg: p.is_vararg,
            })
            .collect(),
    )
}

/// The class each argument and declared local's initializer of a body is
/// expected to have: the parameter type of the method or constructor the
/// call resolved to, and the declared type of an initializer whose local
/// states one explicitly.
pub(super) fn expected_classes<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    func: vlie_hir_queries::FunctionLoc<'db>,
    body: &Arc<vlie_hir_queries::BodyWithSourceMap<'db>>,
    inference: &vlie_hir_queries::InferenceResult<'db>,
    enclosing: Option<TypeId<'db>>,
) -> FxHashMap<vlie_hir_queries::ExprId<'db>, TypeId<'db>> {
    let mut expected = FxHashMap::default();
    let fim = vlie_name_resolution::file_import_map(db, file);
    let view = vlie_analysis_symbols::navigation::view_of(db, file);
    let is_kotlin = file.language(db).is_kotlin();
    for (id, expr) in body.body.exprs.iter() {
        let (callee, args, arg_names): (_, &[vlie_hir_queries::ExprId<'db>], &[_]) = match expr {
            vlie_hir_queries::Expr::Call {
                args, arg_names, ..
            } => (
                inference
                    .call_resolutions
                    .get(id)
                    .or_else(|| inference.constructor_resolution(id))
                    .copied(),
                args,
                arg_names,
            ),
            vlie_hir_queries::Expr::New { args, .. } => {
                (inference.constructor_resolution(id).copied(), args, &[])
            }
            _ => continue,
        };
        let Some((member, is_function)) = callee.and_then(|def| match def.kind {
            DefKind::Function(m) => Some((m, true)),
            DefKind::Constructor(m) => Some((m, false)),
            _ => None,
        }) else {
            continue;
        };
        let receiver = is_function
            .then(|| receiver_class(db, expr, inference, enclosing))
            .flatten();
        let Some(params) = receiver
            .and_then(|cls| {
                vlie_inference_bodies::clash_parameters(db, &fim, cls, member.owner, member.index)
            })
            .or_else(|| {
                vlie_inference_bodies::clash_parameters(
                    db,
                    &fim,
                    member.owner,
                    member.owner,
                    member.index,
                )
            })
        else {
            continue;
        };
        if is_kotlin
            && let Some(kt_params) = kotlin_value_params(db, view, member)
            && kt_params.len() == params.types.len()
        {
            let last_argument = if body.source_map.has_trailing_lambda(&id) {
                vlie_item_tree::LastArgument::ToLastParameter
            } else {
                vlie_item_tree::LastArgument::InOrder
            };
            let mapped = vlie_item_tree::map_each_kotlin_argument(
                &kt_params,
                args.len(),
                arg_names,
                last_argument,
            );
            for (&arg, slot) in args.iter().zip(mapped) {
                if let Ok(slot) = slot
                    && let Some(&ty) = params.types.get(slot.index())
                    && let Some(class) = vlie_analysis_symbols::reference_types::class_of(db, ty)
                {
                    expected.insert(arg, class);
                }
            }
            continue;
        }
        for (i, &arg) in args.iter().enumerate() {
            let param_idx = if i < params.types.len() {
                Some(i)
            } else if params.varargs && !params.types.is_empty() {
                Some(params.types.len() - 1)
            } else {
                None
            };
            if let Some(&ty) = param_idx.and_then(|idx| params.types.get(idx))
                && let Some(class) = vlie_analysis_symbols::reference_types::class_of(db, ty)
            {
                expected.insert(arg, class);
            }
        }
    }
    let is_java = file.language(db) == vlie_salsa::Language::Java;
    let mut sites: Option<Arc<vlie_hir_queries::BodySites<'db>>> = None;
    for (stmt_id, stmt) in body.body.stmts.iter() {
        if let vlie_hir_queries::Stmt::Let {
            pat,
            type_ref: Some(ty_ref),
            initializer: Some(init),
            ..
        } = stmt
        {
            if is_java {
                let body_sites =
                    sites.get_or_insert_with(|| vlie_hir_queries::body_sites(db, func));
                if vlie_inference_bodies::declared_java_local_type_ref(
                    db,
                    func,
                    body,
                    body_sites.java(),
                    stmt_id,
                    Some(ty_ref),
                )
                .is_none()
                {
                    continue;
                }
            }
            let declared_ty = match &body.body.pats[*pat] {
                vlie_hir_queries::Pat::Bind { binding, .. } => {
                    inference.binding_types.get(*binding).copied()
                }
                _ => None,
            }
            .or_else(|| inference.expr_types.get(*init));
            if let Some(ty) = declared_ty
                && let Some(class) = vlie_analysis_symbols::reference_types::class_of(db, ty)
            {
                expected.insert(*init, class);
            }
        }
    }
    expected
}

/// The class of the receiver of member use `expr`, or of the enclosing
/// class for one with no receiver.
pub(super) fn receiver_class<'db>(
    db: &'db dyn Db,
    expr: &vlie_hir_queries::Expr<'db>,
    inference: &vlie_hir_queries::InferenceResult<'db>,
    enclosing: Option<TypeId<'db>>,
) -> Option<TypeId<'db>> {
    let receiver = match expr {
        vlie_hir_queries::Expr::Call { receiver, .. }
        | vlie_hir_queries::Expr::MethodRef { receiver, .. } => *receiver,
        vlie_hir_queries::Expr::FieldAccess { receiver, .. } => Some(*receiver),
        vlie_hir_queries::Expr::Path(_) => None,
        _ => return None,
    };
    match receiver {
        Some(r) => {
            let ty = inference.expr_types.get(r)?;
            vlie_analysis_symbols::reference_types::class_of(db, ty)
        }
        None => enclosing,
    }
}
