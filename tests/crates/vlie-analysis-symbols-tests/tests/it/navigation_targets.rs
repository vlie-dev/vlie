// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_analysis_symbols::navigation::targets`.

use rowan::TextSize;
use rustc_hash::FxHashSet;
use vlie_core::FileId;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{BodyOwner, DefKind, InnerMember, MemberId};
use vlie_item_tree::{FileAstId, MemberItem};
use vlie_salsa::Name;
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_symbols::body_classes::{anonymous_at, body_class_at};
use vlie_analysis_symbols::navigation::{
    anonymous_member_node, body_member_item, class_property, declaration_node, declaration_range,
    declaration_symbol, def_location, def_name, def_target, file_bodies, header_name,
    header_parameter, header_parameters, location_target, symbol_at, symbol_view, type_decl,
    type_parameters, unnamed_companion_at,
};

use crate::support::{
    db_with_fixture_jars, full_root, nth_offset, offset_of, single_java_sealed,
    single_kotlin_sealed, token_at_needle, token_at_offset,
};

#[test]
fn def_target_and_def_location_cover_java_types_members_and_multi_declarator_fields() {
    let source = "\
// leading comment

class Outer {
    interface Api { void ping(); }
    enum Color { RED }
    record Point(int x, int y) {}
    @interface Tag { int level(); }
    int first = 1, second = 2;
    Outer(int seed) {}
    void work() {}
}
";
    let (db, file) = single_java_sealed(source);
    let db = db.db();
    let fid = file.file_id(db);
    let view = symbol_view(db, file);

    for (needle, expected_name, expected_kind) in [
        ("Outer {", "Outer", SyntaxKind::CLASS_DECL),
        ("Api {", "Api", SyntaxKind::INTERFACE_DECL),
        ("ping()", "ping", SyntaxKind::METHOD_DECL),
        ("Color {", "Color", SyntaxKind::ENUM_DECL),
        ("RED }", "RED", SyntaxKind::ENUM_CONSTANT),
        ("Point(", "Point", SyntaxKind::RECORD_DECL),
        ("Tag {", "Tag", SyntaxKind::ANNOTATION_DECL),
        ("level()", "level", SyntaxKind::METHOD_DECL),
        ("first = 1", "first", SyntaxKind::FIELD_DECL),
        ("second = 2", "second", SyntaxKind::FIELD_DECL),
        ("Outer(int", "Outer", SyntaxKind::CONSTRUCTOR_DECL),
        ("work()", "work", SyntaxKind::METHOD_DECL),
    ] {
        let sym = symbol_at(db, file, offset_of(source, needle)).expect(needle);
        assert_eq!(def_name(db, view, &sym).as_deref(), Some(expected_name));
        let loc = def_location(db, &sym).expect("location");
        assert_eq!(loc.file, fid);
        assert_eq!(
            declaration_node(db, loc.file, loc.ast_id)
                .expect("node")
                .kind(),
            expected_kind
        );

        let target = def_target(db, &sym).expect("target");
        assert_eq!(target.file, fid);
        assert_eq!(&source[target.focus_range], expected_name);
        assert!(target.full_range.contains_range(target.focus_range));
        assert!(!source[target.full_range].starts_with(char::is_whitespace));
        assert_eq!(location_target(db, loc.file, loc.ast_id), Some(target));
    }

    let first_sym = symbol_at(db, file, offset_of(source, "first = 1")).expect("first");
    let second_sym = symbol_at(db, file, offset_of(source, "second = 2")).expect("second");
    let first_loc = def_location(db, &first_sym).expect("first loc");
    let second_loc = def_location(db, &second_sym).expect("second loc");
    assert_eq!(second_loc.ast_id.0, first_loc.ast_id.0 + 1);
    assert_ne!(
        def_target(db, &first_sym).expect("t1").focus_range,
        def_target(db, &second_sym).expect("t2").focus_range
    );
}

#[test]
fn def_target_for_java_default_constructor_focuses_on_class_name() {
    let source = "class Empty {}\nclass User { Empty e = new Empty(); }\n";
    let (db, file) = single_java_sealed(source);
    let db = db.db();

    // Without an explicit constructor, `new Empty()` resolves to `DefKind::Type(Empty)`
    // and its target focuses on the class name.
    let new_sym = symbol_at(
        db,
        file,
        offset_of(source, "new Empty()") + TextSize::from(4),
    )
    .expect("new Empty()");
    assert!(matches!(new_sym, DefKind::Type(_)));
    assert_eq!(
        def_name(db, symbol_view(db, file), &new_sym).as_deref(),
        Some("Empty")
    );

    let target = def_target(db, &new_sym).expect("target");
    assert_eq!(target.file, file.file_id(db));
    assert_eq!(&source[target.focus_range], "Empty");
    assert!(source[target.full_range].starts_with("class Empty"));
}

