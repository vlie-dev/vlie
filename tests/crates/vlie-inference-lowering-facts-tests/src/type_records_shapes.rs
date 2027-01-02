// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Semantic type shapes, nullability, depth bounds, and statement/qualifier filtering.

use std::sync::Arc;

use vlie_core::type_record::{
    SemanticArgument, SemanticShape, SemanticType, TypeNullability, TypePosition, TypeRole,
    TypeVariance,
};
use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
use vlie_hir_queries::{
    DefId, DefKind, Expr, ExprTypeMap, FunctionLoc, InferenceExtras, InferenceResult, SparseMap,
    TypeName,
};
use vlie_inference_context::state::{BodyInferenceWithFacts, BodyLoweringFacts};
use vlie_salsa::{Db, DeclOrigin, FqName, Language, TypeId};
use vlie_type_model::{InferVarFlavour, InferVarId, Nullability, PrimitiveType, Type, TypeKind};

use crate::type_records_harness::{
    kotlin_nominal, record_at, records, records_at, with_body_facts,
};

#[test]
fn java_array_is_structural_while_kotlin_primitive_array_is_nominal() {
    let java = "class A { int[] f() { return arrayValue; } }";
    let kotlin = "fun f(): IntArray = arrayValue";
    let java_records = records(Language::Java, java);
    let kotlin_records = records(Language::Kotlin, kotlin);
    let java_ty = &record_at(&java_records, java, "arrayValue", TypeRole::Expression).ty;
    let kotlin_ty = &record_at(&kotlin_records, kotlin, "arrayValue", TypeRole::Expression).ty;
    assert_eq!(
        java_ty.shape,
        SemanticShape::Array {
            element: Box::new(SemanticType::new(
                SemanticShape::Primitive { name: "int".into() },
                TypeNullability::NotNull
            ))
        }
    );
    assert_eq!(java_ty.nullability, TypeNullability::Unknown);
    assert_eq!(
        kotlin_ty.shape,
        SemanticShape::Nominal {
            name: "kotlin.IntArray".into(),
            arguments: Vec::new(),
            outer: None
        }
    );
    assert_eq!(kotlin_ty.nullability, TypeNullability::NotNull);
}

#[test]
fn platform_type_preserves_both_nullability_bounds_in_kotlin() {
    let text = "fun f(): Any = platformValue";
    let result = records(Language::Kotlin, text);
    let ty = &record_at(&result, text, "platformValue", TypeRole::Expression).ty;
    let nominal = SemanticShape::Nominal {
        name: "kotlin.String".into(),
        arguments: Vec::new(),
        outer: None,
    };
    assert_eq!(
        ty.shape,
        SemanticShape::Flexible {
            lower: Box::new(SemanticType::new(nominal.clone(), TypeNullability::NotNull)),
            upper: Box::new(SemanticType::new(nominal, TypeNullability::Nullable)),
        }
    );
    assert_eq!(ty.nullability, TypeNullability::Unknown);
}

#[test]
fn projections_keep_their_variance_and_function_records_keep_receiver_and_suspend() {
    let text = "fun f(): Any = projectedValue";
    let result = records(Language::Kotlin, text);
    let ty = &record_at(&result, text, "projectedValue", TypeRole::Expression).ty;
    let kotlin_int = kotlin_nominal("kotlin.Int", &[]);
    let kotlin_long = kotlin_nominal("kotlin.Long", &[]);
    assert_eq!(
        ty.shape,
        SemanticShape::Nominal {
            name: "example.Box".into(),
            arguments: vec![
                SemanticArgument {
                    variance: TypeVariance::Out,
                    ty: Some(kotlin_int.clone())
                },
                SemanticArgument {
                    variance: TypeVariance::In,
                    ty: Some(kotlin_long.clone())
                },
                SemanticArgument {
                    variance: TypeVariance::Star,
                    ty: None
                },
            ],
            outer: None,
        }
    );
    assert_eq!(ty.nullability, TypeNullability::Nullable);
    let text = "fun f(): Any = functionValue";
    let result = records(Language::Kotlin, text);
    let ty = &record_at(&result, text, "functionValue", TypeRole::Expression).ty;
    let SemanticShape::Function {
        parameters,
        result,
        receiver,
        suspend,
    } = &ty.shape
    else {
        panic!("expected a structural function type, got {ty:?}");
    };
    assert_eq!(parameters, &[kotlin_int]);
    assert_eq!(**result, kotlin_long);
    assert!(*suspend);
    assert!(matches!(
        receiver.as_deref().map(|ty| &ty.shape),
        Some(SemanticShape::Flexible { .. })
    ));
}

