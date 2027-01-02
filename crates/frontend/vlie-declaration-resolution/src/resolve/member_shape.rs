// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Method and Kotlin extension-property signature shapes and JLS 8.4.2
//! parameter erasure keys used by [`super::member_closure`].

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use smol_str::{SmolStr, format_smolstr};
use vlie_item_tree::Name;
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};

/// How a member shape keys a parameter's class.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ParamKeys {
    /// By the class it names: a source parameter through its declaring
    /// file's import map, a class file's by its binary name (REQ-7933).
    Resolved,
    /// By its simple name, for the static imports `file_import_map` itself
    /// resolves: reading a declaring file's import map there would make the
    /// query depend on itself whenever two files import each other's
    /// members statically.
    Written,
    /// What [`ParamKeys::Written`] becomes for the closure of a class file's
    /// class, whose supertypes are class files too: a class file names each
    /// parameter's class in full, so `a.Arg` and `b.Arg` stay apart without
    /// an import map.
    ClassFile,
}

/// A member's key in a closure walk: its optional Kotlin extension receiver
/// type, arity, and erased parameter classes.
///
/// Variable-arity status (`String...` vs `String[]`) is intentionally omitted
/// because both erase to `[java.lang.String` and are override-equivalent under
/// JLS 8.4.2 and 8.4.8.1.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Shape {
    pub(super) receiver: Option<SmolStr>,
    pub(super) arity: usize,
    pub(super) params: Vec<SmolStr>,
}

pub(super) type MemberShape = Option<Shape>;

/// Substituted class type parameters along the inheritance chain so far, keyed
/// by each type parameter's index in its declaring class.
pub type Substitution = FxHashMap<u16, SmolStr>;

pub type NamedKey<'a> = &'a dyn Fn(&vlie_item_tree::TypeRef) -> Option<SmolStr>;

/// Canonical lowercase keyword for a primitive type in shape keys, shared by
/// `erase_supertype_arg` and `type_ref_shape_key` so primitive and
/// primitive-array overrides match identically.
fn primitive_shape_key(primitive: vlie_item_tree::PrimitiveType) -> SmolStr {
    use vlie_item_tree::PrimitiveType;
    SmolStr::new_static(match primitive {
        PrimitiveType::Boolean => "boolean",
        PrimitiveType::Byte => "byte",
        PrimitiveType::Short => "short",
        PrimitiveType::Int => "int",
        PrimitiveType::Long => "long",
        PrimitiveType::Char => "char",
        PrimitiveType::Float => "float",
        PrimitiveType::Double => "double",
        PrimitiveType::Void => "void",
    })
}

/// Canonical shape key for a Kotlin function type of `arity` (including
/// context, receiver, value parameters, and suspend continuation).
fn function_shape_key(arity: usize, keys: ParamKeys) -> SmolStr {
    match keys {
        ParamKeys::Resolved | ParamKeys::ClassFile => {
            format_smolstr!("kotlin.jvm.functions.Function{arity}")
        }
        ParamKeys::Written => format_smolstr!("Function{arity}"),
    }
}

/// Normalize named Kotlin function interface keys (`kotlin.FunctionN`,
/// `kotlin.jvm.functions.FunctionN`, `kotlin.coroutines.SuspendFunctionN`) to
/// the same key `TypeRef::Function` and `SupertypeTypeArg::Function` produce.
fn normalize_function_class_key(key: SmolStr, keys: ParamKeys) -> SmolStr {
    if let Some(arity) = key
        .strip_prefix("kotlin.Function")
        .or_else(|| key.strip_prefix("kotlin.jvm.functions.Function"))
        .and_then(vlie_binary_declarations::kotlin_model::parse_canonical_arity)
    {
        return function_shape_key(arity, keys);
    }
    if let Some(arity) = key
        .strip_prefix("kotlin.coroutines.SuspendFunction")
        .and_then(vlie_binary_declarations::kotlin_model::parse_canonical_arity)
    {
        return function_shape_key(arity.saturating_add(1), keys);
    }
    key
}

