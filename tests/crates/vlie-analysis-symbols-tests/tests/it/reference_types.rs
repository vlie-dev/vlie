// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_analysis_symbols::reference_types`:
//! `class_of`, `all_supertypes`, and `member_supertypes`.

use std::sync::Arc;

use vlie_analysis_symbols::reference_types::{all_supertypes, class_of, member_supertypes};
use vlie_declaration_index::{
    ClassViewKey, classpath_type_id, declared_nested_type_id, resolve_type_id,
};
use vlie_salsa::{ClasspathInput, Db, DeclOrigin, FqName, TestDb, TypeId};
use vlie_test_mocks::MemoryArchiveReader;
use vlie_type_model::{
    CaptureBounds, CaptureSite, InferVarFlavour, InferVarId, IntegerConstant, Nullability,
    PrimitiveType, Type, TypeArg, TypeKind,
};

use crate::support::{single_java_sealed, single_kotlin_sealed};

fn applied<'db>(db: &'db dyn Db, base: TypeId<'db>, nullability: Nullability) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::new([]),
            outer: None,
        },
        nullability,
    )
}

fn synthetic_tid<'db>(db: &'db dyn Db, pkg: &str, name: &str) -> TypeId<'db> {
    TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments(pkg, &[name]),
    )
}

// ---------------------------------------------------------------------------
// Migrated core invariants
// ---------------------------------------------------------------------------

#[test]
fn class_of_unwraps_flexible_types() {
    let (db, _) = single_java_sealed("class Foo {} class Bar {}");
    let foo = resolve_type_id(db.db(), "", "Foo").expect("Foo");
    let bar = resolve_type_id(db.db(), "", "Bar").expect("Bar");

    let lower = applied(db.db(), foo, Nullability::NotNull);
    let upper = applied(db.db(), bar, Nullability::Nullable);
    let flexible = Type::new(
        db.db(),
        TypeKind::Flexible { lower, upper },
        Nullability::NotNull,
    );
    assert_eq!(class_of(db.db(), flexible), Some(foo));

    // Nested Flexible around Array around Flexible still resolves through lower bounds.
    let arr_of_flex = Type::new(db.db(), TypeKind::Array(flexible), Nullability::Unknown);
    let outer_flex = Type::new(
        db.db(),
        TypeKind::Flexible {
            lower: arr_of_flex,
            upper,
        },
        Nullability::NotNull,
    );
    assert_eq!(class_of(db.db(), outer_flex), Some(foo));
}

#[test]
fn closure_visits_supertypes_breadth_first_and_handles_cycles() {
    // 1. Breadth-first diamond ordering with deduplication:
    //    Leaf -> MidA, MidB
    //    MidA -> TopA, Shared
    //    MidB -> Shared, TopB
    //    Shared -> Root
    let diamond_src = r#"
interface Root {}
interface Shared extends Root {}
class TopA {}
interface TopB {}
class MidA extends TopA implements Shared {}
interface MidB extends Shared, TopB {}
class Leaf extends MidA implements MidB {}
"#;
    let (db, sf) = single_java_sealed(diamond_src);
    let view = ClassViewKey::of_file(db.db(), sf.file_id(db.db()));
    let id = |name: &str| resolve_type_id(db.db(), "", name).expect(name);

    let supers = all_supertypes(db.db(), view, id("Leaf"));
    assert_eq!(
        supers,
        vec![
            id("MidA"),
            id("MidB"),
            id("TopA"),
            id("Shared"),
            id("TopB"),
            id("Root"),
        ],
        "supertypes must be visited breadth-first without duplicates"
    );

    // 2. Direct self-cycle and indirect 2-cycle / 3-cycle terminate cleanly.
    let cycle_src = r#"
class SelfLoop extends SelfLoop {}
class Ping extends Pong {}
class Pong extends Ping {}
interface CycA extends CycB {}
interface CycB extends CycC {}
interface CycC extends CycA {}
"#;
    let (cycle_db, cycle_sf) = single_java_sealed(cycle_src);
    let cycle_view = ClassViewKey::of_file(cycle_db.db(), cycle_sf.file_id(cycle_db.db()));
    let cid = |name: &str| resolve_type_id(cycle_db.db(), "", name).expect(name);

    assert_eq!(
        all_supertypes(cycle_db.db(), cycle_view, cid("SelfLoop")),
        vec![cid("SelfLoop")]
    );
    assert_eq!(
        all_supertypes(cycle_db.db(), cycle_view, cid("Ping")),
        vec![cid("Pong"), cid("Ping")]
    );
    assert_eq!(
        all_supertypes(cycle_db.db(), cycle_view, cid("CycA")),
        vec![cid("CycB"), cid("CycC"), cid("CycA")]
    );
}

