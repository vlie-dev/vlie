// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The visibility of a Kotlin override that writes none (ADR-0696).
//!
//! Kotlin gives an override without a visibility modifier the visibility of
//! the member it overrides, and kotlinc writes that into the class file, so
//! Java reads `override fun f()` over a `protected open fun f()` as
//! `protected`. The member overridden is one of the same name, erased
//! parameters and `suspend`, never a `private` or `static` one. The walk
//! reads the supertypes in the declared view, each Kotlin class's own item
//! tree, never another file's projection, so a projection never depends on
//! another.

mod signature;

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_binary_declarations::kotlin_model::{
    KotlinMemberInfo, KotlinType, KotlinTypeParameter, KotlinValueParameter,
};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, FileId, SourceFile, TypeId};

use signature::{Binding, Erased, Fit, Scope};
use vlie_declaration_index::ClassViewKey;
use vlie_declaration_index::decl_provider::TypeDecl;
use vlie_declaration_index::declaration_resolver::{DirectSupertypes, supertypes_in};
use vlie_declaration_types::ItemLoc;
use vlie_declaration_types::{MemberDecl, MemberDeclKind, kotlin_metadata_type_ref};
use vlie_item_tree::DeclarationNodeTable;
use vlie_item_tree::item_tree::{
    ClassItem, FunctionItem, ItemTree, MemberItem, Modifiers, Name, ParamItem, PropertyItem,
    TypeParam, TypeRef, Visibility,
};

/// What an override is: a function, which a supertype declares under its
/// name, or a property, which a Java or class-file supertype declares as its
/// getter.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum OverrideKind {
    Function,
    Property,
}

/// The Kotlin member that writes no visibility, as its source declares it. A
/// property's parameters are those of its getter.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Overriding<'a> {
    pub(crate) name: &'a str,
    pub(crate) kind: OverrideKind,
    pub(crate) receiver: Option<&'a TypeRef>,
    pub(crate) context_params: &'a [ParamItem],
    pub(crate) params: &'a [ParamItem],
    pub(crate) type_params: &'a [TypeParam],
    pub(crate) is_suspend: bool,
}

impl<'a> Overriding<'a> {
    pub(crate) fn of_function(f: &'a FunctionItem) -> Self {
        Self {
            name: f.name.as_str(),
            kind: OverrideKind::Function,
            receiver: f.receiver_type.as_ref(),
            context_params: &f.context_params,
            params: &f.params,
            type_params: &f.type_params,
            is_suspend: f.modifiers.contains(Modifiers::SUSPEND),
        }
    }

    pub(crate) fn of_property(p: &'a PropertyItem) -> Self {
        Self {
            name: p.name.as_str(),
            kind: OverrideKind::Property,
            receiver: p.receiver_type.as_ref(),
            context_params: &p.context_params,
            params: &[],
            type_params: &p.type_params,
            is_suspend: false,
        }
    }
}

/// The independently inherited visibility of the member and its setter.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct VisibilityPair {
    pub(crate) member: Visibility,
    pub(crate) setter: Option<Visibility>,
}

/// The declared member and setter visibilities inherited by `overriding`.
///
/// The JVM visibility of `overriding`, a member of the class at `class` of
/// `file`'s `tree` that writes none: that of [`widest_overridden`], with
/// `internal` read as `public`, as kotlinc writes it.
///
/// Projection needs the declared visibility intact to compute the JVM name
/// before that conversion. A property's setter inherits independently,
/// including when the property itself states a visibility.
pub(crate) fn inherited_visibility(
    db: &dyn Db,
    file: FileId,
    tree: &ItemTree,
    class: &ItemLoc,
    overriding: &Overriding<'_>,
) -> VisibilityPair {
    let owner = TypeId::new(
        db,
        DeclOrigin::Source(file),
        vlie_declaration_index::compute_fqn(file, tree, class),
    );
    widest_overridden(db, file, tree, owner, overriding)
}

