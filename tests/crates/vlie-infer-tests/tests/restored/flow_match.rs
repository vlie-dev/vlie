// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/flow_match.rs`.

use crate::prelude::*;
    use vlie_def::{ClassViewKey, resolve_type_id_in_view};
    use vlie_salsa::TestDb;

    use crate::infer_compat::flow_match::*;

    #[test]
    fn negated_non_null_type_test_does_not_cover_null_case() {
        let (mut db, sf) = TestDb::single_kotlin("sealed class Base\nclass Sub : Base()");
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, sf.file_id(db));
        let base_id = resolve_type_id_in_view(db, view, "", "Base").expect("Base");
        let non_null_base = Type::new(
            db,
            TypeKind::Applied {
                base: base_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let nullable_base = Type::new(
            db,
            TypeKind::Applied {
                base: base_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::Nullable,
        );
        let mut checker = SubtypeChecker::new(db, view);
        assert!(!covers(
            db,
            &mut checker,
            WhenCase::Null,
            WhenCondition::Type {
                ty: non_null_base,
                negated: true,
            },
        ));
        assert!(!covers(
            db,
            &mut checker,
            WhenCase::Null,
            WhenCondition::Type {
                ty: nullable_base,
                negated: true,
            },
        ));
        assert!(covers(
            db,
            &mut checker,
            WhenCase::Null,
            WhenCondition::Type {
                ty: nullable_base,
                negated: false,
            },
        ));
        assert!(!covers(
            db,
            &mut checker,
            WhenCase::Null,
            WhenCondition::Type {
                ty: non_null_base,
                negated: false,
            },
        ));
    }

    #[test]
    fn cyclic_sealed_hierarchy_does_not_duplicate_root() {
        let (mut db, sf) = TestDb::single_java(
            "sealed class A extends B permits B {}\nsealed class B extends A permits A {}",
        );
        db.seal_workspace();
        let db = db.db();
        let file = sf.file_id(db);
        let view = ClassViewKey::of_file(db, file);
        let a_id = resolve_type_id_in_view(db, view, "", "A").expect("A");
        let a_ty = Type::new(
            db,
            TypeKind::Applied {
                base: a_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let WhenDomain::Cases(cases) = when_cases(db, file, a_ty) else {
            panic!("expected finite sealed cases");
        };
        assert_eq!(
            cases
                .iter()
                .filter(|&&case| case == WhenCase::Class(a_id))
                .count(),
            1,
            "cyclic sealed hierarchy duplicated root in {cases:?}"
        );
    }

    #[test]
    fn deep_or_pattern_checks_without_stack_overflow() {
        let mut body = Body::default();
        let mut wild_or = body.pats.alloc(Pat::Wild);
        for _ in 0..20_000 {
            wild_or = body.pats.alloc(Pat::Or(Box::new([wild_or])));
        }
        assert!(has_default_pat(&body, wild_or));
        assert!(!has_pattern_or_null_label(&body, wild_or));

        let mut test_or = body.pats.alloc(Pat::TypeTest {
            type_ref: vlie_def::TypeRef::Error,
            binding: None,
            negated: false,
        });
        for _ in 0..20_000 {
            test_or = body.pats.alloc(Pat::Or(Box::new([test_or])));
        }
        assert!(has_pattern_or_null_label(&body, test_or));
        assert!(!has_default_pat(&body, test_or));
    }
