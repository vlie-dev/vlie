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

use super::descriptors::RelocationMap;
#[cfg(test)]
pub(super) use super::descriptors::descriptor_arity;
#[cfg(not(test))]
use super::descriptors::descriptor_arity;
use super::fragment::metadata_function_member;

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

/// The signature of the instance method `func` of a value class whose static
/// `-impl` is `implementation`: the same one without the leading receiver.
fn unboxed_member_signature(
    implementation: &MemberStub,
    func: &KotlinFunction,
) -> Option<JvmMemberSignature> {
    let parameters = implementation.jvm_descriptor.strip_prefix('(')?;
    let element = parameters.trim_start_matches('[');
    let end = if element.starts_with('L') {
        element.find(';')? + 1
    } else {
        1
    };
    let rest = element.get(end..)?;
    Some(JvmMemberSignature {
        name: func.name.clone(),
        desc: smol_str::format_smolstr!("({rest}"),
    })
}

fn is_instance_method(m: &MemberStub) -> bool {
    matches!(
        m.kind,
        MemberKind::Method {
            is_static: false,
            ..
        }
    )
}

fn is_method(m: &MemberStub) -> bool {
    matches!(m.kind, MemberKind::Method { .. })
}

struct AmbiguousArity;

/// The unclaimed structural members that a metadata declaration matches
/// equally. Reconciliation leaves every signature intact.
struct AmbiguousMembers(Vec<usize>);

/// Inputs identifying one Kotlin declaration when matching against structural
/// bytecode members.
struct MemberLookup<'a> {
    signature: Option<&'a JvmMemberSignature>,
    name: &'a str,
    arity: usize,
}

/// Exact JVM `(name, descriptor)` match against unclaimed members.
fn find_member_exact(
    members: &[MemberStub],
    claimed: &[bool],
    signature: Option<&JvmMemberSignature>,
    kind: impl Fn(&MemberStub) -> bool,
) -> Option<usize> {
    let sig = signature?;
    if sig.desc.is_empty() {
        return None;
    }
    (0..members.len())
        .filter(|i| !claimed[*i] && kind(&members[*i]))
        .find(|&i| members[i].name == sig.name && members[i].jvm_descriptor == sig.desc)
}

/// The member that is `func` itself, given the `found` one its metadata
/// signature names. A value class compiles its member `f` to a static `f-impl`
/// taking the receiver first. That method is no member Kotlin names `f`. A
/// member that overrides one, such as `toString`, also has an instance method
/// `f`, which is the function's own; the class file of any other has none, so
/// the function is kept as a member typed from its metadata, which a Kotlin
/// call `result.getOrNull()` finds.
fn own_method(
    members: &[MemberStub],
    claimed: &[bool],
    func: &KotlinFunction,
    found: usize,
) -> Option<usize> {
    if !is_value_class_impl(&members[found], func) {
        return Some(found);
    }
    let own = unboxed_member_signature(&members[found], func)?;
    find_member_exact(members, claimed, Some(&own), is_instance_method)
}

/// Fallback match when an exact `JvmMemberSignature` match did not claim a
/// bytecode member:
/// 1. When an explicit full-arity JVM descriptor missed (as in a relocated JAR
///    whose bytecode descriptors moved packages while `@Metadata`
///    `JvmMethodSignature` descriptors stayed unrelocated), match a unique
///    unclaimed member slot by slot under class-consistent package relocation.
/// 2. When no explicit full-arity descriptor rules out a mismatch, match the
///    sole unclaimed member of the same name and JVM arity.
fn find_member_fallback(
    members: &[MemberStub],
    claimed: &[bool],
    lookup: &MemberLookup<'_>,
    relocations: &mut RelocationMap,
    kind: impl Fn(&MemberStub) -> bool,
) -> Result<Option<usize>, AmbiguousMembers> {
    let open = |i: &usize| !claimed[*i] && kind(&members[*i]);
    let wanted = lookup.signature.map_or(lookup.name, |s| s.name.as_str());
    let explicit_sig = lookup.signature.filter(|s| !s.desc.is_empty());
    let descriptor_rules_out_mismatch =
        explicit_sig.is_some_and(|sig| descriptor_arity(&sig.desc) == Some(lookup.arity));

    if descriptor_rules_out_mismatch && let Some(sig) = explicit_sig {
        let mut matched = Vec::new();
        for i in (0..members.len()).filter(open) {
            if members[i].name != wanted {
                continue;
            }
            let pending = if members[i].jvm_descriptor.is_empty() {
                Vec::new()
            } else if let Some(pending) =
                relocations.match_method(&sig.desc, &members[i].jvm_descriptor)
            {
                pending
            } else {
                continue;
            };
            matched.push((i, pending));
        }
        if matched.len() > 1 {
            return Err(AmbiguousMembers(
                matched.into_iter().map(|(i, _)| i).collect(),
            ));
        }
        return Ok(matched.pop().map(|(i, pending)| {
            relocations.commit(pending);
            i
        }));
    }

    let mut by_arity: Vec<_> = (0..members.len())
        .filter(open)
        .filter(|&i| {
            members[i].name == wanted
                && descriptor_arity(&members[i].jvm_descriptor)
                    .unwrap_or(members[i].signature.param_types.len())
                    == lookup.arity
        })
        .collect();
    // Members of one name and arity can't be told apart without a descriptor.
    if by_arity.len() > 1 {
        Err(AmbiguousMembers(by_arity))
    } else {
        Ok(by_arity.pop())
    }
}

