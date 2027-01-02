// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`ReceiverKeys`] and [`MAX_BOUND_DEPTH`].

use smol_str::SmolStr;
use vlie_analysis_symbols::{
    callables::{MAX_BOUND_DEPTH, ReceiverKeys},
    navigation::view_of,
};
use vlie_declaration_index::{kotlin_builtin_type_id_in_view, resolve_type_id_from};
use vlie_salsa::{Db, DeclOrigin, FqName, SourceFile, TestDb, TypeId};
use vlie_type_model::{
    CaptureSite, InferVarFlavour, InferVarId, IntegerConstant, Nullability, PrimitiveType, Type,
    TypeKind,
};

use crate::support::{single_java_sealed, single_kotlin_sealed};

fn applied<'db>(db: &'db dyn Db, base: TypeId<'db>, nullability: Nullability) -> Type<'db> {
    let kind = TypeKind::Applied {
        base,
        args: Box::new([]),
        outer: None,
    };
    Type::new(db, kind, nullability)
}

fn tp<'db>(db: &'db dyn Db, owner: TypeId<'db>, index: u16) -> Type<'db> {
    Type::new(
        db,
        TypeKind::TypeParam { owner, index },
        Nullability::NotNull,
    )
}

fn captured<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    upper: Type<'db>,
    site: CaptureSite,
) -> Type<'db> {
    let kind = TypeKind::Captured {
        owner,
        index: 0,
        upper,
        lower: None,
        site,
        siblings: Box::new([]),
    };
    Type::new(db, kind, Nullability::NotNull)
}

fn collect_keys<'db>(db: &'db dyn Db, file: SourceFile, ty: Type<'db>) -> Vec<SmolStr> {
    let mut keys = ReceiverKeys::new(db, view_of(db, file));
    keys.add_type(ty, 0);
    keys.keys().to_vec()
}

fn key_strs(keys: &[SmolStr]) -> Vec<&str> {
    keys.iter().map(SmolStr::as_str).collect()
}

fn class_id<'db>(db: &'db dyn Db, file: SourceFile, pkg: &str, name: &str) -> TypeId<'db> {
    resolve_type_id_from(db, file.file_id(db), pkg, name)
        .unwrap_or_else(|| panic!("type {pkg}.{name} not found"))
}

fn synthetic_type<'db>(db: &'db dyn Db, pkg: &str, segments: &[&str]) -> Type<'db> {
    let tid = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments(pkg, segments),
    );
    applied(db, tid, Nullability::NotNull)
}

// ── Preserved migrated test ──────────────────────────────────────────────────

#[test]
fn receiver_keys_revisits_type_param_at_shallower_depth() {
    let (mut db, file) =
        TestDb::single_kotlin("package p\ninterface Base\nclass Box<T : Base, A : T>\n");
    db.seal_workspace();
    let db_ref = db.db();
    let view = view_of(db_ref, file);
    let box_tid = resolve_type_id_from(db_ref, file.file_id(db_ref), "p", "Box").expect("Box type");
    let t_param = tp(db_ref, box_tid, 0);
    let a_param = tp(db_ref, box_tid, 1);
    let intersection = Type::new(
        db_ref,
        TypeKind::Intersection(Box::new([a_param, t_param])),
        Nullability::NotNull,
    );
    // Convergent DAG in a single add_type call: A is popped first at
    // MAX_BOUND_DEPTH - 1 and pushes T at MAX_BOUND_DEPTH (where T's
    // bounds are not expanded); the intersection's own T then arrives at
    // MAX_BOUND_DEPTH - 1 and must still expand T's bound `p.Base`.
    let mut keys = ReceiverKeys::new(db_ref, view);
    keys.add_type(intersection, MAX_BOUND_DEPTH - 1);
    assert!(
        keys.keys().iter().any(|k| k == "p.Base"),
        "expected p.Base when T is revisited at shallower depth, got {:?}",
        keys.keys()
    );
}

// ── Initial state, constants, and Applied class hierarchies ──────────────────

