// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Nullability scope composition and supertype/type-argument resolution for
//! [`super::bytecode::BytecodeTypeDecl`].

use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::{SmolStr, format_smolstr};
use vlie_salsa::{Db, TypeId};

use crate::declaration_resolver::{DirectSupertypes, TypeParameterScope};
use crate::item_tree::{Modifiers, Nullability};

use super::bytecode::BytecodeTypeDecl;
use super::bytecode_mapping::{binary_class_segments, split_stub_fqn};
use super::kotlin_builtins::{
    is_kotlin_builtin_named, kotlin_builtin_type_id, kotlin_builtin_type_id_in_view,
};
use super::kotlin_types;
use super::source_supertypes::enclosing_type_param;
use super::{DeclProvider, SupertypeTypeArg};

/// Composed nullability-default scope for a Java class file within its archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ScopeDefaults {
    pub(super) nullability: vlie_stubs::Nullability,
    pub(super) class_default_annotation: Option<SmolStr>,
    pub(super) params_default_annotation: Option<SmolStr>,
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
            && self.effective_scope_defaults(db).nullability
                == other.effective_scope_defaults(db).nullability
            && a.type_params == b.type_params
            && a.superclass == b.superclass
            && a.interfaces == b.interfaces
            && a.kotlin_info.as_ref().map(|info| &info.supertypes)
                == b.kotlin_info.as_ref().map(|info| &info.supertypes)
    }

    /// Effective `(nullability, class_default_annotation,
    /// params_default_annotation)` composed outermost-to-innermost across
    /// `module-info` -> `<pkg>.package-info` -> enclosing outer classes ->
    /// `self` within the same archive, memoized once per class declaration.
    pub(super) fn effective_scope_defaults(&self, db: &dyn Db) -> ScopeDefaults {
        if self.stub.kotlin_info.is_some() {
            return ScopeDefaults {
                nullability: self.stub.nullability_default,
                class_default_annotation: None,
                params_default_annotation: None,
            };
        }
        if let Some(cached) = self.scope_defaults.get() {
            return cached.clone();
        }
        // Compute outside any lock so Salsa cancellation unwinds cleanly.
        let computed = self.compute_scope_defaults(db);
        let _ = self.scope_defaults.set(computed.clone());
        computed
    }

    fn compute_scope_defaults(&self, db: &dyn Db) -> ScopeDefaults {
        let apply = |stub: &vlie_stubs::ClassStub,
                     null_def: &mut vlie_stubs::Nullability,
                     null_ann: &mut Option<SmolStr>,
                     params_ann: &mut Option<SmolStr>| {
            if stub.nullability_default == vlie_stubs::Nullability::NonNull {
                *null_def = vlie_stubs::Nullability::NonNull;
                *null_ann = stub.nullability_default_annotation.clone();
            } else if stub
                .nullability_default_annotation
                .as_deref()
                .is_some_and(vlie_stubs::is_null_unmarked_fqn)
            {
                *null_def = vlie_stubs::Nullability::Unknown;
                *null_ann = None;
            }
            if let Some(p) = &stub.params_default_annotation {
                *params_ann = Some(p.clone());
            }
        };

        let mut null_def = vlie_stubs::Nullability::Unknown;
        let mut null_ann = None;
        let mut params_ann = None;

        if let Some(classpath) = db.classpath()
            && let Some(entry) = classpath.jars(db).get(self.copy.jar_index as usize)
            && !entry.jdk_platform
        {
            let jar_id = entry.jar_id(db);
            let index = vlie_stubs::jar_class_index(db, jar_id);
            let mut apply_fqn = |fqn: &str| {
                if let Some(path) = index.class_path_for(fqn) {
                    let interned = vlie_salsa::InternedPath::new(db, SmolStr::new(path));
                    if let Some(stub) = vlie_stubs::lookup_class_stub(db, jar_id, interned) {
                        apply(&stub, &mut null_def, &mut null_ann, &mut params_ann);
                    }
                }
            };
            apply_fqn("module-info");
            let full = self.stub.fqn.as_str();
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
            if let Some(first_owner) = self.stub.enclosing_class.clone() {
                let mut enclosing_stubs: Vec<Arc<vlie_stubs::ClassStub>> = Vec::new();
                let mut seen_owners: FxHashSet<SmolStr> = FxHashSet::default();
                seen_owners.insert(self.stub.fqn.clone());
                let mut cur_owner = Some(first_owner);
                while let Some(owner_fqn) = cur_owner {
                    if !seen_owners.insert(owner_fqn.clone()) {
                        break;
                    }
                    let Some(path) = index.class_path_for(owner_fqn.as_str()) else {
                        break;
                    };
                    let interned = vlie_salsa::InternedPath::new(db, SmolStr::new(path));
                    let Some(owner_stub) = vlie_stubs::lookup_class_stub(db, jar_id, interned)
                    else {
                        break;
                    };
                    cur_owner = owner_stub.enclosing_class.clone();
                    enclosing_stubs.push(owner_stub);
                }
                for owner_stub in enclosing_stubs.iter().rev() {
                    apply(owner_stub, &mut null_def, &mut null_ann, &mut params_ann);
                }
            }
        }

        apply(&self.stub, &mut null_def, &mut null_ann, &mut params_ann);
        ScopeDefaults {
            nullability: null_def,
            class_default_annotation: null_ann,
            params_default_annotation: params_ann,
        }
    }

    /// The nullability every type reference in this declaration's own
    /// signatures carries.
    pub(super) fn default_nullability(&self, db: &dyn Db) -> Nullability {
        match self.effective_scope_defaults(db).nullability {
            vlie_stubs::Nullability::NonNull => Nullability::NotNull,
            vlie_stubs::Nullability::Nullable => Nullability::Nullable,
            vlie_stubs::Nullability::Unknown => Nullability::Unknown,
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
        let index = vlie_stubs::classpath_class_index(db, classpath);
        index.copies(&fqn).any(|copy| {
            jars.get(copy.jar_index as usize)
                .is_some_and(|entry| entry.jdk_platform)
        })
    }

    pub(super) fn resolve_type_ref<'db>(
        &self,
        db: &'db dyn Db,
        type_ref: &vlie_stubs::TypeRef,
    ) -> Option<TypeId<'db>> {
        let fqn_str = match type_ref {
            vlie_stubs::TypeRef::Single(name) => name.as_str(),
            vlie_stubs::TypeRef::Generic { base, .. } => base.as_str(),
            vlie_stubs::TypeRef::Array { .. } | vlie_stubs::TypeRef::TypeVariable(_) => {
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
    ) -> Option<&vlie_stubs::TypeRef> {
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
        written: &vlie_stubs::TypeRef,
    ) -> Option<vlie_stubs::TypeRef> {
        kotlin_types::restore_erased_supertype(&self.stub, written)
    }

    /// Read a signature's argument list with the Kotlin type that states its
    /// nullness and function shape. Enclosing type argument lists use the
    /// same reader as the supertype's own list.
    pub(super) fn resolve_supertype_arguments<'db>(
        &self,
        db: &'db dyn Db,
        own_param_names: &[&str],
        args: &[vlie_stubs::TypeArg],
        metadata: Option<&vlie_stubs::KotlinType>,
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
        arg: &vlie_stubs::TypeArg,
    ) -> SupertypeTypeArg<'db> {
        match arg {
            vlie_stubs::TypeArg::Type(type_ref) => {
                self.resolve_supertype_stub_type(db, own_param_names, type_ref)
            }
            vlie_stubs::TypeArg::Wildcard { bound: Some(bound) } => SupertypeTypeArg::Extends(
                Arc::new(self.resolve_supertype_stub_type(db, own_param_names, bound)),
            ),
            vlie_stubs::TypeArg::SuperWildcard { bound } => SupertypeTypeArg::Super(Arc::new(
                self.resolve_supertype_stub_type(db, own_param_names, bound),
            )),
            vlie_stubs::TypeArg::Wildcard { bound: None } => SupertypeTypeArg::Wildcard,
        }
    }

    /// [`Self::resolve_supertype_stub_type_arg`] for a type argument that is
    /// a type, an array or a primitive element included.
    fn resolve_supertype_stub_type<'db>(
        &self,
        db: &'db dyn Db,
        own_param_names: &[&str],
        type_ref: &vlie_stubs::TypeRef,
    ) -> SupertypeTypeArg<'db> {
        if let vlie_stubs::TypeRef::Array { inner, dims } = type_ref {
            let element = self.resolve_supertype_stub_type(db, own_param_names, inner);
            return (0..*dims).fold(element, |e, _| SupertypeTypeArg::Array(Arc::new(e)));
        }
        if let vlie_stubs::TypeRef::Single(name) = type_ref
            && let Some(p) = crate::collector::types::primitive_from_name(name)
        {
            return SupertypeTypeArg::Primitive(p);
        }
        if let vlie_stubs::TypeRef::TypeVariable(name) = type_ref {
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
                .resolve_type_ref(db, &vlie_stubs::TypeRef::Single(self.stub.fqn.clone()))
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
                let nested_args: &[vlie_stubs::TypeArg] = match type_ref {
                    vlie_stubs::TypeRef::Generic { args, .. } => args,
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
                    vlie_stubs::TypeRef::Generic {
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
