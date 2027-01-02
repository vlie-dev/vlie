// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use la_arena::{Idx, RawIdx};
use rowan::{TextRange, TextSize};
use vlie_core::FileId;
use vlie_declaration_types::ItemLoc;
use vlie_hir_model::{
    AnnotationRef, BinaryOp, Binding, Body, BodyScopes, BodySites, BodySourceMap,
    BodyWithSourceMap, CstPtr, DefId, DefKind, Expr, ExprId, ExprSet, ForEachOp, FunctionLoc,
    InnerClass, InnerMember, InnerStep, JavaSites, JavacSite, Label, MemberId, Pat, ReturnScope,
    SafeSelector, SparseMap, SparseSet, unwrap_annotated_lambda,
};
use vlie_salsa::VlieDatabase;
use vlie_syntax_kind::SyntaxKind;

fn id(index: u32) -> ExprId<'static> {
    Idx::from_raw(RawIdx::from_u32(index))
}

fn range(start: u32, end: u32) -> TextRange {
    TextRange::new(TextSize::from(start), TextSize::from(end))
}

#[test]
fn sparse_map_retains_last_duplicate_and_orders_all_views() {
    let map = SparseMap::from_entries(vec![
        (u32::MAX, "end"),
        (4, "old"),
        (0, "first"),
        (4, "middle"),
        (4, "last"),
    ]);
    assert_eq!(map.len(), 3);
    assert!(!map.is_empty());
    assert_eq!(
        map.as_slice(),
        &[(0, "first"), (4, "last"), (u32::MAX, "end")]
    );
    assert_eq!(
        map.iter().map(|(k, v)| (k, *v)).collect::<Vec<_>>(),
        map.as_slice()
    );
    assert_eq!(
        map.values().copied().collect::<Vec<_>>(),
        ["first", "last", "end"]
    );
    assert_eq!(map.get(4), Some(&"last"));
    assert!(map.contains_key(u32::MAX));
    assert_eq!(map.get(3), None);
    assert!(!map.contains_key(5));
    let empty: SparseMap<u32, &str> = SparseMap::from_entries(Vec::new());
    assert_eq!(empty, SparseMap::default());
    assert!(empty.is_empty());
    assert_eq!(empty.len(), 0);
    assert_eq!(empty.get(0), None);
}

#[test]
fn sparse_and_expression_sets_are_sorted_unique_and_handle_absent_keys() {
    let keys = vec![id(8), id(0), id(8), id(u32::MAX), id(0)];
    let set = SparseSet::from_keys(keys.clone());
    let expressions = ExprSet::from(keys);
    let expected = [id(0), id(8), id(u32::MAX)];
    assert_eq!(set.as_slice(), expected);
    assert_eq!(set.iter().collect::<Vec<_>>(), expected);
    assert_eq!(set.len(), expected.len());
    assert!(!set.is_empty());
    assert_eq!(expressions.iter().collect::<Vec<_>>(), expected);
    for key in expected {
        assert!(set.contains(key));
        assert!(expressions.contains(&key));
    }
    assert!(!set.contains(id(1)));
    assert!(!expressions.contains(&id(1)));
    let empty = SparseSet::<ExprId<'_>>::from_keys(Vec::new());
    assert_eq!(empty, SparseSet::default());
    assert!(empty.is_empty());
    assert!(!empty.contains(id(0)));
    assert!(!ExprSet::default().contains(&id(0)));
}

#[test]
fn sparse_map_matches_ordered_last_write_model_for_generated_entries() {
    for seed in 0..32_u32 {
        let entries: Vec<_> = (0..64_u32)
            .map(|value| ((value * 13 + seed) % 17, value))
            .collect();
        let expected = entries
            .iter()
            .copied()
            .collect::<std::collections::BTreeMap<_, _>>();
        let map = SparseMap::from_entries(entries);
        assert_eq!(
            map.iter().map(|(k, v)| (k, *v)).collect::<Vec<_>>(),
            expected.into_iter().collect::<Vec<_>>()
        );
    }
}