/// Convenience wrapper for single-declaration lookups (property accessors)
/// running exact matching first and falling back cleanly.
fn find_member(
    members: &[MemberStub],
    claimed: &[bool],
    lookup: &MemberLookup<'_>,
    relocations: &mut RelocationMap,
    kind: impl Fn(&MemberStub) -> bool,
) -> Result<Option<usize>, AmbiguousMembers> {
    if let Some(exact) = find_member_exact(members, claimed, lookup.signature, &kind) {
        relocations.record_exact_method(&members[exact].jvm_descriptor);
        return Ok(Some(exact));
    }
    find_member_fallback(members, claimed, lookup, relocations, kind)
}

/// A JVM method discarded by the structural class-file reader (`ACC_SYNTHETIC`
/// or `ACC_BRIDGE`). Kotlin metadata can describe the declaration even when
/// the JVM method is synthetic, and relocated synthetic property annotation
/// methods (`getX$annotations`) are reconciled back to their bytecode
/// descriptor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DiscardedJvmMethod {
    pub(crate) name: SmolStr,
    pub(crate) jvm_descriptor: SmolStr,
    pub(crate) deprecated: bool,
    pub(crate) annotations: Vec<KotlinAnnotation>,
}

/// The deprecated synthetic JVM method corresponding to `func`, by its exact
/// descriptor when metadata states one, so a relocated sibling never hides a
/// visible overload of an ordinary JAR.
fn discarded_deprecated<'a>(
    func: &KotlinFunction,
    discarded: &'a [DiscardedJvmMethod],
) -> Result<Option<&'a DiscardedJvmMethod>, AmbiguousArity> {
    if let Some(sig) = func.jvm_signature.as_ref()
        && !sig.desc.is_empty()
    {
        return Ok(discarded
            .iter()
            .find(|d| d.deprecated && d.name == sig.name && d.jvm_descriptor == sig.desc));
    }
    let arity = function_arity(func);
    let mut matching = discarded.iter().filter(|d| {
        d.deprecated && d.name == func.name && descriptor_arity(&d.jvm_descriptor) == Some(arity)
    });
    let first = matching.next();
    if matching.next().is_some() {
        Err(AmbiguousArity)
    } else {
        Ok(first)
    }
}

/// The deprecated synthetic JVM method a relocated JAR moved `func`'s
/// descriptor to, for a function that matched no method exactly.
fn discarded_deprecated_relocated<'a>(
    func: &KotlinFunction,
    discarded: &'a [DiscardedJvmMethod],
    relocations: &mut RelocationMap,
) -> Result<Option<&'a DiscardedJvmMethod>, AmbiguousArity> {
    let Some(sig) = func.jvm_signature.as_ref().filter(|s| !s.desc.is_empty()) else {
        return Ok(None);
    };
    let mut matched: Option<(&DiscardedJvmMethod, Vec<(SmolStr, SmolStr)>)> = None;
    for method in discarded
        .iter()
        .filter(|d| d.deprecated && d.name == sig.name)
    {
        if let Some(pending) = relocations.match_method(&sig.desc, &method.jvm_descriptor) {
            if matched.is_some() {
                return Err(AmbiguousArity);
            }
            matched = Some((method, pending));
        }
    }
    Ok(matched.map(|(method, pending)| {
        relocations.commit(pending);
        method
    }))
}

