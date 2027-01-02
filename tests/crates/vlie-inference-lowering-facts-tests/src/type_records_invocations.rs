// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Invocation, signature, callable-reference, update, and assignment type records.

use std::sync::Arc;

use vlie_core::type_record::{SemanticShape, SemanticType, TypeNullability, TypeRole};
use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{
    DefId, DefKind, Expr, ExprTypeMap, FunctionLoc, InferenceExtras, InferenceResult, MemberId,
    SolvedTypeArgs, SparseMap,
};
use vlie_inference_context::state::{
    BodyInferenceWithFacts, BodyLoweringFacts, LoweringInvocation,
};
use vlie_salsa::{Db, DeclOrigin, FqName, Language, TypeId};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::type_records_harness::{
    kotlin_nominal, record_at, records, records_at, with_body_facts,
};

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
fn rejected_java_call_records_selector_only_for_an_error() {
    fn rejected_calls<'db>(
        db: &'db dyn Db,
        function: FunctionLoc<'db>,
    ) -> BodyInferenceWithFacts<'db> {
        let bwsm = vlie_hir_queries::function_body(db, function);
        let java = db
            .lookup_file(function.file(db))
            .is_some_and(|source| source.language(db) == Language::Java);
        let mut diagnostics = Vec::new();
        let slots = bwsm
            .body
            .exprs
            .iter()
            .map(|(id, expr)| {
                let Expr::Call { method_name, .. } = expr else {
                    return None;
                };
                // Only script the fixture's written invocations. HIR also
                // contains generated calls, such as implicit constructors.
                let kind = match method_name.as_str() {
                    "rejected" if java => Some(DiagnosticKind::UnresolvedMethod),
                    "rejected" => Some(DiagnosticKind::KUnresolvedReference),
                    "warningOnly" => Some(DiagnosticKind::DeprecatedApiUse),
                    "noDiagnostic" => None,
                    _ => return None,
                };
                if let Some(kind) = kind {
                    diagnostics.push(Diagnostic::new(
                        kind,
                        bwsm.source_map.expr_range_in_body(id),
                    ));
                }
                Some(Type::new_error(db))
            })
            .collect();
        BodyInferenceWithFacts {
            result: Arc::new(InferenceResult::new(
                ExprTypeMap::from_slots(slots),
                SparseMap::empty(),
                SparseMap::empty(),
                SparseMap::empty(),
                SparseMap::empty(),
                diagnostics,
                InferenceExtras::default(),
            )),
            facts: Arc::new(BodyLoweringFacts::empty()),
        }
    }

    with_body_facts(rejected_calls, || {
        for (language, text, selector, expected) in [
            (
                Language::Java,
                "class A { void f() { rejected(17); } }",
                "rejected",
                true,
            ),
            (
                Language::Java,
                "class A { void f() { this.rejected(17); } }",
                "this.rejected",
                true,
            ),
            (
                Language::Java,
                "class A { void f() { warningOnly(17); } }",
                "warningOnly",
                false,
            ),
            (
                Language::Java,
                "class A { void f() { noDiagnostic(17); } }",
                "noDiagnostic",
                false,
            ),
            (
                Language::Kotlin,
                "fun f() { rejected(17) }",
                "rejected",
                false,
            ),
        ] {
            let observed = records(language, text);
            let call = format!("{selector}(17)");
            assert_eq!(
                record_at(&observed, text, &call, TypeRole::Expression)
                    .ty
                    .shape,
                SemanticShape::Error,
            );
            let selection = records_at(&observed, text, selector, TypeRole::Expression);
            if expected {
                assert_eq!(selection.len(), 1, "{text}");
                assert_eq!(selection[0].ty.shape, SemanticShape::Error);
            } else {
                assert!(selection.is_empty(), "{text}: {selection:?}");
            }
            assert!(records_at(&observed, text, &call, TypeRole::Signature).is_empty());
        }
    });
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
fn java_block_lambda_omits_body_expected_and_missing_binding_type_omits_signature() {
    fn lambda_edges<'db>(
        db: &'db dyn Db,
        function: FunctionLoc<'db>,
    ) -> BodyInferenceWithFacts<'db> {
        let body = &vlie_hir_queries::function_body(db, function).body;
        let int = Type::new_primitive(db, PrimitiveType::Int);
        let long = Type::new_primitive(db, PrimitiveType::Long);
        let mut lambda_targets = Vec::new();
        let slots = body
            .exprs
            .iter()
            .map(|(id, expr)| {
                if let Expr::Lambda { .. } = expr {
                    lambda_targets.push((id, long));
                }
                Some(int)
            })
            .collect();
        let bindings = SparseMap::from_entries(
            body.bindings
                .iter()
                .filter(|(_, binding)| binding.name == "typed")
                .map(|(id, _)| (id, int))
                .collect(),
        );
        let mut facts = BodyLoweringFacts::empty();
        facts.lambda_targets = SparseMap::from_entries(lambda_targets);
        BodyInferenceWithFacts {
            result: Arc::new(InferenceResult::new(
                ExprTypeMap::from_slots(slots),
                SparseMap::empty(),
                SparseMap::empty(),
                SparseMap::empty(),
                bindings,
                Vec::new(),
                InferenceExtras::default(),
            )),
            facts: Arc::new(facts),
        }
    }

    with_body_facts(lambda_edges, || {
        let text = "interface F { long apply(int a); }\n\
                    class A { void f() { F a = typed -> { return 17; }; F b = untyped -> 18; } }";
        let observed = records(Language::Java, text);
        record_at(
            &observed,
            text,
            "typed -> { return 17; }",
            TypeRole::Signature,
        );
        assert!(
            records_at(&observed, text, "{ return 17; }", TypeRole::Expected).is_empty(),
            "block lambda body must not emit Expected on the block"
        );
        assert!(
            records_at(&observed, text, "untyped -> 18", TypeRole::Signature).is_empty(),
            "missing lambda parameter binding type must omit Signature"
        );
        record_at(&observed, text, "18", TypeRole::Expected);
    });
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
    let named = |name: &str| kotlin_nominal(name, &[]);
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
fn java_constructor_combines_class_and_constructor_type_arguments_without_duplicating_owner() {
    fn ctor_type_args<'db>(
        db: &'db dyn Db,
        function: FunctionLoc<'db>,
    ) -> BodyInferenceWithFacts<'db> {
        let body = &vlie_hir_queries::function_body(db, function).body;
        let view = ClassViewKey::of_file(db, function.file(db));
        let box_id = resolve_type_id_in_view(db, view, "", "Box").expect("Box");
        let ctor_owner = TypeId::new(
            db,
            DeclOrigin::MethodTypeParams {
                file: function.file(db),
                top_level: 0,
                nesting: Box::new([]),
                member_index: 0,
            },
            FqName::from_segments("", &["Box", "<init>"]),
        );
        let int = Type::new_primitive(db, PrimitiveType::Int);
        let long = Type::new_primitive(db, PrimitiveType::Long);
        let box_of_int = Type::new(
            db,
            TypeKind::Applied {
                base: box_id,
                args: Box::new([TypeArg::Invariant(int)]),
                outer: None,
            },
            Nullability::Unknown,
        );
        let mut solved_result = Vec::new();
        let mut solved_facts = Vec::new();
        let slots = body
            .exprs
            .iter()
            .map(|(id, expr)| match expr {
                Expr::New { args, .. } if args.is_empty() => {
                    // Same owner as class: must not duplicate class type argument.
                    solved_facts.push((
                        id,
                        SolvedTypeArgs {
                            owner: box_id,
                            args: Box::new([int]),
                        },
                    ));
                    Some(box_of_int)
                }
                Expr::New { .. } => {
                    // Distinct constructor type-parameter owner: class args come before ctor args.
                    solved_result.push((
                        id,
                        SolvedTypeArgs {
                            owner: ctor_owner,
                            args: Box::new([long]),
                        },
                    ));
                    Some(box_of_int)
                }
                _ => Some(int),
            })
            .collect();
        let mut facts = BodyLoweringFacts::empty();
        facts.method_type_args = SparseMap::from_entries(solved_facts);
        BodyInferenceWithFacts {
            result: Arc::new(InferenceResult::new(
                ExprTypeMap::from_slots(slots),
                SparseMap::empty(),
                SparseMap::empty(),
                SparseMap::empty(),
                SparseMap::empty(),
                Vec::new(),
                InferenceExtras {
                    method_type_args: SparseMap::from_entries(solved_result),
                    ..InferenceExtras::default()
                },
            )),
            facts: Arc::new(facts),
        }
    }

    with_body_facts(ctor_type_args, || {
        let text = "class Box<T> { Box() {} <U> Box(U u) {} }\n\
                    class A { void f() { Object a = new Box<Integer>(); Object b = new Box<Integer>(1); } }";
        let observed = records(Language::Java, text);
        let prim = |name: &str| {
            SemanticType::new(
                SemanticShape::Primitive { name: name.into() },
                TypeNullability::NotNull,
            )
        };
        assert_eq!(
            record_at(
                &observed,
                text,
                "new Box<Integer>()",
                TypeRole::TypeArguments
            )
            .ty
            .shape,
            SemanticShape::Tuple {
                types: vec![prim("int")]
            }
        );
        assert_eq!(
            record_at(
                &observed,
                text,
                "new Box<Integer>(1)",
                TypeRole::TypeArguments
            )
            .ty
            .shape,
            SemanticShape::Tuple {
                types: vec![prim("int"), prim("long")]
            }
        );
    });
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
fn fallback_signature_substitutes_inherited_supertype_method_args_and_ignores_non_callables() {
    fn fallback_cases<'db>(
        db: &'db dyn Db,
        function: FunctionLoc<'db>,
    ) -> BodyInferenceWithFacts<'db> {
        let body = &vlie_hir_queries::function_body(db, function).body;
        let view = ClassViewKey::of_file(db, function.file(db));
        let box_id = resolve_type_id_in_view(db, view, "", "Box").expect("Box");
        let sub_id = resolve_type_id_in_view(db, view, "", "Sub").expect("Sub");
        let item_id = resolve_type_id_in_view(db, view, "", "Item").expect("Item");
        let item = Type::new(
            db,
            TypeKind::Applied {
                base: item_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::Unknown,
        );
        let sub = Type::new(
            db,
            TypeKind::Applied {
                base: sub_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::Unknown,
        );
        let box_of_item = Type::new(
            db,
            TypeKind::Applied {
                base: box_id,
                args: Box::new([TypeArg::Invariant(item)]),
                outer: None,
            },
            Nullability::Unknown,
        );
        let int = Type::new_primitive(db, PrimitiveType::Int);
        let method_owner =
            vlie_hir_queries::method_type_param_owner(db, function.file(db), box_id, 0);
        let mut invocations = Vec::new();
        let mut dispatch_receivers = Vec::new();
        let mut method_type_args = Vec::new();
        let slots = body
            .exprs
            .iter()
            .map(|(id, expr)| match expr {
                Expr::Call { method_name, .. } if method_name == "pair" => {
                    invocations.push((
                        id,
                        LoweringInvocation {
                            member: DefId::new(DefKind::Function(MemberId::new(box_id, 0))),
                            polymorphic_signature: false,
                            vararg_element: None,
                            unchecked_args: Box::new([]),
                            unchecked_bound: false,
                            polymorphic_cast_target: None,
                            signature_parameters: None,
                            signature_result: None,
                            extension_receiver: None,
                            suspend: false,
                        },
                    ));
                    dispatch_receivers.push((id, sub));
                    if let Some(owner) = method_owner {
                        method_type_args.push((
                            id,
                            SolvedTypeArgs {
                                owner,
                                args: Box::new([int]),
                            },
                        ));
                    }
                    Some(item)
                }
                Expr::Call { method_name, .. } if method_name == "nonCallable" => {
                    invocations.push((
                        id,
                        LoweringInvocation {
                            member: DefId::new(DefKind::Field(MemberId::new(box_id, 0))),
                            polymorphic_signature: false,
                            vararg_element: None,
                            unchecked_args: Box::new([]),
                            unchecked_bound: false,
                            polymorphic_cast_target: None,
                            signature_parameters: None,
                            signature_result: None,
                            extension_receiver: None,
                            suspend: false,
                        },
                    ));
                    Some(int)
                }
                Expr::New { .. } => {
                    invocations.push((
                        id,
                        LoweringInvocation {
                            member: DefId::new(DefKind::Constructor(MemberId::new(box_id, 1))),
                            polymorphic_signature: false,
                            vararg_element: None,
                            unchecked_args: Box::new([]),
                            unchecked_bound: false,
                            polymorphic_cast_target: None,
                            signature_parameters: None,
                            signature_result: None,
                            extension_receiver: None,
                            suspend: false,
                        },
                    ));
                    Some(box_of_item)
                }
                _ => Some(sub),
            })
            .collect();
        let mut facts = BodyLoweringFacts::empty();
        facts.invocations = SparseMap::from_entries(invocations);
        BodyInferenceWithFacts {
            result: Arc::new(InferenceResult::new(
                ExprTypeMap::from_slots(slots),
                SparseMap::empty(),
                SparseMap::empty(),
                SparseMap::empty(),
                SparseMap::empty(),
                Vec::new(),
                InferenceExtras {
                    dispatch_receiver_types: SparseMap::from_entries(dispatch_receivers),
                    method_type_args: SparseMap::from_entries(method_type_args),
                    ..InferenceExtras::default()
                },
            )),
            facts: Arc::new(facts),
        }
    }

    with_body_facts(fallback_cases, || {
        let text = "class Item {}\n\
                    class Box<T> { <U> T pair(T a, U b) { return a; } Box(T value) {} }\n\
                    class Sub extends Box<Item> {}\n\
                    class A { void f(Sub s, Item it) { s.pair(it, 1); s.nonCallable(); new Box<Item>(it); } }";
        let observed = records(Language::Java, text);
        let item = SemanticType::new(
            SemanticShape::Nominal {
                name: "Item".into(),
                arguments: Vec::new(),
                outer: None,
            },
            TypeNullability::Unknown,
        );
        let int = SemanticType::new(
            SemanticShape::Primitive { name: "int".into() },
            TypeNullability::NotNull,
        );
        assert_eq!(
            record_at(&observed, text, "s.pair(it, 1)", TypeRole::Signature)
                .ty
                .shape,
            SemanticShape::Function {
                parameters: vec![item.clone(), int],
                result: Box::new(item.clone()),
                receiver: None,
                suspend: false,
            }
        );
        assert!(
            records_at(&observed, text, "s.nonCallable()", TypeRole::Signature).is_empty(),
            "non-function/non-constructor DefKind must omit Signature"
        );
        assert_eq!(
            record_at(&observed, text, "new Box<Item>(it)", TypeRole::Signature)
                .ty
                .shape,
            SemanticShape::Function {
                parameters: vec![item],
                result: Box::new(SemanticType::new(
                    SemanticShape::Void,
                    TypeNullability::NotNull
                )),
                receiver: None,
                suspend: false,
            }
        );
    });
}