#[test]
fn def_target_for_kotlin_types_companions_constructors_properties_and_aliases() {
    let source = "\
class Implicit(val a: Int, var b: Int, raw: Int) {
    constructor(x: Int) : this(x, x, x)
}
class Explicit constructor(val k: Int)
class Host { companion object { val v = 1 } }
class NamedHost { companion object Factory { fun build() = 1 } }
typealias HostAlias = Host
val topProp = 1
fun topFun(): Int = topProp
fun calls() {
    val i1 = Implicit(1, 2, 3)
    val i2 = Implicit(4)
    val e1 = Explicit(5)
}
";
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();
    let fid = file.file_id(db);
    let view = symbol_view(db, file);

    let implicit_ctor = symbol_at(db, file, offset_of(source, "Implicit(1")).expect("primary");
    assert!(matches!(implicit_ctor, DefKind::Constructor(_)));
    assert_eq!(
        def_name(db, view, &implicit_ctor).as_deref(),
        Some("Implicit")
    );
    let implicit_target = def_target(db, &implicit_ctor).expect("implicit target");
    assert_eq!(implicit_target.file, fid);
    assert_eq!(&source[implicit_target.focus_range], "Implicit");
    assert!(source[implicit_target.full_range].contains("val a: Int"));

    let secondary_ctor = symbol_at(db, file, offset_of(source, "Implicit(4)")).expect("secondary");
    let secondary_target = def_target(db, &secondary_ctor).expect("secondary target");
    assert_eq!(&source[secondary_target.focus_range], "constructor");
    assert!(source[secondary_target.full_range].starts_with("constructor(x: Int)"));

    let explicit_ctor = symbol_at(db, file, offset_of(source, "Explicit(5)")).expect("explicit");
    let explicit_target = def_target(db, &explicit_ctor).expect("explicit target");
    assert_eq!(&source[explicit_target.focus_range], "constructor");

    for (needle, name) in [("a: Int", "a"), ("b: Int", "b")] {
        let prop = symbol_at(db, file, offset_of(source, needle)).expect(name);
        assert!(matches!(prop, DefKind::Property(_)));
        let target = def_target(db, &prop).expect("header prop target");
        assert_eq!(&source[target.focus_range], name);
        assert!(!source[target.full_range].starts_with("class "));
    }

    let unnamed_tid = unnamed_companion_at(db, file, offset_of(source, "companion object {"))
        .expect("unnamed companion");
    let unnamed_target = def_target(db, &DefKind::Type(unnamed_tid)).expect("unnamed target");
    assert_eq!(&source[unnamed_target.focus_range], "object");
    assert!(source[unnamed_target.full_range].starts_with("companion object"));

    let factory_sym = symbol_at(db, file, offset_of(source, "Factory")).expect("Factory");
    assert_eq!(
        &source[def_target(db, &factory_sym).expect("t").focus_range],
        "Factory"
    );

    for (needle, name) in [
        ("HostAlias =", "HostAlias"),
        ("topProp =", "topProp"),
        ("topFun():", "topFun"),
    ] {
        let sym = symbol_at(db, file, offset_of(source, needle)).expect(name);
        assert_eq!(def_name(db, view, &sym).as_deref(), Some(name));
        assert!(def_location(db, &sym).is_some());
        assert_eq!(&source[def_target(db, &sym).expect("t").focus_range], name);
    }
}