#[test]
fn new_receiver_keys_is_empty_and_bound_depth_is_eight() {
    let (db, file) = single_kotlin_sealed("package p\nclass A\n");
    let keys = ReceiverKeys::new(db.db(), view_of(db.db(), file));
    assert!(keys.keys().is_empty());
    assert_eq!(MAX_BOUND_DEPTH, 8);
}

#[test]
fn applied_class_root_nested_and_any_exclusion() {
    let (db, root_file) = single_kotlin_sealed("class RootOnly\n");
    let root_tid = class_id(db.db(), root_file, "", "RootOnly");
    let root_ty = applied(db.db(), root_tid, Nullability::NotNull);
    assert_eq!(
        key_strs(&collect_keys(db.db(), root_file, root_ty)),
        ["RootOnly"]
    );

    let (db, file) = single_kotlin_sealed("package p.q\nclass Outer { class Inner }\n");
    let db_ref = db.db();
    let outer_ty = applied(
        db_ref,
        class_id(db_ref, file, "p.q", "Outer"),
        Nullability::NotNull,
    );
    let inner_tid = TypeId::new(
        db_ref,
        DeclOrigin::Source(file.file_id(db_ref)),
        FqName::from_segments("p.q", &["Outer", "Inner"]),
    );
    let inner_ty = applied(db_ref, inner_tid, Nullability::NotNull);
    assert_eq!(
        key_strs(&collect_keys(db_ref, file, outer_ty)),
        ["p.q.Outer"]
    );
    assert_eq!(
        key_strs(&collect_keys(db_ref, file, inner_ty)),
        ["p.q.Outer.Inner"]
    );

    let view = view_of(db_ref, file);
    let any_tid = kotlin_builtin_type_id_in_view(db_ref, view, "Any").expect("kotlin.Any");
    let any_ty = applied(db_ref, any_tid, Nullability::NotNull);
    assert!(collect_keys(db_ref, file, any_ty).is_empty());
    let obj_ty = synthetic_type(db_ref, "java.lang", &["Object"]);
    assert!(collect_keys(db_ref, file, obj_ty).is_empty());
}

#[test]
fn applied_class_supertypes_diamonds_cycles_and_deduplication() {
    let source = "\
package p
interface Top
interface Left : Top
interface Right : Top
open class GrandBase
open class Base : GrandBase()
class Leaf : Base()
open class DiamondBase : Left
class Diamond : DiamondBase(), Right
open class SelfLoop : SelfLoop()
open class CycleA : CycleB()
open class CycleB : CycleA()
";
    let (db, file) = single_kotlin_sealed(source);
    let db_ref = db.db();

    // Direct and indirect supertypes across all three nullabilities.
    let leaf = class_id(db_ref, file, "p", "Leaf");
    for nullability in [
        Nullability::NotNull,
        Nullability::Nullable,
        Nullability::Unknown,
    ] {
        let keys = collect_keys(db_ref, file, applied(db_ref, leaf, nullability));
        assert_eq!(
            key_strs(&keys),
            ["p.Leaf", "p.Base", "p.GrandBase"],
            "{nullability:?}"
        );
    }

    // Diamond deduplication in nearest-first BFS order, with kotlin.Any excluded.
    let diamond = applied(
        db_ref,
        class_id(db_ref, file, "p", "Diamond"),
        Nullability::NotNull,
    );
    let dkeys = collect_keys(db_ref, file, diamond);
    assert_eq!(
        key_strs(&dkeys),
        ["p.Diamond", "p.DiamondBase", "p.Right", "p.Left", "p.Top"]
    );
    assert_eq!(dkeys.iter().filter(|k| k.as_str() == "p.Top").count(), 1);
    assert!(dkeys.iter().all(|k| k != "kotlin.Any"));

    // Direct and mutual supertype cycles terminate cleanly.
    let self_loop = applied(
        db_ref,
        class_id(db_ref, file, "p", "SelfLoop"),
        Nullability::NotNull,
    );
    assert_eq!(
        key_strs(&collect_keys(db_ref, file, self_loop)),
        ["p.SelfLoop"]
    );
    let cycle_a = applied(
        db_ref,
        class_id(db_ref, file, "p", "CycleA"),
        Nullability::NotNull,
    );
    assert_eq!(
        key_strs(&collect_keys(db_ref, file, cycle_a)),
        ["p.CycleA", "p.CycleB"]
    );

    // Repeated add_type calls deduplicate and preserve first-discovery order.
    let left = applied(
        db_ref,
        class_id(db_ref, file, "p", "Left"),
        Nullability::NotNull,
    );
    let right = applied(
        db_ref,
        class_id(db_ref, file, "p", "Right"),
        Nullability::NotNull,
    );
    let mut keys = ReceiverKeys::new(db_ref, view_of(db_ref, file));
    keys.add_type(left, 0);
    keys.add_type(right, 0);
    keys.add_type(left, 0);
    assert_eq!(key_strs(keys.keys()), ["p.Left", "p.Top", "p.Right"]);
}

