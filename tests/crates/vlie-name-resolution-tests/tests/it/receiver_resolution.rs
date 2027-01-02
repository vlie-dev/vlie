// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for implicit receivers, `@DslMarker`, class-scope `TypeRef`
//! resolution, and type-variable bound member selection.

use smol_str::SmolStr;
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{FunctionLoc, ImplicitReceiverKind};
use vlie_item_tree::{Name, TypeRef};
use vlie_test_mocks::TestDb;

use vlie_declaration_index::ClassViewKey;
use vlie_name_resolution::receivers::*;
use vlie_name_resolution::{
    Namespace, ResolvedName, WrittenFacts, file_import_map, resolve_name_in_body,
    resolve_type_ref_to_id,
};

fn make_func(
    db: &TestDb,
    sf: vlie_salsa::SourceFile,
    top_level: u32,
    member: u32,
) -> FunctionLoc<'_> {
    FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        ItemLoc::top_level(top_level),
        member,
    )
}

#[test]
fn dispatch_receiver_present_for_kotlin_method() {
    let (mut db, sf) = TestDb::single_kotlin("class Foo { fun test() {} }");
    db.seal_workspace();
    let func = make_func(&db, sf, 0, 0);
    let map = file_import_map(db.db(), sf);
    let receivers = compute_static_receivers(db.db(), &map, func);
    assert_eq!(receivers.len(), 1);
    assert_eq!(receivers[0].kind, ImplicitReceiverKind::Dispatch);
}

#[test]
fn no_dispatch_receiver_for_static_java_method() {
    let (mut db, sf) = TestDb::single_java("class Foo { static void test() {} }");
    db.seal_workspace();
    let func = make_func(&db, sf, 0, 0);
    let map = file_import_map(db.db(), sf);
    let receivers = compute_static_receivers(db.db(), &map, func);
    assert!(
        receivers
            .iter()
            .all(|r| r.kind != ImplicitReceiverKind::Dispatch),
        "static method must not have a dispatch receiver"
    );
}

#[test]
fn resolve_type_ref_to_id_finds_class_in_same_package() {
    let mut db = TestDb::new();
    db.add_kotlin("package com.example\nclass Receiver");
    let (sf, _) = db.add_kotlin("package com.example\nfun placeholder() {}");
    db.seal_workspace();
    let map = file_import_map(db.db(), sf);
    let type_ref = TypeRef::Named {
        qualifier: Box::new([]),
        name: Name::new("Receiver"),
        type_args: Box::new([]),
        qualifier_args: Box::default(),
        nullable: vlie_type_model::Nullability::NotNull,
    };
    let result = resolve_type_ref_to_id(db.db(), &map, &type_ref);
    assert!(
        result.is_some(),
        "resolve_type_ref_to_id must find 'Receiver' in package 'com.example'"
    );
}

#[test]
fn resolve_type_ref_to_id_finds_sibling_in_default_package() {
    let mut db = TestDb::new();
    let (sf, _) = db.add_java("class Box {} class A {}");
    db.seal_workspace();
    let map = file_import_map(db.db(), sf);
    let type_ref = TypeRef::Named {
        qualifier: Box::new([]),
        name: Name::new("Box"),
        type_args: Box::new([]),
        qualifier_args: Box::default(),
        nullable: vlie_type_model::Nullability::NotNull,
    };
    let result = resolve_type_ref_to_id(db.db(), &map, &type_ref);
    assert!(
        result.is_some(),
        "Box must resolve to its sibling declaration in the default package"
    );
}

#[test]
fn resolve_type_ref_to_id_star_import_skips_inaccessible_same_named_type() {
    let mut db = TestDb::new();
    db.add_java("package p; class Target {}");
    db.add_java("package q; public class Target { public void m() {} }");
    let (sf, _) = db.add_java("package r; import p.*; import q.*; class Use {}");
    db.seal_workspace();
    let map = file_import_map(db.db(), sf);
    let type_ref = TypeRef::Named {
        qualifier: Box::new([]),
        name: Name::new("Target"),
        type_args: Box::new([]),
        qualifier_args: Box::default(),
        nullable: vlie_type_model::Nullability::NotNull,
    };
    let result = resolve_type_ref_to_id(db.db(), &map, &type_ref);
    let resolved = result.expect("Target must resolve to the accessible candidate");
    assert_eq!(
        resolved.fqn(db.db()).package.as_str(),
        "q",
        "bare Target must resolve to the public q.Target, not the package-private p.Target"
    );
}

