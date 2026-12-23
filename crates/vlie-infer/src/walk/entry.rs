// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use crate::context::{
    InferenceContext, ReturnExpectation, resolve_type_ref_impl, resolve_type_ref_with_owner,
};

use super::expr::infer_expr;
use super::flow::infer_pat;
use super::func::infer_lambda_deferred;

// ── Well-known TypeIds ────────────────────────────────────────────────────

/// The `TypeId` for a well-known `java.lang` type. Resolves through the classpath
/// first so a synthesized literal type (`"a"` → `String`) shares its identity
/// with a *declared* reference to the same type (`String s`), which now resolves
/// to a `DeclOrigin::Bytecode` id when a JDK is on the classpath. Falls back to a
/// stable `DeclOrigin::Error` id when no classpath supplies the type (keeping the
/// JDK-less behavior unchanged).
fn well_known_type_id<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    name: &str,
) -> TypeId<'db> {
    vlie_def::resolve_type_id_in_view(db, view, "java.lang", name).unwrap_or_else(|| {
        TypeId::new(
            db,
            DeclOrigin::Error,
            FqName::from_segments("java.lang", &[name]),
        )
    })
}

fn string_type_id<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
) -> TypeId<'db> {
    well_known_type_id(db, view, "String")
}

fn object_type_id<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
) -> TypeId<'db> {
    well_known_type_id(db, view, "Object")
}

pub(super) fn string_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base: string_type_id(db, view),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// The non-null, non-generic class `java.lang.<name>`.
pub(super) fn java_lang_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    name: &str,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base: well_known_type_id(db, view, name),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

pub(super) fn object_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base: object_type_id(db, view),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// A non-null `Applied` type for a Kotlin builtin (`kotlin.String`, `kotlin.Char`,
/// …), resolving without a stdlib JAR. Returns `None` if `name` is not a modeled
/// Kotlin builtin.
pub(super) fn kotlin_builtin_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    name: &str,
) -> Option<Type<'db>> {
    let base = vlie_def::kotlin_builtin_type_id(db, name)?;
    Some(Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    ))
}

