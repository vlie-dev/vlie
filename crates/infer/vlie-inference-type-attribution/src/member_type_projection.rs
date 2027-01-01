// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Projects member types, captures and inherited fields through the actual receiver.

use smol_str::SmolStr;
use vlie_hir_queries::{Expr, ExprId, FunctionLoc, ScopeIdx};
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{CaptureBounds, CaptureSite, InferTy, Nullability, Type, TypeArg, TypeKind};

use vlie_inference_context::context::{InferenceContext, resolve_type_ref_impl};
use vlie_type_hierarchy::supertypes::nested_type_in;

use vlie_inference_context::utils::object_type;

/// Bound recursive type traversals and body alias expansions against
/// pathologically nested or cyclic types.
use vlie_declaration_types::FieldScope;
use vlie_inference_context::utils::CaptureMode;
use vlie_inference_context::utils::star_capture_bound_in_mode;
use vlie_inference_receiver_lookup::visible_type_closure::push_type_children;

/// Outcome of checking smart-cast stability for a member property invoked as a
/// value (`f()`, `this.f()`, or `a.f()`). The report is held until the caller
/// confirms the property invocation actually applies on `ty` and not on
/// `declared`, avoiding speculative diagnostics when another overload or
/// extension wins.
pub struct CalleeCast<'db> {
    pub declared: Type<'db>,
    pub ty: Type<'db>,
    pub unstable_report: Option<vlie_diagnostics::Diagnostic>,
}

/// Memoized, depth-bounded capture projection for `upward_projection`,
/// `project_invocation_captures`, and `project_callback_type`.
pub struct CaptureProjector<'a, 'db, F> {
    pub db: &'db dyn vlie_salsa::Db,
    pub view: vlie_declaration_index::ClassViewKey<'db>,
    pub project: &'a F,
    pub mentions_memo: rustc_hash::FxHashMap<Type<'db>, bool>,
}

impl<'db, F: Fn(CaptureSite) -> bool> CaptureProjector<'_, 'db, F> {
    /// `project_captures` of a type in the bounds of the captures `within`. One
    /// of them met again there ends the projection (JLS 4.10.5): it is `?` as a
    /// type argument and `Object` elsewhere.
    pub fn project_captures_inner(
        &mut self,
        ty: Type<'db>,
        within: &mut Vec<Type<'db>>,
        depth: usize,
        project_memo: &mut rustc_hash::FxHashMap<Type<'db>, Type<'db>>,
    ) -> Type<'db> {
        if depth >= MAX_DEPTH {
            return ty;
        }
        if let Some(&cached) = project_memo.get(&ty) {
            return cached;
        }
        if !self.mentions_projected(ty) {
            project_memo.insert(ty, ty);
            return ty;
        }
        let db = self.db;
        let result = match ty.kind(db) {
            TypeKind::Captured { site, .. } if (self.project)(*site) && within.contains(&ty) => {
                // javac's `Types.TypeProjection.visitTypeVar`.
                vlie_inference_context::utils::object_type(db, self.view)
            }
            TypeKind::Captured { upper, site, .. } if (self.project)(*site) => {
                let upper = ty.captured_upper(db).unwrap_or(*upper);
                within.push(ty);
                let mut inner_memo = rustc_hash::FxHashMap::default();
                let projected =
                    self.project_captures_inner(upper, within, depth + 1, &mut inner_memo);
                within.pop();
                projected
            }
            captured @ TypeKind::Captured { .. } => {
                let kind = captured.replace_capture_bounds(|bound| CaptureBounds {
                    index: bound.index,
                    upper: self.project_captures_inner(
                        bound.upper,
                        within,
                        depth + 1,
                        project_memo,
                    ),
                    lower: bound.lower.filter(|t| !self.mentions_projected(*t)),
                });
                Type::new(db, kind, ty.nullability(db))
            }
            TypeKind::Applied { base, args, outer } => {
                let args: Box<[TypeArg<'db>]> = args
                    .iter()
                    .map(|a| self.project_argument(a, true, within, depth + 1, project_memo))
                    .collect();
                Type::new(
                    db,
                    TypeKind::Applied {
                        base: *base,
                        args,
                        outer: outer.map(|o| {
                            self.project_captures_inner(o, within, depth + 1, project_memo)
                        }),
                    },
                    ty.nullability(db),
                )
            }
            TypeKind::Array(elem) => Type::new(
                db,
                TypeKind::Array(self.project_captures_inner(
                    *elem,
                    within,
                    depth + 1,
                    project_memo,
                )),
                ty.nullability(db),
            ),
            TypeKind::Intersection(parts) => Type::new(
                db,
                TypeKind::Intersection(
                    parts
                        .iter()
                        .map(|p| self.project_captures_inner(*p, within, depth + 1, project_memo))
                        .collect(),
                ),
                ty.nullability(db),
            ),
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend,
            } => Type::new(
                db,
                TypeKind::Function {
                    receiver: receiver
                        .map(|r| self.project_captures_inner(r, within, depth + 1, project_memo)),
                    params: params
                        .iter()
                        .map(|p| self.project_captures_inner(*p, within, depth + 1, project_memo))
                        .collect(),
                    ret: self.project_captures_inner(*ret, within, depth + 1, project_memo),
                    suspend: *suspend,
                },
                ty.nullability(db),
            ),
            TypeKind::Flexible { lower, upper } => Type::new(
                db,
                TypeKind::Flexible {
                    lower: self.project_captures_inner(*lower, within, depth + 1, project_memo),
                    upper: self.project_captures_inner(*upper, within, depth + 1, project_memo),
                },
                ty.nullability(db),
            ),
            _ => ty,
        };
        project_memo.insert(ty, result);
        result
    }

    /// Project an argument of a parameterized type. The result of projecting a
    /// nested invariant argument is covariant for an ordinary upward projection.
    /// When recording a SAM type, its already instantiated argument is projected
    /// in its own right, keeping the variance of the interface's argument slot.
    pub fn project_argument(
        &mut self,
        arg: &TypeArg<'db>,
        widen_nested: bool,
        within: &mut Vec<Type<'db>>,
        depth: usize,
        project_memo: &mut rustc_hash::FxHashMap<Type<'db>, Type<'db>>,
    ) -> TypeArg<'db> {
        let db = self.db;
        match arg {
            TypeArg::Invariant(t) => match t.kind(db) {
                TypeKind::Captured { site, .. } if (self.project)(*site) && within.contains(t) => {
                    TypeArg::Star
                }
                TypeKind::Captured {
                    lower: Some(lower),
                    site,
                    ..
                } if (self.project)(*site) => {
                    if self.mentions_projected(*lower) {
                        TypeArg::Star
                    } else {
                        TypeArg::Contravariant(*lower)
                    }
                }
                TypeKind::Captured { upper, site, .. } if (self.project)(*site) => {
                    if upper.is_bare(db, vlie_salsa::WellKnownType::JavaLangObject)
                        || (upper.is_bare(db, vlie_salsa::WellKnownType::KotlinAny)
                            && upper.nullability(db) == Nullability::Nullable)
                    {
                        TypeArg::Star
                    } else {
                        TypeArg::Covariant(self.project_captures_inner(
                            *t,
                            within,
                            depth,
                            project_memo,
                        ))
                    }
                }
                _ if self.mentions_projected(*t) => {
                    let projected = self.project_captures_inner(*t, within, depth, project_memo);
                    if widen_nested && !matches!(t.kind(db), TypeKind::Captured { .. }) {
                        TypeArg::Covariant(projected)
                    } else {
                        TypeArg::Invariant(projected)
                    }
                }
                _ => arg.clone(),
            },
            TypeArg::Covariant(t) if within.contains(t) => TypeArg::Star,
            TypeArg::Covariant(t) => {
                TypeArg::Covariant(self.project_captures_inner(*t, within, depth, project_memo))
            }
            TypeArg::Contravariant(t) if self.mentions_projected(*t) => TypeArg::Star,
            TypeArg::Contravariant(_) | TypeArg::Star => arg.clone(),
        }
    }

    pub fn project_callback_inner(
        &mut self,
        ty: Type<'db>,
        depth: usize,
        project_memo: &mut rustc_hash::FxHashMap<Type<'db>, Type<'db>>,
    ) -> Type<'db> {
        let db = self.db;
        if depth >= MAX_DEPTH || !ty.has_transient_capture(db) {
            return ty;
        }
        match ty.kind(db) {
            TypeKind::Applied { base, args, outer } => Type::new(
                db,
                TypeKind::Applied {
                    base: *base,
                    args: args
                        .iter()
                        .map(|a| {
                            self.project_argument(
                                a,
                                false,
                                &mut Vec::new(),
                                depth + 1,
                                project_memo,
                            )
                        })
                        .collect(),
                    outer: outer.map(|o| self.project_callback_inner(o, depth + 1, project_memo)),
                },
                ty.nullability(db),
            ),
            TypeKind::Intersection(parts) => Type::new(
                db,
                TypeKind::Intersection(
                    parts
                        .iter()
                        .map(|p| self.project_callback_inner(*p, depth + 1, project_memo))
                        .collect(),
                ),
                ty.nullability(db),
            ),
            _ => self.project_captures_inner(ty, &mut Vec::new(), depth, project_memo),
        }
    }

    /// Whether `ty` mentions a selected capture at any depth, in the bounds of
    /// another capture too.
    pub fn mentions_projected(&mut self, ty: Type<'db>) -> bool {
        if let Some(&cached) = self.mentions_memo.get(&ty) {
            return cached;
        }
        let db = self.db;
        let mut stack: Vec<(Type<'db>, bool)> = vec![(ty, false)];
        let mut active = rustc_hash::FxHashSet::default();
        while let Some((cur, expanded)) = stack.pop() {
            if self.mentions_memo.contains_key(&cur) {
                continue;
            }
            if !expanded {
                if !active.insert(cur) {
                    continue;
                }
                if let TypeKind::Captured { site, .. } = cur.kind(db)
                    && (self.project)(*site)
                {
                    active.remove(&cur);
                    self.mentions_memo.insert(cur, true);
                    continue;
                }
                stack.push((cur, true));
                push_type_children(db, cur, true, &mut stack);
            } else {
                active.remove(&cur);
                let found = any_type_child(db, cur, true, |child| {
                    self.mentions_memo.get(&child).copied().unwrap_or(false)
                });
                self.mentions_memo.insert(cur, found);
            }
        }
        self.mentions_memo.get(&ty).copied().unwrap_or(false)
    }
}

