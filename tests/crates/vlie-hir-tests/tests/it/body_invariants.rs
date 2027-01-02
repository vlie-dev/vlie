// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `vlie-hir-queries` data-structure invariants, arena validation, cycle
//! termination, ID stability across edits, and body enumeration.

use la_arena::{Arena, ArenaMap, Idx, RawIdx};
use rowan::{TextRange, TextSize};
use salsa::plumbing::AsId;
use smol_str::SmolStr;
use vlie_core::FileId;
use vlie_declaration_index::{ClassWalkEvent, walk_class};
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{
    AnnotationRef, Binding, BindingId, Body, BodySourceMap, CstPtr, Expr, ExprId, ExprSet,
    ExprTypeMap, FunctionLoc, FunctionSignature, InferenceExtras, InferenceResult, InnerBodies,
    JavaSites, LocalClassInfo, PatId, SparseMap, SparseSet, StmtId, anonymous_class_type_id,
    anonymous_method_item, counters, file_field_initializers, file_functions, function_body,
    function_contract, java_body_class_signatures, local_class_type_id, validate_body,
};
use vlie_item_tree::{Item, TypeRef, queries::item_tree};
use vlie_parse_queries::{AstNode, ParseMode, parse_java};
use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId, VlieDatabase};
use vlie_syntax_kind::SyntaxKind;

#[test]
fn cst_ptr_to_node_returns_none_for_out_of_range_root() {
    let root = parse_java("class A { int x = 1; }", ParseMode::Full)
        .tree()
        .syntax()
        .clone();
    let field = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::FIELD_DECL)
        .expect("field node");
    // Pointer starting before `field`'s offset must return None, not panic.
    let before = CstPtr::from_file_range(
        TextRange::new(TextSize::from(0), TextSize::from(5)),
        SyntaxKind::CLASS_DECL,
        TextSize::default(),
    );
    assert!(before.node_in_file(&field, TextSize::default()).is_none());
    // Pointer extending past the file root must return None, not panic.
    let past_end = CstPtr::from_file_range(
        TextRange::new(TextSize::from(100), TextSize::from(120)),
        SyntaxKind::CLASS_DECL,
        TextSize::default(),
    );
    assert!(past_end.node_in_file(&root, TextSize::default()).is_none());
    // Valid pointer inside `field` still resolves.
    let valid = CstPtr::from_file_range(
        field.text_range(),
        SyntaxKind::FIELD_DECL,
        TextSize::default(),
    );
    assert_eq!(valid.node_in_file(&root, TextSize::default()), Some(field));
}

