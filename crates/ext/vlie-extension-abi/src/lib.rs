// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Versioned extension data model, ExtensionHost, ActiveExtensions, and
//! wit/vlie-ext.wit contract (SPC-0330, SPC-0333).
//!
//! The versioned data model of Vlie's extensions (ADR-0686, SPC-0330).
//!
//! A plugin reads one class as [`ClassDecl`] and returns a
//! [`PluginOutput`] of [`Member`]s and [`Fact`]s. These types are the
//! contract an extension is written against, so they stay stable within a
//! minor release while the item tree they are made from changes; `vlie-extension-declarations`
//! converts between the two. [`API_VERSION`] is the contract's version, and
//! [`compatible`] says whether a pack built for another version of it is
//! accepted.
//!
//! A WebAssembly pack binds to `wit/vlie-ext.wit`, whose records and variants
//! mirror these types one to one (SPC-0333).
//!
//! The crate names no runtime, so each runtime converts its own values to
//! and from these types: `vlie-extension-starlark` does for Starlark and
//! `vlie-extension-wasm` hosts the WebAssembly binding.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A pack is accepted when its major version is the interface's, its minor version is not newer, and it is not a pre-release. | a pure data structure or algorithm | REQ-1432 | `version::tests::a_pack_of_this_major_version_and_no_newer_minor_is_compatible` |
//! | `compatible` checks against the declared `API_VERSION` across major, minor, patch, and pre-release boundaries. | a pure data structure or algorithm | REQ-1432 | `version::tests::compatible_compares_with_the_declared_interface_version` |
//! | The WIT package and the Rust model describe the same types in the `types` interface. | a pure data structure or algorithm | REQ-1432 | `tests/it/wit.rs::the_wit_types_mirror_the_rust_model` |
//! | The WIT package carries the declared `API_VERSION`. | a pure data structure or algorithm | REQ-1432 | `tests/it/wit.rs::the_wit_package_has_the_interface_version` |
//! | The `pack` world imports only the reviewed `semantic` functions and exports nothing. | a pure data structure or algorithm | REQ-8815 | `tests/it/wit.rs::the_world_imports_the_semantic_functions_and_exports_nothing` |
//! | Java identifier validation matches JLS 3.8 Unicode character classes and rejects keywords. | a pure data structure or algorithm | — | `tests::java_identifiers_follow_jls_character_classes` |
//! | `FunctionKind` and `WildcardBound` string codecs round-trip every variant and refuse unknown names. | a pure data structure or algorithm | — | `tests::enum_string_codecs_round_trip` |
//! | `ClassDecl::mentions_any` checks every member category and exits early on empty inputs. | a pure data structure or algorithm | — | `tests::mentions_any_checks_every_declaration_position` |
//! | `FieldConstant` equality and hashing compare floating-point values by their bits. | a pure data structure or algorithm | — | `tests::field_constant_equality_and_hashing_agree` |
//! | `NoExtensions` checks cancellation before reporting an unloaded extension. | concurrency or cancellation | — | `host::tests::no_extensions_checks_cancellation_before_not_loaded` |
//! | `qualified_name_candidates` extracts sorted, deduplicated dotted tokens from extension sources. | a pure data structure or algorithm | — | `host::tests::qualified_name_candidates_extracts_dotted_tokens` |

#[cfg(test)]
use vlie_test_support as _;

mod bridge;
mod host;
mod version;

use smol_str::SmolStr;

pub use bridge::{Dependency, NodeId};
pub use host::{
    ActiveExtensions, CallError, ExtensionHost, ExtensionInfo, NoExtensions, PluginFailure,
    qualified_name_candidates,
};
pub use version::{API_VERSION, ApiVersion, SCRIPT_API_VERSION, compatible};

/// A transform's file-selection precondition, evaluated before analysis.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FilePrecondition {
    /// A qualified name whose last segment may occur in the file.
    Name(SmolStr),
    /// A glob over workspace-relative paths.
    Glob(SmolStr),
}

