// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Class-view-specific signatures shared by declaration checks.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::{DeclKind, MemberDeclKind};
use vlie_item_tree::{ClassKind, Modifiers, Name, Visibility};
use vlie_salsa::{Db, DeclOrigin, Language, TypeId, WellKnownType};

use super::source_class;

/// One method declared or inherited by a class, identified within its owner.
#[derive(Clone, Debug, PartialEq, Eq, salsa::SalsaValue)]
pub struct InheritedMethod<'db> {
    /// Declaring class or interface.
    pub owner: TypeId<'db>,
    /// Member index within the declaration.
    pub index: u32,
    /// Simple method name.
    pub name: Name,
    /// Parameter erasures as seen from the root, absent if unresolved.
    pub erasures: Option<Box<[String]>>,
    /// Declared modifiers.
    pub modifiers: Modifiers,
    /// Includes implicit abstraction in interfaces.
    pub is_abstract: bool,
    /// Whether this is a class method.
    pub is_static: bool,
    /// Effective visibility.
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

/// Closurekey.
#[salsa::interned(debug)]
struct ClosureKey<'db> {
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
    owner_index: FxHashMap<TypeId<'db>, usize>,
    shapes: Vec<Option<Shape>>,
    edges: Vec<Vec<TypeId<'db>>>,
}

impl<'db> InheritedMethodClosure<'db> {
    pub(super) fn shape_of(&self, owner: TypeId<'db>) -> Option<Shape> {
        self.owner_index
            .get(&owner)
            .and_then(|&idx| self.shapes.get(idx).copied().flatten())
    }

    pub(super) fn direct(&self, owner: TypeId<'db>) -> &[TypeId<'db>] {
        self.owner_index
            .get(&owner)
            .and_then(|&idx| self.edges.get(idx))
            .map_or(&[], Vec::as_slice)
    }

    pub(crate) fn reaches(&self, owner: TypeId<'db>, target: TypeId<'db>) -> bool {
        if owner == target {
            return true;
        }
        let Some(&start) = self.owner_index.get(&owner) else {
            return false;
        };
        let Some(&goal) = self.owner_index.get(&target) else {
            return false;
        };
        let mut stack = vec![start];
        let mut seen = vec![false; self.order.len()];
        seen[start] = true;
        while let Some(idx) = stack.pop() {
            for &next in self.edges.get(idx).map_or(&[][..], Vec::as_slice) {
                let Some(&next_idx) = self.owner_index.get(&next) else {
                    continue;
                };
                if next_idx == goal {
                    return true;
                }
                if !seen[next_idx] {
                    seen[next_idx] = true;
                    stack.push(next_idx);
                }
            }
        }
        false
    }

    /// The order javac's overload lint visits owners: superclass first,
    /// then interfaces from last declared to first.
    pub fn overload_order(&self) -> impl Iterator<Item = TypeId<'db>> + '_ {
        let mut stack: Vec<usize> = (!self.order.is_empty()).then_some(0).into_iter().collect();
        let mut seen = vec![false; self.order.len()];
        std::iter::from_fn(move || {
            while let Some(idx) = stack.pop() {
                if seen[idx] {
                    continue;
                }
                seen[idx] = true;
                let direct = self.edges.get(idx).map_or(&[][..], Vec::as_slice);
                let first_interface = direct
                    .iter()
                    .take_while(|&&id| !self.is_interface(id))
                    .count();
                stack.extend(
                    direct[first_interface..]
                        .iter()
                        .filter_map(|id| self.owner_index.get(id).copied()),
                );
                stack.extend(
                    direct[..first_interface]
                        .iter()
                        .rev()
                        .filter_map(|id| self.owner_index.get(id).copied()),
                );
                return Some(self.order[idx]);
            }
            None
        })
    }

    /// Whether the given declaration belongs to an interface.
    pub fn is_interface(&self, owner: TypeId<'db>) -> bool {
        self.shape_of(owner) == Some(Shape::Interface)
    }
}

/// Read the shared closure. Pairwise checks can use known declarations even
/// when other supertypes are missing. Absence checks require completeness.
pub fn inherited_method_closure<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
) -> Arc<InheritedMethodClosure<'db>> {
    let key = ClosureKey::new(db, view, class);
    if matches!(
        class.origin_ref(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        inherited_methods_cyclic(db, key)
    } else {
        inherited_methods_acyclic(db, key)
    }
}