#[test]
fn def_target_def_location_and_def_name_for_locals_parameters_and_foreach_bindings() {
    let java_src = "\
class Locals {
    int compute(int param, int[] items) {
        int local = param;
        for (int elem : items) { local = local + elem; }
        return local;
    }
}
";
    let (db_j, file_j) = single_java_sealed(java_src);
    let db_j = db_j.db();
    let view_j = symbol_view(db_j, file_j);

    for (needle, name) in [
        ("param,", "param"),
        ("local =", "local"),
        ("elem :", "elem"),
    ] {
        let sym = symbol_at(db_j, file_j, offset_of(java_src, needle)).expect(name);
        assert!(matches!(sym, DefKind::Local { .. }));
        assert!(def_location(db_j, &sym).is_none());
        assert_eq!(def_name(db_j, view_j, &sym).as_deref(), Some(name));
        let target = def_target(db_j, &sym).expect("target");
        assert_eq!(target.file, file_j.file_id(db_j));
        assert_eq!(&java_src[target.focus_range], name);
        assert!(target.full_range.contains_range(target.focus_range));
    }

    let kt_src = "\
class Seq { operator fun iterator(): Iter = Iter() }
class Iter { operator fun hasNext(): Boolean = false; operator fun next(): Int = 0 }
class KLocals(raw: Int) {
    val initUsed = raw
    fun run(arg: Int, seq: Seq): Int {
        val local = arg
        for (item in seq) { val inner = item }
        return local
    }
}
";
    let (db_k, file_k) = single_kotlin_sealed(kt_src);
    let db_k = db_k.db();
    let view_k = symbol_view(db_k, file_k);

    for (needle, name) in [
        ("raw: Int", "raw"),
        ("arg: Int", "arg"),
        ("local = arg", "local"),
        ("item in", "item"),
    ] {
        let sym = symbol_at(db_k, file_k, offset_of(kt_src, needle)).expect(name);
        assert!(matches!(sym, DefKind::Local { .. }));
        assert!(def_location(db_k, &sym).is_none());
        assert_eq!(def_name(db_k, view_k, &sym).as_deref(), Some(name));
        let target = def_target(db_k, &sym).expect("kt target");
        assert_eq!(target.file, file_k.file_id(db_k));
        assert_eq!(&kt_src[target.focus_range], name);
        assert!(target.full_range.contains_range(target.focus_range));
    }
}

#[test]
fn type_parameters_and_def_target_handle_generic_classes_and_methods() {
    let java_src = "class Pair<K, V> { <M, N> void swap(M a, N b) {} }\n";
    let (db_j, file_j) = single_java_sealed(java_src);
    let db_j = db_j.db();
    let root_j = full_root(db_j, file_j);

    let tp_names = |node: &vlie_parse_queries::SyntaxNode| -> Vec<String> {
        type_parameters(node)
            .filter_map(|p| Some(header_name(&p)?.text().to_owned()))
            .collect()
    };
    let class_j = root_j
        .descendants()
        .find(|n| n.kind() == SyntaxKind::CLASS_DECL)
        .expect("Pair");
    let method_j = root_j
        .descendants()
        .find(|n| n.kind() == SyntaxKind::METHOD_DECL)
        .expect("swap");
    assert_eq!(tp_names(&class_j), ["K", "V"]);
    assert_eq!(tp_names(&method_j), ["M", "N"]);

    let k_sym = symbol_at(db_j, file_j, offset_of(java_src, "K,")).expect("K");
    let v_sym = symbol_at(db_j, file_j, offset_of(java_src, "V>")).expect("V");
    let DefKind::TypeParam { owner, index: 0 } = k_sym else {
        panic!("expected TypeParam 0");
    };
    assert!(def_name(db_j, ClassViewKey::POOL, &k_sym).is_none());
    assert!(def_location(db_j, &k_sym).is_none());
    assert_eq!(
        &java_src[def_target(db_j, &k_sym).expect("K").focus_range],
        "K"
    );
    assert_eq!(
        &java_src[def_target(db_j, &v_sym).expect("V").focus_range],
        "V"
    );
    assert!(def_target(db_j, &DefKind::TypeParam { owner, index: 99 }).is_none());

    let kt_src = "class Box<A, B> { fun <X, Y> map() {} }\n";
    let (db_k, file_k) = single_kotlin_sealed(kt_src);
    let db_k = db_k.db();
    let root_k = full_root(db_k, file_k);
    let class_k = root_k
        .descendants()
        .find(|n| n.kind() == SyntaxKind::KT_CLASS_DECL)
        .expect("Box");
    let fun_k = root_k
        .descendants()
        .find(|n| n.kind() == SyntaxKind::KT_FUN_DECL)
        .expect("map");
    assert_eq!(tp_names(&class_k), ["A", "B"]);
    assert_eq!(tp_names(&fun_k), ["X", "Y"]);
    let b_sym = symbol_at(db_k, file_k, offset_of(kt_src, "B>")).expect("B");
    assert_eq!(
        &kt_src[def_target(db_k, &b_sym).expect("B").focus_range],
        "B"
    );
}