#[test]
fn semantic_records_preserve_intersections_explicit_flexibility_and_outer_arguments() {
    let text = "fun f(): Any = intersectionValue";
    let observed = records(Language::Kotlin, text);
    let intersection = &record_at(&observed, text, "intersectionValue", TypeRole::Expression).ty;
    let nominal = |name: &str, nullability| {
        SemanticType::new(
            SemanticShape::Nominal {
                name: name.into(),
                arguments: Vec::new(),
                outer: None,
            },
            nullability,
        )
    };
    let alpha = nominal("example.Alpha", TypeNullability::NotNull);
    let beta = nominal("example.Beta", TypeNullability::NotNull);
    assert_eq!(
        intersection.shape,
        SemanticShape::Intersection {
            types: vec![alpha.clone(), beta]
        }
    );

    let text = "fun f(): Any = flexibleValue";
    let observed = records(Language::Kotlin, text);
    assert_eq!(
        record_at(&observed, text, "flexibleValue", TypeRole::Expression)
            .ty
            .shape,
        SemanticShape::Flexible {
            lower: Box::new(alpha),
            upper: Box::new(nominal("example.Beta", TypeNullability::Nullable)),
        }
    );

    let text = "fun f(): Any = innerValue";
    let observed = records(Language::Kotlin, text);
    let shape = &record_at(&observed, text, "innerValue", TypeRole::Expression)
        .ty
        .shape;
    let SemanticShape::Nominal {
        arguments, outer, ..
    } = shape
    else {
        panic!("missing nested class shape: {shape:?}");
    };
    assert_eq!(
        arguments,
        &[SemanticArgument {
            variance: TypeVariance::Invariant,
            ty: Some(nominal("kotlin.Int", TypeNullability::NotNull))
        }]
    );
    assert_eq!(
        outer.as_deref(),
        Some(&nominal("example.Box", TypeNullability::NotNull))
    );
}

#[test]
fn captures_keep_kotlin_bottom_but_java_omits_bottom_lower_bound() {
    let java = "class A { Object f() { return capturedValue; } }";
    let kotlin = "fun f(): Any = capturedValue";
    let java_records = records(Language::Java, java);
    let kotlin_records = records(Language::Kotlin, kotlin);
    let java = &record_at(&java_records, java, "capturedValue", TypeRole::Expression).ty;
    let kotlin = &record_at(
        &kotlin_records,
        kotlin,
        "capturedValue",
        TypeRole::Expression,
    )
    .ty;
    assert!(
        matches!(&java.shape, SemanticShape::Captured { lower: None, upper }
        if matches!(&upper.shape, SemanticShape::Nominal { name, .. } if name == "java.lang.String"))
    );
    assert!(
        matches!(&kotlin.shape, SemanticShape::Captured { lower: Some(lower), upper }
        if lower.shape == SemanticShape::Bottom && matches!(upper.shape, SemanticShape::Flexible { .. }))
    );
}

