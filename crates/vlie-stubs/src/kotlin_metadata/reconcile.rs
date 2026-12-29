// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reconciling decoded Kotlin `@Metadata` declarations with structural
//! class-file members.

use smol_str::SmolStr;

use crate::class_stub::{
    ClassStub, KotlinClassInfo, MemberKind, MemberNullability, MemberSignature, MemberStub,
    Modality,
};
use crate::kotlin_model::{
    JvmMemberSignature, JvmPropertySignature, KotlinAccessor, KotlinAnnotation,
    KotlinAnnotationValue, KotlinConstructor, KotlinFunction, KotlinMemberInfo, KotlinMemberKind,
    KotlinModality, KotlinModifiers, KotlinProperty, KotlinPropertyRole, KotlinType,
    KotlinTypeProjection, KotlinValueParameter, KotlinVariance, KotlinVisibility,
};

// ── Member matching ──────────────────────────────────────────────────────────

/// The stub modality a Kotlin modality maps to.
pub(crate) fn stub_modality(modality: KotlinModality) -> Modality {
    match modality {
        KotlinModality::Final => Modality::Final,
        KotlinModality::Open => Modality::Open,
        KotlinModality::Abstract => Modality::Abstract,
        KotlinModality::Sealed => Modality::Sealed,
    }
}

/// The member nullability a Kotlin type gives its declaration: a flexible
/// type is a platform type.
pub(crate) fn type_nullability(ty: &KotlinType) -> MemberNullability {
    if ty.flexible_upper_bound.is_some() {
        MemberNullability::Unknown
    } else if ty.nullable {
        MemberNullability::Nullable
    } else {
        MemberNullability::NonNull
    }
}

/// The JVM getter and setter names Kotlin gives a property named `name`:
/// `isOpen` keeps `isOpen` and sets through `setOpen`, while `size` becomes
/// `getSize` and `setSize`.
pub(crate) fn jvm_accessor_names(name: &str) -> (SmolStr, SmolStr) {
    let is_prefixed = name
        .strip_prefix("is")
        .is_some_and(|rest| rest.chars().next().is_some_and(|c| !c.is_ascii_lowercase()));
    if is_prefixed {
        (
            SmolStr::from(name),
            SmolStr::from(format!("set{}", &name[2..])),
        )
    } else {
        (
            SmolStr::from(format!("get{}", capitalize(name))),
            SmolStr::from(format!("set{}", capitalize(name))),
        )
    }
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        None => String::new(),
        Some(c) => format!("{}{}", c.to_ascii_uppercase(), chars.as_str()),
    }
}

/// How many parameters a JVM descriptor declares.
pub(super) fn descriptor_arity(desc: &str) -> Option<usize> {
    let inner = desc.strip_prefix('(')?.split(')').next()?;
    let mut count = 0;
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '[' => continue,
            'L' => {
                chars.by_ref().find(|c| *c == ';')?;
            }
            'Z' | 'B' | 'C' | 'S' | 'I' | 'J' | 'F' | 'D' => {}
            _ => return None,
        }
        count += 1;
    }
    Some(count)
}

/// Whether `member` is the static `<name>-impl` a value class compiles the
/// instance function `func` to.
fn is_value_class_impl(member: &MemberStub, func: &KotlinFunction) -> bool {
    matches!(
        member.kind,
        MemberKind::Method {
            is_static: true,
            ..
        }
    ) && func.receiver.is_none()
        && member
            .name
            .strip_suffix("-impl")
            .is_some_and(|name| name == func.name)
}

fn is_method(m: &MemberStub) -> bool {
    matches!(m.kind, MemberKind::Method { .. })
}

struct AmbiguousArity;

