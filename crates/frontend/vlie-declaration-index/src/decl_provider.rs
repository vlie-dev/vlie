// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The declaration of a type: [`TypeDecl`] over the closed [`TypeDeclKind`],
//! one kind for each place a declaration comes from, a source item tree or a
//! class file stub, each answering the [`DeclProvider`] questions. Consumed by
//! name resolution and type inference.

mod bytecode;
mod bytecode_members;
mod bytecode_supertypes;
mod error;
pub mod kotlin_api;
/// Kotlin builtins projection.
pub mod kotlin_builtins;
/// Kotlin builtins members projection.
pub mod kotlin_builtins_members;
/// Kotlin types projection.
pub mod kotlin_types;
mod member_index;
mod method_type_params;
mod schema;
mod source;
mod source_facade;
mod source_supertypes;
mod type_decl;

pub use error::ErrorDecl;
pub use kotlin_api::{
    KotlinApiAvailability, KotlinApiUseSite, SinceKotlinVersion, class_gives_way,
    script_property_api_availability, source_api_availability, source_property_api_availability,
    top_level_fn_api_availability,
};
pub use kotlin_builtins::{
    KotlinBuiltinDecl, is_kotlin_builtin, kotlin_builtin_names, kotlin_builtin_type_id,
    kotlin_builtin_type_id_from, kotlin_builtin_type_id_in_view,
};
pub(crate) use kotlin_builtins::{builtin_of, is_kotlin_builtin_named, kotlin_builtin_entries};
pub use member_index::MembersNamed;
pub use schema::SchemaDecl;
pub use source::SourceTypeDecl;
pub use source_supertypes::expand_alias_in;
pub use type_decl::{TypeDecl, TypeDeclKind};
pub(crate) use vlie_declaration_types::bytecode_mapping::{binary_class_segments, split_stub_fqn};
pub use vlie_declaration_types::item_nav::{
    ClassWalk, ClassWalkEvent, class_member, compute_fqn, function_item, navigate_class_item,
    walk_class,
};
pub(crate) use vlie_declaration_types::{
    CompanionFact, DeclKind, InlineParamKind, ItemLoc, JavaMemberNullabilityInfo,
    JavaNullabilityScopes, MemberDecl, MemberDeclKind, ParamDecl, SYNTHETIC_ENUM_ENTRIES_INDEX,
    SourceLocation, SupertypeTypeArg, TypeParamDecl, inline_param_kind,
};

use std::fmt::Debug;
use std::sync::Arc;

use smol_str::SmolStr;
use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};

use vlie_item_tree::item_tree::{Annotation, Modifiers, Name, TypeRef, Visibility};

use vlie_declaration_types::types::synthetic_enum_entries_type_ref;

#[cfg(feature = "test-utils")]
thread_local! {
    static BOUND_VAR_WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(feature = "test-utils")]
pub(super) fn record_bound_var_work() {
    BOUND_VAR_WORK.with(|work| work.set(work.get() + 1));
}

#[cfg(feature = "test-utils")]
/// Reset the per-thread bound variable work counter.
pub fn reset_bound_var_work() {
    BOUND_VAR_WORK.with(|work| work.set(0));
}

#[cfg(feature = "test-utils")]
/// The number of bound variables visited on the current thread.
pub fn bound_var_work() -> usize {
    BOUND_VAR_WORK.with(std::cell::Cell::get)
}

/// The proof that [`DeclProvider::build_members`] is called by
/// [`TypeDecl`]'s member cache: no other crate can make one, so no caller
/// builds the members a second time around the cache.
#[derive(Copy, Clone, Debug)]
pub struct BuildMembersToken(());

impl BuildMembersToken {
    pub(super) fn new() -> Self {
        Self(())
    }
}

