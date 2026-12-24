// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Library declaration keys and their JVM usage identities.

use std::fmt::Write;

use smol_str::{SmolStr, format_smolstr};
use vlie_stubs::kotlin_model::{JvmMemberSignature, KotlinMemberInfo, KotlinPropertyRole};
use vlie_stubs::{ClassStub, MemberKind, MemberNullability, MemberStub, TypeArg, TypeRef};

/// The exact member key in its archive and the optional shared usage key.
pub(super) fn keys(
    stub: &ClassStub,
    owner: &str,
    index: u32,
) -> Option<(SmolStr, Option<SmolStr>)> {
    let member = stub.members.get(index as usize)?;
    let local = local_signature(stub, member);
    // Two metadata declarations can have the same erasure, for example
    // choose(List<Int>) and choose(List<String>) in a Kotlin/JS klib.
    // The immutable archive and slot are only needed for a collision.
    if member.jvm_descriptor.is_empty()
        && stub.members.iter().enumerate().any(|(i, other)| {
            i != index as usize
                && other.name == member.name
                && local_signature(stub, other) == local
        })
    {
        return Some((format_smolstr!("{owner}#~{index}"), None));
    }
    let key = format_smolstr!("{owner}#{}:{local}", member.name);
    let dotted = owner.replace(['/', '$'], ".");
    let mapped = vlie_def::jvm_mapped_name(&dotted, vlie_common::TargetPlatform::Jvm);
    let mapped_owner = if mapped == dotted {
        owner.to_owned()
    } else {
        crate::moniker::jvm_binary_name(mapped)
    };
    let is_mapped = mapped_owner != owner;
    let property = match member.kotlin_info.as_ref() {
        Some(KotlinMemberInfo::Property(_)) => Some(member),
        Some(KotlinMemberInfo::PropertyPart { .. }) => property_of(stub, member),
        _ => None,
    };
    let usage = if let Some(property) = property {
        if let Some(signature) = property_signature(stub, property) {
            format_smolstr!("{mapped_owner}#{}:{}", signature.name, signature.desc)
        } else if is_mapped {
            // Kotlin's special built-in properties use the JVM method of
            // the same name (List.size, String.length), without a get prefix.
            let descriptor = erased_signature(stub, property);
            let name = match property.name.as_str() {
                "key" => "getKey",
                "value" => "getValue",
                "keys" => "keySet",
                "entries" => "entrySet",
                other => other,
            };
            format_smolstr!("{mapped_owner}#{name}:{descriptor}")
        } else {
            format_smolstr!(
                "{owner}#{}:{}",
                property.name,
                local_signature(stub, property)
            )
        }
    } else if is_mapped {
        let name = match member.name.as_str() {
            "removeAt" => "remove",
            "get" if matches!(dotted.as_str(), "kotlin.String" | "kotlin.CharSequence") => "charAt",
            "toByte" if dotted == "kotlin.Number" => "byteValue",
            "toShort" if dotted == "kotlin.Number" => "shortValue",
            "toInt" if dotted == "kotlin.Number" => "intValue",
            "toLong" if dotted == "kotlin.Number" => "longValue",
            "toFloat" if dotted == "kotlin.Number" => "floatValue",
            "toDouble" if dotted == "kotlin.Number" => "doubleValue",
            other => other,
        };
        format_smolstr!("{mapped_owner}#{name}:{}", erased_signature(stub, member))
    } else if member.jvm_descriptor.is_empty()
        && let Some(signature) = metadata_signature(member)
    {
        // Metadata may pin a JVM name even for an inline-only declaration.
        format_smolstr!("{owner}#{}:{}", signature.name, signature.desc)
    } else {
        key.clone()
    };
    let usage = (usage != key).then_some(usage);
    Some((key, usage))
}

