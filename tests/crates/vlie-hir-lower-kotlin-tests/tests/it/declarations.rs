// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Function and member entry points, class initialization and detached bodies.

use rowan::GreenNodeBuilder;
use vlie_hir_lower_kotlin::lower_kotlin::members::{
    lower_accessor, lower_class_init, lower_primary_constructor_params,
};
use vlie_hir_lower_kotlin::{
    lower_context_params, lower_detached_kotlin_function, lower_kotlin_default,
    lower_kotlin_member, lower_on_kotlin,
};
use vlie_hir_model::{Expr, FunctionLoc, ItemLoc, Literal, LiteralKind, Pat, Stmt};
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::TestDb;
use vlie_syntax_kind::SyntaxKind;

use crate::synthetic_lowering::{raw, syntax, with_ctx, with_function};

#[test]
fn function_parameters_and_defaults_preserve_declaration_order() {
    with_function(
        "fun f(first: Int = 1, second: Int = first, third: String) = second",
        true,
        |r, _| {
            let [first, second, third] = &*r.body.params else {
                panic!("expected three parameters")
            };
            for (pat, name) in [(*first, "first"), (*second, "second"), (*third, "third")] {
                let Pat::Bind { binding, .. } = r.body.pats[pat] else {
                    panic!("expected bound parameter")
                };
                assert_eq!(r.body.bindings[binding].name.as_str(), name);
                assert!(!r.body.bindings[binding].is_mutable);
            }
            let [(first_pat, first_value), (second_pat, second_value)] = &*r.body.param_defaults
            else {
                panic!("expected two defaults")
            };
            assert_eq!((*first_pat, *second_pat), (*first, *second));
            assert!(matches!(
                r.body.exprs[*first_value],
                Expr::Literal(Literal {
                    kind: LiteralKind::Int(1)
                })
            ));
            assert!(
                matches!(&r.body.exprs[*second_value], Expr::Path(p) if p.segments[0] == "first")
            );
        },
    );
}

#[test]
fn absence_of_parameter_list_yields_no_parameters() {
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::KT_FUN_DECL));
    builder.token(raw(SyntaxKind::KT_FUN_KW), "fun");
    builder.token(raw(SyntaxKind::IDENT), "f");
    builder.finish_node();
    let node = SyntaxNode::new_root(builder.finish());
    with_ctx(|ctx| {
        let (params, body) = lower_kotlin_member(ctx, &node, false, None, || None);
        assert!(params.is_empty());
        assert!(body.is_none());
        assert!(ctx.context_params.is_empty());
        assert!(ctx.bindings.is_empty());
        assert!(ctx.param_defaults.is_empty());
    });
}

#[test]
fn context_parameters_are_separate_and_anonymous_context_is_wild() {
    with_function(
        "context(ctx: String, _: Int) fun f(x: Boolean) = x",
        true,
        |r, _| {
            let [(named, named_type), (anonymous, anonymous_type)] = &*r.body.context_params else {
                panic!("expected two context parameters");
            };
            assert!(matches!(named_type, TypeRef::Named { name, .. } if name.as_str() == "String"));
            assert!(
                matches!(anonymous_type, TypeRef::Named { name, .. } if name.as_str() == "Int")
            );
            let Pat::Bind { binding, .. } = r.body.pats[*named] else {
                panic!("expected named context")
            };
            assert_eq!(r.body.bindings[binding].name.as_str(), "ctx");
            assert_eq!(r.body.pats[*anonymous], Pat::Wild);
            assert_eq!(r.body.params.len(), 1);
        },
    );
}

#[test]
fn unnamed_legacy_context_receiver_has_no_binding() {
    let node = syntax("context(String) fun f() = 0", SyntaxKind::KT_FUN_DECL);
    with_ctx(|ctx| {
        assert!(lower_context_params(ctx, &node).is_empty());
        assert!(ctx.bindings.is_empty());
    });
}