/// What kind of type a class declaration is.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ClassKind {
    Class,
    Interface,
    Enum,
    Record,
    Annotation,
    Object,
    CompanionObject,
    ValueClass,
    FunInterface,
    TypeAlias,
    FileFacade,
}

impl ClassKind {
    /// The name a plugin reads in `cls.kind`.
    pub fn as_str(self) -> &'static str {
        match self {
            ClassKind::Class => "class",
            ClassKind::Interface => "interface",
            ClassKind::Enum => "enum",
            ClassKind::Record => "record",
            ClassKind::Annotation => "annotation",
            ClassKind::Object => "object",
            ClassKind::CompanionObject => "companion_object",
            ClassKind::ValueClass => "value_class",
            ClassKind::FunInterface => "fun_interface",
            ClassKind::TypeAlias => "type_alias",
            ClassKind::FileFacade => "file_facade",
        }
    }
}

/// A declaration's access level.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Access {
    Public,
    Protected,
    Package,
    Internal,
    Private,
}

impl Access {
    /// The name a plugin reads and writes, such as `"package"`.
    pub fn as_str(self) -> &'static str {
        match self {
            Access::Public => "public",
            Access::Protected => "protected",
            Access::Package => "package",
            Access::Internal => "internal",
            Access::Private => "private",
        }
    }

    /// The access a plugin names, or `None` for any other string.
    pub fn parse(name: &str) -> Option<Access> {
        match name {
            "public" => Some(Access::Public),
            "protected" => Some(Access::Protected),
            "package" => Some(Access::Package),
            "internal" => Some(Access::Internal),
            "private" => Some(Access::Private),
            _ => None,
        }
    }
}

/// Declaration inheritance modality.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Modality {
    Final,
    Open,
    Abstract,
    Sealed,
}

impl Modality {
    /// The spelling used by extensions.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Final => "final",
            Self::Open => "open",
            Self::Abstract => "abstract",
            Self::Sealed => "sealed",
        }
    }

    /// Parse a modality supplied by an extension.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "final" => Some(Self::Final),
            "open" => Some(Self::Open),
            "abstract" => Some(Self::Abstract),
            "sealed" => Some(Self::Sealed),
            _ => None,
        }
    }
}

/// Kotlin function type family.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum FunctionKind {
    Function,
    Reflective,
}

impl FunctionKind {
    /// The spelling used by extensions.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Function => "function",
            Self::Reflective => "reflective",
        }
    }

    /// Parse a function kind supplied by an extension.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "function" => Some(Self::Function),
            "reflective" => Some(Self::Reflective),
            _ => None,
        }
    }
}

/// Whether a type admits `null`, as the source's annotations say.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Nullness {
    Unknown,
    Nullable,
    NotNull,
}

impl Nullness {
    /// The name a plugin reads in a type's `nullable`.
    pub fn as_str(self) -> &'static str {
        match self {
            Nullness::Unknown => "unknown",
            Nullness::Nullable => "nullable",
            Nullness::NotNull => "not_null",
        }
    }

    /// The nullness a plugin names, or `None` for any other string.
    pub fn parse(name: &str) -> Option<Nullness> {
        match name {
            "unknown" => Some(Nullness::Unknown),
            "nullable" => Some(Nullness::Nullable),
            "not_null" => Some(Nullness::NotNull),
            _ => None,
        }
    }
}

/// The bound of a wildcard type argument.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum WildcardBound {
    Extends,
    Super,
}

impl WildcardBound {
    /// The spelling used by extensions.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Extends => "extends",
            Self::Super => "super",
        }
    }

    /// Parse a wildcard bound supplied by an extension.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "extends" => Some(Self::Extends),
            "super" => Some(Self::Super),
            _ => None,
        }
    }
}

