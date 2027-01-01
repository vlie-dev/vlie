// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin `ProtoBuf.PackageFragment` reading, for `.kotlin_builtins`
//! resources and metadata `.klib` fragments.
//!
//! Kotlin's core declarations — `Any`, `Int`, `String`, `List`, `Nothing`,
//! `Array`, the primitive and collection types — are **not** emitted as
//! `.class` files. They live in `.kotlin_builtins` resources inside
//! `kotlin-stdlib.jar` as serialized `ProtoBuf.PackageFragment` messages, the
//! same metadata protobuf `@kotlin.Metadata` carries, wrapped with the
//! fragment's own string and qualified-name tables. A metadata `.klib`'s
//! `default/linkdata/package_*/*.knm` files hold the same messages with the
//! klib extensions, which is how a `commonMain` compilation reads its
//! libraries.
//!
//! Each fragment class becomes a [`ClassStub`] with its kind, visibility,
//! modality, type parameters, supertypes and members typed from Kotlin
//! metadata alone, and the fragment's package declarations a file facade
//! stub. Kotlin's function classes, which no fragment declares, are
//! synthesized ([`synthetic_function_classes`]).
//!
//! ## File format
//!
//! ```text
//! .kotlin_builtins: [int32 BE: n] [int32 BE * n: BinaryVersion] [PackageFragment]
//! .knm:             [PackageFragment]
//! ```

use std::cell::RefCell;

use rustc_hash::FxHashMap;
use smol_str::{SmolStr, format_smolstr};

use vlie_binary_declarations::class_stub::{
    ClassKind, ClassStub, KotlinClassInfo, KotlinClassKind, MemberKind, MemberSignature,
    MemberStub, Modality, TypeArg, TypeParam, TypeRef, Visibility,
};
use vlie_binary_declarations::kotlin_model::{
    KotlinClassifier, KotlinFunction, KotlinMemberInfo, KotlinMemberKind, KotlinModality,
    KotlinModifiers, KotlinPropertyRole, KotlinType, KotlinTypeParameter, KotlinTypeProjection,
    KotlinValueParameter, KotlinVariance, KotlinVisibility,
};
use crate::kotlin_proto::{Ctx, Flavor, NameTable, ProtoError, Reader};

/// One `QualifiedNameTable.QualifiedName`.
#[derive(Clone, Copy, Debug)]
struct QualifiedName {
    parent: i32,
    short_name: u32,
    /// `CLASS = 0`, `PACKAGE = 1` (the default), `LOCAL = 2`.
    kind: u64,
}

/// A fragment's `StringTable` and `QualifiedNameTable`.
#[derive(Default)]
struct FragmentNames {
    strings: Vec<SmolStr>,
    qnames: Vec<QualifiedName>,
    // The table belongs to a single fragment decode. NameTable only
    // exposes shared borrows, so cache resolved prefixes locally.
    resolved: RefCell<ResolvedNames>,
}

const MAX_QUALIFIED_NAME_BYTES: usize = 64 << 20;

#[derive(Default)]
struct ResolvedNames {
    names: FxHashMap<u32, Option<ResolvedName>>,
    bytes: usize,
}

#[derive(Clone, Default)]
struct ResolvedName {
    binary: SmolStr,
    raw: Option<SmolStr>,
}

impl FragmentNames {
    /// Reconstruct the `ClassId` of a validated chain. Only names with a
    /// literal dollar need this second spelling. Its length equals the
    /// binary name's, so the caller can charge it before allocating.
    fn raw_id(&self, mut index: u32) -> Option<SmolStr> {
        let mut chain = Vec::new();
        loop {
            let qn = self.qnames.get(index as usize)?;
            chain.push(qn);
            if qn.parent == -1 {
                break;
            }
            index = u32::try_from(qn.parent).ok()?;
        }
        let mut out = String::new();
        let mut prev_class = false;
        for qn in chain.into_iter().rev() {
            let is_class = qn.kind != 1;
            if !out.is_empty() {
                out.push(if prev_class && is_class { '.' } else { '/' });
            }
            out.push_str(self.strings.get(qn.short_name as usize)?);
            prev_class = is_class;
        }
        Some(SmolStr::new(out))
    }

    fn parse_strings(&mut self, msg: &[u8]) -> Result<(), ProtoError> {
        let mut r = Reader::new(msg);
        while !r.at_end() {
            let (field, wire) = r.tag()?;
            match field {
                1 => {
                    let bytes = r.message(field, wire)?;
                    self.strings
                        .push(SmolStr::new(String::from_utf8_lossy(bytes)));
                }
                _ => r.skip(wire)?,
            }
        }
        Ok(())
    }

    fn parse_qualified_names(&mut self, msg: &[u8]) -> Result<(), ProtoError> {
        let mut r = Reader::new(msg);
        while !r.at_end() {
            let (field, wire) = r.tag()?;
            match field {
                1 => {
                    let entry = r.message(field, wire)?;
                    let mut qn = QualifiedName {
                        parent: -1,
                        short_name: u32::MAX,
                        kind: 1,
                    };
                    let mut er = Reader::new(entry);
                    while !er.at_end() {
                        let (f, w) = er.tag()?;
                        match f {
                            1 => qn.parent = er.int32_field(f, w)?,
                            2 => qn.short_name = er.index_field(f, w)?,
                            3 => qn.kind = er.varint_field(f, w)?,
                            _ => er.skip(w)?,
                        }
                    }
                    self.qnames.push(qn);
                }
                _ => r.skip(wire)?,
            }
        }
        Ok(())
    }
}

