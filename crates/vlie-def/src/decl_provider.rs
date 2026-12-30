// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The declaration of a type: [`TypeDecl`] over the closed [`TypeDeclKind`],
//! one kind for each place a declaration comes from, a source item tree or a
//! class file stub, each answering the [`DeclProvider`] questions. Consumed by
//! name resolution and type inference.

mod kotlin_api;
mod kotlin_builtins;
mod kotlin_builtins_members;
mod kotlin_types;
mod schema;
pub use kotlin_api::{
    KotlinApiAvailability, KotlinApiUseSite, SinceKotlinVersion, script_property_api_availability,
    source_api_availability, source_property_api_availability, top_level_fn_api_availability,
    type_alias_api_availability,
};
pub(crate) use kotlin_api::{class_gives_way, type_alias_gives_way};
pub use kotlin_types::declared as kotlin_metadata_type_ref;
pub use kotlin_types::{KotlinDeclaration, KotlinMemberDeclaration};
pub use schema::SchemaDecl;

pub use kotlin_builtins::{
    KotlinBuiltinDecl, is_kotlin_builtin, kotlin_builtin_names, kotlin_builtin_type_id,
    kotlin_builtin_type_id_from, kotlin_builtin_type_id_in_view,
};
pub(crate) use kotlin_builtins::{builtin_of, is_kotlin_builtin_named, kotlin_builtin_entries};
pub(crate) use kotlin_types::declared as declared_kotlin_type;

use std::fmt::Debug;
use std::sync::Arc;

use smol_str::SmolStr;
use vlie_common::FileId;
use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};

use crate::declaration_resolver::{DirectSupertypes, TypeParameterScope, TypeScope, class_named};
use crate::item_tree::{
    Annotation, ClassItem, ClassKind, FileHeader, Item, ItemTree, Modifiers, Name, TypeRef,
    Visibility,
};

/// Synthetic `member_index` for Kotlin's `val entries: kotlin.enums.EnumEntries<E>`
/// property exposed on Java source and bytecode enums in Kotlin lookup views.
pub const SYNTHETIC_ENUM_ENTRIES_INDEX: u32 = u32::MAX - 1;

fn synthetic_enum_entries_decl() -> MemberDecl {
    MemberDecl {
        name: Name::new("entries"),
        kind: MemberDeclKind::Property {
            type_index: 0,
            is_var: false,
            has_custom_getter: false,
            has_custom_setter: false,
            has_delegate: false,
            receiver_type_index: None,
        },
        visibility: Visibility::Public,
        modifiers: Modifiers::STATIC | Modifiers::SYNTHETIC,
        annotations: Box::new([]),
        member_index: SYNTHETIC_ENUM_ENTRIES_INDEX,
        source_location: None,
        setter_visibility: None,
    }
}

fn synthetic_enum_entries_type_ref(owner: &FqName) -> TypeRef {
    let mut owner_qual: Vec<Name> = if owner.package.is_empty() {
        Vec::new()
    } else {
        owner.package.split('.').map(Name::new).collect()
    };
    let (owner_name, outer) = owner
        .class_path
        .split_last()
        .map_or((Name::new("Error"), &[][..]), |(n, o)| {
            (Name::new(n.as_str()), o)
        });
    owner_qual.extend(outer.iter().map(|s| Name::new(s.as_str())));
    let owner_ty = TypeRef::Named {
        qualifier: owner_qual.into_boxed_slice(),
        name: owner_name,
        type_args: Box::new([]),
        qualifier_args: Box::new([]),
        nullable: crate::item_tree::Nullability::NotNull,
    };
    TypeRef::Named {
        qualifier: Box::new([Name::new("kotlin"), Name::new("enums")]),
        name: Name::new("EnumEntries"),
        type_args: Box::new([owner_ty]),
        qualifier_args: Box::new([]),
        nullable: crate::item_tree::Nullability::NotNull,
    }
}

/// Ordered as the file nests its classes: a class before its nested classes,
/// and siblings in source order, so a table keyed by location can be
/// searched in halves.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemLoc {
    pub top_level: u32,
    pub nesting: Box<[u32]>,
}

impl ItemLoc {
    pub fn top_level(index: u32) -> Self {
        Self {
            top_level: index,
            nesting: Box::new([]),
        }
    }

    pub fn nested(self, index: u32) -> Self {
        let mut nesting = self.nesting.to_vec();
        nesting.push(index);
        Self {
            top_level: self.top_level,
            nesting: nesting.into_boxed_slice(),
        }
    }
}

/// Where a source declaration is: its file and the id of its declaration
/// node, which [`crate::declaration_node`] resolves against the file's tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceLocation {
    /// The file that declares it.
    pub file: FileId,
    /// The declaration node's id in the file.
    pub ast_id: crate::FileAstId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeParamDecl {
    pub name: Name,
    /// Upper bounds (`extends`/`:` clause), unresolved.
    pub bounds: Box<[TypeRef]>,
    pub variance: crate::Variance,
    /// Kotlin `reified` (only valid on `inline fun` type parameters).
    pub is_reified: bool,
    /// Kotlin `@kotlin.internal.OnlyInputTypes` type-parameter annotation.
    pub is_only_input_types: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParamDecl {
    pub name: Name,
    pub type_index: u32,
    pub has_default: bool,
    pub is_vararg: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberDecl {
    pub name: Name,
    pub kind: MemberDeclKind,
    pub visibility: Visibility,
    pub modifiers: Modifiers,
    pub annotations: Box<[crate::Annotation]>,
    pub member_index: u32,
    pub source_location: Option<SourceLocation>,
    /// For a property member: the `set` accessor's explicit visibility
    /// (`private set` / `protected set` / `internal set`), or `None` when the
    /// setter has no explicit visibility modifier. Always `None` for non-property
    /// members.
    pub setter_visibility: Option<Visibility>,
}

impl MemberDecl {
    /// [`MemberItem::is_static_value`](crate::MemberItem::is_static_value)
    /// for a member a declaration provides.
    pub fn is_static_value(&self) -> bool {
        match self.kind {
            MemberDeclKind::Field { .. } => self.modifiers.contains(Modifiers::STATIC),
            MemberDeclKind::EnumConstant { .. } => true,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MemberDeclKind {
    Method {
        params: Box<[ParamDecl]>,
        return_type_index: u32,
        receiver_type_index: Option<u32>,
        is_default: bool,
    },
    Field {
        type_index: u32,
        is_const: bool,
    },
    Property {
        type_index: u32,
        /// A `var`, which callers can assign, as its source or its class
        /// file's metadata says.
        is_var: bool,
        /// Getter with a body of its own.
        has_custom_getter: bool,
        /// Setter with a body of its own.
        has_custom_setter: bool,
        has_delegate: bool,
        receiver_type_index: Option<u32>,
    },
    Constructor {
        params: Box<[ParamDecl]>,
        is_primary: bool,
    },
    EnumConstant {
        ordinal: u32,
        class_type_index: Option<u32>,
    },
}

/// The proof that [`DeclProvider::build_members`] is called by
/// [`TypeDecl`]'s member cache: no other crate can make one, so no caller
/// builds the members a second time around the cache.
#[derive(Copy, Clone, Debug)]
pub struct BuildMembersToken(());

/// What every kind of declaration answers about itself. [`TypeDecl`]
/// dispatches to it through the closed [`TypeDeclKind`], so no declaration
/// is a trait object and each kind compares by its contents.
pub trait DeclProvider: Send + Sync + Debug + 'static {
    fn fqn(&self, db: &dyn Db) -> FqName;
    /// Returns a view of this declaration scoped to `compilation` when its
    /// internal type resolution (e.g. bytecode supertypes) depends on the
    /// viewing compilation.
    fn with_compilation(&self, _compilation: crate::CompilationView) -> Option<TypeDeclKind> {
        None
    }
    /// Whether any type referenced by this class-file declaration's supertypes,
    /// type-parameter bounds, or permitted subclasses shares a
    /// `(package, outer_name)` with a workspace source type in `index`.
    fn references_workspace_type(&self, _index: &crate::TypeIndex<'_>) -> bool {
        false
    }
    fn kind(&self, _db: &dyn Db) -> DeclKind;
    fn visibility(&self, _db: &dyn Db) -> Visibility;
    fn modifiers(&self, _db: &dyn Db) -> Modifiers;
    fn type_params(&self, _db: &dyn Db) -> Arc<[TypeParamDecl]>;
    /// Resolved upper-bound type IDs of the type parameter at `index`.
    ///
    /// Empty when the parameter is at an out-of-range index, has no declared
    /// bound, or its bound cannot be resolved to a nominal type (e.g. a bound
    /// that is itself another type parameter). Type arguments on a bound are
    /// dropped — the raw bound base is returned — so a generic bound like
    /// `Comparable<T>` resolves to raw `Comparable`. Providers that carry no
    /// bound information return empty via the default.
    fn type_param_bounds<'db>(&self, _db: &'db dyn Db, _index: usize) -> Arc<[TypeId<'db>]> {
        Arc::from([])
    }
    /// The indices — within this declaration's own type-parameter list — of the
    /// bounds of the type parameter at `index` that name *another* type
    /// parameter of the same declaration (a Java `<T, U extends T>` or Kotlin
    /// `<T, U> where U : T`). These are transitive bounds: `U <: T`, so `U`
    /// inherits `T`'s bounds. Empty by default and whenever no bound names a
    /// sibling parameter.
    fn type_param_bound_vars(&self, _db: &dyn Db, _index: usize) -> Arc<[u16]> {
        Arc::from([])
    }
    /// The superclass reference as the declaration writes it, `None` when it
    /// writes none. A Kotlin clause list doesn't say which entry is the
    /// class, so its first entry stands here. An implicit superclass isn't
    /// written. The class a reference names is
    /// [`crate::DeclarationResolver`]'s to find, through the declaring file's
    /// imports; one a class file writes is named by its binary name, which
    /// [`TypeDecl::binary_supertypes`] reads.
    fn superclass(&self) -> Option<TypeRef> {
        None
    }
    /// The other supertype references as the declaration writes them, in
    /// declaration order.
    fn interfaces(&self) -> Box<[TypeRef]> {
        Box::default()
    }
    fn build_members(&self, db: &dyn Db, token: BuildMembersToken) -> Arc<[MemberDecl]>;
    fn nested_types(&self, _db: &dyn Db) -> Arc<[u32]>;
    /// Whether this is an inner class (JLS 8.1.3): a member class that is
    /// neither declared nor implicitly `static`, so each instance has an
    /// enclosing instance of the class it is a member of. `false` for every
    /// other declaration, by default.
    fn is_inner_class(&self, _db: &dyn Db) -> bool {
        false
    }
    /// Whether this is an anonymous class a class file declares, which a
    /// supertype clause can name only by its binary name. A source anonymous
    /// class has no name to resolve, so a source declaration keeps the
    /// default `false`.
    fn is_anonymous_class(&self, _db: &dyn Db) -> bool {
        false
    }
    /// Whether the JDK marks this class value-based
    /// (`@jdk.internal.ValueBased`), which only a class file can say.
    fn is_value_based(&self, _db: &dyn Db) -> bool {
        false
    }
    /// The annotations written on the type parameter at `index` of a source
    /// declaration, as names its declaring scope resolves. Empty for a
    /// class file, which answers through
    /// [`Self::type_param_requires_identity`].
    fn type_param_annotations(&self, _db: &dyn Db, _index: usize) -> Box<[crate::Annotation]> {
        Box::new([])
    }
    /// Whether a class file marks the type parameter at `index`
    /// `@jdk.internal.RequiresIdentity`. A source declaration answers
    /// through [`Self::type_param_annotations`], so it keeps the default.
    fn type_param_requires_identity(&self, _db: &dyn Db, _index: usize) -> bool {
        false
    }
    /// Whether a class file marks the parameter `param` of the method or
    /// constructor at `member_index` `@jdk.internal.RequiresIdentity`. A
    /// source member's parameter annotations are names its file's scope
    /// resolves, so it keeps the default.
    fn member_param_requires_identity(
        &self,
        _db: &dyn Db,
        _member_index: u32,
        _param: usize,
    ) -> bool {
        false
    }
    /// The smallest compact profile that holds this class, as `ct.sym`'s
    /// release 8 data marks it (`1` to `3`, `4` for the full platform),
    /// which only a class file can say.
    fn profile(&self, _db: &dyn Db) -> Option<u8> {
        None
    }
    /// Whether a class file marks this annotation interface
    /// `@java.lang.annotation.Documented`. A source declaration answers
    /// through its annotations, which name resolution reads, so it keeps the
    /// default.
    fn is_documented(&self, _db: &dyn Db) -> bool {
        false
    }
    /// The `ElementType` names a class file's `@Target` lists for this
    /// annotation interface, or `None` when the class file carries no
    /// `@Target`. A source declaration keeps the default, and its `@Target`
    /// is read from its tree.
    fn class_file_targets(&self, _db: &dyn Db) -> Option<Vec<SmolStr>> {
        None
    }
    /// The dotted names of the annotations a class file puts on the class. A
    /// source declaration keeps the default, and its annotations are read
    /// from [`Self::annotations`].
    fn class_file_annotations(&self, _db: &dyn Db) -> &[SmolStr] {
        &[]
    }
    /// Whether the declaration is deprecated, and for removal (JLS 9.6.4.6),
    /// as its `@Deprecated` annotation or its class file says.
    fn deprecation(&self, _db: &dyn Db) -> vlie_stubs::Deprecation {
        vlie_stubs::Deprecation::None
    }
    /// Kotlin API-version availability of this declaration (`@SinceKotlin`
    /// without `@WasExperimental`, or a hidden `API_VERSION` metadata
    /// requirement). Always available for Java declarations.
    fn kotlin_api_availability(&self, _db: &dyn Db) -> KotlinApiAvailability {
        KotlinApiAvailability::ALWAYS
    }
    /// Kotlin API-version availability of the member at `member_index`.
    fn member_kotlin_api_availability(
        &self,
        _db: &dyn Db,
        _member_index: u32,
    ) -> KotlinApiAvailability {
        KotlinApiAvailability::ALWAYS
    }
    /// Whether a source class's doc comment before its first token carries
    /// the `@deprecated` tag, which javac's parser reads as its deprecation
    /// before it enters any class, so javac knows it while it checks the
    /// imports of the class's own compilation.
    fn deprecated_by_doc(&self, _db: &dyn Db) -> bool {
        false
    }
    /// Whether the member at `member_index` is deprecated, and for removal.
    fn member_deprecation(&self, _db: &dyn Db, _member_index: u32) -> vlie_stubs::Deprecation {
        vlie_stubs::Deprecation::None
    }
    /// Whether the class file marks the method or constructor at
    /// `member_index` `@java.lang.SafeVarargs` (JLS 9.6.4.7). A source
    /// member's annotations are names its file's scope resolves, so they're
    /// read from [`MemberDecl::annotations`] instead.
    fn member_safe_varargs(&self, _db: &dyn Db, _member_index: u32) -> bool {
        false
    }
    /// Whether a Java invocation supplies this method's signature (JLS 15.12.3).
    fn member_polymorphic_signature(&self, _db: &dyn Db, _member_index: u32) -> bool {
        false
    }
    /// Whether the JDK marks the declaration a preview API, as only its class
    /// file can say.
    fn preview_api(&self, _db: &dyn Db) -> vlie_stubs::PreviewApi {
        vlie_stubs::PreviewApi::None
    }
    /// Why javac rejects this declaration's class file as a bad class file
    /// in a compilation at `versions` (see
    /// [`vlie_stubs::ClassStub::rejected_at`]); `None` for a source
    /// declaration and a class file javac reads.
    fn rejected_at(
        &self,
        _db: &dyn Db,
        _versions: &vlie_common::TargetVersions,
    ) -> Option<SmolStr> {
        None
    }
    /// What javac's `ClassReader` notes while it reads the class file;
    /// `None` for a source declaration.
    fn read_notes(&self, _db: &dyn Db) -> Option<vlie_stubs::ReadNotes> {
        None
    }
    /// Whether the member at `member_index` is a preview API.
    fn member_preview_api(&self, _db: &dyn Db, _member_index: u32) -> vlie_stubs::PreviewApi {
        vlie_stubs::PreviewApi::None
    }
    /// Whether the method at `member_index` is one the JDK marks restricted,
    /// as only its class file can say.
    fn member_restricted(&self, _db: &dyn Db, _member_index: u32) -> bool {
        false
    }
    /// The simple name of the companion object this declaration declares, if
    /// any — `Companion` unless `companion object <Name>` said otherwise. The
    /// companion is an ordinary nested type under that name, so consumers
    /// reach its members through
    /// [`companion_type_id`](crate::companion_type_id). Declarations that
    /// cannot carry a companion (Java, type parameters, builtins) return
    /// `None` via the default.
    fn companion_object_name(&self, _db: &dyn Db) -> Option<Name> {
        None
    }
    /// What this declaration proves about its companion object.
    ///
    /// Only a declaration that carries complete Kotlin class facts answers
    /// [`CompanionFact::Absent`]; one that cannot say (a class file without
    /// Kotlin metadata, an unresolved or synthetic type) is
    /// [`CompanionFact::Unknown`], so a missing companion is never inferred
    /// from missing information. The default derives the fact from
    /// [`companion_object_name`](Self::companion_object_name).
    fn companion_fact(&self, db: &dyn Db) -> CompanionFact {
        match self.companion_object_name(db) {
            Some(name) => CompanionFact::Declared(name),
            None => CompanionFact::Unknown,
        }
    }
    /// Whether this declaration is a Kotlin **file facade** — a synthetic
    /// class (`FooKt`) holding a source file's top-level functions and
    /// properties, which Kotlin source never names. Only such a class may
    /// answer a package-scoped top-level-declaration lookup; see
    /// [`classpath_package_member`](crate::classpath_package_member).
    fn is_kotlin_file_facade(&self, _db: &dyn Db) -> bool {
        false
    }

    /// Whether this declaration is a Kotlin **multifile class facade**
    /// (`@Metadata(k = 4)`). A multifile facade forwards JVM static calls to
    /// its `@Metadata(k = 5)` part classes and carries no Kotlin package
    /// metadata of its own, so Kotlin package-level lookups read its parts
    /// instead.
    fn is_kotlin_multifile_facade(&self, _db: &dyn Db) -> bool {
        false
    }

    /// Whether a classpath class was compiled from Kotlin, which its
    /// `@Metadata` says. Kotlin reads a Java getter as a property, and never
    /// a Kotlin one.
    fn is_kotlin_class(&self, _db: &dyn Db) -> bool {
        false
    }
    /// The classes and interfaces a sealed class file permits, from its
    /// `PermittedSubclasses` attribute, or `None` when the declaration isn't a
    /// sealed class file. A source declaration answers from its `permits`
    /// clause through `vlie_resolve::permitted_subtypes`, so it keeps the
    /// default.
    fn permitted_subtypes<'db>(&self, _db: &'db dyn Db) -> Option<Arc<[TypeId<'db>]>> {
        None
    }
    /// A class-file record's component types from its `Record` attribute,
    /// in declaration order, or `None` when the declaration isn't a
    /// class-file record. A source record answers from its item tree, so it
    /// keeps the default.
    fn record_component_type_refs(&self, _db: &dyn Db) -> Option<Box<[TypeRef]>> {
        None
    }
    fn underlying_type(&self, _db: &dyn Db) -> Option<u32>;
    fn annotations(&self, _db: &dyn Db) -> Arc<[crate::Annotation]>;
    fn source_location(&self, _db: &dyn Db) -> Option<SourceLocation>;
    fn origin(&self) -> DeclOrigin;
    /// The copy of a library class this declaration was read from, its
    /// archive's classpath position and its path there (ADR-0571); `None`
    /// for any declaration not read from a class file.
    fn class_copy(&self) -> Option<vlie_stubs::ClassLocation> {
        None
    }
    /// The real resolved type of the member at `member_index`, when available
    /// without the `type_index` indirection ordinary source/index-based lookup
    /// uses. `None` by default; only a provider that can answer this directly
    /// (e.g. from parsed bytecode signature data) overrides it.
    fn member_type_ref(&self, db: &dyn Db, member_index: u32) -> Option<TypeRef> {
        if member_index == SYNTHETIC_ENUM_ENTRIES_INDEX && self.kind(db) == DeclKind::Enum {
            return Some(synthetic_enum_entries_type_ref(&self.fqn(db)));
        }
        None
    }
    /// The member at `member_index`'s own declared parameter types,
    /// unconditionally (unlike [`Self::member_generic_signature`], which is
    /// `None` whenever the method itself declares no type parameters of its
    /// own — the overwhelming majority of methods, including every generic
    /// *class*'s ordinary instance methods like `Stream<T>.filter(Predicate<?
    /// super T>)`). Needed to propagate an expected functional-interface
    /// type into a lambda argument of a call on a bytecode receiver, which
    /// otherwise has no parameter-type information to push at all. Empty by
    /// default; only a provider that can answer this directly (e.g. from
    /// parsed bytecode signature data) overrides it.
    fn member_param_type_refs(&self, _db: &dyn Db, _member_index: u32) -> Box<[TypeRef]> {
        Box::new([])
    }

    /// Java bytecode nullability and mutability annotation provenance for the
    /// member at `member_index`, for Java class files without Kotlin metadata.
    fn java_member_nullability_info(
        &self,
        _db: &dyn Db,
        _member_index: u32,
    ) -> Option<JavaMemberNullabilityInfo> {
        None
    }

    /// Names aligned with bytecode parameter types, when the library records them.
    fn member_param_names(&self, _member_index: u32) -> &[Option<SmolStr>] {
        &[]
    }
    /// The declared parameter *count* of the method at `member_index`, when
    /// answerable cheaply without resolving each parameter's type, for a
    /// caller that only needs the arity (e.g. matching a method reference's
    /// own concrete arity against a candidate functional interface's single
    /// abstract method). A Kotlin file facade counts an extension's
    /// receiver, the first parameter Java passes. `None` by default; every
    /// provider that can answer directly overrides it.
    fn member_param_count(&self, _db: &dyn Db, _member_index: u32) -> Option<usize> {
        None
    }
    /// Whether the method at `member_index` declares type parameters of its
    /// own (`<T> T get()`), which a member's [`MemberDeclKind`] doesn't
    /// carry. `false` by default, and for a provider that can't say.
    fn member_declares_type_params(&self, _db: &dyn Db, _member_index: u32) -> bool {
        false
    }
    /// The declared thrown types of the method or constructor at
    /// `member_index`, read from a class file's `Exceptions` attribute or
    /// method `Signature`, a type variable as [`TypeRef::TypeVariable`],
    /// whose value the call site infers. `None` when the provider can't say.
    /// A source declaration answers through the item tree, so it keeps the
    /// default.
    fn member_throws(&self, _db: &dyn Db, _member_index: u32) -> Option<Box<[TypeRef]>> {
        None
    }
    /// The constant value of the field at `member_index`, from a class file's
    /// `ConstantValue` attribute, when the field is a constant variable. A
    /// source field answers through the constant evaluator over its
    /// initializer, so it keeps the default.
    fn member_constant(
        &self,
        _db: &dyn Db,
        _member_index: u32,
    ) -> Option<vlie_types::constant::Constant> {
        None
    }
    /// Whether the member at `member_index` is a genuine Kotlin-originated
    /// property (as opposed to a plain Java field or synthetic member).
    /// `false` by default.
    fn member_is_kotlin_property(&self, _db: &dyn Db, _member_index: u32) -> bool {
        false
    }
    /// Whether the member at `member_index` is a Kotlin JVM property part
    /// (getter, setter, backing field, delegate, or synthetic annotations
    /// holder) or a compiler-synthesized Kotlin function, from `@Metadata`.
    /// Real Kotlin `fun getX()` declarations return `false`.
    fn member_is_kotlin_synthetic_or_property_part(
        &self,
        _db: &dyn Db,
        _member_index: u32,
    ) -> bool {
        false
    }
    /// Kotlin `@Metadata` receiver/arity shape `(has_receiver, value_param_count)`
    /// for the member at `member_index`, when decoded from a Kotlin function stub.
    fn member_kotlin_param_shape(&self, _db: &dyn Db, _member_index: u32) -> Option<(bool, usize)> {
        None
    }
    /// Decoded Kotlin `@Metadata` value parameters (0-based, excluding any
    /// extension receiver) for the member at `member_index`.
    fn member_kotlin_value_params(
        &self,
        _db: &dyn Db,
        _member_index: u32,
    ) -> Option<Vec<vlie_stubs::KotlinValueParam>> {
        None
    }
    /// Decoded Kotlin contract effects from `@kotlin.Metadata` for the member
    /// at `member_index`. Empty when the member carries no metadata contract.
    fn member_contract(&self, _db: &dyn Db, _member_index: u32) -> Arc<[crate::ContractEffect]> {
        Arc::from([])
    }
    /// How the 0-based Kotlin value parameter `param_index` of the member at
    /// `member_index` treats a functional argument. `None` when the provider
    /// carries no Kotlin inline metadata.
    fn member_inline_param_kind(
        &self,
        _db: &dyn Db,
        _member_index: u32,
        _param_index: usize,
    ) -> Option<InlineParamKind> {
        None
    }
    /// Whether passing a lambda to the 0-based Kotlin value parameter
    /// `param_index` of the bytecode member at `member_index` allows non-local
    /// `return`/`break`/`continue` (i.e. `inline` and neither `crossinline` nor
    /// `noinline`). `None` when the provider carries no Kotlin inline metadata.
    fn member_param_allows_non_local_return(
        &self,
        db: &dyn Db,
        member_index: u32,
        param_index: usize,
    ) -> Option<bool> {
        self.member_inline_param_kind(db, member_index, param_index)
            .map(|kind| kind == InlineParamKind::Inline)
    }
    /// The method at `member_index`'s own declared type parameters (`<T> T
    /// verify(T mock)`'s `T`, *not* its owning class's), plus its parameter
    /// types, when available directly (e.g. from a parsed bytecode method
    /// `Signature` attribute). `None` by default; only a provider that
    /// tracks per-method generics overrides it. Distinct from
    /// [`Self::member_type_ref`] (the return type alone) since resolving a
    /// generic method call also needs the parameter types to bind each type
    /// parameter from the call's actual argument types.
    fn member_generic_signature(
        &self,
        _db: &dyn Db,
        _member_index: u32,
    ) -> Option<MemberGenericSignature> {
        None
    }

    /// The type arguments this declaration supplies to `supertype` (a value
    /// previously returned by [`Self::superclass`] or an element of
    /// [`Self::interfaces`]) in its own extends/implements clause.
    ///
    /// Needed to correctly substitute an *inherited* generic method's return
    /// type when the subclass supplies concrete or self-referencing type
    /// arguments rather than simply forwarding its own type parameters
    /// unchanged — the common F-bounded builder pattern
    /// (`class Foo$Builder extends Bar$Builder<Foo$Builder, Foo>`, where
    /// `Foo$Builder` itself has *no* type parameters of its own). Empty by
    /// default: callers fall back to the weaker positional assumption
    /// ([`crate` callers use `type_params().len()`-based substitution]) that
    /// this generalizes.
    fn supertype_type_args<'db>(
        &self,
        _db: &'db dyn Db,
        _supertype: TypeId<'db>,
    ) -> Arc<[SupertypeTypeArg<'db>]> {
        Arc::from([])
    }

    /// The type arguments this declaration's clause gives each class
    /// enclosing its inner supertype `supertype`, the nearest class first,
    /// where the clause writes the enclosing type, as a class file's
    /// `Signature` does in `LOut<Ljava/lang/Long;>.A;`. Empty when the
    /// clause writes none; a source clause's qualifier is resolved in the
    /// declaring file's scope instead.
    fn supertype_enclosing_type_args<'db>(
        &self,
        _db: &'db dyn Db,
        _supertype: TypeId<'db>,
    ) -> Arc<[Arc<[SupertypeTypeArg<'db>]>]> {
        Arc::from([])
    }
}

/// A method's own declared type parameters plus its parameter types — see
/// [`DeclProvider::member_generic_signature`].
pub type MemberGenericSignature = (Box<[TypeParamDecl]>, Box<[TypeRef]>);

/// One resolved type argument supplied to a supertype in an extends/implements
/// clause — see [`DeclProvider::supertype_type_args`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SupertypeTypeArg<'db> {
    /// A bare reference to this declaration's own type parameter at this index.
    OwnTypeParam(u16),
    /// A concrete named type, with its own type arguments resolved the same
    /// way (recursively) — `implements Callable<List<StubEvent>>` is
    /// `Concrete(Callable, [Concrete(List, [Concrete(StubEvent, ..)], ..)], ..)`,
    /// not just `Concrete(Callable, ..)` with `List<StubEvent>` discarded. A concrete
    /// argument's own nested arguments can still name this declaration's type
    /// parameter (`class Foo<T> extends Bar<List<T>>`), so nesting can mix
    /// `OwnTypeParam` and `Concrete` arbitrarily deep.
    ///
    /// The third field is the enclosing type an inner class (JLS 8.1.3) is
    /// written with, as a `Concrete` of its own: `Out<Long>` for
    /// `Out<Long>.A`, and `Out` without arguments for a raw `Out.A` and for a
    /// class file's `Out$A`, which a signature writes without its enclosing
    /// type only when that type is raw. It is `None` when the reference names
    /// no enclosing type, because the class isn't inner or the source names
    /// it by its simple name, which takes the enclosing type the clause's
    /// scope gives it.
    Concrete(
        TypeId<'db>,
        Arc<[SupertypeTypeArg<'db>]>,
        Option<Arc<SupertypeTypeArg<'db>>>,
    ),
    /// A type parameter of a class enclosing this declaration (JLS 6.3), as
    /// in `class Sub extends Inner<T>` inside `Outer<T>`: `owner`'s parameter
    /// at `index`, which the subclass's enclosing type supplies.
    EnclosingTypeParam { owner: TypeId<'db>, index: u16 },
    /// An array type, `boolean[]` or `List<T>[]`, held as its element type.
    Array(Arc<SupertypeTypeArg<'db>>),
    /// A primitive type, which a supertype clause writes only as an array's
    /// element.
    Primitive(crate::item_tree::PrimitiveType),
    /// A wildcard with an upper bound, `? extends B`, held as its bound:
    /// `implements Callable<Callable<? extends M>>`.
    Extends(Arc<SupertypeTypeArg<'db>>),
    /// A wildcard with a lower bound, `? super B`, held as its bound.
    Super(Arc<SupertypeTypeArg<'db>>),
    /// An unbounded wildcard, `?`, or a Kotlin star projection.
    Wildcard,
    /// A type the provider couldn't resolve, such as a name no import brings
    /// in, or a shape not modeled here. Unlike [`Self::Wildcard`] it stands
    /// for one unknown type, so a consumer reads it as unknown, not as `?`.
    Unresolved,
    /// A Kotlin function type written as a supertype type argument, such as
    /// `suspend () -> Int` or `suspend Scope.(Int) -> String` in
    /// `abstract class S : Handler<suspend Scope.(Int) -> String>`.
    Function {
        receiver: Option<Arc<SupertypeTypeArg<'db>>>,
        params: Arc<[SupertypeTypeArg<'db>]>,
        ret: Arc<SupertypeTypeArg<'db>>,
        suspend: bool,
    },
    /// A type a Kotlin clause writes, at any depth, which says whether it
    /// holds `null`: `String?` in `: Supplier<String?>`. One outside it is a
    /// Java clause's, whose nullness is unknown.
    Stated {
        nullable: bool,
        ty: Arc<SupertypeTypeArg<'db>>,
    },
}

impl SupertypeTypeArg<'_> {
    /// The argument as a Kotlin clause writes it. A projection has no
    /// nullness of its own, only its bound does.
    fn stated(self, nullable: bool) -> Self {
        match self {
            Self::OwnTypeParam(_) | Self::EnclosingTypeParam { .. } if !nullable => self,
            Self::OwnTypeParam(_)
            | Self::EnclosingTypeParam { .. }
            | Self::Concrete(..)
            | Self::Array(_)
            | Self::Function { .. } => Self::Stated {
                nullable,
                ty: Arc::new(self),
            },
            // The type an alias stands for may be nullable by itself.
            Self::Stated {
                nullable: inner,
                ty,
            } => Self::Stated {
                nullable: nullable || inner,
                ty,
            },
            _ => self,
        }
    }
}

/// What a declaration proves about its companion object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompanionFact {
    /// The declaration has a companion object with this simple name.
    Declared(Name),
    /// The declaration is fully known and has no companion object.
    Absent,
    /// The declaration cannot say, so no absence may be concluded.
    Unknown,
}

/// Java bytecode nullability and mutability annotation provenance for one
/// member of a Java class file (without Kotlin metadata).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JavaMemberNullabilityInfo {
    /// Class-level default nullability annotation FQN (e.g.
    /// `"org.jspecify.annotations.NullMarked"`), if present.
    pub class_default_fqn: Option<SmolStr>,
    /// Class-level parameter default annotation FQN (e.g.
    /// `"javax.annotation.ParametersAreNonnullByDefault"`), if present.
    pub params_default_fqn: Option<SmolStr>,
    /// Return/field type nullability or mutability annotation provenance.
    pub member: Option<vlie_stubs::JavaNullabilityAnnotation>,
    /// Per-parameter nullability or mutability annotation provenance.
    pub params: Vec<Option<vlie_stubs::JavaNullabilityAnnotation>>,
    /// Whether the bytecode return or field type is a JVM primitive or `void`.
    pub return_is_primitive: bool,
    /// Per-parameter flag indicating whether the bytecode parameter is a JVM primitive.
    pub params_are_primitive: Vec<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeclKind {
    Class,
    Interface,
    Enum,
    Record,
    AnnotationDecl,
    Object,
    CompanionObject,
    TypeAlias,
    ValueClass,
    FunInterface,
    Error,
}

impl DeclKind {
    /// An ordinary or functional interface.
    pub fn is_interface_like(self) -> bool {
        matches!(self, Self::Interface | Self::FunInterface)
    }

    /// An ordinary or inline value class.
    pub fn is_class_like(self) -> bool {
        matches!(self, Self::Class | Self::ValueClass)
    }
}

impl From<ClassKind> for DeclKind {
    fn from(kind: ClassKind) -> Self {
        match kind {
            ClassKind::Class => DeclKind::Class,
            ClassKind::Interface => DeclKind::Interface,
            ClassKind::Enum => DeclKind::Enum,
            ClassKind::Record => DeclKind::Record,
            ClassKind::AnnotationDecl => DeclKind::AnnotationDecl,
            ClassKind::Object => DeclKind::Object,
            ClassKind::CompanionObject => DeclKind::CompanionObject,
        }
    }
}

/// The value-member scope selected by the receiver of a member read.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum FieldScope {
    /// Both instance and static members: Java member access and lexical scopes.
    Any,
    /// Instance members only: Kotlin instance and implicit receivers never
    /// expose Java `static` fields or enum constants, so a synthetic property
    /// (`getRed()`), extension, or enclosing enum scope wins instead.
    /// Class-level static Kotlin properties are also excluded.
    InstanceOnly,
    /// The static scope of a Kotlin class name, including
    /// type-qualified static access (`Color.red`, `Color.RED`).
    StaticOnly,
}

impl FieldScope {
    /// Whether a field with these modifiers belongs to this scope.
    pub fn allows_field(self, modifiers: Modifiers) -> bool {
        self.allows_static(modifiers.contains(Modifiers::STATIC))
    }

    /// Whether a property belongs to this scope. Object and companion
    /// properties can have static JVM backing fields while remaining values
    /// of the object in Kotlin.
    pub fn allows_property(self, owner: DeclKind, modifiers: Modifiers) -> bool {
        self.allows_static(
            modifiers.contains(Modifiers::STATIC)
                && !matches!(owner, DeclKind::Object | DeclKind::CompanionObject),
        )
    }

    /// Whether a value member belongs to this scope. Other member namespaces
    /// are left to their own selection rules.
    pub fn allows_member(self, owner: DeclKind, member: &MemberDecl) -> bool {
        match member.kind {
            MemberDeclKind::Field { .. } => self.allows_field(member.modifiers),
            MemberDeclKind::Property { .. } => self.allows_property(owner, member.modifiers),
            MemberDeclKind::EnumConstant { .. } => self.allows_static(true),
            _ => true,
        }
    }

    fn allows_static(self, is_static: bool) -> bool {
        match self {
            Self::Any => true,
            Self::InstanceOnly => !is_static,
            Self::StaticOnly => is_static,
        }
    }
}

/// A class source declares, holding its own class item and the header its
/// file resolves names through, never the rest of the file: an edit to
/// another class of the file leaves it equal, so `type_decl` backdates and
/// what reads this class keeps its memos (ADR-0862).
///
/// The item still carries file positions, its `FileAstId`s and the ranges of
/// its annotation arguments and initializers, so an edit that shifts them,
/// one above it that adds a declaration or changes the text's length,
/// still makes it unequal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceTypeDecl {
    compilation: Option<crate::CompilationView>,
    file: FileId,
    header: Arc<FileHeader>,
    class: Arc<ClassItem>,
    jvm_projection: bool,
    item_loc: ItemLoc,
    fqn: FqName,
    /// The classes lexically enclosing this one, innermost first.
    enclosing: Box<[EnclosingClass]>,
}

/// A class lexically enclosing a source class, as much of it as the inner
/// class's declaration reads.
#[derive(Clone, Debug, PartialEq, Eq)]
struct EnclosingClass {
    fqn: FqName,
    kind: ClassKind,
}

impl SourceTypeDecl {
    fn view<'db>(&self, db: &'db dyn Db) -> crate::ClassViewKey<'db> {
        self.compilation.as_ref().map_or_else(
            || crate::ClassViewKey::of_file(db, self.header.file),
            |comp| crate::ClassViewKey::of_compilation_view(db, comp.clone()),
        )
    }

    fn canonicalize<'db>(&self, db: &'db dyn Db, tid: TypeId<'db>) -> TypeId<'db> {
        let Some(comp) = &self.compilation else {
            return tid;
        };
        crate::canonical_in_view(
            db,
            crate::ClassViewKey::of_compilation_view(db, comp.clone()),
            tid,
        )
    }

    /// The declaration of the class `loc` names in `tree`, or `None` when it
    /// names none.
    fn new(header: Arc<FileHeader>, tree: &ItemTree, loc: ItemLoc) -> Option<Self> {
        let class = navigate_class_item_arc(tree, &loc)?.clone();
        let enclosing = (0..loc.nesting.len())
            .rev()
            .filter_map(|depth| {
                let ancestor = ItemLoc {
                    top_level: loc.top_level,
                    nesting: loc.nesting[..depth].into(),
                };
                Some(EnclosingClass {
                    kind: navigate_class_item(tree, &ancestor)?.kind,
                    fqn: compute_fqn(tree.file, tree, &ancestor),
                })
            })
            .collect();
        Some(Self {
            compilation: None,
            file: tree.file,
            fqn: compute_fqn(tree.file, tree, &loc),
            header,
            class,
            jvm_projection: false,
            item_loc: loc,
            enclosing,
        })
    }

    /// The `TypeId`s of every class lexically enclosing this declaration,
    /// innermost first (this declaration's own immediate parent, then its
    /// parent's parent, ... up to the top-level class). Empty for a
    /// top-level declaration.
    ///
    /// The scope of a name the declaration's own clauses write: a member type
    /// of one of them shadows what the file imports (JLS 6.4.1).
    fn enclosing_type_ids<'db>(&self, db: &'db dyn Db) -> Vec<TypeId<'db>> {
        self.enclosing
            .iter()
            .filter(|outer| !outer.fqn.class_path.is_empty())
            .map(|outer| TypeId::new(db, DeclOrigin::Source(self.file), outer.fqn.clone()))
            .collect()
    }

    /// The lexical header scope of this declaration, excluding its own
    /// classifiers and including only capturable type parameters.
    fn header_scope<'a, 'db>(
        &self,
        db: &'db dyn Db,
        enclosing: &'a [TypeId<'db>],
        own_parameters: &'a [&'a str],
    ) -> TypeScope<'a, 'db> {
        let owner = TypeId::new(db, DeclOrigin::Source(self.file), self.fqn.clone());
        TypeScope::for_header(db, self.file, owner, enclosing, own_parameters)
    }
}

