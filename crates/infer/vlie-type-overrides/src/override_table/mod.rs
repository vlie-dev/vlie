// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The members a Kotlin class declares and inherits, with what overrides and
//! conflicts with what (SPC-1640).
//!
//! Every supertype, source or class file, is read from its `TypeDecl` as the
//! Kotlin code of the class reads it: each signature takes the supertype's
//! type arguments, and a Java signature is read in Kotlin types.

mod compare;
mod delegated;
mod read;

pub use compare::Comparer;
use delegated::delegated_members;
pub use delegated::{delegates_member, replaced_by_delegation};
use read::read_members;

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::{CompanionFact, DeclKind, KotlinMemberDeclaration, MemberDeclKind};
use vlie_item_tree::{Modifiers, Name, TypeRef, Visibility};
use vlie_salsa::{Db, DeclOrigin, Language, TypeId, WellKnownType};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use vlie_type_hierarchy::type_resolve::{
    rename_owner_type_params, resolve_classfile_type_ref, resolve_type_ref_with_type_params,
    substitute_owner_type_params, type_args_as_types,
};
use vlie_type_relations::member_parameters::{declared_signature, parameter_erasure_name};
use vlie_type_relations::SubtypeChecker;

/// Whether two signatures are one, as far as the model can tell.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SignatureMatch {
    /// The signatures override one another.
    Same,
    /// No override relates the two.
    Different,
    /// A type is unresolved, or the model can't compare the two, so no check
    /// may draw a conclusion either way.
    Unknown,
}

/// One value parameter of a [`TableMember`].
#[derive(Clone, Debug, PartialEq, Eq, salsa::SalsaValue)]
pub struct TableParameter<'db> {
    /// The type, a `vararg`'s element type; `None` when it doesn't resolve.
    pub ty: Option<Type<'db>>,
    /// Whether the parameter is `vararg`.
    pub vararg: bool,
    /// Whether the declaration gives a default value.
    pub default: bool,
    /// The JVM erasure of the type as its declaration writes it, which
    /// tells a Java `Integer` from a Kotlin `Int` after `ty` no longer does.
    erasure: Option<String>,
}