#[test]
fn implicit_return_anchor_requires_untyped_expression_body() {
    for (source, expression_body, present) in [
        ("fun f() = 1", true, true),
        ("fun f(): Int = 1", true, false),
        ("fun f() { return }", false, false),
        ("abstract fun f(): Int", false, false),
    ] {
        let node = syntax(source, SyntaxKind::KT_FUN_DECL);
        with_ctx(|ctx| {
            lower_kotlin_member(ctx, &node, expression_body, None, || None);
            let at = ctx.source_map.implicit_return_anchor;
            assert_eq!(at.is_some(), present, "{source}");
            if let Some(at) = at {
                assert_eq!(u32::from(at) as usize, source.find(')').unwrap() + 1);
            }
        });
    }
}

#[test]
fn declaration_only_function_does_not_allocate_recovery_body() {
    for source in [
        "abstract fun f(): Int",
        "expect fun f(): Int",
        "external fun f(): Int",
        "interface A { fun f(): Int }",
    ] {
        let node = syntax(source, SyntaxKind::KT_FUN_DECL);
        with_ctx(|ctx| {
            assert!(
                lower_kotlin_member(ctx, &node, false, None, || None)
                    .1
                    .is_none()
            );
            assert!(ctx.exprs.is_empty());
        });
    }
}

#[test]
fn primary_constructor_parameter_properties_keep_source_order() {
    let class = syntax(
        "class C(val z: Int, x: Int = 1, var a: String)",
        SyntaxKind::KT_CLASS_DECL,
    );
    with_ctx(|ctx| {
        let params = lower_primary_constructor_params(ctx, &class);
        assert_eq!(params.len(), 3);
        let [z, a] = ctx.constructor_properties.as_slice() else {
            panic!("expected two properties")
        };
        assert_eq!(ctx.bindings[*z].name.as_str(), "z");
        assert!(!ctx.bindings[*z].is_mutable);
        assert_eq!(ctx.bindings[*a].name.as_str(), "a");
        assert!(ctx.bindings[*a].is_mutable);
        assert_eq!(ctx.param_defaults.len(), 1);
        assert_eq!(ctx.param_defaults[0].0, params[1]);
    });
}

#[test]
fn class_initialization_keeps_constructor_delegate_property_and_init_order() {
    let class = syntax(
        "class C : Parent(1), I by delegate { val prop = 2; init { work() } }",
        SyntaxKind::KT_CLASS_DECL,
    );
    with_ctx(|ctx| {
        let root = lower_class_init(ctx, &class).expect("class initializer");
        let Expr::Block {
            stmts, tail: None, ..
        } = &ctx.exprs[root]
        else {
            panic!("expected class block")
        };
        let [ctor, interface, property, init] = &**stmts else {
            panic!("expected four initialization parts")
        };
        let Stmt::Expr(call) = ctx.stmts[*ctor] else {
            panic!("expected constructor call")
        };
        assert!(
            matches!(&ctx.exprs[call], Expr::Call { method_name, receiver: None, .. } if method_name == "Parent")
        );
        assert_eq!(ctx.constructor_delegations.len(), 1);
        assert_eq!(ctx.constructor_delegations[0].0, call);
        assert!(
            matches!(&ctx.stmts[*interface], Stmt::Let { pat, type_ref: Some(TypeRef::Named { name, .. }), .. }
            if ctx.pats[*pat] == Pat::Wild && name.as_str() == "I")
        );
        assert!(
            matches!(&ctx.stmts[*property], Stmt::Let { initializer: Some(value), .. }
            if matches!(ctx.exprs[*value], Expr::Literal(Literal { kind: LiteralKind::Int(2) })))
        );
        assert!(matches!(ctx.stmts[*init], Stmt::Expr(_)));
        assert_eq!(ctx.properties.len(), 1);
        assert_eq!(ctx.bindings[ctx.properties[0]].name.as_str(), "prop");
        assert!(ctx.source_map.binding_map_back[ctx.properties[0]].is_none());
        assert_eq!(ctx.initialized_class.as_deref(), Some("C"));
    });
}

#[test]
fn empty_class_has_no_initialization_body() {
    let class = syntax("class C { fun method() {} }", SyntaxKind::KT_CLASS_DECL);
    with_ctx(|ctx| {
        assert!(lower_class_init(ctx, &class).is_none());
        assert!(ctx.exprs.is_empty());
        assert!(ctx.properties.is_empty());
    });
}