/// A location signature includes the member's kind for metadata properties.
/// Its name prefix remains the name used by the declaration's member table.
fn local_signature(stub: &ClassStub, member: &MemberStub) -> SmolStr {
    if !member.jvm_descriptor.is_empty() {
        return member.jvm_descriptor.clone();
    }
    if matches!(member.kind, MemberKind::Property { .. }) {
        return match property_signature(stub, member) {
            Some(signature) => format_smolstr!("property:{}:{}", signature.name, signature.desc),
            None => format_smolstr!("property:{}", erased_signature(stub, member)),
        };
    }
    if let Some(signature) = metadata_signature(member) {
        return format_smolstr!("metadata:{}:{}", signature.name, signature.desc);
    }
    erased_signature(stub, member).into()
}

fn metadata_signature(member: &MemberStub) -> Option<&JvmMemberSignature> {
    match member.kotlin_info.as_ref()? {
        KotlinMemberInfo::Function(function) => function.jvm_signature.as_ref(),
        KotlinMemberInfo::Constructor(ctor) => ctor.jvm_signature.as_ref(),
        _ => None,
    }
}

struct PropertyAccessor<'a> {
    signature: Option<&'a JvmMemberSignature>,
    linked: Option<&'a str>,
    role: KotlinPropertyRole,
}

fn property_accessors(member: &MemberStub) -> Option<[PropertyAccessor<'_>; 3]> {
    let property = member.kotlin_info.as_ref()?.property()?;
    let MemberKind::Property {
        getter,
        setter,
        backing_field,
        ..
    } = &member.kind
    else {
        return None;
    };
    Some([
        PropertyAccessor {
            signature: property.jvm.getter.as_ref(),
            linked: getter.as_deref(),
            role: KotlinPropertyRole::Getter,
        },
        PropertyAccessor {
            signature: property.jvm.field.as_ref(),
            linked: backing_field.as_deref(),
            role: KotlinPropertyRole::BackingField,
        },
        PropertyAccessor {
            signature: property.jvm.setter.as_ref(),
            linked: setter.as_deref(),
            role: KotlinPropertyRole::Setter,
        },
    ])
}

fn property_signature(stub: &ClassStub, property: &MemberStub) -> Option<JvmMemberSignature> {
    for PropertyAccessor {
        signature,
        linked,
        role,
    } in property_accessors(property)?
    {
        if let Some(signature) = signature {
            return Some(signature.clone());
        }
        if let Some(name) = linked {
            let mut candidates = stub.members.iter().filter(|member| {
                member.name == name
                    && !member.jvm_descriptor.is_empty()
                    && matches!(
                        &member.kotlin_info,
                        Some(KotlinMemberInfo::PropertyPart { property: p, role: r })
                            if p == &property.name && *r == role
                    )
            });
            if let Some(member) = candidates.next()
                && candidates.next().is_none()
            {
                return Some(JvmMemberSignature {
                    name: member.name.clone(),
                    desc: member.jvm_descriptor.clone(),
                });
            }
        }
    }
    None
}

/// The declared property of a JVM accessor or backing field, when unique.
pub(super) fn property_of<'a>(stub: &'a ClassStub, member: &MemberStub) -> Option<&'a MemberStub> {
    let Some(KotlinMemberInfo::PropertyPart { property, role }) = &member.kotlin_info else {
        return None;
    };
    let mut candidates = stub.members.iter().filter(|candidate| {
        &candidate.name == property
            && property_accessors(candidate).is_some_and(|accessors| {
                accessors.iter().any(|accessor| {
                    &accessor.role == role
                        && (accessor.signature.is_some_and(|sig| {
                            sig.name == member.name && sig.desc == member.jvm_descriptor
                        }) || (accessor.signature.is_none()
                            && accessor.linked == Some(member.name.as_str())))
                })
            })
    });
    let found = candidates.next()?;
    candidates.next().is_none().then_some(found)
}