// ---------------------------------------------------------------------------
// class_of exhaustive coverage
// ---------------------------------------------------------------------------

#[test]
fn class_of_handles_applied_arrays_and_captures() {
    let (db, _) = single_java_sealed("class Outer<T> { class Inner<U> {} } class Elem {}");
    let outer = resolve_type_id(db.db(), "", "Outer").expect("Outer");
    let inner = declared_nested_type_id(db.db(), outer, "Inner").expect("Outer.Inner");
    let elem = resolve_type_id(db.db(), "", "Elem").expect("Elem");

    let elem_ty = applied(db.db(), elem, Nullability::NotNull);

    // Applied with type arguments, enclosing outer type, and every nullability.
    for nullability in [
        Nullability::NotNull,
        Nullability::Nullable,
        Nullability::Unknown,
    ] {
        let outer_ty = Type::new(
            db.db(),
            TypeKind::Applied {
                base: outer,
                args: Box::from([TypeArg::Invariant(elem_ty)]),
                outer: None,
            },
            nullability,
        );
        let inner_ty = Type::new(
            db.db(),
            TypeKind::Applied {
                base: inner,
                args: Box::from([TypeArg::Covariant(elem_ty)]),
                outer: Some(outer_ty),
            },
            nullability,
        );
        assert_eq!(class_of(db.db(), outer_ty), Some(outer));
        assert_eq!(class_of(db.db(), inner_ty), Some(inner));
    }

    // Single and multi-dimensional reference arrays unwrap to the element class.
    let arr1 = Type::new(db.db(), TypeKind::Array(elem_ty), Nullability::NotNull);
    let arr2 = Type::new(db.db(), TypeKind::Array(arr1), Nullability::Nullable);
    let arr3 = Type::new(db.db(), TypeKind::Array(arr2), Nullability::Unknown);
    assert_eq!(class_of(db.db(), arr1), Some(elem));
    assert_eq!(class_of(db.db(), arr2), Some(elem));
    assert_eq!(class_of(db.db(), arr3), Some(elem));

    // Primitive array has no class.
    let int_arr = Type::new(
        db.db(),
        TypeKind::Array(Type::new_primitive(db.db(), PrimitiveType::Int)),
        Nullability::NotNull,
    );
    assert_eq!(class_of(db.db(), int_arr), None);

    // Captured variable unwraps through its upper bound (including nested captures and arrays).
    let cap_direct = Type::new(
        db.db(),
        TypeKind::Captured {
            owner: outer,
            index: 0,
            upper: elem_ty,
            lower: None,
            site: CaptureSite::Expression(1),
            siblings: Box::new([]),
        },
        Nullability::NotNull,
    );
    assert_eq!(class_of(db.db(), cap_direct), Some(elem));

    let cap_chained = Type::new(
        db.db(),
        TypeKind::Captured {
            owner: outer,
            index: 0,
            upper: cap_direct,
            lower: None,
            site: CaptureSite::Expression(2),
            siblings: Box::new([]),
        },
        Nullability::NotNull,
    );
    assert_eq!(class_of(db.db(), cap_chained), Some(elem));

    let cap_over_array = Type::new(
        db.db(),
        TypeKind::Captured {
            owner: outer,
            index: 0,
            upper: arr2,
            lower: None,
            site: CaptureSite::Receiver,
            siblings: Box::new([]),
        },
        Nullability::Unknown,
    );
    assert_eq!(class_of(db.db(), cap_over_array), Some(elem));

    // Array of capture unwraps array then capture upper bound.
    let arr_of_cap = Type::new(db.db(), TypeKind::Array(cap_direct), Nullability::NotNull);
    assert_eq!(class_of(db.db(), arr_of_cap), Some(elem));
}