#[test]
fn multiline_coordinates_and_recovery_types_remain_distinct() {
    let text = "fun f(): Any {\n    /* 🧪 */ errorValue\n    unitValue\n    parameterValue\n    return referenceArray\n}";
    let observed = records(Language::Kotlin, text);
    let error = record_at(&observed, text, "errorValue", TypeRole::Expression);
    assert_eq!(
        error.range.start,
        TypePosition {
            line: 2,
            column: 14
        }
    );
    assert_eq!(error.ty.shape, SemanticShape::Error);
    let unit = record_at(&observed, text, "unitValue", TypeRole::Expression);
    assert!(matches!(&unit.ty.shape, SemanticShape::Nominal { name, .. } if name == "kotlin.Unit"));
    let parameter = record_at(&observed, text, "parameterValue", TypeRole::Expression);
    assert_eq!(
        parameter.ty.shape,
        SemanticShape::TypeParameter { name: "T3".into() }
    );
    assert_eq!(parameter.ty.nullability, TypeNullability::Unknown);
    let array = record_at(&observed, text, "referenceArray", TypeRole::Expression);
    assert!(
        matches!(&array.ty.shape, SemanticShape::Nominal { name, arguments, .. }
        if name == "kotlin.Array" && arguments.len() == 1
        && arguments[0].variance == TypeVariance::Invariant
        && matches!(arguments[0].ty.as_ref().map(|t| &t.shape), Some(SemanticShape::Flexible { .. })))
    );
}

#[test]
fn java_type_qualifiers_are_not_expression_values() {
    let text = "class A { int f() { return typeQualifier.selected(17); } }";
    let observed = records(Language::Java, text);
    let start = text.find("typeQualifier").unwrap() as u32 + 1;
    let end = start + "typeQualifier".len() as u32;
    assert!(!observed.iter().any(|r| r.role == TypeRole::Expression
        && r.range.start.column == start
        && r.range.end.column == end));
    record_at(
        &observed,
        text,
        "typeQualifier.selected(17)",
        TypeRole::Signature,
    );
}

#[test]
fn anonymous_records_keep_parameterized_direct_supertypes() {
    let kotlin = "interface Ancestor\nopen class Parent<T> : Ancestor\ninterface Marker\nfun f(): Any = object : Parent<Int>(), Marker {}";
    let records_kotlin = records(Language::Kotlin, kotlin);
    let ty = &record_at(
        &records_kotlin,
        kotlin,
        "object : Parent<Int>(), Marker {}",
        TypeRole::Expression,
    )
    .ty;
    let int = kotlin_nominal("kotlin.Int", &[]);
    let mut direct = vec![
        kotlin_nominal("Parent", &[int]),
        kotlin_nominal("Marker", &[]),
    ];
    direct.sort();
    assert_eq!(
        ty,
        &SemanticType::new(
            SemanticShape::Anonymous { types: direct },
            TypeNullability::NotNull
        )
    );

    let java = "class Payload {} class Base<T> {} class A { Object f() { return new Base<Payload>() {}; } }";
    let observed = records(Language::Java, java);
    let ty = &record_at(
        &observed,
        java,
        "new Base<Payload>() {}",
        TypeRole::Expression,
    )
    .ty;
    let payload = SemanticType::new(
        SemanticShape::Nominal {
            name: "Payload".into(),
            arguments: Vec::new(),
            outer: None,
        },
        TypeNullability::Unknown,
    );
    let base = SemanticType::new(
        SemanticShape::Nominal {
            name: "Base".into(),
            arguments: vec![SemanticArgument {
                variance: TypeVariance::Invariant,
                ty: Some(payload),
            }],
            outer: None,
        },
        TypeNullability::Unknown,
    );
    assert_eq!(
        ty,
        &SemanticType::new(
            SemanticShape::Anonymous { types: vec![base] },
            TypeNullability::Unknown
        )
    );
}

#[test]
fn recursive_capture_record_expands_bound_once_and_preserves_capture_identity() {
    let text = "class Box<T extends Box<T>> {} class A { Object f() { return recursiveCapture; } }";
    let observed = records(Language::Java, text);
    let ty = &record_at(&observed, text, "recursiveCapture", TypeRole::Expression).ty;
    assert_eq!(
        ty,
        &SemanticType::new(
            SemanticShape::Captured {
                lower: None,
                upper: Box::new(SemanticType::new(
                    SemanticShape::Nominal {
                        name: "Box".into(),
                        arguments: vec![SemanticArgument {
                            variance: TypeVariance::Invariant,
                            ty: Some(SemanticType::new(
                                SemanticShape::CaptureRef,
                                TypeNullability::Unknown
                            )),
                        }],
                        outer: None,
                    },
                    TypeNullability::Unknown
                )),
            },
            TypeNullability::Unknown
        )
    );
}

