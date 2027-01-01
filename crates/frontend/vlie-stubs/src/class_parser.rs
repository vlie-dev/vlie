// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Parses .class files into `ClassStub` using the `cafebabe` library.

use cafebabe::descriptors::{ClassName, FieldDescriptor, FieldType, ReturnDescriptor};
use cafebabe::{
    ClassAccessFlags, ClassFile, FieldAccessFlags, FieldInfo, MethodAccessFlags, MethodInfo,
};
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use thiserror::Error;

mod class_file;
mod limits;

use class_file::{ARETURN, LDC, LDC_W, invalid_utf8_in_pool, lenient_utf8_pool, string_constants};
pub(crate) use class_file::{ClassCursor, loaded_strings, read_class};

use crate::class_stub::{
    ArrayParamElement, ClassKind, ClassStub, ConstantValue, Deprecation, MemberKind,
    MemberSignature, MemberStub, Modality, PreviewApi, ProcessorSupport, TypeRef, UnreadableClass,
    Visibility, is_signature_polymorphic,
};

#[derive(Debug, Error)]
pub enum ParseError {
    #[error("failed to parse class file: {0}")]
    ParseFailed(String),
    #[error("class file too small")]
    Truncated,
}

/// How often each class file, by content hash, has been parsed in this
/// process, whichever thread parsed it, so a test can show that a path
/// parses no class it does not need.
#[cfg(test)]
pub(crate) mod parse_counts {
    use parking_lot::Mutex;
    use rustc_hash::FxHashMap;

    static COUNTS: Mutex<FxHashMap<[u8; 16], usize>> =
        Mutex::new(FxHashMap::with_hasher(rustc_hash::FxBuildHasher));

    pub(super) fn record(bytes: &[u8]) {
        let hash = *vlie_core::ContentHash::of_bytes(bytes).as_bytes();
        *COUNTS.lock().entry(hash).or_default() += 1;
    }

    pub(crate) fn of(bytes: &[u8]) -> usize {
        let hash = *vlie_core::ContentHash::of_bytes(bytes).as_bytes();
        COUNTS.lock().get(&hash).copied().unwrap_or(0)
    }
}

pub fn parse_class_from_bytes(bytes: &[u8]) -> Result<ClassStub, ParseError> {
    #[cfg(test)]
    parse_counts::record(bytes);
    if bytes.len() < 10 {
        return Err(ParseError::Truncated);
    }
    // The version is kept and judged at each use, against the javac of the
    // compilation that reads the class (`ClassStub::rejected_at`, ADR-0793).
    let minor = u16::from_be_bytes([bytes[4], bytes[5]]);
    let major = u16::from_be_bytes([bytes[6], bytes[7]]);

    // `cafebabe` rejects a `MethodParameters` entry with a reserved access flag
    // set, which JVM Spec 4.7.24 says to ignore, and the JDK's `ct.sym` writes
    // such entries (`StringBuffer`, `ClassDesc`). Masking the reserved bits and
    // parsing again reads the class as the JVM and javac do.
    let invalid_utf8 = invalid_utf8_in_pool(bytes).unwrap_or(false);
    let mut repaired;
    let mut read = bytes;
    let class_file = match read_class(bytes) {
        Ok(class_file) => class_file,
        Err(e) if invalid_utf8 || e.to_string().contains("method parameter") => {
            // javac accepts malformed text leniently through source level
            // 21. Either defect can hide the other from the strict reader,
            // so apply both repairs to the same copy, preserving offsets.
            repaired = if invalid_utf8 {
                lenient_utf8_pool(bytes).ok_or(ParseError::Truncated)?
            } else {
                bytes.to_vec()
            };
            mask_reserved_method_parameter_flags(bytes, &mut repaired).ok_or(e)?;
            read = &repaired;
            read_class(read)?
        }
        Err(e) => return Err(e),
    };

    let fqn = SmolStr::from(class_file.this_class.replace('/', "."));
    let (kind, visibility, modality) = classify_class(&class_file.access_flags);

    let mut stub = ClassStub::new(fqn);
    stub.kind = kind;
    let member_info = member_type_info(&class_file);
    let member_flags = member_info.as_ref().map(|(flags, _)| *flags);
    stub.visibility = member_flags
        .map(member_type_visibility)
        .unwrap_or(visibility);
    stub.is_inner = member_flags
        .is_some_and(|f| !f.contains(cafebabe::attributes::InnerClassAccessFlags::STATIC));
    stub.enclosing_class = member_info
        .as_ref()
        .map(|(_, outer)| outer.clone())
        .or_else(|| enclosing_method_class(&class_file));
    let inner_outer_fqn = stub
        .is_inner
        .then(|| member_info.as_ref().map(|(_, outer)| outer.as_str()))
        .flatten();
    stub.is_anonymous = is_anonymous(&class_file);
    stub.modality = modality;
    stub.source_file = class_file
        .attributes
        .iter()
        .find_map(|attr| match &attr.data {
            cafebabe::attributes::AttributeData::SourceFile(name) => Some(name.to_string()),
            _ => None,
        });
    stub.deprecation = deprecation(&class_file.attributes);
    stub.value_based = value_based(&class_file.attributes);
    stub.documented = documented(&class_file.attributes);
    stub.annotation_targets = annotation_targets(&class_file.attributes);
    stub.class_annotations = class_annotations(&class_file.attributes);
    stub.preview = preview_api(&class_file.attributes);
    stub.profile = profile(&class_file.attributes);
    stub.superclass = class_file
        .super_class
        .as_ref()
        .map(|cn| class_name_to_typeref(cn));
    stub.interfaces = class_file
        .interfaces
        .iter()
        .map(|cn| class_name_to_typeref(cn))
        .collect();

    // Generic detail (the class's own type parameters, and any type
    // arguments its superclass/interfaces are extended/implemented with)
    // comes from the class `Signature` attribute (JVM Spec §4.7.9), not the
    // always-erased descriptor form collected above. Without this, an
    // F-bounded generic ancestor (`class Foo$Builder extends
    // Bar$Builder<Foo$Builder, Foo>` — the common builder-pattern shape)
    // looked like a bare, unparameterized `Bar$Builder` reference, so every
    // inherited method's return type substituted its class type parameters
    // to nothing (`parameterized_supertypes` had no real type arguments to
    // fall back on) and poisoned the whole fluent call chain.
    for attr in &class_file.attributes {
        if let cafebabe::attributes::AttributeData::Signature(sig) = &attr.data
            && let Ok((type_params, superclass, interfaces)) =
                crate::signature::parse_class_signature(sig)
        {
            stub.type_params = type_params;
            if let Some(sc) = superclass {
                stub.superclass = Some(sc);
            }
            if !interfaces.is_empty() {
                stub.interfaces = interfaces;
            }
            break;
        }
    }

    // A class file marks a class sealed only by listing what it permits (JVM
    // Spec §4.7.31); its access flags say nothing.
    stub.permitted_subclasses = class_file
        .attributes
        .iter()
        .find_map(|attr| match &attr.data {
            cafebabe::attributes::AttributeData::PermittedSubclasses(names) => Some(
                names
                    .iter()
                    .map(|cn| TypeRef::simple(cn.replace('/', ".")))
                    .collect(),
            ),
            _ => None,
        })
        .unwrap_or_default();

    // JVM Spec 4.7.30: a record class lists its components, which a record
    // pattern over it matches in order (JLS 14.30.1).
    stub.record_components = class_file
        .attributes
        .iter()
        .find_map(|attr| match &attr.data {
            cafebabe::attributes::AttributeData::Record(components) => Some(
                components
                    .iter()
                    .map(|c| {
                        let generic = c.attributes.iter().find_map(|a| match &a.data {
                            cafebabe::attributes::AttributeData::Signature(sig) => {
                                crate::signature::parse_field_signature(sig).ok()
                            }
                            _ => None,
                        });
                        let ty = generic.unwrap_or_else(|| field_type(&c.descriptor));
                        (SmolStr::new(c.name.as_ref()), ty)
                    })
                    .collect(),
            ),
            _ => None,
        })
        .unwrap_or_default();

    stub.requires_identity.type_params = identity_type_params(&class_file.attributes);
    parse_members(&class_file, &mut stub, inner_outer_fqn);
    stub.field_constants = field_constants(&class_file);
    stub.processor_support = processor_support(&class_file.attributes);
    stub.constant_name = constant_name(&class_file, read);
    stub.member_classes = member_classes(&class_file);
    stub.unreadable = bad_constant_value(&class_file)
        .or_else(|| method_in_old_interface(&class_file))
        .map(UnreadableClass::Rejected);
    stub.read_notes = crate::class_stub::ReadNotes {
        major,
        minor,
        future_attributes: future_attributes(&class_file, major),
        invalid_utf8,
        ..annotation_notes(&class_file)
    };

    // Extract Kotlin @Metadata annotation if present
    extract_kotlin_metadata(&class_file, &mut stub);
    read_kotlin_binary_annotations(&class_file, &mut stub);

    Ok(stub)
}

/// The class-file version from which javac's `ClassReader` reads each
/// attribute it knows; an attribute it doesn't know, it skips unread.
const ATTRIBUTE_VERSIONS: &[(&str, u16)] = &[
    ("AnnotationDefault", 49),
    ("EnclosingMethod", 49),
    ("RuntimeInvisibleAnnotations", 49),
    ("RuntimeInvisibleParameterAnnotations", 49),
    ("RuntimeVisibleAnnotations", 49),
    ("RuntimeVisibleParameterAnnotations", 49),
    ("Signature", 49),
    ("MethodParameters", 52),
    ("RuntimeInvisibleTypeAnnotations", 52),
    ("RuntimeVisibleTypeAnnotations", 52),
    ("Module", 53),
    ("ModuleResolution", 53),
    ("Record", 58),
    ("PermittedSubclasses", 59),
];

/// The attributes of the class, its fields and its methods that a class
/// file of major version `major` carries before its version defines them,
/// each once in the order met, as javac's `AttributeReader.accepts` warns
/// about each name once per class file (`future.attr`). Every version the
/// table names has minor version 0.
fn future_attributes(class_file: &ClassFile, major: u16) -> Vec<SmolStr> {
    let names = class_file
        .attributes
        .iter()
        .chain(class_file.fields.iter().flat_map(|f| f.attributes.iter()))
        .chain(class_file.methods.iter().flat_map(|m| m.attributes.iter()))
        .map(|a| a.name.as_ref());
    let mut found: Vec<SmolStr> = Vec::new();
    for name in names {
        let defined_from = ATTRIBUTE_VERSIONS
            .iter()
            .find(|(attribute, _)| *attribute == name)
            .map(|(_, version)| *version);
        if defined_from.is_some_and(|v| major < v) && !found.iter().any(|f| f == name) {
            found.push(SmolStr::new(name));
        }
    }
    found
}

/// Keep only ACC_FINAL, ACC_SYNTHETIC and ACC_MANDATED (JVM 4.7.24)
/// in the same-length copy of the input. All pool entries spelling the
/// attribute name are equivalent.
fn mask_reserved_method_parameter_flags(bytes: &[u8], out: &mut [u8]) -> Option<()> {
    const DEFINED_FLAGS: u16 = 0x0010 | 0x1000 | 0x8000;
    let mut cur = ClassCursor::at_pool(bytes);

    let mut names = FxHashSet::default();
    cur.pool(|entry| {
        if entry.tag == 1 && entry.body == b"MethodParameters" {
            names.insert(entry.index);
        }
    })?;
    if names.is_empty() {
        return Some(());
    }

    // Access flags, this class, superclass, then the interfaces.
    cur.skip(6)?;
    let interfaces = usize::from(cur.u2()?);
    cur.skip(interfaces * 2)?;
    // Fields: no `MethodParameters` here, so skip each with its attributes.
    for _ in 0..cur.u2()? {
        cur.skip(6)?;
        for _ in 0..cur.u2()? {
            cur.skip(2)?;
            let len = cur.u4()? as usize;
            cur.skip(len)?;
        }
    }
    for _ in 0..cur.u2()? {
        cur.skip(6)?;
        for _ in 0..cur.u2()? {
            let name = cur.u2()?;
            let len = cur.u4()? as usize;
            let start = cur.at;
            if names.contains(&usize::from(name)) {
                let count = usize::from(cur.u1()?);
                if len != 1 + 4 * count {
                    return None;
                }
                for _ in 0..count {
                    cur.skip(2)?;
                    let flags_at = cur.at;
                    let flags = cur.u2()? & DEFINED_FLAGS;
                    out[flags_at..flags_at + 2].copy_from_slice(&flags.to_be_bytes());
                }
            }
            cur.at = start;
            cur.skip(len)?;
        }
    }
    Some(())
}

/// Read the class's `@kotlin.Metadata`, if it has one, into `stub`.
fn extract_kotlin_metadata(class_file: &ClassFile, stub: &mut ClassStub) {
    use cafebabe::attributes::{AnnotationElementValue as V, AttributeData};
    let strings = |value: &V<'_>| -> Vec<String> {
        match value {
            V::ArrayValue(items) => items
                .iter()
                .filter_map(|item| match item {
                    V::StringConstant(s) => Some(s.to_string()),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    };
    let string = |value: &V<'_>| match value {
        V::StringConstant(s) => Some(s.to_string()),
        _ => None,
    };
    let int = |value: &V<'_>| match value {
        V::IntConstant(i) => Some(*i),
        _ => None,
    };
    for attr in &class_file.attributes {
        let AttributeData::RuntimeVisibleAnnotations(annotations) = &attr.data else {
            continue;
        };
        let Some(annotation) = annotations
            .iter()
            .find(|a| a.type_descriptor.to_string() == "Lkotlin/Metadata;")
        else {
            continue;
        };
        let mut meta = crate::kotlin_metadata::MetadataAnnotation {
            // `k` defaults to `1`, a class.
            kind: 1,
            ..Default::default()
        };
        for elem in &annotation.elements {
            match elem.name.as_ref() {
                "k" => meta.kind = int(&elem.value).unwrap_or(1),
                // `mv` is an `IntArray`, `[major, minor, patch]`.
                "mv" => {
                    if let V::ArrayValue(items) = &elem.value {
                        for (slot, item) in meta.version.iter_mut().zip(items) {
                            *slot = int(item).and_then(|i| u32::try_from(i).ok()).unwrap_or(0);
                        }
                    }
                }
                "d1" => meta.data1 = strings(&elem.value),
                "d2" => meta.data2 = strings(&elem.value),
                "xs" => meta.extra_string = string(&elem.value),
                "pn" => meta.package_name = string(&elem.value),
                "xi" => meta.extra_int = int(&elem.value).unwrap_or(0),
                _ => {}
            }
        }
        let discarded_methods: Vec<crate::kotlin_metadata::DiscardedJvmMethod> = class_file
            .methods
            .iter()
            .filter(|m| {
                m.access_flags
                    .intersects(MethodAccessFlags::SYNTHETIC | MethodAccessFlags::BRIDGE)
                    && m.name != "<clinit>"
            })
            .map(|m| {
                let deprecated = m
                    .attributes
                    .iter()
                    .any(|a| matches!(a.data, AttributeData::Deprecated));
                let mut annotations = Vec::new();
                if deprecated {
                    merge_binary_annotations(&m.attributes, &mut annotations);
                }
                crate::kotlin_metadata::DiscardedJvmMethod {
                    name: SmolStr::new(m.name.as_ref()),
                    jvm_descriptor: SmolStr::new(m.descriptor.to_string()),
                    deprecated,
                    annotations,
                }
            })
            .collect();
        crate::kotlin_metadata::enrich_class_stub_with_kotlin_metadata_with_discarded(
            stub,
            meta,
            &discarded_methods,
        );
        return;
    }
}