/// One function or property, its signature read as a member of the class
/// the table is for.
#[derive(Clone, Debug, PartialEq, Eq, salsa::SalsaValue)]
pub struct TableMember<'db> {
    /// The declaring class or interface.
    pub owner: TypeId<'db>,
    /// The member's index within `owner`. One that `owner` gains by
    /// delegation comes after those it declares.
    pub index: u32,
    /// The name Kotlin code calls the member by.
    pub name: Name,
    /// Whether the member is a property.
    pub property: bool,
    /// Whether the member is a `var` property.
    pub is_var: bool,
    /// Whether the member is `suspend`.
    pub suspend: bool,
    /// Whether the member is declared `override`.
    pub is_override: bool,
    /// Whether no subclass can override the member.
    pub is_final: bool,
    /// Whether the member has no implementation.
    pub is_abstract: bool,
    /// Whether a Java type declares the member.
    pub is_java: bool,
    /// Whether an interface declares the member.
    pub in_interface: bool,
    /// Whether a Java type that a Kotlin type stands for declares the
    /// member, such as `java.util.List`: the Kotlin type states what a
    /// Kotlin class has to implement.
    pub mapped: bool,
    /// Whether the member is one of `Any`'s, which every class has.
    pub from_any: bool,
    /// Whether the member is package-private in another package than the
    /// class: nothing there overrides or calls it, and an abstract one is
    /// still left unimplemented.
    pub inaccessible: bool,
    /// Whether the member is package-private.
    package_private: bool,
    /// The extension receiver and context parameter types, in that order.
    pub receivers: Box<[Option<Type<'db>>]>,
    /// Whether the first of `receivers` is an extension receiver.
    pub extension: bool,
    /// The value parameters.
    pub parameters: Box<[TableParameter<'db>]>,
    /// The return or property type; `None` when it is inferred or doesn't
    /// resolve.
    pub ty: Option<Type<'db>>,
    /// The interface declaration that this member, which a class gains by
    /// delegation, implements.
    delegates: Option<(TypeId<'db>, u32)>,
    /// The owner of the member's own type parameters, when it declares any.
    method_owner: Option<TypeId<'db>>,
    /// The type parameters the member declares.
    type_parameters: Box<[TableTypeParameter<'db>]>,
}

/// One type parameter of a [`TableMember`].
#[derive(Clone, Debug, PartialEq, Eq, salsa::SalsaValue)]
struct TableTypeParameter<'db> {
    /// The declared bounds, read as the rest of the signature is: with the
    /// type arguments of the class. `None` for one that doesn't resolve.
    bounds: Box<[Option<Type<'db>>]>,
}

impl TableMember<'_> {
    /// How many type parameters the member declares.
    pub fn type_parameters(&self) -> usize {
        self.type_parameters.len()
    }

    /// The simple name of the declaring type.
    pub fn owner_name(&self, db: &dyn Db) -> SmolStr {
        self.owner
            .fqn(db)
            .class_path
            .last()
            .map(|n| SmolStr::new(n.as_str()))
            .unwrap_or_default()
    }
}

/// How one member the class declares relates to the inherited members.
#[derive(Clone, Debug, Default, PartialEq, Eq, salsa::SalsaValue)]
pub struct MemberOverrides {
    /// The inherited members it overrides directly: those of its signature
    /// that no other of them already overrides.
    pub overridden: Vec<usize>,
    /// Whether an inherited member of its name may be of its signature.
    pub uncertain: bool,
}

/// One implementation the class gains by delegating an interface.
#[derive(Clone, Debug, PartialEq, Eq, salsa::SalsaValue)]
pub struct DelegatedMember<'db> {
    /// The implementation, a member of the class.
    pub member: TableMember<'db>,
    /// Whether another delegated interface has a member of this signature,
    /// so the class can't tell which one to call.
    pub ambiguous: bool,
    /// Whether comparing this delegated member against another declared or
    /// delegated member was undecided.
    pub uncertain: bool,
}

/// The inherited members of one signature that nothing among them
/// overrides. A class that inherits more than one has to agree with all.
#[derive(Clone, Debug, PartialEq, Eq, salsa::SalsaValue)]
pub struct MemberSlot {
    /// Positions in [`OverrideTable::inherited`].
    pub members: Vec<usize>,
    /// Whether the class declares a member that is, or may be, of this
    /// signature, or gains one by delegation.
    pub declared: bool,
    /// Whether an inherited member outside the slot may be of this
    /// signature, so the slot's implementations aren't all known.
    pub uncertain: bool,
}

/// The override table of one class.
#[derive(Debug, PartialEq, Eq, salsa::SalsaValue)]
pub struct OverrideTable<'db> {
    /// Whether every supertype resolves and its members can all be read, so
    /// a member the table lacks doesn't exist.
    pub complete: bool,
    /// Whether the class is a supertype of itself.
    pub cyclic: bool,
    /// Whether a Java class other than `Object` is a superclass, whose
    /// methods stand for those of the Kotlin types it maps to.
    pub java_superclass: bool,
    /// The members the class declares.
    pub declared: Vec<TableMember<'db>>,
    /// The members the class gains by delegating an interface.
    pub delegated: Vec<DelegatedMember<'db>>,
    /// The members of every supertype, then those of `Any`.
    pub inherited: Vec<TableMember<'db>>,
    /// What each of `declared` overrides, by position.
    pub overrides: Vec<MemberOverrides>,
    /// The inherited members by signature.
    pub slots: Vec<MemberSlot>,
}

#[salsa::interned(debug)]
struct TableKey<'db> {
    #[returns(clone)]
    view: ClassViewKey<'db>,
    #[returns(clone)]
    class: TypeId<'db>,
}

#[salsa::interned(debug)]
struct SupertypeKey<'db> {
    #[returns(clone)]
    view: ClassViewKey<'db>,
    #[returns(clone)]
    ty: Type<'db>,
}

