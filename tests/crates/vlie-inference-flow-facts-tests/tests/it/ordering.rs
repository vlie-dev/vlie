// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The order of flow places, against lists of places written in that order.
//!
//! Each list has every pair of its places compared both ways. That gives all
//! a total order is: each place equals itself alone, two places compare in
//! opposite ways, and the order is transitive, as the positions in the list
//! are.

use std::cmp::Ordering;

use la_arena::{Idx, RawIdx};
use vlie_hir_queries::{FunctionLoc, ItemLoc, ParameterlessLambda, PropertyReceiver};
use vlie_inference_flow_facts::{NarrowTarget, cmp_narrow_target};
use vlie_salsa::{
    Annotated, BodyOwner, Db, DeclOrigin, FileId, FqName, InnerClass, InnerMember, InnerStep,
    SchemaLocation, TestDb, TypeId,
};

use crate::support::{binding, expr, local, member};

fn assert_ascending<'db>(db: &'db dyn Db, places: &[NarrowTarget<'db>]) {
    for (i, a) in places.iter().enumerate() {
        for (j, b) in places.iter().enumerate() {
            assert_eq!(
                cmp_narrow_target(db, a, b),
                i.cmp(&j),
                "place {i} against place {j}: {a:?} and {b:?}"
            );
        }
    }
}

/// Receivers of the given bodies, which compare as the bodies do.
fn assert_bodies_ascending<'db>(db: &'db dyn Db, bodies: &[FunctionLoc<'db>]) {
    let places: Vec<_> = bodies
        .iter()
        .map(|body| NarrowTarget::Receiver(PropertyReceiver::Extension(*body)))
        .collect();
    assert_ascending(db, &places);
}

/// Receivers of the given classes, which compare as the classes do.
fn assert_classes_ascending<'db>(db: &'db dyn Db, classes: &[TypeId<'db>]) {
    let places: Vec<_> = classes
        .iter()
        .map(|class| NarrowTarget::Receiver(PropertyReceiver::Dispatch(*class)))
        .collect();
    assert_ascending(db, &places);
}

fn item(top_level: u32, nesting: &[u32]) -> ItemLoc {
    ItemLoc {
        top_level,
        nesting: nesting.into(),
    }
}

fn body<'db>(
    db: &'db dyn Db,
    file: u32,
    item: Option<ItemLoc>,
    owner: BodyOwner,
    inner: &[InnerStep],
) -> FunctionLoc<'db> {
    let inner = (!inner.is_empty()).then(|| inner.into());
    FunctionLoc::new(db, FileId::new(file), item, owner, inner)
}

/// The member with the given number of the first class of the first file.
fn method(db: &dyn Db, index: u32) -> FunctionLoc<'_> {
    body(db, 0, Some(item(0, &[])), BodyOwner::Member(index), &[])
}

fn class<'db>(db: &'db dyn Db, package: &str, path: &[&str], origin: DeclOrigin) -> TypeId<'db> {
    TypeId::new(db, origin, FqName::from_segments(package, path))
}

fn step(class: InnerClass, member: InnerMember) -> InnerStep {
    InnerStep { class, member }
}

const METHOD: InnerMember = InnerMember::Method(0);
const FIRST: InnerStep = InnerStep {
    class: InnerClass::Anonymous(0),
    member: METHOD,
};

/// The owners of a body, in order.
const OWNERS: [BodyOwner; 13] = [
    BodyOwner::Script,
    BodyOwner::Member(0),
    BodyOwner::Member(1),
    BodyOwner::DefaultConstructor,
    BodyOwner::Annotations(Annotated::Member(0)),
    BodyOwner::Annotations(Annotated::Member(1)),
    BodyOwner::Annotations(Annotated::RecordComponents),
    BodyOwner::Annotations(Annotated::Package),
    BodyOwner::ClassInit,
    BodyOwner::Accessor {
        property: 0,
        setter: false,
    },
    BodyOwner::Accessor {
        property: 0,
        setter: true,
    },
    BodyOwner::Accessor {
        property: 1,
        setter: false,
    },
    BodyOwner::Accessor {
        property: 1,
        setter: true,
    },
];

/// Paths into the classes of a body, in order.
fn inner_paths() -> Vec<Vec<InnerStep>> {
    let members = [
        InnerMember::Method(0),
        InnerMember::Method(1),
        InnerMember::Field(0),
        InnerMember::Field(1),
        InnerMember::Initializer(0),
        InnerMember::Initializer(1),
        InnerMember::DefaultConstructor,
        InnerMember::ClassInit,
        InnerMember::Property(0),
        InnerMember::Property(1),
        InnerMember::Accessor {
            property: 0,
            setter: false,
        },
        InnerMember::Accessor {
            property: 0,
            setter: true,
        },
        InnerMember::Accessor {
            property: 1,
            setter: false,
        },
        InnerMember::Annotations,
    ];
    let mut paths = vec![Vec::new(), vec![FIRST], vec![FIRST, FIRST]];
    paths.push(vec![FIRST, step(InnerClass::Local(0), METHOD)]);
    paths.extend(
        members[1..]
            .iter()
            .map(|member| vec![step(InnerClass::Anonymous(0), *member)]),
    );
    paths.push(vec![step(InnerClass::Anonymous(1), METHOD)]);
    paths.push(vec![step(InnerClass::Local(0), METHOD)]);
    paths.push(vec![step(InnerClass::Local(1), METHOD)]);
    paths
}

