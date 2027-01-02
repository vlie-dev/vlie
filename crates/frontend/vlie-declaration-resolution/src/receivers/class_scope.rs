// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Class-scoped `TypeRef` resolution (JLS 6.3, 6.4.1, 6.5.5, 8.1.4, 8.5).

use smallvec::{SmallVec, smallvec};
use smol_str::SmolStr;
use vlie_declaration_index::{ClassViewKey, TypeScope};
use vlie_item_tree::{Name, TypeRef};
use vlie_salsa::{Db, DeclOrigin, TypeId};

use crate::hierarchy::java_scope_name;
use crate::import_map::FileImportMap;
use crate::type_imports::{TypeImports, class_named_in_file, kotlin_class_named};

use super::type_var_bounds::bound_static_member_type;

/// A place in a Java file where a type is written.
#[derive(Clone, Debug)]
pub(crate) struct JavaScope<'db> {
    /// The class whose header the type is in, outside which its own member
    /// types are (JLS 6.3, 8.1.4).
    pub(crate) header: Option<TypeId<'db>>,
    /// The type parameters of that class, or of the method or constructor
    /// whose signature or body the type is in, each with its bounds.
    pub(crate) params: Vec<(Name, Box<[TypeRef]>)>,
    /// The classes around it, innermost first.
    pub(crate) enclosing: Vec<TypeId<'db>>,
}

impl<'db> JavaScope<'db> {
    /// The header of `class`, a class inside `enclosing`.
    pub(super) fn header_of(
        db: &'db dyn Db,
        view: ClassViewKey<'db>,
        class: TypeId<'db>,
        enclosing: &[TypeId<'db>],
    ) -> Self {
        Self {
            header: Some(class),
            params: vlie_hir_queries::class_type_params(db, view, class)
                .iter()
                .map(|tp| (tp.name.clone(), tp.bounds.clone()))
                .collect(),
            enclosing: enclosing.to_vec(),
        }
    }

    /// The position of the type parameter `name`.
    pub(crate) fn param(&self, name: &str) -> Option<usize> {
        self.params
            .iter()
            .position(|(param, _)| param.as_str() == name)
    }
}

/// A type variable and where its declaration stands, in which its bounds are
/// written.
#[derive(Clone, Debug)]
pub(crate) struct TypeVar<'db> {
    /// Its position in the parameters of `declared_in`.
    pub(crate) index: usize,
    pub(crate) declared_in: JavaScope<'db>,
}

impl<'db> TypeVar<'db> {
    /// What tells this variable from the others a lookup reads.
    pub(super) fn key(&self) -> VisitingTypeVar<'db> {
        (
            self.declared_in.header,
            self.declared_in.params[self.index].0.clone(),
        )
    }

    pub(super) fn bounds(&self) -> &[TypeRef] {
        &self.declared_in.params[self.index].1
    }
}

/// A type variable whose bounds a resolution is reading: its class, `None`
/// for a type parameter of a method or constructor, and its name.
pub(super) type VisitingTypeVar<'db> = (Option<TypeId<'db>>, Name);