/// The index of the unclaimed member `matches` picks: the one whose name
/// and descriptor equal `signature`'s, else the only one of `name` with the
/// JVM arity `arity` when no explicit descriptor rules it out, else none.
fn find_member(
    members: &[MemberStub],
    claimed: &[bool],
    signature: Option<&crate::kotlin_model::JvmMemberSignature>,
    name: &str,
    arity: usize,
    kind: impl Fn(&MemberStub) -> bool,
) -> Result<Option<usize>, AmbiguousArity> {
    let open = |i: &usize| !claimed[*i] && kind(&members[*i]);
    let mut descriptor_rules_out_mismatch = false;
    if let Some(sig) = signature {
        let exact = (0..members.len())
            .filter(open)
            .find(|&i| members[i].name == sig.name && members[i].jvm_descriptor == sig.desc);
        if exact.is_some() {
            return Ok(exact);
        }
        // An explicit JVM descriptor with the full JVM arity identifies one
        // exact overload; do not fall back to pairing it onto a sibling
        // overload with a different descriptor (for example, when a
        // `DeprecationLevel.HIDDEN` overload was skipped as `ACC_SYNTHETIC`).
        descriptor_rules_out_mismatch =
            !sig.desc.is_empty() && descriptor_arity(&sig.desc) == Some(arity);
    }
    let wanted = signature.map_or(name, |s| s.name.as_str());
    let mut by_arity = (0..members.len()).filter(open).filter(|&i| {
        members[i].name == wanted
            && (!descriptor_rules_out_mismatch || members[i].jvm_descriptor.is_empty())
            && descriptor_arity(&members[i].jvm_descriptor)
                .unwrap_or(members[i].signature.param_types.len())
                == arity
    });
    let first = by_arity.next();
    // Two members of one name and arity can't be told apart without a
    // descriptor; neither is guessed.
    if by_arity.next().is_some() {
        Err(AmbiguousArity)
    } else {
        Ok(first)
    }
}

/// A JVM method discarded by the structural class-file reader (`ACC_SYNTHETIC`
/// or `ACC_BRIDGE`). Retained through metadata reconciliation so a hidden
/// overload's metadata never claims a visible sibling or resurrects as a
/// metadata-only member, even when `@Metadata` omits its `@Deprecated`
/// annotation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DiscardedJvmMethod {
    pub(crate) name: SmolStr,
    pub(crate) jvm_descriptor: SmolStr,
    pub(crate) deprecated: bool,
}

/// Whether `func` corresponds to a deprecated JVM method discarded as
/// `ACC_SYNTHETIC` or `ACC_BRIDGE` (`@Deprecated(level = HIDDEN)`).
/// Non-deprecated synthetic methods — such as `inline fun <reified T>`
/// declarations like `Collection<T>.toTypedArray()` — remain callable from
/// Kotlin via metadata and must not be suppressed.
fn matches_discarded_hidden(func: &KotlinFunction, discarded: &[DiscardedJvmMethod]) -> bool {
    if discarded.is_empty() {
        return false;
    }
    if let Some(sig) = func.jvm_signature.as_ref()
        && !sig.desc.is_empty()
    {
        return discarded
            .iter()
            .any(|d| d.deprecated && d.name == sig.name && d.jvm_descriptor == sig.desc);
    }
    let arity = function_arity(func);
    discarded.iter().any(|d| {
        d.deprecated && d.name == func.name && descriptor_arity(&d.jvm_descriptor) == Some(arity)
    })
}

/// Whether `annotations` carry `@kotlin.Deprecated(..., level = HIDDEN)`.
/// Such declarations remain in metadata for binary compatibility but are
/// hidden from source callers. On the JVM, hidden functions are synthetic.
pub(crate) fn is_hidden_deprecated(annotations: &[KotlinAnnotation]) -> bool {
    annotations.iter().any(|ann| {
        ann.class == "kotlin.Deprecated"
            && ann.arguments.iter().any(|(name, value)| {
                name == "level"
                    && matches!(
                        value,
                        KotlinAnnotationValue::Enum { class, entry }
                            if class == "kotlin.DeprecationLevel" && entry == "HIDDEN"
                    )
            })
    })
}

/// The JVM parameter count a function compiles to: its context receivers
/// and parameters, its receiver, its value parameters and a `suspend`
/// function's continuation.
fn function_arity(f: &KotlinFunction) -> usize {
    f.context_receivers.len()
        + f.context_parameters.len()
        + usize::from(f.receiver.is_some())
        + f.value_parameters.len()
        + usize::from(f.modifiers.contains(KotlinModifiers::SUSPEND))
}

