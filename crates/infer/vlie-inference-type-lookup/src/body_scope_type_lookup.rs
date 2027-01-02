// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolves types and classifier values in the current body and its enclosing scopes.

use smol_str::SmolStr;
use vlie_hir_queries::ExprId;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_type_model::{CaptureSite, InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::utils::object_type;

/// Bound recursive type traversals and body alias expansions against
/// pathologically nested or cyclic types.
use vlie_inference_context::utils::CaptureMode;
use vlie_inference_receiver_lookup::visible_type_closure::consumer_visible_type;
use vlie_inference_type_attribution::member_type_projection::CaptureProjector;
use vlie_inference_type_attribution::member_type_projection::ClassifierValue;
use vlie_inference_type_attribution::member_type_projection::Narrower;
use vlie_inference_type_attribution::member_type_projection::body_is_static;
use vlie_inference_type_attribution::member_type_projection::body_scope_type_name_in;
use vlie_inference_type_attribution::member_type_projection::check_top_level_visible_at;
use vlie_inference_type_attribution::member_type_projection::declared_instance_method;
use vlie_inference_type_attribution::member_type_projection::declares_or_inherits;
use vlie_inference_type_attribution::member_type_projection::declaring_method_type_param_owner;
use vlie_inference_type_attribution::member_type_projection::enclosing_owner_type_id;
use vlie_inference_type_attribution::member_type_projection::enum_constant_member;
use vlie_inference_type_attribution::member_type_projection::erroneous_class;
use vlie_inference_type_attribution::member_type_projection::first_superclass;
use vlie_inference_type_attribution::member_type_projection::identity_class_type;
use vlie_inference_type_attribution::member_type_projection::inherited_enclosing_type;
use vlie_inference_type_attribution::member_type_projection::invocation_capture;
use vlie_inference_type_attribution::member_type_projection::is_instance_member;
use vlie_inference_type_attribution::member_type_projection::is_kotlin_source;
use vlie_inference_type_attribution::member_type_projection::kotlin_property_mutability;
use vlie_inference_type_attribution::member_type_projection::member_is_value;
use vlie_inference_type_attribution::member_type_projection::report_inaccessible_member_at;
use vlie_inference_type_attribution::member_type_projection::stability_class_shape;
use vlie_inference_type_attribution::member_type_projection::supertypes_fully_resolved;
use vlie_inference_type_attribution::member_type_projection::type_id_extends;
use vlie_inference_type_attribution::member_type_projection::type_id_extends_cached;
use vlie_inference_type_attribution::member_type_projection::type_parameters;
use vlie_inference_type_attribution::member_type_projection::type_ref_mentions_name;

/// The enclosing types a member of `owner` read through `receiver` takes the
/// arguments of the classes enclosing `owner` from: the receiver's own, so
/// `setFirst(1)` on an `Outer<String>.Inner` meets `String`, and, for a
/// member it inherits from an inner supertype, the one that supertype has.
#[derive(Clone, Copy, Default)]
pub struct EnclosingTypes<'db>([Option<Type<'db>>; 2]);

impl<'db> EnclosingTypes<'db> {
    pub fn of(ctx: &InferenceContext<'db>, owner: TypeId<'db>, receiver: Type<'db>) -> Self {
        let own = match receiver.kind(ctx.db) {
            TypeKind::Applied { outer, .. } => *outer,
            _ => None,
        };
        Self([own, inherited_enclosing_type(ctx, owner, receiver)])
    }

    /// `ty`, a type the member declares, with each type parameter of an
    /// enclosing class replaced by its argument.
    pub fn substitute(self, db: &'db dyn vlie_salsa::Db, ty: Type<'db>) -> Type<'db> {
        self.0.into_iter().fold(ty, |ty, outer| {
            vlie_inference_context::context::substitute_enclosing(db, outer, ty)
        })
    }
}

/// `tid`, named by its simple name without arguments in the body, as a type:
/// an inner class takes its enclosing type from the class around the body
/// that has it as a member (see [`vlie_inference_context::context::enclosing_type_of`]), the
/// local or anonymous class whose method the body is first.
pub fn bare_class_type_in_body<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    nullability: Nullability,
) -> Type<'db> {
    // JLS 4.8: a generic inner class named raw (without type arguments) has an
    // erased enclosing type (`Outer.Inner`), whereas a non-generic inner class
    // of a generic outer keeps its parameterized enclosing type (`Outer<E>.Inner`).
    let is_raw_generic = !vlie_hir_queries::class_type_params(ctx.db, ctx.view, tid).is_empty();
    let outer = if is_raw_generic {
        vlie_type_hierarchy::supertypes::erased_enclosing(ctx.db, ctx.view, tid)
    } else {
        vlie_inference_context::context::enclosing_type_of(
            ctx.db,
            ctx.view,
            tid,
            None,
            innermost_class(ctx),
        )
    };
    vlie_inference_context::context::class_type(ctx.db, tid, Box::new([]), outer, nullability)
}

/// What the simple type name `name`, written in the body, names when no local
/// class or type variable of the method does: javac's `Resolve.findType` walk
/// over the classes around the body, innermost first. In each class a member
/// type it declares comes first, then its own type variable, then a member
/// type it inherits, so `Item` inside
/// `class Box<Item>` is the type variable beside a class `Item` the package
/// or an import names (JLS 6.4.1). `at` is where the name is written; see
/// [`local_class_type_id`]. When no lexical classifier is found, the caller
/// resolves the complete written type through the file's imports and package.
pub fn body_scope_type_name<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
    at: Option<rowan::TextSize>,
) -> Option<vlie_inference_context::context::BodyTypeName<'db>> {
    body_scope_type_name_in(ctx, type_parameters(ctx), name, at, false)
}

/// Whether everything a value of type `ty` may be is known: a primitive type,
/// a class whose supertypes resolve, or a type variable or an intersection
/// all of whose bounds are such.
pub fn bounds_fully_resolved<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    let mut pending = vec![ty];
    let mut seen: rustc_hash::FxHashSet<Type<'db>> = rustc_hash::FxHashSet::default();
    while let Some(ty) = pending.pop() {
        if !seen.insert(ty) {
            continue;
        }
        match ty.kind(ctx.db) {
            TypeKind::Primitive(_) => {}
            TypeKind::Applied { .. } if supertypes_fully_resolved(ctx, ty) => {}
            TypeKind::Intersection(parts) => pending.extend(parts.iter().copied()),
            TypeKind::TypeParam { owner, index } => {
                let bounds = vlie_type_hierarchy::declared_bounds::declared_bounds_as_written(
                    ctx.db, ctx.view, *owner, *index,
                );
                match bounds {
                    Some(bounds) => pending.extend(bounds),
                    None => return false,
                }
            }
            _ => return false,
        }
    }
    true
}

/// K04002 (Java: J04001) for a use of the Kotlin top-level function or
/// property at `item_index` of `file` that its visibility hides from the
/// code under inference. A private one is visible only in its own file
/// (REQ-2527), so Java, which reaches it as a private static member of the
/// file's facade, never sees it. Kotlin code sees an internal one from its
/// own module and that module's friends, and Java from anywhere, as the
/// class file has it public. Kotlin names the file the declaration is in,
/// and Java the facade class.
pub fn check_top_level_visible<'db>(
    ctx: &mut InferenceContext<'db>,
    file: vlie_core::FileId,
    item_index: u32,
    expr_id: ExprId<'db>,
) {
    let range = ctx.access_range(expr_id);
    check_top_level_visible_at(ctx, file, item_index, range);
}

/// Records that the expression names the class `tid`, and types it.
pub fn class_name_type<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    tid: TypeId<'db>,
) -> InferTy<'db> {
    ctx.in_progress.record_type_name(expr_id, tid);
    if erroneous_class(ctx, tid) {
        return ctx.error_ty();
    }
    InferTy::Resolved(Type::new(
        ctx.db,
        TypeKind::Applied {
            base: tid,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    ))
}

