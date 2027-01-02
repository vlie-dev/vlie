// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared JVM descriptor erasure for source type references, Kotlin type
//! aliases, type variables, and resolved semantic types.

use std::fmt::Write;

use rustc_hash::FxHashSet;
use vlie_core::Language;
use vlie_item_tree::{MemberItem, Modifiers, PrimitiveType, TypeParam, TypeRef};
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};
use vlie_type_model::{Type, TypeArg, TypeKind};

use super::binary_name;

/// The highest arity Kotlin emits a numbered `kotlin.jvm.functions.FunctionN`
/// interface for; higher arities erase to `kotlin.jvm.functions.FunctionN`.
const MAX_FUNCTION_ARITY: usize = 22;

/// Append the JVM descriptor of a Kotlin function type with JVM `arity`.
pub(crate) fn kotlin_function_descriptor(arity: usize, out: &mut String) {
    if arity <= MAX_FUNCTION_ARITY {
        let _ = write!(out, "Lkotlin/jvm/functions/Function{arity};");
    } else {
        out.push_str("Lkotlin/jvm/functions/FunctionN;");
    }
}

/// The JVM arity of a named Kotlin function interface (`kotlin.FunctionK`,
/// `kotlin.jvm.functions.FunctionK`, `kotlin.FunctionN`, or
/// `kotlin.coroutines.SuspendFunctionK`), or `None` for any other type.
pub(crate) fn named_kotlin_function_arity(package: &str, simple: &str) -> Option<usize> {
    use vlie_binary_declarations::kotlin_model::parse_canonical_arity;
    match package {
        "kotlin" | "kotlin.jvm.functions" => {
            if simple == "FunctionN" {
                return Some(MAX_FUNCTION_ARITY + 1);
            }
            simple
                .strip_prefix("Function")
                .and_then(parse_canonical_arity)
        }
        "kotlin.coroutines" => simple
            .strip_prefix("SuspendFunction")
            .and_then(parse_canonical_arity)
            .map(|arity| arity.saturating_add(1)),
        _ => None,
    }
}

/// Expand `ty` when it names a Kotlin typealias visible from `owner`.
fn expand_alias_in(db: &dyn Db, owner: TypeId<'_>, ty: &TypeRef) -> Option<TypeRef> {
    let file = owner_file(db, owner)?;
    let enclosing = enclosing_source_types(db, owner, file);
    let loc = vlie_declarations_kotlin::type_alias_in_scope(db, file, &enclosing, ty)?;
    vlie_declarations_kotlin::expand_type_alias_loc(db, file, loc, ty)
}

/// Unwrap Java `T[]`, Kotlin `Array<T>` / `Array<out T>`, and Kotlin
/// typealiases in `owner`'s scope, returning the element type, total array
/// dimensions, and whether the innermost unwrapped array boxes primitive
/// elements (true for `kotlin.Array`, false for Java `T[]`).
pub fn array_element_in(db: &dyn Db, owner: TypeId<'_>, ty: &TypeRef) -> (TypeRef, usize, bool) {
    array_element_in_scope(db, owner, ty, &[])
}