#[test]
fn member_property_sees_primary_parameters_but_does_not_repeat_defaults() {
    let class = syntax(
        "class C(x: Int = 1) { val prop = x }",
        SyntaxKind::KT_CLASS_DECL,
    );
    let property = class
        .descendants()
        .find(|n| n.kind() == SyntaxKind::KT_PROPERTY_DECL)
        .unwrap();
    with_ctx(|ctx| {
        let (params, root) =
            lower_kotlin_member(ctx, &property, true, None, || Some(class.clone()));
        assert_eq!(params.len(), 1);
        assert!(ctx.param_defaults.is_empty());
        assert!(matches!(&ctx.exprs[root.unwrap()], Expr::Path(p) if p.segments[0] == "x"));
        assert!(ctx.source_map.implicit_property_name.is_some());
    });
}

#[test]
fn delegated_property_value_uses_the_bound_property() {
    let property = syntax("val prop by makeDelegate()", SyntaxKind::KT_PROPERTY_DECL);
    with_ctx(|ctx| {
        let (params, root) = lower_kotlin_member(ctx, &property, true, None, || None);
        assert!(params.is_empty());
        let Expr::Block {
            stmts,
            tail: Some(tail),
            ..
        } = &ctx.exprs[root.unwrap()]
        else {
            panic!("expected delegate value block");
        };
        let [store] = &**stmts else {
            panic!("expected property store")
        };
        let Stmt::Let {
            pat,
            delegate: Some(delegate),
            initializer: None,
            ..
        } = ctx.stmts[*store]
        else {
            panic!("expected delegate declaration");
        };
        let Pat::Bind { binding, .. } = ctx.pats[pat] else {
            panic!("expected property binding")
        };
        assert_eq!(ctx.bindings[binding].name.as_str(), "prop");
        assert!(
            matches!(&ctx.exprs[delegate], Expr::Call { method_name, .. } if method_name == "makeDelegate")
        );
        assert!(matches!(ctx.exprs[*tail], Expr::LocalRef(read) if read == binding));
        assert_eq!(ctx.properties.as_slice(), [binding]);
    });
}

#[test]
fn getter_backing_field_is_created_only_when_named() {
    for (source, has_field, mutable) in [
        ("var prop = 1\n get() = field", true, true),
        ("val prop = 1\n get() = field", true, false),
        ("val prop get() = 1", false, false),
        ("val String.prop get() = field", false, false),
    ] {
        let property = syntax(source, SyntaxKind::KT_PROPERTY_DECL);
        let getter = property
            .children()
            .find(|n| n.kind() == SyntaxKind::KT_GETTER)
            .expect("getter");
        with_ctx(|ctx| {
            let (_, root) = lower_accessor(ctx, &property, &getter);
            assert!(root.is_some());
            assert_eq!(ctx.backing_field.is_some(), has_field, "{source}");
            if let Some(binding) = ctx.backing_field {
                assert_eq!(ctx.bindings[binding].name.as_str(), "field");
                assert_eq!(ctx.bindings[binding].is_mutable, mutable);
            }
        });
    }
}

#[test]
fn declaration_annotation_values_are_separate_and_in_header_order() {
    let node = syntax(
        "@A(1) fun f(@B(2) x: Int) { @C(3) val y = x }",
        SyntaxKind::KT_FUN_DECL,
    );
    with_ctx(|ctx| {
        lower_on_kotlin(ctx, &node);
        let [first, second] = ctx.annotation_values.as_slice() else {
            panic!("expected only header values")
        };
        assert!(matches!(
            ctx.exprs[*first],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(1)
            })
        ));
        assert!(matches!(
            ctx.exprs[*second],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(2)
            })
        ));
    });
}