/// What a Kotlin classifier `tid` is when it stands in value position.
pub enum ClassifierValue<'db> {
    /// An `object`, `companion object`, or `kotlin.Unit`: the name is itself a
    /// value.
    Object,
    /// A class, interface, or enum class whose companion object is the value;
    /// carries the companion's type, or the classifier itself when the
    /// companion's own type cannot be named (a builtin's).
    Companion(TypeId<'db>),
    /// A class, interface, or enum class proven to declare no companion object.
    NoCompanion,
    /// The declaration cannot show the absence of a companion (no Kotlin
    /// metadata, an unresolved or synthetic type), so nothing is reported.
    Unknown,
}

/// A field a Java lookup met in a supertype, and whether the access may use
/// it.
#[derive(Clone, Copy)]
pub struct InheritedField<'db> {
    pub owner: TypeId<'db>,
    pub accessible: bool,
}

/// The outcome of classifying a bare Kotlin name that heads a dotted access.
pub enum KtQualifier {
    /// The name (or a longer prefix) is a valid package/type qualifier — not an
    /// unresolved reference.
    Resolved,
    /// The name stands alone (not a dotted-access receiver) or denotes several
    /// classifiers — apply the bare-name guards to decide what to report.
    NotQualifier,
    /// A leading qualifier segment resolves to neither a package nor a type — a
    /// genuinely unresolved reference at that segment.
    UnresolvedSegment(SmolStr, rowan::TextRange),
}

/// Bound recursive type traversals and body alias expansions against
/// pathologically nested or cyclic types.
pub const MAX_DEPTH: usize = 64;

/// Which of a wildcard's bound and its parameter's declared bound is a
/// subtype of the other.
pub enum Narrower {
    /// The bound the wildcard is written with.
    Written,
    /// The bound the parameter declares.
    Declared,
}

/// A top-level property a qualified name selects in a package.
pub struct PackageProperty<'db> {
    /// The facade class that holds the property.
    pub owner: TypeId<'db>,
    pub index: u32,
    /// The file that declares it, `None` for a library's.
    pub source: Option<vlie_core::FileId>,
}

/// Outcome of classifying an unresolved base name that heads a `field-access`
/// chain (a possible qualified reference like `com.nosuch.Pkg.field`).
pub enum QualifierOutcome {
    /// The base is not the receiver of a field-access chain — an ordinary value
    /// name; the caller should apply the
    /// [`vlie_diagnostics::DiagnosticKind::UnresolvedName`] (J06004) path.
    NotQualifier,
    /// The qualifier resolves (a prefix names a type, or every qualifier segment
    /// is a real package): not an error here — suppress J06004/J06001.
    Resolved,
    /// A qualifier segment resolves to neither a type nor a package. Its name and
    /// source range are carried for
    /// [`vlie_diagnostics::DiagnosticKind::UnresolvedQualifierSegment`] (J06001).
    UnresolvedSegment(SmolStr, rowan::TextRange),
    /// The base is the whole qualifier of a value or method selection
    /// (`LOG.debug()`), and names neither a type nor a package. javac's
    /// `Attr.visitSelect` reads such a qualifier as a variable or a type,
    /// never a package, so `Resolve.findIdentInternal` keeps the access
    /// error a field of the name the code can't access yields: the caller
    /// reports that field as inaccessible (J04001), and J06001 with the
    /// carried name and range only when no field of the name exists.
    UnresolvedValueQualifier(SmolStr, rowan::TextRange),
    /// The leading segment names two types that on-demand imports make
    /// visible: [`vlie_diagnostics::DiagnosticKind::AmbiguousReference`]
    /// (J06003) at its range.
    Ambiguous(rowan::TextRange),
}

/// The field or property a member access selects.
#[derive(Copy, Clone)]
pub struct SelectedField<'db> {
    /// The class that declares it.
    pub owner: TypeId<'db>,
    /// Its index among the declaring class's members.
    pub member_index: u32,
    /// Its type, as the receiver sees it: a field declared with the class's
    /// own type parameter (`A first;` in `Pair<A, B>`) has the receiver's
    /// type argument for it.
    pub ty: Type<'db>,
    /// Whether the selected member is hidden from the Kotlin body under
    /// inference (`true` only when no accessible member existed).
    pub hidden: bool,
}

/// Memoized, depth-bounded wildcard projection for `project_wildcard_args`.
pub struct WildcardProjector<'a, 'db> {
    pub db: &'db dyn vlie_salsa::Db,
    pub owner: TypeId<'db>,
    pub receiver_args: &'a [TypeArg<'db>],
    pub solved: &'a [Type<'db>],
    pub mentions_memo: rustc_hash::FxHashMap<Type<'db>, bool>,
    pub project_memo: rustc_hash::FxHashMap<Type<'db>, Type<'db>>,
}

impl<'db> WildcardProjector<'_, 'db> {
    pub fn project_type(&mut self, ty: Type<'db>, depth: usize) -> Type<'db> {
        if depth >= MAX_DEPTH {
            return ty;
        }
        if let Some(&cached) = self.project_memo.get(&ty) {
            return cached;
        }
        if !self.mentions_wildcard_param(ty) {
            self.project_memo.insert(ty, ty);
            return ty;
        }
        let db = self.db;
        let result = match ty.kind(db) {
            TypeKind::Applied { base, args, outer } => {
                let args: Box<[TypeArg<'db>]> = args
                    .iter()
                    .map(|a| self.project_arg(a, depth + 1))
                    .collect();
                let outer = outer.map(|o| self.project_type(o, depth + 1));
                Type::new(
                    db,
                    TypeKind::Applied {
                        base: *base,
                        args,
                        outer,
                    },
                    ty.nullability(db),
                )
            }
            TypeKind::Array(elem) => Type::new(
                db,
                TypeKind::Array(self.project_type(*elem, depth + 1)),
                ty.nullability(db),
            ),
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend,
            } => Type::new(
                db,
                TypeKind::Function {
                    receiver: receiver.map(|r| self.project_type(r, depth + 1)),
                    params: params
                        .iter()
                        .map(|p| self.project_type(*p, depth + 1))
                        .collect(),
                    ret: self.project_type(*ret, depth + 1),
                    suspend: *suspend,
                },
                ty.nullability(db),
            ),
            TypeKind::Intersection(parts) => Type::new(
                db,
                TypeKind::Intersection(
                    parts
                        .iter()
                        .map(|p| self.project_type(*p, depth + 1))
                        .collect(),
                ),
                ty.nullability(db),
            ),
            TypeKind::Flexible { lower, upper } => Type::new(
                db,
                TypeKind::Flexible {
                    lower: self.project_type(*lower, depth + 1),
                    upper: self.project_type(*upper, depth + 1),
                },
                ty.nullability(db),
            ),
            _ => ty,
        };
        self.project_memo.insert(ty, result);
        result
    }

    pub fn project_arg(&mut self, arg: &TypeArg<'db>, depth: usize) -> TypeArg<'db> {
        let db = self.db;
        let owner = self.owner;
        let receiver_args = self.receiver_args;
        let solved = self.solved;
        // The wildcard receiver argument a type parameter of `owner` stands for,
        // with the upper bound its capture has.
        let wildcard = |t: &Type<'db>| match t.kind(db) {
            TypeKind::TypeParam { owner: o, index } if *o == owner => {
                let i = usize::from(*index);
                match receiver_args.get(i) {
                    Some(TypeArg::Invariant(_)) | None => None,
                    Some(a) => Some((a.clone(), solved.get(i).copied())),
                }
            }
            _ => None,
        };
        // `? extends U`, `?` when `U` is `Object` or unknown.
        let extends = |upper: Option<Type<'db>>| match upper {
            Some(u) if !u.is_bare(db, vlie_salsa::WellKnownType::JavaLangObject) => {
                TypeArg::Covariant(u)
            }
            _ => TypeArg::Star,
        };
        match arg {
            TypeArg::Invariant(t) => match wildcard(t) {
                Some((TypeArg::Contravariant(lower), _)) => TypeArg::Contravariant(lower),
                Some((_, upper)) => extends(upper),
                None if self.mentions_wildcard_param(*t) => {
                    TypeArg::Covariant(self.project_type(*t, depth))
                }
                None => arg.clone(),
            },
            TypeArg::Covariant(t) => match wildcard(t) {
                // A `? super L` capture's upper bound is its declared bound,
                // which `solved` doesn't hold (it holds `L`), so `?` stands for it.
                Some((TypeArg::Contravariant(_), _)) => TypeArg::Star,
                Some((_, upper)) => extends(upper),
                None => TypeArg::Covariant(self.project_type(*t, depth)),
            },
            TypeArg::Contravariant(t) => match wildcard(t) {
                Some((TypeArg::Contravariant(lower), _)) => TypeArg::Contravariant(lower),
                Some(_) => TypeArg::Star,
                None if self.mentions_wildcard_param(*t) => TypeArg::Star,
                None => arg.clone(),
            },
            TypeArg::Star => TypeArg::Star,
        }
    }

    /// Whether `ty` names a type parameter of `owner` that `receiver_args` gives
    /// as a wildcard.
    pub fn mentions_wildcard_param(&mut self, ty: Type<'db>) -> bool {
        if let Some(&cached) = self.mentions_memo.get(&ty) {
            return cached;
        }
        let db = self.db;
        if !ty.has_type_param(db) {
            self.mentions_memo.insert(ty, false);
            return false;
        }
        let mut stack: Vec<(Type<'db>, bool)> = vec![(ty, false)];
        let mut active = rustc_hash::FxHashSet::default();
        while let Some((cur, expanded)) = stack.pop() {
            if self.mentions_memo.contains_key(&cur) {
                continue;
            }
            if !cur.has_type_param(db) {
                self.mentions_memo.insert(cur, false);
                continue;
            }
            if !expanded {
                if !active.insert(cur) {
                    continue;
                }
                let direct = matches!(
                    cur.kind(db),
                    TypeKind::TypeParam { owner: o, index }
                        if *o == self.owner
                            && !matches!(
                                self.receiver_args.get(usize::from(*index)),
                                Some(TypeArg::Invariant(_)) | None
                            )
                );
                if direct {
                    active.remove(&cur);
                    self.mentions_memo.insert(cur, true);
                    continue;
                }
                stack.push((cur, true));
                push_type_children(db, cur, false, &mut stack);
            } else {
                active.remove(&cur);
                let found = any_type_child(db, cur, false, |child| {
                    self.mentions_memo.get(&child).copied().unwrap_or(false)
                });
                self.mentions_memo.insert(cur, found);
            }
        }
        self.mentions_memo.get(&ty).copied().unwrap_or(false)
    }
}

