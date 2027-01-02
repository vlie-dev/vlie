// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin DataFrame schema property tests.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::MemberId;
use vlie_inference_dataframe_kotlin::schema_properties;
use vlie_salsa::{BodyOwner, Db, DeclOrigin, FqName, SchemaLocation, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

const DATAFRAME_PACKAGE: &str = "org.jetbrains.kotlinx.dataframe";

#[test]
fn generated_schema_property_types_follow_inherited_receiver_arguments() {
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_kotlin(
        "package org.jetbrains.kotlinx.dataframe\n\
         interface DataColumn<out T>\n\
         interface ColumnsScope<out S>\n\
         interface ColumnsContainer<out S> : ColumnsScope<S>\n\
         interface DataFrame<out S> : ColumnsContainer<S>\n\
         interface DataRow<out S>\n\
         class Value\n\
         class Label\n",
    );
    let (_, java_file) = fixture.add_java("class Read {} ");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file);
    let class = |name| {
        vlie_declaration_index::resolve_type_id_from(db, file, DATAFRAME_PACKAGE, name)
            .expect("the source declaration")
    };
    fn applied<'db>(
        db: &'db dyn Db,
        base: TypeId<'db>,
        args: Box<[TypeArg<'db>]>,
        nullable: Nullability,
    ) -> Type<'db> {
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args,
                outer: None,
            },
            nullable,
        )
    }
    let defined = |base| applied(db, base, Box::new([]), Nullability::NotNull);
    let value = defined(class("Value"));
    let label = applied(db, class("Label"), Box::new([]), Nullability::Nullable);
    let schema_id = TypeId::new(
        db,
        DeclOrigin::Schema {
            location: SchemaLocation {
                file,
                top_level: Some(0),
                nesting: Box::default(),
                owner: BodyOwner::Member(0),
                inner: Box::default(),
                call: 0,
            },
            columns: Arc::from(["value".into(), "label".into()]),
        },
        FqName::from_segments("", &["<schema>"]),
    );
    let schema = applied(
        db,
        schema_id,
        Box::new([TypeArg::Invariant(value), TypeArg::Invariant(label)]),
        Nullability::NotNull,
    );
    let projection = |name| {
        schema_properties(
            db,
            view,
            applied(
                db,
                class(name),
                Box::new([TypeArg::Invariant(schema)]),
                Nullability::NotNull,
            ),
        )
    };
    let scalar = projection("DataRow");
    assert_eq!(
        scalar,
        [
            (MemberId::new(schema_id, 0), SmolStr::new("value"), value),
            (MemberId::new(schema_id, 2), SmolStr::new("label"), label),
        ]
    );
    let column = |element| {
        applied(
            db,
            class("DataColumn"),
            Box::new([TypeArg::Invariant(element)]),
            Nullability::NotNull,
        )
    };
    let properties = [
        (
            MemberId::new(schema_id, 1),
            SmolStr::new("value"),
            column(value),
        ),
        (
            MemberId::new(schema_id, 3),
            SmolStr::new("label"),
            column(label),
        ),
    ];
    assert_eq!(projection("ColumnsScope"), properties);
    assert_eq!(projection("ColumnsContainer"), properties);
    assert_eq!(projection("DataFrame"), properties);
    assert!(
        schema_properties(
            db,
            view,
            applied(
                db,
                class("DataFrame"),
                Box::new([TypeArg::Invariant(schema)]),
                Nullability::Nullable
            )
        )
        .is_empty()
    );
    assert!(
        schema_properties(
            db,
            view,
            applied(
                db,
                class("DataFrame"),
                Box::new([TypeArg::Invariant(value)]),
                Nullability::NotNull
            )
        )
        .is_empty()
    );
    let row = applied(
        db,
        class("DataRow"),
        Box::new([TypeArg::Covariant(schema)]),
        Nullability::NotNull,
    );
    assert_eq!(schema_properties(db, view, row), scalar);
    assert!(schema_properties(db, ClassViewKey::of_file(db, java_file), row).is_empty());
    let scope = applied(
        db,
        class("ColumnsScope"),
        Box::new([TypeArg::Invariant(schema)]),
        Nullability::NotNull,
    );
    let flexible = Type::new(
        db,
        TypeKind::Flexible {
            lower: row,
            upper: row.or_null(db),
        },
        Nullability::Unknown,
    );
    assert_eq!(schema_properties(db, view, flexible), scalar);
    let intersection = Type::new(
        db,
        TypeKind::Intersection(Box::new([row, scope])),
        Nullability::NotNull,
    );
    let mut both = scalar.clone();
    both.extend(properties);
    assert_eq!(schema_properties(db, view, intersection), both);
    let partial = applied(
        db,
        schema_id,
        Box::new([TypeArg::Star, TypeArg::Invariant(label)]),
        Nullability::NotNull,
    );
    let partial_row = applied(
        db,
        class("DataRow"),
        Box::new([TypeArg::Invariant(partial)]),
        Nullability::NotNull,
    );
    assert_eq!(
        schema_properties(db, view, partial_row),
        [(MemberId::new(schema_id, 2), SmolStr::new("label"), label)]
    );
    let unknown_row = applied(
        db,
        class("DataRow"),
        Box::new([TypeArg::Star]),
        Nullability::NotNull,
    );
    assert!(schema_properties(db, view, unknown_row).is_empty());
}

