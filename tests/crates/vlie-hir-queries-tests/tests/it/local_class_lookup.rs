// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::*;
use vlie_item_tree::{MemberItem, queries::item_tree};
use vlie_salsa::{Db, DeclOrigin, FqName, SourceFile, TestDb, TypeId};

fn owner<'db>(db: &'db dyn Db, file: SourceFile) -> FunctionLoc<'db> {
    let tree = item_tree(db, file);
    file_functions(db, file)
        .into_iter()
        .find(|func| {
            func.function_item(db, tree)
                .is_some_and(|item| item.name.as_str() == "host")
        })
        .expect("host body")
}

#[test]
fn local_class_member_indices_round_trip_overloads_and_fields() {
    let source = "class C { void host() { class Local<T> { int x; <U> U read(U u) { return u; } int read() { return x; } class Child {} } } }";
    let (mut fixture, file) = TestDb::single_java(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let func = owner(db, file);
    let body = function_body(db, func);
    let local_index = body
        .body
        .local_classes
        .iter()
        .position(|class| class.name == "Local")
        .unwrap() as u32;
    let class = local_class_type_id(db, &body.body, func, local_index).unwrap();
    assert_eq!(declaring_body(db, class), Some((func, local_index)));
    assert!(is_local_or_anonymous(db, class));
    assert!(is_inner_body_class(db, class));
    assert_eq!(
        class_type_params(db, ClassViewKey::POOL, class)[0]
            .name
            .as_str(),
        "T"
    );
    assert_eq!(
        local_class_item(db, class).unwrap().name.unwrap().as_str(),
        "Local"
    );
    let child = local_or_anon_member_type(db, class, "Child").unwrap();
    assert_ne!(class, child);
    assert!(is_inner_body_class(db, child));
    assert!(local_or_anon_member_type(db, child, "Child").is_none());
    assert!(local_or_anon_member_type(db, class, "Missing").is_none());

    let members = local_or_anon_members(db, class).unwrap();
    let index = members
        .iter()
        .position(|member| matches!(member, MemberItem::Field(_)))
        .unwrap() as u32;
    assert_eq!(
        local_or_anon_member_field(db, class, index)
            .unwrap()
            .name
            .as_str(),
        "x"
    );
    assert!(local_or_anon_member_method(db, class, index).is_none());
    assert!(inner_member_function(db, class, index).is_none());
    assert!(method_type_param_owner(db, file.file_id(db), class, index).is_none());
    assert!(local_or_anon_member_field(db, class, u32::MAX).is_none());

    let methods = local_or_anon_methods(db, class).unwrap();
    assert_eq!(methods.len(), 2);
    assert_eq!(local_or_anon_declared_methods(db, class).unwrap(), methods);
    for (index, method) in methods {
        assert_eq!(method.name.as_str(), "read");
        let member = inner_member_function(db, class, index).expect("body of declared method");
        assert_eq!(inner_class_type_id(db, member), Some(class));
        assert_eq!(inner_method_member(db, member), Some((class, index)));
        assert_eq!(anonymous_method_item(db, member).unwrap().name, method.name);
        assert_eq!(
            local_or_anon_member_method(db, class, index).unwrap(),
            method
        );
        assert!(local_or_anon_member_field(db, class, index).is_none());
        let type_owner = method_type_param_owner(db, file.file_id(db), class, index).unwrap();
        assert_eq!(
            inner_method_owner_class(db, type_owner),
            Some((class, index))
        );
        assert_eq!(
            inner_method_type_params(db, type_owner).unwrap(),
            method.type_params
        );
        assert_eq!(
            class_type_params(db, ClassViewKey::POOL, type_owner).len(),
            method.type_params.len()
        );
    }
}

#[test]
fn anonymous_classes_keep_member_types_and_methods_with_their_own_creation() {
    let source = "class C { void host() { Object o = new Object() { class Child {} int field; int read() { return field; } }; } }";
    let (mut fixture, file) = TestDb::single_java(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let func = owner(db, file);
    let class = anonymous_class_type_id(db, func, 0);
    assert_eq!(declaring_body(db, class), Some((func, 0)));
    assert!(is_local_or_anonymous(db, class));
    assert!(is_inner_body_class(db, class));
    assert!(local_class_item(db, class).is_none());
    assert!(class_type_params(db, ClassViewKey::POOL, class).is_empty());
    let child = local_or_anon_member_type(db, class, "Child").unwrap();
    assert!(is_local_or_anonymous(db, child));
    assert!(local_or_anon_member_type(db, class, "field").is_none());
    let methods = local_or_anon_methods(db, class).unwrap();
    assert_eq!(methods.len(), 1);
    assert_eq!(methods[0].1.name.as_str(), "read");
    let member = inner_member_function(db, class, methods[0].0).unwrap();
    assert_eq!(inner_class_type_id(db, member), Some(class));
    assert_eq!(inner_method_member(db, member), Some((class, methods[0].0)));
}

#[test]
fn non_body_origins_and_missing_member_addresses_are_rejected() {
    let (mut fixture, file) = TestDb::single_java("class C { void host() {} }");
    fixture.seal_workspace();
    let db = fixture.db();
    let func = owner(db, file);
    let regular = TypeId::new(
        db,
        DeclOrigin::Source(file.file_id(db)),
        FqName::from_segments("", &["C"]),
    );
    assert!(!is_local_or_anonymous(db, regular));
    assert!(!is_inner_body_class(db, regular));
    assert!(declaring_body(db, regular).is_none());
    assert!(local_or_anon_members(db, regular).is_none());
    assert!(local_or_anon_methods(db, regular).is_none());
    assert!(local_or_anon_declared_methods(db, regular).is_none());
    assert!(local_or_anon_member_type(db, regular, "Child").is_none());
    assert!(inner_class_type_id(db, func).is_none());
    assert!(inner_method_member(db, func).is_none());
    assert!(inner_method_type_params(db, regular).is_none());
    let missing = anonymous_class_type_id(db, func, 4);
    assert!(local_or_anon_members(db, missing).is_none());
    assert!(inner_member_function(db, missing, 0).is_none());
    assert!(method_type_param_owner(db, file.file_id(db), missing, 0).is_none());
}

#[test]
fn kotlin_local_secondary_constructor_and_property_accessors_keep_member_indices() {
    let source = "\
fun host() {
    class Local(val primary: Int) {
        constructor(text: String): this(1) {}
        var property: Int = 0
            get() = field
            set(value) { field = value }
        fun read() = property
    }
}
";
    let (mut fixture, file) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let func = owner(db, file);
    let body = function_body(db, func);
    let class = local_class_type_id(db, &body.body, func, 0).unwrap();
    let members = local_or_anon_members(db, class).unwrap();
    let inner = InnerClass::Local(0);
    let constructor = func.child(
        db,
        InnerStep {
            class: inner,
            member: InnerMember::Method(0),
        },
    );
    let Some(MemberItem::Constructor(item)) = inner_member_item(db, constructor) else {
        panic!("secondary constructor")
    };
    assert_eq!(item.params[0].name.as_str(), "text");
    let (owner_id, member_idx) = inner_method_member(db, constructor).unwrap();
    assert_eq!(owner_id, class);
    assert!(
        matches!(&members[member_idx as usize], MemberItem::Constructor(c) if c.params[0].name.as_str() == "text")
    );
    assert!(
        function_declaration_node(db, constructor)
            .unwrap()
            .text()
            .to_string()
            .contains("constructor(text")
    );
    assert!(anonymous_method_item(db, constructor).is_none());
    let param_owner = method_type_param_owner(db, file.file_id(db), class, member_idx).unwrap();
    assert_eq!(
        inner_method_type_params(db, param_owner).unwrap().as_ref(),
        item.type_params.as_ref()
    );

    let property = func.child(
        db,
        InnerStep {
            class: inner,
            member: InnerMember::Property(0),
        },
    );
    let (class_id, prop_index) = inner_method_member(db, property).unwrap();
    assert_eq!(class_id, class);
    assert!(
        matches!(&members[prop_index as usize], MemberItem::Property(p) if p.name.as_str() == "property")
    );
    for member in [
        InnerMember::Property(0),
        InnerMember::Accessor {
            property: 0,
            setter: false,
        },
        InnerMember::Accessor {
            property: 0,
            setter: true,
        },
    ] {
        let addr = func.child(
            db,
            InnerStep {
                class: inner,
                member,
            },
        );
        assert_eq!(inner_method_member(db, addr), Some((class, prop_index)));
        assert_eq!(
            inner_property_item(db, addr).unwrap().name.as_str(),
            "property"
        );
        assert!(function_body(db, addr).body.body_expr.is_some());
        assert!(inner_field_item(db, addr).is_none());
    }
    let bad = func.child(
        db,
        InnerStep {
            class: inner,
            member: InnerMember::Property(u32::MAX),
        },
    );
    assert!(inner_method_member(db, bad).is_none());
    assert!(inner_property_item(db, bad).is_none());
    assert!(function_body(db, bad).body.body_expr.is_none());
}

#[test]
fn java_inner_static_initializers_fields_enum_constants_and_interface_fields() {
    let source = "\
class C {
    void host() {
        class Local {
            static int first = 1, second = 2;
            int third = 3;
            static { first = 4; }
            { third = 5; }
            void method() {}
        }
        interface Interface { int CONSTANT = 6; }
        enum Enum { FIRST, SECOND }
        Object object = new Object() { static int staticField = 7; int instanceField = 8; };
    }
}
";
    let (mut fixture, file) = TestDb::single_java(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let func = owner(db, file);
    let body = function_body(db, func);
    let class = |name| {
        InnerClass::Local(
            body.body
                .local_classes
                .iter()
                .position(|c| c.name == name)
                .unwrap() as u32,
        )
    };
    let local = class("Local");
    for (class, index, name, is_static) in [
        (local, 0, "first", true),
        (local, 1, "second", true),
        (local, 2, "third", false),
        (class("Interface"), 0, "CONSTANT", true),
        (InnerClass::Anonymous(0), 0, "staticField", true),
        (InnerClass::Anonymous(0), 1, "instanceField", false),
    ] {
        let field = func.child(
            db,
            InnerStep {
                class,
                member: InnerMember::Field(index),
            },
        );
        assert_eq!(inner_field_item(db, field).unwrap().name.as_str(), name);
        assert_eq!(is_static_inner_member(db, field), is_static, "{name}");
        assert!(inner_property_item(db, field).is_none());
        assert!(function_body(db, field).body.body_expr.is_some());
    }
    for (index, is_static) in [(0, true), (1, false)] {
        let initializer = func.child(
            db,
            InnerStep {
                class: local,
                member: InnerMember::Initializer(index),
            },
        );
        assert!(is_initializer(db, initializer));
        assert_eq!(is_static_inner_member(db, initializer), is_static);
    }
    for index in 0..2 {
        let constant = func.child(
            db,
            InnerStep {
                class: class("Enum"),
                member: InnerMember::Field(index),
            },
        );
        assert!(is_enum_constant(db, constant));
        assert!(is_static_inner_member(db, constant));
    }
    for member in [
        InnerMember::Field(u32::MAX),
        InnerMember::Initializer(u32::MAX),
        InnerMember::Method(0),
        InnerMember::DefaultConstructor,
    ] {
        let addr = func.child(
            db,
            InnerStep {
                class: local,
                member,
            },
        );
        assert!(!is_static_inner_member(db, addr));
    }
    let absent = func.child(
        db,
        InnerStep {
            class: InnerClass::Local(u32::MAX),
            member: InnerMember::Field(0),
        },
    );
    assert!(!is_static_inner_member(db, absent));
    assert!(inner_field_item(db, absent).is_none());
    assert!(!is_static_inner_member(db, func));
}

#[test]
fn only_instance_member_classes_are_inner_and_synthesized_methods_are_excluded() {
    let source = "\
class C { void host() {
  class Local { class Child {} static class StaticChild {} }
  interface I { class InInterface {} }
  record R(int x) { int declared() { return x; } }
  enum E { A }
} }
";
    let (mut fixture, file) = TestDb::single_java(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let func = owner(db, file);
    let body = function_body(db, func);
    let class = |name| {
        let i = body
            .body
            .local_classes
            .iter()
            .position(|c| c.name == name)
            .unwrap();
        local_class_type_id(db, &body.body, func, i as u32).unwrap()
    };
    for (name, inner) in [
        ("Local", true),
        ("Child", true),
        ("StaticChild", false),
        ("I", false),
        ("InInterface", false),
        ("R", false),
        ("E", false),
    ] {
        assert_eq!(is_inner_body_class(db, class(name)), inner, "{name}");
    }
    let record = class("R");
    let all = local_or_anon_methods(db, record).unwrap();
    assert!(all.iter().any(|(_, method)| method.name.as_str() == "x"));
    let written = local_or_anon_declared_methods(db, record).unwrap();
    assert_eq!(written.len(), 1);
    assert_eq!(written[0].1.name.as_str(), "declared");
    let missing = local_class_type_id(db, &body.body, func, u32::MAX);
    assert!(missing.is_none());
}