#[test]
fn packages_and_bytecode_symbols_have_no_source_target_or_location() {
    let kt_src = "\
import com.example.DataPoint
import lib13.Greeter.Companion.DEFAULT_NAME
import lib13.Greeter.Companion.create
class C
";
    let (db, file) = db_with_fixture_jars(kt_src, true);
    let db = db.db();
    let view = symbol_view(db, file);

    let dotted_pkg = DefKind::Package(Name::new(db, smol_str::SmolStr::new("com.example.foo")));
    let single_pkg = DefKind::Package(Name::new(db, smol_str::SmolStr::new("solo")));
    assert_eq!(def_name(db, view, &dotted_pkg).as_deref(), Some("foo"));
    assert_eq!(def_name(db, view, &single_pkg).as_deref(), Some("solo"));
    assert!(def_location(db, &dotted_pkg).is_none());
    assert!(def_target(db, &dotted_pkg).is_none());

    for (needle, expected) in [
        ("DataPoint", "DataPoint"),
        ("DEFAULT_NAME", "DEFAULT_NAME"),
        ("create", "create"),
    ] {
        let sym = symbol_at(db, file, offset_of(kt_src, needle)).expect(needle);
        assert_eq!(def_name(db, view, &sym).as_deref(), Some(expected));
        assert!(def_location(db, &sym).is_none());
        assert!(def_target(db, &sym).is_none());
    }
}

#[test]
fn header_parameters_and_header_parameter_cover_java_records_and_kotlin_primary_ctors() {
    let java_src =
        "record Point(int x, int y) { int extra() { return x + y; } int use() { return x(); } }\n";
    let (db_j, file_j) = single_java_sealed(java_src);
    let db_j = db_j.db();
    let record_node = full_root(db_j, file_j)
        .descendants()
        .find(|n| n.kind() == SyntaxKind::RECORD_DECL)
        .expect("RECORD_DECL");
    let params_j: Vec<String> = header_parameters(&record_node)
        .filter_map(|p| Some(header_name(&p)?.text().to_owned()))
        .collect();
    assert_eq!(params_j, ["x", "y"]);

    let x_field = symbol_at(db_j, file_j, offset_of(java_src, "x,")).expect("x field");
    let DefKind::Field(x_member) = x_field else {
        panic!("expected Field");
    };
    let x_node = header_parameter(db_j, x_member, &def_location(db_j, &x_field).expect("loc"))
        .expect("param");
    assert_eq!(x_node.kind(), SyntaxKind::RECORD_COMPONENT);
    assert_eq!(
        header_name(&x_node).map(|t| t.text().to_owned()).as_deref(),
        Some("x")
    );

    let x_acc = symbol_at(db_j, file_j, offset_of(java_src, "x()")).expect("x() accessor");
    let DefKind::Function(x_acc_member) = x_acc else {
        panic!("expected Function");
    };
    assert_eq!(
        header_parameter(
            db_j,
            x_acc_member,
            &def_location(db_j, &x_acc).expect("loc")
        ),
        Some(x_node)
    );
    assert_eq!(
        &java_src[def_target(db_j, &x_acc).expect("t").focus_range],
        "x"
    );

    let extra = symbol_at(db_j, file_j, offset_of(java_src, "extra()")).expect("extra");
    let DefKind::Function(extra_member) = extra else {
        panic!("expected Function");
    };
    assert!(
        header_parameter(
            db_j,
            extra_member,
            &def_location(db_j, &extra).expect("loc")
        )
        .is_none()
    );

    let kt_src = "class User(val id: Int, temp: Int, var score: Int) { val bodyProp: Int = id }\n";
    let (db_k, file_k) = single_kotlin_sealed(kt_src);
    let db_k = db_k.db();
    let class_k = full_root(db_k, file_k)
        .descendants()
        .find(|n| n.kind() == SyntaxKind::KT_CLASS_DECL)
        .expect("User");
    let params_k: Vec<String> = header_parameters(&class_k)
        .filter_map(|p| Some(header_name(&p)?.text().to_owned()))
        .collect();
    assert_eq!(params_k, ["id", "score"]);

    let id_prop = symbol_at(db_k, file_k, offset_of(kt_src, "id: Int")).expect("id");
    let DefKind::Property(id_member) = id_prop else {
        panic!("expected Property");
    };
    // A primary-constructor property already carries its `KT_CLASS_PARAM` ast_id in `def_location`,
    // whereas passing the class's location resolves the header parameter by name.
    let class_sym = symbol_at(db_k, file_k, offset_of(kt_src, "User(")).expect("User");
    let class_loc = def_location(db_k, &class_sym).expect("class loc");
    let id_node = header_parameter(db_k, id_member, &class_loc).expect("id param");
    assert_eq!(id_node.kind(), SyntaxKind::KT_CLASS_PARAM);
    assert_eq!(
        header_name(&id_node)
            .map(|t| t.text().to_owned())
            .as_deref(),
        Some("id")
    );
    assert!(
        header_parameter(db_k, id_member, &def_location(db_k, &id_prop).expect("loc")).is_none()
    );

    let body_prop = symbol_at(db_k, file_k, offset_of(kt_src, "bodyProp:")).expect("bodyProp");
    let DefKind::Property(body_member) = body_prop else {
        panic!("expected Property");
    };
    assert!(
        header_parameter(
            db_k,
            body_member,
            &def_location(db_k, &body_prop).expect("loc")
        )
        .is_none()
    );
}