#[test]
fn resolve_type_ref_to_id_finds_nested_type_through_qualifier_import() {
    let mut db = TestDb::new();
    db.add_java("package p; public class Outer { public static class Inner {} }");
    let (sf, _) = db.add_java("package q; import p.Outer; class Use {}");
    db.seal_workspace();
    let map = file_import_map(db.db(), sf);
    let type_ref = TypeRef::Named {
        qualifier: Box::new([Name::new("Outer")]),
        name: Name::new("Inner"),
        type_args: Box::new([]),
        qualifier_args: Box::default(),
        nullable: vlie_type_model::Nullability::NotNull,
    };
    let result = resolve_type_ref_to_id(db.db(), &map, &type_ref);
    assert!(
        result.is_some(),
        "Outer.Inner must resolve when Outer is reached through an ordinary import"
    );
}

#[test]
fn resolve_type_ref_to_id_finds_nested_type_via_static_star_import() {
    let mut db = TestDb::new();
    db.add_java("package p; public class Owner { public static class Nested {} }");
    let (sf, _) = db.add_java("package q; import static p.Owner.*; class Use {}");
    db.seal_workspace();
    let map = file_import_map(db.db(), sf);
    let type_ref = TypeRef::Named {
        qualifier: Box::new([]),
        name: Name::new("Nested"),
        type_args: Box::new([]),
        qualifier_args: Box::default(),
        nullable: vlie_type_model::Nullability::NotNull,
    };
    let result = resolve_type_ref_to_id(db.db(), &map, &type_ref);
    assert!(
        result.is_some(),
        "Nested must resolve through a static-import-on-demand of its owner"
    );
}

#[test]
fn on_demand_imports_resolve_a_name_as_the_supertype_resolver_does() {
    let mut db = TestDb::new();
    db.add_java("package lib; public class Base { public interface Inherited {} }");
    db.add_java(
        "package lib; public class Sub extends Base { public interface Own {} \
         private interface Hidden {} interface PackageOnly {} public interface Twice {} \
         public interface Terminator {} }",
    );
    db.add_java("package lib.pkg; public interface Top {} interface Internal {}");
    db.add_java("package other; public class Twin { public interface Twice {} }");
    db.add_java("package java.lang; interface Terminator {}");
    let names = [
        "Own",
        "Inherited",
        "Hidden",
        "PackageOnly",
        "Twice",
        "Top",
        "Internal",
        "Terminator",
    ];
    let forms = [("Type", ""), ("Static", "static ")];
    let probes: Vec<_> = forms
        .iter()
        .flat_map(|form| names.iter().map(move |name| (*form, *name)))
        .map(|((form, keyword), name)| {
            let (sf, _) = db.add_java(&format!(
                "package app; import {keyword}lib.Sub.*; import lib.pkg.*; \
                 import {keyword}other.Twin.*; class {form}{name} implements {name} {{}}"
            ));
            (form, name, sf)
        })
        .collect();
    db.seal_workspace();
    let db = db.db();
    for (form, name, sf) in probes {
        let map = file_import_map(db, sf);
        let from_imports = match vlie_name_resolution::on_demand_types(db, &map, name).as_slice() {
            [only] => Some(*only),
            _ => None,
        };
        let probe = vlie_declaration_index::workspace_type_index(db)
            .lookup("app", &format!("{form}{name}"))[0];
        let from_supertype = vlie_name_resolution::resolved_interfaces(db, probe)
            .first()
            .copied();
        assert_eq!(from_supertype, from_imports, "{form} {name}");
        let expected = match form {
            "Static" => matches!(name, "Own" | "Inherited" | "Top" | "Terminator"),
            _ => matches!(name, "Own" | "Top" | "Terminator"),
        };
        assert_eq!(from_imports.is_some(), expected, "{form} {name}");
    }
}

#[test]
fn extension_receiver_resolves_for_kotlin_extension_function() {
    let mut db = TestDb::new();
    db.add_kotlin("package com.example\nclass TargetType");
    let (sf, _) = db.add_kotlin("package com.example\nfun TargetType.extFun() {}");
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
    let map = file_import_map(db.db(), sf);
    let receivers = compute_static_receivers(db.db(), &map, func);
    assert!(
        receivers
            .iter()
            .all(|r| r.kind != ImplicitReceiverKind::Dispatch),
        "top-level extension function must not have a dispatch receiver"
    );
    assert!(
        receivers
            .iter()
            .any(|r| r.kind == ImplicitReceiverKind::Extension),
        "extension function must have an extension receiver"
    );
}

