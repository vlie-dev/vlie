// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Read return and exception types in the same scope as member parameters.

use rustc_hash::FxHashSet;
use vlie_name_resolution::FileImportMap;
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_type_model::{Type, TypeArg, TypeKind};

use crate::SubtypeChecker;

use super::{MemberRead, erasure, member_parameters, mentions_error, read_as_member};

/// The return type of one method, read as a member of some class.
struct MemberReturn<'db> {
    /// The declared return type, the declaring type's type variables
    /// replaced by the arguments the class gives it, or erased when the
    /// class reaches the declaring type raw.
    ty: Type<'db>,
    /// Whether the method declares type parameters of its own, which a raw
    /// reading erases (JLS 4.8).
    generic: bool,
    /// The owner of the method's own type variables, when the method declares
    /// any.
    method_owner: Option<TypeId<'db>>,
}

impl<'db> MemberReturn<'db> {
    /// Whether the return type names one of the method's own type variables.
    fn names_method_variable(&self, db: &'db dyn Db) -> bool {
        self.method_owner
            .is_some_and(|method_owner| self.ty.mentions_type_param_of(db, method_owner))
    }
}

/// The result of the method `read` reads, the one at `member_index` of
/// `owner`: its declared type, the type its body gives when a Kotlin body
/// does, else `void`. `None` when it can't be read.
fn read_result<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    read: &MemberRead<'_, 'db>,
) -> Option<Type<'db>> {
    match &read.signature.ret {
        Some(r) => (read.resolve)(r),
        None if read.signature.expression_body => {
            let DeclOrigin::Source(file) = owner.origin(db) else {
                return None;
            };
            let source = db.lookup_file(file)?;
            let tree = vlie_declaration_index::declarations_in(db, view, source);
            let loc = vlie_declaration_index::locate_class_path(tree, &owner.fqn(db).class_path)?;
            let inferred =
                vlie_inference_interface::body_inference_hooks::inferred_member_return_type(
                    db,
                    view,
                    source,
                    &loc,
                    member_index,
                )?;
            (read.instantiate)(inferred)
        }
        // A source method without a return type returns `void`; a class
        // file's unread return type is unknown.
        None if owner.origin(db) != DeclOrigin::Bytecode => {
            Some(vlie_type_views::kotlin_view::unit_type(db, view))
        }
        None => None,
    }
}

fn member_return<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    class: TypeId<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<MemberReturn<'db>> {
    let view = vlie_declaration_index::ClassViewKey::of_file(db, fim.file);
    read_as_member(db, fim, class, owner, member_index, |read| {
        let ty = read_result(db, view, owner, member_index, &read)?;
        if mentions_error(db, ty) {
            return None;
        }
        Some(MemberReturn {
            ty,
            generic: !read.raw && !read.signature.type_params.is_empty(),
            method_owner: read.method_owner,
        })
    })
}

// A lower bound involving a method variable cannot be judged by erasing
// the enclosing class alone.
fn under_super<'db>(db: &'db dyn Db, ty: Type<'db>, owner: TypeId<'db>) -> bool {
    if !ty.has_type_param(db) {
        return false;
    }
    let mut stack = vec![ty];
    let mut visited = FxHashSet::default();
    while let Some(t) = stack.pop() {
        if !t.has_type_param(db) || !visited.insert(t) {
            continue;
        }
        match t.kind(db) {
            TypeKind::Array(element) => stack.push(*element),
            TypeKind::Applied { args, outer, .. } => {
                stack.extend(outer.iter().copied());
                for arg in args.iter() {
                    match arg {
                        TypeArg::Contravariant(bound) => {
                            if bound.mentions_type_param_of(db, owner) {
                                return true;
                            }
                        }
                        TypeArg::Invariant(t) | TypeArg::Covariant(t) => stack.push(*t),
                        TypeArg::Star => {}
                    }
                }
            }
            TypeKind::Intersection(parts) => stack.extend(parts.iter().copied()),
            TypeKind::Flexible { lower, upper } => {
                stack.push(*lower);
                stack.push(*upper);
            }
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                stack.extend(receiver.iter().copied());
                stack.extend(params.iter().copied());
                stack.push(*ret);
            }
            captured @ TypeKind::Captured { lower, .. } => {
                if lower.is_some_and(|bound| bound.mentions_type_param_of(db, owner)) {
                    return true;
                }
                stack.extend(captured.capture_bounds());
            }
            _ => {}
        }
    }
    false
}

