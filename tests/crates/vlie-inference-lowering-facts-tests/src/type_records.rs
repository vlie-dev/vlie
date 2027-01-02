// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_core::type_record::{
    SemanticArgument, SemanticShape, SemanticType, TypeNullability, TypePosition, TypeRecord,
    TypeRole, TypeVariance,
};
use vlie_hir_queries::{
    CompoundAssignOperator, DefId, DefKind, Expr, ExprTypeMap, FunctionLoc, InferenceExtras,
    InferenceResult, LiteralKind, MemberId, SolvedTypeArgs, SparseMap, SparseSet, TypeName,
};
use vlie_inference_context::state::{
    BodyInferenceWithFacts, BodyLoweringFacts, LoweringInvocation, LoweringReferenceSite,
};
use vlie_inference_context::walk_query_hooks::LoweringInferenceProvider;
use vlie_inference_lowering_facts::type_records::collect_file;
use vlie_salsa::{Db, DeclOrigin, FqName, Language, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::{
    CaptureBounds, CaptureSite, IntegerConstant, Nullability, PrimitiveType, Type, TypeArg,
    TypeKind,
};

// Provide attributed types independently of the collector. Deliberately give
// the synthetic statement nodes types too, so suppression is observable.
fn attributed_types<'db>(
    db: &'db dyn Db,
    function: FunctionLoc<'db>,
) -> BodyInferenceWithFacts<'db> {
    let body = &vlie_hir_queries::function_body(db, function).body;
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let long = Type::new_primitive(db, PrimitiveType::Long);
    let named = |pkg, name, nullability| {
        Type::new(
            db,
            TypeKind::Applied {
                base: TypeId::new(db, DeclOrigin::Error, FqName::from_segments(pkg, &[name])),
                args: Box::new([]),
                outer: None,
            },
            nullability,
        )
    };
    let array = Type::new(db, TypeKind::Array(int), Nullability::NotNull);
    let box_id = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("example", &["Box"]),
    );
    let string = named("java.lang", "String", Nullability::Unknown);
    let view = vlie_declaration_index::ClassViewKey::of_file(db, function.file(db));
    let source_box = vlie_declaration_index::resolve_type_id_in_view(db, view, "", "Box");
    let mut assignment_targets = Vec::new();
    let mut argument_targets = Vec::new();
    let mut intrinsic_signatures = Vec::new();
    let mut method_type_args = Vec::new();
    let mut lambda_targets = Vec::new();
    let mut discarded_lambdas = Vec::new();
    let mut type_names = Vec::new();
    let mut invocations = Vec::new();
    let mut reference_sites = Vec::new();
    let mut functional_targets = Vec::new();
    let mut compound_operators = Vec::new();
    let invocation =
        |kind, params: Box<[Type<'db>]>, result, receiver, suspend| LoweringInvocation {
            member: DefId::new(kind),
            polymorphic_signature: false,
            vararg_element: None,
            unchecked_args: Box::new([]),
            unchecked_bound: false,
            polymorphic_cast_target: None,
            signature_parameters: Some(params),
            signature_result: Some(result),
            extension_receiver: receiver,
            suspend,
        };
    let slots = body
        .exprs
        .iter()
        .map(|(id, expr)| {
            let ty = match expr {
                Expr::Literal(literal) => match literal.kind {
                    LiteralKind::Bool(_) => Type::new_primitive(db, PrimitiveType::Boolean),
                    LiteralKind::Null => Type::new_never(db, Nullability::Unknown),
                    LiteralKind::Int(_) => {
                        assignment_targets.push((id, long));
                        int
                    }
                    LiteralKind::Long(_) => long,
                    LiteralKind::String(_) => string,
                    _ => Type::new_error(db),
                },
                Expr::UnaryOp { .. }
                | Expr::Block { .. }
                | Expr::Return { .. }
                | Expr::If { .. }
                | Expr::Loop { .. } => int,
                Expr::StringConcat(_)
                | Expr::BinaryOp {
                    op: vlie_hir_queries::BinaryOp::Add,
                    ..
                } => string,
                Expr::Lambda { params, .. }
                    if params.is_empty()
                        && db
                            .lookup_file(function.file(db))
                            .is_some_and(|source| source.language(db) == Language::Java) =>
                {
                    intrinsic_signatures.push((
                        id,
                        Type::new(
                            db,
                            TypeKind::Function {
                                receiver: None,
                                params: Box::new([int]),
                                ret: long,
                                suspend: false,
                            },
                            Nullability::Unknown,
                        ),
                    ));
                    Type::new(
                        db,
                        TypeKind::Function {
                            receiver: None,
                            params: Box::new([]),
                            ret: int,
                            suspend: false,
                        },
                        Nullability::NotNull,
                    )
                }
                Expr::Lambda { .. } => {
                    lambda_targets.push((id, long));
                    if db
                        .lookup_file(function.file(db))
                        .is_some_and(|source| source.language(db).is_kotlin())
                    {
                        discarded_lambdas.push(id);
                    }
                    Type::new(
                        db,
                        TypeKind::Function {
                            receiver: None,
                            params: Box::new([int]),
                            ret: long,
                            suspend: false,
                        },
                        Nullability::NotNull,
                    )
                }
                Expr::PreIncrement { .. }
                | Expr::PostIncrement { .. }
                | Expr::PreDecrement { .. }
                | Expr::PostDecrement { .. } => {
                    intrinsic_signatures.push((
                        id,
                        Type::new(
                            db,
                            TypeKind::Function {
                                receiver: None,
                                params: Box::new([]),
                                ret: int,
                                suspend: false,
                            },
                            Nullability::NotNull,
                        ),
                    ));
                    int
                }
                Expr::CompoundAssign { target, .. } => {
                    let is_operator_value = match &body.exprs[*target] {
                        Expr::LocalRef(binding) => body.bindings[*binding].name == "operatorValue",
                        Expr::Path(path) => path
                            .segments
                            .last()
                            .is_some_and(|name| name == "operatorValue"),
                        _ => false,
                    };
                    if is_operator_value {
                        compound_operators.push((id, CompoundAssignOperator::Assign));
                        let unit = Type::new_unit(db);
                        let counter = vlie_declaration_index::resolve_type_id_in_view(
                            db, view, "", "Counter",
                        )
                        .expect("Counter");
                        invocations.push((
                            id,
                            invocation(
                                DefKind::Function(MemberId::new(counter, 0)),
                                Box::new([int]),
                                unit,
                                None,
                                false,
                            ),
                        ));
                    }
                    int
                }
                Expr::LocalRef(_) | Expr::Assign { .. } | Expr::Index { .. } => int,
                Expr::Spread(_) => {
                    assignment_targets.push((id, array));
                    array
                }
                Expr::ArrayNew { .. } | Expr::ArrayInit { .. } => array,
                Expr::NewAnonymous {
                    anonymous_type_id, ..
                } => Type::new(
                    db,
                    TypeKind::Applied {
                        base: *anonymous_type_id,
                        args: Box::new([]),
                        outer: None,
                    },
                    Nullability::NotNull,
                ),
                Expr::MethodRef { method_name, .. } => {
                    let (receiver, params, suspend, property, adapted) = match method_name.as_str()
                    {
                        "plain" => (None, vec![int], false, None, false),
                        "suspending" => (Some(int), vec![long], true, None, false),
                        "boundVal" => (None, vec![], false, Some(false), false),
                        "boundVar" => (None, vec![], false, Some(true), false),
                        "unboundVal" => (None, vec![int], false, Some(false), false),
                        "unboundVar" => (Some(int), vec![], false, Some(true), false),
                        "twoReceivers" => (Some(int), vec![long], false, Some(false), false),
                        "adapted" => (None, vec![int], false, None, true),
                        "adaptedProperty" => (None, vec![], false, Some(true), true),
                        "unrecorded" => (None, vec![int], false, None, false),
                        "alreadyReflective" => (None, vec![], false, Some(false), false),
                        _ => return None,
                    };
                    let grounded = Type::new(
                        db,
                        TypeKind::Function {
                            receiver,
                            params: params.into_boxed_slice(),
                            ret: long,
                            suspend,
                        },
                        Nullability::NotNull,
                    );
                    if method_name != "unrecorded" {
                        reference_sites.push((
                            id,
                            LoweringReferenceSite {
                                qualifier_type: receiver,
                                bound: method_name.starts_with("bound"),
                                name: method_name.clone(),
                                raw_qualifier: false,
                                kotlin_adapted: adapted,
                                kotlin_property_mutable: property,
                            },
                        ));
                    }
                    functional_targets.push((id, grounded));
                    if method_name == "alreadyReflective" {
                        named("kotlin.reflect", "KProperty", Nullability::NotNull)
                    } else {
                        grounded
                    }
                }
                Expr::New { .. } => {
                    invocations.push((
                        id,
                        invocation(
                            DefKind::Constructor(MemberId::new(box_id, 0)),
                            Box::new([]),
                            string,
                            None,
                            false,
                        ),
                    ));
                    Type::new(
                        db,
                        TypeKind::Applied {
                            base: box_id,
                            args: Box::new([TypeArg::Invariant(string)]),
                            outer: None,
                        },
                        Nullability::NotNull,
                    )
                }
                Expr::Call { method_name, .. } if method_name == "fallback" => {
                    let owner = source_box.expect("source Box declaration");
                    let mut selected = invocation(
                        DefKind::Function(MemberId::new(owner, 0)),
                        Box::new([]),
                        string,
                        None,
                        false,
                    );
                    selected.signature_parameters = None;
                    selected.signature_result = None;
                    invocations.push((id, selected));
                    string
                }
                Expr::Call { method_name, .. } if method_name == "extension" => {
                    invocations.push((
                        id,
                        invocation(
                            DefKind::Function(MemberId::new(box_id, 0)),
                            Box::new([long]),
                            long,
                            Some(int),
                            true,
                        ),
                    ));
                    int
                }
                Expr::Call {
                    method_name, args, ..
                } if method_name == "spreadCall" => {
                    let signature = Type::new(
                        db,
                        TypeKind::Function {
                            receiver: None,
                            params: Box::new([array]),
                            ret: int,
                            suspend: false,
                        },
                        Nullability::NotNull,
                    );
                    intrinsic_signatures.push((id, signature));
                    argument_targets.extend(args.iter().map(|arg| (*arg, array)));
                    int
                }
                Expr::Call {
                    method_name, args, ..
                } if method_name == "selected" => {
                    intrinsic_signatures.push((
                        id,
                        Type::new(
                            db,
                            TypeKind::Function {
                                receiver: None,
                                params: Box::new([long]),
                                ret: int,
                                suspend: false,
                            },
                            Nullability::NotNull,
                        ),
                    ));
                    method_type_args.push((
                        id,
                        SolvedTypeArgs {
                            owner: TypeId::new(
                                db,
                                DeclOrigin::Error,
                                FqName::from_segments("example", &["selected"]),
                            ),
                            args: Box::new([string, int]),
                        },
                    ));
                    argument_targets.extend(args.iter().map(|arg| (*arg, long)));
                    int
                }
                Expr::Path(path) => match path.segments.last().map(|name| name.as_str()) {
                    Some("arrayValue") => array,
                    Some("operatorValue") => Type::new(
                        db,
                        TypeKind::Applied {
                            base: vlie_declaration_index::resolve_type_id_in_view(
                                db, view, "", "Counter",
                            )
                            .expect("Counter"),
                            args: Box::new([]),
                            outer: None,
                        },
                        Nullability::NotNull,
                    ),
                    Some("boxValue") => Type::new(
                        db,
                        TypeKind::Applied {
                            base: source_box.expect("source Box declaration"),
                            args: Box::new([TypeArg::Invariant(string)]),
                            outer: None,
                        },
                        Nullability::NotNull,
                    ),
                    Some("typeQualifier") => {
                        type_names.push((id, TypeName::Type(box_id)));
                        named("example", "Box", Nullability::NotNull)
                    }
                    Some("referenceArray") => {
                        Type::new(db, TypeKind::Array(string), Nullability::NotNull)
                    }
                    Some("errorValue") => Type::new_error(db),
                    Some("unitValue") => Type::new_unit(db),
                    Some("parameterValue") => Type::new(
                        db,
                        TypeKind::TypeParam {
                            owner: box_id,
                            index: 3,
                        },
                        Nullability::NotNull,
                    ),
                    Some("intersectionValue") => Type::new(
                        db,
                        TypeKind::Intersection(Box::new([
                            named("example", "Alpha", Nullability::NotNull),
                            named("example", "Beta", Nullability::NotNull),
                        ])),
                        Nullability::NotNull,
                    ),
                    Some("flexibleValue") => Type::new(
                        db,
                        TypeKind::Flexible {
                            lower: named("example", "Alpha", Nullability::NotNull),
                            upper: named("example", "Beta", Nullability::Nullable),
                        },
                        Nullability::Unknown,
                    ),
                    Some("capturedValue") => Type::new(
                        db,
                        TypeKind::Captured {
                            owner: box_id,
                            index: 0,
                            upper: string,
                            lower: Some(Type::new_never(db, Nullability::Nullable)),
                            site: CaptureSite::Expression(0),
                            siblings: Box::new([]),
                        },
                        Nullability::Unknown,
                    ),
                    Some("recursiveCapture") => {
                        let owner = source_box.expect("source Box declaration");
                        let placeholder = Type::capture_self_placeholder(db, owner, 0);
                        let upper = Type::new(
                            db,
                            TypeKind::Applied {
                                base: owner,
                                args: Box::new([TypeArg::Invariant(placeholder)]),
                                outer: None,
                            },
                            Nullability::Unknown,
                        );
                        Type::capture_group(
                            db,
                            owner,
                            CaptureSite::Expression(0),
                            &[CaptureBounds {
                                index: 0,
                                upper,
                                lower: None,
                            }],
                            Nullability::Unknown,
                        )[0]
                    }
                    Some("unsignedLiteral") => Type::new(
                        db,
                        TypeKind::IntegerLiteral(IntegerConstant {
                            value: Some(23),
                            unsigned: true,
                        }),
                        Nullability::NotNull,
                    ),
                    Some("signedLiteral") => Type::new(
                        db,
                        TypeKind::IntegerLiteral(IntegerConstant {
                            value: Some(23),
                            unsigned: false,
                        }),
                        Nullability::NotNull,
                    ),
                    Some("innerValue") => Type::new(
                        db,
                        TypeKind::Applied {
                            base: TypeId::new(
                                db,
                                DeclOrigin::Error,
                                FqName::from_segments("example", &["Box", "Inner"]),
                            ),
                            args: Box::new([TypeArg::Invariant(int)]),
                            outer: Some(named("example", "Box", Nullability::NotNull)),
                        },
                        Nullability::NotNull,
                    ),
                    Some("platformValue") => string,
                    Some("projectedValue") => Type::new(
                        db,
                        TypeKind::Applied {
                            base: TypeId::new(
                                db,
                                DeclOrigin::Error,
                                FqName::from_segments("example", &["Box"]),
                            ),
                            args: Box::new([
                                TypeArg::Covariant(int),
                                TypeArg::Contravariant(long),
                                TypeArg::Star,
                            ]),
                            outer: None,
                        },
                        Nullability::Nullable,
                    ),
                    Some("functionValue") => Type::new(
                        db,
                        TypeKind::Function {
                            receiver: Some(string),
                            params: Box::new([int]),
                            ret: long,
                            suspend: true,
                        },
                        Nullability::NotNull,
                    ),
                    _ => return None,
                },
                _ => return None,
            };
            Some(ty)
        })
        .collect();
    let bindings = SparseMap::from_entries(
        body.bindings
            .iter()
            .filter(|(_, binding)| matches!(binding.name.as_str(), "local" | "x"))
            .map(|(id, _)| (id, int))
            .collect(),
    );
    let result = InferenceResult::new(
        ExprTypeMap::from_slots(slots),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        bindings,
        Vec::new(),
        InferenceExtras {
            discarded_lambda_values: SparseSet::from_keys(discarded_lambdas),
            compound_assign_operators: SparseMap::from_entries(compound_operators),
            type_names: SparseMap::from_entries(type_names),
            ..InferenceExtras::default()
        },
    );
    let mut facts = BodyLoweringFacts::empty();
    facts.invocations = SparseMap::from_entries(invocations);
    facts.reference_sites = SparseMap::from_entries(reference_sites);
    facts.functional_targets = SparseMap::from_entries(functional_targets);
    facts.assignment_targets = SparseMap::from_entries(assignment_targets);
    facts.argument_targets = argument_targets.into_boxed_slice();
    facts.intrinsic_signatures = SparseMap::from_entries(intrinsic_signatures);
    facts.method_type_args = SparseMap::from_entries(method_type_args);
    facts.lambda_targets = SparseMap::from_entries(lambda_targets);
    BodyInferenceWithFacts {
        result: Arc::new(result),
        facts: Arc::new(facts),
    }
}

