// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The interned `Type` struct and its structural shape, `TypeKind`.

use std::ops::BitOr;

use vlie_salsa::{DeclOrigin, TypeId, WellKnownType};

use crate::flags::TypeFlags;
use crate::infer_ty::InferTy;
use crate::nullability::Nullability;
use crate::primitive::PrimitiveType;
use crate::type_arg::TypeArg;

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
// `'static` fallback Salsa accepts for ordinary field types. It instead derives
// `SalsaValue` (see [`TypeKind`]), which is the checked replacement for the
// `unsafe(non_update_types)` opt-out this used to need under Salsa's old
// `Update` assertion: the derive verifies the requirement structurally through
// the type's own fields rather than asserting it by hand.
/// Why a flexible Java [`Type`] carries a stricter warning-mode enhancement.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub enum WarningEnhancementOrigin {
    /// From a Java nullability or mutability annotation evaluated in `warn` mode.
    JavaAnnotation,
    /// From an explicit nullable type argument to a Java generic made flexible
    /// synthetically (`NULLABILITY_MISMATCH_BASED_ON_EXPLICIT_TYPE_ARGUMENTS_FOR_JAVA`).
    ExplicitTypeArgument,
}

/// The stricter type checked for warning-mode diagnostics while inference
/// continues to use the outer flexible Java [`Type`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub struct WarningEnhancement<'db> {
    /// The enhanced type compared when checking for warning-mode mismatches.
    pub ty: Type<'db>,
    /// What produced this warning-mode enhancement.
    pub origin: WarningEnhancementOrigin,
}

#[salsa::interned(debug, constructor = new_raw)]
pub struct Type<'db> {
    /// Salsa 0.28 returns fields by reference by default, and this field is the
    /// reason to take that default rather than opt out of it: `TypeKind` is
    /// read 17.1 million times on a single vavr run, and `Applied`,
    /// `Function`, and `Intersection` each own a boxed slice, so cloning on
    /// every read allocated 2.8 million times. Callers that genuinely need
    /// ownership clone explicitly, which puts the cost at the site that pays
    /// it.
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
    /// non-null.
    Intersection(Box<[Type<'db>]>),
    /// A Java type with mismatched nullability annotations on its bounds —
    /// rare. Subtyping treats `lower` as the subtype side and `upper` as the
    /// supertype side.
    Flexible { lower: Type<'db>, upper: Type<'db> },
    /// A type alias reference. Transparent for subtyping — checkers should
    /// unwrap to `expansion` — but preserved as `Alias` for display so error
    /// messages show the name the user wrote. A Kotlin type reference is
    /// expanded before it becomes a type, so inference makes none.
    Alias {
        alias_id: TypeId<'db>,
        expansion: Type<'db>,
    },
    /// An **inference variable** — a type that is not yet known but is
    /// constrained, live only for the duration of one call's own inference.
    ///
    /// This is the representation JLS §18 calls an inference variable and the
    /// Kotlin K2 engine calls a type variable. Both compilers need a type that
    /// can appear *inside* other types while still unsolved (javac's
    /// `UndetVar`, K2's `ConeTypeVariableType`), because a bound like
    /// `β <: List<α>` cannot otherwise be written down.
    ///
    /// Identity is a crate-local [`InferVarId`] rather than `vlie_hir::ExprId`:
    /// `vlie-hir` depends on `vlie-types` (for HIR type annotations), so
    /// `vlie-types` depending back on `vlie-hir` would form a crate-graph
    /// cycle. This mirrors how `TypeParam` already avoids needing anything
    /// from `vlie-hir` — callers (e.g. the inference walker, which does have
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
    /// so `upper` keeps `TypeParam { owner, index }` where the capture
    /// itself stands, and [`Type::captured_upper`] puts the capture back.
    /// Read the bound through it, never from the field.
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
    },
}

