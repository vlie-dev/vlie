// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Core data model for bytecode stubs.

use rkyv::{Archive, Deserialize as Decode, Serialize as Encode};
use serde::{Deserialize, Serialize};
use smol_str::SmolStr;

pub type FqName = SmolStr;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Archive, Encode, Decode,
)]
pub enum ClassKind {
    #[default]
    Class,
    Interface,
    Enum,
    Annotation,
    Object,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Archive, Encode, Decode,
)]
pub enum Visibility {
    #[default]
    Public,
    /// Kotlin `internal`, which metadata records: `public` on the JVM, so
    /// a Java caller reaches it, and visible to Kotlin only within its
    /// module and the module's friends. Never collapsed into `Package`.
    Internal,
    Protected,
    Package,
    Private,
}

impl Visibility {
    fn rank(self) -> u8 {
        match self {
            Visibility::Public => 0,
            Visibility::Internal => 1,
            Visibility::Protected => 2,
            Visibility::Package => 3,
            Visibility::Private => 4,
        }
    }

    /// The visibility a Kotlin declaration's metadata gives it: `private`
    /// to this and local declarations are private.
    pub fn from_kotlin(visibility: crate::kotlin_model::KotlinVisibility) -> Self {
        use crate::kotlin_model::KotlinVisibility as K;
        match visibility {
            K::Public => Visibility::Public,
            K::Internal => Visibility::Internal,
            K::Protected => Visibility::Protected,
            K::Private | K::PrivateToThis | K::Local => Visibility::Private,
        }
    }
}

impl Ord for Visibility {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.rank().cmp(&other.rank())
    }
}