/// Maps source override declarations to their owning class's member index.
/// Build once per CST consumer; the syntax nodes never enter a Salsa query
/// result. This avoids walking the complete declaration tree for each member.
pub struct OverrideVisibilityIndex {
    file: FileId,
    members: FxHashMap<SyntaxNode, (Arc<ItemLoc>, usize)>,
}

impl OverrideVisibilityIndex {
    /// Index the file's source Kotlin class members using collector AST IDs.
    pub fn new(db: &dyn Db, source: SourceFile, root: &SyntaxNode) -> Self {
        let declarations = DeclarationNodeTable::new(root, source.language(db));
        let tree = vlie_item_tree::queries::item_tree(db, source);
        let mut classes: Vec<_> = tree
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| match item {
                vlie_item_tree::Item::Class(class) => Some((
                    class.as_ref(),
                    ItemLoc::top_level(u32::try_from(index).ok()?),
                )),
                _ => None,
            })
            .collect();
        let mut members = FxHashMap::default();
        while let Some((class, loc)) = classes.pop() {
            let loc = Arc::new(loc);
            for (index, member) in class.members.iter().enumerate() {
                if member.is_generated() {
                    continue;
                }
                let id = match member {
                    MemberItem::Method(f) => f.ast_id,
                    MemberItem::Property(p) => p.ast_id,
                    MemberItem::Nested(nested) => {
                        if let Ok(index) = u32::try_from(index) {
                            classes.push((nested.as_ref(), loc.as_ref().clone().nested(index)));
                        }
                        continue;
                    }
                    _ => continue,
                };
                if let Some(node) = declarations.get(id) {
                    members.insert(node.clone(), (loc.clone(), index));
                }
            }
        }
        Self {
            file: source.file_id(db),
            members,
        }
    }

    /// The Kotlin visibility of an override that writes none.
    /// An absent or recovered declaration defaults to public.
    pub fn visibility(&self, db: &dyn Db, declaration: &SyntaxNode) -> Visibility {
        let Some((loc, index)) = self.members.get(declaration) else {
            return Visibility::Public;
        };
        let Some(source) = db.lookup_file(self.file) else {
            return Visibility::Public;
        };
        let tree = vlie_item_tree::queries::item_tree(db, source);
        let Some(class) = vlie_declaration_index::navigate_class_item(tree, loc) else {
            return Visibility::Public;
        };
        let overriding = match class.members.get(*index) {
            Some(MemberItem::Method(f)) => Overriding::of_function(f),
            Some(MemberItem::Property(p)) => Overriding::of_property(p),
            _ => return Visibility::Public,
        };
        inherited_visibility(db, self.file, tree, loc, &overriding).member
    }
}

/// The widest visibility of the members `overriding`, a member of `owner`,
/// overrides, each the nearest one on its supertype path that writes a
/// visibility, and `public` when no supertype declares one.
/// The setter is resolved independently and is absent when no matching
/// setter is found.
fn widest_overridden<'db>(
    db: &'db dyn Db,
    file: FileId,
    tree: &ItemTree,
    owner: TypeId<'db>,
    overriding: &Overriding<'_>,
) -> VisibilityPair {
    widest_overridden_with(db, file, tree, owner, overriding, &supertypes_in)
}