/// A type as the source writes it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Type {
    /// A class or type variable, by the dotted name the source writes,
    /// `java.util.List` or `T`, with its type arguments.
    Class {
        name: SmolStr,
        args: Vec<Type>,
        nullable: Nullness,
    },
    /// A primitive type or `void`, by its keyword.
    Primitive(SmolStr),
    Array {
        element: Box<Type>,
        nullable: Nullness,
    },
    Wildcard {
        bound: Option<(WildcardBound, Box<Type>)>,
    },
    /// A type parameter's bound `A & B`.
    Intersection(Vec<Type>),
    /// Kotlin function type.
    Function {
        receiver: Option<Box<Type>>,
        params: Vec<Type>,
        ret: Box<Type>,
        suspend: bool,
        kind: FunctionKind,
        nullable: Nullness,
    },
    /// A type the API has no form for, such as one the source left
    /// erroneous; a plugin can only hand it back.
    Other,
}

/// The primitive type keywords, `void` included.
pub const PRIMITIVES: &[&str] = &[
    "boolean", "byte", "short", "int", "long", "float", "double", "char", "void",
];

/// An annotation's element value, where the source writes a literal a
/// plugin can read.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum AnnotationValue {
    Bool(bool),
    /// A string literal's text.
    Str(SmolStr),
    /// An enum constant's simple name, `PROTECTED` for
    /// `AccessLevel.PROTECTED`.
    EnumConstant(SmolStr),
    /// A class literal `a.b.Foo.class`, as the class type it names.
    Class(Type),
    /// An array initializer `{...}`, its elements in order.
    List(Vec<AnnotationValue>),
    /// An annotation written as the value, `@Deprecated` in
    /// `onMethod_ = @Deprecated` (API 1.2).
    Annotation(Box<AnnotationDecl>),
    /// Any other expression.
    Other,
}

/// An annotation written on a declaration.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AnnotationDecl {
    /// The name as written, `Getter` or `lombok.Getter`.
    pub name: SmolStr,
    /// The qualified name the written qualifier or the file's imports give
    /// it, or `None` when neither names it.
    pub qualified_name: Option<SmolStr>,
    /// Each element's value by its name, `value` for a positional one.
    pub values: Vec<(SmolStr, AnnotationValue)>,
}

/// A type parameter.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TypeParamDecl {
    pub name: SmolStr,
    pub bounds: Vec<Type>,
}

/// A field.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FieldDecl {
    /// Its index among the class's members, which a fact names it by.
    pub slot: u32,
    pub name: SmolStr,
    pub ty: Type,
    pub access: Access,
    pub modifiers: Vec<SmolStr>,
    pub annotations: Vec<AnnotationDecl>,
    pub has_initializer: bool,
}

/// A parameter or record component.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ParamDecl {
    pub name: SmolStr,
    pub ty: Type,
    pub annotations: Vec<AnnotationDecl>,
}

/// A constructor the class declares.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ConstructorDecl {
    pub slot: u32,
    pub params: Vec<ParamDecl>,
    pub access: Access,
    pub annotations: Vec<AnnotationDecl>,
    pub type_params: Vec<TypeParamDecl>,
    pub throws: Vec<Type>,
}

/// A method the class declares.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MethodDecl {
    pub modality: Modality,
    pub receiver: Option<Type>,
    pub slot: u32,
    pub name: SmolStr,
    pub params: Vec<ParamDecl>,
    /// Written return type, or `None` if Kotlin leaves it inferred. Java void is explicit.
    pub returns: Option<Type>,
    pub access: Access,
    pub modifiers: Vec<SmolStr>,
    pub annotations: Vec<AnnotationDecl>,
    pub type_params: Vec<TypeParamDecl>,
    pub throws: Vec<Type>,
}

/// A top-level Kotlin function.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FunctionDecl {
    /// The file's package, dotted, or empty.
    pub package: SmolStr,
    pub name: SmolStr,
    pub params: Vec<ParamDecl>,
    /// Written return type, or `None` when the source leaves it inferred.
    pub returns: Option<Type>,
    pub receiver: Option<Type>,
    pub access: Access,
    pub modifiers: Vec<SmolStr>,
    pub annotations: Vec<AnnotationDecl>,
    pub type_params: Vec<TypeParamDecl>,
}

/// A constant of an enum.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct EnumConstantDecl {
    pub slot: u32,
    pub name: SmolStr,
    pub annotations: Vec<AnnotationDecl>,
}