/// Set memo capacity.
pub fn set_memo_capacity(db: &mut dyn Db, budget: vlie_core::MemoBudget) {
    if let Some(cap) = budget.capacity(512, 32) {
        inherited_methods_acyclic::set_lru_capacity(db, cap);
    }
}

/// Initial value when a body-declared class's closure participates in a Salsa
/// cycle through body inference (`REQ-1065`).
fn inherited_methods_cycle_initial<'db>(
    _db: &'db dyn Db,
    _id: salsa::Id,
    _previous: Option<&Arc<InheritedMethodClosure<'db>>>,
    _key: ClosureKey<'db>,
) -> Arc<InheritedMethodClosure<'db>> {
    vlie_inference_interface::counters::record_cycle_seed();
    Arc::new(InheritedMethodClosure {
        order: Vec::new(),
        methods: Vec::new(),
        complete: false,
        owner_index: FxHashMap::default(),
        shapes: Vec::new(),
        edges: Vec::new(),
    })
}

/// Closure for a local or anonymous class, whose supertypes may depend on
/// body inference. Kept uncapped because a fixpoint query must never be
/// LRU-evicted (`REQ-1065`).
#[salsa::tracked(returns(clone), cycle_initial = inherited_methods_cycle_initial)]
fn inherited_methods_cyclic<'db>(
    db: &'db dyn Db,
    key: ClosureKey<'db>,
) -> Arc<InheritedMethodClosure<'db>> {
    compute_inherited_methods(db, key)
}

/// Closure for a named source or bytecode class, which cannot depend on body
/// inference and is safely LRU-bounded.
#[salsa::tracked(lru = 512, returns(clone))]
fn inherited_methods_acyclic<'db>(
    db: &'db dyn Db,
    key: ClosureKey<'db>,
) -> Arc<InheritedMethodClosure<'db>> {
    compute_inherited_methods(db, key)
}

fn compute_inherited_methods<'db>(
    db: &'db dyn Db,
    key: ClosureKey<'db>,
) -> Arc<InheritedMethodClosure<'db>> {
    let (view, class) = (key.view(db), key.class(db));
    let mut complete = true;
    let mut edges = Vec::new();
    let mut order = Vec::new();
    let mut owner_index = FxHashMap::default();
    let mut seen = FxHashSet::default();
    let mut stack = vec![class];
    while let Some(t) = stack.pop() {
        if !seen.insert(t) {
            continue;
        }
        let idx = order.len();
        order.push(t);
        owner_index.insert(t, idx);
        let supers = known_supertypes(db, view, t);
        complete &= supers.complete;
        stack.extend(supers.ids.iter().copied().rev());
        edges.push(supers.ids);
    }
    if let Some(object) =
        vlie_declaration_index::resolve_type_id_in_view(db, view, "java.lang", "Object")
        && !seen.contains(&object)
    {
        let idx = order.len();
        order.push(object);
        owner_index.insert(object, idx);
        edges.push(Vec::new());
    }
    let package_of = |tid: TypeId<'db>| match tid.origin_ref(db) {
        DeclOrigin::Anonymous { file, .. } | DeclOrigin::Local { file, .. } => db
            .lookup_file(*file)
            .and_then(|sf| vlie_item_tree::queries::file_header(db, sf).package.clone())
            .map(|p| {
                p.segments()
                    .iter()
                    .map(Name::as_str)
                    .collect::<Vec<_>>()
                    .join(".")
                    .into()
            })
            .unwrap_or_default(),
        _ => tid.fqn_ref(db).package.clone(),
    };
    let package = package_of(class);
    let mut methods: Vec<InheritedMethod<'db>> = Vec::new();
    let mut shapes: Vec<Option<Shape>> = Vec::with_capacity(order.len());
    let mut class_is_interface = false;
    for &t in &order {
        let Some((shape, own)) = declared_methods(db, view, class, t) else {
            shapes.push(None);
            complete = false;
            continue;
        };
        shapes.push(Some(shape));
        if t == class {
            class_is_interface = shape == Shape::Interface;
        }
        // An interface has no superclass: its members include only the
        // public methods of `Object`, which it declares implicitly (JLS
        // 9.2), so an interface's `finalize()` overrides nothing.
        let object_seen_by_interface =
            class_is_interface && t != class && t.is(db, WellKnownType::JavaLangObject);
        let inherits_package_private = t == class || package_of(t) == package;
        // JLS 8.4.8: a private method is never inherited, a static
        // interface method neither, and a package-private one only within
        // its package (even when an intermediate superclass lives in
        // another package, matching javac).
        methods.extend(own.into_iter().filter(|m| {
            t == class
                || !(m.visibility == Visibility::Private
                    || shape == Shape::Interface && m.is_static
                    || m.visibility == Visibility::PackagePrivate && !inherits_package_private
                    || object_seen_by_interface && m.visibility != Visibility::Public)
        }));
    }
    Arc::new(InheritedMethodClosure {
        order,
        methods,
        complete,
        owner_index,
        shapes,
        edges,
    })
}