/// [`navigate_class_item`], as the shared item the tree holds.
fn navigate_class_item_arc<'a>(tree: &'a ItemTree, loc: &ItemLoc) -> Option<&'a Arc<ClassItem>> {
    let Item::Class(class) = tree.items.get(loc.top_level as usize)? else {
        return None;
    };
    let mut class = class;
    for &idx in loc.nesting.iter() {
        class = match class.members.get(idx as usize)? {
            crate::item_tree::MemberItem::Nested(c) => c,
            _ => return None,
        };
    }
    Some(class)
}

/// Navigate an [`ItemLoc`] to the [`ClassItem`] it points at.
///
/// `item_loc.top_level` indexes `tree.items`; each entry of `item_loc.nesting`
/// is a **raw index into the parent [`ClassItem::members`] array** naming a
/// [`crate::item_tree::MemberItem::Nested`] child. Any mismatch (out-of-range, or a member that is
/// not a nested type) yields `None`.
pub fn navigate_class_item<'a>(tree: &'a ItemTree, loc: &ItemLoc) -> Option<&'a ClassItem> {
    navigate_class_item_arc(tree, loc).map(|class| &**class)
}

/// Member `member_index` of the class `loc` navigates to, nested classes
/// included. `None` when `loc` names no class or the index is out of range.
pub fn class_member<'a>(
    tree: &'a ItemTree,
    loc: &ItemLoc,
    member_index: u32,
) -> Option<&'a crate::item_tree::MemberItem> {
    navigate_class_item(tree, loc)?
        .members
        .get(member_index as usize)
}

/// The function declaration a function location names: the top-level
/// function at `loc`, or the method `member_index` of the class `loc`
/// navigates to. `None` for a constructor, a field or anything else.
pub fn function_item<'a>(
    tree: &'a ItemTree,
    loc: &ItemLoc,
    member_index: u32,
) -> Option<&'a crate::item_tree::FunctionItem> {
    if loc.nesting.is_empty()
        && let Some(Item::Function(f)) = tree.items.get(loc.top_level as usize)
    {
        return Some(f);
    }
    match class_member(tree, loc, member_index)? {
        crate::item_tree::MemberItem::Method(m) => Some(m),
        _ => None,
    }
}

/// One step of an iterative depth-first walk over a [`ClassItem`] and its
/// nested classes in declaration order, yielded by [`walk_class`].
#[derive(Debug)]
pub enum ClassWalkEvent<'a> {
    /// Entering `class` at `loc`, before any of its members.
    EnterClass(&'a ClassItem, ItemLoc),
    /// One member of `class` at `loc` and raw member `index`. When `member` is
    /// [`crate::MemberItem::Nested`], the walk descends into that
    /// nested class immediately on the next step.
    Member {
        /// The class declaring `member`.
        class: &'a ClassItem,
        /// The location of `class` in its [`ItemTree`].
        loc: ItemLoc,
        /// Raw index of `member` in `class.members`.
        index: u32,
        /// The member declaration.
        member: &'a crate::item_tree::MemberItem,
    },
    /// Leaving `class` at `loc`, after all of its members and nested classes.
    LeaveClass(&'a ClassItem, ItemLoc),
}

/// Iterative depth-first iterator over a [`ClassItem`] and its nested classes.
pub struct ClassWalk<'a> {
    stack: Vec<(&'a ClassItem, ItemLoc, Option<usize>)>,
}

impl<'a> Iterator for ClassWalk<'a> {
    type Item = ClassWalkEvent<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let (class, loc, next_member) = self.stack.last_mut()?;
        let Some(index) = *next_member else {
            *next_member = Some(0);
            return Some(ClassWalkEvent::EnterClass(class, loc.clone()));
        };
        if let Some(member) = class.members.get(index) {
            *next_member = Some(index + 1);
            let event = ClassWalkEvent::Member {
                class,
                loc: loc.clone(),
                index: index as u32,
                member,
            };
            if let crate::item_tree::MemberItem::Nested(inner) = member {
                let inner_loc = loc.clone().nested(index as u32);
                self.stack.push((inner, inner_loc, None));
            }
            return Some(event);
        }
        let (class, loc, _) = self.stack.pop()?;
        Some(ClassWalkEvent::LeaveClass(class, loc))
    }
}

/// Walk `class` at `loc` and every nested class under it in declaration order
/// using an explicit stack, without call recursion (`REQ-9889`).
pub fn walk_class<'a>(class: &'a ClassItem, loc: ItemLoc) -> ClassWalk<'a> {
    ClassWalk {
        stack: vec![(class, loc, None)],
    }
}

impl DeclProvider for SourceTypeDecl {
    fn with_compilation(&self, compilation: crate::CompilationView) -> Option<TypeDeclKind> {
        if self.compilation.as_ref() == Some(&compilation) {
            return None;
        }
        // The header and class item remain shared across all readers.
        Some(TypeDeclKind::Source(Self {
            compilation: Some(compilation),
            ..self.clone()
        }))
    }

    fn member_polymorphic_signature(&self, _db: &dyn Db, member_index: u32) -> bool {
        let [owner] = &*self.fqn.class_path else {
            return false;
        };
        let Some(crate::item_tree::MemberItem::Method(method)) =
            self.class.members.get(member_index as usize)
        else {
            return false;
        };
        let is_native = method.modifiers.contains(Modifiers::NATIVE);
        let mut qualifier_strs = smallvec::SmallVec::<[&str; 4]>::new();
        let sole_array_param = is_native
            .then(|| match &*method.params {
                [param] => match param.type_ref.unannotated() {
                    TypeRef::Array { element, .. } => match element.unannotated() {
                        TypeRef::Named {
                            qualifier,
                            name,
                            type_args,
                            ..
                        } if type_args.is_empty() => {
                            if qualifier.is_empty() {
                                (!self.class.type_params.iter().any(|tp| tp.name == *name)
                                    && !method.type_params.iter().any(|tp| tp.name == *name))
                                .then_some(vlie_stubs::ArrayParamElement::Unqualified(
                                    name.as_str(),
                                ))
                            } else {
                                qualifier_strs.extend(qualifier.iter().map(Name::as_str));
                                Some(vlie_stubs::ArrayParamElement::Qualified(
                                    &qualifier_strs,
                                    name.as_str(),
                                ))
                            }
                        }
                        _ => None,
                    },
                    _ => None,
                },
                _ => None,
            })
            .flatten();
        vlie_stubs::is_signature_polymorphic(
            self.fqn.package.as_str(),
            owner.as_str(),
            is_native,
            sole_array_param,
        )
    }

    fn fqn(&self, _db: &dyn Db) -> FqName {
        self.fqn.clone()
    }

    fn deprecation(&self, _db: &dyn Db) -> vlie_stubs::Deprecation {
        source_deprecation(
            &self.class.annotations,
            self.class.modifiers.contains(Modifiers::DEPRECATED_BY_DOC),
        )
    }

    fn deprecated_by_doc(&self, _db: &dyn Db) -> bool {
        self.class.modifiers.contains(Modifiers::DEPRECATED_BY_DOC)
    }

    fn member_deprecation(&self, _db: &dyn Db, member_index: u32) -> vlie_stubs::Deprecation {
        use crate::item_tree::MemberItem;
        let Some(member) = self.class.members.get(member_index as usize) else {
            return vlie_stubs::Deprecation::None;
        };
        let (annotations, by_doc) = match member {
            MemberItem::Method(m) => (
                &m.annotations,
                m.modifiers.contains(Modifiers::DEPRECATED_BY_DOC),
            ),
            MemberItem::Field(f) => (
                &f.annotations,
                f.modifiers.contains(Modifiers::DEPRECATED_BY_DOC),
            ),
            MemberItem::Constructor(c) => (
                &c.annotations,
                c.modifiers.contains(Modifiers::DEPRECATED_BY_DOC),
            ),
            MemberItem::EnumConstant(e) => (&e.annotations, e.deprecated_by_doc),
            _ => return vlie_stubs::Deprecation::None,
        };
        source_deprecation(annotations, by_doc)
    }

    fn member_param_count(&self, _db: &dyn Db, member_index: u32) -> Option<usize> {
        match self.class.members.get(member_index as usize)? {
            crate::item_tree::MemberItem::Method(m) => Some(m.params.len()),
            crate::item_tree::MemberItem::Constructor(c) => Some(c.params.len()),
            _ => None,
        }
    }

    fn member_inline_param_kind(
        &self,
        _db: &dyn Db,
        member_index: u32,
        param_index: usize,
    ) -> Option<InlineParamKind> {
        match self.class.members.get(member_index as usize)? {
            crate::item_tree::MemberItem::Method(m) => inline_param_kind(m, param_index),
            _ => None,
        }
    }

    fn member_declares_type_params(&self, _db: &dyn Db, member_index: u32) -> bool {
        self.class
            .members
            .get(member_index as usize)
            .is_some_and(|member| {
                matches!(member, crate::item_tree::MemberItem::Method(m) if !m.type_params.is_empty())
            })
    }

    fn kind(&self, _db: &dyn Db) -> DeclKind {
        if self.class.modifiers.contains(Modifiers::VALUE) {
            return DeclKind::ValueClass;
        }
        if self.class.kind == ClassKind::Interface && self.class.modifiers.contains(Modifiers::FUN)
        {
            return DeclKind::FunInterface;
        }
        self.class.kind.into()
    }

    fn visibility(&self, _db: &dyn Db) -> Visibility {
        self.class.visibility
    }

    fn modifiers(&self, _db: &dyn Db) -> Modifiers {
        self.class.modifiers
    }

    fn is_inner_class(&self, db: &dyn Db) -> bool {
        let Some(outer) = self.enclosing.first() else {
            return false;
        };
        let class_item = &self.class;
        if class_item.kind != ClassKind::Class {
            return false;
        }
        let java = db
            .lookup_file(self.file)
            .is_some_and(|sf| sf.language(db) == vlie_common::Language::Java);
        if !java {
            // A Kotlin nested class is static unless it says `inner`.
            return class_item.modifiers.contains(Modifiers::INNER);
        }
        // A member of an interface is implicitly static (JLS 9.5).
        !class_item.modifiers.contains(Modifiers::STATIC)
            && !matches!(outer.kind, ClassKind::Interface | ClassKind::AnnotationDecl)
    }

    fn type_params(&self, db: &dyn Db) -> Arc<[TypeParamDecl]> {
        let params: Vec<_> = self
            .class
            .type_params
            .iter()
            .map(|tp| TypeParamDecl {
                name: tp.name.clone(),
                bounds: tp.bounds.clone(),
                variance: tp.variance,
                is_reified: tp.is_reified,
                is_only_input_types: crate::has_only_input_types(
                    db,
                    Some(self.file),
                    &tp.annotations,
                ),
            })
            .collect();
        Arc::from(params)
    }

    fn type_param_annotations(&self, _db: &dyn Db, index: usize) -> Box<[crate::Annotation]> {
        self.class
            .type_params
            .get(index)
            .map_or_else(|| Box::new([]) as Box<[_]>, |tp| tp.annotations.clone())
    }

    fn type_param_bounds<'db>(&self, db: &'db dyn Db, index: usize) -> Arc<[TypeId<'db>]> {
        let Some(tp) = self.class.type_params.get(index) else {
            return Arc::from([]);
        };
        let enclosing = self.enclosing_type_ids(db);
        let own: Vec<&str> = self
            .class
            .type_params
            .iter()
            .map(|p| p.name.as_str())
            .collect();
        let scope = self.header_scope(db, &enclosing, &own);
        let mut ids: Vec<TypeId<'db>> = Vec::new();
        for type_ref in tp.bounds.iter() {
            push_bound_ids(db, scope, type_ref, &mut ids);
        }
        ids.into_iter()
            .map(|tid| self.canonicalize(db, tid))
            .collect()
    }

    fn type_param_bound_vars(&self, _db: &dyn Db, index: usize) -> Arc<[u16]> {
        let class_item = &self.class;
        let Some(tp) = class_item.type_params.get(index) else {
            return Arc::from([]);
        };
        // A bound name that matches one of this declaration's own type
        // parameters is a sibling-parameter bound (type parameters shadow outer
        // nominal names), not a nominal type.
        let names: Vec<&str> = class_item
            .type_params
            .iter()
            .map(|p| p.name.as_str())
            .collect();
        let mut out: Vec<u16> = Vec::new();
        for type_ref in tp.bounds.iter() {
            push_bound_var_indices(type_ref, &names, &mut out);
        }
        Arc::from(out)
    }

    fn superclass(&self) -> Option<TypeRef> {
        self.class.superclass.clone()
    }

    fn interfaces(&self) -> Box<[TypeRef]> {
        self.class.interfaces.clone()
    }

    fn supertype_type_args<'db>(
        &self,
        db: &'db dyn Db,
        supertype: TypeId<'db>,
    ) -> Arc<[SupertypeTypeArg<'db>]> {
        let class_item = &self.class;
        let own_param_names: Vec<&str> = class_item
            .type_params
            .iter()
            .map(|tp| tp.name.as_str())
            .collect();
        let enclosing = self.enclosing_type_ids(db);
        let scope = self.header_scope(db, &enclosing, &own_param_names);
        // JLS §8.9 and the Kotlin specification: an `enum E` implicitly
        // extends `Enum<E>` — parameterized by the enum type itself.
        // `superclass()` synthesizes the edge, but an enum declaration has no
        // clause for the loop below to read an argument from, so the edge
        // arrived with none and `Enum`'s own `E` stayed unsubstituted; a bare
        // `compareTo(other)` inside the enum then compared its argument against
        // a bare `E` (checkstyle's `Scope.isIn`, inventory row 21).
        let implicit_enum = || {
            if self.jvm_projection
                || db
                    .lookup_file(self.file)
                    .is_some_and(|sf| sf.language(db) == vlie_common::Language::Java)
            {
                crate::resolve_type_id_from(db, self.file, "java.lang", "Enum")
            } else {
                crate::resolve_type_id_from(db, self.file, "kotlin", "Enum")
                    .or_else(|| kotlin_builtin_type_id(db, "Enum"))
            }
        };
        if class_item.kind == ClassKind::Enum
            && Some(supertype) == implicit_enum().map(|tid| self.canonicalize(db, tid))
        {
            let own = TypeId::new(db, DeclOrigin::Source(self.file), self.fqn.clone());
            return Arc::from([SupertypeTypeArg::Concrete(own, Arc::from([]), None)]);
        }
        let refs = class_item
            .superclass
            .iter()
            .chain(class_item.interfaces.iter());
        for written in refs {
            let aliased = expand_alias_in(db, scope, written);
            let type_ref = aliased.as_ref().unwrap_or(written).unannotated();
            let function = type_ref.function_class();
            let type_ref = function.as_ref().unwrap_or(type_ref);
            let TypeRef::Named { type_args, .. } = type_ref else {
                continue;
            };
            let Some(resolved) = class_named(db, scope, type_ref) else {
                continue;
            };
            if self.canonicalize(db, resolved) != supertype {
                continue;
            }
            return supertype_type_args_from_refs(db, self, scope, type_args);
        }
        Arc::from([])
    }

    fn supertype_enclosing_type_args<'db>(
        &self,
        db: &'db dyn Db,
        supertype: TypeId<'db>,
    ) -> Arc<[Arc<[SupertypeTypeArg<'db>]>]> {
        let enclosing_count = supertype.fqn(db).class_path.len().saturating_sub(1);
        if enclosing_count == 0 {
            return Arc::from([]);
        }
        let class_item = &self.class;
        let own_param_names: Vec<&str> = class_item
            .type_params
            .iter()
            .map(|tp| tp.name.as_str())
            .collect();
        let enclosing = self.enclosing_type_ids(db);
        let scope = self.header_scope(db, &enclosing, &own_param_names);
        let refs = class_item
            .superclass
            .iter()
            .chain(class_item.interfaces.iter());
        for written in refs {
            let aliased = expand_alias_in(db, scope, written);
            let type_ref = aliased.as_ref().unwrap_or(written).unannotated();
            let function = type_ref.function_class();
            let type_ref = function.as_ref().unwrap_or(type_ref);
            let TypeRef::Named {
                qualifier,
                qualifier_args,
                ..
            } = type_ref
            else {
                continue;
            };
            let Some(resolved) = class_named(db, scope, type_ref) else {
                continue;
            };
            if self.canonicalize(db, resolved) != supertype {
                continue;
            }
            if qualifier_args.iter().all(|args| args.is_empty()) {
                return Arc::from([]);
            }
            let levels: Vec<Arc<[SupertypeTypeArg<'db>]>> = (0..enclosing_count)
                .map(|depth| {
                    qualifier
                        .len()
                        .checked_sub(1 + depth)
                        .and_then(|idx| qualifier_args.get(idx))
                        .map(|refs| supertype_type_args_from_refs(db, self, scope, refs))
                        .unwrap_or_else(|| Arc::from([]))
                })
                .collect();
            return Arc::from(levels);
        }
        Arc::from([])
    }

    fn build_members(&self, _db: &dyn Db, _: BuildMembersToken) -> Arc<[MemberDecl]> {
        let class_item = &self.class;
        let mut decls = Vec::new();

        // `member_index` must be the member's actual position in
        // `class_item.members` (an interleaved `Nested`/`TypeAlias` shifts
        // later siblings) — every consumer re-derives a `MemberItem` from a
        // stored `member_index` via `cls.members.get(member_index)`, a raw
        // array index, not a rank among decl-producing kinds.
        for (index, member) in class_item.members.iter().enumerate() {
            let member_index = index as u32;
            match member {
                crate::item_tree::MemberItem::Method(f) => {
                    decls.push(MemberDecl {
                        name: f.name.clone(),
                        kind: MemberDeclKind::Method {
                            params: source_param_decls(&f.params),
                            return_type_index: 0,
                            receiver_type_index: f.receiver_type.as_ref().map(|_| 0),
                            is_default: f.modifiers.contains(Modifiers::DEFAULT),
                        },
                        visibility: f.visibility,
                        modifiers: f.modifiers,
                        annotations: f.annotations.clone(),
                        member_index,
                        source_location: Some(SourceLocation {
                            file: self.file,
                            ast_id: f.ast_id,
                        }),
                        setter_visibility: None,
                    });
                }
                crate::item_tree::MemberItem::Field(f) => {
                    decls.push(MemberDecl {
                        name: f.name.clone(),
                        kind: MemberDeclKind::Field {
                            type_index: 0,
                            is_const: f.modifiers.contains(Modifiers::CONST),
                        },
                        visibility: f.visibility,
                        modifiers: f.modifiers,
                        annotations: f.annotations.clone(),
                        member_index,
                        source_location: Some(SourceLocation {
                            file: self.file,
                            ast_id: f.ast_id,
                        }),
                        setter_visibility: None,
                    });
                }
                crate::item_tree::MemberItem::Property(p) => {
                    decls.push(MemberDecl {
                        name: p.name.clone(),
                        kind: MemberDeclKind::Property {
                            type_index: 0,
                            is_var: p.is_var,
                            has_custom_getter: p.accessors.iter().any(|a| !a.setter && a.has_body),
                            has_custom_setter: p.accessors.iter().any(|a| a.setter && a.has_body),
                            has_delegate: p.has_delegate,
                            receiver_type_index: p.receiver_type.as_ref().map(|_| 0),
                        },
                        visibility: p.visibility,
                        modifiers: p.modifiers,
                        annotations: p.annotations.clone(),
                        member_index,
                        source_location: Some(SourceLocation {
                            file: self.file,
                            ast_id: p.ast_id,
                        }),
                        setter_visibility: p.setter_visibility,
                    });
                }
                crate::item_tree::MemberItem::Constructor(c) => {
                    decls.push(MemberDecl {
                        name: Name::new(crate::CONSTRUCTOR_NAME),
                        kind: MemberDeclKind::Constructor {
                            params: source_param_decls(&c.params),
                            is_primary: false,
                        },
                        visibility: c.visibility,
                        modifiers: c.modifiers,
                        annotations: c.annotations.clone(),
                        member_index,
                        source_location: Some(SourceLocation {
                            file: self.file,
                            ast_id: c.ast_id,
                        }),
                        setter_visibility: None,
                    });
                }
                crate::item_tree::MemberItem::EnumConstant(e) => {
                    decls.push(MemberDecl {
                        name: e.name.clone(),
                        kind: MemberDeclKind::EnumConstant {
                            ordinal: 0,
                            class_type_index: None,
                        },
                        visibility: Visibility::Public,
                        modifiers: Modifiers::STATIC | Modifiers::FINAL,
                        annotations: e.annotations.clone(),
                        member_index,
                        source_location: Some(SourceLocation {
                            file: self.file,
                            ast_id: e.ast_id,
                        }),
                        setter_visibility: None,
                    });
                }
                crate::item_tree::MemberItem::Nested(_) => {}
                crate::item_tree::MemberItem::TypeAlias(_) => {}
                // An initializer block declares no member another class can name.
                crate::item_tree::MemberItem::Initializer(_) => {}
            }
        }

        Arc::from(decls)
    }

    fn nested_types(&self, _db: &dyn Db) -> Arc<[u32]> {
        // Raw indices into this class's `members` array that name a nested type.
        // Consumers turn an index into a `TypeId` by appending the nested name to
        // this type's class-path (see `vlie_def::declared_nested_type_id`).
        let indices: Vec<u32> = self
            .class
            .members
            .iter()
            .enumerate()
            .filter_map(|(i, m)| {
                matches!(m, crate::item_tree::MemberItem::Nested(_)).then_some(i as u32)
            })
            .collect();
        Arc::from(indices)
    }

    fn companion_object_name(&self, _db: &dyn Db) -> Option<Name> {
        self.class.members.iter().find_map(|m| match m {
            crate::item_tree::MemberItem::Nested(c)
                if c.kind == crate::item_tree::ClassKind::CompanionObject =>
            {
                c.name.clone()
            }
            _ => None,
        })
    }

    fn companion_fact(&self, db: &dyn Db) -> CompanionFact {
        match self.companion_object_name(db) {
            Some(name) => CompanionFact::Declared(name),
            None => CompanionFact::Absent,
        }
    }

    fn underlying_type(&self, _db: &dyn Db) -> Option<u32> {
        None
    }

    fn annotations(&self, _db: &dyn Db) -> Arc<[Annotation]> {
        Arc::from(self.class.annotations.clone())
    }

    fn kotlin_api_availability(&self, db: &dyn Db) -> KotlinApiAvailability {
        if !db
            .lookup_file(self.file)
            .is_some_and(|sf| sf.language(db).is_kotlin())
        {
            return KotlinApiAvailability::ALWAYS;
        }
        kotlin_api::source_classifier_api_availability(db, self.file, &self.class.annotations)
    }

    fn member_kotlin_api_availability(
        &self,
        db: &dyn Db,
        member_index: u32,
    ) -> KotlinApiAvailability {
        if !db
            .lookup_file(self.file)
            .is_some_and(|sf| sf.language(db).is_kotlin())
        {
            return KotlinApiAvailability::ALWAYS;
        }
        match self.class.members.get(member_index as usize) {
            Some(crate::item_tree::MemberItem::Method(f)) => {
                kotlin_api::source_api_availability(db, self.file, &f.annotations)
            }
            Some(crate::item_tree::MemberItem::Constructor(c)) => {
                kotlin_api::source_api_availability(db, self.file, &c.annotations)
            }
            Some(crate::item_tree::MemberItem::Property(p)) => {
                kotlin_api::source_property_api_availability(
                    db,
                    self.file,
                    &p.annotations,
                    &p.accessors,
                )
            }
            Some(crate::item_tree::MemberItem::EnumConstant(ec)) => {
                kotlin_api::source_api_availability(db, self.file, &ec.annotations)
            }
            _ => KotlinApiAvailability::ALWAYS,
        }
    }

    fn source_location(&self, _db: &dyn Db) -> Option<SourceLocation> {
        Some(SourceLocation {
            file: self.file,
            ast_id: self.class.ast_id,
        })
    }

    fn origin(&self) -> DeclOrigin {
        DeclOrigin::Source(self.file)
    }
}

/// Resolve a type-parameter bound `TypeRef` to the nominal type ID(s) it
/// denotes, flattening a `T extends A & B` intersection into each component so
/// every constituent bound is recorded. A component that does not resolve to a
/// nominal type (e.g. a bound naming another type parameter) is skipped.
fn push_bound_ids<'db>(
    db: &'db dyn Db,
    scope: TypeScope<'_, 'db>,
    type_ref: &TypeRef,
    out: &mut Vec<TypeId<'db>>,
) {
    match type_ref {
        TypeRef::Intersection(parts) => {
            for part in parts.iter() {
                push_bound_ids(db, scope, part, out);
            }
        }
        other => {
            if let Some(id) = class_named(db, scope, other) {
                out.push(id);
            }
        }
    }
}