fn widest_overridden_with<'db>(
    db: &'db dyn Db,
    file: FileId,
    tree: &ItemTree,
    owner: TypeId<'db>,
    overriding: &Overriding<'_>,
    direct_supertypes: &dyn Fn(
        &'db dyn Db,
        ClassViewKey<'db>,
        TypeId<'db>,
    ) -> DirectSupertypes<'db>,
) -> VisibilityPair {
    let key = ClassViewKey::of_file(db, file).declared();
    let owner_decl = vlie_declaration_index::type_decl_in(db, key, owner);
    let scope = Scope {
        db,
        source: Some((file, tree)),
        kotlin: true,
        bindings: &[],
    };
    // For an `inner class`, include type parameters of enclosing instance
    // classes (outermost first, so inner parameters shadow outer ones).
    let mut enclosing_chain = Vec::new();
    let mut cur = owner;
    while let Some(enclosing) = vlie_declaration_index::enclosing_instance_class_in(db, key, cur) {
        enclosing_chain.push(enclosing);
        cur = enclosing;
    }
    let mut class_bindings: Vec<Binding> = Vec::new();
    let mut enclosing_bindings: Vec<(TypeId<'db>, Vec<Binding>)> = Vec::new();
    for enclosing_tid in enclosing_chain.into_iter().rev() {
        let enclosing_decl = vlie_declaration_index::type_decl_in(db, key, enclosing_tid);
        let enclosing_tps = enclosing_decl.type_params(db);
        let enclosing_scope = Scope {
            bindings: &class_bindings,
            ..scope
        };
        let own = enclosing_scope.bindings_of(&signature::decl_params(&enclosing_tps));
        let own_only = own[..enclosing_tps.len()].to_vec();
        enclosing_bindings.push((enclosing_tid, own_only));
        class_bindings = own;
    }
    let type_params = owner_decl.type_params(db);
    let owner_scope = Scope {
        bindings: &class_bindings,
        ..scope
    };
    let class_bindings = owner_scope.bindings_of(&signature::decl_params(&type_params));
    let class_scope = Scope {
        bindings: &class_bindings,
        ..scope
    };
    let member_bindings = class_scope.bindings_of(&signature::item_params(overriding.type_params));
    let member_scope = Scope {
        bindings: &member_bindings,
        ..scope
    };
    // As the JVM orders them: context parameters, receiver, value parameters.
    let wanted: Vec<Option<Erased>> = member_scope
        .params(overriding.context_params)
        .into_iter()
        .chain(overriding.receiver.map(|r| member_scope.erase(r)))
        .chain(member_scope.params(overriding.params))
        .collect();

    let mut seen = FxHashSet::default();
    let mut walk = SupertypeWalk {
        db,
        key,
        enclosing: &enclosing_bindings,
        direct_supertypes,
        stack: Vec::new(),
    };
    let pending = PendingVisibility {
        member: true,
        setter: if overriding.kind == OverrideKind::Property {
            SetterState::Seeking
        } else {
            SetterState::Done
        },
    };
    walk.push_supertypes(owner, &owner_decl, &class_bindings, pending);
    let mut widest: Option<Visibility> = None;
    let mut widest_setter: Option<Visibility> = None;
    while let Some(Supertype {
        tid,
        arguments,
        mut pending,
    }) = walk.stack.pop()
    {
        if !seen.insert((tid, pending)) {
            continue;
        }
        let decl = vlie_declaration_index::type_decl_in(db, key, tid);
        let type_params = decl.type_params(db);
        let written = Written::of(db, key, tid);
        let class_item = written
            .tree
            .and_then(|tree| vlie_declaration_index::class_item_for_fqn(tree, &tid.fqn(db)));
        // A raw supertype leaves its variables to their bounds, which the
        // supertype's own file writes.
        let declared = written
            .scope(db, &[])
            .bindings_of(&signature::decl_params(&type_params));
        let bindings: Vec<Binding> = declared
            .into_iter()
            .enumerate()
            .map(|(i, (name, bound))| match arguments.get(i) {
                Some(argument) => (name, argument.clone()),
                None => (name, bound),
            })
            .collect();
        let candidates = Candidates {
            db,
            tid,
            decl: &decl,
            written: &written,
            class_item,
            bindings: &bindings,
            overriding,
            wanted: &wanted,
        };
        match candidates.overridden() {
            Some(member) => {
                let inherits_member = member.modifiers.contains(Modifiers::INHERITED_VISIBILITY);
                if pending.member && !inherits_member {
                    keep_widest(&mut widest, member.visibility);
                    pending.member = false;
                }
                // A property's getter and setter may inherit independently. Even
                // after its written visibility stops the member walk, an override
                // with an implicit setter must find the overridden setter. An
                // intermediate `override var` over a `val` introduces the setter
                // with its own (or inherited) visibility.
                match pending.setter {
                    SetterState::Done => {}
                    state => match member.kind {
                        MemberDeclKind::Property { is_var: true, .. } => {
                            if let Some(setter) = member.setter_visibility {
                                keep_widest(&mut widest_setter, setter);
                                pending.setter = SetterState::Done;
                            } else if !inherits_member
                                && !member.modifiers.contains(Modifiers::OVERRIDE)
                            {
                                keep_widest(&mut widest_setter, member.visibility);
                                pending.setter = SetterState::Done;
                            } else if !inherits_member {
                                pending.setter = SetterState::Fallback(member.visibility);
                            } else {
                                pending.setter = SetterState::InheritedVar;
                            }
                        }
                        MemberDeclKind::Property { is_var: false, .. } => match state {
                            SetterState::Fallback(vis) => {
                                keep_widest(&mut widest_setter, vis);
                                pending.setter = SetterState::Done;
                            }
                            SetterState::InheritedVar => {
                                if !inherits_member {
                                    keep_widest(&mut widest_setter, member.visibility);
                                    pending.setter = SetterState::Done;
                                }
                            }
                            SetterState::Seeking | SetterState::Done => {
                                pending.setter = SetterState::Done;
                            }
                        },
                        _ => {
                            if let SetterState::Fallback(vis) = state {
                                keep_widest(&mut widest_setter, vis);
                            }
                            pending.setter = SetterState::Done;
                        }
                    },
                }
                if pending.member || pending.setter != SetterState::Done {
                    let pushed = walk.push_supertypes(tid, &decl, &bindings, pending);
                    if !pushed && let SetterState::Fallback(vis) = pending.setter {
                        keep_widest(&mut widest_setter, vis);
                    }
                }
            }
            None => {
                let pushed = walk.push_supertypes(tid, &decl, &bindings, pending);
                if !pushed && let SetterState::Fallback(vis) = pending.setter {
                    keep_widest(&mut widest_setter, vis);
                }
            }
        }
    }
    VisibilityPair {
        member: widest.unwrap_or(Visibility::Public),
        setter: widest_setter,
    }
}

/// How far along a supertype path the setter-visibility walk is.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
enum SetterState {
    /// Setter visibility is already settled or not applicable.
    Done,
    /// Looking for an overridden `var` (no intermediate `override var` seen yet).
    Seeking,
    /// Passed an intermediate `override var` with an explicit property
    /// visibility; commit it if no ancestor `var` exists above it.
    Fallback(Visibility),
    /// Passed an intermediate `override var` that inherits its visibility;
    /// commit the ancestor `val`'s visibility if no ancestor `var` exists.
    InheritedVar,
}

/// Which visibilities remain unsettled on a supertype path. The cycle guard
/// distinguishes paths that still need the member from those needing only
/// its setter.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
struct PendingVisibility {
    member: bool,
    setter: SetterState,
}

/// A supertype still to read, with the erasure of each type argument given
/// to it and the visibilities that remain to be inherited.
struct Supertype<'db> {
    tid: TypeId<'db>,
    arguments: Arc<[Option<Erased>]>,
    pending: PendingVisibility,
}