#[test]
fn class_init_property_value_lookup_rejects_non_init_missing_and_invalid_class_addresses() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "fun host() { class Local { val inferred = 1; val typed: Int = 2 } }\nclass C { val inferred = 3; val typed: Int = 4 }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let func = owner(db, file);
    assert!(class_init_property_values(db, func).is_empty());
    let local = InnerClass::Local(0);
    let inner_init = func.child(
        db,
        InnerStep {
            class: local,
            member: InnerMember::ClassInit,
        },
    );
    let expected = func.child(
        db,
        InnerStep {
            class: local,
            member: InnerMember::Property(0),
        },
    );
    assert_eq!(class_init_property_values(db, inner_init), vec![expected]);
    assert!(class_init_property_values(db, expected).is_empty());
    let invalid_inner = func.child(
        db,
        InnerStep {
            class: InnerClass::Local(u32::MAX),
            member: InnerMember::ClassInit,
        },
    );
    assert!(class_init_property_values(db, invalid_inner).is_empty());
    let id = file.file_id(db);
    let class_init = FunctionLoc::class_init(db, id, ItemLoc::top_level(1));
    let props = class_init_property_values(db, class_init);
    assert_eq!(props.len(), 1);
    assert_eq!(
        props[0]
            .property_item(db, item_tree(db, file))
            .unwrap()
            .name
            .as_str(),
        "inferred"
    );
    let missing_file =
        FunctionLoc::class_init(db, vlie_core::FileId::new(999), ItemLoc::top_level(1));
    assert!(class_init_property_values(db, missing_file).is_empty());
    let nonclass = FunctionLoc::class_init(db, id, ItemLoc::top_level(0));
    assert!(class_init_property_values(db, nonclass).is_empty());
    assert!(function_body(db, nonclass).body.body_expr.is_none());
}

