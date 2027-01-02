// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_binary_declarations::kotlin_model::{
    JvmMemberSignature, JvmPropertySignature, KotlinAccessor, KotlinAnnotation,
    KotlinAnnotationValue, KotlinClassifier, KotlinConstructor, KotlinContract,
    KotlinContractConstant, KotlinContractExpr, KotlinEffect, KotlinEffectKind, KotlinFunction,
    KotlinInvocationKind, KotlinMemberInfo, KotlinMemberKind, KotlinModality, KotlinModifiers,
    KotlinProperty, KotlinPropertyRole, KotlinType, KotlinTypeAlias, KotlinTypeParameter,
    KotlinTypeProjection, KotlinValueParameter, KotlinVariance, KotlinVisibility,
};
use vlie_binary_declarations::{InvocationKind, KotlinValueParam};

fn proj(ty: KotlinType) -> KotlinTypeProjection {
    KotlinTypeProjection::Type {
        variance: KotlinVariance::Invariant,
        ty,
    }
}

fn function_type(name: &str, args: Vec<KotlinTypeProjection>) -> KotlinType {
    KotlinType {
        arguments: args,
        ..KotlinType::class(name)
    }
}

fn sample_function() -> KotlinFunction {
    KotlinFunction {
        name: SmolStr::new("run"),
        visibility: KotlinVisibility::Internal,
        modality: KotlinModality::Open,
        member_kind: KotlinMemberKind::Declaration,
        modifiers: KotlinModifiers::SUSPEND.with(KotlinModifiers::INLINE, true),
        type_parameters: vec![KotlinTypeParameter {
            id: 7,
            name: SmolStr::new("T"),
            variance: KotlinVariance::Out,
            reified: true,
            upper_bounds: vec![KotlinType::class("kotlin.Any")],
            annotations: vec![KotlinAnnotation {
                class: SmolStr::new("p.TypeParamAnn"),
                arguments: Vec::new(),
            }],
        }],
        receiver: Some(KotlinType::class("kotlin.String")),
        context_receivers: vec![KotlinType::class("p.Ctx")],
        context_parameters: vec![KotlinValueParameter {
            name: SmolStr::new("scope"),
            ty: KotlinType::class("p.Scope"),
            vararg_element_type: None,
            declares_default: false,
            crossinline: false,
            noinline: false,
            annotations: Vec::new(),
        }],
        value_parameters: vec![KotlinValueParameter {
            name: SmolStr::new("items"),
            ty: KotlinType::class("kotlin.Array"),
            vararg_element_type: Some(KotlinType::class("kotlin.Int")),
            declares_default: true,
            crossinline: true,
            noinline: false,
            annotations: Vec::new(),
        }],
        return_type: KotlinType::class("kotlin.Unit"),
        contract: Some(KotlinContract {
            effects: vec![
                KotlinEffect {
                    kind: KotlinEffectKind::CallsInPlace,
                    arguments: vec![KotlinContractExpr {
                        value_parameter: Some(1),
                        ..KotlinContractExpr::default()
                    }],
                    conclusion: None,
                    invocation_kind: Some(KotlinInvocationKind::ExactlyOnce),
                },
                KotlinEffect {
                    kind: KotlinEffectKind::ReturnsConstant,
                    arguments: vec![KotlinContractExpr {
                        constant: Some(KotlinContractConstant::True),
                        ..KotlinContractExpr::default()
                    }],
                    conclusion: Some(KotlinContractExpr {
                        and: vec![
                            KotlinContractExpr {
                                negated: true,
                                is_null_predicate: true,
                                value_parameter: Some(0),
                                ..KotlinContractExpr::default()
                            },
                            KotlinContractExpr {
                                or: vec![KotlinContractExpr {
                                    value_parameter: Some(1),
                                    is_instance_type: Some(KotlinType::class("kotlin.String")),
                                    ..KotlinContractExpr::default()
                                }],
                                ..KotlinContractExpr::default()
                            },
                        ],
                        ..KotlinContractExpr::default()
                    }),
                    invocation_kind: None,
                },
                KotlinEffect {
                    kind: KotlinEffectKind::ReturnsNotNull,
                    arguments: Vec::new(),
                    conclusion: None,
                    invocation_kind: None,
                },
                KotlinEffect {
                    kind: KotlinEffectKind::Other(9),
                    arguments: Vec::new(),
                    conclusion: None,
                    invocation_kind: Some(KotlinInvocationKind::AtLeastOnce),
                },
            ],
        }),
        jvm_signature: Some(JvmMemberSignature {
            name: SmolStr::new("run$mod"),
            desc: SmolStr::new(
                "(Ljava/lang/String;[ILkotlin/coroutines/Continuation;)Ljava/lang/Object;",
            ),
        }),
        annotations: vec![KotlinAnnotation {
            class: SmolStr::new("p.AllValues"),
            arguments: vec![
                (SmolStr::new("b"), KotlinAnnotationValue::Byte(-1)),
                (
                    SmolStr::new("c"),
                    KotlinAnnotationValue::Char(u16::from(b'A')),
                ),
                (SmolStr::new("s"), KotlinAnnotationValue::Short(-32000)),
                (SmolStr::new("i"), KotlinAnnotationValue::Int(42)),
                (SmolStr::new("l"), KotlinAnnotationValue::Long(i64::MIN)),
                (
                    SmolStr::new("f"),
                    KotlinAnnotationValue::Float(2.5_f32.to_bits()),
                ),
                (
                    SmolStr::new("d"),
                    KotlinAnnotationValue::Double(f64::INFINITY.to_bits()),
                ),
                (SmolStr::new("z"), KotlinAnnotationValue::Boolean(true)),
                (
                    SmolStr::new("str"),
                    KotlinAnnotationValue::String(SmolStr::new("ok")),
                ),
                (
                    SmolStr::new("cls"),
                    KotlinAnnotationValue::Class {
                        class: SmolStr::new("kotlin.String"),
                        array_dimensions: 2,
                    },
                ),
                (
                    SmolStr::new("enm"),
                    KotlinAnnotationValue::Enum {
                        class: SmolStr::new("kotlin.DeprecationLevel"),
                        entry: SmolStr::new("ERROR"),
                    },
                ),
                (
                    SmolStr::new("nested"),
                    KotlinAnnotationValue::Annotation(Box::new(KotlinAnnotation {
                        class: SmolStr::new("p.Inner"),
                        arguments: Vec::new(),
                    })),
                ),
                (
                    SmolStr::new("arr"),
                    KotlinAnnotationValue::Array(vec![
                        KotlinAnnotationValue::Int(1),
                        KotlinAnnotationValue::Unsigned(255),
                    ]),
                ),
            ],
        }],
        hidden_api_since: Some((2, 1, 0)),
    }
}