/// The array element as seen from a member whose type parameters may
/// shadow names of classes and type aliases.
fn array_element_in_scope(
    db: &dyn Db,
    owner: TypeId<'_>,
    ty: &TypeRef,
    scopes: &[TypeParamScope<'_>],
) -> (TypeRef, usize, bool) {
    let mut current = ty.clone();
    let mut dimensions = 0usize;
    let mut boxed = false;
    for _ in 0..32 {
        match current {
            TypeRef::Annotated { inner, .. } | TypeRef::DefinitelyNonNull(inner) => {
                current = *inner;
            }
            TypeRef::Array { element, .. } => {
                dimensions += 1;
                boxed = false;
                current = *element;
            }
            TypeRef::Named { .. } => {
                if type_variable_name(&current)
                    .is_some_and(|name| declared_parameter(scopes, 0, name).is_some())
                {
                    break;
                }
                if let Some(expanded) = expand_alias_in(db, owner, &current) {
                    current = expanded;
                    continue;
                }
                let is_kotlin_array = resolve_in(db, owner, &current).is_some_and(|tid| {
                    let fqn = tid.fqn(db);
                    fqn.package == "kotlin" && fqn.class_path.as_ref() == ["Array"]
                });
                if is_kotlin_array
                    && let TypeRef::Named { ref type_args, .. } = current
                    && let Some(arg) = type_args.first().map(TypeRef::unannotated)
                {
                    let inner = match arg {
                        TypeRef::Wildcard {
                            bound: Some((vlie_item_tree::WildcardBound::Extends, inner)),
                        } => Some(inner.as_ref().clone()),
                        TypeRef::Wildcard { .. } => None,
                        other => Some(other.clone()),
                    };
                    if let Some(inner) = inner {
                        dimensions += 1;
                        boxed = true;
                        current = inner;
                        continue;
                    }
                }
                break;
            }
            _ => break,
        }
    }
    (current, dimensions, boxed)
}

/// Erase a parameter type, leaving type variables open for override checks.
pub fn open_parameter_erasure(db: &dyn Db, owner: TypeId<'_>, ty: &TypeRef) -> Option<String> {
    let (element, _, _) = array_element_in(db, owner, ty);
    let variable = match &element {
        TypeRef::TypeVariable { .. } => true,
        named @ TypeRef::Named { .. } => resolve_in(db, owner, named).is_none(),
        _ => false,
    };
    (!variable).then(|| {
        let mut out = String::new();
        descriptor(db, owner, ty, &mut out);
        out
    })
}

/// The parameters of member `index` of `owner` as the JVM tells two methods
/// apart (JLS 8.4.2): each with its erasure, a type variable's being its
/// leftmost bound or `Object`, or `None` where it doesn't resolve.
pub fn erased_parameters<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: u32,
) -> Vec<(Option<String>, TypeRef)> {
    erased(
        db,
        (owner, index),
        super::param_type_refs(db, view, owner, index),
    )
}

/// The parameters of the JVM method of member `index` of `owner`, each with
/// its erasure, as [`erased_parameters`] gives those of a call.
pub fn erased_jvm_parameters<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: u32,
) -> Vec<(Option<String>, TypeRef)> {
    erased(
        db,
        (owner, index),
        super::jvm_param_type_refs(db, view, owner, index),
    )
}

/// `types`, each with its erasure in the scope of the member `index` of
/// `owner`.
fn erased(
    db: &dyn Db,
    (owner, index): (TypeId<'_>, u32),
    types: Vec<TypeRef>,
) -> Vec<(Option<String>, TypeRef)> {
    types
        .into_iter()
        .map(|ty| (parameter_erasure(db, owner, index, &ty), ty))
        .collect()
}

/// Erase a parameter type in its member's scope, including a type
/// variable's leftmost bound or Object.
pub fn parameter_erasure(
    db: &dyn Db,
    owner: TypeId<'_>,
    index: u32,
    ty: &TypeRef,
) -> Option<String> {
    let scopes = member_type_param_scopes(db, owner, index).unwrap_or_default();
    let (element, dimensions, _) = array_element_in_scope(db, owner, ty, &scopes);
    if let Some(name) = type_variable_name(&element)
        && declared_parameter(&scopes, 0, name).is_some()
    {
        let bound = match erased_bound(db, &scopes, name, ErasureScope::AllVisible) {
            Ok(erased) => erased,
            Err(bound) => {
                let mut out = String::new();
                let (declaring, bound) = bound?;
                descriptor_inner(db, declaring, &bound, true, 0, &mut out);
                out
            }
        };
        return Some("[".repeat(dimensions) + &bound);
    }
    open_parameter_erasure(db, owner, ty)
}

/// The erasure of a parameter type that is a type variable of `member`
/// itself, or an array of one. `None` for any other type, and for a variable
/// bounded by one of the class's, which each subtype replaces.
pub fn own_variable_erasure<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    member: vlie_hir_queries::MemberId<'db>,
    ty: &TypeRef,
) -> Option<String> {
    let owner = member.owner;
    let scopes = if matches!(owner.origin(db), DeclOrigin::Bytecode) {
        let decl = crate::navigation::type_decl(db, view, owner);
        let declared = decl.member_generic_signature(db, member.index)?;
        let own = declared.into_vec().into_iter().map(|param| TypeParam {
            name: param.name,
            bounds: param.bounds,
            variance: param.variance,
            is_reified: param.is_reified,
            annotations: Box::default(),
        });
        vec![TypeParamScope {
            owner,
            params: own.collect(),
        }]
    } else {
        member_type_param_scopes(db, owner, member.index)?
    };
    let (element, dimensions, _) = array_element_in_scope(db, owner, ty, &scopes);
    let name = type_variable_name(&element)?;
    let bound = erased_bound(db, &scopes, name, ErasureScope::MemberOnly).ok()?;
    Some("[".repeat(dimensions) + &bound)
}