#[test]
fn invalid_annotations_script_and_constructor_addresses_return_empty_body() {
    let (mut fixture, file) = TestDb::single_kotlin("class C { val x: Int = 1 }; fun f() {} ");
    fixture.seal_workspace();
    let db = fixture.db();
    let id = file.file_id(db);
    let loc = ItemLoc::top_level(0);
    let addresses = [
        FunctionLoc::script(db, id),
        FunctionLoc::new(db, id, Some(loc.clone()), BodyOwner::Script, None),
        FunctionLoc::annotations(db, id, Some(loc.clone()), Annotated::RecordComponents),
        FunctionLoc::annotations(db, id, Some(loc.clone()), Annotated::Member(u32::MAX)),
        FunctionLoc::annotations(db, id, None, Annotated::Member(u32::MAX)),
        FunctionLoc::new(
            db,
            id,
            Some(loc.clone()),
            BodyOwner::DefaultConstructor,
            None,
        ),
        FunctionLoc::new(db, id, None, BodyOwner::DefaultConstructor, None),
        FunctionLoc::of_member(db, id, loc, u32::MAX),
    ];
    for addr in addresses {
        let lowered = function_body(db, addr);
        assert!(lowered.body.body_expr.is_none(), "{addr:?}");
        assert!(lowered.body.exprs.is_empty());
        assert_eq!(*body_sites(db, addr), BodySites::default());
        assert!(!is_default_constructor(db, addr));
        assert!(!is_initializer(db, addr));
        assert!(!is_enum_constant(db, addr));
    }
}