/// Keep `func`, whose JVM method `method` the class-file reader discarded, as
/// a Kotlin-only member when its annotation facts are known, so the reader
/// can apply the API-version availability rule. A bare JVM Deprecated
/// attribute cannot establish the Kotlin declaration's deprecation level or
/// availability, so such a function is left out.
fn retain_discarded(
    stub: &mut ClassStub,
    claimed: &mut Vec<bool>,
    func: &KotlinFunction,
    method: &DiscardedJvmMethod,
    package: bool,
) {
    let mut function = func.clone();
    for annotation in &method.annotations {
        if !function
            .annotations
            .iter()
            .any(|a| a.class == annotation.class)
        {
            function.annotations.push(annotation.clone());
        }
    }
    if !function
        .annotations
        .iter()
        .any(|a| a.class == "kotlin.Deprecated")
    {
        return;
    }
    sync_jvm_signature(
        &mut function.jvm_signature,
        &method.name,
        &method.jvm_descriptor,
    );
    let mut member = metadata_function_member(function, package);
    member.kotlin_only = true;
    stub.members.push(member);
    claimed.push(true);
}

/// Whether `annotations` carry `@kotlin.Deprecated(..., level = HIDDEN)`.
/// Such declarations remain in metadata for binary compatibility. A metadata
/// fragment omits them; a class file's own metadata keeps them as Kotlin-only
/// members, whose availability the reader's API version determines. On the
/// JVM, hidden functions are synthetic.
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

/// Overwrite an existing `JvmMemberSignature` with the reconciled bytecode
/// member's actual name and descriptor so downstream consumers (binary
/// annotation lookup, symbol identity, and documentation) need no relocation
/// handling of their own.
fn sync_jvm_signature(
    signature: &mut Option<JvmMemberSignature>,
    member_name: &SmolStr,
    member_desc: &SmolStr,
) {
    if !member_desc.is_empty()
        && let Some(sig) = signature.as_mut()
    {
        sig.name = member_name.clone();
        sig.desc = member_desc.clone();
    }
}

#[cfg(test)]
pub(super) fn enrich_members(
    stub: &mut ClassStub,
    functions: &[KotlinFunction],
    props: &[KotlinProperty],
    package: bool,
    discarded: &[DiscardedJvmMethod],
) {
    let mut relocations = RelocationMap::default();
    enrich_members_with_relocations(stub, functions, props, package, discarded, &mut relocations);
}