/// The name of a type written as a type variable is: unqualified. A class
/// can be written so too.
fn type_variable_name(ty: &TypeRef) -> Option<&str> {
    match ty {
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            ..
        } if qualifier.is_empty() && type_args.is_empty() => Some(name.as_str()),
        TypeRef::TypeVariable { name, .. } => Some(name.as_str()),
        _ => None,
    }
}

/// Whether two parameter lists erase alike. A parameter whose erasure
/// doesn't resolve is compared as written, and two that neither resolves nor
/// spells count as alike, so an unsure edit is refused.
pub fn same_erasure(
    mine: &[(Option<String>, TypeRef)],
    theirs: &[(Option<String>, TypeRef)],
) -> bool {
    mine.len() == theirs.len()
        && mine
            .iter()
            .zip(theirs)
            .all(|((a, a_ref), (b, b_ref))| match (a, b) {
                (Some(a), Some(b)) => a == b,
                _ => match (written_erasure(a_ref), written_erasure(b_ref)) {
                    (Some(a), Some(b)) => a == b,
                    _ => true,
                },
            })
}

/// The erasure of `ty` as the source spells it, without type arguments, for
/// a parameter whose type doesn't resolve; `None` for a form it can't spell.
fn written_erasure(ty: &TypeRef) -> Option<String> {
    match ty.unannotated() {
        TypeRef::Named {
            qualifier, name, ..
        } => Some(
            qualifier
                .iter()
                .chain(std::iter::once(name))
                .map(|segment| segment.as_str())
                .collect::<Vec<_>>()
                .join("."),
        ),
        TypeRef::Array { element, .. } => written_erasure(element).map(|e| e + "[]"),
        TypeRef::Primitive(primitive) => Some(format!("{primitive:?}")),
        _ => None,
    }
}

/// One lexical declaration's type parameters and the type whose scope
/// resolves their written bounds. An inner class may shadow a class name
/// in an enclosing type parameter's bound without changing that bound.
struct TypeParamScope<'db> {
    owner: TypeId<'db>,
    params: Vec<TypeParam>,
}

