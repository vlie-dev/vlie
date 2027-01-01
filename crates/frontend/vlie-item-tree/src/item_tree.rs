// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! ItemTree data model — per-file compact declaration summary.
//!
//! All types here are extracted from the diet-parsed CST and serialized to disk
//! by the cache layer. They must be stable across reparse cycles: a body-only
//! edit must produce an equal ItemTree.

use std::sync::Arc;

use rkyv::{Archive, Deserialize as Decode, Serialize as Encode};
use serde::{Deserialize, Serialize};
use smol_str::SmolStr;
use vlie_core::FileId;
pub use vlie_type_model::Nullability;

#[derive(Archive, Encode, Decode)]
#[rkyv(remote = Nullability)]
enum WireNullability {
    NotNull,
    Nullable,
    Unknown,
}

impl From<WireNullability> for Nullability {
    fn from(value: WireNullability) -> Self {
        match value {
            WireNullability::NotNull => Self::NotNull,
            WireNullability::Nullable => Self::Nullable,
            WireNullability::Unknown => Self::Unknown,
        }
    }
}

/// Identifier stored inline or in shared string storage. Cheap to clone.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct Name(SmolStr);

impl Name {
    /// Construct from any string-like value.
    pub fn new(s: impl Into<SmolStr>) -> Self {
        Self(s.into())
    }

    /// The underlying text.
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl ArchivedName {
    /// The underlying text, read in place.
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl std::fmt::Display for Name {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// Qualified package / module name (e.g. `com.example.app`).
///
/// Stored as a sequence of [`Name`] segments for efficient prefix matching.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct PackageName(pub Box<[Name]>);

impl PackageName {
    /// Iterate over the segments.
    pub fn segments(&self) -> &[Name] {
        &self.0
    }
}

/// Per-file compact declaration summary.
///
/// Extracted from the diet CST. Body edits can move later declarations
/// without changing their file-local IDs, so Salsa can reuse the summary.
///
/// This is a plain data struct (not a Salsa tracked struct). It is returned
/// wrapped in `Arc` from the `item_tree` Salsa query.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct ItemTree {
    /// File whose declaration surface this tree summarizes.
    #[rkyv(with = vlie_store::rkyv_with::Coordinate)]
    pub file: FileId,
    /// Top-level items in declaration order.
    pub items: Box<[Item]>,
    /// Imports (needed for name-resolution scope).
    pub imports: Box<[ImportItem]>,
    /// Package declaration (Java) or package directive (Kotlin).
    pub package: Option<PackageName>,
    /// File-level annotations (Kotlin `@file:`).
    pub file_annotations: Box<[Annotation]>,
}

/// The part of a file's [`ItemTree`] that resolves a type name any of its
/// declarations writes: the file, its package and its imports.
///
/// A source class's declaration holds this and its own class item, never
/// the whole tree, so an edit to another class of the file leaves the
/// declaration equal and Salsa backdates it (ADR-0862).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileHeader {
    /// The file whose tree this header heads.
    pub file: FileId,
    /// The file's package declaration (Java) or directive (Kotlin), or
    /// `None` for the unnamed package.
    pub package: Option<PackageName>,
    /// The file's imports, in source order.
    pub imports: Box<[ImportItem]>,
}

/// Import declaration.
///
/// An import holds what it names and nothing of where it is written: its
/// source span is file-local position data that shifts with every edit above
/// it, so it lives in [`crate::queries::import_spans`], index for index with
/// [`ItemTree::imports`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub enum ImportItem {
    /// `import com.example.Foo` (+ optional `as Alias`)
    Named {
        path: Box<[Name]>,
        alias: Option<Name>,
    },
    /// `import com.example.*`
    Star { path: Box<[Name]> },
    /// `import static com.example.Foo.bar` (Java)
    StaticNamed {
        path: Box<[Name]>,
        member: Name,
        alias: Option<Name>,
    },
    /// `import static com.example.Foo.*` (Java)
    StaticStar { path: Box<[Name]> },
    /// `import module com.example.mod;` (Java 25+, JEP 511) — imports the public
    /// API of every package exported by the named module. `name` is the dotted
    /// module name.
    Module { name: Box<[Name]> },
}

/// Visibility levels — Java + Kotlin unified.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Archive, Encode, Decode,
)]
pub enum Visibility {
    Public,
    Protected,
    /// Java default (no keyword).
    PackagePrivate,
    /// Kotlin `internal`.
    Internal,
    Private,
}

impl ArchivedVisibility {
    /// The level this stored one records.
    pub fn to_live(&self) -> Visibility {
        match self {
            Self::Public => Visibility::Public,
            Self::Protected => Visibility::Protected,
            Self::PackagePrivate => Visibility::PackagePrivate,
            Self::Internal => Visibility::Internal,
            Self::Private => Visibility::Private,
        }
    }
}

/// Modifier flags packed into a `u64` for compact storage.
///
/// Covers both Java and Kotlin modifiers. Uses `u64` to leave room for future
/// flags as both languages continue to evolve.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Archive, Encode, Decode,
)]
pub struct Modifiers(pub u64);

