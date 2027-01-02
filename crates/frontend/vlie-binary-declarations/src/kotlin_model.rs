// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Kotlin-level declarations a library's metadata describes.
//!
//! Every Kotlin metadata source — a class file's `@kotlin.Metadata`, a
//! `.kotlin_builtins` resource and a metadata `.klib`'s `.knm` fragments —
//! carries the same `ProtoBuf` messages, which the crate's private
//! `kotlin_proto` reader decodes into these types once, at the stub
//! boundary. They are owned, serializable facts with every string-table and type-table reference
//! already resolved, so nothing downstream reads protobuf.
//!
//! Class names use the stub convention: the package dotted, nested classes
//! joined by `$` (`kotlin.collections.Map$Entry`).

use rkyv::{Archive, Deserialize as Decode, Serialize as Encode};
use smol_str::SmolStr;

/// A Kotlin type as metadata writes it (`ProtoBuf.Type`).
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, Archive, Encode, Decode,
)]
#[rkyv(serialize_bounds(__S: rkyv::ser::Writer + rkyv::ser::Allocator, __S::Error: rkyv::rancor::Source))]
#[rkyv(deserialize_bounds(__D::Error: rkyv::rancor::Source))]
#[rkyv(bytecheck(bounds(__C: rkyv::validation::ArchiveContext, __C::Error: rkyv::rancor::Source)))]
pub struct KotlinType {
    /// What the type names.
    pub classifier: KotlinClassifier,
    /// The type's own arguments, in declaration order. For an inner class
    /// type the enclosing type's arguments are on [`Self::outer`].
    #[rkyv(omit_bounds)]
    pub arguments: Vec<KotlinTypeProjection>,
    /// `T?`.
    pub nullable: bool,
    /// `T & Any`, a definitely non-null type parameter type.
    pub definitely_non_null: bool,
    /// A `suspend` function type, `suspend () -> Unit`.
    pub suspend: bool,
    /// The upper bound of a flexible (platform) type `T!`, this type being
    /// its lower bound.
    #[rkyv(omit_bounds)]
    pub flexible_upper_bound: Option<Box<KotlinType>>,
    /// The enclosing class type of an inner class type,
    /// `Outer<String>.Inner<Int>`'s `Outer<String>`.
    #[rkyv(omit_bounds)]
    pub outer: Option<Box<KotlinType>>,
    /// The type alias this type was written as, when it was written through
    /// one, such as `kotlin.collections.ArrayList<E>` for
    /// `java.util.ArrayList<E>`.
    #[rkyv(omit_bounds)]
    pub abbreviation: Option<Box<KotlinType>>,
    /// The type's annotations, such as `kotlin.ExtensionFunctionType` on the
    /// receiver lambda `T.() -> Unit` or `kotlin.ParameterName` on a function
    /// type's parameter.
    pub annotations: Vec<KotlinAnnotation>,
    /// A raw Java type a Kotlin signature mentions (`JvmProtoBuf.isRaw`).
    pub is_raw: bool,
    /// Raw Kotlin `ClassId` (`pkg/Outer$1.Inner$2`) preserved when any class
    /// segment contains a literal `$`, so downstream decoders can split
    /// package on `/` and nested classes strictly on `.` without splitting
    /// literal `$` identifiers. Boxed so `None` adds only 8 bytes to
    /// `KotlinType` and keeps `KotlinTypeProjection` compact.
    pub raw_class_id: Option<Box<SmolStr>>,
}

impl KotlinType {
    /// The non-null class type `name` with no arguments.
    pub fn class(name: impl Into<SmolStr>) -> Self {
        KotlinType {
            classifier: KotlinClassifier::Class(name.into()),
            arguments: Vec::new(),
            nullable: false,
            definitely_non_null: false,
            suspend: false,
            flexible_upper_bound: None,
            outer: None,
            abbreviation: None,
            annotations: Vec::new(),
            is_raw: false,
            raw_class_id: None,
        }
    }