/// The scope and index of a named type parameter, as it is visible from
/// `from`. A type parameter shadows a class or an alias of the same name.
fn declared_parameter(
    scopes: &[TypeParamScope<'_>],
    from: usize,
    name: &str,
) -> Option<(usize, usize)> {
    scopes
        .iter()
        .enumerate()
        .skip(from)
        .find_map(|(scope, declared)| {
            let at = declared
                .params
                .iter()
                .position(|p| p.name.as_str() == name)?;
            Some((scope, at))
        })
}

#[derive(Clone, Copy)]
enum ErasureScope {
    AllVisible,
    MemberOnly,
}

/// The erased descriptor of the bound that the type variable `name` of
/// `scopes` leads to, `Object` for one without a bound or in a cycle. The
/// error holds the bound that names a variable `scopes` doesn't declare, or
/// nothing when `name` is that variable.
fn erased_bound<'db>(
    db: &'db dyn Db,
    scopes: &[TypeParamScope<'db>],
    name: &str,
    search: ErasureScope,
) -> Result<String, Option<(TypeId<'db>, TypeRef)>> {
    let mut visited: FxHashSet<(usize, usize)> = FxHashSet::default();
    let mut from = 0;
    let mut name = smol_str::SmolStr::new(name);
    let mut last = None;
    loop {
        let Some((scope, at)) = declared_parameter(scopes, from, name.as_str()) else {
            return Err(last);
        };
        if matches!(search, ErasureScope::MemberOnly) && scope != 0 {
            return Err(last);
        }
        let declaring = &scopes[scope];
        let owner = declaring.owner;
        let Some(bound) = declaring.params[at]
            .bounds
            .first()
            .filter(|_| visited.insert((scope, at)))
        else {
            return Ok("Ljava/lang/Object;".to_owned());
        };
        let bound = if type_variable_name(unwrap_wrappers(bound))
            .is_some_and(|name| declared_parameter(scopes, scope, name).is_some())
        {
            bound.clone()
        } else {
            expand_alias_in(db, owner, bound).unwrap_or_else(|| bound.clone())
        };
        let next = match unwrap_wrappers(&bound) {
            TypeRef::TypeVariable { name, .. } => Some(name),
            unwrapped @ TypeRef::Named {
                qualifier,
                name,
                type_args,
                ..
            } if qualifier.is_empty()
                && type_args.is_empty()
                && (declared_parameter(scopes, scope, name.as_str()).is_some()
                    || resolve_in(db, owner, unwrapped).is_none()) =>
            {
                Some(name)
            }
            _ => None,
        };
        let Some(next) = next else {
            let mut out = String::new();
            descriptor_inner(db, owner, &bound, true, 0, &mut out);
            return Ok(out);
        };
        name = next.as_str().into();
        from = scope;
        last = Some((owner, bound));
    }
}

fn unwrap_wrappers(mut ty: &TypeRef) -> &TypeRef {
    loop {
        match ty {
            TypeRef::Annotated { inner, .. } | TypeRef::DefinitelyNonNull(inner) => ty = inner,
            _ => return ty,
        }
    }
}

/// The type-parameter scopes visible to member `index` of `owner`, ordered
/// innermost to outermost and respecting static/non-inner boundaries. The
/// first holds the member's own type parameters, if any.
fn member_type_param_scopes<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    index: u32,
) -> Option<Vec<TypeParamScope<'db>>> {
    match owner.origin(db) {
        DeclOrigin::Source(file) => {
            let source = db.lookup_file(file)?;
            let language = source.language(db);
            let tree = vlie_item_tree::queries::item_tree(db, source);
            let fqn = owner.fqn(db);
            let mut scopes = Vec::new();
            if let Some(class) = vlie_declaration_index::class_item_for_fqn(tree, &fqn) {
                let (own, sees_enclosing) = match class.members.get(index as usize) {
                    Some(MemberItem::Method(f)) => (
                        f.type_params.to_vec(),
                        !f.modifiers.contains(Modifiers::STATIC),
                    ),
                    Some(MemberItem::Constructor(c)) => (c.type_params.to_vec(), true),
                    Some(MemberItem::Property(p)) => (
                        p.type_params.to_vec(),
                        !p.modifiers.contains(Modifiers::STATIC),
                    ),
                    Some(MemberItem::Field(f)) => {
                        (Vec::new(), !f.modifiers.contains(Modifiers::STATIC))
                    }
                    _ => return None,
                };
                scopes.push(TypeParamScope { owner, params: own });
                if sees_enclosing {
                    push_enclosing_class_type_params(
                        db,
                        tree,
                        file,
                        &fqn.package,
                        &fqn.class_path,
                        language,
                        &mut scopes,
                    );
                }
            } else {
                let own = match tree.items.get(index as usize)? {
                    vlie_item_tree::Item::Function(f) => f.type_params.to_vec(),
                    vlie_item_tree::Item::Property(p) => p.type_params.to_vec(),
                    _ => return None,
                };
                scopes.push(TypeParamScope { owner, params: own });
            }
            Some(scopes)
        }
        DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. } => {
            let source = db.lookup_file(file)?;
            let language = source.language(db);
            let tree = vlie_item_tree::queries::item_tree(db, source);
            let mut scopes = Vec::new();
            let member = vlie_hir_queries::local_or_anon_members(db, owner)?
                .get(index as usize)?
                .clone();
            let own = match member {
                MemberItem::Method(f) => f.type_params.to_vec(),
                MemberItem::Constructor(c) => c.type_params.to_vec(),
                MemberItem::Property(p) => p.type_params.to_vec(),
                MemberItem::Field(_) => Vec::new(),
                _ => return None,
            };
            scopes.push(TypeParamScope { owner, params: own });
            if let Some(enclosing) = enclosing_class_path_for(db, owner, source) {
                push_enclosing_class_type_params(
                    db,
                    tree,
                    file,
                    &owner.fqn(db).package,
                    &enclosing,
                    language,
                    &mut scopes,
                );
            }
            Some(scopes)
        }
        _ => None,
    }
}