// ── Primitives, IntegerLiteral, Unit, and Arrays ─────────────────────────────

#[test]
fn all_eight_primitives_produce_expected_builtin_keys() {
    let (db, file) = single_kotlin_sealed("package p\n");
    let db_ref = db.db();

    for (primitive, expected_self) in [
        (PrimitiveType::Int, "kotlin.Int"),
        (PrimitiveType::Long, "kotlin.Long"),
        (PrimitiveType::Short, "kotlin.Short"),
        (PrimitiveType::Byte, "kotlin.Byte"),
        (PrimitiveType::Float, "kotlin.Float"),
        (PrimitiveType::Double, "kotlin.Double"),
    ] {
        let keys = collect_keys(db_ref, file, Type::new_primitive(db_ref, primitive));
        assert_eq!(
            key_strs(&keys),
            [
                expected_self,
                "kotlin.Number",
                "kotlin.Comparable",
                "java.io.Serializable",
            ],
            "primitive={primitive:?}"
        );
    }

    for (primitive, expected_self) in [
        (PrimitiveType::Char, "kotlin.Char"),
        (PrimitiveType::Boolean, "kotlin.Boolean"),
    ] {
        let keys = collect_keys(db_ref, file, Type::new_primitive(db_ref, primitive));
        assert_eq!(
            key_strs(&keys),
            [expected_self, "kotlin.Comparable", "java.io.Serializable"],
            "primitive={primitive:?}"
        );
    }

    // Java view omits Kotlin's undeclared JVM interfaces (`java.io.Serializable`).
    let (jdb, java_file) = single_java_sealed("package p;\nclass J {}\n");
    let int_ty = Type::new_primitive(jdb.db(), PrimitiveType::Int);
    let jkeys = collect_keys(jdb.db(), java_file, int_ty);
    assert_eq!(
        key_strs(&jkeys),
        ["kotlin.Int", "kotlin.Number", "kotlin.Comparable"]
    );
}

#[test]
fn integer_literal_signed_and_unsigned_and_unit_keys() {
    let (db, file) = single_kotlin_sealed("package p\n");
    let db_ref = db.db();

    for value in [Some(0), Some(42), None] {
        let signed = Type::new(
            db_ref,
            TypeKind::IntegerLiteral(IntegerConstant {
                value,
                unsigned: false,
            }),
            Nullability::NotNull,
        );
        assert_eq!(
            key_strs(&collect_keys(db_ref, file, signed)),
            [
                "kotlin.Int",
                "kotlin.Number",
                "kotlin.Comparable",
                "java.io.Serializable",
            ]
        );

        let unsigned = Type::new(
            db_ref,
            TypeKind::IntegerLiteral(IntegerConstant {
                value,
                unsigned: true,
            }),
            Nullability::NotNull,
        );
        assert_eq!(
            key_strs(&collect_keys(db_ref, file, unsigned)),
            ["kotlin.UInt", "kotlin.Comparable"]
        );
    }

    let unit_keys = collect_keys(db_ref, file, Type::new_unit(db_ref));
    assert_eq!(key_strs(&unit_keys), ["kotlin.Unit"]);
}