    /// Raw Kotlin `ClassId` when any class segment carries a literal `$`.
    pub fn raw_class_id(&self) -> Option<&str> {
        self.raw_class_id.as_deref().map(SmolStr::as_str)
    }

    /// The class this type names, or `None` for a type parameter or an
    /// unresolved reference.
    pub fn class_name(&self) -> Option<&str> {
        match &self.classifier {
            KotlinClassifier::Class(name) | KotlinClassifier::TypeAlias(name) => Some(name),
            KotlinClassifier::TypeParameter { .. } | KotlinClassifier::Unresolved => None,
        }
    }

    /// Whether the type carries the annotation `class`, such as
    /// `kotlin.ExtensionFunctionType`.
    pub fn has_annotation(&self, class: &str) -> bool {
        self.annotations.iter().any(|a| a.class == class)
    }

    /// Whether this is a function type whose first argument is its receiver,
    /// `T.() -> R`, as `kotlin.ExtensionFunctionType` marks it.
    pub fn is_extension_function_type(&self) -> bool {
        self.has_annotation("kotlin.ExtensionFunctionType")
    }

    /// Whether this is a function type, `(A) -> R`, with all its arguments.
    pub fn is_function_type(&self) -> bool {
        let KotlinClassifier::Class(name) = &self.classifier else {
            return false;
        };
        ["kotlin.Function", "kotlin.coroutines.SuspendFunction"]
            .iter()
            .find_map(|prefix| name.strip_prefix(prefix).and_then(parse_canonical_arity))
            .and_then(|arity| arity.checked_add(1))
            == Some(self.arguments.len())
    }

    /// The arguments of a function type as Kotlin source gives them: its
    /// receiver and parameters, then its result.
    ///
    /// kotlinc writes a JVM `suspend` function type as the lowered
    /// `kotlin.Function{N+1}` interface it compiles to, whose last parameter is
    /// a `Continuation<T>` and whose result is `Any?`. Its result is that `T`.
    /// Direct `kotlin.coroutines.SuspendFunctionN` and non-function types are
    /// already unlowered and keep their arguments verbatim. A caller that reads
    /// nested types through this reads each one once.
    pub fn function_arguments(&self) -> Vec<&KotlinTypeProjection> {
        let mut arguments: Vec<_> = self.arguments.iter().collect();
        if self.suspend
            && self.is_function_type()
            && matches!(
                &self.classifier,
                KotlinClassifier::Class(name) if name.starts_with("kotlin.Function")
            )
            && let [.., KotlinTypeProjection::Type { ty: last, .. }, _] = &self.arguments[..]
            && last.class_name() == Some("kotlin.coroutines.Continuation")
            && let [result] = last.arguments.as_slice()
        {
            arguments.truncate(self.arguments.len() - 2);
            arguments.push(result);
        }
        arguments
    }
}

/// Parses a canonical non-negative decimal arity suffix (`"0"` or ASCII digits
/// without a leading `'0'` or sign).
pub fn parse_canonical_arity(suffix: &str) -> Option<usize> {
    let valid = suffix == "0"
        || (!suffix.is_empty()
            && !suffix.starts_with('0')
            && suffix.bytes().all(|b| b.is_ascii_digit()));
    valid.then(|| suffix.parse::<usize>().ok())?
}

/// What a [`KotlinType`] names.
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, Archive, Encode, Decode,
)]
pub enum KotlinClassifier {
    /// A class, by its stub-convention name.
    Class(SmolStr),
    /// A type parameter of the declaration or an enclosing one.
    TypeParameter {
        /// The parameter's metadata id, unique within its scope chain.
        id: u32,
        /// The parameter's name, when its scope declares it.
        name: SmolStr,
    },
    /// A type alias, by its stub-convention name.
    TypeAlias(SmolStr),
    /// A reference the metadata's tables don't resolve.
    Unresolved,
}