/// Whether `pred` holds for any child [`Type`] visited by [`push_type_children`].
pub fn any_type_child<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: Type<'db>,
    include_capture_bounds: bool,
    mut pred: impl FnMut(Type<'db>) -> bool,
) -> bool {
    match ty.kind(db) {
        TypeKind::Applied { args, outer, .. } => {
            outer.is_some_and(&mut pred) || args.iter().filter_map(TypeArg::inner).any(&mut pred)
        }
        TypeKind::Array(elem) => pred(*elem),
        TypeKind::Intersection(parts) => parts.iter().copied().any(pred),
        TypeKind::Function {
            receiver,
            params,
            ret,
            ..
        } => receiver.is_some_and(&mut pred) || params.iter().copied().any(&mut pred) || pred(*ret),
        TypeKind::Flexible { lower, upper } => pred(*lower) || pred(*upper),
        captured @ TypeKind::Captured { .. } if include_capture_bounds => {
            captured.capture_bounds().any(pred)
        }
        _ => false,
    }
}

/// The simple type name `name` in the signature of a member of `class`, a
/// local or anonymous class, as [`resolve_body_class_signature_type`] reads
/// it; `None` when nothing names it.
pub fn body_class_signature_type_name<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    name: &str,
) -> Option<vlie_inference_context::context::BodyTypeName<'db>> {
    vlie_type_hierarchy::supertypes::body_class_signature_name(
        ctx.db,
        ctx.view,
        ctx.fim(),
        class,
        vlie_type_hierarchy::supertypes::SignatureScope::Members,
        name,
    )
    .map(vlie_type_hierarchy::supertypes::SignatureTypeName::body_type_name)
}

/// A body class has its own receiver even when its creator is static. Read
/// the member of this body before consulting the root item tree (JLS 8.1.3).
pub fn body_is_static<'db>(
    ctx: &InferenceContext<'db>,
    func: vlie_hir_queries::FunctionLoc<'db>,
) -> bool {
    use vlie_item_tree::{MemberItem, Modifiers};
    if func.inner_step(ctx.db).is_some() {
        return vlie_hir_queries::is_static_inner_member(ctx.db, func)
            || vlie_hir_queries::anonymous_method_item(ctx.db, func)
                .is_some_and(|m| m.modifiers.contains(Modifiers::STATIC));
    }
    let Some(sf) = ctx.db.lookup_file(func.file(ctx.db)) else {
        return false;
    };
    match func.class_member(ctx.db, ctx.declarations(sf)) {
        Some(MemberItem::Method(m)) => m.modifiers.contains(Modifiers::STATIC),
        Some(MemberItem::Field(f)) => f.modifiers.contains(Modifiers::STATIC),
        Some(MemberItem::Initializer(i)) => i.is_static,
        _ => vlie_hir_queries::is_enum_constant(ctx.db, func),
    }
}

/// `body_scope_type_name` where `parameters` tells whether a type variable
/// answers, and `check_typealias_api` whether a typealias newer than the
/// file's Kotlin API version is passed.
pub fn body_scope_type_name_in<'db>(
    ctx: &InferenceContext<'db>,
    parameters: vlie_declaration_index::TypeParameterScope,
    name: &str,
    at: Option<rowan::TextSize>,
    check_typealias_api: bool,
) -> Option<vlie_inference_context::context::BodyTypeName<'db>> {
    use vlie_inference_context::context::BodyTypeName;
    // JLS §6.5.5/§6.4.1: a member type declared or inherited by the
    // enclosing class shadows a same-package top-level type (and a
    // single-type import) of the same simple name — one of the enclosing
    // class's own nested types (declared directly, or inherited from a
    // supertype) — `ClosedConnection` used unqualified inside
    // `ProxyConnection`, which declares it — must be checked *before*
    // ordinary import/package resolution, not only as a fallback once that
    // finds nothing. Checked first here (previously last), this is what
    // makes a bare `Item` inside `Queue`'s own body resolve to `Queue`'s own
    // nested `class Item` rather than an unrelated same-package top-level
    // `interface Item`, when both exist.
    // Every class enclosing the code adds its member types to the scope,
    // innermost first (JLS 6.4.1), so a member class's body sees a static
    // member type of the class around it. The scopes a body adds come first,
    // each local class and each class around the body in the order javac
    // meets them: `Local.ONE` names a local enum's constant.
    if let Some(found) = vlie_type_hierarchy::supertypes::body_scope_name(
        ctx.db,
        ctx.view,
        ctx.func,
        &ctx.bwsm.body,
        parameters,
        name,
        at,
    ) {
        return Some(found);
    }
    let kotlin_api = (check_typealias_api && !vlie_inference_context::utils::is_java(ctx))
        .then(|| vlie_salsa::kotlin_api_version(ctx.db, ctx.fim().file));
    for class in vlie_name_resolution::enclosing_type_ids(ctx.db, ctx.func) {
        if parameters.includes()
            && let Some(index) = vlie_hir_queries::class_type_params(ctx.db, ctx.view, class)
                .iter()
                .position(|tp| tp.name.as_str() == name)
        {
            return match vlie_type_hierarchy::supertypes::declared_nested_type_in(
                ctx.db, ctx.view, class, name,
            ) {
                Some(tid) => Some(BodyTypeName::Class(tid)),
                // A class file holds at most `u16::MAX` type parameters.
                None => Some(BodyTypeName::TypeVariable {
                    owner: class,
                    index: u16::try_from(index).ok()?,
                }),
            };
        }
        if let Some(tid) = member_alias_class(ctx, class, name, kotlin_api) {
            return Some(BodyTypeName::Class(tid));
        }
        if let Some(tid) = nested_type_in(ctx.db, ctx.view, class, name) {
            return Some(BodyTypeName::Class(tid));
        }
        // A Kotlin class's scope also has the classes its companion object
        // declares, and not those a superclass's does.
        if !vlie_inference_context::utils::is_java(ctx)
            && let Some(companion) =
                vlie_declaration_index::companion_type_id_in(ctx.db, ctx.view, class)
            && let Some(tid) = nested_type_in(ctx.db, ctx.view, companion, name)
        {
            return Some(BodyTypeName::Class(tid));
        }
    }
    None
}

/// Select the body-class value declaration without reading its type.
pub fn body_value_member<'a>(
    members: &'a [vlie_item_tree::MemberItem],
    name: &str,
    scope: FieldScope,
) -> Option<(u32, &'a vlie_item_tree::MemberItem)> {
    use vlie_declaration_types::DeclKind;
    use vlie_item_tree::MemberItem;
    let fields = members.iter().enumerate().find(|(_, member)| {
        matches!(member, MemberItem::Field(f) if f.name.as_str() == name
            && scope.allows_field(f.modifiers))
    });
    fields
        .or_else(|| {
            members.iter().enumerate().find(|(_, member)| {
                matches!(member, MemberItem::Property(p) if p.receiver_type.is_none()
                    && p.name.as_str() == name
                    && scope.allows_property(DeclKind::Class, p.modifiers))
            })
        })
        .map(|(index, member)| (index as u32, member))
}

/// `check_top_level_visible` for a use reported at `range`.
pub fn check_top_level_visible_at(
    ctx: &mut InferenceContext<'_>,
    file: vlie_core::FileId,
    item_index: u32,
    range: rowan::TextRange,
) {
    let Some(source) = ctx.db.lookup_file(file) else {
        return;
    };
    let (visibility, name) = match ctx.declarations(source).items.get(item_index as usize) {
        Some(vlie_item_tree::Item::Function(f)) => (f.visibility, SmolStr::new(f.name.as_str())),
        Some(vlie_item_tree::Item::Property(p)) => (p.visibility, SmolStr::new(p.name.as_str())),
        _ => return,
    };
    let from = ctx.func.file(ctx.db);
    let word = match visibility {
        vlie_item_tree::Visibility::Private
            if !vlie_salsa::same_declaring_file(ctx.db, file, from) =>
        {
            "private"
        }
        vlie_item_tree::Visibility::Internal
            if !vlie_inference_context::utils::is_java(ctx)
                && !vlie_salsa::can_read_internal(ctx.db, from, file) =>
        {
            "internal"
        }
        _ => return,
    };
    let (kind, owner) = if vlie_inference_context::utils::is_java(ctx) {
        (
            vlie_diagnostics::DiagnosticKind::InaccessibleMember,
            vlie_declaration_index::source_facade_name(ctx.db, source).unwrap_or_default(),
        )
    } else {
        (
            vlie_diagnostics::DiagnosticKind::KInvisibleReference,
            vlie_name_resolution::declaring_file_name(ctx.db, file),
        )
    };
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            kind,
            range,
            [name, SmolStr::new_static(word), owner],
        ));
}

/// Whether a closure that doesn't run in place reassigns the local
/// `binding`. Receiverless in-place calls are preclassified before the walk;
/// K17005/K17006 local reads are settled in `fixup` once every call's
/// `in_place_closures` entry is known.
pub fn closure_reassigns<'db>(
    ctx: &InferenceContext<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
) -> bool {
    ctx.captured_mutable_locals
        .reassigns(binding, |lambda| ctx.in_place_closures.contains(&lambda))
}

/// The classifier whose static scope Kotlin context-sensitive resolution
/// searches for a bare name expected to be `ty`: the class behind aliases, a
/// type parameter's bound and a smart cast's intersection. None without the
/// language feature, which leaves such a name to ordinary resolution.
pub fn context_classifier<'db>(
    ctx: &InferenceContext<'db>,
    ty: &InferTy<'db>,
) -> Option<TypeId<'db>> {
    if !vlie_salsa::resolve_target_versions(ctx.db, ctx.file)
        .kotlin_feature_enabled("ContextSensitiveResolutionUsingExpectedType")
    {
        return None;
    }
    let InferTy::Resolved(ty) = ty else {
        return None;
    };
    let mut pending = vec![*ty];
    let mut seen = rustc_hash::FxHashSet::default();
    while let Some(ty) = pending.pop() {
        if !seen.insert(ty) {
            continue;
        }
        match ty.kind(ctx.db) {
            TypeKind::Applied { base, .. }
                if !base.fqn(ctx.db).is(vlie_salsa::WellKnownType::KotlinAny) =>
            {
                return Some(*base);
            }
            TypeKind::Flexible { lower, .. } => pending.push(*lower),
            TypeKind::Intersection(parts) => pending.extend(parts.iter().copied()),
            TypeKind::TypeParam { owner, index } => pending.extend(
                vlie_type_hierarchy::declared_bounds::type_parameter_upper_bounds(
                    ctx.db, ctx.view, *owner, *index,
                ),
            ),
            _ => {}
        }
    }
    None
}