#[test]
fn primitive_and_reference_arrays_map_to_expected_kotlin_array_classes() {
    let (db, file) = single_kotlin_sealed("package p\nclass Item\n");
    let db_ref = db.db();

    for (primitive, expected_array) in [
        (PrimitiveType::Boolean, "kotlin.BooleanArray"),
        (PrimitiveType::Byte, "kotlin.ByteArray"),
        (PrimitiveType::Short, "kotlin.ShortArray"),
        (PrimitiveType::Int, "kotlin.IntArray"),
        (PrimitiveType::Long, "kotlin.LongArray"),
        (PrimitiveType::Float, "kotlin.FloatArray"),
        (PrimitiveType::Double, "kotlin.DoubleArray"),
        (PrimitiveType::Char, "kotlin.CharArray"),
    ] {
        let elem = Type::new_primitive(db_ref, primitive);
        let arr = Type::new(db_ref, TypeKind::Array(elem), Nullability::NotNull);
        assert_eq!(
            key_strs(&collect_keys(db_ref, file, arr)),
            [expected_array, "java.io.Serializable", "kotlin.Cloneable"],
            "array of {primitive:?}"
        );
    }

    let item = applied(
        db_ref,
        class_id(db_ref, file, "p", "Item"),
        Nullability::NotNull,
    );
    let int_arr = Type::new(
        db_ref,
        TypeKind::Array(Type::new_primitive(db_ref, PrimitiveType::Int)),
        Nullability::NotNull,
    );
    for elem in [item, Type::new_unit(db_ref), int_arr] {
        let arr = Type::new(db_ref, TypeKind::Array(elem), Nullability::NotNull);
        assert_eq!(
            key_strs(&collect_keys(db_ref, file, arr)),
            ["kotlin.Array", "java.io.Serializable", "kotlin.Cloneable"]
        );
    }
}

// ── Function and SuspendFunction types ───────────────────────────────────────

#[test]
fn function_and_suspend_function_keys_across_arities_with_and_without_receiver() {
    let (db, file) = single_kotlin_sealed("package p\n");
    let db_ref = db.db();
    let int_ty = Type::new_primitive(db_ref, PrimitiveType::Int);
    let unit_ty = Type::new_unit(db_ref);

    for suspend in [false, true] {
        for has_receiver in [false, true] {
            let max_params = if has_receiver { 2 } else { 3 };
            for param_count in 0..=max_params {
                let arity = param_count + usize::from(has_receiver);
                let fn_ty = Type::new(
                    db_ref,
                    TypeKind::Function {
                        receiver: has_receiver.then_some(int_ty),
                        params: vec![int_ty; param_count].into_boxed_slice(),
                        ret: unit_ty,
                        suspend,
                    },
                    Nullability::NotNull,
                );
                let expected = if suspend {
                    format!("kotlin.coroutines.SuspendFunction{arity}")
                } else {
                    format!("kotlin.Function{arity}")
                };
                assert_eq!(
                    key_strs(&collect_keys(db_ref, file, fn_ty)),
                    [expected.as_str(), "kotlin.Function"],
                    "suspend={suspend}, recv={has_receiver}, params={param_count}"
                );
            }
        }
    }
}

// ── TypeParam bounds, chains, depth cutoff, cycles, and DAGs ─────────────────

