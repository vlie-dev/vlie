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

mod index;
mod signature;
pub use index::OverrideVisibilityIndex;

use std::sync::Arc;

use rustc_hash::FxHashSet;
use vlie_binary_declarations::kotlin_model::{
    KotlinMemberInfo, KotlinType, KotlinTypeParameter, KotlinValueParameter,
};
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};

use signature::{Binding, Erased, Fit, Scope};
use vlie_declaration_index::ClassViewKey;
use vlie_declaration_index::decl_provider::TypeDecl;
use vlie_declaration_index::declaration_resolver::supertypes_in;
use vlie_declaration_types::ItemLoc;
use vlie_declaration_types::{MemberDecl, MemberDeclKind, TypeParamDecl, kotlin_metadata_type_ref};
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
    /// Whether the member writes its visibility.
    pub(crate) states_visibility: bool,
    /// The type a function returns or a property has, as written.
    pub(crate) result: Option<&'a TypeRef>,
}

impl<'a> Overriding<'a> {
    /// Describe the overriding Kotlin function.
    pub(crate) fn of_function(f: &'a FunctionItem) -> Self {
        Self {
            name: f.name.as_str(),
            kind: OverrideKind::Function,
            receiver: f.receiver_type.as_ref(),
            context_params: &f.context_params,
            params: &f.params,
            type_params: &f.type_params,
            is_suspend: f.modifiers.contains(Modifiers::SUSPEND),
            states_visibility: !f.modifiers.contains(Modifiers::INHERITED_VISIBILITY),
            result: f.return_type.as_ref(),
        }
    }

    /// Describe the overriding Kotlin property.
    pub(crate) fn of_property(p: &'a PropertyItem) -> Self {
        Self {
            name: p.name.as_str(),
            kind: OverrideKind::Property,
            receiver: p.receiver_type.as_ref(),
            context_params: &p.context_params,
            params: &[],
            type_params: &p.type_params,
            is_suspend: false,
            states_visibility: !p.modifiers.contains(Modifiers::INHERITED_VISIBILITY),
            result: p.type_ref.as_ref(),
        }
    }
}

/// The independently inherited visibility of the member and its setter.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct VisibilityPair {
    /// Inherited member visibility.
    pub(crate) member: Visibility,
    /// Inherited setter visibility, `None` where no supertype has a setter
    /// and for a property that writes its own visibility, which is its
    /// setter's too.
    pub(crate) setter: Option<Visibility>,
}

/// The Kotlin visibilities `overriding`, a member of the class at `class` of
/// `file`'s `tree`, inherits: the widest of the members it overrides, each the
/// nearest one on its supertype path that writes a visibility, and `public`
/// when no supertype declares one.
///
/// A projection computes the JVM name from them before it writes `internal`
/// as `public`. The setter of a property inherits from the overridden
/// setters.
pub(crate) fn inherited_visibility(
    db: &dyn Db,
    file: FileId,
    tree: &ItemTree,
    class: &ItemLoc,
    overriding: &Overriding<'_>,
) -> VisibilityPair {
    let owner = class_at(db, file, tree, class);
    let key = ClassViewKey::of_file(db, file).declared();
    let own = OwnSignature::of(db, key, file, tree, owner, overriding);
    let mut seen = FxHashSet::default();
    let mut walk = SupertypeWalk {
        db,
        key,
        enclosing: &own.enclosing,
        stack: Vec::new(),
    };
    let pending = PendingVisibility {
        member: true,
        setter: if overriding.kind == OverrideKind::Property && !overriding.states_visibility {
            SetterState::Seeking
        } else {
            SetterState::Done
        },
    };
    walk.push_supertypes(owner, &own.decl, &own.class, pending);
    let mut widest: Option<Visibility> = None;
    let mut widest_setter: Option<Visibility> = None;
    // What a setter without an overridden one takes from its property.
    let mut widest_introduced: Option<Visibility> = None;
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
        let bindings = written.supertype_bindings(db, &type_params, &arguments);
        let candidates = Candidates {
            db,
            tid,
            decl: &decl,
            written: &written,
            class_item,
            bindings: &bindings,
            overriding,
            wanted: &own.parameters,
        };
        match candidates.overridden() {
            Some(member) => {
                let inherits_member = member.modifiers.contains(Modifiers::INHERITED_VISIBILITY);
                if pending.member && !inherits_member {
                    keep_widest(&mut widest, member.visibility);
                    pending.member = false;
                }
                // A getter and a setter inherit independently. A property
                // that writes its visibility has written its setter's, unless
                // the setter writes another one. An `override var` over a
                // `val` introduces a setter as visible as itself, which may
                // be inherited.
                let is_var = matches!(member.kind, MemberDeclKind::Property { is_var: true, .. });
                match pending.setter {
                    SetterState::Done => {}
                    SetterState::Seeking if !is_var => pending.setter = SetterState::Done,
                    SetterState::Seeking | SetterState::InheritedVar => {
                        let setter = member.setter_visibility.filter(|_| is_var);
                        if let Some(setter) =
                            setter.or((!inherits_member).then_some(member.visibility))
                        {
                            let widest = if is_var {
                                &mut widest_setter
                            } else {
                                &mut widest_introduced
                            };
                            keep_widest(widest, setter);
                            pending.setter = SetterState::Done;
                        } else {
                            pending.setter = SetterState::InheritedVar;
                        }
                    }
                }
                if pending.member || pending.setter != SetterState::Done {
                    walk.push_supertypes(tid, &decl, &bindings, pending);
                }
            }
            None => walk.push_supertypes(tid, &decl, &bindings, pending),
        }
    }
    VisibilityPair {
        member: widest.unwrap_or(Visibility::Public),
        setter: widest_setter.or(widest_introduced),
    }
}

