// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A method's parameter types read as a member of a class (JLS 8.2, 8.4.8),
//! and the comparison javac's `overloads` lint makes between two overloads
//! of one name (JLS 15.12.2.1, 15.12.2.5).

use rustc_hash::FxHashSet;
use vlie_declaration_types::MemberDeclKind;
use vlie_item_tree::{Modifiers, TypeRef};
use vlie_name_resolution::FileImportMap;
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeFlags, TypeKind};

use crate::SubtypeChecker;
use vlie_type_hierarchy::type_resolve::{
    rename_owner_type_params, resolve_type_ref_with_type_params, substitute_owner_type_params,
};

/// Java enhancements.
pub mod java_enhancements;
mod overrides;
mod signatures;
pub use overrides::{declared_return, inherited_returns_compatible, returns_compatible};
pub use overrides::{implementation_return_substitutable, member_throws};

/// The names of the own type parameters of the method, constructor or
/// Kotlin top-level function at `member_index` of `owner`, in declaration
/// order, or `None` for a member that is none of them.
pub fn method_type_param_names<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<Vec<String>> {
    if let Some(signature) = declared_signature(db, view, owner, member_index) {
        return Some(
            signature
                .type_params
                .into_iter()
                .map(|(name, _)| name)
                .collect(),
        );
    }
    // A member of a source file's facade is the file's item at its index.
    let DeclOrigin::Source(file) = owner.origin(db) else {
        return None;
    };
    if !vlie_declaration_index::type_decl_in(db, view, owner).is_kotlin_file_facade(db) {
        return None;
    }
    let tree = vlie_declaration_index::declarations_in(db, view, db.lookup_file(file)?);
    let vlie_item_tree::Item::Function(function) = tree.items.get(member_index as usize)? else {
        return None;
    };
    Some(
        function
            .type_params
            .iter()
            .map(|p| p.name.to_string())
            .collect(),
    )
}

/// The parameter types of one method, read as a member of some class.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberParameters<'db> {
    /// The declared parameter types, the declaring type's type variables
    /// replaced by the arguments the class gives it. A variable-arity
    /// method's last type is its array type.
    pub types: Box<[Type<'db>]>,
    /// Whether the last parameter is variable-arity (`T...`).
    pub varargs: bool,
    /// The owner of the method's own type variables, when the method declares
    /// any.
    pub method_owner: Option<TypeId<'db>>,
    /// The bounds of each of the method's own type variables, substituted
    /// the same way as [`Self::types`].
    bounds: Box<[Box<[Type<'db>]>]>,
    /// The class view of the file whose imports read the method, which
    /// comparing two methods' types takes (ADR-0620).
    view: vlie_declaration_index::ClassViewKey<'db>,
}

/// Resolve a source or generated signature type through a Kotlin supertype in `view`,
/// preserving the arguments and nullability written at the point of
/// inheritance.
pub fn kotlin_member_type<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    receiver: Type<'db>,
    reference: &TypeRef,
) -> Option<Type<'db>> {
    let TypeKind::Applied { base, args, .. } = receiver.kind(db) else {
        return None;
    };
    let file = match base.origin_ref(db) {
        DeclOrigin::Source(file) => *file,
        DeclOrigin::Schema { location, .. } => location.file,
        _ => return None,
    };
    let fim = vlie_name_resolution::file_import_map(db, db.lookup_file(file)?);
    let mut ty = vlie_type_hierarchy::type_resolve::resolve_type_ref_with_owner(
        db,
        &fim,
        reference,
        Some(*base),
    );
    if !args.is_empty() && ty.has_type_param(db) {
        let arguments = vlie_type_hierarchy::type_resolve::type_args_as_types(db, *base, args);
        ty = substitute_owner_type_params(db, *base, ty, &arguments, None);
    }
    let ty = vlie_type_views::platform_reading::canonicalize_identities_in_view(db, view, ty);
    (!mentions_error(db, ty)).then_some(ty)
}

/// A method type parameter's name and its declared bounds.
pub type DeclaredTypeParam = (String, Box<[TypeRef]>);

/// Resolves `type_ref` in the scope of member `member_index` of `owner`, with
/// both the declaring class's type parameters (including enclosing classes)
/// and the member's own type parameters in scope. Strips nullability to
/// [`Nullability::Unknown`] at every level (matching Java signature reading;
/// use `resolve_kotlin_member_type_ref` to preserve Kotlin nullability).
/// Returns `None` if any type inside `type_ref` fails to resolve.
pub fn resolve_member_type_ref<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    type_ref: &TypeRef,
) -> Option<Type<'db>> {
    read_as_member(db, fim, owner, owner, member_index, |read| {
        (read.resolve)(type_ref)
    })
}

/// Converts a declaration-order type-parameter index into a `u16` below the
/// capture self-placeholder bit (`0x8000`).
fn type_param_index(i: usize) -> Option<u16> {
    u16::try_from(i).ok().filter(|&idx| idx < 0x8000)
}

/// Resolves a Kotlin `type_ref` (such as a contract `is T` target type) in the
/// scope of member `member_index` of `owner`, preserving Kotlin nullability
/// (`NotNull` / `Nullable`) rather than stripping it to platform `Unknown`.
pub fn resolve_kotlin_member_type_ref<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    type_ref: &TypeRef,
) -> Option<Type<'db>> {
    let view = vlie_declaration_index::ClassViewKey::of_file(db, fim.file);
    let signature = declared_signature(db, view, owner, member_index)?;
    let reading = OwnerReading::new(db, view, owner, owner)?;
    let method_owner = if signature.type_params.is_empty() {
        None
    } else {
        Some(vlie_hir_queries::method_type_param_owner_in_view(
            db,
            view,
            owner,
            member_index,
        )?)
    };
    let method_names: Vec<(&str, u16)> = signature
        .type_params
        .iter()
        .enumerate()
        .filter_map(|(i, (name, _))| Some((name.as_str(), type_param_index(i)?)))
        .collect();
    let class_names = reading.class_names();
    let ty = reading.resolve_declared(type_ref, &class_names, &method_names, method_owner);
    let ty = vlie_type_views::platform_reading::canonicalize_type_in_view(db, view, ty);
    (!mentions_error(db, ty)).then_some(ty)
}

/// Identifies a source member declaration for cross-hierarchy type adaptation.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct MemberRef<'db> {
    /// Declaring source file.
    pub file: vlie_core::FileId,
    /// Declaring class, interface, enum, or anonymous/local type.
    pub owner: TypeId<'db>,
    /// Member index within `owner`.
    pub index: u32,
}