#[test]
fn detached_default_requires_the_last_parameter_to_have_a_default() {
    let node = syntax(
        "fun f(x: Int = 1, y: Int = x, z: Int) {}",
        SyntaxKind::KT_FUN_DECL,
    );
    let params: Vec<_> = node
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::KT_PARAM)
        .collect();
    let mut db = TestDb::new();
    let (_, file) = db.add_kotlin("fun f() {}");
    let func = FunctionLoc::of_member(&*db, file, ItemLoc::top_level(0), 0);
    assert!(lower_kotlin_default(&*db, func, []).is_none());
    assert!(lower_kotlin_default(&*db, func, params.clone()).is_none());
    let result = lower_kotlin_default(&*db, func, params[..2].iter().cloned())
        .expect("last parameter has default");
    assert_eq!(result.body.params.len(), 2);
    assert_eq!(result.body.param_defaults.len(), 2);
    assert_eq!(result.body.body_expr, Some(result.body.param_defaults[1].1));
    assert!(
        matches!(&result.body.exprs[result.body.body_expr.unwrap()], Expr::Path(p) if p.segments[0] == "x")
    );
}

#[test]
fn detached_function_owns_body_and_records_sites() {
    let node = syntax("fun replacement(x: Int) { x }", SyntaxKind::KT_FUN_DECL);
    let mut db = TestDb::new();
    let (_, file) = db.add_kotlin("fun original() {}");
    let func = FunctionLoc::of_member(&*db, file, ItemLoc::top_level(0), 0);
    let result = lower_detached_kotlin_function(&*db, func, &node);
    assert_eq!(result.body.body.params.len(), 1);
    let root = result.body.body.body_expr.unwrap();
    let Expr::Block {
        tail: Some(tail), ..
    } = result.body.body.exprs[root]
    else {
        panic!("expected replacement block");
    };
    assert!(matches!(&result.body.body.exprs[tail], Expr::Path(p) if p.segments[0] == "x"));
    assert!(!result.sites.kotlin().is_qualifier_name(&tail));
}

fn class_item(name: &str, kind: vlie_item_tree::ClassKind) -> vlie_item_tree::ClassItem {
    use vlie_item_tree::{ClassItem, FileAstId, Modifiers, Name, Visibility};
    ClassItem {
        ast_id: FileAstId(0),
        name: Some(Name::new(name)),
        kind,
        visibility: Visibility::Public,
        modifiers: Modifiers(0),
        type_params: Box::new([]),
        superclass: None,
        interfaces: Box::new([]),
        permits: Box::new([]),
        delegates: Box::new([]),
        record_components: Box::new([]),
        members: Box::new([]),
        annotations: Box::new([]),
    }
}

#[test]
fn enum_entry_with_body_lowers_to_anonymous_creation() {
    let source = "enum class E(val n: Int) { A(1), B(2) { override fun toString() = \"b\" } }";
    let class = syntax(source, SyntaxKind::KT_CLASS_DECL);
    let entries: Vec<_> = class
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::KT_ENUM_ENTRY)
        .collect();
    let [plain, anonymous] = entries.as_slice() else {
        panic!("expected two entries")
    };
    let item = class_item("E", vlie_item_tree::ClassKind::Enum);
    with_ctx(|ctx| {
        let (_, root) = lower_kotlin_member(ctx, plain, false, Some(&item), || None);
        let Expr::Call {
            args, method_name, ..
        } = &ctx.exprs[root.unwrap()]
        else {
            panic!("expected constructor call")
        };
        assert_eq!(method_name.as_str(), "E");
        assert!(matches!(
            ctx.exprs[args[0]],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(1)
            })
        ));
        assert_eq!(ctx.constructor_delegations.len(), 1);
    });
    with_ctx(|ctx| {
        let (_, root) = lower_kotlin_member(ctx, anonymous, false, Some(&item), || None);
        let Expr::NewAnonymous {
            args, base_type, ..
        } = &ctx.exprs[root.unwrap()]
        else {
            panic!("expected anonymous creation")
        };
        assert!(matches!(base_type, TypeRef::Named { name, .. } if name.as_str() == "E"));
        assert!(matches!(
            ctx.exprs[args[0]],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(2)
            })
        ));
        assert_eq!(ctx.anonymous_classes.len(), 1);
        assert!(ctx.constructor_delegations.is_empty());
    });
}

