// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The text that stands for a declaration when two databases are compared:
//! equal for one declaration, and different for any two.

#[path = "../incremental_property/render.rs"]
mod render;

use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};

use render::{render_def, render_origin, render_type};

#[test]
fn rendered_declarations_preserve_identity_across_databases() {
    use vlie_hir_queries::{DefId, DefKind, MemberId};
    use vlie_type_model::{Nullability, Type, TypeKind};

    let db = TestDb::new();
    let bytecode = |package: &str| {
        TypeId::new(
            db.db(),
            DeclOrigin::Bytecode,
            FqName::from_segments(package, &["Shared"]),
        )
    };
    let first = bytecode("first");
    let second = bytecode("second");
    let applied = |base| {
        render_type(
            &db,
            Type::new(
                db.db(),
                TypeKind::Applied {
                    base,
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            ),
        )
    };
    assert_ne!(
        applied(first),
        applied(second),
        "same-named bytecode classes in different packages have distinct types"
    );
    let nested = TypeId::new(
        db.db(),
        DeclOrigin::Bytecode,
        FqName::from_segments("first", &["Shared", "Nested"]),
    );
    let top_level = TypeId::new(
        db.db(),
        DeclOrigin::Bytecode,
        FqName::from_segments("first.Shared", &["Nested"]),
    );
    assert_ne!(
        applied(nested),
        applied(top_level),
        "the boundary between package and nested class names is significant"
    );
    let member = |owner| render_def(&db, &DefId::new(DefKind::Function(MemberId::new(owner, 0))));
    assert_ne!(
        member(first),
        member(second),
        "same-index methods of those classes have distinct owners"
    );

    let other_db = TestDb::new();
    // Insert the classes in a different order so the local identities
    // of the same declaration need not agree across databases.
    TypeId::new(
        other_db.db(),
        DeclOrigin::Bytecode,
        FqName::from_segments("second", &["Shared"]),
    );
    let other_first = TypeId::new(
        other_db.db(),
        DeclOrigin::Bytecode,
        FqName::from_segments("first", &["Shared"]),
    );
    let alias = |facade| {
        DefId::new(DefKind::TypeAlias(
            vlie_declaration_index::TypeAliasLoc::Library { facade, index: 0 },
        ))
    };
    assert_eq!(
        render_def(&db, &alias(first)),
        render_def(&other_db, &alias(other_first)),
        "corresponding aliases compare by their declarations"
    );

    let (mut locals, file) = TestDb::single_java(
        "class A { int first(int x) { return x; } int second(int x) { return x; } }",
    );
    locals.seal_workspace();
    let local = |index| {
        let body_owner = vlie_hir_queries::FunctionLoc::of_member(
            locals.db(),
            file.file_id(locals.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            index,
        );
        let body = vlie_hir_queries::function_body(locals.db(), body_owner);
        let binding = body
            .body
            .bindings
            .iter()
            .find(|(_, binding)| binding.name == "x")
            .expect("one parameter")
            .0;
        (
            binding.into_raw().into_u32(),
            render_def(
                &locals,
                &DefId::new(DefKind::Local {
                    body_owner,
                    binding,
                }),
            ),
        )
    };
    let first_local = local(0);
    let second_local = local(1);
    assert_eq!(first_local.0, second_local.0);
    assert_ne!(
        first_local.1, second_local.1,
        "same-index bindings in different methods have distinct owners"
    );
}

#[test]
fn schema_identity_uses_file_path_call_and_ordered_columns() {
    use vlie_salsa::{BodyOwner, Language, SchemaLocation};

    let render = |pad, call, columns: [&str; 2]| {
        let mut db = TestDb::new();
        if pad {
            db.add_kotlin("class Unrelated");
        }
        let (_, file) = db.add_file_at("Schema.kt", "fun frame() {}", Language::Kotlin);
        db.seal_workspace();
        let origin = DeclOrigin::Schema {
            location: SchemaLocation {
                file,
                top_level: Some(0),
                nesting: Box::default(),
                owner: BodyOwner::Member(0),
                inner: Box::default(),
                call,
            },
            columns: columns.map(smol_str::SmolStr::new).into(),
        };
        (file, render_origin(db.db(), &origin))
    };
    let (a, first) = render(false, 0, ["a", "b"]);
    let (b, other) = render(true, 0, ["a", "b"]);
    assert_ne!(a, b);
    assert_eq!(first, other);
    assert_ne!(first, render(false, 1, ["a", "b"]).1);
    assert_ne!(first, render(false, 0, ["b", "a"]).1);
}