/// Keep the annotations of binary-retained Kotlin declarations alongside
/// their metadata, including annotation enum arguments.
fn read_kotlin_binary_annotations(class_file: &ClassFile, stub: &mut ClassStub) {
    use crate::kotlin_model::{JvmMemberSignature, KotlinMemberInfo};
    let Some(info) = stub.kotlin_info.as_mut() else {
        return;
    };
    merge_binary_annotations(&class_file.attributes, &mut info.annotations);
    // JVM members are unique by name and descriptor. Index just the ones
    // carrying annotations and consume each link once, even when
    // malformed metadata repeats a declaration.
    let annotated = |attributes: &[cafebabe::attributes::AttributeInfo<'_>]| {
        use cafebabe::attributes::AttributeData;
        attributes.iter().any(|a| {
            matches!(
                a.data,
                AttributeData::RuntimeVisibleAnnotations(_)
                    | AttributeData::RuntimeInvisibleAnnotations(_)
            )
        })
    };
    let mut methods: FxHashMap<_, _> = class_file
        .methods
        .iter()
        .filter(|method| annotated(&method.attributes))
        .map(|method| {
            (
                JvmMemberSignature {
                    name: SmolStr::new(method.name.as_ref()),
                    desc: SmolStr::new(method.descriptor.to_string()),
                },
                method,
            )
        })
        .collect();
    let mut fields: FxHashMap<_, _> = class_file
        .fields
        .iter()
        .filter(|field| annotated(&field.attributes))
        .map(|field| {
            (
                JvmMemberSignature {
                    name: SmolStr::new(field.name.as_ref()),
                    desc: SmolStr::new(field.descriptor.to_string()),
                },
                field,
            )
        })
        .collect();
    for member in &mut stub.members {
        let (signature, annotations) = match member.kotlin_info.as_mut() {
            Some(KotlinMemberInfo::Function(function)) => {
                (function.jvm_signature.as_ref(), &mut function.annotations)
            }
            Some(KotlinMemberInfo::Constructor(constructor)) => (
                constructor.jvm_signature.as_ref(),
                &mut constructor.annotations,
            ),
            Some(KotlinMemberInfo::Property(property)) => {
                if let Some(signature) = &property.jvm.synthetic_method
                    && let Some(method) = methods.remove(signature)
                {
                    merge_binary_annotations(&method.attributes, &mut property.annotations);
                }
                if let Some(signature) = &property.jvm.getter
                    && let Some(method) = methods.remove(signature)
                {
                    let target = property
                        .getter
                        .as_mut()
                        .map_or(&mut property.annotations, |getter| &mut getter.annotations);
                    merge_binary_annotations(&method.attributes, target);
                }
                if let Some(signature) = &property.jvm.setter
                    && let Some(setter) = property.setter.as_mut()
                    && let Some(method) = methods.remove(signature)
                {
                    merge_binary_annotations(&method.attributes, &mut setter.annotations);
                }
                if let Some(signature) = &property.jvm.field
                    && let Some(field) = fields.remove(signature)
                {
                    merge_binary_annotations(&field.attributes, &mut property.annotations);
                }
                continue;
            }
            _ => continue,
        };
        let method = match signature {
            Some(signature) => methods.remove(signature),
            None => methods.remove(&JvmMemberSignature {
                name: member.name.clone(),
                desc: member.jvm_descriptor.clone(),
            }),
        };
        if let Some(method) = method {
            merge_binary_annotations(&method.attributes, annotations);
        }
    }
}