/// Adapts a semantic type `ty` resolved in `from` to an override-family member
/// `to`, substituting `from.owner`'s class type parameters with the arguments
/// `to.owner` supplies to `from.owner` (or erasing when `to.owner` reaches
/// `from.owner` raw) and remapping positional method type parameters
/// (`<T>` -> `<U>`).
pub fn adapt_member_type<'db>(
    db: &'db dyn Db,
    from: MemberRef<'db>,
    to: MemberRef<'db>,
    mut ty: Type<'db>,
) -> Option<Type<'db>> {
    if !ty.has_type_param(db) {
        return Some(ty);
    }
    let to_view = vlie_declaration_index::ClassViewKey::of_file(db, to.file);
    if from.owner != to.owner {
        if let Some(reach) = crate::override_return::owner_reach(db, to_view, to.owner, from.owner)
        {
            ty = match reach {
                Some(args) => {
                    let enclosing = if from.owner.fqn_ref(db).class_path.len() > 1 {
                        crate::override_return::owner_enclosing(db, to_view, to.owner, from.owner)
                    } else {
                        None
                    };
                    vlie_type_hierarchy::type_resolve::substitute_enclosing(
                        db,
                        enclosing,
                        substitute_owner_type_params(db, from.owner, ty, &args, None),
                    )
                }
                None => erasure(db, to_view, ty)?,
            };
        } else if std::iter::successors(Some(from.owner), |c| {
            vlie_declaration_index::enclosing_class_type_id_in(db, to_view, *c)
        })
        .any(|owner| ty.mentions_type_param_of(db, owner))
        {
            return None;
        }
    }
    if from.owner == to.owner && from.index == to.index {
        return Some(ty);
    }
    if !ty.has_type_param(db) {
        return Some(ty);
    }
    let from_view = vlie_declaration_index::ClassViewKey::of_file(db, from.file);
    let from_sig = declared_signature(db, from_view, from.owner, from.index)?;
    let to_sig = declared_signature(db, to_view, to.owner, to.index)?;
    if !from_sig.type_params.is_empty() {
        let from_method_owner =
            vlie_hir_queries::method_type_param_owner(db, from.file, from.owner, from.index)?;
        if ty.mentions_type_param_of(db, from_method_owner) {
            if to_sig.type_params.is_empty() {
                ty = erasure(db, to_view, ty)?;
            } else {
                let to_method_owner =
                    vlie_hir_queries::method_type_param_owner(db, to.file, to.owner, to.index)?;
                ty = rename_owner_type_params(
                    db,
                    from_method_owner,
                    to_method_owner,
                    to_sig.type_params.len(),
                    ty,
                    None,
                );
            }
        }
    }
    Some(ty)
}

/// The parameter types of the method at `member_index` of `owner`, read as
/// a member of `class`, a subtype of `owner` or `owner` itself: `owner`'s
/// type variables take the arguments `class` gives it through its supertype
/// chain (JLS 4.5.2, 8.4.8). `fim` identifies the reading view. Class-file
/// signatures resolve in that view; source signatures use their own imports.
///
/// When `class` reaches `owner` only through a raw type, each parameter type
/// is the erasure of the declared one, and a generic method's type
/// parameters are gone (JLS 4.6, 4.8).
///
/// `None` when the member isn't a method of a source or class-file type,
/// when `class` doesn't reach `owner`, or when a parameter type doesn't
/// resolve.
pub fn member_parameters<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    class: TypeId<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<MemberParameters<'db>> {
    member_parameters_in_view(
        db,
        vlie_declaration_index::ClassViewKey::of_file(db, fim.file),
        class,
        owner,
        member_index,
    )
}

/// The parameter types of a member in a class view, including class-file
/// interfaces and source declarations belonging to another compilation.
pub fn member_parameters_in_view<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    class: TypeId<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<MemberParameters<'db>> {
    let result = clash_parameters_in_view(db, view, class, owner, member_index)?;
    (!result.types.iter().any(|&ty| mentions_error(db, ty))).then_some(result)
}

/// Keep unresolved arguments for clash checks that can prove a difference
/// from the other positions. Bounds must still resolve for alpha-renaming.
pub fn clash_parameters<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    class: TypeId<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<MemberParameters<'db>> {
    clash_parameters_in_view(
        db,
        vlie_declaration_index::ClassViewKey::of_file(db, fim.file),
        class,
        owner,
        member_index,
    )
}

/// Clash parameters in view.
pub fn clash_parameters_in_view<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    class: TypeId<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<MemberParameters<'db>> {
    read_as_member_in_view(db, view, class, owner, member_index, |read| {
        let types = read
            .signature
            .params
            .iter()
            .map(|r| (read.resolve_partial)(r))
            .collect::<Option<Box<[_]>>>()?;
        if read.raw {
            return Some(MemberParameters {
                types,
                varargs: read.signature.varargs,
                method_owner: read.method_owner,
                bounds: Box::new([]),
                view,
            });
        }
        let bounds = read
            .signature
            .type_params
            .iter()
            .map(|(_, bounds)| {
                bounds
                    .iter()
                    .flat_map(|b| match b {
                        TypeRef::Intersection(parts) => parts.as_ref(),
                        other => std::slice::from_ref(other),
                    })
                    .map(|b| (read.resolve)(b))
                    .collect::<Option<Box<[_]>>>()
            })
            .collect::<Option<Box<[_]>>>()?;
        Some(MemberParameters {
            types,
            varargs: read.signature.varargs,
            method_owner: read.method_owner,
            bounds,
            view,
        })
    })
}

/// What [`read_as_member`] hands its reader.
struct MemberRead<'a, 'db> {
    signature: &'a DeclaredSignature,
    /// Resolves a type the member's signature names, read as a member of
    /// the class.
    resolve: &'a dyn Fn(&TypeRef) -> Option<Type<'db>>,
    resolve_partial: &'a dyn Fn(&TypeRef) -> Option<Type<'db>>,
    instantiate: &'a dyn Fn(Type<'db>) -> Option<Type<'db>>,
    method_owner: Option<TypeId<'db>>,
    /// Whether the class reaches the declaring type raw.
    raw: bool,
}

/// Runs `read` over the method at `member_index` of `owner`, its types
/// resolved as members of `class`.
fn read_as_member<'db, R>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    class: TypeId<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    read: impl FnOnce(MemberRead<'_, 'db>) -> Option<R>,
) -> Option<R> {
    read_as_member_in_view(
        db,
        vlie_declaration_index::ClassViewKey::of_file(db, fim.file),
        class,
        owner,
        member_index,
        read,
    )
}

fn read_as_member_in_view<'db, R>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    class: TypeId<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    read: impl FnOnce(MemberRead<'_, 'db>) -> Option<R>,
) -> Option<R> {
    let signature = declared_signature(db, view, owner, member_index)?;
    let reading = OwnerReading::new(db, view, class, owner)?;
    let method_owner = if signature.type_params.is_empty() {
        None
    } else {
        Some(vlie_hir_queries::method_type_param_owner_in_view(
            db,
            view,
            owner,
            member_index,
        )?)
    };
    let method_names: Vec<(&str, u16)> = signature
        .type_params
        .iter()
        .enumerate()
        .filter_map(|(i, (name, _))| Some((name.as_str(), type_param_index(i)?)))
        .collect();
    let class_names = reading.class_names();
    let resolve_partial = |r: &TypeRef| {
        let declared = vlie_inference_interface::body_inference_hooks::omitted_member_type(
            db,
            view,
            owner,
            member_index,
            r,
        )
        .map_or_else(
            || reading.resolve_declared(r, &class_names, &method_names, method_owner),
            |(_, ty)| ty,
        );
        reading.instantiate(declared)
    };
    let resolve = |r: &TypeRef| resolve_partial(r).filter(|ty| !mentions_error(db, *ty));
    let instantiate = |ty| reading.instantiate(ty);
    read(MemberRead {
        signature: &signature,
        resolve: &resolve,
        resolve_partial: &resolve_partial,
        instantiate: &instantiate,
        method_owner,
        raw: reading.args.is_none(),
    })
}

/// How `class`, a subtype of `owner` or `owner` itself, reads the types
/// `owner` declares for its members (JLS 4.5.2, 8.2): through the imports
/// of `owner`'s own file, `owner`'s type variables taking the arguments
/// `class` gives it through its supertype chain, or erased where `class`
/// reaches `owner` raw.
struct OwnerReading<'db> {
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    /// The imports of `owner`'s file, for a source, local or anonymous
    /// `owner`; a class file's types arrive qualified.
    owner_imports: Option<std::sync::Arc<FileImportMap<'db>>>,
    /// `owner`'s type variables, by name and position.
    class_names: Vec<(String, u16)>,
    /// The arguments `class` gives `owner`'s type variables, `None` when it
    /// reaches `owner` raw.
    args: Option<Vec<Type<'db>>>,
    /// The enclosing type `class` reaches `owner` through, whose type
    /// variables a type variable of a class enclosing `owner` takes: `Row.
    /// put(C, V)` read as a member of `Tree<R, C, V>.TreeRow extends Row`
    /// names `Tree`'s `C`, so guava's `TreeBasedTable.TreeRow.put`
    /// overrides it.
    enclosing: Option<Type<'db>>,
}