/// Erases one supertype type argument to the shape key used by
/// `erased_param_key`, or `None` when it cannot be determined.
pub(super) fn erase_supertype_arg<'db>(
    db: &'db dyn Db,
    arg: &vlie_declaration_types::SupertypeTypeArg<'db>,
    keys: ParamKeys,
    subst: &Substitution,
) -> Option<SmolStr> {
    match arg {
        vlie_declaration_types::SupertypeTypeArg::OwnTypeParam(idx) => subst.get(idx).cloned(),
        vlie_declaration_types::SupertypeTypeArg::Concrete(tid, ..) => match keys {
            ParamKeys::Resolved | ParamKeys::ClassFile => {
                Some(normalize_function_class_key(class_key(&tid.fqn(db)), keys))
            }
            ParamKeys::Written => tid.fqn(db).class_path.last().cloned(),
        },
        vlie_declaration_types::SupertypeTypeArg::Stated { ty, .. } => {
            erase_supertype_arg(db, ty, keys, subst)
        }
        vlie_declaration_types::SupertypeTypeArg::Array(element) => {
            erase_supertype_arg(db, element, keys, subst).map(|key| format_smolstr!("[{key}"))
        }
        vlie_declaration_types::SupertypeTypeArg::Primitive(p) => Some(primitive_shape_key(*p)),
        vlie_declaration_types::SupertypeTypeArg::Function {
            receiver,
            params,
            suspend,
            ..
        } => {
            let arity = usize::from(receiver.is_some()) + params.len() + usize::from(*suspend);
            Some(function_shape_key(arity, keys))
        }
        vlie_declaration_types::SupertypeTypeArg::EnclosingTypeParam { .. }
        | vlie_declaration_types::SupertypeTypeArg::Extends(_)
        | vlie_declaration_types::SupertypeTypeArg::Super(_)
        | vlie_declaration_types::SupertypeTypeArg::Wildcard
        | vlie_declaration_types::SupertypeTypeArg::Unresolved => None,
    }
}

/// A class's key in a [`Shape`]: its package and nesting joined by `.`.
fn class_key(fqn: &vlie_salsa::FqName) -> SmolStr {
    let mut key = fqn.package.to_string();
    for segment in fqn.class_path.iter() {
        if !key.is_empty() {
            key.push('.');
        }
        key.push_str(segment);
    }
    SmolStr::new(key)
}

/// The key of a class type a class file names: its qualifier then its own
/// name, or `None` for the unnamed package.
pub fn bytecode_named_key(tr: &vlie_item_tree::TypeRef) -> Option<SmolStr> {
    let vlie_item_tree::TypeRef::Named {
        qualifier, name, ..
    } = tr.unannotated()
    else {
        return None;
    };
    if qualifier.is_empty() {
        return None;
    }
    let mut key = qualifier
        .iter()
        .map(|segment| segment.as_str())
        .collect::<Vec<_>>()
        .join(".");
    key.push('.');
    key.push_str(name.as_str());
    Some(SmolStr::new(key))
}

/// Generics-erasure-agnostic fingerprint of a parameter's declared type.
fn type_ref_shape_key(
    tr: &vlie_item_tree::TypeRef,
    keys: ParamKeys,
    named: NamedKey<'_>,
) -> SmolStr {
    use vlie_item_tree::TypeRef;
    match tr {
        TypeRef::Named { name, .. } => {
            let raw = named(tr).unwrap_or_else(|| SmolStr::new(name.as_str()));
            normalize_function_class_key(raw, keys)
        }
        TypeRef::TypeVariable { name, .. } => SmolStr::new(name.as_str()),
        TypeRef::Primitive(p) => primitive_shape_key(*p),
        TypeRef::Array { element, .. } => {
            format_smolstr!("[{}", type_ref_shape_key(element, keys, named))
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
            function_shape_key(arity, keys)
        }
        TypeRef::Wildcard { .. } => SmolStr::new_static("?"),
        TypeRef::Annotated { inner, .. } | TypeRef::DefinitelyNonNull(inner) => {
            type_ref_shape_key(inner, keys, named)
        }
        TypeRef::Intersection(parts) => SmolStr::new(
            parts
                .iter()
                .map(|part| type_ref_shape_key(part, keys, named))
                .collect::<Vec<_>>()
                .join("&"),
        ),
        TypeRef::ClassIdentity { identity, .. } => {
            named(tr).unwrap_or_else(|| SmolStr::new(identity.display()))
        }
        TypeRef::Error => SmolStr::new_static("<error>"),
    }
}