/// A JVM-shaped erasure of a metadata-only signature. The class-file
/// descriptor, when available, always takes precedence over reconstruction.
fn erased_signature(stub: &ClassStub, member: &MemberStub) -> String {
    use vlie_stubs::kotlin_model::KotlinModifiers;
    if !member.jvm_descriptor.is_empty() {
        return member.jvm_descriptor.to_string();
    }
    let class_params = stub
        .kotlin_info
        .as_ref()
        .map_or(&[][..], |info| info.type_parameters.as_slice());
    let mut out = String::new();
    out.push('(');
    match member.kotlin_info.as_ref() {
        Some(KotlinMemberInfo::Function(function)) => {
            let mut erasure = MetadataErasure::new(class_params, &function.type_parameters);
            for ty in function
                .context_receivers
                .iter()
                .chain(function.context_parameters.iter().map(|p| &p.ty))
                .chain(function.receiver.iter())
                .chain(function.value_parameters.iter().map(|p| &p.ty))
            {
                erasure.append(ty, false, false, &mut out);
            }
            if function.modifiers.contains(KotlinModifiers::SUSPEND) {
                out.push_str("Lkotlin/coroutines/Continuation;)Ljava/lang/Object;");
            } else {
                out.push(')');
                erasure.append(&function.return_type, false, true, &mut out);
            }
        }
        Some(KotlinMemberInfo::Property(property)) => {
            let mut erasure = MetadataErasure::new(class_params, &property.type_parameters);
            for ty in property
                .context_receivers
                .iter()
                .chain(property.context_parameters.iter().map(|p| &p.ty))
                .chain(property.receiver.iter())
            {
                erasure.append(ty, false, false, &mut out);
            }
            out.push(')');
            erasure.append(&property.return_type, false, false, &mut out);
        }
        Some(KotlinMemberInfo::Constructor(ctor)) => {
            let mut erasure = MetadataErasure::new(class_params, &[]);
            for param in &ctor.value_parameters {
                erasure.append(&param.ty, false, false, &mut out);
            }
            out.push(')');
            out.push('V');
        }
        _ => {
            let mut active = rustc_hash::FxHashSet::default();
            for (i, ty) in member.signature.param_types.iter().enumerate() {
                let nullable =
                    member.param_nullability.get(i) == Some(&MemberNullability::Nullable);
                descriptor(stub, member, ty, nullable, false, &mut active, &mut out);
            }
            out.push(')');
            if let Some(ty) = &member.signature.return_type {
                descriptor(
                    stub,
                    member,
                    ty,
                    member.nullability == MemberNullability::Nullable,
                    true,
                    &mut active,
                    &mut out,
                );
            } else {
                out.push('V');
            }
        }
    }
    out
}

/// The erased Kotlin metadata types, with type-parameter bounds in scope.
struct MetadataErasure<'a> {
    class_params: &'a [vlie_stubs::kotlin_model::KotlinTypeParameter],
    member_params: &'a [vlie_stubs::kotlin_model::KotlinTypeParameter],
    active: rustc_hash::FxHashSet<u32>,
}

impl<'a> MetadataErasure<'a> {
    fn new(
        class_params: &'a [vlie_stubs::kotlin_model::KotlinTypeParameter],
        member_params: &'a [vlie_stubs::kotlin_model::KotlinTypeParameter],
    ) -> Self {
        Self {
            class_params,
            member_params,
            active: Default::default(),
        }
    }

    fn append(
        &mut self,
        ty: &vlie_stubs::kotlin_model::KotlinType,
        boxed: bool,
        returns: bool,
        out: &mut String,
    ) {
        use vlie_stubs::kotlin_model::{KotlinClassifier, KotlinTypeProjection, KotlinVariance};
        match &ty.classifier {
            KotlinClassifier::Class(name) if name == "kotlin.Array" => {
                out.push('[');
                match ty.arguments.first() {
                    Some(KotlinTypeProjection::Type { ty, variance })
                        if *variance != KotlinVariance::In =>
                    {
                        self.append(ty, true, false, out);
                    }
                    _ => out.push_str("Ljava/lang/Object;"),
                }
            }
            KotlinClassifier::Class(name) | KotlinClassifier::TypeAlias(name) => {
                class_descriptor(name, boxed || ty.nullable, returns, out);
            }
            KotlinClassifier::TypeParameter { id, .. } if self.active.insert(*id) => {
                let bound = self
                    .member_params
                    .iter()
                    .chain(self.class_params)
                    .find(|param| param.id == *id)
                    .and_then(|param| param.upper_bounds.first());
                if let Some(bound) = bound {
                    self.append(bound, true, false, out);
                } else {
                    out.push_str("Ljava/lang/Object;");
                }
                self.active.remove(id);
            }
            _ => out.push_str("Ljava/lang/Object;"),
        }
    }
}