fn sample_property(is_var: bool) -> KotlinProperty {
    KotlinProperty {
        name: SmolStr::new("count"),
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        member_kind: KotlinMemberKind::Declaration,
        modifiers: KotlinModifiers::default().with(KotlinModifiers::VAR, is_var),
        type_parameters: Vec::new(),
        receiver: None,
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        return_type: KotlinType::class("kotlin.Int"),
        getter: Some(KotlinAccessor {
            visibility: KotlinVisibility::Public,
            modality: KotlinModality::Final,
            is_not_default: true,
            is_external: false,
            is_inline: true,
            annotations: Vec::new(),
        }),
        getter_contract: None,
        setter: is_var.then(|| KotlinAccessor {
            visibility: KotlinVisibility::Private,
            modality: KotlinModality::Final,
            is_not_default: false,
            is_external: false,
            is_inline: false,
            annotations: Vec::new(),
        }),
        setter_parameter: is_var.then(|| KotlinValueParameter {
            name: SmolStr::new("value"),
            ty: KotlinType::class("kotlin.Int"),
            vararg_element_type: None,
            declares_default: false,
            crossinline: false,
            noinline: false,
            annotations: Vec::new(),
        }),
        jvm: JvmPropertySignature {
            field: Some(JvmMemberSignature {
                name: SmolStr::new("count"),
                desc: SmolStr::new("I"),
            }),
            getter: Some(JvmMemberSignature {
                name: SmolStr::new("getCount"),
                desc: SmolStr::new("()I"),
            }),
            setter: is_var.then(|| JvmMemberSignature {
                name: SmolStr::new("setCount"),
                desc: SmolStr::new("(I)V"),
            }),
            synthetic_method: None,
            delegate_method: None,
        },
        annotations: Vec::new(),
        hidden_api_since: None,
    }
}

