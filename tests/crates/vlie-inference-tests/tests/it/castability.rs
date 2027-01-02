// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::ClassViewKey;
use vlie_salsa::{Db, DeclOrigin, FqName, TestDb, TypeId};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};
use vlie_type_relations::castability::{Castability, castability, is_unconditional_pattern_match};

fn applied<'db>(db: &'db dyn Db, base: TypeId<'db>, args: &[TypeArg<'db>]) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::from(args),
            outer: None,
        },
        Nullability::NotNull,
    )
}

#[test]
fn array_class_castability_follows_jls_5_5() {
    let mut db = TestDb::new();
    let (_, java_file) = db.add_java(
        "package java.lang; public class Object {} public interface Cloneable {} \
             public class String {}",
    );
    db.add_java("package java.io; public interface Serializable {}");
    db.add_java("package java.util; public interface List<E> {}");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let lookup = |pkg: &str, name: &str| {
        vlie_declaration_index::workspace_type_index(db)
            .lookup(pkg, name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let object = applied(db, lookup("java.lang", "Object"), &[]);
    let cloneable = applied(db, lookup("java.lang", "Cloneable"), &[]);
    let serializable = applied(db, lookup("java.io", "Serializable"), &[]);
    let string = applied(db, lookup("java.lang", "String"), &[]);
    let string_array = Type::new(db, TypeKind::Array(string), Nullability::NotNull);
    let list_of_string = applied(
        db,
        lookup("java.util", "List"),
        &[TypeArg::Invariant(string)],
    );
    let non_reifiable_array = Type::new(db, TypeKind::Array(list_of_string), Nullability::NotNull);

    for sup in [object, cloneable, serializable] {
        assert_eq!(
            castability(db, view, string_array, sup),
            Castability::Checked
        );
        assert_eq!(
            castability(db, view, sup, string_array),
            Castability::Checked
        );
        assert_eq!(
            castability(db, view, sup, non_reifiable_array),
            Castability::Unchecked
        );
    }
    assert_eq!(
        castability(db, view, string_array, string),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, string, string_array),
        Castability::Never
    );
}

#[test]
fn unconditional_pattern_match_handles_primitives_errors_and_arrays() {
    let mut db = TestDb::new();
    let (_, java_file) =
        db.add_java("package java.lang; public class Object {} public class String {}");
    db.add_java("class Animal {} class Dog extends Animal {}");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let lookup = |pkg: &str, name: &str| {
        vlie_declaration_index::workspace_type_index(db)
            .lookup(pkg, name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let int_ty = Type::new_primitive(db, PrimitiveType::Int);
    let long_ty = Type::new_primitive(db, PrimitiveType::Long);
    let float_ty = Type::new_primitive(db, PrimitiveType::Float);
    let object = applied(db, lookup("java.lang", "Object"), &[]);
    let string = applied(db, lookup("java.lang", "String"), &[]);
    let animal = applied(db, lookup("", "Animal"), &[]);
    let dog = applied(db, lookup("", "Dog"), &[]);
    let string_array = Type::new(db, TypeKind::Array(string), Nullability::NotNull);
    let error_applied = applied(
        db,
        TypeId::new(
            db,
            DeclOrigin::Error,
            FqName::from_segments("", &["Missing"]),
        ),
        &[],
    );

    assert_eq!(
        is_unconditional_pattern_match(db, view, int_ty, long_ty),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, int_ty, float_ty),
        Some(false)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, string, int_ty),
        Some(false)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, dog, animal),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, animal, dog),
        Some(false)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, string_array, object),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, error_applied, animal),
        None
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, animal, error_applied),
        None
    );
}

