// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolved Kotlin call-argument inlining for non-local control flow.

use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::InlineParamKind;
use vlie_item_tree::{Item, MemberItem, Modifiers, queries::item_tree};
use vlie_hir_queries::{Body, BodySourceMap, BodyWithSourceMap, Expr, ExprId};
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_type_model::TypeKind;

/// The resolved target of a Kotlin call for inline-argument classification.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum InlineCallee<'db> {
    /// A resolved function or method (`call_resolutions`).
    Function(TypeId<'db>, u32),
    /// A resolved constructor (`constructor_resolutions`), used to recognize
    /// Kotlin's inline array-initializer constructors (`Array(n) { ... }`,
    /// `IntArray(n) { ... }`, and the other primitive array constructors).
    Constructor(TypeId<'db>, u32),
}

/// How the parameter receiving argument `arg_index` of a resolved Kotlin call
/// in `file` treats a functional argument. Callee declarations are read in
/// `file`'s compilation view so bytecode member indices match the copy
/// inference resolved against.
pub fn inline_argument_kind<'db>(
    db: &'db dyn Db,
    file: vlie_core::FileId,
    bwsm: &BodyWithSourceMap<'db>,
    call: ExprId<'db>,
    arg_index: usize,
    selected: Option<InlineCallee<'db>>,
    type_of: impl FnOnce(ExprId<'db>) -> Option<vlie_type_model::Type<'db>>,
) -> Option<InlineParamKind> {
    InlineArgument {
        db,
        file,
        body: &bwsm.body,
        source_map: &bwsm.source_map,
    }
    .resolve(call, arg_index, selected, type_of)
}

/// Whether a lambda literal supplied to a resolved Kotlin call in `file` can
/// make a non-local return or jump. Callee declarations are read in `file`'s
/// compilation view so bytecode member indices match the copy inference
/// resolved against. The language-level gate and whether the argument is a
/// lambda literal belong to the consuming walk.
pub fn inline_argument_is_transparent<'db>(
    db: &'db dyn Db,
    file: vlie_core::FileId,
    bwsm: &BodyWithSourceMap<'db>,
    call: ExprId<'db>,
    arg_index: usize,
    selected: Option<InlineCallee<'db>>,
    type_of: impl FnOnce(ExprId<'db>) -> Option<vlie_type_model::Type<'db>>,
) -> Option<bool> {
    inline_argument_kind(db, file, bwsm, call, arg_index, selected, type_of)
        .map(|kind| kind == InlineParamKind::Inline)
}

struct InlineArgument<'a, 'db> {
    db: &'db dyn Db,
    file: vlie_core::FileId,
    body: &'a Body<'db>,
    source_map: &'a BodySourceMap<'db>,
}

impl<'db> InlineArgument<'_, 'db> {
    /// Map an argument to its Kotlin value parameter, accounting for named
    /// arguments, defaults, and trailing lambdas.
    fn map_call_arg_to_param(
        &self,
        call_expr: ExprId<'db>,
        params: &[vlie_binary_declarations::KotlinValueParam],
        arg_index: usize,
    ) -> Option<usize> {
        let Expr::Call {
            args, arg_names, ..
        } = &self.body.exprs[call_expr]
        else {
            return Some(arg_index);
        };
        let trailing = if self.source_map.has_trailing_lambda(&call_expr) {
            vlie_item_tree::LastArgument::ToLastParameter
        } else {
            vlie_item_tree::LastArgument::InOrder
        };
        vlie_item_tree::map_kotlin_call_args(params, args.len(), arg_names, trailing)?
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
        selected: Option<InlineCallee<'db>>,
        type_of: impl FnOnce(ExprId<'db>) -> Option<vlie_type_model::Type<'db>>,
    ) -> Option<InlineParamKind> {
        match selected {
            Some(InlineCallee::Constructor(owner, member_index)) => {
                return self.array_constructor_inline_kind(
                    call_expr,
                    owner,
                    member_index,
                    arg_index,
                );
            }
            Some(InlineCallee::Function(owner, member_index)) => match owner.origin(self.db) {
                DeclOrigin::Bytecode => {
                    let decl = vlie_declaration_index::type_decl_from(self.db, self.file, owner);
                    let param_index = match decl.member_kotlin_value_params(self.db, member_index) {
                        Some(params) => {
                            self.map_call_arg_to_param(call_expr, &params, arg_index)?
                        }
                        None => arg_index,
                    };
                    if let Some(kind) =
                        decl.member_inline_param_kind(self.db, member_index, param_index)
                    {
                        let has_receiver = decl
                            .member_kotlin_param_shape(self.db, member_index)
                            .is_some_and(|(r, _)| r);
                        return Some(self.refine_param_kind_by_type(
                            owner,
                            member_index,
                            param_index + usize::from(has_receiver),
                            kind,
                        ));
                    }
                }
                DeclOrigin::Source(file) => {
                    if let Some(kind) = self.source_function_inline_param_kind(
                        call_expr,
                        file,
                        owner,
                        member_index,
                        arg_index,
                    ) {
                        return Some(kind);
                    }
                }
                _ => {}
            },
            None => {}
        }
        let (owner_obj, method_name) = self.callee_of(call_expr)?;
        let owner_ty = type_of(owner_obj)?;
        let owner_tid = base_type_id(self.db, owner_ty)?;
        self.method_inline_param_kind(call_expr, owner_tid, &method_name, arg_index)
    }

    /// Kotlin treats the 2-parameter `(size: Int, init: (Int) -> T)` array
    /// constructors (`Array`, `IntArray`, and the other primitive arrays) as
    /// inline even though constructors carry no `inline` flag in metadata.
    fn array_constructor_inline_kind(
        &self,
        call_expr: ExprId<'db>,
        owner: TypeId<'db>,
        member_index: u32,
        arg_index: usize,
    ) -> Option<InlineParamKind> {
        if !is_kotlin_array_class(self.db, owner) {
            return Some(InlineParamKind::NonInline);
        }
        let decl = vlie_declaration_index::type_decl_from(self.db, self.file, owner);
        let param_idx = match decl.member_kotlin_value_params(self.db, member_index) {
            Some(params) if params.len() == 2 => {
                self.map_call_arg_to_param(call_expr, &params, arg_index)?
            }
            Some(_) => return Some(InlineParamKind::NonInline),
            None => {
                if decl.member_param_count(self.db, member_index) != Some(2) {
                    return Some(InlineParamKind::NonInline);
                }
                arg_index
            }
        };
        Some(if param_idx == 1 {
            InlineParamKind::Inline
        } else {
            InlineParamKind::NonInline
        })
    }

    /// Demote `Inline`/`Crossinline` to `NonInline` when the parameter's
    /// resolved declared type is not a non-nullable Kotlin functional type
    /// (for example, a generic type parameter `T` or `Any`).
    fn refine_param_kind_by_type(
        &self,
        owner: TypeId<'db>,
        member_index: u32,
        type_index: usize,
        kind: InlineParamKind,
    ) -> InlineParamKind {
        if !matches!(kind, InlineParamKind::Inline | InlineParamKind::Crossinline) {
            return kind;
        }
        let view = ClassViewKey::of_file(self.db, self.file);
        let Some(params) = crate::member_parameters::clash_parameters_in_view(
            self.db,
            view,
            owner,
            owner,
            member_index,
        ) else {
            return kind;
        };
        let Some(&param_ty) = params.types.get(type_index) else {
            return kind;
        };
        if matches!(param_ty.kind(self.db), TypeKind::Error) {
            return kind;
        }
        if vlie_type_views::function_class::is_kotlin_function_type(self.db, param_ty) {
            kind
        } else {
            InlineParamKind::NonInline
        }
    }

    fn function_item_inline_param_kind(
        &self,
        call_expr: ExprId<'db>,
        sf: vlie_salsa::SourceFile,
        owner: TypeId<'db>,
        member_index: u32,
        f: &vlie_item_tree::FunctionItem,
        arg_index: usize,
    ) -> InlineParamKind {
        if !f.modifiers.is_inline() {
            return InlineParamKind::NonInline;
        }
        let kt_params: Vec<vlie_binary_declarations::KotlinValueParam> = f
            .params
            .iter()
            .map(|p| vlie_binary_declarations::KotlinValueParam {
                name: smol_str::SmolStr::new(p.name.as_str()),
                has_default: p.has_default,
                is_vararg: p.modifiers.contains(Modifiers::VARARG),
            })
            .collect();
        let param_idx = self
            .map_call_arg_to_param(call_expr, &kt_params, arg_index)
            .unwrap_or(arg_index);
        let kind = vlie_declaration_types::inline_param_kind(f, param_idx).unwrap_or(InlineParamKind::Inline);
        if matches!(kind, InlineParamKind::Inline | InlineParamKind::Crossinline)
            && let Some(param) = f.params.get(param_idx)
        {
            let fim = vlie_name_resolution::file_import_map(self.db, sf);
            let ty = crate::member_parameters::resolve_kotlin_member_type_ref(
                self.db,
                &fim,
                owner,
                member_index,
                &param.type_ref,
            )
            .unwrap_or_else(|| {
                vlie_type_hierarchy::type_resolve::resolve_type_ref_with_owner(
                    self.db,
                    &fim,
                    &param.type_ref,
                    Some(owner),
                )
            });
            if !matches!(ty.kind(self.db), TypeKind::Error)
                && !vlie_type_views::function_class::is_kotlin_function_type(self.db, ty)
            {
                return InlineParamKind::NonInline;
            }
        }
        let type_index = param_idx + usize::from(f.receiver_type.is_some());
        self.refine_param_kind_by_type(owner, member_index, type_index, kind)
    }

    /// Check how a resolved source function (top-level or member method)
    /// treats its `arg_index`-th functional argument.
    fn source_function_inline_param_kind(
        &self,
        call_expr: ExprId<'db>,
        file: vlie_core::FileId,
        owner: TypeId<'db>,
        member_index: u32,
        arg_index: usize,
    ) -> Option<InlineParamKind> {
        let sf = self.db.lookup_file(file)?;
        let tree = item_tree(self.db, sf);
        let f =
            if vlie_declaration_index::type_decl_from(self.db, self.file, owner).is_kotlin_file_facade(self.db) {
                match tree.items.get(member_index as usize)? {
                    Item::Function(f) => f,
                    _ => return None,
                }
            } else {
                let cls = vlie_declaration_index::class_item_for_fqn(tree, &owner.fqn(self.db))?;
                match cls.members.get(member_index as usize)? {
                    MemberItem::Method(f) => f,
                    _ => return None,
                }
            };
        Some(self.function_item_inline_param_kind(call_expr, sf, owner, member_index, f, arg_index))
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
        if method_name == vlie_name_resolution::ConventionName::Invoke.as_str() {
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

    /// Look up `method_name` as a member of the class `owner` and report how
    /// its `arg_index`-th parameter treats a functional argument.
    fn method_inline_param_kind(
        &self,
        call_expr: ExprId<'db>,
        owner: TypeId<'db>,
        method_name: &str,
        arg_index: usize,
    ) -> Option<InlineParamKind> {
        let DeclOrigin::Source(file) = owner.origin(self.db) else {
            return None;
        };
        let sf = self.db.lookup_file(file)?;
        let tree = item_tree(self.db, sf);
        let owner_fqn = owner.fqn(self.db);
        let cls = vlie_declaration_index::class_item_for_fqn(tree, &owner_fqn)?;
        for (member_index, member) in cls.members.iter().enumerate() {
            let MemberItem::Method(f) = member else {
                continue;
            };
            if f.name.as_str() != method_name {
                continue;
            }
            return Some(self.function_item_inline_param_kind(
                call_expr,
                sf,
                owner,
                member_index as u32,
                f,
                arg_index,
            ));
        }
        None
    }
}

/// The base `TypeId` of an applied class type, if any.
fn base_type_id<'db>(db: &'db dyn Db, ty: vlie_type_model::Type<'db>) -> Option<TypeId<'db>> {
    match ty.kind(db) {
        vlie_type_model::TypeKind::Applied { base, .. } => Some(*base),
        _ => None,
    }
}

/// Whether `owner` is `kotlin.Array` or one of Kotlin's primitive array classes.
fn is_kotlin_array_class(db: &dyn Db, owner: TypeId<'_>) -> bool {
    let fqn = owner.fqn(db);
    if fqn.package.as_str() != "kotlin" {
        return false;
    }
    let [name] = fqn.class_path.as_ref() else {
        return false;
    };
    matches!(
        name.as_str(),
        "Array"
            | "ByteArray"
            | "ShortArray"
            | "IntArray"
            | "LongArray"
            | "FloatArray"
            | "DoubleArray"
            | "CharArray"
            | "BooleanArray"
    )
}

#[cfg(test)]
mod tests {
    use vlie_declaration_types::ItemLoc;
    use vlie_declaration_index::{declared_nested_type_id_in, resolve_type_id_in_view};
    use vlie_hir_queries::FunctionLoc;
    use vlie_salsa::TestDb;
    use vlie_type_model::{Nullability, Type};

    use super::*;

    #[test]
    fn method_inline_param_kind_resolves_nested_class_inline_method() {
        let (mut db, sf) = TestDb::single_kotlin(
            "class Outer {\n\
                 class Inner {\n\
                     inline fun run(x: Int = 0, block: () -> Unit) {\n\
                         block()\n\
                     }\n\
                     inline fun <T> takeNonFn(value: T) {}\n\
                 }\n\
             }\n\
             fun use(inner: Outer.Inner) {\n\
                 inner.run { }\n\
                 inner.takeNonFn { }\n\
             }",
        );
        db.seal_workspace();
        let db = db.db();
        let file = sf.file_id(db);
        let view = ClassViewKey::of_file(db, file);
        let outer = resolve_type_id_in_view(db, view, "", "Outer").expect("Outer");
        let inner = declared_nested_type_id_in(db, view, outer, "Inner").expect("Outer.Inner");
        let inner_ty = Type::new(
            db,
            TypeKind::Applied {
                base: inner,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );

        let func = FunctionLoc::of_member(db, file, ItemLoc::top_level(1), 0);
        let bwsm = vlie_hir_queries::function_body(db, func);
        let find_call = |target_name: &str| {
            bwsm.body
                .exprs
                .iter()
                .find_map(|(id, expr)| match expr {
                    Expr::Call {
                        receiver: Some(recv),
                        method_name,
                        ..
                    } => {
                        let matches_direct = method_name.as_str() == target_name;
                        let matches_invoke = method_name.as_str()
                            == vlie_name_resolution::ConventionName::Invoke.as_str()
                            && matches!(
                                &bwsm.body.exprs[*recv],
                                Expr::FieldAccess { name, .. } if name.as_str() == target_name
                            );
                        (matches_direct || matches_invoke).then_some(id)
                    }
                    _ => None,
                })
                .expect("call expression")
        };

        let run_call = find_call("run");
        assert_eq!(
            inline_argument_kind(db, file, &bwsm, run_call, 0, None, |_| Some(inner_ty)),
            Some(InlineParamKind::Inline),
        );

        let take_call = find_call("takeNonFn");
        assert_eq!(
            inline_argument_kind(db, file, &bwsm, take_call, 0, None, |_| Some(inner_ty)),
            Some(InlineParamKind::NonInline),
        );
    }
}
