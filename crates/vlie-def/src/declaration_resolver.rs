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

/// Where a type is written: a file, and the classes around the type there,
/// innermost first.
#[derive(Copy, Clone, Debug)]
pub struct TypeScope<'a, 'db> {
    /// The file whose imports bind the names no enclosing class does.
    pub file: FileId,
    /// The classes whose member types and type parameters are in scope.
    pub enclosing: &'a [TypeId<'db>],
    /// The class whose header contains the type, when resolving a header.
    pub header: Option<TypeId<'db>>,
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
    /// The member type of a name a class declares or inherits, as a view
    /// reads it.
    pub nested_type:
        for<'db> fn(&'db dyn Db, ClassViewKey<'db>, TypeId<'db>, &str) -> NestedLookup<'db>,
}

inventory::collect!(DeclarationResolver);

fn resolver() -> Option<&'static DeclarationResolver> {
    inventory::iter::<DeclarationResolver>.into_iter().next()
}

/// The class `ty` names in `file` inside the `enclosing` classes, innermost
/// first.
pub(crate) fn class_named<'db>(
    db: &'db dyn Db,
    file: FileId,
    enclosing: &[TypeId<'db>],
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    class_named_in_scope(
        db,
        TypeScope {
            file,
            enclosing,
            header: None,
        },
        ty,
    )
}

/// Resolve a written type in its lexical declaration scope.
pub(crate) fn class_named_in_scope<'db>(
    db: &'db dyn Db,
    scope: TypeScope<'_, 'db>,
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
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