#[test]
fn dispatch_receiver_resolves_member_via_step2() {
    let (mut db, sf) = TestDb::single_kotlin("class Foo { val field: Int = 0; fun test() {} }");
    db.seal_workspace();
    let func = make_func(&db, sf, 0, 1);
    let bws = vlie_hir_queries::function_body(db.db(), func);
    let map = file_import_map(db.db(), sf);

    let result = resolve_name_in_body(
        db.db(),
        &map,
        func,
        &bws,
        bws.scopes.root,
        "field",
        Namespace::Value,
        &WrittenFacts,
    );
    assert!(
        matches!(result.first(), Some(ResolvedName::Member { .. })),
        "dispatch receiver step should resolve class member 'field', got {result:?}"
    );
}

#[test]
fn no_receiver_for_top_level_function() {
    let (mut db, sf) = TestDb::single_kotlin("fun test() {}");
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
    let map = file_import_map(db.db(), sf);
    let receivers = compute_static_receivers(db.db(), &map, func);
    assert!(receivers.is_empty(), "top-level function has no receivers");
}

#[test]
fn dsl_markers_empty_for_unannotated_type() {
    let (mut db, sf) = TestDb::single_kotlin("class Plain");
    db.seal_workspace();
    let index = vlie_declaration_index::workspace_type_index(db.db());
    let type_id = index.lookup("", "Plain")[0];
    assert!(dsl_markers_of(db.db(), sf, type_id).is_empty());
}

#[test]
fn a_class_has_the_dsl_markers_of_its_supertypes() {
    let (mut db, sf) = TestDb::single_kotlin(
        "@DslMarker annotation class Html\n\
         @Html open class Tag\n\
         class Div : Tag()\n\
         annotation class Other\n\
         @Other class Plain",
    );
    db.seal_workspace();
    let index = vlie_declaration_index::workspace_type_index(db.db());
    let class = |name: &str| index.lookup("", name)[0];
    let markers = |name: &str| dsl_markers_of(db.db(), sf, class(name));
    assert_eq!(*markers("Tag"), [class("Html")]);
    assert_eq!(*markers("Div"), [class("Html")]);
    assert!(markers("Plain").is_empty(), "@Other is no DSL marker");
}

#[test]
fn resolve_type_ref_named_simple_resolves_via_same_package() {
    let mut db = TestDb::new();
    db.add_kotlin("package com.example\nclass Receiver");
    let (sf, _) = db.add_kotlin("package com.example\nclass User");
    db.seal_workspace();
    let map = file_import_map(db.db(), sf);
    let type_ref = TypeRef::Named {
        qualifier: Box::new([]),
        name: Name::new("Receiver"),
        type_args: Box::new([]),
        qualifier_args: Box::default(),
        nullable: vlie_type_model::Nullability::NotNull,
    };
    let result = resolve_type_ref_to_id(db.db(), &map, &type_ref);
    assert!(result.is_some(), "Receiver in same package should resolve");
}

#[test]
fn resolve_type_ref_primitive_returns_none() {
    let (mut db, sf) = TestDb::single_kotlin("class Foo");
    db.seal_workspace();
    let map = file_import_map(db.db(), sf);
    let type_ref = TypeRef::Primitive(vlie_item_tree::PrimitiveType::Int);
    let result = resolve_type_ref_to_id(db.db(), &map, &type_ref);
    assert!(
        result.is_none(),
        "primitive TypeRef cannot resolve to TypeId"
    );
}

fn member_of_type_var(var: &str, member: &str) -> TypeRef {
    TypeRef::named([Name::new(var)], Name::new(member))
}

#[test]
fn mutually_bounded_type_vars_resolve_no_member_type() {
    let (mut db, sf) =
        TestDb::single_java("class C<T extends U.X, U extends T.Y> { void m(T.Z z) {} }");
    db.seal_workspace();
    let map = file_import_map(db.db(), sf);
    let result = resolve_type_ref_to_id_in_class_scope(
        db.db(),
        &map,
        &member_of_type_var("T", "Z"),
        &[SmolStr::new("C")],
    );
    assert_eq!(result, None);
}

