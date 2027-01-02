// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use smol_str::SmolStr;
use vlie_extension_abi::*;

use super::support::empty_class;

fn hash_of<T: Hash>(value: &T) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn ann(qualified: Option<&str>) -> AnnotationDecl {
    AnnotationDecl {
        name: "A".into(),
        qualified_name: qualified.map(SmolStr::new),
        values: Vec::new(),
    }
}

#[test]
fn java_identifiers_follow_jls_character_classes() {
    for valid in [
        "a",
        "$a_1",
        "__init",
        "\u{20ac}uro",
        "\u{2160}x",
        "a\u{0301}",
        "\u{203f}x",
        "a\u{200c}b",
    ] {
        assert!(is_java_identifier(valid), "should be valid: {valid:?}");
    }
    for invalid in [
        "",
        "_",
        "1a",
        "a-b",
        "a.b",
        "class",
        "true",
        "false",
        "null",
        "\u{24b6}",
        "a\u{00b2}",
        "a\u{00bd}",
        "a\u{2460}",
    ] {
        assert!(
            !is_java_identifier(invalid),
            "should be invalid: {invalid:?}"
        );
    }
}

#[test]
fn abi_mentions_any_checks_every_declaration_position() {
    let mut cls = empty_class();
    cls.annotations.push(ann(Some("p.Hit")));
    assert!(!cls.is_extension_candidate(&[]));

    // Large name list exercises the set path; small list exercises the slice path.
    let many: Vec<SmolStr> = (0..12)
        .map(|i| SmolStr::new(format!("p.Ann{i}")))
        .chain([SmolStr::new("p.Hit")])
        .collect();
    let few = [SmolStr::new("p.Hit")];
    for names in [&few[..], &many[..]] {
        let mut on_class = empty_class();
        on_class.annotations.push(ann(None));
        assert!(!on_class.is_extension_candidate(names));
        on_class.annotations.push(ann(Some("p.Hit")));
        assert!(on_class.is_extension_candidate(names));

        let mut on_field = empty_class();
        on_field.fields.push(FieldDecl {
            slot: 0,
            name: "x".into(),
            ty: Type::Other,
            access: Access::Private,
            modifiers: Vec::new(),
            annotations: vec![ann(Some("p.Hit"))],
            has_initializer: false,
        });
        assert!(on_field.is_extension_candidate(names));
        on_field.fields[0].annotations = vec![ann(None), ann(Some("p.HitMore"))];
        assert!(!on_field.is_extension_candidate(names));

        let mut on_prop = empty_class();
        on_prop.properties.push(PropertyDecl {
            slot: 0,
            name: "x".into(),
            ty: None,
            receiver: None,
            access: Access::Public,
            modality: Modality::Final,
            modifiers: Vec::new(),
            annotations: vec![ann(Some("p.Hit"))],
            is_var: false,
            has_initializer: false,
        });
        assert!(on_prop.is_extension_candidate(names));
        on_prop.properties[0].annotations = vec![ann(None), ann(Some("p.HitMore"))];
        assert!(!on_prop.is_extension_candidate(names));

        let mut on_record = empty_class();
        on_record.record_components.push(ParamDecl {
            name: "x".into(),
            ty: Type::Other,
            annotations: vec![ann(Some("p.Hit"))],
        });
        assert!(on_record.is_extension_candidate(names));
        on_record.record_components[0].annotations = vec![ann(None), ann(Some("p.HitMore"))];
        assert!(!on_record.is_extension_candidate(names));

        let mut on_method = empty_class();
        on_method.methods.push(MethodDecl {
            slot: 0,
            name: "m".into(),
            params: Vec::new(),
            returns: None,
            access: Access::Public,
            modality: Modality::Open,
            receiver: None,
            modifiers: Vec::new(),
            annotations: vec![ann(Some("p.Hit"))],
            type_params: Vec::new(),
            throws: Vec::new(),
        });
        assert!(on_method.is_extension_candidate(names));
        on_method.methods[0].annotations = vec![ann(None), ann(Some("p.HitMore"))];
        on_method.methods[0].params.push(ParamDecl {
            name: "param".into(),
            ty: Type::Other,
            annotations: vec![ann(Some("p.Hit"))],
        });
        assert!(!on_method.is_extension_candidate(names));

        let mut on_ctor = empty_class();
        on_ctor.constructors.push(ConstructorDecl {
            slot: 0,
            params: Vec::new(),
            access: Access::Public,
            annotations: vec![ann(Some("p.Hit"))],
            type_params: Vec::new(),
            throws: Vec::new(),
        });
        assert!(on_ctor.is_extension_candidate(names));
        on_ctor.constructors[0].annotations = vec![ann(None), ann(Some("p.HitMore"))];
        on_ctor.constructors[0].params.push(ParamDecl {
            name: "param".into(),
            ty: Type::Other,
            annotations: vec![ann(Some("p.Hit"))],
        });
        assert!(!on_ctor.is_extension_candidate(names));
    }
}

