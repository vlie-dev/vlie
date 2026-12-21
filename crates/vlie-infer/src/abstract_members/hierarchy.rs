// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Class-view-specific signatures shared by declaration checks.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use vlie_def::{ClassKind, ClassViewKey, DeclKind, MemberDeclKind, Modifiers, Name, Visibility};
use vlie_salsa::{Db, DeclOrigin, TypeId, WellKnownType};

use super::source_class;

/// One method declared or inherited by a class, identified within its owner.
#[derive(Clone, Debug, PartialEq, Eq, salsa::SalsaValue)]
pub struct InheritedMethod<'db> {
    /// Declaring class or interface.
    pub owner: TypeId<'db>,
    /// Member index within the declaration.
    pub index: u32,
    /// Simple method name.
    // SAFETY: Name owns its string bytes independently of the database.
    #[salsa_value(unsafe(prove_safe_to_retain_manually))]
    pub name: Name,
    /// Parameter erasures as seen from the root, absent if unresolved.
    pub erasures: Option<Box<[String]>>,
    /// Declared modifiers.
    // SAFETY: Modifiers is a copyable integer bit set.
    #[salsa_value(unsafe(prove_safe_to_retain_manually))]
    pub modifiers: Modifiers,
    /// Includes implicit abstraction in interfaces.
    pub is_abstract: bool,
    /// Whether this is a class method.
    pub is_static: bool,
    /// Effective visibility.
    // SAFETY: Visibility is a fieldless enum with no database references.
    #[salsa_value(unsafe(prove_safe_to_retain_manually))]
    pub visibility: Visibility,
    /// Whether the last parameter is variable arity.
    pub varargs: bool,
    /// Whether the declaration has method type parameters.
    pub is_generic: bool,
}

/// What a type of the closure is, as far as abstract methods go.
#[derive(Copy, Clone, Debug, PartialEq, Eq, salsa::SalsaValue)]
pub(super) enum Shape {
    Interface,
    AbstractClass,
    Class,
}

#[salsa::interned(debug)]
pub(crate) struct ClosureKey<'db> {
    #[returns(clone)]
    view: ClassViewKey<'db>,
    #[returns(clone)]
    class: TypeId<'db>,
}

/// The declarations visible to one class in a compilation's class view.
#[derive(Debug, PartialEq, Eq, salsa::SalsaValue)]
pub struct InheritedMethodClosure<'db> {
    /// Root first, then superclass and interfaces in depth-first order.
    pub order: Vec<TypeId<'db>>,
    /// Visible declarations, last declared first within each owner.
    pub methods: Vec<InheritedMethod<'db>>,
    /// All written supertypes resolved and diamond arguments are settled.
    pub complete: bool,
    pub(super) shapes: Vec<(TypeId<'db>, Shape)>,
    edges: Vec<(TypeId<'db>, Vec<TypeId<'db>>)>,
}

impl<'db> InheritedMethodClosure<'db> {
    pub(super) fn direct(&self, owner: TypeId<'db>) -> &[TypeId<'db>] {
        self.edges
            .iter()
            .find(|(t, _)| *t == owner)
            .map_or(&[], |(_, edges)| edges)
    }

    pub(super) fn reaches(&self, owner: TypeId<'db>, target: TypeId<'db>) -> bool {
        let mut stack = vec![owner];
        let mut seen = FxHashSet::default();
        while let Some(t) = stack.pop() {
            if t == target {
                return true;
            }
            if seen.insert(t) {
                stack.extend_from_slice(self.direct(t));
            }
        }
        false
    }

    /// The order javac's overload lint visits owners: superclass first,
    /// then interfaces from last declared to first.
    pub fn overload_order(&self) -> impl Iterator<Item = TypeId<'db>> + '_ {
        let mut stack: Vec<_> = self.order.first().copied().into_iter().collect();
        let mut seen = FxHashSet::default();
        std::iter::from_fn(move || {
            while let Some(owner) = stack.pop() {
                if !seen.insert(owner) {
                    continue;
                }
                let direct = self.direct(owner);
                let first_interface = direct
                    .iter()
                    .take_while(|&&id| !self.is_interface(id))
                    .count();
                stack.extend_from_slice(&direct[first_interface..]);
                stack.extend(direct[..first_interface].iter().rev().copied());
                return Some(owner);
            }
            None
        })
    }

    /// Whether the given declaration belongs to an interface.
    pub fn is_interface(&self, owner: TypeId<'db>) -> bool {
        self.shapes.contains(&(owner, Shape::Interface))
    }
}