fn merge_binary_annotations(
    attributes: &[cafebabe::attributes::AttributeInfo<'_>],
    out: &mut Vec<crate::kotlin_model::KotlinAnnotation>,
) {
    use crate::kotlin_model::{KotlinAnnotation, KotlinAnnotationValue as Value};
    use cafebabe::attributes::{AnnotationElementValue as V, AttributeData};
    fn binary(descriptor: &str) -> SmolStr {
        SmolStr::new(
            descriptor
                .strip_prefix('L')
                .and_then(|d| d.strip_suffix(';'))
                .unwrap_or(descriptor)
                .replace('/', "."),
        )
    }
    let mut seen: FxHashSet<_> = out.iter().map(|a| a.class.clone()).collect();
    for attr in attributes {
        let (AttributeData::RuntimeVisibleAnnotations(annotations)
        | AttributeData::RuntimeInvisibleAnnotations(annotations)) = &attr.data
        else {
            continue;
        };
        for annotation in annotations {
            let class = binary(&annotation.type_descriptor.to_string());
            if class == "kotlin.Metadata" || !seen.insert(class.clone()) {
                continue;
            }
            let arguments = annotation
                .elements
                .iter()
                .filter_map(|element| {
                    let value = match &element.value {
                        V::EnumConstant {
                            type_name,
                            const_name,
                        } => Value::Enum {
                            class: binary(&type_name.to_string()),
                            entry: SmolStr::new(const_name.as_ref()),
                        },
                        V::StringConstant(value) => Value::String(SmolStr::new(value)),
                        V::BooleanConstant(value) => Value::Boolean(*value != 0),
                        _ => return None,
                    };
                    Some((SmolStr::new(element.name.as_ref()), value))
                })
                .collect();
            out.push(KotlinAnnotation { class, arguments });
        }
    }
}

fn class_name_to_typeref(cn: &ClassName) -> TypeRef {
    let s: &str = cn;
    TypeRef::simple(s.replace('/', "."))
}

fn classify_class(flags: &ClassAccessFlags) -> (ClassKind, Visibility, Modality) {
    let kind = if flags.contains(ClassAccessFlags::ANNOTATION) {
        ClassKind::Annotation
    } else if flags.contains(ClassAccessFlags::ENUM) {
        ClassKind::Enum
    } else if flags.contains(ClassAccessFlags::INTERFACE) {
        ClassKind::Interface
    } else {
        ClassKind::Class
    };

    let visibility = if flags.contains(ClassAccessFlags::PUBLIC) {
        Visibility::Public
    } else {
        Visibility::Package
    };

    let modality = if flags.contains(ClassAccessFlags::ABSTRACT) {
        Modality::Abstract
    } else if flags.contains(ClassAccessFlags::FINAL) {
        Modality::Final
    } else if flags.contains(ClassAccessFlags::SUPER) {
        Modality::Open
    } else {
        Modality::Concrete
    };

    (kind, visibility, modality)
}

/// The `ConstantValue` of each `final` field, which is the only field javac
/// reads one on (`ClassReader`); a modified UTF-8 string that doesn't decode
/// is left unread.
fn field_constants(class_file: &ClassFile) -> Vec<(SmolStr, ConstantValue)> {
    use cafebabe::attributes::AttributeData;
    use cafebabe::constant_pool::LiteralConstant as L;
    class_file
        .fields
        .iter()
        .filter(|f| f.access_flags.contains(FieldAccessFlags::FINAL))
        .filter_map(|field| {
            let value = field.attributes.iter().find_map(|attr| match &attr.data {
                AttributeData::ConstantValue(value) => match value {
                    L::Integer(v) => Some(ConstantValue::Int(*v)),
                    L::Long(v) => Some(ConstantValue::Long(*v)),
                    L::Float(v) => Some(ConstantValue::Float(v.to_bits())),
                    L::Double(v) => Some(ConstantValue::Double(v.to_bits())),
                    L::String(s) => Some(ConstantValue::String(SmolStr::new(s))),
                    L::StringBytes(_) => None,
                },
                _ => None,
            })?;
            Some((SmolStr::new(field.name.as_ref()), value))
        })
        .collect()
}

/// Why javac can't read the class because of a `final` field's
/// `ConstantValue`, as `ClassReader`'s `ConstantValue` reader decides: a
/// constant on a field whose descriptor type is a class other than
/// `String` (`bad.constant.value.type`), a constant of another kind than the
/// descriptor's (`bad.constant.value`), or an `int` constant out of range of
/// a `boolean`, `byte`, `char` or `short` field (`bad.constant.range`). An
/// array field's constant is ignored, as javac ignores it.
fn bad_constant_value(class_file: &ClassFile) -> Option<SmolStr> {
    use cafebabe::attributes::AttributeData;
    use cafebabe::constant_pool::LiteralConstant as L;
    for field in &class_file.fields {
        if !field.access_flags.contains(FieldAccessFlags::FINAL) {
            continue;
        }
        let Some(value) = field.attributes.iter().find_map(|attr| match &attr.data {
            AttributeData::ConstantValue(value) => Some(value),
            _ => None,
        }) else {
            continue;
        };
        let descriptor = field.descriptor.to_string();
        let name = field.name.as_ref();
        let kind = match value {
            L::Integer(_) => "int",
            L::Long(_) => "long",
            L::Float(_) => "float",
            L::Double(_) => "double",
            L::String(_) | L::StringBytes(_) => "String",
        };
        let expected = match descriptor.as_str() {
            "Z" | "B" | "C" | "S" | "I" => "int",
            "J" => "long",
            "F" => "float",
            "D" => "double",
            "Ljava/lang/String;" => "String",
            d if d.starts_with('L') => {
                let ty = d[1..d.len() - 1].replace('/', ".");
                return Some(SmolStr::from(format!(
                    "field '{name}' of type {ty} has a constant value, which only a primitive or String field may have"
                )));
            }
            _ => continue,
        };
        if kind != expected {
            return Some(SmolStr::from(format!(
                "field '{name}' has a {kind} constant value where its type needs a {expected} one"
            )));
        }
        if let L::Integer(v) = value {
            let range = match descriptor.as_str() {
                "Z" => Some(("boolean", 0..=1)),
                "B" => Some(("byte", i32::from(i8::MIN)..=i32::from(i8::MAX))),
                "C" => Some(("char", 0..=i32::from(u16::MAX))),
                "S" => Some(("short", i32::from(i16::MIN)..=i32::from(i16::MAX))),
                _ => None,
            };
            if let Some((ty, range)) = range
                && !range.contains(v)
            {
                return Some(SmolStr::from(format!(
                    "field '{name}' of type {ty} has the constant value {v}, which is out of its range"
                )));
            }
        }
    }
    None
}

/// Reads the class's members into `stub`, with the indices of those that
/// carry `@SafeVarargs` and the parameters and type parameters each marks
/// `@jdk.internal.RequiresIdentity`.
fn parse_members(class_file: &ClassFile, stub: &mut ClassStub, inner_outer_fqn: Option<&str>) {
    for field in &class_file.fields {
        if let Some(member) = parse_field(field) {
            stub.members.push(member);
        }
    }

    let owner_enum = class_file.access_flags.contains(ClassAccessFlags::ENUM);
    let owner_interface = class_file
        .access_flags
        .contains(ClassAccessFlags::INTERFACE);
    let owner_local = is_directly_or_indirectly_local(class_file);
    stub.nullability_scope_annotations =
        crate::nullability::scope_annotations(&class_file.attributes);
    if let Some(default) = stub.null_marking() {
        stub.nullability_default = default;
    }
    for method in &class_file.methods {
        if let Some((mut member, generic)) =
            parse_method(method, inner_outer_fqn, &stub.fqn, owner_interface)
        {
            let index = stub.members.len() as u32;
            if safe_varargs(&method.attributes) {
                stub.safe_varargs_members.push(index);
            }
            // Only a method with parameter annotations needs its shape.
            let shape = has_parameter_annotations(&method.attributes)
                .then(|| MethodShape::of(method, &member, generic, owner_enum, owner_local));
            if let Some(shape) = &shape {
                for param in identity_params(&method.attributes, shape) {
                    stub.requires_identity.params.push((index, param));
                }
            }
            let arity = member.signature.param_types.len();
            member.param_type_annotations =
                crate::nullability::parameter_annotations(&method.attributes, arity, |entries| {
                    shape
                        .as_ref()
                        .map(|s| parameter_annotation_slots(entries, s))
                        .unwrap_or_default()
                });
            member.param_nullability = crate::nullability::default_parameter_nullability(
                &member.param_type_annotations,
                arity,
                &stub.nullability_scope_annotations,
            );
            for type_param in identity_type_params(&method.attributes) {
                stub.requires_identity
                    .method_type_params
                    .push((index, type_param));
            }
            stub.members.push(member);
        }
    }
}

/// Whether `descriptor` names `@jdk.internal.RequiresIdentity`, as a class
/// of the JDK image writes it or as `ct.sym` does, with `+Annotation`.
fn is_requires_identity(descriptor: &str) -> bool {
    descriptor == "Ljdk/internal/RequiresIdentity;"
        || descriptor == "Ljdk/internal/RequiresIdentity+Annotation;"
}

/// The indices of the type parameters a class's or method's type
/// annotations mark `@jdk.internal.RequiresIdentity`, which javac's
/// `ClassReader` keeps in the symbol's type attributes.
fn identity_type_params(attributes: &[cafebabe::attributes::AttributeInfo<'_>]) -> Vec<u8> {
    use cafebabe::attributes::{AttributeData, TypeAnnotationTarget};
    let mut out = Vec::new();
    for attr in attributes {
        let (AttributeData::RuntimeVisibleTypeAnnotations(annotations)
        | AttributeData::RuntimeInvisibleTypeAnnotations(annotations)) = &attr.data
        else {
            continue;
        };
        for annotation in annotations {
            if let TypeAnnotationTarget::TypeParameter { index } = annotation.target_type
                && annotation.target_path.is_empty()
                && is_requires_identity(&annotation.annotation.type_descriptor.to_string())
                && !out.contains(&index)
            {
                out.push(index);
            }
        }
    }
    out
}

/// Whether a method carries parameter annotations, visible or invisible.
fn has_parameter_annotations(attributes: &[cafebabe::attributes::AttributeInfo<'_>]) -> bool {
    use cafebabe::attributes::AttributeData;
    attributes.iter().any(|attr| {
        matches!(
            attr.data,
            AttributeData::RuntimeVisibleParameterAnnotations(_)
                | AttributeData::RuntimeInvisibleParameterAnnotations(_)
        )
    })
}

/// Whether the class is local or anonymous, or nested in one: its
/// `EnclosingMethod` attribute names an enclosing method or initializer, or
/// its chain of `InnerClasses` entries reaches one with no outer class.
fn is_directly_or_indirectly_local(class_file: &ClassFile<'_>) -> bool {
    use cafebabe::attributes::AttributeData;
    if class_file
        .attributes
        .iter()
        .any(|attr| matches!(attr.data, AttributeData::EnclosingMethod { .. }))
    {
        return true;
    }
    let outer_of: FxHashMap<&str, Option<&str>> = class_file
        .attributes
        .iter()
        .filter_map(|attr| match &attr.data {
            AttributeData::InnerClasses(entries) => Some(entries),
            _ => None,
        })
        .flatten()
        .map(|e| (e.inner_class_info.as_ref(), e.outer_class_info.as_deref()))
        .collect();
    let mut current: &str = &class_file.this_class;
    for _ in 0..outer_of.len() {
        match outer_of.get(current) {
            None => return false,
            Some(None) => return true,
            Some(Some(outer)) => current = outer,
        }
    }
    false
}

/// What javac's `ClassReader.adjustParameterAnnotations` reads of a method
/// to place its parameter annotations.
#[derive(Clone, Debug, PartialEq, Eq)]
struct MethodShape {
    /// The member's parameters, after its `Signature` or the enclosing
    /// instance an inner class constructor's descriptor leads with.
    arity: usize,
    /// The descriptor's parameters.
    descriptor_arity: usize,
    /// The member's parameters are the descriptor's: no `Signature` and no
    /// enclosing instance replaced them.
    type_is_descriptor: bool,
    constructor: bool,
    owner_enum: bool,
    owner_local: bool,
    /// Per descriptor parameter, from `MethodParameters`, whether it is
    /// synthetic or mandated; `None` without the attribute.
    hidden: Option<Vec<bool>>,
}

impl MethodShape {
    fn of(
        method: &MethodInfo<'_>,
        member: &MemberStub,
        has_signature: bool,
        owner_enum: bool,
        owner_local: bool,
    ) -> Self {
        use cafebabe::attributes::{AttributeData, MethodParameterAccessFlags};
        let arity = member.signature.param_types.len();
        let descriptor_arity = method.descriptor.parameters.len();
        let hidden = method.attributes.iter().find_map(|attr| match &attr.data {
            AttributeData::MethodParameters(params) => Some(
                params
                    .iter()
                    .map(|p| {
                        p.access_flags.intersects(
                            MethodParameterAccessFlags::SYNTHETIC
                                | MethodParameterAccessFlags::MANDATED,
                        )
                    })
                    .collect(),
            ),
            _ => None,
        });
        MethodShape {
            arity,
            descriptor_arity,
            type_is_descriptor: !has_signature && arity == descriptor_arity,
            constructor: method.name == "<init>",
            owner_enum,
            owner_local,
            hidden,
        }
    }
}

/// The member parameter each of `entries` parameter annotation entries
/// belongs to, `None` for an entry of a hidden parameter, or no entry at
/// all where javac drops them, by the heuristics of `ClassReader`'s
/// `adjustParameterAnnotations`: one entry per member parameter maps one to
/// one; with `MethodParameters`, entries for the source parameters alone
/// are spread over the descriptor's, and entries for every descriptor
/// parameter lose the hidden ones'; without it, only a constructor maps
/// fewer entries, an enum's after its name and ordinal, and a local class's
/// after its enclosing instance, as captured variables trail the declared
/// parameters.
fn parameter_annotation_slots(entries: usize, shape: &MethodShape) -> Vec<Option<usize>> {
    if entries == shape.arity {
        return (0..entries).map(Some).collect();
    }
    if let Some(hidden) = &shape.hidden {
        let real = hidden.iter().filter(|h| !**h).count();
        let complete = hidden.len() == shape.descriptor_arity;
        if complete && real == entries {
            if !shape.type_is_descriptor {
                return Vec::new();
            }
            return hidden
                .iter()
                .enumerate()
                .filter(|(_, h)| !**h)
                .map(|(i, _)| Some(i))
                .collect();
        }
        if complete && real == shape.arity && shape.descriptor_arity == entries {
            let mut target = 0;
            return hidden
                .iter()
                .map(|h| {
                    (!*h).then(|| {
                        target += 1;
                        target - 1
                    })
                })
                .collect();
        }
        return Vec::new();
    }
    if !shape.constructor || !shape.type_is_descriptor {
        return Vec::new();
    }
    if shape.owner_enum {
        if shape.arity == entries + 2 {
            return (2..shape.arity).map(Some).collect();
        }
    } else if shape.owner_local && shape.arity > entries {
        return (1..=entries).map(Some).collect();
    }
    Vec::new()
}

/// The indices, among the member's parameters, of those a method's
/// parameter annotations mark `@jdk.internal.RequiresIdentity`, which
/// javac's `ClassReader` reads into the parameter's `REQUIRES_IDENTITY`
/// flag, placed as [`parameter_annotation_slots`] places them. A visible and an
/// invisible attribute of different lengths are both ignored, as javac
/// ignores them.
fn identity_params(
    attributes: &[cafebabe::attributes::AttributeInfo<'_>],
    shape: &MethodShape,
) -> Vec<u8> {
    use cafebabe::attributes::AttributeData;
    let mut marked: Option<Vec<bool>> = None;
    for attr in attributes {
        let (AttributeData::RuntimeVisibleParameterAnnotations(params)
        | AttributeData::RuntimeInvisibleParameterAnnotations(params)) = &attr.data
        else {
            continue;
        };
        let this: Vec<bool> = params
            .iter()
            .map(|param| {
                param
                    .annotations
                    .iter()
                    .any(|a| is_requires_identity(&a.type_descriptor.to_string()))
            })
            .collect();
        match &mut marked {
            None => marked = Some(this),
            Some(seen) if seen.len() == this.len() => {
                for (seen, now) in seen.iter_mut().zip(this) {
                    *seen |= now;
                }
            }
            Some(_) => return Vec::new(),
        }
    }
    let Some(marked) = marked else {
        return Vec::new();
    };
    let targets = parameter_annotation_slots(marked.len(), shape);
    let mut out = Vec::new();
    for (target, marked) in targets.into_iter().zip(marked) {
        if marked
            && let Some(index) = target
            && let Ok(index) = u8::try_from(index)
            && !out.contains(&index)
        {
            out.push(index);
        }
    }
    out
}

/// The member classes the class's `InnerClasses` entries (JVM Spec 4.7.6)
/// name it the outer class of, by simple name, as javac's `ClassReader`
/// enters them.
fn member_classes(class_file: &cafebabe::ClassFile<'_>) -> Vec<SmolStr> {
    use cafebabe::attributes::{AttributeData, InnerClassAccessFlags};
    let this: &str = &class_file.this_class;
    class_file
        .attributes
        .iter()
        .filter_map(|attr| match &attr.data {
            AttributeData::InnerClasses(entries) => Some(entries),
            _ => None,
        })
        .flatten()
        .filter(|e| {
            !e.access_flags.contains(InnerClassAccessFlags::SYNTHETIC)
                && e.outer_class_info.as_ref().is_some_and(|o| *o == this)
        })
        .filter_map(|e| e.inner_name.as_ref().map(|n| SmolStr::new(n.as_ref())))
        .collect()
}

/// A member type's declared flags and outer class FQN, from the `InnerClasses`
/// entry that names the class itself with its outer class (JVM Spec §4.7.6);
/// `None` for a top-level, local or anonymous class.
fn member_type_info(
    class_file: &cafebabe::ClassFile<'_>,
) -> Option<(cafebabe::attributes::InnerClassAccessFlags, SmolStr)> {
    use cafebabe::attributes::AttributeData;
    let this: &str = &class_file.this_class;
    class_file.attributes.iter().find_map(|attr| {
        let AttributeData::InnerClasses(entries) = &attr.data else {
            return None;
        };
        entries.iter().find_map(|e| {
            let outer = e.outer_class_info.as_ref()?;
            (e.inner_class_info == this)
                .then(|| (e.access_flags, SmolStr::from(outer.replace('/', "."))))
        })
    })
}

/// The enclosing class binary FQN (dotted) from the `EnclosingMethod`
/// attribute (JVM Spec §4.7.7) for local or anonymous classes; `None`
/// otherwise.
fn enclosing_method_class(class_file: &cafebabe::ClassFile<'_>) -> Option<SmolStr> {
    use cafebabe::attributes::AttributeData;
    class_file
        .attributes
        .iter()
        .find_map(|attr| match &attr.data {
            AttributeData::EnclosingMethod { class_name, .. } => {
                Some(SmolStr::from(class_name.replace('/', ".")))
            }
            _ => None,
        })
}

/// Whether the class's own `InnerClasses` entry (JVM Spec 4.7.6) has no
/// simple name, which marks an anonymous class.
fn is_anonymous(class_file: &cafebabe::ClassFile<'_>) -> bool {
    use cafebabe::attributes::AttributeData;
    let this: &str = &class_file.this_class;
    class_file.attributes.iter().any(|attr| {
        let AttributeData::InnerClasses(entries) = &attr.data else {
            return false;
        };
        entries
            .iter()
            .any(|e| e.inner_class_info == this && e.inner_name.is_none())
    })
}

/// A member type's declared access. The class's own access flags can say
/// only public or package, so a private or protected member type reads as
/// more visible than javac lets code see it without its `InnerClasses` flags.
fn member_type_visibility(flags: cafebabe::attributes::InnerClassAccessFlags) -> Visibility {
    use cafebabe::attributes::InnerClassAccessFlags;
    if flags.contains(InnerClassAccessFlags::PUBLIC) {
        Visibility::Public
    } else if flags.contains(InnerClassAccessFlags::PROTECTED) {
        Visibility::Protected
    } else if flags.contains(InnerClassAccessFlags::PRIVATE) {
        Visibility::Private
    } else {
        Visibility::Package
    }
}

fn parse_field(field: &FieldInfo) -> Option<MemberStub> {
    // A synthetic field (JVM Spec §4.5, `ACC_SYNTHETIC`), such as an enum's
    // `$VALUES`, has no source declaration, so Java code can't name it.
    if field.access_flags.contains(FieldAccessFlags::SYNTHETIC) {
        return None;
    }
    let name = field.name.as_ref();
    let (visibility, modality) = classify_field_access(&field.access_flags);

    // JVM Spec §4.5: `ACC_ENUM` marks a field that is an enum constant. Read
    // it rather than surfacing every classpath enum constant as a plain
    // static field: `type_declares_enum_constant` keys on this, and it is
    // what lets a bare `case NON_NULL:` label resolve against a bytecode
    // enum scrutinee (JLS §14.11). Source enums already carried the
    // distinction; only classpath ones lost it, so every `switch` over a
    // dependency's enum reported each label as an unresolved symbol.
    let kind = if field.access_flags.contains(FieldAccessFlags::ENUM) {
        MemberKind::EnumConstant
    } else {
        MemberKind::Field {
            is_static: field.access_flags.contains(FieldAccessFlags::STATIC),
            is_volatile: field.access_flags.contains(FieldAccessFlags::VOLATILE),
        }
    };

    // A field's `Signature` attribute (JVM Spec §4.7.9.1) holds its unerased
    // type, `List<T>` where the descriptor says `List`; prefer it when present.
    let generic_type = field.attributes.iter().find_map(|attr| match &attr.data {
        cafebabe::attributes::AttributeData::Signature(sig) => {
            crate::signature::parse_field_signature(sig).ok()
        }
        _ => None,
    });
    let signature = MemberSignature {
        return_type: Some(generic_type.unwrap_or_else(|| field_type(&field.descriptor))),
        ..Default::default()
    };

    let type_annotations = crate::nullability::declared_annotations(&field.attributes);
    Some(MemberStub {
        name: SmolStr::from(name),
        kind,
        visibility,
        modality,
        signature,
        nullability: crate::nullability::default_nullability(&type_annotations),
        param_nullability: Vec::new(),
        type_annotations,
        param_type_annotations: Vec::new(),
        jvm_descriptor: SmolStr::new(field.descriptor.to_string()),
        kotlin_only: false,
        kotlin_info: None,
        deprecation: deprecation(&field.attributes),
        preview: preview_api(&field.attributes),
        restricted: false,
        polymorphic_signature: false,
    })
}

/// How the attributes of a class, field or method mark it deprecated: an
/// `@Deprecated` among its annotations, with `forRemoval = true` or not, or
/// the `Deprecated` attribute older compilers write (JVM Spec 4.7.15).
pub(crate) fn deprecation(attributes: &[cafebabe::attributes::AttributeInfo<'_>]) -> Deprecation {
    use cafebabe::attributes::{AnnotationElementValue, AttributeData};
    let mut found = Deprecation::None;
    for attr in attributes {
        match &attr.data {
            AttributeData::Deprecated if found == Deprecation::None => {
                found = Deprecation::Deprecated;
            }
            AttributeData::RuntimeVisibleAnnotations(annotations)
            | AttributeData::RuntimeInvisibleAnnotations(annotations) => {
                for annotation in annotations {
                    if annotation.type_descriptor.to_string() != "Ljava/lang/Deprecated;" {
                        continue;
                    }
                    let for_removal = annotation.elements.iter().any(|e| {
                        e.name == "forRemoval"
                            && matches!(e.value, AnnotationElementValue::BooleanConstant(v) if v != 0)
                    });
                    found = if for_removal {
                        Deprecation::ForRemoval
                    } else {
                        Deprecation::Deprecated
                    };
                    if for_removal {
                        return found;
                    }
                }
            }
            _ => {}
        }
    }
    found
}

/// What javac's `ClassReader` looks up as it attaches the annotations of the
/// class, its fields and its methods: declaration and type annotations of
/// either retention, a method's parameter annotations and an annotation
/// element's default value, nested annotations and arrays included. It
/// gives each enum constant they name with the annotation interface whose
/// element names it, each annotation interface given an element value,
/// which javac completes to find the element (ADR-0695), and the class's
/// own `@Retention` policy.
fn annotation_notes(class_file: &cafebabe::ClassFile<'_>) -> crate::class_stub::ReadNotes {
    use cafebabe::attributes::{AnnotationElementValue, AttributeData};

    use crate::class_stub::{AnnotationEnumConstant, ReadNotes};

    fn binary(descriptor: &str) -> SmolStr {
        SmolStr::new(
            descriptor
                .strip_prefix('L')
                .and_then(|d| d.strip_suffix(';'))
                .unwrap_or(descriptor)
                .replace('/', "."),
        )
    }
    fn value(element: &AnnotationElementValue<'_>, owner: Option<&SmolStr>, notes: &mut ReadNotes) {
        match element {
            AnnotationElementValue::EnumConstant {
                type_name,
                const_name,
            } => notes
                .annotation_enum_constants
                .push(AnnotationEnumConstant {
                    annotation: owner.cloned(),
                    enum_class: binary(&type_name.to_string()),
                    constant: SmolStr::new(const_name.as_ref()),
                }),
            AnnotationElementValue::AnnotationValue(nested) => annotation(nested, notes),
            AnnotationElementValue::ArrayValue(values) => {
                for v in values {
                    value(v, owner, notes);
                }
            }
            _ => {}
        }
    }
    fn annotation(a: &cafebabe::attributes::Annotation<'_>, notes: &mut ReadNotes) {
        // `ct.sym` writes the JDK's internal markers, such as
        // `jdk/internal/javac/PreviewFeature+Annotation`, which javac reads
        // into flags and never completes as annotations. A class of the JDK
        // image names the marker itself, which javac always finds in
        // `java.base`.
        let descriptor = a.type_descriptor.to_string();
        if descriptor.ends_with("+Annotation;") || descriptor.starts_with("Ljdk/internal/") {
            return;
        }
        let owner = binary(&descriptor);
        if !a.elements.is_empty() {
            notes.annotation_types.push(owner.clone());
        }
        for element in &a.elements {
            value(&element.value, Some(&owner), notes);
        }
    }
    fn attributes(attrs: &[cafebabe::attributes::AttributeInfo<'_>], notes: &mut ReadNotes) {
        for attr in attrs {
            match &attr.data {
                AttributeData::RuntimeVisibleAnnotations(annotations)
                | AttributeData::RuntimeInvisibleAnnotations(annotations) => {
                    for a in annotations {
                        annotation(a, notes);
                    }
                }
                AttributeData::RuntimeVisibleParameterAnnotations(params)
                | AttributeData::RuntimeInvisibleParameterAnnotations(params) => {
                    for a in params.iter().flat_map(|p| &p.annotations) {
                        annotation(a, notes);
                    }
                }
                AttributeData::RuntimeVisibleTypeAnnotations(annotations)
                | AttributeData::RuntimeInvisibleTypeAnnotations(annotations) => {
                    for a in annotations {
                        annotation(&a.annotation, notes);
                    }
                }
                AttributeData::AnnotationDefault(default) => value(default, None, notes),
                _ => {}
            }
        }
    }
    let mut notes = ReadNotes::default();
    attributes(&class_file.attributes, &mut notes);
    for field in &class_file.fields {
        attributes(&field.attributes, &mut notes);
    }
    for method in &class_file.methods {
        attributes(&method.attributes, &mut notes);
    }
    if notes.annotation_types.len() > 1 {
        let mut seen = FxHashSet::default();
        notes
            .annotation_types
            .retain(|name| seen.insert(name.clone()));
    }
    notes.retention = class_file
        .attributes
        .iter()
        .find_map(|attr| match &attr.data {
            AttributeData::RuntimeVisibleAnnotations(annotations) => annotations
                .iter()
                .filter(|a| a.type_descriptor.to_string() == "Ljava/lang/annotation/Retention;")
                .flat_map(|a| &a.elements)
                .find_map(|e| match &e.value {
                    AnnotationElementValue::EnumConstant { const_name, .. } => {
                        Some(SmolStr::new(const_name.as_ref()))
                    }
                    _ => None,
                }),
            _ => None,
        });
    notes
}

/// Whether a method or constructor carries `@java.lang.SafeVarargs`, which
/// has run-time retention and so sits among the visible annotations.
fn safe_varargs(attributes: &[cafebabe::attributes::AttributeInfo<'_>]) -> bool {
    use cafebabe::attributes::AttributeData;
    attributes.iter().any(|attr| match &attr.data {
        AttributeData::RuntimeVisibleAnnotations(annotations)
        | AttributeData::RuntimeInvisibleAnnotations(annotations) => annotations
            .iter()
            .any(|a| a.type_descriptor.to_string() == "Ljava/lang/SafeVarargs;"),
        _ => false,
    })
}

/// Whether a class carries `@jdk.internal.ValueBased`, which `ct.sym`
/// writes as an invisible `jdk/internal/ValueBased+Annotation`.
fn value_based(attributes: &[cafebabe::attributes::AttributeInfo<'_>]) -> bool {
    use cafebabe::attributes::AttributeData;
    attributes.iter().any(|attr| match &attr.data {
        AttributeData::RuntimeVisibleAnnotations(annotations)
        | AttributeData::RuntimeInvisibleAnnotations(annotations) => annotations.iter().any(|a| {
            a.type_descriptor
                .to_string()
                .starts_with("Ljdk/internal/ValueBased")
        }),
        _ => false,
    })
}

/// The profile number of a class's invisible `jdk.Profile+Annotation`, which
/// `ct.sym` writes on the classes of its release 8 data, read as javac's
/// `ClassReader.attachAnnotations` reads its `int` element `value`.
fn profile(attributes: &[cafebabe::attributes::AttributeInfo<'_>]) -> Option<u8> {
    use cafebabe::attributes::{AnnotationElementValue, AttributeData};
    attributes.iter().find_map(|attr| match &attr.data {
        AttributeData::RuntimeVisibleAnnotations(annotations)
        | AttributeData::RuntimeInvisibleAnnotations(annotations) => annotations
            .iter()
            .filter(|a| a.type_descriptor.to_string() == "Ljdk/Profile+Annotation;")
            .flat_map(|a| &a.elements)
            .find_map(|e| match e.value {
                AnnotationElementValue::IntConstant(v) if e.name == "value" => u8::try_from(v).ok(),
                _ => None,
            }),
        _ => None,
    })
}

/// The values of a class's `@SupportedSourceVersion`,
/// `@SupportedAnnotationTypes` and `@SupportedOptions`, all three retained
/// at run time. An array element javac writes as an array, and a lone value
/// is read as an array of one.
fn processor_support(attributes: &[cafebabe::attributes::AttributeInfo<'_>]) -> ProcessorSupport {
    use cafebabe::attributes::{AnnotationElementValue, AttributeData};
    fn strings(value: &AnnotationElementValue<'_>) -> Vec<SmolStr> {
        match value {
            AnnotationElementValue::StringConstant(s) => vec![SmolStr::new(s.as_ref())],
            AnnotationElementValue::ArrayValue(values) => values
                .iter()
                .filter_map(|v| match v {
                    AnnotationElementValue::StringConstant(s) => Some(SmolStr::new(s.as_ref())),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    }
    let mut support = ProcessorSupport::default();
    for attr in attributes {
        let AttributeData::RuntimeVisibleAnnotations(annotations) = &attr.data else {
            continue;
        };
        for annotation in annotations {
            let value = annotation
                .elements
                .iter()
                .find(|e| e.name == "value")
                .map(|e| &e.value);
            match annotation.type_descriptor.to_string().as_str() {
                "Ljavax/annotation/processing/SupportedSourceVersion;" => {
                    support.source_version = match value {
                        Some(AnnotationElementValue::EnumConstant { const_name, .. }) => {
                            Some(SmolStr::new(const_name.as_ref()))
                        }
                        _ => None,
                    };
                }
                "Ljavax/annotation/processing/SupportedAnnotationTypes;" => {
                    support.annotation_types = Some(value.map(strings).unwrap_or_default());
                }
                "Ljavax/annotation/processing/SupportedOptions;" => {
                    support.options = Some(value.map(strings).unwrap_or_default());
                }
                _ => {}
            }
        }
    }
    support
}

/// The string constant the class's own `getName()Ljava/lang/String;`
/// returns when its code is one `ldc` of a string and `areturn`.
fn constant_name(class_file: &ClassFile, bytes: &[u8]) -> Option<SmolStr> {
    use cafebabe::attributes::AttributeData;
    let method = class_file.methods.iter().find(|m| {
        m.name == "getName"
            && m.descriptor.to_string() == "()Ljava/lang/String;"
            && !m.access_flags.contains(MethodAccessFlags::STATIC)
    })?;
    let code = method.attributes.iter().find_map(|a| match &a.data {
        AttributeData::Code(code) => Some(code),
        _ => None,
    })?;
    let index = match *code.code {
        [LDC, index, ARETURN] => u16::from(index),
        [LDC_W, high, low, ARETURN] => u16::from_be_bytes([high, low]),
        _ => return None,
    };
    string_constants(bytes).remove(&usize::from(index))
}

/// Why javac's `ClassReader.readMethod` rejects an interface's class file
/// older than version 52.0 that declares a method with a body: a default
/// method (`invalid.default.interface`) or a static one
/// (`invalid.static.interface`), in the words of javac's English messages.
/// A static initializer is allowed.
fn method_in_old_interface(class_file: &ClassFile) -> Option<SmolStr> {
    if !class_file
        .access_flags
        .contains(ClassAccessFlags::INTERFACE)
        || class_file.major_version >= 52
    {
        return None;
    }
    let method = class_file
        .methods
        .iter()
        .find(|m| !m.access_flags.contains(MethodAccessFlags::ABSTRACT) && m.name != "<clinit>")?;
    let kind = if method.access_flags.contains(MethodAccessFlags::STATIC) {
        "static"
    } else {
        "default"
    };
    Some(SmolStr::from(format!(
        "{kind} method found in version {}.{} classfile",
        class_file.major_version, class_file.minor_version
    )))
}

/// The `ElementType` constant names of a class's
/// `@java.lang.annotation.Target`, a runtime-retained annotation whose
/// `value` javac writes as an array, or `None` when it carries none.
fn annotation_targets(
    attributes: &[cafebabe::attributes::AttributeInfo<'_>],
) -> Option<Vec<SmolStr>> {
    use cafebabe::attributes::{AnnotationElementValue, AttributeData};
    let constant = |value: &AnnotationElementValue<'_>| match value {
        AnnotationElementValue::EnumConstant { const_name, .. } => {
            Some(SmolStr::new(const_name.as_ref()))
        }
        _ => None,
    };
    attributes.iter().find_map(|attr| {
        let AttributeData::RuntimeVisibleAnnotations(annotations) = &attr.data else {
            return None;
        };
        let target = annotations
            .iter()
            .find(|a| a.type_descriptor.to_string() == "Ljava/lang/annotation/Target;")?;
        let value = target.elements.iter().find(|e| e.name == "value")?;
        Some(match &value.value {
            AnnotationElementValue::ArrayValue(values) => {
                values.iter().filter_map(constant).collect()
            }
            single => constant(single).into_iter().collect(),
        })
    })
}

/// The binary names of a class's annotations (package segments separated by
/// `.`, nested classes keeping `$`), those kept for run time and those only
/// the class file keeps.
fn class_annotations(attributes: &[cafebabe::attributes::AttributeInfo<'_>]) -> Vec<SmolStr> {
    use cafebabe::attributes::AttributeData;
    attributes
        .iter()
        .filter_map(|attr| match &attr.data {
            AttributeData::RuntimeVisibleAnnotations(annotations)
            | AttributeData::RuntimeInvisibleAnnotations(annotations) => Some(annotations),
            _ => None,
        })
        .flatten()
        .filter_map(|annotation| {
            let descriptor = annotation.type_descriptor.to_string();
            let name = descriptor.strip_prefix('L')?.strip_suffix(';')?;
            Some(SmolStr::new(name.replace('/', ".")))
        })
        .collect()
}

/// Whether a class carries `@java.lang.annotation.Documented`, a
/// runtime-retained annotation.
fn documented(attributes: &[cafebabe::attributes::AttributeInfo<'_>]) -> bool {
    use cafebabe::attributes::AttributeData;
    attributes.iter().any(|attr| match &attr.data {
        AttributeData::RuntimeVisibleAnnotations(annotations) => annotations
            .iter()
            .any(|a| a.type_descriptor.to_string() == "Ljava/lang/annotation/Documented;"),
        _ => false,
    })
}

/// Whether a class, field or method carries
/// `@jdk.internal.javac.PreviewFeature`, which `ct.sym` writes as an
/// invisible `Ljdk/internal/PreviewFeature+Annotation;`, in the package
/// `jdk.internal` rather than `jdk.internal.javac`, and whether its
/// `reflective` element is `true`.
fn preview_api(attributes: &[cafebabe::attributes::AttributeInfo<'_>]) -> PreviewApi {
    use cafebabe::attributes::{AnnotationElementValue, AttributeData};
    for attr in attributes {
        let (AttributeData::RuntimeVisibleAnnotations(annotations)
        | AttributeData::RuntimeInvisibleAnnotations(annotations)) = &attr.data
        else {
            continue;
        };
        for annotation in annotations {
            let descriptor = annotation.type_descriptor.to_string();
            if !(descriptor.starts_with("Ljdk/internal/javac/PreviewFeature")
                || descriptor == "Ljdk/internal/PreviewFeature+Annotation;")
            {
                continue;
            }
            let reflective = annotation.elements.iter().any(|e| {
                e.name == "reflective"
                    && matches!(e.value, AnnotationElementValue::BooleanConstant(v) if v != 0)
            });
            return if reflective {
                PreviewApi::Reflective
            } else {
                PreviewApi::Preview
            };
        }
    }
    PreviewApi::None
}

fn parse_method(
    method: &MethodInfo,
    inner_outer_fqn: Option<&str>,
    owner: &str,
    owner_is_interface: bool,
) -> Option<(MemberStub, bool)> {
    // A bridge method (JVM Spec §4.6, `ACC_BRIDGE`) is a compiler-synthesized
    // forwarder emitted for a covariant-return override — extremely common
    // throughout fluent, self-typed builder hierarchies (AssertJ's
    // `AbstractAssert<SELF, ACTUAL>` family overrides `isEqualTo`/etc. at
    // every level to narrow its return type to `SELF`, and javac backfills a
    // bridge with the erased supertype's return type at each override site
    // for binary compatibility). `javac` itself never considers a bridge
    // during source-level overload resolution — it exists purely for JVM
    // dispatch — so surfacing it as a real candidate here made overload
    // resolution for a receiver-qualified bytecode call nondeterministic
    // between the intended, precisely-typed override and its own erased
    // bridge (whichever the classfile happened to list, list first, or
    // otherwise let win the applicability comparison), sometimes resolving
    // a chained call's return type to the bridge's much coarser erased type
    // instead of the real declaration's.
    // A synthetic method (`ACC_SYNTHETIC`), such as a lambda body
    // `lambda$task$0`, has no source declaration either, and javac never
    // resolves a name to one.
    // A static initializer, `<clinit>` (JVM Spec §2.9.2), has no name a
    // program can call, so it is no member either.
    if method.access_flags.contains(MethodAccessFlags::BRIDGE)
        || method.access_flags.contains(MethodAccessFlags::SYNTHETIC)
        || method.name == "<clinit>"
    {
        return None;
    }
    let name = method.name.as_ref();

    let (kind, visibility, modality) = if name == "<init>" {
        // A constructor keeps its own access: a private or protected one is
        // as inaccessible from outside as a method of that access.
        (
            MemberKind::Constructor {
                is_vararg: method.access_flags.contains(MethodAccessFlags::VARARGS),
            },
            classify_method_access(&method.access_flags),
            Modality::default(),
        )
    } else {
        let visibility = classify_method_access(&method.access_flags);
        let modality = if method.access_flags.contains(MethodAccessFlags::ABSTRACT) {
            Modality::Abstract
        } else if method.access_flags.contains(MethodAccessFlags::FINAL) {
            Modality::Final
        } else {
            Modality::Concrete
        };

        let kind = MemberKind::Method {
            is_static: method.access_flags.contains(MethodAccessFlags::STATIC),
            // JVM Spec 4.6: an interface method that is not abstract, static
            // or private is a default method.
            is_default: owner_is_interface
                && !method.access_flags.intersects(
                    MethodAccessFlags::ABSTRACT
                        | MethodAccessFlags::STATIC
                        | MethodAccessFlags::PRIVATE,
                ),
            is_vararg: method.access_flags.contains(MethodAccessFlags::VARARGS),
        };

        (kind, visibility, modality)
    };

    let mut signature = MemberSignature {
        param_types: method
            .descriptor
            .parameters
            .iter()
            .map(field_type)
            .collect(),
        return_type: Some(match &method.descriptor.return_type {
            ReturnDescriptor::Return(ty) => field_type(ty),
            ReturnDescriptor::Void => TypeRef::simple("void"),
        }),
        ..MemberSignature::default()
    };

    // Evaluated against the erased descriptor before reading member attributes
    // (`Signature` / annotations), matching javac 25's `ClassReader.readMethod`.
    let is_native = matches!(kind, MemberKind::Method { .. })
        && method.access_flags.contains(MethodAccessFlags::NATIVE);
    let (owner_package, owner_class) = owner.rsplit_once('.').unwrap_or(("", owner));
    let sole_array_param = is_native
        .then(|| match signature.param_types.as_slice() {
            [TypeRef::Array { inner, dims: 1 }] => match inner.as_ref() {
                TypeRef::Single(elem) => Some(ArrayParamElement::Binary(elem.as_str())),
                _ => None,
            },
            _ => None,
        })
        .flatten();
    let polymorphic_signature =
        is_signature_polymorphic(owner_package, owner_class, is_native, sole_array_param);

    // A generic method's `Signature` attribute (JVM Spec §4.7.9) carries its
    // *unerased* param/return types (`List<E>.get(int)` returns `TE;`, a real
    // type-variable reference) — the descriptor above is always erasure-only
    // (`()Ljava/lang/Object;`), which is indistinguishable from a method that
    // genuinely returns `Object`. Preferring the signature's types when
    // present lets a receiver's actual type arguments be substituted back in
    // at the call site; without this, every bytecode generic method's return
    // type looked like a concrete (wrong) type rather than the type variable
    // it actually is.
    // The thrown types come from the `Exceptions` attribute (JVM Spec §4.7.5),
    // erased; a generic `Signature` that names thrown types, `throws E`,
    // replaces them below, because it keeps the type variable.
    for attr in &method.attributes {
        if let cafebabe::attributes::AttributeData::Exceptions(names) = &attr.data {
            signature.throws = names
                .iter()
                .map(|n| TypeRef::simple(n.replace('/', ".")))
                .collect();
        }
    }
    let mut has_generic_signature = false;
    for attr in &method.attributes {
        if let cafebabe::attributes::AttributeData::Signature(sig) = &attr.data
            && let Ok((type_params, param_types, return_type, throws)) =
                crate::signature::parse_method_signature(sig)
        {
            has_generic_signature = true;
            signature.type_params = type_params;
            signature.param_types = param_types;
            if let Some(rt) = return_type {
                signature.return_type = Some(rt);
            }
            if !throws.is_empty() {
                signature.throws = throws;
            }
            break;
        }
    }

    // JVM Spec §4.7.9 / JLS §15.9.3: a non-static inner class constructor's
    // bytecode descriptor prepends the mandated enclosing-instance parameter
    // (`this$0`), whereas a generic `Signature` attribute omits it. Strip that
    // leading parameter when descriptor-derived so source calls (`super()`,
    // `outer.new Inner()`) match declared arity.
    if !has_generic_signature
        && name == "<init>"
        && let Some(outer_fqn) = inner_outer_fqn
        && matches!(
            signature.param_types.first(),
            Some(TypeRef::Single(first)) if first.as_str() == outer_fqn
        )
    {
        signature.param_types.remove(0);
    }

    // Generic signatures and inner constructors may omit synthetic JVM slots.
    // Drop hidden slots only when that restores exact alignment.
    if let Some(params) = method.attributes.iter().find_map(|attr| match &attr.data {
        cafebabe::attributes::AttributeData::MethodParameters(params) => Some(params),
        _ => None,
    }) {
        use cafebabe::attributes::MethodParameterAccessFlags as Flags;

        let arity = signature.param_types.len();
        let hidden = Flags::SYNTHETIC | Flags::MANDATED;
        let names: Box<[_]> = params
            .iter()
            .filter(|p| params.len() == arity || !p.access_flags.intersects(hidden))
            .map(|p| {
                p.name
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .map(SmolStr::new)
            })
            .collect();
        if names.len() == arity && names.iter().any(Option::is_some) {
            signature.param_names = names;
        }
    }
    // A class compiled with `-g` and without `-parameters` still names its
    // parameters in the `LocalVariableTable` of a method with a body.
    if signature.param_names.is_empty()
        && let Some(mut names) = debug_parameter_names(method)
    {
        // An inner class's constructor takes its enclosing instance first in
        // the descriptor, which the signature leaves out.
        if inner_outer_fqn.is_some()
            && name == "<init>"
            && names.len() == signature.param_types.len() + 1
        {
            names = names[1..].into();
        }
        if names.len() == signature.param_types.len() && names.iter().any(Option::is_some) {
            signature.param_names = names;
        }
    }

    let type_annotations = crate::nullability::declared_annotations(&method.attributes);
    Some((
        MemberStub {
            name: SmolStr::from(name),
            kind,
            visibility,
            modality,
            signature,
            nullability: crate::nullability::default_nullability(&type_annotations),
            param_nullability: Vec::new(),
            type_annotations,
            param_type_annotations: Vec::new(),
            jvm_descriptor: SmolStr::new(method.descriptor.to_string()),
            kotlin_only: false,
            kotlin_info: None,
            deprecation: deprecation(&method.attributes),
            preview: preview_api(&method.attributes),
            restricted: restricted(&method.attributes),
            polymorphic_signature,
        },
        has_generic_signature,
    ))
}

/// The parameter names the `LocalVariableTable` of `method`'s `Code`
/// attribute gives (JVMS 4.7.13), in descriptor order: each parameter is the
/// entry that is live from the first instruction in the parameter's local
/// variable slot, after `this` for an instance method, a `long` or `double`
/// taking two slots. `None` when the method has no body or no table, or the
/// table names no parameter.
fn debug_parameter_names(method: &MethodInfo) -> Option<Box<[Option<SmolStr>]>> {
    use cafebabe::attributes::AttributeData;

    let code = method.attributes.iter().find_map(|attr| match &attr.data {
        AttributeData::Code(code) => Some(code),
        _ => None,
    })?;
    let mut table = FxHashMap::default();
    for entry in code
        .attributes
        .iter()
        .filter_map(|attr| match &attr.data {
            AttributeData::LocalVariableTable(entries) => Some(entries),
            _ => None,
        })
        .flatten()
        .filter(|entry| entry.start_pc == 0)
    {
        table.entry(entry.index).or_insert(entry.name.as_ref());
    }
    if table.is_empty() {
        return None;
    }
    let mut slot = u16::from(!method.access_flags.contains(MethodAccessFlags::STATIC));
    let mut names = Vec::with_capacity(method.descriptor.parameters.len());
    for param in &method.descriptor.parameters {
        let wide = param.dimensions == 0
            && matches!(param.field_type, FieldType::Long | FieldType::Double);
        names.push(
            table
                .get(&slot)
                .copied()
                .filter(|name| !is_synthetic_parameter_name(name))
                .map(SmolStr::new),
        );
        // A class file is untrusted: more parameters than slots is no table.
        slot = slot.checked_add(if wide { 2 } else { 1 })?;
    }
    let names: Box<[Option<SmolStr>]> = names.into();
    names.iter().any(Option::is_some).then_some(names)
}

/// Whether a `LocalVariableTable` name is one a compiler gives a parameter
/// of its own making, not a name a source writes: javac's `this$0`, kotlinc's
/// `$this$ext` (an extension receiver), `$receiver`, `$completion` and
/// `<set-?>` (a default setter's value).
fn is_synthetic_parameter_name(name: &str) -> bool {
    name.starts_with('<')
        || name.starts_with("this$")
        || name.starts_with("$this")
        || name.starts_with("$receiver")
        || name.starts_with("$completion")
        || name.starts_with("$enum$")
}

/// Whether a method carries `@jdk.internal.javac.Restricted`, which
/// `ct.sym` writes as an invisible `jdk/internal/javac/Restricted+Annotation`.
fn restricted(attributes: &[cafebabe::attributes::AttributeInfo<'_>]) -> bool {
    use cafebabe::attributes::AttributeData;
    attributes.iter().any(|attr| match &attr.data {
        AttributeData::RuntimeVisibleAnnotations(annotations)
        | AttributeData::RuntimeInvisibleAnnotations(annotations) => annotations.iter().any(|a| {
            let descriptor = a.type_descriptor.to_string();
            descriptor == "Ljdk/internal/javac/Restricted;"
                || descriptor == "Ljdk/internal/javac/Restricted+Annotation;"
        }),
        _ => false,
    })
}

fn classify_field_access(flags: &FieldAccessFlags) -> (Visibility, Modality) {
    let visibility = if flags.contains(FieldAccessFlags::PUBLIC) {
        Visibility::Public
    } else if flags.contains(FieldAccessFlags::PROTECTED) {
        Visibility::Protected
    } else if flags.contains(FieldAccessFlags::PRIVATE) {
        Visibility::Private
    } else {
        Visibility::Package
    };

    let modality = if flags.contains(FieldAccessFlags::FINAL) {
        Modality::Final
    } else {
        Modality::Concrete
    };

    (visibility, modality)
}

fn classify_method_access(flags: &MethodAccessFlags) -> Visibility {
    if flags.contains(MethodAccessFlags::PUBLIC) {
        Visibility::Public
    } else if flags.contains(MethodAccessFlags::PROTECTED) {
        Visibility::Protected
    } else if flags.contains(MethodAccessFlags::PRIVATE) {
        Visibility::Private
    } else {
        Visibility::Package
    }
}

/// Use the class reader's descriptor tree directly. A valid JVM name
/// may contain a closing parenthesis inside a parameter type.
fn field_type(descriptor: &FieldDescriptor<'_>) -> TypeRef {
    let element = match &descriptor.field_type {
        FieldType::Byte => TypeRef::simple("byte"),
        FieldType::Char => TypeRef::simple("char"),
        FieldType::Double => TypeRef::simple("double"),
        FieldType::Float => TypeRef::simple("float"),
        FieldType::Integer => TypeRef::simple("int"),
        FieldType::Long => TypeRef::simple("long"),
        FieldType::Short => TypeRef::simple("short"),
        FieldType::Boolean => TypeRef::simple("boolean"),
        FieldType::Object(class) => class_name_to_typeref(class),
    };
    if descriptor.dimensions == 0 {
        element
    } else {
        TypeRef::array(element, descriptor.dimensions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A class file named `Test`, extending `Object`, with access flags
    /// `flags` at version `major.0`, one method `test()V` with
    /// `method_flags` and no code, and the class attribute bytes `attribute`
    /// named by the constant pool's entry 7 when given. The pool holds the
    /// UTF-8 entries `extra` from index 8 on.
    fn class_bytes(
        major: u16,
        flags: u16,
        method_flags: u16,
        attribute: Option<(&str, &[u8])>,
        extra: &[&str],
    ) -> Vec<u8> {
        let mut pool: Vec<Vec<u8>> = Vec::new();
        let utf8 = |s: &str| {
            let mut e = vec![1];
            e.extend((s.len() as u16).to_be_bytes());
            e.extend(s.as_bytes());
            e
        };
        pool.push(utf8("Test"));
        pool.push(vec![7, 0, 1]);
        pool.push(utf8("java/lang/Object"));
        pool.push(vec![7, 0, 3]);
        pool.push(utf8("test"));
        pool.push(utf8("()V"));
        pool.push(utf8(attribute.map_or("Unused", |(name, _)| name)));
        for s in extra {
            pool.push(utf8(s));
        }
        let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0];
        out.extend(major.to_be_bytes());
        out.extend((pool.len() as u16 + 1).to_be_bytes());
        for entry in &pool {
            out.extend(entry);
        }
        out.extend(flags.to_be_bytes());
        out.extend([0, 2, 0, 4, 0, 0, 0, 0, 0, 1]);
        out.extend(method_flags.to_be_bytes());
        out.extend([0, 5, 0, 6, 0, 0]);
        match attribute {
            Some((_, bytes)) => {
                out.extend([0, 1, 0, 7]);
                out.extend((bytes.len() as u32).to_be_bytes());
                out.extend(bytes);
            }
            None => out.extend([0, 0]),
        }
        out
    }

    /// A class file header and a constant pool of `entries`, each one slot.
    fn pool_bytes(entries: &[&[u8]]) -> Vec<u8> {
        let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 61];
        out.extend((entries.len() as u16 + 1).to_be_bytes());
        for entry in entries {
            out.extend(*entry);
        }
        out.extend([0; 14]);
        out
    }

    #[test]
    fn class_read_guard_validates_enclosing_method_text() {
        for descriptor in [&[0xff][..], &[0xed, 0xa0, 0x80]] {
            let mut bytes = class_bytes(61, 0x21, 1, Some(("EnclosingMethod", &[0, 4, 0, 9])), &[]);
            let mut cursor = ClassCursor::at_pool(&bytes);
            cursor.pool(|_| {}).unwrap();
            let at = cursor.at;
            let mut entries = vec![1, 0, descriptor.len() as u8];
            entries.extend_from_slice(descriptor);
            entries.extend([12, 0, 5, 0, 8]);
            bytes.splice(at..at, entries);
            bytes[9] += 2;
            assert!(read_class(&bytes).is_err());
            // The bad byte has a lenient repair. A lone surrogate does
            // not represent a Unicode scalar and cannot be decoded.
            let parsed = parse_class_from_bytes(&bytes);
            if descriptor.len() == 1 {
                assert!(parsed.unwrap().read_notes.invalid_utf8);
            } else {
                assert!(parsed.is_err());
            }
        }
    }

    #[test]
    fn class_read_guard_bounds_bootstrap_attribute_scans() {
        let count = 10_000u16;
        let mut bytes = class_bytes(61, 0x21, 1, None, &[]);
        let mut cursor = ClassCursor::at_pool(&bytes);
        cursor.pool(|_| {}).unwrap();
        let at = cursor.at;
        let mut entries = vec![12, 0, 5, 0, 6];
        entries.extend([18, 0, 0, 0, 8].repeat(usize::from(count)));
        bytes.splice(at..at, entries);
        bytes[8..10].copy_from_slice(&(count + 9).to_be_bytes());
        bytes.truncate(bytes.len() - 2);
        bytes.extend(count.to_be_bytes());
        bytes.extend([0, 7, 0, 0, 0, 0].repeat(usize::from(count)));
        assert!(limits::check(&bytes).is_err());
    }

    #[test]
    fn class_read_guard_charges_descriptor_types_once_per_parameter() {
        let descriptor = format!("({})V", "Ljava/lang/Object;".repeat(200));
        let mut bytes = single_method_class_bytes("Test", 0x0101, &descriptor);
        let mut cursor = ClassCursor::at_pool(&bytes);
        cursor.pool(|_| {}).unwrap();
        let at = cursor.at;
        let mut names = Vec::new();
        let mut methods = Vec::new();
        for index in 7..337u16 {
            let name = format!("m{index}");
            names.extend([1, 0, name.len() as u8]);
            names.extend_from_slice(name.as_bytes());
            methods.extend([1, 1]);
            methods.extend(index.to_be_bytes());
            methods.extend([0, 6, 0, 0]);
        }
        bytes.splice(at..at, names);
        bytes[8..10].copy_from_slice(&337u16.to_be_bytes());
        bytes.truncate(bytes.len() - 12);
        bytes.extend(330u16.to_be_bytes());
        bytes.extend(methods);
        bytes.extend([0, 0]);
        assert_eq!(parse_class_from_bytes(&bytes).unwrap().members.len(), 330);
    }

    #[test]
    fn class_read_guard_links_each_annotated_method_once() {
        let mut bytes = class_bytes(61, 0x21, 1, None, &["RuntimeVisibleAnnotations", "LA;"]);
        bytes.truncate(bytes.len() - 4);
        bytes.extend([0, 1, 0, 8, 0, 0, 0, 6, 0, 1, 0, 9, 0, 0, 0, 0]);
        let mut stub = parse_class_from_bytes(&bytes).unwrap();
        // Two metadata functions name the one annotated test()V.
        crate::kotlin_metadata::enrich_class_stub_with_kotlin_metadata(
            &mut stub,
            crate::kotlin_metadata::MetadataAnnotation {
                kind: 1,
                data1: vec![format!(
                    "\0\0{}",
                    "\x4a\x06\x10\0\x1a\x02\x30\x01".repeat(2)
                )],
                data2: vec!["test".into(), "kotlin/Unit".into()],
                ..Default::default()
            },
        );
        read_kotlin_binary_annotations(&read_class(&bytes).unwrap(), &mut stub);
        let counts: Vec<_> = stub
            .members
            .iter()
            .map(|m| {
                m.kotlin_info
                    .as_ref()
                    .unwrap()
                    .function()
                    .unwrap()
                    .annotations
                    .len()
            })
            .collect();
        assert_eq!(counts, [1, 0]);
    }

    #[test]
    fn class_read_guard_combines_flag_and_text_recovery() {
        let mut bytes = class_bytes(
            61,
            0x21,
            1,
            None,
            &["MethodParameters", "MethodParameters", "(I)V"],
        );
        bytes.truncate(bytes.len() - 5);
        // The method uses descriptor #10 and attribute name #8. Slot
        // #9 holds the same name but isn't referenced.
        bytes.extend([10, 0, 1, 0, 8, 0, 0, 0, 5, 1, 0, 5, 0, 1, 0, 0]);
        let normal = parse_class_from_bytes(&bytes);
        bytes[13] = 0xff;
        let recovered = parse_class_from_bytes(&bytes);
        assert_eq!(normal.unwrap().fqn, "Test");
        assert_eq!(recovered.unwrap().fqn, "?est");
    }

    #[test]
    fn class_read_guard_preserves_jvm_class_names_in_method_descriptors() {
        let bytes = single_method_class_bytes("Test", 1, "(Lp/Paren)Name;I)V");
        let stub = parse_class_from_bytes(&bytes).unwrap();
        let method = &stub.members[0].signature;
        assert_eq!(
            method.param_types,
            [TypeRef::simple("p.Paren)Name"), TypeRef::simple("int")]
        );
        assert_eq!(method.return_type, Some(TypeRef::simple("void")));
    }

    #[test]
    fn class_read_guard_bounds_repeated_text_before_annotation_decoding() {
        let text = "a".repeat(32 * 1024);
        let mut annotation = vec![0, 1, 0, 8, 0, 1, 0, 5, b'['];
        annotation.extend(2050u16.to_be_bytes());
        for _ in 0..2050 {
            annotation.extend([b's', 0, 9]);
        }
        let bytes = class_bytes(
            61,
            0x21,
            1,
            Some(("RuntimeVisibleAnnotations", &annotation)),
            &["LA;", &text],
        );
        assert!(read_class(&bytes).is_err());
        // The same bytes in an opaque attribute are not pool references.
        let opaque = class_bytes(61, 0x21, 1, Some(("Opaque", &annotation)), &["LA;", &text]);
        assert!(read_class(&opaque).is_ok());
    }

    #[test]
    fn class_read_guard_bounds_annotation_recursion_and_nested_attributes() {
        let mut value = [b'[', 0, 1].repeat(33);
        value.extend([b's', 0, 5]);
        let default = class_bytes(61, 0x21, 1, Some(("AnnotationDefault", &value)), &[]);
        let mut code = vec![0; 10];
        code.extend([0, 1, 0, 7, 0, 0, 0, 12]);
        code.extend([0; 12]);
        let nested = class_bytes(61, 0x21, 1, Some(("Code", &code)), &[]);
        let truncated = class_bytes(61, 0x21, 1, Some(("AnnotationDefault", b"[")), &[]);
        for (bytes, reason) in [
            (default, "annotation values nest more than 32 deep"),
            (nested, "Code and Record attributes cannot be nested"),
            (truncated, "invalid class structure"),
        ] {
            assert!(matches!(
                read_class(&bytes),
                Err(ParseError::ParseFailed(message)) if message == reason
            ));
        }
    }

    #[test]
    fn class_read_guard_requires_both_slots_of_a_long_or_double() {
        let mut bytes = class_bytes(61, 0x21, 1, None, &[]);
        let mut cursor = ClassCursor::at_pool(&bytes);
        cursor.pool(|_| {}).unwrap();
        let at = cursor.at;
        bytes.splice(at..at, [5, 0, 0, 0, 0, 0, 0, 0, 0]);
        bytes[9] += 1;
        assert!(read_class(&bytes).is_err());
        bytes[9] += 1;
        assert!(read_class(&bytes).is_ok());
    }

    #[test]
    fn a_switch_count_in_the_code_asks_for_no_memory() {
        // `lookupswitch` with 0x7FFF_FFFF pairs, in the code of `test()V`.
        let mut code = vec![0, 1, 0, 1, 0, 0, 0, 12];
        code.extend([0xAB, 0, 0, 0, 0, 0, 0, 0, 0x7F, 0xFF, 0xFF, 0xFF]);
        code.extend([0, 0, 0, 0]);
        let mut bytes = class_bytes(61, 0x21, 0x0001, None, &["Code"]);
        // Give the method, which ends in no attribute, the `Code` entry.
        let count_at = bytes.len() - 4;
        assert_eq!(bytes[count_at..], [0, 0, 0, 0]);
        bytes.truncate(count_at);
        bytes.extend([0, 1, 0, 8]);
        bytes.extend((code.len() as u32).to_be_bytes());
        bytes.extend(code);
        bytes.extend([0, 0]);
        let stub = parse_class_from_bytes(&bytes).unwrap();
        assert_eq!(stub.fqn.as_str(), "Test");
    }

    #[test]
    fn incomplete_bundle_instructions_do_not_supply_partial_pairs() {
        let bytes = pool_bytes(&[&[1, 0, 1, b'a'], &[8, 0, 1]]);
        for code in [
            &[LDC, 2, LDC, 2, LDC][..],
            &[LDC, 2, LDC, 9, LDC, 2, ARETURN],
            &[LDC, 2, LDC, 2, 0xAA],
            &[LDC, 2, ARETURN],
            &[LDC, 2, LDC, 2, 0x11, ARETURN],
        ] {
            assert!(loaded_strings(&bytes, code).is_none());
        }
    }

    #[test]
    fn loaded_strings_follow_the_instructions() {
        let bytes = pool_bytes(&[&[1, 0, 1, b'a'], &[8, 0, 1]]);
        // `sipush` with operands that look like `ldc #2`, then `ldc #2`,
        // `ldc_w #2` and `areturn`.
        let code = [0x11, LDC, 2, LDC, 2, LDC_W, 0, 2, ARETURN];
        assert_eq!(loaded_strings(&bytes, &code).unwrap(), ["a", "a"]);
    }

    /// The class file of the class `class`, whose `getName()` loads the
    /// string spelled by the modified UTF-8 `name` with `ldc` or `ldc_w`.
    fn named_class(class: &[u8], name: &[u8], wide: bool) -> Vec<u8> {
        let utf8 = |text: &[u8]| {
            let mut entry = vec![1];
            entry.extend((text.len() as u16).to_be_bytes());
            entry.extend(text);
            entry
        };
        let entries = [
            utf8(class),
            vec![7, 0, 1],
            utf8(b"getName"),
            utf8(b"()Ljava/lang/String;"),
            utf8(b"Code"),
            utf8(name),
            vec![8, 0, 6],
        ];
        let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 61, 0, 8];
        out.extend(entries.concat());
        // Public and super, class #2, no superclass, interfaces or fields.
        out.extend([0, 0x21, 0, 2, 0, 0, 0, 0, 0, 0]);
        let code: &[u8] = if wide {
            &[LDC_W, 0, 7, ARETURN]
        } else {
            &[LDC, 7, ARETURN]
        };
        let mut attribute = vec![0, 1, 0, 1];
        attribute.extend((code.len() as u32).to_be_bytes());
        attribute.extend(code);
        attribute.extend([0, 0, 0, 0]);
        // One method, `public getName`, with one attribute, `Code`.
        out.extend([0, 1, 0, 1, 0, 3, 0, 4, 0, 1, 0, 5]);
        out.extend((attribute.len() as u32).to_be_bytes());
        out.extend(attribute);
        out.extend([0, 0]);
        out
    }

    #[test]
    fn a_constant_name_is_decoded_as_a_jvm_string() {
        // A supplementary character is a surrogate pair of three bytes each,
        // and NUL is two bytes.
        let name = b"a\xED\xA0\xBD\xED\xB8\x80\xC0\x80b";
        for wide in [false, true] {
            // A class name that isn't UTF-8 takes the lenient reading.
            for class in [&b"Test"[..], &b"Te\xFFt"[..]] {
                let stub = parse_class_from_bytes(&named_class(class, name, wide)).unwrap();
                assert_eq!(stub.constant_name.as_deref(), Some("a\u{1F600}\0b"));
            }
            // A malformed name is read only by the lenient reading, as `?`.
            let malformed = |class: &[u8]| {
                let bytes = named_class(class, b"a\xFFb", wide);
                parse_class_from_bytes(&bytes).unwrap().constant_name
            };
            assert_eq!(malformed(b"Test"), None);
            assert_eq!(malformed(b"Te\xFFt").as_deref(), Some("a?b"));
        }
    }

    #[test]
    fn entries_that_name_each_other_are_refused_before_they_are_linked() {
        // Each pool with the first entry that names the wrong kind.
        let cycles: [(usize, &[&[u8]]); 4] = [
            // A method reference and its name and type, as the fuzzer found.
            (
                3,
                &[&[10, 0, 2, 0, 3], &[7, 0, 4], &[12, 0, 1, 0, 4], &[1, 0, 0]],
            ),
            // Two class entries.
            (1, &[&[7, 0, 2], &[7, 0, 1]]),
            // A method handle and a method type.
            (1, &[&[15, 5, 0, 2], &[16, 0, 1]]),
            // Each pass finds an earlier failure: class, dynamic, handle.
            (1, &[&[15, 5, 0, 2], &[17, 0, 0, 0, 3], &[7, 0, 1]]),
        ];
        for (entry, pool) in cycles {
            let bytes = pool_bytes(pool);
            let error = parse_class_from_bytes(&bytes).unwrap_err().to_string();
            assert!(
                error.contains(&format!(
                    "entry {entry} refers to an entry of the wrong kind"
                )),
                "{error}"
            );
        }
    }

    #[test]
    fn a_long_in_the_last_slot_ends_the_pool() {
        let count = u16::MAX;
        let mut bytes = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 61];
        bytes.extend(count.to_be_bytes());
        for _ in 1..count - 1 {
            bytes.extend([1, 0, 0]);
        }
        bytes.extend([5, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(invalid_utf8_in_pool(&bytes), Some(false));
        assert!(
            read_class(&bytes)
                .unwrap_err()
                .to_string()
                .contains("slot count")
        );
    }

    /// The fixtures in `tests/fixtures/inner` are javac 25's output, with
    /// `--add-exports java.base/jdk.internal=ALL-UNNAMED`, for
    ///
    /// ```java
    /// public class Outer {
    ///     public class Plain { public Plain(int x) {} }
    ///     public class SelfTyped { public SelfTyped(Outer other) {} }
    ///     public class Identity {
    ///         public Identity(int x, @jdk.internal.RequiresIdentity Object key) {}
    ///     }
    /// }
    /// public class GenericOuter<T> {
    ///     public class Generic { public Generic(T value) {} }
    /// }
    /// ```
    fn inner_fixture(name: &str) -> Vec<u8> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../tests/crates/vlie-stubs-tests/tests/fixtures/inner")
            .join(format!("{name}.class"));
        std::fs::read(&path).unwrap()
    }

    /// `tests/fixtures/iface` holds javac 25's `--release 17` output for
    /// ```java
    /// public interface I {
    ///     default void m() {}
    ///     static void s() {}
    ///     private void p() {}
    ///     void a();
    /// }
    /// class Other {}
    /// ```
    /// compiled from `I.java`.
    fn iface_fixture(name: &str) -> Vec<u8> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../tests/crates/vlie-stubs-tests/tests/fixtures/iface")
            .join(format!("{name}.class"));
        std::fs::read(&path).unwrap()
    }

    #[test]
    fn only_a_non_abstract_non_static_non_private_interface_method_is_default() {
        let stub = parse_class_from_bytes(&iface_fixture("I")).unwrap();
        let is_default = |name: &str| {
            stub.members.iter().find_map(|m| match m.kind {
                MemberKind::Method { is_default, .. } if m.name == name => Some(is_default),
                _ => None,
            })
        };
        assert_eq!(is_default("m"), Some(true));
        assert_eq!(is_default("s"), Some(false));
        assert_eq!(is_default("p"), Some(false));
        assert_eq!(is_default("a"), Some(false));
    }

    #[test]
    fn a_class_method_is_never_default() {
        let stub = parse_class_from_bytes(&class_bytes(61, 0x0021, 0x0001, None, &[])).unwrap();
        let method = stub.members.iter().find(|m| m.name == "test").unwrap();
        assert!(matches!(
            method.kind,
            MemberKind::Method {
                is_default: false,
                ..
            }
        ));
    }

    #[test]
    fn source_file_is_read_from_the_attribute() {
        let stub = parse_class_from_bytes(&iface_fixture("Other")).unwrap();
        assert_eq!(stub.fqn.as_str(), "Other");
        assert_eq!(stub.source_file.as_deref(), Some("I.java"));
    }

    /// The fixtures in `tests/fixtures/nullability` are javac 25's output,
    /// with `--release 17`, for these classes, compiled against local
    /// declarations of the annotations they use. JSpecify `@Nullable` is a
    /// `TYPE_USE` annotation, those on `Contested.both` but `@Nonnull` are
    /// declaration annotations too, and the others are declaration
    /// annotations alone:
    ///
    /// ```java
    /// @org.jspecify.annotations.NullMarked
    /// public class Marked {
    ///     public @Nullable String find(String key, @Nullable Object fallback) { return null; }
    /// }
    /// @javax.annotation.ParametersAreNonnullByDefault
    /// public class Defaulted {
    ///     @javax.annotation.CheckForNull public String name;
    ///     @org.jetbrains.annotations.NotNull public String get(String a, @CheckForNull String b) { return a; }
    /// }
    /// @NullMarked
    /// @ParametersAreNonnullByDefault
    /// public interface Contested {
    ///     @io.vertx.codegen.annotations.Nullable @org.jetbrains.annotations.NotNull
    ///     String both(@Nonnull(when = When.UNKNOWN) @Unmodifiable List<String> list, int plain);
    /// }
    /// ```
    fn nullability_fixture(name: &str) -> ClassStub {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../tests/crates/vlie-stubs-tests/tests/fixtures/nullability")
            .join(format!("{name}.class"));
        parse_class_from_bytes(&std::fs::read(&path).unwrap()).unwrap()
    }

    fn member<'a>(stub: &'a ClassStub, name: &str) -> &'a MemberStub {
        stub.members.iter().find(|m| m.name == name).unwrap()
    }

    /// `@NullMarked` makes the class's types non-null by default, and
    /// JSpecify's type-use `@Nullable` marks a return type and a parameter.
    #[test]
    fn jspecify_annotations_set_nullability() {
        use crate::class_stub::{MemberNullability as N, Nullability};
        let stub = nullability_fixture("Marked");
        assert_eq!(stub.nullability_default, Nullability::NonNull);
        let find = member(&stub, "find");
        assert_eq!(find.nullability, N::Nullable);
        assert_eq!(find.param_nullability, vec![N::Unknown, N::Nullable]);
    }

    /// Declaration annotations mark fields, returns and parameters, and
    /// `@ParametersAreNonnullByDefault` makes the unannotated parameters
    /// non-null.
    #[test]
    fn declaration_annotations_and_parameter_defaults_set_nullability() {
        use crate::class_stub::{MemberNullability as N, Nullability};
        let stub = nullability_fixture("Defaulted");
        assert_eq!(stub.nullability_default, Nullability::Unknown);
        assert_eq!(member(&stub, "name").nullability, N::Nullable);
        let get = member(&stub, "get");
        assert_eq!(get.nullability, N::NonNull);
        assert_eq!(get.param_nullability, vec![N::NonNull, N::Nullable]);
        assert_eq!(
            get.jvm_descriptor,
            "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"
        );
    }

    /// A stub keeps every annotation, because the options of the compilation
    /// that reads the class decide which of them count.
    #[test]
    fn a_stub_keeps_every_annotation_of_a_type() {
        let stub = nullability_fixture("Contested");
        assert_eq!(
            stub.nullability_scope_annotations,
            [
                "org.jspecify.annotations.NullMarked",
                "javax.annotation.ParametersAreNonnullByDefault"
            ]
        );
        let names = |annotations: &[crate::class_stub::JavaTypeAnnotation]| -> Vec<_> {
            annotations
                .iter()
                .map(|a| (a.fqn.to_string(), a.when.as_deref().map(str::to_owned)))
                .collect()
        };
        let both = member(&stub, "both");
        assert_eq!(
            names(&both.type_annotations),
            [
                ("io.vertx.codegen.annotations.Nullable".to_owned(), None),
                ("org.jetbrains.annotations.NotNull".to_owned(), None),
            ]
        );
        let [list, plain] = both.param_type_annotations.as_slice() else {
            panic!("two parameters: {:?}", both.param_type_annotations);
        };
        assert_eq!(
            names(list),
            [
                (
                    "javax.annotation.Nonnull".to_owned(),
                    Some("UNKNOWN".to_owned())
                ),
                ("org.jetbrains.annotations.Unmodifiable".to_owned(), None),
            ]
        );
        assert!(plain.is_empty());
    }

    fn constructor_params(stub: &ClassStub) -> Vec<TypeRef> {
        let ctors: Vec<_> = stub
            .members
            .iter()
            .filter(|m| matches!(m.kind, MemberKind::Constructor { .. }))
            .collect();
        assert_eq!(ctors.len(), 1, "{ctors:?}");
        ctors[0].signature.param_types.clone()
    }

    /// A non-generic inner class constructor's descriptor, `(LOuter;I)V`,
    /// loses its enclosing instance.
    #[test]
    fn an_inner_class_constructor_drops_its_enclosing_instance() {
        let stub = parse_class_from_bytes(&inner_fixture("Outer$Plain")).unwrap();
        assert!(stub.is_inner);
        assert_eq!(constructor_params(&stub), vec![TypeRef::simple("int")]);
    }

    /// `(LOuter;LOuter;)V` loses exactly one `Outer`: the second is the
    /// declared parameter.
    #[test]
    fn an_inner_class_constructor_keeps_a_declared_outer_parameter() {
        let stub = parse_class_from_bytes(&inner_fixture("Outer$SelfTyped")).unwrap();
        assert_eq!(constructor_params(&stub), vec![TypeRef::simple("Outer")]);
    }

    /// A generic constructor's `Signature`, `(TT;)V`, already leaves the
    /// enclosing instance out, so nothing more is dropped.
    #[test]
    fn a_generic_inner_class_constructor_keeps_its_signature_parameters() {
        let stub = parse_class_from_bytes(&inner_fixture("GenericOuter$Generic")).unwrap();
        let params = constructor_params(&stub);
        assert_eq!(params.len(), 1, "{params:?}");
        assert!(matches!(params[0], TypeRef::TypeVariable(_)), "{params:?}");
    }

    /// javac annotates only an inner class constructor's two source
    /// parameters, so `key` is parameter 1 of the member.
    #[test]
    fn an_inner_class_constructor_keeps_its_requires_identity_parameter() {
        let stub = parse_class_from_bytes(&inner_fixture("Outer$Identity")).unwrap();
        let ctor = stub
            .members
            .iter()
            .position(|m| matches!(m.kind, MemberKind::Constructor { .. }))
            .unwrap() as u32;
        assert_eq!(stub.requires_identity.params, vec![(ctor, 1)]);
    }

    /// An attribute that annotates every descriptor parameter, the
    /// enclosing instance included, drops the entry `MethodParameters`
    /// marks mandated.
    #[test]
    fn requires_identity_counts_an_annotated_enclosing_instance() {
        use cafebabe::attributes::{AttributeData, ParameterAnnotation};
        let bytes = inner_fixture("Outer$Identity");
        let mut class_file = cafebabe::parse_class(&bytes).unwrap();
        let ctor = class_file
            .methods
            .iter_mut()
            .find(|m| m.name == "<init>")
            .unwrap();
        for attr in &mut ctor.attributes {
            if let AttributeData::RuntimeVisibleParameterAnnotations(params) = &mut attr.data {
                params.insert(
                    0,
                    ParameterAnnotation {
                        annotations: Vec::new(),
                    },
                );
            }
        }
        let (member, generic) = parse_method(ctor, Some("Outer"), "Outer$Plain", false).unwrap();
        let shape = MethodShape::of(ctor, &member, generic, false, false);
        assert_eq!(shape.arity, 2);
        assert_eq!(shape.descriptor_arity, 3);
        assert_eq!(identity_params(&ctor.attributes, &shape), vec![1]);
    }

    /// A shape with no `MethodParameters`, as a class compiled without
    /// `-parameters` by an older javac has.
    fn shape(arity: usize, descriptor_arity: usize) -> MethodShape {
        MethodShape {
            arity,
            descriptor_arity,
            type_is_descriptor: arity == descriptor_arity,
            constructor: true,
            owner_enum: false,
            owner_local: false,
            hidden: None,
        }
    }

    /// A local class's constructor takes its enclosing instance first and
    /// its captured variables last, so an attribute annotating only the
    /// declared parameters starts after the enclosing instance, not at the
    /// descriptor's end, as javac's `ClassReader` places it.
    #[test]
    fn a_local_class_constructor_annotates_from_after_its_enclosing_instance() {
        // `(Outer this$0, Object declared, int captured)`, one entry.
        let local = MethodShape {
            owner_local: true,
            ..shape(3, 3)
        };
        assert_eq!(parameter_annotation_slots(1, &local), [Some(1)]);
        // An enum's constructor leads with its name and ordinal.
        let enum_ctor = MethodShape {
            owner_enum: true,
            ..shape(3, 3)
        };
        assert_eq!(parameter_annotation_slots(1, &enum_ctor), [Some(2)]);
        // A method of a member class has no heuristic: javac drops them.
        let method = MethodShape {
            constructor: false,
            ..shape(2, 2)
        };
        assert!(parameter_annotation_slots(1, &method).is_empty());
        // With `MethodParameters`, a hidden captured variable trailing the
        // declared parameter is skipped, wherever it sits.
        let flagged = MethodShape {
            owner_local: true,
            hidden: Some(vec![true, false, true]),
            ..shape(3, 3)
        };
        assert_eq!(parameter_annotation_slots(1, &flagged), [Some(1)]);
        assert_eq!(
            parameter_annotation_slots(
                3,
                &MethodShape {
                    arity: 1,
                    ..flagged
                }
            ),
            [None, Some(0), None]
        );
    }

    /// javac's `ClassReader.readMethod` rejects a method with a body in an
    /// interface's class file older than 52.0.
    #[test]
    fn an_old_interface_with_a_method_body_is_unreadable() {
        let interface = 0x0601;
        let default = parse_class_from_bytes(&class_bytes(51, interface, 0x0001, None, &[]));
        assert_eq!(
            default
                .unwrap()
                .unreadable
                .as_ref()
                .map(|reason| reason.reason().as_str()),
            Some("default method found in version 51.0 classfile")
        );
        let static_method = parse_class_from_bytes(&class_bytes(51, interface, 0x0009, None, &[]));
        assert_eq!(
            static_method
                .unwrap()
                .unreadable
                .as_ref()
                .map(|reason| reason.reason().as_str()),
            Some("static method found in version 51.0 classfile")
        );
        let abstract_method =
            parse_class_from_bytes(&class_bytes(51, interface, 0x0401, None, &[]));
        assert_eq!(abstract_method.unwrap().unreadable, None);
        let java_8 = parse_class_from_bytes(&class_bytes(52, interface, 0x0001, None, &[]));
        assert_eq!(java_8.unwrap().unreadable, None);
    }

    /// REQ-8662: a class attribute no reader knows, here with a payload that
    /// is no valid structure of any known attribute, is skipped, and the
    /// class reads as it does without the attribute.
    #[test]
    fn an_unknown_class_attribute_is_skipped() {
        let plain = parse_class_from_bytes(&class_bytes(65, 0x0021, 0x0001, None, &[])).unwrap();
        for payload in [&[][..], &[0xFF; 3][..], &[0xCA, 0xFE, 0xBA, 0xBE, 0, 1][..]] {
            let bytes = class_bytes(
                65,
                0x0021,
                0x0001,
                Some(("com.example.VlieCustom", payload)),
                &[],
            );
            let stub = parse_class_from_bytes(&bytes)
                .unwrap_or_else(|e| panic!("an unknown attribute failed the class: {e}"));
            assert_eq!(stub, plain);
        }
    }

    /// A minimal class file named `internal_name` with one method `m` carrying
    /// `method_flags` and `descriptor` and no attributes or annotations.
    fn single_method_class_bytes(
        internal_name: &str,
        method_flags: u16,
        descriptor: &str,
    ) -> Vec<u8> {
        let utf8 = |s: &str| {
            let mut e = vec![1];
            e.extend((s.len() as u16).to_be_bytes());
            e.extend(s.as_bytes());
            e
        };
        let pool = [
            utf8(internal_name),
            vec![7, 0, 1],
            utf8("java/lang/Object"),
            vec![7, 0, 3],
            utf8("m"),
            utf8(descriptor),
        ];
        let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 69];
        out.extend((pool.len() as u16 + 1).to_be_bytes());
        for entry in &pool {
            out.extend(entry);
        }
        out.extend(0x0021u16.to_be_bytes()); // ACC_PUBLIC | ACC_SUPER
        out.extend([0, 2, 0, 4, 0, 0, 0, 0, 0, 1]);
        out.extend(method_flags.to_be_bytes());
        out.extend([0, 5, 0, 6, 0, 0, 0, 0]);
        out
    }

    /// A class file with one method `m` of `descriptor` whose body is a
    /// `return` and whose `LocalVariableTable` holds `locals`, each a name
    /// and the slot it is live in from the first instruction.
    fn debug_class_bytes(
        method_flags: u16,
        method: &str,
        descriptor: &str,
        locals: &[(&str, u16)],
    ) -> Vec<u8> {
        let utf8 = |s: &str| {
            let mut e = vec![1];
            e.extend((s.len() as u16).to_be_bytes());
            e.extend(s.as_bytes());
            e
        };
        let mut pool = vec![
            utf8("p/Box"),
            vec![7, 0, 1],
            utf8("java/lang/Object"),
            vec![7, 0, 3],
            utf8(method),
            utf8(descriptor),
            utf8("Code"),
            utf8("LocalVariableTable"),
            utf8("I"),
        ];
        pool.extend(locals.iter().map(|(name, _)| utf8(name)));
        let mut table = (locals.len() as u16).to_be_bytes().to_vec();
        for (i, (_, slot)) in locals.iter().enumerate() {
            table.extend([0, 0, 0, 1]);
            table.extend((10 + i as u16).to_be_bytes());
            table.extend(9u16.to_be_bytes());
            table.extend(slot.to_be_bytes());
        }
        let mut code = vec![0, 2, 0, 8, 0, 0, 0, 1, 0xB1, 0, 0, 0, 1];
        code.extend(8u16.to_be_bytes());
        code.extend((table.len() as u32).to_be_bytes());
        code.extend(&table);
        let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 69];
        out.extend((pool.len() as u16 + 1).to_be_bytes());
        for entry in &pool {
            out.extend(entry);
        }
        out.extend(0x0021u16.to_be_bytes());
        out.extend([0, 2, 0, 4, 0, 0, 0, 0, 0, 1]);
        out.extend(method_flags.to_be_bytes());
        out.extend([0, 5, 0, 6, 0, 1, 0, 7]);
        out.extend((code.len() as u32).to_be_bytes());
        out.extend(code);
        out.extend([0, 0]);
        out
    }

    /// kotlinc's own names, `$this$ext` for an extension receiver and
    /// `<set-?>` for a default setter's value, are no parameter names.
    #[test]
    fn a_compiler_made_debug_name_is_no_parameter_name() {
        let stub = parse_class_from_bytes(&debug_class_bytes(
            0x0009,
            "m",
            "(Ljava/lang/String;I)V",
            &[("$this$ext", 0), ("count", 1)],
        ))
        .unwrap();
        assert_eq!(
            stub.members[0].signature.param_names.as_ref(),
            [None, Some(SmolStr::new("count"))]
        );
        let stub = parse_class_from_bytes(&debug_class_bytes(
            0x0001,
            "setX",
            "(I)V",
            &[("<set-?>", 1)],
        ))
        .unwrap();
        assert!(stub.members[0].signature.param_names.is_empty());
    }

    /// An inner class's constructor takes its enclosing instance first in
    /// the descriptor, so its debug names start after `this$0`.
    #[test]
    fn an_inner_constructor_takes_its_debug_names_after_the_enclosing_instance() {
        let bytes = debug_class_bytes(
            0x0001,
            "<init>",
            "(Lp/Outer;I)V",
            &[("this$0", 1), ("size", 2)],
        );
        let class_file = cafebabe::parse_class(&bytes).unwrap();
        let (member, _) = parse_method(
            &class_file.methods[0],
            Some("p.Outer"),
            "p.Outer$Box",
            false,
        )
        .unwrap();
        assert_eq!(member.signature.param_types.len(), 1);
        assert_eq!(
            member.signature.param_names.as_ref(),
            [Some(SmolStr::new("size"))]
        );
    }

    /// A class compiled with `-g` and without `-parameters` names its
    /// parameters in the `LocalVariableTable`: the slots after `this`, a
    /// `long` taking two, and a local that is not live from the first
    /// instruction or sits in no parameter slot is no parameter.
    #[test]
    fn a_method_without_method_parameters_takes_its_debug_names() {
        let stub = parse_class_from_bytes(&debug_class_bytes(
            0x0001,
            "m",
            "(IJI)V",
            &[("count", 1), ("wide", 2), ("flag", 4), ("local", 5)],
        ))
        .unwrap();
        let names: Vec<_> = stub.members[0]
            .signature
            .param_names
            .iter()
            .map(|n| n.as_deref())
            .collect();
        assert_eq!(names, [Some("count"), Some("wide"), Some("flag")]);

        let stub = parse_class_from_bytes(&debug_class_bytes(0x0009, "m", "(I)V", &[("first", 0)]))
            .unwrap();
        assert_eq!(
            stub.members[0].signature.param_names.as_ref(),
            [Some(SmolStr::new("first"))]
        );

        let stub = parse_class_from_bytes(&debug_class_bytes(0x0001, "m", "(I)V", &[])).unwrap();
        assert!(stub.members[0].signature.param_names.is_empty());
    }

    /// javac 25's `ClassReader` sets `SIGNATURE_POLYMORPHIC` via
    /// `Types.isSignaturePolymorphic` — `native`, owner `MethodHandle` or
    /// `VarHandle`, sole `Object[]` parameter — without checking annotations
    /// or `ACC_VARARGS`.
    #[test]
    fn bytecode_polymorphic_signature_follows_javac_rule() {
        const PUBLIC_NATIVE: u16 = 0x0101;
        const PUBLIC_NATIVE_VARARGS: u16 = 0x0181;
        const PUBLIC_VARARGS: u16 = 0x0081;

        let cases = [
            (
                "java/lang/invoke/MethodHandle",
                PUBLIC_NATIVE_VARARGS,
                "([Ljava/lang/Object;)Ljava/lang/Object;",
                true,
            ),
            (
                "java/lang/invoke/VarHandle",
                PUBLIC_NATIVE,
                "([Ljava/lang/Object;)Ljava/lang/Object;",
                true,
            ),
            (
                "java/lang/invoke/MethodHandle",
                PUBLIC_VARARGS,
                "([Ljava/lang/Object;)Ljava/lang/Object;",
                false,
            ),
            (
                "java/lang/invoke/MethodHandle",
                PUBLIC_NATIVE_VARARGS,
                "([[Ljava/lang/Object;)Ljava/lang/Object;",
                false,
            ),
            (
                "java/lang/invoke/MethodHandle",
                PUBLIC_NATIVE_VARARGS,
                "([Ljava/lang/String;)Ljava/lang/Object;",
                false,
            ),
            (
                "java/lang/invoke/MethodHandle",
                PUBLIC_NATIVE_VARARGS,
                "([Ljava/lang/Object;I)Ljava/lang/Object;",
                false,
            ),
            (
                "java/lang/invoke/MethodHandle",
                PUBLIC_NATIVE_VARARGS,
                "([LObject;)Ljava/lang/Object;",
                false,
            ),
            (
                "java/lang/invoke/MethodHandle$Inner",
                PUBLIC_NATIVE_VARARGS,
                "([Ljava/lang/Object;)Ljava/lang/Object;",
                false,
            ),
            (
                "other/MethodHandle",
                PUBLIC_NATIVE_VARARGS,
                "([Ljava/lang/Object;)Ljava/lang/Object;",
                false,
            ),
        ];
        for (owner, flags, desc, expected) in cases {
            let stub = parse_class_from_bytes(&single_method_class_bytes(owner, flags, desc))
                .expect("synthetic class file must parse");
            assert_eq!(
                stub.members[0].polymorphic_signature, expected,
                "owner={owner} flags={flags:#x} desc={desc}"
            );
        }
    }

    #[test]
    fn a_processors_supported_annotations_are_kept() {
        // Pool entries 8 on: the annotation types, `value`, the strings and
        // the enum constant.
        let extra = [
            "Ljavax/annotation/processing/SupportedAnnotationTypes;",
            "value",
            "*",
            "a.B",
            "Ljavax/annotation/processing/SupportedSourceVersion;",
            "Ljavax/lang/model/SourceVersion;",
            "RELEASE_6",
        ];
        let annotations = [
            0, 2, // two annotations
            0, 8, 0, 1, 0, 9, b'[', 0, 2, b's', 0, 10, b's', 0, 11, // types
            0, 12, 0, 1, 0, 9, b'e', 0, 13, 0, 14, // source version
        ];
        let stub = parse_class_from_bytes(&class_bytes(
            65,
            0x0021,
            0x0001,
            Some(("RuntimeVisibleAnnotations", &annotations)),
            &extra,
        ))
        .unwrap();
        let support = stub.processor_support;
        assert_eq!(support.source_version.as_deref(), Some("RELEASE_6"));
        assert_eq!(
            support.annotation_types,
            Some(vec![SmolStr::new("*"), SmolStr::new("a.B")])
        );
        assert_eq!(support.options, None);
    }

    /// Exercise descriptor conversion through a complete class read.
    pub(super) fn method_types(descriptor: &str) -> (Vec<TypeRef>, TypeRef) {
        let bytes = single_method_class_bytes("Test", 1, descriptor);
        let mut stub = parse_class_from_bytes(&bytes).unwrap();
        let signature = stub.members.pop().unwrap().signature;
        (signature.param_types, signature.return_type.unwrap())
    }

    #[test]
    fn class_annotations_preserves_binary_dollar() {
        // Pool entries 8..=10: regular, nested, and literal-dollar annotations.
        let extra = ["Lp/Ann;", "Lp/Outer$NestedAnn;", "Lp/Ann$V1;"];
        let annotations = [
            0, 3, // three annotations, zero elements each
            0, 8, 0, 0, // Lp/Ann;
            0, 9, 0, 0, // Lp/Outer$NestedAnn;
            0, 10, 0, 0, // Lp/Ann$V1;
        ];
        let stub = parse_class_from_bytes(&class_bytes(
            65,
            0x0021,
            0x0001,
            Some(("RuntimeVisibleAnnotations", &annotations)),
            &extra,
        ))
        .unwrap();
        assert_eq!(
            stub.class_annotations,
            vec![
                SmolStr::new("p.Ann"),
                SmolStr::new("p.Outer$NestedAnn"),
                SmolStr::new("p.Ann$V1"),
            ]
        );
    }

    #[test]
    fn descriptor_to_type_primitive() {
        let (params, result) = method_types("(IZ)V");
        assert_eq!(params, [TypeRef::simple("int"), TypeRef::simple("boolean")]);
        assert_eq!(result, TypeRef::simple("void"));
    }

    #[test]
    fn descriptor_to_type_object() {
        assert_eq!(
            method_types("()Ljava/lang/String;").1.display_name(),
            "java.lang.String"
        );
    }

    #[test]
    fn descriptor_to_type_array() {
        let (params, result) = method_types("([I)[[Ljava/lang/String;");
        assert_eq!(params[0].display_name(), "int[]");
        assert_eq!(result.display_name(), "java.lang.String[][]");
    }

    #[test]
    fn parse_method_descriptor_simple() {
        let (params, return_type) = method_types("(II)V");
        assert_eq!(params.len(), 2);
        assert_eq!(return_type.display_name(), "void");
    }

    #[test]
    fn parse_param_types_keeps_the_parameter_following_a_class_descriptor() {
        // Regression test: the `L…;` arm read the class name with
        // `take_while(|c| *c != ';')` — which already consumes the `;` — and
        // then called `next()` again, swallowing the *next* parameter's
        // leading descriptor character. JUnit's
        // `assertEquals(Object, Object)` (`(Ljava/lang/Object;Ljava/lang/
        // Object;)V`) parsed as a one-parameter method, so every
        // `assertEquals(x, y)` on two reference arguments reported J11002.
        let (params, _) = method_types("(Ljava/lang/Object;Ljava/lang/Object;)V");
        let names: Vec<String> = params.iter().map(|p| p.display_name()).collect();
        assert_eq!(names, ["java.lang.Object", "java.lang.Object"]);

        // The swallowed character was also mis-read as a parameter of its
        // own when it happened to be a primitive tag: `(Ljava/lang/Short;S)V`
        // lost the `short`, and `(Ljava/lang/Short;Ljava/lang/Short;)V`
        // reported `(Short, short)` — the `S` of `Short` in the second
        // parameter's own name.
        let (params, _) = method_types("(Ljava/lang/Short;S)V");
        let names: Vec<String> = params.iter().map(|p| p.display_name()).collect();
        assert_eq!(names, ["java.lang.Short", "short"]);

        let (params, _) = method_types("(SLjava/lang/Short;Ljava/lang/String;)V");
        let names: Vec<String> = params.iter().map(|p| p.display_name()).collect();
        assert_eq!(names, ["short", "java.lang.Short", "java.lang.String"]);
    }

    #[test]
    fn parse_param_types_reads_an_object_array_parameter_without_its_l_tag() {
        // The `[` arm only *peeked* the `L` tag before reading the class
        // name, so the tag became part of the name (`Ljava.lang.String`),
        // and the trailing `next()` then ate the following parameter's
        // leading character.
        let (params, _) = method_types("([Ljava/lang/String;I)V");
        assert_eq!(params.len(), 2);
        match &params[0] {
            TypeRef::Array { inner, dims } => {
                assert_eq!(*dims, 1);
                assert_eq!(inner.display_name(), "java.lang.String");
            }
            other => panic!("expected TypeRef::Array, got {other:?}"),
        }
        assert_eq!(params[1].display_name(), "int");
    }

    #[test]
    fn parse_method_descriptor_array_return_is_a_real_array_type_ref() {
        // Regression test: a method returning an array (`CtMethod[]
        // getMethods()`, descriptor `()[Ljavassist/CtMethod;`) used to
        // convert its return type via the string-based `descriptor_to_type`
        // (`TypeRef::simple("javassist.CtMethod[]")` — a single named type
        // with brackets baked into the *name*), not a real
        // `TypeRef::Array`. `resolve_type_id` could never resolve that bogus
        // name, so the receiver's whole type collapsed to `Error` and every
        // method called on it — starting with the synthetic
        // `iterator()`/`hasNext()`/`next()` a `for (T x : arr)` loop
        // desugars to — misreported as unresolved.
        let (_, return_type) = method_types("()[Ljavassist/CtMethod;");
        match return_type {
            TypeRef::Array { inner, dims } => {
                assert_eq!(dims, 1);
                assert_eq!(inner.display_name(), "javassist.CtMethod");
            }
            other => panic!("expected TypeRef::Array, got {other:?}"),
        }
    }

    #[test]
    fn parse_field_array_type_is_a_real_array_type_ref() {
        let field_type = field_type(&FieldDescriptor {
            dimensions: 1,
            field_type: FieldType::Integer,
        });
        match field_type {
            TypeRef::Array { inner, dims } => {
                assert_eq!(dims, 1);
                assert_eq!(inner.display_name(), "int");
            }
            other => panic!("expected TypeRef::Array, got {other:?}"),
        }
    }

    #[test]
    fn parse_param_types_single() {
        let types = method_types("(I)V").0;
        assert_eq!(types.len(), 1);
    }

    #[test]
    fn parse_param_types_multiple() {
        let types = method_types("(II)V").0;
        assert_eq!(types.len(), 2);
    }

    #[test]
    fn class_stub_basic_fields() {
        let stub = ClassStub::new(SmolStr::from("java.lang.Object"));
        assert_eq!(stub.fqn.as_str(), "java.lang.Object");
        assert_eq!(stub.kind, ClassKind::Class);
    }

    #[test]
    fn member_stub_method_default() {
        let stub = MemberStub {
            name: SmolStr::from("toString"),
            kind: MemberKind::Method {
                is_static: false,
                is_default: false,
                is_vararg: false,
            },
            visibility: Visibility::Public,
            modality: Modality::Open,
            signature: MemberSignature::default(),
            ..MemberStub::default()
        };
        match stub.kind {
            MemberKind::Method {
                is_static,
                is_default,
                ..
            } => {
                assert!(!is_static);
                assert!(!is_default);
            }
            _ => panic!("expected Method variant"),
        }
    }
}

#[cfg(test)]
mod probe_tests {
    #[test]
    fn probe_bifunction_type_params() {
        let jdk = crate::detect_jdk();
        let Some(_) = jdk.path() else {
            eprintln!("no jdk");
            return;
        };
        let src = crate::JdkSource::JImage {
            path: jdk.path().unwrap().to_path_buf(),
        };
        // jimage internal path
        let bytes = crate::read_jdk_class(&src, "/java.base/java/util/function/BiFunction.class")
            .expect("read BiFunction");
        let stub = crate::parse_class_from_bytes(&bytes).expect("parse");
        eprintln!(
            "BiFunction type_params = {:?}",
            stub.type_params
                .iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>()
        );
        assert!(
            !stub.type_params.is_empty(),
            "BiFunction must have type params"
        );
    }

    /// A classpath enum's constants must come through as
    /// `MemberKind::EnumConstant`, not as plain static fields.
    ///
    /// `parse_field` never read `ACC_ENUM` (JVM Spec 4.5), so every bytecode
    /// enum constant looked like an ordinary static field.
    /// `type_declares_enum_constant` keys on the distinction, so a bare
    /// `case NON_NULL:` label over a dependency's enum (JLS 14.11) resolved
    /// against nothing and reported J06004 at every label — source enums,
    /// which carry the distinction in the item tree, were unaffected, which
    /// is why this only ever showed up on real classpaths.
    #[test]
    fn classpath_enum_constants_parse_as_enum_constants() {
        let jdk = crate::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let src = crate::JdkSource::JImage {
            path: jdk_path.to_path_buf(),
        };
        let bytes = crate::read_jdk_class(
            &src,
            "/java.base/java/lang/annotation/RetentionPolicy.class",
        )
        .expect("read RetentionPolicy");
        let stub = crate::parse_class_from_bytes(&bytes).expect("parse");
        let runtime = stub
            .members
            .iter()
            .find(|m| m.name.as_str() == "RUNTIME")
            .expect("RetentionPolicy declares RUNTIME");
        assert_eq!(
            runtime.kind,
            crate::class_stub::MemberKind::EnumConstant,
            "an ACC_ENUM field must parse as an enum constant, not a static field"
        );
        // `$VALUES`, the compiler-synthesized backing array, is a plain
        // static field and must stay one.
        if let Some(values) = stub.members.iter().find(|m| m.name.as_str() == "$VALUES") {
            assert!(
                matches!(values.kind, crate::class_stub::MemberKind::Field { .. }),
                "a non-ACC_ENUM static field must stay a plain field"
            );
        }
    }
}

#[cfg(test)]
mod return_type_presence {
    use super::*;

    /// Every method parsed from a classfile carries a return type, `void`
    /// included. That is what lets a consumer read "no return type" on a
    /// bytecode member as *unknown* rather than as `Unit`: the member is a
    /// Kotlin `@Metadata` property that links no JVM getter or field.
    #[test]
    fn a_parsed_method_always_has_a_return_type_even_for_void() {
        let (params, ret) = tests::method_types("(I)V");
        assert_eq!(params.len(), 1);
        assert_eq!(ret, TypeRef::simple("void"));
    }
}
