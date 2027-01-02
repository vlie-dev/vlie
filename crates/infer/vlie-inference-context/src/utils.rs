// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared low-level helpers on `crate::context::InferenceContext`.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{BinaryOp, Expr, ExprId, FunctionLoc, MemberId};
use vlie_inference_constraints::{Bound, BoundKind};
use vlie_item_tree::{FunctionItem, Item, MemberItem};
use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_salsa::{Db, DeclOrigin, FileId, FqName, TypeId, WellKnownType};
use vlie_type_model::{
    CaptureBounds, CaptureSite, InferTy, InferVarId, Nullability, PrimitiveType, Type, TypeArg,
    TypeKind,
};

use crate::context::InferenceContext;

/// Which operand of a Kotlin binary operator receives the convention call.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Receives {
    /// Left operand receives the call (`a + b` -> `a.plus(b)`).
    Left,
    /// Right operand receives the call (`a in b` -> `b.contains(a)`).
    Right,
}

/// Which bound of a wildcard capture is narrower.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Narrower {
    /// The bound the wildcard is written with.
    Written,
    /// The bound the parameter declares.
    Declared,
}

/// The convention the Kotlin binary operator `op` calls, and whether its
/// left operand receives the call.
pub fn binary_convention(op: BinaryOp) -> Option<(ConventionName, Receives)> {
    Some(match op {
        BinaryOp::Add => (ConventionName::Plus, Receives::Left),
        BinaryOp::Sub => (ConventionName::Minus, Receives::Left),
        BinaryOp::Mul => (ConventionName::Times, Receives::Left),
        BinaryOp::Div => (ConventionName::Div, Receives::Left),
        BinaryOp::Mod => (ConventionName::Rem, Receives::Left),
        BinaryOp::In | BinaryOp::NotIn => (ConventionName::Contains, Receives::Right),
        _ => return None,
    })
}

/// Extract the primitive type if `ty` is `TypeKind::Primitive`.
pub fn as_primitive<'db>(ty: Type<'db>, db: &'db dyn Db) -> Option<PrimitiveType> {
    match ty.kind(db) {
        TypeKind::Primitive(p) => Some(*p),
        _ => None,
    }
}

/// The `TypeId` for a well-known `java.lang` type.
pub fn well_known_type_id<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    name: &str,
) -> TypeId<'db> {
    vlie_declaration_index::resolve_type_id_in_view(db, view, "java.lang", name).unwrap_or_else(
        || {
            TypeId::new(
                db,
                DeclOrigin::Error,
                FqName::from_segments("java.lang", &[name]),
            )
        },
    )
}

/// The non-null, non-generic class `java.lang.<name>`.
pub fn java_lang_type<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, name: &str) -> Type<'db> {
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

/// Identity class type for `tid` with its own type parameters as arguments.
pub fn identity_class_type<'db>(ctx: &InferenceContext<'db>, tid: TypeId<'db>) -> Type<'db> {
    let type_param_count =
        u16::try_from(vlie_hir_queries::class_type_params(ctx.db, ctx.view, tid).len())
            .unwrap_or(u16::MAX);
    let nullability = if !is_java(ctx)
        && vlie_declaration_index::declaring_language(ctx.db, ctx.view, tid)
            == Some(vlie_core::Language::Kotlin)
    {
        Nullability::NotNull
    } else {
        Nullability::Unknown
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
    let outer = crate::context::enclosing_type_of(ctx.db, ctx.view, tid, None, Some(tid));
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: tid,
            args,
            outer,
        },
        Nullability::NotNull,
    )
}

/// The [`TypeId`] of the class directly enclosing `ctx.func`.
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

/// Owner of type parameters declared directly on the enclosing function/constructor/property.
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

/// Inner local/anonymous class type for `func`.
pub fn inner_class_type<'db>(
    ctx: &InferenceContext<'db>,
    func: FunctionLoc<'db>,
) -> Option<Type<'db>> {
    let class = vlie_hir_queries::inner_class_type_id(ctx.db, func)?;
    Some(identity_class_type(ctx, class))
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
            Nullability::NotNull,
        ),
        None => object_type(ctx.db, ctx.view),
    }
}

/// Like [`enclosing_class_type`], supplying the enclosing class's own type parameters as identity args.
pub fn enclosing_class_type_with_identity_args<'db>(ctx: &InferenceContext<'db>) -> Type<'db> {
    if ctx.func.inner_class(ctx.db).is_some() {
        return enclosing_class_type(ctx);
    }
    let Some(tid) = enclosing_owner_type_id(ctx) else {
        return enclosing_class_type(ctx);
    };
    identity_class_type(ctx, tid)
}

/// The item-tree declared classes enclosing `ctx.func`, innermost first.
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

/// Implicit receiver candidates around `ctx.func`.
pub fn implicit_receiver_candidates<'db>(ctx: &InferenceContext<'db>) -> Vec<Type<'db>> {
    let mut candidates = vec![enclosing_class_type_with_identity_args(ctx)];
    let mut func = ctx.func;
    while func.inner_class(ctx.db).is_some() {
        func = vlie_hir_queries::declaring_function(ctx.db, func);
        if let Some(ty) = inner_class_type(ctx, func) {
            candidates.push(ty);
        }
    }
    let skip = usize::from(ctx.func.inner_class(ctx.db).is_none());
    candidates.extend(declared_enclosing_classes(ctx).into_iter().skip(skip));
    candidates
}

/// The innermost class around the body.
pub fn innermost_class<'db>(ctx: &InferenceContext<'db>) -> Option<TypeId<'db>> {
    match enclosing_class_type(ctx).kind(ctx.db) {
        TypeKind::Applied { base, .. } => Some(*base),
        _ => None,
    }
}

/// Resolve a member-signature type name inside a local or anonymous class.
pub fn body_class_signature_type_name<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    name: &str,
) -> Option<crate::context::BodyTypeName<'db>> {
    vlie_type_hierarchy::supertypes::body_class_lexical_name(
        ctx.db,
        ctx.view,
        ctx.fim(),
        class,
        vlie_type_hierarchy::supertypes::SignatureScope::Members,
        name,
    )
    .map(vlie_type_hierarchy::supertypes::SignatureTypeName::body_type_name)
}

/// Resolve a member-signature type name in the innermost enclosing class.
pub fn inner_signature_type_name<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
) -> Option<crate::context::BodyTypeName<'db>> {
    innermost_class(ctx).and_then(|class| body_class_signature_type_name(ctx, class, name))
}

/// Collect rigid type-parameter owners in scope for `ctx.func`.
pub fn collect_rigid_type_param_owners<'db>(ctx: &InferenceContext<'db>) -> FxHashSet<TypeId<'db>> {
    let mut out: FxHashSet<TypeId<'db>> =
        vlie_name_resolution::enclosing_type_ids(ctx.db, ctx.func)
            .into_iter()
            .collect();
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