inventory::submit! {
    LoweringInferenceProvider { body_inference_with_facts: attributed_types }
}

fn records(language: Language, text: &str) -> Vec<TypeRecord> {
    let mut fixture = TestDb::new();
    let (source, _) = fixture.add_file_lang(text, language);
    fixture.seal_workspace();
    collect_file(fixture.db(), source, "example".into(), text)
}

fn records_at<'a>(
    records: &'a [TypeRecord],
    text: &str,
    spelling: &str,
    role: TypeRole,
) -> Vec<&'a TypeRecord> {
    let start = text.find(spelling).expect("written source span");
    let position = |offset: usize| {
        let prefix = &text[..offset];
        TypePosition {
            line: prefix.bytes().filter(|&b| b == b'\n').count() as u32 + 1,
            column: prefix.rsplit('\n').next().unwrap().encode_utf16().count() as u32 + 1,
        }
    };
    records
        .iter()
        .filter(|record| {
            record.role == role
                && record.range.start == position(start)
                && record.range.end == position(start + spelling.len())
        })
        .collect()
}

fn record_at<'a>(
    records: &'a [TypeRecord],
    text: &str,
    spelling: &str,
    role: TypeRole,
) -> &'a TypeRecord {
    let matching = records_at(records, text, spelling, role);
    assert_eq!(
        matching.len(),
        1,
        "expected one {role:?} for {spelling}: {matching:?}"
    );
    matching[0]
}