#[test]
fn function_address_interning_distinguishes_owner_and_inner_path() {
    let db = VlieDatabase::new();
    let file = FileId::new(1);
    let loc = ItemLoc::top_level(0);
    let outer = FunctionLoc::of_member(&db, file, loc.clone(), 2);
    assert_eq!(outer, FunctionLoc::of_member(&db, file, loc.clone(), 2));
    assert_ne!(outer, FunctionLoc::of_member(&db, file, loc.clone(), 3));
    assert_ne!(outer, FunctionLoc::class_init(&db, file, loc.clone()));
    assert_ne!(
        FunctionLoc::accessor(&db, file, loc.clone(), 0, false),
        FunctionLoc::accessor(&db, file, loc, 0, true)
    );
    assert_eq!(outer.parent(&db), outer);
    assert_eq!(outer.member(&db), Some(2));
    assert!(outer.inner(&db).is_empty());
    assert!(FunctionLoc::script(&db, file).in_file_scope(&db));
    let first = outer.child(
        &db,
        InnerStep {
            class: InnerClass::Local(0),
            member: InnerMember::Method(1),
        },
    );
    let second = first.child(
        &db,
        InnerStep {
            class: InnerClass::Anonymous(2),
            member: InnerMember::Method(3),
        },
    );
    assert_eq!(first.parent(&db), outer);
    assert_eq!(first.annotated(&db), None);
    assert_eq!(second.parent(&db), first);
    assert_eq!(second.inner(&db).len(), 2);
    assert_eq!(second.inner_class(&db), Some(InnerClass::Anonymous(2)));
    assert_eq!(second.inner_method_index(&db), Some(3));
}

#[test]
fn definition_kind_distinguishes_members_even_with_same_owner_and_index() {
    let db = VlieDatabase::new();
    let func = FunctionLoc::script(&db, FileId::new(1));
    let ty = vlie_hir_model::anonymous_class_type_id(&db, func, 0);
    let other = vlie_hir_model::anonymous_class_type_id(&db, func, 1);
    let member = MemberId::new(ty, 0);
    assert_eq!(member, MemberId::new(ty, 0));
    assert_ne!(member, MemberId::new(other, 0));
    assert_ne!(member, MemberId::new(ty, 1));
    let ids = [
        DefKind::Type(ty),
        DefKind::Field(member),
        DefKind::Function(member),
        DefKind::Property(member),
        DefKind::Constructor(member),
    ];
    let unique: rustc_hash::FxHashSet<_> = ids.into_iter().map(DefId::new).collect();
    assert_eq!(unique.len(), ids.len());
    assert!(unique.contains(&DefId::new(DefKind::Function(member))));
}

#[test]
fn binary_value_production_distinguishes_operator_calls_from_structural_results() {
    for op in [
        BinaryOp::Add,
        BinaryOp::Sub,
        BinaryOp::Mul,
        BinaryOp::Div,
        BinaryOp::Mod,
        BinaryOp::BitAnd,
        BinaryOp::BitOr,
        BinaryOp::Xor,
        BinaryOp::Shl,
        BinaryOp::Shr,
        BinaryOp::UShr,
    ] {
        assert!(
            Expr::BinaryOp {
                lhs: id(0),
                rhs: id(1),
                op
            }
            .produces_own_value(),
            "{op:?}"
        );
    }
    for op in [
        BinaryOp::And,
        BinaryOp::Or,
        BinaryOp::Eq,
        BinaryOp::Ne,
        BinaryOp::RefEq,
        BinaryOp::RefNe,
        BinaryOp::Lt,
        BinaryOp::Gt,
        BinaryOp::Le,
        BinaryOp::Ge,
        BinaryOp::In,
        BinaryOp::NotIn,
    ] {
        assert!(
            !Expr::BinaryOp {
                lhs: id(0),
                rhs: id(1),
                op
            }
            .produces_own_value(),
            "{op:?}"
        );
    }
    assert_eq!(ForEachOp::Start.method_name(), "iterator");
    assert_eq!(ForEachOp::HasNext.method_name(), "hasNext");
    assert_eq!(ForEachOp::Next.method_name(), "next");
}