#[test]
fn class_of_returns_none_for_cyclic_captures_and_all_non_class_type_kinds() {
    let db = TestDb::new();
    let owner = synthetic_tid(db.db(), "p", "Owner");
    let foo = synthetic_tid(db.db(), "p", "Foo");
    let bar = synthetic_tid(db.db(), "p", "Bar");
    let foo_ty = applied(db.db(), foo, Nullability::NotNull);
    let bar_ty = applied(db.db(), bar, Nullability::NotNull);

    // Every primitive returns None.
    for prim in PrimitiveType::ALL {
        assert_eq!(class_of(db.db(), Type::new_primitive(db.db(), prim)), None);
    }

    // Unit, Never (all nullabilities), Error, IntegerLiteral.
    assert_eq!(class_of(db.db(), Type::new_unit(db.db())), None);
    assert_eq!(
        class_of(db.db(), Type::new_never(db.db(), Nullability::NotNull)),
        None
    );
    assert_eq!(class_of(db.db(), Type::null_type(db.db())), None);
    assert_eq!(class_of(db.db(), Type::java_null_type(db.db())), None);
    assert_eq!(class_of(db.db(), Type::new_error(db.db())), None);
    assert_eq!(
        class_of(
            db.db(),
            Type::new(
                db.db(),
                TypeKind::IntegerLiteral(IntegerConstant {
                    value: Some(42),
                    unsigned: false,
                }),
                Nullability::NotNull,
            )
        ),
        None
    );

    // Function, Intersection, TypeParam, InferVar (both flavours).
    let func_ty = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::from([foo_ty]),
            ret: bar_ty,
            suspend: false,
        },
        Nullability::NotNull,
    );
    assert_eq!(class_of(db.db(), func_ty), None);

    let intersection = Type::new(
        db.db(),
        TypeKind::Intersection(Box::from([foo_ty, bar_ty])),
        Nullability::NotNull,
    );
    assert_eq!(class_of(db.db(), intersection), None);

    let type_param = Type::new(
        db.db(),
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    assert_eq!(class_of(db.db(), type_param), None);

    for flavour in [
        InferVarFlavour::Invocation,
        InferVarFlavour::BuilderReceiver,
    ] {
        let infer_var = Type::new(
            db.db(),
            TypeKind::InferVar {
                id: InferVarId::new(7),
                flavour,
            },
            Nullability::NotNull,
        );
        assert_eq!(class_of(db.db(), infer_var), None);
    }

    // Direct self-cyclic capture (capture_upper_bound turns it into Error -> None).
    let self_placeholder = Type::capture_self_placeholder(db.db(), owner, 0);
    let self_cap = Type::new(
        db.db(),
        TypeKind::Captured {
            owner,
            index: 0,
            upper: self_placeholder,
            lower: None,
            site: CaptureSite::Expression(9),
            siblings: Box::new([]),
        },
        Nullability::NotNull,
    );
    assert_eq!(class_of(db.db(), self_cap), None);

    // Mutually cyclic capture group (`<A extends B, B extends A>`) also settles to Error -> None.
    let ph0 = Type::capture_self_placeholder(db.db(), owner, 0);
    let ph1 = Type::capture_self_placeholder(db.db(), owner, 1);
    let group = Type::capture_group(
        db.db(),
        owner,
        CaptureSite::Expression(10),
        &[
            CaptureBounds {
                index: 0,
                upper: ph1,
                lower: None,
            },
            CaptureBounds {
                index: 1,
                upper: ph0,
                lower: None,
            },
        ],
        Nullability::NotNull,
    );
    assert_eq!(group.len(), 2);
    assert_eq!(class_of(db.db(), group[0]), None);
    assert_eq!(class_of(db.db(), group[1]), None);
}

// ---------------------------------------------------------------------------
// all_supertypes across Java, Kotlin, and incremental edits
// ---------------------------------------------------------------------------

#[test]
fn all_supertypes_walks_deep_java_chains_and_skips_unresolved_clauses() {
    let source = r#"
class C6 {}
class C5 extends C6 {}
class C4 extends C5 {}
class C3 extends C4 {}
class C2 extends C3 {}
class C1 extends C2 {}
class C0 extends C1 {}
class Orphan extends DoesNotExist implements AlsoMissing {}
"#;
    let (db, sf) = single_java_sealed(source);
    let view = ClassViewKey::of_file(db.db(), sf.file_id(db.db()));
    let id = |name: &str| resolve_type_id(db.db(), "", name).expect(name);

    assert_eq!(
        all_supertypes(db.db(), view, id("C0")),
        vec![id("C1"), id("C2"), id("C3"), id("C4"), id("C5"), id("C6")]
    );
    assert!(all_supertypes(db.db(), view, id("C6")).is_empty());
    assert!(all_supertypes(db.db(), view, id("Orphan")).is_empty());
}

