// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `raw_unchecked_conversion`, including `has_parameterized_supertype_of`
//! suppression with raw vs parameterized enclosing outer types.

use vlie_declaration_index::{ClassViewKey, type_decl_in};
use vlie_name_resolution::file_import_map;
use vlie_test_mocks::capture_fixtures::{MutualCaptures, mutual_db};
use vlie_type_model::{
    CaptureSite, IntegerConstant, Nullability, PrimitiveType, Type, TypeArg, TypeKind,
};
use vlie_type_relations::ReturnSubstitution;
use vlie_type_relations::member_parameters::implementation_return_substitutable;
use vlie_type_relations::override_return::{raw_unchecked_conversion, unchecked_conversion};

use super::{
    applied, arr, bare, class_id, intersection, java_workspace, nested_id, parameterized,
    single_capture, tp,
};

#[test]
fn raw_unchecked_conversion_distinguishes_wildcard_target_from_unchecked_conversion() {
    let (tdb, file) = java_workspace("package p; class MyList<T> {} class Plain {}\n");
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let list_id = class_id(db, view, "p", "MyList");
    let plain = bare(db, class_id(db, view, "p", "Plain"));
    let raw_list = bare(db, list_id);
    let list_star = parameterized(db, list_id, &[TypeArg::Star]);

    // raw_unchecked_conversion does NOT guard on is_reifiable: MyList<?> is still parameterized.
    assert!(raw_unchecked_conversion(db, view, raw_list, list_star));
    assert!(!unchecked_conversion(db, view, raw_list, list_star));

    // Non-parameterized targets always return false.
    assert!(!raw_unchecked_conversion(db, view, raw_list, raw_list));
    assert!(!raw_unchecked_conversion(db, view, raw_list, plain));
    assert!(!raw_unchecked_conversion(db, view, plain, plain));
}

#[test]
fn raw_unchecked_conversion_direct_and_inherited_applied_types() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         interface MyCollection<E> {}\n\
         interface MyList<E> extends MyCollection<E> {}\n\
         interface MySet<E> extends MyCollection<E> {}\n\
         class MyArrayList<E> implements MyList<E> {}\n\
         class Outer<T> { class Inner {} }\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let coll_id = class_id(db, view, "p", "MyCollection");
    let list_id = class_id(db, view, "p", "MyList");
    let set_id = class_id(db, view, "p", "MySet");
    let arr_list_id = class_id(db, view, "p", "MyArrayList");
    let outer_id = class_id(db, view, "p", "Outer");
    let inner_id = nested_id(db, view, outer_id, "Inner");
    let string = bare(db, class_id(db, view, "java.lang", "String"));

    let raw_arr_list = bare(db, arr_list_id);
    let param_arr_list = parameterized(db, arr_list_id, &[TypeArg::Invariant(string)]);
    let raw_set = bare(db, set_id);
    let list_str = parameterized(db, list_id, &[TypeArg::Invariant(string)]);
    let coll_str = parameterized(db, coll_id, &[TypeArg::Invariant(string)]);

    // Raw subtype to parameterized supertype -> true.
    assert!(raw_unchecked_conversion(db, view, raw_arr_list, list_str));
    assert!(raw_unchecked_conversion(db, view, raw_arr_list, coll_str));
    // Raw unrelated class -> false.
    assert!(!raw_unchecked_conversion(db, view, raw_set, list_str));
    // Raw Set to Collection<String> -> true.
    assert!(raw_unchecked_conversion(db, view, raw_set, coll_str));
    // Parameterized subtype -> false.
    assert!(!raw_unchecked_conversion(
        db,
        view,
        param_arr_list,
        list_str
    ));
    assert!(!raw_unchecked_conversion(
        db,
        view,
        param_arr_list,
        coll_str
    ));

    // Parameterized enclosing outer makes Inner parameterized even with empty own args.
    let raw_inner = applied(db, inner_id, Box::new([]), Some(bare(db, outer_id)));
    let param_inner = applied(
        db,
        inner_id,
        Box::new([]),
        Some(parameterized(db, outer_id, &[TypeArg::Invariant(string)])),
    );
    assert!(raw_unchecked_conversion(db, view, raw_inner, param_inner));
    assert!(!raw_unchecked_conversion(
        db,
        view,
        param_inner,
        param_inner
    ));
}