fn call<'db>(receiver: Option<ExprId<'db>>, name: &str, args: &[ExprId<'db>]) -> Expr<'db> {
    Expr::Call {
        receiver,
        method_name: name.into(),
        args: args.into(),
        arg_names: Box::new([]),
        type_args: Box::new([]),
        outer: None,
    }
}

#[test]
fn safe_selector_classifies_property_method_and_function_invoke() {
    let mut body = Body::default();
    let receiver = body.exprs.alloc(Expr::Missing);
    let other = body.exprs.alloc(Expr::Missing);
    let argument = body.exprs.alloc(Expr::Missing);
    let property = body.exprs.alloc(Expr::FieldAccess {
        receiver,
        name: "p".into(),
    });
    let method = body.exprs.alloc(call(Some(receiver), "f", &[argument]));
    let asserted = body.exprs.alloc(Expr::NotNullAssert(receiver));
    let invoke = body
        .exprs
        .alloc(call(Some(other), "invoke", &[asserted, argument]));
    let wrong = body.exprs.alloc(call(Some(other), "invoke", &[receiver]));
    let no_args = body.exprs.alloc(call(Some(other), "invoke", &[]));
    assert_eq!(
        body.safe_selector(receiver, property),
        Some(SafeSelector::Property)
    );
    assert_eq!(
        body.safe_selector(receiver, method),
        Some(SafeSelector::Method { args: &[argument] })
    );
    assert_eq!(
        body.safe_selector(receiver, invoke),
        Some(SafeSelector::Invoke {
            function: other,
            receiver: asserted,
            args: &[argument]
        })
    );
    for selector in [wrong, no_args, other, id(100)] {
        assert_eq!(body.safe_selector(receiver, selector), None);
    }
    assert_eq!(body.safe_selector(other, property), None);
    assert_eq!(body.safe_selector(other, method), None);
}

fn lambda<'db>(body: ExprId<'db>, label: Option<vlie_hir_model::LabelId>) -> Expr<'db> {
    Expr::Lambda {
        params: Box::new([]),
        param_types: Box::new([]),
        return_type: None,
        body,
        label,
        signature: None,
    }
}

#[test]
fn call_argument_labels_follow_annotation_wrappers_and_exclude_explicit_labels() {
    let mut body = Body::default();
    let leaf = body.exprs.alloc(Expr::Missing);
    let label = body.labels.alloc(Label {
        name: "explicit".into(),
    });
    let unlabeled = body.exprs.alloc(lambda(leaf, None));
    let explicit = body.exprs.alloc(lambda(leaf, Some(label)));
    let annotated = body.exprs.alloc(Expr::Annotated {
        expr: unlabeled,
        annotations: Box::new([]),
    });
    body.exprs
        .alloc(call(None, "run", &[annotated, explicit, leaf]));
    let labels: Vec<_> = body
        .call_argument_labels()
        .map(|(expr, name)| (expr, name.as_str()))
        .collect();
    assert_eq!(labels, [(unlabeled, "run")]);
    assert_eq!(unwrap_annotated_lambda(&body, annotated), Some(unlabeled));
    assert_eq!(unwrap_annotated_lambda(&body, leaf), None);
}

#[test]
fn annotated_lambda_rejects_dangling_expression() {
    assert_eq!(unwrap_annotated_lambda(&Body::default(), id(99)), None);
}

#[test]
fn returns_choose_nearest_label_and_cannot_cross_anonymous_function() {
    let mut body = Body::default();
    let label = body.labels.alloc(Label { name: "run".into() });
    let labeled = body.exprs.alloc(Expr::Return {
        value: None,
        target: Some(label),
    });
    let bare = body.exprs.alloc(Expr::Return {
        value: None,
        target: None,
    });
    let unresolved = body.exprs.alloc(Expr::Return {
        value: None,
        target: None,
    });
    let mut source_map = BodySourceMap::default();
    source_map
        .unresolved_jump_labels
        .insert(unresolved, "run".into());
    let mapped = BodyWithSourceMap {
        body,
        source_map,
        scopes: BodyScopes::empty(),
    };
    let outer = ReturnScope::KotlinLambda {
        label: Some(label),
        call_label: None,
    };
    let inner = ReturnScope::KotlinLambda {
        label: None,
        call_label: Some("run".into()),
    };
    let function = ReturnScope::KotlinFunction { label: None };
    assert_eq!(
        mapped.returned_scope(labeled, [&outer, &inner].into_iter()),
        Some(1)
    );
    assert_eq!(
        mapped.returned_scope(unresolved, [&outer, &inner].into_iter()),
        Some(1)
    );
    assert_eq!(
        mapped.returned_scope(bare, [&outer, &inner].into_iter()),
        None
    );
    assert_eq!(
        mapped.returned_scope(labeled, [&outer, &function].into_iter()),
        None
    );
    assert_eq!(
        mapped.returned_scope(bare, [&outer, &function].into_iter()),
        Some(1)
    );
    assert_eq!(
        mapped.returned_scope(bare, [&ReturnScope::JavaLambda].into_iter()),
        Some(0)
    );
}

#[test]
fn annotation_arguments_are_separate_from_body_roots() {
    let mut body = Body::default();
    let declaration = body.exprs.alloc(Expr::Missing);
    let argument = body.exprs.alloc(Expr::Missing);
    let leaf = body.exprs.alloc(Expr::Missing);
    let annotation = AnnotationRef {
        name: "A".into(),
        qualifier: None,
        arguments: Box::new([argument]),
    };
    let root = body.exprs.alloc(Expr::Annotated {
        expr: leaf,
        annotations: Box::new([annotation]),
    });
    body.annotation_values = Box::new([declaration]);
    body.body_expr = Some(root);
    assert_eq!(
        body.annotation_arguments().collect::<Vec<_>>(),
        [declaration, argument]
    );
    assert_eq!(body.roots().collect::<Vec<_>>(), [root]);
}

