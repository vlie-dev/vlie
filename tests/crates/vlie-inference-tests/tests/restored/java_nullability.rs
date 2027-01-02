// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-inference-bodies/src/java_nullability/tests.rs`.

// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::prelude::*;
use vlie_core::JavaTypePositions;
use vlie_salsa::FqName;
use vlie_test_mocks::TestDb;

use crate::infer_compat::java_nullability::*;

#[test]
fn null_marked_keeps_a_bare_variable_distinct_from_explicit_non_null() {
    let mut fixture = TestDb::new();
    let (_, java) = fixture.add_java("class Bound {} class Box<T, U extends Bound> {}");
    let (file, kotlin) = fixture.add_kotlin("fun f() {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let func = vlie_hir_queries::FunctionLoc::of_member(
        db,
        kotlin,
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let ctx = InferenceContext::new(
        db,
        func,
        vlie_hir_queries::function_body(db, func),
        vlie_name_resolution::file_import_map(db, file),
    );
    let owner = TypeId::new(
        db,
        DeclOrigin::Source(java),
        FqName::from_segments("", &["Box"]),
    );
    let variable = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::Unknown,
    );
    let strict = JavaQualifier {
        value: JavaNullness::NonNull,
        for_warning: false,
    };
    let marked = JavaScopeDefault {
        nullness: strict,
        positions: JavaTypePositions::ALL,
        keeps_type_variables: true,
    };
    let enhance = |ty, nullness, default, bounds| {
        Qualifiers {
            nullness,
            read_only: None,
        }
        .apply(
            ctx.nullability_scope(),
            ty,
            Some(&default),
            bounds,
            Flexibility::default(),
        )
        .ty
    };
    let bare = variable.with_top_nullability(db, Nullability::NotNull);
    let non_null = crate::infer_compat::kotlin_view::definitely_non_null(db, ctx.view, variable);
    let warn = JavaQualifier {
        for_warning: true,
        ..strict
    };
    let jsr305 = JavaScopeDefault {
        keeps_type_variables: false,
        ..marked
    };
    let warn_marked = JavaScopeDefault {
        nullness: warn,
        ..marked
    };
    for bounds in [VariableBounds::Annotated, VariableBounds::Bare] {
        assert_eq!(enhance(variable, None, marked, bounds), bare);
        assert_eq!(enhance(variable, None, warn_marked, bounds), variable);
        assert_eq!(enhance(variable, None, jsr305, bounds), non_null);
        assert_eq!(enhance(variable, Some(strict), marked, bounds), non_null);
        let warned = enhance(variable, Some(warn), marked, bounds);
        assert_eq!(warned.without_warning_enhancement(db), variable);
        assert_eq!(warned.enhanced_for_warning(db), non_null);
    }
    let bounded = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 1 },
        Nullability::Unknown,
    );
    assert_eq!(
        enhance(bounded, None, marked, VariableBounds::Annotated),
        crate::infer_compat::kotlin_view::definitely_non_null(db, ctx.view, bounded)
    );
}