#[test]
fn bodies_compare_by_file_then_item_then_owner_then_path() {
    let db = TestDb::default();
    let db = db.db();
    let script = BodyOwner::Script;
    let mut bodies = vec![
        body(db, 0, None, script, &[]),
        body(db, 0, None, BodyOwner::Annotations(Annotated::Package), &[]),
    ];
    for owner in OWNERS {
        bodies.push(body(db, 0, Some(item(0, &[])), owner, &[]));
        bodies.push(body(db, 0, Some(item(0, &[])), owner, &[FIRST]));
    }
    bodies.extend([
        body(db, 0, Some(item(0, &[0])), script, &[]),
        body(db, 0, Some(item(0, &[0, 0])), script, &[]),
        body(db, 0, Some(item(0, &[1])), script, &[]),
        body(db, 0, Some(item(1, &[])), script, &[]),
        body(db, 1, None, script, &[]),
        body(db, 1, Some(item(0, &[])), script, &[]),
    ]);
    assert_bodies_ascending(db, &bodies);
}

#[test]
fn inner_bodies_compare_step_by_step() {
    let db = TestDb::default();
    let db = db.db();
    let bodies: Vec<_> = inner_paths()
        .iter()
        .map(|path| body(db, 0, Some(item(0, &[])), BodyOwner::Member(0), path))
        .collect();
    assert_bodies_ascending(db, &bodies);
}

#[test]
fn classes_compare_by_package_then_path_then_origin() {
    let db = TestDb::default();
    let db = db.db();
    let source = |file| DeclOrigin::Source(FileId::new(file));
    assert_classes_ascending(
        db,
        &[
            class(db, "", &["A"], source(1)),
            class(db, "", &["A"], DeclOrigin::Error),
            class(db, "", &["A", "A"], source(0)),
            class(db, "", &["A", "B"], source(0)),
            class(db, "", &["B"], source(0)),
            class(db, "a", &["A"], source(0)),
            class(db, "a.b", &["A"], source(0)),
            class(db, "b", &["A"], source(0)),
        ],
    );
}

/// Origins of every kind in order. Each origin of a kind differs from the
/// first one of it in one field, and a field that counts first comes last.
fn origins() -> Vec<DeclOrigin> {
    let file = FileId::new;
    let mut origins = vec![
        DeclOrigin::Source(file(0)),
        DeclOrigin::Source(file(1)),
        DeclOrigin::Bytecode,
    ];
    /// The fields of an inner class, from the least one that counts.
    type Inner = (FileId, Option<u32>, &'static [u32], BodyOwner, bool, u32);
    let script = BodyOwner::Script;
    let inner: [Inner; 8] = [
        (file(0), None, &[], script, false, 0),
        (file(0), None, &[], script, false, 1),
        (file(0), None, &[], script, true, 0),
        (file(0), None, &[], BodyOwner::Member(0), false, 0),
        (file(0), None, &[0], script, false, 0),
        (file(0), Some(0), &[], script, false, 0),
        (file(0), Some(1), &[], script, false, 0),
        (file(1), None, &[], script, false, 0),
    ];
    let steps = |nested: bool| -> Box<[InnerStep]> {
        if nested {
            Box::new([FIRST])
        } else {
            Box::default()
        }
    };
    origins.extend(
        inner.map(
            |(file, top_level, nesting, owner, nested, anon_index)| DeclOrigin::Anonymous {
                file,
                top_level,
                nesting: nesting.into(),
                owner,
                inner: steps(nested),
                anon_index,
            },
        ),
    );
    origins.extend(
        inner.map(
            |(file, top_level, nesting, owner, nested, local_index)| DeclOrigin::Local {
                file,
                top_level,
                nesting: nesting.into(),
                owner,
                inner: steps(nested),
                local_index,
            },
        ),
    );
    let methods: [(FileId, u32, &[u32], u32); 5] = [
        (file(0), 0, &[], 0),
        (file(0), 0, &[], 1),
        (file(0), 0, &[0], 0),
        (file(0), 1, &[], 0),
        (file(1), 0, &[], 0),
    ];
    origins.extend(methods.map(|(file, top_level, nesting, member_index)| {
        DeclOrigin::MethodTypeParams {
            file,
            top_level,
            nesting: nesting.into(),
            member_index,
        }
    }));
    origins.extend([(0, "A", 0), (0, "A", 1), (0, "B", 0), (1, "A", 0)].map(
        |(jar_index, class_path, member_index)| DeclOrigin::BytecodeMethodTypeParams {
            jar_index,
            class_path: class_path.into(),
            member_index,
        },
    ));
    origins.extend(
        [
            (DeclOrigin::Source(file(0)), 0),
            (DeclOrigin::Source(file(0)), 1),
            (DeclOrigin::Source(file(1)), 0),
            (DeclOrigin::Bytecode, 0),
        ]
        .map(
            |(class_origin, member_index)| DeclOrigin::InnerMethodTypeParams {
                class_origin: Box::new(class_origin),
                member_index,
            },
        ),
    );
    let schema = |fields: Inner, columns: &[&str]| {
        let (file, top_level, nesting, owner, nested, call) = fields;
        DeclOrigin::Schema {
            location: SchemaLocation {
                file,
                top_level,
                nesting: nesting.into(),
                owner,
                inner: steps(nested),
                call,
            },
            columns: columns.iter().map(|name| (*name).into()).collect(),
        }
    };
    origins.push(schema(inner[0], &[]));
    origins.push(schema(inner[0], &["a"]));
    origins.push(schema(inner[0], &["a", "b"]));
    origins.push(schema(inner[0], &["b"]));
    origins.extend(inner[1..].iter().map(|fields| schema(*fields, &[])));
    origins.push(DeclOrigin::Error);
    origins
}

#[test]
fn origins_compare_by_kind_then_field_by_field() {
    let db = TestDb::default();
    let db = db.db();
    let classes: Vec<_> = origins()
        .into_iter()
        .map(|origin| class(db, "", &["A"], origin))
        .collect();
    assert_classes_ascending(db, &classes);
}

/// Receivers of every kind, in order.
fn receivers<'db>(db: &'db dyn Db) -> Vec<PropertyReceiver<'db>> {
    let a = class(db, "", &["A"], DeclOrigin::Bytecode);
    let b = class(db, "", &["B"], DeclOrigin::Bytecode);
    let lambda = |owner, scope| PropertyReceiver::Lambda {
        owner: method(db, owner),
        scope: Idx::from_raw(RawIdx::from_u32(scope)),
    };
    vec![
        PropertyReceiver::Dispatch(a),
        PropertyReceiver::Dispatch(b),
        PropertyReceiver::Classifier(a),
        PropertyReceiver::Classifier(b),
        PropertyReceiver::Extension(method(db, 0)),
        PropertyReceiver::Extension(method(db, 1)),
        lambda(0, 0),
        lambda(0, 1),
        lambda(1, 0),
    ]
}