/// Classify the classifier `tid` used as a value, read through the
/// compilation view `ctx.view`.
///
/// - `kotlin.Unit` is the one builtin declared `object`; the builtin table
///   models it as a `Class`, so it is identified by name.
/// - An object or companion object is a value by itself.
/// - A class, interface, enum class, or annotation class is a value only through
///   its companion object, which the declaration reports uniformly for source
///   (item tree), bytecode (Kotlin metadata), and builtin types. Absence is
///   concluded only when the declaration is fully known.
pub fn classify_classifier_value<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
) -> ClassifierValue<'db> {
    use vlie_declaration_types::{CompanionFact, DeclKind};
    if tid.is(ctx.db, vlie_salsa::WellKnownType::KotlinUnit) {
        return ClassifierValue::Object;
    }
    let decl = ctx.type_decl(tid);
    match decl.kind(ctx.db) {
        DeclKind::Object | DeclKind::CompanionObject => ClassifierValue::Object,
        DeclKind::Class
        | DeclKind::Interface
        | DeclKind::FunInterface
        | DeclKind::Enum
        | DeclKind::AnnotationDecl
        | DeclKind::ValueClass
        | DeclKind::Record => match decl.companion_fact(ctx.db) {
            CompanionFact::Declared(name) => ClassifierValue::Companion(
                vlie_declaration_index::declared_nested_type_id_in(
                    ctx.db,
                    ctx.view,
                    tid,
                    name.as_str(),
                )
                .unwrap_or(tid),
            ),
            CompanionFact::Absent => ClassifierValue::NoCompanion,
            CompanionFact::Unknown => ClassifierValue::Unknown,
        },
        DeclKind::Error => ClassifierValue::Unknown,
    }
}

/// Collect rigid type param owners.
pub fn collect_rigid_type_param_owners<'db>(
    ctx: &InferenceContext<'db>,
) -> rustc_hash::FxHashSet<TypeId<'db>> {
    let mut out: rustc_hash::FxHashSet<TypeId<'db>> =
        vlie_name_resolution::enclosing_type_ids(ctx.db, ctx.func)
            .into_iter()
            .collect();
    // Walk the full chain from `ctx.func` out through every enclosing inner
    // body to the outermost item-tree declaration, registering each generic
    // method, constructor, or property owner and each enclosing local class.
    for body_func in std::iter::successors(Some(ctx.func), |f| {
        f.inner_step(ctx.db).map(|_| f.parent(ctx.db))
    }) {
        if let Some((_, owner)) =
            vlie_type_hierarchy::declared_bounds::function_type_params(ctx.db, body_func)
        {
            out.insert(owner);
        }
        if let Some(vlie_hir_queries::InnerClass::Local(idx)) = body_func.inner_class(ctx.db) {
            let decl = vlie_hir_queries::declaring_function(ctx.db, body_func);
            let body = &vlie_hir_queries::function_body(ctx.db, decl).body;
            out.extend(vlie_hir_queries::local_class_type_id(
                ctx.db, body, decl, idx,
            ));
        }
    }
    out
}

/// The item-tree declared classes enclosing `ctx.func`, innermost first, each
/// with its identity type arguments. Empty at file scope.
pub fn declared_enclosing_classes<'db>(ctx: &InferenceContext<'db>) -> Vec<Type<'db>> {
    let Some(declared) = enclosing_owner_type_id(ctx) else {
        return Vec::new();
    };
    let fqn = declared.fqn(ctx.db);
    let DeclOrigin::Source(file) = declared.origin(ctx.db) else {
        return Vec::new();
    };
    (1..=fqn.class_path.len())
        .rev()
        .map(|len| {
            let prefix = FqName::new(
                fqn.package.clone(),
                fqn.class_path[..len].to_vec().into_boxed_slice(),
            );
            let tid = TypeId::new(ctx.db, DeclOrigin::Source(file), prefix);
            identity_class_type(ctx, tid)
        })
        .collect()
}

/// The first type of `start`'s supertype closure, `start` itself first, that
/// declares an instance method `name` of `arity` parameters, with that
/// method's parameter types.
pub fn declaring_type_of<'db>(
    ctx: &InferenceContext<'db>,
    start: TypeId<'db>,
    name: &str,
    arity: usize,
) -> Option<(TypeId<'db>, Box<[vlie_item_tree::TypeRef]>)> {
    let mut seen: rustc_hash::FxHashSet<TypeId<'db>> = rustc_hash::FxHashSet::default();
    let mut queue = std::collections::VecDeque::from([start]);
    while let Some(t) = queue.pop_front() {
        if !seen.insert(t) {
            continue;
        }
        if let Some(params) = declared_instance_method(ctx, t, name, arity) {
            return Some((t, params));
        }
        queue.extend(ctx.supertypes_of(t).iter());
    }
    None
}

/// Whether the Kotlin name `name`, written at `at`, denotes several classes or
/// typealiases of one scope, none of which hides the others.
pub fn denotes_several_classifiers<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
    at: Option<rowan::TextSize>,
) -> bool {
    let parameters = type_parameters(ctx).for_qualifier();
    !vlie_inference_context::utils::is_java(ctx)
        && body_scope_type_name_in(ctx, parameters, name, at, false).is_none()
        && vlie_declarations_kotlin::classifier_in_declaration_scope(
            ctx.db,
            vlie_declaration_index::TypeScope::in_classes(ctx.db, ctx.fim().file, &[]),
            &vlie_item_tree::TypeRef::named([], vlie_item_tree::Name::new(name)),
        ) == Some(vlie_declarations_kotlin::ClassifierLookup::Ambiguous)
}

/// Return the type of the enclosing class (for `this` expressions).
pub fn enclosing_class_type<'db>(ctx: &InferenceContext<'db>) -> Type<'db> {
    if let Some(ty) = inner_class_type(ctx, ctx.func) {
        return ty;
    }
    match enclosing_owner_type_id(ctx) {
        Some(tid) => Type::new(
            ctx.db,
            TypeKind::Applied {
                base: tid,
                args: Box::new([]),
                outer: None,
            },
            vlie_type_model::Nullability::NotNull,
        ),
        None => object_type(ctx.db, ctx.view),
    }
}

/// Like [`enclosing_class_type`], but supplies the enclosing class's own
/// declared type parameters as identity placeholders
/// (`TypeParam { owner, index }`) instead of leaving them empty.
///
/// [`enclosing_class_type`]'s always-empty args are fine for `this`
/// expression typing (a raw/erased "this" is an existing, accepted
/// simplification), but wrong as input to `parameterized_supertypes`'s
/// substitution walk: for a *generic* enclosing class, an empty arg list
/// desyncs that walk's positional zip between the class's own type
/// parameters and its arguments at the very first hop, degrading every
/// substituted type downstream — even a supertype that itself declares no
/// type parameters at all, breaking a bare reference to *any* inherited
/// member from within a generic class regardless of whether that member's
/// own type involves generics.
pub fn enclosing_class_type_with_identity_args<'db>(ctx: &InferenceContext<'db>) -> Type<'db> {
    // Anonymous classes can't declare their own type parameters, so the plain
    // (empty-args) enclosing type is already correct for them.
    if ctx.func.inner_class(ctx.db).is_some() {
        return enclosing_class_type(ctx);
    }
    let Some(tid) = enclosing_owner_type_id(ctx) else {
        return enclosing_class_type(ctx);
    };
    identity_class_type(ctx, tid)
}