fn sample_constructor() -> KotlinConstructor {
    KotlinConstructor {
        visibility: KotlinVisibility::Protected,
        is_secondary: true,
        value_parameters: vec![KotlinValueParameter {
            name: SmolStr::new("seed"),
            ty: KotlinType::class("kotlin.Long"),
            vararg_element_type: None,
            declares_default: true,
            crossinline: false,
            noinline: false,
            annotations: Vec::new(),
        }],
        jvm_signature: Some(JvmMemberSignature {
            name: SmolStr::new("<init>"),
            desc: SmolStr::new("(J)V"),
        }),
        annotations: Vec::new(),
        hidden_api_since: None,
    }
}

#[test]
fn kotlin_type_accessors_cover_all_classifiers_and_annotations() {
    let class_ty = KotlinType::class("kotlin.String");
    assert_eq!(class_ty.class_name(), Some("kotlin.String"));
    assert_eq!(class_ty.raw_class_id(), None);
    assert!(!class_ty.nullable);
    assert!(!class_ty.definitely_non_null);
    assert!(!class_ty.suspend);
    assert!(!class_ty.is_raw);
    assert!(!class_ty.has_annotation("kotlin.ExtensionFunctionType"));
    assert!(!class_ty.is_extension_function_type());

    let alias_ty = KotlinType {
        classifier: KotlinClassifier::TypeAlias(SmolStr::new("p.Alias")),
        raw_class_id: Some(Box::new(SmolStr::new("p/Outer$1.Inner$2"))),
        annotations: vec![
            KotlinAnnotation {
                class: SmolStr::new("kotlin.ExtensionFunctionType"),
                arguments: Vec::new(),
            },
            KotlinAnnotation {
                class: SmolStr::new("kotlin.ParameterName"),
                arguments: vec![(
                    SmolStr::new("name"),
                    KotlinAnnotationValue::String(SmolStr::new("x")),
                )],
            },
        ],
        ..KotlinType::class("unused")
    };
    assert_eq!(alias_ty.class_name(), Some("p.Alias"));
    assert_eq!(alias_ty.raw_class_id(), Some("p/Outer$1.Inner$2"));
    assert!(alias_ty.has_annotation("kotlin.ParameterName"));
    assert!(!alias_ty.has_annotation("kotlin.UnsafeVariance"));
    assert!(alias_ty.is_extension_function_type());

    let type_param_ty = KotlinType {
        classifier: KotlinClassifier::TypeParameter {
            id: 3,
            name: SmolStr::new("T"),
        },
        ..KotlinType::class("unused")
    };
    assert_eq!(type_param_ty.class_name(), None);

    let unresolved_ty = KotlinType {
        classifier: KotlinClassifier::Unresolved,
        ..KotlinType::class("unused")
    };
    assert_eq!(unresolved_ty.class_name(), None);
}

#[test]
fn is_function_type_validates_canonical_arity_and_argument_count() {
    // Valid Function0, Function2, SuspendFunction0, SuspendFunction1.
    assert!(
        function_type(
            "kotlin.Function0",
            vec![proj(KotlinType::class("kotlin.Unit"))]
        )
        .is_function_type()
    );
    assert!(
        function_type(
            "kotlin.Function2",
            vec![
                proj(KotlinType::class("kotlin.Int")),
                proj(KotlinType::class("kotlin.String")),
                proj(KotlinType::class("kotlin.Boolean")),
            ],
        )
        .is_function_type()
    );
    assert!(
        function_type(
            "kotlin.coroutines.SuspendFunction0",
            vec![proj(KotlinType::class("kotlin.Unit"))],
        )
        .is_function_type()
    );
    assert!(
        function_type(
            "kotlin.coroutines.SuspendFunction1",
            vec![
                KotlinTypeProjection::Star,
                proj(KotlinType::class("kotlin.Any"))
            ],
        )
        .is_function_type()
    );

    // Wrong argument counts (too few or too many).
    assert!(!function_type("kotlin.Function0", Vec::new()).is_function_type());
    assert!(
        !function_type(
            "kotlin.Function0",
            vec![
                proj(KotlinType::class("kotlin.Unit")),
                proj(KotlinType::class("kotlin.Unit")),
            ],
        )
        .is_function_type()
    );
    assert!(
        !function_type(
            "kotlin.coroutines.SuspendFunction1",
            vec![proj(KotlinType::class("kotlin.Int"))],
        )
        .is_function_type()
    );

    // Non-canonical arity suffixes must be rejected (regression for Rust's `usize::from_str`).
    for bogus in [
        "kotlin.Function",
        "kotlin.Function+0",
        "kotlin.Function+1",
        "kotlin.Function-1",
        "kotlin.Function00",
        "kotlin.Function01",
        "kotlin.Function1a",
        "kotlin.coroutines.SuspendFunction+0",
        "kotlin.coroutines.SuspendFunction01",
        "kotlin.reflect.KFunction0",
        "java.lang.Object",
    ] {
        for arg_count in 0..=3 {
            let args = vec![proj(KotlinType::class("kotlin.Any")); arg_count];
            assert!(
                !function_type(bogus, args).is_function_type(),
                "bogus function type {bogus} with {arg_count} args must return false"
            );
        }
    }

    // Overflowing arity (`usize::MAX`) must return false without panicking.
    let overflow_name = format!("kotlin.Function{}", usize::MAX);
    assert!(!function_type(&overflow_name, Vec::new()).is_function_type());

    // Non-Class classifiers are never function types even if named like one.
    let alias_fn = KotlinType {
        classifier: KotlinClassifier::TypeAlias(SmolStr::new("kotlin.Function0")),
        arguments: vec![proj(KotlinType::class("kotlin.Unit"))],
        ..KotlinType::class("unused")
    };
    assert!(!alias_fn.is_function_type());
    let param_fn = KotlinType {
        classifier: KotlinClassifier::TypeParameter {
            id: 0,
            name: SmolStr::new("kotlin.Function0"),
        },
        arguments: vec![proj(KotlinType::class("kotlin.Unit"))],
        ..KotlinType::class("unused")
    };
    assert!(!param_fn.is_function_type());
}