fn descriptor<'a>(
    stub: &'a ClassStub,
    member: &'a MemberStub,
    ty: &'a TypeRef,
    nullable: bool,
    returns: bool,
    active: &mut rustc_hash::FxHashSet<&'a SmolStr>,
    out: &mut String,
) {
    match ty {
        TypeRef::Single(name) => class_descriptor(name, nullable, returns, out),
        TypeRef::Generic { base, args, .. } if base == "kotlin.Array" => {
            out.push('[');
            if let Some(
                TypeArg::Type(element)
                | TypeArg::Wildcard {
                    bound: Some(element),
                },
            ) = args.first()
            {
                descriptor(stub, member, element, true, false, active, out);
            } else {
                out.push_str("Ljava/lang/Object;");
            }
        }
        TypeRef::Generic { base, .. } => class_descriptor(base, nullable, returns, out),
        TypeRef::Array { inner, dims } => {
            for _ in 0..*dims {
                out.push('[');
            }
            descriptor(stub, member, inner, false, false, active, out);
        }
        TypeRef::TypeVariable(name) if active.insert(name) => {
            let bound = member
                .signature
                .type_params
                .iter()
                .chain(&stub.type_params)
                .find(|param| &param.name == name)
                .and_then(|param| param.bounds.first());
            if let Some(bound) = bound {
                descriptor(stub, member, bound, true, false, active, out);
            } else {
                out.push_str("Ljava/lang/Object;");
            }
            active.remove(name);
        }
        TypeRef::TypeVariable(_) => out.push_str("Ljava/lang/Object;"),
    }
}

fn class_descriptor(name: &str, nullable: bool, returns: bool, out: &mut String) {
    if let Some(simple) = name.strip_prefix("kotlin.") {
        if let Some((letter, boxed)) = crate::moniker::kotlin_primitive(simple) {
            if nullable {
                let _ = write!(out, "Ljava/lang/{boxed};");
            } else {
                out.push(letter);
            }
            return;
        }
        if let Some((letter, _)) = simple
            .strip_suffix("Array")
            .and_then(crate::moniker::kotlin_primitive)
        {
            out.push('[');
            out.push(letter);
            return;
        }
        if simple == "Unit" && returns && !nullable {
            out.push('V');
            return;
        }
        if simple == "Nothing" {
            out.push_str("Ljava/lang/Void;");
            return;
        }
        if simple == "Array" {
            out.push_str("[Ljava/lang/Object;");
            return;
        }
        if let Some(arity) = simple.strip_prefix("Function")
            && arity.parse::<u8>().is_ok()
        {
            let _ = write!(out, "Lkotlin/jvm/functions/Function{arity};");
            return;
        }
    }
    let primitive = match name {
        "boolean" => Some('Z'),
        "byte" => Some('B'),
        "short" => Some('S'),
        "int" => Some('I'),
        "long" => Some('J'),
        "float" => Some('F'),
        "double" => Some('D'),
        "char" => Some('C'),
        "void" => Some('V'),
        _ => None,
    };
    if let Some(letter) = primitive {
        out.push(letter);
        return;
    }
    let dotted = name.replace('$', ".");
    let mapped = vlie_def::jvm_mapped_name(&dotted, vlie_common::TargetPlatform::Jvm);
    out.push('L');
    if mapped != dotted {
        out.push_str(&crate::moniker::jvm_binary_name(mapped));
    } else {
        out.push_str(&name.replace('.', "/"));
    }
    out.push(';');
}