#[test]
fn type_var_member_type_resolves_through_its_bound() {
    let (mut db, sf) = TestDb::single_java(
        "class Base { static class Z {} } class C<T extends Base> { void m(T.Z z) {} }",
    );
    db.seal_workspace();
    let map = file_import_map(db.db(), sf);
    let result = resolve_type_ref_to_id_in_class_scope(
        db.db(),
        &map,
        &member_of_type_var("T", "Z"),
        &[SmolStr::new("C")],
    )
    .expect("T.Z resolves to Base.Z");
    assert_eq!(result.fqn(db.db()).class_path.as_ref(), ["Base", "Z"]);
}

fn selected_in(source: &str, class_path: &[&str], var: &str, member: &str) -> Option<Vec<String>> {
    let (mut db, sf) = TestDb::single_java(source);
    db.seal_workspace();
    let map = file_import_map(db.db(), sf);
    let path: Vec<SmolStr> = class_path.iter().map(|s| SmolStr::new(*s)).collect();
    resolve_type_ref_to_id_in_class_scope(db.db(), &map, &member_of_type_var(var, member), &path)
        .map(|id| {
            id.fqn(db.db())
                .class_path
                .iter()
                .map(|s| s.to_string())
                .collect()
        })
}

#[test]
fn a_type_variable_shadows_outer_types_of_its_name_but_not_its_class_members() {
    let outer_member = "class Base { static class Z {} }\n\
                        class O {\n\
                            static class T { static class Q {} static class Z {} }\n\
                            static class C<T extends Base> { }\n\
                        }\n";
    assert_eq!(selected_in(outer_member, &["O", "C"], "T", "Q"), None);
    assert_eq!(
        selected_in(outer_member, &["O", "C"], "T", "Z"),
        Some(vec!["Base".to_string(), "Z".to_string()])
    );
    let top_level = "class Base {}\nclass T { static class Q {} }\nclass C<T extends Base> {}\n";
    assert_eq!(selected_in(top_level, &["C"], "T", "Q"), None);
    let own_member =
        "class Base {}\nclass C<T extends Base> { static class T { static class Q {} } }\n";
    assert_eq!(
        selected_in(own_member, &["C"], "T", "Q"),
        Some(vec!["C".to_string(), "T".to_string(), "Q".to_string()])
    );
    let inherited_member = "class Base { static class Z {} }\n\
                            class S { static class T { static class Q {} } }\n\
                            class C<T extends Base> extends S {}\n";
    assert_eq!(selected_in(inherited_member, &["C"], "T", "Q"), None);
    assert_eq!(
        selected_in(inherited_member, &["C"], "T", "Z"),
        Some(vec!["Base".to_string(), "Z".to_string()])
    );
}

#[test]
fn a_member_type_lacking_the_selected_member_names_nothing() {
    let source = "class T { static class Z {} }\n\
                  class C { static class T {} }\n";
    assert_eq!(selected_in(source, &["C"], "T", "Z"), None);
}

#[test]
fn a_type_variable_bounded_by_a_type_variable_selects_through_its_bounds() {
    let source = "class Base { static class Z {} }\n\
                  class C<T extends Base, U extends T> {}\n";
    assert_eq!(
        selected_in(source, &["C"], "U", "Z"),
        Some(vec!["Base".to_string(), "Z".to_string()])
    );
}

#[test]
fn a_method_type_variable_bounded_by_a_sibling_selects_through_its_bounds() {
    let (mut db, sf) = TestDb::single_java("class Base { static class Z {} }\nclass C {}\n");
    db.seal_workspace();
    let map = file_import_map(db.db(), sf);
    let named = |name: &str| TypeRef::named([], Name::new(name));
    let param = |name: &str, bound: TypeRef| vlie_item_tree::TypeParam {
        name: Name::new(name),
        bounds: Box::new([bound]),
        variance: vlie_item_tree::Variance::Invariant,
        is_reified: false,
        annotations: Box::new([]),
    };
    let method_params = [param("T", named("Base")), param("U", named("T"))];
    let result = type_var_member_type(
        db.db(),
        &map,
        &[SmolStr::new("C")],
        &method_params,
        &method_params[1].bounds,
        &[],
        &Name::new("Z"),
    )
    .expect("U.Z resolves to Base.Z");
    assert_eq!(result.fqn(db.db()).class_path.as_ref(), ["Base", "Z"]);
}

