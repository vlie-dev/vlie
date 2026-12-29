// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Method and Kotlin extension-property signature shapes and JLS 8.4.2
//! parameter erasure keys used by [`super::member_closure`].

use rustc_hash::FxHashMap;
use smol_str::{SmolStr, format_smolstr};
use vlie_def::Name;
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};

/// How a member shape keys a parameter's class.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ParamKeys {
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
/// type, arity, trailing-vararg flag, and erased parameter classes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Shape {
    pub(super) receiver: Option<SmolStr>,
    pub(super) arity: usize,
    pub(super) is_vararg: bool,
    pub(super) params: Vec<SmolStr>,
}

pub(super) type MemberShape = Option<Shape>;

/// Substituted class type parameters along the inheritance chain so far, keyed
/// by each type parameter's index in its declaring class.
pub(super) type Substitution = FxHashMap<u16, SmolStr>;

pub(super) type NamedKey<'a> = &'a dyn Fn(&vlie_def::TypeRef) -> Option<SmolStr>;

/// Canonical lowercase keyword for a primitive type in shape keys, shared by
/// `erase_supertype_arg` and `type_ref_shape_key` so primitive and
/// primitive-array overrides match identically.
fn primitive_shape_key(primitive: vlie_def::PrimitiveType) -> SmolStr {
    use vlie_def::PrimitiveType;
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

/// Erases one supertype type argument to the shape key used by
/// `erased_param_key`, or `None` when it cannot be determined.
pub(super) fn erase_supertype_arg<'db>(
    db: &'db dyn Db,
    arg: &vlie_def::SupertypeTypeArg<'db>,
    keys: ParamKeys,
    subst: &Substitution,
) -> Option<SmolStr> {
    match arg {
        vlie_def::SupertypeTypeArg::OwnTypeParam(idx) => subst.get(idx).cloned(),
        vlie_def::SupertypeTypeArg::Concrete(tid, ..) => match keys {
            ParamKeys::Resolved | ParamKeys::ClassFile => Some(class_key(&tid.fqn(db))),
            ParamKeys::Written => tid.fqn(db).class_path.last().cloned(),
        },
        vlie_def::SupertypeTypeArg::Stated { ty, .. } => erase_supertype_arg(db, ty, keys, subst),
        vlie_def::SupertypeTypeArg::Array(element) => {
            erase_supertype_arg(db, element, keys, subst).map(|key| format_smolstr!("[{key}"))
        }
        vlie_def::SupertypeTypeArg::Primitive(p) => Some(primitive_shape_key(*p)),
        vlie_def::SupertypeTypeArg::Function {
            receiver,
            params,
            suspend,
            ..
        } => {
            let arity = usize::from(receiver.is_some()) + params.len() + usize::from(*suspend);
            Some(function_shape_key(arity, keys))
        }
        vlie_def::SupertypeTypeArg::EnclosingTypeParam { .. }
        | vlie_def::SupertypeTypeArg::Extends(_)
        | vlie_def::SupertypeTypeArg::Super(_)
        | vlie_def::SupertypeTypeArg::Wildcard
        | vlie_def::SupertypeTypeArg::Unresolved => None,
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
pub(super) fn bytecode_named_key(tr: &vlie_def::TypeRef) -> Option<SmolStr> {
    let vlie_def::TypeRef::Named {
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
fn type_ref_shape_key(tr: &vlie_def::TypeRef, keys: ParamKeys, named: NamedKey<'_>) -> SmolStr {
    use vlie_def::TypeRef;
    match tr {
        TypeRef::Named { name, .. } => named(tr).unwrap_or_else(|| SmolStr::new(name.as_str())),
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
        TypeRef::Error => SmolStr::new_static("<error>"),
    }
}

pub(super) fn member_signature<'db>(
    db: &'db dyn Db,
    from: FileId,
    owner: TypeId<'db>,
    m: &vlie_def::MemberDecl,
    keys: ParamKeys,
    subst: &Substitution,
) -> MemberShape {
    if !matches!(
        m.kind,
        vlie_def::MemberDeclKind::Method { .. }
            | vlie_def::MemberDeclKind::Property {
                receiver_type_index: Some(_),
                ..
            }
    ) {
        return None;
    }
    member_arity(db, from, owner, m.member_index, keys, subst)
}

/// One parameter's shadowing key under JLS 8.4.2 erasure.
///
/// Unwraps `DefinitelyNonNull` (`T & Any`) and recurses into `Array` (`T[]` /
/// `T...`), erasing unqualified type-variable references to their first bound
/// (or `java.lang.Object` when unbounded) for method type parameters and to
/// `subst` (falling back to their first bound) for class type parameters.
pub(super) fn erased_param_key(
    tr: &vlie_def::TypeRef,
    method_type_params: &[(&str, &[vlie_def::TypeRef])],
    cls_type_params: &[(&str, &[vlie_def::TypeRef])],
    subst: &Substitution,
    keys: ParamKeys,
    named: NamedKey<'_>,
) -> SmolStr {
    let bound_key = |bounds: &[vlie_def::TypeRef]| match bounds.first() {
        Some(bound) => type_ref_shape_key(bound, keys, named),
        None => type_ref_shape_key(
            &vlie_def::TypeRef::Named {
                qualifier: Box::new([Name::new("java"), Name::new("lang")]),
                name: Name::new("Object"),
                type_args: Box::new([]),
                qualifier_args: Box::default(),
                nullable: vlie_types::Nullability::Unknown,
            },
            keys,
            named,
        ),
    };
    let name = match tr.unannotated() {
        vlie_def::TypeRef::DefinitelyNonNull(inner) => {
            return erased_param_key(inner, method_type_params, cls_type_params, subst, keys, named);
        }
        vlie_def::TypeRef::Array { element, .. } => {
            let elem = erased_param_key(
                element,
                method_type_params,
                cls_type_params,
                subst,
                keys,
                named,
            );
            return format_smolstr!("[{elem}");
        }
        vlie_def::TypeRef::Named {
            qualifier, name, ..
        } if qualifier.is_empty() => name,
        vlie_def::TypeRef::TypeVariable { name, .. } => name,
        _ => return type_ref_shape_key(tr, keys, named),
    };
    if let Some((_, bounds)) = method_type_params.iter().find(|(n, _)| *n == name.as_str()) {
        return bound_key(bounds);
    }
    match cls_type_params
        .iter()
        .enumerate()
        .find(|(_, (n, _))| *n == name.as_str())
    {
        Some((idx, (_, bounds))) => u16::try_from(idx)
            .ok()
            .and_then(|idx| subst.get(&idx))
            .cloned()
            .unwrap_or_else(|| bound_key(bounds)),
        None => type_ref_shape_key(tr, keys, named),
    }
}

/// Real `(receiver, arity, trailing-vararg, per-param erased keys)` shape of a
/// member declared on `owner` (source, local, anonymous, or bytecode).
pub(super) fn member_arity<'db>(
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
            let tree =
                vlie_def::declarations_in(db, vlie_def::ClassViewKey::of_file(db, from), source_file);
            let owner_fqn = owner.fqn(db);
            let cls = vlie_def::class_item_for_fqn(tree, &owner_fqn)?;
            let member = cls.members.get(member_index as usize)?;
            source_member_shape(
                db,
                source_file,
                &owner_fqn.class_path,
                &cls.type_params,
                member,
                param_keys,
                subst,
            )
        }
        DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. } => {
            let local_class = match owner.origin(db) {
                DeclOrigin::Local { .. } => Some(vlie_hir::local_class_item(db, owner)?),
                _ => None,
            };
            let members = match &local_class {
                Some(class) => class.members.clone(),
                None => vlie_hir::local_or_anon_members(db, owner)?,
            };
            let member = members.get(member_index as usize)?;
            let source_file = db.lookup_file(file)?;
            let owner_fqn = owner.fqn(db);
            let cls_type_params: &[vlie_def::TypeParam] = local_class
                .as_ref()
                .map_or(&[], |class| &class.type_params);
            source_member_shape(
                db,
                source_file,
                &owner_fqn.class_path,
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
    owner_class_path: &[SmolStr],
    cls_type_params: &[vlie_def::TypeParam],
    member: &vlie_def::MemberItem,
    param_keys: ParamKeys,
    subst: &Substitution,
) -> Option<Shape> {
    let (params, receiver_type): (&[vlie_def::ParamItem], Option<&vlie_def::TypeRef>) = match member
    {
        vlie_def::MemberItem::Method(f) => (&f.params, f.receiver_type.as_ref()),
        vlie_def::MemberItem::Constructor(c) => (&c.params, None),
        vlie_def::MemberItem::Property(p) if p.receiver_type.is_some() => {
            (&[], p.receiver_type.as_ref())
        }
        _ => return None,
    };
    let is_vararg = params
        .last()
        .is_some_and(|p| p.modifiers.contains(vlie_def::Modifiers::VARARG));
    let method_tps: Vec<(&str, &[vlie_def::TypeRef])> = match member {
        vlie_def::MemberItem::Method(f) => f
            .type_params
            .iter()
            .map(|tp| (tp.name.as_str(), &*tp.bounds))
            .collect(),
        vlie_def::MemberItem::Property(p) => p
            .type_params
            .iter()
            .map(|tp| (tp.name.as_str(), &*tp.bounds))
            .collect(),
        _ => Vec::new(),
    };
    let cls_tps: Vec<(&str, &[vlie_def::TypeRef])> = cls_type_params
        .iter()
        .map(|tp| (tp.name.as_str(), &*tp.bounds))
        .collect();
    let map = (param_keys == ParamKeys::Resolved).then(|| crate::file_import_map(db, source_file));
    let named = |tr: &vlie_def::TypeRef| {
        let map = map.as_ref()?;
        crate::receivers::resolve_type_ref_to_id_in_class_scope(db, map, tr, owner_class_path)
            .map(|tid| class_key(&tid.fqn(db)))
    };
    let receiver = receiver_type
        .map(|r| erased_param_key(r, &method_tps, &cls_tps, subst, param_keys, &named));
    let keys = params
        .iter()
        .map(|p| erased_param_key(&p.type_ref, &method_tps, &cls_tps, subst, param_keys, &named))
        .collect();
    Some(Shape {
        receiver,
        arity: params.len(),
        is_vararg,
        params: keys,
    })
}

/// Real `(receiver, arity, trailing-vararg, per-param erased keys)` shape of a
/// bytecode-declared method, constructor, or Kotlin extension property.
///
/// Reads parameter types from `member_param_type_refs`, vararg status from
/// `Modifiers::VARARG`, and generic type parameters from the stub signature so
/// source overrides and bytecode methods key identically under JLS 8.4.2.
fn bytecode_member_arity<'db>(
    db: &'db dyn Db,
    from: FileId,
    owner: TypeId<'db>,
    member_index: u32,
    param_keys: ParamKeys,
    subst: &Substitution,
) -> Option<Shape> {
    let decl = vlie_def::type_decl_from(db, from, owner);
    let member = decl.member(db, member_index)?;
    let is_ext_prop = matches!(
        member.kind,
        vlie_def::MemberDeclKind::Property {
            receiver_type_index: Some(_),
            ..
        }
    );
    if !is_ext_prop
        && !matches!(
            member.kind,
            vlie_def::MemberDeclKind::Method { .. } | vlie_def::MemberDeclKind::Constructor { .. }
        )
    {
        return None;
    }
    let param_refs = decl.member_param_type_refs(db, member_index);
    let is_vararg = member.modifiers.contains(vlie_def::Modifiers::VARARG);
    let cls_decls = decl.type_params(db);
    let method_decls = decl
        .member_generic_signature(db, member_index)
        .map(|(tps, _)| tps)
        .unwrap_or_default();
    let method_tps: Vec<(&str, &[vlie_def::TypeRef])> = method_decls
        .iter()
        .map(|tp| (tp.name.as_str(), &*tp.bounds))
        .collect();
    let cls_tps: Vec<(&str, &[vlie_def::TypeRef])> = cls_decls
        .iter()
        .map(|tp| (tp.name.as_str(), &*tp.bounds))
        .collect();
    let key_of = |tr: &vlie_def::TypeRef| match param_keys {
        ParamKeys::Resolved | ParamKeys::ClassFile => {
            erased_param_key(tr, &method_tps, &cls_tps, subst, param_keys, &bytecode_named_key)
        }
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
        is_vararg,
        params: keys,
    })
}