/// Collect the sibling-type-parameter indices a bound `TypeRef` names, flattening
/// intersections. A bound is a sibling reference when it is an unqualified
/// `Named` whose simple name matches one of `param_names`; its index in
/// `param_names` is pushed.
fn push_bound_var_indices(type_ref: &TypeRef, param_names: &[&str], out: &mut Vec<u16>) {
    match type_ref.unannotated() {
        TypeRef::Intersection(parts) => {
            for part in parts.iter() {
                push_bound_var_indices(part, param_names, out);
            }
        }
        TypeRef::Named {
            qualifier, name, ..
        } if qualifier.is_empty() => {
            if let Some(i) = param_names.iter().position(|n| *n == name.as_str()) {
                out.push(i as u16);
            }
        }
        _ => {}
    }
}

/// Resolve each of a supertype reference's own type arguments (`extends
/// Bar<X, Y>`'s `X, Y`) to a [`SupertypeTypeArg`] — see
/// [`DeclProvider::supertype_type_args`]. `own_param_names` are the *current*
/// declaration's own type-parameter names, in order, so a bare argument
/// naming one of them (`class Foo<T> extends Bar<T>`, or a swapped `class
/// Foo<T, U> extends Bar<U, T>`) is recognized as forwarding that parameter
/// positionally rather than misread as an attempt to resolve a nominal type
/// named `"T"`.
fn supertype_type_args_from_refs<'db>(
    db: &'db dyn Db,
    owner: &SourceTypeDecl,
    scope: TypeScope<'_, 'db>,
    type_args: &[TypeRef],
) -> Arc<[SupertypeTypeArg<'db>]> {
    type_args
        .iter()
        .map(|arg| supertype_type_arg_from_ref(db, owner, scope, arg))
        .collect()
}

/// Resolve one supertype-reference type argument, recursively — see
/// [`supertype_type_args_from_refs`].
fn supertype_type_arg_from_ref<'db>(
    db: &'db dyn Db,
    owner: &SourceTypeDecl,
    scope: TypeScope<'_, 'db>,
    arg: &TypeRef,
) -> SupertypeTypeArg<'db> {
    let resolved = resolve_supertype_type_arg(db, owner, scope, arg);
    let (TypeRef::Named { nullable, .. } | TypeRef::Function { nullable, .. }) = arg.unannotated()
    else {
        return resolved;
    };
    let kotlin = db
        .lookup_file(owner.file)
        .is_some_and(|file| file.language(db) != vlie_common::Language::Java);
    if kotlin {
        resolved.stated(*nullable == crate::item_tree::Nullability::Nullable)
    } else {
        resolved
    }
}

/// [`supertype_type_arg_from_ref`] before what a Kotlin clause says about its
/// nullness.
fn resolve_supertype_type_arg<'db>(
    db: &'db dyn Db,
    owner: &SourceTypeDecl,
    scope: TypeScope<'_, 'db>,
    arg: &TypeRef,
) -> SupertypeTypeArg<'db> {
    let arg = arg.unannotated();
    match arg {
        TypeRef::Array { element, .. } => {
            return SupertypeTypeArg::Array(Arc::new(supertype_type_arg_from_ref(
                db, owner, scope, element,
            )));
        }
        TypeRef::Primitive(p) => return SupertypeTypeArg::Primitive(*p),
        TypeRef::Wildcard { bound: None } => return SupertypeTypeArg::Wildcard,
        TypeRef::Wildcard {
            bound: Some((direction, bound)),
        } => {
            let bound = Arc::new(supertype_type_arg_from_ref(db, owner, scope, bound));
            return match direction {
                crate::item_tree::WildcardBound::Extends => SupertypeTypeArg::Extends(bound),
                crate::item_tree::WildcardBound::Super => SupertypeTypeArg::Super(bound),
            };
        }
        TypeRef::Function {
            context,
            receiver,
            params,
            ret,
            suspend,
            ..
        } => {
            let receiver = receiver
                .as_deref()
                .map(|r| Arc::new(supertype_type_arg_from_ref(db, owner, scope, r)));
            let params: Arc<[SupertypeTypeArg<'db>]> = context
                .iter()
                .chain(params.iter())
                .map(|p| supertype_type_arg_from_ref(db, owner, scope, p))
                .collect();
            let ret = Arc::new(supertype_type_arg_from_ref(db, owner, scope, ret));
            return SupertypeTypeArg::Function {
                receiver,
                params,
                ret,
                suspend: *suspend,
            };
        }
        _ => {}
    }
    if let TypeRef::Named {
        qualifier,
        name,
        type_args,
        ..
    } = arg
        && qualifier.is_empty()
        && type_args.is_empty()
        && let Some(idx) = scope
            .own_parameters
            .iter()
            .position(|n| *n == name.as_str())
    {
        return SupertypeTypeArg::OwnTypeParam(idx as u16);
    }
    if let TypeRef::Named {
        qualifier,
        name,
        type_args,
        ..
    } = arg
        && qualifier.is_empty()
        && type_args.is_empty()
        && let Some(found) = enclosing_type_param(
            db,
            owner.view(db),
            scope.type_parameters,
            scope.enclosing,
            name.as_str(),
        )
    {
        return found;
    }
    if let Some(ty) = expand_alias_in(db, scope, arg).or_else(|| arg.function_class()) {
        return supertype_type_arg_from_ref(db, owner, scope, &ty);
    }
    match class_named(db, scope, arg) {
        Some(tid) => {
            let tid = owner.canonicalize(db, tid);
            let nested_refs: &[TypeRef] = match arg {
                TypeRef::Named { type_args, .. } => type_args,
                _ => &[],
            };
            let nested: Arc<[SupertypeTypeArg<'db>]> = nested_refs
                .iter()
                .map(|a| supertype_type_arg_from_ref(db, owner, scope, a))
                .collect();
            // A qualifier that names no class, as a package does, writes no
            // enclosing type.
            let written_enclosing = crate::enclosing_instance_class_in(db, owner.view(db), tid)
                .and_then(|_| arg.qualifier_type_ref())
                .map(|q| resolve_supertype_type_arg(db, owner, scope, &q))
                .filter(|q| matches!(q, SupertypeTypeArg::Concrete(..)))
                .map(Arc::new);
            SupertypeTypeArg::Concrete(tid, nested, written_enclosing)
        }
        None => SupertypeTypeArg::Unresolved,
    }
}

/// The type parameter `name` of the nearest class in `enclosing` that declares
/// one, as a [`SupertypeTypeArg::EnclosingTypeParam`]. A clause naming it
/// can't mean a package type of that name, which the parameter shadows.
fn enclosing_type_param<'db>(
    db: &'db dyn Db,
    view: crate::ClassViewKey<'db>,
    parameters: TypeParameterScope,
    enclosing: &[TypeId<'db>],
    name: &str,
) -> Option<SupertypeTypeArg<'db>> {
    parameters
        .classes(db, view, enclosing)
        .take_while(|(_, scope)| scope.includes())
        .find_map(|(owner, _)| {
            let index = crate::type_decl_in(db, view, owner)
                .type_params(db)
                .iter()
                .position(|tp| tp.name.as_str() == name)?;
            Some(SupertypeTypeArg::EnclosingTypeParam {
                owner,
                index: index as u16,
            })
        })
}

/// The type `ty` stands for when it names a typealias in `scope`, with
/// enclosing classes shadowing the file's aliases through the shared
/// classifier lookup and the declaration's type parameter scope.
pub(crate) fn expand_alias_in<'db>(
    db: &'db dyn Db,
    scope: TypeScope<'_, 'db>,
    ty: &TypeRef,
) -> Option<TypeRef> {
    let alias = crate::type_alias_in_declaration_scope(db, scope, ty)?;
    crate::expand_type_alias_loc(db, scope.file, alias, ty)
}

/// Compute the fully-qualified name of the class at `loc` within `tree`: the
/// file's own package, then the top-level class name and every nested class
/// name in order (`Outer.Inner.Innermost`).
pub fn compute_fqn(_file: FileId, tree: &ItemTree, loc: &ItemLoc) -> FqName {
    let package = tree
        .package
        .as_ref()
        .map(|p| {
            p.segments()
                .iter()
                .map(|s| s.as_str().to_string())
                .collect::<Vec<_>>()
                .join(".")
        })
        .unwrap_or_default();

    // Build the class-path by walking the same nesting chain `get_class_item`
    // follows: the top-level class name, then each nested class name in order.
    let Some(Item::Class(class)) = tree.items.get(loc.top_level as usize) else {
        return FqName::empty();
    };
    let mut class = class;

    let mut segments: Vec<smol_str::SmolStr> = Vec::new();
    if let Some(name) = &class.name {
        segments.push(name.as_str().into());
    }

    for &idx in loc.nesting.iter() {
        class = match class.members.get(idx as usize) {
            Some(crate::item_tree::MemberItem::Nested(c)) => c,
            _ => return FqName::empty(),
        };
        if let Some(name) = &class.name {
            segments.push(name.as_str().into());
        }
    }

    let class_path: Box<[_]> = segments.into_boxed_slice();
    FqName::new(package.into(), class_path)
}

#[derive(Debug, PartialEq, Eq)]
pub struct ErrorDecl {
    pub fqn: FqName,
    pub origin: DeclOrigin,
}

impl DeclProvider for ErrorDecl {
    fn fqn(&self, _db: &dyn Db) -> FqName {
        self.fqn.clone()
    }
    fn kind(&self, _db: &dyn Db) -> DeclKind {
        DeclKind::Error
    }
    fn visibility(&self, _db: &dyn Db) -> Visibility {
        Visibility::Public
    }
    fn modifiers(&self, _db: &dyn Db) -> Modifiers {
        Modifiers::EMPTY
    }
    fn type_params(&self, _db: &dyn Db) -> Arc<[TypeParamDecl]> {
        Arc::from([])
    }
    fn build_members(&self, _db: &dyn Db, _: BuildMembersToken) -> Arc<[MemberDecl]> {
        Arc::from([])
    }
    fn nested_types(&self, _db: &dyn Db) -> Arc<[u32]> {
        Arc::from([])
    }
    fn underlying_type(&self, _db: &dyn Db) -> Option<u32> {
        None
    }
    fn annotations(&self, _db: &dyn Db) -> Arc<[crate::Annotation]> {
        Arc::from([])
    }
    fn source_location(&self, _db: &dyn Db) -> Option<SourceLocation> {
        None
    }
    fn origin(&self) -> DeclOrigin {
        self.origin.clone()
    }
}

/// `fqn` as the JVM type it denotes — the Kotlin specification's *mapped
/// types*.
///
/// `kotlin.collections.List` and `java.util.List` are the same type: Kotlin's
/// name is what source writes, the JVM's is what a Java signature carries, and
/// a value crosses between them with no conversion. They are nevertheless
/// distinct declarations with distinct `TypeId`s, so anything comparing two
/// types nominally has to canonicalize first or it decides that
/// `java.util.List<T>` is unrelated to `kotlin.collections.List<String>` —
/// which is how a Kotlin target type stopped informing a Java-declared generic
/// call (`val a: List<String> = anyList()` inferred `List<error>`).
///
/// Canonicalizing *to the JVM name* rather than to Kotlin's is what makes the
/// read-only/mutable pair work: `List` and `MutableList` both denote
/// `java.util.List`, and a Java `List` satisfies either — exactly Kotlin's own
/// rule for a platform type. The Kotlin subtype relation keeps the two Kotlin
/// names apart. A name that is not mapped is returned unchanged.
pub fn jvm_mapped_name(fqn: &str, platform: vlie_common::TargetPlatform) -> &str {
    if !platform.uses_jvm() {
        return fqn;
    }
    match fqn {
        "kotlin.Any" => "java.lang.Object",
        "kotlin.String" => "java.lang.String",
        "kotlin.CharSequence" => "java.lang.CharSequence",
        "kotlin.Comparable" => "java.lang.Comparable",
        "kotlin.Number" => "java.lang.Number",
        "kotlin.Throwable" => "java.lang.Throwable",
        "kotlin.Cloneable" => "java.lang.Cloneable",
        "kotlin.Annotation" => "java.lang.annotation.Annotation",
        "kotlin.Enum" => "java.lang.Enum",
        "kotlin.collections.Iterable" | "kotlin.collections.MutableIterable" => {
            "java.lang.Iterable"
        }
        "kotlin.collections.Collection" | "kotlin.collections.MutableCollection" => {
            "java.util.Collection"
        }
        "kotlin.collections.List" | "kotlin.collections.MutableList" => "java.util.List",
        "kotlin.collections.Set" | "kotlin.collections.MutableSet" => "java.util.Set",
        "kotlin.collections.Map" | "kotlin.collections.MutableMap" => "java.util.Map",
        "kotlin.collections.Map.Entry" | "kotlin.collections.MutableMap.MutableEntry" => {
            "java.util.Map.Entry"
        }
        "kotlin.collections.Iterator" | "kotlin.collections.MutableIterator" => {
            "java.util.Iterator"
        }
        "kotlin.collections.ListIterator" | "kotlin.collections.MutableListIterator" => {
            "java.util.ListIterator"
        }
        other => other,
    }
}

/// The members of its Java class the mapped Kotlin type `package.class` shows
/// Kotlin, which it doesn't declare itself: a `MutableMap` shows
/// `java.util.Map.computeIfAbsent`. A member that isn't listed is hidden, as
/// `java.lang.String.getBytes` is, and a member that writes to a collection
/// is shown by the mutable type only.
pub fn shown_java_members(package: &str, class: &str) -> &'static [&'static str] {
    match (package, class) {
        ("kotlin", "CharSequence") => &["chars", "codePoints"],
        ("kotlin", "Throwable") => &[
            "addSuppressed",
            "fillInStackTrace",
            "getLocalizedMessage",
            "getStackTrace",
            "getSuppressed",
            "initCause",
            "printStackTrace",
            "setStackTrace",
        ],
        ("kotlin.collections", "Iterable") => &["forEach", "spliterator"],
        ("kotlin.collections", "Iterator") => &["forEachRemaining"],
        ("kotlin.collections", "Collection") => &["parallelStream", "spliterator", "stream"],
        ("kotlin.collections", "MutableCollection") => &["removeIf"],
        ("kotlin.collections", "MutableList") => &[
            "addFirst",
            "addLast",
            "removeFirst",
            "removeLast",
            "replaceAll",
        ],
        ("kotlin.collections", "Map") => &["forEach", "getOrDefault"],
        ("kotlin.collections", "MutableMap") => &[
            "compute",
            "computeIfAbsent",
            "computeIfPresent",
            "merge",
            "putIfAbsent",
            "remove",
            "replace",
            "replaceAll",
        ],
        _ => &[],
    }
}

/// Whether the JVM signature is eligible for the mapped Kotlin supertype
/// scope, before accounting for members the Kotlin declarations already own.
/// These are the dropped, renamed, special property and mutable signatures
/// from kotlinc's JvmBuiltInsSignatures and SpecialGenericSignatures.
pub fn mapped_java_super_signature(kotlin: &str, java: &str, name: &str, desc: &str) -> bool {
    if matches!(
        (java, name, desc),
        (
            "java.util.Collection" | "java.util.List" | "java.util.Set",
            "toArray",
            "()[Ljava/lang/Object;"
        ) | (
            "java.util.Collection" | "java.util.List" | "java.util.Set",
            "toArray",
            "([Ljava/lang/Object;)[Ljava/lang/Object;"
        ) | (
            "java.lang.annotation.Annotation",
            "annotationType",
            "()Ljava/lang/Class;"
        ) | ("java.lang.Number", "byteValue", "()B")
            | ("java.lang.Number", "shortValue", "()S")
            | ("java.lang.Number", "intValue", "()I")
            | ("java.lang.Number", "longValue", "()J")
            | ("java.lang.Number", "floatValue", "()F")
            | ("java.lang.Number", "doubleValue", "()D")
            | ("java.util.List", "remove", "(I)Ljava/lang/Object;")
            | ("java.lang.CharSequence", "charAt", "(I)C")
            | ("java.lang.CharSequence", "length", "()I")
            | ("java.lang.Enum", "name", "()Ljava/lang/String;")
            | ("java.lang.Enum", "ordinal", "()I")
            | (
                "java.util.Collection" | "java.util.List" | "java.util.Set" | "java.util.Map",
                "size",
                "()I"
            )
            | ("java.util.Map", "keySet", "()Ljava/util/Set;")
            | ("java.util.Map", "values", "()Ljava/util/Collection;")
            | ("java.util.Map", "entrySet", "()Ljava/util/Set;")
    ) {
        return false;
    }
    let mutable_signature = matches!(
        (java, name, desc),
        (
            "java.util.Collection",
            "removeIf",
            "(Ljava/util/function/Predicate;)Z"
        ) | (
            "java.util.List",
            "replaceAll",
            "(Ljava/util/function/UnaryOperator;)V"
        ) | ("java.util.List", "sort", "(Ljava/util/Comparator;)V")
            | (
                "java.util.List",
                "addFirst" | "addLast",
                "(Ljava/lang/Object;)V"
            )
            | (
                "java.util.List",
                "removeFirst" | "removeLast",
                "()Ljava/lang/Object;"
            )
            | (
                "java.util.Map",
                "computeIfAbsent",
                "(Ljava/lang/Object;Ljava/util/function/Function;)Ljava/lang/Object;"
            )
            | (
                "java.util.Map",
                "computeIfPresent" | "compute",
                "(Ljava/lang/Object;Ljava/util/function/BiFunction;)Ljava/lang/Object;"
            )
            | (
                "java.util.Map",
                "merge",
                "(Ljava/lang/Object;Ljava/lang/Object;Ljava/util/function/BiFunction;)Ljava/lang/Object;"
            )
            | (
                "java.util.Map",
                "putIfAbsent" | "replace",
                "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"
            )
            | (
                "java.util.Map",
                "remove",
                "(Ljava/lang/Object;Ljava/lang/Object;)Z"
            )
            | (
                "java.util.Map",
                "replaceAll",
                "(Ljava/util/function/BiFunction;)V"
            )
            | (
                "java.util.Map",
                "replace",
                "(Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;)Z"
            )
    );
    // A non-mutating addition goes on the read-only version, from which
    // the mutable version inherits it.
    mutable_signature == kotlin.starts_with("kotlin.collections.Mutable")
}

/// Whether the Kotlin builtin class `package.class` is a
/// `java.io.Serializable` on the JVM, which its declaration doesn't say.
pub fn is_serializable_builtin(package: &str, class: &str) -> bool {
    package == "kotlin"
        && (matches!(class, "Array" | "Enum" | "Number" | "String" | "Throwable")
            || vlie_types::PrimitiveType::from_kotlin_name(
                class.strip_suffix("Array").unwrap_or(class),
            )
            .is_some())
}

/// Whether `a` and `b` are one type under a Kotlin and a JVM name: a mapped
/// type ([`jvm_mapped_name`]), `kotlin.Int` and the wrapper
/// `java.lang.Integer`, or `kotlin.Function1` and the interface
/// `kotlin.jvm.functions.Function1` kotlinc writes for it.
///
/// Two Kotlin names are never one type, whatever JVM type they share: a
/// `java.util.List` is a `List` and a `MutableList`, and a `List` is no
/// `MutableList`.
pub fn same_mapped_type<'db>(
    db: &'db dyn Db,
    platform: vlie_common::TargetPlatform,
    a: TypeId<'db>,
    b: TypeId<'db>,
) -> bool {
    if a == b {
        return true;
    }
    let (a, b) = (dotted(&a.fqn(db)), dotted(&b.fqn(db)));
    // A Kotlin name denotes a JVM one of another name, and two declarations
    // of one name are two classes of different classpath entries.
    a != b && (denotes(&a, platform, &b) || denotes(&b, platform, &a))
}

/// Whether the Kotlin type `kotlin` is the JVM class `jvm`.
fn denotes(kotlin: &str, platform: vlie_common::TargetPlatform, jvm: &str) -> bool {
    let Some(simple) = kotlin.strip_prefix("kotlin.") else {
        return false;
    };
    if jvm_mapped_name(kotlin, platform) == jvm {
        return true;
    }
    platform.uses_jvm()
        && (vlie_types::PrimitiveType::from_kotlin_name(simple)
            .is_some_and(|primitive| primitive.boxed_class_name() == jvm)
            || (simple.starts_with("Function")
                && jvm.strip_prefix("kotlin.jvm.functions.") == Some(simple)))
}

/// Whether `id` is the Kotlin class of a JVM mapped-type pair, such as
/// `kotlin.collections.List` or `kotlin.collections.MutableList`, rather than
/// the JVM class both map to (`java.util.List`) or a class with no mapping.
/// See [`jvm_mapped_name`].
pub fn is_kotlin_mapped_type<'db>(
    db: &'db dyn Db,
    platform: vlie_common::TargetPlatform,
    id: TypeId<'db>,
) -> bool {
    let name = dotted(&id.fqn(db));
    jvm_mapped_name(&name, platform) != name
}

fn dotted(fqn: &FqName) -> String {
    if fqn.package.is_empty() {
        fqn.class_path.join(".")
    } else {
        format!("{}.{}", fqn.package, fqn.class_path.join("."))
    }
}

/// A function's own type parameters, as the declaration a
/// [`DeclOrigin::MethodTypeParams`] owner resolves to.
///
/// Only the type-parameter queries answer anything: a function is not a type,
/// so it has no members, supertypes or kind of its own. What it does have is
/// declared bounds, and exposing them is the point — with no declaration
/// behind the owner, the subtype checker saw every type parameter of the
/// enclosing method as unbounded.
///
/// It holds only the function's own name and type parameters and the names
/// of its enclosing classes, never the file's tree, so an edit elsewhere in
/// the file leaves it equal and Salsa backdates it (ADR-0862).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MethodTypeParamsDecl {
    compilation: Option<crate::CompilationView>,
    file: FileId,
    /// The file's package and imports, which resolve a bound's type name.
    header: Arc<FileHeader>,
    /// The function's name, `<init>` for a constructor, and empty when the
    /// location names no function.
    name: SmolStr,
    type_params: Box<[crate::TypeParam]>,
    /// The classes lexically enclosing the function, innermost first: its
    /// own class, then that class's ancestors. Empty for a top-level
    /// function.
    enclosing: Box<[FqName]>,
    origin: DeclOrigin,
}

impl MethodTypeParamsDecl {
    /// The declaration of the type parameters of the function at `loc` /
    /// `member_index` in `tree`: a top-level function, or a method or
    /// constructor of the class at `loc`.
    fn new(
        header: Arc<FileHeader>,
        tree: &ItemTree,
        loc: &ItemLoc,
        member_index: u32,
        origin: DeclOrigin,
    ) -> Self {
        let function = if loc.nesting.is_empty()
            && let Some(item) = tree.items.get(loc.top_level as usize)
            && matches!(item, Item::Function(_) | Item::Property(_))
        {
            match item {
                Item::Function(f) => Some((&f.type_params, f.name.as_str())),
                Item::Property(p) => Some((&p.type_params, p.name.as_str())),
                _ => None,
            }
        } else {
            class_member(tree, loc, member_index).and_then(|member| match member {
                crate::MemberItem::Method(m) => Some((&m.type_params, m.name.as_str())),
                crate::MemberItem::Constructor(c) => {
                    Some((&c.type_params, crate::CONSTRUCTOR_NAME))
                }
                crate::MemberItem::Property(p) => Some((&p.type_params, p.name.as_str())),
                _ => None,
            })
        };
        let (type_params, name) = function
            .map_or((Box::default(), SmolStr::default()), |(tps, n)| {
                (tps.clone(), SmolStr::new(n))
            });
        let enclosing = SourceTypeDecl::new(header.clone(), tree, loc.clone())
            .map(|class| {
                std::iter::once(class.fqn.clone())
                    .chain(
                        class
                            .enclosing
                            .iter()
                            .filter(|outer| !outer.fqn.class_path.is_empty())
                            .map(|outer| outer.fqn.clone()),
                    )
                    .collect()
            })
            .unwrap_or_default();
        Self {
            file: tree.file,
            compilation: None,
            header,
            name,
            type_params,
            enclosing,
            origin,
        }
    }