pub(super) fn member_signature<'db>(
    db: &'db dyn Db,
    from: FileId,
    owner: TypeId<'db>,
    m: &vlie_declaration_types::MemberDecl,
    keys: ParamKeys,
    subst: &Substitution,
) -> MemberShape {
    if !matches!(
        m.kind,
        vlie_declaration_types::MemberDeclKind::Method { .. }
            | vlie_declaration_types::MemberDeclKind::Property {
                receiver_type_index: Some(_),
                ..
            }
    ) {
        return None;
    }
    member_signature_by_index(db, from, owner, m.member_index, keys, subst)
}

/// Erased signature shape of the method or Kotlin extension property at
/// `member_index` of `owner`, normalizing Kotlin-to-JVM mapped type names
/// so local and anonymous class overrides match inherited Java declarations.
pub(super) fn member_signature_by_index<'db>(
    db: &'db dyn Db,
    from: FileId,
    owner: TypeId<'db>,
    member_index: u32,
    keys: ParamKeys,
    subst: &Substitution,
) -> MemberShape {
    let mut shape = member_arity(db, from, owner, member_index, keys, subst)?;
    if keys != ParamKeys::Written {
        let platform = vlie_declaration_index::ClassViewKey::of_file(db, from).target_platform(db);
        for key in shape.receiver.iter_mut().chain(shape.params.iter_mut()) {
            let class = key.trim_start_matches('[');
            let mapped = vlie_declaration_types::jvm_mapped_name(class, platform);
            if mapped != class {
                let array_prefix = &key[..key.len() - class.len()];
                *key = format_smolstr!("{array_prefix}{mapped}");
            }
        }
    }
    Some(shape)
}

/// One parameter's shadowing key under JLS 8.4.2 erasure.
///
/// Unwraps `DefinitelyNonNull` (`T & Any`) and recurses into `Array` (`T[]` /
/// `T...`), erasing unqualified type-variable references transitively through
/// their first declared bound (or `java.lang.Object` when unbounded or cyclic)
/// for method type parameters and through `subst` (falling back to their first
/// bound) for class type parameters.
pub fn erased_param_key(
    tr: &vlie_item_tree::TypeRef,
    method_type_params: &[(&str, &[vlie_item_tree::TypeRef])],
    cls_type_params: &[(&str, &[vlie_item_tree::TypeRef])],
    subst: &Substitution,
    keys: ParamKeys,
    named: NamedKey<'_>,
) -> SmolStr {
    let mut visited = SmallVec::<[&str; 4]>::new();
    erased_param_key_inner(
        tr,
        method_type_params,
        cls_type_params,
        subst,
        keys,
        named,
        &mut visited,
    )
}

fn object_shape_key(keys: ParamKeys, named: NamedKey<'_>) -> SmolStr {
    type_ref_shape_key(
        &vlie_item_tree::TypeRef::Named {
            qualifier: Box::new([Name::new("java"), Name::new("lang")]),
            name: Name::new("Object"),
            type_args: Box::new([]),
            qualifier_args: Box::default(),
            nullable: vlie_type_model::Nullability::Unknown,
        },
        keys,
        named,
    )
}

fn erased_param_key_inner<'a>(
    tr: &'a vlie_item_tree::TypeRef,
    method_type_params: &[(&'a str, &'a [vlie_item_tree::TypeRef])],
    cls_type_params: &[(&'a str, &'a [vlie_item_tree::TypeRef])],
    subst: &Substitution,
    keys: ParamKeys,
    named: NamedKey<'_>,
    visited: &mut SmallVec<[&'a str; 4]>,
) -> SmolStr {
    let name = match tr.unannotated() {
        vlie_item_tree::TypeRef::DefinitelyNonNull(inner) => {
            return erased_param_key_inner(
                inner,
                method_type_params,
                cls_type_params,
                subst,
                keys,
                named,
                visited,
            );
        }
        vlie_item_tree::TypeRef::Array { element, .. } => {
            let elem = erased_param_key_inner(
                element,
                method_type_params,
                cls_type_params,
                subst,
                keys,
                named,
                visited,
            );
            return format_smolstr!("[{elem}");
        }
        vlie_item_tree::TypeRef::Named {
            qualifier, name, ..
        } if qualifier.is_empty() => name.as_str(),
        vlie_item_tree::TypeRef::TypeVariable { name, .. } => name.as_str(),
        _ => return type_ref_shape_key(tr, keys, named),
    };
    if let Some(&(tp_name, bounds)) = method_type_params.iter().find(|(n, _)| *n == name) {
        if visited.contains(&tp_name) {
            return object_shape_key(keys, named);
        }
        visited.push(tp_name);
        let erased = match bounds.first() {
            Some(bound) => erased_param_key_inner(
                bound,
                method_type_params,
                cls_type_params,
                subst,
                keys,
                named,
                visited,
            ),
            None => object_shape_key(keys, named),
        };
        visited.pop();
        return erased;
    }
    match cls_type_params
        .iter()
        .enumerate()
        .find(|(_, (n, _))| *n == name)
    {
        Some((idx, &(tp_name, bounds))) => {
            if let Some(substituted) = u16::try_from(idx).ok().and_then(|idx| subst.get(&idx)) {
                return substituted.clone();
            }
            if visited.contains(&tp_name) {
                return object_shape_key(keys, named);
            }
            visited.push(tp_name);
            let erased = match bounds.first() {
                Some(bound) => erased_param_key_inner(
                    bound,
                    method_type_params,
                    cls_type_params,
                    subst,
                    keys,
                    named,
                    visited,
                ),
                None => object_shape_key(keys, named),
            };
            visited.pop();
            erased
        }
        None => type_ref_shape_key(tr, keys, named),
    }
}