impl<'db> OwnerReading<'db> {
    /// `None` when `class` doesn't reach `owner`, or `owner`'s file is gone.
    fn new(
        db: &'db dyn Db,
        view: vlie_declaration_index::ClassViewKey<'db>,
        class: TypeId<'db>,
        owner: TypeId<'db>,
    ) -> Option<Self> {
        let owner_imports = match owner.origin(db) {
            DeclOrigin::Source(file)
            | DeclOrigin::Local { file, .. }
            | DeclOrigin::Anonymous { file, .. } => Some(vlie_name_resolution::file_import_map(
                db,
                db.lookup_file(file)?,
            )),
            _ => None,
        };
        let class_names = vlie_declaration_index::type_decl_in(db, view, owner)
            .type_params(db)
            .iter()
            .enumerate()
            .filter_map(|(i, tp)| Some((tp.name.to_string(), type_param_index(i)?)))
            .collect();
        let enclosing = if owner.fqn_ref(db).class_path.len() > 1 {
            crate::override_return::owner_enclosing(db, view, class, owner)
        } else {
            None
        };
        Some(Self {
            db,
            view,
            owner,
            owner_imports,
            class_names,
            args: owner_arguments(db, view, class, owner)?,
            enclosing,
        })
    }

    /// `owner`'s type variables as [`Self::resolve`] takes them.
    fn class_names(&self) -> Vec<(&str, u16)> {
        self.class_names
            .iter()
            .map(|(name, i)| (name.as_str(), *i))
            .collect()
    }

    /// `r`, a type `owner` declares for a member, read as a member of the
    /// class; `class_names` are [`Self::class_names`], and `method_names`
    /// the type variables of the method `r` belongs to, which
    /// `method_owner` owns. `None` when it doesn't resolve.
    fn resolve_declared(
        &self,
        r: &TypeRef,
        class_names: &[(&str, u16)],
        method_names: &[(&str, u16)],
        method_owner: Option<TypeId<'db>>,
    ) -> Type<'db> {
        let db = self.db;
        let enclosing = Some((class_names, self.owner));
        let (names, owner) = match method_owner {
            Some(method_owner) => (method_names, method_owner),
            None => (&[][..], self.owner),
        };
        if let Some(fim) = self.owner_imports.as_deref() {
            if matches!(
                self.owner.origin(db),
                DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
            ) {
                let local_lookup = |name: &str| {
                    vlie_type_hierarchy::supertypes::body_class_signature_name(
                        db,
                        self.view,
                        fim,
                        self.owner,
                        vlie_type_hierarchy::supertypes::SignatureScope::Members,
                        name,
                    )
                    .map(vlie_type_hierarchy::supertypes::SignatureTypeName::body_type_name)
                };
                vlie_type_hierarchy::type_resolve::resolve_type_ref_with_type_params_scoped(
                    db,
                    fim,
                    r,
                    names,
                    owner,
                    enclosing,
                    Some(&local_lookup),
                )
            } else {
                resolve_type_ref_with_type_params(db, fim, r, names, owner, enclosing)
            }
        } else {
            vlie_type_hierarchy::type_resolve::resolve_classfile_type_ref(
                db, self.view, r, names, owner, enclosing,
            )
        }
    }

    fn instantiate(&self, ty: Type<'db>) -> Option<Type<'db>> {
        let db = self.db;
        let ty = match &self.args {
            Some(args) => vlie_type_hierarchy::type_resolve::substitute_enclosing(
                db,
                self.enclosing,
                substitute_owner_type_params(db, self.owner, ty, args, None),
            ),
            None => erasure(db, self.view, ty)?,
        };
        let ty = vlie_type_views::platform_reading::canonicalize_type_in_view(db, self.view, ty);
        Some(ty.with_nullability_stripped(db))
    }
}

/// The declared type of the field or property at `member_index` of
/// `owner`, read as a member of `receiver`, the type of a value whose class
/// is `owner` or a subtype of it: `owner`'s type variables take the
/// arguments `receiver` gives it through its supertype chain (JLS 4.5.2,
/// 8.2), so `value` of `Box<T>` read on a `Box<Timer>` is a `Timer`. A
/// wildcard argument stands for its upper bound, the type a read of the
/// field yields. An enum constant is of `owner`'s type.
///
/// `None` when the member is no field, property or enum constant, when
/// `receiver` is no class type or doesn't reach `owner`, or when the type
/// doesn't resolve.
pub fn member_field_type<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    receiver: Type<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<Type<'db>> {
    let TypeKind::Applied {
        base: class,
        args: receiver_args,
        outer,
    } = receiver.kind(db)
    else {
        return None;
    };
    let view = vlie_declaration_index::ClassViewKey::of_file(db, fim.file);
    let declared = match owner.origin(db) {
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => {
            match vlie_hir_queries::local_or_anon_members(db, owner)?.get(member_index as usize)? {
                vlie_item_tree::MemberItem::Field(f) => f.type_ref.clone(),
                vlie_item_tree::MemberItem::Property(p) => p.type_ref.clone()?,
                vlie_item_tree::MemberItem::EnumConstant(_) => return Some(enum_type(db, owner)),
                _ => return None,
            }
        }
        DeclOrigin::Source(_) => {
            match source_class_item(db, view, owner)?
                .members
                .get(member_index as usize)?
            {
                vlie_item_tree::MemberItem::Field(f) => f.type_ref.clone(),
                vlie_item_tree::MemberItem::Property(p) => p.type_ref.clone()?,
                vlie_item_tree::MemberItem::EnumConstant(_) => return Some(enum_type(db, owner)),
                _ => return None,
            }
        }
        _ => {
            let decl = vlie_declaration_index::type_decl_in(db, view, owner);
            match decl.member(db, member_index)?.kind {
                MemberDeclKind::EnumConstant => return Some(enum_type(db, owner)),
                MemberDeclKind::Field { .. } | MemberDeclKind::Property { .. } => {
                    decl.member_type_ref(db, member_index)?
                }
                _ => return None,
            }
        }
    };
    let reading = OwnerReading::new(db, view, *class, owner)?;
    let declared = vlie_inference_interface::body_inference_hooks::omitted_member_type(
        db,
        view,
        owner,
        member_index,
        &declared,
    )
    .map_or_else(
        || reading.resolve_declared(&declared, &reading.class_names(), &[], None),
        |(_, ty)| ty,
    );
    let ty = reading
        .instantiate(declared)
        .filter(|ty| !mentions_error(db, *ty))?;
    let ty = vlie_type_hierarchy::type_resolve::substitute_enclosing(db, *outer, ty);
    if receiver_args.is_empty() {
        return (!mentions_error(db, ty)).then_some(ty);
    }
    // The class's own type variables, which the reading above leaves in
    // place, take the receiver's arguments.
    let bounds: Vec<Type<'db>> = receiver_args
        .iter()
        .map(|arg| match arg {
            TypeArg::Invariant(t) | TypeArg::Covariant(t) => *t,
            TypeArg::Contravariant(_) | TypeArg::Star => Type::new_error(db),
        })
        .collect();
    let ty = substitute_owner_type_params(db, *class, ty, &bounds, None);
    (!mentions_error(db, ty)).then_some(ty)
}

