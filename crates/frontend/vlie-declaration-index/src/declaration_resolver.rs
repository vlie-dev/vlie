// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The port through which this crate reads what `vlie-name-resolution` answers: the
//! class a written type names and a class's supertypes.
//!
//! Each answer follows the declaring file's imports, which only
//! `vlie-name-resolution` resolves. The JVM projection, typealias expansion and the
//! bounds of a source declaration need the answers, and they sit below that
//! crate because every declaration read goes through them. `vlie-name-resolution`
//! submits its queries at link time, and a binary without it resolves no
//! written name.

use std::sync::Arc;

use vlie_salsa::{Db, FileId, SourceFile, TypeId};

use crate::decl_queries::ClassViewKey;
use vlie_declaration_types::ItemLoc;
use vlie_item_tree::item_tree::{ItemTree, TypeRef};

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
        if decl.kind(db) == vlie_declaration_types::DeclKind::Error || decl.is_inner_class(db) {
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

/// A simple name in one Java class's body, before falling through to an
/// enclosing class or the compilation unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JavaScopeHead<'db> {
    /// A declared or inherited member classifier.
    Class(TypeId<'db>),
    /// A type parameter by index in this class.
    Parameter(usize),
    /// Several inherited classifiers bind the name.
    Ambiguous,
}

/// Java body scope lookup with the evolving declarations of a merge.
pub type UnaugmentedJavaScopeHead = for<'db> fn(
    &'db dyn Db,
    ClassViewKey<'db>,
    TypeId<'db>,
    Option<TypeId<'db>>,
    &[vlie_item_tree::TypeParam],
    &str,
) -> Option<JavaScopeHead<'db>>;

/// The answers of `vlie-declaration-resolution`, which it submits with
/// `inventory::submit!`.
pub struct DeclarationResolver {
    /// The class `ty` names where it is written, `None` for a type variable
    /// and for a name nothing or more than one class binds.
    pub class_named:
        for<'db> fn(&'db dyn Db, scope: TypeScope<'_, 'db>, ty: &TypeRef) -> Option<TypeId<'db>>,
    /// Resolves the name in source before plugins augment any declarations.
    pub unaugmented_class_named:
        for<'db> fn(&'db dyn Db, TypeScope<'_, 'db>, &TypeRef) -> Option<TypeId<'db>>,
    /// Member class lookup before extension evaluation.
    pub unaugmented_nested_class_named:
        for<'db> fn(&'db dyn Db, ClassViewKey<'db>, TypeId<'db>, &str) -> Option<TypeId<'db>>,
    /// Java body scope lookup with the evolving declarations of a merge.
    pub unaugmented_java_scope_head: UnaugmentedJavaScopeHead,
    /// The direct supertypes of a class, as a view reads them.
    pub supertypes:
        for<'db> fn(&'db dyn Db, ClassViewKey<'db>, TypeId<'db>) -> DirectSupertypes<'db>,
}

inventory::collect!(DeclarationResolver);

fn resolver() -> Option<&'static DeclarationResolver> {
    static RESOLVER: std::sync::OnceLock<Option<&'static DeclarationResolver>> =
        std::sync::OnceLock::new();
    *RESOLVER.get_or_init(|| inventory::iter::<DeclarationResolver>.into_iter().next())
}

/// The class `ty` names in its declaration scope.
pub fn class_named<'db>(
    db: &'db dyn Db,
    scope: TypeScope<'_, 'db>,
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    if scope.shadows_head(ty) {
        return None;
    }
    (resolver()?.class_named)(db, scope, ty)
}

/// The class named by a written type in source before extension output.
pub fn unaugmented_class_named<'db>(
    db: &'db dyn Db,
    scope: TypeScope<'_, 'db>,
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    if scope.shadows_head(ty) {
        return None;
    }
    (resolver()?.unaugmented_class_named)(db, scope, ty)
}

/// A member class declared or inherited by `owner` before augmentation.
pub fn unaugmented_nested_class_named<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    (resolver()?.unaugmented_nested_class_named)(db, view.unaugmented(), owner, name)
}

/// The Java body-scope answer for a class being merged. Its current member
/// classifier and parameter declarations are supplied by the merge; inherited
/// member types are read before any extension evaluation.
pub fn unaugmented_java_scope_head<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    declared: Option<TypeId<'db>>,
    parameters: &[vlie_item_tree::TypeParam],
    name: &str,
) -> Option<JavaScopeHead<'db>> {
    match resolver() {
        Some(resolver) => (resolver.unaugmented_java_scope_head)(
            db,
            view.unaugmented(),
            owner,
            declared,
            parameters,
            name,
        ),
        // The merge's own declarations are available even in a program
        // without the hierarchy resolver.
        None => declared.map(JavaScopeHead::Class).or_else(|| {
            parameters
                .iter()
                .position(|parameter| parameter.name.as_str() == name)
                .map(JavaScopeHead::Parameter)
        }),
    }
}