/// Read the shared closure. Pairwise checks can use known declarations even
/// when other supertypes are missing. Absence checks require completeness.
pub fn inherited_method_closure<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
) -> Arc<InheritedMethodClosure<'db>> {
    inherited_methods(db, ClosureKey::new(db, view, class))
}

pub(crate) fn set_memo_capacity(db: &mut dyn Db, budget: vlie_common::MemoBudget) {
    if let Some(cap) = budget.capacity(512, 32) {
        inherited_methods::set_lru_capacity(db, cap);
    }
}

#[salsa::tracked(lru = 512, returns(clone))]
fn inherited_methods<'db>(
    db: &'db dyn Db,
    key: ClosureKey<'db>,
) -> Arc<InheritedMethodClosure<'db>> {
    let (view, class) = (key.view(db), key.class(db));
    let mut complete = true;
    let mut edges = Vec::new();
    let mut order = Vec::new();
    let mut seen = FxHashSet::default();
    let mut stack = vec![class];
    while let Some(t) = stack.pop() {
        if !seen.insert(t) {
            continue;
        }
        order.push(t);
        let supers = known_supertypes(db, view, t);
        complete &= supers.complete;
        stack.extend(supers.ids.iter().copied().rev());
        edges.push((t, supers.ids));
    }
    if let Some(object) = vlie_def::resolve_type_id_in_view(db, view, "java.lang", "Object")
        && !seen.contains(&object)
    {
        order.push(object);
    }
    let package_of = |tid: TypeId<'db>| match tid.origin(db) {
        DeclOrigin::Anonymous { file, .. } | DeclOrigin::Local { file, .. } => db
            .lookup_file(file)
            .and_then(|sf| vlie_def::queries::file_header(db, sf).package.clone())
            .map(|p| {
                p.segments()
                    .iter()
                    .map(Name::as_str)
                    .collect::<Vec<_>>()
                    .join(".")
                    .into()
            })
            .unwrap_or_default(),
        _ => tid.fqn(db).package,
    };
    let package = package_of(class);
    let mut methods: Vec<InheritedMethod<'db>> = Vec::new();
    let mut shapes: Vec<(TypeId<'db>, Shape)> = Vec::new();
    let mut class_is_interface = false;
    for &t in &order {
        let Some((shape, own)) = declared_methods(db, view, class, t) else {
            complete = false;
            continue;
        };
        shapes.push((t, shape));
        if t == class {
            class_is_interface = shape == Shape::Interface;
        }
        // An interface has no superclass: its members include only the
        // public methods of `Object`, which it declares implicitly (JLS
        // 9.2), so an interface's `finalize()` overrides nothing.
        let object_seen_by_interface =
            class_is_interface && t != class && t.is(db, WellKnownType::JavaLangObject);
        // JLS 8.4.8: a private method is never inherited, a static
        // interface method neither, and a package-private one only within
        // its package.
        methods.extend(own.into_iter().filter(|m| {
            t == class
                || !(m.visibility == Visibility::Private
                    || shape == Shape::Interface && m.is_static
                    || m.visibility == Visibility::PackagePrivate && package_of(t) != package
                    || object_seen_by_interface && m.visibility != Visibility::Public)
        }));
    }
    Arc::new(InheritedMethodClosure {
        order,
        methods,
        shapes,
        complete,
        edges,
    })
}

/// Keep resolved branches even when another direct supertype is unknown.
fn known_supertypes<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    t: TypeId<'db>,
) -> crate::supertypes::DirectSupertypes<'db> {
    let mut supers = crate::supertypes::resolve_direct_supertypes(db, view, t);
    if supers
        .ids
        .iter()
        .any(|&s| vlie_def::type_decl_in(db, view, s).kind(db) == DeclKind::Error)
    {
        supers.complete = false;
    }
    if !supers.complete {
        return supers;
    }
    let item = match t.origin(db) {
        DeclOrigin::Source(_) => source_class(db, view, t),
        DeclOrigin::Local { .. } => vlie_hir::local_class_item(db, t),
        _ => None,
    };
    // javac drops a supertype a class names in the wrong clause once it
    // reports it (`no.intf.expected.here`, `intf.expected.here`), so it
    // brings no method with it.
    let Some(item) = item.filter(|i| i.kind == ClassKind::Class) else {
        return supers;
    };
    let is_interface = |s: TypeId<'db>| {
        matches!(
            vlie_def::type_decl_in(db, view, s).kind(db),
            DeclKind::Interface | DeclKind::AnnotationDecl
        )
    };
    let first_interface = supers.ids.len().saturating_sub(item.interfaces.len());
    supers.ids = supers
        .ids
        .into_iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let valid = if i < first_interface {
                item.superclass.is_none() || !is_interface(s)
            } else {
                is_interface(s)
            };
            valid.then_some(s)
        })
        .collect();
    supers
}