    /// The enclosing classes' identities, innermost first, for resolving a
    /// bound's type name.
    fn enclosing_type_ids<'db>(&self, db: &'db dyn Db) -> Vec<TypeId<'db>> {
        self.enclosing
            .iter()
            .map(|fqn| TypeId::new(db, DeclOrigin::Source(self.file), fqn.clone()))
            .collect()
    }
}

impl DeclProvider for MethodTypeParamsDecl {
    fn with_compilation(&self, compilation: crate::CompilationView) -> Option<TypeDeclKind> {
        if self.compilation.as_ref() == Some(&compilation) {
            return None;
        }
        // Keep the method's lexical scope and identity when reading its bounds.
        Some(TypeDeclKind::MethodTypeParams(Self {
            compilation: Some(compilation),
            ..self.clone()
        }))
    }

    fn fqn(&self, _db: &dyn Db) -> FqName {
        FqName::from_segments("<method-type-param>", &[self.name.as_str()])
    }
    fn kind(&self, _db: &dyn Db) -> DeclKind {
        DeclKind::Error
    }
    fn visibility(&self, _db: &dyn Db) -> Visibility {
        Visibility::Public
    }
    fn modifiers(&self, _db: &dyn Db) -> Modifiers {
        Modifiers::EMPTY
    }
    fn type_params(&self, db: &dyn Db) -> Arc<[TypeParamDecl]> {
        self.type_params
            .iter()
            .map(|tp| TypeParamDecl {
                name: Name::new(tp.name.as_str()),
                bounds: tp.bounds.iter().cloned().collect(),
                variance: crate::Variance::Invariant,
                is_reified: tp.is_reified,
                is_only_input_types: crate::has_only_input_types(
                    db,
                    Some(self.file),
                    &tp.annotations,
                ),
            })
            .collect::<Vec<_>>()
            .into()
    }
    fn type_param_annotations(&self, _db: &dyn Db, index: usize) -> Box<[crate::Annotation]> {
        self.type_params
            .get(index)
            .map_or_else(|| Box::new([]) as Box<[_]>, |tp| tp.annotations.clone())
    }
    fn type_param_bounds<'db>(&self, db: &'db dyn Db, index: usize) -> Arc<[TypeId<'db>]> {
        let Some(tp) = self.type_params.get(index) else {
            return Arc::from([]);
        };
        let enclosing = self.enclosing_type_ids(db);
        let own: Vec<&str> = self.type_params.iter().map(|p| p.name.as_str()).collect();
        let scope = TypeScope {
            own_parameters: &own,
            ..TypeScope::in_classes(db, self.file, &enclosing)
        };
        let mut ids: Vec<TypeId<'db>> = Vec::new();
        for type_ref in tp.bounds.iter() {
            push_bound_ids(db, scope, type_ref, &mut ids);
        }
        if let Some(comp) = &self.compilation {
            let view = crate::ClassViewKey::of_compilation_view(db, comp.clone());
            for tid in &mut ids {
                *tid = crate::canonical_in_view(db, view, *tid);
            }
        }
        Arc::from(ids)
    }
    fn type_param_bound_vars(&self, _db: &dyn Db, index: usize) -> Arc<[u16]> {
        let tps = &self.type_params;
        let Some(tp) = tps.get(index) else {
            return Arc::from([]);
        };
        let names: Vec<&str> = tps.iter().map(|p| p.name.as_str()).collect();
        let mut out: Vec<u16> = Vec::new();
        for type_ref in tp.bounds.iter() {
            push_bound_var_indices(type_ref, &names, &mut out);
        }
        Arc::from(out)
    }
    fn build_members(&self, _db: &dyn Db, _: BuildMembersToken) -> Arc<[MemberDecl]> {
        Arc::from([])
    }
    fn nested_types(&self, _db: &dyn Db) -> Arc<[u32]> {
        Arc::from([])
    }
    fn underlying_type(&self, _db: &dyn Db) -> Option<u32> {
        None
    }
    fn annotations(&self, _db: &dyn Db) -> Arc<[crate::Annotation]> {
        Arc::from([])
    }
    fn source_location(&self, _db: &dyn Db) -> Option<SourceLocation> {
        None
    }
    fn origin(&self) -> DeclOrigin {
        self.origin.clone()
    }
}

/// A classfile method's own type parameters, as the declaration a
/// [`DeclOrigin::BytecodeMethodTypeParams`] owner resolves to — the bytecode
/// counterpart of [`MethodTypeParamsDecl`], reading the method's generic
/// signature from its class's stub.
#[derive(Debug, PartialEq, Eq)]
pub struct BytecodeMethodTypeParamsDecl {
    class: BytecodeTypeDecl,
    member_index: u32,
    origin: DeclOrigin,
}

impl BytecodeMethodTypeParamsDecl {
    fn member(&self) -> Option<&vlie_stubs::MemberStub> {
        self.class.stub.members.get(self.member_index as usize)
    }

    fn stub_type_params(&self) -> &[vlie_stubs::TypeParam] {
        self.member()
            .map_or(&[], |m| m.signature.type_params.as_slice())
    }
}

impl DeclProvider for BytecodeMethodTypeParamsDecl {
    fn fqn(&self, _db: &dyn Db) -> FqName {
        let name = self.member().map_or("", |m| m.name.as_str());
        FqName::from_segments("<method-type-param>", &[name])
    }

    fn with_compilation(&self, compilation: crate::CompilationView) -> Option<TypeDeclKind> {
        Some(TypeDeclKind::BytecodeMethodTypeParams(
            BytecodeMethodTypeParamsDecl {
                class: BytecodeTypeDecl {
                    stub: Arc::clone(&self.class.stub),
                    origin: self.class.origin.clone(),
                    copy: self.class.copy.clone(),
                    compilation: Some(compilation),
                    java_view: self.class.java_view,
                },
                member_index: self.member_index,
                origin: self.origin.clone(),
            },
        ))
    }
    fn kind(&self, _db: &dyn Db) -> DeclKind {
        DeclKind::Error
    }
    fn visibility(&self, _db: &dyn Db) -> Visibility {
        Visibility::Public
    }
    fn modifiers(&self, _db: &dyn Db) -> Modifiers {
        Modifiers::EMPTY
    }
    fn type_params(&self, _db: &dyn Db) -> Arc<[TypeParamDecl]> {
        let kotlin = self
            .member()
            .and_then(|m| match m.kotlin_info.as_ref()? {
                vlie_stubs::kotlin_model::KotlinMemberInfo::Function(f) => {
                    Some(f.type_parameters.as_slice())
                }
                vlie_stubs::kotlin_model::KotlinMemberInfo::Property(p) => {
                    Some(p.type_parameters.as_slice())
                }
                _ => None,
            })
            .unwrap_or_default();
        self.stub_type_params()
            .iter()
            .map(|tp| {
                let km = kotlin.iter().find(|k| k.name == tp.name);
                TypeParamDecl {
                    name: Name::new(tp.name.as_str()),
                    bounds: tp
                        .bounds
                        .iter()
                        .map(stub_type_ref_to_def_type_ref)
                        .collect(),
                    variance: crate::Variance::Invariant,
                    is_reified: km.is_some_and(|k| k.reified),
                    is_only_input_types: km.is_some_and(|k| {
                        k.annotations
                            .iter()
                            .any(|a| a.class == "kotlin.internal.OnlyInputTypes")
                    }),
                }
            })
            .collect::<Vec<_>>()
            .into()
    }
    /// The declared bounds of the `index`-th method type parameter, resolved
    /// exactly as the declaring class resolves its own class type parameters'
    /// bounds: a bound naming a type variable resolves to no `TypeId` and is
    /// dropped.
    fn type_param_bounds<'db>(&self, db: &'db dyn Db, index: usize) -> Arc<[TypeId<'db>]> {
        let Some(tp) = self.stub_type_params().get(index) else {
            return Arc::from([]);
        };
        tp.bounds
            .iter()
            .filter_map(|b| self.class.resolve_type_ref(db, b))
            .collect::<Vec<_>>()
            .into()
    }
    fn type_param_requires_identity(&self, _db: &dyn Db, index: usize) -> bool {
        self.class
            .stub
            .requires_identity
            .method_type_params
            .iter()
            .any(|&(member, tp)| member == self.member_index && usize::from(tp) == index)
    }
    fn build_members(&self, _db: &dyn Db, _: BuildMembersToken) -> Arc<[MemberDecl]> {
        Arc::from([])
    }
    fn nested_types(&self, _db: &dyn Db) -> Arc<[u32]> {
        Arc::from([])
    }
    fn underlying_type(&self, _db: &dyn Db) -> Option<u32> {
        None
    }
    fn annotations(&self, _db: &dyn Db) -> Arc<[crate::Annotation]> {
        Arc::from([])
    }
    fn source_location(&self, _db: &dyn Db) -> Option<SourceLocation> {
        None
    }
    fn origin(&self) -> DeclOrigin {
        self.origin.clone()
    }
}

/// How a Kotlin function parameter treats a functional argument for inlining
/// and non-local control flow.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum InlineParamKind {
    /// The enclosing function is not `inline`.
    NonInline,
    /// The enclosing function is `inline`, and the parameter is `noinline`.
    Noinline,
    /// The enclosing function is `inline`, and the parameter is `crossinline`.
    Crossinline,
    /// The enclosing function is `inline`, and the parameter is inlined and
    /// allows non-local returns.
    Inline,
}

/// Whether a declared Kotlin parameter `TypeRef` is known syntactically not to
/// be a non-nullable functional type (and therefore cannot be inlined even on
/// an `inline` function without `noinline`).
fn type_ref_is_non_inlinable(ty: &TypeRef, type_params: &[crate::item_tree::TypeParam]) -> bool {
    match ty.unannotated() {
        TypeRef::Primitive(_)
        | TypeRef::Array { .. }
        | TypeRef::Wildcard { .. }
        | TypeRef::Intersection(_)
        | TypeRef::TypeVariable { .. } => true,
        TypeRef::Function { nullable, .. } => *nullable == vlie_types::Nullability::Nullable,
        TypeRef::Named {
            qualifier,
            name,
            nullable,
            ..
        } => {
            *nullable == vlie_types::Nullability::Nullable
                || (qualifier.is_empty() && type_params.iter().any(|tp| tp.name == *name))
        }
        TypeRef::DefinitelyNonNull(inner) => type_ref_is_non_inlinable(inner, type_params),
        TypeRef::Error | TypeRef::Annotated { .. } => false,
    }
}

/// How the 0-based Kotlin value parameter `param_index` of the source function
/// `function` (an extension receiver excluded) treats a functional argument.
/// `None` for an index the function doesn't declare.
pub fn inline_param_kind(
    function: &crate::item_tree::FunctionItem,
    param_index: usize,
) -> Option<InlineParamKind> {
    let param = function.params.get(param_index)?;
    Some(if !function.modifiers.is_inline() {
        InlineParamKind::NonInline
    } else if param.modifiers.contains(Modifiers::NOINLINE) {
        InlineParamKind::Noinline
    } else if type_ref_is_non_inlinable(&param.type_ref, &function.type_params) {
        InlineParamKind::NonInline
    } else if param.modifiers.contains(Modifiers::CROSSINLINE) {
        InlineParamKind::Crossinline
    } else {
        InlineParamKind::Inline
    })
}

/// Whether the 0-based Kotlin value parameter `param_index` of the source
/// function `function` (an extension receiver excluded) is inlined: the
/// function is `inline` and the parameter neither `noinline` nor
/// `crossinline`. `None` for an index the function doesn't declare.
pub fn inline_param(function: &crate::item_tree::FunctionItem, param_index: usize) -> Option<bool> {
    inline_param_kind(function, param_index).map(|kind| kind == InlineParamKind::Inline)
}

/// The parameters of a source method or constructor, as its item declares
/// them. A source parameter's type stays in the item tree, so `type_index`
/// is 0.
fn source_param_decls(params: &[crate::item_tree::ParamItem]) -> Box<[ParamDecl]> {
    params
        .iter()
        .map(|p| ParamDecl {
            name: p.name.clone(),
            type_index: 0,
            has_default: p.has_default(),
            is_vararg: p.modifiers.contains(Modifiers::VARARG),
        })
        .collect()
}

/// The parameters of a top-level function: an extension's receiver first,
/// named as kotlinc names it, then the declared ones, which is how Kotlin
/// resolution matches an extension's receiver against a call's.
fn facade_method_params(function: &crate::item_tree::FunctionItem) -> Box<[ParamDecl]> {
    let receiver = function.receiver_type.as_ref().map(|_| ParamDecl {
        name: Name::new(format!("$this${}", function.name)),
        type_index: 0,
        has_default: false,
        is_vararg: false,
    });
    receiver
        .into_iter()
        .chain(source_param_decls(&function.params))
        .collect()
}

/// The facade class kotlinc compiles a Kotlin source file's top-level
/// declarations into, such as `BoxKt` for `Box.kt` (SPC-0600, REQ-9913).
///
/// Its members are the file's top-level functions and properties, each
/// static, and a member's index is its item's position in the file's item
/// tree, so a `MemberId` on the facade names the top-level declaration.
/// It is the declared view of the facade, which Kotlin resolution reads:
/// each member has its Kotlin name, and an extension takes its receiver as
/// its first parameter. Java reads the facade class of the file's JVM
/// projection instead, with the names kotlinc gives (ADR-0679). The files of
/// one multi-file class are one facade class to Java, each file's facade a
/// part of it, and [`crate::source_facade_parts`] lists them.
///
/// It holds only the file's top-level functions and properties, never its
/// classes, so an edit inside a class of the file leaves the facade equal and
/// Salsa backdates it (ADR-0862).
#[derive(Debug, PartialEq, Eq)]
pub struct SourceFacadeDecl {
    file: FileId,
    /// Each top-level function and property with its index in the file's
    /// items, which is its member index, in ascending order.
    items: Box<[(u32, Item)]>,
    fqn: FqName,
}

impl SourceFacadeDecl {
    fn new(file: FileId, tree: &ItemTree, fqn: FqName) -> Self {
        let items = tree
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| matches!(item, Item::Function(_) | Item::Property(_)))
            .map(|(index, item)| (index as u32, item.clone()))
            .collect();
        Self { file, items, fqn }
    }

    /// The top-level function or property whose member index is `index`.
    fn item(&self, index: u32) -> Option<&Item> {
        let at = self.items.binary_search_by_key(&index, |(i, _)| *i).ok()?;
        Some(&self.items[at].1)
    }
}

impl DeclProvider for SourceFacadeDecl {
    fn fqn(&self, _db: &dyn Db) -> FqName {
        self.fqn.clone()
    }
    fn kind(&self, _db: &dyn Db) -> DeclKind {
        DeclKind::Class
    }
    fn visibility(&self, _db: &dyn Db) -> Visibility {
        Visibility::Public
    }
    fn modifiers(&self, _db: &dyn Db) -> Modifiers {
        Modifiers::FINAL
    }
    fn type_params(&self, _db: &dyn Db) -> Arc<[TypeParamDecl]> {
        Arc::from([])
    }
    fn build_members(&self, _db: &dyn Db, _: BuildMembersToken) -> Arc<[MemberDecl]> {
        let mut decls = Vec::new();
        for &(member_index, ref item) in self.items.iter() {
            match item {
                crate::item_tree::Item::Function(f) => decls.push(MemberDecl {
                    name: f.name.clone(),
                    kind: MemberDeclKind::Method {
                        params: facade_method_params(f),
                        return_type_index: 0,
                        receiver_type_index: f.receiver_type.as_ref().map(|_| 0),
                        is_default: false,
                    },
                    visibility: f.visibility,
                    modifiers: f.modifiers | Modifiers::STATIC,
                    annotations: f.annotations.clone(),
                    member_index,
                    source_location: Some(SourceLocation {
                        file: self.file,
                        ast_id: f.ast_id,
                    }),
                    setter_visibility: None,
                }),
                crate::item_tree::Item::Property(p) => decls.push(MemberDecl {
                    name: p.name.clone(),
                    kind: MemberDeclKind::Property {
                        type_index: 0,
                        is_var: p.is_var,
                        has_custom_getter: p.accessors.iter().any(|a| !a.setter && a.has_body),
                        has_custom_setter: p.accessors.iter().any(|a| a.setter && a.has_body),
                        has_delegate: p.has_delegate,
                        receiver_type_index: p.receiver_type.as_ref().map(|_| 0),
                    },
                    visibility: p.visibility,
                    modifiers: p.modifiers | Modifiers::STATIC,
                    annotations: p.annotations.clone(),
                    member_index,
                    source_location: Some(SourceLocation {
                        file: self.file,
                        ast_id: p.ast_id,
                    }),
                    setter_visibility: p.setter_visibility,
                }),
                _ => {}
            }
        }
        Arc::from(decls)
    }
    fn member_param_count(&self, _db: &dyn Db, member_index: u32) -> Option<usize> {
        match self.item(member_index)? {
            crate::item_tree::Item::Function(f) => {
                Some(f.params.len() + usize::from(f.receiver_type.is_some()))
            }
            _ => None,
        }
    }
    fn member_inline_param_kind(
        &self,
        _db: &dyn Db,
        member_index: u32,
        param_index: usize,
    ) -> Option<InlineParamKind> {
        match self.item(member_index)? {
            crate::item_tree::Item::Function(f) => inline_param_kind(f, param_index),
            _ => None,
        }
    }
    fn member_declares_type_params(&self, _db: &dyn Db, member_index: u32) -> bool {
        matches!(
            self.item(member_index),
            Some(crate::item_tree::Item::Function(f)) if !f.type_params.is_empty()
        )
    }
    fn nested_types(&self, _db: &dyn Db) -> Arc<[u32]> {
        Arc::from([])
    }
    fn is_kotlin_file_facade(&self, _db: &dyn Db) -> bool {
        true
    }
    fn underlying_type(&self, _db: &dyn Db) -> Option<u32> {
        None
    }
    fn annotations(&self, _db: &dyn Db) -> Arc<[crate::Annotation]> {
        Arc::from([])
    }
    fn member_kotlin_api_availability(
        &self,
        db: &dyn Db,
        member_index: u32,
    ) -> KotlinApiAvailability {
        match self.item(member_index) {
            Some(crate::item_tree::Item::Function(f)) => {
                kotlin_api::source_api_availability(db, self.file, &f.annotations)
            }
            Some(crate::item_tree::Item::Property(p)) => {
                kotlin_api::source_property_api_availability(
                    db,
                    self.file,
                    &p.annotations,
                    &p.accessors,
                )
            }
            _ => KotlinApiAvailability::ALWAYS,
        }
    }
    fn source_location(&self, _db: &dyn Db) -> Option<SourceLocation> {
        None
    }
    fn origin(&self) -> DeclOrigin {
        DeclOrigin::Source(self.file)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct BytecodeTypeDecl {
    pub stub: Arc<vlie_stubs::ClassStub>,
    pub origin: DeclOrigin,
    /// The copy of the class `stub` was read from (ADR-0571).
    pub copy: vlie_stubs::ClassLocation,
    /// The compilation viewing this bytecode class, when read via
    /// `type_decl_in` / `type_decl_from` (BUG-1028).
    pub compilation: Option<crate::CompilationView>,
    /// Whether this declaration exposes the Java/JVM source member view.
    pub java_view: bool,
}

impl BytecodeTypeDecl {
    /// [`TypeDecl::same_supertype_walk`] for two class-file copies.
    fn same_supertype_walk(&self, db: &dyn Db, other: &Self) -> bool {
        let (a, b) = (&*self.stub, &*other.stub);
        // Full stub references include generic arguments and the entire
        // chain of enclosing types used for nested generic supertypes.
        self.kind(db) == other.kind(db)
            && self.modifiers(db).contains(Modifiers::STATIC)
                == other.modifiers(db).contains(Modifiers::STATIC)
            && a.is_inner == b.is_inner
            && a.unreadable.is_some() == b.unreadable.is_some()
            && self.effective_scope_defaults(db).0 == other.effective_scope_defaults(db).0
            && a.type_params == b.type_params
            && a.superclass == b.superclass
            && a.interfaces == b.interfaces
            && a.kotlin_info.as_ref().map(|info| &info.supertypes)
                == b.kotlin_info.as_ref().map(|info| &info.supertypes)
    }

    /// Effective `(nullability_default, nullability_default_annotation,
    /// params_default_annotation)` composed outermost-to-innermost across
    /// `module-info` -> `<pkg>.package-info` -> enclosing outer classes ->
    /// `self` within the same archive, so an inner `@NullUnmarked` cancels an
    /// outer `@NullMarked` and an inner `@NullMarked` re-enables it.
    fn effective_scope_defaults(
        &self,
        db: &dyn Db,
    ) -> (vlie_stubs::Nullability, Option<SmolStr>, Option<SmolStr>) {
        if self.stub.kotlin_info.is_some() {
            return (self.stub.nullability_default, None, None);
        }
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
                let pkg_info = format!("{pkg}.package-info");
                apply_fqn(&pkg_info);
            }
            // Follow actual class-file lexical-owner metadata (`enclosing_class`
            // from `InnerClasses` / `EnclosingMethod`) rather than splitting on
            // `$`, so top-level classes legally named `Outer$Helper` never
            // inherit `Outer`'s `@NullMarked` default. Guard against cycles in
            // malformed class files.
            let mut enclosing_stubs: Vec<Arc<vlie_stubs::ClassStub>> = Vec::new();
            let mut seen_owners: rustc_hash::FxHashSet<SmolStr> = rustc_hash::FxHashSet::default();
            seen_owners.insert(self.stub.fqn.clone());
            let mut cur_owner = self.stub.enclosing_class.clone();
            while let Some(owner_fqn) = cur_owner {
                if !seen_owners.insert(owner_fqn.clone()) {
                    break;
                }
                let Some(path) = index.class_path_for(owner_fqn.as_str()) else {
                    break;
                };
                let interned = vlie_salsa::InternedPath::new(db, SmolStr::new(path));
                let Some(owner_stub) = vlie_stubs::lookup_class_stub(db, jar_id, interned) else {
                    break;
                };
                cur_owner = owner_stub.enclosing_class.clone();
                enclosing_stubs.push(owner_stub);
            }
            for owner_stub in enclosing_stubs.iter().rev() {
                apply(owner_stub, &mut null_def, &mut null_ann, &mut params_ann);
            }
        }

        apply(&self.stub, &mut null_def, &mut null_ann, &mut params_ann);
        (null_def, null_ann, params_ann)
    }

    /// The nullability every type reference in this declaration's own
    /// signatures carries. A JVM signature has none, so bytecode is platform;
    /// a `.kotlin_builtins` declaration is Kotlin source-level, where a type
    /// is non-null unless written `T?`, and a `@NullMarked` scope (class,
    /// enclosing class, package, or module) makes unannotated Java bytecode
    /// types non-null unless overridden by `@NullUnmarked`.
    fn default_nullability(&self, db: &dyn Db) -> crate::item_tree::Nullability {
        match self.effective_scope_defaults(db).0 {
            vlie_stubs::Nullability::NonNull => crate::item_tree::Nullability::NotNull,
            vlie_stubs::Nullability::Nullable => crate::item_tree::Nullability::Nullable,
            vlie_stubs::Nullability::Unknown => crate::item_tree::Nullability::Unknown,
        }
    }

    /// Whether `self` or any classpath copy of `pkg.outer` lives in a JDK
    /// platform archive (`modules`, `ct.sym`, or `rt.jar`).
    ///
    /// Platform classes resolve on the classpath before workspace source so an
    /// unrelated workspace super-source (such as GWT's `java.util.AbstractList`)
    /// never hijacks a JDK supertype. Non-platform library class references
    /// resolve source-first (matching `resolve_type_id_from`, `named_type_ref`,
    /// and the interim rule of ADR-0621 / SPC-0740) so a shaded dependency jar
    /// never splits identity with a workspace source type of the same name.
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
            outer.to_string()
        } else {
            format!("{pkg}.{outer}")
        };
        let index = vlie_stubs::classpath_class_index(db, classpath);
        index.copies(&fqn).any(|copy| {
            jars.get(copy.jar_index as usize)
                .is_some_and(|entry| entry.jdk_platform)
        })
    }

    fn resolve_type_ref<'db>(
        &self,
        db: &'db dyn Db,
        type_ref: &vlie_stubs::TypeRef,
    ) -> Option<TypeId<'db>> {
        let fqn_str = match type_ref {
            vlie_stubs::TypeRef::Single(name) => name.as_str(),
            // Only the base name is needed to resolve a supertype's `TypeId`
            // here (its own type arguments are re-derived and substituted
            // separately by `parameterized_supertypes`).
            vlie_stubs::TypeRef::Generic { base, .. } => base.as_str(),
            vlie_stubs::TypeRef::Array { .. } | vlie_stubs::TypeRef::TypeVariable(_) => {
                return None;
            }
        };
        let (pkg, simple) = split_stub_fqn(fqn_str);
        // A nested class's binary name keeps its enclosing classes joined by
        // `$` (`Map$Entry`), unlike a dotted source-level reference
        // (`Map.Entry`) — resolving the whole `$`-joined string as one flat
        // simple name mints a `TypeId` with a single-segment `class_path`
        // (`["Map$Entry"]`), distinct from the multi-segment `class_path`
        // (`["Map", "Entry"]`) a source-side dotted reference to the
        // identical class resolves to. Two `TypeId`s naming the same real
        // class then never compare equal, breaking nominal-subtype walks
        // that need to match a bytecode `implements`/`extends` entry against
        // a source-resolved target (`AbstractMap.SimpleEntry` implementing
        // `Map.Entry` never matched a declared `Map.Entry` variable type —
        // spurious `J08001`). Mirrors `named_type_ref`'s identical `$`-split
        // fix for member/field type references; walk each further segment
        // via its declared member types instead of `resolve_type_id`'s flat
        // (package, name) lookup, so this converges on the same canonical
        // `TypeId` the source-side nested-type path resolves to.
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
    fn supertypes<'db>(&self, db: &'db dyn Db) -> DirectSupertypes<'db> {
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
    fn supertype_ref<'db>(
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
    fn restored_supertype(&self, written: &vlie_stubs::TypeRef) -> Option<vlie_stubs::TypeRef> {
        kotlin_types::restore_erased_supertype(&self.stub, written)
    }

    /// Read a signature's argument list with the Kotlin type that states its
    /// nullness and function shape. Enclosing type argument lists use the
    /// same reader as the supertype's own list.
    fn resolve_supertype_arguments<'db>(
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
    /// Bar<X, Y>`'s `X`/`Y`) to a [`SupertypeTypeArg`] — the bytecode
    /// counterpart of `supertype_type_args_from_refs`. `own_param_names` are
    /// this class's own declared type-parameter names, in order.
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
                return SupertypeTypeArg::OwnTypeParam(idx as u16);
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

pub(crate) fn split_stub_fqn(fqn: &str) -> (&str, &str) {
    match fqn.rfind('.') {
        Some(dot) => (&fqn[..dot], &fqn[dot + 1..]),
        None => ("", fqn),
    }
}

/// The member-name segments of a JVM binary class name. A dollar sign is
/// also legal in an identifier (JLS 3.8); leading, trailing and consecutive
/// dollars cannot delimit an empty member name. Keep them in their written
/// identifier so class-file references and explicit imports agree.
pub(crate) fn binary_class_segments(simple: &str) -> smallvec::SmallVec<[&str; 2]> {
    let bytes = simple.as_bytes();
    let mut segments = smallvec::SmallVec::new();
    let mut start = 0;
    for (index, &byte) in bytes.iter().enumerate() {
        if byte == b'$'
            && index > 0
            && index + 1 < bytes.len()
            && bytes[index - 1] != b'$'
            && bytes[index + 1] != b'$'
        {
            segments.push(&simple[start..index]);
            start = index + 1;
        }
    }
    segments.push(&simple[start..]);
    segments
}

fn stub_fqn_to_def_fqn(fqn: &str) -> FqName {
    let (pkg, simple) = split_stub_fqn(fqn);
    FqName::new(SmolStr::new(pkg), Box::new([SmolStr::new(simple)]))
}

fn map_stub_visibility(v: vlie_stubs::Visibility) -> Visibility {
    match v {
        vlie_stubs::Visibility::Public => Visibility::Public,
        vlie_stubs::Visibility::Internal => Visibility::Internal,
        vlie_stubs::Visibility::Protected => Visibility::Protected,
        vlie_stubs::Visibility::Package => Visibility::PackagePrivate,
        vlie_stubs::Visibility::Private => Visibility::Private,
    }
}

