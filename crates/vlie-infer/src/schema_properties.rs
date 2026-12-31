// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Kotlin DataFrame plugin's properties of an inferred schema. The
//! instantiated receiver's schema argument supplies both the declaration
//! identities and the column value types.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_def::{ClassViewKey, type_decl_in};
use vlie_hir::MemberId;
use vlie_salsa::{Db, DeclOrigin};
use vlie_types::{Nullability, Type, TypeArg, TypeKind};

const DATAFRAME_PACKAGE: &str = "org.jetbrains.kotlinx.dataframe";

/// The properties of generated DataFrame schemas available on `receiver`.
/// A row projects scalar values; a columns scope projects typed columns.
/// Inherited scopes use their substituted schema argument. A member identity
/// is shared by all uses of the same column through the same kind of scope.
pub fn schema_properties<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    receiver: Type<'db>,
) -> Vec<(MemberId<'db>, SmolStr, Type<'db>)> {
    if receiver.nullability(db) == Nullability::Nullable || !crate::kotlin_view::is_kotlin(view) {
        return Vec::new();
    }
    let mut pending = vec![receiver];
    let mut seen = FxHashSet::default();
    let mut found = FxHashSet::default();
    let mut properties = Vec::new();
    while let Some(ty) = pending.pop() {
        if ty.nullability(db) == Nullability::Nullable || !seen.insert(ty) {
            continue;
        }
        match ty.kind(db) {
            TypeKind::Applied { args, outer, .. } => {
                // An anonymous schema can reach a nominal receiver only by
                // substitution through its type arguments or outer type.
                if args.is_empty() && outer.is_none() {
                    continue;
                }
                if crate::kotlin_view::type_graph_all(db, ty, |part, _| {
                    !matches!(part.kind(db), TypeKind::Applied { base, .. }
                        if matches!(base.origin_ref(db), DeclOrigin::Schema { .. }))
                }) {
                    continue;
                }
                let supers = crate::parameterized_supertypes(db, view, ty);
                for site in std::iter::once(ty).chain(supers.iter().copied()) {
                    let TypeKind::Applied { base, args, .. } = site.kind(db) else {
                        continue;
                    };
                    let fqn = base.fqn_ref(db);
                    if fqn.package != DATAFRAME_PACKAGE {
                        continue;
                    }
                    let [class_name] = &*fqn.class_path else {
                        continue;
                    };
                    let column = match class_name.as_str() {
                        "DataRow" => false,
                        "ColumnsScope" => true,
                        _ => continue,
                    };
                    let Some(TypeArg::Invariant(schema) | TypeArg::Covariant(schema)) =
                        args.first()
                    else {
                        continue;
                    };
                    let TypeKind::Applied {
                        base: schema_id,
                        args: values,
                        ..
                    } = schema.kind(db)
                    else {
                        continue;
                    };
                    let DeclOrigin::Schema { columns, .. } = schema_id.origin_ref(db) else {
                        continue;
                    };
                    let decl = type_decl_in(db, view, *schema_id);
                    for (index, (definition, value)) in
                        columns.iter().zip(values.iter()).enumerate()
                    {
                        if !matches!(value, TypeArg::Invariant(_) | TypeArg::Covariant(_)) {
                            continue;
                        }
                        let Ok(index) = u32::try_from(index) else {
                            continue;
                        };
                        let Some(slot) = index
                            .checked_mul(2)
                            .and_then(|base| base.checked_add(u32::from(column)))
                        else {
                            continue;
                        };
                        let member = MemberId::new(*schema_id, slot);
                        if !found.insert(member) {
                            continue;
                        }
                        let Some(reference) = decl.member_type_ref(db, member.index) else {
                            continue;
                        };
                        let Some(ty) = crate::kotlin_member_type(db, view, *schema, &reference)
                        else {
                            continue;
                        };
                        properties.push((member, definition.clone(), ty));
                    }
                }
            }
            TypeKind::Alias { expansion, .. } => pending.push(*expansion),
            TypeKind::Flexible { lower, .. } => pending.push(*lower),
            TypeKind::Intersection(parts) => pending.extend(parts.iter().rev().copied()),
            TypeKind::Captured { upper, .. } => {
                pending.push(ty.captured_upper(db).unwrap_or(*upper));
            }
            TypeKind::TypeParam { owner, index } => pending.extend(
                crate::type_parameter_upper_bounds(db, view, *owner, *index)
                    .into_iter()
                    .rev(),
            ),
            _ => {}
        }
    }
    properties
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use vlie_salsa::{BodyOwner, FqName, SchemaLocation, TestDb, TypeId};

    use super::*;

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
        fixture.seal_workspace();
        let db = fixture.db();
        let view = ClassViewKey::of_file(db, file);
        let class = |name| {
            vlie_def::resolve_type_id_from(db, file, DATAFRAME_PACKAGE, name)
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
    }

    #[test]
    fn nullable_typealias_yields_no_non_safe_call_schema_properties() {
        let mut fixture = TestDb::new();
        let (_, file) = fixture.add_kotlin(
            "package org.jetbrains.kotlinx.dataframe\n\
             interface DataRow<out S>\n\
             class Value\n",
        );
        fixture.seal_workspace();
        let db = fixture.db();
        let view = ClassViewKey::of_file(db, file);
        let data_row = vlie_def::resolve_type_id_from(db, file, DATAFRAME_PACKAGE, "DataRow")
            .expect("DataRow");
        let value_id =
            vlie_def::resolve_type_id_from(db, file, DATAFRAME_PACKAGE, "Value").expect("Value");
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
        let alias_id = TypeId::new(
            db,
            DeclOrigin::Source(file),
            FqName::from_segments(DATAFRAME_PACKAGE, &["NullableRow"]),
        );
        // `typealias NullableRow = DataRow<S>?` — outer Alias node is NotNull,
        // while its expansion is Nullable.
        let alias_ty = Type::new(
            db,
            TypeKind::Alias {
                alias_id,
                expansion: nullable_row,
            },
            Nullability::NotNull,
        );
        assert!(
            schema_properties(db, view, alias_ty).is_empty(),
            "nullable typealias must not yield non-safe-call schema properties"
        );
    }
}