/// Places of every kind without a path, in order.
fn roots<'db>(db: &'db dyn Db) -> Vec<NarrowTarget<'db>> {
    let captured = |owner, index| NarrowTarget::Captured {
        owner: method(db, owner),
        binding: binding(index),
    };
    let mut roots = vec![
        local(0),
        local(1),
        local(10),
        captured(0, 0),
        captured(0, 1),
        captured(1, 0),
        NarrowTarget::ImplicitIt(ParameterlessLambda::Own(expr(0))),
        NarrowTarget::ImplicitIt(ParameterlessLambda::Own(expr(1))),
        NarrowTarget::ImplicitIt(ParameterlessLambda::Enclosing),
    ];
    for receiver in receivers(db) {
        roots.extend(["a", "b"].map(|name| NarrowTarget::Property {
            receiver,
            name: name.into(),
        }));
    }
    roots.extend(receivers(db).into_iter().map(NarrowTarget::Receiver));
    roots
}

/// Places of every kind, in order.
fn places<'db>(db: &'db dyn Db) -> Vec<NarrowTarget<'db>> {
    let mut places = roots(db);
    for root in roots(db) {
        // A property of a receiver is a place without a path itself.
        if !matches!(root, NarrowTarget::Receiver(_)) {
            let a = member(&root, "a");
            places.extend([a.clone(), member(&a, "a"), member(&root, "b")]);
        }
    }
    places
}

#[test]
fn places_compare_by_path_or_none_then_kind_then_root_then_names() {
    let db = TestDb::default();
    let places = places(db.db());
    assert_ascending(db.db(), &places);
}

/// An interned class or body has a number that depends on what the session
/// met first. Published facts must not.
#[test]
fn sorting_gives_one_order_whatever_was_interned_first() {
    let sorted = |meet_in_reverse: bool| {
        let db = TestDb::default();
        let db = db.db();
        if meet_in_reverse {
            for index in (0..3).rev() {
                method(db, index);
            }
            class(db, "", &["B"], DeclOrigin::Bytecode);
            class(db, "", &["A"], DeclOrigin::Bytecode);
        }
        let expected = places(db);
        let mut shuffled = expected.clone();
        // A stride coprime to the length visits every place once.
        let stride = 37;
        assert_ne!(expected.len() % stride, 0);
        for (position, place) in shuffled.iter_mut().enumerate() {
            *place = expected[position * stride % expected.len()].clone();
        }
        assert_ne!(shuffled, expected);
        shuffled.sort_by(|a, b| cmp_narrow_target(db, a, b));
        assert!(
            shuffled == expected,
            "interned in reverse: {meet_in_reverse}"
        );
    };
    sorted(false);
    sorted(true);
}

#[test]
fn equal_places_built_apart_compare_equal() {
    let db = TestDb::default();
    let db = db.db();
    for (first, second) in places(db).iter().zip(&places(db)) {
        assert_eq!(cmp_narrow_target(db, first, second), Ordering::Equal);
    }
}
