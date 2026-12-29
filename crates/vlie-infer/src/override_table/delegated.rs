// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The members a Kotlin class gains by delegating an interface to an
//! expression, `class C(i: I) : I by i`, as kotlinc's
//! `FirDelegatedMemberScope` generates them.

use super::*;

/// Add to `read`, the members `ty`'s class declares, one implementation for
/// each member of an interface it delegates. A member the class declares
/// itself, a final one and a Java `default` method get none. A delegated
/// interface whose members can't all be read leaves `read` incomplete.
pub(super) fn delegated_members<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
    read: &mut SupertypeMembers<'db>,
) {
    let TypeKind::Applied { base: class, .. } = ty.kind(db) else {
        return;
    };
    let interfaces = crate::super_members::delegated_interfaces(db, view, *class);
    if interfaces.is_empty() {
        return;
    }
    let supertypes = crate::supertypes::parameterized_supertypes(db, view, ty);
    let mut comparer = Comparer::new(db, view, *class);
    let mut generated: Vec<TableMember<'db>> = Vec::new();
    for interface in interfaces {
        let Some(delegate) = supertypes
            .iter()
            .copied()
            .find(|sup| class_of(db, *sup) == Some(interface))
        else {
            read.complete = false;
            continue;
        };
        for member in interface_members(db, view, delegate, &mut read.complete) {
            let has = |members: &[TableMember<'db>], comparer: &mut Comparer<'db>| {
                members
                    .iter()
                    .any(|own| comparer.signatures(own, &member) == SignatureMatch::Same)
            };
            if member.is_final
                || member.mapped
                || member.package_private
                || member.is_java && !member.is_abstract
                || has(&read.members, &mut comparer)
                || has(&generated, &mut comparer)
            {
                continue;
            }
            generated.push(member);
        }
    }
    let declared = vlie_def::type_decl_in(db, view, *class).members(db).len();
    read.members
        .extend(
            generated
                .into_iter()
                .enumerate()
                .map(|(position, member)| TableMember {
                    owner: *class,
                    index: (declared + position) as u32,
                    is_override: true,
                    is_abstract: false,
                    in_interface: false,
                    ..member
                }),
        );
}

/// The members of the interface `ty`, its own and the inherited ones that no
/// other of its supertypes overrides.
fn interface_members<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
    complete: &mut bool,
) -> Vec<TableMember<'db>> {
    let Some(interface) = class_of(db, ty) else {
        *complete = false;
        return Vec::new();
    };
    let read_by_kotlin = kotlin_supertypes(db, view, interface);
    let above = crate::supertypes::parameterized_supertypes(db, view, ty);
    let mut members: Vec<TableMember<'db>> = Vec::new();
    let mut seen = FxHashSet::default();
    for ty in std::iter::once(ty).chain(above.iter().copied()) {
        let Some(owner) = class_of(db, ty) else {
            *complete = false;
            continue;
        };
        if (owner != interface && !read_by_kotlin.contains(&owner))
            || owner.is(db, WellKnownType::JavaLangObject)
            || owner.is(db, WellKnownType::KotlinAny)
            || !seen.insert(owner)
        {
            continue;
        }
        let read = read_members(db, view, owner, &supertype_arguments(db, view, ty));
        *complete &= read.complete;
        members.extend(read.members);
    }
    let mut ancestors: FxHashMap<TypeId<'db>, FxHashSet<TypeId<'db>>> = FxHashMap::default();
    for owner in seen {
        ancestors.insert(owner, kotlin_supertypes(db, view, owner));
    }
    let mut comparer = Comparer::new(db, view, interface);
    let overridden: Vec<bool> = members
        .iter()
        .map(|member| {
            members.iter().any(|other| {
                other.name == member.name
                    && ancestors
                        .get(&other.owner)
                        .is_some_and(|above| above.contains(&member.owner))
                    && comparer.signatures(other, member) == SignatureMatch::Same
            })
        })
        .collect();
    members
        .into_iter()
        .zip(overridden)
        .filter_map(|(member, overridden)| (!overridden).then_some(member))
        .collect()
}