impl PartialOrd for Visibility {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Default,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    Archive,
    Encode,
    Decode,
)]
pub enum Modality {
    #[default]
    Concrete,
    Final,
    Open,
    Abstract,
    Sealed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct TypeParam {
    pub name: SmolStr,
    pub bounds: Vec<TypeRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
#[rkyv(serialize_bounds(__S: rkyv::ser::Writer + rkyv::ser::Allocator, __S::Error: rkyv::rancor::Source))]
#[rkyv(deserialize_bounds(__D::Error: rkyv::rancor::Source))]
#[rkyv(bytecheck(bounds(__C: rkyv::validation::ArchiveContext)))]
pub enum TypeRef {
    Single(SmolStr),
    Array {
        #[rkyv(omit_bounds)]
        inner: Box<TypeRef>,
        dims: u8,
    },
    /// A class type carrying its own type arguments (`List<E>`, `Class<T>`),
    /// parsed from a generic `Signature` attribute — the erasure-only
    /// `.descriptor` form (used for a non-generic member, or as a fallback)
    /// never has these; only `TypeRef::Single` there. `args` is empty for a
    /// raw-parameterized reference (e.g. a wildcard-free empty diamond is
    /// never emitted by javac in bytecode, so this only appears non-empty).
    ///
    /// `outer` is the enclosing class type of an inner class, written before
    /// it in the signature: `Lp/Outer<TT;>.Inner<TU;>;` is `p.Outer$Inner`
    /// with `args` `[U]` and `outer` `p.Outer<T>`. It is `None` unless that
    /// enclosing type carries arguments of its own or has an `outer`.
    Generic {
        base: SmolStr,
        #[rkyv(omit_bounds)]
        args: Vec<TypeArg>,
        #[rkyv(omit_bounds)]
        outer: Option<Box<TypeRef>>,
    },
    /// A signature's `TypeVariableSignature` (`TT;`): a type parameter in
    /// scope of the member or class that declares it, never a class. Kept
    /// apart from [`TypeRef::Single`] because a binary class name can be bare
    /// too (a class in the unnamed package), so the name alone can't tell the
    /// two apart (JVMS 4.7.9.1).
    TypeVariable(SmolStr),
}

impl TypeRef {
    pub fn simple(name: impl Into<SmolStr>) -> Self {
        TypeRef::Single(name.into())
    }

    pub fn array(inner: TypeRef, dims: u8) -> Self {
        TypeRef::Array {
            inner: Box::new(inner),
            dims,
        }
    }

    pub fn generic(base: impl Into<SmolStr>, args: Vec<TypeArg>) -> Self {
        TypeRef::Generic {
            base: base.into(),
            args,
            outer: None,
        }
    }

    /// An inner class type with its enclosing class type, as a signature's
    /// `.Inner` suffix writes it; plain [`TypeRef::generic`] or
    /// [`TypeRef::simple`] when `outer` is `None`.
    pub fn inner(base: impl Into<SmolStr>, args: Vec<TypeArg>, outer: Option<TypeRef>) -> Self {
        match outer {
            Some(outer) => TypeRef::Generic {
                base: base.into(),
                args,
                outer: Some(Box::new(outer)),
            },
            None if args.is_empty() => TypeRef::simple(base),
            None => TypeRef::generic(base, args),
        }
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Archive, Encode, Decode,
)]
pub enum Nullability {
    #[default]
    Unknown,
    Nullable,
    NonNull,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub enum TypeKind {
    Byte,
    Char,
    Double,
    Float,
    Int,
    Long,
    Short,
    Boolean,
    Void,
    Object,
    Array,
}

impl TypeKind {
    pub fn from_char(c: char) -> Option<Self> {
        match c {
            'B' => Some(TypeKind::Byte),
            'C' => Some(TypeKind::Char),
            'D' => Some(TypeKind::Double),
            'F' => Some(TypeKind::Float),
            'I' => Some(TypeKind::Int),
            'J' => Some(TypeKind::Long),
            'S' => Some(TypeKind::Short),
            'Z' => Some(TypeKind::Boolean),
            'V' => Some(TypeKind::Void),
            'L' => Some(TypeKind::Object),
            '[' => Some(TypeKind::Array),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub enum TypeArg {
    Type(TypeRef),
    /// `?` or `? extends bound`.
    Wildcard {
        bound: Option<TypeRef>,
    },
    /// `? super bound`, a `-` in a `Signature` attribute (JVM Spec §4.7.9.1).
    SuperWildcard {
        bound: TypeRef,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct MemberSignature {
    pub type_params: Vec<TypeParam>,
    pub param_types: Vec<TypeRef>,
    /// Optional names aligned with the signature, empty when none are recorded.
    pub param_names: Box<[Option<SmolStr>]>,
    pub return_type: Option<TypeRef>,
    pub throws: Vec<TypeRef>,
}

#[derive(
    Copy,
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    Archive,
    Encode,
    Decode,
)]
pub enum MemberNullability {
    #[default]
    Unknown,
    Nullable,
    NonNull,
    Checked,
}

/// What a class file's `@kotlin.Metadata` (or a `.kotlin_builtins` or
/// `.klib` declaration) says about the class.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct KotlinClassInfo {
    /// The Kotlin class kind, `ProtoBuf.Class` flags bits 6-8.
    pub kind: KotlinClassKind,
    /// The `@Metadata` container kind `k`: `1` a class, `2` a file facade,
    /// `3` a synthetic class, `4` a multi-file facade, `5` a multi-file
    /// part; `0` for a declaration read from a built-ins or klib fragment.
    pub container: u8,
    /// The metadata version, `mv`, as `[major, minor, patch]`.
    pub metadata_version: [u32; 3],
    /// The `xi` flags: pre-release, multi-file parts inheriting, and so on.
    pub extra_int: u32,
    /// The package the class's declarations belong to when it differs
    /// from its JVM package (`pn`, `@JvmPackageName`).
    pub package_name: Option<SmolStr>,
    /// The Kotlin module the class was compiled in, which `internal`
    /// visibility and name mangling key on.
    pub module_name: Option<SmolStr>,
    /// The Kotlin visibility, which keeps `internal` apart.
    pub visibility: crate::kotlin_model::KotlinVisibility,
    /// The Kotlin modality.
    pub modality: crate::kotlin_model::KotlinModality,
    /// The class's type parameters with their variance, `reified` and
    /// bounds.
    pub type_parameters: Vec<crate::kotlin_model::KotlinTypeParameter>,
    /// The class's supertypes as Kotlin writes them, with nullability and
    /// projections.
    pub supertypes: Vec<crate::kotlin_model::KotlinType>,
    /// The legacy `context(A)` receivers a class declares.
    pub context_receivers: Vec<crate::kotlin_model::KotlinType>,
    /// The simple names of the classes nested in this one.
    pub nested_classes: Vec<SmolStr>,
    /// The names of an enum class's entries, in order.
    pub enum_entries: Vec<SmolStr>,
    /// The direct subclasses of a sealed class, by stub-convention name.
    pub sealed_subclasses: Vec<SmolStr>,
    /// A value class's underlying property and its type.
    pub value_class: Option<(SmolStr, crate::kotlin_model::KotlinType)>,
    /// The class's annotations, when its metadata carries them.
    pub annotations: Vec<crate::kotlin_model::KotlinAnnotation>,
    /// Minimum Kotlin API version from a hidden `API_VERSION` metadata
    /// requirement (`ProtoBuf.VersionRequirement`), when present.
    #[serde(default)]
    pub hidden_api_since: Option<(u8, u8, u16)>,
    /// The type aliases a file facade, multi-file part or class declares.
    pub type_aliases: Vec<crate::kotlin_model::KotlinTypeAlias>,
    /// The parts of a multi-file facade (`k = 4`), each a class's binary
    /// name with `.` for `/`, in the order `d1` lists them.
    pub multifile_parts: Vec<SmolStr>,
    /// The multi-file facade a part (`k = 5`) belongs to (`xs`).
    pub multifile_facade: Option<SmolStr>,
    /// `isData` flag from `ProtoBuf.Class.flags` bit 10.
    pub is_data: bool,
    /// `isInner` flag from `ProtoBuf.Class.flags` bit 9.
    pub is_inner: bool,
    /// `isValue` (formerly `isInline`) flag from `ProtoBuf.Class.flags` bit 13.
    pub is_value: bool,
    /// `isFun` (functional interface) flag from `ProtoBuf.Class.flags` bit 14.
    pub is_fun: bool,
    /// `isExpect` flag from `ProtoBuf.Class.flags` bit 12.
    pub is_expect: bool,
    /// `isExternal` flag from `ProtoBuf.Class.flags` bit 11.
    pub is_external: bool,
    /// `hasEnumEntries` flag from `ProtoBuf.Class.flags` bit 15 (Kotlin 2.x).
    pub has_enum_entries: bool,
    /// The simple name of the companion object this class declares, from
    /// `ProtoBuf.Class.companion_object_name` — `Companion` by default, or
    /// whatever `companion object <Name>` spelled. `None` when the class
    /// declares no companion. The JVM nested class is `Outer$<name>`, which is
    /// the only way to reach a companion's members from bytecode: an
    /// `@InlineOnly` companion function such as `kotlin.Result.Companion.success`
    /// is emitted `private`, and nothing in the outer class's own member table
    /// mentions it at all.
    pub companion_object_name: Option<SmolStr>,
    /// Whether the class's `@Metadata` failed to decode, or carried no class
    /// payload, so every class-level fact above (including
    /// `companion_object_name`) is missing rather than known to be empty.
    pub metadata_undecoded: bool,
    /// Whether the `@Metadata` container kind (`k`) marks this class as a
    /// **file facade** rather than a real Kotlin class: `k = 2` (single-file
    /// facade), `k = 4` (multi-file facade) or `k = 5` (multi-file part).
    ///
    /// Such a class exists only to hold a source file's *top-level* functions
    /// and properties — `kotlin.StandardKt` for `apply`/`let`,
    /// `kotlinx.coroutines.BuildersKt` for `runBlocking`. Kotlin source never
    /// names it, so a top-level declaration is found through its package's
    /// facades; this flag is what keeps that lookup from also offering every
    /// unrelated Java class's `public static` methods under the same name.
    pub is_file_facade: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Archive, Encode, Decode)]
pub enum KotlinClassKind {
    #[default]
    Class,
    Interface,
    EnumClass,
    /// Individual entry inside an enum class (`ProtoBuf.Class.Kind::ENUM_ENTRY = 3`).
    EnumEntry,
    AnnotationClass,
    Object,
    CompanionObject,
}

/// How many times a Kotlin `callsInPlace` contract guarantees a functional
/// parameter is invoked before the callee returns (`ProtoBuf.Effect.InvocationKind`).
#[derive(
    Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Archive, Encode, Decode,
)]
pub enum InvocationKind {
    /// Invoked zero or one time (`InvocationKind.AT_MOST_ONCE`).
    Optional,
    /// Invoked exactly once (`InvocationKind.EXACTLY_ONCE`).
    ExactlyOnce,
    /// Invoked one or more times (`InvocationKind.AT_LEAST_ONCE`).
    AtLeastOnce,
}

/// Shape of one Kotlin value parameter decoded from `ProtoBuf.ValueParameter`
/// in `@kotlin.Metadata` (excluding any extension receiver).
#[derive(
    Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, Archive, Encode, Decode,
)]
pub struct KotlinValueParam {
    /// Declared parameter name from the `@Metadata` string pool.
    pub name: SmolStr,
    /// `ProtoBuf.ValueParameter.flags` bit 1 (`DECLARES_DEFAULT_VALUE`).
    pub has_default: bool,
    /// Whether `ProtoBuf.ValueParameter` declares a `vararg` element type
    /// (`vararg_element_type` field 4 or `vararg_element_type_id` field 6).
    pub is_vararg: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub enum MemberKind {
    Method {
        is_static: bool,
        is_default: bool,
        /// `ACC_VARARGS` (JVM Spec §4.6): the method's trailing array
        /// parameter accepts individual elements. The declared parameter
        /// count is one for that whole slot however many elements a call
        /// passes, so anything aligning parameters to arguments needs this.
        is_vararg: bool,
    },
    Constructor {
        /// `ACC_VARARGS` (JVM Spec §4.6), as on `Method`: a trailing array
        /// parameter accepts individual elements only when the flag is set.
        is_vararg: bool,
    },
    Field {
        is_static: bool,
        is_volatile: bool,
    },
    EnumConstant,
    /// A Kotlin property declared in the class's `@Metadata` (REQ-9890).
    ///
    /// Its type is the member's `signature.return_type`. The JVM accessors
    /// and the backing field stay members of their own, so Java code still
    /// resolves `getName()`; this member names them, and each of them names
    /// the property back in its `kotlin_info`.
    Property {
        is_static: bool,
        is_var: bool,
        is_const: bool,
        is_lateinit: bool,
        /// The JVM name of the getter, where the class file has one.
        getter: Option<SmolStr>,
        /// The JVM name of the setter, where the class file has one.
        setter: Option<SmolStr>,
        /// The name of the backing field, where the class file has one.
        backing_field: Option<SmolStr>,
    },
}

impl Default for MemberKind {
    fn default() -> Self {
        MemberKind::Method {
            is_static: false,
            is_default: false,
            is_vararg: false,
        }
    }
}

/// How a class file marks a class or member deprecated (JLS 9.6.4.6): by
/// `@Deprecated`, or the old `Deprecated` attribute, and whether its
/// `forRemoval` element is `true`.
#[derive(
    Copy,
    Clone,
    Debug,
    PartialEq,
    Eq,
    Hash,
    Default,
    Serialize,
    Deserialize,
    Archive,
    Encode,
    Decode,
)]
pub enum Deprecation {
    #[default]
    None,
    /// Deprecated, not for removal.
    Deprecated,
    /// `@Deprecated(forRemoval = true)`.
    ForRemoval,
}

