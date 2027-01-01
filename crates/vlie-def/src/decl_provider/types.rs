// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared value types for declarations, members, type parameters, and scopes.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_common::FileId;
use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};

use crate::item_tree::{ClassKind, Modifiers, Name, TypeRef, Visibility};

use super::{BuildMembersToken, DeclProvider};

/// Synthetic `member_index` for Kotlin's `val entries: kotlin.enums.EnumEntries<E>`
/// property exposed on Java source and bytecode enums in Kotlin lookup views.
pub const SYNTHETIC_ENUM_ENTRIES_INDEX: u32 = u32::MAX - 1;

pub(super) fn synthetic_enum_entries_decl() -> MemberDecl {
    MemberDecl {
        name: Name::new("entries"),
        kind: MemberDeclKind::Property {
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

pub(super) fn synthetic_enum_entries_type_ref_for(owner_ty: TypeRef) -> TypeRef {
    TypeRef::Named {
        qualifier: Box::new([Name::new("kotlin"), Name::new("enums")]),
        name: Name::new("EnumEntries"),
        type_args: Box::new([owner_ty]),
        qualifier_args: Box::new([]),
        nullable: crate::item_tree::Nullability::NotNull,
    }
}

pub(super) fn synthetic_enum_entries_type_ref(owner: &FqName) -> TypeRef {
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
    synthetic_enum_entries_type_ref_for(owner_ty)
}

/// Ordered as the file nests its classes: a class before its nested classes,
/// and siblings in source order, so a table keyed by location can be
/// searched in halves.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemLoc {
    /// Zero-based index into the file's top-level items.
    pub top_level: u32,
    /// Raw member indices walking down nested classes from the top-level class.
    pub nesting: Box<[u32]>,
}

impl ItemLoc {
    /// Constructs a location for a top-level item at `index`.
    pub fn top_level(index: u32) -> Self {
        Self {
            top_level: index,
            nesting: Box::new([]),
        }
    }

    /// Extends this class location to its nested member class at `index`.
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceLocation {
    /// The file that declares it.
    pub file: FileId,
    /// The declaration node's id in the file.
    pub ast_id: crate::FileAstId,
}

/// A type parameter declared on a class, method, or property.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeParamDecl {
    /// Simple name of the type parameter.
    pub name: Name,
    /// Upper bounds (`extends`/`:` clause), unresolved.
    pub bounds: Box<[TypeRef]>,
    /// Declaration-site variance.
    pub variance: crate::Variance,
    /// Kotlin `reified` (only valid on `inline fun` type parameters).
    pub is_reified: bool,
    /// Kotlin `@kotlin.internal.OnlyInputTypes` type-parameter annotation.
    pub is_only_input_types: bool,
}

/// One parameter declared on a method or constructor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamDecl {
    /// Parameter name.
    pub name: Name,
    /// Whether callers in Kotlin may omit an argument for this parameter.
    pub has_default: bool,
    /// Whether this parameter accepts variable-arity arguments.
    pub is_vararg: bool,
}

/// Summary of one declared member of a type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberDecl {
    /// Member name (or [`crate::CONSTRUCTOR_NAME`] for constructors).
    pub name: Name,
    /// Kind-specific member facts.
    pub kind: MemberDeclKind,
    /// Declared visibility.
    pub visibility: Visibility,
    /// Declared and synthesized modifiers.
    pub modifiers: Modifiers,
    /// Annotations on the member.
    pub annotations: Box<[crate::Annotation]>,
    /// Raw member index within the declaring type.
    pub member_index: u32,
    /// Source file and AST node id for source declarations, or `None` for bytecode.
    pub source_location: Option<SourceLocation>,
    /// For a property member: the `set` accessor's explicit visibility
    /// (`private set` / `protected set` / `internal set`), or `None` when the
    /// setter has no explicit visibility modifier. Always `None` for non-property
    /// members.
    pub setter_visibility: Option<Visibility>,
}