/// Cached rigid type-parameter owners for `ctx.func`.
pub fn rigid_type_param_owners<'a, 'db>(
    ctx: &'a InferenceContext<'db>,
) -> &'a std::sync::Arc<FxHashSet<TypeId<'db>>> {
    ctx.rigid_owners
        .get_or_init(|| std::sync::Arc::new(collect_rigid_type_param_owners(ctx)))
}

/// Decide which bound of a wildcard capture is narrower.
pub fn narrower_bound<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    bound: Type<'db>,
    declared: Type<'db>,
    mode: CaptureMode,
) -> Option<Narrower> {
    let declared_is_top = declared.is_bare(ctx.db, WellKnownType::JavaLangObject)
        || (declared.is_bare(ctx.db, WellKnownType::KotlinAny)
            && declared.nullability(ctx.db) == Nullability::Nullable);
    if declared_is_top || matches!(bound.kind(ctx.db), TypeKind::Error) {
        return Some(Narrower::Written);
    }
    let owners = rigid_type_param_owners(ctx);
    let rigid = if owners.contains(&owner) {
        owners.clone()
    } else {
        let mut with_owner = FxHashSet::clone(owners);
        with_owner.insert(owner);
        std::sync::Arc::new(with_owner)
    };
    let mut checker = vlie_type_relations::SubtypeChecker::with_rigid(ctx.db, ctx.view, rigid);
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

/// The declared bounds `declared` of the captures of `args`, with the bound
/// of each `? extends` / `out` projection met (JLS 5.1.10 / K2).
pub fn meet_wildcard_bounds<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    args: &[TypeArg<'db>],
    site: CaptureSite,
    declared: Vec<CaptureBounds<'db>>,
    mode: CaptureMode,
) -> Vec<CaptureBounds<'db>> {
    let written = |b: &CaptureBounds<'db>| match &args[usize::from(b.index)] {
        TypeArg::Covariant(t) => Some(match mode {
            CaptureMode::Java => t.with_nullability_stripped(ctx.db),
            CaptureMode::Kotlin => *t,
        }),
        _ => None,
    };
    if !declared.iter().any(|b| written(b).is_some()) {
        return declared;
    }
    let both = |bound: Type<'db>, declared: Type<'db>| {
        let nullability = match mode {
            CaptureMode::Java => Nullability::Unknown,
            CaptureMode::Kotlin
                if vlie_type_hierarchy::kotlin_nullability::holds_null(ctx.db, ctx.view, bound)
                    && vlie_type_hierarchy::kotlin_nullability::holds_null(
                        ctx.db, ctx.view, declared,
                    ) =>
            {
                Nullability::Nullable
            }
            CaptureMode::Kotlin => Nullability::NotNull,
        };
        Type::new(
            ctx.db,
            TypeKind::Intersection(Box::new([bound, declared])),
            nullability,
        )
    };
    let unmet: Vec<CaptureBounds<'db>> = declared
        .iter()
        .map(|b| CaptureBounds {
            upper: written(b).map_or(b.upper, |bound| both(bound, b.upper)),
            ..*b
        })
        .collect();
    let capture_null = match mode {
        CaptureMode::Java => Nullability::Unknown,
        CaptureMode::Kotlin => Nullability::NotNull,
    };
    let captures: Vec<Type<'db>> = Type::capture_group(ctx.db, owner, site, &unmet, capture_null);
    declared
        .iter()
        .map(|b| {
            let Some(bound) = written(b) else {
                return *b;
            };
            let others = |i: u16| {
                let at = unmet.iter().position(|b| b.index == i)?;
                (i != b.index).then(|| captures[at])
            };
            let known = b.upper.replace_capture_placeholders(ctx.db, owner, &others);
            let upper = match narrower_bound(ctx, owner, bound, known, mode) {
                Some(Narrower::Written) => bound,
                Some(Narrower::Declared) => b.upper,
                None => both(bound, b.upper),
            };
            CaptureBounds { upper, ..*b }
        })
        .collect()
}

/// Resolve nested binary tail.
pub fn resolve_nested_binary_tail<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    rest: &str,
) -> Option<TypeId<'db>> {
    if let Some(direct) = vlie_declaration_index::declared_nested_type_id_in(db, view, owner, rest)
    {
        return Some(direct);
    }
    for (idx, ch) in rest.char_indices() {
        if ch != '$' || idx == 0 || idx + 1 >= rest.len() {
            continue;
        }
        let head = &rest[..idx];
        let tail = &rest[idx + 1..];
        let Some(mid) = vlie_declaration_index::declared_nested_type_id_in(db, view, owner, head)
        else {
            continue;
        };
        if let Some(found) = resolve_nested_binary_tail(db, view, mid, tail) {
            return Some(found);
        }
    }
    None
}

/// Resolve binary type in view.
pub fn resolve_binary_type_in_view<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    binary_name: &str,
) -> Option<TypeId<'db>> {
    let (package, simple) = binary_name.rsplit_once('.').unwrap_or(("", binary_name));
    if let Some(tid) = vlie_declaration_index::resolve_type_id_in_view(db, view, package, simple) {
        return Some(tid);
    }
    for (idx, ch) in simple.char_indices() {
        if ch != '$' || idx == 0 || idx + 1 >= simple.len() {
            continue;
        }
        let top = &simple[..idx];
        let rest = &simple[idx + 1..];
        let Some(owner) = vlie_declaration_index::resolve_type_id_in_view(db, view, package, top)
        else {
            continue;
        };
        if let Some(nested) = resolve_nested_binary_tail(db, view, owner, rest) {
            return Some(nested);
        }
    }
    None
}

/// Binary annotation matches in view.
pub fn binary_annotation_matches_in_view<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    binary_ann: &str,
    target: &str,
) -> bool {
    if binary_ann == target {
        return true;
    }
    if !binary_ann.contains('$') {
        return false;
    }
    match resolve_binary_type_in_view(db, view, binary_ann) {
        Some(tid) => tid.fqn(db).display() == target,
        None => binary_ann.replace('$', ".") == target,
    }
}

/// Whether `receiver_t`'s supertypes all resolve.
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

/// Whether `member_index` of `owner` is a static class value (static field/property/enum constant).
pub fn is_class_static_value<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    use vlie_declaration_types::{DeclKind, FieldScope};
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

/// Whether `member_index` of `owner` is a property or field value.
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

const MAX_DEPTH: usize = 64;

/// `functions`, each once, sorted by interned id, so two sets compare equal
/// exactly when they hold the same functions.
pub fn sorted_functions<'db>(mut functions: Vec<FunctionLoc<'db>>) -> Box<[FunctionLoc<'db>]> {
    use salsa::plumbing::AsId;
    functions.sort_unstable_by_key(|f| f.as_id());
    functions.dedup();
    functions.into_boxed_slice()
}