/// The superclass a named class's own `extends` clause gives it, as the
/// class's own type sees it: `super` in `SwitchImpl<T, S> extends
/// ExprImpl<T>` is an `ExprImpl<T>` whose `T` is `SwitchImpl`'s, which the
/// clause names but the file's imports alone can't resolve. The class is
/// the one the class's declaration resolves its clause to, in the scope the
/// clause is written in, where a member type of an enclosing class shadows
/// the package's type of the name (JLS 6.4.1): `Impl extends Base<String>`
/// nested in `Defs` beside a `Base` of the package extends `Defs.Base`. A
/// clause whose class the supertypes don't reach keeps the type the clause
/// resolves to.
pub fn enclosing_named_superclass_type<'db>(ctx: &InferenceContext<'db>) -> Type<'db> {
    let file_id = ctx.func.file(ctx.db);
    let Some(sf) = ctx.db.lookup_file(file_id) else {
        return object_type(ctx.db, ctx.view);
    };
    let tree = ctx.declarations(sf);
    let owner = enclosing_owner_type_id(ctx);
    let Some(written) = ctx
        .func
        .item_loc(ctx.db)
        .and_then(|loc| vlie_declaration_index::navigate_class_item(tree, loc))
        .and_then(|cls| cls.superclass.as_ref())
        .map(|tr| {
            vlie_inference_context::context::resolve_type_ref_with_owner(
                ctx.db,
                ctx.fim(),
                tr,
                owner,
            )
        })
    else {
        // The declaration also supplies implicit superclasses, including
        // Enum<E> for an enum E without an extends clause (JLS 8.9).
        return first_superclass(ctx, enclosing_class_type_with_identity_args(ctx));
    };
    let base = owner
        .and_then(|owner| ctx.supertypes_of(owner).superclass)
        .or_else(|| match written.kind(ctx.db) {
            TypeKind::Applied { base, .. } => Some(*base),
            _ => None,
        });
    let Some(base) = base else {
        return written;
    };
    vlie_type_hierarchy::supertypes::parameterized_supertypes(
        ctx.db,
        ctx.view,
        enclosing_class_type_with_identity_args(ctx),
    )
    .iter()
    .find(|s| matches!(s.kind(ctx.db), TypeKind::Applied { base: b, .. } if *b == base))
    // `super` is never null, as the clause's own type says.
    .map(|s| Type::new(ctx.db, s.kind(ctx.db).clone(), written.nullability(ctx.db)))
    .unwrap_or(written)
}

/// Whether no subclass can override a property read through `ty`, so that an
/// `open` or interface property read through it keeps a smart cast.
pub fn has_final_type<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, ty)
        .into_iter()
        .any(|class| {
            matches!(class.kind(ctx.db), &TypeKind::Applied { base, .. } if is_final_class(ctx, base))
        })
}

/// Immediate body is static.
pub fn immediate_body_is_static<'db>(ctx: &InferenceContext<'db>) -> bool {
    body_is_static(ctx, ctx.func)
}

/// The types an unqualified call may be invoked on, innermost first: the
/// class enclosing `ctx.func`, then each local or anonymous class whose
/// method declares the one before, then each lexically enclosing class
/// applied to its own type parameters. guava's `successors(..)` in an
/// anonymous `AbstractSet` inside an anonymous `AbstractGraph<N>` is invoked
/// on that `AbstractGraph<N>`.
pub fn implicit_receiver_candidates<'db>(ctx: &InferenceContext<'db>) -> Vec<Type<'db>> {
    let mut candidates = vec![enclosing_class_type_with_identity_args(ctx)];
    let mut func = ctx.func;
    while func.inner_class(ctx.db).is_some() {
        func = vlie_hir_queries::declaring_function(ctx.db, func);
        if let Some(ty) = inner_class_type(ctx, func) {
            candidates.push(ty);
        }
    }
    // Outside an inner method, `declared` is already the first candidate.
    let skip = usize::from(ctx.func.inner_class(ctx.db).is_none());
    candidates.extend(declared_enclosing_classes(ctx).into_iter().skip(skip));
    candidates
}

/// Whether the file under inference is in the package of `owner`.
pub fn in_package_of<'db>(ctx: &InferenceContext<'db>, owner: TypeId<'db>) -> bool {
    owner.fqn(ctx.db).package.as_str()
        == vlie_inference_receiver_lookup::call_site::from_package(ctx)
}

/// Whether the class of `receiver`, or a superclass of it, gets the members of
/// the interface `owner` by delegating (`class C(i: I) : I by i`).
pub fn inherited_by_class_delegation<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    owner: TypeId<'db>,
) -> bool {
    vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, receiver)
        .into_iter()
        .any(|class| {
            let supers = vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, class);
            supers
                .iter()
                .copied()
                .chain(std::iter::once(class))
                .any(|class| {
                    let &TypeKind::Applied { base, .. } = class.kind(ctx.db) else {
                        return false;
                    };
                    base != owner
                        && vlie_type_overrides::super_members::delegated_interfaces(ctx.db, ctx.view, base)
                            .into_iter()
                            .any(|interface| {
                                interface == owner
                                    || vlie_type_hierarchy::supertypes::parameterized_supertypes(
                                        ctx.db,
                                        ctx.view,
                                        Type::new(
                                            ctx.db,
                                            TypeKind::Applied {
                                                base: interface,
                                                args: Box::new([]),
                                                outer: None,
                                            },
                                            Nullability::NotNull,
                                        ),
                                    )
                                    .iter()
                                    .any(|s| {
                                        matches!(s.kind(ctx.db), TypeKind::Applied { base, .. } if *base == owner)
                                    })
                            })
                })
        })
}

/// The type `this` has in `func` when `func` is a method of a local or an
/// anonymous class, minted from the declaring method's body the way its `new`
/// is. `None` for a method of a class the item tree declares.
pub fn inner_class_type<'db>(
    ctx: &InferenceContext<'db>,
    func: vlie_hir_queries::FunctionLoc<'db>,
) -> Option<Type<'db>> {
    let class = vlie_hir_queries::inner_class_type_id(ctx.db, func)?;
    Some(identity_class_type(ctx, class))
}

/// The innermost class around the body: the local or anonymous class whose
/// method it is, or else the class declaring the function.
pub fn innermost_class<'db>(ctx: &InferenceContext<'db>) -> Option<TypeId<'db>> {
    match enclosing_class_type(ctx).kind(ctx.db) {
        TypeKind::Applied { base, .. } => Some(*base),
        _ => None,
    }
}

/// Whether no class can extend `class`.
pub fn is_final_class<'db>(ctx: &InferenceContext<'db>, class: TypeId<'db>) -> bool {
    use vlie_declaration_types::DeclKind;
    use vlie_item_tree::Modifiers;
    let (kind, modifiers) = stability_class_shape(ctx, class);
    match kind {
        DeclKind::Object | DeclKind::CompanionObject => true,
        DeclKind::Class | DeclKind::Enum | DeclKind::ValueClass => {
            // A Java class is open unless it says `final`.
            modifiers.contains(Modifiers::FINAL)
                || is_kotlin_source(ctx, class)
                    && ![Modifiers::OPEN, Modifiers::ABSTRACT, Modifiers::SEALED]
                        .into_iter()
                        .any(|modifier| modifiers.contains(modifier))
        }
        _ => false,
    }
}

/// Whether `member_index` of `owner` is a Kotlin property (as opposed to a
/// Java field or enum constant).
pub fn is_kotlin_property<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    kotlin_property_mutability(ctx, owner, member_index).is_some()
}

/// Whether a Kotlin local or captured binding supplies a value read.
pub fn is_local_read<'db>(ctx: &InferenceContext<'db>, candidate: &ResolvedName<'db>) -> bool {
    matches!(
        candidate,
        ResolvedName::Local(_) | ResolvedName::Captured { .. }
    ) && !vlie_inference_receiver_lookup::call_site::is_local_function_declaration(ctx, candidate)
}