#[test]
fn raw_unchecked_conversion_arrays_matching_and_mismatched_depths() {
    let (tdb, file) = java_workspace("package p; class MyList<T> {}\n");
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let list_id = class_id(db, view, "p", "MyList");
    let string = bare(db, class_id(db, view, "java.lang", "String"));
    let raw_list = bare(db, list_id);
    let list_str = parameterized(db, list_id, &[TypeArg::Invariant(string)]);

    // 1D, 2D, 3D matching depths.
    let raw_1 = arr(db, raw_list);
    let raw_2 = arr(db, raw_1);
    let raw_3 = arr(db, raw_2);
    let par_1 = arr(db, list_str);
    let par_2 = arr(db, par_1);
    let par_3 = arr(db, par_2);

    assert!(raw_unchecked_conversion(db, view, raw_1, par_1));
    assert!(raw_unchecked_conversion(db, view, raw_2, par_2));
    assert!(raw_unchecked_conversion(db, view, raw_3, par_3));

    // Mismatched depths -> false.
    assert!(!raw_unchecked_conversion(db, view, raw_1, par_2));
    assert!(!raw_unchecked_conversion(db, view, raw_2, par_1));
    assert!(!raw_unchecked_conversion(db, view, raw_list, par_1));
    assert!(!raw_unchecked_conversion(db, view, raw_1, list_str));

    // Non-raw arrays and primitive arrays -> false.
    assert!(!raw_unchecked_conversion(db, view, par_1, par_1));
    assert!(!raw_unchecked_conversion(db, view, par_2, par_2));
    assert!(!raw_unchecked_conversion(db, view, arr(db, string), par_1));
    assert!(!raw_unchecked_conversion(
        db,
        view,
        arr(db, Type::new_primitive(db, PrimitiveType::Int)),
        par_1
    ));
}

#[test]
fn raw_unchecked_conversion_type_param_bounds_raw_vs_parameterized() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         interface Tag {}\n\
         interface MyCollection<E> {}\n\
         interface MyList<E> extends MyCollection<E> {}\n\
         interface ParamSub extends MyList<String> {}\n\
         class MyArrayList<E> implements MyList<E> {}\n\
         class Host<\n\
             Unbounded,\n\
             RawBound extends MyList,\n\
             ParamBound extends MyList<String>,\n\
             SuppressedBound extends MyList & ParamSub,\n\
             RawWithTag extends MyList & Tag,\n\
             RawSubBound extends MyArrayList,\n\
             Chained extends RawBound,\n\
             CycA extends CycB,\n\
             CycB extends CycA\n\
         > {}\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let host = class_id(db, view, "p", "Host");
    let coll_id = class_id(db, view, "p", "MyCollection");
    let list_id = class_id(db, view, "p", "MyList");
    let string = bare(db, class_id(db, view, "java.lang", "String"));

    let list_str = parameterized(db, list_id, &[TypeArg::Invariant(string)]);
    let coll_str = parameterized(db, coll_id, &[TypeArg::Invariant(string)]);

    let unbounded = tp(db, host, 0);
    let raw_bound = tp(db, host, 1);
    let param_bound = tp(db, host, 2);
    let suppressed_bound = tp(db, host, 3);
    let raw_with_tag = tp(db, host, 4);
    let raw_sub_bound = tp(db, host, 5);
    let chained = tp(db, host, 6);
    let cyc_a = tp(db, host, 7);

    // Unbounded type param does not convert unchecked.
    assert!(!raw_unchecked_conversion(db, view, unbounded, list_str));
    // Raw bound converts unchecked to MyList<String> and MyCollection<String>.
    assert!(raw_unchecked_conversion(db, view, raw_bound, list_str));
    assert!(raw_unchecked_conversion(db, view, raw_bound, coll_str));
    // Parameterized bound suppresses unchecked conversion.
    assert!(!raw_unchecked_conversion(db, view, param_bound, list_str));
    assert!(!raw_unchecked_conversion(db, view, param_bound, coll_str));
    // Intersection bound with both raw MyList and ParamSub (which extends MyList<String>):
    // parameterized supertype suppresses unchecked conversion!
    assert!(!raw_unchecked_conversion(
        db,
        view,
        suppressed_bound,
        list_str
    ));
    assert!(!raw_unchecked_conversion(
        db,
        view,
        suppressed_bound,
        coll_str
    ));
    // Intersection bound with raw MyList & unrelated Tag still converts unchecked.
    assert!(raw_unchecked_conversion(db, view, raw_with_tag, list_str));
    // Raw subclass bound MyArrayList converts unchecked to MyList<String> and MyCollection<String>.
    assert!(raw_unchecked_conversion(db, view, raw_sub_bound, list_str));
    assert!(raw_unchecked_conversion(db, view, raw_sub_bound, coll_str));
    // Chained type parameter bound Chained extends RawBound -> follows transitively to MyList.
    assert!(raw_unchecked_conversion(db, view, chained, list_str));
    // Cyclic bounds terminate without spinning and return false.
    assert!(!raw_unchecked_conversion(db, view, cyc_a, list_str));
}