/// The capture conversion that minted a [`TypeKind::Captured`]: an
/// expression of a body (ADR-0610), or a conversion within the one
/// invocation whose checking it lives in (ADR-0541).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CaptureSite {
    /// The capture of the type of the expression whose index in its body's
    /// expression arena this is: a variable read, an invocation's result, a
    /// cast's or an assignment's value, or the receiver of a member access
    /// (JLS 6.5.6.1, 15.11.1, 15.12.3). The index is positional, so a body
    /// typed twice mints the same capture, and two expressions' captures
    /// differ.
    Expression(u32),
    /// The capture of the invocation's receiver, which every parameter type
    /// the receiver substitutes shares (JLS 15.12.2.2).
    Receiver,
    /// The capture of the argument at this index (JLS 15.12.2.2, 18.5.1).
    Argument(u16),
    /// The capture of the return type of the method reference that is the
    /// argument at this index, where the language level captures none: below
    /// Java 26 javac bounds a function type's result by the return type as
    /// declared, and capture happens within subtyping. The type holding this
    /// capture is a wildcard-parameterized one to JLS 18.5.2.1.
    MethodReference(u16),
    /// The capture of an argument belonging to a joined nested invocation,
    /// allocated sequentially within the joint inference session so distinct
    /// joined calls with identical projected argument types never alias.
    JoinedArgument(u32),
    /// The fresh capture an inference variable of a capture bound resolves
    /// to (JLS 18.4).
    Resolution(InferVarId),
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
    ///
    /// This is what `TypeKind::Postponed` used to be, before Java needed the
    /// same concept.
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
        if warning_enhancement.is_none()
            && let Some(non_null) = Self::settled_non_null(db, &kind)
        {
            return non_null;
        }
        debug_assert!(
            Self::is_canonical(&kind, nullability),
            "non-canonical nullability {nullability:?} for {kind:?}"
        );
        let mut flags = Self::flags_of(db, &kind);
        if let Some(ew) = warning_enhancement {
            flags = flags | TypeFlags::HAS_ENHANCED_FOR_WARNING | ew.ty.flags(db);
        }
        // Counts *entries*, not the argument slice: `TypeKind::Applied`'s
        // `Box<[TypeArg]>` is built by the caller and moved in, so the
        // allocation that matters happens before this frame. The entry count is
        // the number wanted — how many types a run constructs.
        vlie_salsa::alloc_stats::measure_allocs(vlie_salsa::alloc_stats::Phase::TypeIntern, || {
            Self::new_raw(db, kind, nullability, flags, warning_enhancement)
        })
    }

    /// Returns this type with `warning_enhancement` attached (keeping its
    /// flexible `kind` and `nullability`). If `enhanced` is identical to
    /// `self` with no enhancement, returns `self` unchanged.
    pub fn with_warning_enhancement(
        self,
        db: &'db dyn vlie_salsa::Db,
        enhanced: Type<'db>,
        origin: WarningEnhancementOrigin,
    ) -> Self {
        let base = self.without_warning_enhancement(db);
        if enhanced == base {
            return self;
        }
        Self::new_with_warning(
            db,
            self.kind(db).clone(),
            self.nullability(db),
            Some(WarningEnhancement {
                ty: enhanced,
                origin,
            }),
        )
    }

    /// Returns this type with its top-level warning enhancement stripped.
    pub fn without_warning_enhancement(self, db: &'db dyn vlie_salsa::Db) -> Self {
        if self.warning_enhancement(db).is_none() {
            return self;
        }
        Self::new(db, self.kind(db).clone(), self.nullability(db))
    }

    /// Whether this type or any descendant carries a [`WarningEnhancement`].
    pub fn has_enhanced_for_warning(self, db: &'db dyn vlie_salsa::Db) -> bool {
        self.flags(db)
            .intersects(TypeFlags::HAS_ENHANCED_FOR_WARNING)
    }

    /// Recursively substitutes every [`WarningEnhancement`] in this type with
    /// its enhanced counterpart, returning `self` in O(1) when no enhancement
    /// is present anywhere in the type.
    pub fn enhanced_for_warning(self, db: &'db dyn vlie_salsa::Db) -> Self {
        self.enhanced_for_warning_impl(db, None)
    }

    /// Recursively substitutes only [`WarningEnhancement`] entries whose origin
    /// equals `origin`, leaving enhancements of other origins unapplied so
    /// callers can attribute a mismatch to the specific enhancement that caused
    /// it.
    pub fn enhanced_for_warning_with_origin(
        self,
        db: &'db dyn vlie_salsa::Db,
        origin: WarningEnhancementOrigin,
    ) -> Self {
        self.enhanced_for_warning_impl(db, Some(origin))
    }

    fn enhanced_for_warning_impl(
        self,
        db: &'db dyn vlie_salsa::Db,
        only_origin: Option<WarningEnhancementOrigin>,
    ) -> Self {
        if !self.has_enhanced_for_warning(db) {
            return self;
        }
        if let Some(ew) = self.warning_enhancement(db)
            && only_origin.is_none_or(|wanted| ew.origin == wanted)
        {
            return ew.ty.enhanced_for_warning_impl(db, only_origin);
        }
        let recur = |t: Type<'db>| t.enhanced_for_warning_impl(db, only_origin);
        let kind = match self.kind(db) {
            TypeKind::Applied { base, args, outer } => TypeKind::Applied {
                base: *base,
                args: args
                    .iter()
                    .map(|a| match a {
                        TypeArg::Invariant(t) => TypeArg::Invariant(recur(*t)),
                        TypeArg::Covariant(t) => TypeArg::Covariant(recur(*t)),
                        TypeArg::Contravariant(t) => TypeArg::Contravariant(recur(*t)),
                        TypeArg::Star => TypeArg::Star,
                    })
                    .collect(),
                outer: outer.map(recur),
            },
            TypeKind::Array(elem) => TypeKind::Array(recur(*elem)),
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend,
            } => TypeKind::Function {
                receiver: receiver.map(recur),
                params: params.iter().map(|p| recur(*p)).collect(),
                ret: recur(*ret),
                suspend: *suspend,
            },
            TypeKind::Intersection(parts) => {
                TypeKind::Intersection(parts.iter().map(|p| recur(*p)).collect())
            }
            TypeKind::Flexible { lower, upper } => TypeKind::Flexible {
                lower: recur(*lower),
                upper: recur(*upper),
            },
            TypeKind::Alias {
                alias_id,
                expansion,
            } => TypeKind::Alias {
                alias_id: *alias_id,
                expansion: recur(*expansion),
            },
            TypeKind::Captured {
                owner,
                index,
                upper,
                lower,
                site,
            } => TypeKind::Captured {
                owner: *owner,
                index: *index,
                upper: recur(*upper),
                lower: lower.map(recur),
                site: *site,
            },
            _ => return self.without_warning_enhancement(db),
        };
        Type::new(db, kind, self.nullability(db))
    }

    /// Whether this type or any descendant carries a warning enhancement whose
    /// origin is [`WarningEnhancementOrigin::ExplicitTypeArgument`].
    pub fn has_explicit_type_arg_warning_enhancement(self, db: &'db dyn vlie_salsa::Db) -> bool {
        if !self.has_enhanced_for_warning(db) {
            return false;
        }
        if let Some(ew) = self.warning_enhancement(db) {
            return ew.origin == WarningEnhancementOrigin::ExplicitTypeArgument
                || ew.ty.has_explicit_type_arg_warning_enhancement(db);
        }
        let recur = |t: Type<'db>| t.has_explicit_type_arg_warning_enhancement(db);
        match self.kind(db) {
            TypeKind::Applied { args, outer, .. } => {
                args.iter().filter_map(TypeArg::inner).any(recur) || outer.is_some_and(recur)
            }
            TypeKind::Array(elem) => recur(*elem),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => receiver.is_some_and(recur) || params.iter().copied().any(recur) || recur(*ret),
            TypeKind::Intersection(parts) => parts.iter().copied().any(recur),
            TypeKind::Flexible { lower, upper } => recur(*lower) || recur(*upper),
            TypeKind::Alias { expansion, .. } => recur(*expansion),
            TypeKind::Captured { upper, lower, .. } => recur(*upper) || lower.is_some_and(recur),
            _ => false,
        }
    }

    /// The type `kind` is where it is Kotlin's `T & Any` with a `T` that is no
    /// longer a type variable: `T` made non-null.
    fn settled_non_null(db: &'db dyn vlie_salsa::Db, kind: &TypeKind<'db>) -> Option<Self> {
        let TypeKind::Intersection(parts) = kind else {
            return None;
        };
        let [part, any] = &**parts else {
            return None;
        };
        let settled = any.is_bare(db, WellKnownType::KotlinAny)
            && !matches!(
                part.kind(db),
                TypeKind::TypeParam { .. } | TypeKind::InferVar { .. } | TypeKind::Captured { .. }
            );
        settled.then(|| Self::new(db, part.kind(db).clone(), Nullability::NotNull))
    }

    /// The flags of a type of shape `kind`: its own, joined with each direct
    /// child's, which were computed when the child was interned.
    fn flags_of(db: &'db dyn vlie_salsa::Db, kind: &TypeKind<'db>) -> TypeFlags {
        let of = |ty: &Type<'db>| ty.flags(db);
        let all = |tys: &[Type<'db>]| tys.iter().map(of).fold(TypeFlags::NONE, BitOr::bitor);
        match kind {
            TypeKind::Never | TypeKind::IntegerLiteral(_) => TypeFlags::NONE,
            TypeKind::Unit | TypeKind::Primitive(_) => TypeFlags::HAS_JAVA_TYPE,
            TypeKind::Error => TypeFlags::HAS_ERROR,
            TypeKind::TypeParam { .. } => TypeFlags::HAS_TYPE_PARAM,
            TypeKind::InferVar { .. } => TypeFlags::HAS_INFER_VAR,
            TypeKind::Applied { base, args, outer } => {
                let unresolved = matches!(base.origin_ref(db), DeclOrigin::Error)
                    && !is_kotlin_value_class(db, *base);
                let mut own = TypeFlags::NONE;
                if unresolved {
                    own = own | TypeFlags::HAS_ERROR;
                }
                if base.fqn_ref(db).package.starts_with("java.lang") {
                    own = own | TypeFlags::HAS_JAVA_TYPE;
                }
                args.iter()
                    .filter_map(TypeArg::inner)
                    .map(|t| of(&t))
                    .fold(own, BitOr::bitor)
                    | outer.as_ref().map_or(TypeFlags::NONE, of)
            }
            TypeKind::Array(elem) => TypeFlags::HAS_JAVA_TYPE | of(elem),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => receiver.as_ref().map_or(TypeFlags::NONE, of) | all(params) | of(ret),
            TypeKind::Intersection(parts) => all(parts),
            TypeKind::Flexible { lower, upper } => of(lower) | of(upper),
            TypeKind::Alias { expansion, .. } => of(expansion),
            TypeKind::Captured {
                upper, lower, site, ..
            } => {
                let own = match site {
                    CaptureSite::Expression(_) => TypeFlags::NONE,
                    CaptureSite::Receiver
                    | CaptureSite::Argument(_)
                    | CaptureSite::MethodReference(_)
                    | CaptureSite::JoinedArgument(_)
                    | CaptureSite::Resolution(_) => TypeFlags::HAS_TRANSIENT_CAPTURE,
                };
                own | of(upper) | lower.as_ref().map_or(TypeFlags::NONE, of)
            }
        }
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

    /// Resolves this type for use during inference, where it stands in for
    /// an already-resolved [`InferTy::Resolved`].
    pub fn into_infer_ty(self) -> InferTy<'db> {
        InferTy::Resolved(self)
    }

    /// This type with its nullness removed at every level: the top, and
    /// recursively every type argument, wildcard bound, array element,
    /// intersection component and function signature position takes the
    /// unannotated state, [`Nullability::Unknown`]. The null type and the
    /// kinds whose nullability is canonical, such as a primitive, keep their
    /// own, so `null` still converts to no primitive.
    ///
    /// Java annotations do not participate in subtyping (JLS §4.10), so two
    /// types that differ only in where a `@NonNull`/`@Nullable` was written
    /// describe the same JVM type; a comparison that must be decided on shape
    /// alone strips both sides first. Kotlin nullability is part of its type
    /// system, so only a caller that has established a platform (`Unknown`)
    /// side should reach for this.
    pub fn with_nullability_stripped(self, db: &'db dyn vlie_salsa::Db) -> Self {
        self.with_nullability_everywhere(db, Nullability::Unknown)
    }

    /// This type with the platform nullability, [`Nullability::Unknown`], at
    /// every level, as a Java type has: Java's type system has no nullness
    /// (JLS 4.1), so a type Java inference builds, from a boxed literal for
    /// example, must accept `null` wherever its declared counterpart does.
    /// The null type and `Error` keep their own nullability.
    pub fn with_platform_nullability(self, db: &'db dyn vlie_salsa::Db) -> Self {
        self.with_nullability_everywhere(db, Nullability::Unknown)
    }

    /// This type with `null` added, `T?`. A kind with one canonical
    /// nullability, such as `Error`, stays as it is.
    pub fn or_null(self, db: &'db dyn vlie_salsa::Db) -> Self {
        self.with_top_nullability(db, Nullability::Nullable)
    }

    /// This type with `nullability` at its top level, its arguments as they
    /// are. A kind that can't have that nullability, such as `Error` or a
    /// primitive, stays as it is. An inference variable takes any, `α!`
    /// included.
    ///
    /// An attached [`WarningEnhancement`] is transformed to the same top-level
    /// nullability so independent mutability or nested enhancements survive
    /// `!!`, `?.`, and smart casts, while a pure-nullability enhancement that
    /// now matches the base type is dropped cleanly.
    pub fn with_top_nullability(
        self,
        db: &'db dyn vlie_salsa::Db,
        nullability: Nullability,
    ) -> Self {
        let kind = self.kind(db);
        if !Self::is_canonical(kind, nullability) {
            return self;
        }
        let base = Type::new(db, kind.clone(), nullability);
        match self.warning_enhancement(db) {
            Some(ew) => {
                let enhanced = ew.ty.with_top_nullability(db, nullability);
                if enhanced == base {
                    base
                } else {
                    base.with_warning_enhancement(db, enhanced, ew.origin)
                }
            }
            None => base,
        }
    }

    /// This type, or for a capture the upper bound of the capture, repeated
    /// while that bound is a capture itself (javac's `Types.cvarUpperBound`):
    /// the type whose members and class a value of a capture has (JLS 4.9).
    pub fn capture_upper_bound(self, db: &'db dyn vlie_salsa::Db) -> Self {
        let mut ty = self;
        while let Some(upper) = ty.captured_upper(db) {
            ty = upper;
        }
        ty
    }

    /// The upper bound of a captured variable, the capture itself in place of
    /// the parameter it stands for wherever its declared bound names that
    /// parameter (see [`TypeKind::Captured`]). `None` for any other type.
    pub fn captured_upper(self, db: &'db dyn vlie_salsa::Db) -> Option<Self> {
        let TypeKind::Captured {
            owner,
            index,
            upper,
            ..
        } = self.kind(db)
        else {
            return None;
        };
        Some(replace_type_param(
            db,
            *upper,
            *owner,
            *index | CAPTURE_SELF,
            self,
        ))
    }

    /// The placeholder a capture's `upper` holds where the capture of
    /// `owner`'s `index`-th parameter stands for itself (see
    /// [`TypeKind::Captured`]): a type variable of `owner` at an index no
    /// declaration has, so a bound naming `owner`'s real `index`-th
    /// variable, as `M<? extends K>` written inside `M<K>` itself does,
    /// keeps naming it instead of becoming the capture.
    pub fn capture_self_placeholder(
        db: &'db dyn vlie_salsa::Db,
        owner: vlie_salsa::TypeId<'db>,
        index: u16,
    ) -> Self {
        Type::new(
            db,
            TypeKind::TypeParam {
                owner,
                index: index | CAPTURE_SELF,
            },
            Nullability::NotNull,
        )
    }

    /// Whether this type is the placeholder
    /// [`Type::capture_self_placeholder`] makes for a capture of one of
    /// `owner`'s parameters, of any index.
    pub fn is_capture_placeholder_of(
        self,
        db: &'db dyn vlie_salsa::Db,
        owner: vlie_salsa::TypeId<'db>,
    ) -> bool {
        matches!(
            self.kind(db),
            TypeKind::TypeParam { owner: o, index } if *o == owner && index & CAPTURE_SELF != 0
        )
    }

    /// Decodes a [`TypeKind::TypeParam`] index tagged by
    /// [`Type::capture_self_placeholder`], returning the underlying type
    /// parameter index with the placeholder bit cleared. Returns `None` for an
    /// ordinary type parameter index.
    pub fn decode_capture_placeholder(index: u16) -> Option<u16> {
        (index & CAPTURE_SELF != 0).then_some(index & !CAPTURE_SELF)
    }

    /// This type with each placeholder [`Type::capture_self_placeholder`]
    /// makes for `owner`'s `i`-th parameter replaced by `with(i)`, where
    /// that gives a type, at any depth. The bounds of a capture of another
    /// class are walked too; a capture of `owner`'s own keeps its bounds,
    /// whose placeholder stands for that capture itself. The type itself,
    /// not a rebuilt copy, when no such placeholder occurs in it.
    pub fn replace_capture_placeholders(
        self,
        db: &'db dyn vlie_salsa::Db,
        owner: vlie_salsa::TypeId<'db>,
        with: &dyn Fn(u16) -> Option<Type<'db>>,
    ) -> Self {
        let replaced = |o: vlie_salsa::TypeId<'db>, i: u16| {
            o == owner && i & CAPTURE_SELF != 0 && with(i & !CAPTURE_SELF).is_some()
        };
        if !self.mentions_type_param_where(db, &replaced) {
            return self;
        }
        self.replace_placeholders_below(db, owner, with, &replaced)
    }

    /// [`Type::replace_capture_placeholders`] past its one search for a
    /// placeholder: each level tests the flags alone, so a part with no type
    /// parameter is kept as it is, and one with another class's rebuilds to
    /// the same interned type.
    fn replace_placeholders_below(
        self,
        db: &'db dyn vlie_salsa::Db,
        owner: vlie_salsa::TypeId<'db>,
        with: &dyn Fn(u16) -> Option<Type<'db>>,
        replaced: &dyn Fn(vlie_salsa::TypeId<'db>, u16) -> bool,
    ) -> Self {
        if !self.has_type_param(db) {
            return self;
        }
        let recur = |t: Type<'db>| t.replace_placeholders_below(db, owner, with, replaced);
        let kind = match self.kind(db) {
            TypeKind::TypeParam { owner: o, index } if replaced(*o, *index) => {
                return with(index & !CAPTURE_SELF).unwrap_or(self);
            }
            TypeKind::Applied { base, args, outer } => TypeKind::Applied {
                base: *base,
                args: args
                    .iter()
                    .map(|a| match a {
                        TypeArg::Invariant(t) => TypeArg::Invariant(recur(*t)),
                        TypeArg::Covariant(t) => TypeArg::Covariant(recur(*t)),
                        TypeArg::Contravariant(t) => TypeArg::Contravariant(recur(*t)),
                        TypeArg::Star => TypeArg::Star,
                    })
                    .collect(),
                outer: outer.map(recur),
            },
            TypeKind::Array(e) => TypeKind::Array(recur(*e)),
            TypeKind::Intersection(parts) => {
                TypeKind::Intersection(parts.iter().map(|p| recur(*p)).collect())
            }
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend,
            } => TypeKind::Function {
                receiver: receiver.map(recur),
                params: params.iter().map(|p| recur(*p)).collect(),
                ret: recur(*ret),
                suspend: *suspend,
            },
            TypeKind::Flexible { lower, upper } => TypeKind::Flexible {
                lower: recur(*lower),
                upper: recur(*upper),
            },
            TypeKind::Alias {
                alias_id,
                expansion,
            } => TypeKind::Alias {
                alias_id: *alias_id,
                expansion: recur(*expansion),
            },
            TypeKind::Captured {
                owner: o,
                index,
                upper,
                lower,
                site,
            } if *o != owner => TypeKind::Captured {
                owner: *o,
                index: *index,
                upper: recur(*upper),
                lower: lower.map(recur),
                site: *site,
            },
            _ => return self,
        };
        Type::new(db, kind, self.nullability(db))
    }

    /// Whether this type is, or contains anywhere in its structure, a type
    /// parameter `TypeParam { owner, index }` for which `wanted(owner,
    /// index)` holds. A capture's bounds count as part of its structure.
    pub fn mentions_type_param_where(
        self,
        db: &'db dyn vlie_salsa::Db,
        wanted: &dyn Fn(vlie_salsa::TypeId<'db>, u16) -> bool,
    ) -> bool {
        if !self.has_type_param(db) {
            return false;
        }
        let recur = |t: &Type<'db>| t.mentions_type_param_where(db, wanted);
        if self.warning_enhancement(db).is_some_and(|ew| recur(&ew.ty)) {
            return true;
        }
        match self.kind(db) {
            TypeKind::TypeParam { owner, index } => wanted(*owner, *index),
            TypeKind::Applied { args, outer, .. } => {
                args.iter().filter_map(TypeArg::inner).any(|t| recur(&t))
                    || outer.as_ref().is_some_and(recur)
            }
            TypeKind::Array(elem) => recur(elem),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => receiver.as_ref().is_some_and(recur) || params.iter().any(recur) || recur(ret),
            TypeKind::Intersection(parts) => parts.iter().any(recur),
            TypeKind::Flexible { lower, upper } => recur(lower) || recur(upper),
            TypeKind::Alias { expansion, .. } => recur(expansion),
            TypeKind::Captured { upper, lower, .. } => {
                recur(upper) || lower.as_ref().is_some_and(recur)
            }
            TypeKind::Never
            | TypeKind::IntegerLiteral(_)
            | TypeKind::Unit
            | TypeKind::Primitive(_)
            | TypeKind::Error
            | TypeKind::InferVar { .. } => false,
        }
    }

    /// Whether this type mentions a type parameter `owner` declares, as
    /// [`Type::mentions_type_param_where`] reads it.
    pub fn mentions_type_param_of(
        self,
        db: &'db dyn vlie_salsa::Db,
        owner: vlie_salsa::TypeId<'db>,
    ) -> bool {
        self.mentions_type_param_where(db, &|o, _| o == owner)
    }

    /// Whether this type mentions `owner`'s `index`-th type parameter, as
    /// [`Type::mentions_type_param_where`] reads it.
    pub fn mentions_type_param(
        self,
        db: &'db dyn vlie_salsa::Db,
        owner: vlie_salsa::TypeId<'db>,
        index: u16,
    ) -> bool {
        self.mentions_type_param_where(db, &|o, i| o == owner && i == index)
    }

    fn with_nullability_everywhere(
        self,
        db: &'db dyn vlie_salsa::Db,
        nullability: Nullability,
    ) -> Self {
        let deep = |t: Type<'db>| t.with_nullability_everywhere(db, nullability);
        let kind = match self.kind(db) {
            TypeKind::Applied { base, args, outer } => TypeKind::Applied {
                base: *base,
                outer: outer.map(deep),
                args: args
                    .iter()
                    .map(|a| match a {
                        TypeArg::Invariant(t) => TypeArg::Invariant(deep(*t)),
                        TypeArg::Covariant(t) => TypeArg::Covariant(deep(*t)),
                        TypeArg::Contravariant(t) => TypeArg::Contravariant(deep(*t)),
                        TypeArg::Star => TypeArg::Star,
                    })
                    .collect(),
            },
            TypeKind::Array(elem) => TypeKind::Array(deep(*elem)),
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend,
            } => TypeKind::Function {
                receiver: receiver.map(deep),
                params: params.iter().map(|p| deep(*p)).collect(),
                ret: deep(*ret),
                suspend: *suspend,
            },
            TypeKind::Captured {
                owner,
                index,
                upper,
                lower,
                site,
            } => TypeKind::Captured {
                owner: *owner,
                index: *index,
                upper: deep(*upper),
                lower: lower.map(deep),
                site: *site,
            },
            TypeKind::Intersection(parts) => {
                TypeKind::Intersection(parts.iter().map(|p| deep(*p)).collect())
            }
            TypeKind::Flexible { lower, upper } => TypeKind::Flexible {
                lower: deep(*lower),
                upper: deep(*upper),
            },
            TypeKind::Alias {
                alias_id,
                expansion,
            } => TypeKind::Alias {
                alias_id: *alias_id,
                expansion: deep(*expansion),
            },
            kind @ (TypeKind::Error
            | TypeKind::Never
            | TypeKind::Unit
            | TypeKind::Primitive(_)
            | TypeKind::IntegerLiteral(_)
            | TypeKind::TypeParam { .. }
            | TypeKind::InferVar { .. }) => kind.clone(),
        };
        // A kind with one canonical nullability, such as `Error` or a
        // primitive, passes through untouched, because rebuilding it with
        // another is an assertion failure. So does the null type when the
        // target is the platform one, because its nullability is what keeps
        // `null` from converting to a primitive, and an inference variable,
        // whose `!` marks a platform occurrence that no deep rewrite adds.
        if !Self::is_canonical(&kind, nullability)
            || (nullability == Nullability::Unknown
                && matches!(kind, TypeKind::Never | TypeKind::InferVar { .. }))
        {
            return self;
        }
        Type::new(db, kind, nullability)
    }

    /// Whether this type carries a platform (`Unknown`) nullability anywhere —
    /// at the top or within any compound kind. Only Java produces
    /// `Unknown`, so this is also the
    /// test for "a Java unannotated reference is involved".
    pub fn contains_platform_nullability(self, db: &'db dyn vlie_salsa::Db) -> bool {
        if self.nullability(db) == Nullability::Unknown {
            return true;
        }
        match self.kind(db) {
            TypeKind::Applied { args, outer, .. } => {
                args.iter().any(|a| match a {
                    TypeArg::Invariant(t) | TypeArg::Covariant(t) | TypeArg::Contravariant(t) => {
                        t.contains_platform_nullability(db)
                    }
                    TypeArg::Star => false,
                }) || outer.is_some_and(|o| o.contains_platform_nullability(db))
            }
            TypeKind::Array(elem) => elem.contains_platform_nullability(db),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                receiver.is_some_and(|r| r.contains_platform_nullability(db))
                    || params.iter().any(|p| p.contains_platform_nullability(db))
                    || ret.contains_platform_nullability(db)
            }
            TypeKind::Intersection(parts) => {
                parts.iter().any(|p| p.contains_platform_nullability(db))
            }
            TypeKind::Captured { upper, lower, .. } => {
                upper.contains_platform_nullability(db)
                    || lower.is_some_and(|l| l.contains_platform_nullability(db))
            }
            TypeKind::Flexible { lower, upper } => {
                lower.contains_platform_nullability(db) || upper.contains_platform_nullability(db)
            }
            TypeKind::Alias { expansion, .. } => expansion.contains_platform_nullability(db),
            TypeKind::Error
            | TypeKind::Never
            | TypeKind::Unit
            | TypeKind::Primitive(_)
            | TypeKind::IntegerLiteral(_)
            | TypeKind::TypeParam { .. }
            | TypeKind::InferVar { .. } => false,
        }
    }

    /// Whether this Java type is reifiable (JLS 4.7): a primitive, a raw or
    /// non-generic class type, a parameterization whose every argument is an
    /// unbounded wildcard with a reifiable enclosing type, or an array of a
    /// reifiable type. `? extends Object` counts as unbounded (JLS 4.5.1). A
    /// type variable, a captured variable and an intersection never are.
    pub fn is_reifiable(self, db: &'db dyn vlie_salsa::Db) -> bool {
        match self.kind(db) {
            TypeKind::Primitive(_) | TypeKind::Never | TypeKind::Unit | TypeKind::Error => true,
            TypeKind::Applied { args, outer, .. } => {
                args.iter().all(|a| a.is_unbounded_wildcard(db))
                    && outer.is_none_or(|o| o.is_reifiable(db))
            }
            TypeKind::Array(elem) => elem.is_reifiable(db),
            TypeKind::Alias { expansion, .. } => expansion.is_reifiable(db),
            TypeKind::Flexible { upper, .. } => upper.is_reifiable(db),
            TypeKind::Function { .. }
            | TypeKind::IntegerLiteral(_)
            | TypeKind::TypeParam { .. }
            | TypeKind::Intersection(_)
            | TypeKind::InferVar { .. }
            | TypeKind::Captured { .. } => false,
        }
    }
}