/// Build `java.lang.Class<T>` for a Java `.class` literal.
pub(super) fn java_class_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    inner: Type<'db>,
) -> Type<'db> {
    let class_id = well_known_type_id(db, view, "Class");
    Type::new(
        db,
        TypeKind::Applied {
            base: class_id,
            args: Box::new([vlie_types::TypeArg::Invariant(inner)]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// Build `java.lang.Class<? extends T>`, the type of a `getClass()` call on
/// an expression whose erased type is `erased` (JLS 4.3.2).
pub(super) fn java_get_class_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    erased: Type<'db>,
) -> Type<'db> {
    let class_id = well_known_type_id(db, view, "Class");
    Type::new(
        db,
        TypeKind::Applied {
            base: class_id,
            args: Box::new([vlie_types::TypeArg::Covariant(erased)]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

// ── Entry point ──────────────────────────────────────────────────────────

/// Look up the declared parameter types for the function being inferred.
///
/// Returns one `InferTy` per parameter in signature order. Falls back to fresh
/// Vars for any params that can't be resolved (e.g., missing source).
/// Resolve the enclosing method/constructor's declared return expectation for
/// the `return`-value checks (J20004/J20005). Java only; Kotlin functions
/// return [`ReturnExpectation::Unknown`]. An anonymous-class method reads its
/// own declaration, not that of the method creating it.
fn lookup_return_expectation<'db>(ctx: &InferenceContext<'db>) -> ReturnExpectation<'db> {
    use vlie_def::{MemberItem, TypeRef};
    if !matches!(ctx.fim().language, vlie_common::Language::Java) {
        return ReturnExpectation::Unknown;
    }
    let Some(sf) = ctx.db.lookup_file(ctx.func.file(ctx.db)) else {
        return ReturnExpectation::Unknown;
    };
    let tree = ctx.declarations(sf);
    let anonymous = vlie_hir::inner_member_item(ctx.db, ctx.func);
    if ctx.func.inner_class(ctx.db).is_some() && anonymous.is_none() {
        return ReturnExpectation::Unknown;
    }
    let member = match &anonymous {
        Some(m) => Some(m),
        None => ctx.func.class_member(ctx.db, tree),
    };
    match member {
        Some(MemberItem::Constructor(_)) => ReturnExpectation::Void,
        Some(MemberItem::Method(m)) => match &m.return_type {
            None | Some(TypeRef::Primitive(vlie_def::PrimitiveType::Void)) => {
                ReturnExpectation::Void
            }
            Some(tr) => {
                let owner = super::resolve::enclosing_owner_type_id(ctx);
                // The method's own type parameters are in scope in its return
                // type, `S` in `<S> S make()`, as they are in its parameters.
                let method_tp_names: Vec<(&str, u16)> = m
                    .type_params
                    .iter()
                    .enumerate()
                    .map(|(i, tp)| (tp.name.as_str(), i as u16))
                    .collect();
                let ty = if anonymous.is_some() {
                    let own_owner = super::resolve::own_type_param_owner(ctx, m.name.as_str());
                    resolve_inner_signature_type(ctx, Some((&method_tp_names, own_owner)), tr)
                } else if method_tp_names.is_empty() {
                    resolve_type_ref_with_owner(ctx.db, ctx.fim(), tr, owner)
                } else {
                    let method_owner = super::resolve::own_type_param_owner(ctx, m.name.as_str());
                    let cls_tp = owner
                        .map(|o| vlie_hir::class_type_params(ctx.db, ctx.view, o))
                        .unwrap_or_default();
                    let cls_tp_names: Vec<(&str, u16)> = cls_tp
                        .iter()
                        .enumerate()
                        .map(|(i, tp)| (tp.name.as_str(), i as u16))
                        .collect();
                    crate::context::resolve_type_ref_with_type_params(
                        ctx.db,
                        ctx.fim(),
                        tr,
                        &method_tp_names,
                        method_owner,
                        owner.map(|o| (cls_tp_names.as_slice(), o)),
                    )
                };
                if matches!(ty.kind(ctx.db), TypeKind::Unit) {
                    ReturnExpectation::Void
                } else {
                    ReturnExpectation::Value(ty)
                }
            }
        },
        _ => ReturnExpectation::Unknown,
    }
}

/// The declared type of the Java field whose initializer is the body under
/// inference, or `None` for any other body.
fn java_field_type<'db>(ctx: &InferenceContext<'db>) -> Option<Type<'db>> {
    use vlie_def::MemberItem;
    if !matches!(ctx.fim().language, vlie_common::Language::Java) {
        return None;
    }
    // An anonymous or local class's field reads its type from its own
    // declaration, in the scopes of the class's other members.
    if ctx.func.inner_class(ctx.db).is_some() {
        let field = vlie_hir::inner_field_item(ctx.db, ctx.func)?;
        return Some(resolve_inner_signature_type(ctx, None, &field.type_ref));
    }
    let sf = ctx.db.lookup_file(ctx.func.file(ctx.db))?;
    // The initializer is the source's, so its target is the type the source
    // writes, which a processor plugin may have replaced for every other
    // reader: `@Getter(lazy = true)`'s field holds a holder, while its
    // initializer computes the declared value (ADR-0688).
    let tree = vlie_def::queries::item_tree(ctx.db, sf);
    let MemberItem::Field(field) = ctx.func.class_member(ctx.db, tree)? else {
        return None;
    };
    let owner = super::resolve::enclosing_owner_type_id(ctx);
    Some(resolve_type_ref_with_owner(
        ctx.db,
        ctx.fim(),
        &field.type_ref,
        owner,
    ))
}

fn lookup_param_types<'db>(ctx: &InferenceContext<'db>) -> Vec<InferTy<'db>> {
    use crate::context::resolve_type_ref_with_type_params;
    use vlie_def::{Item, MemberItem, TypeParam, navigate_class_item};
    let file_id = ctx.func.file(ctx.db);
    let Some(sf) = ctx.db.lookup_file(file_id) else {
        return Vec::new();
    };
    let tree = ctx.declarations(sf);
    let owner = super::resolve::enclosing_owner_type_id(ctx);

    // Navigate to the item — `item_loc.top_level` alone only names the
    // top-level class; a method of a *nested* class needs the full nesting
    // chain, or `cls.members.get(member_index)` below indexes into the wrong
    // (outer) class's member array entirely.
    let params: Option<Vec<InferTy<'db>>> = (|| {
        // A setter's parameter has its property's type.
        if let Some(property) = ctx.func.accessed_property(ctx.db, tree) {
            let ty = resolve_param_type_ref(ctx, owner, property.type_ref.as_ref()?);
            return Some(vec![InferTy::Resolved(ty)]);
        }
        let item_loc = ctx.func.item_loc(ctx.db)?;
        if item_loc.nesting.is_empty()
            && let Some(Item::Function(f)) = tree.items.get(item_loc.top_level as usize)
        {
            // Top-level function.
            // Build method-level type param names for resolution.
            let method_tp_names: Vec<(&str, u16)> = f
                .type_params
                .iter()
                .enumerate()
                .map(|(i, tp)| (tp.name.as_str(), i as u16))
                .collect();
            let method_owner = super::resolve::own_type_param_owner(ctx, f.name.as_str());
            // Class-level type param names for enclosing resolution.
            let cls_tp_arc = owner
                .map(|o| vlie_hir::class_type_params(ctx.db, ctx.view, o))
                .unwrap_or_default();
            let cls_tp_names_owned: Vec<(String, u16)> = cls_tp_arc
                .iter()
                .enumerate()
                .map(|(i, tp)| (tp.name.to_string(), i as u16))
                .collect();
            let cls_tp_names: Vec<(&str, u16)> = cls_tp_names_owned
                .iter()
                .map(|(s, i)| (s.as_str(), *i))
                .collect();
            // Carried through whenever an enclosing class exists at all, not
            // only when it has type parameters of its own — a param/return
            // type referencing a *nested* type of that class (`OfEntries` in
            // `Maps.OfEntries<K, V, M>`, used bare from a method inside
            // `Maps`) needs the owner for nested-type lookup below
            // regardless of whether `Maps` itself is generic.
            let enclosing: crate::context::EnclosingTypeParams<'_, 'db> =
                owner.map(|o| (cls_tp_names.as_slice(), o));
            return Some(
                f.params
                    .iter()
                    .map(|p| {
                        let ty = if method_tp_names.is_empty() {
                            resolve_param_type_ref(ctx, owner, &p.type_ref)
                        } else {
                            resolve_type_ref_with_type_params(
                                ctx.db,
                                ctx.fim(),
                                &p.type_ref,
                                &method_tp_names,
                                method_owner,
                                enclosing,
                            )
                        };
                        InferTy::Resolved(ty)
                    })
                    .collect(),
            );
        }
        let cls = navigate_class_item(tree, item_loc)?;
        // A method or constructor of an anonymous or local class takes its
        // parameters from its own declaration; `member_index` names the
        // method that declares the class.
        let inner = vlie_hir::inner_member_item(ctx.db, ctx.func);
        let member = match &inner {
            Some(m) => m,
            None if ctx.func.inner_class(ctx.db).is_some() => return None,
            // A Kotlin class's initialization body takes the parameters of
            // its primary constructor, which the item tree lists first.
            None if ctx.func.owner(ctx.db) == vlie_hir::BodyOwner::ClassInit => {
                cls.members.first()?
            }
            None => cls
                .members
                .get(ctx.func.signature_member(ctx.db)? as usize)?,
        };
        let (param_refs, method_type_params): (&[vlie_def::ParamItem], &[TypeParam]) = match member
        {
            MemberItem::Method(m) => (&m.params, &m.type_params),
            MemberItem::Constructor(c) => (&c.params, &c.type_params),
            _ => return None,
        };
        // Build method-level type param names for resolution.
        let method_tp_names: Vec<(&str, u16)> = method_type_params
            .iter()
            .enumerate()
            .map(|(i, tp)| (tp.name.as_str(), i as u16))
            .collect();
        let method_name = member
            .type_param_owner_name()
            .unwrap_or(vlie_def::CONSTRUCTOR_NAME);
        let method_owner = super::resolve::own_type_param_owner(ctx, method_name);
        // Class-level type param names for enclosing resolution.
        let cls_tp_arc = owner
            .map(|o| vlie_hir::class_type_params(ctx.db, ctx.view, o))
            .unwrap_or_default();
        let cls_tp_names_owned: Vec<(String, u16)> = cls_tp_arc
            .iter()
            .enumerate()
            .map(|(i, tp)| (tp.name.to_string(), i as u16))
            .collect();
        let cls_tp_names: Vec<(&str, u16)> = cls_tp_names_owned
            .iter()
            .map(|(s, i)| (s.as_str(), *i))
            .collect();
        // Carried through whenever an enclosing class exists at all, not
        // only when it has type parameters of its own — a param/return type
        // referencing a *nested* type of that class needs the owner for
        // nested-type lookup regardless of whether it's itself generic.
        let enclosing: crate::context::EnclosingTypeParams<'_, 'db> =
            owner.map(|o| (cls_tp_names.as_slice(), o));
        Some(
            param_refs
                .iter()
                .map(|p| {
                    let ty = if inner.is_some() {
                        resolve_inner_signature_type(
                            ctx,
                            Some((&method_tp_names, method_owner)),
                            &p.type_ref,
                        )
                    } else if method_tp_names.is_empty() {
                        resolve_param_type_ref(ctx, owner, &p.type_ref)
                    } else {
                        resolve_type_ref_with_type_params(
                            ctx.db,
                            ctx.fim(),
                            &p.type_ref,
                            &method_tp_names,
                            method_owner,
                            enclosing,
                        )
                    };
                    InferTy::Resolved(ty)
                })
                .collect(),
        )
    })();

    params.unwrap_or_default()
}