/// The override table of the source class `class`, read in `view`, a Kotlin
/// view.
pub fn override_table<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
) -> Arc<OverrideTable<'db>> {
    build_table(db, TableKey::new(db, view, class))
}

/// The inherited signatures a Java member overrides in the Kotlin view.
/// Include non-maximal declarations: a Java intermediary can itself
/// inherit nullability from a Kotlin or predefined Java signature.
pub fn overridden_signatures<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: u32,
) -> Vec<TableMember<'db>> {
    let table = override_table(db, view, owner);
    let Some(member) = table.declared.iter().find(|member| member.index == index) else {
        return Vec::new();
    };
    let mut comparer = Comparer::new(db, view, owner);
    table
        .inherited
        .iter()
        .filter(|other| {
            !other.inaccessible && comparer.signatures(member, other) == SignatureMatch::Same
        })
        .cloned()
        .collect()
}

/// Set memo capacity.
pub fn set_memo_capacity(db: &mut dyn Db, budget: vlie_core::MemoBudget) {
    if let Some(cap) = budget.capacity(512, 32) {
        build_table::set_lru_capacity(db, cap);
    }
    if let Some(cap) = budget.capacity(2048, 128) {
        supertype_members::set_lru_capacity(db, cap);
    }
}

fn applied<'db>(db: &'db dyn Db, base: TypeId<'db>, args: Box<[TypeArg<'db>]>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args,
            outer: None,
        },
        Nullability::NotNull,
    )
}

fn type_variables<'db>(db: &'db dyn Db, owner: TypeId<'db>, count: usize) -> Vec<Type<'db>> {
    (0..count)
        .map(|index| {
            Type::new(
                db,
                TypeKind::TypeParam {
                    owner,
                    index: index as u16,
                },
                Nullability::NotNull,
            )
        })
        .collect()
}

/// `class` applied to its own type parameters.
fn declared_type<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, class: TypeId<'db>) -> Type<'db> {
    let parameters = vlie_declaration_index::type_decl_in(db, view, class)
        .type_params(db)
        .len();
    let arguments = type_variables(db, class, parameters)
        .into_iter()
        .map(TypeArg::Invariant)
        .collect();
    applied(db, class, arguments)
}