impl Modifiers {
    pub const ABSTRACT: Self = Self(1 << 0);
    pub const FINAL: Self = Self(1 << 1);
    pub const STATIC: Self = Self(1 << 2);
    /// Java `sealed` / Kotlin `sealed`.
    pub const SEALED: Self = Self(1 << 3);
    pub const DATA: Self = Self(1 << 4);
    pub const INLINE: Self = Self(1 << 5);
    /// Kotlin `value` class (formerly `inline class`).
    pub const VALUE: Self = Self(1 << 6);
    pub const OPEN: Self = Self(1 << 7);
    pub const OVERRIDE: Self = Self(1 << 8);
    pub const LATEINIT: Self = Self(1 << 9);
    pub const SUSPEND: Self = Self(1 << 10);
    pub const OPERATOR: Self = Self(1 << 11);
    pub const INFIX: Self = Self(1 << 12);
    pub const EXTERNAL: Self = Self(1 << 13);
    pub const TAILREC: Self = Self(1 << 14);
    pub const CROSSINLINE: Self = Self(1 << 15);
    pub const NOINLINE: Self = Self(1 << 16);
    pub const VARARG: Self = Self(1 << 17);
    pub const CONST: Self = Self(1 << 18);
    pub const EXPECT: Self = Self(1 << 19);
    pub const ACTUAL: Self = Self(1 << 20);
    pub const INNER: Self = Self(1 << 21);
    pub const COMPANION: Self = Self(1 << 22);
    /// Annotation class.
    pub const ANNOTATION: Self = Self(1 << 23);
    pub const ENUM: Self = Self(1 << 24);
    /// Java `native`.
    pub const NATIVE: Self = Self(1 << 25);
    /// Java `synchronized`.
    pub const SYNCHRONIZED: Self = Self(1 << 26);
    pub const TRANSIENT: Self = Self(1 << 27);
    pub const VOLATILE: Self = Self(1 << 28);
    /// Java `strictfp`.
    pub const STRICTFP: Self = Self(1 << 29);
    /// Java interface `default` method.
    pub const DEFAULT: Self = Self(1 << 30);
    /// Kotlin `fun interface`.
    pub const FUN: Self = Self(1 << 31);
    /// Java `non-sealed` (explicit unsealing).
    pub const NON_SEALED: Self = Self(1 << 32);
    /// Java `requires transitive`.
    pub const TRANSITIVE: Self = Self(1 << 33);
    /// Kotlin `reified` type parameter (transient parsing artifact — transferred
    /// to [`TypeParam::is_reified`] during ItemTree extraction).
    pub const REIFIED: Self = Self(1 << 34);
    /// The implicitly declared class of a Java compact source file (JLS
    /// 8.1.8), which no modifier keyword spells.
    pub const IMPLICIT: Self = Self(1 << 35);
    /// A Java declaration whose doc comment before its first token carries
    /// the `@deprecated` tag, which javac's parser turns into the
    /// declaration's `Flags.DEPRECATED` (`JavacParser.modifiersOpt`), as
    /// `@Deprecated` would. No modifier keyword spells it.
    pub const DEPRECATED_BY_DOC: Self = Self(1 << 36);
    /// A Kotlin `override` that writes no visibility modifier, whose
    /// visibility is the overridden member's, which only a read across the
    /// class's supertypes can name (ADR-0696). Its `visibility` reads
    /// `Public` until then.
    pub const INHERITED_VISIBILITY: Self = Self(1 << 37);
    /// A declaration provided by the Kotlin compiler, with no source body.
    pub const SYNTHETIC: Self = Self(1 << 38);
    /// A copy parameter whose default reads the corresponding property.
    pub const IMPLICIT_DEFAULT: Self = Self(1 << 39);
    /// A Kotlin primary constructor, which no modifier keyword tells from a
    /// secondary one.
    pub const PRIMARY: Self = Self(1 << 40);

    /// Empty modifier set. Used as default.
    pub const EMPTY: Self = Self(0);

    /// Whether any of the supplied modifier bits are present.
    pub fn contains(self, flag: Self) -> bool {
        self.0 & flag.0 != 0
    }

    /// Whether this class carries either the `value` modifier or the legacy
    /// `inline` class modifier.
    pub fn is_value_class(self) -> bool {
        self.contains(Self::VALUE) || self.contains(Self::INLINE)
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn is_inline(self) -> bool {
        self.contains(Self::INLINE)
    }

    pub fn is_sealed(self) -> bool {
        self.contains(Self::SEALED)
    }

    pub fn is_companion(self) -> bool {
        self.contains(Self::COMPANION)
    }

    pub fn is_non_sealed(self) -> bool {
        self.contains(Self::NON_SEALED)
    }
}

impl std::ops::BitOr for Modifiers {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for Modifiers {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl std::ops::BitAnd for Modifiers {
    type Output = Self;
    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}

impl Default for Modifiers {
    fn default() -> Self {
        Self::EMPTY
    }
}

/// An annotation instance (not the annotation class declaration).
///
/// Preserves the annotation name and the argument facts used by semantic checks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct Annotation {
    /// Annotation type name (unresolved, e.g. `"Override"`, `"JvmName"`).
    pub name: Name,
    /// Optional qualifier prefix (e.g. `kotlin.jvm` for `@kotlin.jvm.JvmName`).
    pub qualifier: Option<Box<[Name]>>,
    /// Arguments in source order.
    pub arguments: Box<[AnnotationArgument]>,
    /// The Kotlin use-site target written before the name, such as `get` in
    /// `@get:JvmName("title")`. `None` for Java and for an annotation with
    /// no target.
    pub use_site: Option<Name>,
}

impl Annotation {
    /// Whether this annotation's simple (unqualified) name equals `name`.
    /// Annotation markers are matched by simple name — the qualifier, when
    /// present, is not consulted here.
    pub fn simple_name_is(&self, name: &str) -> bool {
        self.name.as_str() == name
    }

    /// The class-literal targets of this annotation's arguments — the written
    /// name segments of each `Foo::class` argument (see
    /// [`AnnotationArgument::class_literal`]). Non-class-literal arguments are
    /// skipped. Used to read the marker list of an `@OptIn(A::class, B::class)`.
    pub fn class_literal_args(&self) -> impl Iterator<Item = &[Name]> {
        self.arguments
            .iter()
            .filter_map(|a| a.class_literal.as_deref())
    }
}

/// One argument in an annotation usage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
#[rkyv(serialize_bounds(__S: rkyv::ser::Sharing + rkyv::ser::Writer + rkyv::ser::Allocator, __S::Error: rkyv::rancor::Source))]
#[rkyv(deserialize_bounds(__D: rkyv::de::Pooling, __D::Error: rkyv::rancor::Source))]
#[rkyv(bytecheck(bounds(__C: rkyv::validation::ArchiveContext + rkyv::validation::SharedContext, __C::Error: rkyv::rancor::Source)))]
pub struct AnnotationArgument {
    /// Named parameter (e.g. `value =`). `None` for positional arguments.
    pub name: Option<Name>,

