// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The direct supertypes an unqualified Kotlin `super` access can mean, as
//! kotlinc's `findTypesForSuperCandidates` picks them.

use rustc_hash::FxHashSet;
use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::MemberDeclKind;
use vlie_item_tree::{Modifiers, Name, Visibility};
use vlie_salsa::{Db, DeclOrigin, FileId, Language, TypeId, WellKnownType};
use vlie_type_model::{Nullability, Type, TypeKind};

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
    member: (TypeId<'db>, u32),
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
            vlie_type_hierarchy::supertypes::parameterized_supertypes(db, view, ty)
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
            return vlie_declaration_index::resolve_type_id_in_view(db, view, "java.lang", "Object")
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
    let (visible, complete) = effective_declarations(db, view, start, name, access, None);
    if visible.is_empty() {
        return None;
    }
    // For a call, methods take precedence over properties; a concrete property
    // must not hide an abstract method of the same name.
    let has_method = matches!(access, SuperAccess::Call { .. })
        && visible
            .iter()
            .any(|d| matches!(d.signature, MemberSig::Method(_)));
    let concrete = if has_method {
        visible
            .iter()
            .any(|d| matches!(d.signature, MemberSig::Method(_)) && !d.is_abstract)
    } else {
        visible.iter().any(|d| !d.is_abstract)
    };
    if concrete {
        Some(Scope::Concrete)
    } else {
        complete.then_some(Scope::Abstract)
    }
}

/// Whether a property or field of `owner` may be invoked via `super.name(...)`
/// (its type is a function type, a type with an `invoke` method, or an
/// omitted/unresolvable type that may still be callable).
fn property_may_be_callable<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    decl: &vlie_declaration_index::TypeDecl,
    member_index: u32,
) -> bool {
    let Some(type_ref) = decl
        .kotlin_return_type(member_index)
        .or_else(|| decl.member_type_ref(db, member_index))
        .or_else(|| {
            let cls = match owner.origin(db) {
                DeclOrigin::Source(_) => source_class(db, view.declared(), owner),
                DeclOrigin::Local { .. } => vlie_hir_queries::local_class_item(db, owner),
                _ => None,
            }?;
            match cls.members.get(member_index as usize)? {
                vlie_item_tree::MemberItem::Property(p) => p.type_ref.clone(),
                vlie_item_tree::MemberItem::Field(f) => Some(f.type_ref.clone()),
                _ => None,
            }
        })
    else {
        return true;
    };
    match type_ref.unannotated() {
        vlie_item_tree::TypeRef::Function { .. }
        | vlie_item_tree::TypeRef::TypeVariable { .. }
        | vlie_item_tree::TypeRef::Error => true,
        vlie_item_tree::TypeRef::Primitive(_) | vlie_item_tree::TypeRef::Array { .. } => false,
        vlie_item_tree::TypeRef::Named { .. } => {
            let Some(tid) = vlie_name_resolution::resolve_type_ref_in_class_in(db, view, owner, &type_ref)
            else {
                // May be a type parameter or typealias to a function type.
                return true;
            };
            let fqn = tid.fqn_ref(db);
            if matches!(
                fqn.package.as_str(),
                "kotlin" | "kotlin.coroutines" | "kotlin.jvm.functions" | "kotlin.reflect"
            ) && fqn.class_path.last().is_some_and(|n| {
                let s = n.as_str();
                s.starts_with("Function")
                    || s.starts_with("SuspendFunction")
                    || s.starts_with("KFunction")
                    || s.starts_with("KSuspendFunction")
            }) {
                return true;
            }
            let invoke = Name::new("invoke");
            let closure = inherited_method_closure(db, view, tid);
            closure.order.iter().any(|&c| {
                vlie_declaration_index::type_decl_in(db, view, c)
                    .members_named_in(db, Language::Kotlin, &invoke)
                    .iter()
                    .any(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
            })
        }
        _ => true,
    }
}

/// Whether the selected member has an implementation in the effective
/// supertype scope. None means the hierarchy or signature is incomplete.
pub fn super_member_implementation<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from_file: vlie_salsa::FileId,
    start: TypeId<'db>,
    member: vlie_hir_queries::MemberId<'db>,
    name: &Name,
    access: SuperAccess,
) -> Option<bool> {
    let vlie_hir_queries::MemberId {
        owner,
        index: member_index,
    } = member;
    let (visible, complete) =
        effective_declarations(db, view, start, name, access, Some(from_file));
    let signature = match access {
        SuperAccess::Call { .. } => {
            let erasures = vlie_type_relations::member_parameters::erased_parameter_names(
                db,
                view,
                start,
                owner,
                member_index,
            );
            // A processor-generated member can name a method of a delegate
            // type that the receiver does not extend. Its effective declaration
            // retains the method identity and substituted signature.
            let erasures = erasures.or_else(|| {
                let mut signatures = visible.iter().filter_map(|d| {
                    if d.member != (owner, member_index) {
                        return None;
                    }
                    match &d.signature {
                        MemberSig::Method(Some(erasures)) => Some(erasures),
                        _ => None,
                    }
                });
                let first = signatures.next()?;
                signatures.all(|s| s == first).then(|| (*first).clone())
            })?;
            MemberSig::Method(Some(erasures))
        }
        SuperAccess::Property => MemberSig::Property,
    };
    let mut matching = visible.iter().filter(|d| d.signature.matches(&signature));
    let first = matching.next()?;
    if std::iter::once(first)
        .chain(matching)
        .any(|d| !d.is_abstract && (!d.is_private || d.member == (owner, member_index)))
    {
        Some(true)
    } else if complete
        && visible
            .iter()
            .any(|d| d.is_abstract && d.signature.matches(&signature))
        && !visible
            .iter()
            .any(|d| matches!(d.signature, MemberSig::Method(None)))
    {
        Some(false)
    } else {
        None
    }
}