#[salsa::tracked(lru = 512, returns(clone))]
fn build_table<'db>(db: &'db dyn Db, key: TableKey<'db>) -> Arc<OverrideTable<'db>> {
    let (view, class) = (key.view(db), key.class(db));
    let self_type = declared_type(db, view, class);

    let cyclic = is_cyclic(db, view, class);
    let mut complete =
        !cyclic && vlie_type_hierarchy::supertypes::supertypes_resolved(db, view, class);
    let supertypes = vlie_type_hierarchy::supertypes::parameterized_supertypes(db, view, self_type);

    let read_by_kotlin = kotlin_supertypes(db, view, class);
    let mut inherited = Vec::new();
    let mut inherited_uncertain: FxHashSet<usize> = FxHashSet::default();
    // The classes each supertype inherits from, which its members override.
    let mut ancestors: FxHashMap<TypeId<'db>, FxHashSet<TypeId<'db>>> = FxHashMap::default();
    let mut java_superclass = false;
    let mut projected = FxHashSet::default();
    for &ty in supertypes.iter() {
        let TypeKind::Applied { base, args, .. } = ty.kind(db) else {
            complete = false;
            continue;
        };
        let base = *base;
        if !read_by_kotlin.contains(&base)
            || base == class
            || base.is(db, WellKnownType::JavaLangObject)
            || base.is(db, WellKnownType::KotlinAny)
        {
            continue;
        }
        let read = supertype_members(db, SupertypeKey::new(db, view, ty));
        complete &= read.complete;
        java_superclass |= read.java && !read.interface;
        let above = ancestors.entry(base).or_default();
        for sup in vlie_type_hierarchy::supertypes::parameterized_supertypes(db, view, ty).iter() {
            if let TypeKind::Applied { base, .. } = sup.kind(db) {
                above.insert(*base);
                above.extend(vlie_type_views::kotlin_view::mapped_java_member_class(
                    db, view, *base,
                ));
            }
        }
        let java = vlie_type_views::kotlin_view::mapped_java_member_class(db, view, base);
        above.extend(java);
        let outside = base.fqn_ref(db).package != class.fqn_ref(db).package;
        let base_offset = inherited.len();
        for &pos in &read.uncertain_members {
            inherited_uncertain.insert(base_offset + pos);
        }
        inherited.extend(read.members.iter().cloned().map(|mut member| {
            member.inaccessible = member.package_private && outside;
            member
        }));
        if let Some(java) = java.filter(|java| !read_by_kotlin.contains(java)) {
            let java_type = applied(db, java, args.clone());
            let java_ancestors = ancestors.entry(java).or_default();
            java_ancestors.extend(
                vlie_type_hierarchy::supertypes::parameterized_supertypes(db, view, java_type)
                    .iter()
                    .filter_map(|ty| class_of(db, *ty))
                    .filter(|&owner| {
                        vlie_declaration_index::declaring_language(db, view, owner) == Some(Language::Java)
                    }),
            );
            let read = supertype_members(db, SupertypeKey::new(db, view, java_type));
            complete &= read.complete;
            inherited.extend(
                read.members
                    .iter()
                    .filter(|member| {
                        crate::mapped_super::mapped_java_super_member(
                            db,
                            view,
                            base,
                            java,
                            member.index,
                        ) && projected.insert((member.owner, member.index))
                    })
                    .cloned(),
            );
        }
    }
    inherited.extend(any_members(db, view, class));

    let own = read_members(
        db,
        view,
        class,
        &supertype_arguments(db, view, self_type),
        supertype_outer(db, self_type),
    );
    complete &= own.complete;
    let declared = own.members;
    let delegated = delegated_members(db, view, self_type, &declared, &mut complete);

    let mut by_name: FxHashMap<Name, Vec<usize>> = FxHashMap::default();
    for (position, member) in inherited.iter().enumerate() {
        by_name
            .entry(member.name.clone())
            .or_default()
            .push(position);
    }
    let hides = |lower: &TableMember<'db>, upper: &TableMember<'db>| {
        !lower.from_any
            && !upper.from_any
            && lower.owner != upper.owner
            && ancestors
                .get(&lower.owner)
                .is_some_and(|above| above.contains(&upper.owner))
    };
    let maximal = |positions: &[usize]| -> Vec<usize> {
        // A supertype reached on two paths brings its members once.
        let mut seen = FxHashSet::default();
        positions
            .iter()
            .copied()
            .filter(|&p| {
                seen.insert((
                    inherited[p].owner,
                    inherited[p].index,
                    inherited[p].name.clone(),
                ))
            })
            .filter(|&p| {
                !positions
                    .iter()
                    .any(|&q| hides(&inherited[q], &inherited[p]))
            })
            .collect()
    };

    let mut comparer = Comparer::new(db, view, class);
    let overrides = declared
        .iter()
        .map(|member| {
            let mut same = Vec::new();
            let mut uncertain = false;
            for &position in by_name.get(&member.name).map_or(&[][..], Vec::as_slice) {
                if inherited[position].inaccessible {
                    continue;
                }
                match comparer.signatures(member, &inherited[position]) {
                    SignatureMatch::Same => same.push(position),
                    SignatureMatch::Unknown => uncertain = true,
                    SignatureMatch::Different => {}
                }
            }
            // `Any`'s member stands behind whatever a supertype declares.
            if same.iter().any(|&p| !inherited[p].from_any) {
                same.retain(|&p| !inherited[p].from_any);
            }
            MemberOverrides {
                overridden: maximal(&same),
                uncertain,
            }
        })
        .collect();

    let mut slots: Vec<MemberSlot> = Vec::new();
    let mut slot_names: FxHashMap<(Name, bool), Vec<usize>> = FxHashMap::default();
    let mut member_slot: Vec<usize> = vec![usize::MAX; inherited.len()];
    for (position, member) in inherited.iter().enumerate() {
        let named = slot_names
            .entry((member.name.clone(), member.property))
            .or_default();
        let found = named.iter().copied().find(|&slot: &usize| {
            let first = &inherited[slots[slot].members[0]];
            comparer.signatures(first, member) == SignatureMatch::Same
                && Comparer::same_erasures(first, member)
        });
        match found {
            Some(slot) => {
                slots[slot].members.push(position);
                member_slot[position] = slot;
            }
            None => {
                let slot = slots.len();
                named.push(slot);
                member_slot[position] = slot;
                slots.push(MemberSlot {
                    members: vec![position],
                    declared: false,
                    uncertain: false,
                });
            }
        }
    }
    let mut own_by_name: FxHashMap<&Name, Vec<&TableMember<'db>>> = FxHashMap::default();
    for member in declared.iter().chain(delegated.iter().map(|d| &d.member)) {
        own_by_name.entry(&member.name).or_default().push(member);
    }
    for (slot_idx, slot) in slots.iter_mut().enumerate() {
        let all = std::mem::take(&mut slot.members);
        let inherited_delegate_uncertain = all.iter().any(|pos| inherited_uncertain.contains(pos));
        slot.members = maximal(&all);
        let Some(&first) = slot.members.first() else {
            continue;
        };
        let visible = slot.members.iter().find(|&&m| !inherited[m].inaccessible);
        slot.declared = visible.is_some_and(|&visible| {
            let target = &inherited[visible];
            own_by_name.get(&target.name).is_some_and(|members| {
                members
                    .iter()
                    .any(|m| comparer.signatures(m, target) != SignatureMatch::Different)
            })
        });
        let first = &inherited[first];
        let delegated_uncertain = delegated.iter().any(|d| {
            d.uncertain
                && d.member.name == first.name
                && comparer.signatures(&d.member, first) != SignatureMatch::Different
        });
        slot.uncertain = delegated_uncertain
            || inherited_delegate_uncertain
            || by_name.get(&first.name).is_some_and(|named| {
                named.iter().any(|&other| {
                    member_slot[other] != slot_idx
                        && comparer.signatures(first, &inherited[other]) == SignatureMatch::Unknown
                })
            });
    }
    drop(own_by_name);
    slots.retain(|slot| !slot.members.is_empty());

    Arc::new(OverrideTable {
        complete,
        cyclic,
        java_superclass,
        declared,
        delegated,
        inherited,
        overrides,
        slots,
    })
}