    /// When the argument is a class-literal expression (`Foo::class`,
    /// `a.b.Foo::class`), the referenced type's written name segments (qualifier
    /// segments first, simple name last). `None` for any other argument shape.
    /// Captured at collection time so opt-in / annotation-target resolution can
    /// read `@OptIn(Marker::class)` markers without re-parsing the source range.
    pub class_literal: Option<Box<[Name]>>,
    /// When the argument's value is a bare or qualified reference expression
    /// that is not a class literal — e.g. an enum-constant path such as
    /// `RequiresOptIn.Level.ERROR` or `Level.ERROR` — the last identifier
    /// segment (`"ERROR"`). `None` for any other argument shape (string/number
    /// literals, calls, collection literals, class literals, ...). Captured at
    /// collection time, the same way as [`Self::class_literal`], so opt-in
    /// `level` enforcement can read it without re-parsing the source range.
    pub enum_constant: Option<Name>,
    /// When the argument's value is the literal `true` or `false`, that
    /// value, as `@Deprecated(forRemoval = true)` writes one. `None` for any
    /// other argument shape.
    pub boolean: Option<bool>,
    /// Exact spelling of a numeric literal, including radix and suffix.
    pub number: Option<SmolStr>,
    /// For a constant string literal, its decoded text, such as `title` for `@JvmName("title")`.
    /// `None` for any other shape, so a value is never guessed.
    pub string_value: Option<SmolStr>,
    /// When the argument's value is a Java array initializer, `{"m", "_"}`,
    /// its elements, each captured as an argument of its own with no name.
    /// `None` for any other shape, a single value written without braces
    /// included (ADR-0687).
    #[rkyv(omit_bounds)]
    pub elements: Option<Box<[AnnotationArgument]>>,
    /// When the argument's value is a Java annotation, `@Deprecated` in
    /// `onMethod_ = @Deprecated`, that annotation (ADR-0688). `None` for any
    /// other shape.
    #[rkyv(omit_bounds)]
    pub annotation: Option<Box<Annotation>>,
}

impl Annotation {
    /// The string value of this annotation's first argument, as
    /// `@JvmName("title")` gives it.
    pub fn first_string_arg(&self) -> Option<&str> {
        self.arguments.first()?.string_value.as_deref()
    }

    /// Whether this annotation has the use-site target `target`.
    pub fn targets(&self, target: &str) -> bool {
        self.use_site.as_ref().is_some_and(|t| t.as_str() == target)
    }
}

/// Which declaration of a Kotlin class parameter with `val` or `var` an
/// annotation is on.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ClassParameterRole {
    /// The constructor's parameter.
    Parameter,
    /// The property it declares.
    Property,
}

impl ClassParameterRole {
    /// Whether an annotation with the use-site target `use_site` is on this
    /// declaration. One without a target is on both, because either can be
    /// what its class allows.
    pub fn has(self, use_site: Option<&str>) -> bool {
        match self {
            ClassParameterRole::Parameter => use_site.is_none_or(|target| target == "param"),
            ClassParameterRole::Property => use_site != Some("param"),
        }
    }
}

/// Type parameter declaration.
///
/// Note: [`Modifiers::REIFIED`] is a transient parsing artifact. It is
/// transferred to [`TypeParam::is_reified`] during ItemTree extraction and
/// never stored on a `TypeParam`'s modifier set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct TypeParam {
    pub name: Name,
    /// Upper bounds (`extends`/`:` clause).
    pub bounds: Box<[TypeRef]>,
    /// Kotlin variance annotation.
    pub variance: Variance,
    /// Kotlin `reified` (only valid on `inline fun` type parameters).
    pub is_reified: bool,
    /// The Java annotations written on the type parameter
    /// (`<@RequiresIdentity T>`), as names its scope resolves. Empty for
    /// Kotlin.
    pub annotations: Box<[Annotation]>,
}

/// Kotlin type-parameter variance.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Archive, Encode, Decode,
)]
pub enum Variance {
    Invariant,
    /// Kotlin `out`.
    Covariant,
    /// Kotlin `in`.
    Contravariant,
}

/// Top-level declaration item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub enum Item {
    /// Shared, so a class's declaration holds its own item without a copy
    /// and without the rest of the file (ADR-0862).
    Class(Arc<ClassItem>),
    /// Top-level Kotlin function.
    Function(FunctionItem),
    /// Top-level Kotlin property.
    Property(PropertyItem),
    /// Kotlin `typealias`.
    TypeAlias(TypeAliasItem),
    /// Java `module-info`.
    Module(ModuleItem),
}

/// Discriminator for class-like declarations.
///
/// Embedded in [`ClassItem`] to avoid a proliferation of similar `Item` variants.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Archive, Encode, Decode,
)]
pub enum ClassKind {
    Class,
    Interface,
    Enum,
    /// Java 16+ record.
    Record,
    /// `@interface` (Java) or `annotation class` (Kotlin).
    AnnotationDecl,
    /// Kotlin object declaration.
    Object,
    /// Kotlin companion object.
    CompanionObject,
}

impl ClassKind {
    /// Whether a member declared in this kind of type with no explicit access
    /// modifier is implicitly `public` rather than package-private.
    ///
    /// JLS §9.3 (fields) and §9.5 (member types) say so of an interface, and an
    /// annotation interface is one: §9.6 defines `@interface` as a kind of
    /// interface declaration, and its body takes constant and member type
    /// declarations under exactly those sections. Java only — the Kotlin
    /// collector never asks, its own members already defaulting to public.
    ///
    /// Spelled as a predicate because an annotation interface carries its own
    /// [`ClassKind::AnnotationDecl`], so every `== ClassKind::Interface` test
    /// silently excludes it: byte-buddy's `@interface FieldProxy { class
    /// Binder … }` made `FieldProxy.Binder` package-private and unreachable
    /// from another package (J04004), which is a use its own tests make
    /// constantly.
    pub fn members_are_implicitly_public(self) -> bool {
        matches!(self, ClassKind::Interface | ClassKind::AnnotationDecl)
    }