#[test]
fn all_supertypes_walks_kotlin_classes_interfaces_objects_sealed_and_data_hierarchies() {
    let source = r#"
interface GrandIface
interface SubIface : GrandIface
open class Base : GrandIface
class Child : Base(), SubIface
object Singleton : Base(), SubIface

sealed class Expr : GrandIface
data class Lit(val value: Int) : Expr()
class Add(val left: Expr, val right: Expr) : Expr()

interface CycLeft : CycRight
interface CycRight : CycLeft
"#;
    let (db, sf) = single_kotlin_sealed(source);
    let view = ClassViewKey::of_file(db.db(), sf.file_id(db.db()));
    let id = |name: &str| resolve_type_id(db.db(), "", name).expect(name);
    let any =
        vlie_declaration_index::kotlin_builtin_type_id(db.db(), "Any").expect("kotlin.Any builtin");

    // Interfaces do not have implicit kotlin.Any.
    assert_eq!(
        all_supertypes(db.db(), view, id("SubIface")),
        vec![id("GrandIface")]
    );
    assert!(all_supertypes(db.db(), view, id("GrandIface")).is_empty());

    // Child -> Base, SubIface -> kotlin.Any (implicit on Base), GrandIface.
    assert_eq!(
        all_supertypes(db.db(), view, id("Child")),
        vec![id("Base"), id("SubIface"), any, id("GrandIface")]
    );

    // Object declaration follows the same supertype closure.
    assert_eq!(
        all_supertypes(db.db(), view, id("Singleton")),
        vec![id("Base"), id("SubIface"), any, id("GrandIface")]
    );

    // Sealed + data class hierarchy.
    assert_eq!(
        all_supertypes(db.db(), view, id("Lit")),
        vec![id("Expr"), any, id("GrandIface")]
    );
    assert_eq!(
        all_supertypes(db.db(), view, id("Add")),
        vec![id("Expr"), any, id("GrandIface")]
    );

    // Cyclic Kotlin interfaces terminate without repeating.
    assert_eq!(
        all_supertypes(db.db(), view, id("CycLeft")),
        vec![id("CycRight"), id("CycLeft")]
    );
}

#[test]
fn all_supertypes_updates_after_incremental_extends_clause_edit() {
    let before = "class BaseA {} class BaseB {} class Sub extends BaseA {}";
    let (mut db, sf) = single_java_sealed(before);
    {
        let view = ClassViewKey::of_file(db.db(), sf.file_id(db.db()));
        let sub_before = resolve_type_id(db.db(), "", "Sub").expect("Sub");
        let base_a = resolve_type_id(db.db(), "", "BaseA").expect("BaseA");
        assert_eq!(all_supertypes(db.db(), view, sub_before), vec![base_a]);
    }

    let after = "class BaseA {} class BaseB {} class Sub extends BaseB {}";
    db.set_file_text(sf, after);

    let view = ClassViewKey::of_file(db.db(), sf.file_id(db.db()));
    let sub_after = resolve_type_id(db.db(), "", "Sub").expect("Sub");
    let base_b = resolve_type_id(db.db(), "", "BaseB").expect("BaseB");
    assert_eq!(all_supertypes(db.db(), view, sub_after), vec![base_b]);
}

// ---------------------------------------------------------------------------
// member_supertypes: Java view vs Kotlin view, mapped types, nested & cycles
// ---------------------------------------------------------------------------