#[test]
fn validate_body_checks_nested_ids_and_side_tables() {
    let db = VlieDatabase::new();
    let dangling_expr: ExprId<'_> = Idx::from_raw(RawIdx::from_u32(99));
    let dangling_pat: PatId<'_> = Idx::from_raw(RawIdx::from_u32(99));
    let dangling_context_pat: PatId<'_> = Idx::from_raw(RawIdx::from_u32(98));
    let context_type = TypeRef::named(Vec::new(), vlie_item_tree::Name::new("Context"));
    let dangling_stmt: StmtId<'_> = Idx::from_raw(RawIdx::from_u32(99));
    let dangling_binding: BindingId<'_> = Idx::from_raw(RawIdx::from_u32(99));

    let mut exprs: Arena<Expr<'_>> = Arena::default();
    let e0 = exprs.alloc(Expr::Missing);
    let anon_ty = TypeId::new(&db, DeclOrigin::Error, FqName::empty());
    let e_anon = exprs.alloc(Expr::NewAnonymous {
        base_type: TypeRef::named(Vec::new(), vlie_item_tree::Name::new("A")),
        args: Box::new([]),
        type_args: Box::new([]),
        anonymous_type_id: anon_ty,
        outer: Some(dangling_expr),
    });
    let e_lambda = exprs.alloc(Expr::Lambda {
        params: Box::new([]),
        param_types: Box::new([]),
        return_type: None,
        body: e0,
        label: None,
        signature: Some(Box::new(FunctionSignature {
            receiver_type: None,
            context_params: Box::new([(dangling_context_pat, context_type.clone())]),
            type_params: Box::new([]),
            param_defaults: Box::new([(dangling_pat, dangling_expr)]),
            vararg: Some(dangling_pat),
        })),
    });
    let e_annotated = exprs.alloc(Expr::Annotated {
        expr: e0,
        annotations: Box::new([AnnotationRef {
            name: SmolStr::new_inline("A"),
            qualifier: None,
            arguments: Box::new([dangling_expr]),
        }]),
    });

    let mut bindings: Arena<Binding<'_>> = Arena::default();
    let b0 = bindings.alloc(Binding {
        name: SmolStr::new_inline("x"),
        is_mutable: false,
        annotations: Box::new([AnnotationRef {
            name: SmolStr::new_inline("A"),
            qualifier: None,
            arguments: Box::new([dangling_expr]),
        }]),
    });

    let mut local_declarations = ArenaMap::default();
    local_declarations.insert(b0, dangling_stmt);
    local_declarations.insert(dangling_binding, dangling_stmt);

    let body = Body {
        exprs,
        bindings,
        body_expr: Some(e0),
        context_params: Box::new([(dangling_context_pat, context_type)]),
        for_update_exprs: ExprSet::from(vec![dangling_expr]),
        loop_condition_tests: ExprSet::from(vec![dangling_expr]),
        statement_exprs: ExprSet::from(vec![dangling_expr]),
        local_declarations,
        ..Body::default()
    };
    let mut violations = validate_body(&body);
    violations.sort();

    let mut expected = vec![
        format!("context_params[0]: PatId {dangling_context_pat:?} out of range (len=0)"),
        format!("expr[{e_lambda:?}]: PatId {dangling_context_pat:?} out of range (len=0)"),
        format!("for_update_exprs[0]: ExprId {dangling_expr:?} out of range (len=4)"),
        format!("loop_condition_tests[0]: ExprId {dangling_expr:?} out of range (len=4)"),
        format!("statement_exprs[0]: ExprId {dangling_expr:?} out of range (len=4)"),
        format!("local_declarations[{b0:?}]: StmtId {dangling_stmt:?} out of range (len=0)"),
        format!(
            "local_declarations[{dangling_binding:?}]: BindingId {dangling_binding:?} out of range (len=1)"
        ),
        format!(
            "local_declarations[{dangling_binding:?}]: StmtId {dangling_stmt:?} out of range (len=0)"
        ),
        format!("expr[{e_anon:?}]: ExprId {dangling_expr:?} out of range (len=4)"),
        format!("expr[{e_lambda:?}]: PatId {dangling_pat:?} out of range (len=0)"),
        format!("expr[{e_lambda:?}]: ExprId {dangling_expr:?} out of range (len=4)"),
        format!("expr[{e_lambda:?}]: PatId {dangling_pat:?} out of range (len=0)"),
        format!("expr[{e_annotated:?}]: ExprId {dangling_expr:?} out of range (len=4)"),
        format!("binding[{b0:?}]: ExprId {dangling_expr:?} out of range (len=4)"),
    ];
    expected.sort();
    assert_eq!(violations, expected);
}

