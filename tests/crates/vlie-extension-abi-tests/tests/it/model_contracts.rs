// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use smol_str::SmolStr;
use vlie_extension_abi::*;

fn hash_of<T: Hash>(value: &T) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn empty_class() -> ClassDecl {
    ClassDecl {
        name: "C".into(),
        kind: ClassKind::Class,
        access: Access::Public,
        modality: Modality::Open,
        modifiers: Vec::new(),
        annotations: Vec::new(),
        type_params: Vec::new(),
        fields: Vec::new(),
        properties: Vec::new(),
        record_components: Vec::new(),
        constructors: Vec::new(),
        methods: Vec::new(),
        nested: Vec::new(),
        enclosing: Vec::new(),
        package: SmolStr::default(),
        imports: Vec::new(),
        superclass: None,
        interfaces: Vec::new(),
        config: Vec::new(),
    }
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
fn enum_string_codecs_round_trip() {
    for access in [
        Access::Public,
        Access::Protected,
        Access::Package,
        Access::Internal,
        Access::Private,
    ] {
        assert_eq!(Access::parse(access.as_str()), Some(access));
    }
    assert_eq!(Access::parse(""), None);
    assert_eq!(Access::parse("PUBLIC"), None);

    for modality in [
        Modality::Final,
        Modality::Open,
        Modality::Abstract,
        Modality::Sealed,
    ] {
        assert_eq!(Modality::parse(modality.as_str()), Some(modality));
    }
    assert_eq!(Modality::parse("unknown"), None);

    for nullness in [Nullness::Unknown, Nullness::Nullable, Nullness::NotNull] {
        assert_eq!(Nullness::parse(nullness.as_str()), Some(nullness));
    }
    assert_eq!(Nullness::parse("none"), None);

    for kind in [FunctionKind::Function, FunctionKind::Reflective] {
        assert_eq!(FunctionKind::parse(kind.as_str()), Some(kind));
    }
    assert_eq!(FunctionKind::parse("other"), None);

    for bound in [WildcardBound::Extends, WildcardBound::Super] {
        assert_eq!(WildcardBound::parse(bound.as_str()), Some(bound));
    }
    assert_eq!(WildcardBound::parse("in"), None);
}

#[test]
fn mentions_any_checks_every_declaration_position() {
    let mut cls = empty_class();
    cls.annotations.push(ann(Some("p.Hit")));
    assert!(!cls.mentions_any(&[]));

    // Large name list exercises the set path; small list exercises the slice path.
    let many: Vec<SmolStr> = (0..12)
        .map(|i| SmolStr::new(format!("p.Ann{i}")))
        .chain([SmolStr::new("p.Hit")])
        .collect();
    let few = [SmolStr::new("p.Hit")];
    for names in [&few[..], &many[..]] {
        let mut on_class = empty_class();
        on_class.annotations.push(ann(None));
        assert!(!on_class.mentions_any(names));
        on_class.annotations.push(ann(Some("p.Hit")));
        assert!(on_class.mentions_any(names));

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
        assert!(on_field.mentions_any(names));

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
        assert!(on_prop.mentions_any(names));

        let mut on_record = empty_class();
        on_record.record_components.push(ParamDecl {
            name: "x".into(),
            ty: Type::Other,
            annotations: vec![ann(Some("p.Hit"))],
        });
        assert!(on_record.mentions_any(names));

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
        assert!(on_method.mentions_any(names));

        let mut on_ctor = empty_class();
        on_ctor.constructors.push(ConstructorDecl {
            slot: 0,
            params: Vec::new(),
            access: Access::Public,
            annotations: vec![ann(Some("p.Hit"))],
            type_params: Vec::new(),
            throws: Vec::new(),
        });
        assert!(on_ctor.mentions_any(names));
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