/// Whether `class` is a Java type a Kotlin type stands for.
fn is_mapped(db: &dyn Db, class: TypeId<'_>) -> bool {
    vlie_metadata_kotlin::kotlin_inherited_name(&class.fqn_ref(db).display()).is_some()
}

/// The supertypes of `class` that Kotlin code sees. A compiled Kotlin
/// class's file lists the JVM interfaces its Kotlin supertypes map to,
/// `java.util.List` for `kotlin.collections.List`; its metadata says which
/// Kotlin type that was, so a read-only list gets no member of
/// `MutableList`.
fn kotlin_supertypes<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
) -> FxHashSet<TypeId<'db>> {
    let mut seen = FxHashSet::default();
    let mut pending = vlie_type_hierarchy::supertypes::direct_supertypes(db, view, class);
    pending.extend(vlie_name_resolution::kotlin_side(db, view, class));
    while let Some(next) = pending.pop() {
        if !seen.insert(next) {
            continue;
        }
        let written = matches!(next.origin_ref(db), DeclOrigin::Bytecode)
            .then(|| metadata_supertypes(db, view, next))
            .flatten();
        let mut above = vlie_type_hierarchy::supertypes::direct_supertypes(db, view, next);
        if let Some(written) = written {
            above.retain(|&class| !is_mapped(db, class));
            above.extend(written);
        }
        pending.extend(above);
        pending.extend(vlie_name_resolution::kotlin_side(db, view, next));
    }
    seen
}