#[test]
fn property_lookup_returns_first_declaration_and_membership_uses_identity() {
    let mut body = Body::default();
    let binding = |name: &str| Binding {
        name: name.into(),
        is_mutable: false,
        annotations: Box::new([]),
    };
    let first = body.bindings.alloc(binding("a"));
    let local = body.bindings.alloc(binding("a"));
    let second = body.bindings.alloc(binding("a"));
    let last = body.bindings.alloc(binding("z"));
    body.properties = Box::new([first, second, last]);
    assert_eq!(body.property_named("a"), Some(first));
    assert_eq!(body.property_named("z"), Some(last));
    assert_eq!(body.property_named("b"), None);
    assert!(body.is_property(second));
    assert!(!body.is_property(local));
    assert!(!body.is_property(Idx::from_raw(RawIdx::from_u32(99))));
}

#[test]
fn javac_sites_rebase_both_range_and_preferred_position() {
    let mut java = JavaSites::default();
    java.argument_sites.insert(
        id(0),
        JavacSite {
            range: range(15, 20),
            at: 17.into(),
        },
    );
    java.member_selections.insert(id(1), range(30, 35));
    let mut sites = BodySites {
        java,
        ..BodySites::default()
    };
    sites.make_relative(10.into());
    let argument = sites.java().argument_sites[&id(0)];
    assert_eq!(argument.range_in_body(), range(5, 10));
    assert_eq!(argument.offset_in_body(), 7.into());
    assert_eq!(
        argument.range_in_body() + TextSize::from(100),
        range(105, 110)
    );
    assert_eq!(argument.offset_in_body() + TextSize::from(100), 107.into());
    assert_eq!(sites.java().member_selections[&id(1)], range(20, 25));
    let before = sites.clone();
    sites.make_relative(0.into());
    assert_eq!(sites, before);
}

#[test]
fn cst_pointer_rebases_without_changing_kind_or_containment() {
    let mut body = BodyWithSourceMap {
        body: Body::default(),
        source_map: BodySourceMap::default(),
        scopes: BodyScopes::empty(),
    };
    let expr = body.body.exprs.alloc(Expr::Missing);
    body.source_map.expr_map_back.insert(
        expr,
        Some(CstPtr::new(range(120, 130), SyntaxKind::METHOD_DECL)),
    );
    body.make_relative(100.into());
    let ptr = body.source_map.expr_source(expr).unwrap().as_ref().unwrap();
    assert_eq!(ptr.file_range(200.into()), range(220, 230));
    assert_eq!(ptr.start_in_body(), 20.into());
    assert!(ptr.contains_range_in_body(range(21, 29)));
    assert!(!ptr.contains_range_in_body(range(19, 29)));
    assert!(ptr.is_within_range_in_body(range(10, 40)));
    assert_eq!(ptr.kind, SyntaxKind::METHOD_DECL);
}

#[test]
fn irrefutable_patterns_handle_or_alternatives_and_invalid_indices() {
    let mut body = Body::default();
    let wild = body.pats.alloc(Pat::Wild);
    let missing = body.pats.alloc(Pat::Missing);
    let binding = body.bindings.alloc(Binding {
        name: "x".into(),
        is_mutable: false,
        annotations: Box::new([]),
    });
    let plain = body.pats.alloc(Pat::Bind {
        binding,
        subpat: None,
    });
    let constrained = body.pats.alloc(Pat::Bind {
        binding,
        subpat: Some(missing),
    });
    let cycle = body.pats.alloc(Pat::Missing);
    let dangling = Idx::from_raw(RawIdx::from_u32(99));
    body.pats[cycle] = Pat::Or(Box::new([cycle, dangling, missing]));
    assert!(!body.pattern_is_irrefutable(cycle));
    let nested = body.pats.alloc(Pat::Or(Box::new([cycle, wild])));
    assert!(body.pattern_is_irrefutable(nested));
    assert!(body.pattern_is_irrefutable(plain));
    assert!(!body.pattern_is_irrefutable(constrained));
    assert!(!body.pattern_is_irrefutable(dangling));
}