/// Whether `overriding`, a member of the class at `class` of `file`'s `tree`,
/// overrides one that returns another type on the JVM. One that would return
/// a primitive then returns its wrapper: `override fun next(): Int` of an
/// `Iterator<Int>` returns an `Integer`, as a caller of `Iterator.next`
/// reads it.
pub(crate) fn overrides_another_result(
    db: &dyn Db,
    file: FileId,
    tree: &ItemTree,
    class: &ItemLoc,
    overriding: &Overriding<'_>,
) -> bool {
    let owner = class_at(db, file, tree, class);
    let key = ClassViewKey::of_file(db, file).declared();
    let own = OwnSignature::of(db, key, file, tree, owner, overriding);
    let Some(result) = &own.result else {
        return false;
    };
    let pending = PendingVisibility {
        member: false,
        setter: SetterState::Done,
    };
    let mut walk = SupertypeWalk {
        db,
        key,
        enclosing: &own.enclosing,
        stack: Vec::new(),
    };
    walk.push_supertypes(owner, &own.decl, &own.class, pending);
    let mut seen = FxHashSet::default();
    while let Some(Supertype { tid, arguments, .. }) = walk.stack.pop() {
        if !seen.insert(tid) {
            continue;
        }
        let decl = vlie_declaration_index::type_decl_in(db, key, tid);
        let written = Written::of(db, key, tid);
        let bindings = written.supertype_bindings(db, &decl.type_params(db), &arguments);
        let candidates = Candidates {
            db,
            tid,
            decl: &decl,
            written: &written,
            class_item: written
                .tree
                .and_then(|tree| vlie_declaration_index::class_item_for_fqn(tree, &tid.fqn(db))),
            bindings: &bindings,
            overriding,
            wanted: &own.parameters,
        };
        let differs = candidates
            .overridden()
            .and_then(|member| candidates.result(member.member_index))
            .is_some_and(|theirs| !theirs.is_exactly(result));
        if differs {
            return true;
        }
        walk.push_supertypes(tid, &decl, &bindings, pending);
    }
    false
}

fn class_at<'db>(db: &'db dyn Db, file: FileId, tree: &ItemTree, class: &ItemLoc) -> TypeId<'db> {
    TypeId::new(
        db,
        DeclOrigin::Source(file),
        vlie_declaration_index::compute_fqn(file, tree, class),
    )
}

/// The signature of an override as its class erases it.
struct OwnSignature<'db> {
    decl: Arc<TypeDecl>,
    /// The type variables of the class and of the instance classes around it.
    class: Vec<Binding>,
    /// The type variables of each instance class around the class.
    enclosing: Vec<(TypeId<'db>, Vec<Binding>)>,
    /// As the JVM orders them: context parameters, receiver, value parameters.
    parameters: Vec<Option<Erased>>,
    /// The written result type, `None` where it is left to inference.
    result: Option<Erased>,
}

