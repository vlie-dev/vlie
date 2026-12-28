// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolved Kotlin call-argument inlining for non-local control flow.

use vlie_def::{Item, MemberItem, Modifiers, queries::item_tree};
use vlie_hir::{Body, BodySourceMap, BodyWithSourceMap, Expr, ExprId};
use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};

/// Whether a lambda literal supplied to a resolved Kotlin call in `file` can
/// make a non-local return or jump. Callee declarations are read in `file`'s
/// compilation view so bytecode member indices match the copy inference
/// resolved against. The language-level gate and whether the argument is a
/// lambda literal belong to the consuming walk.
pub fn inline_argument_is_transparent<'db>(
    db: &'db dyn Db,
    file: vlie_common::FileId,
    bwsm: &BodyWithSourceMap<'db>,
    call: ExprId<'db>,
    arg_index: usize,
    selected: Option<(TypeId<'db>, u32)>,
    type_of: impl FnOnce(ExprId<'db>) -> Option<vlie_types::Type<'db>>,
) -> Option<bool> {
    InlineArgument {
        db,
        file,
        body: &bwsm.body,
        source_map: &bwsm.source_map,
    }
    .resolve(call, arg_index, selected, type_of)
}

struct InlineArgument<'a, 'db> {
    db: &'db dyn Db,
    file: vlie_common::FileId,
    body: &'a Body<'db>,
    source_map: &'a BodySourceMap<'db>,
}

impl<'db> InlineArgument<'_, 'db> {
    /// Map an argument to its Kotlin value parameter, accounting for named
    /// arguments, defaults, and trailing lambdas.
    fn map_call_arg_to_param(
        &self,
        call_expr: ExprId<'db>,
        params: &[vlie_def::KotlinValueParam],
        arg_index: usize,
    ) -> Option<usize> {
        let Expr::Call {
            args, arg_names, ..
        } = &self.body.exprs[call_expr]
        else {
            return Some(arg_index);
        };
        let trailing = if self.source_map.trailing_lambda_calls.contains(&call_expr) {
            vlie_def::LastArgument::ToLastParameter
        } else {
            vlie_def::LastArgument::InOrder
        };
        vlie_def::map_kotlin_call_args(params, args.len(), arg_names, trailing)?
            .get(arg_index)
            .copied()
            .flatten()
    }

    /// Prefer the selected member and fall back to receiver-based lookup
    /// for the synthetic trailing-lambda invoke wrapper.
    fn resolve(
        &self,
        call_expr: ExprId<'db>,
        arg_index: usize,
        selected: Option<(TypeId<'db>, u32)>,
        type_of: impl FnOnce(ExprId<'db>) -> Option<vlie_types::Type<'db>>,
    ) -> Option<bool> {
        if let Some((owner, member_index)) = selected {
            match owner.origin(self.db) {
                DeclOrigin::Bytecode => {
                    let decl = vlie_def::type_decl_from(self.db, self.file, owner);
                    let param_index = match decl.member_kotlin_value_params(self.db, member_index) {
                        Some(params) => {
                            self.map_call_arg_to_param(call_expr, &params, arg_index)?
                        }
                        None => arg_index,
                    };
                    if let Some(allowed) = decl.member_param_allows_non_local_return(
                        self.db,
                        member_index,
                        param_index,
                    ) {
                        return Some(allowed);
                    }
                }
                DeclOrigin::Source(file) => {
                    if let Some(allowed) = self.source_function_is_inline_transparent(
                        call_expr,
                        file,
                        owner,
                        member_index,
                        arg_index,
                    ) {
                        return Some(allowed);
                    }
                }
                _ => {}
            }
        }
        let (owner_obj, method_name) = self.callee_of(call_expr)?;
        let owner_ty = type_of(owner_obj)?;
        let owner_tid = base_type_id(self.db, owner_ty)?;
        self.method_is_inline_transparent(owner_tid, &method_name, arg_index)
    }

    /// Check whether a resolved source function (top-level or member method)
    /// allows non-local control flow out of its `arg_index`-th lambda argument.
    fn source_function_is_inline_transparent(
        &self,
        call_expr: ExprId<'db>,
        file: vlie_common::FileId,
        owner: TypeId<'db>,
        member_index: u32,
        arg_index: usize,
    ) -> Option<bool> {
        let sf = self.db.lookup_file(file)?;
        let tree = item_tree(self.db, sf);
        let f =
            if vlie_def::type_decl_from(self.db, self.file, owner).is_kotlin_file_facade(self.db) {
                match tree.items.get(member_index as usize)? {
                    Item::Function(f) => f,
                    _ => return None,
                }
            } else {
                let cls = vlie_def::class_item_for_fqn(tree, &owner.fqn(self.db))?;
                match cls.members.get(member_index as usize)? {
                    MemberItem::Method(f) => f,
                    _ => return None,
                }
            };
        if !f.modifiers.is_inline() {
            return Some(false);
        }
        let kt_params: Vec<vlie_def::KotlinValueParam> = f
            .params
            .iter()
            .map(|p| vlie_def::KotlinValueParam {
                name: smol_str::SmolStr::new(p.name.as_str()),
                has_default: p.has_default,
                is_vararg: p.modifiers.contains(Modifiers::VARARG),
            })
            .collect();
        let param_idx = self
            .map_call_arg_to_param(call_expr, &kt_params, arg_index)
            .unwrap_or(arg_index);
        Some(vlie_def::inline_param(f, param_idx).unwrap_or(true))
    }

    /// Extract the `(receiver object, method name)` actually invoked by a call,
    /// unwrapping the synthetic `invoke` wrapper HIR uses for a call with a
    /// trailing lambda (`r.foo { .. }` → `Call(invoke, recv = r.foo, [lambda])`).
    fn callee_of(&self, call_expr: ExprId<'db>) -> Option<(ExprId<'db>, smol_str::SmolStr)> {
        let Expr::Call {
            receiver,
            method_name,
            ..
        } = &self.body.exprs[call_expr]
        else {
            return None;
        };
        let receiver = (*receiver)?;
        if method_name == vlie_resolve::ConventionName::Invoke.as_str() {
            // The real callee is the receiver — a method/field reference.
            match &self.body.exprs[receiver] {
                Expr::FieldAccess {
                    receiver: obj,
                    name,
                } => Some((*obj, name.clone())),
                _ => None,
            }
        } else {
            Some((receiver, method_name.clone()))
        }
    }

    /// Look up `method_name` as a member of the class `owner` and report whether
    /// passing a lambda to its `arg_index`-th parameter is inline-transparent.
    fn method_is_inline_transparent(
        &self,
        owner: TypeId<'db>,
        method_name: &str,
        arg_index: usize,
    ) -> Option<bool> {
        let DeclOrigin::Source(file) = owner.origin(self.db) else {
            return None;
        };
        let sf = self.db.lookup_file(file)?;
        let tree = item_tree(self.db, sf);
        let owner_fqn = owner.fqn(self.db);
        for item in tree.items.iter() {
            let Item::Class(cls) = item else { continue };
            let Some(cls_name) = &cls.name else { continue };
            let cls_fqn = FqName::from_segments(owner_fqn.package.as_str(), &[cls_name.as_str()]);
            if cls_fqn != owner_fqn {
                continue;
            }
            for member in cls.members.iter() {
                let MemberItem::Method(f) = member else {
                    continue;
                };
                if f.name.as_str() != method_name {
                    continue;
                }
                if !f.modifiers.is_inline() {
                    return Some(false);
                }
                return Some(match f.params.get(arg_index) {
                    Some(p) => {
                        !p.modifiers.contains(Modifiers::NOINLINE)
                            && !p.modifiers.contains(Modifiers::CROSSINLINE)
                    }
                    // A trailing lambda beyond the declared positional params of
                    // an inline function is its inline lambda parameter.
                    None => true,
                });
            }
        }
        None
    }
}

/// The base `TypeId` of an applied class type, if any.
fn base_type_id<'db>(db: &'db dyn Db, ty: vlie_types::Type<'db>) -> Option<TypeId<'db>> {
    match ty.kind(db) {
        vlie_types::TypeKind::Applied { base, .. } => Some(*base),
        _ => None,
    }
}