    /// Whether *this* kind of type, declared as a member of another, is
    /// implicitly `static` no matter what the enclosing type is.
    ///
    /// JLS §8.5.1 (member interface), §8.9 (member enum) and §8.10.1 (member
    /// record) — only a plain member `class` can be an inner class, and only
    /// when its enclosing type does not make its members static either (see
    /// [`ClassKind::member_types_are_implicitly_static`]).
    pub fn is_implicitly_static_as_member(self) -> bool {
        matches!(
            self,
            ClassKind::Interface | ClassKind::Enum | ClassKind::Record | ClassKind::AnnotationDecl
        )
    }

    /// Whether a member type declared in this kind of type is implicitly
    /// `static` — JLS §9.5 for an interface, and §9.6 for an annotation
    /// interface, which is one. So an interface's member `class` is static
    /// even though a class's is not.
    pub fn member_types_are_implicitly_static(self) -> bool {
        matches!(self, ClassKind::Interface | ClassKind::AnnotationDecl)
    }
}

/// A class, interface, enum, record, annotation type, or Kotlin object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
#[rkyv(serialize_bounds(__S: rkyv::ser::Sharing + rkyv::ser::Writer + rkyv::ser::Allocator, __S::Error: rkyv::rancor::Source))]
#[rkyv(deserialize_bounds(__D: rkyv::de::Pooling, __D::Error: rkyv::rancor::Source))]
#[rkyv(bytecheck(bounds(__C: rkyv::validation::ArchiveContext + rkyv::validation::SharedContext, __C::Error: rkyv::rancor::Source)))]
pub struct ClassItem {
    /// Stable CST pointer (for go-to-definition).
    pub ast_id: FileAstId,
    /// `None` for an unnamed or malformed declaration. An unnamed Kotlin
    /// companion has the name `Companion`.
    pub name: Option<Name>,
    pub kind: ClassKind,
    pub visibility: Visibility,
    pub modifiers: Modifiers,
    pub type_params: Box<[TypeParam]>,
    pub superclass: Option<TypeRef>,
    pub interfaces: Box<[TypeRef]>,
    /// Java `sealed` class `permits` clause.
    pub permits: Box<[TypeRef]>,
    /// Supertypes implemented by a Kotlin delegation expression.
    pub delegates: Box<[TypeRef]>,
    /// Java record components. Empty for non-records.
    pub record_components: Box<[ParamItem]>,
    #[rkyv(omit_bounds)]
    pub members: Box<[MemberItem]>,
    pub annotations: Box<[Annotation]>,
}

impl ClassItem {
    /// Whether this class is an opt-in *marker*: an `annotation class` itself
    /// annotated with `@RequiresOptIn` (or the deprecated `@Experimental`), which
    /// makes any API it annotates require opt-in at the use site. Matched by the
    /// marker annotation's simple name — the standard, qualifier-independent way
    /// opt-in markers are recognized.
    pub fn is_optin_marker(&self) -> bool {
        self.kind == ClassKind::AnnotationDecl
            && self
                .annotations
                .iter()
                .any(|a| a.simple_name_is("RequiresOptIn") || a.simple_name_is("Experimental"))
    }

    /// Whether this is a Java enum that is implicitly sealed because one of
    /// its constants has a class body (JLS 8.9); every other enum is
    /// implicitly final.
    pub fn is_implicitly_sealed_enum(&self) -> bool {
        self.kind == ClassKind::Enum
            && self
                .members
                .iter()
                .any(|m| matches!(m, MemberItem::EnumConstant(c) if c.has_body))
    }
}

/// A function or method declaration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct FunctionItem {
    pub ast_id: FileAstId,
    pub name: Name,
    pub visibility: Visibility,
    pub modifiers: Modifiers,
    pub type_params: Box<[TypeParam]>,
    pub params: Box<[ParamItem]>,
    pub return_type: Option<TypeRef>,
    /// Kotlin extension function receiver type.
    pub receiver_type: Option<TypeRef>,
    /// Kotlin `context(...)` parameters (Kotlin 2.4+). Empty for Java and for
    /// Kotlin functions without a `context(...)` clause.
    pub context_params: Box<[ParamItem]>,
    pub annotations: Box<[Annotation]>,
    /// Whether the declaration writes a body, a block or an expression
    /// body; `false` for an abstract, interface or `native` method with
    /// none. The body itself stays in the syntax tree.
    pub has_body: bool,
    /// `true` if the function uses expression-body syntax (`= expr`), which
    /// is a body, so [`Self::has_body`] holds too.
    pub has_expression_body: bool,
    /// Whether an annotation interface's element gives a default value,
    /// written after `default` in Java or as its Kotlin constructor
    /// parameter's default.
    pub has_default_value: bool,
    /// Declared checked-exception types (`throws A, B`); empty for Kotlin.
    pub throws: Box<[TypeRef]>,
}

/// A Kotlin property declaration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct PropertyItem {
    pub ast_id: FileAstId,
    pub name: Name,
    pub visibility: Visibility,
    pub modifiers: Modifiers,
    /// The type written on the property or its getter when it has no value.
    /// `None` when the type is inferred.
    pub type_ref: Option<TypeRef>,
    /// `true` = `var`, `false` = `val`.
    pub is_var: bool,
    /// An explicitly declared getter.
    pub has_getter: bool,
    /// Whether a setter exists, including the implicit setter of a var.
    pub has_setter: bool,
    /// Explicit accessor declarations, in source order.
    pub accessors: Box<[PropertyAccessor]>,
    /// Type parameters of an extension property.
    pub type_params: Box<[TypeParam]>,
    /// The `set` accessor's explicit visibility modifier (`private set` /
    /// `protected set` / `internal set`), or `None` when the setter has no
    /// explicit visibility modifier (it then inherits the property's own
    /// visibility).
    pub setter_visibility: Option<Visibility>,
    /// `true` when the property uses `by` delegation.
    pub has_delegate: bool,
    pub has_initializer: bool,
    /// The property's explicit backing field, `field: Type = value`.
    pub explicit_field: Option<ExplicitBackingField>,

    pub annotations: Box<[Annotation]>,
    /// Kotlin extension property receiver type.
    pub receiver_type: Option<TypeRef>,
    /// Kotlin `context(...)` parameters (Kotlin 2.4+). Empty for Kotlin
    /// properties without a `context(...)` clause.
    pub context_params: Box<[ParamItem]>,
}