/// The def-level nullability a member stub states for one of its types,
/// or `None` when it states none and the class default applies.
fn stated_nullability(n: vlie_stubs::MemberNullability) -> Option<crate::item_tree::Nullability> {
    match n {
        vlie_stubs::MemberNullability::NonNull => Some(crate::item_tree::Nullability::NotNull),
        vlie_stubs::MemberNullability::Nullable => Some(crate::item_tree::Nullability::Nullable),
        vlie_stubs::MemberNullability::Unknown | vlie_stubs::MemberNullability::Checked => None,
    }
}

/// `ty` with its own, outermost nullability set to `nullable`; the types
/// inside it keep theirs.
fn with_top_level_nullability(mut ty: TypeRef, nullable: crate::item_tree::Nullability) -> TypeRef {
    match ty.unannotated_mut() {
        TypeRef::Named { nullable: n, .. }
        | TypeRef::TypeVariable { nullable: n, .. }
        | TypeRef::Function { nullable: n, .. } => *n = nullable,
        _ => {}
    }
    ty
}

/// A Kotlin declaration-site variance as the def model's.
fn map_kotlin_variance(v: vlie_stubs::KotlinVariance) -> crate::Variance {
    match v {
        vlie_stubs::KotlinVariance::Invariant => crate::Variance::Invariant,
        vlie_stubs::KotlinVariance::In => crate::Variance::Contravariant,
        vlie_stubs::KotlinVariance::Out => crate::Variance::Covariant,
    }
}

fn map_stub_kind(
    kind: vlie_stubs::ClassKind,
    kotlin_info: Option<&vlie_stubs::KotlinClassInfo>,
) -> DeclKind {
    if let Some(ki) = kotlin_info {
        if ki.is_value {
            return DeclKind::ValueClass;
        }
        if ki.is_fun {
            return DeclKind::FunInterface;
        }
        return match ki.kind {
            vlie_stubs::KotlinClassKind::Interface => DeclKind::Interface,
            vlie_stubs::KotlinClassKind::AnnotationClass => DeclKind::AnnotationDecl,
            vlie_stubs::KotlinClassKind::EnumClass => DeclKind::Enum,
            vlie_stubs::KotlinClassKind::Object => DeclKind::Object,
            vlie_stubs::KotlinClassKind::CompanionObject => DeclKind::CompanionObject,
            vlie_stubs::KotlinClassKind::EnumEntry => DeclKind::Enum,
            vlie_stubs::KotlinClassKind::Class => DeclKind::Class,
        };
    }
    match kind {
        vlie_stubs::ClassKind::Class => DeclKind::Class,
        vlie_stubs::ClassKind::Interface => DeclKind::Interface,
        vlie_stubs::ClassKind::Enum => DeclKind::Enum,
        vlie_stubs::ClassKind::Annotation => DeclKind::AnnotationDecl,
        vlie_stubs::ClassKind::Object => DeclKind::Object,
    }
}

fn map_stub_modality(m: vlie_stubs::Modality) -> Modifiers {
    match m {
        vlie_stubs::Modality::Abstract => Modifiers::ABSTRACT,
        vlie_stubs::Modality::Final => Modifiers::FINAL,
        vlie_stubs::Modality::Sealed => Modifiers::SEALED,
        vlie_stubs::Modality::Open | vlie_stubs::Modality::Concrete => Modifiers::EMPTY,
    }
}

/// Convert the annotation facts a Kotlin binary declares into item-tree facts.
fn decoded_annotations(
    annotations: &[vlie_stubs::kotlin_model::KotlinAnnotation],
) -> Box<[Annotation]> {
    use vlie_stubs::kotlin_model::KotlinAnnotationValue as Value;
    annotations
        .iter()
        .map(|annotation| {
            let (package, simple) = annotation
                .class
                .rsplit_once('.')
                .unwrap_or(("", annotation.class.as_str()));
            Annotation {
                name: Name::new(simple),
                qualifier: (!package.is_empty())
                    .then(|| package.split('.').map(Name::new).collect()),
                arguments: annotation
                    .arguments
                    .iter()
                    .map(|(name, value)| crate::AnnotationArgument {
                        name: Some(Name::new(name.as_str())),
                        enum_constant: match value {
                            Value::Enum { entry, .. } => Some(Name::new(entry.as_str())),
                            _ => None,
                        },
                        class_literal: match value {
                            Value::Class {
                                class,
                                array_dimensions: 0,
                            } => Some(class.split('.').map(Name::new).collect()),
                            _ => None,
                        },
                        boolean: match value {
                            Value::Boolean(value) => Some(*value),
                            _ => None,
                        },
                        string_value: match value {
                            Value::String(value) => Some(value.clone()),
                            _ => None,
                        },
                        number: None,
                        elements: None,
                        annotation: None,
                    })
                    .collect(),
                use_site: None,
            }
        })
        .collect()
}

fn map_stub_member(ms: &vlie_stubs::MemberStub, member_index: u32) -> MemberDecl {
    use vlie_stubs::MemberKind;
    let name = Name::new(ms.name.as_str());
    let visibility = map_stub_visibility(ms.visibility);
    use vlie_stubs::kotlin_model::{KotlinModifiers as K, KotlinVisibility as V};
    let mut modifiers = map_stub_modality(ms.modality);
    let function = ms.kotlin_info.as_ref().and_then(|info| info.function());
    let property = ms.kotlin_info.as_ref().and_then(|info| info.property());
    let constructor = ms.kotlin_info.as_ref().and_then(|info| info.constructor());
    // The class file of an `open val` doesn't keep a subclass from
    // overriding it, which a smart cast reads.
    if property.is_some_and(|p| p.modality == vlie_stubs::kotlin_model::KotlinModality::Open) {
        modifiers |= Modifiers::OPEN;
    }
    if let Some(flags) = function
        .map(|f| f.modifiers)
        .or_else(|| property.map(|p| p.modifiers))
    {
        for (flag, modifier) in [
            (K::SUSPEND, Modifiers::SUSPEND),
            (K::OPERATOR, Modifiers::OPERATOR),
            (K::INFIX, Modifiers::INFIX),
            (K::INLINE, Modifiers::INLINE),
            (K::TAILREC, Modifiers::TAILREC),
            (K::EXTERNAL, Modifiers::EXTERNAL),
            (K::EXPECT, Modifiers::EXPECT),
        ] {
            if flags.contains(flag) {
                modifiers |= modifier;
            }
        }
    }
    let params = || {
        function
            .map(|f| f.value_parameters.as_slice())
            .or_else(|| constructor.map(|c| c.value_parameters.as_slice()))
            .unwrap_or_default()
            .iter()
            .enumerate()
            .map(|(index, p)| ParamDecl {
                name: Name::new(p.name.as_str()),
                type_index: index as u32,
                has_default: p.declares_default,
                is_vararg: p.vararg_element_type.is_some(),
            })
            .collect()
    };
    let setter_visibility = property
        .and_then(|p| p.setter.as_ref())
        .map(|a| match a.visibility {
            V::Public => Visibility::Public,
            V::Internal => Visibility::Internal,
            V::Protected => Visibility::Protected,
            V::Private | V::PrivateToThis | V::Local => Visibility::Private,
        });
    let kind = match &ms.kind {
        MemberKind::Method {
            is_static,
            is_default,
            is_vararg,
        } => {
            if *is_static {
                modifiers |= Modifiers::STATIC;
            }
            // `ACC_VARARGS` is a *method* flag on the JVM, where a source
            // declaration marks the trailing parameter instead. Both reach
            // consumers through `Modifiers`, so a caller asking "is this
            // candidate variable-arity" gets one answer for either origin.
            if *is_vararg {
                modifiers |= Modifiers::VARARG;
            }
            if function.is_some_and(|f| f.modifiers.contains(vlie_stubs::KotlinModifiers::INLINE)) {
                modifiers |= Modifiers::INLINE;
            }
            MemberDeclKind::Method {
                params: params(),
                return_type_index: 0,
                receiver_type_index: function.and_then(|f| f.receiver.as_ref()).map(|_| 0),
                is_default: *is_default,
            }
        }
        MemberKind::Constructor { is_vararg } => {
            if *is_vararg {
                modifiers |= Modifiers::VARARG;
            }
            if function.is_some_and(|f| f.modifiers.contains(vlie_stubs::KotlinModifiers::INLINE)) {
                modifiers |= Modifiers::INLINE;
            }
            MemberDeclKind::Constructor {
                params: params(),
                is_primary: constructor.is_some_and(|c| !c.is_secondary),
            }
        }
        MemberKind::Field {
            is_static,
            is_volatile,
        } => {
            if *is_static {
                modifiers |= Modifiers::STATIC;
            }
            if *is_volatile {
                modifiers |= Modifiers::VOLATILE;
            }
            MemberDeclKind::Field {
                type_index: 0,
                is_const: false,
            }
        }
        MemberKind::EnumConstant => MemberDeclKind::EnumConstant {
            ordinal: member_index,
            class_type_index: None,
        },
        // A Kotlin property from `@Metadata` reaches the declaration model as
        // a property, as a source property does (REQ-9890). Every property
        // reads, and a `var` writes, whatever the class file names its JVM
        // accessors; those stay members of their own for Java callers.
        MemberKind::Property {
            is_static,
            is_var,
            is_const,
            is_lateinit,
            ..
        } => {
            if *is_static {
                modifiers |= Modifiers::STATIC;
            }
            if *is_const {
                modifiers |= Modifiers::CONST;
            }
            if *is_lateinit {
                modifiers |= Modifiers::LATEINIT;
            }
            MemberDeclKind::Property {
                type_index: 0,
                is_var: *is_var,
                has_custom_getter: property
                    .and_then(|p| p.getter.as_ref())
                    .is_some_and(|a| a.is_not_default),
                has_custom_setter: property
                    .and_then(|p| p.setter.as_ref())
                    .is_some_and(|a| a.is_not_default),
                has_delegate: property.is_some_and(|p| p.modifiers.contains(K::DELEGATED)),
                receiver_type_index: property.and_then(|p| p.receiver.as_ref()).map(|_| 0),
            }
        }
    };
    let member_annotations: Box<[Annotation]> = if let Some(property) = property {
        let mut combined = property.annotations.clone();
        if let Some(getter) = &property.getter {
            for ann in &getter.annotations {
                if !combined.iter().any(|existing| existing.class == ann.class) {
                    combined.push(ann.clone());
                }
            }
        }
        decoded_annotations(&combined)
    } else {
        decoded_annotations(
            function
                .map(|f| f.annotations.as_slice())
                .or_else(|| constructor.map(|c| c.annotations.as_slice()))
                .unwrap_or_default(),
        )
    };
    MemberDecl {
        name,
        kind,
        visibility,
        modifiers,
        annotations: member_annotations,
        member_index,
        source_location: None,
        setter_visibility,
    }
}

impl DeclProvider for BytecodeTypeDecl {
    fn fqn(&self, _db: &dyn Db) -> FqName {
        stub_fqn_to_def_fqn(&self.stub.fqn)
    }

    fn with_compilation(&self, compilation: crate::CompilationView) -> Option<TypeDeclKind> {
        Some(TypeDeclKind::Bytecode(BytecodeTypeDecl {
            stub: Arc::clone(&self.stub),
            origin: self.origin.clone(),
            copy: self.copy.clone(),
            compilation: Some(compilation),
            java_view: self.java_view,
        }))
    }

    fn references_workspace_type(&self, index: &crate::TypeIndex<'_>) -> bool {
        fn stub_type_ref_shadowed(ty: &vlie_stubs::TypeRef, index: &crate::TypeIndex<'_>) -> bool {
            match ty {
                vlie_stubs::TypeRef::Single(fqn) => {
                    let (pkg, simple) = split_stub_fqn(fqn);
                    let segments = binary_class_segments(simple);
                    let outer = segments.first().copied().unwrap_or(simple);
                    !index.lookup(pkg, outer).is_empty()
                }
                vlie_stubs::TypeRef::Generic { base, args, outer } => {
                    let (pkg, simple) = split_stub_fqn(base);
                    let segments = binary_class_segments(simple);
                    let outer_name = segments.first().copied().unwrap_or(simple);
                    !index.lookup(pkg, outer_name).is_empty()
                        || outer
                            .as_deref()
                            .is_some_and(|o| stub_type_ref_shadowed(o, index))
                        || args.iter().any(|arg| match arg {
                            vlie_stubs::TypeArg::Type(t)
                            | vlie_stubs::TypeArg::SuperWildcard { bound: t } => {
                                stub_type_ref_shadowed(t, index)
                            }
                            vlie_stubs::TypeArg::Wildcard { bound: Some(t) } => {
                                stub_type_ref_shadowed(t, index)
                            }
                            vlie_stubs::TypeArg::Wildcard { bound: None } => false,
                        })
                }
                vlie_stubs::TypeRef::Array { inner, .. } => stub_type_ref_shadowed(inner, index),
                vlie_stubs::TypeRef::TypeVariable(_) => false,
            }
        }
        self.stub
            .superclass
            .iter()
            .chain(self.stub.interfaces.iter())
            .chain(self.stub.permitted_subclasses.iter())
            .chain(self.stub.type_params.iter().flat_map(|tp| tp.bounds.iter()))
            .any(|t| stub_type_ref_shadowed(t, index))
            || self
                .stub
                .superclass
                .iter()
                .chain(self.stub.interfaces.iter())
                .filter_map(|written| self.restored_supertype(written))
                .any(|ty| stub_type_ref_shadowed(&ty, index))
    }

    fn member_param_count(&self, _db: &dyn Db, member_index: u32) -> Option<usize> {
        Some(
            self.stub
                .members
                .get(member_index as usize)?
                .signature
                .param_types
                .len(),
        )
    }

    fn member_declares_type_params(&self, _db: &dyn Db, member_index: u32) -> bool {
        self.stub
            .members
            .get(member_index as usize)
            .is_some_and(|member| !member.signature.type_params.is_empty())
    }

    fn kind(&self, _db: &dyn Db) -> DeclKind {
        map_stub_kind(self.stub.kind, self.stub.kotlin_info.as_ref())
    }

    fn visibility(&self, _db: &dyn Db) -> Visibility {
        map_stub_visibility(self.stub.visibility)
    }

    fn modifiers(&self, _db: &dyn Db) -> Modifiers {
        let modifiers = map_stub_modality(self.stub.modality);
        // A Kotlin class file records `sealed` in its metadata, and lists
        // what it permits only when compiled for a JVM that reads the list.
        let kotlin_sealed =
            self.stub.kotlin_info.as_ref().is_some_and(|info| {
                info.modality == vlie_stubs::kotlin_model::KotlinModality::Sealed
            });
        if self.stub.permitted_subclasses.is_empty() && !kotlin_sealed {
            modifiers
        } else {
            modifiers | Modifiers::SEALED
        }
    }

    fn is_inner_class(&self, _db: &dyn Db) -> bool {
        self.stub.is_inner
    }

    fn is_anonymous_class(&self, _db: &dyn Db) -> bool {
        self.stub.is_anonymous
    }

    fn is_value_based(&self, _db: &dyn Db) -> bool {
        self.stub.value_based
    }

    fn type_param_requires_identity(&self, _db: &dyn Db, index: usize) -> bool {
        self.stub
            .requires_identity
            .type_params
            .iter()
            .any(|&tp| usize::from(tp) == index)
    }

    fn member_param_requires_identity(
        &self,
        _db: &dyn Db,
        member_index: u32,
        param: usize,
    ) -> bool {
        self.stub
            .requires_identity
            .params
            .iter()
            .any(|&(member, p)| member == member_index && usize::from(p) == param)
    }

    fn profile(&self, _db: &dyn Db) -> Option<u8> {
        self.stub.profile
    }

    fn is_documented(&self, _db: &dyn Db) -> bool {
        self.stub.documented
    }

    fn class_file_targets(&self, _db: &dyn Db) -> Option<Vec<SmolStr>> {
        self.stub.annotation_targets.clone()
    }

    fn class_file_annotations(&self, _db: &dyn Db) -> &[SmolStr] {
        &self.stub.class_annotations
    }

    fn deprecation(&self, _db: &dyn Db) -> vlie_stubs::Deprecation {
        self.stub.deprecation
    }

    fn member_deprecation(&self, _db: &dyn Db, member_index: u32) -> vlie_stubs::Deprecation {
        self.stub
            .members
            .get(member_index as usize)
            .map_or(vlie_stubs::Deprecation::None, |m| m.deprecation)
    }

    fn member_safe_varargs(&self, _db: &dyn Db, member_index: u32) -> bool {
        self.stub.safe_varargs_members.contains(&member_index)
    }

    fn member_polymorphic_signature(&self, _db: &dyn Db, member_index: u32) -> bool {
        self.stub
            .members
            .get(member_index as usize)
            .is_some_and(|m| m.polymorphic_signature)
    }

    fn preview_api(&self, _db: &dyn Db) -> vlie_stubs::PreviewApi {
        self.stub.preview
    }

    fn rejected_at(&self, _db: &dyn Db, versions: &vlie_common::TargetVersions) -> Option<SmolStr> {
        self.stub.rejected_at(versions)
    }

    fn read_notes(&self, _db: &dyn Db) -> Option<vlie_stubs::ReadNotes> {
        Some(self.stub.read_notes.clone())
    }

    fn member_preview_api(&self, _db: &dyn Db, member_index: u32) -> vlie_stubs::PreviewApi {
        self.stub
            .members
            .get(member_index as usize)
            .map_or(vlie_stubs::PreviewApi::None, |m| m.preview)
    }

    fn member_restricted(&self, _db: &dyn Db, member_index: u32) -> bool {
        self.stub
            .members
            .get(member_index as usize)
            .is_some_and(|m| m.restricted)
    }

    /// A permitted class the classpath doesn't hold is left out, so a switch
    /// has one subtype fewer to cover; a source class that extends the type
    /// always resolves, so it is never missing from the list.
    fn record_component_type_refs(&self, db: &dyn Db) -> Option<Box<[TypeRef]>> {
        if self.stub.record_components.is_empty() {
            return None;
        }
        let nullable = self.default_nullability(db);
        Some(
            self.stub
                .record_components
                .iter()
                .map(|(_, t)| stub_type_ref_to_def_type_ref_with(t, nullable))
                .collect(),
        )
    }

    fn permitted_subtypes<'db>(&self, db: &'db dyn Db) -> Option<Arc<[TypeId<'db>]>> {
        if self.stub.permitted_subclasses.is_empty() {
            return None;
        }
        Some(
            self.stub
                .permitted_subclasses
                .iter()
                .filter_map(|t| self.resolve_type_ref(db, t))
                .collect(),
        )
    }

    /// A Kotlin class's type parameters keep the declaration-site variance
    /// its metadata states (`List<out E>`), which a JVM signature has no
    /// way to write.
    fn type_params(&self, _db: &dyn Db) -> Arc<[TypeParamDecl]> {
        let kotlin = self
            .stub
            .kotlin_info
            .as_ref()
            .map(|ki| ki.type_parameters.as_slice())
            .unwrap_or_default();
        let params: Vec<TypeParamDecl> = self
            .stub
            .type_params
            .iter()
            .map(|tp| TypeParamDecl {
                name: Name::new(tp.name.as_str()),
                bounds: tp
                    .bounds
                    .iter()
                    .map(stub_type_ref_to_def_type_ref)
                    .collect(),
                variance: kotlin
                    .iter()
                    .find(|k| k.name == tp.name)
                    .map_or(crate::Variance::Invariant, |k| {
                        map_kotlin_variance(k.variance)
                    }),
                is_reified: false,
                is_only_input_types: kotlin.iter().find(|k| k.name == tp.name).is_some_and(|k| {
                    k.annotations
                        .iter()
                        .any(|a| a.class == "kotlin.internal.OnlyInputTypes")
                }),
            })
            .collect();
        Arc::from(params)
    }

    /// The declared bounds of the `index`-th class type parameter
    /// (`EnumSet<E extends Enum<E>>`'s `Enum`).
    ///
    /// The class-file signature attribute carries these and `vlie-stubs` parses
    /// them, but the default `DeclProvider` implementation returns nothing, so
    /// every bytecode type parameter read as unbounded. That silently defeats
    /// each consumer that asks a parameter what it guarantees — most visibly
    /// JLS §5.1.10 capture conversion, which resolves a wildcard argument to
    /// the parameter's own bound and so gave `EnumSet<?>.iterator()` the type
    /// `Iterator<Object>` instead of `Iterator<Enum<?>>`.
    ///
    /// A bound naming a *type variable* (`<T, U extends T>`) resolves to no
    /// `TypeId` and is dropped here, matching the source provider, which
    /// reports those separately through `type_param_bound_vars`.
    fn type_param_bounds<'db>(&self, db: &'db dyn Db, index: usize) -> Arc<[TypeId<'db>]> {
        let Some(tp) = self.stub.type_params.get(index) else {
            return Arc::from([]);
        };
        let ids: Vec<TypeId<'db>> = tp
            .bounds
            .iter()
            .filter_map(|b| self.resolve_type_ref(db, b))
            .collect();
        Arc::from(ids)
    }

    fn superclass(&self) -> Option<TypeRef> {
        self.stub
            .superclass
            .as_ref()
            .map(stub_type_ref_to_def_type_ref)
    }

    fn interfaces(&self) -> Box<[TypeRef]> {
        self.stub
            .interfaces
            .iter()
            .map(stub_type_ref_to_def_type_ref)
            .collect()
    }

    fn supertype_type_args<'db>(
        &self,
        db: &'db dyn Db,
        supertype: TypeId<'db>,
    ) -> Arc<[SupertypeTypeArg<'db>]> {
        let own_param_names: Vec<&str> = self
            .stub
            .type_params
            .iter()
            .map(|tp| tp.name.as_str())
            .collect();
        let Some(written) = self.supertype_ref(db, supertype) else {
            return Arc::from([]);
        };
        let metadata_projection = (!self.java_view)
            .then(|| self.restored_supertype(written))
            .flatten();
        let vlie_stubs::TypeRef::Generic { base, args, .. } =
            metadata_projection.as_ref().unwrap_or(written)
        else {
            return Arc::from([]);
        };
        let metadata = kotlin_types::declared_supertype(&self.stub, base);
        self.resolve_supertype_arguments(db, &own_param_names, args, metadata)
    }

    fn supertype_enclosing_type_args<'db>(
        &self,
        db: &'db dyn Db,
        supertype: TypeId<'db>,
    ) -> Arc<[Arc<[SupertypeTypeArg<'db>]>]> {
        let own_param_names: Vec<&str> = self
            .stub
            .type_params
            .iter()
            .map(|tp| tp.name.as_str())
            .collect();
        let Some(written) = self.supertype_ref(db, supertype) else {
            return Arc::from([]);
        };
        let metadata_projection = (!self.java_view)
            .then(|| self.restored_supertype(written))
            .flatten();
        let vlie_stubs::TypeRef::Generic { base, outer, .. } =
            metadata_projection.as_ref().unwrap_or(written)
        else {
            return Arc::from([]);
        };
        let mut metadata_outer =
            kotlin_types::declared_supertype(&self.stub, base).and_then(|ty| ty.outer.as_deref());
        std::iter::successors(outer.as_deref(), |level| match level {
            vlie_stubs::TypeRef::Generic { outer, .. } => outer.as_deref(),
            _ => None,
        })
        .map(|level| {
            let metadata = metadata_outer;
            metadata_outer = metadata.and_then(|ty| ty.outer.as_deref());
            match level {
                vlie_stubs::TypeRef::Generic { args, .. } => {
                    self.resolve_supertype_arguments(db, &own_param_names, args, metadata)
                }
                _ => Arc::from([]),
            }
        })
        .collect()
    }

    fn build_members(&self, _db: &dyn Db, _: BuildMembersToken) -> Arc<[MemberDecl]> {
        let members: Vec<MemberDecl> = self
            .stub
            .members
            .iter()
            .enumerate()
            .filter(|(_, member)| !self.java_view || !member.kotlin_only)
            .map(|(i, ms)| map_stub_member(ms, i as u32))
            .collect();
        Arc::from(members)
    }

    fn nested_types(&self, _db: &dyn Db) -> Arc<[u32]> {
        Arc::from([])
    }

    fn companion_object_name(&self, _db: &dyn Db) -> Option<Name> {
        self.stub
            .kotlin_info
            .as_ref()?
            .companion_object_name
            .as_ref()
            .map(|n| Name::new(n.as_str()))
    }

    fn companion_fact(&self, db: &dyn Db) -> CompanionFact {
        // A class file javac cannot read says nothing about its members.
        if self.stub.unreadable.is_some() {
            return CompanionFact::Unknown;
        }
        match &self.stub.kotlin_info {
            // A readable class file with no `@Metadata` is a Java class,
            // which can never have a Kotlin companion object.
            None => CompanionFact::Absent,
            // Metadata that failed to decode lost the companion with the
            // rest of the class-level facts.
            Some(info) if info.metadata_undecoded => CompanionFact::Unknown,
            Some(_) => match self.companion_object_name(db) {
                Some(name) => CompanionFact::Declared(name),
                None => CompanionFact::Absent,
            },
        }
    }

    fn is_kotlin_file_facade(&self, _db: &dyn Db) -> bool {
        self.stub
            .kotlin_info
            .as_ref()
            .is_some_and(|ki| ki.is_file_facade)
    }

    fn is_kotlin_multifile_facade(&self, _db: &dyn Db) -> bool {
        self.stub
            .kotlin_info
            .as_ref()
            .is_some_and(|ki| ki.container == 4)
    }

    fn is_kotlin_class(&self, _db: &dyn Db) -> bool {
        self.stub.kotlin_info.is_some()
    }

    fn underlying_type(&self, _db: &dyn Db) -> Option<u32> {
        None
    }

    fn annotations(&self, _db: &dyn Db) -> Arc<[crate::Annotation]> {
        self.stub.kotlin_info.as_ref().map_or_else(
            || Arc::from([]),
            |info| Arc::from(decoded_annotations(&info.annotations)),
        )
    }

    fn kotlin_api_availability(&self, _db: &dyn Db) -> KotlinApiAvailability {
        self.stub
            .kotlin_info
            .as_ref()
            .map_or(KotlinApiAvailability::ALWAYS, |info| {
                kotlin_api::binary_classifier_api_availability(
                    &info.annotations,
                    info.hidden_api_since,
                )
            })
    }

    fn member_kotlin_api_availability(
        &self,
        _db: &dyn Db,
        member_index: u32,
    ) -> KotlinApiAvailability {
        use vlie_stubs::kotlin_model::KotlinMemberInfo;
        let Some(info) = self
            .stub
            .members
            .get(member_index as usize)
            .and_then(|m| m.kotlin_info.as_ref())
        else {
            return KotlinApiAvailability::ALWAYS;
        };
        match info {
            KotlinMemberInfo::Function(f) => {
                kotlin_api::binary_api_availability(&f.annotations, f.hidden_api_since)
            }
            KotlinMemberInfo::Constructor(c) => {
                kotlin_api::binary_api_availability(&c.annotations, c.hidden_api_since)
            }
            KotlinMemberInfo::Property(p) => kotlin_api::binary_property_api_availability(p),
            KotlinMemberInfo::PropertyPart { .. } | KotlinMemberInfo::DefaultBridge { .. } => {
                KotlinApiAvailability::ALWAYS
            }
        }
    }

    fn source_location(&self, _db: &dyn Db) -> Option<SourceLocation> {
        None
    }

    fn origin(&self) -> DeclOrigin {
        self.origin.clone()
    }

    fn class_copy(&self) -> Option<vlie_stubs::ClassLocation> {
        Some(self.copy.clone())
    }

    /// The type's own nullability is the one the member states — from its
    /// Kotlin metadata or a nullability annotation — and the class default
    /// otherwise.
    fn member_type_ref(&self, db: &dyn Db, member_index: u32) -> Option<TypeRef> {
        if member_index == SYNTHETIC_ENUM_ENTRIES_INDEX {
            return Some(synthetic_enum_entries_type_ref(&self.fqn(db)));
        }
        let member = self.stub.members.get(member_index as usize)?;
        if matches!(member.kind, vlie_stubs::MemberKind::EnumConstant) {
            // An enum constant is an instance of the declaring enum in
            // both source languages, including constants read from metadata.
            return Some(stub_type_ref_to_def_type_ref_with(
                &vlie_stubs::TypeRef::simple(self.stub.fqn.clone()),
                crate::item_tree::Nullability::NotNull,
            ));
        }
        let stub_type_ref = member.signature.return_type.as_ref()?;
        let ty = stub_type_ref_to_def_type_ref_with(stub_type_ref, self.default_nullability(db));
        Some(match stated_nullability(member.nullability) {
            Some(n) => with_top_level_nullability(ty, n),
            None => ty,
        })
    }

    /// The value has to match the field's type as javac's class reader
    /// checks it: an `Int` for `boolean`, `byte`, `short`, `char` and `int`,
    /// in that type's range, a `Long`, `Float` or `Double` for its own type,
    /// and a string for `String`. A mismatch, which javac rejects as a bad
    /// class file, gives no constant.
    fn member_constant(
        &self,
        _db: &dyn Db,
        member_index: u32,
    ) -> Option<vlie_types::constant::Constant> {
        use vlie_stubs::ConstantValue as V;
        use vlie_types::constant::Constant as C;
        let member = self.stub.members.get(member_index as usize)?;
        if !matches!(member.kind, vlie_stubs::MemberKind::Field { .. }) {
            return None;
        }
        let (_, value) = self
            .stub
            .field_constants
            .iter()
            .find(|(name, _)| *name == member.name)?;
        let vlie_stubs::TypeRef::Single(ty) = member.signature.return_type.as_ref()? else {
            return None;
        };
        Some(match (ty.as_str(), value) {
            ("boolean", V::Int(0)) => C::Boolean(false),
            ("boolean", V::Int(1)) => C::Boolean(true),
            ("byte", V::Int(v)) => C::Byte(i8::try_from(*v).ok()?),
            ("short", V::Int(v)) => C::Short(i16::try_from(*v).ok()?),
            ("char", V::Int(v)) => C::Char(u16::try_from(*v).ok()?),
            ("int", V::Int(v)) => C::Int(*v),
            ("long", V::Long(v)) => C::Long(*v),
            ("float", V::Float(bits)) => C::Float(f32::from_bits(*bits)),
            ("double", V::Double(bits)) => C::Double(f64::from_bits(*bits)),
            ("java.lang.String", V::String(s)) => C::String(s.clone().into()),
            _ => return None,
        })
    }

    fn member_throws(&self, _db: &dyn Db, member_index: u32) -> Option<Box<[TypeRef]>> {
        let member = self.stub.members.get(member_index as usize)?;
        Some(
            member
                .signature
                .throws
                .iter()
                .map(stub_type_ref_to_def_type_ref)
                .collect(),
        )
    }

    fn java_member_nullability_info(
        &self,
        db: &dyn Db,
        member_index: u32,
    ) -> Option<JavaMemberNullabilityInfo> {
        if self.stub.kotlin_info.is_some() {
            return None;
        }
        let member = self.stub.members.get(member_index as usize)?;
        if matches!(member.kind, vlie_stubs::MemberKind::EnumConstant) {
            return None;
        }
        let is_prim = |t: &vlie_stubs::TypeRef| {
            matches!(
                t,
                vlie_stubs::TypeRef::Single(s)
                    if matches!(
                        s.as_str(),
                        "boolean" | "byte" | "short" | "int" | "long" | "char" | "float" | "double" | "void"
                    )
            )
        };
        let (_, class_default_fqn, params_default_fqn) = self.effective_scope_defaults(db);
        Some(JavaMemberNullabilityInfo {
            class_default_fqn,
            params_default_fqn,
            member: member.nullability_annotation.clone(),
            params: member.param_nullability_annotations.clone(),
            return_is_primitive: member.signature.return_type.as_ref().is_some_and(is_prim),
            params_are_primitive: member.signature.param_types.iter().map(is_prim).collect(),
        })
    }

    fn member_param_names(&self, member_index: u32) -> &[Option<SmolStr>] {
        self.stub
            .members
            .get(member_index as usize)
            .map_or(&[], |member| &member.signature.param_names)
    }

    fn member_param_type_refs(&self, db: &dyn Db, member_index: u32) -> Box<[TypeRef]> {
        let Some(member) = self.stub.members.get(member_index as usize) else {
            return Box::new([]);
        };
        let nullable = self.default_nullability(db);
        member
            .signature
            .param_types
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let ty = stub_type_ref_to_def_type_ref_with(t, nullable);
                match member
                    .param_nullability
                    .get(i)
                    .and_then(|n| stated_nullability(*n))
                {
                    Some(n) => with_top_level_nullability(ty, n),
                    None => ty,
                }
            })
            .collect()
    }

    fn member_generic_signature(
        &self,
        _db: &dyn Db,
        member_index: u32,
    ) -> Option<MemberGenericSignature> {
        let member = self.stub.members.get(member_index as usize)?;
        if member.signature.type_params.is_empty() {
            return None;
        }
        let type_params: Box<[TypeParamDecl]> = member
            .signature
            .type_params
            .iter()
            .map(|tp| TypeParamDecl {
                name: Name::new(tp.name.as_str()),
                bounds: tp
                    .bounds
                    .iter()
                    .map(stub_type_ref_to_def_type_ref)
                    .collect(),
                variance: crate::item_tree::Variance::Invariant,
                is_reified: false,
                is_only_input_types: false,
            })
            .collect();
        let params: Box<[TypeRef]> = member
            .signature
            .param_types
            .iter()
            .map(stub_type_ref_to_def_type_ref)
            .collect();
        Some((type_params, params))
    }

    fn member_is_kotlin_property(&self, _db: &dyn Db, member_index: u32) -> bool {
        use vlie_stubs::MemberKind;
        let Some(m) = self.stub.members.get(member_index as usize) else {
            return false;
        };
        match &m.kind {
            // A property decoded from `@Metadata` (REQ-9890).
            MemberKind::Property { .. } => true,
            // A field is a Kotlin property's when a decoded property names it
            // as its backing field, which is how by-name resolution reaching
            // the class file's own field learns it belongs to a property.
            MemberKind::Field { .. } => self.stub.members.iter().any(|other| {
                matches!(
                    &other.kind,
                    MemberKind::Property { backing_field: Some(field), .. } if *field == m.name
                )
            }),
            _ => false,
        }
    }

    fn member_is_kotlin_synthetic_or_property_part(&self, _db: &dyn Db, member_index: u32) -> bool {
        let Some(m) = self.stub.members.get(member_index as usize) else {
            return false;
        };
        match m.kotlin_info.as_ref() {
            Some(vlie_stubs::KotlinMemberInfo::PropertyPart { .. }) => true,
            Some(vlie_stubs::KotlinMemberInfo::Function(f)) => {
                f.member_kind == vlie_stubs::kotlin_model::KotlinMemberKind::Synthesized
            }
            _ => false,
        }
    }

    fn member_kotlin_param_shape(&self, _db: &dyn Db, member_index: u32) -> Option<(bool, usize)> {
        let func = self
            .stub
            .members
            .get(member_index as usize)?
            .kotlin_info
            .as_ref()?
            .function()?;
        Some((func.receiver.is_some(), func.value_parameters.len()))
    }

    fn member_kotlin_value_params(
        &self,
        _db: &dyn Db,
        member_index: u32,
    ) -> Option<Vec<vlie_stubs::KotlinValueParam>> {
        let info = self
            .stub
            .members
            .get(member_index as usize)?
            .kotlin_info
            .as_ref()?;
        let parameters = match info {
            vlie_stubs::kotlin_model::KotlinMemberInfo::Function(function) => {
                &function.value_parameters
            }
            vlie_stubs::kotlin_model::KotlinMemberInfo::Constructor(constructor) => {
                &constructor.value_parameters
            }
            _ => return None,
        };
        Some(
            parameters
                .iter()
                .map(|param| vlie_stubs::KotlinValueParam {
                    name: param.name.clone(),
                    has_default: param.declares_default,
                    is_vararg: param.vararg_element_type.is_some(),
                })
                .collect(),
        )
    }

    fn member_contract(&self, _db: &dyn Db, member_index: u32) -> Arc<[crate::ContractEffect]> {
        let Some(contract) = self
            .stub
            .members
            .get(member_index as usize)
            .and_then(|m| m.kotlin_info.as_ref())
            .and_then(|info| match info {
                vlie_stubs::kotlin_model::KotlinMemberInfo::Function(function) => {
                    function.contract.as_ref()
                }
                vlie_stubs::kotlin_model::KotlinMemberInfo::Property(property) => {
                    property.getter_contract.as_ref()
                }
                _ => None,
            })
        else {
            return Arc::from([]);
        };
        crate::contracts::from_kotlin_contract(contract)
    }

    fn member_inline_param_kind(
        &self,
        _db: &dyn Db,
        member_index: u32,
        param_index: usize,
    ) -> Option<InlineParamKind> {
        let func = self
            .stub
            .members
            .get(member_index as usize)?
            .kotlin_info
            .as_ref()?
            .function()?;
        if !func.modifiers.contains(vlie_stubs::KotlinModifiers::INLINE) {
            return Some(InlineParamKind::NonInline);
        }
        let param = func.value_parameters.get(param_index)?;
        Some(if param.noinline {
            InlineParamKind::Noinline
        } else if !kotlin_metadata_type_is_inlinable(&param.ty) {
            InlineParamKind::NonInline
        } else if param.crossinline {
            InlineParamKind::Crossinline
        } else {
            InlineParamKind::Inline
        })
    }
}