/// Whether the JDK marks a class or member a preview API
/// (`@jdk.internal.javac.PreviewFeature`, JLS 1.5), which code may use only
/// with preview features enabled, and whether it is a reflective one, which
/// only reflection reaches and every release accepts.
#[derive(
    Copy,
    Clone,
    Debug,
    PartialEq,
    Eq,
    Hash,
    Default,
    Serialize,
    Deserialize,
    Archive,
    Encode,
    Decode,
)]
pub enum PreviewApi {
    #[default]
    None,
    /// A preview API.
    Preview,
    /// A reflective preview API, `@PreviewFeature(reflective = true)`.
    Reflective,
}

/// Java nullability or mutability annotation provenance recorded on a
/// bytecode class member or parameter, so Kotlin compilations can evaluate
/// it under their own `-Xjsr305`, `-Xjspecify-annotations`, and
/// `-Xnullability-annotations` modes.
#[derive(
    Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, Archive, Encode, Decode,
)]
pub struct JavaNullabilityAnnotation {
    /// Nullability stated by the annotation (`NonNull`, `Nullable`, or `Unknown`).
    pub nullability: MemberNullability,
    /// Dotted FQN of the nullability annotation (e.g. `"javax.annotation.Nonnull"`).
    pub fqn: SmolStr,
    /// Whether the annotation is a JSR-305 default or nickname qualifier
    /// (`@ParametersAreNonnullByDefault`, etc.) governed by `-Xjsr305`.
    pub is_jsr305_qualifier: bool,
    /// Dotted FQN of a JetBrains mutability annotation (`@Unmodifiable` /
    /// `@UnmodifiableView`), if present.
    pub mutability_fqn: Option<SmolStr>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct MemberStub {
    pub name: SmolStr,
    pub kind: MemberKind,
    pub visibility: Visibility,
    pub modality: Modality,
    pub signature: MemberSignature,
    /// The nullability the member's declaration and type-use annotations
    /// give its field or return type.
    pub nullability: MemberNullability,
    /// The nullability each parameter's annotations give it, in parameter
    /// order; empty when none is annotated.
    pub param_nullability: Vec<MemberNullability>,
    /// Java annotation provenance for `nullability` (and optional mutability),
    /// when read from Java bytecode annotations.
    pub nullability_annotation: Option<JavaNullabilityAnnotation>,
    /// Per-parameter Java annotation provenance aligned with `param_types`;
    /// empty when no parameter carries a Java nullability/mutability annotation.
    pub param_nullability_annotations: Vec<Option<JavaNullabilityAnnotation>>,
    /// The member's erased JVM descriptor, `(ILjava/lang/String;)V`, as
    /// the structural class-file member writes it; empty for a member
    /// represented only by Kotlin metadata.
    pub jvm_descriptor: SmolStr,
    /// A declaration present in Kotlin metadata but absent from the JVM source member view.
    pub kotlin_only: bool,
    /// What Kotlin metadata says about the member.
    pub kotlin_info: Option<crate::kotlin_model::KotlinMemberInfo>,
    /// Whether the member is deprecated, and for removal.
    pub deprecation: Deprecation,
    /// Whether the member is a preview API.
    pub preview: PreviewApi,
    /// Whether the JDK marks the method restricted
    /// (`@jdk.internal.javac.Restricted`), as javac's `ClassReader` records
    /// in its `RESTRICTED` flag.
    pub restricted: bool,
    /// Whether a Java call supplies this method's invocation signature (JLS 15.12.3).
    pub polymorphic_signature: bool,
}

/// A `ConstantValue` attribute's value, as the constant pool holds it: a
/// `boolean`, `byte`, `short` or `char` constant is an `Int`. Floating
/// values keep their bits, so a stub compares and hashes exactly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub enum ConstantValue {
    Int(i32),
    Long(i64),
    Float(u32),
    Double(u64),
    String(SmolStr),
}