/// Shared state for pushing supertypes onto the override walk stack.
struct SupertypeWalk<'a, 'db> {
    db: &'db dyn Db,
    key: ClassViewKey<'db>,
    enclosing: &'a [(TypeId<'db>, Vec<Binding>)],
    direct_supertypes:
        &'a dyn Fn(&'db dyn Db, ClassViewKey<'db>, TypeId<'db>) -> DirectSupertypes<'db>,
    stack: Vec<Supertype<'db>>,
}

impl<'db> SupertypeWalk<'_, 'db> {
    /// Push the direct supertypes of `class`, whose declaration is `decl`, as
    /// `self.key` reads them. Returns whether at least one supertype was pushed.
    fn push_supertypes(
        &mut self,
        class: TypeId<'db>,
        decl: &TypeDecl,
        bindings: &[Binding],
        pending: PendingVisibility,
    ) -> bool {
        let mut pushed = false;
        for supertype in (self.direct_supertypes)(self.db, self.key, class).iter() {
            let arguments = decl
                .supertype_type_args(self.db, supertype)
                .iter()
                .map(|arg| signature::argument(self.db, arg, bindings, self.enclosing))
                .collect();
            self.stack.push(Supertype {
                tid: supertype,
                arguments,
                pending,
            });
            pushed = true;
        }
        pushed
    }
}