/// The body of `member`, a method or constructor that `view` lists: of a
/// class the workspace declares, a local or an anonymous one. `None` for a
/// member of a class file, and for one that is no function.
pub fn member_function<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    member: MemberId<'db>,
) -> Option<FunctionLoc<'db>> {
    if vlie_hir_queries::is_local_or_anonymous(db, member.owner) {
        return vlie_hir_queries::inner_member_function(db, member.owner, member.index);
    }
    let DeclOrigin::Source(file) = member.owner.origin(db) else {
        return None;
    };
    let file = db.lookup_file(file)?;
    let declarations = vlie_declaration_index::declarations_in(db, view, file);
    let loc =
        vlie_declaration_index::locate_class_path(declarations, &member.owner.fqn(db).class_path)?;
    Some(
        vlie_inference_interface::body_inference_hooks::declared_member_function(
            db,
            view,
            file,
            &loc,
            member.index,
        ),
    )
}

/// Whether the file under inference is Java (vs. Kotlin).
pub fn is_java(ctx: &InferenceContext<'_>) -> bool {
    matches!(ctx.file_import_map.language, vlie_core::Language::Java)
}

/// Only non-null `Nothing` diverges: `Never`, or the class `kotlin.Nothing`
/// returned by a diverging Kotlin call. Kotlin and Java null literals also use
/// Never.
pub fn is_never<'db>(ctx: &InferenceContext<'db>, ty: &InferTy<'db>) -> bool {
    matches!(ty, InferTy::Resolved(t) if t.is_nothing(ctx.db))
}

/// Whether `expr` was made by lowering with no source of its own, as the `!`
/// of a loop's `if (!cond) break` test is.
pub fn is_synthetic(ctx: &InferenceContext<'_>, expr: ExprId<'_>) -> bool {
    ctx.bwsm
        .source_map
        .expr_source(expr)
        .is_none_or(|ptr| ptr.is_none())
}

/// The primitive `ty` denotes directly, or unboxes to — `int` for both `int`
/// and `java.lang.Integer` (JLS §5.1.8). `None` for anything else, including a
/// non-wrapper reference type and `Error`.
pub fn unboxed_primitive<'db>(db: &'db dyn vlie_salsa::Db, ty: Type<'db>) -> Option<PrimitiveType> {
    if let Some(p) = as_primitive(ty, db) {
        return Some(p);
    }
    // A capture unboxes as its upper bound does (javac's `Types.unboxedType`).
    let TypeKind::Applied { base, .. } = ty.capture_upper_bound(db).kind(db) else {
        return None;
    };
    vlie_type_relations::castability::boxed_primitive_of(db, *base)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum BoundSwitchStatus {
    UnboxesToInt,
    NeedsPatternSwitch,
    Incomplete,
}

fn is_switchable_integral_box(db: &dyn vlie_salsa::Db, base: vlie_salsa::TypeId<'_>) -> bool {
    matches!(
        vlie_type_relations::castability::boxed_primitive_of(db, base),
        Some(PrimitiveType::Char | PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Int)
    )
}

/// Iteratively classify a type variable, capture, or intersection selector's
/// transitive upper bounds for classic Java switch unboxing (`intSwitch`),
/// safely handling unresolved or cyclic bounds without recursion.
fn switch_selector_bound_status<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
) -> BoundSwitchStatus {
    let mut pending = vec![ty];
    let mut seen = rustc_hash::FxHashSet::default();
    let mut saw_resolved = false;
    while let Some(cur) = pending.pop() {
        if !seen.insert(cur) {
            continue;
        }
        match cur.kind(db) {
            TypeKind::Primitive(
                PrimitiveType::Char
                | PrimitiveType::Byte
                | PrimitiveType::Short
                | PrimitiveType::Int,
            ) => return BoundSwitchStatus::UnboxesToInt,
            TypeKind::Captured { upper, .. } => {
                pending.push(cur.captured_upper(db).unwrap_or(*upper));
            }
            TypeKind::TypeParam { owner, index } => {
                let Some(bounds) = vlie_type_hierarchy::declared_bounds::declared_bounds_as_written(
                    db, view, *owner, *index,
                ) else {
                    return BoundSwitchStatus::Incomplete;
                };
                // No explicit bound means `java.lang.Object` (JLS 4.4).
                saw_resolved |= bounds.is_empty();
                pending.extend(bounds);
            }
            TypeKind::Intersection(parts) => pending.extend(parts.iter().copied()),
            TypeKind::Array(_) if !cur.has_error(db) => {
                saw_resolved = true;
            }
            TypeKind::Applied { base, .. } if !cur.has_error(db) => {
                if is_switchable_integral_box(db, *base) {
                    return BoundSwitchStatus::UnboxesToInt;
                }
                saw_resolved = true;
            }
            _ => return BoundSwitchStatus::Incomplete,
        }
    }
    if saw_resolved {
        BoundSwitchStatus::NeedsPatternSwitch
    } else {
        BoundSwitchStatus::Incomplete
    }
}

/// Whether a Java switch selector of type `ty` unboxes to one of the classic
/// integral switch primitives (`char`, `byte`, `short`, or `int`), matching
/// javac's `Attr.visitSwitch` (`intSwitch = types.isAssignable(seltype, syms.intType)`).
pub fn java_switch_selector_unboxes_to_int<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
) -> bool {
    matches!(
        switch_selector_bound_status(db, view, ty),
        BoundSwitchStatus::UnboxesToInt
    )
}

/// Whether a Java switch selector of type `ty` requires pattern matching for
/// switch (Java 21+, JEP 441). Classic pre-21 selectors are `char`, `byte`,
/// `short`, `int`, any type (including a capture or type variable through
/// transitive bounds) that unboxes to one of them, concrete `java.lang.String`,
/// and concrete enum classes. Primitive, unresolved, error, or cyclic-bound
/// selectors return `false` for recovery or separate primitive-pattern gating.
pub fn java_switch_selector_needs_pattern_switch<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
) -> bool {
    match ty.kind(db) {
        TypeKind::Array(_) => true,
        TypeKind::TypeParam { .. } | TypeKind::Captured { .. } | TypeKind::Intersection(_) => {
            matches!(
                switch_selector_bound_status(db, view, ty),
                BoundSwitchStatus::NeedsPatternSwitch
            )
        }
        TypeKind::Applied { base, .. } => {
            match base.origin(db) {
                vlie_salsa::DeclOrigin::Local { .. } => {
                    return vlie_hir_queries::local_class_item(db, *base)
                        .is_some_and(|class| class.kind != vlie_item_tree::ClassKind::Enum);
                }
                vlie_salsa::DeclOrigin::Anonymous { .. } => return true,
                vlie_salsa::DeclOrigin::Source(_) | vlie_salsa::DeclOrigin::Bytecode => {}
                _ => return false,
            }
            if matches!(
                vlie_declaration_index::type_decl_in(db, view, *base).kind(db),
                vlie_declaration_types::DeclKind::Enum
            ) {
                return false;
            }
            let fqn = base.fqn(db);
            let switchable = fqn.is(vlie_salsa::WellKnownType::JavaLangString)
                || is_switchable_integral_box(db, *base);
            !switchable
        }
        _ => false,
    }
}