/// A Kotlin property's explicit backing field. Code inside the class or file
/// that declares the property reads the field through the property's name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct ExplicitBackingField {
    /// `None` when the field's type is its initializer's.
    pub type_ref: Option<TypeRef>,
    pub has_initializer: bool,
}

/// One explicitly written property accessor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct PropertyAccessor {
    /// Declaration identity of the accessor.
    pub ast_id: FileAstId,
    /// True for a setter.
    pub setter: bool,
    /// An accessor with an explicit implementation.
    pub has_body: bool,
    /// A getter's written return type.
    pub return_type: Option<TypeRef>,
    /// The accessor's declared or inherited visibility.
    pub visibility: Visibility,
    /// Modifiers written directly on the accessor (e.g. `inline`).
    pub modifiers: Modifiers,
    /// Annotations written directly on the accessor.
    pub annotations: Box<[Annotation]>,
}

impl PropertyItem {
    /// Whether the declaration gives the property its value: an initializer,
    /// its own or its explicit field's, or a delegate.
    pub fn has_value(&self) -> bool {
        self.has_initializer
            || self.has_delegate
            || self
                .explicit_field
                .as_ref()
                .is_some_and(|field| field.has_initializer)
    }

    /// The type written for the property's stored value, `None` when the
    /// value itself gives it.
    pub fn stored_type_ref(&self) -> Option<&TypeRef> {
        match &self.explicit_field {
            Some(field) => field.type_ref.as_ref(),
            None => self.type_ref.as_ref(),
        }
    }

    /// Whether this property has a backing field that the constructor / an `init`
    /// block must assign on every path (the `MustBeInitialized` candidate).
    ///
    /// Sound (no false positives): a property requires backing-field
    /// initialization only when it is concrete (`!ABSTRACT`), not `lateinit`, has
    /// no initializer, is not delegated (`by`), and has no custom getter — a
    /// custom getter supplies reads without a backing field. Interface / abstract
    /// members and computed properties are excluded, so a property that clears
    /// this bar genuinely leaves an uninitialized field unless an `init` block
    /// assigns it. An extension property (which never has a backing field) is
    /// likewise excluded.
    pub fn requires_backing_field_init(&self) -> bool {
        !self.modifiers.contains(Modifiers::ABSTRACT)
            && !self.modifiers.contains(Modifiers::LATEINIT)
            && !self.has_value()
            && !self.has_getter
            && self.receiver_type.is_none()
    }
}

/// A Java field declaration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct FieldItem {
    pub ast_id: FileAstId,
    pub name: Name,
    pub visibility: Visibility,
    pub modifiers: Modifiers,
    pub type_ref: TypeRef,
    pub annotations: Box<[Annotation]>,
    /// Whether the declarator writes an initializer, `int a = 1`, which a
    /// processor plugin reads to tell a required field (ADR-0686).
    pub has_initializer: bool,
}

/// A constructor declaration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct ConstructorItem {
    pub ast_id: FileAstId,
    pub visibility: Visibility,
    pub modifiers: Modifiers,
    /// The constructor's own type parameters, `<U extends T> Box(U u)` (JLS
    /// 8.8.4). Empty for a Kotlin constructor, which declares none.
    pub type_params: Box<[TypeParam]>,
    pub params: Box<[ParamItem]>,
    pub annotations: Box<[Annotation]>,
    /// Declared checked-exception types (`throws A, B`).
    pub throws: Box<[TypeRef]>,
}

/// A Java instance or static initializer block (JLS 8.6, 8.7): a body of its
/// own, which javac attributes and checks like a method's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct InitializerItem {
    pub ast_id: FileAstId,
    /// Whether it is a `static` initializer.
    pub is_static: bool,
}

/// An enum constant declaration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
#[rkyv(serialize_bounds(__S: rkyv::ser::Sharing + rkyv::ser::Writer + rkyv::ser::Allocator, __S::Error: rkyv::rancor::Source))]
#[rkyv(deserialize_bounds(__D: rkyv::de::Pooling, __D::Error: rkyv::rancor::Source))]
#[rkyv(bytecheck(bounds(__C: rkyv::validation::ArchiveContext + rkyv::validation::SharedContext, __C::Error: rkyv::rancor::Source)))]
pub struct EnumConstantItem {
    pub ast_id: FileAstId,
    pub name: Name,
    pub annotations: Box<[Annotation]>,

    /// Members of the optional anonymous class body.
    #[rkyv(omit_bounds)]
    pub body_members: Box<[MemberItem]>,
    /// Whether the constant has a class body, even an empty one, which makes
    /// its enum not implicitly `final` (JLS 8.9).
    pub has_body: bool,
    /// Whether a doc comment before the constant's first token carries the
    /// `@deprecated` tag, which javac's parser turns into the constant's
    /// `Flags.DEPRECATED` (`JavacParser.enumeratorDeclaration`). Always
    /// `false` in Kotlin.
    pub deprecated_by_doc: bool,
}

/// A Kotlin `typealias` declaration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct TypeAliasItem {
    /// Includes expect and actual on platform aliases.
    pub modifiers: Modifiers,
    pub ast_id: FileAstId,
    pub name: Name,
    pub visibility: Visibility,
    pub type_params: Box<[TypeParam]>,
    /// The aliased type (always fully preserved).
    pub aliased_type: TypeRef,
    pub annotations: Box<[Annotation]>,
}

/// A Java `module-info` declaration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct ModuleItem {
    pub ast_id: FileAstId,
    pub name: Name,
    pub requires: Box<[ModuleRequires]>,
    pub exports: Box<[ModuleExports]>,
    pub opens: Box<[ModuleOpens]>,
    pub uses: Box<[TypeRef]>,
    pub provides: Box<[ModuleProvides]>,
}