fn keep_widest(widest: &mut Option<Visibility>, visibility: Visibility) {
    if widest.is_none_or(|w| width(visibility) > width(w)) {
        *widest = Some(visibility);
    }
}

fn width(visibility: Visibility) -> u8 {
    match visibility {
        Visibility::Public => 4,
        Visibility::Internal => 3,
        Visibility::Protected => 2,
        Visibility::PackagePrivate => 1,
        Visibility::Private => 0,
    }
}

/// The members of one supertype that `overriding` may override.
struct Candidates<'a, 'db> {
    db: &'db dyn Db,
    tid: TypeId<'db>,
    decl: &'a TypeDecl,
    written: &'a Written<'db>,
    class_item: Option<&'db ClassItem>,
    bindings: &'a [Binding],
    overriding: &'a Overriding<'a>,
    wanted: &'a [Option<Erased>],
}

impl Candidates<'_, '_> {
    /// The member the override overrides: one of its name, or its getter,
    /// that is neither `private` nor `static`, is `suspend` as it is and
    /// takes its parameters, a primitive one before its wrapper.
    fn overridden(&self) -> Option<MemberDecl> {
        let kind = self.overriding.kind;
        let name = self.overriding.name;
        let getter =
            (kind == OverrideKind::Property).then(|| vlie_item_tree::jvm_names::getter_name(name));
        std::iter::once(name)
            .chain(getter.as_deref())
            .find_map(|wanted_name| {
                self.decl
                    .members_named_in(
                        self.db,
                        vlie_core::Language::Kotlin,
                        &Name::new(wanted_name),
                    )
                    .iter()
                    .filter(|m| {
                        let shape = match (&m.kind, kind) {
                            (MemberDeclKind::Method { .. }, OverrideKind::Function) => true,
                            (MemberDeclKind::Property { .. }, OverrideKind::Property) => true,
                            (MemberDeclKind::Method { .. }, OverrideKind::Property) => {
                                wanted_name != name || getter.as_deref() == Some(name)
                            }
                            _ => false,
                        };
                        shape
                            && m.visibility != Visibility::Private
                            && !m.modifiers.contains(Modifiers::STATIC)
                            && m.modifiers.contains(Modifiers::SUSPEND)
                                == self.overriding.is_suspend
                    })
                    .filter_map(|m| Some((self.fit(m)?, m)))
                    .min_by_key(|(fit, _)| *fit)
                    .map(|(_, m)| m.clone())
            })
    }

    /// How `member` takes the override's parameters.
    fn fit(&self, member: &MemberDecl) -> Option<Fit> {
        match self.tid.origin(self.db) {
            DeclOrigin::Source(_) => self.source_parameters(member.member_index),
            _ => self.binary_parameters(member.member_index),
        }
    }

    /// Whether a member with `context` context parameters, and a receiver or
    /// none, has the override's shape: an extension never overrides a member,
    /// nor a member an extension.
    fn same_shape(&self, context: usize, receiver: bool) -> bool {
        context == self.overriding.context_params.len()
            && receiver == self.overriding.receiver.is_some()
    }

    fn source_parameters(&self, index: u32) -> Option<Fit> {
        let member = self.class_item?.members.get(index as usize)?;
        let (receiver, context_params, params, type_params) = match member {
            MemberItem::Method(f) => (
                f.receiver_type.as_ref(),
                &*f.context_params,
                &*f.params,
                &*f.type_params,
            ),
            MemberItem::Property(p) => (
                p.receiver_type.as_ref(),
                &*p.context_params,
                &[][..],
                &*p.type_params,
            ),
            _ => return None,
        };
        if !self.same_shape(context_params.len(), receiver.is_some()) {
            return None;
        }
        let scope = self.written.scope(self.db, self.bindings);
        let bindings = scope.bindings_of(&signature::item_params(type_params));
        let scope = Scope {
            bindings: &bindings,
            ..scope
        };
        let theirs: Vec<Option<Erased>> = scope
            .params(context_params)
            .into_iter()
            .chain(receiver.map(|r| scope.erase(r)))
            .chain(scope.params(params))
            .collect();
        signature::same_parameters(self.wanted, &theirs)
    }