/// One type argument (`ProtoBuf.Type.Argument`).
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, Archive, Encode, Decode,
)]
pub enum KotlinTypeProjection {
    /// `*`.
    Star,
    /// A type with its use-site variance: `String`, `out E`, `in T`.
    Type {
        /// The use-site variance.
        variance: KotlinVariance,
        /// The argument's type.
        ty: KotlinType,
    },
}

/// A declaration- or use-site variance.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    Archive,
    Encode,
    Decode,
)]
pub enum KotlinVariance {
    /// No variance.
    Invariant,
    /// `in`.
    In,
    /// `out`.
    Out,
}

/// A Kotlin declaration's visibility (`ProtoBuf.Visibility`), which keeps
/// `internal` and `private` to this apart from the JVM's four levels.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    Default,
    serde::Serialize,
    serde::Deserialize,
    Archive,
    Encode,
    Decode,
)]
pub enum KotlinVisibility {
    /// `internal`: visible within the declaring module and its friends.
    Internal,
    /// `private`.
    Private,
    /// `protected`.
    Protected,
    /// `public`.
    #[default]
    Public,
    /// `private` to the receiving instance, as a variance-unsafe `private`
    /// member of a class declaring variance is.
    PrivateToThis,
    /// A local declaration.
    Local,
}

/// A Kotlin declaration's modality (`ProtoBuf.Modality`).
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    Default,
    serde::Serialize,
    serde::Deserialize,
    Archive,
    Encode,
    Decode,
)]
pub enum KotlinModality {
    /// `final`.
    #[default]
    Final,
    /// `open`.
    Open,
    /// `abstract`.
    Abstract,
    /// `sealed`.
    Sealed,
}

/// How a callable member came to be (`ProtoBuf.MemberKind`).
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    Default,
    serde::Serialize,
    serde::Deserialize,
    Archive,
    Encode,
    Decode,
)]
pub enum KotlinMemberKind {
    /// Declared in source.
    #[default]
    Declaration,
    /// Inherited without being overridden.
    FakeOverride,
    /// Generated for interface delegation (`by`).
    Delegation,
    /// Synthesized by the compiler, as a data class's `componentN`.
    Synthesized,
}

/// The modifiers a function, property or accessor carries, from its
/// metadata flags.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    Default,
    serde::Serialize,
    serde::Deserialize,
    Archive,
    Encode,
    Decode,
)]
pub struct KotlinModifiers(pub u16);

impl KotlinModifiers {
    /// `suspend`.
    pub const SUSPEND: Self = Self(1 << 0);
    /// `operator`.
    pub const OPERATOR: Self = Self(1 << 1);
    /// `infix`.
    pub const INFIX: Self = Self(1 << 2);
    /// `inline`.
    pub const INLINE: Self = Self(1 << 3);
    /// `tailrec`.
    pub const TAILREC: Self = Self(1 << 4);
    /// `external`.
    pub const EXTERNAL: Self = Self(1 << 5);
    /// `expect`.
    pub const EXPECT: Self = Self(1 << 6);
    /// `var`.
    pub const VAR: Self = Self(1 << 7);
    /// `const`.
    pub const CONST: Self = Self(1 << 8);
    /// `lateinit`.
    pub const LATEINIT: Self = Self(1 << 9);
    /// A delegated property, `by`.
    pub const DELEGATED: Self = Self(1 << 10);
    /// A property whose initializer is a compile-time constant.
    pub const HAS_CONSTANT: Self = Self(1 << 11);
    /// A member whose parameter names may change between versions.
    pub const NON_STABLE_PARAMETER_NAMES: Self = Self(1 << 13);

    /// Whether every modifier in `flag` is set.
    pub fn contains(self, flag: Self) -> bool {
        self.0 & flag.0 == flag.0
    }

    /// `self` with `flag` set when `on`.
    pub fn with(self, flag: Self, on: bool) -> Self {
        if on { Self(self.0 | flag.0) } else { self }
    }
}