fn kotlin_reflection_records(text: &str) -> Vec<TypeRecord> {
    let mut fixture = TestDb::new();
    fixture.add_kotlin(
        "package kotlin.reflect
         interface KFunction1<P, R>
         interface KSuspendFunction2<P, Q, R>
         interface KProperty0<R>
         interface KMutableProperty0<R>
         interface KProperty1<P, R>
         interface KMutableProperty1<P, R>",
    );
    let (source, _) = fixture.add_kotlin(text);
    fixture.seal_workspace();
    collect_file(fixture.db(), source, "example".into(), text)
}

fn kotlin_nominal(name: &str, arguments: &[SemanticType]) -> SemanticType {
    SemanticType::new(
        SemanticShape::Nominal {
            name: name.into(),
            arguments: arguments
                .iter()
                .cloned()
                .map(|ty| SemanticArgument {
                    variance: TypeVariance::Invariant,
                    ty: Some(ty),
                })
                .collect(),
            outer: None,
        },
        TypeNullability::NotNull,
    )
}

#[test]
fn java_parenthesized_values_keep_each_written_span_and_outer_expected_type() {
    let text = "class A { int f() { return (( /* comment */ 17 )); } }";
    let result = records(Language::Java, text);
    for spelling in ["17", "( /* comment */ 17 )", "(( /* comment */ 17 ))"] {
        let record = record_at(&result, text, spelling, TypeRole::Expression);
        assert_eq!(
            record.ty.shape,
            SemanticShape::Primitive { name: "int".into() }
        );
        assert_eq!(record.range.file, "example");
    }
    let expected = record_at(&result, text, "(( /* comment */ 17 ))", TypeRole::Expected);
    assert_eq!(
        expected.ty.shape,
        SemanticShape::Primitive {
            name: "long".into()
        }
    );
    assert_eq!(
        result
            .iter()
            .filter(|record| record.role == TypeRole::Expression)
            .count(),
        3
    );
}