/// Whether a declaration can supply a Kotlin value read, including Java
/// methods that Kotlin exposes as properties.
pub fn is_read_candidate<'db>(ctx: &InferenceContext<'db>, candidate: &ResolvedName<'db>) -> bool {
    use vlie_declaration_types::MemberDeclKind;
    use vlie_item_tree::MemberItem;
    match candidate {
        ResolvedName::Local(_) | ResolvedName::Captured { .. } => is_local_read(ctx, candidate),
        ResolvedName::ScriptProperty { .. } | ResolvedName::Type(_) => true,
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => {
            if let Some(members) = vlie_hir_queries::local_or_anon_members(ctx.db, *owner) {
                return matches!(
                    members.get(*member_index as usize),
                    Some(
                        MemberItem::Property(_)
                            | MemberItem::Field(_)
                            | MemberItem::EnumConstant(_)
                    )
                );
            }
            ctx.type_decl(*owner)
                .member(ctx.db, *member_index)
                .is_some_and(|member| {
                    matches!(
                        member.kind,
                        MemberDeclKind::Field { .. }
                            | MemberDeclKind::Property { .. }
                            | MemberDeclKind::EnumConstant
                    ) || vlie_inference_type_attribution::java_accessor_type_checks::is_direct_read_accessor(
                        ctx, *owner, &member,
                    )
                })
        }
        ResolvedName::TopLevelFn { .. } | ResolvedName::Package(_) | ResolvedName::Error => false,
    }
}

/// Whether a Kotlin classifier itself denotes a singleton value.
pub fn is_singleton_classifier<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    match ty.kind(ctx.db) {
        TypeKind::Applied { base, .. } => {
            matches!(
                classify_classifier_value(ctx, *base),
                ClassifierValue::Object
            )
        }
        _ => false,
    }
}

/// Whether a Java private declaration of `owner`'s is out of reach of the
/// body under inference (JLS 6.6.1): it is accessible only inside the
/// top-level class that encloses it, not anywhere in its file, which is
/// Kotlin's rule for a private top-level declaration and the file-wide
/// `visible_by_origin` check's.
pub fn java_private_denied<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    visibility: vlie_item_tree::Visibility,
) -> bool {
    matches!(ctx.fim().language, vlie_core::Language::Java)
        && visibility == vlie_item_tree::Visibility::Private
        // Body-local owners are in the enclosing nest. Their synthetic
        // names omit both the package and the top-level class (JLS 6.6.1).
        && !vlie_hir_queries::is_local_or_anonymous(ctx.db, owner)
        && enclosing_owner_type_id(ctx).is_some_and(|from| {
            let (from, owner) = (from.fqn(ctx.db), owner.fqn(ctx.db));
            from.package != owner.package || from.class_path.first() != owner.class_path.first()
        })
}

/// A classifier used as a value has the same companion semantics whether it
/// was named directly or selected from an enclosing classifier.
pub fn kotlin_classifier_value<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    tid: TypeId<'db>,
    name: &SmolStr,
) -> Option<InferTy<'db>> {
    match classify_classifier_value(ctx, tid) {
        ClassifierValue::Object | ClassifierValue::Unknown => None,
        ClassifierValue::Companion(companion) => {
            if vlie_declaration_index::class_file_unreadable(ctx.db, tid, ctx.func.file(ctx.db))
                .is_some()
            {
                return Some(ctx.error_ty());
            }
            ctx.in_progress
                .path_resolutions
                .insert(expr, ResolvedName::Type(tid));
            Some(InferTy::Resolved(Type::new(
                ctx.db,
                TypeKind::Applied {
                    base: companion,
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            )))
        }
        ClassifierValue::NoCompanion => {
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::with_args(
                    vlie_diagnostics::DiagnosticKind::KNoCompanionObject,
                    ctx.selected_name_range(expr),
                    [name.clone()],
                ));
            ctx.in_progress.record_type_name(expr, tid);
            Some(ctx.error_ty())
        }
    }
}

/// Lexical owners, innermost first, paired with whether a static boundary
/// separates the use from that instance. A static class cuts off its outer
/// instance only after its own members have been considered.
pub fn lexical_enclosing_classes<'db>(ctx: &InferenceContext<'db>) -> Vec<(TypeId<'db>, bool)> {
    use vlie_hir_queries::InnerClass;
    let db = ctx.db;
    let mut classes = Vec::new();
    let mut crossed = false;
    let mut func = ctx.func;
    while let Some(class) = func.inner_class(db) {
        crossed |= body_is_static(ctx, func);
        func = func.parent(db);
        let creator = vlie_hir_queries::function_body(db, func);
        for layer in vlie_name_resolution::resolve::class_layers(&creator.body, class) {
            let tid = match layer {
                InnerClass::Local(index) => {
                    let Some(tid) =
                        vlie_hir_queries::local_class_type_id(db, &creator.body, func, index)
                    else {
                        continue;
                    };
                    tid
                }
                InnerClass::Anonymous(index) => {
                    vlie_hir_queries::anonymous_class_type_id(db, func, index)
                }
            };
            classes.push((tid, crossed));
            crossed |= !vlie_hir_queries::is_inner_body_class(db, tid);
        }
    }
    crossed |= body_is_static(ctx, func);
    for tid in vlie_name_resolution::enclosing_type_ids(db, func) {
        classes.push((tid, crossed));
        crossed |= !ctx.type_decl(tid).is_inner_class(db);
    }
    classes
}

/// The [`TypeId`] of a named local class (`class Foo { ... }` declared
/// inside `ctx.func`'s own body) matching `name`, if any. Local classes are
/// items, not expressions (see `vlie_hir_queries::LocalClassInfo`); they carry no
/// `TypeId` of their own until minted here, on first reference — a bare
/// `new Foo()` inside the same method that just declared it otherwise reads
/// as an unresolvable type.
///
/// `at` is where the body writes the name: a local class is in scope from
/// its declaration to the end of the block or switch group declaring it
/// (JLS 6.3), so a use before the declaration or past its block names no
/// local class. `None` only for a name no source position holds, a
/// synthetic expression's, which takes the body's first class of the name.
///
/// A member of an anonymous or local class sees the local classes of the
/// body that declares its class too (JLS 6.3), and of each body around that
/// one, after its own, which shadow them.
pub fn local_class_type_id<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
    at: Option<rowan::TextSize>,
) -> Option<TypeId<'db>> {
    match vlie_type_hierarchy::supertypes::body_scope_name(
        ctx.db,
        ctx.view,
        ctx.func,
        &ctx.bwsm.body,
        type_parameters(ctx),
        name,
        at,
    )? {
        vlie_inference_context::context::BodyTypeName::Class(tid) => Some(tid),
        vlie_inference_context::context::BodyTypeName::TypeVariable { .. }
        | vlie_inference_context::context::BodyTypeName::Unresolved => None,
    }
}

/// The type `type_ref`, written in the body at `at`, stands for when it names
/// a typealias of a class around the body. A local class shadows it, and so
/// does a type parameter of the function, which qualifies no name.
pub fn member_alias_in_body<'db>(
    ctx: &InferenceContext<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    at: Option<rowan::TextSize>,
) -> Option<vlie_item_tree::TypeRef> {
    if vlie_inference_context::utils::is_java(ctx) {
        return None;
    }
    let vlie_item_tree::TypeRef::Named {
        qualifier, name, ..
    } = type_ref
    else {
        return None;
    };
    let enclosing = vlie_name_resolution::enclosing_type_ids(ctx.db, ctx.func);
    let aliased = vlie_declarations_kotlin::expand_enclosing_type_alias(
        ctx.db,
        ctx.fim().file,
        &enclosing,
        type_ref,
    )?;
    let head = qualifier.first().unwrap_or(name);
    if local_class_type_id(ctx, head.as_str(), at).is_some() {
        return None;
    }
    let head = vlie_item_tree::TypeRef::named([], head.clone());
    let shadowed = qualifier.is_empty()
        && matches!(
            resolve_via_method_type_param_scope(ctx, &head).kind(ctx.db),
            TypeKind::TypeParam { .. }
        );
    (!shadowed).then_some(aliased)
}