/// What a simple type name denotes in a Java scope.
pub(crate) enum JavaName<'db> {
    /// The class, or the member types a class inherits under the name, two or
    /// more when it is ambiguous (JLS 8.5). Never empty.
    Members(SmallVec<[TypeId<'db>; 1]>),
    TypeVar(TypeVar<'db>),
}

/// Resolve a `TypeRef` written *inside* a class, honouring JLS 6.4.1 and
/// 6.5.5.1: a simple type name is first looked up in the scope of each
/// enclosing class, innermost class first, among the member types it
/// declares, its type parameters and the member types it inherits, in that
/// order, and only then in the compilation unit's imports, its package and
/// its on-demand imports ([`crate::resolve_type_ref_to_id`]). A type variable
/// names no class, so a name that denotes one resolves to `None`. A Kotlin
/// file's types resolve by the order of Kotlin's scopes, as
/// [`vlie_declarations_kotlin::resolve_kotlin_classifier`] states it.
///
/// `enclosing_class_path` is the declaring class's own nesting
/// (`["ExistingPropertyTest", "Dog"]` for a member of that nested class).
/// An already-qualified reference is resolved through the innermost
/// qualifier head first.
pub fn resolve_type_ref_to_id_in_class_scope<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &TypeRef,
    enclosing_class_path: &[SmolStr],
) -> Option<TypeId<'db>> {
    let imports = TypeImports::Map(file_import_map);
    let enclosing = classes_on_path(db, file_import_map, enclosing_class_path);
    if file_import_map.language.is_kotlin() {
        let written = TypeScope::in_classes(db, file_import_map.file, &enclosing);
        return kotlin_class_named(db, imports, written, type_ref);
    }
    let scope = JavaScope {
        header: None,
        params: Vec::new(),
        enclosing,
    };
    java_class_named(db, imports, type_ref, &[], |head| {
        java_scope_name(db, imports.view(db), &scope, head)
    })
}

/// The class the Java type `ty` names, where `denoted` tells what its first
/// name is in the scopes around it. The rest of a qualified name selects
/// member types (JLS 6.5.5.2), of the class the first name is or of the
/// bounds of the type variable it is. A name the scopes have shadows every
/// other of the name, so a member it lacks names nothing. A name no scope
/// has is the file's.
///
/// `visiting` holds the type variables whose bounds the resolution is
/// already reading, so a bound that leads back to one of them,
/// `class C<T extends U.X, U extends T.Y>`, ends instead of recursing
/// forever.
pub(crate) fn java_class_named<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    ty: &TypeRef,
    visiting: &[VisitingTypeVar<'db>],
    denoted: impl FnOnce(&str) -> Option<JavaName<'db>>,
) -> Option<TypeId<'db>> {
    let TypeRef::Named {
        qualifier, name, ..
    } = ty.unannotated()
    else {
        return class_named_in_file(db, imports, ty);
    };
    let mut segments = qualifier.iter().chain([name]);
    let head = segments.next()?;
    match denoted(head.as_str()) {
        None => class_named_in_file(db, imports, ty),
        Some(JavaName::Members(members)) => {
            let [start] = *members.as_slice() else {
                return None;
            };
            let view = imports.view(db);
            segments.try_fold(start, |owner, segment| {
                crate::resolve_nested_type_in(db, view, owner, segment.as_str()).type_id()
            })
        }
        Some(JavaName::TypeVar(variable)) => {
            let (_, rest) = qualifier.split_first()?;
            let key = variable.key();
            if visiting.contains(&key) {
                return None;
            }
            let mut visiting = visiting.to_vec();
            visiting.push(key);
            bound_static_member_type(
                db,
                imports,
                &variable.declared_in,
                variable.bounds(),
                rest,
                name,
                &visiting,
            )
        }
    }
}

/// `type_ref` as the source class `owner` writes it: through the imports of
/// `owner`'s own file, with the member types `owner` and its enclosing
/// classes declare or inherit in scope first (JLS 6.4.1). A check walking a
/// hierarchy reads each class's supertypes and signatures this way, because
/// a supertype in another file resolves its names in that file, and the
/// current file's imports alone would miss a shadowing member type there.
/// `None` for a class-file `owner`, whose types arrive resolved.
pub fn resolve_type_ref_in_class<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    type_ref: &TypeRef,
) -> Option<TypeId<'db>> {
    let DeclOrigin::Source(file) = owner.origin(db) else {
        return None;
    };
    let source_file = db.lookup_file(file)?;
    let file_import_map = crate::import_map::file_import_map(db, source_file);
    resolve_type_ref_to_id_in_class_scope(db, &file_import_map, type_ref, &owner.fqn(db).class_path)
}