/// The parameter types of the instance method `name` of `arity` parameters
/// that `t` itself declares, if it declares one.
pub fn declared_instance_method<'db>(
    ctx: &InferenceContext<'db>,
    t: TypeId<'db>,
    name: &str,
    arity: usize,
) -> Option<Box<[vlie_item_tree::TypeRef]>> {
    let decl = ctx.type_decl(t);
    decl.members_by_name(ctx.db, &vlie_item_tree::Name::new(name))
        .iter()
        .find_map(|m| {
            if !matches!(
                m.kind,
                vlie_declaration_types::MemberDeclKind::Method { .. }
            ) || m.modifiers.contains(vlie_item_tree::Modifiers::STATIC)
            {
                return None;
            }
            let params = decl.member_param_type_refs(ctx.db, m.member_index);
            (params.len() == arity).then_some(params)
        })
}

/// Select the declared value member, preferring the Kotlin property over its
/// JVM backing field when both have the same name. The property carries the
/// source visibility, type and annotations; Java reads the JVM field.
///
/// Uses [`vlie_declaration_index::TypeDecl::members_named_in`], which omits JVM `Field`
/// entries on compiled Kotlin classes with decoded `@Metadata` for Kotlin
/// readers so class-name accesses reach the companion object's metadata-typed
/// property instead of the erased backing field.
pub fn declared_value_member<'a>(
    ctx: &InferenceContext<'_>,
    decl: &'a vlie_declaration_index::TypeDecl,
    name: &str,
    scope: FieldScope,
) -> Option<&'a vlie_declaration_types::MemberDecl> {
    use vlie_declaration_types::MemberDeclKind as Kind;
    let kotlin = ctx.fim().language.is_kotlin();
    decl.members_named_in(ctx.db, ctx.fim().language, &vlie_item_tree::Name::new(name))
        .iter()
        .filter(|m| {
            !matches!(
                m.kind,
                Kind::Method { .. }
                    | Kind::Constructor { .. }
                    | Kind::Property {
                        receiver_type_index: Some(_),
                        ..
                    }
            ) && scope.allows_member(decl.kind(ctx.db), m)
        })
        .min_by_key(|m| kotlin && !matches!(m.kind, Kind::Property { .. }))
}

/// Whether `class` is `owner` or has it among its supertypes.
pub fn declares_or_inherits<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    owner: TypeId<'db>,
) -> bool {
    let db = ctx.db;
    let mut stack = vec![class];
    let mut seen: rustc_hash::FxHashSet<TypeId<'db>> = rustc_hash::FxHashSet::default();
    while let Some(next) = stack.pop() {
        if next == owner {
            return true;
        }
        if !seen.insert(next) {
            continue;
        }
        stack.extend(vlie_type_hierarchy::supertypes::direct_supertypes(
            db, ctx.view, next,
        ));
    }
    false
}

/// Whether the class `tid` declares a field or property named `name` itself.
pub fn declares_value_named(ctx: &InferenceContext<'_>, tid: TypeId<'_>, name: &str) -> bool {
    use vlie_declaration_types::MemberDeclKind;
    use vlie_item_tree::MemberItem;
    if vlie_hir_queries::is_local_or_anonymous(ctx.db, tid) {
        return vlie_hir_queries::local_or_anon_members(ctx.db, tid).is_some_and(|members| {
            members.iter().any(|member| match member {
                MemberItem::Field(f) => f.name.as_str() == name,
                MemberItem::Property(p) => p.name.as_str() == name,
                _ => false,
            })
        });
    }
    ctx.type_decl(tid)
        .members_by_name(ctx.db, &vlie_item_tree::Name::new(name))
        .iter()
        .any(|m| {
            matches!(
                m.kind,
                MemberDeclKind::Property { .. } | MemberDeclKind::Field { .. }
            )
        })
}

/// The owner of the type parameters of the method, constructor, or property
/// `ctx.func`'s body sits in — the declaration that owns an inner class when
/// `ctx.func` is a member of one — validated against the file's item tree and
/// using the canonical declaration name. Returns `None` for a body with no
/// valid method, constructor, or property declaration instead of minting a
/// `DeclOrigin::Error` owner.
pub fn declaring_method_type_param_owner<'db>(ctx: &InferenceContext<'db>) -> Option<TypeId<'db>> {
    let file = ctx.func.file(ctx.db);
    let sf = ctx.db.lookup_file(file)?;
    let tree = ctx.declarations(sf);
    let item_loc = ctx.func.item_loc(ctx.db)?;
    let member_index = ctx.func.member(ctx.db)?;
    let canonical_name = if item_loc.nesting.is_empty()
        && member_index == 0
        && let Some(item) = tree.items.get(item_loc.top_level as usize)
        && matches!(
            item,
            vlie_item_tree::Item::Function(_) | vlie_item_tree::Item::Property(_)
        ) {
        match item {
            vlie_item_tree::Item::Function(f) => f.name.as_str(),
            vlie_item_tree::Item::Property(p) => p.name.as_str(),
            _ => return None,
        }
    } else {
        match vlie_declaration_index::class_member(tree, item_loc, member_index)? {
            vlie_item_tree::MemberItem::Method(m) => m.name.as_str(),
            vlie_item_tree::MemberItem::Constructor(_) => vlie_item_tree::CONSTRUCTOR_NAME,
            vlie_item_tree::MemberItem::Property(p) => p.name.as_str(),
            _ => return None,
        }
    };
    Some(vlie_declaration_index::source_method_type_param_owner(
        ctx.db,
        file,
        item_loc,
        member_index,
        canonical_name,
    ))
}

/// The `context(...)` parameters (Kotlin 2.4+) declared directly on the
/// function currently under inference — the nearest enclosing context-
/// parameter scope for a call — covering both a top-level `fun` and a method
/// of a top-level class. Conservatively empty for an anonymous-class member
/// (no resolvable item-tree entry, matching `enclosing_is_inline`'s
/// treatment) and for any declaration that carries no `context(...)` clause.
///
/// A lambda body shares its enclosing function's `Body`/`FunctionLoc` (Kotlin
/// lambdas are not their own `FunctionLoc`), so a call inside a lambda already
/// resolves against this same enclosing scope with no extra walking needed.
pub fn enclosing_context_params<'db>(
    ctx: &InferenceContext<'db>,
) -> Box<[vlie_item_tree::ParamItem]> {
    if ctx.func.inner_class(ctx.db).is_some() {
        return Box::new([]);
    }
    let Some(sf) = ctx.db.lookup_file(ctx.func.file(ctx.db)) else {
        return Box::new([]);
    };
    let tree = ctx.declarations(sf);
    ctx.func
        .function_item(ctx.db, tree)
        .map(|f| f.context_params.clone())
        .unwrap_or_default()
}

/// Whether the function currently under inference carries the `inline` modifier —
/// covering both a top-level `inline fun` and an `inline` method of a top-level
/// class. Not applicable to anonymous-class members.
pub fn enclosing_is_inline<'db>(ctx: &InferenceContext<'db>) -> bool {
    if ctx.func.inner_class(ctx.db).is_some() {
        return false;
    }
    let Some(sf) = ctx.db.lookup_file(ctx.func.file(ctx.db)) else {
        return false;
    };
    let tree = ctx.declarations(sf);
    ctx.func
        .function_item(ctx.db, tree)
        .is_some_and(|f| f.modifiers.is_inline())
}

/// The [`TypeId`] of the class directly enclosing `ctx.func` — respecting
/// its *full* nesting path, not just its top-level ancestor (a `this`
/// expression, or a bare reference to an enclosing class's own nested type,
/// inside a method of a nested class must resolve to that nested class
/// itself, not the file's outermost one).
pub fn enclosing_owner_type_id<'db>(ctx: &InferenceContext<'db>) -> Option<TypeId<'db>> {
    let file_id = ctx.func.file(ctx.db);
    let sf = ctx.db.lookup_file(file_id)?;
    let tree = ctx.declarations(sf);
    let fqn = vlie_declaration_index::compute_fqn(file_id, tree, ctx.func.item_loc(ctx.db)?);
    if fqn.class_path.is_empty() {
        return None;
    }
    Some(TypeId::new(ctx.db, DeclOrigin::Source(file_id), fqn))
}

/// Whether the enclosing type's whole supertype chain resolves. A bare value
/// name can be an inherited field, so
/// [`vlie_diagnostics::DiagnosticKind::UnresolvedName`] (J06004) is only sound
/// when no enclosing supertype is unresolved — the same conservatism as
/// [`vlie_diagnostics::DiagnosticKind::UnresolvedField`] (J06006). A
/// member class's body also sees what every
/// class enclosing it inherits, so each one's chain must resolve. Returns
/// `true` when there is no enclosing class (a top-level function has no
/// inherited members to miss).
pub fn enclosing_supertypes_fully_resolved<'db>(ctx: &InferenceContext<'db>) -> bool {
    use vlie_item_tree::Item;
    let file_id = ctx.func.file(ctx.db);
    let Some(sf) = ctx.db.lookup_file(file_id) else {
        return false;
    };
    let tree = ctx.declarations(sf);
    // The file's own scope sits in no class: no inherited members.
    let Some(item_loc) = ctx.func.item_loc(ctx.db) else {
        return true;
    };
    if !matches!(
        tree.items.get(item_loc.top_level as usize),
        Some(Item::Class(_))
    ) {
        return true; // top-level function: no inherited members
    }
    (0..=item_loc.nesting.len()).rev().all(|depth| {
        let loc = vlie_declaration_types::ItemLoc {
            top_level: item_loc.top_level,
            nesting: item_loc.nesting[..depth].into(),
        };
        let fqn = vlie_declaration_index::compute_fqn(file_id, tree, &loc);
        if fqn.class_path.is_empty() {
            return false;
        }
        let tid = TypeId::new(ctx.db, DeclOrigin::Source(file_id), fqn);
        let self_ty = Type::new(
            ctx.db,
            TypeKind::Applied {
                base: tid,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        supertypes_fully_resolved(ctx, self_ty)
    })
}

/// The member index of the enum constant `name` that the type `tid`
/// declares, if it declares one.
pub fn enum_constant_member<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    name: &str,
) -> Option<u32> {
    // A local enum has no entry in the declaration index; its constants are
    // in its own item.
    if matches!(tid.origin(ctx.db), DeclOrigin::Local { .. }) {
        return vlie_hir_queries::local_class_item(ctx.db, tid).and_then(|item| {
            item.members
                .iter()
                .enumerate()
                .find(|(index, m)| {
                    matches!(m, vlie_item_tree::MemberItem::EnumConstant(c) if c.name.as_str() == name)
                        && vlie_name_resolution::is_kotlin_member_available(
                            ctx.db,
                            tid,
                            *index as u32,
                            ctx.file,
                            vlie_declaration_index::KotlinApiUseSite::Read,
                        )
                })
                .map(|(i, _)| i as u32)
        });
    }
    ctx.type_decl(tid)
        .members_by_name(ctx.db, &vlie_item_tree::Name::new(name))
        .iter()
        .find(|m| {
            matches!(m.kind, vlie_declaration_types::MemberDeclKind::EnumConstant)
                && vlie_name_resolution::is_kotlin_member_available(
                    ctx.db,
                    tid,
                    m.member_index,
                    ctx.file,
                    vlie_declaration_index::KotlinApiUseSite::Read,
                )
        })
        .map(|m| m.member_index)
}

/// Whether javac can't complete the class `tid` from its class file, one it
/// rejects (J06009) or, for a Java reader, can't load (J04005). It completes
/// as an erroneous symbol, so nothing selected from it reports again; its use
/// is reported where its name is written (`report_unreadable`,
/// `report_unloadable`).
pub fn erroneous_class<'db>(ctx: &InferenceContext<'db>, tid: TypeId<'db>) -> bool {
    let from = ctx.func.file(ctx.db);
    vlie_declaration_index::class_file_unreadable(ctx.db, tid, from).is_some()
        || (vlie_inference_context::utils::is_java(ctx)
            && matches!(tid.origin(ctx.db), DeclOrigin::Bytecode)
            && vlie_declaration_index::classpath_class_unloadable(ctx.db, from, tid))
}