#[test]
fn function_arguments_unwraps_suspend_continuation_only_when_well_formed() {
    let string_ty = KotlinType::class("kotlin.String");
    let int_ty = KotlinType::class("kotlin.Int");
    let any_nullable = KotlinType {
        nullable: true,
        ..KotlinType::class("kotlin.Any")
    };
    let continuation_int = KotlinType {
        arguments: vec![proj(int_ty.clone())],
        ..KotlinType::class("kotlin.coroutines.Continuation")
    };

    // Standard `suspend (String) -> Int` encoded as `Function2<String, Continuation<Int>, Any?>`.
    let suspend_fn = KotlinType {
        suspend: true,
        arguments: vec![
            proj(string_ty.clone()),
            proj(continuation_int.clone()),
            proj(any_nullable.clone()),
        ],
        ..KotlinType::class("kotlin.Function2")
    };
    let unwrapped = suspend_fn.function_arguments();
    assert_eq!(unwrapped.len(), 2);
    assert_eq!(unwrapped[0], &proj(string_ty.clone()));
    assert_eq!(unwrapped[1], &proj(int_ty.clone()));

    // Non-suspend function keeps its exact `Continuation<Int>` parameter and return type.
    let regular_fn = KotlinType {
        suspend: false,
        ..suspend_fn.clone()
    };
    assert_eq!(regular_fn.function_arguments().len(), 3);

    // Suspend function with `< 2` arguments keeps them untouched.
    let suspend_zero_args = KotlinType {
        suspend: true,
        arguments: vec![proj(int_ty.clone())],
        ..KotlinType::class("kotlin.coroutines.SuspendFunction0")
    };
    assert_eq!(
        suspend_zero_args.function_arguments(),
        vec![&proj(int_ty.clone())]
    );

    // Suspend function whose penultimate argument is Star or not `Continuation` stays untouched.
    let suspend_star = KotlinType {
        suspend: true,
        arguments: vec![KotlinTypeProjection::Star, proj(any_nullable.clone())],
        ..KotlinType::class("kotlin.Function1")
    };
    assert_eq!(suspend_star.function_arguments().len(), 2);

    let suspend_other = KotlinType {
        suspend: true,
        arguments: vec![proj(string_ty.clone()), proj(any_nullable.clone())],
        ..KotlinType::class("kotlin.Function1")
    };
    assert_eq!(suspend_other.function_arguments().len(), 2);

    // `Continuation` with 0 or 2 type arguments is malformed and must not be unwrapped.
    let empty_continuation = KotlinType::class("kotlin.coroutines.Continuation");
    let suspend_empty_cont = KotlinType {
        suspend: true,
        arguments: vec![proj(empty_continuation), proj(any_nullable.clone())],
        ..KotlinType::class("kotlin.Function1")
    };
    assert_eq!(suspend_empty_cont.function_arguments().len(), 2);

    let two_arg_continuation = KotlinType {
        arguments: vec![proj(int_ty), proj(string_ty.clone())],
        ..KotlinType::class("kotlin.coroutines.Continuation")
    };
    let suspend_two_arg_cont = KotlinType {
        suspend: true,
        arguments: vec![proj(two_arg_continuation), proj(any_nullable.clone())],
        ..KotlinType::class("kotlin.Function1")
    };
    assert_eq!(suspend_two_arg_cont.function_arguments().len(), 2);

    // Direct `SuspendFunctionN` and non-function classes are already unlowered
    // and must NOT unwrap a trailing `Continuation` argument even when `suspend == true`.
    let direct_suspend = KotlinType {
        suspend: true,
        arguments: vec![proj(continuation_int.clone()), proj(string_ty.clone())],
        ..KotlinType::class("kotlin.coroutines.SuspendFunction1")
    };
    assert_eq!(
        direct_suspend.function_arguments(),
        vec![&proj(continuation_int.clone()), &proj(string_ty)]
    );

    let non_function_suspend = KotlinType {
        suspend: true,
        arguments: vec![proj(continuation_int.clone()), proj(any_nullable.clone())],
        ..KotlinType::class("p.CustomHolder")
    };
    assert_eq!(
        non_function_suspend.function_arguments(),
        vec![&proj(continuation_int), &proj(any_nullable)]
    );

    // Shared `parse_canonical_arity` helper checks canonical non-negative decimals.
    use vlie_binary_declarations::kotlin_model::parse_canonical_arity;
    assert_eq!(parse_canonical_arity("0"), Some(0));
    assert_eq!(parse_canonical_arity("1"), Some(1));
    assert_eq!(parse_canonical_arity("22"), Some(22));
    for invalid in ["", "+0", "+1", "-1", "00", "01", "1a"] {
        assert_eq!(parse_canonical_arity(invalid), None, "{invalid:?}");
    }
}

