// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The interned `Type` struct and its structural shape, `TypeKind`.

use vlie_salsa::{DeclOrigin, TypeId, WellKnownType};

use crate::flags::TypeFlags;
use crate::nullability::Nullability;
use crate::primitive::PrimitiveType;
use crate::type_arg::TypeArg;

mod capture;
mod nullability;
mod structure;
mod warning;

pub use capture::{CaptureBounds, CaptureSite};
pub use warning::{WarningEnhancement, WarningEnhancementOrigin};

/// A resolved, Salsa-interned semantic type: a [`TypeKind`] paired with a
/// [`Nullability`] and the [`TypeFlags`] its structure implies. Interning
/// gives O(1) equality and hashing, which matters because semantic queries
/// compare and store types constantly.
///
/// Intern every type through [`Type::new`], which computes the flags and
/// debug-asserts the canonical nullability that `Error`, `Unit`, and
/// `Primitive` require. Clippy rejects a call to the generated `new_raw`
/// anywhere else, because a type interned with flags that disagree with its
/// kind would answer every flag test wrongly.
// `TypeKind<'db>` carries the database lifetime, so it cannot satisfy the
// `'static` fallback Salsa accepts for ordinary field types. It derives
// `SalsaValue` instead, which verifies through the type's own fields that
// Salsa can retain it.
#[salsa::interned(debug, constructor = new_raw)]
pub struct Type<'db> {
    /// Returned by reference: `Applied`, `Function` and `Intersection` each
    /// own a boxed slice, and inference reads this field constantly. A caller
    /// that needs ownership clones it.
    #[returns(ref)]
    pub kind: TypeKind<'db>,
    #[returns(clone)]
    pub nullability: Nullability,
    /// What the type contains anywhere in its structure, which
    /// [`Type::new`] computes from `kind` (ADR-0872).
    #[returns(copy)]
    pub flags: TypeFlags,
    /// Optional warning-mode enhancement next to a flexible Java type, used by
    /// Kotlin warning-mode nullability and mutability checks while inference
    /// keeps reading `kind` and `nullability`.
    #[returns(copy)]
    pub warning_enhancement: Option<WarningEnhancement<'db>>,
}

/// A Kotlin integer constant that has no type yet.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub struct IntegerConstant {
    /// The constant's value, or `None` for the result of an operator on such
    /// constants, `1 + 1`, which is an `Int` or a `Long` alone.
    pub value: Option<i64>,
    /// Whether the constant is written with `u`, and so is one of the
    /// unsigned types.
    pub unsigned: bool,
}