#[test]
fn type_param_bounds_chains_depth_cutoff_cycles_and_dags() {
    let source = "\
package p
interface Root
interface Alpha : Root
interface Beta
interface Base
interface Marker
interface Goal
class Holder<U, S : Alpha, M> where M : Alpha, M : Beta
class Chain<T0 : Base, T1 : T0, T2 : T1, T3 : T2, T4 : T3, T5 : T4, T6 : T5, T7 : T6, T8 : T7>
class SelfCyclic<T : T>
class MutualCyclic<A : B, B : A>
class MutualWithMarker<A, B> where A : B, A : Marker, B : A
class Dag<Target : Goal, Step2 : Target, Step1 : Step2, Start>
    where Start : Step1, Start : Target
";
    let (db, file) = single_kotlin_sealed(source);
    let db_ref = db.db();
    let view = view_of(db_ref, file);

    // Unbounded, single bound, and multiple `where` bounds.
    let holder = class_id(db_ref, file, "p", "Holder");
    assert!(collect_keys(db_ref, file, tp(db_ref, holder, 0)).is_empty());
    assert_eq!(
        key_strs(&collect_keys(db_ref, file, tp(db_ref, holder, 1))),
        ["p.Alpha", "p.Root"]
    );
    assert_eq!(
        key_strs(&collect_keys(db_ref, file, tp(db_ref, holder, 2))),
        ["p.Alpha", "p.Root", "p.Beta"]
    );

    // Transitive chain up to MAX_BOUND_DEPTH (8) reaches Base; length 9 cuts off.
    let chain = class_id(db_ref, file, "p", "Chain");
    assert_eq!(
        key_strs(&collect_keys(db_ref, file, tp(db_ref, chain, 7))),
        ["p.Base"]
    );
    assert!(collect_keys(db_ref, file, tp(db_ref, chain, 8)).is_empty());

    let mut at_minus_one = ReceiverKeys::new(db_ref, view);
    at_minus_one.add_type(tp(db_ref, chain, 0), MAX_BOUND_DEPTH - 1);
    assert_eq!(key_strs(at_minus_one.keys()), ["p.Base"]);

    let mut at_limit = ReceiverKeys::new(db_ref, view);
    at_limit.add_type(tp(db_ref, chain, 0), MAX_BOUND_DEPTH);
    assert!(at_limit.keys().is_empty());

    // Self-cyclic, mutual-cyclic, and mutual-cyclic with concrete sibling bound.
    let self_tid = class_id(db_ref, file, "p", "SelfCyclic");
    assert!(collect_keys(db_ref, file, tp(db_ref, self_tid, 0)).is_empty());
    let mutual_tid = class_id(db_ref, file, "p", "MutualCyclic");
    assert!(collect_keys(db_ref, file, tp(db_ref, mutual_tid, 0)).is_empty());
    let marked_tid = class_id(db_ref, file, "p", "MutualWithMarker");
    assert_eq!(
        key_strs(&collect_keys(db_ref, file, tp(db_ref, marked_tid, 1))),
        ["p.Marker"]
    );

    // Deep convergent DAG: deep path hits Target at depth 9, short path at depth 7.
    let dag_tid = class_id(db_ref, file, "p", "Dag");
    let mut keys = ReceiverKeys::new(db_ref, view);
    keys.add_type(tp(db_ref, dag_tid, 3), MAX_BOUND_DEPTH - 2);
    assert_eq!(key_strs(keys.keys()), ["p.Goal"]);
}

// ── Intersection, Flexible, Captured, and silent type kinds ──────────────────