fn simple_name_in(source: &str, class_path: &[&str], name: &str) -> Option<Vec<String>> {
    let (mut db, sf) = TestDb::single_java(source);
    db.seal_workspace();
    let map = file_import_map(db.db(), sf);
    let path: Vec<SmolStr> = class_path.iter().map(|s| SmolStr::new(*s)).collect();
    let type_ref = TypeRef::named([], Name::new(name));
    resolve_type_ref_to_id_in_class_scope(db.db(), &map, &type_ref, &path).map(|id| {
        id.fqn(db.db())
            .class_path
            .iter()
            .map(|s| s.to_string())
            .collect()
    })
}

#[test]
fn a_simple_type_name_reads_declared_members_then_type_params_then_inherited_members() {
    let declared = "class C<T> { static class T {} }\n";
    assert_eq!(
        simple_name_in(declared, &["C"], "T"),
        Some(vec!["C".to_string(), "T".to_string()])
    );
    let inherited = "class S { static class T {} }\nclass C<T> extends S {}\n";
    assert_eq!(simple_name_in(inherited, &["C"], "T"), None);
    let inherited_interface = "interface S { class T {} }\nclass C<T> implements S {}\n";
    assert_eq!(simple_name_in(inherited_interface, &["C"], "T"), None);
    let top_level = "class T {}\nclass C<T> {}\n";
    assert_eq!(simple_name_in(top_level, &["C"], "T"), None);
    let inner = "class S { static class T {} }\nclass O<T> { class I extends S {} }\n";
    assert_eq!(
        simple_name_in(inner, &["O", "I"], "T"),
        Some(vec!["S".to_string(), "T".to_string()])
    );
}

#[test]
fn a_type_variable_selects_from_every_bound_of_an_intersection() {
    let source = "interface A {}\ninterface B { interface Q {} }\n\
                  class C<T extends A & B> {}\n";
    assert_eq!(
        selected_in(source, &["C"], "T", "Q"),
        Some(vec!["B".to_string(), "Q".to_string()])
    );
}

#[test]
fn ambiguous_inherited_member_type_does_not_fall_through_to_file_import() {
    let mut db = TestDb::new();
    db.add_java("package lib; public class M { public static class Sub {} }");
    let (sf, _) = db.add_java(
        "package app;\n\
         import lib.M;\n\
         interface I1 { class M { public static class Sub {} } }\n\
         interface I2 { class M { public static class Sub {} } }\n\
         class C implements I1, I2 {}\n",
    );
    db.seal_workspace();
    let map = file_import_map(db.db(), sf);
    let simple = TypeRef::named([], Name::new("M"));
    assert_eq!(
        resolve_type_ref_to_id_in_class_scope(db.db(), &map, &simple, &[SmolStr::new("C")]),
        None,
        "ambiguous inherited member type M must not fall through to imported lib.M"
    );
    let qualified = TypeRef::named([Name::new("M")], Name::new("Sub"));
    assert_eq!(
        resolve_type_ref_to_id_in_class_scope(db.db(), &map, &qualified, &[SmolStr::new("C")]),
        None,
        "ambiguous inherited qualifier M must not fall through to imported lib.M.Sub"
    );
}

#[test]
fn resolve_supertype_ref_shadows_own_type_parameter() {
    let (mut db, sf) = TestDb::single_java(
        "class T {}\n\
         class C<T> extends T {}\n\
         class D extends T {}\n",
    );
    db.seal_workspace();
    let map = file_import_map(db.db(), sf);
    let c_id = class_on_path(db.db(), &map, &[SmolStr::new("C")]);
    let d_id = class_on_path(db.db(), &map, &[SmolStr::new("D")]);
    let t_ref = TypeRef::named([], Name::new("T"));
    assert_eq!(
        resolve_supertype_ref(db.db(), c_id, &t_ref),
        None,
        "C's own type parameter T must shadow top-level class T in its extends clause"
    );
    assert!(
        resolve_supertype_ref(db.db(), d_id, &t_ref).is_some(),
        "D without a type parameter T must resolve extends T to top-level T"
    );
}