/// Whether a source or a class file declares `receiver`'s class and each of
/// its supertypes, so that its members are all there to read: a Kotlin
/// builtin no library declares has a model without members. Every Kotlin class
/// implicitly extends `kotlin.Any`, whose language-defined root does not make
/// a declared class's own hierarchy unknown when the compilation has no
/// standard library.
pub fn every_class_is_declared<'db>(ctx: &InferenceContext<'db>, receiver: Type<'db>) -> bool {
    let declared = |ty: Type<'db>, allow_root: bool| match ty.kind(ctx.db) {
        TypeKind::Applied { base, .. } => {
            !matches!(base.origin_ref(ctx.db), DeclOrigin::Error)
                || (allow_root && base.is(ctx.db, vlie_salsa::WellKnownType::KotlinAny))
        }
        _ => false,
    };
    if !declared(receiver, false) {
        return false;
    }
    vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, receiver)
        .iter()
        .copied()
        .all(|ty| declared(ty, true))
}

/// Whether any enum in the file declares a constant named `name`. Enum-constant
/// **case labels** (`case A ->`) lower to bare value paths that do not resolve
/// through the ordinary scope chain (they resolve against the switch scrutinee's
/// enum type), so `UnresolvedName` (J06004) must not fire on them.
pub fn file_declares_enum_constant_named<'db>(ctx: &InferenceContext<'db>, name: &str) -> bool {
    use vlie_item_tree::{ClassItem, Item, MemberItem};

    fn class_has_constant(
        cls: &ClassItem,
        name: &str,
        available: &dyn Fn(&[vlie_item_tree::Annotation]) -> bool,
    ) -> bool {
        let mut stack = vec![cls];
        while let Some(current) = stack.pop() {
            for m in &current.members {
                match m {
                    MemberItem::EnumConstant(c)
                        if c.name.as_str() == name && available(&c.annotations) =>
                    {
                        return true;
                    }
                    MemberItem::Nested(nested) => stack.push(nested),
                    _ => {}
                }
            }
        }
        false
    }

    let file = ctx.func.file(ctx.db);
    let Some(sf) = ctx.db.lookup_file(file) else {
        return false;
    };
    let kotlin_api = ctx
        .fim()
        .language
        .is_kotlin()
        .then(|| vlie_salsa::kotlin_api_version(ctx.db, file));
    let available = |annotations: &[vlie_item_tree::Annotation]| {
        kotlin_api.is_none_or(|api| {
            vlie_declaration_index::source_api_availability(ctx.db, file, annotations)
                .available_at(api, vlie_declaration_index::KotlinApiUseSite::Read)
        })
    };
    ctx.declarations(sf).items.iter().any(|it| match it {
        Item::Class(cls) => class_has_constant(cls, name, &available),
        _ => false,
    })
}

/// Whether the file under inference declares a top-level **value** — a `val`/`var`
/// property or a `fun` — named `name`. The body resolver surfaces a Kotlin
/// file's own top-level functions and properties, but not a top-level
/// extension property, which a bare name reaches through an implicit
/// receiver, nor a script's declarations, so the unresolved-reference report
/// treats those as resolved bindings and leaves them alone. An extension
/// function supplies no value, so `unresolved_read` decides it.
pub fn file_declares_top_level_value_named<'db>(ctx: &InferenceContext<'db>, name: &str) -> bool {
    use vlie_item_tree::Item;
    let file = ctx.func.file(ctx.db);
    let Some(sf) = ctx.db.lookup_file(file) else {
        return false;
    };
    let kotlin_api = ctx
        .fim()
        .language
        .is_kotlin()
        .then(|| vlie_salsa::kotlin_api_version(ctx.db, file));
    ctx.declarations(sf).items.iter().any(|it| match it {
        Item::Property(p) => {
            p.name.as_str() == name
                && kotlin_api.is_none_or(|api| {
                    vlie_declaration_index::source_property_api_availability(
                        ctx.db,
                        file,
                        &p.annotations,
                        &p.accessors,
                    )
                    .available_at(api, vlie_declaration_index::KotlinApiUseSite::Read)
                })
        }
        Item::Function(f) => {
            f.receiver_type.is_none()
                && f.name.as_str() == name
                && kotlin_api.is_none_or(|api| {
                    vlie_declaration_index::source_api_availability(ctx.db, file, &f.annotations)
                        .available_at(api, vlie_declaration_index::KotlinApiUseSite::Read)
                })
        }
        _ => false,
    })
}

/// Whether any type — top-level or nested at any depth — declared in the file
/// under inference has the simple name `name`. Used to keep
/// `report_unresolved_type_ref` sound against the not-yet-implemented
/// nested-type resolver: a name that names a real (if unresolvable) nested type
/// must not be reported unknown.
pub fn file_declares_type_named<'db>(ctx: &InferenceContext<'db>, name: &str) -> bool {
    use vlie_item_tree::{ClassItem, Item, MemberItem};

    fn class_matches(cls: &ClassItem, name: &str) -> bool {
        let mut stack = vec![cls];
        while let Some(current) = stack.pop() {
            if current.name.as_ref().is_some_and(|n| n.as_str() == name) {
                return true;
            }
            for m in &current.members {
                if let MemberItem::Nested(nested) = m {
                    stack.push(nested);
                }
            }
        }
        false
    }

    let Some(sf) = ctx.db.lookup_file(ctx.func.file(ctx.db)) else {
        return false;
    };
    ctx.declarations(sf).items.iter().any(|it| match it {
        Item::Class(cls) => class_matches(cls, name),
        _ => false,
    })
}

/// The superclass among `ty`'s supertypes, `Object` when it names none.
pub fn first_superclass<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> Type<'db> {
    if let TypeKind::Applied { base, args, .. } = ty.kind(ctx.db)
        && let Some(superclass) =
            vlie_type_hierarchy::supertypes::body_class_superclass(ctx.db, *base, args)
    {
        return superclass;
    }
    vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, ty)
        .iter()
        .find(|s| match s.kind(ctx.db) {
            TypeKind::Applied { base, .. } => matches!(
                ctx.type_decl(*base).kind(ctx.db),
                vlie_declaration_types::DeclKind::Class
                    | vlie_declaration_types::DeclKind::ValueClass
                    | vlie_declaration_types::DeclKind::Enum
                    | vlie_declaration_types::DeclKind::Record
            ),
            _ => false,
        })
        .copied()
        .unwrap_or_else(|| object_type(ctx.db, ctx.view))
}

/// `tid` applied to its own type parameters, the type `this` has inside it.
/// An inner class's enclosing type is the one its unqualified name has in its
/// own body, so `this` in `Outer<T>.Inner` is that type and never the raw
/// `Outer.Inner` (JLS 8.1.3).
pub fn identity_class_type<'db>(ctx: &InferenceContext<'db>, tid: TypeId<'db>) -> Type<'db> {
    let type_param_count =
        u16::try_from(vlie_hir_queries::class_type_params(ctx.db, ctx.view, tid).len())
            .unwrap_or(u16::MAX);
    // A Kotlin identity argument names the bare type parameter. A
    // platform occurrence here would introduce Java flexibility when an
    // explicitly written Kotlin type argument replaces it.
    let nullability = if !vlie_inference_context::utils::is_java(ctx)
        && vlie_declaration_index::declaring_language(ctx.db, ctx.view, tid)
            == Some(vlie_core::Language::Kotlin)
    {
        vlie_type_model::Nullability::NotNull
    } else {
        vlie_type_model::Nullability::Unknown
    };
    let args: Box<[TypeArg<'db>]> = (0..type_param_count)
        .map(|index| {
            TypeArg::Invariant(Type::new(
                ctx.db,
                TypeKind::TypeParam { owner: tid, index },
                nullability,
            ))
        })
        .collect();
    let outer =
        vlie_inference_context::context::enclosing_type_of(ctx.db, ctx.view, tid, None, Some(tid));
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: tid,
            args,
            outer,
        },
        vlie_type_model::Nullability::NotNull,
    )
}

/// The enclosing type of `owner` as the supertype of `receiver` it is, when
/// `owner` isn't `receiver`'s own class: the one the clause naming the inner
/// supertype gives (`extends Out<Long>.A`), which a member typed by an
/// enclosing class's parameter reads.
pub fn inherited_enclosing_type<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    receiver: Type<'db>,
) -> Option<Type<'db>> {
    match receiver.kind(ctx.db) {
        TypeKind::Applied { base, .. } if *base != owner => {}
        _ => return None,
    }
    vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, receiver)
        .iter()
        .find_map(|s| match s.kind(ctx.db) {
            TypeKind::Applied { base, outer, .. } if *base == owner => Some(*outer),
            _ => None,
        })
        .flatten()
}

/// Invocation capture.
pub fn invocation_capture(site: CaptureSite) -> bool {
    !matches!(site, CaptureSite::Expression(_))
}

