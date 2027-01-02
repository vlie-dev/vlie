// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API unit tests for [`vlie_type_relations::inline_argument`]:
//! Kotlin `inline`, `noinline`, `crossinline`, and non-inline argument
//! classification across top-level functions, members, extensions, generics,
//! named/default/trailing-lambda arguments, array constructors, receiver
//! fallbacks, and bytecode callees.

use std::sync::Arc;

use vlie_core::FileId;
use vlie_declaration_types::InlineParamKind;
use vlie_hir_queries::{BodyWithSourceMap, Expr, ExprId, FunctionLoc, function_body};
use vlie_item_tree::{Item, MemberItem, queries::item_tree};
use vlie_name_resolution::ConventionName;
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_type_model::{Nullability, Type, TypeKind};
use vlie_type_relations::inline_argument::{
    InlineCallee, inline_argument_is_transparent, inline_argument_kind,
};

mod bytecode;
mod calls;
mod source;

// ── Shared test helpers ──────────────────────────────────────────────────────

fn applied_type<'db>(db: &'db dyn Db, base: TypeId<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

fn top_level_fn_index(db: &dyn Db, sf: SourceFile, name: &str) -> u32 {
    item_tree(db, sf)
        .items
        .iter()
        .enumerate()
        .find_map(|(i, item)| match item {
            Item::Function(f) if f.name.as_str() == name => Some(i as u32),
            _ => None,
        })
        .unwrap_or_else(|| panic!("expected top-level function `{name}`"))
}

fn class_method_index(db: &dyn Db, sf: SourceFile, class_name: &str, method_name: &str) -> u32 {
    let tree = item_tree(db, sf);
    let cls = tree
        .items
        .iter()
        .find_map(|item| match item {
            Item::Class(c) if c.name.as_ref().map(|n| n.as_str()) == Some(class_name) => Some(c),
            _ => None,
        })
        .unwrap_or_else(|| panic!("expected top-level class `{class_name}`"));
    cls.members
        .iter()
        .enumerate()
        .find_map(|(i, member)| match member {
            MemberItem::Method(f) if f.name.as_str() == method_name => Some(i as u32),
            _ => None,
        })
        .unwrap_or_else(|| panic!("expected method `{method_name}` on `{class_name}`"))
}

fn class_ctor_index(db: &dyn Db, sf: SourceFile, class_name: &str, arity: usize) -> u32 {
    let tree = item_tree(db, sf);
    let cls = tree
        .items
        .iter()
        .find_map(|item| match item {
            Item::Class(c) if c.name.as_ref().map(|n| n.as_str()) == Some(class_name) => Some(c),
            _ => None,
        })
        .unwrap_or_else(|| panic!("expected top-level class `{class_name}`"));
    cls.members
        .iter()
        .enumerate()
        .find_map(|(i, member)| match member {
            MemberItem::Constructor(c) if c.params.len() == arity => Some(i as u32),
            _ => None,
        })
        .unwrap_or_else(|| panic!("expected constructor with arity {arity} on `{class_name}`"))
}

fn lower_top_level_fn<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    name: &str,
) -> Arc<BodyWithSourceMap<'db>> {
    let idx = top_level_fn_index(db, sf, name);
    function_body(
        db,
        FunctionLoc::of_member(
            db,
            sf.file_id(db),
            vlie_declaration_types::ItemLoc::top_level(idx),
            0,
        ),
    )
}

/// Find the `nth` (0-based) call expression targeting `target_name` in `bwsm`,
/// handling both direct calls (`foo(...)`, `r.foo(...)`) and trailing-lambda
/// synthetic `invoke` wrappers (`r.foo { ... }`, `foo { ... }`).
fn find_nth_call<'db>(bwsm: &BodyWithSourceMap<'db>, target_name: &str, nth: usize) -> ExprId<'db> {
    let invoke = ConventionName::Invoke.as_str();
    bwsm.body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Call {
                receiver,
                method_name,
                ..
            } => {
                let matches_direct = method_name.as_str() == target_name;
                let matches_invoke = method_name.as_str() == invoke
                    && receiver.is_some_and(|recv| match &bwsm.body.exprs[recv] {
                        Expr::FieldAccess { name, .. } => name.as_str() == target_name,
                        Expr::Path(path) => path
                            .segments
                            .last()
                            .is_some_and(|s| s.as_str() == target_name),
                        _ => false,
                    });
                (matches_direct || matches_invoke).then_some(id)
            }
            _ => None,
        })
        .nth(nth)
        .unwrap_or_else(|| panic!("expected call #{nth} to `{target_name}`"))
}

fn find_call<'db>(bwsm: &BodyWithSourceMap<'db>, target_name: &str) -> ExprId<'db> {
    find_nth_call(bwsm, target_name, 0)
}

struct InlineChecker<'a, 'db> {
    db: &'db dyn Db,
    file: FileId,
    bwsm: &'a BodyWithSourceMap<'db>,
}

impl<'db> InlineChecker<'_, 'db> {
    /// Assert `inline_argument_kind` and `inline_argument_is_transparent` agree.
    fn check(
        &self,
        call: ExprId<'db>,
        arg_index: usize,
        selected: Option<InlineCallee<'db>>,
        receiver_ty: Option<Type<'db>>,
        expected: Option<InlineParamKind>,
        label: &str,
    ) {
        assert_eq!(
            inline_argument_kind(
                self.db,
                self.file,
                self.bwsm,
                call,
                arg_index,
                selected,
                |_| { receiver_ty }
            ),
            expected,
            "inline_argument_kind: {label}",
        );
        assert_eq!(
            inline_argument_is_transparent(
                self.db,
                self.file,
                self.bwsm,
                call,
                arg_index,
                selected,
                |_| receiver_ty,
            ),
            expected.map(|kind| kind == InlineParamKind::Inline),
            "inline_argument_is_transparent: {label}",
        );
    }

    fn check_args(
        &self,
        call: ExprId<'db>,
        selected: Option<InlineCallee<'db>>,
        receiver_ty: Option<Type<'db>>,
        expected: &[InlineParamKind],
        label: &str,
    ) {
        for (i, &kind) in expected.iter().enumerate() {
            self.check(
                call,
                i,
                selected,
                receiver_ty,
                Some(kind),
                &format!("{label} arg {i}"),
            );
        }
    }
}