#[test]
fn secondary_constructor_delegates_to_this_or_super_before_its_block() {
    for (keyword, expected) in [("this", "C"), ("super", "Parent")] {
        let source =
            format!("class C : Parent {{ constructor(x: Int): {keyword}(x) {{ work() }} }}");
        let node = syntax(&source, SyntaxKind::KT_SECONDARY_CONSTRUCTOR);
        let mut item = class_item("C", vlie_item_tree::ClassKind::Class);
        item.superclass = Some(TypeRef::named(
            Box::<[vlie_item_tree::Name]>::default(),
            vlie_item_tree::Name::new("Parent"),
        ));
        with_ctx(|ctx| {
            let (params, root) = lower_kotlin_member(ctx, &node, false, Some(&item), || None);
            assert_eq!(params.len(), 1);
            let Expr::Block {
                stmts,
                tail: Some(tail),
                ..
            } = &ctx.exprs[root.unwrap()]
            else {
                panic!("expected constructor block")
            };
            let [delegation] = &**stmts else {
                panic!("expected delegation first")
            };
            let Stmt::Expr(call) = ctx.stmts[*delegation] else {
                panic!("expected call statement")
            };
            assert!(
                matches!(&ctx.exprs[call], Expr::Call { method_name, .. } if method_name == expected)
            );
            assert_eq!(ctx.constructor_delegations[0].0, call);
            assert!(
                matches!(&ctx.exprs[*tail], Expr::Call { method_name, .. } if method_name == "work")
            );
        });
    }
}

#[test]
fn setter_parameter_and_backing_field_are_independent() {
    let property = syntax(
        "var value: Int = 0\n set(v) { field = v }",
        SyntaxKind::KT_PROPERTY_DECL,
    );
    let setter = property
        .children()
        .find(|n| n.kind() == SyntaxKind::KT_SETTER)
        .expect("setter");
    with_ctx(|ctx| {
        let (params, root) = lower_accessor(ctx, &property, &setter);
        let [pat] = &*params else {
            panic!("expected setter parameter")
        };
        let Pat::Bind { binding, .. } = ctx.pats[*pat] else {
            panic!("expected bound setter parameter")
        };
        let field = ctx.backing_field.expect("backing field");
        assert_ne!(binding, field);
        assert_eq!(ctx.bindings[binding].name.as_str(), "v");
        assert_eq!(ctx.bindings[field].name.as_str(), "field");
        assert!(ctx.bindings[field].is_mutable);
        let Expr::Block {
            tail: Some(tail), ..
        } = ctx.exprs[root.unwrap()]
        else {
            panic!("expected setter block")
        };
        assert!(matches!(ctx.exprs[tail], Expr::Assign { .. }));
    });
}

#[test]
fn local_classes_register_nested_types_and_header_annotations_in_order() {
    let source = r#"
        fun f(seed: Int) {
            @Tag(1) class Local<T> where T : Any {
                val inferred = seed
                val typed: Int = 1
                var computed: Int
                    get() = 0
                    set(value) {}
                fun read() = seed
                constructor() {}
                @Tag(2) class Nested { class Leaf }
                class Second
            }
            42
        }
    "#;
    with_function(source, false, |r, _| {
        let classes = &*r.body.local_classes;
        assert_eq!(
            classes
                .iter()
                .map(|class| class.name.as_str())
                .collect::<Vec<_>>(),
            ["Local", "Nested", "Leaf", "Second"]
        );
        assert_eq!(
            classes
                .iter()
                .map(|class| class.parent_local_index)
                .collect::<Vec<_>>(),
            [None, Some(0), Some(1), Some(0)]
        );
        assert!(
            classes
                .iter()
                .all(|class| class.parent_anonymous_index.is_none())
        );
        let local = &classes[0];
        let [type_param] = &*local.type_params else {
            panic!("expected type parameter")
        };
        assert_eq!(type_param.name.as_str(), "T");
        assert!(
            matches!(&*type_param.bounds, [TypeRef::Named { name, .. }] if name.as_str() == "Any")
        );
        let [read, constructor] = &*local.methods else {
            panic!("method and constructor")
        };
        assert_eq!(read.name.as_str(), "read");
        assert!(read.has_expression_body);
        assert_eq!(constructor.name.as_str(), vlie_item_tree::CONSTRUCTOR_NAME);
        assert!(!constructor.has_expression_body);
        let [inferred, typed, computed] = &*local.bodies.properties else {
            panic!("three properties")
        };
        assert_eq!(inferred.name.as_str(), "inferred");
        assert!(inferred.implicit_value);
        assert_eq!(typed.name.as_str(), "typed");
        assert!(!typed.implicit_value);
        assert_eq!(computed.name.as_str(), "computed");
        assert!(!computed.implicit_value);
        assert!(computed.getter.is_some());
        assert!(computed.setter.is_some());
        assert_eq!(local.bodies.class_init.len(), 2);
        let [first, second] = &*r.body.annotation_values else {
            panic!("local-class header annotations")
        };
        assert!(matches!(
            r.body.exprs[*first],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(1)
            })
        ));
        assert!(matches!(
            r.body.exprs[*second],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(2)
            })
        ));
        assert!(r.source_map.unlowered_capture_names.contains("seed"));
        let Expr::Block {
            stmts,
            tail: Some(tail),
            ..
        } = &r.body.exprs[r.body.body_expr.unwrap()]
        else {
            panic!("function body")
        };
        assert!(stmts.is_empty());
        assert!(matches!(
            r.body.exprs[*tail],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(42)
            })
        ));
    });
}

