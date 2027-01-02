// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Class-scoped `TypeRef` resolution (JLS 6.3, 6.4.1, 6.5.5, 8.1.4, 8.5).

use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_declaration_index::{TypeParameterScope, TypeScope};
use vlie_item_tree::{Name, TypeRef};
use vlie_salsa::{Db, DeclOrigin, TypeId};

use crate::import_map::FileImportMap;
use crate::type_imports::{TypeImports, class_named_in_file_with_args, resolved_alias_loc_class};

use super::type_var_bounds::{TypeVarScope, bound_static_member_type};

/// A type variable whose bounds a resolution is reading: its class, `None`
/// for a type parameter of the method or constructor the resolution starts
/// in, and its name.
pub(super) type VisitingTypeVar<'db> = (Option<TypeId<'db>>, Name);

/// Resolve a `TypeRef` written *inside* a class, honouring JLS 6.4.1 and
/// 6.5.5.1: a simple type name is first looked up in the scope of each
/// enclosing class, innermost class first, among the member types it
/// declares, its type parameters and the member types it inherits, in that
/// order, and only then in the compilation unit's imports, its package and
/// its on-demand imports ([`crate::resolve_type_ref_to_id`]). A type variable
/// names no class, so a name that denotes one resolves to `None`.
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
    let type_parameters = TypeParameterScope::for_file(db, file_import_map.file);
    resolve_in_class_scope(
        db,
        file_import_map,
        type_ref,
        enclosing_class_path,
        None,
        type_parameters,
        &[],
        0,
    )
}

/// [`resolve_type_ref_to_id_in_class_scope`] starting with an explicit
/// [`TypeParameterScope`], for callers that crossed a non-`inner` local or
/// anonymous class capture boundary before reaching `enclosing_class_path`.
pub(crate) fn resolve_type_ref_to_id_in_class_scope_with_params<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &TypeRef,
    enclosing_class_path: &[SmolStr],
    type_parameters: TypeParameterScope,
) -> Option<TypeId<'db>> {
    resolve_in_class_scope(
        db,
        file_import_map,
        type_ref,
        enclosing_class_path,
        None,
        type_parameters,
        &[],
        0,
    )
}