/// The classes a compiled Kotlin class's metadata names as its supertypes.
fn metadata_supertypes<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
) -> Option<Vec<TypeId<'db>>> {
    let decl = vlie_declaration_index::type_decl_in(db, view, class);
    let written = &decl.kotlin_class_info()?.supertypes;
    Some(
        written
            .iter()
            .filter_map(|ty| {
                let reference = vlie_declaration_types::kotlin_metadata_type_ref(ty);
                let ty = resolve_classfile_type_ref(db, view, &reference, &[], class, None);
                match ty.kind(db) {
                    TypeKind::Applied { base, .. } => Some(*base),
                    _ => None,
                }
            })
            .collect(),
    )
}

/// Whether `class` reaches itself through its supertypes.
fn is_cyclic<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, class: TypeId<'db>) -> bool {
    let mut seen = FxHashSet::default();
    let mut pending = vlie_type_hierarchy::supertypes::direct_supertypes(db, view, class);
    while let Some(next) = pending.pop() {
        if next == class {
            return true;
        }
        if seen.insert(next) {
            pending.extend(vlie_type_hierarchy::supertypes::direct_supertypes(
                db, view, next,
            ));
        }
    }
    false
}

/// `equals`, `hashCode` and `toString` of `kotlin.Any`.
fn any_members<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
) -> Vec<TableMember<'db>> {
    let any = vlie_declaration_index::resolve_type_id_in_view(db, view, "kotlin", "Any")
        .or_else(|| vlie_declaration_index::kotlin_builtin_type_id_in_view(db, view, "Any"));
    let owner = any.unwrap_or(class);
    let builtin = |name: &str| {
        let id = vlie_declaration_index::resolve_type_id_in_view(db, view, "kotlin", name)
            .or_else(|| vlie_declaration_index::kotlin_builtin_type_id_in_view(db, view, name))?;
        let ty = applied(db, id, Box::default());
        Some(vlie_type_views::platform_reading::canonicalize_type_in_view(
            db, view, ty,
        ))
    };
    let other = any.map(|any| {
        applied(db, any, Box::default()).with_top_nullability(db, Nullability::Nullable)
    });
    [
        ("equals", Some(other), builtin("Boolean")),
        ("hashCode", None, builtin("Int")),
        ("toString", None, builtin("String")),
    ]
    .into_iter()
    .map(|(name, parameter, ty)| TableMember {
        owner,
        index: u32::MAX,
        name: Name::new(name),
        property: false,
        is_var: false,
        suspend: false,
        is_override: false,
        is_final: false,
        is_abstract: false,
        is_java: false,
        in_interface: false,
        mapped: false,
        from_any: true,
        inaccessible: false,
        package_private: false,
        receivers: Box::default(),
        extension: false,
        parameters: parameter
            .into_iter()
            .map(|ty| TableParameter {
                ty,
                vararg: false,
                default: false,
                erasure: ty.and_then(|ty| parameter_erasure_name(db, view, ty)),
            })
            .collect(),
        ty,
        delegates: None,
        method_owner: None,
        type_parameters: Box::default(),
    })
    .collect()
}

/// The members one supertype declares, read with its type arguments.
#[derive(Debug, PartialEq, Eq, salsa::SalsaValue)]
struct SupertypeMembers<'db> {
    members: Vec<TableMember<'db>>,
    complete: bool,
    java: bool,
    interface: bool,
}

/// The members one supertype declares or gains by delegation, preserving
/// which delegated members had an undecided comparison so subclasses mark
/// those inherited slots uncertain too.
#[derive(Debug, PartialEq, Eq, salsa::SalsaValue)]
struct ResolvedSupertypeMembers<'db> {
    members: Vec<TableMember<'db>>,
    uncertain_members: Vec<usize>,
    complete: bool,
    java: bool,
    interface: bool,
}