#[test]
fn explicit_backing_field_supplies_the_initializer_and_storage_type() {
    let class = syntax(
        "class C { val value: Number\n    field: Int = 7 }",
        SyntaxKind::KT_CLASS_DECL,
    );
    let property = class
        .descendants()
        .find(|n| n.kind() == SyntaxKind::KT_PROPERTY_DECL)
        .expect("property");
    with_ctx(|ctx| {
        let root = lower_class_init(ctx, &class).expect("class initialization");
        let Expr::Block { stmts, .. } = &ctx.exprs[root] else {
            panic!("class init block")
        };
        let [stmt] = &**stmts else {
            panic!("one initializer")
        };
        let Stmt::Let {
            pat,
            type_ref: Some(ty),
            initializer: Some(init),
            ..
        } = &ctx.stmts[*stmt]
        else {
            panic!("backing field initializer")
        };
        assert!(matches!(ty, TypeRef::Named { name, .. } if name.as_str() == "Int"));
        assert!(matches!(
            ctx.exprs[*init],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(7)
            })
        ));
        let Pat::Bind { binding, .. } = ctx.pats[*pat] else {
            panic!("property binding")
        };
        assert_eq!(ctx.properties.as_slice(), [binding]);
        assert_eq!(ctx.bindings[binding].name.as_str(), "value");
    });
    with_ctx(|ctx| {
        let (_, value) = lower_kotlin_member(ctx, &property, true, None, || None);
        assert!(matches!(
            ctx.exprs[value.unwrap()],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(7)
            })
        ));
        assert!(ctx.source_map.implicit_property_name.is_none());
    });
}

#[test]
fn object_literal_member_classes_keep_their_anonymous_parent_and_companion_name() {
    with_function(
        "fun f() = object : Base(1) { class Nested { companion object { class Leaf } }; object Named }",
        true,
        |r, _| {
            assert_eq!(r.body.anonymous_classes.len(), 1);
            let [nested, companion, leaf, named] = &*r.body.local_classes else {
                panic!("four member types")
            };
            assert_eq!(nested.name.as_str(), "Nested");
            assert_eq!(nested.parent_local_index, None);
            assert_eq!(nested.parent_anonymous_index, Some(0));
            assert_eq!(companion.name.as_str(), "Companion");
            assert_eq!(companion.kind, vlie_item_tree::ClassKind::CompanionObject);
            assert_eq!(companion.parent_local_index, Some(0));
            assert_eq!(companion.parent_anonymous_index, None);
            assert_eq!(leaf.name.as_str(), "Leaf");
            assert_eq!(leaf.parent_local_index, Some(1));
            assert_eq!(named.name.as_str(), "Named");
            assert_eq!(named.kind, vlie_item_tree::ClassKind::Object);
            assert_eq!(named.parent_local_index, None);
            assert_eq!(named.parent_anonymous_index, Some(0));
        },
    );
}