/// A type in the signature of `ctx.func`, a member of an anonymous or local
/// class, as its scopes name it (JLS 6.3): a method's own type parameters
/// `own` (owned by `own_owner`) first, then the class's own type parameters
/// and member types, inherited ones included, and those of the classes
/// around it in the body (`resolve::inner_signature_type_name`), then the
/// type parameters of the method that declares the class, then the
/// enclosing class's, which a static declaring
/// method shuts out (JLS 8.1.3). One extra scope is all the resolver takes,
/// so a generic inner method sees the declaring method's parameters and not
/// the class's, which then stay unresolved. A field passes no `own`.
pub(super) fn resolve_inner_signature_type<'db>(
    ctx: &InferenceContext<'db>,
    own: Option<(&[(&str, u16)], TypeId<'db>)>,
    type_ref: &vlie_def::TypeRef,
) -> Type<'db> {
    use vlie_def::MemberItem;
    let owner = super::resolve::enclosing_owner_type_id(ctx);
    let declaring = ctx.db.lookup_file(ctx.func.file(ctx.db)).and_then(|sf| {
        match ctx.func.class_member(ctx.db, ctx.declarations(sf)) {
            Some(MemberItem::Method(m)) => Some(m.clone()),
            _ => None,
        }
    });
    let declaring_names: Vec<(&str, u16)> = declaring
        .as_ref()
        .map(|m| {
            m.type_params
                .iter()
                .enumerate()
                .map(|(i, tp)| (tp.name.as_str(), i as u16))
                .collect()
        })
        .unwrap_or_default();
    let declaring_owner = super::resolve::declaring_method_type_param_owner(
        ctx,
        declaring
            .as_ref()
            .map_or(vlie_def::CONSTRUCTOR_NAME, |m| m.name.as_str()),
    );
    let static_context = declaring
        .as_ref()
        .is_some_and(|m| m.modifiers.contains(vlie_def::Modifiers::STATIC));
    let cls_tp = owner
        .filter(|_| !static_context)
        .map(|o| vlie_hir::class_type_params(ctx.db, ctx.view, o))
        .unwrap_or_default();
    let cls_names: Vec<(&str, u16)> = cls_tp
        .iter()
        .enumerate()
        .map(|(i, tp)| (tp.name.as_str(), i as u16))
        .collect();
    // The class's own scope, its member types inherited ones included, and
    // those of the local and anonymous classes around it.
    let class_scope = |name: &str| super::resolve::inner_signature_type_name(ctx, name);
    match own {
        Some((own, own_owner)) if !own.is_empty() => {
            crate::context::resolve_type_ref_with_type_params_scoped(
                ctx.db,
                ctx.fim(),
                type_ref,
                own,
                own_owner,
                Some((declaring_names.as_slice(), declaring_owner)),
                Some(&class_scope),
            )
        }
        _ => crate::context::resolve_type_ref_with_type_params_scoped(
            ctx.db,
            ctx.fim(),
            type_ref,
            &declaring_names,
            declaring_owner,
            owner.map(|o| (cls_names.as_slice(), o)),
            Some(&class_scope),
        ),
    }
}