/// Whether a subclass can override a source member of `owner` with
/// `modifiers` (Kotlin specification, "Inheritance"): an `open` or
/// `abstract` member, every member of an interface, and an `override` not
/// marked `final` in a class that can itself be subclassed. An `override`
/// in a final class, an object or an enum stays final
/// (`OpenPropertySmartcastImpossible_override_property.kt`).
pub fn member_is_open<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    modifiers: vlie_item_tree::Modifiers,
) -> bool {
    use vlie_declaration_types::DeclKind;
    use vlie_item_tree::Modifiers;
    if modifiers.contains(Modifiers::FINAL) {
        return false;
    }
    if modifiers.contains(Modifiers::OPEN) || modifiers.contains(Modifiers::ABSTRACT) {
        return true;
    }
    let (kind, class) = stability_class_shape(ctx, owner);
    if kind.is_interface_like() {
        return true;
    }
    modifiers.contains(Modifiers::OVERRIDE)
        && matches!(kind, DeclKind::Class)
        && (class.contains(Modifiers::OPEN)
            || class.contains(Modifiers::ABSTRACT)
            || class.contains(Modifiers::SEALED))
}

/// Smart-cast stability of a member property: `Ok(())` when it can be narrowed,
/// `Err(kind)` when it cannot (the specific `EK17xx` diagnostic to raise), or
/// `None` when `(owner, member_index)` is not a property. `receiver` is the
/// type of the value the property is read through.
///
/// The reasons are judged in the order kotlinc judges them
/// (`DfaVariables.getStability`): class delegation, the declaration's own
/// instability, an overridable property on a receiver of a type that can be
/// subclassed, and last a declaration the reading module can't be sure to be
/// recompiled with.
pub fn member_property_stability<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    receiver: Type<'db>,
) -> Option<Result<(), vlie_diagnostics::DiagnosticKind>> {
    use vlie_declaration_types::MemberDeclKind;
    use vlie_item_tree::MemberItem;
    if inherited_by_class_delegation(ctx, receiver, owner)
        && vlie_salsa::resolve_target_versions(ctx.db, ctx.file)
            .kotlin_feature_enabled("UnstableSmartcastOnDelegatedProperties")
    {
        return Some(Err(
            vlie_diagnostics::DiagnosticKind::KDelegatedPropertySmartcastImpossible,
        ));
    }
    let in_source = matches!(
        owner.origin(ctx.db),
        DeclOrigin::Source(_) | DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    );
    // A class file's `val` may be recompiled with a different getter.
    let cross_module = vlie_diagnostics::DiagnosticKind::KCrossModulePropertySmartcastImpossible;
    let (is_var, has_custom_getter, has_delegate, modifiers) =
        if let Some(members) = vlie_hir_queries::local_or_anon_members(ctx.db, owner) {
            let member = members.get(member_index as usize)?;
            if matches!(member, MemberItem::EnumConstant(_)) {
                return Some(Ok(()));
            }
            let MemberItem::Property(property) = member else {
                return None;
            };
            (
                property.is_var,
                property.accessors.iter().any(|a| !a.setter && a.has_body),
                property.has_delegate,
                property.modifiers,
            )
        } else {
            let decl = ctx.type_decl(owner);
            let member = decl.member(ctx.db, member_index)?;
            if matches!(member.kind, MemberDeclKind::EnumConstant) {
                return Some(Ok(()));
            }
            if !in_source && !decl.member_is_kotlin_property(ctx.db, member_index) {
                return None;
            }
            let MemberDeclKind::Property {
                is_var,
                has_custom_getter,
                has_delegate,
                ..
            } = member.kind
            else {
                // A backing field read by name states no property facts.
                return (!in_source).then_some(Err(cross_module));
            };
            (is_var, has_custom_getter, has_delegate, member.modifiers)
        };
    let same_module = match owner.origin(ctx.db) {
        DeclOrigin::Source(file) => vlie_salsa::can_read_internal(ctx.db, ctx.file, file),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => true,
        _ => false,
    };
    // A default getter, even an explicitly written one, still reads the field.
    let kind = if is_var {
        Some(vlie_diagnostics::DiagnosticKind::KMutablePropertySmartcastImpossible)
    } else if has_custom_getter {
        Some(vlie_diagnostics::DiagnosticKind::KCustomGetterSmartcastImpossible)
    } else if has_delegate && in_source {
        Some(vlie_diagnostics::DiagnosticKind::KDelegatedPropertySmartcastImpossible)
    } else if has_delegate {
        // A class file says only that the getter isn't the default one.
        Some(vlie_diagnostics::DiagnosticKind::KCustomGetterSmartcastImpossible)
    } else if member_is_open(ctx, owner, modifiers) && !has_final_type(ctx, receiver) {
        Some(vlie_diagnostics::DiagnosticKind::KOpenPropertySmartcastImpossible)
    } else if !same_module {
        Some(cross_module)
    } else {
        None
    };
    Some(match kind {
        Some(k) => Err(k),
        None => Ok(()),
    })
}

/// A simple member name can use an instance that inherits the member.
pub fn member_scope_is_static_context<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
) -> bool {
    vlie_inference_context::utils::is_java(ctx)
        && lexical_enclosing_classes(ctx)
            .into_iter()
            .find(|&(class, _)| declares_or_inherits(ctx, class, owner))
            .is_some_and(|(_, crossed)| crossed)
}

/// Whether `type_ref`, written at `at`, names one of the body's local
/// classes in scope there at any depth.
pub fn mentions_local_class<'db>(
    ctx: &InferenceContext<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    at: Option<rowan::TextSize>,
) -> bool {
    type_ref_mentions_name(type_ref, &|name| {
        local_class_type_id(ctx, name, at).is_some()
    })
}

/// Which of a wildcard's bound and the declared bound of the parameter of
/// `owner` it stands for is the narrower; `None` when neither is a subtype
/// of the other.
///
/// Every type variable either bound names is one known type here: the
/// caller's own variables are in scope, and the capture's self placeholder
/// (owned by `owner`) stands for the capture being made. So the comparison
/// holds them rigid. A variable doesn't widen to the declared bound its own
/// bound happens to reach (`? extends B` for an unbounded `B` against `Node`
/// is `B & Node`), and a recursive declared bound keeps its placeholder
/// (`? extends BaseStream<T, ?>` against `BaseStream<T, CAP>` is the latter).
pub fn narrower_bound<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    bound: Type<'db>,
    declared: Type<'db>,
    mode: CaptureMode,
) -> Option<Narrower> {
    let declared_is_top = declared.is_bare(ctx.db, vlie_salsa::WellKnownType::JavaLangObject)
        || (declared.is_bare(ctx.db, vlie_salsa::WellKnownType::KotlinAny)
            && declared.nullability(ctx.db) == Nullability::Nullable);
    if declared_is_top || matches!(bound.kind(ctx.db), TypeKind::Error) {
        return Some(Narrower::Written);
    }
    let owners = rigid_type_param_owners(ctx);
    let rigid = if owners.contains(&owner) {
        owners.clone()
    } else {
        let mut with_owner = rustc_hash::FxHashSet::clone(owners);
        with_owner.insert(owner);
        std::sync::Arc::new(with_owner)
    };
    let mut checker = vlie_type_relations::SubtypeChecker::with_rigid(ctx.db, ctx.view, rigid);
    // A Java type has no nullness (JLS 4.1), so which bound is the narrower
    // is decided on the types alone: `? extends T` for `<T extends Node>`
    // against a declared `Node` is `T`, whatever nullness either spells.
    let (cmp_bound, cmp_declared) = match mode {
        CaptureMode::Java => (
            bound.with_nullability_stripped(ctx.db),
            declared.with_nullability_stripped(ctx.db),
        ),
        CaptureMode::Kotlin => (bound, declared),
    };
    if checker.is_subtype(cmp_bound, cmp_declared) {
        Some(Narrower::Written)
    } else {
        checker
            .is_subtype(cmp_declared, cmp_bound)
            .then_some(Narrower::Declared)
    }
}