/// Real `(receiver, arity, per-param erased keys)` shape of a member declared
/// on `owner` (source, local, anonymous, or bytecode).
fn member_arity<'db>(
    db: &'db dyn Db,
    from: FileId,
    owner: TypeId<'db>,
    member_index: u32,
    param_keys: ParamKeys,
    subst: &Substitution,
) -> Option<Shape> {
    match owner.origin(db) {
        DeclOrigin::Source(file) => {
            let source_file = db.lookup_file(file)?;
            let tree = vlie_declaration_index::declarations_in(
                db,
                vlie_declaration_index::ClassViewKey::of_file(db, from),
                source_file,
            );
            let owner_fqn = owner.fqn(db);
            let cls = vlie_declaration_index::class_item_for_fqn(tree, &owner_fqn)?;
            let member = cls.members.get(member_index as usize)?;
            source_member_shape(
                db,
                source_file,
                owner,
                &cls.type_params,
                member,
                param_keys,
                subst,
            )
        }
        DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. } => {
            let local_class = match owner.origin(db) {
                DeclOrigin::Local { .. } => Some(vlie_hir_queries::local_class_item(db, owner)?),
                _ => None,
            };
            let members = match &local_class {
                Some(class) => class.members.clone(),
                None => vlie_hir_queries::local_or_anon_members(db, owner)?,
            };
            let member = members.get(member_index as usize)?;
            let source_file = db.lookup_file(file)?;
            let cls_type_params: &[vlie_item_tree::TypeParam] =
                local_class.as_ref().map_or(&[], |class| &class.type_params);
            source_member_shape(
                db,
                source_file,
                owner,
                cls_type_params,
                member,
                param_keys,
                subst,
            )
        }
        _ => bytecode_member_arity(db, from, owner, member_index, param_keys, subst),
    }
}