/// Why a class file cannot be read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Archive, Encode, Decode)]
pub enum UnreadableClass {
    /// No declaration facts can be decoded from the bytes.
    ParseFailed(SmolStr),
    /// The bytes decode, but javac rejects the declaration.
    Rejected(SmolStr),
}

impl UnreadableClass {
    /// The class reader's explanation of the failure.
    pub fn reason(&self) -> &SmolStr {
        match self {
            Self::ParseFailed(reason) | Self::Rejected(reason) => reason,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct ClassStub {
    pub fqn: FqName,
    pub kind: ClassKind,
    pub visibility: Visibility,
    pub modality: Modality,
    pub type_params: Vec<TypeParam>,
    pub superclass: Option<TypeRef>,
    pub interfaces: Vec<TypeRef>,
    /// The classes a sealed class or interface permits, from its
    /// `PermittedSubclasses` attribute; empty for a class that isn't sealed.
    pub permitted_subclasses: Vec<TypeRef>,
    /// Each `final` field's `ConstantValue` attribute (JVM Spec 4.7.2), by
    /// field name, which a class file holds once: the value of a constant
    /// variable javac folds into the code that reads it.
    pub field_constants: Vec<(SmolStr, ConstantValue)>,
    /// Why javac can't read the class file, when it rejects it as a bad
    /// class file and reports `cant.access` at a use (`ClassReader`); `None`
    /// for a class it reads.
    pub unreadable: Option<UnreadableClass>,
    /// A record's components from its `Record` attribute (JVM Spec 4.7.30),
    /// in declaration order, each typed by its `Signature` when it has one;
    /// empty for a class that isn't a record.
    pub record_components: Vec<(SmolStr, TypeRef)>,
    /// Whether this is an inner class: the class's own `InnerClasses` entry
    /// (JVM Spec 4.7.6) names an outer class and lacks `ACC_STATIC`, so each
    /// instance has an enclosing instance.
    pub is_inner: bool,
    /// The immediately enclosing lexical class's binary FQN (dotted, e.g.
    /// `"pkg.Outer"` or `"pkg.Outer$Mid"`), from `InnerClasses.outer_class_info`
    /// (for both static and non-static member classes) or `EnclosingMethod`
    /// (for local/anonymous classes); `None` for top-level classes, even those
    /// whose own simple name contains `$`.
    pub enclosing_class: Option<SmolStr>,
    pub members: Vec<MemberStub>,
    /// Sorted structural method indices whose Kotlin function metadata could
    /// not be reconciled uniquely. These methods remain available through
    /// their JVM signatures for Kotlin recovery, unlike JVM-only artifacts
    /// that no Kotlin declaration names.
    #[serde(default)]
    pub ambiguous_kotlin_function_members: Vec<u32>,
    pub nullability_default: Nullability,
    /// Dotted FQN of the class-level default nullability annotation (such as
    /// `"org.jspecify.annotations.NullMarked"`), or `None` for Kotlin stubs
    /// and unannotated Java classes.
    pub nullability_default_annotation: Option<SmolStr>,
    /// Dotted FQN of a class-level parameter default annotation (such as
    /// `"javax.annotation.ParametersAreNonnullByDefault"`), if present.
    pub params_default_annotation: Option<SmolStr>,
    pub kotlin_info: Option<KotlinClassInfo>,
    pub source_file: Option<String>,
    /// Whether the class is deprecated, and for removal.
    pub deprecation: Deprecation,
    /// Whether the JDK marks the class value-based (`@jdk.internal.ValueBased`),
    /// so synchronizing on an instance of it is a defect (JLS 14.19).
    pub value_based: bool,
    /// Whether the class is a preview API.
    pub preview: PreviewApi,
    /// The smallest compact profile that holds the class, `1` to `3`, or `4`
    /// for the full platform, as `ct.sym`'s release 8 data marks it with
    /// `jdk.Profile+Annotation`; `None` for a class with no mark.
    pub profile: Option<u8>,
    /// Whether the class is an annotation interface meta-annotated
    /// `@java.lang.annotation.Documented`, so its uses are part of the API
    /// of what they annotate.
    pub documented: bool,
    /// The `java.lang.annotation.ElementType` constant names an annotation
    /// interface's `@java.lang.annotation.Target` lists, in order, or `None`
    /// when the class carries no `@Target`.
    pub annotation_targets: Option<Vec<SmolStr>>,
    /// The dotted names of the annotations the class file puts on the class,
    /// visible and invisible at run time.
    pub class_annotations: Vec<SmolStr>,
    /// The indices into `members` of the methods and constructors that
    /// carry `@java.lang.SafeVarargs` (JLS 9.6.4.7), whose callers' varargs
    /// arrays javac doesn't report.
    pub safe_varargs_members: Vec<u32>,
    /// Whether this is an anonymous class: the class's own `InnerClasses`
    /// entry (JVM Spec 4.7.6) gives it no simple name, which javac's
    /// `ClassReader` reads as the empty name `Symbol.isAnonymous` tests.
    pub is_anonymous: bool,
    /// What the class file marks `@jdk.internal.RequiresIdentity`, as
    /// javac's `ClassReader` reads it into type annotations on type
    /// parameters and the `REQUIRES_IDENTITY` flag on method parameters.
    pub requires_identity: RequiresIdentity,
    /// What javac's `ClassReader` notes while it reads the class file, which
    /// a compilation that completes the class reports (ADR-0581).
    pub read_notes: ReadNotes,
    /// The class's own `@SupportedSourceVersion`, `@SupportedAnnotationTypes`
    /// and `@SupportedOptions`, which `AbstractProcessor`'s `getSupported*`
    /// methods return for a processor that doesn't override them.
    pub processor_support: ProcessorSupport,
    /// The string the class's own `String getName()` returns when its body
    /// does nothing but return one string constant, as a javac `Plugin`'s
    /// does; `None` for any other body or none.
    pub constant_name: Option<SmolStr>,
    /// The simple names of the member classes the class file's `InnerClasses`
    /// attribute declares, synthetic ones left out. javac enters them as the
    /// class's members, whether or not a class file for one can be found.
    pub member_classes: Vec<SmolStr>,
}

/// What javac's `ClassReader` warns about, or rejects, while it reads one
/// class file: its version, the attributes that version doesn't define, a
/// constant-pool string that isn't valid modified UTF-8, and the enum
/// constants its annotations name, which javac looks up as it reads them.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct ReadNotes {
    /// The class file's major version (JVM Spec 4.1).
    pub major: u16,
    /// The class file's minor version; `0xFFFF` marks one that depends on
    /// the preview features of its major version's release.
    pub minor: u16,
    /// The names of the attributes the class file carries that its version
    /// doesn't define, each once, in the order they were met, as javac
    /// reads them in `AttributeReader.accepts` (`future.attr`).
    pub future_attributes: Vec<SmolStr>,
    /// Whether a constant-pool string fails javac's strict modified UTF-8
    /// validation (`invalid.utf8.in.classfile`).
    pub invalid_utf8: bool,
    /// Each enum constant an annotation of the class, of one of its fields
    /// or methods, or of a method's parameters, its types or its default
    /// value names, in the order met. javac looks each one up when it
    /// completes the annotation (`unknown.enum.constant`).
    pub annotation_enum_constants: Vec<AnnotationEnumConstant>,
    /// The binary names of the annotation interfaces whose annotations on
    /// the class or its members give an element a value, nested annotations
    /// included, each once, in the order met: javac completes each to find
    /// the element's method (ADR-0695).
    pub annotation_types: Vec<SmolStr>,
    /// The policy an annotation interface's `@Retention` names, such as
    /// `SOURCE`; `None` for any other class and for an annotation interface
    /// that carries none, whose retention is `CLASS`.
    pub retention: Option<SmolStr>,
}

/// An enum constant an annotation of a class file names.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct AnnotationEnumConstant {
    /// The binary name of the annotation interface whose element the
    /// constant is the value of, or `None` for the default of the class's
    /// own element, which javac reads as part of the class itself.
    pub annotation: Option<SmolStr>,
    /// The enum class's binary name, such as `javax.annotation.meta.When`
    /// or `a.Outer$Mode`.
    pub enum_class: SmolStr,
    /// The constant's name.
    pub constant: SmolStr,
}

impl ReadNotes {
    /// The minor version of a class file that uses preview features.
    pub const PREVIEW_MINOR: u16 = 0xFFFF;