/// The bit that sets a capture's self placeholder apart from its class's
/// real type variable of the same index; no class declares this many.
const CAPTURE_SELF: u16 = 0x8000;

/// `ty` with every `TypeParam { owner, index }` replaced by `with`. A
/// capture inside is left as it is: its own bound names its own parameter.
fn replace_type_param<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: Type<'db>,
    owner: vlie_salsa::TypeId<'db>,
    index: u16,
    with: Type<'db>,
) -> Type<'db> {
    let recur = |t: Type<'db>| replace_type_param(db, t, owner, index, with);
    let kind = match ty.kind(db) {
        TypeKind::TypeParam { owner: o, index: i } if *o == owner && *i == index => return with,
        TypeKind::Applied { base, args, outer } => TypeKind::Applied {
            base: *base,
            args: args
                .iter()
                .map(|a| match a {
                    TypeArg::Invariant(t) => TypeArg::Invariant(recur(*t)),
                    TypeArg::Covariant(t) => TypeArg::Covariant(recur(*t)),
                    TypeArg::Contravariant(t) => TypeArg::Contravariant(recur(*t)),
                    TypeArg::Star => TypeArg::Star,
                })
                .collect(),
            outer: outer.map(recur),
        },
        TypeKind::Array(e) => TypeKind::Array(recur(*e)),
        TypeKind::Intersection(parts) => {
            TypeKind::Intersection(parts.iter().map(|p| recur(*p)).collect())
        }
        TypeKind::Function {
            receiver,
            params,
            ret,
            suspend,
        } => TypeKind::Function {
            receiver: receiver.map(recur),
            params: params.iter().map(|p| recur(*p)).collect(),
            ret: recur(*ret),
            suspend: *suspend,
        },
        TypeKind::Flexible { lower, upper } => TypeKind::Flexible {
            lower: recur(*lower),
            upper: recur(*upper),
        },
        TypeKind::Alias {
            alias_id,
            expansion,
        } => TypeKind::Alias {
            alias_id: *alias_id,
            expansion: recur(*expansion),
        },
        TypeKind::Captured { .. }
        | TypeKind::Error
        | TypeKind::Never
        | TypeKind::Unit
        | TypeKind::Primitive(_)
        | TypeKind::IntegerLiteral(_)
        | TypeKind::TypeParam { .. }
        | TypeKind::InferVar { .. } => return ty,
    };
    Type::new(db, kind, ty.nullability(db))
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

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    fn compound_bounds<'db>(db: &'db dyn vlie_salsa::Db, leaf: Type<'db>) -> Vec<TypeKind<'db>> {
        let owner = TypeId::new(db, DeclOrigin::Bytecode, vlie_salsa::FqName::empty());
        let other = Type::new_unit(db);
        vec![
            TypeKind::Intersection(Box::new([other, leaf])),
            TypeKind::Captured {
                owner,
                index: 0,
                upper: leaf,
                lower: None,
                site: CaptureSite::Receiver,
            },
            TypeKind::Captured {
                owner,
                index: 0,
                upper: other,
                lower: Some(leaf),
                site: CaptureSite::Receiver,
            },
            TypeKind::Alias {
                alias_id: owner,
                expansion: leaf,
            },
            TypeKind::Flexible {
                lower: leaf,
                upper: other,
            },
            TypeKind::Flexible {
                lower: other,
                upper: leaf,
            },
        ]
    }

    #[test]
    fn compound_platform_nullability_checks_each_bound() {
        let db = TestDb::default();
        let db = db.db();
        let plain = class(db, vec![]);
        let platform = plain.with_top_nullability(db, Nullability::Unknown);
        for kind in compound_bounds(db, plain) {
            let ty = Type::new(db, kind, Nullability::NotNull);
            assert!(!ty.contains_platform_nullability(db), "{:?}", ty.kind(db));
        }
        for kind in compound_bounds(db, platform) {
            let ty = Type::new(db, kind, Nullability::NotNull);
            assert!(ty.contains_platform_nullability(db), "{:?}", ty.kind(db));
        }
    }

    #[test]
    fn compound_platform_nullability_rewrites_each_bound() {
        let db = TestDb::default();
        let db = db.db();
        let plain = class(db, vec![]);
        let platform = plain.with_top_nullability(db, Nullability::Unknown);
        for (kind, expected) in compound_bounds(db, plain)
            .into_iter()
            .zip(compound_bounds(db, platform))
        {
            let ty = Type::new(db, kind, Nullability::NotNull);
            assert_eq!(
                ty.with_platform_nullability(db),
                Type::new(db, expected, Nullability::Unknown),
                "{:?}",
                ty.kind(db)
            );
        }
    }

    #[test]
    fn compound_type_param_replacement_walks_alias_but_preserves_capture() {
        let db = TestDb::default();
        let db = db.db();
        let owner = TypeId::new(db, DeclOrigin::Bytecode, vlie_salsa::FqName::empty());
        let param = Type::capture_self_placeholder(db, owner, 0);
        let alias = |expansion| {
            Type::new(
                db,
                TypeKind::Alias {
                    alias_id: owner,
                    expansion,
                },
                Nullability::NotNull,
            )
        };
        let capture = Type::new(
            db,
            TypeKind::Captured {
                owner,
                index: 0,
                upper: alias(param),
                lower: None,
                site: CaptureSite::Receiver,
            },
            Nullability::NotNull,
        );
        assert_eq!(capture.captured_upper(db), Some(alias(capture)));
        assert_eq!(
            replace_type_param(db, capture, owner, CAPTURE_SELF, Type::new_unit(db)),
            capture
        );
    }

    #[test]
    fn primitive_is_canonically_not_null() {
        let db = TestDb::default();
        let ty = Type::new_primitive(db.db(), PrimitiveType::Int);
        assert_eq!(ty.nullability(db.db()), Nullability::NotNull);
        assert_eq!(*ty.kind(db.db()), TypeKind::Primitive(PrimitiveType::Int));
    }

    #[test]
    fn unit_is_canonically_not_null() {
        let db = TestDb::default();
        let ty = Type::new_unit(db.db());
        assert_eq!(ty.nullability(db.db()), Nullability::NotNull);
    }

    #[test]
    fn error_is_canonically_not_null() {
        let db = TestDb::default();
        let ty = Type::new_error(db.db());
        assert_eq!(ty.nullability(db.db()), Nullability::NotNull);
    }

    /// `x as? T` is a `T?`, except where the kind has one nullability only.
    #[test]
    fn adding_null_keeps_a_kind_with_one_nullability() {
        let db = TestDb::default();
        let error = Type::new_error(db.db());
        assert_eq!(error.or_null(db.db()), error);
        let never = Type::new_never(db.db(), Nullability::NotNull);
        assert_eq!(never.or_null(db.db()), Type::null_type(db.db()));
    }

    #[test]
    fn warning_enhancement_substitutes_recursively_and_sets_flag() {
        let db = TestDb::default();
        let string_id = TypeId::new(
            db.db(),
            DeclOrigin::Bytecode,
            vlie_salsa::FqName::from_segments("kotlin", &["String"]),
        );
        let list_id = TypeId::new(
            db.db(),
            DeclOrigin::Bytecode,
            vlie_salsa::FqName::from_segments("java.util", &["List"]),
        );
        let flex_string = Type::new(
            db.db(),
            TypeKind::Applied {
                base: string_id,
                args: Box::default(),
                outer: None,
            },
            Nullability::Unknown,
        );
        let nullable_string = Type::new(
            db.db(),
            TypeKind::Applied {
                base: string_id,
                args: Box::default(),
                outer: None,
            },
            Nullability::Nullable,
        );
        assert!(!flex_string.has_enhanced_for_warning(db.db()));
        assert_eq!(flex_string.enhanced_for_warning(db.db()), flex_string);

        let warned_string = flex_string.with_warning_enhancement(
            db.db(),
            nullable_string,
            WarningEnhancementOrigin::JavaAnnotation,
        );
        assert!(warned_string.has_enhanced_for_warning(db.db()));
        assert_eq!(warned_string.nullability(db.db()), Nullability::Unknown);
        assert_eq!(warned_string.enhanced_for_warning(db.db()), nullable_string);
        assert!(!warned_string.has_explicit_type_arg_warning_enhancement(db.db()));

        let list_of_warned = Type::new(
            db.db(),
            TypeKind::Applied {
                base: list_id,
                args: Box::new([TypeArg::Invariant(warned_string)]),
                outer: None,
            },
            Nullability::Unknown,
        );
        assert!(list_of_warned.has_enhanced_for_warning(db.db()));
        let expected_list = Type::new(
            db.db(),
            TypeKind::Applied {
                base: list_id,
                args: Box::new([TypeArg::Invariant(nullable_string)]),
                outer: None,
            },
            Nullability::Unknown,
        );
        assert_eq!(list_of_warned.enhanced_for_warning(db.db()), expected_list);

        let explicit = flex_string.with_warning_enhancement(
            db.db(),
            nullable_string,
            WarningEnhancementOrigin::ExplicitTypeArgument,
        );
        assert!(explicit.has_explicit_type_arg_warning_enhancement(db.db()));

        // Pure-nullability enhancement drops when top-level nullability settles
        // to the same non-null type, whereas an independent mutability
        // enhancement survives with its top-level nullability updated.
        let non_null_string = flex_string.with_top_nullability(db.db(), Nullability::NotNull);
        assert_eq!(
            warned_string.with_top_nullability(db.db(), Nullability::NotNull),
            non_null_string
        );
        let ro_list_id = TypeId::new(
            db.db(),
            DeclOrigin::Bytecode,
            vlie_salsa::FqName::from_segments("kotlin.collections", &["List"]),
        );
        let flex_list = Type::new(
            db.db(),
            TypeKind::Applied {
                base: list_id,
                args: Box::new([TypeArg::Invariant(flex_string)]),
                outer: None,
            },
            Nullability::Unknown,
        );
        let ro_list_nullable = Type::new(
            db.db(),
            TypeKind::Applied {
                base: ro_list_id,
                args: Box::new([TypeArg::Invariant(flex_string)]),
                outer: None,
            },
            Nullability::Nullable,
        );
        let unmod_nullable = flex_list.with_warning_enhancement(
            db.db(),
            ro_list_nullable,
            WarningEnhancementOrigin::JavaAnnotation,
        );
        let asserted = unmod_nullable.with_top_nullability(db.db(), Nullability::NotNull);
        assert_eq!(asserted.nullability(db.db()), Nullability::NotNull);
        let expected_ro_nn = ro_list_nullable.with_top_nullability(db.db(), Nullability::NotNull);
        assert_eq!(asserted.enhanced_for_warning(db.db()), expected_ro_nn);

        // Origin-filtered enhancement separates JavaAnnotation from ExplicitTypeArgument.
        let mixed = Type::new(
            db.db(),
            TypeKind::Applied {
                base: list_id,
                args: Box::new([TypeArg::Invariant(explicit)]),
                outer: None,
            },
            Nullability::Unknown,
        )
        .with_warning_enhancement(
            db.db(),
            Type::new(
                db.db(),
                TypeKind::Applied {
                    base: list_id,
                    args: Box::new([TypeArg::Invariant(explicit)]),
                    outer: None,
                },
                Nullability::Nullable,
            ),
            WarningEnhancementOrigin::JavaAnnotation,
        );
        assert_eq!(
            mixed
                .enhanced_for_warning_with_origin(db.db(), WarningEnhancementOrigin::JavaAnnotation)
                .nullability(db.db()),
            Nullability::Nullable
        );
        assert_eq!(
            mixed
                .enhanced_for_warning_with_origin(
                    db.db(),
                    WarningEnhancementOrigin::ExplicitTypeArgument
                )
                .nullability(db.db()),
            Nullability::Unknown
        );
    }

    #[test]
    fn null_type_is_never_nullable() {
        let db = TestDb::default();
        let ty = Type::null_type(db.db());
        assert_eq!(*ty.kind(db.db()), TypeKind::Never);
        assert_eq!(ty.nullability(db.db()), Nullability::Nullable);
    }

    /// `T & Any` stays an intersection for a type variable alone; for the
    /// type substitution puts in its place it is that type made non-null.
    #[test]
    fn a_definitely_non_null_type_is_one_for_a_type_variable_alone() {
        use vlie_salsa::{DeclOrigin, FqName, TypeId};
        let db = TestDb::default();
        let db = db.db();
        let class = |package: &str, name: &str| {
            TypeId::new(
                db,
                DeclOrigin::Error,
                FqName::from_segments(package, &[name]),
            )
        };
        let applied = |base, nullability| {
            Type::new(
                db,
                TypeKind::Applied {
                    base,
                    args: Box::new([]),
                    outer: None,
                },
                nullability,
            )
        };
        let any = applied(class("kotlin", "Any"), Nullability::NotNull);
        let non_null = |ty| {
            let parts = Box::new([ty, any]);
            Type::new(db, TypeKind::Intersection(parts), Nullability::NotNull)
        };
        let owner = class("a", "Owner");
        let variable = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::NotNull,
        );
        assert!(matches!(
            non_null(variable).kind(db),
            TypeKind::Intersection(_)
        ));
        let string = class("kotlin", "String");
        assert_eq!(
            non_null(applied(string, Nullability::Nullable)),
            applied(string, Nullability::NotNull)
        );
    }

    #[test]
    fn a_bare_type_is_the_class_without_type_arguments() {
        use vlie_salsa::{DeclOrigin, FqName, TypeId, WellKnownType};
        fn applied<'db>(
            db: &'db dyn vlie_salsa::Db,
            package: &str,
            name: &str,
            args: Vec<TypeArg<'db>>,
            nullability: Nullability,
        ) -> Type<'db> {
            let base = TypeId::new(
                db,
                DeclOrigin::Error,
                FqName::from_segments(package, &[name]),
            );
            Type::new(
                db,
                TypeKind::Applied {
                    base,
                    args: args.into(),
                    outer: None,
                },
                nullability,
            )
        }
        let db = TestDb::default();
        let db = db.db();
        let bare = applied(db, "java.lang", "Object", vec![], Nullability::Nullable);
        assert!(bare.is_bare(db, WellKnownType::JavaLangObject));
        assert!(!bare.is_bare(db, WellKnownType::KotlinAny));
        let string = applied(db, "java.lang", "String", vec![], Nullability::NotNull);
        let list_of_string = applied(
            db,
            "java.util",
            "List",
            vec![TypeArg::Invariant(string)],
            Nullability::NotNull,
        );
        assert!(!list_of_string.is_bare(db, WellKnownType::JavaUtilList));
        assert!(!Type::new_unit(db).is_bare(db, WellKnownType::KotlinUnit));
    }

    #[test]
    fn a_type_parameter_is_found_under_every_kind_that_holds_types() {
        use vlie_salsa::{DeclOrigin, FqName, TypeId};
        let db = TestDb::default();
        let db = db.db();
        let class = |name: &str| {
            TypeId::new(
                db,
                DeclOrigin::Bytecode,
                FqName::from_segments("p", &[name]),
            )
        };
        let (m, other, list) = (class("M"), class("O"), class("List"));
        let t = Type::new(
            db,
            TypeKind::TypeParam { owner: m, index: 0 },
            Nullability::Unknown,
        );
        let u = Type::new(
            db,
            TypeKind::TypeParam {
                owner: other,
                index: 0,
            },
            Nullability::Unknown,
        );
        fn list_of<'db>(
            db: &'db dyn vlie_salsa::Db,
            list: TypeId<'db>,
            args: Vec<TypeArg<'db>>,
            outer: Option<Type<'db>>,
        ) -> Type<'db> {
            Type::new(
                db,
                TypeKind::Applied {
                    base: list,
                    args: args.into(),
                    outer,
                },
                Nullability::Unknown,
            )
        }
        let applied = |args, outer| list_of(db, list, args, outer);
        let outer_of_t = applied(vec![], Some(applied(vec![TypeArg::Invariant(t)], None)));
        let wildcard = applied(vec![TypeArg::Covariant(t)], None);
        let intersection = Type::new(
            db,
            TypeKind::Intersection([u, t].into()),
            Nullability::Unknown,
        );
        let array = Type::new(db, TypeKind::Array(wildcard), Nullability::Unknown);
        for holder in [t, outer_of_t, wildcard, intersection, array] {
            assert!(
                holder.mentions_type_param_of(db, m),
                "{:?}",
                holder.kind(db)
            );
        }
        assert!(!applied(vec![TypeArg::Invariant(u)], None).mentions_type_param_of(db, m));
        assert!(!Type::new_primitive(db, PrimitiveType::Int).mentions_type_param_of(db, m));
    }

    #[test]
    fn equal_types_intern_to_same_id() {
        let db = TestDb::default();
        let a = Type::new_primitive(db.db(), PrimitiveType::Int);
        let b = Type::new_primitive(db.db(), PrimitiveType::Int);
        assert_eq!(a, b);
    }

    // `Type::new`'s canonical-nullability check is a `debug_assert!`, so the
    // panic the next test asserts does not exist in a release build and
    // neither can the test — without the gate `cargo test --release` reported permanent
    // failures unrelated to the code under test.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "non-canonical nullability")]
    fn new_rejects_nullable_primitive() {
        let db = TestDb::default();
        Type::new(
            db.db(),
            TypeKind::Primitive(PrimitiveType::Int),
            Nullability::Nullable,
        );
    }

    #[test]
    fn postponed_is_canonically_not_null() {
        let db = TestDb::default();
        let ty = Type::new(
            db.db(),
            TypeKind::InferVar {
                id: InferVarId::new(0),
                flavour: InferVarFlavour::BuilderReceiver,
            },
            Nullability::NotNull,
        );
        assert_eq!(ty.nullability(db.db()), Nullability::NotNull);
        assert_eq!(
            *ty.kind(db.db()),
            TypeKind::InferVar {
                id: InferVarId::new(0),
                flavour: InferVarFlavour::BuilderReceiver
            }
        );
    }

    #[test]
    fn a_deep_rewrite_leaves_an_inference_variable_off_platform_nullability() {
        let db = TestDb::default();
        let db = db.db();
        let kind = TypeKind::InferVar {
            id: InferVarId::new(0),
            flavour: InferVarFlavour::Invocation,
        };
        let var = Type::new(db, kind.clone(), Nullability::NotNull);
        assert_eq!(var.with_platform_nullability(db), var);
        assert_eq!(
            var.with_top_nullability(db, Nullability::Unknown),
            Type::new(db, kind, Nullability::Unknown)
        );
    }

    #[test]
    fn a_nullable_inference_variable_is_another_type_than_the_variable() {
        let db = TestDb::default();
        let of = |nullability| {
            let kind = TypeKind::InferVar {
                id: InferVarId::new(0),
                flavour: InferVarFlavour::BuilderReceiver,
            };
            Type::new(db.db(), kind, nullability)
        };
        assert_ne!(of(Nullability::Nullable), of(Nullability::NotNull));
    }

    #[test]
    fn distinct_postponed_ids_are_distinct_types() {
        let db = TestDb::default();
        let a = Type::new(
            db.db(),
            TypeKind::InferVar {
                id: InferVarId::new(0),
                flavour: InferVarFlavour::BuilderReceiver,
            },
            Nullability::NotNull,
        );
        let b = Type::new(
            db.db(),
            TypeKind::InferVar {
                id: InferVarId::new(1),
                flavour: InferVarFlavour::BuilderReceiver,
            },
            Nullability::NotNull,
        );
        assert_ne!(a, b);
    }

    #[test]
    fn applied_type_permits_any_nullability() {
        use vlie_salsa::{DeclOrigin, FqName, TypeId};

        let db = TestDb::default();
        let base = TypeId::new(db.db(), DeclOrigin::Error, FqName::empty());
        let ty = Type::new(
            db.db(),
            TypeKind::Applied {
                base,
                args: Box::new([]),
                outer: None,
            },
            Nullability::Unknown,
        );
        assert_eq!(ty.nullability(db.db()), Nullability::Unknown);
    }

    fn class<'db>(db: &'db dyn vlie_salsa::Db, args: Vec<TypeArg<'db>>) -> Type<'db> {
        use vlie_salsa::FqName;

        let base = TypeId::new(db, DeclOrigin::Bytecode, FqName::empty());
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args: args.into_boxed_slice(),
                outer: None,
            },
            Nullability::NotNull,
        )
    }

    fn infer_var(db: &dyn vlie_salsa::Db) -> Type<'_> {
        Type::new(
            db,
            TypeKind::InferVar {
                id: InferVarId::new(0),
                flavour: InferVarFlavour::Invocation,
            },
            Nullability::NotNull,
        )
    }

    #[test]
    fn a_ground_class_type_carries_no_flag() {
        let db = TestDb::default();
        let string = class(db.db(), vec![]);
        let list = class(db.db(), vec![TypeArg::Covariant(string)]);
        assert_eq!(list.flags(db.db()), TypeFlags::NONE);
    }

    #[test]
    fn a_variable_nested_in_type_arguments_flags_every_enclosing_type() {
        let db = TestDb::default();
        let string = class(db.db(), vec![]);
        let map = class(
            db.db(),
            vec![
                TypeArg::Invariant(infer_var(db.db())),
                TypeArg::Invariant(string),
            ],
        );
        let list = class(db.db(), vec![TypeArg::Invariant(map)]);
        assert!(list.has_infer_var(db.db()));
        assert!(list.has_solver_state(db.db()));
        assert!(!list.has_error(db.db()));
    }

    #[test]
    fn a_capture_carries_its_bounds_flags_and_its_site_decides_transience() {
        let db = TestDb::default();
        let owner = TypeId::new(db.db(), DeclOrigin::Bytecode, vlie_salsa::FqName::empty());
        let capture = |site| {
            Type::new(
                db.db(),
                TypeKind::Captured {
                    owner,
                    index: 0,
                    upper: Type::new(
                        db.db(),
                        TypeKind::TypeParam { owner, index: 1 },
                        Nullability::NotNull,
                    ),
                    lower: None,
                    site,
                },
                Nullability::NotNull,
            )
        };
        let at_expression = capture(CaptureSite::Expression(3));
        let at_argument = capture(CaptureSite::Argument(0));
        assert!(at_expression.has_type_param(db.db()));
        assert!(!at_expression.has_solver_state(db.db()));
        assert!(at_argument.has_solver_state(db.db()));
        assert!(!at_expression.has_transient_capture(db.db()));
        assert!(at_argument.has_transient_capture(db.db()));
        // An argument's capture inside a function type's parameter is found.
        let function = Type::new(
            db.db(),
            TypeKind::Function {
                receiver: None,
                params: Box::new([at_argument]),
                ret: Type::new_unit(db.db()),
                suspend: false,
            },
            Nullability::NotNull,
        );
        assert!(function.has_transient_capture(db.db()));
    }

    #[test]
    fn an_unresolved_class_or_a_nested_error_flags_the_type_as_error() {
        use vlie_salsa::FqName;

        let db = TestDb::default();
        let unresolved = TypeId::new(db.db(), DeclOrigin::Error, FqName::empty());
        let missing = Type::new(
            db.db(),
            TypeKind::Applied {
                base: unresolved,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let function = Type::new(
            db.db(),
            TypeKind::Function {
                receiver: None,
                params: Box::new([Type::new_error(db.db())]),
                ret: Type::new_unit(db.db()),
                suspend: false,
            },
            Nullability::NotNull,
        );
        assert!(missing.has_error(db.db()));
        assert!(function.has_error(db.db()));
        assert!(!function.has_infer_var(db.db()));
    }

    #[test]
    fn capture_placeholders_are_replaced_at_any_depth_but_a_captures_own_stays() {
        use vlie_salsa::FqName;

        let db = TestDb::default();
        let db = db.db();
        let owner = TypeId::new(db, DeclOrigin::Bytecode, FqName::from_segments("p", &["M"]));
        let other = TypeId::new(db, DeclOrigin::Bytecode, FqName::from_segments("p", &["N"]));
        let string = Type::new(
            db,
            TypeKind::Applied {
                base: TypeId::new(db, DeclOrigin::Bytecode, FqName::from_segments("p", &["S"])),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let ph = |index| Type::capture_self_placeholder(db, owner, index);
        let applied = |base, arg| {
            Type::new(
                db,
                TypeKind::Applied {
                    base,
                    args: Box::new([arg]),
                    outer: None,
                },
                Nullability::NotNull,
            )
        };
        let captured = |of, upper, lower| {
            Type::new(
                db,
                TypeKind::Captured {
                    owner: of,
                    index: 0,
                    upper,
                    lower,
                    site: CaptureSite::Receiver,
                },
                Nullability::NotNull,
            )
        };
        let with = |i: u16| (i == 1).then_some(string);
        // Placeholder 1 under `? super`, in an array, and in another class's
        // capture's lower bound is replaced; placeholder 0 isn't mapped.
        let nested = applied(
            other,
            TypeArg::Contravariant(Type::new(db, TypeKind::Array(ph(1)), Nullability::NotNull)),
        );
        let expected = applied(
            other,
            TypeArg::Contravariant(Type::new(db, TypeKind::Array(string), Nullability::NotNull)),
        );
        assert_eq!(
            nested.replace_capture_placeholders(db, owner, &with),
            expected
        );
        let foreign = captured(other, ph(0), Some(ph(1)));
        assert_eq!(
            foreign.replace_capture_placeholders(db, owner, &with),
            captured(other, ph(0), Some(string))
        );
        // A capture of `owner` itself keeps its bounds as they are.
        let own = captured(owner, ph(1), None);
        assert_eq!(own.replace_capture_placeholders(db, owner, &with), own);
        // With no placeholder to replace, the type comes back as it is.
        let untouched = applied(other, TypeArg::Invariant(ph(0)));
        assert_eq!(
            untouched.replace_capture_placeholders(db, owner, &with),
            untouched
        );
    }
}