/// The type of an enum constant of `owner`: `owner` itself.
fn enum_type<'db>(db: &'db dyn Db, owner: TypeId<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base: owner,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// Whether two overloads of one name are potentially ambiguous, as javac's
/// `overloads` lint judges them: a call passing an implicitly typed lambda
/// could find both applicable and neither more specific (JLS 15.12.2.1,
/// 15.12.2.5).
///
/// They are when they take as many parameters, a variable-arity method
/// taking fewer padded to the other's count with its component type, and at
/// each position the two types, a variable-arity parameter read by its
/// component type, are related by subtyping either way (JLS 4.10, primitive
/// subtyping included, boxing and unchecked conversion not), or are both
/// functional interfaces whose function types take the same number of
/// parameters, at least one; and at least one position is of the second
/// kind. Two generic methods with as many type parameters, of the same
/// bounds, compare with one's type variables renamed to the other's (JLS
/// 8.4.4); otherwise a type variable relates to a type only through its
/// bounds, and is never a functional interface.
pub fn potentially_ambiguous<'db>(
    db: &'db dyn Db,
    a: &MemberParameters<'db>,
    b: &MemberParameters<'db>,
) -> bool {
    let count = a.types.len().max(b.types.len());
    let (Some(a_types), Some(b_types)) = (positions(db, a, count), positions(db, b, count)) else {
        return false;
    };
    let same_type_params = a.is_generic() && a.matching_bounds(db, b);
    let mut functional = false;
    for (s, t) in a_types.into_iter().zip(b_types) {
        let t = if same_type_params {
            a.rename(db, b, t)
        } else {
            t
        };
        if related(db, a.view, s, t) {
            continue;
        }
        match (
            descriptor_arity(db, a.view, s),
            descriptor_arity(db, a.view, t),
        ) {
            (Some(x), Some(y)) if x == y && x > 0 => functional = true,
            _ => return false,
        }
    }
    functional
}

/// Whether two methods' parameter types, read as members of one class, have
/// the same erasures (JLS 4.6, 8.4.2), so one overrides or hides the other.
pub fn same_parameter_erasures<'db>(
    db: &'db dyn Db,
    a: &MemberParameters<'db>,
    b: &MemberParameters<'db>,
) -> bool {
    let view = a.view;
    a.types.len() == b.types.len()
        && a.types.iter().zip(b.types.iter()).all(|(s, t)| {
            match (erasure(db, view, *s), erasure(db, view, *t)) {
                (Some(s), Some(t)) => s == t,
                _ => false,
            }
        })
}

/// A method's signature as its declaration writes it, whichever origin
/// declares it.
pub struct DeclaredSignature {
    /// The method's name, `<init>` for a constructor.
    pub name: String,
    pub params: Vec<TypeRef>,
    /// The method's own type parameters, with their bounds.
    pub type_params: Vec<DeclaredTypeParam>,
    pub varargs: bool,
    pub polymorphic_signature: bool,
    /// The return type; `None` for `void` or when it can't be read.
    pub ret: Option<TypeRef>,
    /// The types its `throws` clause names.
    pub throws: Vec<TypeRef>,
    /// Whether it is a constructor.
    pub constructor: bool,
    /// Whether it is a Kotlin function whose return type its body gives.
    pub expression_body: bool,
}

/// The signature `f` declares.
pub fn source_signature(f: &vlie_item_tree::FunctionItem) -> DeclaredSignature {
    let varargs = f
        .params
        .last()
        .is_some_and(|p| p.modifiers.contains(Modifiers::VARARG));
    DeclaredSignature {
        name: f.name.to_string(),
        params: f.params.iter().map(|p| p.type_ref.clone()).collect(),
        type_params: f
            .type_params
            .iter()
            .map(|tp| (tp.name.to_string(), tp.bounds.clone()))
            .collect(),
        varargs,
        polymorphic_signature: false,
        ret: f.return_type.clone(),
        throws: f.throws.to_vec(),
        constructor: false,
        expression_body: f.has_expression_body,
    }
}

/// The declared signature of the source constructor `c`.
fn constructor_signature(c: &vlie_item_tree::ConstructorItem) -> DeclaredSignature {
    DeclaredSignature {
        name: String::from(vlie_item_tree::CONSTRUCTOR_NAME),
        params: c.params.iter().map(|p| p.type_ref.clone()).collect(),
        type_params: c
            .type_params
            .iter()
            .map(|tp| (tp.name.to_string(), tp.bounds.clone()))
            .collect(),
        varargs: c
            .params
            .last()
            .is_some_and(|p| p.modifiers.contains(Modifiers::VARARG)),
        polymorphic_signature: false,
        ret: None,
        throws: c.throws.to_vec(),
        constructor: true,
        expression_body: false,
    }
}