/// A Kotlin type alias.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TypeAliasDecl {
    /// The file's package, dotted, or empty.
    pub package: SmolStr,
    pub name: SmolStr,
    pub access: Access,
    pub modifiers: Vec<SmolStr>,
    pub annotations: Vec<AnnotationDecl>,
    pub type_params: Vec<TypeParamDecl>,
    /// The type it stands for, as written.
    pub aliased: Type,
}

/// Any one declaration, as a script reads it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Declaration {
    Class(Box<ClassDecl>),
    Method(Box<MethodDecl>),
    Constructor(Box<ConstructorDecl>),
    Field(Box<FieldDecl>),
    Property(Box<PropertyDecl>),
    Function(Box<FunctionDecl>),
    EnumConstant(Box<EnumConstantDecl>),
    TypeAlias(Box<TypeAliasDecl>),
}

/// A Kotlin property declared in source.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PropertyDecl {
    pub slot: u32,
    pub name: SmolStr,
    pub ty: Option<Type>,
    pub receiver: Option<Type>,
    pub access: Access,
    pub modality: Modality,
    pub modifiers: Vec<SmolStr>,
    pub annotations: Vec<AnnotationDecl>,
    pub is_var: bool,
    pub has_initializer: bool,
}

/// A property supplied by an extension.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PropertyOut {
    pub name: SmolStr,
    pub ty: Type,
    pub receiver: Option<Type>,
    pub access: Access,
    pub modality: Modality,
    pub modifiers: Vec<SmolStr>,
    pub annotations: Vec<AnnotationDecl>,
    pub is_var: bool,
}

/// A type nested in the class.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NestedDecl {
    pub slot: u32,
    pub name: SmolStr,
    pub kind: ClassKind,
}

/// A configuration file on the class's directory path (ADR-0687).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ConfigFile {
    /// The directory holding it, relative to the project root, `/`
    /// separated, `""` for the root itself.
    pub dir: SmolStr,
    pub text: std::sync::Arc<str>,
    /// The files its import lines name, each one's own imports before it,
    /// in the order written (API 1.2).
    pub imports: Vec<ImportedConfig>,
}

/// A configuration file an import line names (ADR-0688).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ImportedConfig {
    /// The path as the bootstrap read it.
    pub path: SmolStr,
    pub text: std::sync::Arc<str>,
}

/// An import of the class's file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ImportDecl {
    /// The dotted path, without `.*`.
    pub path: SmolStr,
    pub is_static: bool,
    pub star: bool,
}

/// One class as its file declares it: what a plugin's `members(cls)`
/// receives.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ClassDecl {
    pub modality: Modality,
    pub properties: Vec<PropertyDecl>,
    pub name: SmolStr,
    pub kind: ClassKind,
    pub access: Access,
    pub modifiers: Vec<SmolStr>,
    pub annotations: Vec<AnnotationDecl>,
    pub type_params: Vec<TypeParamDecl>,
    pub fields: Vec<FieldDecl>,
    pub record_components: Vec<ParamDecl>,
    pub constructors: Vec<ConstructorDecl>,
    pub methods: Vec<MethodDecl>,
    pub nested: Vec<NestedDecl>,
    /// The enclosing classes' names, outermost first.
    pub enclosing: Vec<SmolStr>,
    /// The file's package, dotted, or empty.
    pub package: SmolStr,
    pub imports: Vec<ImportDecl>,
    /// The written superclass, or `None` when the class writes none.
    pub superclass: Option<Type>,
    pub interfaces: Vec<Type>,
    /// The configuration files the extension's manifest names, on the
    /// class's directory path, nearest first.
    pub config: Vec<ConfigFile>,
}