/// Primitive type denoted by `ty`, including numeric literals and Java boxed
/// wrappers (`java.lang.Integer` -> `Int`, `InferTy::IntLiteral` -> `Int`).
pub fn unboxed_primitive_infer<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: &InferTy<'db>,
) -> Option<PrimitiveType> {
    match ty {
        InferTy::IntLiteral => Some(PrimitiveType::Int),
        InferTy::LongLiteral => Some(PrimitiveType::Long),
        InferTy::FloatLiteral => Some(PrimitiveType::Float),
        InferTy::DoubleLiteral => Some(PrimitiveType::Double),
        InferTy::Resolved(t) => unboxed_primitive(db, *t),
        InferTy::Var(_) => None,
    }
}

/// The function a source file declares as `name`, with that file.
pub fn source_function<'a, 'db>(
    ctx: &'a InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<(FileId, &'a FunctionItem)> {
    match *name {
        ResolvedName::TopLevelFn { file, item_index } => {
            let tree = ctx.declarations(ctx.db.lookup_file(file)?);
            match tree.items.get(item_index as usize)? {
                Item::Function(function) => Some((file, function)),
                _ => None,
            }
        }
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => {
            let DeclOrigin::Source(file) = owner.origin(ctx.db) else {
                return None;
            };
            let tree = ctx.declarations(ctx.db.lookup_file(file)?);
            if ctx.type_decl(owner).is_kotlin_file_facade(ctx.db) {
                return match tree.items.get(member_index as usize)? {
                    Item::Function(function) => Some((file, function)),
                    _ => None,
                };
            }
            let class = vlie_declaration_index::class_item_for_fqn(tree, &owner.fqn(ctx.db))?;
            match class.members.get(member_index as usize)? {
                MemberItem::Method(function) => Some((file, function)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The class member that a call of `function` is recorded as: a top-level
/// function is a member of its file's facade class. `None` for a name that
/// is no class's member, such as a local function.
pub fn called_member<'db>(
    ctx: &InferenceContext<'db>,
    function: &ResolvedName<'db>,
) -> Option<(TypeId<'db>, u32)> {
    match *function {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => Some((owner, member_index)),
        ResolvedName::TopLevelFn { file, item_index } => ctx
            .db
            .lookup_file(file)
            .and_then(|sf| vlie_declaration_index::source_facade(ctx.db, sf))
            .map(|facade| (facade, item_index)),
        _ => None,
    }
}

/// The non-null class of a string in `view`'s language, `java.lang.String`
/// or `kotlin.String`.
pub fn string_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
) -> Type<'db> {
    if vlie_type_views::kotlin_view::is_kotlin(view) {
        return vlie_type_views::kotlin_view::builtin(db, view, "String");
    }
    java_lang_type(db, view, "String")
}

/// The non-null top class of `view`'s language, `java.lang.Object` or
/// `kotlin.Any`.
pub fn object_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
) -> Type<'db> {
    vlie_type_views::kotlin_view::top_class(db, view)
}

/// Build `java.lang.Class<T>` for a Java `.class` literal.
pub fn java_class_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    inner: Type<'db>,
) -> Type<'db> {
    let class_id = well_known_type_id(db, view, "Class");
    Type::new(
        db,
        TypeKind::Applied {
            base: class_id,
            args: Box::new([vlie_type_model::TypeArg::Invariant(inner)]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// Build `java.lang.Class<? extends T>`, the type of a `getClass()` call on
/// an expression whose erased type is `erased` (JLS 4.3.2).
pub fn java_get_class_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    erased: Type<'db>,
) -> Type<'db> {
    let class_id = well_known_type_id(db, view, "Class");
    Type::new(
        db,
        TypeKind::Applied {
            base: class_id,
            args: Box::new([vlie_type_model::TypeArg::Covariant(erased)]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// Whether `ty` contains `TypeKind::Error` or `TypeKind::InferVar`, which
/// [`vlie_type_display::TypePrinter`] would render as `<error>` or `<postponed>`.
///
/// Unlike [`Type::has_error`], this does not treat stdlib-less modeled Kotlin
/// builtins (`DeclOrigin::Error`) as unprintable.
pub fn has_unprintable_type<'db>(db: &'db dyn vlie_salsa::Db, ty: Type<'db>) -> bool {
    if ty.has_infer_var(db) {
        return true;
    }
    if !ty.has_error(db) {
        return false;
    }
    !vlie_type_views::kotlin_view::type_graph_all(db, ty, |cur, _| {
        !matches!(cur.kind(db), TypeKind::Error | TypeKind::InferVar { .. })
    })
}

/// The set of type-parameter names in scope for the function under inference —
/// the method's own type parameters plus those of the enclosing class. Used to
/// avoid mistaking a type-variable reference (`T`) for an unresolvable type when
/// reporting [`UnresolvedTypeRef`](vlie_diagnostics::DiagnosticKind::UnresolvedTypeRef).
pub fn in_scope_type_param_names<'db>(
    ctx: &InferenceContext<'db>,
) -> rustc_hash::FxHashSet<smol_str::SmolStr> {
    use vlie_item_tree::{Item, MemberItem};
    let mut names = rustc_hash::FxHashSet::default();
    let Some(sf) = ctx.db.lookup_file(ctx.func.file(ctx.db)) else {
        return names;
    };
    let tree = ctx.declarations(sf);
    let Some(item_loc) = ctx.func.item_loc(ctx.db) else {
        return names;
    };
    let mut add = |params: &[vlie_item_tree::TypeParam]| {
        names.extend(
            params
                .iter()
                .map(|tp| smol_str::SmolStr::new(tp.name.as_str())),
        );
    };
    // The class's type parameters and those of every class enclosing it.
    if let Some(Item::Class(top)) = tree.items.get(item_loc.top_level as usize) {
        let mut cls: &vlie_item_tree::ClassItem = top;
        add(&cls.type_params);
        for &idx in item_loc.nesting.iter() {
            let Some(MemberItem::Nested(inner)) = cls.members.get(idx as usize) else {
                break;
            };
            cls = inner;
            add(&cls.type_params);
        }
    }
    if let Some(f) = ctx.func.function_item(ctx.db, tree) {
        add(&f.type_params);
    }
    if let Some(property) = ctx.func.property_item(ctx.db, tree) {
        add(&property.type_params);
    }
    // A method of an anonymous or local class declares its own, inside the
    // declaring method's (`public <T extends Annotation> T getAnnotation(..)`
    // in an anonymous `AnnotatedElement`), and so does each such method a
    // class around the body is declared in.
    let mut func = Some(ctx.func);
    while let Some(f) = func {
        match vlie_hir_queries::inner_member_item(ctx.db, f) {
            Some(vlie_item_tree::MemberItem::Method(inner)) => add(&inner.type_params),
            Some(vlie_item_tree::MemberItem::Constructor(inner)) => add(&inner.type_params),
            _ => {}
        }
        func = f.inner_step(ctx.db).map(|_| f.parent(ctx.db));
    }
    names
}

/// A type in the signature of `ctx.func`, a member of an anonymous or local
/// class. The shared body-class signature resolver reads the member's own
/// type parameters before the class's lexical scopes (JLS 6.3, 6.4.1).
/// A field passes no `own`.
pub fn resolve_inner_signature_type<'db>(
    ctx: &InferenceContext<'db>,
    own: Option<(&[(&str, u16)], TypeId<'db>)>,
    type_ref: &vlie_item_tree::TypeRef,
) -> Type<'db> {
    let Some(class) = innermost_class(ctx) else {
        return Type::new_error(ctx.db);
    };
    vlie_type_hierarchy::supertypes::resolve_body_class_member_type_with_params(
        ctx.db,
        ctx.view,
        ctx.fim(),
        class,
        type_ref,
        own,
    )
}

/// The argument operand of a Kotlin operator expression that desugars to a
/// convention call (`a[i]` -> `a.get(i)`, `a + b` -> `a.plus(b)`,
/// `a in b` -> `b.contains(a)`), so it participates in partial completion
/// and nested-call refresh like an `Expr::Call` argument.
pub fn convention_argument<'db>(expr: &Expr<'db>) -> Option<ExprId<'db>> {
    match expr {
        Expr::Index { index, .. } => Some(*index),
        Expr::BinaryOp { lhs, rhs, op } => match binary_convention(*op)? {
            (_, Receives::Left) => Some(*rhs),
            (_, Receives::Right) => Some(*lhs),
        },
        _ => None,
    }
}