    /// Whether the class file depends on its release's preview features.
    pub fn is_preview(&self) -> bool {
        self.minor == Self::PREVIEW_MINOR
    }

    /// Why a javac that reads class files up to major version `max` rejects
    /// this one's version, javac's own message: `ClassReader.readClassBuffer`
    /// reads one major version past `max` with a warning, unless the class
    /// file uses preview features, and rejects every other version outside
    /// its range, from 45.3, `ClassFile.Version.MIN` (REQ-9472).
    pub fn version_rejected(&self, max: u16) -> Option<SmolStr> {
        const MIN: (u16, u16) = (45, 3);
        // A stub Vlie builds without a class file, as for a Kotlin built-in,
        // records no version, and no javac reads it.
        if self.major == 0 {
            return None;
        }
        let below = (self.major, self.minor) < MIN;
        let past = self.major > max && !(self.major == max + 1 && !self.is_preview());
        (below || past).then(|| {
            SmolStr::from(format!(
                "class file has wrong version {}.{}, should be {max}.0",
                self.major, self.minor
            ))
        })
    }
}

/// The values of the three `javax.annotation.processing` annotations a
/// class carries, each `None` when the class doesn't carry it. The
/// annotations aren't `@Inherited`, so `AbstractProcessor`'s
/// `getClass().getAnnotation` reads the processor class's own.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct ProcessorSupport {
    /// `@SupportedSourceVersion`'s `SourceVersion` constant, as `RELEASE_6`.
    pub source_version: Option<SmolStr>,
    /// `@SupportedAnnotationTypes`'s strings, in the class file's order.
    pub annotation_types: Option<Vec<SmolStr>>,
    /// `@SupportedOptions`'s strings, in the class file's order.
    pub options: Option<Vec<SmolStr>>,
}