/// Shared shape builder for source, local, and anonymous class members.
fn source_member_shape<'db>(
    db: &'db dyn Db,
    source_file: vlie_salsa::SourceFile,
    owner: TypeId<'db>,
    cls_type_params: &[vlie_item_tree::TypeParam],
    member: &vlie_item_tree::MemberItem,
    param_keys: ParamKeys,
    subst: &Substitution,
) -> Option<Shape> {
    let (params, receiver_type): (
        &[vlie_item_tree::ParamItem],
        Option<&vlie_item_tree::TypeRef>,
    ) = match member {
        vlie_item_tree::MemberItem::Method(f) => (&f.params, f.receiver_type.as_ref()),
        vlie_item_tree::MemberItem::Constructor(c) => (&c.params, None),
        vlie_item_tree::MemberItem::Property(p) if p.receiver_type.is_some() => {
            (&[], p.receiver_type.as_ref())
        }
        _ => return None,
    };
    let is_kotlin = source_file.language(db).is_kotlin();
    let mut method_tps: Vec<(&str, &[vlie_item_tree::TypeRef])> = match member {
        vlie_item_tree::MemberItem::Method(f) => f
            .type_params
            .iter()
            .map(|tp| (tp.name.as_str(), &*tp.bounds))
            .collect(),
        vlie_item_tree::MemberItem::Property(p) => p
            .type_params
            .iter()
            .map(|tp| (tp.name.as_str(), &*tp.bounds))
            .collect(),
        _ => Vec::new(),
    };
    let cls_tps: Vec<(&str, &[vlie_item_tree::TypeRef])> = cls_type_params
        .iter()
        .map(|tp| (tp.name.as_str(), &*tp.bounds))
        .collect();
    let body_scoped = matches!(
        owner.origin(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    );
    let enclosing_tps = if body_scoped {
        crate::hierarchy::body_enclosing_type_params(db, owner)
    } else {
        Vec::new()
    };
    for (name, bounds) in &enclosing_tps {
        let name = name.as_str();
        if !method_tps.iter().any(|(n, _)| *n == name) && !cls_tps.iter().any(|(n, _)| *n == name) {
            method_tps.push((name, bounds.as_ref()));
        }
    }
    let owner_fqn = owner.fqn(db);
    let map = (param_keys == ParamKeys::Resolved && !body_scoped)
        .then(|| crate::file_import_map(db, source_file));
    let named = |tr: &vlie_item_tree::TypeRef| {
        if param_keys != ParamKeys::Resolved {
            return None;
        }
        if body_scoped {
            crate::hierarchy::body_resolve_type_ref(db, owner, tr)
        } else {
            let map = map.as_ref()?;
            crate::receivers::resolve_type_ref_to_id_in_class_scope(
                db,
                map,
                tr,
                &owner_fqn.class_path,
            )
        }
        .map(|tid| class_key(&tid.fqn(db)))
    };
    let receiver = receiver_type
        .map(|r| erased_param_key(r, &method_tps, &cls_tps, subst, param_keys, &named));
    let keys = params
        .iter()
        .map(|p| {
            let key = erased_param_key(
                &p.type_ref,
                &method_tps,
                &cls_tps,
                subst,
                param_keys,
                &named,
            );
            // Java `T...` already stores `TypeRef::Array`, while Kotlin `vararg`
            // stores the element `TypeRef` with `Modifiers::VARARG`.
            if is_kotlin && p.modifiers.contains(vlie_item_tree::Modifiers::VARARG) {
                format_smolstr!("[{key}")
            } else {
                key
            }
        })
        .collect();
    Some(Shape {
        receiver,
        arity: params.len(),
        params: keys,
    })
}

/// Real `(receiver, arity, per-param erased keys)` shape of a bytecode-declared
/// method, constructor, or Kotlin extension property.
///
/// Reads parameter types from `member_param_type_refs` and generic type
/// parameters from the stub signature via `decl.member(db, member_index)` so
/// source overrides and bytecode methods key identically under JLS 8.4.2.
fn bytecode_member_arity<'db>(
    db: &'db dyn Db,
    from: FileId,
    owner: TypeId<'db>,
    member_index: u32,
    param_keys: ParamKeys,
    subst: &Substitution,
) -> Option<Shape> {
    let decl = vlie_declaration_index::type_decl_from(db, from, owner);
    let member = decl.member(db, member_index)?;
    let is_ext_prop = matches!(
        member.kind,
        vlie_declaration_types::MemberDeclKind::Property {
            receiver_type_index: Some(_),
            ..
        }
    );
    if !is_ext_prop
        && !matches!(
            member.kind,
            vlie_declaration_types::MemberDeclKind::Method { .. }
                | vlie_declaration_types::MemberDeclKind::Constructor { .. }
        )
    {
        return None;
    }
    let param_refs = decl.member_param_type_refs(db, member_index);
    let cls_decls = decl.type_params(db);
    let method_decls = decl
        .member_generic_signature(db, member_index)
        .unwrap_or_default();
    let method_tps: Vec<(&str, &[vlie_item_tree::TypeRef])> = method_decls
        .iter()
        .map(|tp| (tp.name.as_str(), &*tp.bounds))
        .collect();
    let cls_tps: Vec<(&str, &[vlie_item_tree::TypeRef])> = cls_decls
        .iter()
        .map(|tp| (tp.name.as_str(), &*tp.bounds))
        .collect();
    let key_of = |tr: &vlie_item_tree::TypeRef| match param_keys {
        ParamKeys::Resolved | ParamKeys::ClassFile => erased_param_key(
            tr,
            &method_tps,
            &cls_tps,
            subst,
            param_keys,
            &bytecode_named_key,
        ),
        ParamKeys::Written => {
            erased_param_key(tr, &method_tps, &cls_tps, subst, param_keys, &|_| None)
        }
    };
    let kt_receiver = decl.kotlin_receiver_type(member_index);
    let receiver = kt_receiver.as_ref().map(&key_of);
    let value_params = if is_ext_prop {
        &[][..]
    } else if kt_receiver.is_some() && !param_refs.is_empty() {
        &param_refs[1..]
    } else {
        param_refs.as_ref()
    };
    let keys = value_params.iter().map(&key_of).collect();
    Some(Shape {
        receiver,
        arity: value_params.len(),
        params: keys,
    })
}

