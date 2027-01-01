// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/equality.rs`.

    use vlie_diagnostics::DiagnosticKind;
    use vlie_hir::{Expr, FunctionLoc};
    use vlie_salsa::TestDb;
    use vlie_types::Nullability;

    #[test]
    fn nullable_string_equal_to_non_null_any_narrows_any_to_non_null_string() {
        let mut fixture = TestDb::new();
        let (_, file) = fixture.add_kotlin(
            "fun takeString(s: String) {}\n\
             fun f(sNullable: String?, aAny: Any) {\n\
                 if (sNullable == aAny) {\n\
                     takeString(aAny)\n\
                 }\n\
             }\n",
        );
        fixture.seal_workspace();
        let db = fixture.db();
        let func = FunctionLoc::of_member(db, file, vlie_def::ItemLoc::top_level(1), 0);
        let bwsm = vlie_hir::function_body(db, func);
        let result = crate::infer_compat::inference_cyclic(db, func);

        assert!(
            !result.diagnostics.iter().any(|d| matches!(
                d.kind,
                DiagnosticKind::KNullabilityMismatch | DiagnosticKind::KTypeMismatch
            )),
            "expected `sNullable == aAny` to narrow `aAny` to non-null `String`, got: {:?}",
            result.diagnostics
        );
        let arg = bwsm
            .body
            .exprs
            .iter()
            .find_map(|(_, e)| match e {
                Expr::Call {
                    method_name, args, ..
                } if method_name.as_str() == "takeString" => args.first().copied(),
                _ => None,
            })
            .expect("argument to takeString");
        let arg_ty = result.expr_types.get(arg).expect("inferred argument type");
        assert_eq!(arg_ty.nullability(db), Nullability::NotNull);
        assert_eq!(crate::infer_compat::TypePrinter::new(db).display_type(arg_ty), "String");
    }