#[test]
fn same_capture_environment_treats_none_and_empty_extras_as_equal() {
    let db = VlieDatabase::new();
    let e0: ExprId<'_> = Idx::from_raw(RawIdx::from_u32(0));
    let e1: ExprId<'_> = Idx::from_raw(RawIdx::from_u32(1));
    let receiver = vlie_type_model::Type::new_primitive(&db, vlie_type_model::PrimitiveType::Int);
    let excluded = vlie_hir_queries::Narrowing::IsNotType(receiver);
    let plain = InferenceResult::empty();
    let schema = TypeId::new(
        &db,
        DeclOrigin::Schema {
            location: vlie_salsa::SchemaLocation {
                file: FileId::new(1),
                top_level: Some(0),
                nesting: Box::new([]),
                owner: vlie_salsa::BodyOwner::Member(0),
                inner: Box::new([]),
                call: 0,
            },
            columns: std::sync::Arc::from([SmolStr::new("column")]),
        },
        FqName::from_segments("", &["<schema>"]),
    );
    let sources = vlie_hir_queries::SchemaSources {
        schema,
        columns: Box::new([vlie_hir_queries::SchemaColumnSource::Expression(e1)]),
    };
    let extras = InferenceExtras {
        schema_sources: SparseMap::from_entries(vec![(e0, sources.clone())]),
        contextual_integer_types: SparseMap::empty(),
        dispatch_receiver_types: SparseMap::from_entries(vec![(e0, receiver)]),
        method_type_args: SparseMap::empty(),
        call_candidates: SparseMap::empty(),
        super_calls_omitting_arguments: SparseSet::from_keys(vec![e0]),
        method_ref_resolutions: SparseMap::empty(),
        constructor_resolutions: SparseMap::empty(),
        delegated_constructors: SparseMap::empty(),
        type_ref_resolutions: Box::new([]),
        type_names: SparseMap::empty(),
        self_recursive_calls: SparseSet::from_keys(vec![e0]),
        final_bindings: SparseSet::empty(),
        record_component_types: SparseMap::empty(),
        anonymous_creation_throws: SparseMap::empty(),
        anonymous_supertypes: SparseMap::empty(),
        serializable_functions: SparseSet::empty(),
        smart_casts: SparseSet::empty(),
        value_callees: SparseMap::empty(),
        implicit_returns_read: Box::new([]),
        implicit_return_calls: SparseMap::empty(),
        compound_assign_operators: SparseMap::empty(),
        assignment_value_types: SparseMap::empty(),
        capture_value_types: Box::new([]),
        capture_in_place_closures: SparseSet::empty(),
        has_capture_candidates: false,
        ruled_out: SparseMap::from_entries(vec![(e1, vec![excluded.clone()].into_boxed_slice())]),
        captured_subjects: SparseSet::from_keys(vec![e0]),
        operator_resolutions: Box::new([]),
        update_setters: SparseMap::empty(),
        java_property_calls: SparseSet::empty(),
        when_coverage: Default::default(),
        java_exhaustive_switches: Default::default(),
        dead_normal_exits: Default::default(),
        null_only_elvis_operands: SparseSet::from_keys(vec![e0]),
        lambda_invocations: SparseMap::empty(),
        lambda_outcomes: SparseMap::empty(),
        nonlocal_loop_jumps: SparseMap::empty(),
        lambda_receivers: SparseMap::empty(),
        discarded_lambda_values: SparseSet::empty(),
        converted_lambda_params: SparseMap::empty(),
        implicit_it_reads: SparseSet::from_keys(vec![e1]),
        class_facts: Box::new([]),
        class_aliases: Box::new([]),
        class_implicit_params: Box::new([]),
        initializer_flow: None,
    };
    let with_non_capture_extra = InferenceResult::new(
        ExprTypeMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        Vec::new(),
        extras,
    );
    assert!(with_non_capture_extra.has_extras());
    assert!(with_non_capture_extra.super_call_omits_arguments(e0));
    assert!(!with_non_capture_extra.super_call_omits_arguments(e1));
    assert!(with_non_capture_extra.reads_implicit_it(e1));
    assert!(!with_non_capture_extra.reads_implicit_it(e0));
    assert!(!plain.super_call_omits_arguments(e0));
    assert!(!plain.reads_implicit_it(e1));
    assert_eq!(with_non_capture_extra.schema_sources(e0), Some(&sources));
    assert_eq!(
        with_non_capture_extra.dispatch_receiver_type(e0),
        Some(receiver)
    );
    assert_eq!(with_non_capture_extra.ruled_out(e1), &[excluded]);
    assert!(with_non_capture_extra.is_captured_subject(e0));
    assert!(!with_non_capture_extra.is_captured_subject(e1));
    assert!(plain.same_capture_environment(&with_non_capture_extra));
    assert!(with_non_capture_extra.same_capture_environment(&plain));
}

#[test]
fn initializer_flow_retains_present_empty_transfer() {
    let absent = InferenceResult::empty();
    let flow = vlie_hir_queries::InitializerFlow::default();
    let present = InferenceResult::new(
        ExprTypeMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        Vec::new(),
        InferenceExtras {
            initializer_flow: Some(Box::new(flow.clone())),
            ..Default::default()
        },
    );
    assert!(!absent.has_extras());
    assert!(absent.initializer_flow().is_none());
    assert!(present.has_extras());
    assert_eq!(present.initializer_flow(), Some(&flow));
}

