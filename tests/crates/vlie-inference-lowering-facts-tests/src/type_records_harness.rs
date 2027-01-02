// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::cell::Cell;
use std::sync::Arc;

use vlie_core::type_record::{
    SemanticArgument, SemanticShape, SemanticType, TypeNullability, TypePosition, TypeRecord,
    TypeRole, TypeVariance,
};
use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{
    CompoundAssignOperator, DefId, DefKind, Expr, ExprTypeMap, FunctionLoc, InferenceExtras,
    InferenceResult, LiteralKind, MemberId, SolvedTypeArgs, SparseMap, SparseSet, TypeName,
};
use vlie_inference_context::state::{
    BodyInferenceWithFacts, BodyLoweringFacts, LoweringInvocation, LoweringReferenceSite,
};
use vlie_inference_context::walk_query_hooks::LoweringInferenceProvider;
use vlie_inference_interface::body_inference_hooks::BodyInferenceProvider;
use vlie_inference_lowering_facts::type_records::collect_file;
use vlie_salsa::{Db, DeclOrigin, FqName, Language, SourceFile, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::{
    CaptureBounds, CaptureSite, IntegerConstant, Nullability, PrimitiveType, Type, TypeArg,
    TypeKind,
};

pub(crate) type BodyFactsFn =
    for<'db> fn(&'db dyn Db, FunctionLoc<'db>) -> BodyInferenceWithFacts<'db>;
pub(crate) type BodyTypeFn = for<'db> fn(&'db dyn Db, FunctionLoc<'db>) -> Option<Type<'db>>;

thread_local! {
    static BODY_FACTS_OVERRIDE: Cell<Option<BodyFactsFn>> = const { Cell::new(None) };
    static FN_RETURN_OVERRIDE: Cell<Option<BodyTypeFn>> = const { Cell::new(None) };
    static PROPERTY_TYPE_OVERRIDE: Cell<Option<BodyTypeFn>> = const { Cell::new(None) };
}

struct RestoreBodyFacts(Option<BodyFactsFn>);

impl Drop for RestoreBodyFacts {
    fn drop(&mut self) {
        BODY_FACTS_OVERRIDE.set(self.0);
    }
}

struct RestoreFnReturn(Option<BodyTypeFn>);

impl Drop for RestoreFnReturn {
    fn drop(&mut self) {
        FN_RETURN_OVERRIDE.set(self.0);
    }
}

struct RestorePropertyType(Option<BodyTypeFn>);

impl Drop for RestorePropertyType {
    fn drop(&mut self) {
        PROPERTY_TYPE_OVERRIDE.set(self.0);
    }
}

pub(crate) fn with_body_facts<R>(hook: BodyFactsFn, run: impl FnOnce() -> R) -> R {
    let _guard = RestoreBodyFacts(BODY_FACTS_OVERRIDE.replace(Some(hook)));
    run()
}

pub(crate) fn with_body_hooks<R>(
    fn_return: Option<BodyTypeFn>,
    property_type: Option<BodyTypeFn>,
    run: impl FnOnce() -> R,
) -> R {
    let _fn_guard = RestoreFnReturn(FN_RETURN_OVERRIDE.replace(fn_return));
    let _prop_guard = RestorePropertyType(PROPERTY_TYPE_OVERRIDE.replace(property_type));
    run()
}

fn dispatch_body_facts<'db>(
    db: &'db dyn Db,
    function: FunctionLoc<'db>,
) -> BodyInferenceWithFacts<'db> {
    if let Some(hook) = BODY_FACTS_OVERRIDE.get() {
        return hook(db, function);
    }
    attributed_types(db, function)
}

fn dispatch_fn_return<'db>(db: &'db dyn Db, function: FunctionLoc<'db>) -> Option<Type<'db>> {
    FN_RETURN_OVERRIDE.get().and_then(|hook| hook(db, function))
}

fn dispatch_property_type<'db>(db: &'db dyn Db, function: FunctionLoc<'db>) -> Option<Type<'db>> {
    PROPERTY_TYPE_OVERRIDE
        .get()
        .and_then(|hook| hook(db, function))
}

fn default_declared_member<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    file: SourceFile,
    loc: &ItemLoc,
    member_index: u32,
) -> FunctionLoc<'db> {
    let (loc, index) =
        vlie_declaration_index::declared_member_loc(db, view, file, loc, member_index);
    FunctionLoc::of_member(db, file.file_id(db), loc, index)
}

// Provide attributed types independently of the collector. Deliberately give
// the synthetic statement nodes types too, so suppression is observable.
pub(crate) fn attributed_types<'db>(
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
    let view = ClassViewKey::of_file(db, function.file(db));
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
                Expr::Missing => Type::new_error(db),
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
    LoweringInferenceProvider { body_inference_with_facts: dispatch_body_facts }
}

inventory::submit! {
    BodyInferenceProvider {
        anonymous_supertype: |_, _, _| None,
        omitted_member_type: |_, _, _, _, _| None,
        inferred_member_return_type: |_, _, _, _, _| None,
        fn_inferred_return_type: dispatch_fn_return,
        property_type_from_body: dispatch_property_type,
        declared_member_function: default_declared_member,
        as_viewed: |_, _, _, ty| ty,
        inference_cyclic: |_, _| Arc::new(InferenceResult::empty()),
        first_stage_inference: |_, _| Arc::new(InferenceResult::empty()),
        completed_lexical_ancestor: |_, _| Arc::new(InferenceResult::empty()),
        implicit_return_is_acyclic: |_, _| true,
    }
}

pub(crate) fn records(language: Language, text: &str) -> Vec<TypeRecord> {
    let mut fixture = TestDb::new();
    let (source, _) = fixture.add_file_lang(text, language);
    fixture.seal_workspace();
    collect_file(fixture.db(), source, "example".into(), text)
}

pub(crate) fn records_at<'a>(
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

pub(crate) fn record_at<'a>(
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

pub(crate) fn kotlin_reflection_records(text: &str) -> Vec<TypeRecord> {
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

pub(crate) fn kotlin_nominal(name: &str, arguments: &[SemanticType]) -> SemanticType {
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