#[test]
fn nullable_row_yields_no_non_safe_call_schema_properties() {
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_kotlin(
        "package org.jetbrains.kotlinx.dataframe\n\
         interface DataRow<out S>\n\
         class Value\n",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file);
    let data_row =
        vlie_declaration_index::resolve_type_id_from(db, file, DATAFRAME_PACKAGE, "DataRow")
            .expect("DataRow");
    let value_id =
        vlie_declaration_index::resolve_type_id_from(db, file, DATAFRAME_PACKAGE, "Value")
            .expect("Value");
    let value = Type::new(
        db,
        TypeKind::Applied {
            base: value_id,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let schema_id = TypeId::new(
        db,
        DeclOrigin::Schema {
            location: SchemaLocation {
                file,
                top_level: Some(0),
                nesting: Box::default(),
                owner: BodyOwner::Member(0),
                inner: Box::default(),
                call: 0,
            },
            columns: Arc::from(["value".into()]),
        },
        FqName::from_segments("", &["<schema>"]),
    );
    let schema = Type::new(
        db,
        TypeKind::Applied {
            base: schema_id,
            args: Box::new([TypeArg::Invariant(value)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let nullable_row = Type::new(
        db,
        TypeKind::Applied {
            base: data_row,
            args: Box::new([TypeArg::Invariant(schema)]),
            outer: None,
        },
        Nullability::Nullable,
    );
    assert!(
        schema_properties(db, view, nullable_row).is_empty(),
        "nullable row must not yield non-safe-call schema properties"
    );
}

#[test]
fn schema_projection_rejects_unrelated_and_invalid_shapes_and_deduplicates() {
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_kotlin(
        "package org.jetbrains.kotlinx.dataframe\ninterface DataRow<out S>\ninterface ColumnsScope<out S>\ninterface Left<S>: DataRow<S>\ninterface Right<S>: DataRow<S>\ninterface Diamond<S>: Left<S>, Right<S>\nclass Unrelated<S>\nclass Value",
    );
    let (_, foreign_file) = fixture.add_kotlin("package external\ninterface DataRow<out S>");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file);
    let class = |name| {
        vlie_declaration_index::resolve_type_id_from(db, file, DATAFRAME_PACKAGE, name).unwrap()
    };
    fn applied<'db>(db: &'db dyn Db, base: TypeId<'db>, args: Vec<TypeArg<'db>>) -> Type<'db> {
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args: args.into_boxed_slice(),
                outer: None,
            },
            Nullability::NotNull,
        )
    }
    let apply = |base, args| applied(db, base, args);
    let value = apply(class("Value"), vec![]);
    let schema_id = TypeId::new(
        db,
        DeclOrigin::Schema {
            location: SchemaLocation {
                file,
                top_level: Some(0),
                nesting: Box::default(),
                owner: BodyOwner::Member(0),
                inner: Box::default(),
                call: 0,
            },
            columns: Arc::from(["first".into(), "second".into()]),
        },
        FqName::from_segments("", &["<schema>"]),
    );
    let schema = apply(
        schema_id,
        vec![TypeArg::Covariant(value), TypeArg::Contravariant(value)],
    );
    let row_id = class("DataRow");
    let row = apply(row_id, vec![TypeArg::Invariant(schema)]);
    let expected = [(MemberId::new(schema_id, 0), SmolStr::new("first"), value)];
    assert_eq!(schema_properties(db, view, row), expected);
    let diamond = apply(class("Diamond"), vec![TypeArg::Invariant(schema)]);
    assert_eq!(schema_properties(db, view, diamond), expected);
    let intersection = Type::new(
        db,
        TypeKind::Intersection(Box::new([row, diamond, row.or_null(db)])),
        Nullability::NotNull,
    );
    assert_eq!(schema_properties(db, view, intersection), expected);
    let capture = Type::capture_group(
        db,
        class("Diamond"),
        vlie_type_model::CaptureSite::Receiver,
        &[vlie_type_model::CaptureBounds {
            index: 0,
            upper: row,
            lower: None,
        }],
        Nullability::NotNull,
    )[0];
    assert_eq!(schema_properties(db, view, capture), expected);
    let nullable_capture = capture.or_null(db);
    assert!(schema_properties(db, view, nullable_capture).is_empty());
    let foreign =
        vlie_declaration_index::resolve_type_id_from(db, foreign_file, "external", "DataRow")
            .unwrap();
    let nested = apply(class("Unrelated"), vec![TypeArg::Invariant(schema)]);
    let structural = Type::new(
        db,
        TypeKind::Intersection(Box::new([schema, value])),
        Nullability::NotNull,
    );
    for invalid in [
        value,
        nested,
        apply(foreign, vec![TypeArg::Invariant(schema)]),
        apply(row_id, vec![TypeArg::Contravariant(schema)]),
        apply(row_id, vec![TypeArg::Invariant(structural)]),
        apply(row_id, vec![]),
    ] {
        assert!(
            schema_properties(db, view, invalid).is_empty(),
            "{invalid:?}"
        );
    }
    let partial = apply(schema_id, vec![TypeArg::Invariant(value)]);
    assert_eq!(
        schema_properties(db, view, apply(row_id, vec![TypeArg::Invariant(partial)])),
        expected
    );
    let scope = apply(class("ColumnsScope"), vec![TypeArg::Invariant(schema)]);
    assert!(
        schema_properties(db, view, scope).is_empty(),
        "DataColumn declaration is unavailable"
    );
}