/// Whether the value member belongs only to the owner's static scope.
pub fn is_class_static_value<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    use vlie_declaration_types::DeclKind;
    use vlie_item_tree::MemberItem;
    if vlie_hir_queries::is_local_or_anonymous(ctx.db, owner) {
        let members = vlie_hir_queries::local_or_anon_members(ctx.db, owner);
        return match members
            .as_deref()
            .and_then(|items| items.get(member_index as usize))
        {
            Some(MemberItem::Field(f)) => FieldScope::StaticOnly.allows_field(f.modifiers),
            Some(MemberItem::Property(p)) => {
                FieldScope::StaticOnly.allows_property(DeclKind::Class, p.modifiers)
            }
            Some(MemberItem::EnumConstant(_)) => true,
            _ => false,
        };
    }
    let decl = ctx.type_decl(owner);
    decl.member(ctx.db, member_index)
        .is_some_and(|m| !FieldScope::InstanceOnly.allows_member(decl.kind(ctx.db), &m))
}

/// Whether the member needs an instance. A class file represents an enum
/// constant by its own member kind (JLS 8.9.3), which needs none.
pub fn is_instance_member<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    use vlie_declaration_types::MemberDeclKind;
    use vlie_item_tree::{MemberItem, Modifiers};
    if vlie_hir_queries::is_local_or_anonymous(ctx.db, owner) {
        let members = vlie_hir_queries::local_or_anon_members(ctx.db, owner);
        let modifiers = match members
            .as_deref()
            .and_then(|items| items.get(member_index as usize))
        {
            Some(MemberItem::Field(f)) => f.modifiers,
            Some(MemberItem::Property(p)) => p.modifiers,
            Some(MemberItem::Method(m)) => m.modifiers,
            _ => return false,
        };
        return !modifiers.contains(Modifiers::STATIC);
    }
    ctx.type_decl(owner)
        .member(ctx.db, member_index)
        .is_some_and(|m| {
            matches!(
                m.kind,
                MemberDeclKind::Field { .. }
                    | MemberDeclKind::Property { .. }
                    | MemberDeclKind::Method { .. }
            ) && !m.modifiers.contains(Modifiers::STATIC)
        })
}

/// Whether Kotlin source declares the class `tid`, which is final unless it
/// says otherwise. A class file marks its own final classes.
pub fn is_kotlin_source<'db>(ctx: &InferenceContext<'db>, tid: TypeId<'db>) -> bool {
    match tid.origin(ctx.db) {
        DeclOrigin::Source(file) => ctx
            .db
            .lookup_file(file)
            .is_some_and(|source| source.language(ctx.db).is_kotlin()),
        // A local or anonymous class is written in the body's own file.
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => true,
        _ => false,
    }
}

/// A member declared by java.lang.Object that Kotlin's Any does not expose.
/// Such declarations are available on an explicitly used java.lang.Object.
pub fn jvm_only_object_member<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    owner.is(ctx.db, vlie_salsa::WellKnownType::JavaLangObject)
        && ctx
            .type_decl(owner)
            .member(ctx.db, member_index)
            .is_some_and(|member| {
                matches!(
                    member.name.as_str(),
                    "getClass" | "notify" | "notifyAll" | "wait" | "finalize"
                )
            })
}

/// True when the Kotlin classifier path `expr` stands in **bare value
/// position** — not the receiver of a dot access, the callee of a call, or the
/// left side of a callable reference. Those three are the only qualifier uses
/// of a classifier name (`Foo.bar`, `Foo()`, `Foo::bar`); anywhere else a
/// classifier name is a value use, which for a plain class is illegal. A path
/// with no syntax of its own stands nowhere.
pub fn kotlin_classifier_in_value_position<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> bool {
    let written = ctx
        .bwsm
        .source_map
        .expr_source(expr)
        .is_some_and(Option::is_some);
    written && !ctx.kotlin_sites().is_qualifier_name(&expr)
}

/// Whether a Kotlin property is a `var`, if the member is a property.
pub fn kotlin_property_mutability<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<bool> {
    use vlie_declaration_types::MemberDeclKind;
    use vlie_item_tree::MemberItem;
    if let Some(members) = vlie_hir_queries::local_or_anon_members(ctx.db, owner) {
        return match members.get(member_index as usize) {
            Some(MemberItem::Property(property)) => Some(property.is_var),
            _ => None,
        };
    }
    ctx.type_decl(owner)
        .member(ctx.db, member_index)
        .and_then(|member| match member.kind {
            MemberDeclKind::Property { is_var, .. } => Some(is_var),
            _ => None,
        })
}

/// The class the Kotlin typealias `name` stands for, as the code of `class`
/// sees `class`'s own aliases.
pub fn member_alias_class<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    name: &str,
    kotlin_api: Option<vlie_core::KotlinVersion>,
) -> Option<TypeId<'db>> {
    if let Some(api) = kotlin_api
        && let Some(alias) =
            vlie_declarations_kotlin::declared_type_alias(ctx.db, ctx.view, class, name)
        && !vlie_declarations_kotlin::type_alias_api_availability(ctx.db, ctx.fim().file, alias)
            .available_at(api, vlie_declaration_index::KotlinApiUseSite::Read)
    {
        return None;
    }
    let written = vlie_item_tree::TypeRef::named([], vlie_item_tree::Name::new(name));
    let aliased = vlie_declarations_kotlin::expand_enclosing_type_alias(
        ctx.db,
        ctx.fim().file,
        &[class],
        &written,
    )?;
    vlie_name_resolution::resolve_type_ref_to_id(ctx.db, ctx.fim(), &aliased)
}

/// Whether the member at `member_index` of `owner` is a **value** member — a
/// property or field whose own type is the type of a bare reference to it — as
/// opposed to a method (whose reference is a call). Used to decide whether a
/// callee that resolved to a member is a value being invoked.
pub fn member_is_value<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    use vlie_declaration_types::MemberDeclKind;
    use vlie_item_tree::MemberItem;
    if let Some(members) = vlie_hir_queries::local_or_anon_members(ctx.db, owner) {
        return matches!(
            members.get(member_index as usize),
            Some(MemberItem::Property(_) | MemberItem::Field(_))
        );
    }
    ctx.type_decl(owner)
        .member(ctx.db, member_index)
        .is_some_and(|member| {
            matches!(
                member.kind,
                MemberDeclKind::Property { .. } | MemberDeclKind::Field { .. }
            )
        })
}

/// J04001 (Java) / K04002 (Kotlin) — flag an access to member `member_index`
/// of `owner` whose visibility forbids it from the current file/package (JLS
/// §6.6). The member is already resolved, so we report the access violation
/// without poisoning the binding.
///
/// Reads the declaration's visibility at the resolved member index, including
/// the HIR members of a local or anonymous class. The use-site access check
/// decides private, protected and package access for the current language.
pub fn member_visibility_and_name<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<(vlie_item_tree::Visibility, SmolStr)> {
    use vlie_declaration_index::class_item_for_fqn;
    use vlie_item_tree::MemberItem;

    let visibility_and_name = |member: &MemberItem| match member {
        MemberItem::Field(f) => Some((f.visibility, SmolStr::new(f.name.as_str()))),
        MemberItem::Method(m) => Some((m.visibility, SmolStr::new(m.name.as_str()))),
        MemberItem::Property(p) => Some((p.visibility, SmolStr::new(p.name.as_str()))),
        _ => None,
    };
    match owner.origin(ctx.db) {
        DeclOrigin::Source(decl_file_id) => {
            let decl_sf = ctx.db.lookup_file(decl_file_id)?;
            let tree = ctx.declarations(decl_sf);
            let class = class_item_for_fqn(tree, &owner.fqn(ctx.db))?;
            class
                .members
                .get(member_index as usize)
                .and_then(visibility_and_name)
        }
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => {
            let members = vlie_hir_queries::local_or_anon_members(ctx.db, owner)?;
            members
                .get(member_index as usize)
                .and_then(visibility_and_name)
        }
        // A classpath member's access comes from its class file (REQ-9771).
        // Kotlin reads a compiled class through its metadata view, which
        // waits with Kotlin conformance, so only Java code is checked here.
        DeclOrigin::Bytecode if matches!(ctx.fim().language, vlie_core::Language::Java) => ctx
            .type_decl(owner)
            .member(ctx.db, member_index)
            .map(|m| (m.visibility, SmolStr::new(m.name.as_str()))),
        _ => None,
    }
}

/// Record whether the read of a name at `expr` has a type a smart cast
/// narrows from `declared`. A cast the declared type already satisfies tells
/// nothing new, and Java has no smart cast.
pub fn note_smart_cast<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    declared: Type<'db>,
    narrowed: Type<'db>,
) {
    if narrowed != declared
        && !vlie_inference_context::utils::is_java(ctx)
        && !vlie_type_relations::SubtypeChecker::new(ctx.db, ctx.view)
            .is_subtype(declared, narrowed)
    {
        ctx.smart_casts.insert(expr);
        if ctx.record_lowering_facts {
            ctx.smart_cast_declared_types
                .insert(expr, (declared, narrowed));
        }
    } else {
        ctx.smart_casts.remove(&expr);
        if ctx.record_lowering_facts {
            ctx.smart_cast_declared_types.remove(&expr);
        }
    }
}

/// The top-level property `name` of `package`, declared in source or by a
/// library, that the file can use.
pub fn package_property<'db>(
    ctx: &InferenceContext<'db>,
    package: &str,
    name: &str,
    use_site: vlie_declaration_index::KotlinApiUseSite,
) -> Option<PackageProperty<'db>> {
    let from = ctx.fim().file;
    let available = |owner, index| {
        vlie_name_resolution::is_kotlin_member_available(ctx.db, owner, index, from, use_site)
    };
    let source = vlie_declaration_index::source_package_members(ctx.db, from, package, name)
        .into_iter()
        .find(|member| {
            !member.is_function
                && !member.is_extension
                && (member.visibility != vlie_item_tree::Visibility::Private
                    || vlie_salsa::same_declaring_file(ctx.db, member.file, from))
                && available(member.facade, member.item_index)
        })
        .map(|member| PackageProperty {
            owner: member.facade,
            index: member.item_index,
            source: Some(member.file),
        });
    source.or_else(|| {
        vlie_declaration_index::classpath_package_members(ctx.db, ctx.view, package, name)
            .find(|&(owner, index)| {
                ctx.type_decl(owner)
                    .kotlin_member(index)
                    .and_then(|member| member.property())
                    .is_some_and(|property| property.receiver.is_none())
                    && available(owner, index)
            })
            .map(|(owner, index)| PackageProperty {
                owner,
                index,
                source: None,
            })
    })
}