/// Whether `ty` is `kotlin.String` or `java.lang.String`.
pub fn is_string<'db>(db: &'db dyn vlie_salsa::Db, ty: Type<'db>) -> bool {
    let TypeKind::Applied { base, .. } = ty.kind(db) else {
        return false;
    };
    base.is(db, vlie_salsa::WellKnownType::JavaLangString)
        || vlie_declaration_index::kotlin_builtin_type_id(db, "String") == Some(*base)
}

/// The primitive that the number, `Char` or `Boolean` type `ty` stands for,
/// as a Kotlin class, a Java type or a literal.
pub fn number<'db>(db: &'db dyn vlie_salsa::Db, ty: &InferTy<'db>) -> Option<PrimitiveType> {
    unboxed_primitive_infer(db, ty).or_else(|| match ty {
        InferTy::Resolved(ty) => vlie_type_views::kotlin_view::primitive_of_kotlin_class(db, *ty),
        _ => None,
    })
}

/// Whether a class-file annotation binary name (`p.Outer$Inner` or `p.Ann$V1`)
/// matches a configured dotted FQN string (`p.Outer.Inner` or `p.Ann$V1`).
///
/// Fast-paths exact equality. When `binary_ann` contains `$`, resolves it in
/// `ctx.view` so nested annotations match their canonical dotted FQN while
/// top-level classes with literal `$` in their names do not collide with dotted
/// paths; falls back to `$` -> `.` replacement only when unresolved.
pub fn binary_annotation_matches(
    ctx: &InferenceContext<'_>,
    binary_ann: &str,
    target: &str,
) -> bool {
    binary_annotation_matches_in_view(ctx.db, ctx.view, binary_ann, target)
}

/// Replace inference variables throughout `ty` with their solved bindings.
/// An id absent from `solved` becomes `TypeKind::Error`, so no inference
/// variable reaches a final, diagnostic-visible type (REQ-2401). Traverse
/// the stored bounds of captures to keep their self-placeholders acyclic.
///
/// Needed by the fixup phase (`InferenceContext::fixup`) for the
/// return-position postponed-variable design: a deferred lambda's own body
/// (`infer_lambda_deferred`, Phase 2 of the walk) can solve an id *after*
/// the call whose return type embedded it was already recorded (Phase 1
/// finishes the whole function body, including that recording, before
/// Phase 2 ever runs) — this re-walk is what lets the already-recorded
/// expression type catch up. Takes `db` directly rather than
/// `&InferenceContext` so the fixup phase (which is consuming `self`, with
/// `self.table` already mutably borrowed in the same loop) can call it
/// without a borrow conflict.
pub fn substitute_solved_infer_vars<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: Type<'db>,
    solved: &FxHashMap<InferVarId, Type<'db>>,
) -> Type<'db> {
    // Any flavour, not just `BuilderReceiver`: invariant 2 of
    // `SPC-0570` ("Invariants") is that no inference variable escapes a
    // call's own resolution, so an unsolved one becomes `Error` here
    // rather than reaching `InferenceResult` or a diagnostic message.
    replace_infer_vars(db, ty, &|id, variable| {
        let solution = solved.get(&id).copied();
        let solution = solution.unwrap_or_else(|| Type::new_error(db));
        match variable.nullability(db) {
            Nullability::Nullable => solution.or_null(db),
            Nullability::Unknown if !matches!(solution.kind(db), TypeKind::Never) => {
                solution.with_top_nullability(db, Nullability::Unknown)
            }
            _ => solution,
        }
    })
}

/// The type parameter index encoded in a postponed variable's identity.
pub fn postponed_var_index(id: InferVarId) -> usize {
    (id.0 & 255) as usize
}

/// Commit the attributed expression's bounds to the body's constraint
/// system. An equality to a proper type also informs implicit receivers.
pub fn record_postponed_bindings<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    bindings: Vec<(InferVarId, Bound<'db>)>,
) {
    let db = ctx.db;
    for (id, bound) in bindings {
        if !ctx.pcla.record(db, id, bound, expr) {
            continue;
        }
        if bound.kind == BoundKind::Equal && !bound.ty.has_solver_state(db) {
            crate::pcla::fix_implicit_receivers(ctx, id, bound.ty);
        }
    }
}