/// Resolve a parameter's declared `TypeRef`, preferring a nested type of the
/// enclosing class `owner` (JLS §6.5.5) — including one used as a *type
/// argument* (`List<Worker> threads`'s `Worker`) — before falling back to
/// ordinary import-based resolution. See `resolve::resolve_member_type_ref`,
/// which this mirrors for a signature's own parameter list.
fn resolve_param_type_ref<'db>(
    ctx: &InferenceContext<'db>,
    owner: Option<TypeId<'db>>,
    type_ref: &vlie_def::TypeRef,
) -> Type<'db> {
    resolve_type_ref_with_owner(ctx.db, ctx.fim(), type_ref, owner)
}

/// The set of type-parameter names in scope for the function under inference —
/// the method's own type parameters plus those of the enclosing class. Used to
/// avoid mistaking a type-variable reference (`T`) for an unresolvable type when
/// reporting [`UnresolvedTypeRef`](vlie_common::DiagnosticKind::UnresolvedTypeRef).
pub(super) fn in_scope_type_param_names<'db>(
    ctx: &InferenceContext<'db>,
) -> rustc_hash::FxHashSet<smol_str::SmolStr> {
    use vlie_def::{Item, MemberItem};
    let mut names = rustc_hash::FxHashSet::default();
    let Some(sf) = ctx.db.lookup_file(ctx.func.file(ctx.db)) else {
        return names;
    };
    let tree = ctx.declarations(sf);
    let Some(item_loc) = ctx.func.item_loc(ctx.db) else {
        return names;
    };
    let mut add = |params: &[vlie_def::TypeParam]| {
        names.extend(
            params
                .iter()
                .map(|tp| smol_str::SmolStr::new(tp.name.as_str())),
        );
    };
    // The class's type parameters and those of every class enclosing it.
    if let Some(Item::Class(top)) = tree.items.get(item_loc.top_level as usize) {
        let mut cls: &vlie_def::ClassItem = top;
        add(&cls.type_params);
        for &idx in item_loc.nesting.iter() {
            let Some(MemberItem::Nested(inner)) = cls.members.get(idx as usize) else {
                break;
            };
            cls = inner;
            add(&cls.type_params);
        }
    }
    if let Some(f) = ctx.func.signature_function(ctx.db, tree) {
        add(&f.type_params);
    }
    if let Some(property) = ctx.func.accessed_property(ctx.db, tree) {
        add(&property.type_params);
    }
    // A method of an anonymous or local class declares its own, inside the
    // declaring method's (`public <T extends Annotation> T getAnnotation(..)`
    // in an anonymous `AnnotatedElement`), and so does each such method a
    // class around the body is declared in.
    let mut func = Some(ctx.func);
    while let Some(f) = func {
        match vlie_hir::inner_member_item(ctx.db, f) {
            Some(vlie_def::MemberItem::Method(inner)) => add(&inner.type_params),
            Some(vlie_def::MemberItem::Constructor(inner)) => add(&inner.type_params),
            _ => {}
        }
        func = f.inner_step(ctx.db).map(|_| f.parent(ctx.db));
    }
    names
}