#[test]
fn intersection_primitive_local_anonymous_and_compound_castability_follow_jls() {
    let mut db = TestDb::new();
    let (_, java_file) = db.add_java(
        "\
package java.lang;
public class Object {}
public final class String implements Comparable<String> {}
public abstract class Number implements java.io.Serializable {}
public final class Short extends Number implements Comparable<Short> {}
public final class Integer extends Number implements Comparable<Integer> {}
public final class Long extends Number implements Comparable<Long> {}
public interface Comparable<T> {}
public interface Runnable {}",
    );
    db.add_java("package java.io; public interface Serializable {}");
    db.add_java("package java.util; public interface List<E> {}");
    let (_, probe_file) = db.add_java(
        "\
import java.io.Serializable;
import java.util.List;
class Probe<T, S extends Short, L extends Long, N extends Number, R extends Runnable> {
    void f() {
        final class LocalFinal {}
        class LocalOpen {}
        interface LocalIface {}
        record LocalRec(int x) {}
        enum LocalEnum { A }
        enum LocalEnumWithBody { A {} }
        Object anon = new Object() {};
    }
}",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, probe_file);
    let lookup = |pkg: &str, name: &str| {
        vlie_declaration_index::workspace_type_index(db)
            .lookup(pkg, name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let object = applied(db, lookup("java.lang", "Object"), &[]);
    let string = applied(db, lookup("java.lang", "String"), &[]);
    let number = applied(db, lookup("java.lang", "Number"), &[]);
    let integer = applied(db, lookup("java.lang", "Integer"), &[]);
    let runnable = applied(db, lookup("java.lang", "Runnable"), &[]);
    let serializable = applied(db, lookup("java.io", "Serializable"), &[]);
    let comparable_id = lookup("java.lang", "Comparable");
    let list_id = lookup("java.util", "List");
    let probe_id = lookup("", "Probe");

    let tp = |index: u16| {
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: probe_id,
                index,
            },
            Nullability::NotNull,
        )
    };
    let inter = |parts: Vec<_>| {
        Type::new(
            db,
            TypeKind::Intersection(parts.into_boxed_slice()),
            Nullability::NotNull,
        )
    };
    let int_ty = Type::new_primitive(db, PrimitiveType::Int);
    let comparable_int = applied(db, comparable_id, &[TypeArg::Invariant(integer)]);
    let comparable_t = applied(db, comparable_id, &[TypeArg::Invariant(tp(0))]);
    let comparable_star = applied(db, comparable_id, &[TypeArg::Star]);
    let comparable_raw = applied(db, comparable_id, &[]);
    let list_string = applied(db, list_id, &[TypeArg::Invariant(string)]);
    let error_ty = Type::new_error(db);

    // 1. Intersection casts (checked, unchecked, never, unknown).
    assert_eq!(
        castability(db, view, inter(vec![runnable, serializable]), object),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, object, inter(vec![list_string, serializable])),
        Castability::Unchecked
    );
    assert_eq!(
        castability(db, view, inter(vec![string, serializable]), integer),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, inter(vec![runnable, error_ty]), object),
        Castability::Unknown
    );

    // 2. Reference-to-primitive casts (JLS 5.5, javac Types.isCastable).
    assert_eq!(
        castability(db, view, inter(vec![number, serializable]), int_ty),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, inter(vec![string, serializable]), int_ty),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, comparable_int, int_ty),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, comparable_star, int_ty),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, comparable_raw, int_ty),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, comparable_t, int_ty),
        Castability::Never,
        "Comparable<T> is not a supertype of Integer and cannot unbox to int"
    );
    assert_eq!(castability(db, view, tp(1), int_ty), Castability::Checked);
    assert_eq!(castability(db, view, tp(2), int_ty), Castability::Never);
    assert_eq!(castability(db, view, tp(3), int_ty), Castability::Checked);
    assert_eq!(
        castability(db, view, error_ty, int_ty),
        Castability::Unknown
    );

    // 3. Local and anonymous class finality/interface classification.
    let func = vlie_hir_queries::FunctionLoc::of_member(
        db,
        probe_file,
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let body = &vlie_hir_queries::function_body(db, func).body;
    let local_ty = |name: &str| {
        let idx = body
            .local_classes
            .iter()
            .position(|c| c.name.as_str() == name)
            .expect("local class") as u32;
        let tid = vlie_hir_queries::local_class_type_id(db, body, func, idx).expect("local id");
        applied(db, tid, &[])
    };
    let local_final = local_ty("LocalFinal");
    let local_open = local_ty("LocalOpen");
    let local_iface = local_ty("LocalIface");
    let local_rec = local_ty("LocalRec");
    let local_enum = local_ty("LocalEnum");
    let local_enum_with_body = local_ty("LocalEnumWithBody");
    let anon = applied(
        db,
        vlie_hir_queries::anonymous_class_type_id(db, func, 0),
        &[],
    );

    assert_eq!(
        castability(db, view, local_final, local_iface),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, local_rec, local_iface),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, local_enum, local_iface),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, local_open, local_iface),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, local_enum_with_body, local_iface),
        Castability::Never,
        "an enum with constant bodies still cannot have a subtype implementing an unrelated interface"
    );
    assert_eq!(
        castability(db, view, anon, local_iface),
        Castability::Checked,
        "javac does not mark anonymous classes FINAL for interface sidecasts"
    );
    assert_eq!(castability(db, view, anon, string), Castability::Never);

    // Unreadable synthetic local/anonymous origins stay Unknown.
    let bad_anon = applied(
        db,
        TypeId::new(
            db,
            DeclOrigin::Anonymous {
                file: java_file,
                top_level: Some(0),
                nesting: Box::new([]),
                owner: vlie_salsa::BodyOwner::Member(99),
                inner: Box::new([]),
                anon_index: 99,
            },
            FqName::empty(),
        ),
        &[],
    );
    assert_eq!(
        castability(db, view, bad_anon, local_iface),
        Castability::Unknown
    );

    // 4. Compound unconditional pattern matching (`TypeParam`, `Captured`, `Intersection`).
    let tp_runnable = tp(4);
    let captured_runnable = Type::new(
        db,
        TypeKind::Captured {
            owner: probe_id,
            index: 4,
            upper: runnable,
            lower: None,
            site: vlie_type_model::CaptureSite::Expression(0),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, tp_runnable, runnable),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, tp_runnable, string),
        Some(false)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, captured_runnable, runnable),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, inter(vec![runnable, serializable]), serializable),
        Some(true)
    );
}

