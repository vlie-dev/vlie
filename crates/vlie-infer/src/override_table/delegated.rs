// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The members a Kotlin class gains by delegating an interface to an
//! expression, `class C(i: I) : I by i`, as kotlinc's
//! `FirDelegatedMemberScope` generates them.

use super::*;

/// The implementations `ty`'s class, which declares `own`, gains for the
/// members of the interfaces it delegates. A member the class declares
/// itself, a final one, a Java `default` method and a redeclared member of
/// `Any`, which keeps the class's own implementation, get none. A delegated
/// interface whose members can't all be read clears `complete`.
pub(super) fn delegated_members<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
    own: &[TableMember<'db>],
    complete: &mut bool,
) -> Vec<DelegatedMember<'db>> {
    let Some(class) = class_of(db, ty) else {
        return Vec::new();
    };
    let interfaces = crate::super_members::delegated_interfaces(db, view, class);
    if interfaces.is_empty() {
        return Vec::new();
    }
    let supertypes = crate::supertypes::parameterized_supertypes(db, view, ty);
    let declared = vlie_def::type_decl_in(db, view, class).members(db).len();
    let of_any = any_members(db, view, class);
    let mut comparer = Comparer::new(db, view, class);
    let mut generated: Vec<DelegatedMember<'db>> = Vec::new();
    for interface in interfaces {
        let Some(delegate) = supertypes
            .iter()
            .copied()
            .find(|sup| class_of(db, *sup) == Some(interface))
        else {
            *complete = false;
            continue;
        };
        for member in interface_members(db, view, delegate, complete) {
            if member.is_final
                || member.mapped
                || member.package_private
                || member.is_java && !member.is_abstract
                || own
                    .iter()
                    .chain(&of_any)
                    .any(|own| comparer.signatures(own, &member) == SignatureMatch::Same)
            {
                continue;
            }
            if let Some(first) = generated
                .iter_mut()
                .find(|d| comparer.signatures(&d.member, &member) == SignatureMatch::Same)
            {
                first.ambiguous = true;
                continue;
            }
            let index = (declared + generated.len()) as u32;
            generated.push(DelegatedMember {
                member: TableMember {
                    owner: class,
                    index,
                    delegates: Some((member.owner, member.index)),
                    is_override: true,
                    is_abstract: false,
                    in_interface: false,
                    ..member
                },
                ambiguous: false,
            });
        }
    }
    generated
}

/// Whether `class` implements the interface member `declaration`, an owner
/// and an index, by delegation.
pub(crate) fn delegates_member<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    declaration: (TypeId<'db>, u32),
) -> bool {
    if crate::super_members::delegated_interfaces(db, view, class).is_empty() {
        return false;
    }
    let ty = declared_type(db, view, class);
    supertype_members(db, SupertypeKey::new(db, view, ty))
        .members
        .iter()
        .any(|member| member.delegates == Some(declaration))
}

/// Whether `class` overrides the member `declaration`, an owner and an index,
/// of its superclass by one it gains by delegation.
pub(crate) fn replaced_by_delegation<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    declaration: (TypeId<'db>, u32),
) -> bool {
    if crate::super_members::delegated_interfaces(db, view, class).is_empty() {
        return false;
    }
    let ty = declared_type(db, view, class);
    let Some(superclass) = crate::supertypes::parameterized_supertypes(db, view, ty)
        .iter()
        .copied()
        .find(|sup| class_of(db, *sup) == Some(declaration.0))
    else {
        return false;
    };
    let above = supertype_members(db, SupertypeKey::new(db, view, superclass));
    let Some(replaced) = above
        .members
        .iter()
        .filter(|_| !above.interface)
        .find(|member| (member.owner, member.index) == declaration)
    else {
        return false;
    };
    let mut comparer = Comparer::new(db, view, class);
    supertype_members(db, SupertypeKey::new(db, view, ty))
        .members
        .iter()
        .any(|member| {
            member.delegates.is_some()
                && comparer.signatures(member, replaced) == SignatureMatch::Same
        })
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