#[test]
fn default_constructor_addresses_require_an_actual_java_class_without_a_constructor() {
    let source = "class C { void host() { class Implicit {} class Explicit { Explicit() {} } interface I {} Object o = new Object() {}; } } class Written { Written() {} }";
    let (mut fixture, file) = TestDb::single_java(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let parent = owner(db, file);
    let body = function_body(db, parent);
    let local = |name| {
        InnerClass::Local(
            body.body
                .local_classes
                .iter()
                .position(|class| class.name == name)
                .unwrap() as u32,
        )
    };
    for (class, expected) in [
        (local("Implicit"), true),
        (local("Explicit"), false),
        (local("I"), false),
        (InnerClass::Anonymous(0), false),
        (InnerClass::Local(u32::MAX), false),
    ] {
        let address = parent.child(
            db,
            InnerStep {
                class,
                member: InnerMember::DefaultConstructor,
            },
        );
        assert_eq!(is_default_constructor(db, address), expected, "{class:?}");
        assert_eq!(
            function_body(db, address).body.body_expr.is_some(),
            expected,
            "{class:?}"
        );
    }
    let id = file.file_id(db);
    for (index, expected) in [(0, true), (1, false), (u32::MAX, false)] {
        let address = FunctionLoc::new(
            db,
            id,
            Some(ItemLoc::top_level(index)),
            BodyOwner::DefaultConstructor,
            None,
        );
        assert_eq!(
            is_default_constructor(db, address),
            expected,
            "top level {index}"
        );
        assert_eq!(
            function_body(db, address).body.body_expr.is_some(),
            expected
        );
    }
}

#[test]
fn nonzero_top_level_function_and_property_addresses_do_not_lower_the_real_bodies() {
    let source = "fun preceding() = 0\nfun f() = 42\nval p: Int = 7\nval g: Int get() = 8";
    let (mut fixture, file) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let id = file.file_id(db);
    let first = FunctionLoc::of_member(db, id, ItemLoc::top_level(0), 0);
    assert_eq!(body_base_offset(db, first), rowan::TextSize::default());
    assert!(body_syntax(db, first).is_some());
    for (loc, valid_owner) in [
        (ItemLoc::top_level(1), BodyOwner::Member(0)),
        (ItemLoc::top_level(2), BodyOwner::Member(0)),
        (
            ItemLoc::top_level(3),
            BodyOwner::Accessor {
                property: 0,
                setter: false,
            },
        ),
    ] {
        let valid = FunctionLoc::new(db, id, Some(loc.clone()), valid_owner, None);
        let invalid_owner = match valid_owner {
            BodyOwner::Member(_) => BodyOwner::Member(1),
            BodyOwner::Accessor { setter, .. } => BodyOwner::Accessor {
                property: 1,
                setter,
            },
            _ => unreachable!(),
        };
        let invalid = FunctionLoc::new(db, id, Some(loc), invalid_owner, None);
        assert!(function_body(db, valid).body.body_expr.is_some());
        assert!(vlie_hir_queries::body_base_offset(db, valid) > rowan::TextSize::default());
        let lowered = function_body(db, invalid);
        assert!(lowered.body.body_expr.is_none(), "{invalid:?}");
        assert!(lowered.body.exprs.is_empty());
        assert_eq!(*body_sites(db, invalid), BodySites::default());
        assert_eq!(
            vlie_hir_queries::body_base_offset(db, invalid),
            rowan::TextSize::default()
        );
        assert!(vlie_hir_queries::function_declaration_node(db, invalid).is_none());
        assert!(body_syntax(db, invalid).is_none());
    }
}

#[test]
fn kotlin_anonymous_property_accessors_keep_member_indices() {
    let source = "\
fun host() {
    val obj = object {
        var property: Int = 0
            get() = field
            set(value) { field = value }
        fun read() = property
    }
}
";
    let (mut fixture, file) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let func = owner(db, file);
    let class = anonymous_class_type_id(db, func, 0);
    let members = local_or_anon_members(db, class).expect("object literal members");
    let property_index = members
        .iter()
        .position(
            |member| matches!(member, MemberItem::Property(p) if p.name.as_str() == "property"),
        )
        .expect("object property") as u32;
    for member in [
        InnerMember::Property(0),
        InnerMember::Accessor {
            property: 0,
            setter: false,
        },
        InnerMember::Accessor {
            property: 0,
            setter: true,
        },
    ] {
        let address = func.child(
            db,
            InnerStep {
                class: InnerClass::Anonymous(0),
                member,
            },
        );
        assert_eq!(
            inner_method_member(db, address),
            Some((class, property_index))
        );
        assert_eq!(
            inner_property_item(db, address).unwrap().name.as_str(),
            "property"
        );
        assert!(function_body(db, address).body.body_expr.is_some());
    }
    let declared = local_or_anon_declared_methods(db, class).expect("object methods");
    assert_eq!(declared.len(), 1);
    assert_eq!(declared[0].1.name.as_str(), "read");
    let address = inner_member_function(db, class, declared[0].0).unwrap();
    assert_eq!(
        inner_method_member(db, address),
        Some((class, declared[0].0))
    );
}