impl NameTable for FragmentNames {
    fn string(&self, index: u32) -> Option<SmolStr> {
        self.strings.get(index as usize).cloned()
    }

    /// Resolve each prefix once. A pending entry is also the cycle
    /// marker. Invalid chains stay unresolved for every later lookup.
    fn class_name(&self, index: u32) -> Option<SmolStr> {
        let mut resolved = self.resolved.borrow_mut();
        let mut chain = Vec::new();
        let mut next = index;
        let (mut prefix, mut prev_class) = loop {
            let qn = self.qnames.get(usize::try_from(next).ok()?)?;
            if let Some(name) = resolved.names.get(&next) {
                break (name.clone()?, qn.kind != 1);
            }
            resolved.names.insert(next, None);
            chain.push((next, qn));
            if qn.parent == -1 {
                break (ResolvedName::default(), false);
            }
            next = u32::try_from(qn.parent).ok()?;
        };
        for (id, qn) in chain.into_iter().rev() {
            let segment = self.strings.get(qn.short_name as usize)?;
            if segment.is_empty() {
                return None;
            }
            let is_class = qn.kind != 1;
            let separator = if prefix.binary.is_empty() {
                ""
            } else if prev_class && is_class {
                "$"
            } else {
                "."
            };
            let len = prefix
                .binary
                .len()
                .checked_add(separator.len())?
                .checked_add(segment.len())?;
            let needs_raw = prefix.raw.is_some() || (is_class && segment.contains('$'));
            let total = resolved.bytes.checked_add(len)?;
            let total = if needs_raw {
                total.checked_add(len)?
            } else {
                total
            };
            if total > MAX_QUALIFIED_NAME_BYTES {
                return None;
            }
            resolved.bytes = total;
            prefix.binary = if prefix.binary.is_empty() {
                segment.clone()
            } else {
                format_smolstr!("{}{separator}{segment}", prefix.binary)
            };
            if let Some(raw) = &prefix.raw {
                let separator = if prev_class && is_class { '.' } else { '/' };
                prefix.raw = Some(format_smolstr!("{raw}{separator}{segment}"));
            } else if needs_raw {
                prefix.raw = Some(self.raw_id(id)?);
            }
            resolved.names.insert(id, Some(prefix.clone()));
            prev_class = is_class;
        }
        Some(prefix.binary)
    }

    fn raw_class_name(&self, index: u32) -> Option<SmolStr> {
        self.class_name(index)?;
        self.resolved
            .borrow()
            .names
            .get(&index)?
            .as_ref()?
            .raw
            .clone()
    }
}

/// The declarations one package fragment holds.
#[derive(Debug, Default)]
pub struct Fragment {
    /// The fragment's classes.
    pub classes: Vec<ClassStub>,
    /// The fragment's package-level functions and properties, as a file
    /// facade stub, when it declares any.
    pub facade: Option<ClassStub>,
}

/// Decode one `ProtoBuf.PackageFragment`. KLIBs supply a facade name per
/// fragment. Built-ins have one resource per package and name it in field 151.
pub fn parse_fragment(
    bytes: &[u8],
    flavor: Flavor,
    facade_name: Option<&str>,
) -> Result<Fragment, ProtoError> {
    let mut names = FragmentNames::default();
    let mut package = None;
    let mut classes: Vec<&[u8]> = Vec::new();
    let mut r = Reader::new(bytes);
    while !r.at_end() {
        let (field, wire) = r.tag()?;
        match field {
            1 => names.parse_strings(r.message(field, wire)?)?,
            2 => names.parse_qualified_names(r.message(field, wire)?)?,
            3 => package = Some(r.message(field, wire)?),
            4 => classes.push(r.message(field, wire)?),
            _ => r.skip(wire)?,
        }
    }
    let ctx = Ctx::new(&names, flavor);
    let mut fragment = Fragment {
        classes: ctx.declarations(classes, class_stub)?,
        facade: None,
    };
    if let Some(package) = package {
        let decoded = ctx.decode_package(package)?;
        if !decoded.functions.is_empty()
            || !decoded.properties.is_empty()
            || !decoded.type_aliases.is_empty()
        {
            let name = match (facade_name, &decoded.fq_name) {
                (Some(name), _) => SmolStr::new(name),
                (None, Some(package)) => format_smolstr!("{package}.__BuiltinsKt"),
                (None, None) => return Ok(fragment),
            };
            let mut stub = ClassStub::new(name);
            stub.kind = ClassKind::Class;
            stub.modality = Modality::Final;
            stub.nullability_default = vlie_binary_declarations::class_stub::Nullability::NonNull;
            stub.members = crate::kotlin_metadata::fragment_members(
                decoded.functions,
                decoded.properties,
                Vec::new(),
                true,
            );
            stub.kotlin_info = Some(KotlinClassInfo {
                is_file_facade: true,
                module_name: decoded.module_name,
                type_aliases: decoded.type_aliases,
                package_name: decoded.fq_name,
                ..KotlinClassInfo::default()
            });
            fragment.facade = Some(stub);
        }
    }
    Ok(fragment)
}