#[test]
fn raw_unchecked_conversion_captured_upper_bounds_and_mutual_captures() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         interface Tag {}\n\
         interface MyList<E> {}\n\
         interface ParamSub extends MyList<String> {}\n\
         class Box<T> {}\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let box_id = class_id(db, view, "p", "Box");
    let list_id = class_id(db, view, "p", "MyList");
    let tag = bare(db, class_id(db, view, "p", "Tag"));
    let param_sub = bare(db, class_id(db, view, "p", "ParamSub"));
    let string = bare(db, class_id(db, view, "java.lang", "String"));

    let raw_list = bare(db, list_id);
    let list_str = parameterized(db, list_id, &[TypeArg::Invariant(string)]);

    let cap_raw = single_capture(db, box_id, 0, raw_list, None, CaptureSite::Expression(1));
    let cap_param = single_capture(db, box_id, 0, list_str, None, CaptureSite::Expression(2));
    let cap_raw_arr = single_capture(
        db,
        box_id,
        0,
        arr(db, raw_list),
        None,
        CaptureSite::Expression(3),
    );
    let cap_inter_raw = single_capture(
        db,
        box_id,
        0,
        intersection(db, &[tag, raw_list]),
        None,
        CaptureSite::Expression(4),
    );
    let cap_inter_suppressed = single_capture(
        db,
        box_id,
        0,
        intersection(db, &[raw_list, param_sub]),
        None,
        CaptureSite::Expression(5),
    );

    assert!(raw_unchecked_conversion(db, view, cap_raw, list_str));
    assert!(!raw_unchecked_conversion(db, view, cap_param, list_str));
    assert!(raw_unchecked_conversion(
        db,
        view,
        cap_raw_arr,
        arr(db, list_str)
    ));
    assert!(raw_unchecked_conversion(db, view, cap_inter_raw, list_str));
    assert!(!raw_unchecked_conversion(
        db,
        view,
        cap_inter_suppressed,
        list_str
    ));

    // Mutually recursive capture group terminates cleanly.
    let (mdb, mfile) = mutual_db();
    let mdb_ref = mdb.db();
    let caps = MutualCaptures::at(mdb_ref, mfile, CaptureSite::Expression(10));
    let box_target = caps.applied("Box", [TypeArg::Invariant(caps.s)]);
    assert!(!raw_unchecked_conversion(
        mdb_ref, caps.view, caps.s, box_target
    ));
    assert!(!raw_unchecked_conversion(
        mdb_ref, caps.view, caps.p, box_target
    ));
}

#[test]
fn raw_unchecked_conversion_intersections_suppression_and_arrays() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         interface Tag1 {}\n\
         interface Tag2 {}\n\
         interface MyList<E> {}\n\
         interface ParamSub extends MyList<String> {}\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let list_id = class_id(db, view, "p", "MyList");
    let tag1 = bare(db, class_id(db, view, "p", "Tag1"));
    let tag2 = bare(db, class_id(db, view, "p", "Tag2"));
    let param_sub = bare(db, class_id(db, view, "p", "ParamSub"));
    let string = bare(db, class_id(db, view, "java.lang", "String"));

    let raw_list = bare(db, list_id);
    let list_str = parameterized(db, list_id, &[TypeArg::Invariant(string)]);

    // Raw part + unrelated tag -> true.
    let raw_and_tag = intersection(db, &[tag1, raw_list]);
    assert!(raw_unchecked_conversion(db, view, raw_and_tag, list_str));

    // Raw part + exact parameterized target -> suppressed (false).
    let raw_and_exact = intersection(db, &[raw_list, list_str]);
    assert!(!raw_unchecked_conversion(db, view, raw_and_exact, list_str));

    // Raw part + subtype implementing parameterized MyList<String> -> suppressed (false).
    let raw_and_sub = intersection(db, &[raw_list, param_sub]);
    assert!(!raw_unchecked_conversion(db, view, raw_and_sub, list_str));

    // Only unrelated parts -> false.
    let unrelated = intersection(db, &[tag1, tag2]);
    assert!(!raw_unchecked_conversion(db, view, unrelated, list_str));

    // Array parts inside intersection.
    let raw_arr_inter = intersection(db, &[arr(db, raw_list), arr(db, tag1)]);
    assert!(raw_unchecked_conversion(
        db,
        view,
        raw_arr_inter,
        arr(db, list_str)
    ));
    let suppressed_arr_inter = intersection(db, &[arr(db, raw_list), arr(db, list_str)]);
    assert!(!raw_unchecked_conversion(
        db,
        view,
        suppressed_arr_inter,
        arr(db, list_str)
    ));
}