#[test]
fn member_supertypes_includes_mapped_kotlin_sides_only_in_kotlin_view() {
    let mut db = TestDb::new();
    let _ = db.add_java("package java.util; public interface Collection {}");
    let _ = db.add_java("package java.util; public interface List extends Collection {}");
    let _ = db.add_java("package java.lang; public class Object {}");
    let _ = db.add_kotlin("package kotlin; open class Any");
    let _ = db.add_kotlin("package kotlin.collections; interface MutableCollection");
    let _ = db.add_kotlin("package kotlin.collections; interface MutableList : MutableCollection");
    let (_, app_java) =
        db.add_java("package app; import java.util.List; public class MyList implements List {}");
    let (_, app_kt) = db.add_kotlin("package app; class KotlinReader");
    db.seal_workspace();

    let java_view = ClassViewKey::of_file(db.db(), app_java);
    let kt_view = ClassViewKey::of_file(db.db(), app_kt);

    let my_list = resolve_type_id(db.db(), "app", "MyList").expect("MyList");
    let j_list = resolve_type_id(db.db(), "java.util", "List").expect("java.util.List");
    let j_col = resolve_type_id(db.db(), "java.util", "Collection").expect("java.util.Collection");
    let j_obj = resolve_type_id(db.db(), "java.lang", "Object").expect("java.lang.Object");
    let k_list = resolve_type_id(db.db(), "kotlin.collections", "MutableList")
        .expect("kotlin.collections.MutableList");
    let k_col = resolve_type_id(db.db(), "kotlin.collections", "MutableCollection")
        .expect("kotlin.collections.MutableCollection");
    let k_any = resolve_type_id(db.db(), "kotlin", "Any").expect("kotlin.Any");

    // Java view (`SourceView::Jvm`) never adds Kotlin mapped sides.
    let java_members = member_supertypes(db.db(), java_view, my_list);
    assert!(java_members.contains(&j_list));
    assert!(java_members.contains(&j_col));
    assert!(java_members.contains(&j_obj));
    assert!(!java_members.contains(&k_list));
    assert!(!java_members.contains(&k_col));
    assert_eq!(java_members, all_supertypes(db.db(), java_view, my_list));

    // Kotlin view (`SourceView::Declared`):
    // - `all_supertypes` walks only declared clauses (no Kotlin mapped sides).
    let kt_all = all_supertypes(db.db(), kt_view, my_list);
    assert!(kt_all.contains(&j_list));
    assert!(kt_all.contains(&j_col));
    assert!(!kt_all.contains(&k_list));
    assert!(!kt_all.contains(&k_col));

    // - `member_supertypes` adds mapped Kotlin classes (`MutableList`, `MutableCollection`)
    //   and deduplicates them.
    let kt_members = member_supertypes(db.db(), kt_view, my_list);
    assert!(kt_members.contains(&j_list));
    assert!(kt_members.contains(&j_col));
    assert!(kt_members.contains(&k_list));
    assert!(kt_members.contains(&k_col));
    // `java.lang.Object` explicitly has no `kotlin_side` mapping to `kotlin.Any`.
    assert!(!kt_members.contains(&k_any));
    assert_eq!(
        kt_members.iter().filter(|&&t| t == k_col).count(),
        1,
        "MutableCollection reached via both Collection and MutableList must appear once"
    );

    // Direct call on `java.util.Collection` from Java view vs Kotlin view.
    assert!(!member_supertypes(db.db(), java_view, j_col).contains(&k_col));
    assert!(member_supertypes(db.db(), kt_view, j_col).contains(&k_col));
}

#[test]
fn member_supertypes_handles_nested_mapped_type_and_cycles() {
    let mut db = TestDb::new();
    let _ = db.add_java("package java.util; public interface Map { interface Entry {} }");
    let _ = db
        .add_kotlin("package kotlin.collections; interface MutableMap { interface MutableEntry }");
    let (_, entry_java) = db.add_java(
        "package app; import java.util.Map; public class MyEntry implements Map.Entry {}",
    );
    // Cyclic Java interface hierarchy that also maps to a Kotlin type.
    let _ = db.add_java("package java.util; public interface Set extends CyclicSub {}");
    let _ = db.add_java("package java.util; public interface CyclicSub extends Set {}");
    let _ = db.add_kotlin("package kotlin.collections; interface MutableSet");
    let (_, kt_reader) = db.add_kotlin("package app; class Reader");
    db.seal_workspace();

    let kt_view = ClassViewKey::of_file(db.db(), kt_reader);
    let java_view = ClassViewKey::of_file(db.db(), entry_java);

    let my_entry = resolve_type_id(db.db(), "app", "MyEntry").expect("MyEntry");
    let k_map = resolve_type_id(db.db(), "kotlin.collections", "MutableMap").expect("MutableMap");
    let k_entry =
        declared_nested_type_id(db.db(), k_map, "MutableEntry").expect("MutableMap.MutableEntry");

    assert!(member_supertypes(db.db(), kt_view, my_entry).contains(&k_entry));
    assert!(!member_supertypes(db.db(), java_view, my_entry).contains(&k_entry));

    // Cyclic Java hierarchy with mapped Kotlin side terminates and deduplicates.
    let j_set = resolve_type_id(db.db(), "java.util", "Set").expect("java.util.Set");
    let j_sub = resolve_type_id(db.db(), "java.util", "CyclicSub").expect("java.util.CyclicSub");
    let k_set = resolve_type_id(db.db(), "kotlin.collections", "MutableSet").expect("MutableSet");

    let supers = member_supertypes(db.db(), kt_view, j_set);
    assert!(supers.contains(&j_sub));
    assert!(supers.contains(&j_set));
    assert!(supers.contains(&k_set));
    assert_eq!(supers.iter().filter(|&&t| t == k_set).count(), 1);
    assert_eq!(supers.iter().filter(|&&t| t == j_set).count(), 1);
}