fn class_stub(ctx: &Ctx<'_, '_>, msg: &[u8]) -> Result<ClassStub, ProtoError> {
    let mut decoded = ctx.decode_class(msg)?;
    let fqn = decoded
        .fq_name
        .take()
        .ok_or(ProtoError::Missing("class name"))?;
    let functions = std::mem::take(&mut decoded.functions);
    let properties = std::mem::take(&mut decoded.properties);
    let constructors = std::mem::take(&mut decoded.constructors);
    let info = crate::kotlin_metadata::class_info_from_decoded(&mut decoded);
    let kind = match info.kind {
        KotlinClassKind::Interface => ClassKind::Interface,
        KotlinClassKind::EnumClass => ClassKind::Enum,
        KotlinClassKind::AnnotationClass => ClassKind::Annotation,
        KotlinClassKind::Object | KotlinClassKind::CompanionObject => ClassKind::Object,
        KotlinClassKind::Class | KotlinClassKind::EnumEntry => ClassKind::Class,
    };
    let mut members = Vec::new();
    // On the JVM, a Kotlin `object` singleton exposes a `public static final`
    // `INSTANCE` field of its own type; Java callers resolve it while Kotlin
    // hides JVM fields on declarations with decoded metadata.
    if info.kind == KotlinClassKind::Object {
        members.push(MemberStub {
            name: SmolStr::new_static("INSTANCE"),
            kind: MemberKind::Field {
                is_static: true,
                is_volatile: false,
            },
            visibility: Visibility::Public,
            modality: Modality::Final,
            signature: MemberSignature {
                return_type: Some(TypeRef::Single(fqn.clone())),
                ..MemberSignature::default()
            },
            ..MemberStub::default()
        });
    }
    // An enum's entries are its constants.
    for entry in &info.enum_entries {
        members.push(MemberStub {
            name: entry.clone(),
            kind: MemberKind::EnumConstant,
            ..MemberStub::default()
        });
    }
    members.extend(crate::kotlin_metadata::fragment_members(
        functions,
        Vec::new(),
        constructors,
        false,
    ));
    for prop in properties {
        add_fragment_property(&mut members, prop);
    }
    if kind == ClassKind::Enum && info.has_enum_entries {
        crate::kotlin_metadata::append_enum_entries(&mut members, &fqn, &info);
    }
    Ok(ClassStub {
        fqn,
        kind,
        visibility: Visibility::from_kotlin(info.visibility),
        modality: crate::kotlin_metadata::stub_modality(info.modality),
        type_params: erased_type_params(&info.type_parameters),
        // The hierarchy walker unions `superclass` and `interfaces`, so the
        // split doesn't affect traversal; a fragment doesn't record it.
        interfaces: info.supertypes.iter().map(erased_type_ref).collect(),
        is_inner: info.is_inner,
        permitted_subclasses: info
            .sealed_subclasses
            .iter()
            .map(|s| TypeRef::simple(s.clone()))
            .collect(),
        members,
        // A Kotlin declaration's types are non-null unless written `T?`.
        nullability_default: vlie_binary_declarations::class_stub::Nullability::NonNull,
        kotlin_info: Some(info),
        ..ClassStub::default()
    })
}

/// Add a fragment property and the JVM getter (and setter, for a `var`) a
/// Java caller names, the property linking them and each naming it back.
fn add_fragment_property(members: &mut Vec<MemberStub>, prop: vlie_binary_declarations::kotlin_model::KotlinProperty) {
    if crate::kotlin_metadata::is_hidden_deprecated(&prop.annotations) {
        return;
    }
    let (getter, setter) = crate::kotlin_metadata::jvm_accessor_names(&prop.name);
    let ty = erased_type_ref(&prop.return_type);
    let visibility = Visibility::from_kotlin(prop.visibility);
    let modality = crate::kotlin_metadata::stub_modality(prop.modality);
    let part = |role| {
        Some(KotlinMemberInfo::PropertyPart {
            property: prop.name.clone(),
            role,
        })
    };
    members.push(MemberStub {
        name: getter.clone(),
        visibility,
        modality,
        signature: MemberSignature {
            return_type: Some(ty.clone()),
            ..MemberSignature::default()
        },
        kotlin_info: part(KotlinPropertyRole::Getter),
        ..MemberStub::default()
    });
    let has_setter = prop.is_var();
    if has_setter {
        members.push(MemberStub {
            name: setter.clone(),
            visibility,
            modality,
            signature: MemberSignature {
                param_types: vec![ty.clone()],
                return_type: Some(TypeRef::simple("void")),
                ..MemberSignature::default()
            },
            kotlin_info: part(KotlinPropertyRole::Setter),
            ..MemberStub::default()
        });
    }
    members.push(MemberStub {
        name: prop.name.clone(),
        kind: MemberKind::Property {
            is_static: false,
            is_var: prop.is_var(),
            is_const: prop.modifiers.contains(KotlinModifiers::CONST),
            is_lateinit: prop.modifiers.contains(KotlinModifiers::LATEINIT),
            getter: Some(getter),
            setter: has_setter.then_some(setter),
            backing_field: None,
        },
        visibility,
        modality,
        signature: MemberSignature {
            return_type: Some(ty),
            ..MemberSignature::default()
        },
        nullability: crate::kotlin_metadata::type_nullability(&prop.return_type),
        kotlin_info: Some(KotlinMemberInfo::Property(Box::new(prop))),
        ..MemberStub::default()
    });
}