#[test]
fn null_only_elvis_operands_retain_compact_flow_extras() {
    use vlie_hir_queries::{
        HirNode, TypedFlow,
        flow::{FlowEdgeKind, FlowPoint, flow_skeleton},
    };

    let (mut fixture, file) = TestDb::single_kotlin("fun f(value: Nothing?) { value ?: return }");
    fixture.seal_workspace();
    let db = fixture.db();
    let func = file_functions(db, file)[0];
    let body = function_body(db, func);
    let lhs = body
        .body
        .exprs
        .iter()
        .find_map(|(_, expr)| match expr {
            Expr::Elvis { expr, .. } => Some(*expr),
            _ => None,
        })
        .expect("Elvis left operand");
    let skeleton = flow_skeleton(db, func);
    let plain = InferenceResult::empty();
    let infer = InferenceResult::new(
        ExprTypeMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        Vec::new(),
        InferenceExtras {
            null_only_elvis_operands: SparseSet::from_keys(vec![lhs]),
            ..Default::default()
        },
    );
    assert!(!plain.has_extras());
    assert!(infer.has_extras());

    let exit = FlowPoint::Exit(HirNode::Expr(lhs));
    let original = TypedFlow::new(&skeleton, &plain);
    let typed = TypedFlow::new(&skeleton, &infer);
    let mut bypass = original
        .structural_edge(exit, FlowEdgeKind::NonNull)
        .expect("non-null bypass");
    assert_eq!(bypass.kind, FlowEdgeKind::NonNull);
    bypass.kind = FlowEdgeKind::Dead;
    assert_eq!(
        typed.structural_edge(exit, FlowEdgeKind::NonNull),
        Some(bypass)
    );
    let fallback = original
        .structural_edge(exit, FlowEdgeKind::Null)
        .expect("null fallback");
    assert_eq!(
        typed.structural_edge(exit, FlowEdgeKind::Null),
        Some(fallback)
    );
    assert!(typed.value_exception(lhs).is_none());
}

#[test]
fn file_field_initializers_is_empty_for_kotlin_without_lowering() {
    let bodies_lowered = || {
        counters::snapshot()
            .iter()
            .find(|c| c.name == "bodies_lowered")
            .expect("bodies_lowered counter")
            .value
    };
    let (mut db, sf) = TestDb::single_kotlin("class C { val a = 1\n fun f() { object {} } }");
    db.seal_workspace();
    let before = bodies_lowered();
    let fields = file_field_initializers(db.db(), sf);
    let after = bodies_lowered();
    assert!(fields.is_empty());
    assert_eq!(
        before, after,
        "Kotlin file_field_initializers must not lower any body"
    );
}

