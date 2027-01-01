// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Nullability scope composition and supertype/type-argument resolution for
//! [`super::bytecode::BytecodeTypeDecl`].

use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::{SmolStr, format_smolstr};
use vlie_salsa::{Db, FqName, TypeId};

use crate::declaration_resolver::{DirectSupertypes, TypeParameterScope};
use vlie_item_tree::item_tree::{Modifiers, Nullability};

use super::bytecode::BytecodeTypeDecl;
use super::kotlin_builtins::{
    is_kotlin_builtin_named, kotlin_builtin_type_id, kotlin_builtin_type_id_in_view,
};
use super::kotlin_types;
use super::source_supertypes::enclosing_type_param;
use super::{DeclProvider, JavaNullabilityScopes, SupertypeTypeArg};
use vlie_declaration_types::bytecode_mapping::{
    binary_class_segments, split_stub_fqn, stub_fqn_to_def_fqn,
};

/// Adds what `stub` states for the types in its scope to the `scopes` around
/// it.
fn apply_scope_defaults(
    stub: &vlie_binary_declarations::ClassStub,
    scopes: &mut JavaNullabilityScopes,
) {
    if let Some(marking) = stub.null_marking() {
        scopes.null_marked = marking == vlie_binary_declarations::Nullability::NonNull;
    }
    if !stub.nullability_scope_annotations.is_empty() {
        scopes
            .annotations
            .push(stub.nullability_scope_annotations.clone());
    }
}

/// Salsa-tracked nullability scope defaults for a non-JDK archive class,
/// tracking dependencies on `module-info`, `<pkg>.package-info`, and every
/// enclosing outer class stub in the same archive so incremental archive edits
/// invalidate inner classes even when their own `ClassStub` is unchanged.
#[salsa::tracked(returns(clone))]
fn jar_class_scope_defaults<'db>(
    db: &'db dyn Db,
    jar_id: vlie_salsa::JarId<'db>,
    class_path: vlie_salsa::InternedPath<'db>,
) -> Option<JavaNullabilityScopes> {
    let stub = vlie_library_index::lookup_class_stub(db, jar_id, class_path)?;
    let mut scopes = JavaNullabilityScopes::default();

    let index = vlie_library_index::jar_class_index(db, jar_id);
    let mut apply_fqn = |fqn: &str| {
        if let Some(path) = index.class_path_for(fqn) {
            let interned = vlie_salsa::InternedPath::new(db, SmolStr::new(path));
            if let Some(owner) = vlie_library_index::lookup_class_stub(db, jar_id, interned) {
                apply_scope_defaults(&owner, &mut scopes);
            }
        }
    };
    apply_fqn("module-info");
    let full = stub.fqn.as_str();
    if let Some((pkg, _)) = full.rsplit_once('.')
        && !pkg.is_empty()
    {
        let pkg_info = format_smolstr!("{pkg}.package-info");
        apply_fqn(&pkg_info);
    }
    // Follow actual class-file lexical-owner metadata (`enclosing_class`
    // from `InnerClasses` / `EnclosingMethod`) rather than splitting on
    // `$`, so top-level classes legally named `Outer$Helper` never
    // inherit `Outer`'s `@NullMarked` default. Guard against cycles in
    // malformed class files.
    if let Some(first_owner) = stub.enclosing_class.clone() {
        let mut enclosing_stubs: Vec<Arc<vlie_binary_declarations::ClassStub>> = Vec::new();
        let mut seen_owners: FxHashSet<SmolStr> = FxHashSet::default();
        seen_owners.insert(stub.fqn.clone());
        let mut cur_owner = Some(first_owner);
        while let Some(owner_fqn) = cur_owner {
            if !seen_owners.insert(owner_fqn.clone()) {
                break;
            }
            let Some(path) = index.class_path_for(owner_fqn.as_str()) else {
                break;
            };
            let interned = vlie_salsa::InternedPath::new(db, SmolStr::new(path));
            let Some(owner_stub) = vlie_library_index::lookup_class_stub(db, jar_id, interned)
            else {
                break;
            };
            cur_owner = owner_stub.enclosing_class.clone();
            enclosing_stubs.push(owner_stub);
        }
        for owner_stub in enclosing_stubs.iter().rev() {
            apply_scope_defaults(owner_stub, &mut scopes);
        }
    }

    apply_scope_defaults(&stub, &mut scopes);
    Some(scopes)
}