/// The owner of the type parameters of the function, constructor, or property
/// `ctx.func` is: for a member of a local or anonymous class (including
/// Kotlin object expressions), the validated `InnerMethodTypeParams` owner
/// every caller of the member names too (`vlie_hir_queries::method_type_param_owner`).
/// Returns `None` when the declaration or member cannot be located so callers
/// stay on unresolved recovery rather than minting a `DeclOrigin::Error`
/// owner.
pub fn own_type_param_owner<'db>(ctx: &InferenceContext<'db>) -> Option<TypeId<'db>> {
    if ctx.func.inner_class(ctx.db).is_none() {
        return declaring_method_type_param_owner(ctx);
    }
    let (class, member_index) = vlie_hir_queries::inner_method_member(ctx.db, ctx.func)?;
    vlie_hir_queries::method_type_param_owner(ctx.db, ctx.file, class, member_index)
}

/// The callback type to record after checking against a live invocation's
/// function type. Project each instantiation in the SAM, preserving the
/// interface's argument slots (e.g. `Supplier<Map<Object, ?>>`).
pub fn project_callback_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    if !ty.has_transient_capture(db) {
        return ty;
    }
    let mut projector = CaptureProjector {
        db,
        view,
        project: &invocation_capture,
        mentions_memo: rustc_hash::FxHashMap::default(),
    };
    let mut project_memo = rustc_hash::FxHashMap::default();
    projector.project_callback_inner(ty, 0, &mut project_memo)
}

/// Upward projection with respect to the captures selected by `project`.
/// Captures that belong to a Java expression retain their identity when
/// only invocation-local captures are projected.
pub fn project_captures<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
    project: &impl Fn(CaptureSite) -> bool,
) -> Type<'db> {
    let mut projector = CaptureProjector {
        db,
        view,
        project,
        mentions_memo: rustc_hash::FxHashMap::default(),
    };
    let mut project_memo = rustc_hash::FxHashMap::default();
    projector.project_captures_inner(ty, &mut Vec::new(), 0, &mut project_memo)
}

/// Upward projection with respect to invocation-local captures. Use this
/// for a lambda body's final target and types recorded from a joint solve:
/// a separate attribution cannot name the enclosing invocation's captures.
pub fn project_invocation_captures<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    if !ty.has_transient_capture(db) {
        return ty;
    }
    project_captures(db, view, ty, &invocation_capture)
}

/// J04004: a static reference reaches a member *through* a nested type that is
/// itself inaccessible from here (`Outer.Hidden.VALUE`, `Hidden` private to
/// `Outer`). The member resolves, but the enclosing nested type's own visibility
/// fails. Source-only and Java-only; `Protected`/`Internal` are over-approximated
/// visible by `is_visible`, so this never yields a false positive.
pub fn report_inaccessible_enclosing_type<'db>(
    ctx: &mut InferenceContext<'db>,
    nested_tid: TypeId<'db>,
    expr_id: ExprId<'db>,
) {
    if !matches!(ctx.fim().language, vlie_core::Language::Java) {
        return;
    }
    let vis = ctx.type_decl(nested_tid).visibility(ctx.db);
    let from_file = ctx.func.file(ctx.db);
    let from_package = vlie_inference_receiver_lookup::call_site::from_package(ctx);

    if !java_private_denied(ctx, nested_tid, vis)
        && vlie_name_resolution::visible_by_origin(
            ctx.db,
            nested_tid,
            vis,
            from_file,
            &from_package,
        )
    {
        return;
    }

    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::new(
            vlie_diagnostics::DiagnosticKind::InaccessibleEnclosingType,
            ctx.expr_diagnostic_range(expr_id),
        ));
}

/// J04001 (Kotlin: its invisible-reference code) for `member_name` of
/// `owner`, declared with `visibility`, used at `expr_id`.
pub fn report_inaccessible_member<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    owner: TypeId<'db>,
    visibility: vlie_item_tree::Visibility,
    member_name: SmolStr,
) {
    let range = ctx.access_range(expr_id);
    report_inaccessible_member_at(ctx, range, owner, visibility, member_name);
}

/// J07001 for `Type.field` naming an instance field (JLS 15.11.1): a type
/// name supplies no instance, so the access is a static context whatever
/// code it sits in. Java only, where a type receiver is never a companion.
pub fn report_instance_field_through_type<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_expr: ExprId<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    field_name: &str,
) {
    if matches!(ctx.fim().language, vlie_core::Language::Java)
        && ctx.in_progress.is_type_name(receiver_expr)
        && is_instance_member(ctx, owner, member_index)
    {
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::NonStaticReferenceFromStaticContext,
                ctx.expr_diagnostic_range(expr_id),
                [SmolStr::new(field_name)],
            ));
    }
}

/// J07019 for `K.super.m()` in a class or interface where another direct
/// supertype `J` inherits the method `K.super` reaches and overrides it
/// (JLS 15.12.3): the call would skip the override `J` gives, so javac
/// rejects it. Java only, and a method of an anonymous or local class is
/// skipped, as J07006 skips it. The override is matched by name and
/// parameter types as written.
pub fn report_overridden_default_super_call<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    super_ty: Type<'db>,
    method_name: &str,
    arity: usize,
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
    // An interface another direct supertype extends is J07006's.
    if !direct.contains(&iface)
        || direct
            .iter()
            .any(|s| *s != iface && type_id_extends(ctx, *s, iface))
    {
        return;
    }
    let Some((declaring, params)) = declaring_type_of(ctx, iface, method_name, arity) else {
        return;
    };
    let mut seen: rustc_hash::FxHashSet<TypeId<'db>> = rustc_hash::FxHashSet::default();
    let mut extends_cache: rustc_hash::FxHashMap<TypeId<'db>, bool> =
        rustc_hash::FxHashMap::default();
    for other in direct.iter().copied().filter(|s| *s != iface) {
        let mut queue = vec![other];
        while let Some(t) = queue.pop() {
            if !seen.insert(t) || t == declaring {
                continue;
            }
            if declared_instance_method(ctx, t, method_name, arity).is_some_and(|p| *p == *params)
                && type_id_extends_cached(ctx, t, declaring, &mut extends_cache)
            {
                let simple =
                    |t: TypeId<'db>| t.fqn(ctx.db).class_path.last().cloned().unwrap_or_default();
                let args = [
                    simple(iface),
                    smol_str::SmolStr::new(method_name),
                    simple(t),
                ];
                ctx.in_progress
                    .diagnostics
                    .push(vlie_diagnostics::Diagnostic::with_args(
                        vlie_diagnostics::DiagnosticKind::OverriddenDefaultSuperCall,
                        ctx.expr_diagnostic_range(expr_id),
                        args,
                    ));
                return;
            }
            queue.extend(ctx.supertypes_of(t).iter());
        }
    }
}