fn push_enclosing_class_type_params<'db>(
    db: &'db dyn Db,
    tree: &vlie_item_tree::ItemTree,
    file: FileId,
    package: &smol_str::SmolStr,
    class_path: &[smol_str::SmolStr],
    language: Language,
    scopes: &mut Vec<TypeParamScope<'db>>,
) {
    let mut chain = Vec::new();
    for depth in 1..=class_path.len() {
        let Some(loc) = vlie_declaration_index::locate_class_path(tree, &class_path[..depth])
        else {
            break;
        };
        let Some(class) = vlie_declaration_index::navigate_class_item(tree, &loc) else {
            break;
        };
        chain.push(class);
    }
    let mut index = chain.len();
    while index > 0 {
        index -= 1;
        let current = chain[index];
        if !current.type_params.is_empty() {
            let fqn = vlie_salsa::FqName::new(package.clone(), class_path[..=index].into());
            let owner = TypeId::new(db, DeclOrigin::Source(file), fqn);
            scopes.push(TypeParamScope {
                owner,
                params: current.type_params.to_vec(),
            });
        }
        if index > 0 {
            let parent = chain[index - 1];
            if !vlie_ide_invalidation::declarations::each::sees_type_params_of(
                current, parent, language,
            ) {
                break;
            }
        }
    }
}

/// Append the JVM field descriptor of `ty`, as it reads in `owner`'s scope.
pub fn descriptor(db: &dyn Db, owner: TypeId<'_>, ty: &TypeRef, out: &mut String) {
    descriptor_inner(db, owner, ty, false, 0, out);
}

fn descriptor_inner(
    db: &dyn Db,
    owner: TypeId<'_>,
    ty: &TypeRef,
    boxed: bool,
    depth: usize,
    out: &mut String,
) {
    if depth >= 32 {
        out.push_str("Ljava/lang/Object;");
        return;
    }
    match ty {
        TypeRef::Primitive(p) => {
            if boxed {
                out.push_str("Ljava/lang/");
                out.push_str(primitive_box(*p));
                out.push(';');
            } else {
                out.push(primitive_letter(*p));
            }
        }
        TypeRef::Array { element, .. } => {
            out.push('[');
            descriptor_inner(db, owner, element, false, depth + 1, out);
        }
        // A class file's type variable, which a `Named` one below also
        // writes as `Object` when nothing resolves it.
        TypeRef::TypeVariable { .. } => out.push_str("Ljava/lang/Object;"),
        TypeRef::Named {
            type_args,
            nullable,
            ..
        } => {
            if let Some(expanded) = expand_alias_in(db, owner, ty) {
                descriptor_inner(db, owner, &expanded, boxed, depth + 1, out);
                return;
            }
            let resolved = resolve_in(db, owner, ty);
            let Some(tid) = resolved else {
                // A type variable, or a name nothing resolves.
                out.push_str("Ljava/lang/Object;");
                return;
            };
            let fqn = tid.fqn(db);
            if let [simple] = fqn.class_path.as_ref() {
                if let Some(arity) = named_kotlin_function_arity(&fqn.package, simple.as_str()) {
                    kotlin_function_descriptor(arity, out);
                    return;
                }
                // A Kotlin primitive compiles to the JVM primitive, or to its
                // box when nullable or inside `kotlin.Array<T>`.
                if fqn.package == "kotlin" {
                    if let Some((letter, boxed_name)) = kotlin_primitive(simple.as_str()) {
                        if !boxed && *nullable == vlie_type_model::Nullability::NotNull {
                            out.push(letter);
                        } else {
                            out.push_str("Ljava/lang/");
                            out.push_str(boxed_name);
                            out.push(';');
                        }
                        return;
                    }
                    if let Some((letter, _)) = simple
                        .as_str()
                        .strip_suffix("Array")
                        .and_then(kotlin_primitive)
                    {
                        out.push('[');
                        out.push(letter);
                        return;
                    }
                    if simple.as_str() == "Array" {
                        out.push('[');
                        match type_args.first().map(TypeRef::unannotated) {
                            Some(TypeRef::Wildcard {
                                bound: Some((vlie_item_tree::WildcardBound::Extends, inner)),
                            }) => descriptor_inner(db, owner, inner, true, depth + 1, out),
                            Some(TypeRef::Wildcard { .. }) | None => {
                                out.push_str("Ljava/lang/Object;");
                            }
                            Some(inner) => descriptor_inner(db, owner, inner, true, depth + 1, out),
                        }
                        return;
                    }
                }
            }
            out.push('L');
            out.push_str(&binary_name(db, tid));
            out.push(';');
        }
        TypeRef::Function {
            context,
            receiver,
            params,
            suspend,
            ..
        } => {
            let arity = context.len()
                + usize::from(receiver.is_some())
                + params.len()
                + usize::from(*suspend);
            kotlin_function_descriptor(arity, out);
        }
        // A type annotation and `T & Any` leave the erased descriptor alone.
        TypeRef::Annotated { inner, .. } | TypeRef::DefinitelyNonNull(inner) => {
            descriptor_inner(db, owner, inner, boxed, depth + 1, out);
        }
        TypeRef::Wildcard { .. } | TypeRef::Intersection(_) | TypeRef::Error => {
            out.push_str("Ljava/lang/Object;");
        }
    }
}