#[test]
fn class_property_maps_kotlin_init_properties_and_java_record_compact_ctor_components() {
    let kt_src = "\
class Widget(val propParam: Int, plainParam: Int) {
    val bodyProp = propParam + plainParam
    init { val initLocal = bodyProp + plainParam }
}
";
    let (db_k, file_k) = single_kotlin_sealed(kt_src);
    let db_k = db_k.db();

    let prop_param_sym =
        symbol_at(db_k, file_k, offset_of(kt_src, "propParam:")).expect("propParam");
    let body_prop_sym = symbol_at(db_k, file_k, offset_of(kt_src, "bodyProp =")).expect("bodyProp");
    let widget_sym = symbol_at(db_k, file_k, offset_of(kt_src, "Widget(")).expect("Widget");
    assert!(class_property(db_k, widget_sym) == widget_sym);
    assert!(class_property(db_k, prop_param_sym) == prop_param_sym);

    let init_loc = file_bodies(db_k, file_k)
        .into_iter()
        .find(|loc| loc.owner(db_k) == BodyOwner::ClassInit)
        .expect("ClassInit");
    let init_body = vlie_hir_queries::function_body(db_k, init_loc);
    let binding_sym = |name: &str| {
        init_body
            .body
            .bindings
            .iter()
            .find(|(_, d)| d.name.as_str() == name)
            .map(|(binding, _)| DefKind::Local {
                body_owner: init_loc,
                binding,
            })
            .expect(name)
    };
    let b_plain = binding_sym("plainParam");
    let b_local = binding_sym("initLocal");
    assert!(class_property(db_k, binding_sym("propParam")) == prop_param_sym);
    let mapped_body = class_property(db_k, binding_sym("bodyProp"));
    assert!(
        mapped_body == body_prop_sym,
        "mapped_is_local={} mapped_is_prop={} body_is_prop={}",
        matches!(mapped_body, DefKind::Local { .. }),
        matches!(mapped_body, DefKind::Property(_)),
        matches!(body_prop_sym, DefKind::Property(_)),
    );
    assert!(class_property(db_k, b_plain) == b_plain);
    assert!(class_property(db_k, b_local) == b_local);

    // Kotlin local class ClassInit bindings map to local class properties.
    let local_kt_src = "fun outer() { class Local(val lp: Int, lq: Int) { val lb = lp + lq } }\n";
    let (db_lk, file_lk) = single_kotlin_sealed(local_kt_src);
    let db_lk = db_lk.db();
    let lp_sym = declaration_symbol(
        db_lk,
        file_lk,
        &token_at_needle(db_lk, file_lk, local_kt_src, "lp:"),
    )
    .expect("lp");
    let lb_sym = declaration_symbol(
        db_lk,
        file_lk,
        &token_at_needle(db_lk, file_lk, local_kt_src, "lb ="),
    )
    .expect("lb");
    let local_init = file_bodies(db_lk, file_lk)
        .into_iter()
        .find(|loc| {
            loc.inner_step(db_lk)
                .is_some_and(|s| s.member == InnerMember::ClassInit)
        })
        .expect("local ClassInit");
    let local_body = vlie_hir_queries::function_body(db_lk, local_init);
    for (binding, data) in local_body.body.bindings.iter() {
        let local_sym = DefKind::Local {
            body_owner: local_init,
            binding,
        };
        match data.name.as_str() {
            "lp" => assert!(class_property(db_lk, local_sym) == lp_sym),
            "lb" => assert!(class_property(db_lk, local_sym) == lb_sym),
            "lq" => assert!(class_property(db_lk, local_sym) == local_sym),
            _ => {}
        }
    }

    // Java record compact constructor parameters map to record component fields.
    let rec_src = "record Range(int lo, int hi) { Range { int diff = hi - lo; } }\n";
    let (db_r, file_r) = single_java_sealed(rec_src);
    let db_r = db_r.db();
    let lo_field = symbol_at(db_r, file_r, offset_of(rec_src, "lo,")).expect("lo");
    let hi_field = symbol_at(db_r, file_r, offset_of(rec_src, "hi)")).expect("hi");
    let (mut saw_lo, mut saw_hi, mut saw_diff) = (false, false, false);
    for func in file_bodies(db_r, file_r) {
        let body = vlie_hir_queries::function_body(db_r, func);
        for (binding, data) in body.body.bindings.iter() {
            let local_sym = DefKind::Local {
                body_owner: func,
                binding,
            };
            match data.name.as_str() {
                "lo" if body.source_map.is_record_component(binding) => {
                    assert!(class_property(db_r, local_sym) == lo_field);
                    saw_lo = true;
                }
                "hi" if body.source_map.is_record_component(binding) => {
                    assert!(class_property(db_r, local_sym) == hi_field);
                    saw_hi = true;
                }
                "diff" => {
                    assert!(class_property(db_r, local_sym) == local_sym);
                    saw_diff = true;
                }
                _ => {}
            }
        }
    }
    assert!(saw_lo && saw_hi && saw_diff);
}