/// A Kotlin type parameter hides its name in the header of its class only
/// where it is the whole name. A Java one hides it before a dot too, where it
/// selects a member of its bounds (JLS 6.5.5.2).
#[test]
fn a_kotlin_type_parameter_hides_no_qualifier_in_its_class_header() {
    let mut db = TestDb::new();
    db.add_kotlin("package p\nopen class Base { open class Inner }");
    let (kotlin, _) = db.add_kotlin("package q\nimport p.Base\nclass C<p, Base>");
    let (java, _) = db.add_java("package q; import p.Base; class D<Base> {}");
    db.seal_workspace();
    let resolved = |file, class: &str, qualifier: &[&str], name: &str| {
        let map = file_import_map(db.db(), file);
        let owner = class_on_path(db.db(), &map, &[SmolStr::new(class)]);
        let qualifier: Vec<_> = qualifier.iter().copied().map(Name::new).collect();
        let written = TypeRef::named(qualifier, Name::new(name));
        resolve_supertype_ref(db.db(), owner, &written)
            .map(|found| found.fqn(db.db()).class_path.join("."))
    };
    let found = |path: &str| Some(path.to_owned());
    assert_eq!(resolved(kotlin, "C", &["p"], "Base"), found("Base"));
    assert_eq!(
        resolved(kotlin, "C", &["p", "Base"], "Inner"),
        found("Base.Inner")
    );
    assert_eq!(
        resolved(kotlin, "C", &["Base"], "Inner"),
        found("Base.Inner")
    );
    assert_eq!(resolved(kotlin, "C", &[], "Base"), None);
    assert_eq!(resolved(java, "D", &["Base"], "Inner"), None);
    assert_eq!(resolved(java, "D", &["p"], "Base"), found("Base"));
}