#[test]
fn as_sub_from_bounds_combines_intersection_constraints_and_rejects_conflicts() {
    use vlie_type_relations::castability::{as_sub_from_bounds, same};

    let mut db = TestDb::new();
    let (_, java_file) = db.add_java(
        "package java.lang; public class Object {} public class String {} public class Integer {}",
    );
    db.add_java(
        "interface Left<X> {}
         interface Right<Y> {}
         interface Extra {}
         record Pair<X, Y>(X x, Y y) implements Left<X>, Right<Y>, Extra {}",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let lookup = |pkg: &str, name: &str| {
        vlie_declaration_index::workspace_type_index(db)
            .lookup(pkg, name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let string = applied(db, lookup("java.lang", "String"), &[]);
    let integer = applied(db, lookup("java.lang", "Integer"), &[]);
    let left_id = lookup("", "Left");
    let right_id = lookup("", "Right");
    let extra_id = lookup("", "Extra");
    let pair_id = lookup("", "Pair");

    let left_str = applied(db, left_id, &[TypeArg::Invariant(string)]);
    let left_int = applied(db, left_id, &[TypeArg::Invariant(integer)]);
    let left_star = applied(db, left_id, &[TypeArg::Star]);
    let right_int = applied(db, right_id, &[TypeArg::Invariant(integer)]);
    let extra = applied(db, extra_id, &[]);
    let raw_pair = applied(db, pair_id, &[]);
    let expected_pair = applied(
        db,
        pair_id,
        &[TypeArg::Invariant(string), TypeArg::Invariant(integer)],
    );
    let expected_partial = applied(db, pair_id, &[TypeArg::Invariant(string), TypeArg::Star]);

    // Joint constraints across distinct superinterfaces combine regardless of order.
    let combined = as_sub_from_bounds(db, view, &[left_str, right_int], pair_id)
        .expect("Left<String> & Right<Integer> instantiates Pair<String, Integer>");
    assert!(same(db, combined, expected_pair));

    let combined_with_extra = as_sub_from_bounds(db, view, &[extra, right_int, left_str], pair_id)
        .expect("Extra & Right<Integer> & Left<String> instantiates Pair<String, Integer>");
    assert!(same(db, combined_with_extra, expected_pair));

    // A wildcard bound refines cleanly when paired with a more specific bound.
    let refined = as_sub_from_bounds(db, view, &[left_star, left_str, right_int], pair_id)
        .expect("Left<?> & Left<String> & Right<Integer> refines to Pair<String, Integer>");
    assert!(same(db, refined, expected_pair));

    // Unconstrained slots stay `?`.
    let partial = as_sub_from_bounds(db, view, &[left_str], pair_id)
        .expect("Left<String> alone instantiates Pair<String, ?>");
    assert!(same(db, partial, expected_partial));

    // Contradictory bindings for the same parameter return None.
    assert!(as_sub_from_bounds(db, view, &[left_str, left_int], pair_id).is_none());

    // A raw target without a parameterized target returns None.
    assert!(as_sub_from_bounds(db, view, &[raw_pair], pair_id).is_none());
    assert!(as_sub_from_bounds(db, view, &[raw_pair, left_str, right_int], pair_id).is_none());
}