/// The effective declarations of a name include concrete implementations
/// introduced by Kotlin class delegation.
fn effective_declarations<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    start: TypeId<'db>,
    name: &Name,
    access: SuperAccess,
    from: Option<FileId>,
) -> (Vec<Declaration<'db>>, bool) {
    let set = inherited_method_closure(db, view, start);
    let start_is_interface = set.is_interface(start);
    let language = from
        .and_then(|file| db.lookup_file(file))
        .map_or(Language::Kotlin, |file| file.language(db));
    let calls_any_method = language.is_kotlin() && access.calls_any_method(name.as_str());
    let mut found: Vec<Declaration<'db>> = Vec::new();
    for &owner in &set.order {
        let is_any = owner.is(db, WellKnownType::JavaLangObject);
        // An interface's scope takes no implementation from `Any`.
        if language.is_kotlin() && is_any && start_is_interface {
            continue;
        }
        if matches!(
            owner.origin(db),
            DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
        ) && access != SuperAccess::Property
        {
            for method in set
                .methods
                .iter()
                .filter(|method| method.owner == owner && method.name == *name && !method.is_static)
            {
                found.push(Declaration {
                    owner,
                    member: (owner, method.index),
                    signature: MemberSig::Method(method.erasures.clone()),
                    is_abstract: method.is_abstract,
                    is_private: method.visibility == Visibility::Private,
                });
            }
        }
        let decl = vlie_declaration_index::type_decl_in(db, view, owner);
        for member in decl.members_named_in(db, language, name).iter() {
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
                    if language.is_kotlin() && is_any && !call.calls_any_method(name.as_str()) {
                        continue;
                    }
                    MemberSig::Method(vlie_type_relations::member_parameters::erased_parameter_names(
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
                } if !calls_any_method
                    && (!matches!(access, SuperAccess::Call { .. })
                        || property_may_be_callable(
                            db,
                            view,
                            owner,
                            &decl,
                            member.member_index,
                        )) =>
                {
                    // A source interface's property without an accessor body
                    // is abstract without saying so.
                    is_abstract |= set.is_interface(owner)
                        && matches!(owner.origin(db), DeclOrigin::Source(_))
                        && !has_custom_getter
                        && !has_custom_setter;
                    MemberSig::Property
                }
                MemberDeclKind::Field { .. }
                    if !calls_any_method
                        && !is_any
                        && (!matches!(access, SuperAccess::Call { .. })
                            || property_may_be_callable(
                                db,
                                view,
                                owner,
                                &decl,
                                member.member_index,
                            )) =>
                {
                    MemberSig::Property
                }
                _ => continue,
            };
            found.push(Declaration {
                owner,
                member: (owner, member.member_index),
                signature,
                is_abstract,
                is_private: member.visibility == Visibility::Private,
            });
        }
        if language.is_kotlin()
            && matches!(access, SuperAccess::Call { .. })
            && let Some(java) = vlie_type_views::kotlin_view::mapped_java_member_class(db, view, owner)
        {
            let decl = vlie_declaration_index::type_decl_in(db, view, java);
            for member in decl.members_named_in(db, Language::Java, name).iter() {
                if !crate::mapped_super::mapped_java_super_member(
                    db,
                    view,
                    owner,
                    java,
                    member.member_index,
                ) {
                    continue;
                }
                found.push(Declaration {
                    owner,
                    member: (java, member.member_index),
                    signature: MemberSig::Method(
                        vlie_type_relations::member_parameters::erased_parameter_names(
                            db,
                            view,
                            start,
                            java,
                            member.member_index,
                        ),
                    ),
                    is_abstract: member.modifiers.contains(Modifiers::ABSTRACT),
                    is_private: false,
                });
            }
        }
    }
    // A class that delegates an interface implements each of its members
    // (`class C(i: I) : I by i`).
    let mut delegated = Vec::new();
    if !found.is_empty() {
        for &owner in &set.order {
            if delegated_interfaces(db, view, owner).is_empty() {
                continue;
            }
            for d in &found {
                if crate::override_table::delegates_member(db, view, owner, d.member) {
                    delegated.push(Declaration {
                        owner,
                        signature: d.signature.clone(),
                        is_abstract: false,
                        ..*d
                    });
                }
            }
        }
    }
    if let Some(from) = from {
        for &owner in &set.order {
            for method in crate::delegates::delegated_methods(db, from, owner) {
                if method.name == *name && matches!(access, SuperAccess::Call { .. }) {
                    delegated.push(Declaration {
                        owner,
                        member: (method.owner, method.index),
                        signature: MemberSig::Method(Some(method.erasures)),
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
    let visible = found.iter().filter(|d| !overridden(d)).cloned().collect();
    (visible, set.complete)
}

/// The interfaces the class `owner` delegates to an expression.
pub fn delegated_interfaces<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
) -> Vec<TypeId<'db>> {
    let item = match owner.origin(db) {
        DeclOrigin::Source(_) => source_class(db, view.declared(), owner),
        DeclOrigin::Local { .. } => vlie_hir_queries::local_class_item(db, owner),
        _ => None,
    };
    item.map_or_else(Vec::new, |item| {
        item.delegates
            .iter()
            .filter_map(|delegate| {
                vlie_name_resolution::resolve_type_ref_in_class_in(db, view.declared(), owner, delegate)
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use vlie_declaration_index::resolve_type_id_in_view;
    use vlie_salsa::TestDb;

    use super::*;

    #[test]
    fn call_scope_prefers_abstract_method_over_concrete_property_of_same_name() {
        let (mut db, sf) = TestDb::single_kotlin(
            "interface Base {\n\
                 fun f()\n\
                 val f: () -> Unit get() = {}\n\
             }",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, sf.file_id(db));
        let base_id = resolve_type_id_in_view(db, view, "", "Base").expect("Base");
        let name = Name::new("f");

        assert_eq!(
            scope(db, view, base_id, &name, SuperAccess::Call { arguments: 0 }),
            Some(Scope::Abstract),
            "concrete callable property must not hide abstract method of the same name"
        );
        assert_eq!(
            scope(db, view, base_id, &name, SuperAccess::Property),
            Some(Scope::Concrete)
        );
    }

    #[test]
    fn property_may_be_callable_distinguishes_callable_and_plain_properties() {
        let (mut db, sf) = TestDb::single_kotlin(
            "class Plain\n\
             class Invokable { operator fun invoke() {} }\n\
             class Holder {\n\
                 val plain: Plain = Plain()\n\
                 val num: Int = 0\n\
                 val fn: () -> Unit = {}\n\
                 val inv: Invokable = Invokable()\n\
             }",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, sf.file_id(db));
        let holder = resolve_type_id_in_view(db, view, "", "Holder").expect("Holder");
        let decl = vlie_declaration_index::type_decl_in(db, view, holder);
        let check = |prop: &str| {
            let member = decl
                .members_named_in(db, Language::Kotlin, &Name::new(prop))
                .iter()
                .next()
                .expect(prop);
            property_may_be_callable(db, view, holder, &decl, member.member_index)
        };

        assert!(!check("plain"));
        assert!(!check("num"));
        assert!(check("fn"));
        assert!(check("inv"));
    }
}