#[test]
fn kotlin_non_inner_nested_extension_does_not_capture_outer_type_param() {
    let (mut db, sf) = TestDb::single_kotlin(
        "open class Base\n\
         class Outer<T : Base> {\n\
             class Nested {\n\
                 fun T.ext() {}\n\
             }\n\
             inner class Inner {\n\
                 fun T.ext() {}\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let map = file_import_map(db.db(), sf);
    let file_id = sf.file_id(db.db());
    let nested_ext = FunctionLoc::of_member(db.db(), file_id, ItemLoc::top_level(1).nested(0), 0);
    let inner_ext = FunctionLoc::of_member(db.db(), file_id, ItemLoc::top_level(1).nested(1), 0);

    let nested_receivers = compute_static_receivers(db.db(), &map, nested_ext);
    assert!(
        nested_receivers
            .iter()
            .all(|r| r.kind != ImplicitReceiverKind::Extension),
        "non-inner nested class extension must not capture outer type param T: \
         {nested_receivers:?}"
    );
    let inner_receivers = compute_static_receivers(db.db(), &map, inner_ext);
    assert!(
        inner_receivers
            .iter()
            .any(|r| r.kind == ImplicitReceiverKind::Extension),
        "inner class extension must capture outer type param T: {inner_receivers:?}"
    );
}

#[test]
fn compiled_bytecode_dsl_markers_handle_plain_nested_literal_dollar_and_java_classes() {
    use std::io::Write;
    use std::path::Path;
    use std::sync::Arc;

    let tmp = tempfile::TempDir::new().unwrap();
    let kt_src = tmp.path().join("Markers.kt");
    std::fs::write(
        &kt_src,
        "package p\n\
         @DslMarker annotation class HtmlDsl\n\
         @HtmlDsl open class HtmlTag\n\
         class Outer {\n\
             @DslMarker annotation class HtmlDsl\n\
         }\n\
         @Outer.HtmlDsl open class NestedTag\n\
         @DslMarker annotation class `My$Dsl`\n\
         @`My$Dsl` open class DollarMidTag\n\
         @DslMarker annotation class `$Dsl`\n\
         @`$Dsl` open class DollarLeadTag\n",
    )
    .unwrap();
    let kt_jar = tmp.path().join("markers.jar");
    let kotlinc = match std::process::Command::new("kotlinc")
        .arg(&kt_src)
        .arg("-d")
        .arg(&kt_jar)
        .status()
    {
        Ok(status) => status,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            vlie_test_support::lacks("kotlinc", false);
            return;
        }
        Err(err) => panic!("failed to run kotlinc: {err}"),
    };
    assert!(kotlinc.success(), "kotlinc failed");

    // Also compile plain Java classes annotated with `@p.HtmlDsl`,
    // `@p.Outer.HtmlDsl`, and `@p.My$Dsl` (no Kotlin metadata, so
    // `decl.annotations(db)` is empty and `class_file_annotations` must be
    // inspected without mis-splitting literal `$` in binary names).
    let java_src = tmp.path().join("JavaTag.java");
    std::fs::write(&java_src, "package p;\n@HtmlDsl public class JavaTag {}\n").unwrap();
    let java_nested_src = tmp.path().join("JavaNestedTag.java");
    std::fs::write(
        &java_nested_src,
        "package p;\n@Outer.HtmlDsl public class JavaNestedTag {}\n",
    )
    .unwrap();
    let java_dollar_src = tmp.path().join("JavaDollarTag.java");
    std::fs::write(
        &java_dollar_src,
        "package p;\n@My$Dsl public class JavaDollarTag {}\n",
    )
    .unwrap();
    let java_classes = tmp.path().join("java_classes");
    std::fs::create_dir_all(&java_classes).unwrap();
    let javac = match std::process::Command::new("javac")
        .arg("-cp")
        .arg(&kt_jar)
        .arg("-d")
        .arg(&java_classes)
        .args([&java_src, &java_nested_src, &java_dollar_src])
        .status()
    {
        Ok(status) => status,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            vlie_test_support::lacks("javac", false);
            return;
        }
        Err(err) => panic!("failed to run javac: {err}"),
    };
    assert!(javac.success(), "javac failed");
    let java_jar = tmp.path().join("java_tag.jar");
    {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&java_jar).unwrap());
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for class_name in ["JavaTag", "JavaNestedTag", "JavaDollarTag"] {
            let entry = format!("p/{class_name}.class");
            zip.start_file(&entry, opts).unwrap();
            let bytes = std::fs::read(java_classes.join(&entry)).unwrap();
            zip.write_all(&bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    let jar_entry = |jar_path: &Path| {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        jar_path.hash(&mut hasher);
        let mut hash = [0u8; 16];
        hash[..8].copy_from_slice(&hasher.finish().to_le_bytes());
        vlie_salsa::JarEntry::new(jar_path.to_path_buf(), hash)
    };

    let mut db = TestDb::new();
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from([jar_entry(&kt_jar), jar_entry(&java_jar)]);
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    let (use_sf, use_file) = db.add_kotlin("package app\nclass Use\n");
    db.seal_workspace();
    let db = db.db();

    let view = ClassViewKey::of_file(db, use_file);
    let resolve_top = |name: &str| {
        vlie_declaration_index::resolve_type_id_in_view(db, view, "p", name)
            .unwrap_or_else(|| panic!("expected p.{name} on classpath"))
    };
    let html_dsl = resolve_top("HtmlDsl");
    let outer = resolve_top("Outer");
    let nested_dsl = vlie_declaration_index::declared_nested_type_id_in(db, view, outer, "HtmlDsl")
        .expect("expected p.Outer.HtmlDsl on classpath");
    let dollar_mid_dsl = resolve_top("My$Dsl");
    let dollar_lead_dsl = resolve_top("$Dsl");

    assert_eq!(
        *dsl_markers_of(db, use_sf, resolve_top("HtmlTag")),
        [html_dsl]
    );
    assert_eq!(
        *dsl_markers_of(db, use_sf, resolve_top("NestedTag")),
        [nested_dsl]
    );
    assert_eq!(
        *dsl_markers_of(db, use_sf, resolve_top("DollarMidTag")),
        [dollar_mid_dsl]
    );
    assert_eq!(
        *dsl_markers_of(db, use_sf, resolve_top("DollarLeadTag")),
        [dollar_lead_dsl]
    );
    assert_eq!(
        *dsl_markers_of(db, use_sf, resolve_top("JavaTag")),
        [html_dsl],
        "compiled Java class without Kotlin metadata must resolve @DslMarker via class_file_annotations"
    );
    assert_eq!(
        *dsl_markers_of(db, use_sf, resolve_top("JavaNestedTag")),
        [nested_dsl],
        "compiled Java class with nested @Outer.HtmlDsl must resolve canonical nested @DslMarker"
    );
    assert_eq!(
        *dsl_markers_of(db, use_sf, resolve_top("JavaDollarTag")),
        [dollar_mid_dsl],
        "compiled Java class with literal-dollar @p.My$Dsl must resolve top-level @DslMarker"
    );
}