/// Direct supertypes (superclass and interfaces) of `tid`, as the compilation
/// of `from` reads it: for a Kotlin reader, a mapped Java class has its Kotlin
/// class first ([`crate::kotlin_side`]), whose members it inherits.
pub fn supertypes_of<'db>(db: &'db dyn Db, from: FileId, tid: TypeId<'db>) -> Vec<TypeId<'db>> {
    if matches!(
        tid.origin(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        return crate::hierarchy::resolved_direct_supertypes(db, tid).into_vec();
    }
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
    let supertypes = crate::direct_supertypes_in(db, view, tid);
    let mut v: Vec<_> = crate::kotlin_side(db, view, tid).into_iter().collect();
    v.extend(supertypes.interfaces.iter().copied());
    v.extend(supertypes.superclass);
    v
}

/// Direct supertypes of `tid`, paired with the composed [`Substitution`] valid
/// for erasing members declared directly on each supertype (JLS 8.4.2).
pub(super) fn supertype_edges_of<'db>(
    db: &'db dyn Db,
    from: FileId,
    tid: TypeId<'db>,
    keys: ParamKeys,
    subst: &Substitution,
) -> Vec<(TypeId<'db>, Substitution)> {
    if matches!(
        tid.origin(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        return body_supertype_edges_of(db, from, tid, keys, subst);
    }
    let decl = vlie_declaration_index::type_decl_from(db, from, tid);
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
    let kotlin_side = crate::kotlin_side(db, view, tid);
    supertypes_of(db, from, tid)
        .into_iter()
        .map(|next| {
            if kotlin_side == Some(next) {
                return (next, subst.clone());
            }
            let mut next_subst = Substitution::default();
            for (i, arg) in decl.supertype_type_args(db, next).iter().enumerate() {
                if let (Ok(idx), Some(key)) =
                    (u16::try_from(i), erase_supertype_arg(db, arg, keys, subst))
                {
                    next_subst.insert(idx, key);
                }
            }
            (next, next_subst)
        })
        .collect()
}

/// Direct supertype edges for a local or anonymous class, reading the
/// written type arguments in its enclosing lexical header scope.
fn body_supertype_edges_of<'db>(
    db: &'db dyn Db,
    from: FileId,
    tid: TypeId<'db>,
    keys: ParamKeys,
    subst: &Substitution,
) -> Vec<(TypeId<'db>, Substitution)> {
    let (super_refs, own_tps) = crate::hierarchy::body_supertype_type_refs(db, tid);
    let enclosing_tps = crate::hierarchy::body_enclosing_type_params(db, tid);
    let cls_tps: Vec<(&str, &[vlie_item_tree::TypeRef])> = own_tps
        .iter()
        .map(|tp| (tp.name.as_str(), &*tp.bounds))
        .collect();
    // Own type parameters shadow enclosing parameters. The erasure helper
    // checks method parameters first, so exclude the shadowed names.
    let visible_enclosing: Vec<(&str, &[vlie_item_tree::TypeRef])> = enclosing_tps
        .iter()
        .map(|(name, bounds)| (name.as_str(), &**bounds))
        .filter(|(name, _)| !cls_tps.iter().any(|(own, _)| own == name))
        .collect();
    let named = |tr: &vlie_item_tree::TypeRef| {
        if keys != ParamKeys::Resolved {
            return None;
        }
        crate::hierarchy::body_resolve_type_ref(db, tid, tr)
            .map(|resolved| class_key(&resolved.fqn(db)))
    };
    let resolved_refs: Vec<_> = super_refs
        .iter()
        .filter_map(|sr| {
            let vlie_item_tree::TypeRef::Named {
                name, type_args, ..
            } = sr.unannotated()
            else {
                return None;
            };
            let resolved =
                crate::hierarchy::body_resolve_type_ref(db, tid, sr).map(|r| (r, r.fqn(db)));
            Some((name.as_str(), type_args.as_ref(), resolved))
        })
        .collect();
    supertypes_of(db, from, tid)
        .into_iter()
        .map(|next| {
            let next_fqn = next.fqn(db);
            let next_simple = next_fqn.class_path.last().map(SmolStr::as_str);
            let mut next_subst = Substitution::default();
            for &(name, type_args, ref resolved) in &resolved_refs {
                let matches_next = match resolved {
                    Some((r, fqn)) => *r == next || *fqn == next_fqn,
                    None => Some(name) == next_simple,
                };
                if !matches_next {
                    continue;
                }
                for (i, arg) in type_args.iter().enumerate() {
                    if let Ok(index) = u16::try_from(i)
                        && !matches!(arg.unannotated(), vlie_item_tree::TypeRef::Wildcard { .. })
                    {
                        let key = erased_param_key(
                            arg,
                            &visible_enclosing,
                            &cls_tps,
                            subst,
                            keys,
                            &named,
                        );
                        next_subst.insert(index, key);
                    }
                }
                break;
            }
            (next, next_subst)
        })
        .collect()
}