/// Path scope.
pub fn path_scope<'db>(ctx: &InferenceContext<'db>, expr_id: ExprId<'db>) -> ScopeIdx<'db> {
    ctx.bwsm
        .scopes
        .expr_scopes
        .get(&expr_id)
        .copied()
        .unwrap_or(ctx.bwsm.scopes.root)
}

/// The nested class `Owner.name` names after a class name, one that `owner`
/// declares or, in Kotlin, one that a typealias it declares stands for.
pub fn qualified_nested_class<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    vlie_type_hierarchy::supertypes::declared_nested_type_in(ctx.db, ctx.view, owner, name).or_else(
        || {
            if vlie_inference_context::utils::is_java(ctx) {
                return None;
            }
            let alias =
                vlie_declarations_kotlin::declared_type_alias(ctx.db, ctx.view, owner, name)?;
            let aliased = vlie_declarations_kotlin::aliased_type(ctx.db, ctx.fim().file, alias)?;
            vlie_name_resolution::resolve_type_ref_to_id(ctx.db, ctx.fim(), &aliased)
        },
    )
}

/// The `TypeId` of the fully-qualified `package.Name` a `FIELD_ACCESS_EXPR`
/// chain (or a bare `NAME_EXPR`) spells out, if every segment's `IDENT`
/// token collected in document order forms a real package followed by a
/// real type declared in it. `None` for anything else — including a chain
/// that is a genuine field access, since a real field/package/class name
/// collision is vanishingly rare and this must never misfire on one.
pub fn qualified_package_type_id<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> Option<TypeId<'db>> {
    let idents = ctx.java_sites().qualified_name(&ctx.bwsm.body, expr_id)?;
    let (name, pkg_segs) = idents.split_last()?;
    if pkg_segs.is_empty() {
        return None;
    }
    let pkg = pkg_segs
        .iter()
        .map(|s| s.as_str())
        .collect::<Vec<_>>()
        .join(".");
    if !vlie_declaration_index::package_exists(ctx.db, ctx.fim().language, &pkg) {
        return None;
    }
    vlie_name_resolution::package_class(ctx.db, ctx.fim().file, &pkg, name.as_str())
}

/// Reconstruct a dotted package/qualifier prefix (`"io.vavr.collection"`)
/// from an already-lowered receiver expression, when it is nothing but a
/// chain of bare-name segments — a `Path` (single identifier) or nested
/// `FieldAccess` nodes wrapping one, exactly the shape a source-level
/// `io.vavr.collection` qualifier (with no method calls, indexing, or any
/// other real expression in the chain) lowers to. Returns `None` the moment
/// any link isn't a bare segment (a real receiver value, e.g. `foo().bar`),
/// since that can never be a package/type qualifier.
pub fn qualifier_prefix_package<'db>(
    ctx: &InferenceContext<'db>,
    mut expr: ExprId<'db>,
) -> Option<String> {
    let mut segments = Vec::new();
    loop {
        match &ctx.bwsm.body.exprs[expr] {
            Expr::Path(path) => {
                let [head] = path.segments.as_ref() else {
                    return None;
                };
                segments.push(head.as_str());
                segments.reverse();
                return Some(segments.join("."));
            }
            Expr::FieldAccess { receiver, name } => {
                segments.push(name.as_str());
                expr = *receiver;
            }
            _ => return None,
        }
    }
}

/// Whether the dotted chain that `receiver`, spelling `package`, starts has a
/// segment after the one selected from it, which makes the qualifier walk
/// resolve that selection.
pub fn qualifier_walk_reads_past<'db>(
    ctx: &InferenceContext<'db>,
    mut receiver: ExprId<'db>,
    package: &str,
) -> bool {
    while let Expr::FieldAccess {
        receiver: inner, ..
    } = &ctx.bwsm.body.exprs[receiver]
    {
        receiver = *inner;
    }
    let selected = package.split('.').count() + 1;
    ctx.kotlin_sites()
        .dotted_names_in_body(&receiver)
        .is_some_and(|names| names.len() > selected)
}

/// `owner`'s type arguments as `receiver` gives them, wildcards kept: its own
/// when it is an `owner`, else those of its supertype that is.
pub fn receiver_args_for<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    receiver: Type<'db>,
) -> Option<Box<[TypeArg<'db>]>> {
    match receiver.kind(ctx.db) {
        TypeKind::Applied { base, args, .. } if *base == owner => Some(args.clone()),
        TypeKind::Applied { .. } => {
            vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, receiver)
                .iter()
                .find_map(|s| match s.kind(ctx.db) {
                    TypeKind::Applied { base, args, .. } if *base == owner => Some(args.clone()),
                    _ => None,
                })
        }
        _ => None,
    }
}

/// Record the same stability demand for reads of locals in this body and
/// locals captured from a lexical ancestor by a class member.
pub fn record_local_smartcast<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    owner: FunctionLoc<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
    base: Type<'db>,
    narrowed: Type<'db>,
) {
    note_smart_cast(ctx, expr_id, base, narrowed);
    if narrowed == base {
        return;
    }
    if !vlie_inference_context::utils::is_java(ctx) && ctx.has_capture_candidates(owner, binding) {
        let read = vlie_inference_context::refinements::LocalRead {
            body: ctx.func,
            expr: expr_id,
            scope: ctx.bwsm.scopes.scope_of(expr_id),
            at: ctx.expr_diagnostic_range(expr_id).start(),
            narrowed: Some(narrowed),
        };
        let recorded_smart_cast = ctx.smart_casts.contains(&expr_id);
        ctx.in_progress.pending_local_smartcasts.insert(
            expr_id,
            vlie_inference_context::context::PendingLocalSmartcast {
                read_expr: expr_id,
                owner,
                binding,
                read,
                kind: vlie_diagnostics::DiagnosticKind::KCapturedVariableSmartcastImpossible,
                declared: base,
                narrowed,
                recorded_smart_cast,
                suppress_diagnostic: false,
            },
        );
    }
}

/// J10001: a diamond `<>` used on a **non-generic** type — `new Foo<>()` where
/// `Foo` declares no type parameters, so there is nothing for the diamond to
/// infer. `ty` is the creation's type and `diamond` the creation's own flag;
/// non-genericity is read from the resolved type's declared type parameters.
/// A diamond on a *generic* type is the ordinary, valid case and is never
/// flagged. Java-only.
pub fn report_diamond_on_non_generic<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    ty: Type<'db>,
    diamond: bool,
) {
    if !diamond || !matches!(ctx.fim().language, vlie_core::Language::Java) {
        return;
    }
    // The type must resolve to a real (non-error) class that declares no type
    // parameters. A generic type's diamond is valid; an unresolved type is a
    // different diagnostic.
    let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
        return;
    };
    if matches!(base.origin(ctx.db), vlie_salsa::DeclOrigin::Error) {
        return;
    }
    if !vlie_hir_queries::class_type_params(ctx.db, ctx.view, *base).is_empty() {
        return; // generic type — diamond is valid
    }
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::new(
            vlie_diagnostics::DiagnosticKind::DiamondInferenceFailure,
            ctx.expr_diagnostic_range(expr_id),
        ));
}

/// `report_inaccessible_member` for a use reported at `range`.
pub fn report_inaccessible_member_at<'db>(
    ctx: &mut InferenceContext<'db>,
    range: rowan::TextRange,
    owner: TypeId<'db>,
    visibility: vlie_item_tree::Visibility,
    member_name: SmolStr,
) {
    let owner_fqn = owner.fqn(ctx.db);
    let visibility_word = visibility_word(visibility);
    let owner_name = if matches!(owner.origin(ctx.db), DeclOrigin::Anonymous { .. }) {
        "<anonymous>"
    } else {
        owner_fqn
            .class_path
            .last()
            .map(|s| s.as_str())
            .unwrap_or_default()
    };
    // Java and Kotlin carry fully separate diagnostic sets even for the same
    // condition — this walk is shared, so the emitted code must still match
    // the source file's language (previously always emitted the Java code).
    let kind = if matches!(ctx.fim().language, vlie_core::Language::Java) {
        vlie_diagnostics::DiagnosticKind::InaccessibleMember
    } else {
        vlie_diagnostics::DiagnosticKind::KInvisibleReference
    };
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            kind,
            range,
            [
                member_name,
                SmolStr::new(visibility_word),
                SmolStr::new(owner_name),
            ],
        ));
}

/// J07006 for `I.super` in a named class or interface where another direct
/// supertype `J` is a subtype of the interface `I` (JLS 15.12.3): `J` may
/// override what `I.super` would reach, so javac rejects the qualifier
/// whatever member follows it. Java only; a method of an anonymous or local
/// class is skipped, because its own supertypes aren't the named class's.
pub fn report_redundant_super_interface<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    super_ty: Type<'db>,
) {
    if ctx.fim().language != vlie_core::Language::Java || ctx.func.inner_class(ctx.db).is_some() {
        return;
    }
    let TypeKind::Applied { base: iface, .. } = super_ty.kind(ctx.db) else {
        return;
    };
    let iface = *iface;
    if !ctx.type_decl(iface).kind(ctx.db).is_interface_like() {
        return;
    }
    let Some(owner) = enclosing_owner_type_id(ctx) else {
        return;
    };
    let direct: Vec<TypeId<'db>> = ctx.supertypes_of(owner).iter().collect();
    if !direct.contains(&iface) {
        return;
    }
    let Some(redundant_with) = direct
        .iter()
        .copied()
        .find(|s| *s != iface && type_id_extends(ctx, *s, iface))
    else {
        return;
    };
    let simple = |t: TypeId<'db>| t.fqn(ctx.db).class_path.last().cloned().unwrap_or_default();
    let args = [simple(iface), simple(redundant_with)];
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::RedundantSuperInterfaceQualifier,
            ctx.expr_diagnostic_range(expr_id),
            args,
        ));
}

/// A type written in the signature of a member of `class`, a local or
/// anonymous class, read at a use of that member in `ctx`'s body, in the
/// scopes the class's signatures see (`supertypes::body_class_signature_name`):
/// the class's own scope and those of the classes and the body around it
/// first, so a type variable of the method that declares the class comes
/// before a class of the same name (JLS 6.4.1). The file's imports alone
/// would read `T get()` of a local class in `<T> T local()` as a class `T`
/// of the package.
pub fn resolve_body_class_signature_type<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    type_ref: &vlie_item_tree::TypeRef,
) -> Type<'db> {
    vlie_type_hierarchy::supertypes::resolve_body_class_member_type(
        ctx.db,
        ctx.view,
        ctx.fim(),
        class,
        type_ref,
    )
}