#[test]
fn field_constant_equality_and_hashing_agree() {
    let nan_f = FieldConstant::Float(f32::NAN);
    let nan_d = FieldConstant::Double(f64::NAN);
    assert_eq!(nan_f, nan_f.clone());
    assert_eq!(hash_of(&nan_f), hash_of(&nan_f.clone()));
    assert_eq!(nan_d, nan_d.clone());
    assert_eq!(hash_of(&nan_d), hash_of(&nan_d.clone()));
    assert_ne!(FieldConstant::Float(0.0), FieldConstant::Float(-0.0));
    assert_ne!(FieldConstant::Double(0.0), FieldConstant::Double(-0.0));
    assert_ne!(FieldConstant::Int(1), FieldConstant::Long(1));
}

#[test]
fn abi_kind_names_are_the_exact_wire_spellings() {
    for (kind, name) in [
        (ClassKind::Class, "class"),
        (ClassKind::Interface, "interface"),
        (ClassKind::Enum, "enum"),
        (ClassKind::Record, "record"),
        (ClassKind::Annotation, "annotation"),
        (ClassKind::Object, "object"),
        (ClassKind::CompanionObject, "companion_object"),
        (ClassKind::ValueClass, "value_class"),
        (ClassKind::FunInterface, "fun_interface"),
        (ClassKind::TypeAlias, "type_alias"),
        (ClassKind::FileFacade, "file_facade"),
    ] {
        assert_eq!(kind.as_str(), name);
    }
}

#[test]
fn abi_codec_names_are_exact_and_reject_generated_near_misses() {
    macro_rules! check_codec {
        ($type:ty, $pairs:expr) => {
            for (variant, spelling) in $pairs {
                assert_eq!(variant.as_str(), spelling);
                assert_eq!(<$type>::parse(spelling), Some(variant));
                for invalid in [
                    spelling.to_uppercase(),
                    format!("{spelling} "),
                    format!(" {spelling}"),
                    format!("{spelling}_"),
                    spelling[..spelling.len() - 1].to_owned(),
                ] {
                    assert_eq!(<$type>::parse(&invalid), None, "{invalid:?}");
                }
            }
        };
    }
    check_codec!(
        Access,
        [
            (Access::Public, "public"),
            (Access::Private, "private"),
            (Access::Protected, "protected"),
            (Access::Internal, "internal"),
            (Access::Package, "package"),
        ]
    );
    check_codec!(
        Modality,
        [
            (Modality::Final, "final"),
            (Modality::Open, "open"),
            (Modality::Abstract, "abstract"),
            (Modality::Sealed, "sealed"),
        ]
    );
    check_codec!(
        Nullness,
        [
            (Nullness::Unknown, "unknown"),
            (Nullness::Nullable, "nullable"),
            (Nullness::NotNull, "not_null"),
        ]
    );
    check_codec!(
        FunctionKind,
        [
            (FunctionKind::Function, "function"),
            (FunctionKind::Reflective, "reflective"),
        ]
    );
    check_codec!(
        WildcardBound,
        [
            (WildcardBound::Extends, "extends"),
            (WildcardBound::Super, "super"),
        ]
    );
    assert_eq!(Access::parse(""), None);
    assert_eq!(Access::parse("PUBLIC"), None);
    assert_eq!(Modality::parse("unknown"), None);
    assert_eq!(Nullness::parse("none"), None);
    assert_eq!(FunctionKind::parse("other"), None);
    assert_eq!(WildcardBound::parse("in"), None);
}

