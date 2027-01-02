// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The signature member completion tells a method's overloads apart by
//! (JLS 8.4.2): two methods of one name are one member when one redeclares
//! the other.

use vlie_item_tree::{Name, TypeRef};
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_type_model::{Type, TypeKind};

use crate::render::type_ref_text;

/// What makes a method the one a subtype redeclares (JLS 8.4.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Signature<'db> {
    /// The parameter types read as members of the receiver's class, a
    /// supertype's type variables replaced by the arguments the class gives
    /// them; `None` when a parameter type doesn't resolve, as a JDK type
    /// does not without a JDK on the classpath.
    pub(super) resolved: Option<Box<[Type<'db>]>>,
    /// The parameter types as written, for when either method's don't
    /// resolve.
    pub(super) written: Box<[WrittenParam]>,
}

/// One parameter type as written: its text with its type arguments erased,
/// a type variable of the class declaring it (whose argument in the receiver's
/// class written types can't tell), or a type variable of the method itself
/// identified by its declaration position (JLS 8.4.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum WrittenParam {
    Type(String),
    ClassVariable,
    MethodVariable(usize),
}

impl<'db> Signature<'db> {
    /// Whether a method with this signature and one with `other`, both
    /// members of one class, are one member: an override of the other. The
    /// resolved types decide when both methods have them; otherwise the
    /// written ones do: a class type variable stands for any substituted type,
    /// while a method type variable matches only a method type variable at the
    /// same declaration position so unresolved overloads like
    /// `<T> void f(T, Missing)` and `void f(String, Missing)` stay distinct.
    pub(super) fn redeclares(&self, other: &Self, db: &'db dyn Db) -> bool {
        if let (Some(mine), Some(theirs)) = (&self.resolved, &other.resolved) {
            return mine.len() == theirs.len()
                && mine
                    .iter()
                    .zip(theirs.iter())
                    .all(|(&a, &b)| same_parameter_type(db, a, b));
        }
        self.written.len() == other.written.len()
            && self
                .written
                .iter()
                .zip(other.written.iter())
                .all(|(a, b)| match (a, b) {
                    (WrittenParam::ClassVariable, _) | (_, WrittenParam::ClassVariable) => true,
                    (WrittenParam::MethodVariable(a), WrittenParam::MethodVariable(b)) => a == b,
                    (WrittenParam::Type(a), WrittenParam::Type(b)) => a == b,
                    _ => false,
                })
    }
}

impl WrittenParam {
    /// `ty` as written, distinguishing method type variables (by index) from
    /// class type variables and concrete written types.
    pub(super) fn of(
        ty: &TypeRef,
        class_variables: &[Name],
        method_variables: &[Name],
        kotlin: bool,
    ) -> Self {
        match ty.unannotated() {
            TypeRef::TypeVariable { .. } => Self::ClassVariable,
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                ..
            } if qualifier.is_empty() && type_args.is_empty() => {
                if let Some(index) = method_variables.iter().position(|v| v == name) {
                    Self::MethodVariable(index)
                } else if class_variables.contains(name) {
                    Self::ClassVariable
                } else {
                    Self::Type(erased(&type_ref_text(ty, kotlin)).replace(['!', '?'], ""))
                }
            }
            _ => Self::Type(erased(&type_ref_text(ty, kotlin)).replace(['!', '?'], "")),
        }
    }
}

/// Whether two parameter types, read as members of one class, are the same
/// type: equal apart from nullability, which no JVM signature tells apart,
/// or each the type variable a method declares at the same position, which
/// the methods' own type parameters adapt to each other (JLS 8.4.4).
fn same_parameter_type<'db>(db: &'db dyn Db, a: Type<'db>, b: Type<'db>) -> bool {
    if a.with_nullability_stripped(db) == b.with_nullability_stripped(db) {
        return true;
    }
    match (a.kind(db), b.kind(db)) {
        (
            TypeKind::TypeParam {
                owner: a_owner,
                index: a_index,
            },
            TypeKind::TypeParam {
                owner: b_owner,
                index: b_index,
            },
        ) => {
            a_index == b_index
                && declared_by_method(db, *a_owner)
                && declared_by_method(db, *b_owner)
        }
        _ => false,
    }
}

/// Whether `owner`, the owner of a type variable, is a method rather than
/// a class: a class is a source, library, local or anonymous type.
fn declared_by_method(db: &dyn Db, owner: TypeId<'_>) -> bool {
    !matches!(
        owner.origin(db),
        DeclOrigin::Source(_)
            | DeclOrigin::Bytecode
            | DeclOrigin::Local { .. }
            | DeclOrigin::Anonymous { .. }
    )
}

/// `text` without its type arguments: `Map<K, List<V>>[]` is `Map[]`.
fn erased(text: &str) -> String {
    let mut depth = 0usize;
    text.chars()
        .filter(|&c| match c {
            '<' => {
                depth += 1;
                false
            }
            '>' => {
                depth = depth.saturating_sub(1);
                false
            }
            _ => depth == 0,
        })
        .collect()
}