/// `type_ref`, a type the class `owner` names in its header, as in a Java
/// `extends`, `implements` or `permits` clause, resolved in the scope that
/// header sits in: `owner`'s own type parameters
/// ([`vlie_declaration_index::TypeScope::shadows_head`]), the classes enclosing `owner`,
/// and the compilation unit, but not `owner`'s own member types, whose scope
/// is its body (JLS 6.3, 8.1.4), so `class X extends D { class D {} }`
/// extends the top-level `D`, and `class C<T> extends T` shadows top-level
/// `T`. `None` for a class-file `owner`, whose supertypes arrive resolved.
pub fn resolve_supertype_ref<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    type_ref: &TypeRef,
) -> Option<TypeId<'db>> {
    let DeclOrigin::Source(file) = owner.origin(db) else {
        return None;
    };
    let source_file = db.lookup_file(file)?;
    let view = ClassViewKey::of_file(db, file);
    let own_parameters = vlie_declaration_index::type_decl_in(db, view, owner).type_params(db);
    let own_parameters: Vec<&str> = own_parameters.iter().map(|tp| tp.name.as_str()).collect();
    let file_import_map = crate::import_map::file_import_map(db, source_file);
    let class_path = &owner.fqn(db).class_path;
    let around = &class_path[..class_path.len().saturating_sub(1)];
    let enclosing = classes_on_path(db, &file_import_map, around);
    let written = TypeScope::for_header(db, file, owner, &enclosing, &own_parameters);
    if written.shadows_head(type_ref) {
        return None;
    }
    let imports = TypeImports::Map(&file_import_map);
    if file_import_map.language.is_kotlin() {
        return kotlin_class_named(db, imports, written, type_ref);
    }
    let scope = JavaScope {
        header: Some(owner),
        params: Vec::new(),
        enclosing,
    };
    java_class_named(db, imports, type_ref, &[], |head| {
        java_scope_name(db, view, &scope, head)
    })
}

/// Resolve a source signature in its declaring class, then read the binary
/// name through the calling compilation's platform.
pub fn resolve_type_ref_in_class_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    type_ref: &TypeRef,
) -> Option<TypeId<'db>> {
    resolve_type_ref_in_class(db, owner, type_ref)
        .map(|tid| vlie_declaration_index::canonical_in_view(db, view, tid))
}

/// Resolve a source supertype in its enclosing scope for a specific reader.
pub fn resolve_supertype_ref_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    type_ref: &TypeRef,
) -> Option<TypeId<'db>> {
    resolve_supertype_ref(db, owner, type_ref)
        .map(|tid| vlie_declaration_index::canonical_in_view(db, view, tid))
}

/// What the Java name `name` denotes in the code of `class`, a class inside
/// `around` (JLS 6.4.1), as javac's `Resolve.findType` reads a class's scope:
/// a member type it declares shadows its type parameter of the name, which
/// shadows a member type it inherits. So `class C<T> { static class T {} }`
/// names the class `C.T` by `T` in its body, and `class C<T> extends S`, with
/// `S` declaring a member `T`, names the type variable.
pub(crate) fn java_class_scope_name<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    around: &[TypeId<'db>],
    name: &str,
) -> Option<JavaName<'db>> {
    java_class_scope_name_with(db, view, class, None, name, || {
        JavaScope::header_of(db, view, class, around)
    })
}

/// The same precedence when the caller provides current declaration facts
/// during an extension merge.
fn java_class_scope_name_with<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    declared: Option<TypeId<'db>>,
    name: &str,
    parameters: impl FnOnce() -> JavaScope<'db>,
) -> Option<JavaName<'db>> {
    if let Some(declared) =
        declared.or_else(|| crate::hierarchy::declared_member(db, view, class, name))
    {
        return Some(JavaName::Members(smallvec![declared]));
    }
    let declared_in = parameters();
    if let Some(index) = declared_in.param(name) {
        return Some(JavaName::TypeVar(TypeVar { index, declared_in }));
    }
    java_member_types(db, view, class, name)
}