impl ClassDecl {
    /// Whether the class, one of its fields, properties, methods, constructors,
    /// or record components carries an annotation whose qualified name is among
    /// `names`: the classes a plugin is called for.
    pub fn mentions_any(&self, names: &[SmolStr]) -> bool {
        if names.is_empty() {
            return false;
        }
        // Only build a set when `names` is large enough that repeated linear
        // scans over annotations would cost more, and build it lazily on the
        // first qualified annotation so unannotated classes allocate nothing.
        let mut set: Option<std::collections::BTreeSet<&str>> = None;
        let mut hit = |annotations: &[AnnotationDecl]| {
            annotations.iter().any(|a| {
                a.qualified_name.as_deref().is_some_and(|q| {
                    if names.len() <= 8 {
                        names.iter().any(|n| n.as_str() == q)
                    } else {
                        set.get_or_insert_with(|| names.iter().map(SmolStr::as_str).collect())
                            .contains(q)
                    }
                })
            })
        };
        hit(&self.annotations)
            || self.properties.iter().any(|p| hit(&p.annotations))
            || self.fields.iter().any(|f| hit(&f.annotations))
            || self.record_components.iter().any(|c| hit(&c.annotations))
            || self.methods.iter().any(|m| hit(&m.annotations))
            || self.constructors.iter().any(|c| hit(&c.annotations))
    }
}

/// A parameter of a member a plugin adds.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ParamOut {
    pub name: SmolStr,
    pub ty: Type,
    /// Its annotations, written names (API 1.2).
    pub annotations: Vec<AnnotationDecl>,
}

/// A method a plugin adds.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MethodOut {
    pub name: SmolStr,
    pub returns: Type,
    pub params: Vec<ParamOut>,
    pub access: Access,
    pub is_static: bool,
    /// `final` and `abstract` (API 1.2).
    pub is_final: bool,
    pub is_abstract: bool,
    pub type_params: Vec<TypeParamDecl>,
    pub annotations: Vec<AnnotationDecl>,
    /// The field or record component the method comes from, or `None` for
    /// the class.
    pub cause: Option<SmolStr>,
}

/// A constructor a plugin adds.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ConstructorOut {
    pub params: Vec<ParamOut>,
    pub access: Access,
    pub annotations: Vec<AnnotationDecl>,
    pub cause: Option<SmolStr>,
    /// The names of the class's fields the constructor assigns, or `None`
    /// when nothing checks its assignments (API 1.3).
    pub assigns: Option<Vec<SmolStr>>,
    /// The qualified name of the annotation on the cause that made the
    /// constructor, where its definite-assignment errors are reported
    /// (API 1.3).
    pub origin: Option<SmolStr>,
}

/// A field a plugin adds.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FieldOut {
    pub name: SmolStr,
    pub ty: Type,
    pub access: Access,
    pub is_static: bool,
    pub is_final: bool,
    pub annotations: Vec<AnnotationDecl>,
    pub cause: Option<SmolStr>,
    /// The value of a `static` `final` field that is a constant variable
    /// (API 1.4).
    pub constant: Option<FieldConstant>,
}

