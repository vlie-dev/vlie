// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

struct PropertySignature {
    name: smol_str::SmolStr,
    receiver: Option<vlie_def::TypeRef>,
    ty: Option<vlie_def::TypeRef>,
    mutable: bool,
}

fn property_signature(
    db: &dyn Db,
    view: vlie_def::ClassViewKey<'_>,
    member: MemberId<'_>,
) -> Option<PropertySignature> {
    if !instance_member(db, view, member) {
        return None;
    }
    let item = match member.owner.origin(db) {
        DeclOrigin::Source(file) => {
            let tree = vlie_def::queries::item_tree(db, db.lookup_file(file)?);
            vlie_def::class_item_for_fqn(tree, &member.owner.fqn(db))?
                .members
                .get(member.index as usize)
                .cloned()
        }
        _ => crate::navigation::body_member_item(db, member),
    };
    if let Some(MemberItem::Property(p)) = item {
        return Some(PropertySignature {
            name: p.name.as_str().into(),
            receiver: p.receiver_type,
            ty: p.type_ref,
            mutable: p.is_var && p.setter_visibility != Some(Visibility::Private),
        });
    }
    let decl = type_decl(db, view, member.owner);
    let p = decl.member(db, member.index)?;
    let MemberDeclKind::Property {
        is_var,
        receiver_type_index,
        ..
    } = p.kind
    else {
        return None;
    };
    let receiver = if receiver_type_index.is_some() {
        Some(decl.kotlin_receiver_type(member.index)?)
    } else {
        None
    };
    Some(PropertySignature {
        name: p.name.as_str().into(),
        receiver,
        ty: decl
            .kotlin_return_type(member.index)
            .or_else(|| decl.member_type_ref(db, member.index)),
        mutable: is_var && p.setter_visibility != Some(Visibility::Private),
    })
}

pub(super) fn property_matches(
    db: &dyn Db,
    view: vlie_def::ClassViewKey<'_>,
    a: MemberId<'_>,
    b: MemberId<'_>,
) -> bool {
    let (Some(left), Some(right)) = (
        property_signature(db, view, a),
        property_signature(db, view, b),
    ) else {
        return false;
    };
    left.name == right.name
        && match (&left.receiver, &right.receiver) {
            (None, None) => true,
            (Some(l), Some(r)) => {
                same_erasure(db, a.owner, l, b.owner, r)
                    && match (l.unannotated(), r.unannotated()) {
                        (
                            vlie_def::TypeRef::Named {
                                type_args: a,
                                nullable: an,
                                ..
                            },
                            vlie_def::TypeRef::Named {
                                type_args: b,
                                nullable: bn,
                                ..
                            },
                        ) => a == b && an == bn,
                        _ => l == r,
                    }
            }
            _ => false,
        }
}

/// Compare JVM parameter erasures. For incomplete classpaths, unresolved
/// named types must still spell the same class, rather than both erasing to
/// Object and accidentally linking unrelated overloads.
fn same_erasure(
    db: &dyn Db,
    left_owner: TypeId<'_>,
    left: &vlie_def::TypeRef,
    right_owner: TypeId<'_>,
    right: &vlie_def::TypeRef,
) -> bool {
    use vlie_def::TypeRef;
    match (left.unannotated(), right.unannotated()) {
        (TypeRef::Error, _) | (_, TypeRef::Error) => false,
        (TypeRef::Array { element: l, .. }, TypeRef::Array { element: r, .. }) => {
            same_erasure(db, left_owner, l, right_owner, r)
        }
        (
            TypeRef::Named {
                name: l,
                qualifier: lq,
                ..
            },
            TypeRef::Named {
                name: r,
                qualifier: rq,
                ..
            },
        ) if resolve_in(db, left_owner, left).is_none()
            || resolve_in(db, right_owner, right).is_none() =>
        {
            l == r && (lq.is_empty() || rq.is_empty() || lq == rq)
        }
        _ => {
            let mut l = String::new();
            let mut r = String::new();
            crate::moniker::descriptor(db, left_owner, left, &mut l);
            crate::moniker::descriptor(db, right_owner, right, &mut r);
            l == r
        }
    }
}

/// The JVM projection supplies the erased setter parameter's written type
/// for source properties, including Kotlin arrays and value types.
fn projected_setter_type(
    db: &dyn Db,
    property: MemberId<'_>,
    name: &str,
) -> Option<vlie_def::TypeRef> {
    let DeclOrigin::Source(file) = property.owner.origin(db) else {
        return None;
    };
    let projection = vlie_def::jvm_projection::jvm_projection(db, db.lookup_file(file)?);
    let loc = vlie_def::locate_class_path(&projection.tree, &property.owner.fqn(db).class_path)?;
    let class = vlie_def::navigate_class_item(&projection.tree, &loc)?;
    let setter = vlie_def::jvm_names::setter_name(name);
    class.members.iter().enumerate().find_map(|(i, item)| {
        let MemberItem::Method(method) = item else {
            return None;
        };
        let [param] = method.params.as_ref() else {
            return None;
        };
        let origin = projection.kotlin_decl(&loc, i as u32);
        if method.name.as_str() != setter
            || origin.loc != loc
            || origin.member_index != Some(property.index)
        {
            return None;
        }
        (!matches!(param.type_ref, vlie_def::TypeRef::Error)).then(|| param.type_ref.clone())
    })
}