/// Like [`resolve_qualifier_as_type_id`], for Kotlin constructor-call and
/// constructor-reference position: skips any typealias whose `@SinceKotlin`
/// requirement exceeds the file's effective Kotlin API version.
pub fn resolve_callable_name_as_type_id<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
    at: Option<rowan::TextSize>,
) -> Option<TypeId<'db>> {
    if vlie_inference_context::utils::is_java(ctx) {
        return resolve_name_as_type_id(ctx, name, at);
    }
    let parameters = type_parameters(ctx).for_qualifier();
    match body_scope_type_name_in(ctx, parameters, name, at, true) {
        Some(vlie_inference_context::context::BodyTypeName::Class(tid)) => Some(tid),
        Some(
            vlie_inference_context::context::BodyTypeName::TypeVariable { .. }
            | vlie_inference_context::context::BodyTypeName::Unresolved,
        ) => None,
        None => vlie_name_resolution::resolve_callable_type_name(
            ctx.db,
            ctx.fim(),
            ctx.fim().file,
            name,
        ),
    }
}

/// Resolve a `catch` clause's declared exception type, preferring one of the
/// enclosing class's own nested types (declared directly, or *inherited*
/// from a superclass in another file — see `resolve_name_as_type_id`) before
/// falling back to ordinary import-based resolution. Without this, a bare
/// reference to an inherited nested exception type (`catch
/// (ConnectionSetupException e)`, where the exception is declared in a
/// superclass) type-checked its own diagnostic-suppression fallback
/// correctly (no false `UnresolvedTypeRef`) but never fed that same
/// resolution into the catch binding's actual type — `e` itself stayed
/// `Type::Error`, so every member access on it read as unresolved. `at` is
/// where the clause stands; see [`local_class_type_id`].
pub fn resolve_catch_type_ref<'db>(
    ctx: &InferenceContext<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    at: Option<rowan::TextSize>,
) -> Type<'db> {
    if let vlie_item_tree::TypeRef::Named {
        qualifier,
        name,
        nullable,
        ..
    } = type_ref.unannotated()
        && qualifier.is_empty()
        && let Some(tid) = resolve_name_as_type_id(ctx, name.as_str(), at)
    {
        return Type::new(
            ctx.db,
            TypeKind::Applied {
                base: tid,
                args: Box::new([]),
                outer: None,
            },
            // A Kotlin `catch (e: T?)` writes its nullability.
            if *nullable == Nullability::Nullable {
                Nullability::Nullable
            } else {
                Nullability::NotNull
            },
        );
    }
    vlie_inference_context::context::resolve_type_ref_with_owner(
        ctx.db,
        ctx.fim(),
        type_ref,
        enclosing_owner_type_id(ctx),
    )
}

/// [`resolve_via_method_type_param_scope`], with the body's local classes in
/// scope at `at` too when `with_locals` (JLS 6.3) at any depth of
/// `type_ref`, so `TypeToken<TwoTypeArgs<?, ?>>` names the local
/// `TwoTypeArgs`. With them, a method without type parameters still
/// resolves here.
pub fn resolve_in_method_scope<'db>(
    ctx: &InferenceContext<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    with_locals: bool,
    at: Option<rowan::TextSize>,
) -> Type<'db> {
    use vlie_item_tree::{Item, MemberItem};

    let file_id = ctx.func.file(ctx.db);
    let Some(sf) = ctx.db.lookup_file(file_id) else {
        return Type::new_error(ctx.db);
    };
    let tree = ctx.declarations(sf);
    let owner = enclosing_owner_type_id(ctx);

    let method: Option<(&[vlie_item_tree::TypeParam], &str)> = if let Some(item_loc) =
        ctx.func.item_loc(ctx.db)
        && item_loc.nesting.is_empty()
        && let Some(item) = tree.items.get(item_loc.top_level as usize)
        && matches!(item, Item::Function(_) | Item::Property(_))
    {
        match item {
            Item::Function(f) => Some((&f.type_params, f.name.as_str())),
            Item::Property(p) => Some((&p.type_params, p.name.as_str())),
            _ => None,
        }
    } else {
        ctx.func
            .class_member(ctx.db, tree)
            .and_then(|member| match member {
                MemberItem::Method(m) => Some((m.type_params.as_ref(), m.name.as_str())),
                MemberItem::Constructor(c) => {
                    Some((c.type_params.as_ref(), vlie_item_tree::CONSTRUCTOR_NAME))
                }
                MemberItem::Property(p) => Some((p.type_params.as_ref(), p.name.as_str())),
                _ => None,
            })
    };
    let Some((type_params, _)) = method else {
        return Type::new_error(ctx.db);
    };
    if type_params.is_empty() && !with_locals {
        return Type::new_error(ctx.db);
    }

    let method_tp_names: Vec<(&str, u16)> = type_params
        .iter()
        .enumerate()
        .filter_map(|(i, tp)| u16::try_from(i).ok().map(|idx| (tp.name.as_str(), idx)))
        .collect();
    // `item_loc` and `member` name the declaring method even when the
    // body walked is an anonymous or local class's method, so these are the
    // declaring method's type parameters, with the owner a captured parameter
    // of that method carries.
    let method_owner = (!method_tp_names.is_empty())
        .then(|| declaring_method_type_param_owner(ctx))
        .flatten();
    if !method_tp_names.is_empty() && method_owner.is_none() && !with_locals {
        return Type::new_error(ctx.db);
    }
    let cls_tp_arc = owner
        .map(|o| vlie_hir_queries::class_type_params(ctx.db, ctx.view, o))
        .unwrap_or_default();
    let cls_tp_names_owned: Vec<(String, u16)> = cls_tp_arc
        .iter()
        .enumerate()
        .filter_map(|(i, tp)| u16::try_from(i).ok().map(|idx| (tp.name.to_string(), idx)))
        .collect();
    let cls_tp_names: Vec<(&str, u16)> = cls_tp_names_owned
        .iter()
        .map(|(s, i)| (s.as_str(), *i))
        .collect();
    let enclosing: vlie_inference_context::context::EnclosingTypeParams<'_, 'db> =
        owner.map(|o| (cls_tp_names.as_slice(), o));

    let local_lookup = |name: &str| {
        local_class_type_id(ctx, name, at).map(vlie_inference_context::context::BodyTypeName::Class)
    };
    let scoped = with_locals.then_some(
        &local_lookup
            as &dyn Fn(&str) -> Option<vlie_inference_context::context::BodyTypeName<'db>>,
    );
    vlie_inference_context::context::resolve_type_ref_with_optional_type_params_scoped(
        ctx.db,
        ctx.fim(),
        type_ref,
        method_owner.map(|m_owner| (method_tp_names.as_slice(), m_owner)),
        enclosing,
        scoped,
    )
}

/// Resolve a member's own declared `TypeRef` (a field/property's type, or a
/// method's return type), preferring a nested type of its declaring class
/// `owner` (JLS §6.5.5: every nested type of an enclosing class is in scope,
/// unqualified, throughout that class's whole body — a member's own declared
/// type is exactly such a use) — including one used as a *type argument*
/// (`List<Worker> field`'s `Worker`) — before falling back to ordinary
/// import-based resolution. Without this, `Delegate field;` inside the same
/// class that declares `interface Delegate { ... }` (a common
/// private-nested-interface-as-field-type pattern) resolved to nothing:
/// `Delegate` is neither same-package nor imported anywhere, since nothing
/// needs to import a type it can already see.
///
/// The type reads as this compilation reads it, with the platform classes it
/// reads in place of another compilation's workspace names.
pub fn resolve_member_type_ref<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    owner_fim: &vlie_name_resolution::FileImportMap<'db>,
    type_ref: &vlie_item_tree::TypeRef,
) -> Type<'db> {
    let declared = vlie_type_hierarchy::type_resolve::resolve_type_ref_with_owner_for_reader(
        ctx.db,
        owner_fim,
        type_ref,
        Some(owner),
        ctx.file,
    );
    let read = consumer_visible_type(ctx, owner_fim.file, declared);
    if owner_fim.language.is_kotlin() {
        vlie_type_views::platform_reading::canonicalize_identities_in_view(ctx.db, ctx.view, read)
    } else {
        vlie_inference_context::context::canonicalize_type_in_view(ctx.db, ctx.view, read)
    }
}