/// The type parameters and method parameters a class file marks
/// `@jdk.internal.RequiresIdentity`, which `ct.sym` writes as
/// `jdk/internal/RequiresIdentity+Annotation`: each takes only a value with
/// an identity, so a value-based class there is a defect.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Archive, Encode, Decode)]
pub struct RequiresIdentity {
    /// The indices of the class's own type parameters.
    pub type_params: Vec<u8>,
    /// Each method or constructor parameter, as its member's index into
    /// [`ClassStub::members`] and its own index in the descriptor.
    pub params: Vec<(u32, u8)>,
    /// Each method type parameter, as its member's index into
    /// [`ClassStub::members`] and its own index.
    pub method_type_params: Vec<(u32, u8)>,
}

impl ClassStub {
    /// Why javac rejects this class file as a bad class file in a
    /// compilation at `versions`, which reports `cant.access`: a major
    /// version the compiling JDK's javac doesn't read (REQ-9472), the reason
    /// [`Self::unreadable`] gives at every level, and from source level 22 a
    /// constant-pool string that isn't modified UTF-8, which javac reads
    /// leniently up to 21 (`ClassReader.readName`,
    /// `Feature.WARN_ON_ILLEGAL_UTF8`). `None` for a class file it reads.
    pub fn rejected_at(&self, versions: &vlie_common::TargetVersions) -> Option<SmolStr> {
        if let Some(reason) = self.read_notes.version_rejected(versions.max_class_major()) {
            return Some(reason);
        }
        if let Some(reason) = &self.unreadable {
            return Some(reason.reason().clone());
        }
        (self.read_notes.invalid_utf8 && versions.java >= vlie_common::JavaVersion(22))
            .then(|| SmolStr::new("bad UTF-8 byte sequence"))
    }