/// `requires [transitive] [static] <module>;`
///
/// `modifiers`: only [`Modifiers::STATIC`] and [`Modifiers::TRANSITIVE`] are meaningful.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct ModuleRequires {
    pub module_name: PackageName,
    pub modifiers: Modifiers,
}

/// `exports <package> [to <module>, ...];`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct ModuleExports {
    pub package: PackageName,
    pub to: Box<[PackageName]>,
}

/// `opens <package> [to <module>, ...];`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct ModuleOpens {
    pub package: PackageName,
    pub to: Box<[PackageName]>,
}

/// `provides <service> with <impl>, ...;`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct ModuleProvides {
    pub service: TypeRef,
    pub impls: Box<[TypeRef]>,
}

/// A function / constructor parameter or record component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct ParamItem {
    pub name: Name,
    pub type_ref: TypeRef,
    /// Whether the Kotlin parameter writes a default value, `x: Int = 1`.
    pub has_default: bool,
    pub annotations: Box<[Annotation]>,
    /// Relevant flags: `VARARG`, `CROSSINLINE`, `NOINLINE`.
    pub modifiers: Modifiers,
}

impl ParamItem {
    /// Whether an argument may be omitted at a Kotlin call site.
    pub fn has_default(&self) -> bool {
        self.has_default || self.modifiers.contains(Modifiers::IMPLICIT_DEFAULT)
    }
}

/// A member of a class body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub enum MemberItem {
    Method(FunctionItem),
    Field(FieldItem),
    Property(PropertyItem),
    Constructor(ConstructorItem),
    EnumConstant(EnumConstantItem),
    /// A Java initializer block.
    Initializer(InitializerItem),
    /// Nested class, interface, enum, object, or companion object.
    Nested(Arc<ClassItem>),
    /// Kotlin local `typealias` declared inside a class body.
    TypeAlias(TypeAliasItem),
}

/// The name a constructor's declaration carries, the class-file name no
/// identifier can spell: a constructor is no member a name finds (JLS 8.2),
/// and its type parameters' owner is named so whatever its class is called.
pub const CONSTRUCTOR_NAME: &str = "<init>";

impl MemberItem {
    /// Whether the member is a value of its class and not of an instance: a
    /// `static` field or an enum entry. Kotlin reads one through the class,
    /// never through an instance receiver.
    pub fn is_static_value(&self) -> bool {
        match self {
            Self::Field(f) => f.modifiers.contains(Modifiers::STATIC),
            Self::EnumConstant(_) => true,
            _ => false,
        }
    }

    /// A compiler-supplied member with no body in the source.
    pub fn is_generated(&self) -> bool {
        match self {
            Self::Method(f) => f.modifiers.contains(Modifiers::SYNTHETIC),
            Self::Property(p) => p.modifiers.contains(Modifiers::SYNTHETIC),
            _ => false,
        }
    }

    /// The name that, with the member's location, makes the owner of the
    /// member's own type parameters: a method's name, or
    /// [`CONSTRUCTOR_NAME`] for a constructor. Every site that builds or
    /// labels a method or constructor's type-parameter owner takes the name
    /// from here, so a constructor's parameter and the body that reads it
    /// name one owner. `None` for a member that declares no type
    /// parameters.
    pub fn type_param_owner_name(&self) -> Option<&str> {
        match self {
            MemberItem::Method(m) => Some(m.name.as_str()),
            MemberItem::Constructor(_) => Some(CONSTRUCTOR_NAME),
            _ => None,
        }
    }
}