/// The declared signature of the method or constructor at `member_index` of
/// `owner`. `None` when the member is neither, or isn't one of a source,
/// local, anonymous or class-file type.
pub fn declared_signature<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<DeclaredSignature> {
    if matches!(
        owner.origin(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        let members = vlie_hir_queries::local_or_anon_members(db, owner)?;
        return match members.get(member_index as usize)? {
            vlie_item_tree::MemberItem::Method(f) => Some(source_signature(f)),
            vlie_item_tree::MemberItem::Constructor(c) => Some(constructor_signature(c)),
            _ => None,
        };
    }
    let decl = vlie_declaration_index::type_decl_in(db, view, owner);
    let member = decl.member(db, member_index)?;
    let constructor = match member.kind {
        MemberDeclKind::Method { .. } => false,
        MemberDeclKind::Constructor { .. } => true,
        _ => return None,
    };
    match owner.origin(db) {
        DeclOrigin::Source(_) => match source_class_item(db, view, owner)?
            .members
            .get(member_index as usize)?
        {
            vlie_item_tree::MemberItem::Method(f) => Some(DeclaredSignature {
                polymorphic_signature: decl.member_polymorphic_signature(db, member_index),
                ..source_signature(f)
            }),
            vlie_item_tree::MemberItem::Constructor(c) => Some(constructor_signature(c)),
            _ => None,
        },
        DeclOrigin::Bytecode => {
            let kotlin = view.source_view() == vlie_declaration_index::SourceView::Declared;
            let source_params = kotlin
                .then(|| decl.kotlin_value_parameters(member_index))
                .flatten();
            let source_bounds = kotlin
                .then(|| decl.kotlin_type_parameters(member_index))
                .flatten();
            let source_result = kotlin
                .then(|| decl.kotlin_return_type(member_index))
                .flatten();
            let mut params = source_params
                .unwrap_or_else(|| decl.member_param_type_refs(db, member_index).into_vec());
            let mut ret = (!constructor)
                .then(|| source_result.or_else(|| decl.member_type_ref(db, member_index)))
                .flatten();
            if kotlin {
                java_enhancements::enhance(db, owner, member.name.as_str(), &mut params, &mut ret);
            }
            Some(DeclaredSignature {
                name: if constructor {
                    String::from(vlie_item_tree::CONSTRUCTOR_NAME)
                } else {
                    member.name.to_string()
                },
                params,
                type_params: source_bounds
                    .or_else(|| {
                        decl.member_generic_signature(db, member_index)
                            .map(|tps| tps.into_vec())
                    })
                    .map(|tps| {
                        tps.iter()
                            .map(|tp| (tp.name.to_string(), tp.bounds.clone()))
                            .collect()
                    })
                    .unwrap_or_default(),
                varargs: member.modifiers.contains(Modifiers::VARARG),
                polymorphic_signature: decl.member_polymorphic_signature(db, member_index),
                ret,
                throws: decl
                    .member_throws(db, member_index)
                    .map(|t| t.into_vec())
                    .unwrap_or_default(),
                constructor,
                expression_body: false,
            })
        }
        DeclOrigin::Error if vlie_declaration_index::is_kotlin_builtin(owner.fqn_ref(db)) => {
            Some(DeclaredSignature {
                name: if constructor {
                    String::from(vlie_item_tree::CONSTRUCTOR_NAME)
                } else {
                    member.name.to_string()
                },
                params: decl.member_param_type_refs(db, member_index).into_vec(),
                type_params: Vec::new(),
                varargs: member.modifiers.contains(Modifiers::VARARG),
                polymorphic_signature: false,
                ret: (!constructor)
                    .then(|| decl.member_type_ref(db, member_index))
                    .flatten(),
                throws: Vec::new(),
                constructor,
                expression_body: false,
            })
        }
        _ => None,
    }
}

/// The erasures of the parameter types of the method at `member_index` of
/// `owner`, read as a member of `class`, a subtype of `owner` or `owner`
/// itself, each named by its canonical name (JLS 4.6, 6.7). On the JVM,
/// Kotlin primitive classes, nullable wrappers and primitive arrays use
/// their Java representations. Two methods of one name whose erasures
/// these are have override-equivalent signatures, so
/// one overrides the other or both are one method of `class` (JLS 8.4.2,
/// 9.4.1). `owner`'s type variables take the arguments `class` gives them,
/// or erase to their bounds when `class` reaches `owner` raw (JLS 4.8).
///
/// Unlike [`member_parameters`] this needs no file's imports, because it
/// reads a class file's names as written and a source type's in its own
/// file. `None` when a type doesn't resolve or `class` doesn't reach
/// `owner`.
pub fn erased_parameter_names<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    class: TypeId<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<Box<[String]>> {
    let args = owner_arguments(db, view, class, owner)?;
    erased_parameter_names_given(db, view, owner, member_index, args.as_deref())
}

/// The erasures [`erased_parameter_names`] gives, with `owner`'s type
/// variables taking `args`, or erasing to their bounds when `args` is
/// `None`, as a member of a type that gives them those arguments, such as
/// a delegate field's `List<String>` (ADR-0688).
pub fn erased_parameter_names_given<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    args: Option<&[Type<'db>]>,
) -> Option<Box<[String]>> {
    let signature = declared_signature(db, view, owner, member_index)?;
    let class_params = vlie_hir_queries::class_type_params(db, view, owner);
    let eraser = Eraser {
        db,
        view,
        owner,
        method_params: &signature.type_params,
        class_params: &class_params,
        args,
        owner_imports: std::cell::OnceCell::new(),
    };
    signature
        .params
        .iter()
        .map(|r| {
            match vlie_inference_interface::body_inference_hooks::omitted_member_type(
                db,
                view,
                owner,
                member_index,
                r,
            ) {
                Some((_, ty)) => eraser.erase_type(ty),
                None => eraser.erase_ref(r, 0, None),
            }
        })
        .collect()
}

/// For each declared parameter of member `member_index` of `owner`, whether
/// its type is a type variable, which only that variable is a subtype of.
/// Empty for a member with no signature.
pub fn type_variable_parameters<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Vec<bool> {
    let Some(signature) = declared_signature(db, view, owner, member_index) else {
        return Vec::new();
    };
    let class_params = vlie_hir_queries::class_type_params(db, view, owner);
    signature
        .params
        .iter()
        .map(|param| match param.unannotated() {
            TypeRef::TypeVariable { .. } => true,
            TypeRef::Named {
                qualifier, name, ..
            } => {
                qualifier.is_empty()
                    && (signature
                        .type_params
                        .iter()
                        .any(|(p, _)| p == name.as_str())
                        || class_params.iter().any(|p| p.name == *name))
            }
            _ => false,
        })
        .collect()
}

/// How `class` reaches `owner` through its supertype chain: `None` when it
/// doesn't, `Some(None)` when it reaches `owner` raw, and otherwise the type
/// arguments it gives `owner`'s type variables. A supertype of a raw type
/// arrives with no arguments, being raw too (JLS 4.8); one whose arguments
/// failed to resolve keeps its error types so callers treat the affected
/// member as unknown rather than raw.
fn owner_arguments<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    class: TypeId<'db>,
    owner: TypeId<'db>,
) -> Option<Option<Vec<Type<'db>>>> {
    crate::override_return::owner_reach(db, view, class, owner)
}

/// Erases the type references one method of `owner` declares, read as a
/// member of some class that gives `owner`'s type variables `args`.
struct Eraser<'a, 'db> {
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    method_params: &'a [DeclaredTypeParam],
    class_params: &'a [vlie_declaration_types::TypeParamDecl],
    args: Option<&'a [Type<'db>]>,
    owner_imports: std::cell::OnceCell<Option<std::sync::Arc<FileImportMap<'db>>>>,
}