/// A type parameter (`ProtoBuf.TypeParameter`).
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, Archive, Encode, Decode,
)]
pub struct KotlinTypeParameter {
    /// The id a [`KotlinClassifier::TypeParameter`] names it by.
    pub id: u32,
    /// The parameter's name.
    pub name: SmolStr,
    /// Its declaration-site variance.
    pub variance: KotlinVariance,
    /// `reified`.
    pub reified: bool,
    /// Its upper bounds; empty means `Any?`.
    pub upper_bounds: Vec<KotlinType>,
    /// Its annotations.
    pub annotations: Vec<KotlinAnnotation>,
}

/// A value or context parameter (`ProtoBuf.ValueParameter`).
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, Archive, Encode, Decode,
)]
pub struct KotlinValueParameter {
    /// The parameter's name, `_` for an anonymous context parameter.
    pub name: SmolStr,
    /// Its type; for a `vararg` parameter, the array type.
    pub ty: KotlinType,
    /// The element type of a `vararg` parameter.
    pub vararg_element_type: Option<KotlinType>,
    /// Whether it declares a default value, which callers may omit.
    pub declares_default: bool,
    /// `crossinline`.
    pub crossinline: bool,
    /// `noinline`.
    pub noinline: bool,
    /// Its annotations.
    pub annotations: Vec<KotlinAnnotation>,
}

/// A JVM member's name and descriptor (`JvmProtoBuf.JvmMethodSignature` or
/// `JvmFieldSignature`).
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, Archive, Encode, Decode,
)]
pub struct JvmMemberSignature {
    /// The JVM name, which `@JvmName` or `internal` mangling may change.
    pub name: SmolStr,
    /// The JVM descriptor, `(I)Ljava/lang/String;`.
    pub desc: SmolStr,
}

/// A Kotlin function (`ProtoBuf.Function`).
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, Archive, Encode, Decode,
)]
pub struct KotlinFunction {
    /// The Kotlin name.
    pub name: SmolStr,
    /// The Kotlin visibility.
    pub visibility: KotlinVisibility,
    /// The Kotlin modality.
    pub modality: KotlinModality,
    /// How the function came to be.
    pub member_kind: KotlinMemberKind,
    /// `suspend`, `operator`, `infix`, `inline`, `tailrec`, `external`,
    /// `expect`.
    pub modifiers: KotlinModifiers,
    /// The function's own type parameters.
    pub type_parameters: Vec<KotlinTypeParameter>,
    /// An extension function's receiver type.
    pub receiver: Option<KotlinType>,
    /// The legacy unnamed `context(A, B)` receivers.
    pub context_receivers: Vec<KotlinType>,
    /// The named context parameters, `context(a: A)`.
    pub context_parameters: Vec<KotlinValueParameter>,
    /// The value parameters.
    pub value_parameters: Vec<KotlinValueParameter>,
    /// The return type.
    pub return_type: KotlinType,
    /// The function's contract, `contract { ... }`.
    pub contract: Option<KotlinContract>,
    /// The JVM method the function compiles to, when metadata records it.
    pub jvm_signature: Option<JvmMemberSignature>,
    /// The function's annotations, when the metadata carries them.
    pub annotations: Vec<KotlinAnnotation>,
    /// Minimum Kotlin API version from a hidden `API_VERSION` metadata
    /// requirement (`ProtoBuf.VersionRequirement`), when present.
    #[serde(default)]
    pub hidden_api_since: Option<(u8, u8, u16)>,
}

/// A property accessor's own flags.
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, Archive, Encode, Decode,
)]
pub struct KotlinAccessor {
    /// The accessor's visibility, `private set`'s `private`.
    pub visibility: KotlinVisibility,
    /// The accessor's modality.
    pub modality: KotlinModality,
    /// Whether the accessor has a body of its own rather than the default.
    pub is_not_default: bool,
    /// `external`.
    pub is_external: bool,
    /// `inline`.
    pub is_inline: bool,
    /// Annotations on the accessor itself (`@get:` or `@set:`).
    #[serde(default)]
    pub annotations: Vec<KotlinAnnotation>,
}