pub(super) fn enrich_members_with_relocations(
    stub: &mut ClassStub,
    functions: &[KotlinFunction],
    props: &[KotlinProperty],
    package: bool,
    discarded: &[DiscardedJvmMethod],
    relocations: &mut RelocationMap,
) {
    let mut claimed = vec![false; stub.members.len()];
    let mut ambiguous = Vec::new();

    // ── Functions ─────────────────────────────────────────────────────────
    // Metadata is authoritative for Kotlin-level visibility and modality:
    // an `inline` function is emitted `private` on the JVM even when it is
    // public in Kotlin (`kotlin.Result.Companion.success`).
    //
    // Pass 1 sets the functions of discarded methods apart and claims all
    // exact `JvmMethodSignature` matches before Pass 2 runs relocated
    // hidden checks and fallback matching, so an ordinary JAR's visible
    // overload is never dropped or stolen by a sibling.
    let mut skipped: Vec<bool> = Vec::with_capacity(functions.len());
    let mut exact_matches: Vec<Option<usize>> = Vec::with_capacity(functions.len());
    for func in functions {
        // A deprecated synthetic method must never claim a real sibling.
        let hidden = match discarded_deprecated(func, discarded) {
            Err(AmbiguousArity) => true,
            Ok(Some(method)) => {
                retain_discarded(stub, &mut claimed, func, method, package);
                true
            }
            Ok(None) => false,
        };
        let exact = if hidden {
            None
        } else {
            find_member_exact(
                &stub.members,
                &claimed,
                func.jvm_signature.as_ref(),
                is_method,
            )
            .and_then(|i| own_method(&stub.members, &claimed, func, i))
        };
        if let Some(i) = exact {
            claimed[i] = true;
            relocations.record_exact_method(&stub.members[i].jvm_descriptor);
        }
        skipped.push(hidden);
        exact_matches.push(exact);
    }

    for (idx, func) in functions.iter().enumerate() {
        if skipped[idx] {
            continue;
        }
        let index = match exact_matches[idx] {
            Some(i) => Ok(Some(i)),
            None => {
                match discarded_deprecated_relocated(func, discarded, relocations) {
                    Err(AmbiguousArity) => continue,
                    Ok(Some(method)) => {
                        retain_discarded(stub, &mut claimed, func, method, package);
                        continue;
                    }
                    Ok(None) => {}
                }
                if is_hidden_deprecated(&func.annotations) {
                    // A hidden function cannot claim a different structural
                    // method through a relocated or arity-only match.
                    Ok(None)
                } else {
                    let lookup = MemberLookup {
                        signature: func.jvm_signature.as_ref(),
                        name: &func.name,
                        arity: function_arity(func),
                    };
                    find_member_fallback(&stub.members, &claimed, &lookup, relocations, is_method)
                        .map(|found| {
                            found.and_then(|i| own_method(&stub.members, &claimed, func, i))
                        })
                }
            }
        };
        match index {
            Err(AmbiguousMembers(indices)) => ambiguous.extend(indices),
            Ok(Some(i)) => {
                claimed[i] = true;
                let member = &mut stub.members[i];
                let mut func_owned = func.clone();
                sync_jvm_signature(
                    &mut func_owned.jvm_signature,
                    &member.name,
                    &member.jvm_descriptor,
                );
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
                member.kotlin_info = Some(KotlinMemberInfo::Function(Box::new(func_owned)));
            }
            // A function with no class-file method of its own, such as an
            // `@InlineOnly` one some compilers leave out: kept, typed from
            // its metadata, so Kotlin callers still find it.
            Ok(None) => {
                let mut member = metadata_function_member(func.clone(), package);
                member.kotlin_only = true;
                stub.members.push(member);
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
        add_property(stub, &mut claimed, prop, package, discarded, relocations);
    }

    // A later declaration may claim a member of an earlier ambiguous match.
    // Only the structural methods left unclaimed need the recovery view.
    ambiguous.retain(|&i| !claimed[i] && stub.members[i].kotlin_info.is_none());
    ambiguous.sort_unstable();
    ambiguous.dedup();
    stub.ambiguous_kotlin_function_members = ambiguous
        .into_iter()
        .filter_map(|i| u32::try_from(i).ok())
        .collect();
}

/// Resolve a property's synthetic annotation-holder method (`getX$annotations`)
/// against discarded `ACC_SYNTHETIC` methods (or structural members), updating
/// its descriptor when a relocated JAR moved parameter types.
fn sync_synthetic_annotation_method(
    sig: &mut JvmMemberSignature,
    members: &[MemberStub],
    discarded: &[DiscardedJvmMethod],
    relocations: &mut RelocationMap,
) {
    if sig.desc.is_empty() {
        return;
    }
    let exact = discarded
        .iter()
        .any(|d| d.name == sig.name && d.jvm_descriptor == sig.desc)
        || members
            .iter()
            .any(|m| is_method(m) && m.name == sig.name && m.jvm_descriptor == sig.desc);
    if exact {
        relocations.record_exact_method(&sig.desc);
        return;
    }
    let candidates = discarded
        .iter()
        .map(|d| (&d.name, &d.jvm_descriptor))
        .chain(
            members
                .iter()
                .filter(|m| is_method(m) && !m.jvm_descriptor.is_empty())
                .map(|m| (&m.name, &m.jvm_descriptor)),
        );
    let mut matched: Option<(SmolStr, Vec<(SmolStr, SmolStr)>)> = None;
    for (name, desc) in candidates {
        if name != &sig.name {
            continue;
        }
        if let Some(pending) = relocations.match_method(&sig.desc, desc) {
            if matched.is_some() {
                return;
            }
            matched = Some((desc.clone(), pending));
        }
    }
    if let Some((desc, pending)) = matched {
        relocations.commit(pending);
        sig.desc = desc;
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
    discarded: &[DiscardedJvmMethod],
    relocations: &mut RelocationMap,
) {
    let mut prop = prop.clone();
    let (default_getter, default_setter) = jvm_accessor_names(&prop.name);
    let receiver = usize::from(prop.receiver.is_some())
        + prop.context_receivers.len()
        + prop.context_parameters.len();
    let getter = prop.getter.as_ref().and_then(|_| {
        let lookup = MemberLookup {
            signature: prop.jvm.getter.as_ref(),
            name: &default_getter,
            arity: receiver,
        };
        find_member(&stub.members, claimed, &lookup, relocations, is_method)
            .ok()
            .flatten()
    });
    let setter = prop.setter.as_ref().and_then(|_| {
        let lookup = MemberLookup {
            signature: prop.jvm.setter.as_ref(),
            name: &default_setter,
            arity: receiver + 1,
        };
        find_member(&stub.members, claimed, &lookup, relocations, is_method)
            .ok()
            .flatten()
    });
    let field_name = prop
        .jvm
        .field
        .as_ref()
        .map_or(prop.name.as_str(), |f| f.name.as_str());
    let exact_field = (0..stub.members.len()).find(|&i| {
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
    let backing_field = if let Some(i) = exact_field {
        relocations.record_exact_field(&stub.members[i].jvm_descriptor);
        Some(i)
    } else if let Some(field_sig) = prop.jvm.field.as_ref().filter(|f| !f.desc.is_empty()) {
        let mut matched: Option<(usize, Vec<(SmolStr, SmolStr)>)> = None;
        let mut ambiguous = false;
        for i in 0..stub.members.len() {
            let m = &stub.members[i];
            if claimed[i] || !matches!(m.kind, MemberKind::Field { .. }) || m.name != field_name {
                continue;
            }
            if let Some(pending) = relocations.match_field(&field_sig.desc, &m.jvm_descriptor) {
                if matched.is_some() {
                    ambiguous = true;
                    break;
                }
                matched = Some((i, pending));
            }
        }
        if ambiguous {
            None
        } else {
            matched.map(|(i, pending)| {
                relocations.commit(pending);
                i
            })
        }
    } else {
        None
    };

    if let Some(i) = getter {
        sync_jvm_signature(
            &mut prop.jvm.getter,
            &stub.members[i].name,
            &stub.members[i].jvm_descriptor,
        );
    }
    if let Some(i) = setter {
        sync_jvm_signature(
            &mut prop.jvm.setter,
            &stub.members[i].name,
            &stub.members[i].jvm_descriptor,
        );
    }
    if let Some(i) = backing_field {
        sync_jvm_signature(
            &mut prop.jvm.field,
            &stub.members[i].name,
            &stub.members[i].jvm_descriptor,
        );
    }
    if let Some(syn_sig) = prop.jvm.synthetic_method.as_mut() {
        sync_synthetic_annotation_method(syn_sig, &stub.members, discarded, relocations);
    }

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
        kotlin_info: Some(KotlinMemberInfo::Property(Box::new(prop))),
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

#[cfg(test)]
pub(super) fn enrich_constructors(stub: &mut ClassStub, constructors: Vec<KotlinConstructor>) {
    let mut relocations = RelocationMap::default();
    enrich_constructors_with_relocations(stub, constructors, &mut relocations);
}

/// Attach each metadata constructor to the class file's `<init>` its JVM
/// signature names. A constructor metadata describes that the class file
/// lacks, as a `.kotlin_builtins` one, is added; a class file's `<init>`
/// metadata doesn't describe, as a synthetic `$default` one, is left as it
/// is.
pub(super) fn enrich_constructors_with_relocations(
    stub: &mut ClassStub,
    constructors: Vec<KotlinConstructor>,
    relocations: &mut RelocationMap,
) {
    let is_ctor = |m: &MemberStub| matches!(m.kind, MemberKind::Constructor { .. });
    let has_class_file_ctor = stub.members.iter().any(is_ctor);
    let mut claimed = vec![false; stub.members.len()];
    let inner = usize::from(stub.is_inner);

    // Pass 1: claim exact JVM descriptor matches first.
    let mut exact_matches: Vec<Option<usize>> = Vec::with_capacity(constructors.len());
    for ctor in &constructors {
        let exact = find_member_exact(
            &stub.members,
            &claimed,
            ctor.jvm_signature.as_ref(),
            is_ctor,
        );
        if let Some(i) = exact {
            claimed[i] = true;
            relocations.record_exact_method(&stub.members[i].jvm_descriptor);
        }
        exact_matches.push(exact);
    }

    for (idx, mut ctor) in constructors.into_iter().enumerate() {
        let arity = ctor.value_parameters.len() + inner;
        let index = match exact_matches[idx] {
            Some(i) => Some(i),
            None => {
                let lookup = MemberLookup {
                    signature: ctor.jvm_signature.as_ref(),
                    name: "<init>",
                    arity,
                };
                find_member_fallback(&stub.members, &claimed, &lookup, relocations, is_ctor)
                    .ok()
                    .flatten()
            }
        };
        let visibility = crate::class_stub::Visibility::from_kotlin(ctor.visibility);
        match index {
            Some(i) => {
                claimed[i] = true;
                let member = &mut stub.members[i];
                sync_jvm_signature(
                    &mut ctor.jvm_signature,
                    &member.name,
                    &member.jvm_descriptor,
                );
                member.visibility = visibility;
                if member.signature.param_types.len() == arity {
                    fill_parameter_names(&mut member.signature, inner, &ctor.value_parameters);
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