#[test]
fn raw_unchecked_conversion_non_applied_sources_and_non_parameterized_targets() {
    let (tdb, file) = java_workspace("package p; class MyList<T> {} class Plain {}\n");
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let list_id = class_id(db, view, "p", "MyList");
    let string = bare(db, class_id(db, view, "java.lang", "String"));
    let list_str = parameterized(db, list_id, &[TypeArg::Invariant(string)]);
    let raw_list = bare(db, list_id);

    let non_applied = [
        Type::new_primitive(db, PrimitiveType::Int),
        Type::new_primitive(db, PrimitiveType::Double),
        Type::new_unit(db),
        Type::new_never(db, Nullability::NotNull),
        Type::new_never(db, Nullability::Nullable),
        Type::new_error(db),
        Type::new(
            db,
            TypeKind::IntegerLiteral(IntegerConstant {
                value: Some(42),
                unsigned: false,
            }),
            Nullability::NotNull,
        ),
        Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: Box::new([string]),
                ret: string,
                suspend: false,
            },
            Nullability::NotNull,
        ),
    ];

    for ty in non_applied {
        assert!(!raw_unchecked_conversion(db, view, ty, list_str));
        assert!(!raw_unchecked_conversion(db, view, raw_list, ty));
        assert!(!raw_unchecked_conversion(db, view, ty, ty));
    }
}

