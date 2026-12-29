// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The direct supertypes an unqualified Kotlin `super` access can mean, as
//! kotlinc's `findTypesForSuperCandidates` picks them.

use rustc_hash::FxHashSet;
use vlie_def::{ClassViewKey, MemberDeclKind, Modifiers, Name, Visibility};
use vlie_salsa::{Db, DeclOrigin, Language, TypeId, WellKnownType};
use vlie_types::{Nullability, Type, TypeKind};

use crate::abstract_members::{inherited_method_closure, source_class};

/// How an access through `super` reads its member name.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SuperAccess {
    /// `super.name(...)`, with the number of arguments it passes.
    Call {
        /// Value arguments, a trailing lambda among them.
        arguments: usize,
    },
    /// `super.name`.
    Property,
}

impl SuperAccess {
    /// Whether the access is a call of one of `Any`'s methods.
    fn calls_any_method(self, name: &str) -> bool {
        matches!(
            (self, name),
            (Self::Call { arguments: 0 }, "hashCode" | "toString")
                | (Self::Call { arguments: 1 }, "equals")
        )
    }
}

/// What a supertype's member scope holds under a name.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Scope {
    /// At least one member with an implementation.
    Concrete,
    /// Abstract members only.
    Abstract,
}

/// What one declaration of a name can override or be overridden by.
#[derive(Clone, Debug)]
enum MemberSig {
    /// A property or a field.
    Property,
    /// A function, by its parameter erasures, `None` when one can't be read.
    Method(Option<Box<[String]>>),
}

impl MemberSig {
    fn matches(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Property, Self::Property) => true,
            (Self::Method(Some(a)), Self::Method(Some(b))) => a == b,
            _ => false,
        }
    }
}

/// One declaration of the name in a supertype's hierarchy.
#[derive(Clone, Debug)]
struct Declaration<'db> {
    owner: TypeId<'db>,
    signature: MemberSig,
    is_abstract: bool,
    is_private: bool,
}