/// The nullability of each JVM parameter of `func`: its context receivers
/// and context parameters, its extension receiver, its value parameters,
/// and, for a `suspend` function, the trailing `Continuation`.
fn jvm_param_nullability(func: &KotlinFunction) -> Vec<MemberNullability> {
    func.context_receivers
        .iter()
        .chain(func.context_parameters.iter().map(|p| &p.ty))
        .chain(func.receiver.iter())
        .chain(func.value_parameters.iter().map(|p| &p.ty))
        .map(type_nullability)
        .chain(
            func.modifiers
                .contains(KotlinModifiers::SUSPEND)
                .then_some(MemberNullability::NonNull),
        )
        .collect()
}

pub(super) fn enrich_members(
    stub: &mut ClassStub,
    functions: &[KotlinFunction],
    props: &[KotlinProperty],
    package: bool,
    discarded: &[DiscardedJvmMethod],
) {
    let mut claimed = vec![false; stub.members.len()];

    // ── Functions ─────────────────────────────────────────────────────────
    // Metadata is authoritative for Kotlin-level visibility and modality:
    // an `inline` function is emitted `private` on the JVM even when it is
    // public in Kotlin (`kotlin.Result.Companion.success`).
    for func in functions {
        // A `DeprecationLevel.HIDDEN` function (or any function whose JVM
        // method was discarded as deprecated `ACC_SYNTHETIC`/`ACC_BRIDGE`) is
        // hidden from source callers: skip it before matching so it neither
        // claims a visible sibling nor resurrects as a metadata-only member.
        if is_hidden_deprecated(&func.annotations) || matches_discarded_hidden(func, discarded) {
            continue;
        }
        let index = find_member(
            &stub.members,
            &claimed,
            func.jvm_signature.as_ref(),
            &func.name,
            function_arity(func),
            is_method,
        )
        // A value class compiles its member `f` to a static `f-impl` taking
        // the receiver first. That method is no member Kotlin names `f`, so
        // the function is kept as a member typed from its metadata, which a
        // Kotlin call `result.getOrNull()` finds.
        .map(|found| found.filter(|&i| !is_value_class_impl(&stub.members[i], func)));
        match index {
            Err(AmbiguousArity) => continue,
            Ok(Some(i)) => {
                let info = KotlinMemberInfo::Function(Box::new(func.clone()));
                claimed[i] = true;
                let member = &mut stub.members[i];
                member.visibility = crate::class_stub::Visibility::from_kotlin(func.visibility);
                member.modality = stub_modality(func.modality);
                member.nullability = type_nullability(&func.return_type);
                let params = jvm_param_nullability(func);
                if params.len() == member.signature.param_types.len() {
                    member.param_nullability = params;
                    let prefix = func.context_receivers.len()
                        + func.context_parameters.len()
                        + usize::from(func.receiver.is_some());
                    fill_parameter_names(&mut member.signature, prefix, &func.value_parameters);
                }
                member.kotlin_info = Some(info);
            }
            // A function with no class-file method of its own, such as an
            // `@InlineOnly` one some compilers leave out: kept, typed from
            // its metadata, so Kotlin callers still find it.
            Ok(None) => {
                stub.members
                    .push(metadata_function_member(func.clone(), package));
                claimed.push(true);
            }
        }
    }

    // ── `$default` bridges ────────────────────────────────────────────────
    for (i, member) in stub.members.iter_mut().enumerate() {
        if claimed[i] || member.kotlin_info.is_some() {
            continue;
        }
        if let Some(of) = member.name.strip_suffix("$default")
            && functions
                .iter()
                .any(|f| f.name == of && f.value_parameters.iter().any(|p| p.declares_default))
        {
            member.kotlin_info = Some(KotlinMemberInfo::DefaultBridge {
                of: SmolStr::new(of),
            });
            claimed[i] = true;
        }
    }

    // ── Properties ────────────────────────────────────────────────────────
    for prop in props {
        add_property(stub, &mut claimed, prop, package);
    }
}