#[test]
fn fallback_signature_handles_unresolved_parameters_unqualified_calls_and_facts_method_args() {
    fn fallback_edge_cases<'db>(
        db: &'db dyn Db,
        function: FunctionLoc<'db>,
    ) -> BodyInferenceWithFacts<'db> {
        let body = &vlie_hir_queries::function_body(db, function).body;
        let view = ClassViewKey::of_file(db, function.file(db));
        let host_id = resolve_type_id_in_view(db, view, "", "Host");
        let int = Type::new_primitive(db, PrimitiveType::Int);
        let long = Type::new_primitive(db, PrimitiveType::Long);
        let mut invocations = Vec::new();
        let mut facts_method_args = Vec::new();
        let mut intrinsic_signatures = Vec::new();
        let mut lambda_targets = Vec::new();
        let slots = body
            .exprs
            .iter()
            .map(|(id, expr)| match expr {
                Expr::Call { method_name, .. } if method_name == "broken" => {
                    let owner = host_id.expect("Host");
                    invocations.push((
                        id,
                        LoweringInvocation {
                            member: DefId::new(DefKind::Function(MemberId::new(owner, 0))),
                            polymorphic_signature: false,
                            vararg_element: None,
                            unchecked_args: Box::new([]),
                            unchecked_bound: false,
                            polymorphic_cast_target: None,
                            signature_parameters: None,
                            signature_result: None,
                            extension_receiver: None,
                            suspend: false,
                        },
                    ));
                    Some(int)
                }
                Expr::Call { method_name, .. } if method_name == "unqualified" => {
                    let owner = host_id.expect("Host");
                    invocations.push((
                        id,
                        LoweringInvocation {
                            member: DefId::new(DefKind::Function(MemberId::new(owner, 1))),
                            polymorphic_signature: false,
                            vararg_element: None,
                            unchecked_args: Box::new([]),
                            unchecked_bound: false,
                            polymorphic_cast_target: None,
                            signature_parameters: None,
                            signature_result: None,
                            extension_receiver: None,
                            suspend: false,
                        },
                    ));
                    if let Some(m_owner) =
                        vlie_hir_queries::method_type_param_owner(db, function.file(db), owner, 1)
                    {
                        facts_method_args.push((
                            id,
                            SolvedTypeArgs {
                                owner: m_owner,
                                args: Box::new([long]),
                            },
                        ));
                    }
                    Some(long)
                }
                Expr::PreIncrement { .. } => {
                    // Non-Function intrinsic signature triggers fallback to expression_type.
                    intrinsic_signatures.push((id, long));
                    Some(int)
                }
                Expr::Lambda { params, .. } if params.is_empty() => {
                    // Non-Function intrinsic signature on Java lambda omits body Expected.
                    intrinsic_signatures.push((id, int));
                    Some(int)
                }
                Expr::Lambda { .. } => {
                    lambda_targets.push((id, long));
                    Some(int)
                }
                _ => Some(int),
            })
            .collect();
        let mut facts = BodyLoweringFacts::empty();
        facts.invocations = SparseMap::from_entries(invocations);
        facts.method_type_args = SparseMap::from_entries(facts_method_args);
        facts.intrinsic_signatures = SparseMap::from_entries(intrinsic_signatures);
        facts.lambda_targets = SparseMap::from_entries(lambda_targets);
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
            facts: Arc::new(facts),
        }
    }

    with_body_facts(fallback_edge_cases, || {
        let java = "interface F { long apply(int a); }\n\
                    class Host {\n\
                        void broken(Missing m) {}\n\
                        static <U> U unqualified(U u) { return u; }\n\
                        void demo() {\n\
                            broken(null);\n\
                            unqualified(1);\n\
                            F nonFnIntrinsic = () -> 17;\n\
                            F unnamed = _ -> 18;\n\
                        }\n\
                    }";
        let observed = records(Language::Java, java);
        assert!(
            records_at(&observed, java, "broken(null)", TypeRole::Signature).is_empty(),
            "unresolved member parameter types must suppress fallback Signature"
        );
        let long = SemanticType::new(
            SemanticShape::Primitive {
                name: "long".into(),
            },
            TypeNullability::NotNull,
        );
        assert_eq!(
            record_at(&observed, java, "unqualified(1)", TypeRole::Signature)
                .ty
                .shape,
            SemanticShape::Function {
                parameters: vec![long.clone()],
                result: Box::new(long),
                receiver: None,
                suspend: false,
            },
            "unqualified fallback call must substitute from facts.method_type_args"
        );
        assert!(
            records_at(&observed, java, "17", TypeRole::Expected).is_empty(),
            "non-Function intrinsic signature on Java lambda must not emit body Expected"
        );
        assert!(
            records_at(&observed, java, "_ -> 18", TypeRole::Signature).is_empty(),
            "unnamed Java lambda parameter without binding omits Signature"
        );
        record_at(&observed, java, "18", TypeRole::Expected);

        let kt = "fun f(): Int { var x = 1; ++x; return x }";
        let kt_observed = records(Language::Kotlin, kt);
        assert_eq!(
            record_at(&kt_observed, kt, "++", TypeRole::Expression).ty,
            kotlin_nominal("kotlin.Int", &[]),
            "non-Function update signature must fall back to expression_type"
        );
    });
}