/// The supertypes among `direct`, a class's direct supertypes, whose member
/// `name` an unqualified `super` access can reach, in their order. Two or
/// more make the access ambiguous.
///
/// A lone supertype is the answer as it stands. Of several, one that another
/// of them extends is dropped, and then one whose scope holds an
/// implementation is preferred over one that only declares the name. A
/// call of one of `Any`'s methods never falls back to an abstract
/// declaration of an interface: with nothing else to reach, it means `Any`,
/// also from a lone supertype.
pub fn kotlin_super_candidates<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    direct: &[TypeId<'db>],
    name: &Name,
    access: SuperAccess,
) -> Vec<TypeId<'db>> {
    let calls_any_method = access.calls_any_method(name.as_str());
    if direct.len() <= 1 && !calls_any_method {
        return direct.to_vec();
    }
    let mut having = Vec::new();
    for &supertype in direct {
        if let Some(scope) = scope(db, view, supertype, name, access) {
            having.push((supertype, scope));
        }
    }
    // A supertype another listed one extends is no choice of its own: the
    // other's member stands for it, abstract or not.
    let extended: FxHashSet<TypeId<'db>> = having
        .iter()
        .flat_map(|&(supertype, _)| {
            let ty = Type::new(
                db,
                TypeKind::Applied {
                    base: supertype,
                    args: Box::default(),
                    outer: None,
                },
                Nullability::NotNull,
            );
            crate::parameterized_supertypes(db, view, ty)
                .iter()
                .filter_map(|above| match above.kind(db) {
                    TypeKind::Applied { base, .. } if *base != supertype => Some(*base),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
        .collect();
    let (concrete, declared): (Vec<_>, Vec<_>) = having
        .iter()
        .filter(|&&(supertype, _)| !extended.contains(&supertype))
        .partition(|&&(_, scope)| scope == Scope::Concrete);
    let concrete: Vec<_> = concrete.into_iter().map(|&(t, _)| t).collect();
    let mut declared: Vec<_> = declared.into_iter().map(|&(t, _)| t).collect();
    if !concrete.is_empty() {
        return concrete;
    }
    if calls_any_method {
        declared.retain(|&t| !inherited_method_closure(db, view, t).is_interface(t));
        if declared.is_empty() {
            return vlie_def::resolve_type_id_in_view(db, view, "java.lang", "Object")
                .into_iter()
                .collect();
        }
    }
    declared
}

/// Read `start`'s scope for `name`: its own declarations and the inherited
/// ones no subtype of their owner overrides, private ones among them, as
/// kotlinc checks visibility only after it has picked the supertype. `None`
/// when it holds none, or when a supertype that can't be read might hold the
/// implementation.
fn scope<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    start: TypeId<'db>,
    name: &Name,
    access: SuperAccess,
) -> Option<Scope> {
    let set = inherited_method_closure(db, view, start);
    let start_is_interface = set.is_interface(start);
    let calls_any_method = access.calls_any_method(name.as_str());
    let mut found: Vec<Declaration<'db>> = Vec::new();
    for &owner in &set.order {
        let is_any = owner.is(db, WellKnownType::JavaLangObject);
        // An interface's scope takes no implementation from `Any`.
        if is_any && start_is_interface {
            continue;
        }
        let decl = vlie_def::type_decl_in(db, view, owner);
        for member in decl.members_named_in(db, Language::Kotlin, name).iter() {
            if member.modifiers.contains(Modifiers::STATIC) {
                continue;
            }
            let mut is_abstract = member.modifiers.contains(Modifiers::ABSTRACT);
            let signature = match &member.kind {
                MemberDeclKind::Method { params, .. } if access != SuperAccess::Property => {
                    // `java.lang.Object` stands for `Any`, which has only
                    // these three of its methods.
                    let call = SuperAccess::Call {
                        arguments: params.len(),
                    };
                    if is_any && !call.calls_any_method(name.as_str()) {
                        continue;
                    }
                    MemberSig::Method(crate::member_parameters::erased_parameter_names(
                        db,
                        view,
                        start,
                        owner,
                        member.member_index,
                    ))
                }
                MemberDeclKind::Property {
                    has_custom_getter,
                    has_custom_setter,
                    ..
                } if !calls_any_method => {
                    // A source interface's property without an accessor body
                    // is abstract without saying so.
                    is_abstract |= set.is_interface(owner)
                        && matches!(owner.origin(db), DeclOrigin::Source(_))
                        && !has_custom_getter
                        && !has_custom_setter;
                    MemberSig::Property
                }
                MemberDeclKind::Field { .. } if !calls_any_method && !is_any => MemberSig::Property,
                _ => continue,
            };
            found.push(Declaration {
                owner,
                signature,
                is_abstract,
                is_private: member.visibility == Visibility::Private,
            });
        }
    }
    // A class that delegates an interface implements each of its members
    // (`class C(i: I) : I by i`).
    let mut delegated = Vec::new();
    for &owner in &set.order {
        for interface in delegated_interfaces(db, view, owner) {
            for d in &found {
                if !d.is_private
                    && !d.owner.is(db, WellKnownType::JavaLangObject)
                    && set.reaches(interface, d.owner)
                    && !found
                        .iter()
                        .any(|own| own.owner == owner && own.signature.matches(&d.signature))
                {
                    delegated.push(Declaration {
                        owner,
                        signature: d.signature.clone(),
                        is_abstract: false,
                        is_private: false,
                    });
                }
            }
        }
    }
    found.extend(delegated);
    let overridden = |d: &Declaration<'db>| {
        found.iter().any(|other| {
            other.owner != d.owner
                && !other.is_private
                && other.signature.matches(&d.signature)
                && (d.owner.is(db, WellKnownType::JavaLangObject)
                    || set.reaches(other.owner, d.owner))
        })
    };
    let mut visible = found.iter().filter(|d| !overridden(d)).peekable();
    visible.peek()?;
    if visible.any(|d| !d.is_abstract) {
        Some(Scope::Concrete)
    } else {
        set.complete.then_some(Scope::Abstract)
    }
}

/// The interfaces the class `owner` delegates to an expression.
pub(crate) fn delegated_interfaces<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
) -> Vec<TypeId<'db>> {
    let item = match owner.origin(db) {
        DeclOrigin::Source(_) => source_class(db, view, owner),
        DeclOrigin::Local { .. } => vlie_hir::local_class_item(db, owner),
        _ => None,
    };
    item.map_or_else(Vec::new, |item| {
        item.delegates
            .iter()
            .filter_map(|delegate| {
                vlie_resolve::resolve_type_ref_in_class_in(db, view, owner, delegate)
            })
            .collect()
    })
}