#[test]
fn anonymous_member_node_body_member_item_and_def_target_for_body_classes() {
    let java_src = "\
class Base {}
enum Op { PLUS { int apply() { return 1; } }; }
class Container {
    void f() {
        class Local { int state = 1; int compute() { return state; } }
        Base anon = new Base() { int flag = 2; void ping() {} };
    }
}
";
    let (db_j, file_j) = single_java_sealed(java_src);
    let db_j = db_j.db();
    let fid_j = file_j.file_id(db_j);
    let view_j = symbol_view(db_j, file_j);

    let local_tid = body_class_at(db_j, file_j, offset_of(java_src, "Local {")).expect("Local");
    assert_eq!(
        &java_src[def_target(db_j, &DefKind::Type(local_tid))
            .expect("t")
            .focus_range],
        "Local"
    );

    let compute_sym = declaration_symbol(
        db_j,
        file_j,
        &token_at_needle(db_j, file_j, java_src, "compute"),
    )
    .expect("compute");
    let DefKind::Function(compute_member) = compute_sym else {
        panic!("expected Function");
    };
    let (m_file, m_node) = anonymous_member_node(db_j, compute_member).expect("anon node");
    assert_eq!((m_file, m_node.kind()), (fid_j, SyntaxKind::METHOD_DECL));
    assert!(matches!(
        body_member_item(db_j, compute_member),
        Some(MemberItem::Method(_))
    ));
    assert_eq!(
        def_name(db_j, view_j, &compute_sym).as_deref(),
        Some("compute")
    );
    assert_eq!(
        &java_src[def_target(db_j, &compute_sym).expect("t").focus_range],
        "compute"
    );

    let state_sym = declaration_symbol(
        db_j,
        file_j,
        &token_at_needle(db_j, file_j, java_src, "state ="),
    )
    .expect("state");
    let DefKind::Field(state_member) = state_sym else {
        panic!("expected Field");
    };
    let (f_file, f_node) = anonymous_member_node(db_j, state_member).expect("field node");
    assert_eq!((f_file, f_node.kind()), (fid_j, SyntaxKind::DECLARATOR));
    assert!(matches!(
        body_member_item(db_j, state_member),
        Some(MemberItem::Field(_))
    ));
    assert_eq!(def_name(db_j, view_j, &state_sym).as_deref(), Some("state"));
    assert_eq!(
        &java_src[def_target(db_j, &state_sym)
            .expect("local field target")
            .focus_range],
        "state"
    );

    let anon_tid = anonymous_at(db_j, file_j, offset_of(java_src, "void ping()")).expect("anon");
    assert_eq!(
        &java_src[def_target(db_j, &DefKind::Type(anon_tid))
            .expect("t")
            .focus_range],
        "Base"
    );
    let flag_sym = declaration_symbol(
        db_j,
        file_j,
        &token_at_needle(db_j, file_j, java_src, "flag ="),
    )
    .expect("flag");
    assert_eq!(
        &java_src[def_target(db_j, &flag_sym)
            .expect("anon field target")
            .focus_range],
        "flag"
    );
    let ping_sym = declaration_symbol(
        db_j,
        file_j,
        &token_at_needle(db_j, file_j, java_src, "ping"),
    )
    .expect("ping");
    assert_eq!(
        &java_src[def_target(db_j, &ping_sym).expect("t").focus_range],
        "ping"
    );

    let enum_tid =
        anonymous_at(db_j, file_j, offset_of(java_src, "int apply()")).expect("enum anon");
    assert_eq!(
        &java_src[def_target(db_j, &DefKind::Type(enum_tid))
            .expect("t")
            .focus_range],
        "{"
    );

    assert!(anonymous_member_node(db_j, MemberId::new(local_tid, 999)).is_none());
    assert!(body_member_item(db_j, MemberId::new(local_tid, 999)).is_none());

    let kt_src = "\
interface Action { fun run() }
fun demo() {
    class KLocal(val p: Int) { val q = p; fun go() = q }
    val obj = object : Action { override fun run() {} }
}
";
    let (db_k, file_k) = single_kotlin_sealed(kt_src);
    let db_k = db_k.db();
    let view_k = symbol_view(db_k, file_k);

    let klocal_tid = body_class_at(db_k, file_k, offset_of(kt_src, "KLocal(")).expect("KLocal");
    assert_eq!(
        &kt_src[def_target(db_k, &DefKind::Type(klocal_tid))
            .expect("t")
            .focus_range],
        "KLocal"
    );

    let p_sym = declaration_symbol(
        db_k,
        file_k,
        &token_at_needle(db_k, file_k, kt_src, "p: Int"),
    )
    .expect("p");
    let DefKind::Property(p_member) = p_sym else {
        panic!("expected Property");
    };
    assert!(matches!(
        body_member_item(db_k, p_member),
        Some(MemberItem::Property(_))
    ));
    assert_eq!(def_name(db_k, view_k, &p_sym).as_deref(), Some("p"));
    assert_eq!(
        &kt_src[def_target(db_k, &p_sym).expect("t").focus_range],
        "p"
    );

    let go_sym = declaration_symbol(db_k, file_k, &token_at_needle(db_k, file_k, kt_src, "go()"))
        .expect("go");
    assert_eq!(
        &kt_src[def_target(db_k, &go_sym).expect("t").focus_range],
        "go"
    );

    let root_k = full_root(db_k, file_k);
    let run_sym = declaration_symbol(
        db_k,
        file_k,
        &token_at_offset(&root_k, nth_offset(kt_src, "run", 1)),
    )
    .expect("run");
    assert_eq!(
        &kt_src[def_target(db_k, &run_sym).expect("t").focus_range],
        "run"
    );

    let obj_tid = anonymous_at(db_k, file_k, offset_of(kt_src, "override fun")).expect("obj");
    assert_eq!(
        &kt_src[def_target(db_k, &DefKind::Type(obj_tid))
            .expect("t")
            .focus_range],
        "Action"
    );
}