#[test]
fn kotlin_modifiers_flags_are_independent_and_is_var_tracks_var_bit() {
    let all_flags = [
        KotlinModifiers::SUSPEND,
        KotlinModifiers::OPERATOR,
        KotlinModifiers::INFIX,
        KotlinModifiers::INLINE,
        KotlinModifiers::TAILREC,
        KotlinModifiers::EXTERNAL,
        KotlinModifiers::EXPECT,
        KotlinModifiers::VAR,
        KotlinModifiers::CONST,
        KotlinModifiers::LATEINIT,
        KotlinModifiers::DELEGATED,
        KotlinModifiers::HAS_CONSTANT,
        KotlinModifiers::NON_STABLE_PARAMETER_NAMES,
    ];
    let empty = KotlinModifiers::default();
    assert!(empty.contains(empty));
    for (i, &flag) in all_flags.iter().enumerate() {
        assert!(!empty.contains(flag), "empty should not contain {flag:?}");
        let off = empty.with(flag, false);
        assert_eq!(off, empty);
        let on = empty.with(flag, true);
        assert!(on.contains(flag));
        for (j, &other) in all_flags.iter().enumerate() {
            assert_eq!(
                on.contains(other),
                i == j,
                "flag {i} ({flag:?}) collided with flag {j} ({other:?})"
            );
        }
    }

    // Combined mask requires every bit in `flag` to be set.
    let combined = KotlinModifiers::SUSPEND.with(KotlinModifiers::INLINE, true);
    let triple = combined.with(KotlinModifiers::OPERATOR, true);
    assert!(triple.contains(combined));
    assert!(!KotlinModifiers::SUSPEND.contains(combined));

    assert!(sample_property(true).is_var());
    assert!(!sample_property(false).is_var());
}