#[salsa::tracked(lru = 2048, returns(clone))]
fn supertype_members<'db>(
    db: &'db dyn Db,
    key: SupertypeKey<'db>,
) -> Arc<ResolvedSupertypeMembers<'db>> {
    let (view, ty) = (key.view(db), key.ty(db));
    let Some(base) = class_of(db, ty) else {
        return Arc::new(ResolvedSupertypeMembers {
            members: Vec::new(),
            uncertain_members: Vec::new(),
            complete: false,
            java: false,
            interface: false,
        });
    };
    let mut read = read_members(
        db,
        view,
        base,
        &supertype_arguments(db, view, ty),
        supertype_outer(db, ty),
    );
    let delegated = delegated_members(db, view, ty, &read.members, &mut read.complete);
    let mut uncertain_members = Vec::new();
    for d in delegated {
        let pos = read.members.len();
        if d.uncertain {
            uncertain_members.push(pos);
        }
        read.members.push(d.member);
    }
    Arc::new(ResolvedSupertypeMembers {
        members: read.members,
        uncertain_members,
        complete: read.complete,
        java: read.java,
        interface: read.interface,
    })
}

fn class_of<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<TypeId<'db>> {
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => Some(*base),
        _ => None,
    }
}

fn supertype_outer<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<Type<'db>> {
    match ty.kind(db) {
        TypeKind::Applied { outer, .. } => *outer,
        _ => None,
    }
}

/// The arguments of the class type `ty`. A raw Java supertype leaves its
/// variables, which no Kotlin type equals, so a signature naming one stays
/// uncertain.
fn supertype_arguments<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
) -> Vec<Type<'db>> {
    let TypeKind::Applied { base, args, .. } = ty.kind(db) else {
        return Vec::new();
    };
    let parameters = vlie_declaration_index::type_decl_in(db, view, *base)
        .type_params(db)
        .len();
    let arguments = type_args_as_types(db, *base, args);
    if arguments.len() < parameters {
        vec![Type::new_error(db); parameters]
    } else {
        arguments
    }
}

#[cfg(test)]
mod tests {
    use vlie_declaration_index::{declared_nested_type_id_in, resolve_type_id_in_view};
    use vlie_salsa::TestDb;

    use super::*;

    #[test]
    fn inner_class_override_substitutes_enclosing_supertype_arguments() {
        let (mut db, sf) = TestDb::single_kotlin(
            "open class Outer<T> {\n\
                 abstract inner class Base {\n\
                     abstract fun f(t: T)\n\
                 }\n\
             }\n\
             class Sub<U> : Outer<U>() {\n\
                 inner class D : Base() {\n\
                     override fun f(t: U) {}\n\
                 }\n\
             }",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, sf.file_id(db));
        let sub_id = resolve_type_id_in_view(db, view, "", "Sub").expect("Sub");
        let d_id = declared_nested_type_id_in(db, view, sub_id, "D").expect("Sub.D");
        let table = override_table(db, view, d_id);

        assert!(table.complete);
        let f_pos = table
            .declared
            .iter()
            .position(|m| m.name.as_str() == "f")
            .expect("declared f");
        assert!(
            !table.overrides[f_pos].overridden.is_empty(),
            "D.f(t: U) must override Outer<T>.Base.f(t: T) after outer substitution: {table:?}"
        );
        assert!(!table.overrides[f_pos].uncertain);
        let f_slot = table
            .slots
            .iter()
            .find(|s| {
                s.members
                    .iter()
                    .any(|&p| table.inherited[p].name.as_str() == "f")
            })
            .expect("inherited f slot");
        assert!(f_slot.declared);
        assert!(!f_slot.uncertain);
    }

    #[test]
    fn delegated_overloads_with_class_and_function_params_stay_complete() {
        let (mut db, sf) = TestDb::single_kotlin(
            "interface Log {\n\
                 fun log(m: String)\n\
                 fun log(m: () -> String)\n\
             }\n\
             class Impl(l: Log) : Log by l",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, sf.file_id(db));
        let impl_id = resolve_type_id_in_view(db, view, "", "Impl").expect("Impl");
        let table = override_table(db, view, impl_id);

        assert!(
            table.complete,
            "delegating overloads with String vs () -> String must keep table.complete"
        );
        assert_eq!(table.delegated.len(), 2);
        assert!(table.delegated.iter().all(|d| !d.ambiguous && !d.uncertain));
    }