/// The declared return type of the Kotlin function under inference, resolved
/// against the item tree. `None` when there is no explicit return type (Kotlin
/// infers it), the function is Java, an anonymous-class method, or the resolved
/// type is `Unit`/`Error`. Used for the return-position `K12002` check.
pub(super) fn kotlin_declared_return_ty<'db>(ctx: &InferenceContext<'db>) -> Option<Type<'db>> {
    if matches!(ctx.fim().language, vlie_common::Language::Java)
        || ctx.func.inner_class(ctx.db).is_some()
    {
        return None;
    }
    let sf = ctx.db.lookup_file(ctx.func.file(ctx.db))?;
    let tree = ctx.declarations(sf);
    let tr = ctx.func.function_item(ctx.db, tree)?.return_type.as_ref()?;
    let ty = resolve_type_ref_impl(ctx.db, ctx.fim(), tr);
    if matches!(ty.kind(ctx.db), TypeKind::Unit | TypeKind::Error) {
        return None;
    }
    Some(ty)
}

/// Emit `K12002` `NullForNonNullType` when `value` is a `null` **literal**
/// returned (via `return null` or a `= null` expression body) where the Kotlin
/// function declares a non-null return type. Shares the literal-null soundness
/// argument with the `let_binding_type` initializer check: a literal `null` is
/// unconditionally null and can never be narrowed, so there is no false positive.
pub(super) fn maybe_emit_null_return<'db>(
    ctx: &mut InferenceContext<'db>,
    value: vlie_hir::ExprId<'db>,
) {
    let Some(expected) = kotlin_declared_return_ty(ctx) else {
        return;
    };
    if expected.nullability(ctx.db) != Nullability::NotNull {
        return;
    }
    if !matches!(
        ctx.bwsm.body.exprs[value],
        vlie_hir::Expr::Literal(vlie_hir::Literal {
            kind: vlie_hir::LiteralKind::Null
        })
    ) {
        return;
    }
    let range = ctx.expr_diagnostic_range(value);
    let want = ctx.type_printer().display_type(expected);
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::KNullForNonNullType,
            range,
            [smol_str::SmolStr::new(&want)],
        ));
}