#[test]
fn lowering_work_counters_report_stable_phase_and_name() {
    use vlie_runtime::counters::AnalysisPhase;
    let counts = vlie_hir_model::counters::snapshot();
    let names: Vec<_> = counts
        .iter()
        .map(|count| (count.name, count.phase))
        .collect();
    assert_eq!(
        names,
        [
            ("scope_probes", AnalysisPhase::Resolution),
            ("scope_steps", AnalysisPhase::Resolution),
            ("bodies_lowered", AnalysisPhase::ItemTree),
            ("class_init_bodies_lowered", AnalysisPhase::ItemTree),
            ("exprs_lowered", AnalysisPhase::ItemTree),
        ]
    );
}

#[test]
fn annotated_lambda_rejects_cycles_and_dangling_inner_expression() {
    let mut body = Body::default();
    let dangling = body.exprs.alloc(Expr::Annotated {
        expr: id(99),
        annotations: Box::new([]),
    });
    let cycle = body.exprs.alloc(Expr::Missing);
    body.exprs[cycle] = Expr::Annotated {
        expr: cycle,
        annotations: Box::new([]),
    };
    assert_eq!(unwrap_annotated_lambda(&body, dangling), None);
    assert_eq!(unwrap_annotated_lambda(&body, cycle), None);
}

#[test]
fn safe_selector_rejects_foreign_receivers_and_function_values() {
    let mut body = Body::default();
    let valid = body.exprs.alloc(Expr::Missing);
    let foreign = id(100);
    let property = body.exprs.alloc(Expr::FieldAccess {
        receiver: foreign,
        name: "p".into(),
    });
    let method = body.exprs.alloc(call(Some(foreign), "f", &[]));
    let asserted = body.exprs.alloc(Expr::NotNullAssert(valid));
    let invoke = body.exprs.alloc(call(Some(foreign), "invoke", &[asserted]));
    let asserted_foreign = body.exprs.alloc(Expr::NotNullAssert(foreign));
    let invoke_foreign = body
        .exprs
        .alloc(call(Some(valid), "invoke", &[asserted_foreign]));
    assert_eq!(body.safe_selector(foreign, property), None);
    assert_eq!(body.safe_selector(foreign, method), None);
    assert_eq!(body.safe_selector(valid, invoke), None);
    assert_eq!(body.safe_selector(foreign, invoke_foreign), None);
}

#[test]
fn top_level_body_addresses_require_member_zero_and_matching_owner() {
    use vlie_core::Language;
    use vlie_hir_model::{Annotated, BodyOwner};
    use vlie_parse_queries::{AstNode, ParseMode, parse_kotlin};

    let db = VlieDatabase::new();
    let file = FileId::new(1);
    let root = parse_kotlin("val p: Int get() = 1\nfun f() = 2", ParseMode::Full);
    let tree = vlie_item_tree::item_tree_of_text("Test.kt", root.tree().syntax(), Language::Kotlin);
    let property = ItemLoc::top_level(0);
    let function = ItemLoc::top_level(1);
    let mut invalid_properties = vec![
        FunctionLoc::of_member(&db, file, property.clone(), 1),
        FunctionLoc::accessor(&db, file, property.clone(), 1, false),
        FunctionLoc::class_init(&db, file, property.clone()),
        FunctionLoc::annotations(&db, file, Some(property.clone()), Annotated::Member(0)),
    ];
    let getter = FunctionLoc::accessor(&db, file, property.clone(), 0, false);
    assert_eq!(getter.property_item(&db, &tree).unwrap().name.as_str(), "p");
    assert_eq!(
        FunctionLoc::of_member(&db, file, property, 0)
            .property_item(&db, &tree)
            .unwrap()
            .name
            .as_str(),
        "p"
    );
    invalid_properties.push(getter.child(
        &db,
        InnerStep {
            class: InnerClass::Local(0),
            member: InnerMember::Property(0),
        },
    ));
    for invalid in invalid_properties {
        assert!(invalid.property_item(&db, &tree).is_none(), "{invalid:?}");
    }
    let member = FunctionLoc::of_member(&db, file, function.clone(), 0);
    assert_eq!(member.function_item(&db, &tree).unwrap().name.as_str(), "f");
    assert!(matches!(
        member.declaration(&db, &tree),
        Some(std::borrow::Cow::Borrowed(_))
    ));
    let wrong_member = FunctionLoc::of_member(&db, file, function.clone(), 1);
    assert!(wrong_member.function_item(&db, &tree).is_none());
    assert!(wrong_member.declaration(&db, &tree).is_none());
    let wrong_owner = FunctionLoc::new(
        &db,
        file,
        Some(function),
        BodyOwner::Accessor {
            property: 0,
            setter: false,
        },
        None,
    );
    assert!(wrong_owner.function_item(&db, &tree).is_none());
}