#[test]
fn kotlin_member_info_accessors_extract_only_their_matching_variant() {
    let func = sample_function();
    let prop = sample_property(true);
    let ctor = sample_constructor();

    let fn_info = KotlinMemberInfo::Function(Box::new(func.clone()));
    assert_eq!(fn_info.function(), Some(&func));
    assert!(fn_info.property().is_none());
    assert!(fn_info.constructor().is_none());

    let prop_info = KotlinMemberInfo::Property(Box::new(prop.clone()));
    assert!(prop_info.function().is_none());
    assert_eq!(prop_info.property(), Some(&prop));
    assert!(prop_info.constructor().is_none());

    let ctor_info = KotlinMemberInfo::Constructor(Box::new(ctor.clone()));
    assert!(ctor_info.function().is_none());
    assert!(ctor_info.property().is_none());
    assert_eq!(ctor_info.constructor(), Some(&ctor));

    for role in [
        KotlinPropertyRole::Getter,
        KotlinPropertyRole::Setter,
        KotlinPropertyRole::BackingField,
        KotlinPropertyRole::SyntheticAnnotations,
        KotlinPropertyRole::Delegate,
    ] {
        let part = KotlinMemberInfo::PropertyPart {
            property: SmolStr::new("count"),
            role,
        };
        assert!(part.function().is_none());
        assert!(part.property().is_none());
        assert!(part.constructor().is_none());
    }

    let bridge = KotlinMemberInfo::DefaultBridge {
        of: SmolStr::new("run"),
    };
    assert!(bridge.function().is_none());
    assert!(bridge.property().is_none());
    assert!(bridge.constructor().is_none());
}

#[test]
fn kotlin_model_round_trips_through_rkyv_and_serde() {
    let nested_type = KotlinType {
        classifier: KotlinClassifier::Class(SmolStr::new("p.Outer$Inner")),
        arguments: vec![
            KotlinTypeProjection::Star,
            KotlinTypeProjection::Type {
                variance: KotlinVariance::In,
                ty: KotlinType::class("kotlin.Number"),
            },
        ],
        nullable: true,
        definitely_non_null: false,
        suspend: false,
        flexible_upper_bound: Some(Box::new(KotlinType::class("kotlin.Any"))),
        outer: Some(Box::new(KotlinType::class("p.Outer"))),
        abbreviation: Some(Box::new(KotlinType {
            classifier: KotlinClassifier::TypeAlias(SmolStr::new("p.InnerAlias")),
            ..KotlinType::class("unused")
        })),
        annotations: vec![KotlinAnnotation {
            class: SmolStr::new("p.TypeAnn"),
            arguments: Vec::new(),
        }],
        is_raw: true,
        raw_class_id: Some(Box::new(SmolStr::new("p/Outer$1.Inner"))),
    };

    let alias = KotlinTypeAlias {
        name: SmolStr::new("MyAlias"),
        visibility: KotlinVisibility::Internal,
        type_parameters: vec![KotlinTypeParameter {
            id: 1,
            name: SmolStr::new("A"),
            variance: KotlinVariance::Invariant,
            reified: false,
            upper_bounds: Vec::new(),
            annotations: Vec::new(),
        }],
        underlying_type: Some(nested_type.clone()),
        expanded_type: Some(KotlinType::class("p.Expanded")),
        annotations: Vec::new(),
        hidden_api_since: Some((2, 2, 0)),
    };

    let members = vec![
        KotlinMemberInfo::Function(Box::new(sample_function())),
        KotlinMemberInfo::Property(Box::new(sample_property(true))),
        KotlinMemberInfo::Constructor(Box::new(sample_constructor())),
        KotlinMemberInfo::PropertyPart {
            property: SmolStr::new("count"),
            role: KotlinPropertyRole::SyntheticAnnotations,
        },
        KotlinMemberInfo::DefaultBridge {
            of: SmolStr::new("<init>"),
        },
    ];

    let bundle = (
        nested_type,
        alias,
        members,
        KotlinValueParam {
            name: SmolStr::new("x"),
            has_default: true,
            is_vararg: true,
        },
        [
            InvocationKind::Optional,
            InvocationKind::ExactlyOnce,
            InvocationKind::AtLeastOnce,
        ],
    );

    let archived = rkyv::to_bytes::<rkyv::rancor::Error>(&bundle).expect("rkyv serialize");
    let decoded: (
        KotlinType,
        KotlinTypeAlias,
        Vec<KotlinMemberInfo>,
        KotlinValueParam,
        [InvocationKind; 3],
    ) = rkyv::from_bytes::<_, rkyv::rancor::Error>(&archived).expect("rkyv deserialize");
    assert_eq!(decoded, bundle);

    let json = serde_json::to_string(&bundle).expect("serde serialize");
    let from_json: (
        KotlinType,
        KotlinTypeAlias,
        Vec<KotlinMemberInfo>,
        KotlinValueParam,
        [InvocationKind; 3],
    ) = serde_json::from_str(&json).expect("serde deserialize");
    assert_eq!(from_json, bundle);
}