/// Materialize the enum's generated Kotlin property, which the compiler
/// does not serialize in the class's list of properties. The JVM accessor
/// remains a separate method; there is no JVM field named `entries`.
pub(crate) fn append_enum_entries(
    members: &mut Vec<MemberStub>,
    owner: &str,
    info: &KotlinClassInfo,
) {
    let name = SmolStr::new_static("entries");
    let mut return_type = KotlinType::class("kotlin.enums.EnumEntries");
    return_type.arguments.push(KotlinTypeProjection::Type {
        variance: KotlinVariance::Invariant,
        ty: KotlinType::class(owner),
    });
    let getter = members.iter_mut().find(|member| {
        info.has_enum_entries
            && member.name == "getEntries"
            && member.jvm_descriptor == "()Lkotlin/enums/EnumEntries;"
            && matches!(
                member.kind,
                MemberKind::Method {
                    is_static: true,
                    ..
                }
            )
            && member.kotlin_info.is_none()
    });
    let getter = getter.map(|member| {
        member.kotlin_info = Some(KotlinMemberInfo::PropertyPart {
            property: name.clone(),
            role: KotlinPropertyRole::Getter,
        });
        member.nullability = MemberNullability::NonNull;
        JvmMemberSignature {
            name: member.name.clone(),
            desc: member.jvm_descriptor.clone(),
        }
    });
    let property = KotlinProperty {
        name: name.clone(),
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        member_kind: KotlinMemberKind::Synthesized,
        modifiers: KotlinModifiers::default(),
        type_parameters: Vec::new(),
        receiver: None,
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        return_type,
        getter: Some(KotlinAccessor {
            visibility: KotlinVisibility::Public,
            modality: KotlinModality::Final,
            is_not_default: false,
            is_external: false,
            is_inline: false,
            annotations: Vec::new(),
        }),
        getter_contract: None,
        setter: None,
        setter_parameter: None,
        jvm: JvmPropertySignature {
            getter: getter.clone(),
            ..JvmPropertySignature::default()
        },
        annotations: Vec::new(),
        hidden_api_since: None,
    };
    members.push(MemberStub {
        name,
        kind: MemberKind::Property {
            is_static: true,
            is_var: false,
            is_const: false,
            is_lateinit: false,
            getter: getter.map(|signature| signature.name),
            setter: None,
            backing_field: None,
        },
        visibility: crate::class_stub::Visibility::Public,
        modality: Modality::Final,
        nullability: MemberNullability::NonNull,
        kotlin_info: Some(KotlinMemberInfo::Property(Box::new(property))),
        ..MemberStub::default()
    });
}

/// Add the property member `prop` declares, linked to the class file's own
/// getter, setter and backing field (REQ-9890), each of which names the
/// property back.
fn add_property(
    stub: &mut ClassStub,
    claimed: &mut Vec<bool>,
    prop: &KotlinProperty,
    package: bool,
) {
    let (default_getter, default_setter) = jvm_accessor_names(&prop.name);
    let receiver = usize::from(prop.receiver.is_some())
        + prop.context_receivers.len()
        + prop.context_parameters.len();
    let getter = prop.getter.as_ref().and_then(|_| {
        find_member(
            &stub.members,
            claimed,
            prop.jvm.getter.as_ref(),
            &default_getter,
            receiver,
            is_method,
        )
        .ok()
        .flatten()
    });
    let setter = prop.setter.as_ref().and_then(|_| {
        find_member(
            &stub.members,
            claimed,
            prop.jvm.setter.as_ref(),
            &default_setter,
            receiver + 1,
            is_method,
        )
        .ok()
        .flatten()
    });
    let field_name = prop
        .jvm
        .field
        .as_ref()
        .map_or(prop.name.as_str(), |f| f.name.as_str());
    let backing_field = (0..stub.members.len()).find(|&i| {
        let m = &stub.members[i];
        !claimed[i]
            && matches!(m.kind, MemberKind::Field { .. })
            && m.name == field_name
            && prop
                .jvm
                .field
                .as_ref()
                .is_none_or(|f| m.jvm_descriptor.is_empty() || m.jvm_descriptor == f.desc)
    });

    // The property's JVM type is the getter's return type, or the backing
    // field's type when there is no getter, such as for `const val`.
    let typed_by = getter.or(backing_field);
    let (return_type, deprecation) =
        typed_by.map_or((None, crate::class_stub::Deprecation::None), |i| {
            let m = &stub.members[i];
            (m.signature.return_type.clone(), m.deprecation)
        });
    for (slot, role) in [
        (getter, KotlinPropertyRole::Getter),
        (setter, KotlinPropertyRole::Setter),
        (backing_field, KotlinPropertyRole::BackingField),
    ] {
        if let Some(i) = slot {
            claimed[i] = true;
            let ty = type_nullability(&prop.return_type);
            let member = &mut stub.members[i];
            match role {
                KotlinPropertyRole::Setter => {
                    if let Some(last) = member.signature.param_types.len().checked_sub(1) {
                        let mut params = vec![MemberNullability::Unknown; last];
                        params.push(ty);
                        member.param_nullability = params;
                    }
                }
                _ => member.nullability = ty,
            }
            member.kotlin_info = Some(KotlinMemberInfo::PropertyPart {
                property: prop.name.clone(),
                role,
            });
        }
    }
    let name_of = |slot: Option<usize>| slot.map(|i| stub.members[i].name.clone());
    let is_static = package
        || backing_field.is_some_and(|i| {
            matches!(
                stub.members[i].kind,
                MemberKind::Field {
                    is_static: true,
                    ..
                }
            )
        });
    let member = MemberStub {
        name: prop.name.clone(),
        kind: MemberKind::Property {
            is_static,
            is_var: prop.is_var(),
            is_const: prop.modifiers.contains(KotlinModifiers::CONST),
            is_lateinit: prop.modifiers.contains(KotlinModifiers::LATEINIT),
            getter: name_of(getter),
            setter: name_of(setter),
            backing_field: name_of(backing_field),
        },
        visibility: crate::class_stub::Visibility::from_kotlin(prop.visibility),
        modality: stub_modality(prop.modality),
        signature: MemberSignature {
            return_type,
            ..MemberSignature::default()
        },
        nullability: type_nullability(&prop.return_type),
        // A property is deprecated when the accessor it reads through is.
        deprecation,
        kotlin_info: Some(KotlinMemberInfo::Property(Box::new(prop.clone()))),
        ..MemberStub::default()
    };
    stub.members.push(member);
    claimed.push(true);
}