/// The JVM members a property compiles to (`JvmProtoBuf.JvmPropertySignature`).
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Default,
    serde::Serialize,
    serde::Deserialize,
    Archive,
    Encode,
    Decode,
)]
pub struct JvmPropertySignature {
    /// The backing field.
    pub field: Option<JvmMemberSignature>,
    /// The getter.
    pub getter: Option<JvmMemberSignature>,
    /// The setter.
    pub setter: Option<JvmMemberSignature>,
    /// The synthetic method holding the property's annotations.
    pub synthetic_method: Option<JvmMemberSignature>,
    /// The delegate method of a delegated property.
    pub delegate_method: Option<JvmMemberSignature>,
}

/// A Kotlin property (`ProtoBuf.Property`).
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, Archive, Encode, Decode,
)]
pub struct KotlinProperty {
    /// The Kotlin name.
    pub name: SmolStr,
    /// The Kotlin visibility.
    pub visibility: KotlinVisibility,
    /// The Kotlin modality.
    pub modality: KotlinModality,
    /// How the property came to be.
    pub member_kind: KotlinMemberKind,
    /// `var`, `const`, `lateinit`, `external`, `expect`, delegation.
    pub modifiers: KotlinModifiers,
    /// The property's own type parameters, an extension property's `<T>`.
    pub type_parameters: Vec<KotlinTypeParameter>,
    /// An extension property's receiver type.
    pub receiver: Option<KotlinType>,
    /// The legacy unnamed `context(A, B)` receivers.
    pub context_receivers: Vec<KotlinType>,
    /// The named context parameters.
    pub context_parameters: Vec<KotlinValueParameter>,
    /// The property's type.
    pub return_type: KotlinType,
    /// The getter, when the property has one.
    pub getter: Option<KotlinAccessor>,
    /// The getter's contract, when the metadata records one.
    #[serde(default)]
    pub getter_contract: Option<KotlinContract>,
    /// The setter, when the property has one.
    pub setter: Option<KotlinAccessor>,
    /// The setter's parameter, when it names one.
    pub setter_parameter: Option<KotlinValueParameter>,
    /// The JVM members the property compiles to.
    pub jvm: JvmPropertySignature,
    /// The property's annotations, when the metadata carries them.
    pub annotations: Vec<KotlinAnnotation>,
    /// Minimum Kotlin API version from a hidden `API_VERSION` metadata
    /// requirement (`ProtoBuf.VersionRequirement`), when present.
    #[serde(default)]
    pub hidden_api_since: Option<(u8, u8, u16)>,
}

impl KotlinProperty {
    /// Whether the property is a `var`.
    pub fn is_var(&self) -> bool {
        self.modifiers.contains(KotlinModifiers::VAR)
    }
}

/// A Kotlin constructor (`ProtoBuf.Constructor`).
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, Archive, Encode, Decode,
)]
pub struct KotlinConstructor {
    /// The Kotlin visibility.
    pub visibility: KotlinVisibility,
    /// Whether it is a secondary constructor.
    pub is_secondary: bool,
    /// The value parameters.
    pub value_parameters: Vec<KotlinValueParameter>,
    /// The JVM `<init>` it compiles to, when metadata records it.
    pub jvm_signature: Option<JvmMemberSignature>,
    /// The constructor's annotations, when the metadata carries them.
    pub annotations: Vec<KotlinAnnotation>,
    /// Minimum Kotlin API version from a hidden `API_VERSION` metadata
    /// requirement (`ProtoBuf.VersionRequirement`), when present.
    #[serde(default)]
    pub hidden_api_since: Option<(u8, u8, u16)>,
}