/// `ty` with each inference variable replaced by what `of` gives for the
/// variable and its type there.
pub fn replace_infer_vars<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: Type<'db>,
    of: &dyn Fn(InferVarId, Type<'db>) -> Type<'db>,
) -> Type<'db> {
    if !ty.has_infer_var(db) {
        return ty;
    }
    let warning = ty
        .warning_enhancement(db)
        .map(|ew| vlie_type_model::WarningEnhancement {
            ty: replace_infer_vars(db, ew.ty, of),
            origin: ew.origin,
        });
    let recur = |t: Type<'db>| replace_infer_vars(db, t, of);
    let kind = match ty.kind(db) {
        TypeKind::InferVar { id, .. } => {
            let base = of(*id, ty);
            return match warning {
                Some(ew) => base.with_warning_enhancement(db, ew.ty, ew.origin),
                None => base,
            };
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
        captured @ TypeKind::Captured { .. } => captured.map_capture_bounds(recur),
        TypeKind::Flexible { lower, upper } => TypeKind::Flexible {
            lower: recur(*lower),
            upper: recur(*upper),
        },
        TypeKind::Error
        | TypeKind::Never
        | TypeKind::Unit
        | TypeKind::Primitive(_)
        | TypeKind::IntegerLiteral(_)
        | TypeKind::TypeParam { .. } => {
            return match warning {
                Some(ew) => ty.with_warning_enhancement(db, ew.ty, ew.origin),
                None => ty,
            };
        }
    };
    Type::new_with_warning(db, kind, ty.nullability(db), warning)
}

/// Forget what an earlier typing of the call `expr_id` inferred, and note
/// that a Kotlin one is typed against a target.
pub fn begin_call<'db>(ctx: &mut InferenceContext<'db>, expr_id: ExprId<'db>) {
    ctx.inferred_invocations.remove(&expr_id);
    ctx.in_progress.call_candidates.remove(&expr_id);
    ctx.in_progress.refused_call_candidates.remove(&expr_id);
    ctx.in_progress.reported_calls.remove(&expr_id);
    ctx.call_contract_narrowings.remove(&expr_id);
    if ctx.record_lowering_facts {
        ctx.in_progress.invocations.remove(&expr_id);
        ctx.kotlin_invocations.remove(&expr_id);
        ctx.intrinsic_signatures.remove(&expr_id);
        ctx.call_arg_targets.remove(&expr_id);
        ctx.in_progress.method_type_args.remove(&expr_id);
    }
    if !is_java(ctx) && matches!(ctx.current_expected(), Some(InferTy::Resolved(_))) {
        ctx.targeted_calls.insert(expr_id);
    }
}

/// Whether `ty` structurally contains *any* [`TypeKind::InferVar`] variable
/// (unlike `type_contains_postponed`, which checks for one specific id).
pub fn type_contains_any_postponed<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    ty.has_infer_var(ctx.db)
}

/// Substitute solved type-param values back into a `Type` that may contain
/// `TypeKind::TypeParam { owner, .. }` placeholders for `owner`.
///
/// A placeholder with no solved entry becomes `Error`: these are *method*
/// type parameters after solving, so a gap means inference genuinely failed
/// to determine one, not that the type is raw.
pub fn substitute_type_params<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    ty: Type<'db>,
    solved: &[Type<'db>],
) -> Type<'db> {
    vlie_type_views::owner_subst::substitute_owner_type_params(
        ctx.db,
        owner,
        ty,
        solved,
        Some(Type::new_error(ctx.db)),
    )
}

/// Whether `owner` is declared in Java, in source or on the classpath.
pub fn owner_is_java(ctx: &InferenceContext<'_>, owner: TypeId<'_>) -> bool {
    vlie_declaration_index::declaring_language(ctx.db, ctx.view, owner)
        == Some(vlie_salsa::Language::Java)
}

/// The classes the declared bounds of the type variable `owner`'s `index`-th
/// name (`declared_bounds::type_param_bound_classes`).
fn resolve_type_param_bounds<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> Vec<TypeId<'db>> {
    vlie_type_hierarchy::declared_bounds::type_param_bound_classes(ctx.db, ctx.view, owner, index)
        .to_vec()
}

/// Whether the `index`-th type parameter of `owner` is F-bounded on `owner`
/// itself — `SELF extends AbstractAssert<SELF, ACTUAL>` (AssertJ's own
/// self-typed builder pattern) declares its bound in terms of `AbstractAssert`
/// (`owner`), unlike an ordinary type parameter such as `java.lang.ref
/// .Reference<T>`'s unbounded `T`. Only an F-bounded parameter makes "a bare
/// wildcard-covered class type parameter resolves to the receiver's own type"
/// the correct substitution; for every other type parameter that shape must
/// go through ordinary JLS §5.1.10 capture conversion instead.
pub fn is_self_bounded_type_param<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> bool {
    resolve_type_param_bounds(ctx, owner, index)
        .into_iter()
        .any(|bound| bound == owner)
}

/// Like `resolve_type_param_bounds`, but keeps each bound's own type
/// arguments instead of
/// discarding them down to a bare `TypeId` — e.g. `<U extends Seq<T>>`'s
/// bound resolves here to `Seq<T>` (with `T` filled in), not just `Seq`.
///
/// Source and class-file signatures use the shared declared-bound reader.
/// If a declaration cannot be read, use the available nominal bounds.
/// An `Error`-origin owner has none.
///
/// Without this, looking up a method on a receiver typed as a doubly-bounded
/// method type parameter (`V extends Seq<U>`, `matrix: V`, `matrix.head()`
/// returning `U`) resolved the bound to bare `Seq` with no type argument —
/// `Seq<T>`'s own declared methods returning `T` (like `head()`) then had no
/// real argument to substitute `T` with, collapsing to `Error`/an
/// unsubstituted placeholder and breaking every further chained call
/// (`matrix.head().size()`) as an unresolved method (vavr's
/// `Collections.transposeNonEmptyMatrix`-shaped false positive).
pub fn resolve_type_param_bound_types<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> Vec<Type<'db>> {
    if !matches!(owner.origin(ctx.db), DeclOrigin::Error) {
        if let Some(types) = vlie_type_hierarchy::declared_bounds::declared_bound_types(
            ctx.db, ctx.view, owner, index,
        ) {
            return types;
        }
        // A missing declaration can still have available nominal bounds.
        return resolve_type_param_bounds(ctx, owner, index)
            .into_iter()
            .map(|base| {
                Type::new(
                    ctx.db,
                    TypeKind::Applied {
                        base,
                        args: Box::new([]),
                        outer: None,
                    },
                    Nullability::NotNull,
                )
            })
            .collect();
    }
    // An `Error`-origin owner has no declaration to read.
    Vec::new()
}

/// Language rules for top-level projection/wildcard capture conversion.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CaptureMode {
    /// Java (JLS §5.1.10): platform nullability on the capture and its bounds,
    /// `java.lang.Object` as the default upper bound.
    Java,
    /// Kotlin (K2 `captureFromArguments`): preserves Kotlin nullability on
    /// bounds and uses `kotlin.Any?` as the default upper bound for Kotlin
    /// declarations.
    Kotlin,
}