/// [`resolve_type_ref_to_id_in_class_scope`], with the type variables whose
/// bounds the resolution is already reading in `visiting`, so a bound that
/// leads back to one of them, `class C<T extends U.X, U extends T.Y>`, ends
/// instead of recursing forever.
#[expect(
    clippy::too_many_arguments,
    reason = "internal class-scope resolver threading header, capture, cycle, and alias depth state"
)]
pub(super) fn resolve_in_class_scope<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &TypeRef,
    enclosing_class_path: &[SmolStr],
    header: Option<TypeId<'db>>,
    type_parameters: TypeParameterScope,
    visiting: &[VisitingTypeVar<'db>],
    depth: usize,
) -> Option<TypeId<'db>> {
    if depth > vlie_declarations_kotlin::MAX_ALIAS_EXPANSION_DEPTH {
        return None;
    }
    let resolve_arg = |arg: &TypeRef, next_depth: usize| {
        resolve_in_class_scope(
            db,
            file_import_map,
            arg,
            enclosing_class_path,
            header,
            type_parameters,
            visiting,
            next_depth,
        )
    };
    let type_ref = type_ref.unannotated();
    if let TypeRef::ClassIdentity { identity, .. } = type_ref {
        let owner = (!enclosing_class_path.is_empty())
            .then(|| class_on_path(db, file_import_map, enclosing_class_path));
        return vlie_declaration_index::resolve_class_identity(
            db,
            vlie_declaration_index::ClassViewKey::of_file(db, file_import_map.file),
            identity,
            owner,
        );
    }

    if file_import_map.language.is_kotlin() && !enclosing_class_path.is_empty() {
        let class = class_on_path(db, file_import_map, enclosing_class_path);
        let enclosing = vlie_declarations_kotlin::class_and_enclosing(db, class);
        if let Some(loc) = vlie_declarations_kotlin::enclosing_type_alias_named_in_header(
            db,
            file_import_map.file,
            &enclosing,
            type_ref,
            header,
        ) {
            let use_args = match type_ref {
                TypeRef::Named { type_args, .. } => type_args.as_ref(),
                _ => &[],
            };
            return resolved_alias_loc_class(
                db,
                TypeImports::Map(file_import_map),
                loc,
                use_args,
                depth + 1,
                &resolve_arg,
            );
        }
    }
    let type_parameters = type_parameters.at_head(type_ref);
    if let TypeRef::Named {
        qualifier, name, ..
    } = type_ref
    {
        match qualifier.split_first() {
            // A type variable or ambiguous inherited member type (JLS 8.5)
            // shadows every type of its name the file imports.
            None => match innermost_class_scope_name(
                db,
                file_import_map,
                enclosing_class_path,
                name.as_str(),
                header,
                type_parameters,
            ) {
                Some(ClassScopeName {
                    denotes: ClassScopeDenotes::Members(members),
                    ..
                }) => {
                    return match members.as_slice() {
                        [only] => Some(*only),
                        _ => None,
                    };
                }
                Some(ClassScopeName {
                    denotes: ClassScopeDenotes::TypeVar(_),
                    ..
                }) => return None,
                None => {}
            },
            // JLS 6.5.5.2: the qualifier of `Q.Id` is itself a type name, so
            // a member type in scope starts it, as `Ingredient` does in
            // `permits Ingredient.Item` inside the class declaring it, and a
            // Java type variable in scope selects from its bound.
            Some((head, rest)) => {
                match qualifier_head(
                    db,
                    file_import_map,
                    enclosing_class_path,
                    head.as_str(),
                    header,
                    type_parameters,
                ) {
                    // The member type shadows every type of its name the
                    // file imports, so a member it lacks names nothing.
                    Some(QualifierHead::Member(start)) => {
                        let view =
                            vlie_declaration_index::ClassViewKey::of_file(db, file_import_map.file);
                        return rest.iter().chain([name]).try_fold(start, |owner, segment| {
                            match crate::resolve_nested_type_in(db, view, owner, segment.as_str()) {
                                vlie_declaration_index::NestedLookup::Declared(id)
                                | vlie_declaration_index::NestedLookup::Inherited {
                                    type_id: id,
                                    ..
                                } => Some(id),
                                vlie_declaration_index::NestedLookup::Absent => None,
                            }
                        });
                    }
                    // JLS 8.5: an ambiguous inherited member type shadows file
                    // imports and names nothing.
                    Some(QualifierHead::Ambiguous) => return None,
                    // The type variable shadows every type of its name the
                    // file imports or an outer class declares, so a member
                    // its bounds lack names nothing.
                    Some(QualifierHead::TypeVar {
                        depth: var_depth,
                        type_var,
                        bounds,
                    }) => {
                        if visiting.contains(&type_var) {
                            return None;
                        }
                        let mut next_visiting = visiting.to_vec();
                        next_visiting.push(type_var);
                        return bound_static_member_type(
                            db,
                            file_import_map,
                            TypeVarScope {
                                class_path: &enclosing_class_path[..var_depth],
                                method_params: &[],
                            },
                            &bounds,
                            rest,
                            name,
                            &next_visiting,
                        );
                    }
                    None => {}
                }
            }
        }
    }
    class_named_in_file_with_args(
        db,
        TypeImports::Map(file_import_map),
        type_ref,
        depth,
        &resolve_arg,
    )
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
    let view = vlie_declaration_index::ClassViewKey::of_file(db, file);
    let own_parameters = vlie_declaration_index::type_decl_in(db, view, owner).type_params(db);
    let own_parameters: Vec<&str> = own_parameters.iter().map(|tp| tp.name.as_str()).collect();
    let written = TypeScope::for_header(db, file, owner, &[], &own_parameters);
    if written.shadows_head(type_ref) {
        return None;
    }
    let file_import_map = crate::import_map::file_import_map(db, source_file);
    let class_path = &owner.fqn(db).class_path;
    let enclosing = &class_path[..class_path.len().saturating_sub(1)];
    resolve_in_class_scope(
        db,
        &file_import_map,
        type_ref,
        enclosing,
        Some(owner),
        written.type_parameters,
        &[],
        0,
    )
}

/// Resolve a source signature in its declaring class, then read the binary
/// name through the calling compilation's platform.
pub fn resolve_type_ref_in_class_in<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    type_ref: &TypeRef,
) -> Option<TypeId<'db>> {
    if let TypeRef::ClassIdentity { identity, .. } = type_ref.unannotated() {
        return vlie_declaration_index::resolve_class_identity(db, view, identity, Some(owner));
    }
    resolve_type_ref_in_class(db, owner, type_ref)
        .map(|tid| vlie_declaration_index::canonical_in_view(db, view, tid))
}

/// Resolve a source supertype in its enclosing scope for a specific reader.
pub fn resolve_supertype_ref_in<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    type_ref: &TypeRef,
) -> Option<TypeId<'db>> {
    resolve_supertype_ref(db, owner, type_ref)
        .map(|tid| vlie_declaration_index::canonical_in_view(db, view, tid))
}

/// What the first name of a qualified type name `T.Member` denotes in the
/// scope of a class along an enclosing class path.
enum QualifierHead<'db> {
    /// A unique member type a class declares or inherits.
    Member(TypeId<'db>),
    /// Two or more inherited member types of the same name (JLS 8.5).
    Ambiguous,
    /// A Java type parameter of the class `depth` classes down the path.
    TypeVar {
        depth: usize,
        type_var: VisitingTypeVar<'db>,
        bounds: Box<[TypeRef]>,
    },
}