/// Unresolved type reference (text-level; not yet resolved to a `TypeId`).
///
/// Resolution is a semantic-layer concern and must not happen inside ItemTree
/// extraction (which must remain single-file and parse-only).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
#[rkyv(serialize_bounds(__S: rkyv::ser::Sharing + rkyv::ser::Writer + rkyv::ser::Allocator, __S::Error: rkyv::rancor::Source))]
#[rkyv(deserialize_bounds(__D: rkyv::de::Pooling, __D::Error: rkyv::rancor::Source))]
#[rkyv(bytecheck(bounds(__C: rkyv::validation::ArchiveContext + rkyv::validation::SharedContext, __C::Error: rkyv::rancor::Source)))]
pub enum TypeRef {
    Named {
        qualifier: Box<[Name]>,
        name: Name,
        /// The type arguments of `name` alone.
        #[rkyv(omit_bounds)]
        type_args: Box<[TypeRef]>,
        /// The type arguments written on each `qualifier` segment, as in
        /// `Outer<String>.Inner<Integer>`, whose `qualifier_args` are
        /// `[[String]]` and `type_args` `[Integer]`. Empty when no segment
        /// has any, which is the common case; otherwise one list per
        /// `qualifier` segment, in order.
        #[rkyv(omit_bounds)]
        qualifier_args: Box<[Box<[TypeRef]>]>,
        /// Three-state nullability: `NotNull` for a non-null type,
        /// `Nullable` for a nullable type, and `Unknown` for a Java
        /// platform type. Java source extraction records `Unknown`
        /// except for the non-null service and implementation types named
        /// by module `uses` and `provides` directives. The declaration
        /// view classifies Java annotations by resolved name.
        #[rkyv(with = WireNullability)]
        nullable: Nullability,
    },
    Array {
        #[rkyv(omit_bounds)]
        element: Box<TypeRef>,
        /// Nullability of this array dimension.
        #[serde(default = "platform_array_nullability")]
        #[rkyv(with = WireNullability)]
        nullable: Nullability,
    },
    Primitive(PrimitiveType),
    /// Kotlin function type: `(Params) -> Return` or `Receiver.(Params) -> Return`.
    Function {
        /// Context types before the extension receiver and value parameters.
        #[rkyv(omit_bounds)]
        context: Box<[TypeRef]>,
        /// Kotlin extension-function-type receiver.
        #[rkyv(omit_bounds)]
        receiver: Option<Box<TypeRef>>,
        #[rkyv(omit_bounds)]
        params: Box<[TypeRef]>,
        #[rkyv(omit_bounds)]
        ret: Box<TypeRef>,
        suspend: bool,
        /// See [`TypeRef::Named::nullable`].
        #[rkyv(with = WireNullability)]
        nullable: Nullability,
    },
    Wildcard {
        #[rkyv(omit_bounds)]
        bound: Option<(WildcardBound, Box<TypeRef>)>,
    },
    /// Kotlin's explicit non-null intersection `T & Any`.
    DefinitelyNonNull(#[rkyv(omit_bounds)] Box<TypeRef>),
    /// Annotations written on a type or a Kotlin type projection (JLS
    /// 9.7.4). They leave the type what it is, so a reader that asks only
    /// what a type is reads through them ([`TypeRef::unannotated`]).
    Annotated {
        annotations: Box<[Annotation]>,
        /// How many classes out of the one `inner` names the annotations
        /// stand on: `@A` in `@A Outer.@B Inner` stands one class out. 0 for
        /// the type itself.
        outward: u32,
        #[rkyv(omit_bounds)]
        inner: Box<TypeRef>,
    },
    /// Java `T extends A & B` intersection.
    Intersection(#[rkyv(omit_bounds)] Box<[TypeRef]>),
    /// A class file's type variable (`TT;`, JVMS 4.7.9.1): a type parameter
    /// of the member or class that declares it, never a class. Source text
    /// can't tell a type variable from a class by its name, so a source
    /// reference stays [`TypeRef::Named`] and its scope decides.
    TypeVariable {
        name: Name,
        /// See [`TypeRef::Named::nullable`].
        #[rkyv(with = WireNullability)]
        nullable: Nullability,
    },
    /// Unresolvable (source error or elided type).
    Error,
}

impl TypeRef {
    /// This type made nullable when `use_site` is, as `Alias?` makes the
    /// type `Alias` stands for.
    pub fn or_nullable(mut self, use_site: Nullability) -> Self {
        if use_site == Nullability::Nullable {
            let mut ty = &mut self;
            loop {
                match ty {
                    TypeRef::Named { nullable, .. } | TypeRef::Function { nullable, .. } => {
                        *nullable = Nullability::Nullable;
                        break;
                    }
                    TypeRef::Annotated { inner, .. } => ty = inner,
                    _ => break,
                }
            }
        }
        self
    }
}

fn platform_array_nullability() -> Nullability {
    Nullability::Unknown
}

impl TypeRef {
    /// The classifier and arguments beneath any type-use annotations.
    pub fn unannotated(&self) -> &Self {
        let mut ty = self;
        while let TypeRef::Annotated { inner, .. } = ty {
            ty = inner;
        }
        ty
    }

    /// The type the innermost array holds, or the type itself for no array,
    /// beneath any type-use annotations.
    pub fn innermost_element(&self) -> &Self {
        let mut ty = self.unannotated();
        while let TypeRef::Array { element, .. } = ty {
            ty = element.unannotated();
        }
        ty
    }

    /// [`Self::unannotated`], to change what is beneath the annotations.
    pub fn unannotated_mut(&mut self) -> &mut Self {
        match self {
            TypeRef::Annotated { inner, .. } => inner.unannotated_mut(),
            ty => ty,
        }
    }

    /// The class type `qualifier.name` with no type arguments and unknown
    /// nullability, as a Java source name a lookup asks about is written:
    /// `TypeRef::named([], Name::new("Object"))` is the simple name
    /// `Object`.
    pub fn named(qualifier: impl Into<Box<[Name]>>, name: Name) -> Self {
        TypeRef::Named {
            qualifier: qualifier.into(),
            name,
            type_args: Box::default(),
            qualifier_args: Box::default(),
            nullable: Nullability::Unknown,
        }
    }

    /// The class this function type is an application of, as kotlinc defines
    /// a function type: `kotlin.Function2<A, B, R>` for `(A, B) -> R` and
    /// for `A.(B) -> R`, and `kotlin.coroutines.SuspendFunctionN` for a
    /// `suspend` one. `None` for a type that is no function type.
    pub fn function_class(&self) -> Option<TypeRef> {
        let TypeRef::Function {
            context,
            receiver,
            params,
            ret,
            suspend,
            nullable,
        } = self.unannotated()
        else {
            return None;
        };
        let type_args: Box<[TypeRef]> = context
            .iter()
            .chain(receiver.as_deref())
            .chain(params)
            .chain([&**ret])
            .cloned()
            .collect();
        let arity = type_args.len() - 1;
        let (package, name): (&[&str], _) = if *suspend {
            (&["kotlin", "coroutines"], "SuspendFunction")
        } else {
            (&["kotlin"], "Function")
        };
        Some(TypeRef::Named {
            qualifier: package.iter().copied().map(Name::new).collect(),
            name: Name::new(smol_str::format_smolstr!("{name}{arity}")),
            type_args,
            qualifier_args: Box::default(),
            nullable: *nullable,
        })
    }

    /// Whether this is the simple type name `var`. Written as a local's or a
    /// lambda parameter's type, it asks for the type to be inferred from the
    /// release that restricts `var` (JLS 14.4.1, 15.27.1) and names a type
    /// `var` below it (JLS 3.9), so the stage that knows the release decides.
    pub fn is_var(&self) -> bool {
        matches!(self.unannotated(), TypeRef::Named { qualifier, name, type_args, .. }
            if qualifier.is_empty() && type_args.is_empty() && name.as_str() == "var")
    }

    /// The qualifier of a qualified name as a type reference of its own,
    /// `Out<String>` for `Out<String>.Inner`, with the arguments written on
    /// its last segment, or `None` for a simple name. Its head is a simple
    /// name from the same scope as the whole reference's, and it may name a
    /// package rather than a class.
    pub fn qualifier_type_ref(&self) -> Option<TypeRef> {
        let TypeRef::Named {
            qualifier,
            qualifier_args,
            ..
        } = self.unannotated()
        else {
            return None;
        };
        let (name, prefix) = qualifier.split_last()?;
        let (type_args, prefix_args) = match qualifier_args.split_last() {
            Some((last, rest)) => (last.clone(), rest.into()),
            None => (Box::default(), Box::default()),
        };
        Some(TypeRef::Named {
            qualifier: prefix.into(),
            name: name.clone(),
            type_args,
            qualifier_args: prefix_args,
            nullable: Nullability::NotNull,
        })
    }
}

/// JVM primitive types.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Archive, Encode, Decode,
)]
pub enum PrimitiveType {
    Boolean,
    Byte,
    Short,
    Int,
    Long,
    Float,
    Double,
    Char,
    Void,
}