/// A Kotlin type alias (`ProtoBuf.TypeAlias`).
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, Archive, Encode, Decode,
)]
pub struct KotlinTypeAlias {
    /// The alias's simple name.
    pub name: SmolStr,
    /// The alias's visibility.
    pub visibility: KotlinVisibility,
    /// The alias's type parameters.
    pub type_parameters: Vec<KotlinTypeParameter>,
    /// The type as written on the right-hand side.
    pub underlying_type: Option<KotlinType>,
    /// The fully expanded type, with every nested alias expanded.
    pub expanded_type: Option<KotlinType>,
    /// The alias's annotations.
    pub annotations: Vec<KotlinAnnotation>,
    /// Minimum Kotlin API version from a hidden `API_VERSION` metadata
    /// requirement (`ProtoBuf.VersionRequirement`), when present.
    #[serde(default)]
    pub hidden_api_since: Option<(u8, u8, u16)>,
}

/// An annotation a Kotlin declaration or type carries (`ProtoBuf.Annotation`).
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, Archive, Encode, Decode,
)]
pub struct KotlinAnnotation {
    /// The annotation class, by its stub-convention name.
    pub class: SmolStr,
    /// Its arguments, by element name.
    pub arguments: Vec<(SmolStr, KotlinAnnotationValue)>,
}

/// An annotation argument's value (`ProtoBuf.Annotation.Argument.Value`).
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, Archive, Encode, Decode,
)]
#[rkyv(serialize_bounds(__S: rkyv::ser::Writer + rkyv::ser::Allocator, __S::Error: rkyv::rancor::Source))]
#[rkyv(deserialize_bounds(__D::Error: rkyv::rancor::Source))]
#[rkyv(bytecheck(bounds(__C: rkyv::validation::ArchiveContext, __C::Error: rkyv::rancor::Source)))]
pub enum KotlinAnnotationValue {
    /// A `Byte`.
    Byte(i8),
    /// A `Char`.
    Char(u16),
    /// A `Short`.
    Short(i16),
    /// An `Int`.
    Int(i32),
    /// A `Long`.
    Long(i64),
    /// A `Float`, by its bits.
    Float(u32),
    /// A `Double`, by its bits.
    Double(u64),
    /// A `Boolean`.
    Boolean(bool),
    /// A `String`.
    String(SmolStr),
    /// A class literal, `Foo::class` or `Array<Foo>::class`.
    Class {
        /// The class.
        class: SmolStr,
        /// How many `Array<...>` wrap it.
        array_dimensions: u32,
    },
    /// An enum entry, `Level.ERROR`.
    Enum {
        /// The enum class.
        class: SmolStr,
        /// The entry's name.
        entry: SmolStr,
    },
    /// A nested annotation.
    Annotation(#[rkyv(omit_bounds)] Box<KotlinAnnotation>),
    /// An array of values.
    Array(#[rkyv(omit_bounds)] Vec<KotlinAnnotationValue>),
    /// An unsigned value of the given width, `1u`.
    Unsigned(i64),
}

/// A function's contract (`ProtoBuf.Contract`).
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Default,
    serde::Serialize,
    serde::Deserialize,
    Archive,
    Encode,
    Decode,
)]
pub struct KotlinContract {
    /// Its effects, in order.
    pub effects: Vec<KotlinEffect>,
}

/// One contract effect (`ProtoBuf.Effect`).
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, Archive, Encode, Decode,
)]
pub struct KotlinEffect {
    /// What the effect states.
    pub kind: KotlinEffectKind,
    /// The effect's arguments: the returned constant for `returns(x)`, the
    /// lambda parameter for `callsInPlace`.
    pub arguments: Vec<KotlinContractExpr>,
    /// The condition an effect implies, `returns() implies (x != null)`'s
    /// `x != null`.
    pub conclusion: Option<KotlinContractExpr>,
    /// How often `callsInPlace` invokes its lambda.
    pub invocation_kind: Option<KotlinInvocationKind>,
}

/// What a contract effect states (`ProtoBuf.Effect.EffectType`).
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    Archive,
    Encode,
    Decode,
)]
pub enum KotlinEffectKind {
    /// `returns(constant)` or `returns()`.
    ReturnsConstant,
    /// `callsInPlace(lambda, kind)`.
    CallsInPlace,
    /// `returnsNotNull()`.
    ReturnsNotNull,
    /// An effect this decoder does not enumerate.
    Other(u32),
}