impl<'db> OwnSignature<'db> {
    fn of(
        db: &'db dyn Db,
        key: ClassViewKey<'db>,
        file: FileId,
        tree: &ItemTree,
        owner: TypeId<'db>,
        overriding: &Overriding<'_>,
    ) -> Self {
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
        while let Some(enclosing) =
            vlie_declaration_index::enclosing_instance_class_in(db, key, cur)
        {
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
        let member_bindings =
            class_scope.bindings_of(&signature::item_params(overriding.type_params));
        let member_scope = Scope {
            bindings: &member_bindings,
            ..scope
        };
        // As the JVM orders them: context parameters, receiver, value parameters.
        let parameters = member_scope
            .params(overriding.context_params)
            .into_iter()
            .chain(overriding.receiver.map(|r| member_scope.erase(r)))
            .chain(member_scope.params(overriding.params))
            .collect();
        let result = overriding.result.and_then(|t| member_scope.erase(t));
        Self {
            decl: owner_decl,
            class: class_bindings,
            enclosing: enclosing_bindings,
            parameters,
            result,
        }
    }
}

/// How far along a supertype path the setter-visibility walk is.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
enum SetterState {
    /// Setter visibility is already settled or not applicable.
    Done,
    /// Looking for an overridden `var` (no intermediate `override var` seen yet).
    Seeking,
    /// Passed an intermediate `override var` that inherits its visibility:
    /// the ancestor `val`'s is the setter's if no ancestor `var` exists.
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
    stack: Vec<Supertype<'db>>,
}

impl<'db> SupertypeWalk<'_, 'db> {
    /// Push the direct supertypes of `class`, whose declaration is `decl`, as
    /// `self.key` reads them.
    fn push_supertypes(
        &mut self,
        class: TypeId<'db>,
        decl: &TypeDecl,
        bindings: &[Binding],
        pending: PendingVisibility,
    ) {
        for supertype in supertypes_in(self.db, self.key, class).iter() {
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
        }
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

    /// What the declaration of the member at `index` returns, `None` where it
    /// states nothing. A type variable is no class, whatever the override
    /// puts in its place.
    fn result(&self, index: u32) -> Option<Erased> {
        let written;
        let (scope, ty) = match self.tid.origin(self.db) {
            DeclOrigin::Source(_) => {
                let ty = match self.class_item?.members.get(index as usize)? {
                    MemberItem::Method(f) => f.return_type.as_ref()?,
                    MemberItem::Property(p) => p.type_ref.as_ref()?,
                    _ => return None,
                };
                (self.written.scope(self.db, self.bindings), ty)
            }
            _ => {
                let (kotlin, ty) = match self.decl.kotlin_member(index) {
                    Some(KotlinMemberInfo::Function(f)) => {
                        (true, kotlin_metadata_type_ref(&f.return_type))
                    }
                    Some(KotlinMemberInfo::Property(p)) => {
                        (true, kotlin_metadata_type_ref(&p.return_type))
                    }
                    _ => (false, self.decl.member_type_ref(self.db, index)?),
                };
                written = ty;
                let scope = Scope {
                    db: self.db,
                    source: None,
                    kotlin,
                    bindings: self.bindings,
                };
                (scope, &written)
            }
        };
        if scope.names_variable(ty) {
            Some(Erased::variable())
        } else {
            scope.erase(ty)
        }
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

    /// The type variables `type_params` of a supertype this file declares,
    /// each with the one of `arguments` the clause gives it.
    fn supertype_bindings(
        &self,
        db: &dyn Db,
        type_params: &[TypeParamDecl],
        arguments: &[Option<Erased>],
    ) -> Vec<Binding> {
        // A raw supertype leaves its variables to their bounds, which the
        // supertype's own file writes.
        self.scope(db, &[])
            .bindings_of(&signature::decl_params(type_params))
            .into_iter()
            .enumerate()
            .map(|(i, (name, bound))| match arguments.get(i) {
                Some(argument) => (name, argument.clone()),
                None => (name, bound),
            })
            .collect()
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