#[test]
fn abi_java_keywords_and_literals_have_identifier_near_misses() {
    for word in [
        "abstract",
        "assert",
        "boolean",
        "break",
        "byte",
        "case",
        "catch",
        "char",
        "class",
        "const",
        "continue",
        "default",
        "do",
        "double",
        "else",
        "enum",
        "extends",
        "false",
        "final",
        "finally",
        "float",
        "for",
        "goto",
        "if",
        "implements",
        "import",
        "instanceof",
        "int",
        "interface",
        "long",
        "native",
        "new",
        "null",
        "package",
        "private",
        "protected",
        "public",
        "return",
        "short",
        "static",
        "strictfp",
        "super",
        "switch",
        "synchronized",
        "this",
        "throw",
        "throws",
        "transient",
        "true",
        "try",
        "void",
        "volatile",
        "while",
        "_",
    ] {
        assert!(!is_java_identifier(word), "{word}");
        assert!(is_java_identifier(&format!("{word}x")));
        assert!(is_java_identifier(&format!("x{word}")));
    }
    for contextual in ["var", "record", "yield", "sealed", "permits", "module"] {
        assert!(is_java_identifier(contextual));
    }
}

#[test]
fn abi_primitive_keywords_are_the_java_set_including_void() {
    assert_eq!(
        PRIMITIVES,
        [
            "boolean", "byte", "short", "int", "long", "float", "double", "char", "void"
        ]
    );
}

#[test]
fn abi_constant_identity_is_typed_and_value_sensitive() {
    use FieldConstant as C;
    let pairs = [
        (C::Boolean(false), C::Boolean(true)),
        (C::Byte(i8::MIN), C::Byte(i8::MAX)),
        (C::Short(i16::MIN), C::Short(i16::MAX)),
        (C::Char(0), C::Char(u16::MAX)),
        (C::Int(i32::MIN), C::Int(i32::MAX)),
        (C::Long(i64::MIN), C::Long(i64::MAX)),
        (C::Float(f32::INFINITY), C::Float(f32::NEG_INFINITY)),
        (C::Double(f64::INFINITY), C::Double(f64::NEG_INFINITY)),
        (C::String("".into()), C::String("λ".into())),
    ];
    for (i, (a, b)) in pairs.iter().enumerate() {
        for value in [a, b] {
            assert_eq!(value, &value.clone());
            assert_eq!(hash_of(value), hash_of(&value.clone()));
        }
        assert_ne!(a, b);
        for (_, (other, near)) in pairs.iter().enumerate().filter(|(j, _)| *j != i) {
            assert_ne!(a, other);
            assert_ne!(a, near);
        }
    }
    // Distinct NaN payloads are distinct constants, including the sign bit.
    for bits in [0, 1, 2, 0x0040_0000, 0x8000_0000] {
        let a = C::Float(f32::from_bits(0x7f80_0001 | bits));
        let b = C::Float(f32::from_bits(0x7f80_0003 | bits));
        assert_eq!(a == b, (0x7f80_0001 | bits) == (0x7f80_0003 | bits));
        assert_eq!(hash_of(&a), hash_of(&a.clone()));
    }
    let a = C::Double(f64::from_bits(0x7ff8_0000_0000_0001));
    let b = C::Double(f64::from_bits(0x7ff8_0000_0000_0002));
    assert_ne!(a, b);
}

#[test]
fn abi_annotation_matching_only_uses_qualified_names_at_the_boundary() {
    let mut cls = empty_class();
    cls.annotations = vec![ann(None), ann(Some("other.Hit")), ann(Some("p.HitMore"))];
    for count in [0, 1, 7, 8, 9, 10, 32] {
        let mut names: Vec<_> = (0..count)
            .map(|i| SmolStr::new(format!("p.A{i}")))
            .collect();
        assert!(!cls.is_extension_candidate(&names));
        names.push("p.Hit".into());
        assert!(!cls.is_extension_candidate(&names));
        let mut hit = cls.clone();
        hit.annotations.push(ann(Some("p.Hit")));
        assert!(hit.is_extension_candidate(&names));
        hit.annotations.clear();
        assert!(!hit.is_extension_candidate(&names));
    }
}

#[test]
fn abi_candidate_accepts_matching_annotation_or_config() {
    let mut cls = empty_class();
    let names = [SmolStr::new("p.Hit")];
    assert!(!cls.is_extension_candidate(&names));
    cls.annotations.push(ann(Some("q.Hit")));
    assert!(!cls.is_extension_candidate(&names));
    cls.annotations.push(ann(Some("p.Hit")));
    assert!(cls.is_extension_candidate(&names));
    assert!(!cls.is_extension_candidate(&[]));
    cls.annotations.clear();
    cls.config.push(ConfigFile {
        dir: "src".into(),
        text: "".into(),
        imports: vec![],
    });
    assert!(cls.is_extension_candidate(&names));
    assert!(cls.is_extension_candidate(&[]));
    cls.config.clear();
    assert!(!cls.is_extension_candidate(&names));
}
