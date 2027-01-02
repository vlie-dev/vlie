// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tracked direct-supertype resolution and cycle recovery for source, local,
//! and anonymous classes.

use std::sync::Arc;

use vlie_declaration_index::{ClassViewKey, DirectSupertypes, SourceView, TypeScope};
use vlie_declaration_types::DeclKind;
use vlie_hir_queries::{declaring_body, function_body};
use vlie_item_tree::TypeRef;
use vlie_salsa::{Db, DeclOrigin, TypeId};

use crate::type_imports::HeaderScope;

use super::scopes::{body_scopes, class_in_body, class_in_scopes};
use super::source_file;

/// How often a cycle of clauses is iterated before it counts as one that
/// settles on no answer.
const MAX_CLAUSE_ITERATIONS: u32 = 16;

fn supertypes_initial<'db>(
    _db: &'db dyn Db,
    _id: salsa::Id,
    _previous: Option<&DirectSupertypes<'db>>,
    _owner: TypeId<'db>,
    _source_view: SourceView,
) -> DirectSupertypes<'db> {
    DirectSupertypes::default()
}

/// Take what the last iteration found. Two valid files can look names up
/// through each other's classes, and theirs settle. A clause whose name
/// resolves only while it doesn't resolve never settles, and has no answer.
fn supertypes_recover<'db>(
    _db: &'db dyn Db,
    cycle: &salsa::Cycle,
    _last: &DirectSupertypes<'db>,
    value: DirectSupertypes<'db>,
    _owner: TypeId<'db>,
    _source_view: SourceView,
) -> DirectSupertypes<'db> {
    if cycle.iteration() < MAX_CLAUSE_ITERATIONS {
        value
    } else {
        DirectSupertypes::default()
    }
}

/// The direct supertypes of the source class `owner`, its clauses resolved
/// where they are written; those its class file states when `jvm`.
#[salsa::tracked(
    returns(clone),
    cycle_initial = supertypes_initial,
    cycle_fn = supertypes_recover
)]
pub(super) fn source_supertypes<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    source_view: SourceView,
) -> DirectSupertypes<'db> {
    let Some(mut scope) = source_file(db, owner).and_then(|file| HeaderScope::of(db, file)) else {
        return DirectSupertypes::default();
    };
    if !matches!(owner.origin(db), DeclOrigin::Source(_)) {
        return body_supertypes(db, &scope, owner);
    }
    let jvm = source_view == SourceView::Jvm;
    let view = match source_view {
        SourceView::Jvm => ClassViewKey::POOL.jvm(),
        SourceView::Declared => ClassViewKey::POOL,
        SourceView::Unaugmented => {
            scope = scope.unaugmented();
            ClassViewKey::POOL.unaugmented()
        }
    };
    let decl = vlie_declaration_index::type_decl_in(db, view, owner);
    // A file facade writes no clause.
    if let Some(supertypes) = decl.binary_supertypes(db) {
        return supertypes;
    }
    let kind = decl.kind(db);
    if kind == DeclKind::Error {
        return DirectSupertypes::default();
    }
    let enclosing: Vec<_> = std::iter::successors(
        vlie_declaration_index::enclosing_class_type_id(db, owner),
        |&class| vlie_declaration_index::enclosing_class_type_id(db, class),
    )
    .collect();
    let own_params = decl.type_params(db);
    let own_names: Vec<&str> = own_params.iter().map(|tp| tp.name.as_str()).collect();
    let written = TypeScope::for_header(db, scope.file(), owner, &enclosing, &own_names);
    Clauses {
        db,
        scope: &scope,
        owner,
        kind,
        java_roots: jvm || !scope.is_kotlin(),
    }
    .supertypes(decl.superclass().as_ref(), &decl.interfaces(), |ty| {
        class_in_scopes(db, &scope, written, ty)
    })
}