/// What `head` denotes along `enclosing_class_path`, by
/// [`innermost_class_scope_name`]. `None` when no class has a type of the
/// name; [`QualifierHead::Ambiguous`] when the innermost that has member
/// types of the name inherits two or more (JLS 8.5).
fn qualifier_head<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    enclosing_class_path: &[SmolStr],
    head: &str,
    header: Option<TypeId<'db>>,
    type_parameters: TypeParameterScope,
) -> Option<QualifierHead<'db>> {
    let found = innermost_class_scope_name(
        db,
        file_import_map,
        enclosing_class_path,
        head,
        header,
        type_parameters,
    )?;
    match found.denotes {
        ClassScopeDenotes::Members(members) => match members.as_slice() {
            [only] => Some(QualifierHead::Member(*only)),
            _ => Some(QualifierHead::Ambiguous),
        },
        ClassScopeDenotes::TypeVar(tp) => Some(QualifierHead::TypeVar {
            depth: found.depth,
            type_var: (Some(found.class), tp.name),
            bounds: tp.bounds,
        }),
    }
}

/// A type a simple type name denotes in the scope of one class along an
/// enclosing class path.
pub(super) struct ClassScopeName<'db> {
    /// The class's depth along the path: the length of its own class path.
    pub(super) depth: usize,
    /// The class.
    pub(super) class: TypeId<'db>,
    /// What the name denotes there.
    pub(super) denotes: ClassScopeDenotes<'db>,
}

/// What a simple type name denotes in the scope of a class.
pub(super) enum ClassScopeDenotes<'db> {
    /// The member type the class declares, or the member types it inherits,
    /// two or more when the name is ambiguous (JLS 8.5). Never empty.
    Members(SmallVec<[TypeId<'db>; 1]>),
    /// A type parameter of the class.
    TypeVar(vlie_declaration_types::TypeParamDecl),
}

/// What the simple type name `name` denotes along `enclosing_class_path`,
/// innermost class first (JLS 6.4.1), as javac's `Resolve.findType` reads
/// the scopes: in each class a member type it declares shadows its type
/// parameter of the name, which shadows a member type it inherits, and the
/// first class with any of them shadows every type of the name an outer
/// class has. So `class C<T> { static class T {} }` names the class `C.T`
/// by `T` in its body, and `class C<T> extends S`, with `S` declaring a
/// member `T`, names the type variable.
pub(super) fn innermost_class_scope_name<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    enclosing_class_path: &[SmolStr],
    name: &str,
    header: Option<TypeId<'db>>,
    mut parameters: TypeParameterScope,
) -> Option<ClassScopeName<'db>> {
    let view = vlie_declaration_index::ClassViewKey::of_file(db, file_import_map.file);
    for depth in (1..=enclosing_class_path.len()).rev() {
        let class = class_on_path(db, file_import_map, &enclosing_class_path[..depth]);
        let found = |denotes| {
            Some(ClassScopeName {
                depth,
                class,
                denotes,
            })
        };
        if let Some(declared) =
            vlie_declaration_index::declared_nested_type_id_in(db, view, class, name)
        {
            return found(ClassScopeDenotes::Members(SmallVec::from_elem(declared, 1)));
        }
        let decl = vlie_declaration_index::type_decl_in(db, view, class);
        if parameters.includes()
            && let Some(tp) = decl
                .type_params(db)
                .iter()
                .find(|tp| tp.name.as_str() == name)
        {
            return found(ClassScopeDenotes::TypeVar(tp.clone()));
        }
        if file_import_map.language.is_kotlin()
            && let Some(companion) =
                vlie_declarations_kotlin::companion_classifier_scope(db, view, class, header)
            && let Some(declared) =
                vlie_declaration_index::declared_nested_type_id_in(db, view, companion, name)
        {
            return found(ClassScopeDenotes::Members(SmallVec::from_elem(declared, 1)));
        }
        let inherited = crate::inherited_nested_types_in(db, view, class, name);
        if !inherited.is_empty() {
            return found(ClassScopeDenotes::Members(
                inherited.into_iter().map(|(t, _)| t).collect(),
            ));
        }
        parameters = parameters.outside(db, view, class);
    }
    None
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
    let view = vlie_declaration_index::ClassViewKey::of_file(db, file_import_map.file);
    let class = class_on_path(db, file_import_map, class_path);
    !crate::inherited_nested_types_in(db, view, class, name).is_empty()
}

/// Whether the simple type name `name` along `enclosing_class_path` names
/// two different member types the innermost class that has a type of the
/// name inherits (JLS 8.5), so a use of it is ambiguous (`ref.ambiguous`,
/// J06003). A type variable of the name shadows them, so it is never
/// ambiguous.
pub fn enclosing_member_type_is_ambiguous<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    enclosing_class_path: &[SmolStr],
    name: &str,
) -> bool {
    let type_parameters = TypeParameterScope::for_file(db, file_import_map.file);
    matches!(
        innermost_class_scope_name(
            db,
            file_import_map,
            enclosing_class_path,
            name,
            None,
            type_parameters,
        ),
        Some(ClassScopeName {
            denotes: ClassScopeDenotes::Members(members),
            ..
        }) if members.len() > 1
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
