// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The port through which this crate reads what `vlie-resolve` answers: the
//! class a written type names, a class's supertypes and its member types.
//!
//! Each answer follows the declaring file's imports, which only
//! `vlie-resolve` resolves. The JVM projection, typealias expansion and the
//! bounds of a source declaration need the answers, and they sit below that
//! crate because every declaration read goes through them. `vlie-resolve`
//! submits its queries at link time, and a binary without it resolves no
//! written name.

use std::sync::Arc;

use vlie_salsa::{Db, FileId, TypeId};

use crate::decl_queries::{ClassViewKey, NestedLookup, declared_nested_type_id_in};
use crate::item_tree::TypeRef;

/// Which enclosing class type parameters a written name can see. Member
/// classifiers remain visible after a capture boundary.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TypeParameterScope {
    /// Java's lexical class lookup, which can find an outer type variable
    /// even where a later static-context check rejects its use.
    All,
    /// Kotlin's current class parameters and those captured through inner
    /// classes, until a non-inner class is crossed.
    Captured,
    /// No enclosing class parameters, as in a nested typealias RHS or the
    /// header of a non-inner Kotlin nested class.
    Hidden,
}

impl TypeParameterScope {
    /// The scope within a class in the given file's language.
    pub fn for_file(db: &dyn Db, file: FileId) -> Self {
        if db
            .lookup_file(file)
            .is_some_and(|source| source.language(db).is_kotlin())
        {
            Self::Captured
        } else {
            Self::All
        }
    }

    /// Whether the current class's type parameters participate in lookup.
    pub fn includes(self) -> bool {
        self != Self::Hidden
    }

    /// The scope outside a class that does not capture outer parameters.
    pub fn without_capture(self) -> Self {
        match self {
            Self::All => Self::All,
            Self::Captured | Self::Hidden => Self::Hidden,
        }
    }

    /// The scope of a name before a dot. A Java type variable there selects a
    /// member of its bounds (JLS 6.5.5.2). A Kotlin type parameter qualifies
    /// nothing, so the lookup passes it and finds the classifier or the
    /// package of its name.
    pub fn for_qualifier(self) -> Self {
        self.without_capture()
    }

    /// The scope of the first name of `ty`, a type written in this scope.
    pub fn at_head(self, ty: &TypeRef) -> Self {
        match ty.unannotated() {
            TypeRef::Named { qualifier, .. } if !qualifier.is_empty() => self.for_qualifier(),
            _ => self,
        }
    }

    /// The scope outside a declared class. Kotlin's FIR supertype scopes
    /// drop the outer type-parameter scope for a static nested class, but
    /// keep its member classifier scopes. A class without a declaration
    /// leaves the scope as it is, as nothing says that it is static.
    pub fn outside(self, db: &dyn Db, view: ClassViewKey<'_>, class: TypeId<'_>) -> Self {
        if self != Self::Captured {
            return self;
        }
        let decl = crate::type_decl_in(db, view.declared(), class);
        if decl.kind(db) == crate::DeclKind::Error || decl.is_inner_class(db) {
            self
        } else {
            self.without_capture()
        }
    }

    /// All enclosing classes in lexical order, each with the type parameter
    /// scope that applies to that class.
    pub fn classes<'a, 'db>(
        self,
        db: &'db dyn Db,
        view: ClassViewKey<'db>,
        enclosing: &'a [TypeId<'db>],
    ) -> impl Iterator<Item = (TypeId<'db>, Self)> + use<'a, 'db> {
        enclosing.iter().copied().scan(self, move |scope, class| {
            let current = *scope;
            *scope = scope.outside(db, view, class);
            Some((class, current))
        })
    }
}

/// Where a type is written: a file, and the classes around the type there,
/// innermost first, with the type parameters visible at that position.
#[derive(Copy, Clone, Debug)]
pub struct TypeScope<'a, 'db> {
    /// The file whose imports bind the names no enclosing class does.
    pub file: FileId,
    /// The classes whose member classifiers are in scope.
    pub enclosing: &'a [TypeId<'db>],
    /// The class whose header contains the type, when resolving a header.
    pub header: Option<TypeId<'db>>,
    /// Whether enclosing class parameters are captured at this position.
    pub type_parameters: TypeParameterScope,
    /// The written declaration's own parameters, outside `enclosing`.
    pub own_parameters: &'a [&'a str],
}

