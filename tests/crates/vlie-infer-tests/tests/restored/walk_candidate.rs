// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/candidate.rs`.

use crate::prelude::*;

    #[test]
    fn kotlin_argument_mapping_equality_keeps_declaration_facts() {
        let db = vlie_salsa::TestDb::default();
        let db = db.db();
        let ty = Type::new_unit(db);
        let mapping = KotlinArgumentMapping {
            omitted_defaults: 1,
            varargs: true,
            vararg_element: Some(ty),
            declaration_params: None,
        };
        let recorded = KotlinArgumentMapping {
            declaration_params: Some(Box::new([ty])),
            ..mapping.clone()
        };
        assert_ne!(mapping, recorded);

        let different_declaration = KotlinArgumentMapping {
            declaration_params: Some(Box::new([Type::new_error(db)])),
            ..recorded.clone()
        };
        assert_ne!(recorded, different_declaration);
    }

    use vlie_salsa::TestDb;
    use vlie_types::{TypeArg, TypeKind};

    #[test]
    fn inner_class_generic_method_substitutes_enclosing_type_param_in_result() {
        let (mut db, sf) = TestDb::single_java(
            "class Pair<A, B> {}
             class Outer<T> {
                 class Inner {
                     <U> Pair<T, U> make(U u) { return null; }
                 }
             }
             class Use {
                 void f(Outer<String>.Inner inner) {
                     Pair<String, Integer> p = inner.make(1);
                     var inferred = inner.make(1);
                 }
             }",
        );
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public final class String {}");
        db.add_java("package java.lang; public abstract class Number {}");
        db.add_java("package java.lang; public final class Integer extends Number {}");
        db.seal_workspace();

        let tree = vlie_def::queries::item_tree(db.db(), sf);
        let func = vlie_hir::file_functions(db.db(), sf)
            .into_iter()
            .find(|&f| {
                f.function_item(db.db(), tree)
                    .is_some_and(|i| i.name.as_str() == "f")
            })
            .expect("Use.f");
        let body = vlie_hir::function_body(db.db(), func);
        let inference = crate::infer_compat::inference_cyclic(db.db(), func);
        assert!(
            inference.diagnostics.is_empty(),
            "unexpected diagnostics: {:?}",
            inference.diagnostics
        );
        let binding = body
            .body
            .bindings
            .iter()
            .find_map(|(id, b)| (b.name.as_str() == "inferred").then_some(id))
            .expect("inferred binding");
        let ty = inference.binding_types.get(binding).expect("inferred type");
        let string_id = vlie_def::workspace_type_index(db.db()).lookup("java.lang", "String")[0];
        let integer_id = vlie_def::workspace_type_index(db.db()).lookup("java.lang", "Integer")[0];
        let TypeKind::Applied { args, .. } = ty.kind(db.db()) else {
            panic!("expected Pair<String, Integer>, got {ty:?}");
        };
        assert_eq!(args.len(), 2, "expected 2 type args, got {args:?}");
        assert!(
            matches!(
                args[0],
                TypeArg::Invariant(t)
                    if matches!(t.kind(db.db()), TypeKind::Applied { base, .. } if *base == string_id)
            ),
            "expected first type arg String, got {:?}",
            args[0]
        );
        assert!(
            matches!(
                args[1],
                TypeArg::Invariant(t)
                    if matches!(t.kind(db.db()), TypeKind::Applied { base, .. } if *base == integer_id)
            ),
            "expected second type arg Integer, got {:?}",
            args[1]
        );
    }