/// How often `callsInPlace` invokes its lambda.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    Archive,
    Encode,
    Decode,
)]
pub enum KotlinInvocationKind {
    /// `AT_MOST_ONCE`.
    AtMostOnce,
    /// `EXACTLY_ONCE`.
    ExactlyOnce,
    /// `AT_LEAST_ONCE`.
    AtLeastOnce,
}

/// A contract expression (`ProtoBuf.Expression`).
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Default,
    serde::Serialize,
    serde::Deserialize,
    Archive,
    Encode,
    Decode,
)]
#[rkyv(serialize_bounds(__S: rkyv::ser::Writer + rkyv::ser::Allocator, __S::Error: rkyv::rancor::Source))]
#[rkyv(deserialize_bounds(__D::Error: rkyv::rancor::Source))]
#[rkyv(bytecheck(bounds(__C: rkyv::validation::ArchiveContext, __C::Error: rkyv::rancor::Source)))]
pub struct KotlinContractExpr {
    /// Whether the expression is negated.
    pub negated: bool,
    /// Whether it is `parameter == null`.
    pub is_null_predicate: bool,
    /// The value parameter it names, counting the receiver as `0` and the
    /// first value parameter as `1`.
    pub value_parameter: Option<u32>,
    /// A constant it names: `true`, `false` or `null`.
    pub constant: Option<KotlinContractConstant>,
    /// The type of an `is` check.
    pub is_instance_type: Option<KotlinType>,
    /// The operands of a conjunction.
    #[rkyv(omit_bounds)]
    pub and: Vec<KotlinContractExpr>,
    /// The operands of a disjunction.
    #[rkyv(omit_bounds)]
    pub or: Vec<KotlinContractExpr>,
}

/// A constant a contract expression names.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    Archive,
    Encode,
    Decode,
)]
pub enum KotlinContractConstant {
    /// `true`.
    True,
    /// `false`.
    False,
    /// `null`.
    Null,
}

/// What metadata says about one class-file member: the Kotlin declaration
/// it compiles, or the property it is an accessor or backing field of.
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, Archive, Encode, Decode,
)]
pub enum KotlinMemberInfo {
    /// The member is this function.
    Function(Box<KotlinFunction>),
    /// The member is this property.
    Property(Box<KotlinProperty>),
    /// The member is this constructor.
    Constructor(Box<KotlinConstructor>),
    /// The member is a JVM member compiled for the property `property`.
    PropertyPart {
        /// The property's Kotlin name.
        property: SmolStr,
        /// Which part of the property the member is.
        role: KotlinPropertyRole,
    },
    /// The member is the `$default` bridge a function or constructor with
    /// default arguments compiles to, for the declaration named `of`.
    DefaultBridge {
        /// The Kotlin name of the declaration the bridge serves, `<init>`
        /// for a constructor.
        of: SmolStr,
    },
}

impl KotlinMemberInfo {
    /// The Kotlin function the member compiles, if it is one.
    pub fn function(&self) -> Option<&KotlinFunction> {
        match self {
            KotlinMemberInfo::Function(f) => Some(f),
            _ => None,
        }
    }

    /// The Kotlin property the member is, if it is one.
    pub fn property(&self) -> Option<&KotlinProperty> {
        match self {
            KotlinMemberInfo::Property(p) => Some(p),
            _ => None,
        }
    }

    /// The Kotlin constructor the member compiles, if it is one.
    pub fn constructor(&self) -> Option<&KotlinConstructor> {
        match self {
            KotlinMemberInfo::Constructor(c) => Some(c),
            _ => None,
        }
    }
}

/// Which JVM member of a property a class-file member is.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    Archive,
    Encode,
    Decode,
)]
pub enum KotlinPropertyRole {
    /// The getter.
    Getter,
    /// The setter.
    Setter,
    /// The backing field.
    BackingField,
    /// The synthetic method holding the property's annotations.
    SyntheticAnnotations,
    /// A delegated property's delegate accessor.
    Delegate,
}
