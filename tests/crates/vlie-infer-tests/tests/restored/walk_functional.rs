// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/functional.rs`.

    use vlie_diagnostics::DiagnosticKind;
    use vlie_salsa::TestDb;

    #[test]
    fn unknown_array_constructor_ref_does_not_print_error_type() {
        let (mut db, sf) = TestDb::single_java(
            "interface F { int make(); }\n\
             class C { F f = Unknown[]::new; }",
        );
        db.seal_workspace();
        let diags = crate::infer_compat::type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::MethodReferenceNotApplicable),
            "Unknown[]::new must not report MethodReferenceNotApplicable, got {diags:?}"
        );
        assert!(
            !diags
                .iter()
                .any(|d| d.args.iter().any(|arg| arg.contains("<error>"))),
            "diagnostics must never print <error>[], got {diags:?}"
        );

        let (mut known_db, known_sf) = TestDb::single_java(
            "interface F { int make(); }\n\
             class C { F f = int[]::new; }",
        );
        known_db.seal_workspace();
        let known_diags = crate::infer_compat::type_diagnostics(known_db.db(), known_sf);
        assert!(
            known_diags.iter().any(|d| {
                d.kind == DiagnosticKind::MethodReferenceNotApplicable
                    && d.args.iter().any(|arg| arg == "int[]")
            }),
            "known int[]::new should still report MethodReferenceNotApplicable, got {known_diags:?}"
        );
    }

    #[test]
    fn raw_functional_interface_erases_method_signature() {
        use vlie_hir::FunctionLoc;
        use vlie_resolve::import_map::file_import_map;
        use vlie_types::{Nullability, Type, TypeArg, TypeKind};

        let (mut db, sf) = TestDb::single_java(
            "interface Iterator<E> {}\n\
             interface Iterable<T> { Iterator<T> iterator(); }\n\
             class Use { void m() {} }",
        );
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public class String {}");
        db.seal_workspace();
        let db = db.db();
        let file_id = sf.file_id(db);
        let func = FunctionLoc::of_member(db, file_id, vlie_def::ItemLoc::top_level(2), 0);
        let bwsm = vlie_hir::function_body(db, func);
        let fim = file_import_map(db, sf);
        let ctx = crate::infer_compat::walk::functional::InferenceContext::new(db, func, bwsm, fim);

        let iterable_id = vlie_def::resolve_type_id(db, "", "Iterable").expect("Iterable");
        let iterator_id = vlie_def::resolve_type_id(db, "", "Iterator").expect("Iterator");
        let string_id = vlie_def::resolve_type_id(db, "java.lang", "String").expect("String");

        let raw_iterable = Type::new(
            db,
            TypeKind::Applied {
                base: iterable_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let crate::infer_compat::walk::functional::Descriptor::Function(raw_ft) = crate::infer_compat::walk::functional::target_descriptor(raw_iterable, &ctx)
        else {
            panic!("raw Iterable must yield a functional descriptor");
        };
        assert!(raw_ft.params.is_empty());
        assert!(
            matches!(
                raw_ft.ret.kind(db),
                TypeKind::Applied { base, args, .. } if *base == iterator_id && args.is_empty()
            ),
            "raw Iterable descriptor must erase return type to raw Iterator, got {:?}",
            raw_ft.ret.kind(db)
        );

        let string_ty = Type::new(
            db,
            TypeKind::Applied {
                base: string_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let param_iterable = Type::new(
            db,
            TypeKind::Applied {
                base: iterable_id,
                args: Box::new([TypeArg::Invariant(string_ty)]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let crate::infer_compat::walk::functional::Descriptor::Function(param_ft) = crate::infer_compat::walk::functional::target_descriptor(param_iterable, &ctx)
        else {
            panic!("Iterable<String> must yield a functional descriptor");
        };
        assert!(
            matches!(
                param_ft.ret.kind(db),
                TypeKind::Applied { base, args, .. }
                    if *base == iterator_id
                        && matches!(
                            args.as_ref(),
                            [TypeArg::Invariant(arg)]
                                if matches!(arg.kind(db), TypeKind::Applied { base, .. } if *base == string_id)
                        )
            ),
            "Iterable<String> descriptor must return Iterator<String>, got {:?}",
            param_ft.ret.kind(db)
        );
    }