/// Builds a minimal Java 17 (major version 61) `.class` file declaring
/// `internal_name`, its optional superclass, and its implemented/extended interfaces.
fn synthetic_class_bytes(
    internal_name: &str,
    super_name: Option<&str>,
    interfaces: &[&str],
    is_interface: bool,
) -> Vec<u8> {
    let mut pool: Vec<Vec<u8>> = Vec::new();
    let mut add_class = |name: &str| -> u16 {
        let mut utf8 = vec![1u8];
        utf8.extend(
            u16::try_from(name.len())
                .expect("utf8 len fits")
                .to_be_bytes(),
        );
        utf8.extend_from_slice(name.as_bytes());
        pool.push(utf8);
        let utf8_idx = u16::try_from(pool.len()).expect("cp idx fits");

        let mut cls = vec![7u8];
        cls.extend(utf8_idx.to_be_bytes());
        pool.push(cls);
        u16::try_from(pool.len()).expect("cp idx fits")
    };

    let this_idx = add_class(internal_name);
    let super_idx = super_name.map_or(0, &mut add_class);
    let iface_indices: Vec<u16> = interfaces.iter().map(|iface| add_class(iface)).collect();

    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 61];
    out.extend(
        u16::try_from(pool.len() + 1)
            .expect("pool fits")
            .to_be_bytes(),
    );
    for entry in &pool {
        out.extend_from_slice(entry);
    }
    let access_flags: u16 = if is_interface { 0x0601 } else { 0x0021 };
    out.extend(access_flags.to_be_bytes());
    out.extend(this_idx.to_be_bytes());
    out.extend(super_idx.to_be_bytes());
    out.extend(
        u16::try_from(iface_indices.len())
            .expect("ifaces fit")
            .to_be_bytes(),
    );
    for idx in iface_indices {
        out.extend(idx.to_be_bytes());
    }
    // fields_count = 0, methods_count = 0, attributes_count = 0
    out.extend([0, 0, 0, 0, 0, 0]);
    out
}