/// The direct supertypes of `class` as `view` reads them.
pub fn supertypes_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
) -> DirectSupertypes<'db> {
    resolver().map_or_else(DirectSupertypes::default, |resolver| {
        (resolver.supertypes)(db, view, class)
    })
}

pub use vlie_declaration_types::TypeAliasLoc;

/// The Kotlin declaration a JVM-projected member comes from: the member at
/// `member_index` of the class at `loc`, or the top-level item at
/// `loc.top_level` when `member_index` is `None`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KotlinDecl {
    /// The Kotlin class holding it, or the top-level item itself.
    pub loc: ItemLoc,
    /// Its index among the class's members, `None` for a top-level item.
    pub member_index: Option<u32>,
}

/// Port through which `vlie-declaration-index` calls into `vlie-declarations-kotlin` (JVM
/// projection and declaration-scope typealias expansion) without a crate cycle.
pub struct KotlinDefPort {
    /// The JVM-projected item tree for `file`.
    pub jvm_projection_tree: fn(&dyn Db, SourceFile) -> &Arc<ItemTree>,
    /// The underlying Kotlin declaration for a projected member slot.
    pub jvm_projection_kotlin_decl: fn(&dyn Db, SourceFile, &ItemLoc, u32) -> KotlinDecl,
    /// Expands `ty` when it names a Kotlin typealias in `scope`.
    pub expand_alias_in: for<'db> fn(&'db dyn Db, TypeScope<'_, 'db>, &TypeRef) -> Option<TypeRef>,
}

inventory::collect!(KotlinDefPort);

fn kotlin_def_port() -> Option<&'static KotlinDefPort> {
    static PORT: std::sync::OnceLock<Option<&'static KotlinDefPort>> = std::sync::OnceLock::new();
    *PORT.get_or_init(|| inventory::iter::<KotlinDefPort>.into_iter().next())
}

/// Port through which `vlie-declaration-index` and `vlie-declarations-kotlin` read
/// extension-augmented source declarations from `vlie-extension-declarations` without a crate
/// cycle.
pub struct SourceDeclarationsPort {
    /// Returns the effective declarations item tree for `file`.
    pub source_declarations: fn(&dyn Db, SourceFile) -> &Arc<ItemTree>,
}

inventory::collect!(SourceDeclarationsPort);

fn source_declarations_port() -> Option<&'static SourceDeclarationsPort> {
    static PORT: std::sync::OnceLock<Option<&'static SourceDeclarationsPort>> =
        std::sync::OnceLock::new();
    *PORT.get_or_init(|| inventory::iter::<SourceDeclarationsPort>.into_iter().next())
}

/// The item tree holding `file`'s declarations as every reader of a source
/// class takes them: supplied by `vlie-extension-declarations` when linked, or normalized
/// Java / raw item tree otherwise.
pub fn source_declarations(db: &dyn Db, file: SourceFile) -> &Arc<ItemTree> {
    if let Some(port) = source_declarations_port() {
        return (port.source_declarations)(db, file);
    }
    if file.language(db) == vlie_salsa::Language::Java {
        crate::source_nullability::normalized_java_declarations(db, file)
    } else {
        vlie_item_tree::queries::item_tree(db, file)
    }
}

/// The JVM-projected item tree for `file`, falling back to
/// [`source_declarations`] when `vlie-declarations-kotlin` is not linked.
pub(crate) fn jvm_projection_tree(db: &dyn Db, file: SourceFile) -> &Arc<ItemTree> {
    match kotlin_def_port() {
        Some(port) => (port.jvm_projection_tree)(db, file),
        None => source_declarations(db, file),
    }
}

/// The Kotlin declaration backing a JVM-projected member slot, falling back to
/// the identity slot when `vlie-declarations-kotlin` is not linked.
pub(crate) fn jvm_projection_kotlin_decl(
    db: &dyn Db,
    file: SourceFile,
    class: &ItemLoc,
    member_index: u32,
) -> KotlinDecl {
    match kotlin_def_port() {
        Some(port) => (port.jvm_projection_kotlin_decl)(db, file, class, member_index),
        None => KotlinDecl {
            loc: class.clone(),
            member_index: Some(member_index),
        },
    }
}

/// Expands `ty` when it names a Kotlin typealias in `scope`, returning `None`
/// when `vlie-declarations-kotlin` is not linked.
pub(crate) fn expand_alias_in_port<'db>(
    db: &'db dyn Db,
    scope: TypeScope<'_, 'db>,
    ty: &TypeRef,
) -> Option<TypeRef> {
    (kotlin_def_port()?.expand_alias_in)(db, scope, ty)
}