/// Emit `K46001` `KPlatformTypeCoercion` when `value`'s inferred type is a
/// Java platform type (`Unknown` nullability) returned where the Kotlin
/// function declares a non-null return type — the return-position
/// counterpart of the `let_binding_type` initializer check.
pub(super) fn maybe_emit_return_platform_coercion<'db>(
    ctx: &mut InferenceContext<'db>,
    value: vlie_hir::ExprId<'db>,
    value_ty: &InferTy<'db>,
) {
    let Some(expected) = kotlin_declared_return_ty(ctx) else {
        return;
    };
    if expected.nullability(ctx.db) != Nullability::NotNull {
        return;
    }
    let InferTy::Resolved(actual) = value_ty else {
        return;
    };
    if actual.nullability(ctx.db) != Nullability::Unknown {
        return;
    }
    if !super::flow::platform_coercion_checked(ctx) {
        return;
    }
    let label = ctx.type_printer().display_type(*actual);
    let range = ctx.expr_diagnostic_range(value);
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::KPlatformTypeCoercion,
            range,
            [smol_str::SmolStr::new(&label)],
        ));
}

/// Walk the entire function body, filling `ctx.in_progress` with inferred types.
pub(crate) fn walk_body<'db>(ctx: &mut InferenceContext<'db>) {
    // Initialize param types from the function signature in the item tree.
    let sig_param_types = lookup_param_types(ctx);
    let params: Vec<_> = ctx.bwsm.body.params.to_vec();
    for (pat_id, sig_ty) in params.iter().zip(sig_param_types.iter()) {
        infer_pat(ctx, *pat_id, sig_ty.clone());
    }
    // Params beyond the signature (shouldn't happen in well-formed code) get a fresh Var.
    for pat_id in params.iter().skip(sig_param_types.len()) {
        let ty = ctx.table.fresh_var();
        infer_pat(ctx, *pat_id, ty);
    }

    // Resolve the declared return expectation for the `return`-value checks.
    ctx.fn_return = lookup_return_expectation(ctx);

    // Set up expected return type context. A Java field's initializer, its
    // body, is in an assignment context whose target is the field's type
    // (JLS 8.3.2), which a poly expression there types against.
    let return_ty = ctx.return_ty.clone();
    let field_ty = java_field_type(ctx);
    ctx.push_expected(Some(
        field_ty
            .map(vlie_types::InferTy::Resolved)
            .unwrap_or_else(|| return_ty.clone()),
    ));
    // The target of every `return` in the body, on its own stack because a
    // Java block hides the expected type from its statements (`Expr::Block`).
    // A Java `return` value is in an assignment context whose target is the
    // method's *declared* return type (JLS §14.17). `ctx.return_ty` is not
    // that: it is an inference variable unified with each returned value, so
    // it is unbound before the first `return` and afterwards holds whatever
    // that `return` produced.
    let return_target = match &ctx.fn_return {
        crate::context::ReturnExpectation::Value(ty)
            if matches!(ctx.fim().language, vlie_common::Language::Java) =>
        {
            vlie_types::InferTy::Resolved(*ty)
        }
        _ => return_ty.clone(),
    };
    ctx.push_return_target(Some(return_target));

    // Infer the body expression (if present).
    if let Some(body_expr) = ctx.bwsm.body.body_expr {
        // K12002: `fun g(): T = null` — a null-literal expression body against a
        // non-null declared return type.
        maybe_emit_null_return(ctx, body_expr);
        let inferred = infer_expr(ctx, body_expr);
        // K46001: `fun g(): T = platformValue` — a platform-typed expression
        // body against a non-null declared return type.
        maybe_emit_return_platform_coercion(ctx, body_expr, &inferred);
        if let Some(field_ty) = field_ty {
            super::flow::check_java_assignment(
                ctx,
                body_expr,
                &inferred,
                &vlie_types::InferTy::Resolved(field_ty),
            );
        }
        ctx.table.unify(inferred, return_ty);
    }

    ctx.pop_return_target();
    ctx.pop_expected();

    // Phase 2: resolve deferred lambdas (up to 2 passes each).
    let deferred = std::mem::take(&mut ctx.deferred_lambdas);
    for mut deferred_lambda in deferred {
        if deferred_lambda.visit_count < 2 {
            deferred_lambda.visit_count += 1;
            ctx.refinements.save_top();
            ctx.refinements.replace_top(deferred_lambda.refinements);
            infer_lambda_deferred(ctx, deferred_lambda.expr_id);
            ctx.refinements.restore_saved();
        }
        // K10006: even after Phase 2, a deferred lambda's own type may never
        // have been unified with a concrete `Function`/SAM type (the
        // enclosing call itself never got fixed, or the lambda really is
        // unreachable from any inferable context). Its parameters were bound
        // to fresh `InferenceTable` vars in `schedule_lambda`'s case C — check
        // each one for zero bounds (never unified, no lower/upper bound) and
        // report per parameter. Case A/B lambdas never defer, so they never
        // reach this check.
        report_unresolved_deferred_params(ctx, deferred_lambda.expr_id);
    }

    // Every lambda is typed for good now, so each is checked once against
    // its target function type.
    if matches!(ctx.fim().language, vlie_common::Language::Java) {
        super::func::check_java_lambda_congruence(ctx);
        super::functional::check_java_functional_exprs(ctx);
    }
}