/// Written supertype type references of a local or anonymous class, paired
/// with its own declared type parameters (empty for anonymous classes).
pub(crate) fn body_supertype_type_refs(
    db: &dyn Db,
    owner: TypeId<'_>,
) -> (Vec<TypeRef>, Vec<vlie_item_tree::TypeParam>) {
    let Some((func, index)) = declaring_body(db, owner) else {
        return (Vec::new(), Vec::new());
    };
    let body = &function_body(db, func).body;
    match owner.origin(db) {
        DeclOrigin::Local { .. } => {
            let Some(info) = body.local_classes.get(index as usize) else {
                return (Vec::new(), Vec::new());
            };
            let mut refs = Vec::new();
            if let Some(sc) = &info.superclass {
                refs.push(sc.clone());
            }
            refs.extend(info.interfaces.iter().cloned());
            (refs, info.type_params.to_vec())
        }
        DeclOrigin::Anonymous { .. } => {
            let Some(info) = body.anonymous_classes.get(index as usize) else {
                return (Vec::new(), Vec::new());
            };
            if info.is_enum_constant_body() || info.qualified {
                return (Vec::new(), Vec::new());
            }
            let mut refs = Vec::new();
            if !matches!(info.base_type, TypeRef::Error) {
                refs.push(info.base_type.clone());
            }
            refs.extend(info.other_supertypes.iter().cloned());
            (refs, Vec::new())
        }
        _ => (Vec::new(), Vec::new()),
    }
}

/// Whether `view` reads `owner` as an interface.
fn is_interface<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, owner: TypeId<'db>) -> bool {
    let kind = if matches!(owner.origin(db), DeclOrigin::Local { .. }) {
        vlie_hir_queries::local_class_item(db, owner).map(|class| DeclKind::from(class.kind))
    } else {
        Some(vlie_declaration_index::type_decl_in(db, view, owner).kind(db))
    };
    kind.is_some_and(|kind| kind.is_interface_like() || kind == DeclKind::AnnotationDecl)
}

/// The class whose clauses are resolved.
struct Clauses<'a, 'db> {
    db: &'db dyn Db,
    scope: &'a HeaderScope,
    owner: TypeId<'db>,
    kind: DeclKind,
    /// Whether the implicit supertypes are Java's, which those of a Kotlin
    /// class are in its class file.
    java_roots: bool,
}

impl<'db> Clauses<'_, 'db> {
    /// The supertypes the written `superclass` and `interfaces` name, by
    /// `resolve`, with the implicit ones. The item tree of a Kotlin class
    /// keeps its supertypes in the order they are written, the first in the
    /// superclass's place, so they are told apart by what they resolve to.
    fn supertypes(
        &self,
        superclass: Option<&TypeRef>,
        interfaces: &[TypeRef],
        resolve: impl Fn(&TypeRef) -> Option<TypeId<'db>>,
    ) -> DirectSupertypes<'db> {
        let kotlin = self.scope.is_kotlin();
        let mut class = superclass.and_then(&resolve);
        let mut implemented: Vec<_> = interfaces.iter().filter_map(&resolve).collect();
        let complete =
            superclass.is_some() == class.is_some() && implemented.len() == interfaces.len();
        // In Kotlin any written entry can name the superclass, so an
        // unresolved one leaves that edge unknown unless another entry
        // resolves to a class — except for enums, which cannot inherit from a
        // class and always have `kotlin.Enum` (or `java.lang.Enum` in JVM
        // views) as their implicit superclass.
        let can_supply_implicit = if kotlin {
            complete || self.kind == DeclKind::Enum
        } else {
            superclass.is_none()
        };
        if kotlin {
            let view = self.scope.view(self.db);
            let mut written: Vec<_> = class.into_iter().chain(implemented).collect();
            class = written
                .iter()
                .position(|&id| !is_interface(self.db, view, id))
                .map(|i| written.remove(i));
            implemented = written;
        }
        if class.is_none() && can_supply_implicit {
            class = self.implicit_superclass(implemented.is_empty() && interfaces.is_empty());
        }
        if self.kind == DeclKind::AnnotationDecl {
            let file = self.scope.file();
            implemented.extend(if self.java_roots {
                vlie_declaration_index::resolve_type_id_from(
                    self.db,
                    file,
                    "java.lang.annotation",
                    "Annotation",
                )
            } else {
                self.kotlin_root("Annotation")
            });
        }
        DirectSupertypes {
            superclass: class,
            interfaces: implemented.into(),
            complete,
        }
    }

    /// The superclass a declaration that writes none has (JLS 8.1.4, 8.9,
    /// 8.10). A Java interface without superinterfaces has `Object` as a
    /// direct supertype too (JLS 4.10.2).
    fn implicit_superclass(&self, no_interfaces: bool) -> Option<TypeId<'db>> {
        let interface = self.kind.is_interface_like();
        let (package, name) = match self.kind {
            DeclKind::AnnotationDecl => return None,
            _ if interface && !(self.java_roots && no_interfaces) => return None,
            DeclKind::Enum if self.java_roots => ("java.lang", "Enum"),
            DeclKind::Record if self.java_roots => ("java.lang", "Record"),
            _ if self.java_roots => ("java.lang", "Object"),
            DeclKind::Enum => ("kotlin", "Enum"),
            _ => ("kotlin", "Any"),
        };
        let fqn = self.owner.fqn(self.db);
        if fqn.package == package && *fqn.class_path == [name] {
            return None;
        }
        if self.java_roots {
            vlie_declaration_index::resolve_type_id_from(self.db, self.scope.file(), package, name)
        } else {
            self.kotlin_root(name)
        }
    }

    /// The Kotlin root `name` as the file sees it, or else as any archive of
    /// the workspace declares it. A compilation without the standard library
    /// still has classes whose inherited members are known, where the modeled
    /// root would leave them unknown.
    fn kotlin_root(&self, name: &str) -> Option<TypeId<'db>> {
        vlie_declaration_index::resolve_type_id_from(self.db, self.scope.file(), "kotlin", name)
            .or_else(|| vlie_declaration_index::kotlin_builtin_type_id(self.db, name))
    }
}