fn fill_parameter_names(
    signature: &mut MemberSignature,
    prefix: usize,
    parameters: &[KotlinValueParameter],
) {
    let mut names = std::mem::take(&mut signature.param_names).into_vec();
    names.resize(signature.param_types.len(), None);
    for (slot, parameter) in names.iter_mut().skip(prefix).zip(parameters) {
        slot.get_or_insert_with(|| parameter.name.clone());
    }
    signature.param_names = names.into_boxed_slice();
}

/// Attach each metadata constructor to the class file's `<init>` its JVM
/// signature names. A constructor metadata describes that the class file
/// lacks, as a `.kotlin_builtins` one, is added; a class file's `<init>`
/// metadata doesn't describe, as a synthetic `$default` one, is left as it
/// is.
pub(super) fn enrich_constructors(stub: &mut ClassStub, constructors: Vec<KotlinConstructor>) {
    let is_ctor = |m: &MemberStub| matches!(m.kind, MemberKind::Constructor { .. });
    let has_class_file_ctor = stub.members.iter().any(is_ctor);
    let mut claimed = vec![false; stub.members.len()];
    let inner = usize::from(stub.is_inner);
    for ctor in constructors {
        let arity = ctor.value_parameters.len() + inner;
        let index = find_member(
            &stub.members,
            &claimed,
            ctor.jvm_signature.as_ref(),
            "<init>",
            arity,
            is_ctor,
        )
        .ok()
        .flatten();
        let visibility = crate::class_stub::Visibility::from_kotlin(ctor.visibility);
        let params = &ctor.value_parameters;
        match index {
            Some(i) => {
                claimed[i] = true;
                let member = &mut stub.members[i];
                member.visibility = visibility;
                if member.signature.param_types.len() == arity {
                    fill_parameter_names(&mut member.signature, inner, params);
                }
                member.kotlin_info = Some(KotlinMemberInfo::Constructor(Box::new(ctor)));
            }
            None if !has_class_file_ctor => {
                stub.members.push(MemberStub {
                    name: SmolStr::new("<init>"),
                    kind: MemberKind::Constructor { is_vararg: false },
                    visibility,
                    modality: Modality::Final,
                    kotlin_info: Some(KotlinMemberInfo::Constructor(Box::new(ctor))),
                    ..MemberStub::default()
                });
                claimed.push(true);
            }
            None => {}
        }
    }
}