impl<'db> Eraser<'_, 'db> {
    fn owner_imports(&self, file: vlie_core::FileId) -> Option<&FileImportMap<'db>> {
        self.owner_imports
            .get_or_init(|| {
                let sf = self.db.lookup_file(file)?;
                Some(vlie_name_resolution::file_import_map(self.db, sf))
            })
            .as_deref()
    }

    /// The erasure by name of `ty`, a parameter type the declaration leaves
    /// to inference, `owner`'s type variables taking their arguments.
    fn erase_type(&self, ty: Type<'db>) -> Option<String> {
        let ty = self.args.map_or(ty, |args| {
            substitute_owner_type_params(self.db, self.owner, ty, args, None)
        });
        parameter_erasure_name(self.db, self.view, ty)
    }

    /// The erasure of `r` by name. A method type variable erases to its
    /// leftmost bound, `depth` stopping a bound cycle only broken code has.
    /// `nullability` carries a use site's explicit `?` or `& Any` through
    /// aliases and type-variable bounds until their erasure is named.
    fn erase_ref(
        &self,
        mut r: &TypeRef,
        depth: u8,
        mut nullability: Option<Nullability>,
    ) -> Option<String> {
        /// Maximum annotated/definitely-non-null/intersection wrapper steps
        /// peeled by [`Self::erase_ref`].
        const MAX_ERASE_WRAPPER_DEPTH: usize = 64;
        /// Maximum recursive type-alias expansions followed by [`Self::erase_ref`].
        const MAX_ERASE_ALIAS_DEPTH: u8 = 8;
        let mut array_dims = 0usize;
        let mut wrapper_depth = 0usize;
        loop {
            match r {
                TypeRef::Annotated { inner, .. } => {
                    wrapper_depth += 1;
                    if wrapper_depth > MAX_ERASE_WRAPPER_DEPTH {
                        return None;
                    }
                    r = inner;
                }
                TypeRef::Array { element, .. } => {
                    array_dims += 1;
                    nullability = None;
                    r = element;
                }
                TypeRef::DefinitelyNonNull(inner) => {
                    wrapper_depth += 1;
                    if wrapper_depth > MAX_ERASE_WRAPPER_DEPTH {
                        return None;
                    }
                    nullability = nullability.or(Some(Nullability::NotNull));
                    r = inner;
                }
                TypeRef::Intersection(parts) => {
                    wrapper_depth += 1;
                    if wrapper_depth > MAX_ERASE_WRAPPER_DEPTH {
                        return None;
                    }
                    r = parts.first()?;
                }
                _ => break,
            }
        }
        let mut base = match r {
            TypeRef::Primitive(p) => format!("{p:?}"),
            TypeRef::TypeVariable { name, nullable } => self.erase_variable(
                name.as_str(),
                depth,
                nullability.or_else(|| (*nullable == Nullability::Nullable).then_some(*nullable)),
            )??,
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                nullable,
                ..
            } => {
                if qualifier.is_empty()
                    && type_args.is_empty()
                    && let Some(erased) = self.erase_variable(
                        name.as_str(),
                        depth,
                        nullability
                            .or_else(|| (*nullable == Nullability::Nullable).then_some(*nullable)),
                    )
                {
                    erased?
                } else {
                    match self.owner.origin(self.db) {
                        DeclOrigin::Source(_) => {
                            if let Some(expanded) = self.expand_alias(self.owner, r) {
                                if depth > MAX_ERASE_ALIAS_DEPTH {
                                    return None;
                                }
                                self.erase_ref(&expanded, depth + 1, nullability)?
                            } else {
                                let tid = vlie_name_resolution::resolve_type_ref_in_class_in(
                                    self.db, self.view, self.owner, r,
                                )?;
                                canonical_name(
                                    self.db,
                                    self.view.target_platform(self.db),
                                    tid,
                                    nullability.unwrap_or(*nullable),
                                )
                            }
                        }
                        // A local or anonymous class's simple names resolve to a
                        // member type it, or a local or anonymous class around
                        // it, declares or inherits, which shadows an import
                        // (JLS 6.4.1), and otherwise in the member class around
                        // it. A name only its declaring body declares, such as
                        // another local class, doesn't resolve, which leaves the
                        // erasure unknown.
                        DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. } => {
                            if qualifier.is_empty()
                                && type_args.is_empty()
                                && let Some(fim) = self.owner_imports(file)
                                && let Some(vlie_type_hierarchy::supertypes::SignatureTypeName::TypeVariable {
                                    owner: tp_owner,
                                    index,
                                }) = vlie_type_hierarchy::supertypes::body_class_signature_name(
                                    self.db,
                                    self.view,
                                    fim,
                                    self.owner,
                                    vlie_type_hierarchy::supertypes::SignatureScope::Members,
                                    name.as_str(),
                                )
                            {
                                let ty = Type::new(
                                    self.db,
                                    TypeKind::TypeParam {
                                        owner: tp_owner,
                                        index,
                                    },
                                    nullability.unwrap_or(*nullable),
                                );
                                parameter_erasure_name(self.db, self.view, ty)?
                            } else {
                                let mut named = self.owner;
                                let mut member_hit = None;
                                while vlie_hir_queries::is_local_or_anonymous(self.db, named) {
                                    if qualifier.is_empty()
                                        && let Some(member) = vlie_type_hierarchy::supertypes::nested_type_in(
                                            self.db,
                                            self.view,
                                            named,
                                            name.as_str(),
                                        )
                                    {
                                        member_hit = Some(canonical_name(
                                            self.db,
                                            self.view.target_platform(self.db),
                                            member,
                                            nullability.unwrap_or(*nullable),
                                        ));
                                        break;
                                    }
                                    named = vlie_type_hierarchy::supertypes::lexically_enclosing_class(
                                        self.db, named,
                                    )?;
                                }
                                if let Some(hit) = member_hit {
                                    hit
                                } else if let Some(expanded) = self.expand_alias(named, r) {
                                    if depth > 8 {
                                        return None;
                                    }
                                    self.erase_ref(&expanded, depth + 1, nullability)?
                                } else {
                                    let tid = vlie_name_resolution::resolve_type_ref_in_class_in(
                                        self.db, self.view, named, r,
                                    )?;
                                    canonical_name(
                                        self.db,
                                        self.view.target_platform(self.db),
                                        tid,
                                        nullability.unwrap_or(*nullable),
                                    )
                                }
                            }
                        }
                        _ => {
                            let cap = qualifier
                                .iter()
                                .map(|n| n.as_str().len() + 1)
                                .sum::<usize>()
                                + name.as_str().len();
                            let mut dotted = String::with_capacity(cap);
                            for seg in qualifier {
                                dotted.push_str(seg.as_str());
                                dotted.push('.');
                            }
                            dotted.push_str(name.as_str());
                            canonical_erased_name_owned(
                                dotted,
                                self.view.target_platform(self.db),
                                nullability.unwrap_or(*nullable),
                            )
                        }
                    }
                }
            }
            TypeRef::Function {
                context,
                receiver,
                params,
                suspend,
                ..
            } => {
                let arity = context.len()
                    + usize::from(receiver.is_some())
                    + params.len()
                    + usize::from(*suspend);
                format!("kotlin.jvm.functions.Function{arity}")
            }
            _ => return None,
        };
        if array_dims > 0 {
            base.reserve(array_dims * 2);
            for _ in 0..array_dims {
                base.push_str("[]");
            }
        }
        Some(base)
    }

    /// Expand a Kotlin alias in the declaring source scope before resolving
    /// its nominal class, preserving the nullability of the expanded type.
    fn expand_alias(&self, owner: TypeId<'db>, r: &TypeRef) -> Option<TypeRef> {
        let DeclOrigin::Source(file) = owner.origin(self.db) else {
            return None;
        };
        if !self.db.lookup_file(file)?.language(self.db).is_kotlin() {
            return None;
        }
        let enclosing = vlie_declarations_kotlin::class_and_enclosing(self.db, owner);
        // A member class can shadow a file alias, so resolve the alias in
        // both scopes before choosing the expansion entry point.
        vlie_declarations_kotlin::type_alias_in_scope(self.db, file, &enclosing, r)?;
        vlie_declarations_kotlin::expand_enclosing_type_alias(self.db, file, &enclosing, r)
            .or_else(|| vlie_declarations_kotlin::expand_type_alias(self.db, file, r))
    }

    /// The erasure of the type variable `name`, a method's own shadowing the
    /// class's (JLS 6.4.1): a method type variable's leftmost bound, a class
    /// type variable's argument or, reached raw, its bound. `None` when
    /// neither declares `name`.
    fn erase_variable(
        &self,
        name: &str,
        depth: u8,
        nullability: Option<Nullability>,
    ) -> Option<Option<String>> {
        if let Some((_, bounds)) = self.method_params.iter().find(|(n, _)| n == name) {
            if depth > 8 {
                return Some(None);
            }
            return Some(match bounds.first() {
                Some(TypeRef::Intersection(parts)) => parts
                    .first()
                    .and_then(|first| self.erase_ref(first, depth + 1, nullability)),
                Some(bound) => self.erase_ref(bound, depth + 1, nullability),
                None => Some("java.lang.Object".to_owned()),
            });
        }
        let index = self
            .class_params
            .iter()
            .position(|tp| tp.name.as_str() == name)?;
        let ty = match self.args {
            Some(args) => match args.get(index) {
                Some(t) => *t,
                None => return Some(None),
            },
            None => {
                let Some(idx) = type_param_index(index) else {
                    return Some(None);
                };
                Type::new(
                    self.db,
                    TypeKind::TypeParam {
                        owner: self.owner,
                        index: idx,
                    },
                    Nullability::NotNull,
                )
            }
        };
        let ty = nullability.map_or(ty, |nullability| {
            ty.with_top_nullability(self.db, nullability)
        });
        Some(parameter_erasure_name(self.db, self.view, ty))
    }
}