/// JLS 5.1.10 capture conversion of a Java type's own top-level wildcard
/// arguments: `? extends B` becomes a captured variable bounded above by `B`
/// met with the parameter's declared bound, `? super B` one bounded below by
/// `B` and above by the declared bound, and `?` one bounded by the declared
/// bound alone. A receiver is captured before its members are looked up, and
/// an argument before it constrains a call's inference variables (JLS
/// 15.12.2.2, 18.5.1). Each capture is fresh, so `site` tells this one from
/// any other capture in the same invocation (ADR-0541).
pub fn capture_java_type<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    site: CaptureSite,
) -> Type<'db> {
    capture_type(ctx, receiver, site, CaptureMode::Java)
}

/// K2 top-level projection capture conversion for a Kotlin argument or
/// extension receiver carrying `*`, `out`, or `in` projections: captures each
/// non-error, non-variable projection into a fresh [`TypeKind::Captured`] with
/// Kotlin nullability and `kotlin.Any?` default upper bounds so the constraint
/// solver can relate and approximate it accurately.
pub fn capture_kotlin_type<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    site: CaptureSite,
) -> Type<'db> {
    capture_type(ctx, ty, site, CaptureMode::Kotlin)
}

fn capture_type<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    site: CaptureSite,
    mode: CaptureMode,
) -> Type<'db> {
    let TypeKind::Applied { base, args, outer } = receiver.kind(ctx.db) else {
        return receiver;
    };
    let should_capture = |i: usize, a: &TypeArg<'db>| {
        u16::try_from(i).is_ok()
            && match a {
                TypeArg::Invariant(_) => false,
                TypeArg::Star => true,
                TypeArg::Covariant(t) | TypeArg::Contravariant(t) => {
                    mode == CaptureMode::Java
                        || (!vlie_inference_constraints::contains_unresolved_type(ctx.db, *t)
                            && !t.has_infer_var(ctx.db))
                }
            }
    };
    if !args.iter().enumerate().any(|(i, a)| should_capture(i, a)) {
        return receiver;
    }
    // JLS 5.1.10 / K2 puts all fresh captures simultaneously into every
    // declared bound: `DatabaseProvider<?, ?, ?>` for `<G extends
    // GlobalState<O, ?, C>, O extends ..., C extends ...>` captures `G` below
    // `GlobalState<CAP_O, ?, CAP_C>` even though `O` and `C` are declared
    // after `G`. So each bound is read with a placeholder for every captured
    // projection, which `Type::capture_group` resolves to the captures,
    // however the parameters bound each other.
    let mut captured: Vec<TypeArg<'db>> = args
        .iter()
        .enumerate()
        .map(|(i, a)| {
            if should_capture(i, a)
                && let Ok(idx) = u16::try_from(i)
            {
                TypeArg::Invariant(Type::capture_self_placeholder(ctx.db, *base, idx))
            } else {
                a.clone()
            }
        })
        .collect();
    // A Java capture's bounds are types, and a nullness annotation is no
    // part of a Java type (JLS 4.11), so `? super @NonNull T` admits a
    // `T` however its declaration annotates it. Kotlin preserves nullability.
    let normalize_bound = |t: Type<'db>| match mode {
        CaptureMode::Java => t.with_nullability_stripped(ctx.db),
        CaptureMode::Kotlin => t,
    };
    let declared: Vec<CaptureBounds<'db>> = args
        .iter()
        .enumerate()
        .filter_map(|(i, a)| {
            if !should_capture(i, a) {
                return None;
            }
            let idx = u16::try_from(i).ok()?;
            Some(CaptureBounds {
                index: idx,
                upper: normalize_bound(star_capture_bound_in_mode(
                    ctx, *base, idx, &captured, mode,
                )),
                lower: match a {
                    TypeArg::Contravariant(t) => Some(normalize_bound(*t)),
                    _ => None,
                },
            })
        })
        .collect();
    // A capture whose bounds are one type is that type, as javac's
    // `Types.capture` makes it: `List<? super Object>` captures to
    // `List<Object>`, which a `List<Object>` takes. javac decides it for one
    // parameter after another, so it reaches the bounds of the parameters
    // declared later, and one declared earlier is bounded by the capture.
    let mut bounds = meet_wildcard_bounds(ctx, *base, args, site, declared, mode);
    let mut exact: Vec<CaptureBounds<'db>> = Vec::new();
    for b in &mut bounds {
        let exact_at = |i: u16| exact.iter().find(|e| e.index == i).map(|e| e.upper);
        b.upper = b
            .upper
            .replace_capture_placeholders(ctx.db, *base, &exact_at);
        if b.lower == Some(b.upper) {
            exact.push(*b);
        }
    }
    let capture_null = match mode {
        CaptureMode::Java => Nullability::Unknown,
        CaptureMode::Kotlin => Nullability::NotNull,
    };
    let captures = Type::capture_group(ctx.db, *base, site, &bounds, capture_null);
    for (b, capture) in bounds.iter().zip(captures) {
        let is_exact = b.lower == Some(b.upper);
        captured[usize::from(b.index)] =
            TypeArg::Invariant(if is_exact { b.upper } else { capture });
    }
    let captured: Box<[TypeArg<'db>]> = captured.into_boxed_slice();
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: *base,
            args: captured,
            outer: *outer,
        },
        receiver.nullability(ctx.db),
    )
}