#[test]
fn body_ids_stay_stable_under_edit_in_another_body() {
    #[derive(Debug, PartialEq, Eq)]
    struct BodySnapshot {
        func_id: salsa::Id,
        body_expr: Option<u32>,
        expr_count: usize,
        x_binding: u32,
        root_scope: u32,
        expr_scopes: Vec<(u32, u32)>,
        local_tid: salsa::Id,
        anon_tid: salsa::Id,
    }

    fn snapshot_body(db: &dyn vlie_salsa::Db, func: FunctionLoc<'_>) -> BodySnapshot {
        let bwsm = function_body(db, func);
        let local_tid = local_class_type_id(db, &bwsm.body, func, 0).expect("local class");
        let anon_tid = anonymous_class_type_id(db, func, 0);
        let x_binding = bwsm
            .body
            .bindings
            .iter()
            .find(|(_, b)| b.name == "x")
            .map(|(id, _)| id)
            .expect("x binding");
        let mut expr_scopes: Vec<(u32, u32)> = bwsm
            .scopes
            .expr_scopes
            .iter()
            .map(|(e, s)| (e.into_raw().into_u32(), s.into_raw().into_u32()))
            .collect();
        expr_scopes.sort_unstable();
        BodySnapshot {
            func_id: func.as_id(),
            body_expr: bwsm.body.body_expr.map(|e| e.into_raw().into_u32()),
            expr_count: bwsm.body.exprs.len(),
            x_binding: x_binding.into_raw().into_u32(),
            root_scope: bwsm.scopes.root.into_raw().into_u32(),
            expr_scopes,
            local_tid: local_tid.as_id(),
            anon_tid: anon_tid.as_id(),
        }
    }

    let java_before = "class C {\n\
        void first() { int a = 1; }\n\
        int second(int p) {\n\
            class Local { int g() { return p; } }\n\
            Object o = new Object() { int h() { return p; } };\n\
            int x = p + 1;\n\
            return x;\n\
        }\n\
    }\n";
    let java_after = "class C {\n\
        void first() {\n\
            int a = 1;\n\
            int b = a + 2;\n\
            class Added { void m() {} }\n\
            Object extra = new Object() {};\n\
        }\n\
        int second(int p) {\n\
            class Local { int g() { return p; } }\n\
            Object o = new Object() { int h() { return p; } };\n\
            int x = p + 1;\n\
            return x;\n\
        }\n\
    }\n";
    let (mut db, sf) = TestDb::single_java(java_before);
    db.seal_workspace();
    let before_snap = {
        let second = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 1);
        snapshot_body(db.db(), second)
    };
    db.set_file_text(sf, java_after);
    let after_snap = {
        let second = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 1);
        snapshot_body(db.db(), second)
    };
    assert_eq!(before_snap, after_snap);

    let kt_before = "fun first() { val a = 1 }\n\
        fun second(p: Int): Int {\n\
            class Local { fun g() = p }\n\
            val o = object { fun h() = p }\n\
            val x = p + 1\n\
            return x\n\
        }\n";
    let kt_after = "fun first() {\n\
            val a = 1\n\
            val b = a + 2\n\
            class Added { fun m() {} }\n\
            val extra = object {}\n\
        }\n\
        fun second(p: Int): Int {\n\
            class Local { fun g() = p }\n\
            val o = object { fun h() = p }\n\
            val x = p + 1\n\
            return x\n\
        }\n";
    let (mut db, sf) = TestDb::single_kotlin(kt_before);
    db.seal_workspace();
    let before_snap = {
        let second = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(1), 0);
        snapshot_body(db.db(), second)
    };
    db.set_file_text(sf, kt_after);
    let after_snap = {
        let second = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(1), 0);
        snapshot_body(db.db(), second)
    };
    assert_eq!(before_snap, after_snap);
}

#[test]
fn local_and_anonymous_classes_found_from_all_declaration_sites() {
    let java = "\
interface I {
    Object IFACE_FIELD = new Object() { void fromIfaceField() {} };
}
enum E {
    A(new Object() { void fromEnumArg() {} }) {
        void fromEnumConst() {
            class FromEnumMethod { void m() {} }
        }
    };
    E(Object o) {}
}
class C {
    Object f = new Object() { void fromField() {} };
    { class FromInit { void fromInit() {} } }
    C() { class FromCtor { void fromCtor() {} } }
    void method() {
        class OuterLocal {
            class MemberOfLocal { void fromMemberOfLocal() {} }
        }
        Object o = new Object() {
            class MemberOfAnon { void fromMemberOfAnon() {} }
            void fromAnon() {}
        };
        enum LocalEnum {
            X { void fromLocalEnumConst() {} }
        }
    }
}
record R(int x) {
    R {
        class FromCompactCtor { void fromCompactCtor() {} }
    }
}
";
    let (mut db, sf) = TestDb::single_java(java);
    db.seal_workspace();
    let db = db.db();
    let mut method_names: Vec<String> = file_functions(db, sf)
        .into_iter()
        .filter_map(|f| anonymous_method_item(db, f).map(|m| m.name.as_str().to_owned()))
        .collect();
    method_names.sort();
    for expected in [
        "fromIfaceField",
        "fromEnumArg",
        "fromEnumConst",
        "m",
        "fromField",
        "fromInit",
        "fromCtor",
        "fromMemberOfLocal",
        "fromMemberOfAnon",
        "fromAnon",
        "fromLocalEnumConst",
        "fromCompactCtor",
    ] {
        assert!(
            method_names.iter().any(|n| n == expected),
            "Java inner class method `{expected}` missing from file_functions: {method_names:?}"
        );
    }

    let kotlin = "\
open class Base(x: Any)
interface Face
fun topFun(d: Any = object { fun fromParamDefault() {} }) {
    class TopLocal { fun fromTopLocal() {} }
}
val topProp = object { fun fromTopProp() {} }
val topGetter: Any
    get() = object { fun fromTopGetter() {} }