/// K10006 `CannotInferParameterType`: report every parameter of a deferred
/// lambda whose inference variable is still wholly unconstrained after both
/// Phase 2 passes. Kotlin-only: a Java lambda reaching case C at all (rather
/// than case A/B with the target functional-interface type) means the
/// enclosing expression itself already carries its own diagnostic for the
/// missing type context (e.g. `J10004 CannotInferLocalVariableType` for
/// `var v = (x, y) -> x + y`, a poly lambda with no target type) — Java has
/// no per-parameter counterpart to `K10006`, and using the Kotlin code for a
/// Java file would be a diagnostic-catalog mismatch on top of the
/// duplication.
///
/// Conservative: skipped entirely when the lambda is a direct argument of a
/// call on a receiver whose type has an unknown part, or of a call whose
/// callee never resolved (`xs.map { x -> x + 1 }` where `map` itself is an
/// unresolved reference) — that call already carries its own
/// unresolved-reference diagnostic, and the callee's failure, not a genuine
/// inference gap, is why no function/SAM type ever reached the lambda's
/// parameters. Reporting both would double up on one root cause.
fn report_unresolved_deferred_params<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: vlie_hir::ExprId<'db>,
) {
    if !matches!(
        ctx.fim().language,
        vlie_common::Language::Kotlin | vlie_common::Language::KotlinScript
    ) {
        return;
    }
    let vlie_hir::Expr::Lambda { params, .. } = ctx.bwsm.body.exprs[expr_id].clone() else {
        return;
    };
    if is_argument_of_unknown_call(ctx, expr_id) {
        return;
    }
    for pat_id in params.iter().copied() {
        let vlie_hir::Pat::Bind { binding, .. } = ctx.bwsm.body.pats[pat_id].clone() else {
            continue;
        };
        let Some(ty) = ctx.binding_types.get(&binding).cloned() else {
            continue;
        };
        let name = ctx.bwsm.body.bindings[binding].name.clone();
        // A destructuring lambda parameter (`{ (a, b) -> ... }`) lowers to a
        // synthetic `$destructuredN` binding (see `lower_kt_lambda_param`) —
        // never a name the source actually spells, so it must not leak into a
        // user-facing message. Its individual components (`a`, `b`) are
        // themselves plain `Stmt::Let` bindings, not lambda parameters, so
        // they are out of this check's scope entirely.
        if name.starts_with('$') {
            continue;
        }
        if ctx.table.is_wholly_unconstrained(&ty) {
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::with_args(
                    vlie_common::DiagnosticKind::KCannotInferParameterType,
                    ctx.pat_range(pat_id),
                    [name],
                ));
        }
    }
}

/// Whether `expr_id` is one of the direct arguments of a `Call` expression
/// whose callee never resolved, or whose receiver's type has an unknown
/// part. A linear scan of the (small, per-function) body's expressions — HIR
/// bodies carry no parent pointers, so this is the simplest way to find the
/// call, and function bodies are small enough that the scan cost is
/// negligible next to the rest of the walk.
fn is_argument_of_unknown_call<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: vlie_hir::ExprId<'db>,
) -> bool {
    for (call_id, expr) in ctx.bwsm.body.exprs.iter() {
        let vlie_hir::Expr::Call { receiver, args, .. } = expr else {
            continue;
        };
        if !args.contains(&expr_id) {
            continue;
        }
        if let Some(receiver) = *receiver
            && let InferTy::Resolved(ty) = ctx.expr_ty(receiver)
            && ty.has_error(ctx.db)
        {
            return true;
        }
        return !matches!(ctx.in_progress.call_resolutions.get(call_id), Some(Some(_)));
    }
    false
}