#[test]
fn malformed_body_class_type_parameter_owners_do_not_claim_parameters() {
    let (mut fixture, file) = TestDb::single_java("class C { void host() { class Local<T> {} } }");
    fixture.seal_workspace();
    let db = fixture.db();
    let func = owner(db, file);
    let body = function_body(db, func);
    let local = local_class_type_id(db, &body.body, func, 0).unwrap();
    assert_eq!(class_type_params(db, ClassViewKey::POOL, local).len(), 1);
    let mut origin = local.origin_ref(db).clone();
    let DeclOrigin::Local { local_index, .. } = &mut origin else {
        panic!("local origin")
    };
    *local_index = u32::MAX;
    let missing = TypeId::new(db, origin.clone(), FqName::empty());
    assert!(!is_inner_body_class(db, missing));
    assert!(local_class_item(db, missing).is_none());
    assert!(class_type_params(db, ClassViewKey::POOL, missing).is_empty());

    for class_origin in [
        origin,
        DeclOrigin::Source(file.file_id(db)),
        DeclOrigin::Bytecode,
    ] {
        let method_owner = TypeId::new(
            db,
            DeclOrigin::InnerMethodTypeParams {
                class_origin: Box::new(class_origin),
                member_index: 0,
            },
            FqName::empty(),
        );
        assert!(inner_method_owner_class(db, method_owner).is_none());
        assert!(inner_method_type_params(db, method_owner).is_none());
        assert!(class_type_params(db, ClassViewKey::POOL, method_owner).is_empty());
    }
}