#[test]
fn java_null_is_nullable_bottom_and_coordinates_count_utf16() {
    let text = "class A { Object f() { /* 🧪 */ return null; } }";
    let result = records(Language::Java, text);
    let record = record_at(&result, text, "null", TypeRole::Expression);
    assert_eq!(record.ty.shape, SemanticShape::Bottom);
    assert_eq!(record.ty.nullability, TypeNullability::Nullable);
    assert_eq!(result.len(), 1);
}

#[test]
fn kotlin_signed_integer_has_one_expression_observation() {
    let text = "fun f(): Int = -17";
    let result = records(Language::Kotlin, text);
    let record = record_at(&result, text, "-17", TypeRole::Expression);
    assert_eq!(
        record.ty.shape,
        SemanticShape::Nominal {
            name: "kotlin.Int".into(),
            arguments: Vec::new(),
            outer: None
        }
    );
    assert_eq!(record.ty.nullability, TypeNullability::NotNull);
    assert_eq!(
        result
            .iter()
            .filter(|record| record.role == TypeRole::Expression)
            .count(),
        1
    );
}

#[test]
fn declaration_without_body_emits_no_type_records() {
    assert!(records(Language::Java, "interface A { int f(); }").is_empty());
}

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
    let kotlin_int = SemanticType::new(
        SemanticShape::Nominal {
            name: "kotlin.Int".into(),
            arguments: Vec::new(),
            outer: None,
        },
        TypeNullability::NotNull,
    );
    let kotlin_long = SemanticType::new(
        SemanticShape::Nominal {
            name: "kotlin.Long".into(),
            arguments: Vec::new(),
            outer: None,
        },
        TypeNullability::NotNull,
    );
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
fn kotlin_string_concatenation_keeps_leaves_and_only_the_outer_join() {
    let text = "fun f(): String = \"a\" + \"b\" + \"c\"";
    let result = records(Language::Kotlin, text);
    for spelling in ["\"a\"", "\"b\"", "\"c\"", "\"a\" + \"b\" + \"c\""] {
        record_at(&result, text, spelling, TypeRole::Expression);
    }
    assert_eq!(
        result
            .iter()
            .filter(|record| record.role == TypeRole::Expression)
            .count(),
        4
    );
}