/// The signature erasure used before extensions have completed needs the
/// selected declaration scope entry, before following parameter bounds.
pub(crate) fn unaugmented_java_scope_head<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    declared: Option<TypeId<'db>>,
    parameters: &[vlie_item_tree::TypeParam],
    name: &str,
) -> Option<vlie_declaration_index::declaration_resolver::JavaScopeHead<'db>> {
    use vlie_declaration_index::declaration_resolver::JavaScopeHead;
    match java_class_scope_name_with(db, view, owner, declared, name, || JavaScope {
        header: Some(owner),
        params: parameters
            .iter()
            .map(|param| (param.name.clone(), param.bounds.clone()))
            .collect(),
        enclosing: Vec::new(),
    })? {
        JavaName::TypeVar(variable) => Some(JavaScopeHead::Parameter(variable.index)),
        JavaName::Members(classes) => match &classes[..] {
            [class] => Some(JavaScopeHead::Class(*class)),
            _ => Some(JavaScopeHead::Ambiguous),
        },
    }
}

/// The member type `name` that `class` declares, or else those it inherits.
pub(crate) fn java_member_types<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    name: &str,
) -> Option<JavaName<'db>> {
    if let Some(declared) = crate::hierarchy::declared_member(db, view, class, name) {
        return Some(JavaName::Members(smallvec![declared]));
    }
    let inherited = crate::inherited_nested_types_in(db, view, class, name);
    (!inherited.is_empty())
        .then(|| JavaName::Members(inherited.into_iter().map(|(member, _)| member).collect()))
}

/// The classes along `class_path`, innermost first.
pub(super) fn classes_on_path<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    class_path: &[SmolStr],
) -> Vec<TypeId<'db>> {
    (1..=class_path.len())
        .rev()
        .map(|depth| class_on_path(db, file_import_map, &class_path[..depth]))
        .collect()
}

/// The source class of `file_import_map`'s file whose class path is
/// `class_path`.
pub fn class_on_path<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    class_path: &[SmolStr],
) -> TypeId<'db> {
    TypeId::new(
        db,
        DeclOrigin::Source(file_import_map.file),
        vlie_salsa::FqName::new(
            package_name(file_import_map),
            class_path.iter().cloned().collect(),
        ),
    )
}

/// Whether the source class `class_path` names in `file_import_map`'s file
/// inherits a member type `name` (JLS 8.5), which in the class's body
/// shadows a type variable of the name an enclosing declaration declares.
pub fn class_inherits_member_type<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    class_path: &[SmolStr],
    name: &str,
) -> bool {
    if class_path.is_empty() {
        return false;
    }
    let view = ClassViewKey::of_file(db, file_import_map.file);
    let class = class_on_path(db, file_import_map, class_path);
    !crate::inherited_nested_types_in(db, view, class, name).is_empty()
}

/// Whether the simple type name `name` along `enclosing_class_path` names
/// two different member types the innermost class that has a type of the
/// name inherits (JLS 8.5), so a use of it is ambiguous (`ref.ambiguous`,
/// J06003). A type variable of the name shadows them, so it is never
/// ambiguous. Neither is a name in Kotlin, whose classes inherit classifiers
/// from one superclass alone.
pub fn enclosing_member_type_is_ambiguous<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    enclosing_class_path: &[SmolStr],
    name: &str,
) -> bool {
    if file_import_map.language.is_kotlin() {
        return false;
    }
    let scope = JavaScope {
        header: None,
        params: Vec::new(),
        enclosing: classes_on_path(db, file_import_map, enclosing_class_path),
    };
    let view = ClassViewKey::of_file(db, file_import_map.file);
    matches!(
        java_scope_name(db, view, &scope, name),
        Some(JavaName::Members(members)) if members.len() > 1
    )
}

/// The dotted package of the file `file_import_map` resolves names in, empty
/// for the unnamed package.
fn package_name(file_import_map: &FileImportMap<'_>) -> SmolStr {
    let Some(package) = &file_import_map.package else {
        return SmolStr::default();
    };
    let mut dotted = String::new();
    for (i, segment) in package.segments().iter().enumerate() {
        if i > 0 {
            dotted.push('.');
        }
        dotted.push_str(segment.as_str());
    }
    dotted.into()
}