/// Whether `sup` is a proper supertype of `sub`, through the supertype
/// clauses as `from` reads them.
pub(super) fn reaches_supertype<'db>(
    db: &'db dyn Db,
    from: FileId,
    sub: TypeId<'db>,
    sup: TypeId<'db>,
) -> bool {
    let mut seen = FxHashSet::default();
    let mut stack = vec![sub];
    while let Some(t) = stack.pop() {
        for s in supertypes_of(db, from, t) {
            if s == sup {
                return true;
            }
            if seen.insert(s) && seen.len() < MAX_SUPERTYPE_WALK {
                stack.push(s);
            }
        }
    }
    false
}

/// A bound on the types `reaches_supertype` walks, far beyond any real
/// hierarchy.
const MAX_SUPERTYPE_WALK: usize = 4096;

/// Whether `tid` is an interface or annotation declaration, including local
/// interfaces declared inside a body.
pub fn is_interface_type<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> bool {
    if matches!(tid.origin(db), DeclOrigin::Local { .. }) {
        return vlie_hir_queries::local_class_item(db, tid).is_some_and(|class| {
            matches!(
                class.kind,
                vlie_item_tree::ClassKind::Interface | vlie_item_tree::ClassKind::AnnotationDecl
            )
        });
    }
    matches!(
        vlie_declaration_index::type_decl(db, tid).kind(db),
        vlie_declaration_types::DeclKind::Interface
            | vlie_declaration_types::DeclKind::FunInterface
            | vlie_declaration_types::DeclKind::AnnotationDecl
    )
}

/// Visibility, modifiers, and method flag of member `member_index` on `tid`
/// for closure inheritance checks, handling both `type_decl` and body-local
/// declarations uniformly.
pub(super) fn closure_member_flags<'db>(
    db: &'db dyn Db,
    from_file: FileId,
    tid: TypeId<'db>,
    member_index: u32,
) -> Option<(vlie_item_tree::Visibility, vlie_item_tree::Modifiers, bool)> {
    if matches!(
        tid.origin(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        let members = vlie_hir_queries::local_or_anon_members(db, tid)?;
        return match members.get(member_index as usize)? {
            vlie_item_tree::MemberItem::Method(f) => Some((f.visibility, f.modifiers, true)),
            vlie_item_tree::MemberItem::Field(f) => Some((f.visibility, f.modifiers, false)),
            vlie_item_tree::MemberItem::Property(p) => Some((p.visibility, p.modifiers, false)),
            vlie_item_tree::MemberItem::EnumConstant(_) => Some((
                vlie_item_tree::Visibility::Public,
                vlie_item_tree::Modifiers::STATIC | vlie_item_tree::Modifiers::FINAL,
                false,
            )),
            vlie_item_tree::MemberItem::Nested(c) => Some((c.visibility, c.modifiers, false)),
            _ => None,
        };
    }
    let m = vlie_declaration_index::type_decl_from(db, from_file, tid).member(db, member_index)?;
    let is_method = matches!(
        m.kind,
        vlie_declaration_types::MemberDeclKind::Method { .. }
    );
    Some((m.visibility, m.modifiers, is_method))
}