impl<'a, 'db> TypeScope<'a, 'db> {
    /// The scope of code inside the listed classes, innermost first.
    pub fn in_classes(db: &dyn Db, file: FileId, enclosing: &'a [TypeId<'db>]) -> Self {
        Self {
            file,
            enclosing,
            header: None,
            type_parameters: TypeParameterScope::for_file(db, file),
            own_parameters: &[],
        }
    }

    /// The header of a class. Its own parameters are visible but its own
    /// member classifiers are absent from `enclosing`.
    pub fn for_header(
        db: &'db dyn Db,
        file: FileId,
        owner: TypeId<'db>,
        enclosing: &'a [TypeId<'db>],
        own_parameters: &'a [&'a str],
    ) -> Self {
        let type_parameters = TypeParameterScope::for_file(db, file).outside(
            db,
            ClassViewKey::of_file(db, file),
            owner,
        );
        Self {
            file,
            enclosing,
            header: Some(owner),
            type_parameters,
            own_parameters,
        }
    }

    /// Whether a type's first name denotes one of the declaration's own
    /// parameters, which hides classifier names of the same spelling. A
    /// Kotlin parameter hides none before a dot
    /// ([`TypeParameterScope::for_qualifier`]).
    pub fn shadows_head(self, ty: &TypeRef) -> bool {
        let TypeRef::Named {
            qualifier, name, ..
        } = ty.unannotated()
        else {
            return false;
        };
        let head = match qualifier.first() {
            Some(_) if self.type_parameters != TypeParameterScope::All => return false,
            Some(first) => first,
            None => name,
        };
        self.own_parameters.contains(&head.as_str())
    }
}

/// The direct supertypes of a class.
#[derive(Clone, Debug, Default, PartialEq, Eq, salsa::SalsaValue)]
pub struct DirectSupertypes<'db> {
    /// The superclass, an implicit one included.
    pub superclass: Option<TypeId<'db>>,
    /// The interfaces, in declaration order.
    pub interfaces: Arc<[TypeId<'db>]>,
    /// Whether every supertype the declaration writes resolved. An implicit
    /// supertype never stands in for a written one that didn't.
    pub complete: bool,
}

impl<'db> DirectSupertypes<'db> {
    /// The superclass, then the interfaces.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = TypeId<'db>> + '_ {
        self.superclass
            .into_iter()
            .chain(self.interfaces.iter().copied())
    }
}

/// The answers of `vlie-resolve`, which it submits with
/// `inventory::submit!`.
pub struct DeclarationResolver {
    /// The class `ty` names where it is written, `None` for a type variable
    /// and for a name nothing or more than one class binds.
    pub class_named:
        for<'db> fn(&'db dyn Db, scope: TypeScope<'_, 'db>, ty: &TypeRef) -> Option<TypeId<'db>>,
    /// The direct supertypes of a class, as a view reads them.
    pub supertypes:
        for<'db> fn(&'db dyn Db, ClassViewKey<'db>, TypeId<'db>) -> DirectSupertypes<'db>,
    /// The member type of a name a class declares or inherits, as a view reads it.
    pub nested_type:
        for<'db> fn(&'db dyn Db, ClassViewKey<'db>, TypeId<'db>, &str) -> NestedLookup<'db>,
}

inventory::collect!(DeclarationResolver);

fn resolver() -> Option<&'static DeclarationResolver> {
    inventory::iter::<DeclarationResolver>.into_iter().next()
}

/// The class `ty` names in its declaration scope.
pub(crate) fn class_named<'db>(
    db: &'db dyn Db,
    scope: TypeScope<'_, 'db>,
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    if scope.shadows_head(ty) {
        return None;
    }
    (resolver()?.class_named)(db, scope, ty)
}

/// The direct supertypes of `class` as `view` reads them.
pub(crate) fn supertypes_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
) -> DirectSupertypes<'db> {
    resolver().map_or_else(DirectSupertypes::default, |resolver| {
        (resolver.supertypes)(db, view, class)
    })
}

/// The member type `name` that `class` declares or inherits, as `view` reads
/// it.
pub(crate) fn nested_type_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    match resolver() {
        Some(resolver) => (resolver.nested_type)(db, view, class, name).type_id(),
        None => declared_nested_type_id_in(db, view, class, name),
    }
}