class C(
    p: Any = object { fun fromCtorDefault() {} },
) : Base(object { fun fromSuperArg() {} }),
    Face by object : Face { fun fromDelegate() {} } {
    val memberProp = object { fun fromMemberProp() {} }
    init { class FromInit { fun fromInit() {} } }
    constructor() : this(object { fun fromSecondaryCtor() {} })
}
enum class KE {
    ONE { fun fromEnumEntry() {} }
}
";
    let (mut db, sf) = TestDb::single_kotlin(kotlin);
    db.seal_workspace();
    let db = db.db();
    let mut kt_names: Vec<String> = file_functions(db, sf)
        .into_iter()
        .filter_map(|f| anonymous_method_item(db, f).map(|m| m.name.as_str().to_owned()))
        .collect();
    kt_names.sort();
    for expected in [
        "fromParamDefault",
        "fromTopLocal",
        "fromTopProp",
        "fromTopGetter",
        "fromCtorDefault",
        "fromSuperArg",
        "fromDelegate",
        "fromMemberProp",
        "fromInit",
        "fromSecondaryCtor",
        "fromEnumEntry",
    ] {
        assert!(
            kt_names.iter().any(|n| n == expected),
            "Kotlin inner class method `{expected}` missing from file_functions: {kt_names:?}"
        );
    }
}

#[test]
fn malformed_cyclic_arenas_terminate_without_panic() {
    let db = VlieDatabase::new();
    let func = FunctionLoc::of_member(&db, FileId::new(1), ItemLoc::top_level(0), 0);

    // 1. Cyclic `parent_local_index` in `local_class_type_id`.
    let make_local = |parent| LocalClassInfo {
        name: SmolStr::new_inline("C"),
        declaration_site: CstPtr::from_file_range(
            TextRange::empty(TextSize::from(0)),
            SyntaxKind::CLASS_DECL,
            TextSize::default(),
        ),
        methods: Box::new([]),
        bodies: InnerBodies::default(),
        parent_local_index: Some(parent),
        parent_anonymous_index: None,
        type_params: Box::new([]),
        superclass: None,
        interfaces: Box::new([]),
        kind: vlie_item_tree::ClassKind::Class,
    };
    let empty_body = Body {
        local_classes: Box::new([make_local(1), make_local(0)]),
        ..Body::default()
    };
    assert_eq!(local_class_type_id(&db, &empty_body, func, 0), None);

    // 2. Foreign `BindingId` in `Body::is_property`.
    let foreign_binding: BindingId<'_> = Idx::from_raw(RawIdx::from_u32(42));
    assert!(!empty_body.is_property(foreign_binding));

    // 3. Cyclic `Expr::Annotated` in `Body::unannotated`, plus out-of-bounds id.
    let mut ann_exprs: Arena<Expr<'_>> = Arena::default();
    let a0 = ann_exprs.alloc(Expr::Missing);
    let a1 = ann_exprs.alloc(Expr::Annotated {
        expr: a0,
        annotations: Box::new([]),
    });
    ann_exprs[a0] = Expr::Annotated {
        expr: a1,
        annotations: Box::new([]),
    };
    let ann_body = Body {
        exprs: ann_exprs,
        ..Body::default()
    };
    assert_eq!(ann_body.unannotated(a0), None);
    let dangling: ExprId<'_> = Idx::from_raw(RawIdx::from_u32(99));
    assert_eq!(ann_body.unannotated(dangling), None);

    // 4. Cyclic `Expr::FieldAccess` in `BodySourceMap::expr_diagnostic_range_in_body`
    // and `JavaSites::qualified_name`.
    let mut chain_exprs: Arena<Expr<'_>> = Arena::default();
    let f0 = chain_exprs.alloc(Expr::Missing);
    let f1 = chain_exprs.alloc(Expr::FieldAccess {
        receiver: f0,
        name: SmolStr::new_inline("b"),
    });
    chain_exprs[f0] = Expr::FieldAccess {
        receiver: f1,
        name: SmolStr::new_inline("a"),
    };
    let chain_body = Body {
        exprs: chain_exprs,
        ..Body::default()
    };
    let source_map = BodySourceMap::default();
    assert_eq!(
        source_map.expr_diagnostic_range_in_body(&chain_body, f0),
        TextRange::default()
    );
    let mut java_sites = JavaSites::default();
    java_sites.record_name_chain(f0);
    assert_eq!(java_sites.qualified_name(&chain_body, f0), None);
}