    #[test]
    fn generic_extension_property_and_primitive_vararg_override_match() {
        let mut db = TestDb::new();
        db.add_java("package p; public abstract class Base { public abstract void f(int... xs); }");
        let (_, kt_file) = db.add_kotlin(
            "interface HasExt {\n\
                 val <T> T.prop: T\n\
             }\n\
             class Sub : p.Base(), HasExt {\n\
                 override fun f(vararg xs: Int) {}\n\
                 override val <U> U.prop: U get() = this\n\
             }",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, kt_file);
        let sub_id = resolve_type_id_in_view(db, view, "", "Sub").expect("Sub");
        let table = override_table(db, view, sub_id);

        let prop_pos = table
            .declared
            .iter()
            .position(|m| m.name.as_str() == "prop" && m.property)
            .expect("declared prop");
        assert!(
            !table.overrides[prop_pos].overridden.is_empty(),
            "override val <U> U.prop: U must override val <T> T.prop: T"
        );

        let f_pos = table
            .declared
            .iter()
            .position(|m| m.name.as_str() == "f")
            .expect("declared f");
        assert!(
            !table.overrides[f_pos].overridden.is_empty(),
            "override fun f(vararg xs: Int) must override Java void f(int... xs)"
        );

        let int_array_id =
            vlie_declaration_index::kotlin_builtin_type_id_in_view(db, view, "IntArray").expect("IntArray");
        let int_array = Type::new(
            db,
            TypeKind::Applied {
                base: int_array_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let elem = vlie_type_views::kotlin_view::array_element(db, view, int_array)
            .expect("IntArray unwraps to Int");
        assert_eq!(
            vlie_type_views::kotlin_view::primitive_of(db, elem),
            Some(vlie_type_model::PrimitiveType::Int)
        );
    }

    #[test]
    fn uncertain_delegated_conflict_propagates_to_slot_and_subclass() {
        let (mut db, sf) = TestDb::single_kotlin(
            "interface A {\n\
                 fun f(s: String)\n\
             }\n\
             interface B {\n\
                 fun f(s: String)\n\
             }\n\
             open class C(a: A, b: B) : A by a, B by b {\n\
                 fun f(s: Missing) {}\n\
             }\n\
             class Sub(a: A, b: B) : C(a, b)",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, sf.file_id(db));

        let c_id = resolve_type_id_in_view(db, view, "", "C").expect("C");
        let c_table = override_table(db, view, c_id);
        assert!(c_table.complete);
        let delegated_f = c_table
            .delegated
            .iter()
            .find(|d| d.member.name.as_str() == "f")
            .expect("delegated f on C");
        assert!(delegated_f.ambiguous);
        assert!(
            delegated_f.uncertain,
            "unresolved own overload must mark delegated conflict uncertain"
        );
        let c_f_slot = c_table
            .slots
            .iter()
            .find(|s| {
                s.members
                    .iter()
                    .any(|&p| c_table.inherited[p].name.as_str() == "f")
            })
            .expect("inherited f slot on C");
        assert!(
            c_f_slot.uncertain,
            "uncertain delegated member must mark the matching slot uncertain on C"
        );

        let c_super = supertype_members(
            db,
            SupertypeKey::new(db, view, declared_type(db, view, c_id)),
        );
        assert!(
            !c_super.uncertain_members.is_empty(),
            "supertype_members must preserve uncertain delegated members for subclasses"
        );

        let sub_id = resolve_type_id_in_view(db, view, "", "Sub").expect("Sub");
        let sub_table = override_table(db, view, sub_id);
        assert!(sub_table.complete);
        let sub_f_slot = sub_table
            .slots
            .iter()
            .find(|s| {
                s.members.iter().any(|&p| {
                    let m = &sub_table.inherited[p];
                    m.name.as_str() == "f"
                        && m.parameters.first().is_some_and(|param| param.ty.is_some())
                })
            })
            .expect("inherited f(String) slot on Sub");
        assert!(
            sub_f_slot.uncertain,
            "uncertain delegated member inherited from C must mark Sub's slot uncertain"
        );
    }
}