#[test]
fn intersection_flexible_captured_and_silent_type_kinds() {
    let source = "\
package p
interface Shared
interface FirstBase : Shared
interface SecondBase : Shared
open class First : FirstBase
class LowerFirst : First()
class Second : SecondBase
class Box<T : First>
";
    let (db, file) = single_kotlin_sealed(source);
    let db_ref = db.db();
    let box_tid = class_id(db_ref, file, "p", "Box");
    let first = applied(
        db_ref,
        class_id(db_ref, file, "p", "First"),
        Nullability::NotNull,
    );
    let lower_first = applied(
        db_ref,
        class_id(db_ref, file, "p", "LowerFirst"),
        Nullability::NotNull,
    );
    let upper_first = applied(
        db_ref,
        class_id(db_ref, file, "p", "First"),
        Nullability::Nullable,
    );
    let second = applied(
        db_ref,
        class_id(db_ref, file, "p", "Second"),
        Nullability::NotNull,
    );

    // Intersection preserves part order and deduplicates shared supertypes.
    let ab = Type::new(
        db_ref,
        TypeKind::Intersection(Box::new([first, second])),
        Nullability::NotNull,
    );
    assert_eq!(
        key_strs(&collect_keys(db_ref, file, ab)),
        [
            "p.First",
            "p.FirstBase",
            "p.Shared",
            "p.Second",
            "p.SecondBase"
        ]
    );
    let ba = Type::new(
        db_ref,
        TypeKind::Intersection(Box::new([second, first])),
        Nullability::NotNull,
    );
    assert_eq!(
        key_strs(&collect_keys(db_ref, file, ba)),
        [
            "p.Second",
            "p.SecondBase",
            "p.Shared",
            "p.First",
            "p.FirstBase"
        ]
    );

    // Definitely non-null `T & Any` expands T's bound and excludes `kotlin.Any`.
    let any_tid =
        kotlin_builtin_type_id_in_view(db_ref, view_of(db_ref, file), "Any").expect("Any");
    let any_ty = applied(db_ref, any_tid, Nullability::NotNull);
    let t_param = tp(db_ref, box_tid, 0);
    let dnn = Type::new(
        db_ref,
        TypeKind::Intersection(Box::new([t_param, any_ty])),
        Nullability::NotNull,
    );
    assert_eq!(
        key_strs(&collect_keys(db_ref, file, dnn)),
        ["p.First", "p.FirstBase", "p.Shared"]
    );

    // Flexible emits lower before upper, both for subtyping pairs and disjoint bounds.
    let sub_flex = Type::new(
        db_ref,
        TypeKind::Flexible {
            lower: lower_first,
            upper: upper_first,
        },
        Nullability::Unknown,
    );
    assert_eq!(
        key_strs(&collect_keys(db_ref, file, sub_flex)),
        ["p.LowerFirst", "p.First", "p.FirstBase", "p.Shared"]
    );
    let disjoint_flex = Type::new(
        db_ref,
        TypeKind::Flexible {
            lower: lower_first,
            upper: second,
        },
        Nullability::Unknown,
    );
    assert_eq!(
        key_strs(&collect_keys(db_ref, file, disjoint_flex)),
        [
            "p.LowerFirst",
            "p.First",
            "p.FirstBase",
            "p.Shared",
            "p.Second",
            "p.SecondBase"
        ]
    );

    // Captured unwraps via capture_upper_bound: direct, nested, TypeParam, Intersection, cyclic.
    let cap_first = captured(db_ref, box_tid, first, CaptureSite::Receiver);
    assert_eq!(
        key_strs(&collect_keys(db_ref, file, cap_first)),
        ["p.First", "p.FirstBase", "p.Shared"]
    );
    let nested_cap = captured(db_ref, box_tid, cap_first, CaptureSite::Argument(0));
    assert_eq!(
        key_strs(&collect_keys(db_ref, file, nested_cap)),
        ["p.First", "p.FirstBase", "p.Shared"]
    );
    let cap_tp = captured(db_ref, box_tid, t_param, CaptureSite::Expression(1));
    assert_eq!(
        key_strs(&collect_keys(db_ref, file, cap_tp)),
        ["p.First", "p.FirstBase", "p.Shared"]
    );
    let cap_inter = captured(db_ref, box_tid, ab, CaptureSite::Expression(2));
    assert_eq!(
        key_strs(&collect_keys(db_ref, file, cap_inter)),
        [
            "p.First",
            "p.FirstBase",
            "p.Shared",
            "p.Second",
            "p.SecondBase"
        ]
    );
    let self_placeholder = Type::capture_self_placeholder(db_ref, box_tid, 0);
    let cyclic_cap = captured(db_ref, box_tid, self_placeholder, CaptureSite::Receiver);
    assert!(collect_keys(db_ref, file, cyclic_cap).is_empty());

    // Error, Never, and InferVar produce no keys.
    let silent = [
        Type::new_error(db_ref),
        Type::new_never(db_ref, Nullability::NotNull),
        Type::null_type(db_ref),
        Type::java_null_type(db_ref),
        Type::new(
            db_ref,
            TypeKind::InferVar {
                id: InferVarId::new(1),
                flavour: InferVarFlavour::Invocation,
            },
            Nullability::NotNull,
        ),
        Type::new(
            db_ref,
            TypeKind::InferVar {
                id: InferVarId::new(2),
                flavour: InferVarFlavour::BuilderReceiver,
            },
            Nullability::Nullable,
        ),
    ];
    for ty in silent {
        assert!(
            collect_keys(db_ref, file, ty).is_empty(),
            "expected no keys for {ty:?}"
        );
    }
}

// ── Java collection and mapped classes ───────────────────────────────────────