/// The upper bound of a wildcard at the owner's type-parameter position.
/// All declared bounds participate; the default is `Object` in Java and
/// `Any?` for an unbounded Kotlin declaration in Kotlin mode. The receiver's
/// own arguments substitute into the declared bounds without recursively
/// expanding self-bounded parameters.
pub fn star_capture_bound_in_mode<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    index: u16,
    args: &[TypeArg<'db>],
    mode: CaptureMode,
) -> Type<'db> {
    // JLS 5.1.10: the capture of the `index`-th argument is bounded by the
    // parameter's declared bound with the receiver's own arguments put in
    // for `owner`'s parameters, so `CollAssert<?, Collection<? extends E>,
    // E>`'s `SELF` reaches a `CollAssert<?, Collection<? extends E>, E>`
    // whose `ELEMENT` is `E`. A bound written raw stays raw, so the capture
    // of `?` for `<T extends Collection>` converts to a `Collection<String>`
    // unchecked (spring's `Jaxb2CollectionHttpMessageConverter<?>`); one known
    // only by its class keeps `?` for each argument.
    let written = vlie_type_hierarchy::declared_bounds::declared_bounds_as_written(
        ctx.db, ctx.view, owner, index,
    );
    let known_raw = written.is_some();
    let applied: Vec<Type<'db>> = written
        .unwrap_or_else(|| resolve_type_param_bound_types(ctx, owner, index))
        .into_iter()
        .flat_map(|bound| match bound.kind(ctx.db) {
            TypeKind::Intersection(parts) => parts.to_vec(),
            _ => vec![bound],
        })
        .filter_map(|bound| match bound.kind(ctx.db) {
            TypeKind::Applied { .. }
                if known_raw
                    && vlie_type_hierarchy::supertypes::is_raw_class_type(
                        ctx.db, ctx.view, bound,
                    ) =>
            {
                Some(bound)
            }
            TypeKind::Applied {
                base,
                args: bound_args,
                ..
            } if bound_args.is_empty() => {
                let arity = vlie_hir_queries::class_type_params(ctx.db, ctx.view, *base).len();
                Some(Type::new(
                    ctx.db,
                    TypeKind::Applied {
                        base: *base,
                        args: std::iter::repeat_n(TypeArg::Star, arity).collect(),
                        outer: None,
                    },
                    bound.nullability(ctx.db),
                ))
            }
            TypeKind::Applied { .. } | TypeKind::TypeParam { .. } => {
                Some(substitute_capture_args(ctx, bound, owner, args))
            }
            _ => None,
        })
        .collect();
    match applied.len() {
        0 => match mode {
            CaptureMode::Kotlin if !owner_is_java(ctx, owner) => {
                let any = vlie_type_views::kotlin_view::builtin(ctx.db, ctx.view, "Any");
                Type::new(ctx.db, any.kind(ctx.db).clone(), Nullability::Nullable)
            }
            _ => object_type(ctx.db, ctx.view),
        },
        1 => applied[0],
        _ => {
            let nullability = match mode {
                CaptureMode::Kotlin
                    if applied.iter().all(|t| {
                        vlie_type_hierarchy::kotlin_nullability::holds_null(ctx.db, ctx.view, *t)
                    }) =>
                {
                    Nullability::Nullable
                }
                _ => Nullability::NotNull,
            };
            Type::new(
                ctx.db,
                TypeKind::Intersection(applied.into_boxed_slice()),
                nullability,
            )
        }
    }
}

/// `ty` with each placeholder of `owner`'s type parameters replaced by the
/// receiver's argument at that index. A wildcard argument takes a type
/// argument position as itself (`? extends ?` being `?`), and a top-level
/// position as its upper bound, `Object` for `?` and `? super`. A
/// placeholder with no argument, which a raw receiver leaves, becomes `?`.
fn substitute_capture_args<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    owner: TypeId<'db>,
    args: &[TypeArg<'db>],
) -> Type<'db> {
    substitute_capture_args_depth(ctx, ty, owner, args, 0)
}

fn substitute_capture_args_depth<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    owner: TypeId<'db>,
    args: &[TypeArg<'db>],
    depth: usize,
) -> Type<'db> {
    let db = ctx.db;
    if depth >= MAX_DEPTH || !ty.has_type_param(db) {
        return ty;
    }
    let arg_of = |index: u16| {
        args.get(usize::from(index))
            .cloned()
            .unwrap_or(TypeArg::Star)
    };
    match ty.kind(db) {
        TypeKind::TypeParam { owner: o, index } if *o == owner => match arg_of(*index) {
            TypeArg::Invariant(t) | TypeArg::Covariant(t) => t,
            TypeArg::Contravariant(_) | TypeArg::Star => object_type(db, ctx.view),
        },
        TypeKind::Applied {
            base,
            args: inner,
            outer,
        } => {
            let inner: Box<[TypeArg<'db>]> = inner
                .iter()
                .map(|a| substitute_capture_arg(ctx, a, owner, args, depth + 1))
                .collect();
            let outer =
                outer.map(|o| substitute_capture_args_depth(ctx, o, owner, args, depth + 1));
            Type::new(
                db,
                TypeKind::Applied {
                    base: *base,
                    args: inner,
                    outer,
                },
                ty.nullability(db),
            )
        }
        TypeKind::Array(elem) => Type::new(
            db,
            TypeKind::Array(substitute_capture_args_depth(
                ctx,
                *elem,
                owner,
                args,
                depth + 1,
            )),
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
                    .map(|r| substitute_capture_args_depth(ctx, r, owner, args, depth + 1)),
                params: params
                    .iter()
                    .map(|p| substitute_capture_args_depth(ctx, *p, owner, args, depth + 1))
                    .collect(),
                ret: substitute_capture_args_depth(ctx, *ret, owner, args, depth + 1),
                suspend: *suspend,
            },
            ty.nullability(db),
        ),
        TypeKind::Flexible { lower, upper } => Type::new(
            db,
            TypeKind::Flexible {
                lower: substitute_capture_args_depth(ctx, *lower, owner, args, depth + 1),
                upper: substitute_capture_args_depth(ctx, *upper, owner, args, depth + 1),
            },
            ty.nullability(db),
        ),
        TypeKind::Intersection(parts) => Type::new(
            db,
            TypeKind::Intersection(
                parts
                    .iter()
                    .map(|p| substitute_capture_args_depth(ctx, *p, owner, args, depth + 1))
                    .collect(),
            ),
            ty.nullability(db),
        ),
        _ => ty,
    }
}

/// One type argument of a bound under [`substitute_capture_args`].
fn substitute_capture_arg<'db>(
    ctx: &InferenceContext<'db>,
    arg: &TypeArg<'db>,
    owner: TypeId<'db>,
    args: &[TypeArg<'db>],
    depth: usize,
) -> TypeArg<'db> {
    let placeholder = |t: &Type<'db>| match t.kind(ctx.db) {
        TypeKind::TypeParam { owner: o, index } if *o == owner => Some(
            args.get(usize::from(*index))
                .cloned()
                .unwrap_or(TypeArg::Star),
        ),
        _ => None,
    };
    match arg {
        TypeArg::Invariant(t) => placeholder(t).unwrap_or_else(|| {
            TypeArg::Invariant(substitute_capture_args_depth(ctx, *t, owner, args, depth))
        }),
        TypeArg::Covariant(t) => match placeholder(t) {
            Some(TypeArg::Invariant(x) | TypeArg::Covariant(x)) => TypeArg::Covariant(x),
            Some(_) => TypeArg::Star,
            None => TypeArg::Covariant(substitute_capture_args_depth(ctx, *t, owner, args, depth)),
        },
        TypeArg::Contravariant(t) => match placeholder(t) {
            Some(TypeArg::Invariant(x) | TypeArg::Contravariant(x)) => TypeArg::Contravariant(x),
            Some(_) => TypeArg::Star,
            None => {
                TypeArg::Contravariant(substitute_capture_args_depth(ctx, *t, owner, args, depth))
            }
        },
        TypeArg::Star => TypeArg::Star,
    }
}

/// The capture of `ty`, the type of the Java expression `id`, identified by
/// that expression (ADR-0610).
pub fn capture_at_expression<'db>(
    ctx: &InferenceContext<'db>,
    id: ExprId<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    capture_java_type(ctx, ty, CaptureSite::Expression(id.into_raw().into_u32()))
}