/// The JVM descriptor of a resolved semantic `Type`, or `None` for open type
/// parameters and error/unknown types.
pub fn type_descriptor(db: &dyn Db, ty: Type<'_>, boxed: bool) -> Option<String> {
    let mut out = String::new();
    append_type_descriptor(db, ty, boxed, 0, &mut out)?;
    Some(out)
}

fn append_type_descriptor(
    db: &dyn Db,
    ty: Type<'_>,
    boxed: bool,
    depth: usize,
    out: &mut String,
) -> Option<()> {
    if depth >= 32 {
        return None;
    }
    match ty.kind(db) {
        TypeKind::Primitive(p) => {
            if boxed || ty.nullability(db) != vlie_type_model::Nullability::NotNull {
                let _ = write!(out, "L{};", p.boxed_class_name().replace('.', "/"));
            } else {
                out.push(kotlin_primitive(p.kotlin_name())?.0);
            }
            Some(())
        }
        TypeKind::Unit => {
            out.push_str("Lkotlin/Unit;");
            Some(())
        }
        TypeKind::Never => {
            out.push_str("Ljava/lang/Void;");
            Some(())
        }
        TypeKind::Array(element) => {
            out.push('[');
            append_type_descriptor(db, *element, false, depth + 1, out)
        }
        TypeKind::Function {
            receiver,
            params,
            suspend,
            ..
        } => {
            let arity = usize::from(receiver.is_some()) + params.len() + usize::from(*suspend);
            kotlin_function_descriptor(arity, out);
            Some(())
        }
        TypeKind::Flexible { lower, .. } => {
            append_type_descriptor(db, *lower, boxed, depth + 1, out)
        }
        TypeKind::Applied { base, args, .. } => {
            let fqn = base.fqn(db);
            if let [simple] = fqn.class_path.as_ref() {
                if let Some(arity) = named_kotlin_function_arity(&fqn.package, simple.as_str()) {
                    kotlin_function_descriptor(arity, out);
                    return Some(());
                }
                if fqn.package == "kotlin" {
                    if let Some((letter, boxed_name)) = kotlin_primitive(simple.as_str()) {
                        if !boxed && ty.nullability(db) == vlie_type_model::Nullability::NotNull {
                            out.push(letter);
                        } else {
                            let _ = write!(out, "Ljava/lang/{boxed_name};");
                        }
                        return Some(());
                    }
                    if let Some((letter, _)) = simple
                        .as_str()
                        .strip_suffix("Array")
                        .and_then(kotlin_primitive)
                    {
                        out.push('[');
                        out.push(letter);
                        return Some(());
                    }
                    if simple.as_str() == "Array" {
                        out.push('[');
                        match args.first() {
                            Some(TypeArg::Invariant(inner) | TypeArg::Covariant(inner)) => {
                                return append_type_descriptor(db, *inner, true, depth + 1, out);
                            }
                            _ => {
                                out.push_str("Ljava/lang/Object;");
                                return Some(());
                            }
                        }
                    }
                }
            }
            out.push('L');
            out.push_str(&binary_name(db, *base));
            out.push(';');
            Some(())
        }
        _ => None,
    }
}

/// The type `ty` names in `owner`'s scope.
pub fn resolve_in<'db>(db: &'db dyn Db, owner: TypeId<'db>, ty: &TypeRef) -> Option<TypeId<'db>> {
    let Some(file) = owner_file(db, owner) else {
        // A class file names its types fully qualified.
        let TypeRef::Named {
            qualifier, name, ..
        } = ty.unannotated()
        else {
            return None;
        };
        let package: Vec<&str> = qualifier.iter().map(|n| n.as_str()).collect();
        return vlie_declaration_index::resolve_type_id(db, &package.join("."), name.as_str());
    };
    let source = db.lookup_file(file)?;
    let imports = vlie_name_resolution::file_import_map(db, source);
    let enclosing = enclosing_class_path_for(db, owner, source)
        .unwrap_or_else(|| owner.fqn(db).class_path.to_vec());
    vlie_name_resolution::resolve_type_ref_to_id_in_class_scope(db, &imports, ty, &enclosing)
}