/// What every kind of declaration answers about itself. [`TypeDecl`]
/// dispatches to it through the closed [`TypeDeclKind`], so no declaration
/// is a trait object and each kind compares by its contents.
pub trait DeclProvider: Send + Sync + Debug + 'static {
    /// Fully-qualified name of this declaration.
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

    /// Nominal declaration kind (class, interface, enum, object, etc.).
    fn kind(&self, _db: &dyn Db) -> DeclKind;

    /// Declared visibility of this type.
    fn visibility(&self, _db: &dyn Db) -> Visibility;

    /// Declared and synthesized modifiers on this type.
    fn modifiers(&self, _db: &dyn Db) -> Modifiers;

    /// Declared type parameters of this type, in declaration order.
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

    /// Builds the declaration's member list for [`TypeDecl`]'s member cache.
    fn build_members(&self, db: &dyn Db, token: BuildMembersToken) -> Arc<[MemberDecl]>;

    /// Raw member indices of nested types declared directly inside this type.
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
    fn type_param_annotations(&self, _db: &dyn Db, _index: usize) -> Box<[Annotation]> {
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
    fn deprecation(&self, _db: &dyn Db) -> vlie_binary_declarations::Deprecation {
        vlie_binary_declarations::Deprecation::None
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
    fn member_deprecation(
        &self,
        _db: &dyn Db,
        _member_index: u32,
    ) -> vlie_binary_declarations::Deprecation {
        vlie_binary_declarations::Deprecation::None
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
    fn preview_api(&self, _db: &dyn Db) -> vlie_binary_declarations::PreviewApi {
        vlie_binary_declarations::PreviewApi::None
    }

    /// Why javac rejects this declaration's class file as a bad class file
    /// in a compilation at `versions` (see
    /// [`vlie_binary_declarations::ClassStub::rejected_at`]); `None` for a source
    /// declaration and a class file javac reads.
    fn rejected_at(&self, _db: &dyn Db, _versions: &vlie_core::TargetVersions) -> Option<SmolStr> {
        None
    }

    /// What javac's `ClassReader` notes while it reads the class file;
    /// `None` for a source declaration.
    fn read_notes(&self, _db: &dyn Db) -> Option<vlie_binary_declarations::ReadNotes> {
        None
    }

    /// Whether the member at `member_index` is a preview API.
    fn member_preview_api(
        &self,
        _db: &dyn Db,
        _member_index: u32,
    ) -> vlie_binary_declarations::PreviewApi {
        vlie_binary_declarations::PreviewApi::None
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
    /// [`Self::companion_object_name`].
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
    /// clause through `vlie_name_resolution::permitted_subtypes`, so it keeps the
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

    /// Annotations written on this declaration (or decoded from Kotlin metadata).
    fn annotations(&self, _db: &dyn Db) -> Arc<[Annotation]>;

    /// Source file and AST node id of this declaration, or `None` for non-source.
    fn source_location(&self, _db: &dyn Db) -> Option<SourceLocation>;

    /// Where this declaration originates from (source file, bytecode, error, etc.).
    fn origin(&self) -> DeclOrigin;

    /// The copy of a library class this declaration was read from, its
    /// archive's classpath position and its path there (ADR-0571); `None`
    /// for any declaration not read from a class file.
    fn class_copy(&self) -> Option<vlie_library_index::ClassLocation> {
        None
    }

    /// The real resolved type of the member at `member_index`, when available
    /// directly from declaration data (e.g. parsed bytecode signature data).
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

    /// Whether this Java class file's own or enclosing scope is `@NullMarked`
    /// (and not `@NullUnmarked`), for Java class files without Kotlin metadata.
    fn java_class_null_marked(&self, _db: &dyn Db) -> bool {
        false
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

    /// Whether the member at `member_index` declares type parameters of its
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
    ) -> Option<vlie_type_model::constant::Constant> {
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
    ) -> Option<Vec<vlie_binary_declarations::KotlinValueParam>> {
        None
    }

    /// Decoded Kotlin contract effects from `@kotlin.Metadata` for the member
    /// at `member_index`. Empty when the member carries no metadata contract.
    fn member_contract(
        &self,
        _db: &dyn Db,
        _member_index: u32,
    ) -> Arc<[vlie_declaration_types::ContractEffect]> {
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
    /// verify(T mock)`'s `T`, *not* its owning class's), when available
    /// directly (e.g. from a parsed bytecode method `Signature` attribute).
    /// `None` by default; only a provider that tracks per-method generics
    /// overrides it.
    fn member_generic_signature(
        &self,
        _db: &dyn Db,
        _member_index: u32,
    ) -> Option<Box<[TypeParamDecl]>> {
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
    /// default: callers fall back to `type_params().len()`-based positional
    /// substitution.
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