#[test]
fn java_body_class_signatures_skips_annotations_and_handles_nested_generics() {
    let source = "\
@interface Ann { Class<?> value(); }
class Outer {
    void m() {
        class Local<T extends java.util.List<java.util.Map<String, Integer>>> {
            @Ann(Deprecated.class)
            java.util.Set<@Ann(Object.class) String> f;
            <U extends T> java.util.List<U> g(java.util.Map<String, U> p) throws Exception {
                return null;
            }
        }
    }
}
";
    let (mut db, sf) = TestDb::single_java(source);
    db.seal_workspace();
    let sigs = java_body_class_signatures(db.db(), sf);
    assert_eq!(sigs.len(), 1);
    let names: Vec<&str> = sigs[0]
        .1
        .iter()
        .filter_map(|s| s.names.last().map(SmolStr::as_str))
        .collect();
    for expected in [
        "List",
        "Map",
        "String",
        "Integer",
        "Set",
        "T",
        "U",
        "Exception",
    ] {
        assert!(
            names.contains(&expected),
            "expected `{expected}` in signature types: {names:?}"
        );
    }
    for skipped in ["Ann", "Deprecated", "Object"] {
        assert!(
            !names.contains(&skipped),
            "annotation type `{skipped}` must not appear in signature types: {names:?}"
        );
    }
}

#[test]
fn duplicate_named_calls_in_place_argument_is_ignored() {
    let source = "\
import kotlin.contracts.*
fun f(a: () -> Unit, b: () -> Unit) {
    contract { callsInPlace(lambda = a, lambda = b) }
    a()
    b()
}";
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let db = db.db();
    let func = file_functions(db, file)[0];
    assert!(function_contract(db, func).is_empty());
}

#[test]
fn walk_class_visits_nested_classes_in_dfs_declaration_order() {
    let source = "\
class Outer {
    void before() {}
    class Mid {
        class Deep {
            void inside() {}
        }
    }
    void after() {}
}
";
    let (mut db, sf) = TestDb::single_java(source);
    db.seal_workspace();
    let tree = item_tree(db.db(), sf);
    let Item::Class(outer) = &tree.items[0] else {
        panic!("expected Outer class");
    };
    let mut trace = Vec::new();
    for event in walk_class(outer, ItemLoc::top_level(0)) {
        match event {
            ClassWalkEvent::EnterClass(c, _) => {
                trace.push(format!("enter:{}", c.name.as_ref().unwrap().as_str()));
            }
            ClassWalkEvent::Member {
                member: vlie_item_tree::MemberItem::Method(m),
                ..
            } => {
                trace.push(format!("method:{}", m.name.as_str()));
            }
            ClassWalkEvent::LeaveClass(c, _) => {
                trace.push(format!("leave:{}", c.name.as_ref().unwrap().as_str()));
            }
            ClassWalkEvent::Member { .. } => {}
        }
    }
    assert_eq!(
        trace,
        [
            "enter:Outer",
            "method:before",
            "enter:Mid",
            "enter:Deep",
            "method:inside",
            "leave:Deep",
            "leave:Mid",
            "method:after",
            "leave:Outer",
        ]
    );
}