/// The singleton objects of a sealed hierarchy whose simple name matches the
/// arm's bare name. Kotlin context-sensitive resolution uses the expected type
/// (KEEP-379); only sealed intermediates expose their own subtypes this way.
pub fn sealed_object_leaves<'db>(
    ctx: &InferenceContext<'db>,
    root: TypeId<'db>,
    name: &str,
) -> Vec<TypeId<'db>> {
    let root = vlie_declaration_index::canonical_in_view(ctx.db, ctx.view, root);
    let mut pending = vec![root];
    let mut seen = rustc_hash::FxHashSet::default();
    let mut leaves = Vec::new();
    while let Some(tid) = pending.pop() {
        let tid = vlie_declaration_index::canonical_in_view(ctx.db, ctx.view, tid);
        if !seen.insert(tid) {
            continue;
        }
        let decl = ctx.type_decl(tid);
        if tid != root && decl.kind(ctx.db) == vlie_declaration_types::DeclKind::Object {
            if tid
                .fqn(ctx.db)
                .class_path
                .last()
                .is_some_and(|leaf| leaf == name)
            {
                leaves.push(tid);
            }
        } else if let Some(permitted) = vlie_type_hierarchy::subtypes::kotlin_sealed_subtypes(
            ctx.db,
            ctx.func.file(ctx.db),
            tid,
        ) {
            pending.extend(permitted.types);
        }
    }
    leaves
}

/// Local and anonymous class declarations reside in HIR, outside the
/// ordinary source and class-file declaration provider.
pub fn stability_class_shape<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
) -> (vlie_declaration_types::DeclKind, vlie_item_tree::Modifiers) {
    if let Some(item) = vlie_hir_queries::local_class_item(ctx.db, owner) {
        return (item.kind.into(), item.modifiers);
    }
    if matches!(owner.origin(ctx.db), DeclOrigin::Anonymous { .. }) {
        return (
            vlie_declaration_types::DeclKind::Object,
            vlie_item_tree::Modifiers::FINAL,
        );
    }
    let decl = ctx.type_decl(owner);
    (decl.kind(ctx.db), decl.modifiers(ctx.db))
}

/// The upper bound a wildcard argument in `owner`'s `index`-th type-parameter
/// position captures to: *every* declared bound, or `Object` when it has
/// none.
///
/// JLS §5.1.10 gives the fresh capture variable the parameter's whole
/// declared bound, and a variable is a subtype of each member of an
/// intersection (§4.9) — so `K extends Comparable<K> & Cloneable` captures
/// to both, and assigning it to either is legal. Keeping only the first
/// bound rejected the other (mockito's `ReturnsGenericDeepStubsTest`,
/// J08001). A single bound stays a plain `Applied`: a one-element
/// intersection would perturb printing and equality everywhere for nothing.
///
/// The bound is applied with wildcard arguments of its own rather than being
/// substituted recursively — an F-bounded parameter names itself
/// (`B extends MapperBuilder<M, B>`), so recursing would not terminate, and
/// one level (`MapperBuilder<?, ?>`) is what the following call in a builder
/// chain actually needs: its own wildcards capture again on the next step.
pub fn star_capture_bound<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    index: u16,
    args: &[TypeArg<'db>],
) -> Type<'db> {
    star_capture_bound_in_mode(ctx, owner, index, args, CaptureMode::Java)
}

/// Substitute `TypeKind::TypeParam { owner, index }` placeholders in `ty`
/// with entries from `solved`.
///
/// A placeholder with no solved entry becomes `Object`: these are *class*
/// type parameters, where a gap means the owner was used raw, not that
/// anything failed.
pub fn substitute_class_type_params<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    ty: Type<'db>,
    solved: &[Type<'db>],
) -> Type<'db> {
    vlie_inference_context::context::substitute_owner_type_params(
        ctx.db,
        owner,
        ty,
        solved,
        Some(object_type(ctx.db, ctx.view)),
    )
}

/// Whether every written supertype edge resolves throughout the class's
/// hierarchy, including bytecode declarations and modeled Kotlin builtins.
pub fn supertypes_fully_resolved<'db>(ctx: &InferenceContext<'db>, receiver_t: Type<'db>) -> bool {
    let resolved = |ty: Type<'db>| match ty.kind(ctx.db) {
        TypeKind::Applied { base, .. } => {
            vlie_type_hierarchy::supertypes::supertypes_resolved(ctx.db, ctx.view, *base)
        }
        _ => true,
    };
    if matches!(receiver_t.kind(ctx.db), TypeKind::Applied { .. }) {
        return resolved(receiver_t);
    }
    vlie_type_hierarchy::declared_bounds::applied_bound_parts_in_view(ctx.db, ctx.view, receiver_t)
        .into_iter()
        .all(resolved)
}

/// Resolve the return type of a Kotlin top-level function (`Item::Function` at
/// `item_index` in `file`'s item tree).
///
/// A declared return type is resolved directly. The omitted return type of an
/// expression body is inferred from its body tail via
/// [`fn_inferred_return_type`](vlie_inference_interface::body_inference_hooks::fn_inferred_return_type), which the body
/// records as read; a function whose implicit type depends on itself has none
/// (reported as K10001), and this returns `error` for the call. Any other
/// function that writes no return type returns `Unit`.
pub fn top_level_fn_return_type<'db>(
    ctx: &InferenceContext<'db>,
    file: vlie_core::FileId,
    item_index: u32,
) -> InferTy<'db> {
    use vlie_item_tree::Item;
    let Some(sf) = ctx.db.lookup_file(file) else {
        return ctx.error_ty();
    };
    let tree = ctx.declarations(sf);
    let Some(Item::Function(f)) = tree.items.get(item_index as usize) else {
        return ctx.error_ty();
    };
    // The declared type resolves against the declaring file's imports, as a
    // member's does (`member_type_from_index`), not the caller's.
    let declaring = vlie_name_resolution::file_import_map(ctx.db, sf);
    match &f.return_type {
        Some(tr) => InferTy::Resolved(vlie_inference_interface::body_inference_hooks::as_viewed(
            ctx.db,
            ctx.view,
            sf,
            resolve_type_ref_impl(ctx.db, &declaring, tr),
        )),
        None if f.has_expression_body => {
            let callee = vlie_hir_queries::FunctionLoc::of_member(
                ctx.db,
                file,
                vlie_declaration_types::ItemLoc::top_level(item_index),
                0,
            );
            match ctx.implicit_return_type(callee) {
                Some(ty) => {
                    InferTy::Resolved(vlie_inference_interface::body_inference_hooks::as_viewed(
                        ctx.db, ctx.view, sf, ty,
                    ))
                }
                None => ctx.error_ty(),
            }
        }
        None => InferTy::Resolved(ctx.unit_type()),
    }
}

/// Whether `sub` has `sup` among its proper supertypes, walking the declared
/// superclass and interface chain.
pub fn type_id_extends<'db>(
    ctx: &InferenceContext<'db>,
    sub: TypeId<'db>,
    sup: TypeId<'db>,
) -> bool {
    let mut seen: rustc_hash::FxHashSet<TypeId<'db>> = rustc_hash::FxHashSet::default();
    let mut queue = vec![sub];
    while let Some(t) = queue.pop() {
        for s in ctx.supertypes_of(t).iter() {
            if s == sup {
                return true;
            }
            if seen.insert(s) {
                queue.push(s);
            }
        }
    }
    false
}

/// Cached variant of [`type_id_extends`] sharing negative/positive reachability
/// to `sup` across repeated queries.
pub fn type_id_extends_cached<'db>(
    ctx: &InferenceContext<'db>,
    sub: TypeId<'db>,
    sup: TypeId<'db>,
    cache: &mut rustc_hash::FxHashMap<TypeId<'db>, bool>,
) -> bool {
    if let Some(&known) = cache.get(&sub) {
        return known;
    }
    let mut visited: rustc_hash::FxHashSet<TypeId<'db>> = rustc_hash::FxHashSet::default();
    let mut queue = vec![sub];
    while let Some(t) = queue.pop() {
        for s in ctx.supertypes_of(t).iter() {
            if s == sup || cache.get(&s) == Some(&true) {
                cache.insert(sub, true);
                return true;
            }
            if cache.get(&s) == Some(&false) {
                continue;
            }
            if visited.insert(s) {
                queue.push(s);
            }
        }
    }
    cache.insert(sub, false);
    for node in visited {
        cache.insert(node, false);
    }
    false
}

/// The type parameters a simple name written as a type in the body sees.
pub fn type_parameters(ctx: &InferenceContext<'_>) -> vlie_declaration_index::TypeParameterScope {
    vlie_declaration_index::TypeParameterScope::for_file(ctx.db, ctx.fim().file)
}

/// Whether `type_ref` names, as a simple name at any depth, a name `is_name`
/// accepts.
pub fn type_ref_mentions_name(
    type_ref: &vlie_item_tree::TypeRef,
    is_name: &dyn Fn(&str) -> bool,
) -> bool {
    use vlie_item_tree::TypeRef;
    let mut work = vec![type_ref];
    while let Some(current) = work.pop() {
        match current.unannotated() {
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                qualifier_args,
                ..
            } => {
                if qualifier.is_empty() && is_name(name.as_str()) {
                    return true;
                }
                work.extend(type_args.iter());
                work.extend(qualifier_args.iter().flat_map(|args| args.iter()));
            }
            TypeRef::Array { element, .. } => work.push(element),
            TypeRef::Function {
                context,
                receiver,
                params,
                ret,
                ..
            } => {
                work.extend(context.iter());
                if let Some(receiver) = receiver {
                    work.push(receiver);
                }
                work.extend(params.iter());
                work.push(ret);
            }
            TypeRef::Wildcard {
                bound: Some((_, bound)),
            } => work.push(bound),
            TypeRef::Annotated { inner, .. } | TypeRef::DefinitelyNonNull(inner) => {
                work.push(inner);
            }
            TypeRef::Intersection(parts) => work.extend(parts.iter()),
            _ => {}
        }
    }
    false
}

/// The word that names `visibility` in a message.
pub fn visibility_word(visibility: vlie_item_tree::Visibility) -> &'static str {
    use vlie_item_tree::Visibility;
    match visibility {
        Visibility::Private => "private",
        Visibility::PackagePrivate => "package-private",
        Visibility::Protected => "protected",
        Visibility::Internal => "internal",
        Visibility::Public => "public",
    }
}