#[test]
fn declaration_node_location_target_and_declaration_range_handle_invalid_ids_and_trivia() {
    let source = "\n\n    // leading comment\n    class Trimmed {\n        int x;\n    }\n";
    let (db, file) = single_java_sealed(source);
    let db = db.db();
    let fid = file.file_id(db);

    assert!(declaration_node(db, FileId::new(999), FileAstId(0)).is_none());
    assert!(declaration_node(db, fid, FileAstId(999)).is_none());
    assert!(location_target(db, FileId::new(999), FileAstId(0)).is_none());
    assert!(location_target(db, fid, FileAstId(999)).is_none());

    let class_node = full_root(db, file)
        .descendants()
        .find(|n| n.kind() == SyntaxKind::CLASS_DECL)
        .expect("CLASS_DECL");
    let raw = class_node.text_range();
    let trimmed = declaration_range(&class_node);
    assert!(trimmed.start() >= raw.start() && trimmed.end() == raw.end());
    assert!(source[trimmed].starts_with("class Trimmed") && source[trimmed].ends_with('}'));

    let DefKind::Type(trimmed_tid) =
        symbol_at(db, file, offset_of(source, "Trimmed")).expect("Trimmed")
    else {
        panic!("expected Type");
    };
    let x_idx = type_decl(db, ClassViewKey::POOL, trimmed_tid)
        .members(db)
        .iter()
        .find(|m| m.name.as_str() == "x")
        .expect("x")
        .member_index;
    assert!(body_member_item(db, MemberId::new(trimmed_tid, x_idx)).is_none());
    assert!(anonymous_member_node(db, MemberId::new(trimmed_tid, x_idx)).is_none());
}