/// Sibling regression test for `has_parameterized_supertype_of` with raw vs
/// parameterized enclosing outer types (a non-generic `Inner` inside generic
/// `Outer<T>`), exercised through `raw_unchecked_conversion`,
/// `unchecked_conversion`, and `implementation_return_substitutable`.
#[test]
fn has_parameterized_supertype_of_raw_vs_parameterized_enclosing_outer() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         interface Tag {}\n\
         class Outer<T> {\n\
             class Inner {}\n\
         }\n\
         class ParamSub extends Outer<String>.Inner {}\n\
         class RawSub extends Outer.Inner {}\n\
         class Host<\n\
             A extends ParamSub,\n\
             B extends RawSub,\n\
             C extends Outer<String>.Inner,\n\
             D extends Outer.Inner\n\
         > {}\n\
         class Base {\n\
             Outer<String>.Inner make() { return null; }\n\
         }\n\
         class ParamSubOverride extends Base {\n\
             ParamSub make() { return null; }\n\
         }\n\
         class RawSubOverride extends Base {\n\
             RawSub make() { return null; }\n\
         }\n\
         class DirectParamOverride extends Base {\n\
             Outer<String>.Inner make() { return null; }\n\
         }\n\
         class DirectRawOverride extends Base {\n\
             Outer.Inner make() { return null; }\n\
         }\n\
         class MismatchedParamOverride extends Base {\n\
             Outer<Integer>.Inner make() { return null; }\n\
         }\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let fim = file_import_map(db, db.lookup_file(file).expect("source file"));

    let outer_id = class_id(db, view, "p", "Outer");
    let inner_id = nested_id(db, view, outer_id, "Inner");
    let param_sub = bare(db, class_id(db, view, "p", "ParamSub"));
    let raw_sub = bare(db, class_id(db, view, "p", "RawSub"));
    let tag = bare(db, class_id(db, view, "p", "Tag"));
    let host = class_id(db, view, "p", "Host");
    let string = bare(db, class_id(db, view, "java.lang", "String"));

    let raw_outer = bare(db, outer_id);
    let param_outer = parameterized(db, outer_id, &[TypeArg::Invariant(string)]);
    let raw_inner = applied(db, inner_id, Box::new([]), Some(raw_outer));
    let param_inner = applied(db, inner_id, Box::new([]), Some(param_outer));

    // Direct applied: raw enclosing -> unchecked, parameterized enclosing -> not unchecked.
    assert!(unchecked_conversion(db, view, raw_inner, param_inner));
    assert!(unchecked_conversion(db, view, raw_sub, param_inner));
    assert!(!unchecked_conversion(db, view, param_inner, param_inner));
    assert!(!unchecked_conversion(db, view, param_sub, param_inner));

    // Intersections hit `has_parameterized_supertype_of`:
    // ParamSub extends Outer<String>.Inner (0 own type args, parameterized outer) suppresses
    // unchecked conversion, whereas RawSub extends Outer.Inner does not.
    let inter_param_sub = intersection(db, &[raw_inner, param_sub]);
    let inter_raw_sub = intersection(db, &[raw_inner, raw_sub]);
    let inter_param_direct = intersection(db, &[raw_inner, param_inner]);
    let inter_tag = intersection(db, &[raw_inner, tag]);
    assert!(!raw_unchecked_conversion(
        db,
        view,
        inter_param_sub,
        param_inner
    ));
    assert!(!unchecked_conversion(
        db,
        view,
        inter_param_sub,
        param_inner
    ));
    assert!(raw_unchecked_conversion(
        db,
        view,
        inter_raw_sub,
        param_inner
    ));
    assert!(unchecked_conversion(db, view, inter_raw_sub, param_inner));
    assert!(!raw_unchecked_conversion(
        db,
        view,
        inter_param_direct,
        param_inner
    ));
    assert!(raw_unchecked_conversion(db, view, inter_tag, param_inner));

    // Array intersections with raw vs parameterized enclosing outer.
    let arr_inter_param = intersection(db, &[arr(db, raw_inner), arr(db, param_sub)]);
    let arr_inter_raw = intersection(db, &[arr(db, raw_inner), arr(db, raw_sub)]);
    assert!(!raw_unchecked_conversion(
        db,
        view,
        arr_inter_param,
        arr(db, param_inner)
    ));
    assert!(raw_unchecked_conversion(
        db,
        view,
        arr_inter_raw,
        arr(db, param_inner)
    ));

    // Type parameter bounds hit `has_parameterized_supertype_of` on each concrete bound.
    let tp_param_sub = tp(db, host, 0);
    let tp_raw_sub = tp(db, host, 1);
    let tp_param_inner = tp(db, host, 2);
    let tp_raw_inner = tp(db, host, 3);
    assert!(!raw_unchecked_conversion(
        db,
        view,
        tp_param_sub,
        param_inner
    ));
    assert!(raw_unchecked_conversion(db, view, tp_raw_sub, param_inner));
    assert!(!raw_unchecked_conversion(
        db,
        view,
        tp_param_inner,
        param_inner
    ));
    assert!(raw_unchecked_conversion(
        db,
        view,
        tp_raw_inner,
        param_inner
    ));

    // Return-type substitutability for overrides returning raw-enclosing vs parameterized-enclosing types.
    let make_idx = |name: &str| {
        let tid = class_id(db, view, "p", name);
        let idx = type_decl_in(db, view, tid)
            .members(db)
            .iter()
            .find(|m| m.name.as_str() == "make")
            .unwrap_or_else(|| panic!("expected method `make` on `{name}`"))
            .member_index;
        (tid, idx)
    };
    let base = make_idx("Base");
    let param_sub_ov = make_idx("ParamSubOverride");
    let raw_sub_ov = make_idx("RawSubOverride");
    let direct_param_ov = make_idx("DirectParamOverride");
    let direct_raw_ov = make_idx("DirectRawOverride");
    let mismatched_ov = make_idx("MismatchedParamOverride");

    assert_eq!(
        implementation_return_substitutable(db, &fim, param_sub_ov.0, param_sub_ov, base),
        Some(ReturnSubstitution::Substitutable)
    );
    assert_eq!(
        implementation_return_substitutable(db, &fim, raw_sub_ov.0, raw_sub_ov, base),
        Some(ReturnSubstitution::Unchecked)
    );
    assert_eq!(
        implementation_return_substitutable(db, &fim, direct_param_ov.0, direct_param_ov, base),
        Some(ReturnSubstitution::Substitutable)
    );
    assert_eq!(
        implementation_return_substitutable(db, &fim, direct_raw_ov.0, direct_raw_ov, base),
        Some(ReturnSubstitution::Unchecked)
    );
    assert_eq!(
        implementation_return_substitutable(db, &fim, mismatched_ov.0, mismatched_ov, base),
        Some(ReturnSubstitution::Incompatible)
    );
}