/// A Kotlin type as a JVM-shaped stub [`TypeRef`]: classes keep their
/// Kotlin names and arguments, `out T` reads as `? extends T`, `in T` as
/// `? super T`, `*` as `?`, and a type parameter as its type variable.
pub fn erased_type_ref(ty: &KotlinType) -> TypeRef {
    match &ty.classifier {
        KotlinClassifier::TypeParameter { name, .. } => TypeRef::TypeVariable(name.clone()),
        KotlinClassifier::Unresolved => TypeRef::simple("kotlin.Any"),
        KotlinClassifier::Class(name) | KotlinClassifier::TypeAlias(name) => {
            let args = ty.arguments.iter().map(erased_type_argument).collect();
            let outer = ty
                .outer
                .as_deref()
                .map(erased_type_ref)
                .filter(|outer| matches!(outer, TypeRef::Generic { .. }));
            TypeRef::inner(name.clone(), args, outer)
        }
    }
}

/// A Kotlin type projection as its JVM-shaped stub argument.
pub fn erased_type_argument(argument: &KotlinTypeProjection) -> TypeArg {
    match argument {
        KotlinTypeProjection::Star => TypeArg::Wildcard { bound: None },
        KotlinTypeProjection::Type { variance, ty } => match variance {
            KotlinVariance::Invariant => TypeArg::Type(erased_type_ref(ty)),
            KotlinVariance::Out => TypeArg::Wildcard {
                bound: Some(erased_type_ref(ty)),
            },
            KotlinVariance::In => TypeArg::SuperWildcard {
                bound: erased_type_ref(ty),
            },
        },
    }
}

/// Kotlin type parameters as stub [`TypeParam`]s, an unbounded one with no
/// bound.
pub(crate) fn erased_type_params(params: &[KotlinTypeParameter]) -> Vec<TypeParam> {
    params
        .iter()
        .map(|p| TypeParam {
            name: p.name.clone(),
            bounds: p.upper_bounds.iter().map(erased_type_ref).collect(),
        })
        .collect()
}

/// Strip a `.kotlin_builtins` resource's `BinaryVersion` header.
fn strip_version_header(bytes: &[u8]) -> Option<&[u8]> {
    let count = u32::from_be_bytes(bytes.get(0..4)?.try_into().ok()?) as usize;
    let start = 4usize.checked_add(count.checked_mul(4)?)?;
    bytes.get(start..)
}

/// Parse classes and the package facade of a `.kotlin_builtins` resource
/// into owned stubs. Returns an empty vec on malformed input — a corrupt
/// builtins file degrades to "core types unresolved", never a panic.
pub fn parse_builtins_classes(bytes: &[u8]) -> Vec<ClassStub> {
    let Some(fragment) = strip_version_header(bytes) else {
        return Vec::new();
    };
    parse_fragment(fragment, Flavor::Builtins, None)
        .map(|mut f| {
            f.classes.extend(f.facade);
            f.classes
        })
        .unwrap_or_default()
}

/// The highest arity of the function classes Vlie synthesizes, which covers
/// the 23-and-up arities the JVM has no `FunctionN` interface for.
pub(crate) const MAX_SYNTHETIC_FUNCTION_ARITY: usize = 32;

/// A family of Kotlin's function classes, one class for each arity.
struct FunctionFamily {
    package: &'static str,
    /// The class's name without its arity.
    name: &'static str,
    suspend: bool,
    /// The supertype `Name<R>` every arity has.
    base: &'static str,
    /// The family whose class of the same arity and arguments each class
    /// extends as well, which declares `invoke`.
    extends: Option<&'static str>,
}

const FUNCTION_FAMILIES: [FunctionFamily; 4] = [
    FunctionFamily {
        package: "kotlin",
        name: "Function",
        suspend: false,
        base: "kotlin.Function",
        extends: None,
    },
    FunctionFamily {
        package: "kotlin.coroutines",
        name: "SuspendFunction",
        suspend: true,
        base: "kotlin.Function",
        extends: None,
    },
    FunctionFamily {
        package: "kotlin.reflect",
        name: "KFunction",
        suspend: false,
        base: "kotlin.reflect.KFunction",
        extends: Some("kotlin.Function"),
    },
    FunctionFamily {
        package: "kotlin.reflect",
        name: "KSuspendFunction",
        suspend: true,
        base: "kotlin.reflect.KFunction",
        extends: Some("kotlin.coroutines.SuspendFunction"),
    },
];

/// Kotlin's function classes, which kotlinc synthesizes rather than reads:
/// `kotlin.FunctionN<P1, …, PN, R>` and `kotlin.coroutines.SuspendFunctionN`,
/// each an interface extending `kotlin.Function<R>` with one
/// `operator fun invoke`, and the types of callable references,
/// `kotlin.reflect.KFunctionN` and `kotlin.reflect.KSuspendFunctionN`, each
/// extending `kotlin.reflect.KFunction<R>` and the function class of its
/// arity.
pub fn synthetic_function_classes() -> Vec<ClassStub> {
    (0..=MAX_SYNTHETIC_FUNCTION_ARITY)
        .flat_map(|arity| FUNCTION_FAMILIES.map(|family| function_class(&family, arity)))
        .collect()
}