/// How the return type of `implementation`, the method that implements
/// `overridden` in `class`, relates to `overridden`'s, both read as
/// members of `class` (JLS 8.4.8.3), as javac's `Check.checkOverride`
/// judges them through `Types.returnTypeSubstitutable`. A non-generic
/// implementation of a generic method whose return type names the
/// method's type variables is compared with its erasure, and passes only
/// unchecked.
/// Unresolved signatures leave the pair unjudged.
pub fn implementation_return_substitutable<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    class: TypeId<'db>,
    implementation: (TypeId<'db>, u32),
    overridden: (TypeId<'db>, u32),
) -> Option<crate::ReturnSubstitution> {
    use crate::ReturnSubstitution as R;
    let m = member_return(db, fim, class, implementation.0, implementation.1)?;
    let o = member_return(db, fim, class, overridden.0, overridden.1)?;
    let view = vlie_declaration_index::ClassViewKey::of_file(db, fim.file);
    let mut sup = o.ty;
    if m.generic && o.generic {
        let a = member_parameters(db, fim, class, implementation.0, implementation.1)?;
        let b = member_parameters(db, fim, class, overridden.0, overridden.1)?;
        if !a.matching_bounds(db, &b) {
            return None;
        }
        sup = a.rename(db, &b, sup);
    }
    if m.ty == sup {
        return Some(R::Substitutable);
    }
    let primitive_or_void =
        |t: Type<'db>| matches!(t.kind(db), TypeKind::Primitive(_) | TypeKind::Unit);
    if primitive_or_void(m.ty) || primitive_or_void(sup) {
        return Some(R::Incompatible);
    }
    let rigid = FxHashSet::from_iter([class].into_iter().chain(m.method_owner));
    let mut checker = SubtypeChecker::with_distinct_rigid(db, view, rigid);
    if !m.generic && o.names_method_variable(db) {
        if o.method_owner
            .is_some_and(|owner| under_super(db, sup, owner))
        {
            return None;
        }
        let erased = erasure(db, view, sup)?;
        return Some(if checker.is_subtype(m.ty, erased) {
            R::Unchecked
        } else {
            R::Incompatible
        });
    }
    Some(if !checker.is_subtype(m.ty, sup) {
        R::Incompatible
    } else if crate::override_return::unchecked_conversion(db, view, m.ty, sup) {
        R::Unchecked
    } else {
        R::Substitutable
    })
}

/// Resolve a throws clause as a member of `class`, adapting method
/// variables to those of the overriding method where applicable. A
/// variable without a counterpart remains rigid until the erasure check.
pub fn member_throws<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    class: TypeId<'db>,
    overriding: &super::MemberParameters<'db>,
    owner: TypeId<'db>,
    index: u32,
) -> Option<Vec<Type<'db>>> {
    read_as_member(db, fim, class, owner, index, |read| {
        let rename = !read.raw && !read.signature.type_params.is_empty() && overriding.is_generic();
        let other = if rename {
            let other = member_parameters(db, fim, class, owner, index)?;
            if !overriding.matching_bounds(db, &other) {
                return None;
            }
            Some(other)
        } else {
            None
        };
        read.signature
            .throws
            .iter()
            .map(|r| {
                let ty = (read.resolve)(r)?;
                Some(
                    other
                        .as_ref()
                        .map_or(ty, |other| overriding.rename(db, other, ty)),
                )
            })
            .collect()
    })
}

/// Whether two methods `class` inherits with one signature have return
/// types one of which can stand for the other, both read as members of
/// `class` (JLS 8.4.8.3, 9.4.1.3), as javac's `Check.firstDirectIncompatibility`
/// compares them: the same type, or two class types one of which is a
/// subtype of the other. `Some(false)` for `void` against a value, two
/// different primitives, or a primitive against a reference; `None` when a
/// return can't be read, either method is generic, or the two are reference
/// types other than classes.
pub fn inherited_returns_compatible<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    class: TypeId<'db>,
    a: (TypeId<'db>, u32),
    b: (TypeId<'db>, u32),
) -> Option<bool> {
    returns_compatible(
        db,
        vlie_declaration_index::ClassViewKey::of_file(db, fim.file),
        declared_return(db, fim, class, a.0, a.1)?,
        declared_return(db, fim, class, b.0, b.1)?,
    )
}

/// Whether one of the return types `x` and `y` can stand for the other, as
/// [`inherited_returns_compatible`] answers for the methods.
pub fn returns_compatible<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    x: Type<'db>,
    y: Type<'db>,
) -> Option<bool> {
    if mentions_error(db, x) || mentions_error(db, y) {
        return None;
    }
    if x == y {
        return Some(true);
    }
    let value = |t: Type<'db>| !matches!(t.kind(db), TypeKind::Unit);
    let primitive = |t: Type<'db>| matches!(t.kind(db), TypeKind::Primitive(_));
    if !value(x) || !value(y) || primitive(x) || primitive(y) {
        return Some(false);
    }
    match (x.kind(db), y.kind(db)) {
        (TypeKind::Applied { .. }, TypeKind::Applied { .. }) => {
            let mut checker = SubtypeChecker::new(db, view);
            Some(checker.is_subtype(x, y) || checker.is_subtype(y, x))
        }
        _ => None,
    }
}

/// The return type of the method at `member_index` of `owner`, read as a
/// member of `class`, `void` as the language's unit type. `None` when it can't be
/// read, or the method declares type parameters of its own, which javac
/// renames before it compares two returns.
pub fn declared_return<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    class: TypeId<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<Type<'db>> {
    read_as_member(db, fim, class, owner, member_index, |read| {
        if !read.raw && !read.signature.type_params.is_empty() {
            return None;
        }
        let view = vlie_declaration_index::ClassViewKey::of_file(db, fim.file);
        let ty = read_result(db, view, owner, member_index, &read)?;
        (!mentions_error(db, ty)).then_some(ty)
    })
}