    /// A compiled Kotlin member as its metadata declares it, which keeps
    /// what the class file's descriptor loses; a Java one by its descriptor.
    fn binary_parameters(&self, index: u32) -> Option<Fit> {
        match self.decl.kotlin_member(index) {
            Some(KotlinMemberInfo::Function(f)) => self.metadata_parameters(
                &f.context_receivers,
                &f.context_parameters,
                f.receiver.as_ref(),
                &f.value_parameters,
                &f.type_parameters,
            ),
            Some(KotlinMemberInfo::Property(p)) => self.metadata_parameters(
                &p.context_receivers,
                &p.context_parameters,
                p.receiver.as_ref(),
                &[],
                &p.type_parameters,
            ),
            // The property itself is the candidate, not its accessor.
            Some(KotlinMemberInfo::PropertyPart { .. }) => None,
            _ => self.java_parameters(index),
        }
    }

    fn metadata_parameters(
        &self,
        context_receivers: &[KotlinType],
        context_params: &[KotlinValueParameter],
        receiver: Option<&KotlinType>,
        params: &[KotlinValueParameter],
        type_params: &[KotlinTypeParameter],
    ) -> Option<Fit> {
        let context = context_receivers.len() + context_params.len();
        if !self.same_shape(context, receiver.is_some()) {
            return None;
        }
        let scope = Scope {
            db: self.db,
            source: None,
            kotlin: true,
            bindings: self.bindings,
        };
        let bounds: Vec<(&str, Vec<TypeRef>)> = type_params
            .iter()
            .map(|p| {
                let bounds = p.upper_bounds.iter().map(kotlin_metadata_type_ref);
                (p.name.as_str(), bounds.collect())
            })
            .collect();
        let declared: Vec<signature::Declared<'_>> = bounds
            .iter()
            .map(|(name, bounds)| (*name, bounds.as_slice()))
            .collect();
        let bindings = scope.bindings_of(&declared);
        let scope = Scope {
            bindings: &bindings,
            ..scope
        };
        let theirs: Vec<Option<Erased>> = context_receivers
            .iter()
            .chain(context_params.iter().map(|p| &p.ty))
            .chain(receiver)
            .chain(params.iter().map(|p| &p.ty))
            .map(|ty| scope.erase(&kotlin_metadata_type_ref(ty)))
            .collect();
        signature::same_parameters(self.wanted, &theirs)
    }

    fn java_parameters(&self, index: u32) -> Option<Fit> {
        if !self.same_shape(0, false) {
            return None;
        }
        let scope = Scope {
            db: self.db,
            source: None,
            kotlin: false,
            bindings: self.bindings,
        };
        let generic = self.decl.member_generic_signature(self.db, index);
        let bindings = match &generic {
            Some(type_params) => scope.bindings_of(&signature::decl_params(type_params)),
            None => self.bindings.to_vec(),
        };
        let scope = Scope {
            bindings: &bindings,
            ..scope
        };
        let theirs: Vec<Option<Erased>> = self
            .decl
            .member_param_type_refs(self.db, index)
            .iter()
            .map(|t| scope.erase(t))
            .collect();
        signature::same_parameters(self.wanted, &theirs)
    }
}

/// How the file declaring a supertype writes its types.
struct Written<'db> {
    file: Option<FileId>,
    /// The declaring file's tree; `None` for a class file.
    tree: Option<&'db ItemTree>,
    kotlin: bool,
}