/// Kind-specific facts for a [`MemberDecl`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MemberDeclKind {
    /// A method or function member.
    Method {
        /// Declared parameters.
        params: Box<[ParamDecl]>,
        /// Present when the method is a Kotlin extension function.
        receiver_type_index: Option<u32>,
        /// Whether this is a Java interface `default` method.
        is_default: bool,
    },
    /// A field member.
    Field {
        /// Whether the field is a Kotlin `const` value.
        is_const: bool,
    },
    /// A Kotlin property member.
    Property {
        /// A `var`, which callers can assign, as its source or its class
        /// file's metadata says.
        is_var: bool,
        /// Getter with a body of its own.
        has_custom_getter: bool,
        /// Setter with a body of its own.
        has_custom_setter: bool,
        /// Whether the property uses `by` delegation.
        has_delegate: bool,
        /// Present when the property is a Kotlin extension property.
        receiver_type_index: Option<u32>,
    },
    /// A constructor member.
    Constructor {
        /// Declared parameters.
        params: Box<[ParamDecl]>,
    },
    /// An enum constant member.
    EnumConstant,
}

/// One resolved type argument supplied to a supertype in an extends/implements
/// clause — see [`DeclProvider::supertype_type_args`].
#[derive(Clone, Debug, PartialEq, Eq)]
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
    EnclosingTypeParam {
        /// The enclosing class that owns this type parameter.
        owner: TypeId<'db>,
        /// Zero-based index into `owner`'s type-parameter list.
        index: u16,
    },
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
        /// Extension receiver type, if any.
        receiver: Option<Arc<SupertypeTypeArg<'db>>>,
        /// Context and value parameter types, in order.
        params: Arc<[SupertypeTypeArg<'db>]>,
        /// Function return type.
        ret: Arc<SupertypeTypeArg<'db>>,
        /// Whether this is a `suspend` function type.
        suspend: bool,
    },
    /// A type a Kotlin clause writes, at any depth, which says whether it
    /// holds `null`: `String?` in `: Supplier<String?>`. One outside it is a
    /// Java clause's, whose nullness is unknown.
    Stated {
        /// Whether `null` is allowed.
        nullable: bool,
        /// The underlying type argument.
        ty: Arc<SupertypeTypeArg<'db>>,
    },
}

impl SupertypeTypeArg<'_> {
    /// The argument as a Kotlin clause writes it. A projection has no
    /// nullness of its own, only its bound does.
    pub(super) fn stated(self, nullable: bool) -> Self {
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompanionFact {
    /// The declaration has a companion object with this simple name.
    Declared(Name),
    /// The declaration is fully known and has no companion object.
    Absent,
    /// The declaration cannot say, so no absence may be concluded.
    Unknown,
}

/// The annotations that state a nullability or mutability in the types of one
/// member of a Java class file without Kotlin metadata, and in the scopes
/// around it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JavaMemberNullabilityInfo {
    /// The scopes that give the member's types a default.
    pub scopes: JavaNullabilityScopes,
    /// The annotations of the return or field type.
    pub member: Vec<vlie_stubs::JavaTypeAnnotation>,
    /// The annotations of each parameter type, empty when none has one.
    pub params: Vec<Vec<vlie_stubs::JavaTypeAnnotation>>,
    /// Whether the bytecode return or field type is a JVM primitive or `void`.
    pub return_is_primitive: bool,
    /// Per-parameter flag indicating whether the bytecode parameter is a JVM primitive.
    pub params_are_primitive: Vec<bool>,
}

/// The module, package and classes around a class-file declaration that
/// default the nullability of the types in it, and its own class.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JavaNullabilityScopes {
    /// Whether the declaration's types are non-null where nothing else is
    /// stated, as `@NullMarked` makes them. The types of the declaration
    /// carry it already, whatever the options of the reader are.
    pub null_marked: bool,
    /// The dotted names of each scope's default annotations, outermost
    /// first, without the scopes that have none.
    pub annotations: Vec<Vec<SmolStr>>,
}

/// Classification of a nominal type declaration.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DeclKind {
    /// An ordinary class.
    Class,
    /// An ordinary interface.
    Interface,
    /// An enum class.
    Enum,
    /// A Java `record` class.
    Record,
    /// An annotation interface or Kotlin `annotation class`.
    AnnotationDecl,
    /// A Kotlin `object` declaration.
    Object,
    /// A Kotlin `companion object` declaration.
    CompanionObject,
    /// A Kotlin `value` (or legacy `inline`) class.
    ValueClass,
    /// A Kotlin `fun interface`.
    FunInterface,
    /// A sentinel kind for unresolved or non-type declarations.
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
            MemberDeclKind::EnumConstant => self.allows_static(true),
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

/// Sentinel declaration for an unresolved or absent type.
#[derive(Debug, PartialEq, Eq)]
pub struct ErrorDecl {
    /// Qualified name associated with the error declaration, if any.
    pub fqn: FqName,
    /// Origin associated with the error declaration.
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