/// The constant value of a field a plugin adds, typed as the field is
/// declared (API 1.4, ADR-0701).
///
/// Equality and hashing compare floating-point values by their bits, so a
/// value equals itself, `NaN` included.
#[derive(Clone, Debug)]
pub enum FieldConstant {
    Boolean(bool),
    Byte(i8),
    Short(i16),
    Char(u16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    String(SmolStr),
}

impl PartialEq for FieldConstant {
    fn eq(&self, other: &Self) -> bool {
        use FieldConstant as C;
        match (self, other) {
            (C::Boolean(a), C::Boolean(b)) => a == b,
            (C::Byte(a), C::Byte(b)) => a == b,
            (C::Short(a), C::Short(b)) => a == b,
            (C::Char(a), C::Char(b)) => a == b,
            (C::Int(a), C::Int(b)) => a == b,
            (C::Long(a), C::Long(b)) => a == b,
            (C::Float(a), C::Float(b)) => a.to_bits() == b.to_bits(),
            (C::Double(a), C::Double(b)) => a.to_bits() == b.to_bits(),
            (C::String(a), C::String(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for FieldConstant {}

impl std::hash::Hash for FieldConstant {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            FieldConstant::Boolean(v) => v.hash(state),
            FieldConstant::Byte(v) => v.hash(state),
            FieldConstant::Short(v) => v.hash(state),
            FieldConstant::Char(v) => v.hash(state),
            FieldConstant::Int(v) => v.hash(state),
            FieldConstant::Long(v) => v.hash(state),
            FieldConstant::Float(v) => v.to_bits().hash(state),
            FieldConstant::Double(v) => v.to_bits().hash(state),
            FieldConstant::String(v) => v.hash(state),
        }
    }
}

/// The kinds of nested type a plugin may add (API 1.2).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum NestedKind {
    Class,
    Interface,
    Enum,
}

/// A nested class a plugin adds, or more members for the nested class of
/// that name the class already declares.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NestedClassOut {
    pub name: SmolStr,
    pub kind: NestedKind,
    pub members: Vec<Member>,
    pub access: Access,
    pub is_static: bool,
    pub is_final: bool,
    pub is_abstract: bool,
    pub type_params: Vec<TypeParamDecl>,
    /// The class it extends, or `None` for `Object` (API 1.1).
    pub superclass: Option<Type>,
    pub interfaces: Vec<Type>,
    pub annotations: Vec<AnnotationDecl>,
    pub cause: Option<SmolStr>,
}

/// A constant of a nested enum a plugin adds (API 1.2).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct EnumConstantOut {
    pub name: SmolStr,
    pub cause: Option<SmolStr>,
}

/// A member a plugin adds.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Member {
    Property(Box<PropertyOut>),
    Method(MethodOut),
    Constructor(ConstructorOut),
    Field(FieldOut),
    NestedClass(NestedClassOut),
    EnumConstant(EnumConstantOut),
}

/// A fact a plugin states about the class it was called on, besides its
/// members (ADR-0687).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Fact {
    /// Add a non-null class or function supertype to the class.
    AddSupertype(Type),
    /// Add a companion object with the supplied members.
    SynthesizeCompanion(Vec<Member>),
    /// Add a named nested object with the supplied members.
    SynthesizeObject { name: SmolStr, members: Vec<Member> },
    /// Add a declaration to the enclosing file, outside the class.
    /// Constructors and enum constants are not file-level declarations.
    SynthesizeTopLevel(Box<Member>),
    /// Set the modality, access, `static` or `final` of the class (`slot` `None`) or
    /// of its source field, property, method, constructor or nested type at `slot`.
    /// A field's `ty` is replaced, and `annotations` are appended to the
    /// declaration (API 1.2; `modality` and property slots added in API 2.0).
    Modify {
        slot: Option<u32>,
        modality: Option<Modality>,
        access: Option<Access>,
        is_static: Option<bool>,
        is_final: Option<bool>,
        ty: Option<Type>,
        annotations: Vec<AnnotationDecl>,
    },
    /// The body of the method or constructor at `slot` may throw `types`,
    /// or any checked exception when it is empty.
    SneakyThrows { slot: u32, types: Vec<Type> },
    /// The public static methods of `types` serve as instance methods of
    /// their first parameter in the class's bodies, before the receiver's
    /// own when `suppress_base_methods` (API 1.2).
    ExtensionMethods {
        types: Vec<Type>,
        suppress_base_methods: bool,
    },
    /// The class gains the public methods of `types`, or of the field's
    /// type when it is empty, less those `excludes` declare.
    Delegate {
        field: SmolStr,
        types: Vec<Type>,
        excludes: Vec<Type>,
    },
    /// A diagnostic at the cause's name, the member's at `slot`, or the
    /// class's, or at that declaration's annotation named `annotation`
    /// (API 1.2).
    Report {
        message: String,
        cause: Option<SmolStr>,
        error: bool,
        slot: Option<u32>,
        annotation: Option<SmolStr>,
    },
    /// A diagnostic at each local of the class's bodies whose written type
    /// means `name`, and at each annotation meaning `name` on a local
    /// variable, local class or parameter there (API 1.2).
    ReportUses {
        name: SmolStr,
        message: String,
        error: bool,
    },
}

/// What one call of a plugin's `members(cls)` gives the class.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PluginOutput {
    pub members: Vec<Member>,
    pub facts: Vec<Fact>,
}