#[test]
fn java_negative_decimal_is_folded_but_hexadecimal_keeps_operand() {
    let decimal = "class A { int f() { return -17; } }";
    let hexadecimal = "class A { int f() { return -0x11; } }";
    let decimal_records = records(Language::Java, decimal);
    let hex_records = records(Language::Java, hexadecimal);
    record_at(&decimal_records, decimal, "-17", TypeRole::Expression);
    record_at(&hex_records, hexadecimal, "-0x11", TypeRole::Expression);
    record_at(&hex_records, hexadecimal, "0x11", TypeRole::Expression);
    assert_eq!(
        decimal_records
            .iter()
            .filter(|record| record.role == TypeRole::Expression)
            .count(),
        1
    );
    assert_eq!(
        hex_records
            .iter()
            .filter(|record| record.role == TypeRole::Expression)
            .count(),
        2
    );
}

#[test]
fn invocation_records_keep_result_signature_type_arguments_and_dedup_expected_roles() {
    let text = "class A { int f() { return selected(17); } }";
    let observed = records(Language::Java, text);
    let primitive = |name: &str| {
        SemanticType::new(
            SemanticShape::Primitive { name: name.into() },
            TypeNullability::NotNull,
        )
    };
    let int = primitive("int");
    let long = primitive("long");
    assert_eq!(
        record_at(&observed, text, "selected(17)", TypeRole::Expression).ty,
        int
    );
    let signature = record_at(&observed, text, "selected(17)", TypeRole::Signature);
    assert_eq!(
        signature.ty.shape,
        SemanticShape::Function {
            parameters: vec![long.clone()],
            result: Box::new(int.clone()),
            receiver: None,
            suspend: false
        }
    );
    let arguments = record_at(&observed, text, "selected(17)", TypeRole::TypeArguments);
    let string = SemanticType::new(
        SemanticShape::Nominal {
            name: "java.lang.String".into(),
            arguments: Vec::new(),
            outer: None,
        },
        TypeNullability::Unknown,
    );
    assert_eq!(
        arguments.ty.shape,
        SemanticShape::Tuple {
            types: vec![string, int]
        }
    );
    assert_eq!(
        record_at(&observed, text, "17", TypeRole::Expected).ty,
        long
    );
    assert_eq!(
        observed
            .iter()
            .filter(|record| record.role == TypeRole::Expected)
            .count(),
        1
    );
    assert!(observed.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn inferred_declaration_records_use_the_written_name_but_explicit_types_are_omitted() {
    let inferred = "fun f(): Int { val local = 17; return local }";
    let explicit = "fun f(): Int { val local: Int = 17; return local }";
    let observed = records(Language::Kotlin, inferred);
    let declaration = record_at(&observed, inferred, "local", TypeRole::Declaration);
    assert_eq!(
        declaration.ty.shape,
        SemanticShape::Nominal {
            name: "kotlin.Int".into(),
            arguments: Vec::new(),
            outer: None
        }
    );
    let explicit_records = records(Language::Kotlin, explicit);
    assert!(
        explicit_records
            .iter()
            .all(|record| record.role != TypeRole::Declaration)
    );
}

#[test]
fn java_lambda_signature_uses_binding_types_and_retains_expected_body_type() {
    let text = "interface F { long apply(int declared); } class A { F f() { return x -> 17; } }";
    let observed = records(Language::Java, text);
    let signature = record_at(&observed, text, "x -> 17", TypeRole::Signature);
    let int = SemanticType::new(
        SemanticShape::Primitive { name: "int".into() },
        TypeNullability::NotNull,
    );
    let long = SemanticType::new(
        SemanticShape::Primitive {
            name: "long".into(),
        },
        TypeNullability::NotNull,
    );
    assert_eq!(
        signature.ty.shape,
        SemanticShape::Function {
            parameters: vec![int],
            result: Box::new(long.clone()),
            receiver: None,
            suspend: false
        }
    );
    assert_eq!(
        record_at(&observed, text, "17", TypeRole::Expected).ty,
        long
    );
}

#[test]
fn java_rejected_lambda_records_contextual_descriptor_without_retyping_expression() {
    let text = "interface F { long apply(int declared); } class A { F f() { return () -> 17; } }";
    let observed = records(Language::Java, text);
    let int = SemanticType::new(
        SemanticShape::Primitive { name: "int".into() },
        TypeNullability::NotNull,
    );
    let long = SemanticType::new(
        SemanticShape::Primitive {
            name: "long".into(),
        },
        TypeNullability::NotNull,
    );
    let signature = record_at(&observed, text, "() -> 17", TypeRole::Signature);
    assert_eq!(
        signature.ty,
        SemanticType::new(
            SemanticShape::Function {
                parameters: vec![int.clone()],
                result: Box::new(long.clone()),
                receiver: None,
                suspend: false,
            },
            TypeNullability::Unknown
        )
    );
    assert_eq!(
        record_at(&observed, text, "() -> 17", TypeRole::Expression)
            .ty
            .shape,
        SemanticShape::Function {
            parameters: vec![],
            result: Box::new(int.clone()),
            receiver: None,
            suspend: false,
        }
    );
    assert_eq!(
        record_at(&observed, text, "17", TypeRole::Expected).ty,
        long
    );
    assert_eq!(
        record_at(&observed, text, "17", TypeRole::Expression).ty,
        int
    );
}

#[test]
fn kotlin_update_operator_records_the_operator_span_and_omits_the_synthetic_target() {
    for (spelling, operator) in [("++x", "++"), ("x++", "++"), ("--x", "--"), ("x--", "--")] {
        let text = format!("fun f(): Int {{ var x = 1; return {spelling} }}");
        let observed = records(Language::Kotlin, &text);
        let operator_type = &record_at(&observed, &text, operator, TypeRole::Expression).ty;
        assert_eq!(
            operator_type.shape,
            SemanticShape::Nominal {
                name: "kotlin.Int".into(),
                arguments: Vec::new(),
                outer: None
            }
        );
        record_at(&observed, &text, operator, TypeRole::Signature);
        let start = text.find(spelling).expect("update") as u32 + 1;
        assert!(
            !observed.iter().any(|r| r.role == TypeRole::Expression
                && r.range.start.column == start
                && r.range.end.column == start + 3),
            "{spelling}"
        );
    }
}

#[test]
fn java_array_creation_suppresses_nested_initializer_but_retains_elements() {
    let text = "class A { int[] value = new int[] { 17, 18 }; }";
    let observed = records(Language::Java, text);
    let array = record_at(
        &observed,
        text,
        "new int[] { 17, 18 }",
        TypeRole::Expression,
    );
    assert!(matches!(array.ty.shape, SemanticShape::Array { .. }));
    for spelling in ["17", "18"] {
        record_at(&observed, text, spelling, TypeRole::Expression);
    }
    assert_eq!(
        observed
            .iter()
            .filter(|record| record.role == TypeRole::Expression)
            .count(),
        3
    );
}

#[test]
fn kotlin_spread_records_context_on_operand_without_generated_wrapper() {
    let text = "fun f(): Int { spreadCall(*arrayValue); return 17 }";
    let observed = records(Language::Kotlin, text);
    let operand = record_at(&observed, text, "arrayValue", TypeRole::Expected);
    assert!(
        matches!(&operand.ty.shape, SemanticShape::Nominal { name, .. } if name == "kotlin.IntArray")
    );
    record_at(&observed, text, "arrayValue", TypeRole::Expression);
    let star = text.find('*').unwrap() as u32 + 1;
    assert!(
        !observed
            .iter()
            .any(|r| r.role == TypeRole::Expression && r.range.start.column == star)
    );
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
fn explicit_invocation_signatures_keep_extension_and_constructor_semantics() {
    let java = "class A { Object f() { return new Box<String>(); } }";
    let observed = records(Language::Java, java);
    let signature = record_at(&observed, java, "new Box<String>()", TypeRole::Signature);
    assert_eq!(
        signature.ty.shape,
        SemanticShape::Function {
            parameters: Vec::new(),
            result: Box::new(SemanticType::new(
                SemanticShape::Void,
                TypeNullability::NotNull
            )),
            receiver: None,
            suspend: false,
        }
    );
    let args = record_at(
        &observed,
        java,
        "new Box<String>()",
        TypeRole::TypeArguments,
    );
    assert!(
        matches!(&args.ty.shape, SemanticShape::Tuple { types } if types.len() == 1
        && matches!(&types[0].shape, SemanticShape::Nominal { name, .. } if name == "java.lang.String"))
    );

    let kotlin = "fun f(): Int = extension(17)";
    let observed = records(Language::Kotlin, kotlin);
    let signature = record_at(&observed, kotlin, "extension(17)", TypeRole::Signature);
    let named = |name: &str| {
        SemanticType::new(
            SemanticShape::Nominal {
                name: name.into(),
                arguments: Vec::new(),
                outer: None,
            },
            TypeNullability::NotNull,
        )
    };
    assert_eq!(
        signature.ty.shape,
        SemanticShape::Function {
            parameters: vec![named("kotlin.Long")],
            result: Box::new(named("kotlin.Long")),
            receiver: Some(Box::new(named("kotlin.Int"))),
            suspend: true,
        }
    );
    assert_eq!(
        record_at(&observed, kotlin, "extension(17)", TypeRole::Expression).ty,
        named("kotlin.Int")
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
fn local_function_declaration_and_discarded_lambda_emit_real_source_records() {
    let text = "fun f(): Int { fun local() = 17\n    selected { 18 }\n    return 19 }";
    let observed = records(Language::Kotlin, text);
    let local = record_at(&observed, text, "local", TypeRole::Declaration);
    assert!(
        matches!(&local.ty.shape, SemanticShape::Nominal { name, .. } if name == "kotlin.Long")
    );
    assert!(!observed.iter().any(|r| r.role == TypeRole::Expression
        && matches!(&r.ty.shape, SemanticShape::Function { .. })
        && r.range.start.line == 1));
    let tail = records_at(&observed, text, "18", TypeRole::Expression);
    let mut value_types: Vec<_> = tail.iter().map(|record| record.ty.clone()).collect();
    value_types.sort();
    let mut expected = vec![
        kotlin_nominal("kotlin.Int", &[]),
        kotlin_nominal("kotlin.Unit", &[]),
    ];
    expected.sort();
    assert_eq!(
        value_types, expected,
        "the raw and converted values share the written tail span"
    );
}

#[test]
fn fallback_invocation_signature_substitutes_receiver_type_parameters() {
    let text = "class Box<T> { T fallback(T value) { return value; } } class A { Object f() { return boxValue.fallback(\"x\"); } }";
    let observed = records(Language::Java, text);
    let signature = record_at(
        &observed,
        text,
        "boxValue.fallback(\"x\")",
        TypeRole::Signature,
    );
    let string = SemanticType::new(
        SemanticShape::Nominal {
            name: "java.lang.String".into(),
            arguments: Vec::new(),
            outer: None,
        },
        TypeNullability::Unknown,
    );
    assert_eq!(
        signature.ty.shape,
        SemanticShape::Function {
            parameters: vec![string.clone()],
            result: Box::new(string),
            receiver: None,
            suspend: false,
        }
    );
}

#[test]
fn callable_reference_records_keep_natural_reflective_and_contextual_function_types() {
    let int = kotlin_nominal("kotlin.Int", &[]);
    let long = kotlin_nominal("kotlin.Long", &[]);
    for (spelling, class, arguments, receiver, params, suspend) in [
        (
            "::plain",
            "kotlin.reflect.KFunction1",
            vec![int.clone(), long.clone()],
            None,
            vec![int.clone()],
            false,
        ),
        (
            "Box::suspending",
            "kotlin.reflect.KSuspendFunction2",
            vec![int.clone(), long.clone(), long.clone()],
            Some(int),
            vec![long.clone()],
            true,
        ),
    ] {
        let text = format!("fun f(): Any = {spelling}");
        let observed = kotlin_reflection_records(&text);
        let expression = record_at(&observed, &text, spelling, TypeRole::Expression);
        let expected = record_at(&observed, &text, spelling, TypeRole::Expected);
        assert_eq!(expression.ty, kotlin_nominal(class, &arguments));
        assert_eq!(
            expected.ty,
            SemanticType::new(
                SemanticShape::Function {
                    parameters: params,
                    result: Box::new(long.clone()),
                    receiver: receiver.map(Box::new),
                    suspend,
                },
                TypeNullability::NotNull
            )
        );
    }
}

#[test]
fn property_reference_records_distinguish_mutability_and_bound_receiver_arity() {
    let int = kotlin_nominal("kotlin.Int", &[]);
    let long = kotlin_nominal("kotlin.Long", &[]);
    for (spelling, class, arguments, receiver, parameters) in [
        (
            "value::boundVal",
            "kotlin.reflect.KProperty0",
            vec![long.clone()],
            None,
            vec![],
        ),
        (
            "value::boundVar",
            "kotlin.reflect.KMutableProperty0",
            vec![long.clone()],
            None,
            vec![],
        ),
        (
            "Box::unboundVal",
            "kotlin.reflect.KProperty1",
            vec![int.clone(), long.clone()],
            None,
            vec![int.clone()],
        ),
        (
            "Box::unboundVar",
            "kotlin.reflect.KMutableProperty1",
            vec![int.clone(), long.clone()],
            Some(int),
            vec![],
        ),
    ] {
        let text = format!("fun f(): Any = {spelling}");
        let observed = kotlin_reflection_records(&text);
        assert_eq!(
            record_at(&observed, &text, spelling, TypeRole::Expression).ty,
            kotlin_nominal(class, &arguments)
        );
        assert_eq!(
            record_at(&observed, &text, spelling, TypeRole::Expected).ty,
            SemanticType::new(
                SemanticShape::Function {
                    parameters,
                    result: Box::new(long.clone()),
                    receiver: receiver.map(Box::new),
                    suspend: false,
                },
                TypeNullability::NotNull
            )
        );
    }
}

#[test]
fn adapted_and_unrecorded_references_keep_structural_types_and_unavailable_reflection_recovers() {
    let int = kotlin_nominal("kotlin.Int", &[]);
    let long = kotlin_nominal("kotlin.Long", &[]);
    for (spelling, receiver, parameters) in [
        ("::adapted", None, vec![int.clone()]),
        ("::adaptedProperty", None, vec![]),
        ("::unrecorded", None, vec![int.clone()]),
        ("Box::twoReceivers", Some(int), vec![long.clone()]),
    ] {
        let text = format!("fun f(): Any = {spelling}");
        let observed = kotlin_reflection_records(&text);
        let ty = SemanticType::new(
            SemanticShape::Function {
                parameters,
                result: Box::new(long.clone()),
                receiver: receiver.map(Box::new),
                suspend: false,
            },
            TypeNullability::NotNull,
        );
        assert_eq!(
            record_at(&observed, &text, spelling, TypeRole::Expression).ty,
            ty
        );
        assert_eq!(
            record_at(&observed, &text, spelling, TypeRole::Expected).ty,
            ty
        );
    }
    let text = "fun f(): Any = ::plain";
    let observed = records(Language::Kotlin, text);
    let expression = record_at(&observed, text, "::plain", TypeRole::Expression);
    assert_eq!(
        expression.ty,
        record_at(&observed, text, "::plain", TypeRole::Expected).ty
    );

    let text = "fun f(): Any = ::alreadyReflective";
    let observed = kotlin_reflection_records(text);
    assert_eq!(
        record_at(&observed, text, "::alreadyReflective", TypeRole::Expression).ty,
        kotlin_nominal("kotlin.reflect.KProperty", &[])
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
fn kotlin_assignments_suppress_generated_values_but_keep_indexed_set_and_assignment_operator() {
    let source = "fun f(): Int { var x = 1; x = 17; x += 18; return x }";
    let observed = records(Language::Kotlin, source);
    for spelling in ["x = 17", "x += 18"] {
        assert!(
            records_at(&observed, source, spelling, TypeRole::Expression).is_empty(),
            "{spelling}"
        );
        assert!(
            records_at(&observed, source, spelling, TypeRole::Signature).is_empty(),
            "{spelling}"
        );
    }
    for spelling in ["17", "18"] {
        assert_eq!(
            record_at(&observed, source, spelling, TypeRole::Expression).ty,
            kotlin_nominal("kotlin.Int", &[])
        );
    }
    let source = "fun f(): Int { arrayValue[17] = 18; return 19 }";
    let observed = records(Language::Kotlin, source);
    record_at(
        &observed,
        source,
        "arrayValue[17] = 18",
        TypeRole::Expression,
    );
    assert!(records_at(&observed, source, "arrayValue[17]", TypeRole::Expression).is_empty());
    record_at(&observed, source, "arrayValue", TypeRole::Expression);
    record_at(&observed, source, "17", TypeRole::Expression);
    record_at(&observed, source, "18", TypeRole::Expression);

    let source = "class Counter { operator fun plusAssign(n: Int) {} } fun f(operatorValue: Counter): Int { operatorValue += 17; return 0 }";
    let observed = records(Language::Kotlin, source);
    let operation = "operatorValue += 17";
    assert_eq!(
        record_at(&observed, source, operation, TypeRole::Expression).ty,
        kotlin_nominal("kotlin.Unit", &[])
    );
    let signature = record_at(&observed, source, operation, TypeRole::Signature);
    assert_eq!(
        signature.ty.shape,
        SemanticShape::Function {
            parameters: vec![kotlin_nominal("kotlin.Int", &[])],
            result: Box::new(kotlin_nominal("kotlin.Unit", &[])),
            receiver: None,
            suspend: false,
        }
    );
}

#[test]
fn java_control_condition_parentheses_and_ternary_values_keep_distinct_source_roles() {
    let statement = "class A { int f() { if (true) return 17; return 18; } }";
    let observed = records(Language::Java, statement);
    for spelling in ["true", "(true)"] {
        assert_eq!(
            record_at(&observed, statement, spelling, TypeRole::Expression)
                .ty
                .shape,
            SemanticShape::Primitive {
                name: "boolean".into()
            }
        );
    }
    assert!(
        records_at(
            &observed,
            statement,
            "if (true) return 17;",
            TypeRole::Expression
        )
        .is_empty()
    );
    assert_eq!(
        observed
            .iter()
            .filter(|r| r.role == TypeRole::Expression)
            .count(),
        4
    );
    let ternary = "class A { int f() { return true ? 17 : 18; } }";
    let observed = records(Language::Java, ternary);
    assert_eq!(
        record_at(&observed, ternary, "true ? 17 : 18", TypeRole::Expression)
            .ty
            .shape,
        SemanticShape::Primitive { name: "int".into() }
    );
    assert_eq!(
        observed
            .iter()
            .filter(|r| r.role == TypeRole::Expression)
            .count(),
        4
    );
}

#[test]
fn java_negation_preserves_parenthesized_and_octal_operands() {
    for (spelling, child) in [("-017", "017"), ("-(17)", "(17)")] {
        let text = format!("class A {{ int f() {{ return {spelling}; }} }}");
        let observed = records(Language::Java, &text);
        record_at(&observed, &text, spelling, TypeRole::Expression);
        record_at(&observed, &text, child, TypeRole::Expression);
        assert_eq!(
            observed
                .iter()
                .filter(|r| r.role == TypeRole::Expression)
                .count(),
            if child.starts_with('(') { 3 } else { 2 }
        );
    }
}