impl BytecodeTypeDecl {
    /// `TypeDecl::same_supertype_walk` for two class-file copies.
    pub(super) fn same_supertype_walk(&self, db: &dyn Db, other: &Self) -> bool {
        let (a, b) = (&*self.stub, &*other.stub);
        // Full stub references include generic arguments and the entire
        // chain of enclosing types used for nested generic supertypes.
        self.kind(db) == other.kind(db)
            && self.modifiers(db).contains(Modifiers::STATIC)
                == other.modifiers(db).contains(Modifiers::STATIC)
            && a.is_inner == b.is_inner
            && a.unreadable.is_some() == b.unreadable.is_some()
            && self.default_nullability(db) == other.default_nullability(db)
            && a.type_params == b.type_params
            && a.superclass == b.superclass
            && a.interfaces == b.interfaces
            && a.kotlin_info.as_ref().map(|info| &info.supertypes)
                == b.kotlin_info.as_ref().map(|info| &info.supertypes)
    }

    /// Canonical [`FqName`] of this bytecode declaration, preserving literal
    /// `$` in top-level and nested class names by following `enclosing_class`
    /// metadata within the same archive instead of blindly splitting on `$`.
    pub(super) fn canonical_fqn(&self, db: &dyn Db) -> FqName {
        let Some(first_owner) = self.stub.enclosing_class.clone() else {
            return stub_fqn_to_def_fqn(&self.stub.fqn);
        };
        let fallback = || {
            let (pkg, simple) = split_stub_fqn(&self.stub.fqn);
            let class_path: Box<[SmolStr]> = binary_class_segments(simple)
                .into_iter()
                .map(SmolStr::new)
                .collect();
            FqName::new(SmolStr::new(pkg), class_path)
        };
        let Some(classpath) = db.classpath() else {
            return fallback();
        };
        let Some(entry) = classpath.jars(db).get(self.copy.jar_index as usize) else {
            return fallback();
        };
        let jar_id = entry.jar_id(db);
        let index = vlie_library_index::jar_class_index(db, jar_id);
        let mut seen: FxHashSet<SmolStr> = FxHashSet::default();
        seen.insert(self.stub.fqn.clone());
        let mut segments: Vec<SmolStr> = Vec::new();
        let mut cur_fqn = self.stub.fqn.clone();
        let mut cur_owner = Some(first_owner);
        while let Some(owner_fqn) = cur_owner {
            if !seen.insert(owner_fqn.clone()) {
                return fallback();
            }
            let Some(child_simple) = cur_fqn
                .strip_prefix(owner_fqn.as_str())
                .and_then(|rest| rest.strip_prefix('$'))
                .filter(|s| !s.is_empty())
            else {
                return fallback();
            };
            segments.push(SmolStr::new(child_simple));
            let Some(path) = index.class_path_for(owner_fqn.as_str()) else {
                return fallback();
            };
            let interned = vlie_salsa::InternedPath::new(db, SmolStr::new(path));
            let Some(owner_stub) = vlie_library_index::lookup_class_stub(db, jar_id, interned)
            else {
                return fallback();
            };
            cur_fqn = owner_stub.fqn.clone();
            cur_owner = owner_stub.enclosing_class.clone();
        }
        let (pkg, top_simple) = split_stub_fqn(&cur_fqn);
        segments.push(SmolStr::new(top_simple));
        segments.reverse();
        FqName::new(SmolStr::new(pkg), segments.into_boxed_slice())
    }

    /// The scopes that default the nullability of this class's types:
    /// `module-info` -> `<pkg>.package-info` -> enclosing outer classes ->
    /// `self` within the same archive, memoized via a Salsa tracked query.
    /// An inner `@NullUnmarked` cancels an outer `@NullMarked`, and an inner
    /// `@NullMarked` re-enables it.
    pub(super) fn nullability_scopes(&self, db: &dyn Db) -> JavaNullabilityScopes {
        if let Some(classpath) = db.classpath()
            && let Some(entry) = classpath.jars(db).get(self.copy.jar_index as usize)
            && !entry.jdk_platform
        {
            let jar_id = entry.jar_id(db);
            let path = vlie_salsa::InternedPath::new(db, self.copy.class_path.clone());
            if let Some(scopes) = jar_class_scope_defaults(db, jar_id, path) {
                return scopes;
            }
        }
        let mut scopes = JavaNullabilityScopes::default();
        apply_scope_defaults(&self.stub, &mut scopes);
        scopes
    }

    /// The nullability every type reference in this declaration's own
    /// signatures carries.
    pub(super) fn default_nullability(&self, db: &dyn Db) -> Nullability {
        let default = if self.stub.kotlin_info.is_some() {
            self.stub.nullability_default
        } else if self.nullability_scopes(db).null_marked {
            vlie_binary_declarations::Nullability::NonNull
        } else {
            vlie_binary_declarations::Nullability::Unknown
        };
        match default {
            vlie_binary_declarations::Nullability::NonNull => Nullability::NotNull,
            vlie_binary_declarations::Nullability::Nullable => Nullability::Nullable,
            vlie_binary_declarations::Nullability::Unknown => Nullability::Unknown,
        }
    }