/// Whether a local whose type a plugin names as inferred is final.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum LocalKind {
    Final,
    Mutable,
}

/// Whether `name` is a Java identifier (JLS 3.8): a valid Java identifier
/// start followed by valid Java identifier parts, neither `_` nor a keyword
/// or literal. A plugin's names cross this check before they become
/// declarations.
pub fn is_java_identifier(name: &str) -> bool {
    vlie_core::is_java_identifier_chars(name) && name != "_" && !is_java_keyword(name)
}

fn is_java_keyword(name: &str) -> bool {
    matches!(
        name,
        "abstract"
            | "assert"
            | "boolean"
            | "break"
            | "byte"
            | "case"
            | "catch"
            | "char"
            | "class"
            | "const"
            | "continue"
            | "default"
            | "do"
            | "double"
            | "else"
            | "enum"
            | "extends"
            | "false"
            | "final"
            | "finally"
            | "float"
            | "for"
            | "goto"
            | "if"
            | "implements"
            | "import"
            | "instanceof"
            | "int"
            | "interface"
            | "long"
            | "native"
            | "new"
            | "null"
            | "package"
            | "private"
            | "protected"
            | "public"
            | "return"
            | "short"
            | "static"
            | "strictfp"
            | "super"
            | "switch"
            | "synchronized"
            | "this"
            | "throw"
            | "throws"
            | "transient"
            | "true"
            | "try"
            | "void"
            | "volatile"
            | "while"
    )
}

#[cfg(test)]
mod tests {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    use super::*;

    fn hash_of<T: Hash>(value: &T) -> u64 {
        let mut hasher = DefaultHasher::new();
        value.hash(&mut hasher);
        hasher.finish()
    }

    fn empty_class() -> ClassDecl {
        ClassDecl {
            name: "C".into(),
            kind: ClassKind::Class,
            access: Access::Public,
            modality: Modality::Open,
            modifiers: Vec::new(),
            annotations: Vec::new(),
            type_params: Vec::new(),
            fields: Vec::new(),
            properties: Vec::new(),
            record_components: Vec::new(),
            constructors: Vec::new(),
            methods: Vec::new(),
            nested: Vec::new(),
            enclosing: Vec::new(),
            package: SmolStr::default(),
            imports: Vec::new(),
            superclass: None,
            interfaces: Vec::new(),
            config: Vec::new(),
        }
    }

    fn ann(qualified: Option<&str>) -> AnnotationDecl {
        AnnotationDecl {
            name: "A".into(),
            qualified_name: qualified.map(SmolStr::new),
            values: Vec::new(),
        }
    }

    #[test]
    fn java_identifiers_follow_jls_character_classes() {
        for valid in [
            "a",
            "$a_1",
            "__init",
            "\u{20ac}uro",
            "\u{2160}x",
            "a\u{0301}",
            "\u{203f}x",
            "a\u{200c}b",
        ] {
            assert!(is_java_identifier(valid), "should be valid: {valid:?}");
        }
        for invalid in [
            "",
            "_",
            "1a",
            "a-b",
            "a.b",
            "class",
            "true",
            "false",
            "null",
            "\u{24b6}",
            "a\u{00b2}",
            "a\u{00bd}",
            "a\u{2460}",
        ] {
            assert!(
                !is_java_identifier(invalid),
                "should be invalid: {invalid:?}"
            );
        }
    }