/// What kind of type `t` is, and the methods it declares, last declared
/// first, as javac's scope lists them, each read as a member of `class`.
/// `None` when `t`'s declaration can't be read.
fn declared_methods<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    t: TypeId<'db>,
) -> Option<(Shape, Vec<InheritedMethod<'db>>)> {
    let erasures =
        |index| crate::member_parameters::erased_parameter_names(db, view, class, t, index);
    let from_items =
        |kind: ClassKind, modifiers: Modifiers, items: Vec<(u32, vlie_def::FunctionItem)>| {
            let shape = class_shape(kind, modifiers);
            let methods = items
                .into_iter()
                .rev()
                .map(|(index, f)| InheritedMethod {
                    modifiers: f.modifiers,
                    is_generic: !f.type_params.is_empty(),
                    varargs: f
                        .params
                        .last()
                        .is_some_and(|p| p.modifiers.contains(Modifiers::VARARG)),
                    owner: t,
                    index,
                    erasures: erasures(index),
                    is_abstract: match shape {
                        Shape::Interface => {
                            !f.modifiers.contains(Modifiers::DEFAULT)
                                && !f.modifiers.contains(Modifiers::STATIC)
                                && f.visibility != Visibility::Private
                                && !f.has_body
                        }
                        _ => f.modifiers.contains(Modifiers::ABSTRACT),
                    },
                    is_static: f.modifiers.contains(Modifiers::STATIC),
                    visibility: if kind.members_are_implicitly_public()
                        && f.visibility == Visibility::PackagePrivate
                    {
                        Visibility::Public
                    } else {
                        f.visibility
                    },
                    name: f.name,
                })
                .collect();
            (shape, methods)
        };
    match t.origin(db) {
        DeclOrigin::Source(_) => {
            let item = source_class(db, view, t)?;
            let items = item
                .members
                .iter()
                .enumerate()
                .filter_map(|(i, m)| match m {
                    vlie_def::MemberItem::Method(f) => Some((i as u32, f.clone())),
                    _ => None,
                })
                .collect();
            Some(from_items(item.kind, item.modifiers, items))
        }
        DeclOrigin::Local { .. } => {
            let item = vlie_hir::local_class_item(db, t)?;
            let items = vlie_hir::local_or_anon_methods(db, t)?;
            Some(from_items(item.kind, item.modifiers, items))
        }
        DeclOrigin::Anonymous { .. } => {
            let items = vlie_hir::local_or_anon_methods(db, t)?;
            Some(from_items(ClassKind::Class, Modifiers::default(), items))
        }
        DeclOrigin::Bytecode => {
            let decl = vlie_def::type_decl_in(db, view, t);
            let shape = match decl.kind(db) {
                DeclKind::Interface | DeclKind::AnnotationDecl => Shape::Interface,
                DeclKind::Error => return None,
                _ if decl.modifiers(db).contains(Modifiers::ABSTRACT) => Shape::AbstractClass,
                _ => Shape::Class,
            };
            let methods = decl
                .members(db)
                .iter()
                .rev()
                .filter(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
                .map(|m| InheritedMethod {
                    modifiers: m.modifiers,
                    varargs: m.modifiers.contains(Modifiers::VARARG),
                    is_generic: decl
                        .member_generic_signature(db, m.member_index)
                        .is_some_and(|(params, _)| !params.is_empty()),
                    owner: t,
                    index: m.member_index,
                    name: m.name.clone(),
                    erasures: erasures(m.member_index),
                    is_abstract: m.modifiers.contains(Modifiers::ABSTRACT),
                    is_static: m.modifiers.contains(Modifiers::STATIC),
                    visibility: m.visibility,
                })
                .collect();
            Some((shape, methods))
        }
        _ => None,
    }
}

/// The shape of a source class of `kind` with `modifiers`. An enum is read
/// as abstract, because javac marks one abstract when a constant has a
/// class body and the enum leaves a method unimplemented
/// (`ClassSymbol.markAbstractIfNeeded`), and only a constant's class body
/// extends an enum, so its abstract methods are checked there.
fn class_shape(kind: ClassKind, modifiers: Modifiers) -> Shape {
    match kind {
        ClassKind::Interface | ClassKind::AnnotationDecl => Shape::Interface,
        ClassKind::Enum => Shape::AbstractClass,
        _ if modifiers.contains(Modifiers::ABSTRACT) => Shape::AbstractClass,
        _ => Shape::Class,
    }
}