/// The value or getter body that supplies an omitted property type.
fn inferred_property_type<'db>(db: &'db dyn Db, member: MemberId<'db>) -> Option<Type<'db>> {
    use vlie_hir::{FunctionLoc, InnerClass, InnerMember, InnerStep};
    let body = match member.owner.origin(db) {
        DeclOrigin::Source(file) => {
            let tree = vlie_def::queries::item_tree(db, db.lookup_file(file)?);
            let loc = vlie_def::locate_class_path(tree, &member.owner.fqn(db).class_path)?;
            let class = vlie_def::navigate_class_item(tree, &loc)?;
            let MemberItem::Property(p) = class.members.get(member.index as usize)? else {
                return None;
            };
            if p.has_value() {
                FunctionLoc::of_member(db, file, loc, member.index)
            } else {
                FunctionLoc::accessor(db, file, loc, member.index, false)
            }
        }
        DeclOrigin::Anonymous { .. } | DeclOrigin::Local { .. } => {
            let (declaring, index) = vlie_hir::declaring_body(db, member.owner)?;
            let items = vlie_hir::local_or_anon_members(db, member.owner)?;
            let MemberItem::Property(p) = items.get(member.index as usize)? else {
                return None;
            };
            let ordinal = items[..member.index as usize]
                .iter()
                .filter(|item| matches!(item, MemberItem::Property(_)))
                .count() as u32;
            let class = match member.owner.origin(db) {
                DeclOrigin::Anonymous { .. } => InnerClass::Anonymous(index),
                _ => InnerClass::Local(index),
            };
            let member = if p.has_value() {
                InnerMember::Property(ordinal)
            } else {
                InnerMember::Accessor {
                    property: ordinal,
                    setter: false,
                }
            };
            declaring.child(db, InnerStep { class, member })
        }
        _ => return None,
    };
    vlie_infer::property_type_from_body(db, body)
}

/// The JVM erasure of an inferred property type. Keep primitives, arrays,
/// and JVM-mapped Kotlin classes distinct when the source omits a type.
fn inferred_erasure(db: &dyn Db, ty: Type<'_>) -> Option<String> {
    match ty.kind(db) {
        TypeKind::Primitive(p) => Some(
            crate::moniker::kotlin_primitive(p.kotlin_name())?
                .0
                .to_string(),
        ),
        TypeKind::Array(element) => Some(format!("[{}", inferred_erasure(db, *element)?)),
        TypeKind::Applied { base, args, .. } => {
            let fqn = base.fqn(db);
            if fqn.package == "kotlin" {
                let name = fqn.class_path.last()?.as_str();
                if let Some((letter, boxed)) = crate::moniker::kotlin_primitive(name) {
                    return Some(if ty.nullability(db) == vlie_types::Nullability::NotNull {
                        letter.to_string()
                    } else {
                        format!("Ljava/lang/{boxed};")
                    });
                }
                if name == "Array" {
                    let component = args.first()?.inner()?;
                    let erased = inferred_erasure(db, component)?;
                    let boxed = vlie_types::PrimitiveType::ALL.into_iter().find(|p| {
                        crate::moniker::kotlin_primitive(p.kotlin_name())
                            .is_some_and(|(letter, _)| erased == letter.to_string())
                    });
                    return Some(match boxed {
                        Some(p) => format!("[L{};", p.boxed_class_name().replace('.', "/")),
                        None => format!("[{erased}"),
                    });
                }
                if let Some(primitive) = name
                    .strip_suffix("Array")
                    .and_then(vlie_types::PrimitiveType::from_kotlin_name)
                {
                    return Some(format!(
                        "[{}",
                        crate::moniker::kotlin_primitive(primitive.kotlin_name())?.0
                    ));
                }
            }
            Some(format!("L{};", binary_name(db, *base)))
        }
        _ => None,
    }
}

fn unresolved_erasure(db: &dyn Db, owner: TypeId<'_>, ty: &vlie_def::TypeRef) -> bool {
    match ty.unannotated() {
        vlie_def::TypeRef::Named { .. } => resolve_in(db, owner, ty).is_none(),
        vlie_def::TypeRef::Array { element, .. } => unresolved_erasure(db, owner, element),
        _ => false,
    }
}

fn setter_type_matches(
    db: &dyn Db,
    property: MemberId<'_>,
    signature: &PropertySignature,
    method: MemberId<'_>,
    param: &vlie_def::TypeRef,
) -> bool {
    if let Some(ty) =
        projected_setter_type(db, property, &signature.name).or_else(|| signature.ty.clone())
    {
        return same_erasure(db, property.owner, &ty, method.owner, param);
    }
    let Some(expected) =
        inferred_property_type(db, property).and_then(|ty| inferred_erasure(db, ty))
    else {
        return false;
    };
    let mut actual = String::new();
    crate::moniker::descriptor(db, method.owner, param, &mut actual);
    actual == expected
        || (unresolved_erasure(db, method.owner, param) && written_matches(param, &expected))
}

/// Match the JVM names and parameter signature of a non-extension property.
pub(super) fn accessor_matches<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    property: MemberId<'db>,
    method: MemberId<'db>,
) -> bool {
    if crate::spelling::declared_in_kotlin(db, method.owner) || !instance_member(db, view, method) {
        return false;
    }
    let Some(p) = property_signature(db, view, property) else {
        return false;
    };
    if p.receiver.is_some() {
        return false;
    }
    let Some(method_name) = member_name(db, view, method) else {
        return false;
    };
    match param_type_refs(db, view, method.owner, method.index).as_slice() {
        [] => method_name == vlie_def::jvm_names::getter_name(&p.name),
        [param] => {
            p.mutable
                && method_name == vlie_def::jvm_names::setter_name(&p.name)
                && setter_type_matches(db, property, &p, method, param)
        }
        _ => false,
    }
}