/// Whether a Kotlin metadata parameter type can be inlined: non-nullable and
/// a Kotlin function class (`FunctionN` / `SuspendFunctionN`), never a type
/// parameter or non-functional class.
fn kotlin_metadata_type_is_inlinable(ty: &vlie_stubs::kotlin_model::KotlinType) -> bool {
    if ty.nullable {
        return false;
    }
    match &ty.classifier {
        vlie_stubs::kotlin_model::KotlinClassifier::Class(name) => {
            let suffix = name
                .strip_prefix("kotlin.Function")
                .or_else(|| name.strip_prefix("kotlin.jvm.functions.Function"))
                .or_else(|| name.strip_prefix("kotlin.coroutines.SuspendFunction"))
                .or_else(|| name.strip_prefix("kotlin/Function"))
                .or_else(|| name.strip_prefix("kotlin/jvm/functions/Function"))
                .or_else(|| name.strip_prefix("kotlin/coroutines/SuspendFunction"));
            suffix.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        }
        vlie_stubs::kotlin_model::KotlinClassifier::TypeParameter { .. } => false,
        vlie_stubs::kotlin_model::KotlinClassifier::TypeAlias(_)
        | vlie_stubs::kotlin_model::KotlinClassifier::Unresolved => true,
    }
}

/// Convert a stub-level [`vlie_stubs::TypeRef`] (a bytecode-derived, name-only
/// type reference) into an item-tree [`TypeRef`] so it can flow through the
/// same `resolve_type_ref_impl` path as a source-declared type. A recognized
/// JVM primitive name maps to `TypeRef::Primitive`; anything else becomes a
/// `Named` reference split into package/simple name via [`split_stub_fqn`].
/// Generic type arguments are not preserved — the stub signature parser erases
/// them (see `vlie_stubs::signature::parse_type_signature`), so this conversion
/// cannot recover them either.
/// Convert a stub type reference, stamping `nullable` on every named type it
/// contains.
///
/// A `vlie_stubs::TypeRef` carries no nullability of its own: a JVM signature
/// has none, so every reference read from bytecode is a *platform* type. A
/// `.kotlin_builtins` declaration is not bytecode, though — it is a Kotlin
/// declaration, where a type is non-null unless written `T?` — so serving its
/// members as platform types made `"abc".length` a platform `Int!` and fired
/// K46001 on every use. The class's own `nullability_default` decides.
fn stub_type_ref_to_def_type_ref_with(
    type_ref: &vlie_stubs::TypeRef,
    nullable: crate::item_tree::Nullability,
) -> TypeRef {
    match type_ref {
        vlie_stubs::TypeRef::Array { inner, dims } => {
            // `dims` counts the descriptor's leading `[` runs up front (e.g.
            // `[[I` -> dims == 2, inner == `Single("int")`); wrap `inner`'s
            // conversion in that many `TypeRef::Array` layers rather than
            // always one, mirroring `collector/types.rs::java_array_type`'s
            // dims loop for source-declared array types.
            let mut t = stub_type_ref_to_def_type_ref_with(inner, nullable);
            for _ in 0..*dims {
                t = TypeRef::Array {
                    nullable,
                    element: Box::new(t),
                };
            }
            t
        }
        vlie_stubs::TypeRef::Single(name) => named_type_ref(name.as_str(), Box::new([]), nullable),
        vlie_stubs::TypeRef::TypeVariable(name) => TypeRef::TypeVariable {
            name: Name::new(name.as_str()),
            nullable,
        },
        // A generic class-type signature (`List<E>`, `Class<T>`) — unlike a
        // bare `Single`, this carries its own type arguments, which must
        // survive the conversion so a bare type-variable argument (`E`/`T`)
        // downstream can be recognized and substituted from the receiver's
        // or call's actual type argument (see `resolve_type_ref_with_type_params`).
        vlie_stubs::TypeRef::Generic { base, args, outer } => {
            let type_args: Box<[TypeRef]> = args
                .iter()
                .map(|a| match a {
                    vlie_stubs::TypeArg::Type(t) => stub_type_ref_to_def_type_ref_with(t, nullable),
                    vlie_stubs::TypeArg::Wildcard { bound: Some(t) } => TypeRef::Wildcard {
                        bound: Some((
                            crate::item_tree::WildcardBound::Extends,
                            Box::new(stub_type_ref_to_def_type_ref_with(t, nullable)),
                        )),
                    },
                    vlie_stubs::TypeArg::Wildcard { bound: None } => {
                        TypeRef::Wildcard { bound: None }
                    }
                    vlie_stubs::TypeArg::SuperWildcard { bound } => TypeRef::Wildcard {
                        bound: Some((
                            crate::item_tree::WildcardBound::Super,
                            Box::new(stub_type_ref_to_def_type_ref_with(bound, nullable)),
                        )),
                    },
                })
                .collect();
            let inner = named_type_ref(base.as_str(), type_args, nullable);
            match outer {
                Some(outer) => {
                    with_enclosing(inner, stub_type_ref_to_def_type_ref_with(outer, nullable))
                }
                None => inner,
            }
        }
    }
}

/// `inner`, an inner class named by its binary name, with the arguments of
/// its enclosing type `outer` on its qualifier, as source writes
/// `Outer<String>.Inner`: `inner`'s qualifier is `outer`'s segments followed
/// by `outer`'s own name, so `outer`'s arguments go on that last segment.
fn with_enclosing(mut inner: TypeRef, outer: TypeRef) -> TypeRef {
    let (
        TypeRef::Named {
            qualifier,
            qualifier_args,
            ..
        },
        TypeRef::Named {
            qualifier: outer_qualifier,
            type_args: outer_args,
            qualifier_args: outer_qualifier_args,
            ..
        },
    ) = (&mut inner, outer)
    else {
        return inner;
    };
    if qualifier.len() != outer_qualifier.len() + 1 {
        return inner;
    }
    let mut per_segment: Vec<Box<[TypeRef]>> = (0..qualifier.len())
        .map(|i| outer_qualifier_args.get(i).cloned().unwrap_or_default())
        .collect();
    per_segment[outer_qualifier.len()] = outer_args;
    if per_segment.iter().any(|a| !a.is_empty()) {
        *qualifier_args = per_segment.into_boxed_slice();
    }
    inner
}

fn named_type_ref(
    name: &str,
    type_args: Box<[TypeRef]>,
    nullable: crate::item_tree::Nullability,
) -> TypeRef {
    if let Some(prim) = stub_primitive_name(name) {
        return TypeRef::Primitive(prim);
    }
    let (pkg, simple) = split_stub_fqn(name);
    // A nested class's binary name keeps its enclosing classes joined by `$`
    // (`Collector$MetricFamilySamples`), unlike a dotted source-level
    // reference (`Collector.MetricFamilySamples`) — pushing the outer
    // segments as additional qualifier segments here lets
    // `resolve_type_ref_to_id`'s nested-type-path fallback resolve to the
    // *same* canonical `TypeId` a source-side dotted reference to the
    // identical class would. Left as one flat name containing a literal `$`,
    // two `TypeRef`s naming the same real class (one from a generic
    // signature's type argument, one written in source) mint distinct,
    // unequal `TypeId`s — a spurious `J08001 IncompatibleTypes` between two
    // occurrences of what is actually the same type.
    let mut segments = binary_class_segments(simple);
    let simple_name = segments.pop().unwrap_or(simple);
    let qualifier: Box<[Name]> = pkg
        .split('.')
        .filter(|s| !s.is_empty())
        .chain(segments)
        .map(Name::new)
        .collect::<Vec<_>>()
        .into();
    TypeRef::Named {
        qualifier,
        name: Name::new(simple_name),
        type_args,
        qualifier_args: Box::default(),
        nullable,
    }
}

/// The deprecation of a source declaration with `annotations`, whose doc
/// comment carries `@deprecated` when `by_doc`: its `@Deprecated`, else the
/// doc comment's, which javac's parser turns into `Flags.DEPRECATED` with no
/// `forRemoval` (`JavacParser.modifiersOpt`).
fn source_deprecation(
    annotations: &[crate::item_tree::Annotation],
    by_doc: bool,
) -> vlie_stubs::Deprecation {
    match annotation_deprecation(annotations) {
        vlie_stubs::Deprecation::None if by_doc => vlie_stubs::Deprecation::Deprecated,
        found => found,
    }
}

/// How a source declaration's annotations mark it deprecated: `@Deprecated`
/// or `@java.lang.Deprecated`, for removal when its `forRemoval` element is
/// the literal `true` (JLS 9.6.4.6).
fn annotation_deprecation(annotations: &[crate::item_tree::Annotation]) -> vlie_stubs::Deprecation {
    let Some(deprecated) = annotations.iter().find(|a| {
        a.name.as_str() == "Deprecated"
            && a.qualifier
                .as_deref()
                .is_none_or(|q| q.len() == 2 && q[0].as_str() == "java" && q[1].as_str() == "lang")
    }) else {
        return vlie_stubs::Deprecation::None;
    };
    let for_removal = deprecated.arguments.iter().any(|arg| {
        arg.name
            .as_ref()
            .is_some_and(|n| n.as_str() == "forRemoval")
            && arg.boolean == Some(true)
    });
    if for_removal {
        vlie_stubs::Deprecation::ForRemoval
    } else {
        vlie_stubs::Deprecation::Deprecated
    }
}

/// Converts a JVM signature type into the declaration model with platform nullability.
pub fn stub_type_ref_to_def_type_ref(type_ref: &vlie_stubs::TypeRef) -> TypeRef {
    stub_type_ref_to_def_type_ref_with(type_ref, crate::item_tree::Nullability::Unknown)
}

fn stub_primitive_name(name: &str) -> Option<crate::item_tree::PrimitiveType> {
    crate::collector::primitive_from_name(name)
}

/// The declaration of a type, as `type_decl` returns it: one of a closed set
/// of kinds, with its members built once and indexed.
///
/// It compares by its contents, so Salsa backdates `type_decl` whenever a
/// re-run finds the same declaration, as it does for a class after an edit
/// to another class of its file (ADR-0862).
#[derive(Debug)]
pub struct TypeDecl {
    type_index: u32,
    kind: TypeDeclKind,
    /// The members, built once: every kind builds them from its own data
    /// alone, reading no query, so keeping them here hides no dependency,
    /// and `type_decl` shares this value with every caller. A view of the
    /// same declaration for another compilation shares them.
    members: Arc<std::sync::OnceLock<MemberIndex>>,
    /// A bytecode declaration's JVM member view, shared by Java readers.
    jvm_view: std::sync::OnceLock<Option<Arc<Self>>>,
}

/// Where a declaration comes from, one variant for each.
#[derive(Debug, PartialEq, Eq)]
pub enum TypeDeclKind {
    /// A class a source file declares.
    Source(SourceTypeDecl),
    /// A library class, read from its class file.
    Bytecode(BytecodeTypeDecl),
    /// A Kotlin builtin type, without a standard library.
    KotlinBuiltin(KotlinBuiltinDecl),
    /// The facade class of a Kotlin source file's top-level members.
    Facade(SourceFacadeDecl),
    /// A schema produced by a Kotlin compiler plugin within an expression.
    Schema(SchemaDecl),
    /// A type nothing declares.
    Error(ErrorDecl),
    /// A source method's own type parameters.
    MethodTypeParams(MethodTypeParamsDecl),
    /// A class-file method's own type parameters.
    BytecodeMethodTypeParams(BytecodeMethodTypeParamsDecl),
}

impl TypeDeclKind {
    fn provider(&self) -> &dyn DeclProvider {
        match self {
            Self::Source(decl) => decl,
            Self::Bytecode(decl) => decl,
            Self::KotlinBuiltin(decl) => decl,
            Self::Facade(decl) => decl,
            Self::Schema(decl) => decl,
            Self::Error(decl) => decl,
            Self::MethodTypeParams(decl) => decl,
            Self::BytecodeMethodTypeParams(decl) => decl,
        }
    }
}

/// How Kotlin code looks up a member compared to its JVM name.
enum KotlinLookupName<'a> {
    /// Same as the member's JVM name.
    Same,
    /// Callable in Kotlin only under this name (`@JvmName`, value-class
    /// mangling, or internal `$module` suffix), never under its JVM name.
    Renamed(&'a str),
    /// JVM-only artifact (`PropertyPart` getter/setter/backing field or
    /// `$default` bridge) that Kotlin code cannot reference by name.
    Hidden,
}

/// A declaration's members with their lookups, so a member found by its
/// index or its name costs one lookup, not a pass over every member. Both
/// lookups hold positions into `all`, so no member is stored twice.
#[derive(Debug)]
struct MemberIndex {
    all: Arc<[MemberDecl]>,
    by_index: rustc_hash::FxHashMap<u32, u32>,
    by_name: rustc_hash::FxHashMap<Name, smallvec::SmallVec<[u32; 1]>>,
    /// Java lookup of names whose Kotlin declaration set includes metadata-only members.
    by_java_name: rustc_hash::FxHashMap<Name, smallvec::SmallVec<[u32; 1]>>,
    /// The members visible to Kotlin under each name where Kotlin's view
    /// differs from `by_name`: renamed functions (`@JvmName`, value-class
    /// mangling, internal `$module`), excluded JVM property accessors and
    /// backing fields (`PropertyPart`), `$default` bridges, and JVM fields
    /// on classes with decoded Kotlin metadata. An empty
    /// entry means Kotlin sees no member under that JVM name.
    by_kotlin_name: rustc_hash::FxHashMap<Name, smallvec::SmallVec<[u32; 1]>>,
    /// Kotlin-only lookup slice for Java enum synthetic `entries` (plus any
    /// declared methods also named `entries`), kept out of `all` and `by_name`
    /// so Java callers never see it.
    kotlin_entries: Box<[MemberDecl]>,
    kotlin_entries_positions: Box<[u32]>,
}

impl MemberIndex {
    /// The index of `all`, where `kotlin_name` classifies each member's
    /// Kotlin lookup name relative to its JVM name. `hide_kotlin_fields`
    /// excludes JVM fields on classes with decoded Kotlin metadata.
    fn of<'a>(
        all: Arc<[MemberDecl]>,
        hide_kotlin_fields: bool,
        add_kotlin_enum_entries: bool,
        kotlin_name: impl Fn(u32, &Name) -> KotlinLookupName<'a>,
        kotlin_only: impl Fn(u32) -> bool,
    ) -> Self {
        let mut by_index = rustc_hash::FxHashMap::default();
        let mut by_name: rustc_hash::FxHashMap<Name, smallvec::SmallVec<[u32; 1]>> =
            Default::default();
        for (position, member) in all.iter().enumerate() {
            by_index.insert(member.member_index, position as u32);
            by_name
                .entry(member.name.clone())
                .or_default()
                .push(position as u32);
        }
        let kotlin_lookup = |member: &MemberDecl| {
            if hide_kotlin_fields && matches!(member.kind, MemberDeclKind::Field { .. }) {
                KotlinLookupName::Hidden
            } else {
                kotlin_name(member.member_index, &member.name)
            }
        };
        let mut affected = rustc_hash::FxHashSet::default();
        for member in all.iter() {
            match kotlin_lookup(member) {
                KotlinLookupName::Same => {}
                KotlinLookupName::Hidden => {
                    affected.insert(member.name.clone());
                }
                KotlinLookupName::Renamed(name) => {
                    affected.insert(member.name.clone());
                    affected.insert(Name::new(name));
                }
            }
        }
        let mut by_kotlin_name: rustc_hash::FxHashMap<Name, smallvec::SmallVec<[u32; 1]>> =
            Default::default();
        if !affected.is_empty() {
            for name in affected {
                by_kotlin_name.insert(name, smallvec::SmallVec::new());
            }
            for (position, member) in all.iter().enumerate() {
                match kotlin_lookup(member) {
                    KotlinLookupName::Same => {
                        if let Some(positions) = by_kotlin_name.get_mut(&member.name) {
                            positions.push(position as u32);
                        }
                    }
                    KotlinLookupName::Renamed(name) => {
                        if let Some(positions) = by_kotlin_name.get_mut(&Name::new(name)) {
                            positions.push(position as u32);
                        }
                    }
                    KotlinLookupName::Hidden => {}
                }
            }
        }
        let (kotlin_entries, kotlin_entries_positions) = if add_kotlin_enum_entries {
            let mut entries = vec![synthetic_enum_entries_decl()];
            entries.extend(
                all.iter()
                    .filter(|m| {
                        m.name.as_str() == "entries"
                            && matches!(m.kind, MemberDeclKind::Method { .. })
                    })
                    .cloned(),
            );
            let positions: Box<[u32]> = (0..entries.len() as u32).collect();
            (entries.into_boxed_slice(), positions)
        } else {
            (Box::default(), Box::default())
        };
        let by_java_name = by_name
            .iter()
            .filter(|(_, positions)| {
                positions
                    .iter()
                    .any(|&p| kotlin_only(all[p as usize].member_index))
            })
            .map(|(name, positions)| {
                (
                    name.clone(),
                    positions
                        .iter()
                        .copied()
                        .filter(|&p| !kotlin_only(all[p as usize].member_index))
                        .collect(),
                )
            })
            .collect();
        Self {
            all,
            by_kotlin_name,
            by_index,
            by_name,
            kotlin_entries,
            kotlin_entries_positions,
            by_java_name,
        }
    }
}

/// The members of one declaration that share a name, in declaration order.
#[derive(Copy, Clone, Debug)]
pub struct MembersNamed<'a> {
    all: &'a [MemberDecl],
    positions: &'a [u32],
}

impl<'a> MembersNamed<'a> {
    /// The members, in declaration order.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &'a MemberDecl> + ExactSizeIterator {
        let all = self.all;
        self.positions.iter().map(move |&p| &all[p as usize])
    }

    /// How many members share the name.
    pub fn len(&self) -> usize {
        self.positions.len()
    }

    /// Whether no member has the name.
    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    /// The first member declared with the name.
    pub fn first(&self) -> Option<&'a MemberDecl> {
        self.iter().next()
    }
}

impl TypeDecl {
    /// The unboxed type of a Kotlin value class in the declared view.
    pub(crate) fn value_class_representation(&self, db: &dyn Db) -> Option<TypeRef> {
        match &self.kind {
            TypeDeclKind::Source(decl) if decl.class.modifiers.contains(Modifiers::VALUE) => {
                let crate::MemberItem::Constructor(ctor) = decl.class.members.first()? else {
                    return None;
                };
                let [param] = ctor.params.as_ref() else {
                    return None;
                };
                let mut ty = param.type_ref.unannotated();
                let mut parameters = decl.class.type_params.len();
                while let TypeRef::Named {
                    name,
                    qualifier,
                    type_args,
                    nullable,
                    ..
                } = ty
                {
                    if qualifier.is_empty()
                        && let Some(parameter) =
                            decl.class.type_params.iter().find(|p| p.name == *name)
                    {
                        parameters = parameters.checked_sub(1)?;
                        if let Some(bound) = parameter.bounds.first() {
                            ty = bound.unannotated();
                            continue;
                        }
                        return Some(named_type_ref(
                            "java.lang.Object",
                            Box::default(),
                            *nullable,
                        ));
                    }
                    // Resolve in the declaring scope, including imports that the
                    // caller cannot see. Preserve a named import on incomplete classpaths.
                    let resolved = class_named(
                        db,
                        TypeScope::in_classes(db, decl.file, &decl.enclosing_type_ids(db)),
                        ty,
                    )
                    .map(|id| id.fqn(db).display())
                    .or_else(|| {
                        decl.header.imports.iter().find_map(|i| {
                            let crate::item_tree::ImportItem::Named { path, alias, .. } = i else {
                                return None;
                            };
                            (qualifier.is_empty() && alias.as_ref().or(path.last()) == Some(name))
                                .then(|| {
                                    path.iter().map(Name::as_str).collect::<Vec<_>>().join(".")
                                })
                        })
                    });
                    if let Some(path) = resolved {
                        return Some(named_type_ref(&path, type_args.clone(), *nullable));
                    }
                    break;
                }
                Some(ty.clone())
            }
            TypeDeclKind::Bytecode(decl) => {
                let (_, ty) = decl.stub.kotlin_info.as_ref()?.value_class.as_ref()?;
                Some(kotlin_types::declared(ty))
            }
            _ => None,
        }
    }

    /// Whether this is a Kotlin value class, from source or a class file.
    pub fn is_kotlin_value_class(&self) -> bool {
        match &self.kind {
            TypeDeclKind::Source(decl) => decl.class.modifiers.is_value_class(),
            TypeDeclKind::Bytecode(decl) => decl
                .stub
                .kotlin_info
                .as_ref()
                .is_some_and(|info| info.value_class.is_some()),
            _ => false,
        }
    }

    /// Whether the JVM method or constructor has ACC_VARARGS.
    pub fn jvm_member_is_vararg(&self, index: u32) -> bool {
        let TypeDeclKind::Bytecode(decl) = &self.kind else {
            return false;
        };
        decl.stub.members.get(index as usize).is_some_and(|m| {
            matches!(
                m.kind,
                vlie_stubs::MemberKind::Method {
                    is_vararg: true,
                    ..
                } | vlie_stubs::MemberKind::Constructor { is_vararg: true }
            )
        })
    }

    /// The erased JVM descriptor of a member of a class file.
    pub fn jvm_member_descriptor(&self, index: u32) -> Option<&str> {
        let member = self.class_stub()?.members.get(index as usize)?;
        (!member.jvm_descriptor.is_empty()).then_some(member.jvm_descriptor.as_str())
    }