/// The `TypeId` a bare, unqualified `name` resolves to as a **type** (source or
/// classpath), if any, where a type is written. `at` is where the name is
/// written; see [`local_class_type_id`]. A name in an expression or before a
/// dot is [`resolve_qualifier_as_type_id`]'s.
pub fn resolve_name_as_type_id<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
    at: Option<rowan::TextSize>,
) -> Option<TypeId<'db>> {
    resolve_name_as_type_id_in(ctx, type_parameters(ctx), name, at)
}

/// Resolve name as type id in.
pub fn resolve_name_as_type_id_in<'db>(
    ctx: &InferenceContext<'db>,
    parameters: vlie_declaration_index::TypeParameterScope,
    name: &str,
    at: Option<rowan::TextSize>,
) -> Option<TypeId<'db>> {
    match body_scope_type_name_in(ctx, parameters, name, at, false) {
        Some(vlie_inference_context::context::BodyTypeName::Class(tid)) => Some(tid),
        Some(
            vlie_inference_context::context::BodyTypeName::TypeVariable { .. }
            | vlie_inference_context::context::BodyTypeName::Unresolved,
        ) => None,
        None => {
            let type_ref = vlie_item_tree::TypeRef::named([], vlie_item_tree::Name::new(name));
            vlie_name_resolution::resolve_type_ref_to_id(ctx.db, ctx.fim(), &type_ref)
        }
    }
}

/// [`resolve_name_as_type_id`] for a name in an expression or before a dot. A
/// bare type name in value position is a static-access receiver (`System.out`,
/// `Outer.Inner`), so resolving it lets member and nested-type access proceed
/// on a real owner. Also the use-site fallback a bare Kotlin constructor-call
/// callee (`Foo(...)`) needs: `resolve_name_in_body` never surfaces
/// `ResolvedName::Type` for `Namespace::Value` (a class name is not itself a
/// value), so `infer_call_combine` re-resolves the callee as a type once
/// ordinary value resolution comes up empty (see its call site). A Kotlin type
/// parameter is no candidate there and hides no class of its name
/// ([`vlie_declaration_index::TypeParameterScope::for_qualifier`]).
pub fn resolve_qualifier_as_type_id<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
    at: Option<rowan::TextSize>,
) -> Option<TypeId<'db>> {
    resolve_name_as_type_id_in(ctx, type_parameters(ctx).for_qualifier(), name, at)
}

/// Resolve a `TypeRef` against the enclosing method's own type parameters
/// (plus the enclosing class's, for a nested reference inside a type
/// argument), recursing into nested type arguments — not just a bare
/// top-level name. Returns `Type::Error` if the method has no type
/// parameters or the ref doesn't resolve through this scope at all.
///
/// A local variable's declared type is frequently *itself* generic over the
/// method's own type parameters nested inside another type's arguments
/// (`Tuple2<Iterator<T1>, Iterator<T2>>` where `T1`/`T2` are the enclosing
/// method's own `<T1, T2>`, vavr's `HashSet.unzip` shape) — the previous
/// bare-name-only check bailed to `Error` the moment `type_args` was
/// non-empty, so every such nested reference resolved to `Error` and the
/// local's declared type became e.g. `Tuple2<Iterator<Error>,
/// Iterator<Error>>`, permanently mismatching its (correctly inferred)
/// initializer.
pub fn resolve_via_method_type_param_scope<'db>(
    ctx: &InferenceContext<'db>,
    type_ref: &vlie_item_tree::TypeRef,
) -> Type<'db> {
    resolve_in_method_scope(ctx, type_ref, false, None)
}

/// The owners of the type variables rigid inside the function under
/// inference, which no call or method reference in it can instantiate
/// (JLS 4.10.2, 15.12.2.1): its own method or constructor's type
/// parameters' owner, the owner of the method that declares its local or
/// anonymous class when it is a member of one, each local class it sits in,
/// and every named enclosing class, a class owning its own type parameters.
/// Computed once per context.
pub fn rigid_type_param_owners<'a, 'db>(
    ctx: &'a InferenceContext<'db>,
) -> &'a std::sync::Arc<rustc_hash::FxHashSet<TypeId<'db>>> {
    ctx.rigid_owners
        .get_or_init(|| std::sync::Arc::new(collect_rigid_type_param_owners(ctx)))
}

/// Whether the type `tid` declares an enum constant named `name` (so `Type.name`
/// is a valid enum-entry access, not an unresolved member).
pub fn type_declares_enum_constant<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    name: &str,
) -> bool {
    enum_constant_member(ctx, tid, name).is_some()
}

/// The class or interface bound a type variable `name` selects its member
/// from, when it is the qualifier of a Java selection `name.member` or call
/// `name.member(..)` (JLS 4.9, 15.11): javac reads the member through the
/// variable's bounds, so `T.valueOf(..)` with `T extends Enum` is a call of
/// `Enum.valueOf`, checked for static-ness, arguments, type and exceptions
/// as `Enum.valueOf(..)` is. The first bound that declares or inherits the
/// member, or none when no bound has it, which the type-variable selection
/// check reports (J09001).
pub fn type_var_qualifier_bound<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    if !vlie_inference_context::utils::is_java(ctx) {
        return None;
    }
    let sites = ctx.sites();
    let member = &sites.java().dotted_names_in_body(&expr_id)?.get(1)?.0;
    let Some(vlie_inference_context::context::BodyTypeName::TypeVariable { owner, index }) =
        body_scope_type_name(ctx, name, ctx.expr_position(expr_id))
    else {
        return None;
    };
    let bounds: Vec<TypeId<'db>> =
        vlie_inference_receiver_lookup::call_site::type_param_member_bounds(ctx, owner, index)
            .into_iter()
            .filter_map(|bound| match bound.kind(ctx.db) {
                TypeKind::Applied { base, .. } => Some(*base),
                _ => None,
            })
            .collect();
    let sole_bound = bounds.len() == 1;
    let member_use = if ctx.call_receivers.contains(&expr_id) {
        vlie_name_resolution::MemberUse::Invocation
    } else {
        vlie_name_resolution::MemberUse::Access
    };
    bounds.into_iter().find(|bound| {
        vlie_name_resolution::bound_offers_member(
            ctx.db,
            *bound,
            member,
            member_use,
            ctx.fim().file,
            sole_bound,
        )
    })
}

/// The upward projection of `ty` with respect to every capture it mentions
/// (JLS 4.10.5), the type a Java `var` declares (JLS 14.4.1): a capture
/// becomes its upper bound's projection; a type argument that is a capture
/// becomes `? super L` for a lower bound `L` without a projected capture,
/// `?` for one bounded by `Object` and `? extends` its upper bound's projection
/// otherwise; and a type argument that mentions a capture deeper becomes `?
/// extends` its own projection, or `?` in a `? super` position.
pub fn upward_projection<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    project_captures(db, view, ty, &|_| true)
}

/// Value candidate.
pub fn value_candidate<'db>(
    ctx: &InferenceContext<'db>,
    candidates: &[ResolvedName<'db>],
) -> ResolvedName<'db> {
    candidates
        .iter()
        .find(|c| match c {
            ResolvedName::Member {
                owner,
                member_index,
            }
            | ResolvedName::Extension {
                receiver: owner,
                member_index,
            } => member_is_value(ctx, *owner, *member_index),
            _ => false,
        })
        .or_else(|| candidates.first())
        .cloned()
        .unwrap_or(ResolvedName::Error)
}