#[test]
fn class_property_resolves_many_body_properties_and_local_or_anon_class_properties() {
    const PROP_COUNT: usize = 220;
    let mut source = String::from("class WideProps(val headerProp: Int, plainParam: Int) {\n");
    for i in 0..PROP_COUNT {
        let kw = if i % 2 == 0 { "val" } else { "var" };
        if i == 0 {
            source.push_str(&format!("    {kw} p{i}: Int = headerProp + plainParam\n"));
        } else {
            source.push_str(&format!("    {kw} p{i}: Int = p{} + 1\n", i - 1));
        }
    }
    source.push_str(
        "    init { val initLocal = headerProp + p0 + p110 + p219 + plainParam }\n\
         constructor() : this(1, 2)\n\
         fun summary(): Int = headerProp + p0 + p219\n\
         }\n\
         fun bodyClasses() {\n\
             class LocalWide(val lp: Int, lplain: Int) {\n\
                 val l0 = lp + lplain\n\
                 var l1 = l0 + 1\n\
                 init { val ltmp = lp + l0 + l1 + lplain }\n\
             }\n\
             val anon = object {\n\
                 val a0 = 1\n\
                 var a1 = a0 + 1\n\
                 init { val atmp = a0 + a1 }\n\
             }\n\
         }\n",
    );

    let (db, file) = single_kotlin_sealed(&source);
    let db = db.db();
    let view = symbol_view(db, file);

    let init_loc = file_bodies(db, file)
        .into_iter()
        .find(|loc| loc.inner_step(db).is_none() && loc.owner(db) == BodyOwner::ClassInit)
        .expect("WideProps ClassInit");
    let init_body = vlie_hir_queries::function_body(db, init_loc);

    let header_sym =
        symbol_at(db, file, offset_of(&source, "headerProp: Int")).expect("headerProp");
    assert!(matches!(header_sym, DefKind::Property(_)));

    let mut seen_members = FxHashSet::default();
    let mut resolved_body_props = 0usize;
    let mut saw_header = false;
    let mut saw_plain = false;
    let mut saw_init_local = false;

    for (binding, data) in init_body.body.bindings.iter() {
        let local_sym = DefKind::Local {
            body_owner: init_loc,
            binding,
        };
        let mapped = class_property(db, local_sym);
        match data.name.as_str() {
            "headerProp" => {
                assert!(mapped == header_sym);
                assert!(seen_members.insert(mapped));
                saw_header = true;
            }
            "plainParam" => {
                assert!(mapped == local_sym);
                saw_plain = true;
            }
            "initLocal" => {
                assert!(mapped == local_sym);
                saw_init_local = true;
            }
            name if name.starts_with('p') => {
                let DefKind::Property(_) = mapped else {
                    panic!("expected DefKind::Property for {name}");
                };
                let needle = format!("{name}: Int =");
                let expected = symbol_at(db, file, offset_of(&source, &needle)).expect(name);
                assert!(
                    mapped == expected,
                    "binding {name} resolved to wrong property"
                );
                assert_eq!(def_name(db, view, &mapped).as_deref(), Some(name));
                assert!(
                    seen_members.insert(mapped),
                    "duplicate property member for {name}"
                );
                resolved_body_props += 1;
            }
            other => panic!("unexpected binding {other}"),
        }
    }
    assert!(saw_header && saw_plain && saw_init_local);
    assert_eq!(resolved_body_props, PROP_COUNT);
    assert_eq!(seen_members.len(), PROP_COUNT + 1);

    // References inside `init` and methods resolve to the same property members.
    for (needle, decl_needle) in [
        ("p0 + p110", "p0: Int ="),
        ("p110 + p219", "p110: Int ="),
        ("p219 + plainParam", "p219: Int ="),
        ("p219\n}", "p219: Int ="),
    ] {
        let ref_sym = symbol_at(db, file, offset_of(&source, needle)).expect(needle);
        let decl_sym = symbol_at(db, file, offset_of(&source, decl_needle)).expect(decl_needle);
        assert!(ref_sym == decl_sym, "mismatch for {needle}");
    }

    // Local class and anonymous object ClassInit bindings map to their own Property members.
    let expected_inner: [(&str, &str); 5] = [
        ("lp", "lp: Int"),
        ("l0", "l0 = lp"),
        ("l1", "l1 = l0"),
        ("a0", "a0 = 1"),
        ("a1", "a1 = a0"),
    ];
    let mut inner_props = FxHashSet::default();
    let mut inner_locals = FxHashSet::default();
    for loc in file_bodies(db, file) {
        if !loc
            .inner_step(db)
            .is_some_and(|step| step.member == InnerMember::ClassInit)
        {
            continue;
        }
        let body = vlie_hir_queries::function_body(db, loc);
        for (binding, data) in body.body.bindings.iter() {
            let local_sym = DefKind::Local {
                body_owner: loc,
                binding,
            };
            let mapped = class_property(db, local_sym);
            if let Some((_, needle)) = expected_inner
                .iter()
                .find(|(n, _)| *n == data.name.as_str())
            {
                let decl =
                    declaration_symbol(db, file, &token_at_needle(db, file, &source, needle))
                        .expect(needle);
                assert!(matches!(decl, DefKind::Property(_)));
                assert!(mapped == decl, "inner property {} mismatch", data.name);
                assert!(inner_props.insert(data.name.to_string()));
            } else {
                assert!(
                    mapped == local_sym,
                    "inner local {} should stay local",
                    data.name
                );
                inner_locals.insert(data.name.to_string());
            }
        }
    }
    assert_eq!(inner_props.len(), expected_inner.len());
    assert!(inner_locals.contains("lplain"));
    assert!(inner_locals.contains("ltmp"));
    assert!(inner_locals.contains("atmp"));
}