/// Structural shape of a [`Type`].
///
/// `SalsaValue` marks this as safe for Salsa to retain across revisions: every
/// variant holds either an owned `'static` value or another interned handle,
/// never a `&'db` reference into storage a later revision could replace.
#[derive(Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub enum TypeKind<'db> {
    /// Poison type. Absorbs all operations after a root diagnostic, so one
    /// unresolved or malformed expression does not cascade into unrelated
    /// errors. Canonically `NotNull`.
    Error,
    /// Bottom type — Kotlin `Nothing`, the type of `throw` and non-returning
    /// `return` expressions. Unlike other kinds, both nullabilities are
    /// meaningful: `Never + Nullable` is the type of the `null` literal.
    Never,
    /// Singleton type — Kotlin `Unit`, Java `void`. Canonically `NotNull`.
    Unit,
    /// One of the eight JVM primitives. Canonically `NotNull` — primitives
    /// have no null representation.
    Primitive(PrimitiveType),
    /// A nominal type applied to type arguments, e.g. `List<String>`.
    ///
    /// `args` are `base`'s own type arguments only. `outer` is the
    /// parameterized enclosing class of a non-static member class, as in
    /// `Outer<String>.Inner<Integer>`, whose `Inner` has `args` `[Integer]`
    /// and `outer` `Outer<String>`: a member typed by `Outer`'s parameter
    /// takes its argument from `outer`. A raw inner class, `Outer.Inner`,
    /// has the erasure of its enclosing class as `outer`, `Outer` without
    /// arguments (JLS 4.8). It is `None` for a top-level, static or local
    /// class, for an inner class whose every enclosing class is non-generic,
    /// and for one built without its enclosing type, which is then not raw.
    Applied {
        base: TypeId<'db>,
        args: Box<[TypeArg<'db>]>,
        outer: Option<Type<'db>>,
    },
    /// The type of a Kotlin integer constant that has no type yet: `Int`,
    /// `Long`, `Byte` or `Short` as its context asks, and `Int` without one,
    /// or the unsigned type of the same size for a constant such as `1u`.
    ///
    /// It lives in one call's arguments and one initializer's check; a stored
    /// type never holds it. Canonically `NotNull`.
    IntegerLiteral(IntegerConstant),
    /// A Java array (`T[]`), covariant in a reference type `T`. A Java
    /// primitive array (`int[]`) is an `Array` of the primitive; the types a
    /// Kotlin file reads have the specialized class, `IntArray`, in its
    /// place.
    Array(Type<'db>),
    /// A Kotlin structural function type, e.g. `(Int) -> String` or a
    /// suspend lambda type.
    Function {
        receiver: Option<Type<'db>>,
        params: Box<[Type<'db>]>,
        ret: Type<'db>,
        suspend: bool,
    },
    /// A reference to a type parameter declared on `owner`, by declaration
    /// order index.
    TypeParam { owner: TypeId<'db>, index: u16 },
    /// An intersection of types, e.g. Java `T extends A & B`.
    ///
    /// `T` and `kotlin.Any`, in this order, are Kotlin's definitely non-null
    /// `T & Any`. It is one only for a type variable: [`Type::new`] interns
    /// it for any other type, which substitution gives, as that type made
    /// non-null, and a nullable one as `T?`.
    Intersection(Box<[Type<'db>]>),
    /// A type interval whose lower and upper bounds differ in more than
    /// top-level nullability: Kotlin's reading of a Java reference array
    /// `(Array<T!>..Array<out T!>?)`, and a nullable argument's temporary
    /// lower/equality bound `(non_null(S?)..S?)` on a platform inference
    /// variable during Kotlin constraint reduction. Ordinary declared Java
    /// platform types use [`Nullability::Unknown`] on their own `TypeKind`.
    /// Subtyping uses `lower` on the subtype side and `upper` on the
    /// supertype side.
    Flexible { lower: Type<'db>, upper: Type<'db> },
    /// An **inference variable** — a type that is not yet known but is
    /// constrained, live only for the duration of one call's own inference.
    ///
    /// This is the representation JLS §18 calls an inference variable and the
    /// Kotlin K2 engine calls a type variable. Both compilers need a type that
    /// can appear *inside* other types while still unsolved (javac's
    /// `UndetVar`, K2's `ConeTypeVariableType`), because a bound like
    /// `β <: List<α>` cannot otherwise be written down.
    ///
    /// Identity is a crate-local [`InferVarId`] rather than `vlie_hir_queries::ExprId`:
    /// `vlie-hir-queries` depends on `vlie-type-model` (for HIR type annotations), so
    /// `vlie-type-model` depending back on `vlie-hir-queries` would form a crate-graph
    /// cycle. This mirrors how `TypeParam` already avoids needing anything
    /// from `vlie-hir-queries` — callers (e.g. the inference walker, which does have
    /// an `ExprId`) mint one from whatever call-site identity they hold.
    ///
    /// `NotNull` is the variable itself, whose own nullability is unknown
    /// until it is solved. `Nullable` is `α?`, what Kotlin's `T?` is for the
    /// variable `α` of `T`: the solution of `α`, made nullable.
    ///
    /// **Must never escape a call's own resolution** into an `InferenceResult`,
    /// a Salsa-stored value, or a diagnostic message — see
    /// `project/specs/SPC-0570-constraint-inference-engine.md`
    /// invariant 2. The fixup phase maps any leftover to `Error`.
    InferVar {
        id: InferVarId,
        flavour: InferVarFlavour,
    },
    /// A captured type variable (JLS 5.1.10): the fresh variable capture
    /// conversion puts in place of the wildcard argument of `owner`'s type
    /// parameter `index`.
    ///
    /// Its upper bound is the wildcard's bound met with the parameter's
    /// declared bound, and `lower` is a `? super` wildcard's bound. A
    /// captured variable is a subtype of whatever its upper bound is a
    /// subtype of, and a supertype only of itself, of null and of its lower
    /// bound's subtypes, which is why `add(1)` on a `List<? extends Number>`
    /// finds no applicable method.
    ///
    /// An F-bounded parameter's capture is bounded in terms of itself (JLS
    /// 5.1.10: `Self<T, ?>` for `<T, S extends Self<T, S>>` captures `S` as a
    /// `CAP` below `Self<T, CAP>`). An interned type can't hold that cycle,
    /// so `upper` keeps a placeholder ([`Type::capture_self_placeholder`])
    /// where the capture itself stands, and [`Type::captured_upper`] puts
    /// the capture back. Read the bound through it, never from the field.
    ///
    /// Parameters can bound each other too: `Show<?, ?>` for `<S extends
    /// Shape<S, P>, P extends Para<S, P>>` captures `S` below `Shape<CAP_S,
    /// CAP_P>` and `P` below `Para<CAP_S, CAP_P>`. `siblings` holds the
    /// bounds of the other captures of that cycle, in parameter order, each
    /// naming the captures of the cycle by placeholder as `upper` does. So
    /// every capture of the cycle holds the same bounds, and reading one
    /// through another gives the same interned type at any depth. It is
    /// empty for a capture no other capture's bound leads back to.
    /// [`Type::capture_group`] makes the captures of one conversion.
    ///
    /// `site` is the capture conversion that minted it, so two captures of
    /// one wildcard type at two sites are two variables, as each capture is
    /// fresh in javac (`Types.capture`). Java typing alone mints one. A
    /// capture an expression's own type carries is identified by that
    /// expression and lives in its body's `InferenceResult` (ADR-0610); every
    /// other site lives only while one invocation is checked (ADR-0541).
    Captured {
        owner: TypeId<'db>,
        index: u16,
        upper: Type<'db>,
        lower: Option<Type<'db>>,
        site: CaptureSite,
        siblings: Box<[CaptureBounds<'db>]>,
    },
}

/// Crate-local identity for a [`TypeKind::InferVar`]. Opaque beyond
/// equality/hashing here; callers mint one from whatever identity they hold
/// (e.g. an HIR `ExprId`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InferVarId(pub u32);

impl InferVarId {
    /// Wraps a raw `u32` identity (e.g. derived from an HIR `ExprId`).
    pub fn new(raw: u32) -> Self {
        Self(raw)
    }
}

/// What kind of inference variable this is — the one thing the *type* layer
/// needs to know about a variable the solver owns.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum InferVarFlavour {
    /// An ordinary invocation inference variable: one per type parameter of a
    /// generic call, solved from that call's own constraints (JLS §18.1.1, K2
    /// `TypeVariableFromCallableDescriptor`).
    Invocation,
    /// A Kotlin builder-inference (PCLA) variable, which may additionally be
    /// *materialized inside a lambda body* so member calls against it can
    /// proceed, with the constraints collected there folded back into the
    /// enclosing system. K2 calls the materialized form a stub type.
    BuilderReceiver,
}

impl<'db> Type<'db> {
    /// Interns a `Type`, debug-asserting the canonical nullability that
    /// `Error`, `Unit`, and `Primitive` require. Prefer the `Type::new_*`
    /// helpers, which can't get the nullability argument wrong. Every type is
    /// interned here, because this is where its [`TypeFlags`] are computed.
    pub fn new(db: &'db dyn vlie_salsa::Db, kind: TypeKind<'db>, nullability: Nullability) -> Self {
        Self::new_with_warning(db, kind, nullability, None)
    }

    /// Interns a `Type` carrying an optional [`WarningEnhancement`].
    #[expect(
        clippy::disallowed_methods,
        reason = "constructor allowed to intern, because it computes the flags"
    )]
    pub fn new_with_warning(
        db: &'db dyn vlie_salsa::Db,
        kind: TypeKind<'db>,
        nullability: Nullability,
        warning_enhancement: Option<WarningEnhancement<'db>>,
    ) -> Self {
        if let Some(settled) = Self::settled_non_null(db, &kind, nullability) {
            return match warning_enhancement {
                Some(ew) => settled.with_warning_enhancement(db, ew.ty, ew.origin),
                None => settled,
            };
        }
        debug_assert!(
            Self::is_canonical(&kind, nullability),
            "non-canonical nullability {nullability:?} for {kind:?}"
        );
        let mut flags = Self::flags_of(db, &kind);
        if nullability == Nullability::Unknown {
            flags = flags | TypeFlags::HAS_PLATFORM_NULLABILITY;
        }
        if let Some(ew) = warning_enhancement {
            // The enhancement is no part of the type a reader of the platform
            // nullability asks about.
            let enhanced = ew.ty.flags(db).without(TypeFlags::HAS_PLATFORM_NULLABILITY);
            flags = flags | TypeFlags::HAS_ENHANCED_FOR_WARNING | enhanced;
        }
        // Counts *entries*, not the argument slice: `TypeKind::Applied`'s
        // `Box<[TypeArg]>` is built by the caller and moved in, so the
        // allocation that matters happens before this frame. The entry count is
        // the number wanted — how many types a run constructs.
        vlie_salsa::alloc_stats::measure_allocs(vlie_salsa::alloc_stats::Phase::TypeIntern, || {
            Self::new_raw(db, kind, nullability, flags, warning_enhancement)
        })
    }

    /// What Kotlin's `T & Any` is interned as where that isn't the
    /// intersection itself: `T?` for a nullable one, and `T` with
    /// `nullability` for a `T` that is no type variable.
    fn settled_non_null(
        db: &'db dyn vlie_salsa::Db,
        kind: &TypeKind<'db>,
        nullability: Nullability,
    ) -> Option<Self> {
        let TypeKind::Intersection(parts) = kind else {
            return None;
        };
        let [part, any] = &**parts else {
            return None;
        };
        let is_variable = matches!(
            part.kind(db),
            TypeKind::TypeParam { .. } | TypeKind::InferVar { .. } | TypeKind::Captured { .. }
        );
        (any.is_bare(db, WellKnownType::KotlinAny)
            && (!is_variable || nullability == Nullability::Nullable))
            .then(|| part.with_top_nullability(db, nullability))
    }

    /// The flags of a type of shape `kind`: its own, joined with each direct
    /// child's, which were computed when the child was interned.
    fn flags_of(db: &'db dyn vlie_salsa::Db, kind: &TypeKind<'db>) -> TypeFlags {
        let own = match kind {
            TypeKind::Unit | TypeKind::Primitive(_) | TypeKind::Array(_) => {
                TypeFlags::HAS_JAVA_TYPE
            }
            TypeKind::Error => TypeFlags::HAS_ERROR,
            TypeKind::TypeParam { .. } => TypeFlags::HAS_TYPE_PARAM,
            TypeKind::InferVar { .. } => TypeFlags::HAS_INFER_VAR,
            TypeKind::Applied { base, .. } => {
                let mut own = TypeFlags::NONE;
                if matches!(base.origin_ref(db), DeclOrigin::Error)
                    && !is_kotlin_value_class(db, *base)
                {
                    own = own | TypeFlags::HAS_ERROR;
                }
                if is_in_java_lang(&base.fqn_ref(db).package) {
                    own = own | TypeFlags::HAS_JAVA_TYPE;
                }
                own
            }
            TypeKind::Captured { site, .. } => match site {
                CaptureSite::Expression(_) => TypeFlags::NONE,
                CaptureSite::Receiver
                | CaptureSite::ExtensionReceiver(_)
                | CaptureSite::Argument(_)
                | CaptureSite::MethodReference(_)
                | CaptureSite::JoinedArgument(_)
                | CaptureSite::Resolution(_) => TypeFlags::HAS_TRANSIENT_CAPTURE,
            },
            TypeKind::Never
            | TypeKind::IntegerLiteral(_)
            | TypeKind::Function { .. }
            | TypeKind::Intersection(_)
            | TypeKind::Flexible { .. } => TypeFlags::NONE,
        };
        let mut flags = own;
        kind.for_each_part(|part| flags = flags | part.flags(db));
        flags
    }

    /// Whether this type is or contains an inference variable.
    pub fn has_infer_var(self, db: &'db dyn vlie_salsa::Db) -> bool {
        self.flags(db).intersects(TypeFlags::HAS_INFER_VAR)
    }

    /// Whether this type is or contains `Error`, or a class type whose class
    /// didn't resolve.
    pub fn has_error(self, db: &'db dyn vlie_salsa::Db) -> bool {
        self.flags(db).intersects(TypeFlags::HAS_ERROR)
    }

    /// Whether this type is or contains a type parameter.
    pub fn has_type_param(self, db: &'db dyn vlie_salsa::Db) -> bool {
        self.flags(db).intersects(TypeFlags::HAS_TYPE_PARAM)
    }

    /// Whether this type is or contains one Kotlin may read as a class of its
    /// own: a primitive, `void`, an array or a class of `java.lang`.
    pub fn has_java_type(self, db: &'db dyn vlie_salsa::Db) -> bool {
        self.flags(db).intersects(TypeFlags::HAS_JAVA_TYPE)
    }

    /// Whether this type is or contains a capture one invocation made, of its
    /// receiver, an argument or a resolution, which outlives it nowhere
    /// (ADR-0541); an expression's own capture isn't one (ADR-0610).
    pub fn has_transient_capture(self, db: &'db dyn vlie_salsa::Db) -> bool {
        self.flags(db).intersects(TypeFlags::HAS_TRANSIENT_CAPTURE)
    }

    /// Whether this type holds solver state of one call, an inference
    /// variable or a transient capture, which no `InferenceResult` may hold
    /// (REQ-2401).
    pub fn has_solver_state(self, db: &'db dyn vlie_salsa::Db) -> bool {
        self.flags(db).intersects(TypeFlags::SOLVER_STATE)
    }

    /// Whether this type is the class `known` with no type arguments, at any
    /// nullability: `Object` but not `List<String>` for `JavaLangObject`.
    pub fn is_bare(self, db: &'db dyn vlie_salsa::Db, known: vlie_salsa::WellKnownType) -> bool {
        matches!(
            self.kind(db),
            TypeKind::Applied { base, args, .. } if args.is_empty() && base.is(db, known)
        )
    }

    /// Whether this is Kotlin's non-null bottom type `Nothing`: `Never`, as a
    /// `throw` has it, or the class `kotlin.Nothing` a declaration names,
    /// `TODO()`'s return type. An expression of it never completes.
    pub fn is_nothing(self, db: &'db dyn vlie_salsa::Db) -> bool {
        self.nullability(db) == Nullability::NotNull
            && (matches!(self.kind(db), TypeKind::Never)
                || self.is_bare(db, vlie_salsa::WellKnownType::KotlinNothing))
    }

    /// Whether this is Kotlin's `Nothing?`, whose only value is `null`.
    pub fn is_nullable_nothing(self, db: &'db dyn vlie_salsa::Db) -> bool {
        self.nullability(db) == Nullability::Nullable
            && (matches!(self.kind(db), TypeKind::Never)
                || self.is_bare(db, vlie_salsa::WellKnownType::KotlinNothing))
    }

    fn is_canonical(kind: &TypeKind<'db>, nullability: Nullability) -> bool {
        match kind {
            TypeKind::Error
            | TypeKind::Unit
            | TypeKind::Primitive(_)
            | TypeKind::IntegerLiteral(_) => nullability == Nullability::NotNull,
            _ => true,
        }
    }

    /// The poison type. Canonically `NotNull`.
    pub fn new_error(db: &'db dyn vlie_salsa::Db) -> Self {
        Type::new(db, TypeKind::Error, Nullability::NotNull)
    }

    /// The bottom type with the given nullability. Use [`Type::null_type`]
    /// for the type of the `null` literal.
    pub fn new_never(db: &'db dyn vlie_salsa::Db, nullability: Nullability) -> Self {
        Type::new(db, TypeKind::Never, nullability)
    }

    /// The type of the `null` literal: `Never` with `Nullable`.
    pub fn null_type(db: &'db dyn vlie_salsa::Db) -> Self {
        Self::new_never(db, Nullability::Nullable)
    }

    /// The type of Java's `null` literal: `Never` with the platform
    /// nullability. Java's null type is a subtype of every reference type,
    /// whatever nullness a type spells (JLS 4.1, 4.10.2), unlike Kotlin's
    /// `Nothing?`, which no not-null type takes.
    pub fn java_null_type(db: &'db dyn vlie_salsa::Db) -> Self {
        Self::new_never(db, Nullability::Unknown)
    }

    /// The singleton `Unit`/`void` type. Canonically `NotNull`.
    pub fn new_unit(db: &'db dyn vlie_salsa::Db) -> Self {
        Type::new(db, TypeKind::Unit, Nullability::NotNull)
    }

    /// A JVM primitive type. Canonically `NotNull`.
    pub fn new_primitive(db: &'db dyn vlie_salsa::Db, primitive: PrimitiveType) -> Self {
        Type::new(db, TypeKind::Primitive(primitive), Nullability::NotNull)
    }
}

/// Whether `package` is `java.lang` or a package below it, and not one whose
/// name only starts alike.
fn is_in_java_lang(package: &str) -> bool {
    package
        .strip_prefix("java.lang")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// Whether `class` is `kotlin.Unit` or a class Kotlin gives a number, a
/// character or a Boolean. The language defines what they are, so a literal
/// has a known type in a compilation without the standard library too.
fn is_kotlin_value_class(db: &dyn vlie_salsa::Db, class: TypeId<'_>) -> bool {
    let fqn = class.fqn_ref(db);
    match &fqn.class_path[..] {
        [name] if fqn.package.as_str() == "kotlin" => {
            name == "Unit" || crate::PrimitiveType::from_kotlin_name(name).is_some()
        }
        _ => false,
    }
}