    /// Whether `self` or any classpath copy of `pkg.outer` lives in a JDK
    /// platform archive (`modules`, `ct.sym`, or `rt.jar`).
    fn prefers_classpath(&self, db: &dyn Db, pkg: &str, outer: &str) -> bool {
        let Some(classpath) = db.classpath() else {
            return false;
        };
        let jars = classpath.jars(db);
        if jars
            .get(self.copy.jar_index as usize)
            .is_some_and(|entry| entry.jdk_platform)
        {
            return true;
        }
        let fqn = if pkg.is_empty() {
            SmolStr::new(outer)
        } else {
            format_smolstr!("{pkg}.{outer}")
        };
        let index = vlie_library_index::classpath_class_index(db, classpath);
        index.copies(&fqn).any(|copy| {
            jars.get(copy.jar_index as usize)
                .is_some_and(|entry| entry.jdk_platform)
        })
    }

    pub(super) fn resolve_type_ref<'db>(
        &self,
        db: &'db dyn Db,
        type_ref: &vlie_binary_declarations::TypeRef,
    ) -> Option<TypeId<'db>> {
        let fqn_str = match type_ref {
            vlie_binary_declarations::TypeRef::Single(name) => name.as_str(),
            vlie_binary_declarations::TypeRef::Generic { base, .. } => base.as_str(),
            vlie_binary_declarations::TypeRef::Array { .. }
            | vlie_binary_declarations::TypeRef::TypeVariable(_) => {
                return None;
            }
        };
        let (pkg, simple) = split_stub_fqn(fqn_str);
        // Split `$`-joined binary nested names into segments and walk declared
        // nested types so bytecode references converge on the same canonical
        // `TypeId` (`["Map", "Entry"]`) as source-side dotted references.
        let mut segments = binary_class_segments(simple).into_iter();
        let outer = segments.next()?;
        let view = self
            .compilation
            .as_ref()
            .map(|c| crate::ClassViewKey::of_compilation_view(db, c.clone()));
        // A class-file reference whose outer class is available only in the
        // pool must resolve every '$' segment there too (JLS 13.1). Keep the
        // compilation for a visible outer so hidden nested copies stay hidden.
        let (mut tid, nested_view) = if let Some(view) = view {
            match crate::resolve_type_id_in_view(db, view, pkg, outer) {
                Some(tid) => (tid, view),
                None => match crate::classpath_type_id(db, pkg, outer) {
                    Some(tid) => (tid, crate::ClassViewKey::POOL),
                    None if is_kotlin_builtin_named(pkg, outer) => {
                        (kotlin_builtin_type_id_in_view(db, view, outer)?, view)
                    }
                    None => return None,
                },
            }
        } else {
            let tid = if self.prefers_classpath(db, pkg, outer) {
                crate::classpath_type_id(db, pkg, outer)
                    .or_else(|| crate::resolve_type_id(db, pkg, outer))
            } else {
                crate::resolve_type_id(db, pkg, outer)
            }
            .or_else(|| {
                (!self.java_view && is_kotlin_builtin_named(pkg, outer))
                    .then(|| kotlin_builtin_type_id(db, outer))
                    .flatten()
            })?;
            (tid, crate::ClassViewKey::POOL)
        };
        for segment in segments {
            tid = crate::declared_nested_type_id_in(db, nested_view, tid, segment)?;
        }
        Some(view.map_or(tid, |view| crate::canonical_in_view(db, view, tid)))
    }

    /// The classes the class file's `super_class` and `interfaces` name.
    pub(super) fn supertypes<'db>(&self, db: &'db dyn Db) -> DirectSupertypes<'db> {
        let written = self.stub.superclass.as_ref();
        let superclass = written.and_then(|sc| self.resolve_type_ref(db, sc));
        let interfaces: Arc<[TypeId<'db>]> = self
            .stub
            .interfaces
            .iter()
            .filter_map(|iface| self.resolve_type_ref(db, iface))
            .collect();
        DirectSupertypes {
            complete: written.is_some() == superclass.is_some()
                && interfaces.len() == self.stub.interfaces.len(),
            superclass,
            interfaces,
        }
    }

    /// The class-file `extends` or `implements` entry that names `supertype`.
    pub(super) fn supertype_ref<'db>(
        &self,
        db: &'db dyn Db,
        supertype: TypeId<'db>,
    ) -> Option<&vlie_binary_declarations::TypeRef> {
        self.stub
            .superclass
            .iter()
            .chain(self.stub.interfaces.iter())
            .find(|type_ref| self.resolve_type_ref(db, type_ref) == Some(supertype))
    }

    /// The Kotlin view of a supertype whose JVM signature omits arguments.
    /// Java readers keep the class file's original signature, including
    /// raw types at every level.
    pub(super) fn restored_supertype(
        &self,
        written: &vlie_binary_declarations::TypeRef,
    ) -> Option<vlie_binary_declarations::TypeRef> {
        kotlin_types::restore_erased_supertype(&self.stub, written)
    }

    pub(super) fn resolve_supertype_type_args<'db>(
        &self,
        db: &'db dyn Db,
        supertype: TypeId<'db>,
    ) -> Arc<[SupertypeTypeArg<'db>]> {
        let own_param_names: Vec<&str> = self
            .stub
            .type_params
            .iter()
            .map(|tp| tp.name.as_str())
            .collect();
        let Some(written) = self.supertype_ref(db, supertype) else {
            return Arc::from([]);
        };
        let metadata_projection = (!self.java_view)
            .then(|| self.restored_supertype(written))
            .flatten();
        let vlie_binary_declarations::TypeRef::Generic { base, args, .. } =
            metadata_projection.as_ref().unwrap_or(written)
        else {
            return Arc::from([]);
        };
        let metadata = kotlin_types::declared_supertype(&self.stub, base);
        self.resolve_supertype_arguments(db, &own_param_names, args, metadata)
    }

    pub(super) fn resolve_supertype_enclosing_type_args<'db>(
        &self,
        db: &'db dyn Db,
        supertype: TypeId<'db>,
    ) -> Arc<[Arc<[SupertypeTypeArg<'db>]>]> {
        let own_param_names: Vec<&str> = self
            .stub
            .type_params
            .iter()
            .map(|tp| tp.name.as_str())
            .collect();
        let Some(written) = self.supertype_ref(db, supertype) else {
            return Arc::from([]);
        };
        let metadata_projection = (!self.java_view)
            .then(|| self.restored_supertype(written))
            .flatten();
        let vlie_binary_declarations::TypeRef::Generic { base, outer, .. } =
            metadata_projection.as_ref().unwrap_or(written)
        else {
            return Arc::from([]);
        };
        let mut metadata_outer =
            kotlin_types::declared_supertype(&self.stub, base).and_then(|ty| ty.outer.as_deref());
        std::iter::successors(outer.as_deref(), |level| match level {
            vlie_binary_declarations::TypeRef::Generic { outer, .. } => outer.as_deref(),
            _ => None,
        })
        .map(|level| {
            let metadata = metadata_outer;
            metadata_outer = metadata.and_then(|ty| ty.outer.as_deref());
            match level {
                vlie_binary_declarations::TypeRef::Generic { args, .. } => {
                    self.resolve_supertype_arguments(db, &own_param_names, args, metadata)
                }
                _ => Arc::from([]),
            }
        })
        .collect()
    }

    /// Read a signature's argument list with the Kotlin type that states its
    /// nullness and function shape. Enclosing type argument lists use the
    /// same reader as the supertype's own list.
    pub(super) fn resolve_supertype_arguments<'db>(
        &self,
        db: &'db dyn Db,
        own_param_names: &[&str],
        args: &[vlie_binary_declarations::TypeArg],
        metadata: Option<&vlie_binary_declarations::KotlinType>,
    ) -> Arc<[SupertypeTypeArg<'db>]> {
        let arguments = args
            .iter()
            .map(|arg| self.resolve_supertype_stub_type_arg(db, own_param_names, arg));
        match metadata
            .map(|ty| ty.arguments.as_slice())
            .filter(|written| written.len() == args.len())
        {
            Some(written) => arguments
                .zip(written)
                .map(|(argument, written)| kotlin_types::state_nullness(db, argument, written))
                .collect(),
            None => arguments.collect(),
        }
    }

    /// Resolve one type argument of a supertype reference (`extends
    /// Bar<X, Y>`'s `X`/`Y`) to a [`SupertypeTypeArg`].
    fn resolve_supertype_stub_type_arg<'db>(
        &self,
        db: &'db dyn Db,
        own_param_names: &[&str],
        arg: &vlie_binary_declarations::TypeArg,
    ) -> SupertypeTypeArg<'db> {
        match arg {
            vlie_binary_declarations::TypeArg::Type(type_ref) => {
                self.resolve_supertype_stub_type(db, own_param_names, type_ref)
            }
            vlie_binary_declarations::TypeArg::Wildcard { bound: Some(bound) } => {
                SupertypeTypeArg::Extends(Arc::new(self.resolve_supertype_stub_type(
                    db,
                    own_param_names,
                    bound,
                )))
            }
            vlie_binary_declarations::TypeArg::SuperWildcard { bound } => SupertypeTypeArg::Super(
                Arc::new(self.resolve_supertype_stub_type(db, own_param_names, bound)),
            ),
            vlie_binary_declarations::TypeArg::Wildcard { bound: None } => {
                SupertypeTypeArg::Wildcard
            }
        }
    }

    /// [`Self::resolve_supertype_stub_type_arg`] for a type argument that is
    /// a type, an array or a primitive element included.
    fn resolve_supertype_stub_type<'db>(
        &self,
        db: &'db dyn Db,
        own_param_names: &[&str],
        type_ref: &vlie_binary_declarations::TypeRef,
    ) -> SupertypeTypeArg<'db> {
        if let vlie_binary_declarations::TypeRef::Array { inner, dims } = type_ref {
            let element = self.resolve_supertype_stub_type(db, own_param_names, inner);
            return (0..*dims).fold(element, |e, _| SupertypeTypeArg::Array(Arc::new(e)));
        }
        if let vlie_binary_declarations::TypeRef::Single(name) = type_ref
            && let Some(p) = vlie_item_tree::collector::primitive_from_name(name)
        {
            return SupertypeTypeArg::Primitive(p);
        }
        if let vlie_binary_declarations::TypeRef::TypeVariable(name) = type_ref {
            if let Some(idx) = own_param_names.iter().position(|n| *n == name.as_str()) {
                return u16::try_from(idx)
                    .map_or(SupertypeTypeArg::Unresolved, SupertypeTypeArg::OwnTypeParam);
            }
            let view = self
                .compilation
                .as_ref()
                .map_or(crate::ClassViewKey::POOL, |comp| {
                    crate::ClassViewKey::of_compilation_view(db, comp.clone())
                });
            let this = self
                .resolve_type_ref(
                    db,
                    &vlie_binary_declarations::TypeRef::Single(self.stub.fqn.clone()),
                )
                .unwrap_or_else(|| TypeId::new(db, self.origin.clone(), self.fqn(db)));
            let enclosing: Vec<TypeId<'db>> =
                std::iter::successors(crate::enclosing_class_type_id_in(db, view, this), |c| {
                    crate::enclosing_class_type_id_in(db, view, *c)
                })
                .collect();
            if let Some(found) =
                enclosing_type_param(db, view, TypeParameterScope::All, &enclosing, name.as_str())
            {
                return found;
            }
        }
        match self.resolve_type_ref(db, type_ref) {
            Some(tid) => {
                let view = self
                    .compilation
                    .as_ref()
                    .map_or(crate::ClassViewKey::POOL, |comp| {
                        crate::ClassViewKey::of_compilation_view(db, comp.clone())
                    });
                let nested_args: &[vlie_binary_declarations::TypeArg] = match type_ref {
                    vlie_binary_declarations::TypeRef::Generic { args, .. } => args,
                    _ => &[],
                };
                let nested: Arc<[SupertypeTypeArg<'db>]> = nested_args
                    .iter()
                    .map(|a| self.resolve_supertype_stub_type_arg(db, own_param_names, a))
                    .collect();
                // A signature writes an inner class's enclosing type before
                // it unless that type is raw, so one it leaves out is raw at
                // every level.
                let written_enclosing = match type_ref {
                    vlie_binary_declarations::TypeRef::Generic {
                        outer: Some(outer), ..
                    } if crate::enclosing_instance_class_in(db, view, tid).is_some() => Some(
                        Arc::new(self.resolve_supertype_stub_type(db, own_param_names, outer)),
                    ),
                    _ => raw_written_enclosing(db, view, tid),
                };
                SupertypeTypeArg::Concrete(tid, nested, written_enclosing)
            }
            None => SupertypeTypeArg::Unresolved,
        }
    }
}

/// The enclosing type a class file writes for the inner class `tid` when its
/// signature names `tid` alone: each enclosing instance class without
/// arguments, or `None` when `tid` isn't inner.
fn raw_written_enclosing<'db>(
    db: &'db dyn Db,
    view: crate::ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Option<Arc<SupertypeTypeArg<'db>>> {
    let enclosing = crate::enclosing_instance_class_in(db, view, tid)?;
    Some(Arc::new(SupertypeTypeArg::Concrete(
        enclosing,
        Arc::from([]),
        raw_written_enclosing(db, view, enclosing),
    )))
}