/// The canonical name of the erasure of a semantic parameter type, using
/// the same names as [`erased_parameter_names`]. This also maps Kotlin
/// primitives, nullable wrappers and primitive arrays on the JVM.
pub fn parameter_erasure_name<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Option<String> {
    let (leaf, array_nullabilities) = erase_peeling_arrays(db, view, ty)?;
    let mut name = match leaf.kind(db) {
        TypeKind::Applied { base, .. } => {
            canonical_name(db, view.target_platform(db), *base, leaf.nullability(db))
        }
        TypeKind::Primitive(p) => format!("{p:?}"),
        _ => return None,
    };
    if !array_nullabilities.is_empty() {
        name.reserve(array_nullabilities.len() * 2);
        for _ in 0..array_nullabilities.len() {
            name.push_str("[]");
        }
    }
    Some(name)
}

/// The canonical name of `tid` (JLS 6.7), a Kotlin type by the JVM type it
/// maps to.
fn canonical_name(
    db: &dyn Db,
    platform: vlie_salsa::TargetPlatform,
    tid: TypeId<'_>,
    nullable: Nullability,
) -> String {
    let fqn = tid.fqn_ref(db);
    let cap = fqn.package.len() + fqn.class_path.iter().map(|s| s.len() + 1).sum::<usize>();
    let mut dotted = String::with_capacity(cap);
    if !fqn.package.is_empty() {
        dotted.push_str(fqn.package.as_str());
    }
    for seg in &fqn.class_path {
        if !dotted.is_empty() {
            dotted.push('.');
        }
        dotted.push_str(seg.as_str());
    }
    canonical_erased_name_owned(dotted, platform, nullable)
}

/// The JVM representation of a Kotlin named type in parameter position.
/// Nullability distinguishes a primitive value from its boxed wrapper;
/// specialized arrays retain the primitive element even when nullable.
fn canonical_erased_name_owned(
    dotted: String,
    platform: vlie_salsa::TargetPlatform,
    nullable: Nullability,
) -> String {
    if platform.uses_jvm() && dotted.starts_with("kotlin.") {
        if let Some(primitive) = dotted
            .strip_prefix("kotlin.")
            .and_then(vlie_type_model::PrimitiveType::from_kotlin_name)
        {
            return if nullable != Nullability::NotNull {
                primitive.boxed_class_name().to_owned()
            } else {
                format!("{primitive:?}")
            };
        }
        if let Some(primitive) = vlie_type_model::PrimitiveType::ALL
            .into_iter()
            .find(|primitive| primitive.kotlin_array_class_name() == dotted)
        {
            return format!("{primitive:?}[]");
        }
        let mapped = vlie_declaration_types::jvm_mapped_name(&dotted, platform);
        if mapped != dotted {
            return mapped.to_owned();
        }
    }
    dotted
}

/// The source class item that declares `owner`.
/// The item of the source class `owner`, borrowed from its file's item
/// tree: a clone copies every nested class too, and signatures are read
/// once per member, which made reading a large class's closure quadratic.
fn source_class_item<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
) -> Option<&'db vlie_item_tree::ClassItem> {
    let DeclOrigin::Source(file) = owner.origin(db) else {
        return None;
    };
    let tree = vlie_declaration_index::declarations_in(db, view, db.lookup_file(file)?);
    let loc = vlie_declaration_index::locate_class_path(tree, &owner.fqn(db).class_path)?;
    vlie_declaration_index::navigate_class_item(tree, &loc)
}

/// The parameter types of `params` a call of `count` arguments meets, one
/// per argument: a variable-arity parameter read by its component type, and
/// repeated when the method takes fewer than `count` parameters. `None` when
/// a call of `count` arguments can't apply the method, because it takes more,
/// or fewer and isn't variable-arity.
fn positions<'db>(
    db: &'db dyn Db,
    params: &MemberParameters<'db>,
    count: usize,
) -> Option<Vec<Type<'db>>> {
    let len = params.types.len();
    if len > count || len < count && !params.varargs {
        return None;
    }
    let mut types = params.types.to_vec();
    if params.varargs
        && let Some(last) = types.pop()
    {
        let component = match last.kind(db) {
            TypeKind::Array(element) => *element,
            _ => last,
        };
        types.resize(count, component);
    }
    Some(types)
}

/// Whether one of `s` and `t` is a subtype of the other, each type variable
/// standing for one unknown type (JLS 4.10). Subtyping takes no unchecked
/// conversion, so a raw `ArrayList` is no `List<String>`, and compares type
/// arguments by containment, so an `ArrayList<? extends Number>` is no
/// `List<Number>`.
fn related<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    s: Type<'db>,
    t: Type<'db>,
) -> bool {
    let mut owners = FxHashSet::default();
    type_variable_owners(db, s, &mut owners);
    type_variable_owners(db, t, &mut owners);
    let mut checker = SubtypeChecker::with_distinct_rigid(db, view, owners).strict();
    checker.is_subtype_or_primitive_widening(s, t) || checker.is_subtype_or_primitive_widening(t, s)
}

/// The parameter count of the function type of `ty` when it is a functional
/// interface type (JLS 9.8, 9.9), by Java's rule, which javac's `overloads`
/// lint judges with. Returns `None` when the interface's functional shape is
/// unknown or its lone abstract method's parameter erasures cannot be read.
fn descriptor_arity<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Option<usize> {
    let TypeKind::Applied { base, .. } = ty.kind(db) else {
        return None;
    };
    let crate::functional::FunctionalShape::Functional {
        method: (owner, member_index),
        ..
    } = crate::functional::functional_shape(db, view, *base, crate::functional::SamRule::Java)?
    else {
        return None;
    };
    erased_parameter_names(db, view, *base, owner, member_index).map(|names| names.len())
}

/// Adds to `out` the owner of every type variable `ty` names.
fn type_variable_owners<'db>(db: &'db dyn Db, ty: Type<'db>, out: &mut FxHashSet<TypeId<'db>>) {
    if !ty.has_type_param(db) {
        return;
    }
    let mut stack = vec![ty];
    let mut visited = FxHashSet::default();
    while let Some(cur) = stack.pop() {
        if !cur.has_type_param(db) || !visited.insert(cur) {
            continue;
        }
        match cur.kind(db) {
            TypeKind::TypeParam { owner, .. } => {
                out.insert(*owner);
            }
            TypeKind::Array(element) => stack.push(*element),
            TypeKind::Applied { args, outer, .. } => {
                stack.extend(args.iter().filter_map(TypeArg::inner));
                if let Some(outer) = outer {
                    stack.push(*outer);
                }
            }
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                if let Some(recv) = receiver {
                    stack.push(*recv);
                }
                stack.extend(params.iter().copied());
                stack.push(*ret);
            }
            TypeKind::Intersection(parts) => stack.extend(parts.iter().copied()),
            TypeKind::Flexible { lower, upper } => {
                stack.push(*lower);
                stack.push(*upper);
            }
            captured @ TypeKind::Captured { .. } => {
                stack.extend(captured.capture_bounds());
            }
            _ => {}
        }
    }
}

/// Whether `ty` mentions a type that didn't resolve, or a variable inference
/// left unsolved.
fn mentions_error<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    ty.flags(db)
        .intersects(TypeFlags::HAS_ERROR | TypeFlags::HAS_INFER_VAR)
}

/// The erasure of `ty` (JLS 4.6): a class type without its arguments, an
/// array of its element's erasure, a type variable's leftmost bound's, or
/// `Object`'s for an unbounded one. `None` for a type with no erasure here.
/// A library class is read through `view` (ADR-0620).
pub fn parameter_erasure<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Option<Type<'db>> {
    erasure(db, view, ty)
}

fn erasure<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Option<Type<'db>> {
    let (mut result, array_nullabilities) = erase_peeling_arrays(db, view, ty)?;
    for nullability in array_nullabilities.into_iter().rev() {
        result = Type::new(db, TypeKind::Array(result), nullability);
    }
    Some(result)
}