fn function_class(family: &FunctionFamily, arity: usize) -> ClassStub {
    let fqn = format_smolstr!("{}.{}{arity}", family.package, family.name);
    let mut type_parameters: Vec<KotlinTypeParameter> = (1..=arity)
        .map(|i| KotlinTypeParameter {
            id: i as u32 - 1,
            name: format_smolstr!("P{i}"),
            variance: KotlinVariance::In,
            reified: false,
            upper_bounds: Vec::new(),
            annotations: Vec::new(),
        })
        .collect();
    type_parameters.push(KotlinTypeParameter {
        id: arity as u32,
        name: SmolStr::new("R"),
        variance: KotlinVariance::Out,
        reified: false,
        upper_bounds: Vec::new(),
        annotations: Vec::new(),
    });
    let param_type = |p: &KotlinTypeParameter| KotlinType {
        classifier: KotlinClassifier::TypeParameter {
            id: p.id,
            name: p.name.clone(),
        },
        ..KotlinType::class("")
    };
    let supertype = |class: &str, arguments: &[KotlinTypeParameter]| KotlinType {
        arguments: arguments
            .iter()
            .map(|p| KotlinTypeProjection::Type {
                variance: KotlinVariance::Invariant,
                ty: param_type(p),
            })
            .collect(),
        ..KotlinType::class(class)
    };
    let mut supertypes = vec![supertype(family.base, &type_parameters[arity..])];
    supertypes.extend(
        family
            .extends
            .map(|name| supertype(&format!("{name}{arity}"), &type_parameters)),
    );
    let invoke = || KotlinFunction {
        name: SmolStr::new("invoke"),
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Abstract,
        member_kind: KotlinMemberKind::Declaration,
        modifiers: KotlinModifiers::OPERATOR.with(KotlinModifiers::SUSPEND, family.suspend),
        type_parameters: Vec::new(),
        receiver: None,
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        value_parameters: type_parameters[..arity]
            .iter()
            .map(|p| KotlinValueParameter {
                name: format_smolstr!("p{}", p.id + 1),
                ty: param_type(p),
                vararg_element_type: None,
                declares_default: false,
                crossinline: false,
                noinline: false,
                annotations: Vec::new(),
            })
            .collect(),
        return_type: param_type(&type_parameters[arity]),
        contract: None,
        jvm_signature: None,
        annotations: Vec::new(),
        hidden_api_since: None,
    };
    ClassStub {
        fqn,
        kind: ClassKind::Interface,
        visibility: Visibility::Public,
        modality: Modality::Abstract,
        type_params: erased_type_params(&type_parameters),
        interfaces: supertypes.iter().map(erased_type_ref).collect(),
        members: crate::kotlin_metadata::fragment_members(
            match family.extends {
                Some(_) => Vec::new(),
                None => vec![invoke()],
            },
            Vec::new(),
            Vec::new(),
            false,
        ),
        nullability_default: vlie_binary_declarations::class_stub::Nullability::NonNull,
        kotlin_info: Some(KotlinClassInfo {
            kind: KotlinClassKind::Interface,
            visibility: KotlinVisibility::Public,
            modality: KotlinModality::Abstract,
            type_parameters,
            supertypes,
            ..KotlinClassInfo::default()
        }),
        ..ClassStub::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn stdlib_resource(name: &str) -> Option<Vec<u8>> {
        let Some(jar_path) = vlie_binary_archives::detect_kotlin_stdlib() else {
            vlie_fixtures::testing::lacks("the Kotlin standard library jar", false);
            return None;
        };
        let file = std::fs::File::open(&jar_path).expect("open stdlib jar");
        let mut archive = zip::ZipArchive::new(file).expect("read stdlib jar");
        let mut entry = archive.by_name(name).expect("resource present");
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        Some(bytes)
    }

    fn class<'a>(classes: &'a [ClassStub], fqn: &str) -> &'a ClassStub {
        classes
            .iter()
            .find(|c| c.fqn == fqn)
            .unwrap_or_else(|| panic!("{fqn} must be declared"))
    }

    fn member<'a>(class: &'a ClassStub, name: &str) -> &'a MemberStub {
        class
            .members
            .iter()
            .find(|m| m.name == name)
            .unwrap_or_else(|| panic!("{}.{name} must be decoded", class.fqn))
    }

    #[test]
    fn package_functions_survive_without_a_jvm_facade() {
        // A fragment with no classes and one function p.f(): p.C.
        let bytes = [
            0, 0, 0, 1, 0, 0, 0, 1, // BinaryVersion
            10, 9, 10, 1, b'p', 10, 1, b'C', 10, 1, b'f', // strings
            18, 12, 10, 2, 16, 0, 10, 6, 8, 0, 16, 1, 24, 0, // p, p.C
            26, 11, 0xb8, 9, 0, 26, 6, 16, 2, 26, 2, 48, 1, // package and function
        ];
        let stubs = parse_builtins_classes(&bytes);
        let [facade] = stubs.as_slice() else {
            panic!("expected one package facade, got {stubs:?}");
        };
        assert!(facade.fqn.starts_with("p."));
        assert!(facade.kotlin_info.as_ref().unwrap().is_file_facade);
        let info = member(facade, "f").kotlin_info.as_ref().unwrap();
        assert_eq!(
            info.function().unwrap().return_type.class_name(),
            Some("p.C")
        );
    }

    #[test]
    fn enum_entries_follow_fragment_metadata_flag() {
        let names = FragmentNames {
            strings: vec!["p".into(), "Color".into()],
            qnames: vec![
                QualifiedName {
                    parent: -1,
                    short_name: 0,
                    kind: 1,
                },
                QualifiedName {
                    parent: 0,
                    short_name: 1,
                    kind: 0,
                },
            ],
            ..FragmentNames::default()
        };
        let ctx = Ctx::new(&names, Flavor::Builtins);
        // Class flags: public enum, with or without hasEnumEntries (bit 15).
        let with_entries = class_stub(&ctx, &[8, 0x86, 0x81, 0x02, 24, 1]).unwrap();
        let without_entries = class_stub(&ctx, &[8, 0x86, 0x01, 24, 1]).unwrap();
        let entries = member(&with_entries, "entries");
        assert!(matches!(
            entries.kind,
            MemberKind::Property {
                is_static: true,
                is_var: false,
                ..
            }
        ));
        let property = entries.kotlin_info.as_ref().unwrap().property().unwrap();
        assert_eq!(
            property.return_type.class_name(),
            Some("kotlin.enums.EnumEntries")
        );
        assert_eq!(
            property.return_type.arguments,
            [KotlinTypeProjection::Type {
                variance: KotlinVariance::Invariant,
                ty: KotlinType::class("p.Color"),
            }]
        );
        assert!(!without_entries.members.iter().any(|m| m.name == "entries"));
    }

    #[test]
    fn empty_and_truncated_inputs_are_safe() {
        assert!(parse_builtins_classes(&[]).is_empty());
        assert!(parse_builtins_classes(&[0, 0, 0, 9]).is_empty());
        assert!(parse_builtins_classes(&[0, 0, 0, 0, 0x22, 0x7f, 0x01]).is_empty());
    }

    #[test]
    fn metadata_shared_qualified_names_resolve_once() {
        let mut names = FragmentNames::default();
        names.strings.push("a".repeat(256).into());
        names.qnames.push(QualifiedName {
            parent: -1,
            short_name: 0,
            kind: 1,
        });
        names.qnames.push(QualifiedName {
            parent: 0,
            short_name: 0,
            kind: 0,
        });
        let first = names.class_name(1).unwrap();
        let second = names.class_name(1).unwrap();
        assert_eq!(first.as_ptr(), second.as_ptr());
        let mut cache = names.resolved.borrow_mut();
        assert_eq!(cache.bytes, 256 + 513);
        cache.bytes = MAX_QUALIFIED_NAME_BYTES;
        drop(cache);
        names.qnames.push(QualifiedName {
            parent: 1,
            short_name: 0,
            kind: 0,
        });
        assert_eq!(names.class_name(2), None);
        assert_eq!(names.class_name(1), Some(first));
    }

    #[test]
    fn metadata_qualified_names_require_valid_parent_indices() {
        let mut names = FragmentNames::default();
        names.strings.push("a".into());
        names.qnames.push(QualifiedName {
            parent: -2,
            short_name: 0,
            kind: 0,
        });
        assert_eq!(names.class_name(0), None);
    }

    /// A qualified-name chain that loops back on itself names nothing.
    #[test]
    fn a_cyclic_qualified_name_chain_fails() {
        let names = FragmentNames {
            strings: vec!["a".into()],
            qnames: vec![QualifiedName {
                parent: 0,
                short_name: 0,
                kind: 0,
            }],
            ..FragmentNames::default()
        };
        assert_eq!(names.class_name(0), None);
    }

    /// Nested classes join their outer class with `$`, packages with `.`.
    #[test]
    fn qualified_names_keep_package_and_nesting_apart() {
        let names = FragmentNames {
            strings: vec![
                "kotlin".into(),
                "collections".into(),
                "Map".into(),
                "Entry".into(),
            ],
            qnames: vec![
                QualifiedName {
                    parent: -1,
                    short_name: 0,
                    kind: 1,
                },
                QualifiedName {
                    parent: 0,
                    short_name: 1,
                    kind: 1,
                },
                QualifiedName {
                    parent: 1,
                    short_name: 2,
                    kind: 0,
                },
                QualifiedName {
                    parent: 2,
                    short_name: 3,
                    kind: 0,
                },
            ],
            ..FragmentNames::default()
        };
        assert_eq!(
            names.class_name(3).as_deref(),
            Some("kotlin.collections.Map$Entry")
        );
    }

    /// Every core Kotlin type is extracted from the real stdlib's
    /// `.kotlin_builtins` resources: the soundness guarantee for `K06001`.
    #[test]
    fn all_core_builtins_are_extracted() {
        let Some(jar) = vlie_binary_archives::detect_kotlin_stdlib() else {
            vlie_fixtures::testing::lacks("the Kotlin standard library jar", false);
            return;
        };
        let file = std::fs::File::open(&jar).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let resources: Vec<String> = (0..archive.len())
            .map(|i| archive.by_index(i).unwrap().name().unwrap().into_owned())
            .filter(|n| n.ends_with(".kotlin_builtins"))
            .collect();
        let mut all = Vec::new();
        for name in resources {
            let mut bytes = Vec::new();
            archive
                .by_name(&name)
                .unwrap()
                .read_to_end(&mut bytes)
                .unwrap();
            all.extend(
                parse_builtins_classes(&bytes)
                    .into_iter()
                    .map(|stub| stub.fqn),
            );
        }
        for core in [
            "kotlin.Any",
            "kotlin.Int",
            "kotlin.String",
            "kotlin.Boolean",
            "kotlin.Unit",
            "kotlin.Nothing",
            "kotlin.Array",
            "kotlin.Number",
            "kotlin.Comparable",
            "kotlin.CharSequence",
            "kotlin.Enum",
            "kotlin.Throwable",
            "kotlin.Annotation",
            "kotlin.collections.List",
            "kotlin.collections.Map",
            "kotlin.collections.Map$Entry",
            "kotlin.collections.MutableList",
            "kotlin.ranges.IntRange",
        ] {
            assert!(
                all.iter().any(|n| n == core),
                "core builtin {core} missing: {all:?}"
            );
        }
    }

    /// `String <: Comparable<String>, CharSequence`, `Int <: Number`,
    /// `Comparable` an interface and `Enum` abstract.
    #[test]
    fn core_supertypes_and_kinds() {
        let Some(bytes) = stdlib_resource("kotlin/kotlin.kotlin_builtins") else {
            return;
        };
        let classes = parse_builtins_classes(&bytes);
        let supers = |fqn: &str| -> Vec<String> {
            class(&classes, fqn)
                .interfaces
                .iter()
                .map(|t| match t {
                    TypeRef::Generic { base, .. } => base.to_string(),
                    other => other.display_name(),
                })
                .collect()
        };
        assert!(
            supers("kotlin.String")
                .iter()
                .any(|s| s == "kotlin.Comparable")
        );
        assert!(
            supers("kotlin.String")
                .iter()
                .any(|s| s == "kotlin.CharSequence")
        );
        assert!(supers("kotlin.Int").iter().any(|s| s == "kotlin.Number"));
        assert_eq!(
            class(&classes, "kotlin.Comparable").kind,
            ClassKind::Interface
        );
        assert_eq!(class(&classes, "kotlin.Enum").modality, Modality::Abstract);
        assert_eq!(class(&classes, "kotlin.String").modality, Modality::Final);
        // `Comparable<in T>`.
        let comparable = class(&classes, "kotlin.Comparable")
            .kotlin_info
            .as_ref()
            .unwrap();
        assert_eq!(comparable.type_parameters[0].variance, KotlinVariance::In);
    }

    /// `String.length` is a real property member, so
    /// `member_is_kotlin_property` holds for it (REQ-9890).
    #[test]
    fn string_length_is_a_property() {
        let Some(bytes) = stdlib_resource("kotlin/kotlin.kotlin_builtins") else {
            return;
        };
        let classes = parse_builtins_classes(&bytes);
        let string = class(&classes, "kotlin.String");
        let length = string
            .members
            .iter()
            .find(|m| m.name == "length" && matches!(m.kind, MemberKind::Property { .. }))
            .expect("String.length must be a property");
        assert!(
            matches!(&length.kind, MemberKind::Property { is_var: false, getter: Some(g), .. } if g == "getLength")
        );
        assert!(
            length
                .kotlin_info
                .as_ref()
                .is_some_and(|k| k.property().is_some())
        );
        // `String`'s constructor is decoded.
        assert!(
            string
                .members
                .iter()
                .any(|m| matches!(m.kind, MemberKind::Constructor { .. }))
        );
    }

    /// `List<out E>` keeps its declaration-site variance, `Map.get` returns
    /// `V?`, and collection members keep their type parameters.
    #[test]
    fn collection_members_carry_variance_and_nullability() {
        let Some(bytes) = stdlib_resource("kotlin/collections/collections.kotlin_builtins") else {
            return;
        };
        let classes = parse_builtins_classes(&bytes);
        let list = class(&classes, "kotlin.collections.List");
        assert_eq!(
            list.type_params
                .iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>(),
            vec!["E"]
        );
        assert_eq!(
            list.kotlin_info.as_ref().unwrap().type_parameters[0].variance,
            KotlinVariance::Out
        );
        let get = member(list, "get");
        assert_eq!(
            get.signature.return_type,
            Some(TypeRef::TypeVariable("E".into()))
        );
        assert_eq!(
            get.signature.param_types,
            vec![TypeRef::simple("kotlin.Int")]
        );
        let size = list
            .members
            .iter()
            .find(|m| m.name == "size" && matches!(m.kind, MemberKind::Property { .. }))
            .expect("List.size must be a property");
        assert!(size.kotlin_info.as_ref().unwrap().property().is_some());
        assert!(list.members.iter().any(|m| m.name == "getSize"));
        assert!(list.interfaces.iter().any(|t| matches!(
            t,
            TypeRef::Generic { base, args, .. } if base == "kotlin.collections.Collection" && args.len() == 1
        )));
        assert_eq!(
            list.nullability_default,
            vlie_binary_declarations::class_stub::Nullability::NonNull
        );

        let map = class(&classes, "kotlin.collections.Map");
        let get = member(map, "get");
        let f = get.kotlin_info.as_ref().unwrap().function().unwrap();
        assert!(f.return_type.nullable, "Map.get returns V?");
        assert!(
            matches!(&f.return_type.classifier, KotlinClassifier::TypeParameter { name, .. } if name == "V")
        );
        assert!(
            map.kotlin_info
                .as_ref()
                .unwrap()
                .nested_classes
                .iter()
                .any(|n| n == "Entry")
        );

        // `MutableList.add` is an `abstract` member of an interface.
        let mutable = class(&classes, "kotlin.collections.MutableList");
        assert_eq!(member(mutable, "add").modality, Modality::Abstract);
    }

    /// A `var` builtin property has a setter: `MutableMap.MutableEntry`
    /// has none, but `IntArray`'s `size` is a `val`.
    #[test]
    fn a_val_has_no_setter() {
        let Some(bytes) = stdlib_resource("kotlin/kotlin.kotlin_builtins") else {
            return;
        };
        let classes = parse_builtins_classes(&bytes);
        let array = class(&classes, "kotlin.IntArray");
        let size = array
            .members
            .iter()
            .find(|m| m.name == "size" && matches!(m.kind, MemberKind::Property { .. }))
            .unwrap();
        assert!(matches!(
            &size.kind,
            MemberKind::Property {
                is_var: false,
                setter: None,
                ..
            }
        ));
    }

    #[test]
    fn function_classes_are_synthesized_past_jvm_arity() {
        let classes = synthetic_function_classes();
        let f23 = class(&classes, "kotlin.Function23");
        assert_eq!(f23.type_params.len(), 24);
        assert_eq!(f23.kind, ClassKind::Interface);
        let invoke = member(f23, "invoke");
        let f = invoke.kotlin_info.as_ref().unwrap().function().unwrap();
        assert_eq!(f.value_parameters.len(), 23);
        assert!(f.modifiers.contains(KotlinModifiers::OPERATOR));
        let s2 = class(&classes, "kotlin.coroutines.SuspendFunction2");
        let f = member(s2, "invoke")
            .kotlin_info
            .as_ref()
            .unwrap()
            .function()
            .unwrap();
        assert!(f.modifiers.contains(KotlinModifiers::SUSPEND));
    }

    #[test]
    fn a_callable_reference_type_is_the_function_class_of_its_arity() {
        let classes = synthetic_function_classes();
        let supertypes = |name| -> Vec<_> {
            let info = class(&classes, name).kotlin_info.as_ref().unwrap();
            let name_of = |ty: &KotlinType| match &ty.classifier {
                KotlinClassifier::Class(name) => name.to_string(),
                other => panic!("no class: {other:?}"),
            };
            info.supertypes
                .iter()
                .map(|ty| (name_of(ty), ty.arguments.len()))
                .collect()
        };
        let named = |name: &str, arguments| (name.to_string(), arguments);
        assert_eq!(
            supertypes("kotlin.reflect.KFunction2"),
            [
                named("kotlin.reflect.KFunction", 1),
                named("kotlin.Function2", 3)
            ]
        );
        assert_eq!(
            supertypes("kotlin.reflect.KSuspendFunction0"),
            [
                named("kotlin.reflect.KFunction", 1),
                named("kotlin.coroutines.SuspendFunction0", 1)
            ]
        );
    }

    #[test]
    fn fragment_names_preserve_raw_class_id_for_literal_dollar() {
        let names = FragmentNames {
            strings: vec![
                SmolStr::new("p"),
                SmolStr::new("q"),
                SmolStr::new("Outer"),
                SmolStr::new("Inner"),
                SmolStr::new("Outer$1"),
                SmolStr::new("Inner$2"),
            ],
            qnames: vec![
                QualifiedName {
                    parent: -1,
                    short_name: 0,
                    kind: 1,
                }, // 0: p
                QualifiedName {
                    parent: 0,
                    short_name: 1,
                    kind: 1,
                }, // 1: p/q
                QualifiedName {
                    parent: 1,
                    short_name: 2,
                    kind: 0,
                }, // 2: p/q/Outer
                QualifiedName {
                    parent: 2,
                    short_name: 3,
                    kind: 0,
                }, // 3: p/q/Outer.Inner
                QualifiedName {
                    parent: 1,
                    short_name: 4,
                    kind: 0,
                }, // 4: p/q/Outer$1
                QualifiedName {
                    parent: 4,
                    short_name: 5,
                    kind: 0,
                }, // 5: p/q/Outer$1.Inner$2
            ],
            ..Default::default()
        };
        assert_eq!(names.class_name(3).as_deref(), Some("p.q.Outer$Inner"));
        assert_eq!(names.raw_class_name(3), None);
        assert_eq!(names.class_name(4).as_deref(), Some("p.q.Outer$1"));
        assert_eq!(names.raw_class_name(4).as_deref(), Some("p/q/Outer$1"));
        let bytes = names.resolved.borrow().bytes;
        assert_eq!(names.raw_class_name(4).as_deref(), Some("p/q/Outer$1"));
        assert_eq!(names.resolved.borrow().bytes, bytes);
        assert_eq!(names.class_name(5).as_deref(), Some("p.q.Outer$1$Inner$2"));
        assert_eq!(
            names.raw_class_name(5).as_deref(),
            Some("p/q/Outer$1.Inner$2")
        );

        // A binary spelling alone fits, but the raw ID must fit too.
        let mut cache = names.resolved.borrow_mut();
        cache.names.remove(&5);
        cache.bytes = MAX_QUALIFIED_NAME_BYTES - "p.q.Outer$1$Inner$2".len();
        drop(cache);
        assert_eq!(names.class_name(5), None);
        assert_eq!(names.raw_class_name(5), None);
    }
}