fn owner_file(db: &dyn Db, owner: TypeId<'_>) -> Option<FileId> {
    match owner.origin(db) {
        DeclOrigin::Source(file)
        | DeclOrigin::Anonymous { file, .. }
        | DeclOrigin::Local { file, .. } => Some(file),
        _ => None,
    }
}

fn enclosing_class_path_for(
    db: &dyn Db,
    owner: TypeId<'_>,
    source: vlie_salsa::SourceFile,
) -> Option<Vec<smol_str::SmolStr>> {
    crate::hierarchy::body_class_target(db, owner)
        .and_then(|target| {
            let root = vlie_parse_queries::queries::full_cst(db, source).cst();
            vlie_parse_queries::positioning::token_at_offset(&root, target.full_range.start())
                .right_biased()
        })
        .map(|token| crate::navigation::enclosing_class_path(&token))
}

fn enclosing_source_types<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    file: FileId,
) -> Vec<TypeId<'db>> {
    if matches!(owner.origin(db), DeclOrigin::Source(_)) {
        return vlie_declarations_kotlin::class_and_enclosing(db, owner);
    }
    let Some(source) = db.lookup_file(file) else {
        return Vec::new();
    };
    let Some(class_path) = enclosing_class_path_for(db, owner, source) else {
        return Vec::new();
    };
    if class_path.is_empty() {
        return Vec::new();
    }
    let package = crate::navigation::file_package(db, source);
    let mut out = Vec::with_capacity(class_path.len());
    for depth in (1..=class_path.len()).rev() {
        let fqn = vlie_salsa::FqName::new(package.clone(), class_path[..depth].into());
        out.push(TypeId::new(db, DeclOrigin::Source(file), fqn));
    }
    out
}

pub fn primitive_letter(p: PrimitiveType) -> char {
    match p {
        PrimitiveType::Boolean => 'Z',
        PrimitiveType::Byte => 'B',
        PrimitiveType::Short => 'S',
        PrimitiveType::Int => 'I',
        PrimitiveType::Long => 'J',
        PrimitiveType::Float => 'F',
        PrimitiveType::Double => 'D',
        PrimitiveType::Char => 'C',
        PrimitiveType::Void => 'V',
    }
}

fn primitive_box(p: PrimitiveType) -> &'static str {
    match p {
        PrimitiveType::Boolean => "Boolean",
        PrimitiveType::Byte => "Byte",
        PrimitiveType::Short => "Short",
        PrimitiveType::Int => "Integer",
        PrimitiveType::Long => "Long",
        PrimitiveType::Float => "Float",
        PrimitiveType::Double => "Double",
        PrimitiveType::Char => "Character",
        PrimitiveType::Void => "Void",
    }
}

/// Whether the descriptor `class` names the box of the descriptor
/// `primitive`.
pub fn is_box_of(class: &str, primitive: &str) -> bool {
    [
        PrimitiveType::Boolean,
        PrimitiveType::Byte,
        PrimitiveType::Short,
        PrimitiveType::Int,
        PrimitiveType::Long,
        PrimitiveType::Float,
        PrimitiveType::Double,
        PrimitiveType::Char,
    ]
    .into_iter()
    .any(|p| {
        primitive.chars().eq([primitive_letter(p)])
            && class
                .strip_prefix("Ljava/lang/")
                .and_then(|rest| rest.strip_suffix(';'))
                == Some(primitive_box(p))
    })
}

/// A Kotlin primitive's JVM descriptor letter and its box in `java.lang`.
pub fn kotlin_primitive(name: &str) -> Option<(char, &'static str)> {
    Some(match name {
        "Boolean" => ('Z', "Boolean"),
        "Byte" => ('B', "Byte"),
        "Short" => ('S', "Short"),
        "Int" => ('I', "Integer"),
        "Long" => ('J', "Long"),
        "Float" => ('F', "Float"),
        "Double" => ('D', "Double"),
        "Char" => ('C', "Character"),
        _ => return None,
    })
}