/// Peels array dimensions and transparent/intersection/capture wrappers
/// iteratively, returning the erased leaf type and outer-to-inner array
/// nullabilities.
fn erase_peeling_arrays<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    mut cur: Type<'db>,
) -> Option<(Type<'db>, Vec<Nullability>)> {
    const MAX_UNWRAP_DEPTH: usize = 32;
    let mut array_nullabilities = Vec::new();
    let mut unwrap_depth = 0usize;
    let mut seen_captures: Vec<Type<'db>> = Vec::new();

    // Erasure changes the class a type names, not its nullness: a Java
    // return read with the platform nullness erases to one that has it, so
    // an implementation's `Person` meets the erased `Named` as javac's
    // nullness-free types do.
    let leaf = loop {
        let nullability = cur.nullability(db);
        let applied = |base: TypeId<'db>| {
            vlie_type_hierarchy::supertypes::erased_class_type(db, view, base, nullability)
        };
        match cur.kind(db) {
            TypeKind::Applied { base, .. } => break applied(*base),
            TypeKind::Array(element) => {
                array_nullabilities.push(nullability);
                cur = *element;
            }
            TypeKind::TypeParam { owner, index } => {
                let erased = match vlie_type_hierarchy::declared_bounds::type_param_bound_classes(
                    db, view, *owner, *index,
                )
                .first()
                {
                    Some(bound) => applied(*bound),
                    None if vlie_type_hierarchy::declared_bounds::type_param_bound_siblings(
                        db, view, *owner, *index,
                    )
                    .is_empty() =>
                    {
                        applied(vlie_declaration_index::resolve_type_id_in_view(
                            db,
                            view,
                            "java.lang",
                            "Object",
                        )?)
                    }
                    None => return None,
                };
                break erased;
            }
            TypeKind::Primitive(_) => break cur.with_nullability_stripped(db),
            TypeKind::Flexible { lower, .. } => {
                unwrap_depth += 1;
                if unwrap_depth > MAX_UNWRAP_DEPTH {
                    return None;
                }
                cur = lower.with_top_nullability(db, nullability);
            }
            TypeKind::Intersection(parts) => {
                unwrap_depth += 1;
                if unwrap_depth > MAX_UNWRAP_DEPTH {
                    return None;
                }
                // JLS §4.6: the erasure of an intersection type is the erasure
                // of its leftmost component.
                let first = *parts.first()?;
                cur = first.with_top_nullability(db, nullability);
            }
            TypeKind::Captured { .. } => {
                unwrap_depth += 1;
                if unwrap_depth > MAX_UNWRAP_DEPTH || seen_captures.contains(&cur) {
                    return None;
                }
                seen_captures.push(cur);
                let upper = cur.captured_upper(db)?;
                cur = if nullability == Nullability::Nullable {
                    upper.or_null(db)
                } else if upper.nullability(db) == Nullability::NotNull
                    && nullability == Nullability::Unknown
                {
                    upper.with_top_nullability(db, Nullability::Unknown)
                } else {
                    upper
                };
            }
            _ => return None,
        }
    };
    Some((leaf, array_nullabilities))
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    #[test]
    fn adapt_member_type_preserves_platform_nullability_on_method_type_params() {
        let mut tdb = TestDb::new();
        let (_, java_file) =
            tdb.add_java("package p;\npublic interface Readable {\n    <T> T get(int index);\n}\n");
        let (_, kt_file) = tdb.add_kotlin(
            "class Row : p.Readable {\n    override fun <U : Any?> get(index: Int): U? = null\n}\n",
        );
        tdb.seal_workspace();

        let db = tdb.db();
        let view = vlie_declaration_index::ClassViewKey::of_file(db, kt_file);
        let java_owner = vlie_declaration_index::resolve_type_id_in_view(db, view, "p", "Readable")
            .expect("p.Readable");
        let kt_owner =
            vlie_declaration_index::resolve_type_id_in_view(db, view, "", "Row").expect("Row");
        let from_method_owner =
            vlie_hir_queries::method_type_param_owner(db, java_file, java_owner, 0)
                .expect("from method");
        let to_method_owner =
            vlie_hir_queries::method_type_param_owner(db, kt_file, kt_owner, 0).expect("to method");

        for nullability in [
            Nullability::Unknown,
            Nullability::NotNull,
            Nullability::Nullable,
        ] {
            let ty = Type::new(
                db,
                TypeKind::TypeParam {
                    owner: from_method_owner,
                    index: 0,
                },
                nullability,
            );
            let adapted = adapt_member_type(
                db,
                MemberRef {
                    file: java_file,
                    owner: java_owner,
                    index: 0,
                },
                MemberRef {
                    file: kt_file,
                    owner: kt_owner,
                    index: 0,
                },
                ty,
            )
            .expect("adapted type");
            assert_eq!(
                adapted,
                Type::new(
                    db,
                    TypeKind::TypeParam {
                        owner: to_method_owner,
                        index: 0,
                    },
                    nullability,
                ),
                "{nullability:?}"
            );
        }
    }

    #[test]
    fn adapt_member_type_allows_method_type_params_without_subtyping_between_owners() {
        let mut tdb = TestDb::new();
        let (_, java_file) =
            tdb.add_java("package p;\npublic interface Readable {\n    <T> T get(int index);\n}\n");
        let (_, kt_file) = tdb.add_kotlin(
            "class Row<X> : p.Readable {\n    override fun <U : Any?> get(index: Int): U? = null\n}\n",
        );
        tdb.seal_workspace();

        let db = tdb.db();
        let view = vlie_declaration_index::ClassViewKey::of_file(db, kt_file);
        let java_owner = vlie_declaration_index::resolve_type_id_in_view(db, view, "p", "Readable")
            .expect("p.Readable");
        let kt_owner =
            vlie_declaration_index::resolve_type_id_in_view(db, view, "", "Row").expect("Row");
        let java_method_owner =
            vlie_hir_queries::method_type_param_owner(db, java_file, java_owner, 0)
                .expect("java method");
        let kt_method_owner =
            vlie_hir_queries::method_type_param_owner(db, kt_file, kt_owner, 0).expect("kt method");

        // Adapting in the reverse direction (Row -> Readable, where Readable
        // is not a subtype of Row) still succeeds for a method type param `U`.
        let method_tp = Type::new(
            db,
            TypeKind::TypeParam {
                owner: kt_method_owner,
                index: 0,
            },
            Nullability::NotNull,
        );
        let adapted = adapt_member_type(
            db,
            MemberRef {
                file: kt_file,
                owner: kt_owner,
                index: 0,
            },
            MemberRef {
                file: java_file,
                owner: java_owner,
                index: 0,
            },
            method_tp,
        );
        assert_eq!(
            adapted,
            Some(Type::new(
                db,
                TypeKind::TypeParam {
                    owner: java_method_owner,
                    index: 0,
                },
                Nullability::NotNull,
            ))
        );

        // Adapting `Row`'s own class type parameter `X` to `Readable` (not a
        // subtype of `Row`) still returns `None`.
        let class_tp = Type::new(
            db,
            TypeKind::TypeParam {
                owner: kt_owner,
                index: 0,
            },
            Nullability::NotNull,
        );
        assert_eq!(
            adapt_member_type(
                db,
                MemberRef {
                    file: kt_file,
                    owner: kt_owner,
                    index: 0,
                },
                MemberRef {
                    file: java_file,
                    owner: java_owner,
                    index: 0,
                },
                class_tp,
            ),
            None
        );
    }
}