/// Wildcard bound direction.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Archive, Encode, Decode,
)]
pub enum WildcardBound {
    /// `? extends T` (Java) / `out T` (Kotlin use-site variance).
    Extends,
    /// `? super T` (Java) / `in T` (Kotlin use-site variance).
    Super,
}

/// Stable pointer to a CST declaration node within a file.
///
/// Assigned by the `ItemTreeCollector` during extraction (not during parsing).
/// The collector visits declaration-bearing node kinds in pre-order, skipping
/// body/stub nodes, so IDs are identical whether the CST came from a diet or
/// full parse — satisfying the structural-consistency invariant (§8).
///
/// Survives reparsing as long as the declaration keeps its position in the
/// file-wide declaration walk.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Archive, Encode, Decode,
)]
pub struct FileAstId(pub u32);

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_core::FileId;

    fn dummy_file() -> FileId {
        FileId::new(0)
    }

    #[test]
    fn modifiers_bitops() {
        let m = Modifiers::ABSTRACT | Modifiers::FINAL;
        assert!(m.contains(Modifiers::ABSTRACT));
        assert!(m.contains(Modifiers::FINAL));
        assert!(!m.contains(Modifiers::STATIC));

        let n = m & Modifiers::FINAL;
        assert!(n.contains(Modifiers::FINAL));
        assert!(!n.contains(Modifiers::ABSTRACT));
        assert!(n.contains(Modifiers::FINAL | Modifiers::STATIC));
    }

    #[test]
    fn modifiers_is_empty() {
        assert!(Modifiers::EMPTY.is_empty());
        assert!(!Modifiers::ABSTRACT.is_empty());
    }

    #[test]
    fn modifiers_helpers() {
        assert!(Modifiers::INLINE.is_inline());
        assert!(Modifiers::SEALED.is_sealed());
        assert!(Modifiers::COMPANION.is_companion());
        assert!(Modifiers::NON_SEALED.is_non_sealed());
    }

    #[test]
    fn a_parameter_default_can_be_written_or_implicit() {
        let mut parameter = ParamItem {
            name: Name::new("value"),
            type_ref: TypeRef::Primitive(PrimitiveType::Int),
            has_default: false,
            annotations: Box::default(),
            modifiers: Modifiers::EMPTY,
        };
        assert!(!parameter.has_default());
        parameter.has_default = true;
        assert!(parameter.has_default());
        parameter.has_default = false;
        parameter.modifiers = Modifiers::IMPLICIT_DEFAULT;
        assert!(parameter.has_default());
    }

    #[test]
    fn item_tree_serde_roundtrip() {
        let tree = ItemTree {
            file: dummy_file(),
            items: Box::new([Item::TypeAlias(TypeAliasItem {
                modifiers: Modifiers::EMPTY,
                ast_id: FileAstId(0),
                name: Name::new("MyAlias"),
                visibility: Visibility::Public,
                type_params: Box::new([]),
                aliased_type: TypeRef::Primitive(PrimitiveType::Int),
                annotations: Box::new([]),
            })]),
            imports: Box::new([ImportItem::Named {
                path: Box::new([Name::new("com"), Name::new("example"), Name::new("Foo")]),
                alias: None,
            }]),
            package: Some(PackageName(Box::new([
                Name::new("com"),
                Name::new("example"),
            ]))),
            file_annotations: Box::new([]),
        };

        let encoded = rkyv::to_bytes::<rkyv::rancor::Error>(&tree).expect("serialization failed");
        let decoded: ItemTree =
            rkyv::from_bytes::<_, rkyv::rancor::Error>(&encoded).expect("deserialization failed");
        assert_eq!(tree, decoded);
    }

    #[test]
    fn class_item_roundtrip() {
        let item = ClassItem {
            ast_id: FileAstId(1),
            name: Some(Name::new("Foo")),
            kind: ClassKind::Class,
            visibility: Visibility::Public,
            modifiers: Modifiers::FINAL,
            type_params: Box::new([TypeParam {
                name: Name::new("T"),
                bounds: Box::new([]),
                variance: Variance::Invariant,
                is_reified: false,
                annotations: Box::new([]),
            }]),
            superclass: None,
            interfaces: Box::new([]),
            delegates: Box::default(),
            permits: Box::new([]),
            record_components: Box::new([]),
            members: Box::new([]),
            annotations: Box::new([]),
        };

        let encoded = rkyv::to_bytes::<rkyv::rancor::Error>(&item).expect("serialization failed");
        let decoded: ClassItem =
            rkyv::from_bytes::<_, rkyv::rancor::Error>(&encoded).expect("deserialization failed");
        assert_eq!(item, decoded);
    }

    #[test]
    fn import_variants() {
        let named = ImportItem::Named {
            path: Box::new([Name::new("java"), Name::new("util"), Name::new("List")]),
            alias: Some(Name::new("L")),
        };
        let star = ImportItem::Star {
            path: Box::new([Name::new("java"), Name::new("util")]),
        };
        let static_named = ImportItem::StaticNamed {
            path: Box::new([Name::new("java"), Name::new("lang"), Name::new("Math")]),
            member: Name::new("PI"),
            alias: None,
        };
        let static_star = ImportItem::StaticStar {
            path: Box::new([Name::new("java"), Name::new("lang"), Name::new("Math")]),
        };
        let module = ImportItem::Module {
            name: Box::new([Name::new("java"), Name::new("base")]),
        };

        for item in [named, star, static_named, static_star, module] {
            let encoded = rkyv::to_bytes::<rkyv::rancor::Error>(&item).unwrap();
            let decoded: ImportItem = rkyv::from_bytes::<_, rkyv::rancor::Error>(&encoded).unwrap();
            assert_eq!(decoded, item);
        }
    }
}