    /// What the class file of a compiled declaration says.
    pub(crate) fn class_stub(&self) -> Option<&vlie_stubs::ClassStub> {
        match &self.kind {
            TypeDeclKind::Bytecode(decl) => Some(&decl.stub),
            _ => None,
        }
    }

    /// Number of names in the JVM PermittedSubclasses attribute, before
    /// resolution drops unreadable types.
    pub fn declared_permitted_subtype_count(&self) -> Option<usize> {
        Some(self.class_stub()?.permitted_subclasses.len())
    }

    /// Class-level Kotlin metadata for a compiled declaration.
    pub fn kotlin_class_info(&self) -> Option<&vlie_stubs::KotlinClassInfo> {
        let TypeDeclKind::Bytecode(decl) = &self.kind else {
            return None;
        };
        decl.stub.kotlin_info.as_ref()
    }

    /// Direct sealed subclasses named by a Kotlin class file's metadata,
    /// resolved in this declaration's class view. Java's JVM permits attribute
    /// is independent of the Kotlin language-level sealed hierarchy.
    pub fn kotlin_sealed_subtypes<'db>(&self, db: &'db dyn Db) -> Option<Vec<TypeId<'db>>> {
        let TypeDeclKind::Bytecode(decl) = &self.kind else {
            return None;
        };
        let info = decl.stub.kotlin_info.as_ref()?;
        if info.metadata_undecoded
            || info.modality != vlie_stubs::kotlin_model::KotlinModality::Sealed
        {
            return None;
        }
        Some(
            info.sealed_subclasses
                .iter()
                .filter_map(|name| {
                    decl.resolve_type_ref(db, &vlie_stubs::TypeRef::simple(name.clone()))
                })
                .collect(),
        )
    }

    /// Complete Kotlin signature, including type annotations and contract effects.
    pub fn kotlin_member(&self, index: u32) -> Option<&vlie_stubs::kotlin_model::KotlinMemberInfo> {
        let TypeDeclKind::Bytecode(decl) = &self.kind else {
            return None;
        };
        decl.stub.members.get(index as usize)?.kotlin_info.as_ref()
    }

    /// The typealiases a library facade's metadata declares.
    pub(crate) fn kotlin_type_aliases(&self) -> &[vlie_stubs::KotlinTypeAlias] {
        match &self.kind {
            TypeDeclKind::Bytecode(decl) => decl
                .stub
                .kotlin_info
                .as_ref()
                .map_or(&[], |info| info.type_aliases.as_slice()),
            _ => &[],
        }
    }

    fn of(type_index: u32, kind: TypeDeclKind) -> Self {
        Self {
            type_index,
            kind,
            members: Arc::default(),
            jvm_view: std::sync::OnceLock::new(),
        }
    }

    /// The declaration of a schema whose applied type carries the column types.
    pub(crate) fn schema(
        fqn: FqName,
        location: vlie_salsa::SchemaLocation,
        columns: Arc<[SmolStr]>,
    ) -> Self {
        Self::of(
            0,
            TypeDeclKind::Schema(SchemaDecl::new(fqn, location, columns)),
        )
    }

    /// The declaration of a type that resolves to nothing: no name, no
    /// supertype and no member, at `type_index` of its file.
    pub fn error(type_index: u32) -> Self {
        Self::of(
            type_index,
            TypeDeclKind::Error(ErrorDecl {
                fqn: FqName::empty(),
                origin: DeclOrigin::Error,
            }),
        )
    }

    /// The declaration of the class `loc` names in `tree`, which `header`
    /// heads, or an error declaration when `loc` names no class.
    pub fn source(header: Arc<FileHeader>, tree: &ItemTree, loc: ItemLoc) -> Self {
        debug_assert_eq!(header.file, tree.file, "a header heads its own tree");
        let type_index = loc.top_level;
        match SourceTypeDecl::new(header, tree, loc) {
            Some(decl) => Self::of(type_index, TypeDeclKind::Source(decl)),
            None => Self::error(type_index),
        }
    }

    pub(crate) fn projected(header: Arc<FileHeader>, tree: &ItemTree, loc: ItemLoc) -> Self {
        let mut decl = Self::source(header, tree, loc);
        if let TypeDeclKind::Source(source) = &mut decl.kind {
            source.jvm_projection = true;
        }
        decl
    }

    /// The declaration of the library class `stub` describes, read from
    /// `copy` (ADR-0571).
    pub fn bytecode(
        stub: Arc<vlie_stubs::ClassStub>,
        origin: DeclOrigin,
        copy: vlie_stubs::ClassLocation,
    ) -> Self {
        Self::of(
            0,
            TypeDeclKind::Bytecode(BytecodeTypeDecl {
                stub,
                origin,
                copy,
                compilation: None,
                java_view: false,
            }),
        )
    }

    /// Read the Java member view of a bytecode class, which excludes
    /// declarations available only through Kotlin metadata.
    pub(crate) fn with_jvm_view(self: &Arc<Self>) -> Arc<Self> {
        let TypeDeclKind::Bytecode(decl) = &self.kind else {
            return Arc::clone(self);
        };
        if decl.java_view || decl.stub.kotlin_info.is_none() {
            return Arc::clone(self);
        }
        self.jvm_view
            .get_or_init(|| {
                (decl.stub.members.iter().any(|member| member.kotlin_only)
                    || decl
                        .stub
                        .superclass
                        .iter()
                        .chain(decl.stub.interfaces.iter())
                        .any(|written| decl.restored_supertype(written).is_some()))
                .then(|| {
                    Arc::new(Self::of(
                        self.type_index,
                        TypeDeclKind::Bytecode(BytecodeTypeDecl {
                            stub: Arc::clone(&decl.stub),
                            origin: decl.origin.clone(),
                            copy: decl.copy.clone(),
                            compilation: decl.compilation.clone(),
                            java_view: true,
                        }),
                    ))
                })
            })
            .as_ref()
            .map_or_else(|| Arc::clone(self), Arc::clone)
    }

    /// Returns a declaration scoped to `compilation`, sharing the
    /// already-cached `MemberIndex` and `ClassStub` with zero stub duplication.
    pub fn with_compilation(self: &Arc<Self>, compilation: crate::CompilationView) -> Arc<Self> {
        match self.kind.provider().with_compilation(compilation) {
            Some(kind) => Arc::new(Self {
                type_index: self.type_index,
                kind,
                members: Arc::clone(&self.members),
                jvm_view: std::sync::OnceLock::new(),
            }),
            None => Arc::clone(self),
        }
    }

    /// Whether any type referenced by this bytecode declaration shares a name
    /// with a workspace source declaration in `index`.
    pub(crate) fn references_workspace_type(&self, index: &crate::TypeIndex<'_>) -> bool {
        self.kind.provider().references_workspace_type(index)
    }

    /// Whether `self` and `other`, two class-file copies of one library
    /// class, give a supertype walk the same inputs: the same kind, type
    /// parameters, superclass and interfaces with their type arguments,
    /// inner-class flag and nullability default. Any other pair of
    /// declarations is taken to differ.
    pub(crate) fn same_supertype_walk(&self, db: &dyn Db, other: &Self) -> bool {
        match (&self.kind, &other.kind) {
            (TypeDeclKind::Bytecode(a), TypeDeclKind::Bytecode(b)) => a.same_supertype_walk(db, b),
            _ => false,
        }
    }

    /// The type parameters of the function at `loc` / `member_index` — the
    /// declaration behind a `DeclOrigin::MethodTypeParams` owner.
    pub fn method_type_params(
        header: Arc<FileHeader>,
        tree: &ItemTree,
        loc: &ItemLoc,
        member_index: u32,
        origin: DeclOrigin,
    ) -> Self {
        let type_index = loc.top_level;
        Self::of(
            type_index,
            TypeDeclKind::MethodTypeParams(MethodTypeParamsDecl::new(
                header,
                tree,
                loc,
                member_index,
                origin,
            )),
        )
    }

    /// The type parameters of the classfile method at `member_index` of the
    /// class `stub` describes — the declaration behind a
    /// `DeclOrigin::BytecodeMethodTypeParams` owner. `copy` is the copy of
    /// the class that listed the method.
    pub fn bytecode_method_type_params(
        stub: Arc<vlie_stubs::ClassStub>,
        copy: vlie_stubs::ClassLocation,
        member_index: u32,
        origin: DeclOrigin,
    ) -> Self {
        Self::of(
            0,
            TypeDeclKind::BytecodeMethodTypeParams(BytecodeMethodTypeParamsDecl {
                class: BytecodeTypeDecl {
                    stub,
                    origin: DeclOrigin::Bytecode,
                    copy,
                    compilation: None,
                    java_view: false,
                },
                member_index,
                origin,
            }),
        )
    }

    /// The declaring class and its type parameters for a class-file method
    /// type-parameter owner, taken from the same class-file copy as the method.
    pub fn bytecode_method_class_type_params<'db>(
        &self,
        db: &'db dyn Db,
    ) -> Option<(TypeId<'db>, Arc<[TypeParamDecl]>)> {
        let TypeDeclKind::BytecodeMethodTypeParams(method) = &self.kind else {
            return None;
        };
        let class = TypeId::new(db, DeclOrigin::Bytecode, method.class.fqn(db));
        Some((class, method.class.type_params(db)))
    }

    /// The file facade class of a Kotlin source file (SPC-0600, REQ-9913):
    /// `fqn`, holding the file's top-level functions and properties.
    pub fn source_facade(file: FileId, tree: &ItemTree, fqn: FqName) -> Self {
        Self::of(
            u32::MAX,
            TypeDeclKind::Facade(SourceFacadeDecl::new(file, tree, fqn)),
        )
    }

    /// The declaration of a Kotlin builtin type (`Int`, `String`, …) that no
    /// library on the classpath declares.
    pub(crate) fn kotlin_builtin(decl: KotlinBuiltinDecl) -> Self {
        Self::of(0, TypeDeclKind::KotlinBuiltin(decl))
    }

    /// For a source-declared method (class member or top-level file-facade
    /// function) with a block body, return `(file, item_loc, member_index)`
    /// suitable for constructing a function body location.
    pub fn source_block_function_address(
        &self,
        member_index: u32,
    ) -> Option<(FileId, ItemLoc, u32)> {
        match &self.kind {
            TypeDeclKind::Source(source) => matches!(
                source.class.members.get(member_index as usize)?,
                crate::item_tree::MemberItem::Method(f) if f.has_body && !f.has_expression_body
            )
            .then(|| (source.file, source.item_loc.clone(), member_index)),
            TypeDeclKind::Facade(facade) => matches!(
                facade.item(member_index)?,
                crate::item_tree::Item::Function(f) if f.has_body && !f.has_expression_body
            )
            .then(|| (facade.file, ItemLoc::top_level(member_index), 0)),
            _ => None,
        }
    }

    /// Whether this declaration is a Kotlin source file facade holding
    /// top-level functions and properties.
    pub fn is_source_facade(&self) -> bool {
        matches!(self.kind, TypeDeclKind::Facade(_))
    }

    fn has_kotlin_synthetic_enum_entries(&self, db: &dyn Db, all: &[MemberDecl]) -> bool {
        if self.kind(db) != DeclKind::Enum {
            return false;
        }
        let is_java_enum = match &self.kind {
            TypeDeclKind::Source(source) => {
                db.lookup_file(source.file)
                    .is_some_and(|file| file.language(db) == vlie_common::Language::Java)
                    && !source.class.members.iter().any(|m| {
                        matches!(
                            m,
                            crate::item_tree::MemberItem::Nested(n)
                                if n.name.as_ref().is_some_and(|name| name.as_str() == "entries")
                        )
                    })
            }
            TypeDeclKind::Bytecode(bc) => bc.stub.kotlin_info.is_none(),
            _ => false,
        };
        if !is_java_enum {
            return false;
        }
        !all.iter().any(|m| {
            m.name.as_str() == "entries"
                && matches!(
                    m.kind,
                    MemberDeclKind::Field { .. }
                        | MemberDeclKind::Property { .. }
                        | MemberDeclKind::EnumConstant { .. }
                )
        })
    }

    /// Legacy interface defaults and other JVM instance artifacts can have
    /// method bodies in a Kotlin class without a corresponding Kotlin declaration.
    /// A decoded class exposes its metadata declarations and its inherited Kotlin
    /// methods. Kotlin-only members are declarations even when their other
    /// metadata facts are missing. Static enum members and constructors have
    /// separate JVM conventions.
    fn undeclared_kotlin_instance_method(&self, index: u32) -> bool {
        let Some(stub) = self.class_stub() else {
            return false;
        };
        stub.kotlin_info
            .as_ref()
            .is_some_and(|info| !info.metadata_undecoded && !info.is_file_facade)
            && stub.members.get(index as usize).is_some_and(|member| {
                !member.kotlin_only
                    && member.kotlin_info.is_none()
                    && !stub.is_ambiguous_kotlin_function_member(index)
                    && matches!(
                        member.kind,
                        vlie_stubs::MemberKind::Method {
                            is_static: false,
                            ..
                        }
                    )
            })
    }

    /// The logical name of a package member of a Kotlin facade. An ambiguous
    /// reconciliation leaves the structural overload visible as recovery.
    pub(crate) fn kotlin_package_member_name<'a>(
        &'a self,
        member: &'a MemberDecl,
    ) -> Option<&'a str> {
        let metadata_decoded = self
            .kotlin_class_info()
            .is_some_and(|info| !info.metadata_undecoded);
        match self.kotlin_member(member.member_index) {
            Some(vlie_stubs::KotlinMemberInfo::Function(function)) => Some(function.name.as_str()),
            Some(vlie_stubs::KotlinMemberInfo::Property(property)) => Some(property.name.as_str()),
            None if !metadata_decoded
                || self.class_stub().is_some_and(|stub| {
                    stub.is_ambiguous_kotlin_function_member(member.member_index)
                }) =>
            {
                Some(member.name.as_str())
            }
            _ => None,
        }
    }

    fn member_index(&self, db: &dyn Db) -> &MemberIndex {
        self.members.get_or_init(|| {
            let hide_kotlin_fields = self
                .kotlin_class_info()
                .is_some_and(|info| !info.metadata_undecoded)
                || matches!(self.kind, TypeDeclKind::KotlinBuiltin(_));
            let all = self
                .kind
                .provider()
                .build_members(db, BuildMembersToken(()));
            let add_kotlin_enum_entries = self.has_kotlin_synthetic_enum_entries(db, &all);
            MemberIndex::of(
                all,
                hide_kotlin_fields,
                add_kotlin_enum_entries,
                |index, jvm_name| match self.kotlin_member(index) {
                    Some(vlie_stubs::kotlin_model::KotlinMemberInfo::Function(f))
                        if f.name.as_str() != jvm_name.as_str() =>
                    {
                        KotlinLookupName::Renamed(f.name.as_str())
                    }
                    Some(vlie_stubs::kotlin_model::KotlinMemberInfo::Property(p))
                        if p.name.as_str() != jvm_name.as_str() =>
                    {
                        KotlinLookupName::Renamed(p.name.as_str())
                    }
                    Some(
                        vlie_stubs::kotlin_model::KotlinMemberInfo::PropertyPart { .. }
                        | vlie_stubs::kotlin_model::KotlinMemberInfo::DefaultBridge { .. },
                    ) => KotlinLookupName::Hidden,
                    None if self.undeclared_kotlin_instance_method(index) => {
                        KotlinLookupName::Hidden
                    }
                    _ => KotlinLookupName::Same,
                },
                |index| match &self.kind {
                    TypeDeclKind::Bytecode(decl) => decl
                        .stub
                        .members
                        .get(index as usize)
                        .is_some_and(|member| member.kotlin_only),
                    _ => false,
                },
            )
        })
    }

    /// The direct supertypes of a declaration whose file's imports bind none
    /// of them: a class file and a modeled Kotlin builtin name each by its
    /// binary name, and a file facade or a method's type parameters have
    /// none. `None` for a source class and for no declaration.
    pub fn binary_supertypes<'db>(&self, db: &'db dyn Db) -> Option<DirectSupertypes<'db>> {
        match &self.kind {
            TypeDeclKind::Bytecode(decl) => Some(decl.supertypes(db)),
            TypeDeclKind::KotlinBuiltin(decl) => Some(decl.supertypes(db)),
            TypeDeclKind::Source(_) | TypeDeclKind::Error(_) => None,
            _ => Some(DirectSupertypes {
                complete: true,
                ..DirectSupertypes::default()
            }),
        }
    }

    /// The members, built once for this declaration.
    pub fn members(&self, db: &dyn Db) -> Arc<[MemberDecl]> {
        self.member_index(db).all.clone()
    }

    /// The member whose `member_index` is `member_index`, in one lookup.
    pub fn member(&self, db: &dyn Db, member_index: u32) -> Option<MemberDecl> {
        let index = self.member_index(db);
        if member_index == SYNTHETIC_ENUM_ENTRIES_INDEX {
            return index.kotlin_entries.first().cloned();
        }
        index
            .by_index
            .get(&member_index)
            .map(|&position| index.all[position as usize].clone())
    }

    /// The members named `name`, in one lookup.
    pub fn members_by_name(&self, db: &dyn Db, name: &Name) -> MembersNamed<'_> {
        let index = self.member_index(db);
        MembersNamed {
            all: &index.all,
            positions: index.by_name.get(name).map_or(&[], |p| p.as_slice()),
        }
    }

    /// The members code of `language` calls `name`.
    ///
    /// Matches `kotlinc`'s metadata-driven member lookup for compiled Kotlin
    /// classes (pinned by the `ClassFilePropertyJvmGetter*` diagnostic
    /// fixtures): Kotlin code calls a compiled Kotlin declaration by its
    /// metadata name — `plus` on a `kotlin.time.Duration` rather than
    /// `plus-LRDsOJo` — and never sees JVM-only property accessors or backing
    /// fields (`PropertyPart`), `$default` bridges (`DefaultBridge`), or
    /// JVM-only names of renamed functions (`@JvmName`, value-class mangling,
    /// internal `$module` suffixes). Legacy interface-default forwarding methods
    /// absent from decoded Kotlin metadata are inherited in the Kotlin view.
    /// On classes with decoded `@Metadata`,
    /// Kotlin also omits JVM `Field` entries, including companion backing
    /// fields, `Companion`, and `INSTANCE`. Java code sees the names and
    /// fields of the class file.
    pub fn members_named_in(
        &self,
        db: &dyn Db,
        language: vlie_common::Language,
        name: &Name,
    ) -> MembersNamed<'_> {
        let index = self.member_index(db);
        if language == vlie_common::Language::Java {
            return index.by_java_name.get(name).map_or_else(
                || self.members_by_name(db, name),
                |positions| MembersNamed {
                    all: &index.all,
                    positions,
                },
            );
        }
        if name.as_str() == "entries" && !index.kotlin_entries.is_empty() {
            return MembersNamed {
                all: &index.kotlin_entries,
                positions: &index.kotlin_entries_positions,
            };
        }
        match index.by_kotlin_name.get(name) {
            Some(positions) => MembersNamed {
                all: &index.all,
                positions: positions.as_slice(),
            },
            None => self.members_by_name(db, name),
        }
    }
}

impl PartialEq for TypeDecl {
    /// Salsa backdates on this comparison: when `type_decl` re-executes and the
    /// new value compares equal to the old, dependents keep their memos. It
    /// therefore compares everything a reader of the declaration can see, its
    /// kind's whole contents, and leaves out only the member cache, which those
    /// contents determine.
    ///
    /// Comparing `type_index` alone was a correctness bug: editing a class's
    /// `extends` clause changes its declaration while leaving its index
    /// untouched, so `type_decl` was backdated past a real change and every
    /// query built on it kept serving the old supertypes, in watch mode and the
    /// language server.
    fn eq(&self, other: &Self) -> bool {
        self.type_index == other.type_index && self.kind == other.kind
    }
}

impl Eq for TypeDecl {}

impl std::hash::Hash for TypeDecl {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.type_index.hash(state);
    }
}

impl std::ops::Deref for TypeDecl {
    type Target = dyn DeclProvider;
    fn deref(&self) -> &Self::Target {
        self.kind.provider()
    }
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;
    use crate::decl_queries::{type_decl, workspace_type_index};

    #[test]
    fn java_enum_entries_is_kotlin_only_and_read_only() {
        let mut db = TestDb::new();
        let (file, _) = db.add_java("package p;\npublic enum Color { RED, BLUE; }\n");
        db.seal_workspace();
        let db = db.db();
        let tid = crate::resolve_type_id(db, "p", "Color").expect("Color enum");
        let decl = type_decl(db, tid);
        let entries_name = Name::new("entries");
        // Java callers must not see Kotlin's synthetic `entries` property.
        assert_eq!(
            decl.members_named_in(db, vlie_common::Language::Java, &entries_name)
                .iter()
                .count(),
            0
        );
        // Kotlin callers see one immutable synthetic static property with real identity.
        let kt_members: Vec<_> = decl
            .members_named_in(db, vlie_common::Language::Kotlin, &entries_name)
            .iter()
            .cloned()
            .collect();
        assert_eq!(kt_members.len(), 1);
        assert_eq!(kt_members[0].member_index, SYNTHETIC_ENUM_ENTRIES_INDEX);
        assert!(matches!(
            kt_members[0].kind,
            MemberDeclKind::Property { is_var: false, .. }
        ));
        assert!(decl.member(db, SYNTHETIC_ENUM_ENTRIES_INDEX).is_some());
        assert!(
            decl.member_type_ref(db, SYNTHETIC_ENUM_ENTRIES_INDEX)
                .is_some()
        );
        let _ = file;
    }

    /// A classpath field's constant comes from its `ConstantValue`, typed as
    /// the field is, and a field that isn't a constant variable has none
    /// (JLS 4.12.4, REQ-9772).
    #[test]
    fn classpath_field_constant_comes_from_constant_value() {
        use vlie_types::constant::Constant as C;
        let jar = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../vlie-stubs/tests/fixtures/java-fixtures.jar");
        let bytes = vlie_stubs::JarReader::from_path(&jar)
            .unwrap()
            .read_class_bytes("com/example/Consts.class")
            .unwrap();
        let stub = Arc::new(vlie_stubs::parse_class_from_bytes(&bytes).unwrap());
        let decl = BytecodeTypeDecl {
            stub: stub.clone(),
            origin: DeclOrigin::Error,
            copy: vlie_stubs::ClassLocation {
                jar_index: 0,
                class_path: "com/example/Consts.class".into(),
            },
            compilation: None,
            java_view: false,
        };
        let db = TestDb::new();
        let constant = |name: &str| {
            let index = stub.members.iter().position(|m| m.name == name).unwrap();
            decl.member_constant(db.db(), index as u32)
        };
        assert_eq!(constant("I"), Some(C::Int(7)));
        assert_eq!(constant("B"), Some(C::Byte(-3)));
        assert_eq!(constant("C"), Some(C::Char(u16::from(b'x'))));
        assert_eq!(constant("Z"), Some(C::Boolean(true)));
        assert_eq!(constant("L"), Some(C::Long(1 << 40)));
        assert_eq!(constant("F"), Some(C::Float(0.1)));
        assert_eq!(constant("D"), Some(C::Double(1e7)));
        assert_eq!(constant("S"), Some(C::String("a1".into())));
        assert_eq!(constant("instance"), Some(C::Int(5)));
        assert_eq!(constant("NOT_CONSTANT"), None);
        assert_eq!(constant("notFinal"), None);
    }

    #[test]
    fn bytecode_jvm_view_excludes_kotlin_only_members() {
        let db = TestDb::new();
        let mut stub = vlie_stubs::ClassStub::new("pkg.C".into());
        stub.kotlin_info = Some(vlie_stubs::KotlinClassInfo::default());
        stub.members.push(vlie_stubs::MemberStub {
            name: "old".into(),
            kotlin_only: true,
            ..Default::default()
        });
        stub.members.push(vlie_stubs::MemberStub {
            name: "current".into(),
            ..Default::default()
        });
        let decl = Arc::new(TypeDecl::bytecode(
            Arc::new(stub),
            DeclOrigin::Bytecode,
            vlie_stubs::ClassLocation {
                jar_index: 0,
                class_path: "pkg/C.class".into(),
            },
        ));
        assert_eq!(decl.members(db.db()).len(), 2);
        assert!(
            decl.members_named_in(db.db(), vlie_common::Language::Java, &Name::new("old"))
                .is_empty()
        );
        assert_eq!(
            decl.members_named_in(db.db(), vlie_common::Language::Kotlin, &Name::new("old"))
                .len(),
            1
        );
        assert_eq!(
            decl.members_named_in(db.db(), vlie_common::Language::Java, &Name::new("current"))
                .len(),
            1
        );
        assert!(
            decl.members_named_in(
                db.db(),
                vlie_common::Language::Kotlin,
                &Name::new("current")
            )
            .is_empty()
        );
        let java = decl.with_jvm_view();
        assert_eq!(java.members(db.db()).len(), 1);
        assert_eq!(java.members(db.db())[0].member_index, 1);
        assert!(java.member(db.db(), 0).is_none());
        assert_eq!(java.member(db.db(), 1).unwrap().name, Name::new("current"));
        assert!(Arc::ptr_eq(&java, &decl.with_jvm_view()));
    }

    /// A readable class file with no `@Metadata` is a Java class and proves
    /// it has no companion; Kotlin metadata that is missing from a class, did
    /// not decode, or sits in an unreadable class file proves nothing.
    #[test]
    fn bytecode_companion_fact_separates_absence_from_missing_metadata() {
        use vlie_stubs::KotlinClassInfo;
        let fact = |mutate: &dyn Fn(&mut vlie_stubs::ClassStub)| {
            let mut stub = vlie_stubs::ClassStub::new("pkg.C".into());
            mutate(&mut stub);
            let decl = BytecodeTypeDecl {
                stub: Arc::new(stub),
                origin: DeclOrigin::Error,
                copy: vlie_stubs::ClassLocation {
                    jar_index: 0,
                    class_path: "pkg/C.class".into(),
                },
                compilation: None,
                java_view: false,
            };
            decl.companion_fact(TestDb::new().db())
        };
        let kotlin = |info: KotlinClassInfo| {
            move |stub: &mut vlie_stubs::ClassStub| {
                stub.kotlin_info = Some(info.clone());
            }
        };
        assert_eq!(fact(&|_| {}), CompanionFact::Absent, "Java class file");
        assert_eq!(
            fact(&kotlin(KotlinClassInfo::default())),
            CompanionFact::Absent,
            "Kotlin class without a companion"
        );
        assert_eq!(
            fact(&kotlin(KotlinClassInfo {
                companion_object_name: Some("Named".into()),
                ..KotlinClassInfo::default()
            })),
            CompanionFact::Declared(Name::new("Named")),
        );
        assert_eq!(
            fact(&kotlin(KotlinClassInfo {
                metadata_undecoded: true,
                ..KotlinClassInfo::default()
            })),
            CompanionFact::Unknown,
            "undecodable metadata"
        );
        assert_eq!(
            fact(&|stub| {
                stub.unreadable = Some(vlie_stubs::UnreadableClass::Rejected(
                    "class file version".into(),
                ));
            }),
            CompanionFact::Unknown,
            "unreadable class file"
        );
    }

    #[test]
    fn named_type_ref_splits_nested_binary_name_into_qualifier_segments() {
        // Regression test: a nested class's *binary* name keeps its
        // enclosing classes joined by `$` (`Collector$MetricFamilySamples`,
        // as it appears inside a generic signature's type argument), unlike
        // a dotted source-level reference (`Collector.MetricFamilySamples`).
        // Left as one flat name containing a literal `$`, the two forms mint
        // distinct `TypeId`s for what is really the same class — a spurious
        // `J08001 IncompatibleTypes` between two occurrences of the same
        // type. `named_type_ref` must split `$` into extra qualifier
        // segments so both forms resolve through the same nested-type path.
        let type_ref = named_type_ref(
            "io.prometheus.client.Collector$MetricFamilySamples",
            Box::new([]),
            crate::item_tree::Nullability::Unknown,
        );
        match type_ref {
            TypeRef::Named {
                qualifier, name, ..
            } => {
                assert_eq!(
                    qualifier.iter().map(|n| n.as_str()).collect::<Vec<_>>(),
                    ["io", "prometheus", "client", "Collector"]
                );
                assert_eq!(name.as_str(), "MetricFamilySamples");
            }
            other => panic!("expected TypeRef::Named, got {other:?}"),
        }
    }

    /// Regression test (#327): a bytecode field/param/return descriptor like
    /// `[[I` (`int[][]`) parses in `vlie-stubs` as one flat
    /// `TypeRef::Array { inner: Single("int"), dims: 2 }` — `dims` counted up
    /// front, `inner` always the single leaf element type, never a nested
    /// `Array`. `stub_type_ref_to_def_type_ref` used to destructure this with
    /// `Array { inner, .. }`, discarding `dims` and always wrapping exactly
    /// one `TypeRef::Array` layer regardless of the real dimension count —
    /// silently downgrading `int[][]` to `int[]` in Vlie's type model for any
    /// classfile-resolved 2+-D array (invisible for 1-D arrays, since
    /// dropping the ignored `dims == 1` still yields one wrap by chance).
    #[test]
    fn stub_array_type_ref_preserves_all_dimensions() {
        let two_d_int_array = vlie_stubs::TypeRef::Array {
            inner: Box::new(vlie_stubs::TypeRef::Single("int".into())),
            dims: 2,
        };
        let converted = stub_type_ref_to_def_type_ref(&two_d_int_array);
        match converted {
            TypeRef::Array { element, .. } => match *element {
                TypeRef::Array { element: inner, .. } => match *inner {
                    TypeRef::Primitive(_) => {}
                    other => panic!("expected the innermost element to be `int`, got {other:?}"),
                },
                other => panic!("expected a second `TypeRef::Array` layer, got {other:?}"),
            },
            other => panic!("expected `TypeRef::Array`, got {other:?}"),
        }
    }