/// The supertypes of the local or anonymous class `owner`.
fn body_supertypes<'db>(
    db: &'db dyn Db,
    scope: &HeaderScope,
    owner: TypeId<'db>,
) -> DirectSupertypes<'db> {
    let Some((func, index)) = declaring_body(db, owner) else {
        return DirectSupertypes::default();
    };
    let body = &function_body(db, func).body;
    let clauses = |kind| Clauses {
        db,
        scope,
        owner,
        kind,
        java_roots: !scope.is_kotlin(),
    };
    if matches!(owner.origin(db), DeclOrigin::Local { .. }) {
        let Some(info) = body.local_classes.get(index as usize) else {
            return DirectSupertypes::default();
        };
        let scopes = body_scopes(db, func, owner);
        return clauses(info.kind.into()).supertypes(
            info.superclass.as_ref(),
            &info.interfaces,
            |ty| class_in_body(db, scope, owner, &scopes, &info.type_params, ty),
        );
    }
    let Some(info) = body.anonymous_classes.get(index as usize) else {
        return DirectSupertypes::default();
    };
    if info.is_enum_constant_body() {
        let constant_of = vlie_hir_queries::inner_class_type_id(db, func)
            .or_else(|| crate::enclosing_type_ids(db, func).first().copied());
        return DirectSupertypes {
            complete: constant_of.is_some(),
            superclass: constant_of,
            interfaces: Arc::from([]),
        };
    }
    if info.qualified {
        return DirectSupertypes::default();
    }
    let scopes = body_scopes(db, func, owner);
    // A bare Kotlin `object {}` lowers with `base_type = TypeRef::Error`
    // and no other supertypes; treat it as having no written supertype
    // so that it has the implicit `kotlin.Any` root.
    let superclass = (!(scope.is_kotlin()
        && matches!(info.base_type, TypeRef::Error)
        && info.other_supertypes.is_empty()))
    .then_some(&info.base_type);
    let clauses = clauses(DeclKind::Class);
    let mut supertypes = clauses.supertypes(superclass, &info.other_supertypes, |ty| {
        class_in_body(db, scope, owner, &scopes, &[], ty)
    });
    if !scope.is_kotlin()
        && let Some(base) = supertypes.superclass
        && is_interface(db, scope.view(db), base)
    {
        supertypes.superclass = clauses.implicit_superclass(true);
        supertypes.interfaces = Arc::from([base]);
    }
    supertypes
}