#[test]
fn java_collections_and_mapped_types_emit_expected_kotlin_receiver_keys() {
    let (db, file) = single_kotlin_sealed("package p\n");
    let db_ref = db.db();

    let collection_cases: &[(&str, &[&str], &[&str])] = &[
        (
            "java.lang",
            &["Iterable"],
            &[
                "kotlin.collections.MutableIterable",
                "kotlin.collections.Iterable",
            ],
        ),
        (
            "java.util",
            &["Collection"],
            &[
                "kotlin.collections.MutableCollection",
                "kotlin.collections.Collection",
            ],
        ),
        (
            "java.util",
            &["List"],
            &["kotlin.collections.MutableList", "kotlin.collections.List"],
        ),
        (
            "java.util",
            &["Set"],
            &["kotlin.collections.MutableSet", "kotlin.collections.Set"],
        ),
        (
            "java.util",
            &["Map"],
            &["kotlin.collections.MutableMap", "kotlin.collections.Map"],
        ),
        (
            "java.util",
            &["Map", "Entry"],
            &[
                "kotlin.collections.MutableMap.MutableEntry",
                "kotlin.collections.Map.Entry",
            ],
        ),
        (
            "java.util",
            &["Iterator"],
            &[
                "kotlin.collections.MutableIterator",
                "kotlin.collections.Iterator",
            ],
        ),
        (
            "java.util",
            &["ListIterator"],
            &[
                "kotlin.collections.MutableListIterator",
                "kotlin.collections.ListIterator",
            ],
        ),
    ];
    for (pkg, segs, expected) in collection_cases {
        let keys = collect_keys(db_ref, file, synthetic_type(db_ref, pkg, segs));
        assert_eq!(key_strs(&keys), *expected, "{pkg}.{segs:?}");
    }

    let single_key_cases: &[(&str, &[&str], &str)] = &[
        ("java.lang", &["String"], "kotlin.String"),
        ("java.lang", &["CharSequence"], "kotlin.CharSequence"),
        ("java.lang", &["Comparable"], "kotlin.Comparable"),
        ("java.lang", &["Number"], "kotlin.Number"),
        ("java.lang", &["Throwable"], "kotlin.Throwable"),
        ("java.lang", &["Cloneable"], "kotlin.Cloneable"),
        ("java.lang", &["Enum"], "kotlin.Enum"),
        ("java.lang.annotation", &["Annotation"], "kotlin.Annotation"),
        ("java.lang", &["Boolean"], "kotlin.Boolean"),
        ("java.lang", &["Byte"], "kotlin.Byte"),
        ("java.lang", &["Short"], "kotlin.Short"),
        ("java.lang", &["Integer"], "kotlin.Int"),
        ("java.lang", &["Long"], "kotlin.Long"),
        ("java.lang", &["Float"], "kotlin.Float"),
        ("java.lang", &["Double"], "kotlin.Double"),
        ("java.lang", &["Character"], "kotlin.Char"),
        ("kotlin.jvm.functions", &["Function1"], "kotlin.Function1"),
        ("kotlin.jvm.functions", &["Function2"], "kotlin.Function2"),
    ];
    for (pkg, segs, expected) in single_key_cases {
        let keys = collect_keys(db_ref, file, synthetic_type(db_ref, pkg, segs));
        assert_eq!(key_strs(&keys), [*expected], "{pkg}.{segs:?}");
    }
}

#[test]
fn java_collection_subclass_inherits_both_mutable_and_read_only_ancestor_keys() {
    let mut db = TestDb::new();
    db.add_java("package java.lang;\npublic interface Iterable<T> {}\n");
    db.add_java("package java.util;\npublic interface Collection<E> extends Iterable<E> {}\n");
    db.add_java("package java.util;\npublic interface List<E> extends Collection<E> {}\n");
    let (kt_file, _) = db.add_kotlin("package p\nclass MyList : java.util.List<String>\n");
    db.seal_workspace();

    let db_ref = db.db();
    let my_list = class_id(db_ref, kt_file, "p", "MyList");
    let keys = collect_keys(
        db_ref,
        kt_file,
        applied(db_ref, my_list, Nullability::NotNull),
    );
    assert_eq!(
        key_strs(&keys),
        [
            "p.MyList",
            "kotlin.collections.MutableList",
            "kotlin.collections.List",
            "kotlin.collections.MutableCollection",
            "kotlin.collections.Collection",
            "kotlin.collections.MutableIterable",
            "kotlin.collections.Iterable",
        ]
    );
}