impl<'db> Written<'db> {
    fn of(db: &'db dyn Db, key: ClassViewKey<'db>, tid: TypeId<'db>) -> Self {
        let source = match tid.origin(db) {
            DeclOrigin::Source(file) => db.lookup_file(file).map(|source| (file, source)),
            _ => None,
        };
        Self {
            file: source.map(|(file, _)| file),
            tree: source
                .map(|(_, source)| &**vlie_declaration_index::declarations_in(db, key, source)),
            kotlin: source.is_some_and(|(_, source)| source.language(db).is_kotlin()),
        }
    }

    fn scope<'a>(&'a self, db: &'a dyn Db, bindings: &'a [Binding]) -> Scope<'a> {
        Scope {
            db,
            source: self.file.zip(self.tree),
            kotlin: self.kotlin,
            bindings,
        }
    }
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    /// Lightweight supertype resolver for unit tests in `vlie-declarations-kotlin`, where
    /// `vlie-name-resolution` is not linked.
    fn test_supertypes<'db>(
        db: &'db dyn Db,
        key: ClassViewKey<'db>,
        class: TypeId<'db>,
    ) -> DirectSupertypes<'db> {
        let decl = vlie_declaration_index::type_decl_in(db, key, class);
        let index = vlie_declaration_index::workspace_type_index(db);
        let pkg = class.fqn(db).package;
        let resolve = |ty: &TypeRef| match ty.unannotated() {
            TypeRef::Named {
                qualifier, name, ..
            } => {
                let target_pkg = if qualifier.is_empty() {
                    pkg.to_string()
                } else {
                    qualifier
                        .iter()
                        .map(Name::as_str)
                        .collect::<Vec<_>>()
                        .join(".")
                };
                index.lookup(&target_pkg, name.as_str()).first().copied()
            }
            _ => None,
        };
        let superclass = decl.superclass().and_then(|ty| resolve(&ty));
        let interfaces = decl
            .interfaces()
            .iter()
            .filter_map(resolve)
            .collect::<Arc<[_]>>();
        DirectSupertypes {
            superclass,
            interfaces,
            complete: true,
        }
    }

    #[test]
    fn is_underscore_property_matches_java_getter_name() {
        let mut db = TestDb::new();
        db.add_java(
            "package p; public class Base { protected boolean is_open() { return true; } }",
        );
        let (kt_file, kt_id) = db
            .add_kotlin("package p\nclass Sub : Base() { override val is_open: Boolean = false }");
        db.seal_workspace();
        let tree = vlie_item_tree::queries::item_tree(db.db(), kt_file);
        let sub_loc = ItemLoc::top_level(0);
        let sub = vlie_declaration_index::navigate_class_item(tree, &sub_loc).unwrap();
        let MemberItem::Property(prop) = &sub.members[0] else {
            panic!("expected property");
        };
        let owner = TypeId::new(
            db.db(),
            DeclOrigin::Source(kt_id),
            vlie_declaration_index::compute_fqn(kt_id, tree, &sub_loc),
        );
        let vis = widest_overridden_with(
            db.db(),
            kt_id,
            tree,
            owner,
            &Overriding::of_property(prop),
            &test_supertypes,
        );
        assert_eq!(vis.member, Visibility::Protected);
    }

    #[test]
    fn three_level_val_to_internal_var_to_public_var_preserves_internal_setter() {
        let mut db = TestDb::new();
        let (file, file_id) = db.add_kotlin(
            "package p\n\
             open class A { open val x: Int = 0 }\n\
             open class B : A() { internal override var x: Int = 1 }\n\
             class C : B() { public override var x: Int = 2 }\n",
        );
        db.seal_workspace();
        let tree = vlie_item_tree::queries::item_tree(db.db(), file);
        let c_loc = ItemLoc::top_level(2);
        let c = vlie_declaration_index::navigate_class_item(tree, &c_loc).unwrap();
        let MemberItem::Property(prop) = &c.members[0] else {
            panic!("expected property");
        };
        let owner = TypeId::new(
            db.db(),
            DeclOrigin::Source(file_id),
            vlie_declaration_index::compute_fqn(file_id, tree, &c_loc),
        );
        let vis = widest_overridden_with(
            db.db(),
            file_id,
            tree,
            owner,
            &Overriding::of_property(prop),
            &test_supertypes,
        );
        assert_eq!(vis.setter, Some(Visibility::Internal));
    }

    #[test]
    fn same_file_class_shadows_kotlin_default_import_in_override_signature() {
        let mut db = TestDb::new();
        let (file, file_id) = db.add_kotlin(
            "package p\n\
             class String\n\
             open class Base {\n\
                 open fun take(x: kotlin.String) {}\n\
                 protected open fun take(x: String) {}\n\
             }\n\
             class Sub : Base() {\n\
                 override fun take(x: String) {}\n\
             }\n",
        );
        db.seal_workspace();
        let tree = vlie_item_tree::queries::item_tree(db.db(), file);
        let sub_loc = ItemLoc::top_level(2);
        let sub = vlie_declaration_index::navigate_class_item(tree, &sub_loc).unwrap();
        let MemberItem::Method(f) = &sub.members[0] else {
            panic!("expected method");
        };
        let owner = TypeId::new(
            db.db(),
            DeclOrigin::Source(file_id),
            vlie_declaration_index::compute_fqn(file_id, tree, &sub_loc),
        );
        let vis = widest_overridden_with(
            db.db(),
            file_id,
            tree,
            owner,
            &Overriding::of_function(f),
            &test_supertypes,
        );
        assert_eq!(vis.member, Visibility::Protected);
    }

    #[test]
    fn inner_class_override_inherits_enclosing_class_type_params() {
        let mut db = TestDb::new();
        let (file, file_id) = db.add_kotlin(
            "package p\n\
             open class Base {\n\
                 open fun f(x: Int) {}\n\
                 protected open fun f(x: CharSequence) {}\n\
             }\n\
             class Outer<T : CharSequence> {\n\
                 inner class Sub : Base() {\n\
                     override fun f(x: T) {}\n\
                 }\n\
             }\n",
        );
        db.seal_workspace();
        let tree = vlie_item_tree::queries::item_tree(db.db(), file);
        let sub_loc = ItemLoc::top_level(1).nested(0);
        let sub = vlie_declaration_index::navigate_class_item(tree, &sub_loc).unwrap();
        let MemberItem::Method(f) = &sub.members[0] else {
            panic!("expected method");
        };
        let owner = TypeId::new(
            db.db(),
            DeclOrigin::Source(file_id),
            vlie_declaration_index::compute_fqn(file_id, tree, &sub_loc),
        );
        let vis = widest_overridden_with(
            db.db(),
            file_id,
            tree,
            owner,
            &Overriding::of_function(f),
            &test_supertypes,
        );
        assert_eq!(vis.member, Visibility::Protected);
    }

    #[test]
    fn high_arity_function_erases_to_function_n() {
        let mut db = TestDb::new();
        let params_23 = (0..23).map(|_| "Int").collect::<Vec<_>>().join(", ");
        let source = format!(
            "package p\n\
             open class Base {{\n\
                 open fun f(x: () -> Unit) {{}}\n\
                 protected open fun f(x: ({params_23}) -> Unit) {{}}\n\
             }}\n\
             class Sub : Base() {{\n\
                 override fun f(x: ({params_23}) -> Unit) {{}}\n\
             }}\n"
        );
        let (file, file_id) = db.add_kotlin(&source);
        db.seal_workspace();
        let tree = vlie_item_tree::queries::item_tree(db.db(), file);
        let sub_loc = ItemLoc::top_level(1);
        let sub = vlie_declaration_index::navigate_class_item(tree, &sub_loc).unwrap();
        let MemberItem::Method(f) = &sub.members[0] else {
            panic!("expected method");
        };
        let owner = TypeId::new(
            db.db(),
            DeclOrigin::Source(file_id),
            vlie_declaration_index::compute_fqn(file_id, tree, &sub_loc),
        );
        let vis = widest_overridden_with(
            db.db(),
            file_id,
            tree,
            owner,
            &Overriding::of_function(f),
            &test_supertypes,
        );
        assert_eq!(vis.member, Visibility::Protected);
    }
}