#[test]
fn unsigned_and_signed_contextual_integer_records_use_distinct_default_classes() {
    for (spelling, name) in [
        ("unsignedLiteral", "kotlin.UInt"),
        ("signedLiteral", "kotlin.Int"),
    ] {
        let text = format!("fun f(): Any = {spelling}");
        let observed = records(Language::Kotlin, &text);
        assert_eq!(
            record_at(&observed, &text, spelling, TypeRole::Expression).ty,
            kotlin_nominal(name, &[])
        );
    }
}

#[test]
fn kotlin_local_class_platform_array_and_resolved_nullable_type_parameters_keep_semantic_shape() {
    fn specialized_shapes<'db>(
        db: &'db dyn Db,
        function: FunctionLoc<'db>,
    ) -> BodyInferenceWithFacts<'db> {
        let body = &vlie_hir_queries::function_body(db, function).body;
        let view = ClassViewKey::of_file(db, function.file(db));
        let box_id = resolve_type_id_in_view(db, view, "", "Box").expect("Box");
        let string = Type::new(
            db,
            TypeKind::Applied {
                base: TypeId::new(
                    db,
                    DeclOrigin::Error,
                    FqName::from_segments("java.lang", &["String"]),
                ),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let local_id = TypeId::new(
            db,
            DeclOrigin::Local {
                file: function.file(db),
                top_level: Some(0),
                nesting: Box::new([]),
                owner: vlie_salsa::BodyOwner::Member(0),
                inner: Box::new([]),
                local_index: 0,
            },
            FqName::from_segments("", &["f", "Local"]),
        );
        let slots = body
            .exprs
            .iter()
            .map(|(_, expr)| {
                let Expr::Path(path) = expr else {
                    return None;
                };
                match path.segments.last().map(|s| s.as_str()) {
                    Some("localClass") => Some(Type::new(
                        db,
                        TypeKind::Applied {
                            base: local_id,
                            args: Box::new([]),
                            outer: None,
                        },
                        Nullability::NotNull,
                    )),
                    Some("platformArray") => {
                        Some(Type::new(db, TypeKind::Array(string), Nullability::Unknown))
                    }
                    Some("resolvedParam") => Some(Type::new(
                        db,
                        TypeKind::TypeParam {
                            owner: box_id,
                            index: 0,
                        },
                        Nullability::Nullable,
                    )),
                    Some("inferVarValue") => Some(Type::new(
                        db,
                        TypeKind::InferVar {
                            id: InferVarId(1),
                            flavour: InferVarFlavour::Invocation,
                        },
                        Nullability::NotNull,
                    )),
                    Some("voidValue") => Some(Type::new_unit(db)),
                    Some("javaLowerCapture") => Some(Type::new(
                        db,
                        TypeKind::Captured {
                            owner: box_id,
                            index: 0,
                            upper: string,
                            lower: Some(string),
                            site: vlie_type_model::CaptureSite::Expression(0),
                            siblings: Box::new([]),
                        },
                        Nullability::Unknown,
                    )),
                    _ => None,
                }
            })
            .collect();
        BodyInferenceWithFacts {
            result: Arc::new(InferenceResult::new(
                ExprTypeMap::from_slots(slots),
                SparseMap::empty(),
                SparseMap::empty(),
                SparseMap::empty(),
                SparseMap::empty(),
                Vec::new(),
                InferenceExtras::default(),
            )),
            facts: Arc::new(BodyLoweringFacts::empty()),
        }
    }

    with_body_facts(specialized_shapes, || {
        let kt = "class Box<Elem>\n\
                  fun f(): Any { localClass; platformArray; resolvedParam; return inferVarValue }";
        let observed = records(Language::Kotlin, kt);
        assert_eq!(
            record_at(&observed, kt, "localClass", TypeRole::Expression).ty,
            kotlin_nominal("<local>.f.Local", &[])
        );
        let plat_arr = &record_at(&observed, kt, "platformArray", TypeRole::Expression).ty;
        assert!(matches!(
            &plat_arr.shape,
            SemanticShape::Flexible { lower, upper }
            if matches!(&lower.shape, SemanticShape::Nominal { name, .. } if name == "kotlin.Array")
                && lower.nullability == TypeNullability::NotNull
                && upper.nullability == TypeNullability::Nullable
        ));
        let param = &record_at(&observed, kt, "resolvedParam", TypeRole::Expression).ty;
        assert_eq!(
            param.shape,
            SemanticShape::TypeParameter {
                name: "Elem".into()
            }
        );
        assert_eq!(param.nullability, TypeNullability::Nullable);
        assert_eq!(
            record_at(&observed, kt, "inferVarValue", TypeRole::Expression)
                .ty
                .shape,
            SemanticShape::Error
        );

        let java = "class Box<Elem> {}\n\
                    class A { Object f() { voidValue; return javaLowerCapture; } }";
        let observed = records(Language::Java, java);
        assert_eq!(
            record_at(&observed, java, "voidValue", TypeRole::Expression)
                .ty
                .shape,
            SemanticShape::Void
        );
        let cap = &record_at(&observed, java, "javaLowerCapture", TypeRole::Expression).ty;
        assert!(matches!(
            &cap.shape,
            SemanticShape::Captured {
                lower: Some(lower),
                upper
            } if matches!(&lower.shape, SemanticShape::Nominal { name, .. } if name == "java.lang.String")
                && matches!(&upper.shape, SemanticShape::Nominal { name, .. } if name == "java.lang.String")
        ));
    });
}