/// A member typed from a Kotlin function's metadata alone: its parameters
/// are its extension receiver, then its value parameters, each with the
/// nullability its Kotlin type states.
fn metadata_function_member(func: KotlinFunction, is_static: bool) -> MemberStub {
    let params: Vec<&KotlinType> = func
        .receiver
        .iter()
        .chain(func.value_parameters.iter().map(|p| &p.ty))
        .collect();
    MemberStub {
        name: func.name.clone(),
        kind: MemberKind::Method {
            is_static,
            is_default: false,
            is_vararg: func
                .value_parameters
                .last()
                .is_some_and(|p| p.vararg_element_type.is_some()),
        },
        visibility: crate::class_stub::Visibility::from_kotlin(func.visibility),
        modality: stub_modality(func.modality),
        signature: MemberSignature {
            type_params: crate::kotlin_builtins::erased_type_params(&func.type_parameters),
            param_types: params
                .iter()
                .map(|t| crate::kotlin_builtins::erased_type_ref(t))
                .collect(),
            param_names: func
                .receiver
                .iter()
                .map(|_| None)
                .chain(func.value_parameters.iter().map(|p| Some(p.name.clone())))
                .collect(),
            return_type: Some(crate::kotlin_builtins::erased_type_ref(&func.return_type)),
            throws: Vec::new(),
        },
        nullability: type_nullability(&func.return_type),
        param_nullability: params.iter().map(|t| type_nullability(t)).collect(),
        kotlin_info: Some(KotlinMemberInfo::Function(Box::new(func))),
        ..MemberStub::default()
    }
}

/// The members a fragment declaration with no class file — a
/// `.kotlin_builtins` or klib class or package — has: one per function,
/// constructor and property visible to source callers, typed from Kotlin
/// metadata alone. Hidden-deprecated declarations provide no candidates.
pub(crate) fn fragment_members(
    functions: Vec<KotlinFunction>,
    properties: Vec<KotlinProperty>,
    constructors: Vec<KotlinConstructor>,
    is_static: bool,
) -> Vec<MemberStub> {
    let mut members = Vec::new();
    for ctor in constructors
        .into_iter()
        .filter(|ctor| !is_hidden_deprecated(&ctor.annotations))
    {
        members.push(MemberStub {
            name: SmolStr::new("<init>"),
            kind: MemberKind::Constructor {
                is_vararg: ctor
                    .value_parameters
                    .last()
                    .is_some_and(|p| p.vararg_element_type.is_some()),
            },
            visibility: crate::class_stub::Visibility::from_kotlin(ctor.visibility),
            modality: Modality::Final,
            signature: MemberSignature {
                param_types: ctor
                    .value_parameters
                    .iter()
                    .map(|p| crate::kotlin_builtins::erased_type_ref(&p.ty))
                    .collect(),
                ..MemberSignature::default()
            },
            kotlin_info: Some(KotlinMemberInfo::Constructor(Box::new(ctor))),
            ..MemberStub::default()
        });
    }
    for func in functions
        .into_iter()
        .filter(|func| !is_hidden_deprecated(&func.annotations))
    {
        members.push(metadata_function_member(func, is_static));
    }
    for prop in properties
        .into_iter()
        .filter(|prop| !is_hidden_deprecated(&prop.annotations))
    {
        members.push(MemberStub {
            name: prop.name.clone(),
            kind: MemberKind::Property {
                is_static,
                is_var: prop.is_var(),
                is_const: prop.modifiers.contains(KotlinModifiers::CONST),
                is_lateinit: prop.modifiers.contains(KotlinModifiers::LATEINIT),
                getter: None,
                setter: None,
                backing_field: None,
            },
            visibility: crate::class_stub::Visibility::from_kotlin(prop.visibility),
            modality: stub_modality(prop.modality),
            signature: MemberSignature {
                return_type: Some(crate::kotlin_builtins::erased_type_ref(&prop.return_type)),
                ..MemberSignature::default()
            },
            nullability: type_nullability(&prop.return_type),
            kotlin_info: Some(KotlinMemberInfo::Property(Box::new(prop))),
            ..MemberStub::default()
        });
    }
    members
}