#[test]
fn empty_diet_expression_stub_retains_pointer_without_fabricating_body_value() {
    use vlie_parse_queries::{AstNode, ParseMode, parse_kotlin};
    let parsed = parse_kotlin("fun f() =", ParseMode::Diet);
    let node = parsed
        .tree()
        .syntax()
        .descendants()
        .find(|node| node.kind() == SyntaxKind::KT_FUN_DECL)
        .expect("function");
    let stub = node
        .children()
        .find(|node| node.kind() == SyntaxKind::EXPRESSION_BODY_STUB)
        .expect("diet expression stub");
    assert!(stub.children().next().is_none());
    with_ctx(|ctx| {
        let (_, root) = lower_kotlin_member(ctx, &node, true, None, || None);
        let root = root.expect("missing expression body");
        assert!(matches!(ctx.exprs[root], Expr::Missing));
        let ptr = ctx.source_map.expr_map_back[root]
            .as_ref()
            .expect("stub pointer");
        assert_eq!(ptr.kind(), SyntaxKind::EXPRESSION_BODY_STUB);
        assert_eq!(ptr.range, stub.text_range());
        assert_eq!(ctx.source_map.expr_map.get(ptr), None);
    });
}

#[test]
fn explicit_backing_field_without_initializer_has_storage_but_no_value_body() {
    let class = syntax(
        "class C { val value: Number\n    field: Int }",
        SyntaxKind::KT_CLASS_DECL,
    );
    let property = class
        .descendants()
        .find(|node| node.kind() == SyntaxKind::KT_PROPERTY_DECL)
        .expect("property");
    with_ctx(|ctx| {
        let (_, body) = lower_kotlin_member(ctx, &property, false, None, || None);
        assert!(body.is_none());
        assert!(ctx.exprs.is_empty());
    });
    with_ctx(|ctx| {
        let root = lower_class_init(ctx, &class).expect("storage initialization");
        let Expr::Block { stmts, .. } = &ctx.exprs[root] else {
            panic!("class init block")
        };
        let [stmt] = &**stmts else {
            panic!("one storage declaration")
        };
        let Stmt::Let {
            pat,
            type_ref: Some(ty),
            initializer: None,
            delegate: None,
            ..
        } = &ctx.stmts[*stmt]
        else {
            panic!("expected uninitialized backing field");
        };
        assert!(matches!(ty, TypeRef::Named { name, .. } if name.as_str() == "Int"));
        let Pat::Bind { binding, .. } = ctx.pats[*pat] else {
            panic!("property binding")
        };
        assert_eq!(ctx.properties.as_slice(), [binding]);
        assert_eq!(ctx.bindings[binding].name.as_str(), "value");
    });
}

#[test]
fn missing_init_block_keeps_following_property_initialization() {
    let class = syntax(
        "class C { init\n val value = 7 }",
        SyntaxKind::KT_CLASS_DECL,
    );
    let parts = vlie_hir_lower_kotlin::class_init_parts(&class);
    assert_eq!(
        parts.iter().map(|node| node.kind()).collect::<Vec<_>>(),
        [SyntaxKind::KT_INIT_BLOCK, SyntaxKind::KT_PROPERTY_DECL]
    );
    assert!(
        parts[0]
            .children()
            .all(|node| node.kind() != SyntaxKind::KT_BLOCK)
    );
    with_ctx(|ctx| {
        let root = lower_class_init(ctx, &class).expect("initialization remains");
        let Expr::Block { stmts, .. } = &ctx.exprs[root] else {
            panic!("class init block")
        };
        let [stmt] = &**stmts else {
            panic!("one property declaration")
        };
        let Stmt::Let {
            pat,
            initializer: Some(init),
            ..
        } = ctx.stmts[*stmt]
        else {
            panic!("property initialization")
        };
        let Pat::Bind { binding, .. } = ctx.pats[pat] else {
            panic!("property binding")
        };
        assert_eq!(ctx.properties.as_slice(), [binding]);
        assert_eq!(ctx.bindings[binding].name.as_str(), "value");
        assert!(matches!(
            ctx.exprs[init],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(7)
            })
        ));
    });
}