#[test]
fn deeply_nested_type_hits_depth_cap_as_error_without_overflow() {
    fn deep_array_type<'db>(
        db: &'db dyn Db,
        function: FunctionLoc<'db>,
    ) -> BodyInferenceWithFacts<'db> {
        let body = &vlie_hir_queries::function_body(db, function).body;
        let mut ty = Type::new_primitive(db, PrimitiveType::Int);
        for _ in 0..520 {
            ty = Type::new(db, TypeKind::Array(ty), Nullability::NotNull);
        }
        let slots = body
            .exprs
            .iter()
            .map(|(_, expr)| matches!(expr, Expr::Path(_)).then_some(ty))
            .collect();
        BodyInferenceWithFacts {
            result: Arc::new(InferenceResult::new(
                ExprTypeMap::from_slots(slots),
                SparseMap::empty(),
                SparseMap::empty(),
                SparseMap::empty(),
                SparseMap::empty(),
                Vec::new(),
                InferenceExtras::default(),
            )),
            facts: Arc::new(BodyLoweringFacts::empty()),
        }
    }

    with_body_facts(deep_array_type, || {
        let text = "class A { Object f() { return deep; } }";
        let observed = records(Language::Java, text);
        let mut cursor = &record_at(&observed, text, "deep", TypeRole::Expression).ty;
        let mut depth = 0usize;
        while let SemanticShape::Array { element } = &cursor.shape {
            cursor = element;
            depth += 1;
        }
        assert_eq!(depth, 512);
        assert_eq!(cursor.shape, SemanticShape::Error);
    });
}