    #[test]
    fn enum_string_codecs_round_trip() {
        for access in [
            Access::Public,
            Access::Protected,
            Access::Package,
            Access::Internal,
            Access::Private,
        ] {
            assert_eq!(Access::parse(access.as_str()), Some(access));
        }
        assert_eq!(Access::parse(""), None);
        assert_eq!(Access::parse("PUBLIC"), None);

        for modality in [
            Modality::Final,
            Modality::Open,
            Modality::Abstract,
            Modality::Sealed,
        ] {
            assert_eq!(Modality::parse(modality.as_str()), Some(modality));
        }
        assert_eq!(Modality::parse("unknown"), None);

        for nullness in [Nullness::Unknown, Nullness::Nullable, Nullness::NotNull] {
            assert_eq!(Nullness::parse(nullness.as_str()), Some(nullness));
        }
        assert_eq!(Nullness::parse("none"), None);

        for kind in [FunctionKind::Function, FunctionKind::Reflective] {
            assert_eq!(FunctionKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(FunctionKind::parse("other"), None);

        for bound in [WildcardBound::Extends, WildcardBound::Super] {
            assert_eq!(WildcardBound::parse(bound.as_str()), Some(bound));
        }
        assert_eq!(WildcardBound::parse("in"), None);
    }

    #[test]
    fn mentions_any_checks_every_declaration_position() {
        let mut cls = empty_class();
        cls.annotations.push(ann(Some("p.Hit")));
        assert!(!cls.mentions_any(&[]));

        // Large name list exercises the set path; small list exercises the slice path.
        let many: Vec<SmolStr> = (0..12)
            .map(|i| SmolStr::new(format!("p.Ann{i}")))
            .chain([SmolStr::new("p.Hit")])
            .collect();
        let few = [SmolStr::new("p.Hit")];
        for names in [&few[..], &many[..]] {
            let mut on_class = empty_class();
            on_class.annotations.push(ann(None));
            assert!(!on_class.mentions_any(names));
            on_class.annotations.push(ann(Some("p.Hit")));
            assert!(on_class.mentions_any(names));

            let mut on_field = empty_class();
            on_field.fields.push(FieldDecl {
                slot: 0,
                name: "x".into(),
                ty: Type::Other,
                access: Access::Private,
                modifiers: Vec::new(),
                annotations: vec![ann(Some("p.Hit"))],
                has_initializer: false,
            });
            assert!(on_field.mentions_any(names));

            let mut on_prop = empty_class();
            on_prop.properties.push(PropertyDecl {
                slot: 0,
                name: "x".into(),
                ty: None,
                receiver: None,
                access: Access::Public,
                modality: Modality::Final,
                modifiers: Vec::new(),
                annotations: vec![ann(Some("p.Hit"))],
                is_var: false,
                has_initializer: false,
            });
            assert!(on_prop.mentions_any(names));

            let mut on_record = empty_class();
            on_record.record_components.push(ParamDecl {
                name: "x".into(),
                ty: Type::Other,
                annotations: vec![ann(Some("p.Hit"))],
            });
            assert!(on_record.mentions_any(names));

            let mut on_method = empty_class();
            on_method.methods.push(MethodDecl {
                slot: 0,
                name: "m".into(),
                params: Vec::new(),
                returns: None,
                access: Access::Public,
                modality: Modality::Open,
                receiver: None,
                modifiers: Vec::new(),
                annotations: vec![ann(Some("p.Hit"))],
                type_params: Vec::new(),
                throws: Vec::new(),
            });
            assert!(on_method.mentions_any(names));

            let mut on_ctor = empty_class();
            on_ctor.constructors.push(ConstructorDecl {
                slot: 0,
                params: Vec::new(),
                access: Access::Public,
                annotations: vec![ann(Some("p.Hit"))],
                type_params: Vec::new(),
                throws: Vec::new(),
            });
            assert!(on_ctor.mentions_any(names));
        }
    }

    #[test]
    fn field_constant_equality_and_hashing_agree() {
        let nan_f = FieldConstant::Float(f32::NAN);
        let nan_d = FieldConstant::Double(f64::NAN);
        assert_eq!(nan_f, nan_f.clone());
        assert_eq!(hash_of(&nan_f), hash_of(&nan_f.clone()));
        assert_eq!(nan_d, nan_d.clone());
        assert_eq!(hash_of(&nan_d), hash_of(&nan_d.clone()));
        assert_ne!(FieldConstant::Float(0.0), FieldConstant::Float(-0.0));
        assert_ne!(FieldConstant::Double(0.0), FieldConstant::Double(-0.0));
        assert_ne!(FieldConstant::Int(1), FieldConstant::Long(1));
    }
}