#[test]
fn all_supertypes_walks_arraylist_hierarchy_breadth_first() {
    let classes = [
        (
            "java/lang/Object.class",
            synthetic_class_bytes("java/lang/Object", None, &[], false),
        ),
        (
            "java/lang/Cloneable.class",
            synthetic_class_bytes("java/lang/Cloneable", Some("java/lang/Object"), &[], true),
        ),
        (
            "java/io/Serializable.class",
            synthetic_class_bytes("java/io/Serializable", Some("java/lang/Object"), &[], true),
        ),
        (
            "java/util/RandomAccess.class",
            synthetic_class_bytes(
                "java/util/RandomAccess",
                Some("java/lang/Object"),
                &[],
                true,
            ),
        ),
        (
            "java/lang/Iterable.class",
            synthetic_class_bytes("java/lang/Iterable", Some("java/lang/Object"), &[], true),
        ),
        (
            "java/util/Collection.class",
            synthetic_class_bytes(
                "java/util/Collection",
                Some("java/lang/Object"),
                &["java/lang/Iterable"],
                true,
            ),
        ),
        (
            "java/util/List.class",
            synthetic_class_bytes(
                "java/util/List",
                Some("java/lang/Object"),
                &["java/util/Collection"],
                true,
            ),
        ),
        (
            "java/util/AbstractCollection.class",
            synthetic_class_bytes(
                "java/util/AbstractCollection",
                Some("java/lang/Object"),
                &["java/util/Collection"],
                false,
            ),
        ),
        (
            "java/util/AbstractList.class",
            synthetic_class_bytes(
                "java/util/AbstractList",
                Some("java/util/AbstractCollection"),
                &["java/util/List"],
                false,
            ),
        ),
        (
            "java/util/ArrayList.class",
            synthetic_class_bytes(
                "java/util/ArrayList",
                Some("java/util/AbstractList"),
                &[
                    "java/util/List",
                    "java/util/RandomAccess",
                    "java/lang/Cloneable",
                    "java/io/Serializable",
                ],
                false,
            ),
        ),
    ];
    let entries: Vec<(&str, &[u8])> = classes
        .iter()
        .map(|(name, bytes)| (*name, bytes.as_slice()))
        .collect();

    let archives = MemoryArchiveReader::new();
    let jar_entry = archives.add_entries("memory://jdk-collections.jar", &entries);

    let mut db = TestDb::new();
    let (_, sf_id) = db.add_java("class Probe {}");
    db.db_mut().set_archive_reader(Arc::new(archives));
    let cp = ClasspathInput::new(db.db(), Arc::from([jar_entry]));
    db.db_mut().set_classpath(cp);
    db.seal_workspace();

    let view = ClassViewKey::of_file(db.db(), sf_id);
    let array_list =
        classpath_type_id(db.db(), "java.util", "ArrayList").expect("java.util.ArrayList");
    assert_eq!(
        resolve_type_id(db.db(), "java.util", "ArrayList"),
        Some(array_list)
    );
    assert_eq!(
        array_list.origin_ref(db.db()),
        &DeclOrigin::Bytecode,
        "ArrayList must come from bytecode classpath, not source"
    );

    let abstract_list =
        classpath_type_id(db.db(), "java.util", "AbstractList").expect("java.util.AbstractList");
    let abstract_col = classpath_type_id(db.db(), "java.util", "AbstractCollection")
        .expect("java.util.AbstractCollection");
    let list = classpath_type_id(db.db(), "java.util", "List").expect("java.util.List");
    let random_access =
        classpath_type_id(db.db(), "java.util", "RandomAccess").expect("java.util.RandomAccess");
    let cloneable =
        classpath_type_id(db.db(), "java.lang", "Cloneable").expect("java.lang.Cloneable");
    let serializable =
        classpath_type_id(db.db(), "java.io", "Serializable").expect("java.io.Serializable");
    let collection =
        classpath_type_id(db.db(), "java.util", "Collection").expect("java.util.Collection");
    let iterable = classpath_type_id(db.db(), "java.lang", "Iterable").expect("java.lang.Iterable");
    let object = classpath_type_id(db.db(), "java.lang", "Object").expect("java.lang.Object");

    let supers = all_supertypes(db.db(), view, array_list);
    assert!(!supers.contains(&array_list));
    for expected in [
        abstract_list,
        list,
        random_access,
        cloneable,
        serializable,
        abstract_col,
        collection,
        iterable,
        object,
    ] {
        assert_eq!(
            expected.origin_ref(db.db()),
            &DeclOrigin::Bytecode,
            "supertype {} must be bytecode",
            expected.fqn(db.db()).display()
        );
        assert_eq!(
            supers.iter().filter(|&&t| t == expected).count(),
            1,
            "expected {} once in supertypes",
            expected.fqn(db.db()).display()
        );
    }

    let pos = |tid: TypeId<'_>| {
        supers
            .iter()
            .position(|&t| t == tid)
            .unwrap_or_else(|| panic!("missing supertype {}", tid.fqn(db.db()).display()))
    };

    // Breadth-first order: direct superclass/interfaces precede deeper ancestors.
    assert!(pos(abstract_list) < pos(abstract_col));
    assert!(pos(list) < pos(collection));
    assert!(pos(random_access) < pos(collection));
    assert!(pos(cloneable) < pos(collection));
    assert!(pos(serializable) < pos(collection));
    assert!(pos(collection) < pos(iterable));
    assert!(pos(abstract_col) < pos(object));
}
