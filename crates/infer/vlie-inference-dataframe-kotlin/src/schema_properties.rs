// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Kotlin DataFrame plugin's properties of an inferred schema. The
//! instantiated receiver's schema argument supplies both the declaration
//! identities and the column value types.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_declaration_index::{ClassViewKey, type_decl_in};
use vlie_hir_queries::MemberId;
use vlie_salsa::{Db, DeclOrigin};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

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
    if receiver.nullability(db) == Nullability::Nullable
        || !vlie_type_views::kotlin_view::is_kotlin(view)
    {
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
                if vlie_type_views::kotlin_view::type_graph_all(db, ty, |part, _| {
                    !matches!(part.kind(db), TypeKind::Applied { base, .. }
                        if matches!(base.origin_ref(db), DeclOrigin::Schema { .. }))
                }) {
                    continue;
                }
                let supers =
                    vlie_type_hierarchy::supertypes::parameterized_supertypes(db, view, ty);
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
                        let Some(ty) = vlie_type_relations::member_parameters::kotlin_member_type(
                            db, view, *schema, &reference,
                        ) else {
                            continue;
                        };
                        properties.push((member, definition.clone(), ty));
                    }
                }
            }
            TypeKind::Flexible { lower, .. } => pending.push(*lower),
            TypeKind::Intersection(parts) => pending.extend(parts.iter().rev().copied()),
            TypeKind::Captured { upper, .. } => {
                pending.push(ty.captured_upper(db).unwrap_or(*upper));
            }
            TypeKind::TypeParam { owner, index } => pending.extend(
                vlie_type_hierarchy::declared_bounds::type_parameter_upper_bounds(
                    db, view, *owner, *index,
                )
                .into_iter()
                .rev(),
            ),
            _ => {}
        }
    }
    properties
}