#[test]
fn java_and_kotlin_statements_package_qualifiers_and_kotlin_singletons_filter_correctly() {
    fn qualifier_and_statement_facts<'db>(
        db: &'db dyn Db,
        function: FunctionLoc<'db>,
    ) -> BodyInferenceWithFacts<'db> {
        let body = &vlie_hir_queries::function_body(db, function).body;
        let view = ClassViewKey::of_file(db, function.file(db));
        let int = Type::new_primitive(db, PrimitiveType::Int);
        let mut path_resolutions = Vec::new();
        let mut type_names = Vec::new();
        let singleton_id = resolve_type_id_in_view(db, view, "", "Singleton");
        let regular_id = resolve_type_id_in_view(db, view, "", "Regular");
        let unit_id = TypeId::new(
            db,
            DeclOrigin::Error,
            FqName::from_segments("kotlin", &["Unit"]),
        );
        let slots = body
            .exprs
            .iter()
            .map(|(id, expr)| {
                if let Expr::Path(path) = expr {
                    match path.segments.last().map(|s| s.as_str()) {
                        Some("pkg") => {
                            path_resolutions.push((
                                id,
                                DefId::new(DefKind::Package(vlie_salsa::Name::new(
                                    db,
                                    smol_str::SmolStr::new_static("pkg"),
                                ))),
                            ));
                        }
                        Some("Singleton") => {
                            if let Some(tid) = singleton_id {
                                type_names.push((id, TypeName::Type(tid)));
                                return Some(Type::new(
                                    db,
                                    TypeKind::Applied {
                                        base: tid,
                                        args: Box::new([]),
                                        outer: None,
                                    },
                                    Nullability::NotNull,
                                ));
                            }
                        }
                        Some("Unit") => {
                            type_names.push((id, TypeName::Type(unit_id)));
                            return Some(Type::new_unit(db));
                        }
                        Some("Regular") => {
                            if let Some(tid) = regular_id {
                                type_names.push((id, TypeName::Type(tid)));
                            }
                        }
                        _ => {}
                    }
                }
                Some(int)
            })
            .collect();
        BodyInferenceWithFacts {
            result: Arc::new(InferenceResult::new(
                ExprTypeMap::from_slots(slots),
                SparseMap::empty(),
                SparseMap::from_entries(path_resolutions),
                SparseMap::empty(),
                SparseMap::empty(),
                Vec::new(),
                InferenceExtras {
                    type_names: SparseMap::from_entries(type_names),
                    ..InferenceExtras::default()
                },
            )),
            facts: Arc::new(BodyLoweringFacts::empty()),
        }
    }

    with_body_facts(qualifier_and_statement_facts, || {
        let java = "class A {\n\
                        int f(int x, int[] xs, Object lock) {\n\
                            for (int v : xs) { continue; }\n\
                            try { assert true; } catch (RuntimeException e) { throw e; }\n\
                            switch (x) { default: break; }\n\
                            int res = switch (x) { default -> { yield 1; } };\n\
                            return pkg.x == 0 ? res : 0;\n\
                        }\n\
                    }";
        let observed = records(Language::Java, java);
        for stmt in [
            "for (int v : xs) { continue; }",
            "continue;",
            "try { assert true; } catch (RuntimeException e) { throw e; }",
            "assert true;",
            "throw e;",
            "switch (x) { default: break; }",
            "break;",
            "yield 1;",
        ] {
            assert!(
                records_at(&observed, java, stmt, TypeRole::Expression).is_empty(),
                "Java statement `{stmt}` must not emit Expression"
            );
        }
        record_at(
            &observed,
            java,
            "switch (x) { default -> { yield 1; } }",
            TypeRole::Expression,
        );
        assert!(records_at(&observed, java, "pkg", TypeRole::Expression).is_empty());

        let kt = "fun f(xs: Any): Any {\n\
                      for (x in xs) {}\n\
                      while (false) {}\n\
                      do {} while (false)\n\
                      class LocalClass\n\
                      val a = Singleton\n\
                      val b = Unit\n\
                      val c = Regular.x\n\
                      val d = pkg.x\n\
                      return a\n\
                  }\n\
                  object Singleton\n\
                  class Regular";
        let observed = records(Language::Kotlin, kt);
        for stmt in [
            "for (x in xs) {}",
            "while (false) {}",
            "do {} while (false)",
            "class LocalClass",
        ] {
            assert!(
                records_at(&observed, kt, stmt, TypeRole::Expression).is_empty(),
                "Kotlin statement `{stmt}` must not emit Expression"
            );
        }
        // Kotlin singletons (`object` and `kotlin.Unit`) remain expression values.
        assert_eq!(
            record_at(&observed, kt, "Singleton", TypeRole::Expression).ty,
            kotlin_nominal("Singleton", &[])
        );
        assert_eq!(
            record_at(&observed, kt, "Unit", TypeRole::Expression).ty,
            kotlin_nominal("kotlin.Unit", &[])
        );
        // Regular class and package qualifiers are suppressed.
        assert!(records_at(&observed, kt, "Regular", TypeRole::Expression).is_empty());
        assert!(records_at(&observed, kt, "pkg", TypeRole::Expression).is_empty());
    });
}