    /// Whether no declaration could be decoded from the present class file.
    pub fn parse_failed(&self) -> bool {
        matches!(self.unreadable, Some(UnreadableClass::ParseFailed(_)))
    }

    /// Whether this structural method is a candidate for an unresolved
    /// Kotlin function declaration.
    pub fn is_ambiguous_kotlin_function_member(&self, index: u32) -> bool {
        self.ambiguous_kotlin_function_members
            .binary_search(&index)
            .is_ok()
    }

    pub fn new(fqn: FqName) -> Self {
        ClassStub {
            fqn,
            ..Default::default()
        }
    }

    pub fn java_lang_object() -> Self {
        ClassStub {
            fqn: SmolStr::from("java.lang.Object"),
            kind: ClassKind::Class,
            visibility: Visibility::Public,
            modality: Modality::Open,
            ..Default::default()
        }
    }
}

impl TypeRef {
    pub fn display_name(&self) -> String {
        match self {
            TypeRef::Single(name) | TypeRef::TypeVariable(name) => name.to_string(),
            TypeRef::Array { inner, dims } => {
                format!("{}{}", inner.display_name(), "[]".repeat(*dims as usize))
            }
            TypeRef::Generic { base, args, .. } => {
                if args.is_empty() {
                    base.to_string()
                } else {
                    let args_str = args
                        .iter()
                        .map(|a| match a {
                            TypeArg::Type(t) => t.display_name(),
                            TypeArg::Wildcard { bound: Some(t) } => {
                                format!("? extends {}", t.display_name())
                            }
                            TypeArg::SuperWildcard { bound } => {
                                format!("? super {}", bound.display_name())
                            }
                            TypeArg::Wildcard { bound: None } => "?".to_string(),
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("{}<{}>", base, args_str)
                }
            }
        }
    }
}

/// The element type of a method's sole one-dimensional array parameter,
/// checked by [`is_signature_polymorphic`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ArrayParamElement<'a> {
    /// A bytecode binary/dotted class name (e.g. `"java.lang.Object"`).
    /// An unqualified name denotes the unnamed package, not `java.lang`.
    Binary(&'a str),
    /// An unqualified Java source type name (resolves in `java.lang`).
    Unqualified(&'a str),
    /// A qualified Java source type name: qualifier segments and simple name.
    Qualified(&'a [&'a str], &'a str),
}

/// Whether a method is signature-polymorphic under javac 25's
/// `Types.isSignaturePolymorphic` rule (JLS §15.12.3):
///
/// - declared directly in `java.lang.invoke.MethodHandle` or
///   `java.lang.invoke.VarHandle` (not a nested class),
/// - `native`, and
/// - takes a single `java.lang.Object[]` parameter.
///
/// Both bytecode (`ClassReader`) and Java source (`MemberEnter`) apply this
/// single rule without checking `@PolymorphicSignature` or `VARARGS`.
/// `sole_array_param` is `Some` when the method has exactly one parameter and
/// that parameter is a one-dimensional array of a non-generic class type.
pub fn is_signature_polymorphic(
    owner_package: &str,
    owner_class: &str,
    is_native: bool,
    sole_array_param: Option<ArrayParamElement<'_>>,
) -> bool {
    if !is_native
        || owner_package != "java.lang.invoke"
        || !matches!(owner_class, "MethodHandle" | "VarHandle")
    {
        return false;
    }
    match sole_array_param {
        Some(ArrayParamElement::Binary(fqn)) => fqn == "java.lang.Object",
        Some(ArrayParamElement::Unqualified(name)) => name == "Object",
        Some(ArrayParamElement::Qualified(qualifier, name)) => {
            name == "Object" && qualifier == ["java", "lang"]
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_ref_simple() {
        let t = TypeRef::simple("java.lang.String");
        assert_eq!(t.display_name(), "java.lang.String");
    }

    #[test]
    fn type_ref_array() {
        let t = TypeRef::array(TypeRef::simple("int"), 2);
        assert_eq!(t.display_name(), "int[][]");
    }

    #[test]
    fn class_stub_new() {
        let stub = ClassStub::new(SmolStr::from("java.lang.String"));
        assert_eq!(stub.fqn.as_str(), "java.lang.String");
        assert_eq!(stub.kind, ClassKind::Class);
    }

    #[test]
    fn class_stub_java_lang_object() {
        let obj = ClassStub::java_lang_object();
        assert_eq!(obj.fqn.as_str(), "java.lang.Object");
        assert_eq!(obj.kind, ClassKind::Class);
        assert_eq!(obj.visibility, Visibility::Public);
        assert_eq!(obj.modality, Modality::Open);
    }

    #[test]
    fn member_kind_default() {
        let mk = MemberKind::default();
        match mk {
            MemberKind::Method {
                is_static,
                is_default,
                ..
            } => {
                assert!(!is_static);
                assert!(!is_default);
            }
            _ => panic!("expected Method variant"),
        }
    }

    #[test]
    fn visibility_ordering() {
        assert!(Visibility::Public < Visibility::Internal);
        assert!(Visibility::Internal < Visibility::Protected);
        assert!(Visibility::Public < Visibility::Protected);
        assert!(Visibility::Protected < Visibility::Package);
        assert!(Visibility::Package < Visibility::Private);
    }

    #[test]
    fn nullability_default() {
        assert_eq!(Nullability::default(), Nullability::Unknown);
    }

    #[test]
    fn type_kind_from_char() {
        assert_eq!(TypeKind::from_char('I'), Some(TypeKind::Int));
        assert_eq!(TypeKind::from_char('V'), Some(TypeKind::Void));
        assert_eq!(TypeKind::from_char('X'), None);
    }

    /// REQ-9472: a class file's version is judged against the javac that
    /// reads it, which reads one major version past its own unless the
    /// class file uses preview features.
    #[test]
    fn a_class_version_is_judged_by_the_compiling_jdk() {
        let notes = |major, minor| ReadNotes {
            major,
            minor,
            ..ReadNotes::default()
        };
        let at = |java_compiler: u8, major: u16, minor: u16| {
            let versions = vlie_common::TargetVersions {
                java_compiler: vlie_common::JavaVersion(java_compiler),
                ..Default::default()
            };
            ClassStub {
                read_notes: notes(major, minor),
                ..ClassStub::new(SmolStr::new("a.B"))
            }
            .rejected_at(&versions)
        };
        assert_eq!(at(25, 69, 0), None);
        assert_eq!(at(25, 70, 0), None);
        assert_eq!(
            at(25, 71, 0).as_deref(),
            Some("class file has wrong version 71.0, should be 69.0")
        );
        assert_eq!(at(27, 71, 0), None);
        assert_eq!(at(27, 72, 0), None);
        assert!(at(27, 72, ReadNotes::PREVIEW_MINOR).is_some());
        assert!(at(27, 73, 0).is_some());
        assert!(at(27, 45, 2).is_some());
        // A stub built without a class file records no version.
        assert_eq!(at(25, 0, 0), None);
    }

    #[test]
    fn signature_polymorphic_predicate_matches_javac_rule() {
        assert!(is_signature_polymorphic(
            "java.lang.invoke",
            "MethodHandle",
            true,
            Some(ArrayParamElement::Binary("java.lang.Object")),
        ));
        assert!(is_signature_polymorphic(
            "java.lang.invoke",
            "VarHandle",
            true,
            Some(ArrayParamElement::Unqualified("Object")),
        ));
        assert!(is_signature_polymorphic(
            "java.lang.invoke",
            "VarHandle",
            true,
            Some(ArrayParamElement::Qualified(&["java", "lang"], "Object")),
        ));
        // Non-native, wrong owner, nested owner, unnamed-package bytecode `Object`,
        // wrong qualifier, wrong element type, or missing sole array parameter.
        assert!(!is_signature_polymorphic(
            "java.lang.invoke",
            "MethodHandle",
            false,
            Some(ArrayParamElement::Binary("java.lang.Object")),
        ));
        assert!(!is_signature_polymorphic(
            "java.lang.invoke",
            "MethodHandle$Inner",
            true,
            Some(ArrayParamElement::Binary("java.lang.Object")),
        ));
        assert!(!is_signature_polymorphic(
            "com.example",
            "MethodHandle",
            true,
            Some(ArrayParamElement::Binary("java.lang.Object")),
        ));
        assert!(!is_signature_polymorphic(
            "java.lang.invoke",
            "MethodHandle",
            true,
            Some(ArrayParamElement::Binary("Object")),
        ));
        assert!(!is_signature_polymorphic(
            "java.lang.invoke",
            "VarHandle",
            true,
            Some(ArrayParamElement::Qualified(&["com", "example"], "Object")),
        ));
        assert!(!is_signature_polymorphic(
            "java.lang.invoke",
            "VarHandle",
            true,
            Some(ArrayParamElement::Unqualified("String")),
        ));
        assert!(!is_signature_polymorphic(
            "java.lang.invoke",
            "MethodHandle",
            true,
            None,
        ));
    }
}