/// Keep resolved branches even when another direct supertype is unknown.
fn known_supertypes<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    t: TypeId<'db>,
) -> vlie_type_hierarchy::supertypes::DirectSupertypes<'db> {
    let mut supers = vlie_type_hierarchy::supertypes::resolve_direct_supertypes(db, view, t);
    let is_missing = |s: TypeId<'db>| match s.origin_ref(db) {
        DeclOrigin::Local { .. } => vlie_hir_queries::local_class_item(db, s).is_none(),
        DeclOrigin::Anonymous { .. } => false,
        _ => vlie_declaration_index::type_decl_in(db, view, s).kind(db) == DeclKind::Error,
    };
    if supers.ids.iter().any(|&s| is_missing(s)) {
        supers.complete = false;
    }
    if !supers.complete {
        return supers;
    }
    let java = |file| {
        db.lookup_file(file)
            .is_some_and(|source| source.language(db) == Language::Java)
    };
    // Kotlin writes its superclass and interfaces in one list, in any order.
    let item = match t.origin_ref(db) {
        DeclOrigin::Source(file) if java(*file) => source_class(db, view, t),
        DeclOrigin::Local { file, .. } if java(*file) => vlie_hir_queries::local_class_item(db, t),
        _ => None,
    };
    // javac drops a supertype a class names in the wrong clause once it
    // reports it (`no.intf.expected.here`, `intf.expected.here`), so it
    // brings no method with it.
    let Some(item) = item.filter(|i| i.kind == ClassKind::Class) else {
        return supers;
    };
    let is_interface = |s: TypeId<'db>| match s.origin_ref(db) {
        DeclOrigin::Local { .. } => vlie_hir_queries::local_class_item(db, s).is_some_and(|item| {
            matches!(item.kind, ClassKind::Interface | ClassKind::AnnotationDecl)
        }),
        DeclOrigin::Anonymous { .. } => false,
        _ => matches!(
            vlie_declaration_index::type_decl_in(db, view, s).kind(db),
            DeclKind::Interface | DeclKind::FunInterface | DeclKind::AnnotationDecl
        ),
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
    let erasures = |index| {
        vlie_type_relations::member_parameters::erased_parameter_names(db, view, class, t, index)
    };
    let from_members =
        |kind: ClassKind, modifiers: Modifiers, members: &[vlie_item_tree::MemberItem]| {
            let shape = class_shape(kind, modifiers);
            let methods = members
                .iter()
                .enumerate()
                .rev()
                .filter_map(|(i, m)| match m {
                    vlie_item_tree::MemberItem::Method(f) => Some((u32::try_from(i).ok()?, f)),
                    _ => None,
                })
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
                    name: f.name.clone(),
                })
                .collect();
            (shape, methods)
        };
    match t.origin_ref(db) {
        DeclOrigin::Source(file) => {
            let tree = vlie_declaration_index::declarations_in(db, view, db.lookup_file(*file)?);
            let loc = vlie_declaration_index::locate_class_path(tree, &t.fqn_ref(db).class_path)?;
            let item = vlie_declaration_index::navigate_class_item(tree, &loc)?;
            Some(from_members(item.kind, item.modifiers, &item.members))
        }
        DeclOrigin::Local { .. } => {
            let item = vlie_hir_queries::local_class_item(db, t)?;
            Some(from_members(item.kind, item.modifiers, &item.members))
        }
        DeclOrigin::Anonymous { .. } => {
            let members = vlie_hir_queries::local_or_anon_members(db, t)?;
            Some(from_members(
                ClassKind::Class,
                Modifiers::default(),
                &members,
            ))
        }
        DeclOrigin::Bytecode => {
            let decl = vlie_declaration_index::type_decl_in(db, view, t);
            let shape = match decl.kind(db) {
                DeclKind::Interface | DeclKind::FunInterface | DeclKind::AnnotationDecl => {
                    Shape::Interface
                }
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
                    is_generic: decl.member_declares_type_params(db, m.member_index),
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
