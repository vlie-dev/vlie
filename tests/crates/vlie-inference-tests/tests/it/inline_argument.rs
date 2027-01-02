// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::{ClassViewKey, declared_nested_type_id_in, resolve_type_id_in_view};
use vlie_declaration_types::{InlineParamKind, ItemLoc};
use vlie_hir_queries::{Expr, FunctionLoc};
use vlie_test_mocks::TestDb;
use vlie_type_model::{Nullability, Type, TypeKind};
use vlie_type_relations::inline_argument::inline_argument_kind;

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