    /// Looks up the `TypeDecl` for the top-level class named `name`
    /// via the workspace type index.
    fn decl_for(db: &dyn Db, name: &str) -> Arc<TypeDecl> {
        decl_for_in(db, "", name)
    }

    /// Looks up the `TypeDecl` for the top-level class named `name` in
    /// `package` via the workspace type index.
    fn decl_for_in(db: &dyn Db, package: &str, name: &str) -> Arc<TypeDecl> {
        let index = workspace_type_index(db);
        let hits = index.types_in_package(package);
        let (_, type_id) = hits
            .iter()
            .find(|(n, _)| n.as_str() == name)
            .unwrap_or_else(|| panic!("type '{name}' not found in package '{package}'"));
        type_decl(db, *type_id)
    }

    /// Regression test: `members()`'s `member_index` must be the member's
    /// actual position in `class_item.members` — a nested type declared
    /// before a method previously left `member_index` a skip-compacted rank
    /// among decl-producing kinds instead, so `cls.members.get(member_index)`
    /// (used throughout overload resolution, `throws`-clause lookup, etc.) read
    /// straight past the nested type into the *next* member's declaration.
    #[test]
    fn member_index_accounts_for_a_preceding_nested_type() {
        let mut db = TestDb::new();
        db.add_java(
            r#"class C {
                class Nested {}
                void m() {}
            }"#,
        );
        db.seal_workspace();

        let c = decl_for(db.db(), "C");
        assert_eq!(&*c.nested_types(db.db()), &[0]);
        let m = c
            .members_by_name(db.db(), &Name::new("m"))
            .first()
            .cloned()
            .expect("m must be found");
        assert_eq!(
            m.member_index, 1,
            "m's member_index must be its raw position (1), not a nested-type-skipping rank (0)"
        );
    }

    #[test]
    fn supertypes_are_the_references_a_declaration_writes() {
        // Neither an import nor an implicit root takes part, and the first
        // supertype of a Kotlin class stands in the superclass's place.
        let mut db = TestDb::new();
        db.add_java("import p.Base; class J extends Base<String> implements q.I, Missing {}");
        db.add_java("class Bare {}");
        db.add_kotlin("class K : I, Base<String>()");
        db.seal_workspace();
        let db = db.db();
        let name = |ty: &TypeRef| match ty {
            TypeRef::Named {
                qualifier, name, ..
            } => qualifier
                .iter()
                .chain([name])
                .map(Name::as_str)
                .collect::<Vec<_>>()
                .join("."),
            other => panic!("{other:?}"),
        };
        let written = |class: &str| {
            let decl = decl_for(db, class);
            assert!(decl.binary_supertypes(db).is_none(), "{class}");
            (
                decl.superclass().as_ref().map(name),
                decl.interfaces().iter().map(name).collect::<Vec<_>>(),
            )
        };
        let some = |name: &str| Some(name.to_owned());
        assert_eq!(
            written("J"),
            (some("Base"), vec!["q.I".to_owned(), "Missing".to_owned()])
        );
        assert_eq!(written("Bare"), (None, vec![]));
        assert_eq!(written("K"), (some("I"), vec!["Base".to_owned()]));
    }

    // ── BytecodeTypeDecl — fixture JAR tests (#278) ───────────────────────────

    fn fixture_jar_path(name: &str) -> std::path::PathBuf {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../vlie-stubs/tests/fixtures")
            .join(name)
    }

    fn setup_fixture_jar(jar_name: &str) -> vlie_salsa::VlieDatabase {
        use std::sync::Arc;
        use vlie_salsa::{ClasspathInput, FileId, JarEntry, VlieDatabase, Workspace};

        let jar = fixture_jar_path(jar_name);
        let entry = JarEntry::new(jar, [0u8; 16]);
        let jars: Arc<[JarEntry]> = Arc::from(vec![entry].as_slice());
        let mut db = VlieDatabase::new();
        let cp = ClasspathInput::new(&db, jars);
        db.set_classpath(cp);
        let empty_files: Arc<[FileId]> = Arc::from([]);
        let w = Workspace::new(&db, empty_files);
        db.set_workspace_handle(w);
        db
    }

    fn bytecode_decl_for(db: &vlie_salsa::VlieDatabase, class_fqn: &str) -> Arc<TypeDecl> {
        let pkg = class_fqn.rsplit_once('.').map(|(p, _)| p).unwrap_or("");
        let simple = class_fqn
            .rsplit_once('.')
            .map(|(_, n)| n)
            .unwrap_or(class_fqn);
        // Classpath types resolve lazily now (not eagerly in the type index).
        let type_id = crate::classpath_type_id(db, pkg, simple)
            .unwrap_or_else(|| panic!("{class_fqn} not on classpath"));
        type_decl(db, type_id)
    }

    /// #278: `BytecodeTypeDecl::kind()` returns the correct kind for a Java interface.
    #[test]
    fn bytecode_type_decl_java_interface_kind() {
        let db = setup_fixture_jar("java-fixtures.jar");
        let decl = bytecode_decl_for(&db, "com.example.Swimmer");
        assert_eq!(decl.kind(&db), DeclKind::Interface);
    }

    /// #278: `BytecodeTypeDecl::members()` returns the declared members of a class.
    #[test]
    fn bytecode_type_decl_java_class_has_members() {
        let db = setup_fixture_jar("java-fixtures.jar");
        let decl = bytecode_decl_for(&db, "com.example.Animal");
        let members = decl.members(&db);
        assert!(
            !members.is_empty(),
            "Animal must expose members via BytecodeTypeDecl"
        );
        let names: Vec<&str> = members.iter().map(|m| m.name.as_str()).collect();
        assert!(
            names.contains(&"getName"),
            "Animal must expose getName() member"
        );
    }

    /// #278: `TypeDecl::binary_supertypes` resolves the interfaces of a class file.
    #[test]
    fn bytecode_type_decl_java_class_interfaces_resolve() {
        let db = setup_fixture_jar("java-fixtures.jar");
        let decl = bytecode_decl_for(&db, "com.example.Dog");
        let ifaces = decl.binary_supertypes(&db).unwrap().interfaces;
        // Dog implements Swimmer; there should be exactly 1 interface.
        assert_eq!(
            ifaces.len(),
            1,
            "Dog implements exactly one interface (Swimmer)"
        );
    }

    /// #278: `TypeDecl::binary_supertypes` resolves the superclass of a class file.
    #[test]
    fn bytecode_type_decl_java_class_superclass_resolves() {
        let db = setup_fixture_jar("java-fixtures.jar");
        let decl = bytecode_decl_for(&db, "com.example.Dog");
        let sc = decl.binary_supertypes(&db).unwrap().superclass;
        assert!(
            sc.is_some(),
            "Dog extends Animal; superclass must resolve to Some(ordinal)"
        );
    }

    /// #278: `BytecodeTypeDecl::visibility()` reflects the access flags.
    #[test]
    fn bytecode_type_decl_visibility_reflects_access_flags() {
        let db = setup_fixture_jar("java-fixtures.jar");
        let decl = bytecode_decl_for(&db, "com.example.Swimmer");
        assert_eq!(decl.visibility(&db), Visibility::Public);
    }
}

#[cfg(test)]
mod mapped_types {
    use vlie_stubs::kotlin_mapped_name;

    use super::*;

    /// The Kotlin specification's mapped types: a Kotlin core name and its JVM
    /// counterpart denote one type. Both the read-only and the mutable Kotlin
    /// name map to the same JVM name, which is what lets a Java `List` satisfy
    /// either — Kotlin's own rule for a platform type.
    #[test]
    fn kotlin_core_names_map_to_their_jvm_counterparts() {
        assert_eq!(
            jvm_mapped_name("kotlin.Any", vlie_common::TargetPlatform::Common),
            "kotlin.Any"
        );
        assert_eq!(
            jvm_mapped_name("kotlin.collections.List", vlie_common::TargetPlatform::Jvm),
            "java.util.List"
        );
        assert_eq!(
            jvm_mapped_name(
                "kotlin.collections.MutableList",
                vlie_common::TargetPlatform::Jvm
            ),
            "java.util.List"
        );
        assert_eq!(
            jvm_mapped_name("kotlin.Any", vlie_common::TargetPlatform::Jvm),
            "java.lang.Object"
        );
        assert_eq!(
            jvm_mapped_name("kotlin.String", vlie_common::TargetPlatform::Jvm),
            "java.lang.String"
        );
        assert_eq!(
            jvm_mapped_name(
                "kotlin.collections.Iterable",
                vlie_common::TargetPlatform::Jvm
            ),
            "java.lang.Iterable"
        );
        // An unmapped name is returned unchanged — the table must never
        // silently equate two unrelated types.
        assert_eq!(
            jvm_mapped_name("com.example.List", vlie_common::TargetPlatform::Jvm),
            "com.example.List"
        );
        assert_eq!(
            jvm_mapped_name("java.util.List", vlie_common::TargetPlatform::Jvm),
            "java.util.List"
        );
    }

    /// A row of the mapped-type table, checked in both directions: the Kotlin
    /// name maps to the JVM name on JVM and Android, stays unchanged elsewhere,
    /// and the JVM name maps back to the read-only Kotlin name. Each row is its
    /// own test so a failure names the row.
    macro_rules! mapped_row {
        ($test:ident, $kotlin:literal, $jvm:literal $(, mutable $mutable:literal)?) => {
            #[test]
            fn $test() {
                use vlie_common::TargetPlatform;
                assert_eq!(jvm_mapped_name($kotlin, TargetPlatform::Jvm), $jvm);
                assert_eq!(jvm_mapped_name($kotlin, TargetPlatform::Common), $kotlin);
                assert_eq!(kotlin_mapped_name($jvm), Some($kotlin));
                $(
                    assert_eq!(jvm_mapped_name($mutable, TargetPlatform::Jvm), $jvm);
                    assert_eq!(jvm_mapped_name($mutable, TargetPlatform::Common), $mutable);
                    assert_ne!(kotlin_mapped_name($jvm), Some($mutable));
                )?
            }
        };
    }

    mapped_row!(row_any, "kotlin.Any", "java.lang.Object");
    mapped_row!(row_string, "kotlin.String", "java.lang.String");
    mapped_row!(
        row_char_sequence,
        "kotlin.CharSequence",
        "java.lang.CharSequence"
    );
    mapped_row!(row_comparable, "kotlin.Comparable", "java.lang.Comparable");
    mapped_row!(row_number, "kotlin.Number", "java.lang.Number");
    mapped_row!(row_throwable, "kotlin.Throwable", "java.lang.Throwable");
    mapped_row!(row_cloneable, "kotlin.Cloneable", "java.lang.Cloneable");
    mapped_row!(
        row_annotation,
        "kotlin.Annotation",
        "java.lang.annotation.Annotation"
    );
    mapped_row!(
        row_iterable,
        "kotlin.collections.Iterable",
        "java.lang.Iterable",
        mutable "kotlin.collections.MutableIterable"
    );
    mapped_row!(
        row_collection,
        "kotlin.collections.Collection",
        "java.util.Collection",
        mutable "kotlin.collections.MutableCollection"
    );
    mapped_row!(
        row_list,
        "kotlin.collections.List",
        "java.util.List",
        mutable "kotlin.collections.MutableList"
    );
    mapped_row!(
        row_set,
        "kotlin.collections.Set",
        "java.util.Set",
        mutable "kotlin.collections.MutableSet"
    );
    mapped_row!(
        row_map,
        "kotlin.collections.Map",
        "java.util.Map",
        mutable "kotlin.collections.MutableMap"
    );
    mapped_row!(
        row_map_entry,
        "kotlin.collections.Map.Entry",
        "java.util.Map.Entry",
        mutable "kotlin.collections.MutableMap.MutableEntry"
    );
    mapped_row!(
        row_iterator,
        "kotlin.collections.Iterator",
        "java.util.Iterator",
        mutable "kotlin.collections.MutableIterator"
    );
    mapped_row!(
        row_list_iterator,
        "kotlin.collections.ListIterator",
        "java.util.ListIterator",
        mutable "kotlin.collections.MutableListIterator"
    );

    /// An extension on a boxed primitive is found by its Kotlin type, for
    /// every primitive the type model has.
    #[test]
    fn a_wrapper_class_has_the_receiver_key_of_its_primitive() {
        for primitive in vlie_types::PrimitiveType::ALL {
            assert_eq!(
                vlie_stubs::receiver_key(primitive.boxed_class_name()),
                format!("kotlin.{}", primitive.kotlin_name())
            );
        }
    }

    #[test]
    fn unmapped_jvm_name_has_no_kotlin_name() {
        assert_eq!(kotlin_mapped_name("com.example.List"), None);
        assert_eq!(kotlin_mapped_name("java.util.ArrayList"), None);
    }

    /// Kotlin member lookup on a compiled Kotlin class resolves metadata
    /// names and excludes JVM-only property accessors/backing fields
    /// (`PropertyPart`), `$default` bridges (`DefaultBridge`), and JVM-only
    /// names of renamed functions (`@JvmName`, value-class mangling), while
    /// Java lookup still sees the class file's JVM members.
    #[test]
    fn kotlin_member_lookup_hides_jvm_property_parts_bridges_and_renamed_names() {
        use vlie_common::Language;
        use vlie_stubs::kotlin_model::{
            JvmPropertySignature, KotlinFunction, KotlinMemberInfo, KotlinMemberKind,
            KotlinModality, KotlinModifiers, KotlinProperty, KotlinPropertyRole, KotlinType,
            KotlinVisibility,
        };
        use vlie_stubs::{ClassStub, MemberKind, MemberStub};

        let make_fn = |name: &str| KotlinFunction {
            name: SmolStr::new(name),
            visibility: KotlinVisibility::Public,
            modality: KotlinModality::Final,
            member_kind: KotlinMemberKind::Declaration,
            modifiers: KotlinModifiers(0),
            type_parameters: Vec::new(),
            receiver: None,
            context_receivers: Vec::new(),
            context_parameters: Vec::new(),
            value_parameters: Vec::new(),
            return_type: KotlinType::class("kotlin.Unit"),
            contract: None,
            jvm_signature: None,
            annotations: Vec::new(),
            hidden_api_since: None,
        };
        let make_prop = |name: &str, is_var: bool| KotlinProperty {
            name: SmolStr::new(name),
            visibility: KotlinVisibility::Public,
            modality: KotlinModality::Final,
            member_kind: KotlinMemberKind::Declaration,
            modifiers: KotlinModifiers(0).with(KotlinModifiers::VAR, is_var),
            type_parameters: Vec::new(),
            receiver: None,
            context_receivers: Vec::new(),
            context_parameters: Vec::new(),
            return_type: KotlinType::class("kotlin.String"),
            getter: None,
            setter: None,
            setter_parameter: None,
            getter_contract: None,
            jvm: JvmPropertySignature::default(),
            annotations: Vec::new(),
            hidden_api_since: None,
        };
        let method_kind = MemberKind::Method {
            is_static: false,
            is_default: false,
            is_vararg: false,
        };

        let mut stub = ClassStub::new("pkg.Sample".into());
        stub.members = vec![
            // 0: getter of `val simpleName`
            MemberStub {
                name: "getSimpleName".into(),
                kind: method_kind.clone(),
                kotlin_info: Some(KotlinMemberInfo::PropertyPart {
                    property: "simpleName".into(),
                    role: KotlinPropertyRole::Getter,
                }),
                ..MemberStub::default()
            },
            // 1: backing field of `val simpleName`
            MemberStub {
                name: "simpleName".into(),
                kind: MemberKind::Field {
                    is_static: false,
                    is_volatile: false,
                },
                kotlin_info: Some(KotlinMemberInfo::PropertyPart {
                    property: "simpleName".into(),
                    role: KotlinPropertyRole::BackingField,
                }),
                ..MemberStub::default()
            },
            // 2: `val simpleName` property
            MemberStub {
                name: "simpleName".into(),
                kind: MemberKind::Property {
                    is_static: false,
                    is_var: false,
                    is_const: false,
                    is_lateinit: false,
                    getter: Some("getSimpleName".into()),
                    setter: None,
                    backing_field: Some("simpleName".into()),
                },
                kotlin_info: Some(KotlinMemberInfo::Property(Box::new(make_prop(
                    "simpleName",
                    false,
                )))),
                ..MemberStub::default()
            },
            // 3: getter of `var isOpen` (same JVM name as property)
            MemberStub {
                name: "isOpen".into(),
                kind: method_kind.clone(),
                kotlin_info: Some(KotlinMemberInfo::PropertyPart {
                    property: "isOpen".into(),
                    role: KotlinPropertyRole::Getter,
                }),
                ..MemberStub::default()
            },
            // 4: setter of `var isOpen`
            MemberStub {
                name: "setOpen".into(),
                kind: method_kind.clone(),
                kotlin_info: Some(KotlinMemberInfo::PropertyPart {
                    property: "isOpen".into(),
                    role: KotlinPropertyRole::Setter,
                }),
                ..MemberStub::default()
            },
            // 5: `var isOpen` property
            MemberStub {
                name: "isOpen".into(),
                kind: MemberKind::Property {
                    is_static: false,
                    is_var: true,
                    is_const: false,
                    is_lateinit: false,
                    getter: Some("isOpen".into()),
                    setter: Some("setOpen".into()),
                    backing_field: None,
                },
                kotlin_info: Some(KotlinMemberInfo::Property(Box::new(make_prop(
                    "isOpen", true,
                )))),
                ..MemberStub::default()
            },
            // 6: getter of `val first`
            MemberStub {
                name: "getFirst".into(),
                kind: method_kind.clone(),
                kotlin_info: Some(KotlinMemberInfo::PropertyPart {
                    property: "first".into(),
                    role: KotlinPropertyRole::Getter,
                }),
                ..MemberStub::default()
            },
            // 7: explicit Kotlin method also named `getFirst`
            MemberStub {
                name: "getFirst".into(),
                kind: method_kind.clone(),
                kotlin_info: Some(KotlinMemberInfo::Function(Box::new(make_fn("getFirst")))),
                ..MemberStub::default()
            },
            // 8: `$default` bridge
            MemberStub {
                name: "greet$default".into(),
                kind: method_kind.clone(),
                kotlin_info: Some(KotlinMemberInfo::DefaultBridge { of: "greet".into() }),
                ..MemberStub::default()
            },
            // 9: `@JvmName("jvmOnly") fun ktOnly()`
            MemberStub {
                name: "jvmOnly".into(),
                kind: method_kind.clone(),
                kotlin_info: Some(KotlinMemberInfo::Function(Box::new(make_fn("ktOnly")))),
                ..MemberStub::default()
            },
            // 10: value-class mangled `fun plus()`
            MemberStub {
                name: "plus-LRDsOJo".into(),
                kind: method_kind,
                kotlin_info: Some(KotlinMemberInfo::Function(Box::new(make_fn("plus")))),
                ..MemberStub::default()
            },
        ];

        let decl = TypeDecl::bytecode(
            Arc::new(stub),
            DeclOrigin::Bytecode,
            vlie_stubs::ClassLocation {
                jar_index: 0,
                class_path: "pkg/Sample.class".into(),
            },
        );
        let db = vlie_salsa::TestDb::new();
        let indices = |lang: Language, name: &str| -> Vec<u32> {
            decl.members_named_in(db.db(), lang, &Name::new(name))
                .iter()
                .map(|m| m.member_index)
                .collect()
        };

        // Kotlin hides property getters, setters, backing fields, `$default`
        // bridges, and JVM-only names of renamed functions.
        assert_eq!(
            indices(Language::Kotlin, "getSimpleName"),
            Vec::<u32>::new()
        );
        assert_eq!(indices(Language::Kotlin, "simpleName"), vec![2]);
        assert_eq!(indices(Language::Kotlin, "isOpen"), vec![5]);
        assert_eq!(indices(Language::Kotlin, "setOpen"), Vec::<u32>::new());
        assert_eq!(indices(Language::Kotlin, "getFirst"), vec![7]);
        assert_eq!(
            indices(Language::Kotlin, "greet$default"),
            Vec::<u32>::new()
        );
        assert_eq!(indices(Language::Kotlin, "jvmOnly"), Vec::<u32>::new());
        assert_eq!(indices(Language::Kotlin, "ktOnly"), vec![9]);
        assert_eq!(indices(Language::Kotlin, "plus-LRDsOJo"), Vec::<u32>::new());
        assert_eq!(indices(Language::Kotlin, "plus"), vec![10]);

        // Java still sees the class file's JVM members.
        assert_eq!(indices(Language::Java, "getSimpleName"), vec![0]);
        assert_eq!(indices(Language::Java, "simpleName"), vec![1, 2]);
        assert_eq!(indices(Language::Java, "isOpen"), vec![3, 5]);
        assert_eq!(indices(Language::Java, "setOpen"), vec![4]);
        assert_eq!(indices(Language::Java, "getFirst"), vec![6, 7]);
        assert_eq!(indices(Language::Java, "greet$default"), vec![8]);
        assert_eq!(indices(Language::Java, "jvmOnly"), vec![9]);
        assert_eq!(indices(Language::Java, "ktOnly"), Vec::<u32>::new());
        assert_eq!(indices(Language::Java, "plus-LRDsOJo"), vec![10]);
        assert_eq!(indices(Language::Java, "plus"), Vec::<u32>::new());
    }

    /// Legacy interface defaults produce a JVM instance method in each implementing
    /// Kotlin class, but only the interface declares that method in Kotlin metadata.
    #[test]
    fn kotlin_member_lookup_hides_legacy_interface_forwarders() {
        use vlie_common::Language;
        use vlie_stubs::{ClassStub, KotlinClassInfo, MemberKind, MemberStub};

        let db = vlie_salsa::TestDb::new();
        for (info, hides_forwarder) in [
            (Some(KotlinClassInfo::default()), true),
            (
                Some(KotlinClassInfo {
                    metadata_undecoded: true,
                    ..KotlinClassInfo::default()
                }),
                false,
            ),
            (None, false),
        ] {
            let mut stub = ClassStub::new("pkg.Build".into());
            stub.kotlin_info = info;
            stub.ambiguous_kotlin_function_members = vec![2, 3];
            stub.members = vec![
                MemberStub {
                    name: "plugins".into(),
                    kind: MemberKind::Method {
                        is_static: false,
                        is_default: false,
                        is_vararg: false,
                    },
                    ..MemberStub::default()
                },
                MemberStub {
                    name: "values".into(),
                    kind: MemberKind::Method {
                        is_static: true,
                        is_default: false,
                        is_vararg: false,
                    },
                    ..MemberStub::default()
                },
                MemberStub {
                    name: "ambiguous".into(),
                    kind: MemberKind::Method {
                        is_static: false,
                        is_default: false,
                        is_vararg: false,
                    },
                    ..MemberStub::default()
                },
                MemberStub {
                    name: "ambiguous".into(),
                    kind: MemberKind::Method {
                        is_static: false,
                        is_default: false,
                        is_vararg: false,
                    },
                    ..MemberStub::default()
                },
            ];
            let decl = TypeDecl::bytecode(
                Arc::new(stub),
                DeclOrigin::Bytecode,
                vlie_stubs::ClassLocation {
                    jar_index: 0,
                    class_path: "pkg/Build.class".into(),
                },
            );
            assert_eq!(
                decl.members_named_in(db.db(), Language::Kotlin, &Name::new("plugins"))
                    .is_empty(),
                hides_forwarder,
            );
            assert!(
                !decl
                    .members_named_in(db.db(), Language::Java, &Name::new("plugins"))
                    .is_empty()
            );
            assert!(
                !decl
                    .members_named_in(db.db(), Language::Kotlin, &Name::new("values"))
                    .is_empty()
            );
            assert_eq!(
                decl.members_named_in(db.db(), Language::Kotlin, &Name::new("ambiguous"))
                    .iter()
                    .count(),
                2
            );
            assert_eq!(
                decl.members_named_in(db.db(), Language::Java, &Name::new("ambiguous"))
                    .iter()
                    .count(),
                2
            );
        }
    }

    /// The facade package member query retains structural methods that an
    /// ambiguous metadata reconciliation left unmatched, but no forwarder.
    #[test]
    fn ambiguous_kotlin_facade_package_names_keep_recovery_candidates() {
        use vlie_stubs::{ClassStub, KotlinClassInfo, MemberKind, MemberStub};
        let mut stub = ClassStub::new("p.FKt".into());
        stub.kotlin_info = Some(KotlinClassInfo {
            is_file_facade: true,
            ..KotlinClassInfo::default()
        });
        stub.members = ["call", "call", "forwarder"]
            .into_iter()
            .map(|name| MemberStub {
                name: name.into(),
                kind: MemberKind::Method {
                    is_static: true,
                    is_default: false,
                    is_vararg: false,
                },
                ..MemberStub::default()
            })
            .collect();
        stub.ambiguous_kotlin_function_members = vec![0, 1];
        let decl = TypeDecl::bytecode(
            Arc::new(stub),
            DeclOrigin::Bytecode,
            vlie_stubs::ClassLocation {
                jar_index: 0,
                class_path: "p/FKt.class".into(),
            },
        );
        let db = vlie_salsa::TestDb::new();
        let members = decl.members(db.db());
        assert_eq!(decl.kotlin_package_member_name(&members[0]), Some("call"));
        assert_eq!(decl.kotlin_package_member_name(&members[1]), Some("call"));
        assert_eq!(decl.kotlin_package_member_name(&members[2]), None);
    }

    /// Real compiled JARs (`kotlin-fixtures.jar` and `java-fixtures.jar`) go
    /// through full `@kotlin.Metadata` reconciliation: Kotlin lookup hides
    /// `PropertyPart` getters (`DataPoint.getX`, `KotlinAnimal.getName`) and
    /// `DefaultBridge` (`DataPoint.copy$default`) while exposing properties
    /// (`x`, `name`) and Java binary getters (`Animal.getName`); Java lookup
    /// continues to see the JVM members.
    #[test]
    fn binary_jar_kotlin_vs_java_member_lookup() {
        use vlie_common::Language;

        let fixtures = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../vlie-stubs/tests/fixtures");
        let load = |jar_name: &str, class_path: &str| {
            let bytes = vlie_stubs::JarReader::from_path(&fixtures.join(jar_name))
                .unwrap()
                .read_class_bytes(class_path)
                .unwrap();
            let stub = Arc::new(vlie_stubs::parse_class_from_bytes(&bytes).unwrap());
            TypeDecl::bytecode(
                stub,
                DeclOrigin::Bytecode,
                vlie_stubs::ClassLocation {
                    jar_index: 0,
                    class_path: class_path.into(),
                },
            )
        };

        let db = vlie_salsa::TestDb::new();
        let data_point = load("kotlin-fixtures.jar", "com/example/DataPoint.class");
        let kt_animal = load("kotlin-fixtures.jar", "com/example/KotlinAnimal.class");
        let java_animal = load("java-fixtures.jar", "com/example/Animal.class");

        // Kotlin hides property getters and `$default` bridges on DataPoint.
        assert!(
            data_point
                .members_named_in(db.db(), Language::Kotlin, &Name::new("getX"))
                .is_empty()
        );
        assert!(
            data_point
                .members_named_in(db.db(), Language::Kotlin, &Name::new("getLabel"))
                .is_empty()
        );
        assert!(
            data_point
                .members_named_in(db.db(), Language::Kotlin, &Name::new("copy$default"))
                .is_empty()
        );
        assert!(
            data_point
                .members_named_in(db.db(), Language::Kotlin, &Name::new("x"))
                .iter()
                .all(|m| matches!(m.kind, MemberDeclKind::Property { .. }))
        );
        assert!(
            !data_point
                .members_named_in(db.db(), Language::Kotlin, &Name::new("x"))
                .is_empty()
        );
        assert!(
            data_point
                .members_named_in(db.db(), Language::Kotlin, &Name::new("copy"))
                .iter()
                .any(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
        );

        // Java still sees the JVM getters on DataPoint.
        assert!(
            data_point
                .members_named_in(db.db(), Language::Java, &Name::new("getX"))
                .iter()
                .any(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
        );
        assert!(
            data_point
                .members_named_in(db.db(), Language::Java, &Name::new("getLabel"))
                .iter()
                .any(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
        );

        // Kotlin hides `KotlinAnimal.getName`, but keeps Java `Animal.getName`.
        assert!(
            kt_animal
                .members_named_in(db.db(), Language::Kotlin, &Name::new("getName"))
                .is_empty()
        );
        assert!(
            kt_animal
                .members_named_in(db.db(), Language::Kotlin, &Name::new("name"))
                .iter()
                .any(|m| matches!(m.kind, MemberDeclKind::Property { .. }))
        );
        assert!(
            kt_animal
                .members_named_in(db.db(), Language::Java, &Name::new("getName"))
                .iter()
                .any(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
        );
        assert!(
            java_animal
                .members_named_in(db.db(), Language::Kotlin, &Name::new("getName"))
                .iter()
                .any(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
        );
        assert!(
            java_animal
                .members_named_in(db.db(), Language::Java, &Name::new("getName"))
                .iter()
                .any(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
        );
    }
}
