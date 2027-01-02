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
    let supertypes = vlie_type_hierarchy::supertypes::parameterized_supertypes(db, view, ty);
    let declared = vlie_declaration_index::type_decl_in(db, view, class)
        .members(db)
        .len();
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
            {
                continue;
            }
            let mut same_as_own = false;
            let mut uncertain = false;
            for existing in own.iter().chain(&of_any) {
                match comparer.signatures(existing, &member) {
                    SignatureMatch::Same => {
                        same_as_own = true;
                        break;
                    }
                    SignatureMatch::Unknown => uncertain = true,
                    SignatureMatch::Different => {}
                }
            }
            if same_as_own {
                continue;
            }
            let mut duplicate = false;
            let mut unknown_duplicates = Vec::new();
            for (idx, existing) in generated.iter_mut().enumerate() {
                match comparer.signatures(&existing.member, &member) {
                    SignatureMatch::Same => {
                        existing.ambiguous = true;
                        existing.uncertain |= uncertain || !unknown_duplicates.is_empty();
                        duplicate = true;
                        break;
                    }
                    SignatureMatch::Unknown => unknown_duplicates.push(idx),
                    SignatureMatch::Different => {}
                }
            }
            if duplicate {
                for idx in unknown_duplicates {
                    generated[idx].uncertain = true;
                }
                continue;
            }
            if !unknown_duplicates.is_empty() {
                uncertain = true;
                for idx in unknown_duplicates {
                    generated[idx].uncertain = true;
                }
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
                uncertain,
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
pub fn replaced_by_delegation<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    declaration: (TypeId<'db>, u32),
) -> bool {
    if crate::super_members::delegated_interfaces(db, view, class).is_empty() {
        return false;
    }
    let ty = declared_type(db, view, class);
    let Some(superclass) = vlie_type_hierarchy::supertypes::parameterized_supertypes(db, view, ty)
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
    let above = vlie_type_hierarchy::supertypes::parameterized_supertypes(db, view, ty);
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
        let read = read_members(
            db,
            view,
            owner,
            &supertype_arguments(db, view, ty),
            supertype_outer(db, ty),
        );
        *complete &= read.complete;
        members.extend(read.members);
    }
    let mut ancestors: FxHashMap<TypeId<'db>, FxHashSet<TypeId<'db>>> = FxHashMap::default();
    for owner in seen {
        ancestors.insert(owner, kotlin_supertypes(db, view, owner));
    }
    let mut by_name: FxHashMap<Name, Vec<usize>> = FxHashMap::default();
    for (idx, member) in members.iter().enumerate() {
        by_name.entry(member.name.clone()).or_default().push(idx);
    }
    let mut comparer = Comparer::new(db, view, interface);
    let mut overridden = vec![false; members.len()];
    for indices in by_name.values() {
        if indices.len() <= 1 {
            continue;
        }
        for &i in indices {
            let member = &members[i];
            let mut saw_unknown = false;
            for &j in indices {
                if i == j {
                    continue;
                }
                let other = &members[j];
                if !ancestors
                    .get(&other.owner)
                    .is_some_and(|above| above.contains(&member.owner))
                {
                    continue;
                }
                match comparer.signatures(other, member) {
                    SignatureMatch::Same => {
                        overridden[i] = true;
                        saw_unknown = false;
                        break;
                    }
                    SignatureMatch::Unknown => saw_unknown = true,
                    SignatureMatch::Different => {}
                }
            }
            if saw_unknown {
                *complete = false;
            }
        }
    }
    members
        .into_iter()
        .zip(overridden)
        .filter_map(|(member, overridden)| (!overridden).then_some(member))
        .collect()
}
