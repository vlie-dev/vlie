// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use vlie_ide_declaration_rendering::hover::{HoverResult, markdown_to_plain_text};
use vlie_ide_declaration_rendering::render::{callable, declaration_text, parameter_text};
use vlie_item_tree::TypeRef;

#[test]
fn callable_ranges_point_to_whole_utf8_parameters() {
    let signature = callable("fun f", ["résumé: A".into(), "β: B".into()], ": C", true);
    assert_eq!(signature.label, "fun f(résumé: A, β: B): C");
    let written: Vec<_> = signature
        .parameters
        .iter()
        .map(|&(start, end)| &signature.label[start as usize..end as usize])
        .collect();
    assert_eq!(written, ["résumé: A", "β: B"]);
    assert!(signature.variadic);
    assert!(signature.active_parameter.is_none());
    assert!(signature.documentation.is_none());

    let empty = callable("f", [], "", false);
    assert_eq!(empty.label, "f()");
    assert!(empty.parameters.is_empty());
    assert!(!empty.variadic);
}

#[test]
fn parameters_keep_source_order_names_and_vararg_markers() {
    assert_eq!(
        declaration_text(Some("when"), "T".into(), true),
        "`when`: T"
    );
    assert_eq!(declaration_text(Some("name"), "T".into(), false), "T name");
    assert_eq!(declaration_text(None, "T".into(), true), "T");
    let ty = TypeRef::Named {
        name: vlie_item_tree::Name::new("T"),
        qualifier: Default::default(),
        type_args: Default::default(),
        qualifier_args: Default::default(),
        nullable: vlie_type_model::Nullability::NotNull,
    };
    assert_eq!(
        parameter_text(Some("items"), &ty, true, true, &Default::default()),
        "vararg items: T"
    );
    assert_eq!(
        parameter_text(Some("items"), &ty, true, false, &Default::default()),
        "T... items"
    );
    assert_eq!(
        parameter_text(None, &ty, false, false, &Default::default()),
        "T"
    );
}

#[test]
fn plain_hover_preserves_content_and_block_boundaries() {
    let markdown = "# Heading\n\n**bold** and [link](https://example.test) with `x < y`.\n\n- first\n- second\n\n```java\nint x;\n```";
    assert_eq!(
        markdown_to_plain_text(markdown),
        "Heading\n\nbold and link with x < y.\n- first\n- second\n\nint x;"
    );
    let hover = HoverResult {
        markdown: "line  \nnext\nlast".into(),
        range: TextRange::empty(TextSize::from(0)),
    };
    assert_eq!(hover.plain_text(), "line\nnext\nlast");
    assert_eq!(markdown_to_plain_text(""), "");
    assert_eq!(
        markdown_to_plain_text("<em>literal</em>"),
        "<em>literal</em>"
    );
}

#[test]
fn source_member_rendering_reads_written_parameters_and_defaults() {
    use vlie_declaration_index::ClassViewKey;
    use vlie_ide_declaration_rendering::render::{
        call_parameters, member_signature, parameters, parameters_with_default, source_return_type,
        type_ref_text, vararg_parameter,
    };
    use vlie_ide_symbol_queries::{DefKind, symbol_at};
    use vlie_salsa::TestDb;

    let mut db = TestDb::new();
    let java = "class C { int sum(int first, int... rest) { return first; } }";
    let kotlin = "class K { fun sum(first: Int = 1, vararg rest: Int): Int = first }";
    let (java_file, _) = db.add_java(java);
    let (kotlin_file, _) = db.add_kotlin(kotlin);
    db.seal_workspace();
    for (file, text, kotlin, expected) in [
        (java_file, java, false, "int sum(int first, int... rest)"),
        (
            kotlin_file,
            kotlin,
            true,
            "fun sum(first: Int = TODO(), vararg rest: Int): Int",
        ),
    ] {
        let at = TextSize::try_from(text.find("sum").unwrap()).unwrap();
        let Some(DefKind::Function(member)) = symbol_at(db.db(), file, at) else {
            panic!("missing function in {text}");
        };
        let view = ClassViewKey::of_file(db.db(), file.file_id(db.db()));
        let actual = parameters(db.db(), view, member);
        assert_eq!(
            actual
                .iter()
                .map(|(name, _)| name.as_deref().unwrap())
                .collect::<Vec<_>>(),
            ["first", "rest"]
        );
        assert_eq!(call_parameters(db.db(), view, member, kotlin).1, actual);
        assert_eq!(vararg_parameter(db.db(), view, member, kotlin), Some(1));
        assert_eq!(
            parameters_with_default(db.db(), view, member),
            [kotlin, false]
        );
        assert_eq!(
            type_ref_text(&source_return_type(db.db(), view, member).unwrap(), kotlin),
            if kotlin { "Int" } else { "int" }
        );
        let signature =
            member_signature(db.db(), view, member, kotlin, &actual, &Default::default()).unwrap();
        assert_eq!(signature.label, expected);
        assert!(signature.variadic);
    }
}

#[test]
fn kotlin_metadata_signatures_preserve_callable_shape() {
    use vlie_binary_declarations::kotlin_model::{
        KotlinConstructor, KotlinFunction, KotlinMemberInfo, KotlinModifiers, KotlinType,
        KotlinTypeParameter, KotlinValueParameter, KotlinVariance,
    };
    use vlie_ide_declaration_rendering::render::kotlin_metadata_signature;

    let parameter =
        |name: &str, ty: &str, default: bool, vararg: Option<&str>| KotlinValueParameter {
            name: name.into(),
            ty: KotlinType::class(ty),
            declares_default: default,
            vararg_element_type: vararg.map(KotlinType::class),
            crossinline: false,
            noinline: false,
            annotations: Vec::new(),
        };
    let value_parameters = vec![
        parameter("when", "kotlin.String", true, None::<&str>),
        parameter("rest", "kotlin.IntArray", false, Some("kotlin.Int")),
    ];
    let function = KotlinFunction {
        name: "in".into(),
        visibility: Default::default(),
        modality: Default::default(),
        member_kind: Default::default(),
        modifiers: KotlinModifiers::SUSPEND.with(KotlinModifiers::INLINE, true),
        type_parameters: vec![KotlinTypeParameter {
            id: 0,
            name: "T".into(),
            variance: KotlinVariance::Invariant,
            reified: true,
            upper_bounds: vec![KotlinType::class("p.Base")],
            annotations: Vec::new(),
        }],
        receiver: Some(KotlinType::class("p.Receiver")),
        context_receivers: Vec::new(),
        context_parameters: vec![parameter("ctx", "p.Context", false, None)],
        value_parameters: value_parameters.clone(),
        return_type: KotlinType::class("p.Result"),
        contract: None,
        jvm_signature: None,
        annotations: Vec::new(),
        hidden_api_since: None,
    };
    let function = KotlinMemberInfo::Function(Box::new(function));
    let signature =
        kotlin_metadata_signature(&function, "Owner", &Default::default(), None).unwrap();
    assert_eq!(
        signature.label,
        "context(ctx: Context) suspend inline fun <reified T: Base> Receiver.`in`(`when`: String = TODO(), vararg rest: Int): Result"
    );
    assert!(signature.variadic);
    let parameter_text: Vec<_> = signature
        .parameters
        .iter()
        .map(|&(start, end)| &signature.label[start as usize..end as usize])
        .collect();
    assert_eq!(
        parameter_text,
        ["`when`: String = TODO()", "vararg rest: Int"]
    );

    let constructor = KotlinMemberInfo::Constructor(Box::new(KotlinConstructor {
        visibility: Default::default(),
        is_secondary: false,
        value_parameters,
        jvm_signature: None,
        annotations: Vec::new(),
        hidden_api_since: None,
    }));
    let constructor =
        kotlin_metadata_signature(&constructor, "Owner", &Default::default(), None).unwrap();
    assert_eq!(
        constructor.label,
        "Owner(`when`: String = TODO(), vararg rest: Int)"
    );
    assert!(constructor.variadic);
    assert!(
        kotlin_metadata_signature(
            &KotlinMemberInfo::DefaultBridge { of: "in".into() },
            "Owner",
            &Default::default(),
            None
        )
        .is_none()
    );
}

#[test]
fn metadata_class_modifiers_follow_the_declared_kind() {
    use vlie_binary_declarations::{KotlinClassInfo, kotlin_model::KotlinModality};
    use vlie_ide_declaration_rendering::render::kotlin_class_modifier;
    let mut info = KotlinClassInfo::default();
    assert_eq!(kotlin_class_modifier(&info), "");
    info.modality = KotlinModality::Sealed;
    assert_eq!(kotlin_class_modifier(&info), "sealed ");
    info.modality = KotlinModality::Final;
    info.is_data = true;
    assert_eq!(kotlin_class_modifier(&info), "data ");
    info.is_data = false;
    info.is_value = true;
    assert_eq!(kotlin_class_modifier(&info), "value ");
}

#[test]
fn kotlin_metadata_properties_have_no_parameter_ranges() {
    use vlie_binary_declarations::kotlin_model::{
        KotlinMemberInfo, KotlinModifiers, KotlinProperty, KotlinType,
    };
    use vlie_ide_declaration_rendering::render::kotlin_metadata_signature;

    for (modifiers, keyword) in [
        (KotlinModifiers::default(), "val"),
        (KotlinModifiers::VAR, "var"),
        (KotlinModifiers::CONST, "const val"),
    ] {
        let property = KotlinProperty {
            name: "value".into(),
            visibility: Default::default(),
            modality: Default::default(),
            member_kind: Default::default(),
            modifiers,
            type_parameters: Vec::new(),
            receiver: Some(KotlinType::class("p.Owner")),
            context_receivers: Vec::new(),
            context_parameters: Vec::new(),
            return_type: KotlinType::class("kotlin.Int"),
            getter: None,
            getter_contract: None,
            setter: None,
            setter_parameter: None,
            jvm: Default::default(),
            annotations: Vec::new(),
            hidden_api_since: None,
        };
        let info = KotlinMemberInfo::Property(Box::new(property));
        let signature =
            kotlin_metadata_signature(&info, "Owner", &Default::default(), None).unwrap();
        assert_eq!(signature.label, format!("{keyword} Owner.value: Int"));
        assert!(signature.parameters.is_empty());
        assert!(!signature.variadic);
    }
}

#[test]
fn metadata_signature_preserves_function_receivers_and_substituted_parameters() {
    use vlie_binary_declarations::kotlin_model::{
        KotlinClassifier, KotlinFunction, KotlinMemberInfo, KotlinModifiers, KotlinType,
        KotlinTypeParameter, KotlinTypeProjection, KotlinValueParameter, KotlinVariance,
    };
    use vlie_ide_declaration_rendering::render::{
        TypeArgument, TypeArguments, kotlin_metadata_signature,
    };

    let mut t = KotlinType::class("T");
    t.classifier = KotlinClassifier::TypeParameter {
        id: 0,
        name: "T".into(),
    };
    let mut receiver = KotlinType::class("kotlin.Function1");
    receiver.arguments = [
        KotlinType::class("kotlin.Int"),
        KotlinType::class("p.Result"),
    ]
    .into_iter()
    .map(|ty| KotlinTypeProjection::Type {
        variance: KotlinVariance::Invariant,
        ty,
    })
    .collect();
    let mut function = KotlinFunction {
        name: "apply".into(),
        visibility: Default::default(),
        modality: Default::default(),
        member_kind: Default::default(),
        modifiers: KotlinModifiers::default(),
        type_parameters: vec![KotlinTypeParameter {
            id: 0,
            name: "T".into(),
            variance: KotlinVariance::Invariant,
            reified: false,
            upper_bounds: Vec::new(),
            annotations: Vec::new(),
        }],
        receiver: Some(receiver),
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        value_parameters: vec![KotlinValueParameter {
            name: "input".into(),
            ty: t.clone(),
            declares_default: false,
            vararg_element_type: None,
            crossinline: false,
            noinline: false,
            annotations: Vec::new(),
        }],
        return_type: t,
        contract: None,
        jvm_signature: None,
        annotations: Vec::new(),
        hidden_api_since: None,
    };
    function.return_type.nullable = true;
    let arguments = TypeArguments::from_iter([(
        "T".into(),
        TypeArgument {
            text: "String".into(),
            compound: false,
        },
    )]);
    for (flag, modifier) in [
        (KotlinModifiers::INFIX, "infix "),
        (KotlinModifiers::OPERATOR, "operator "),
        (KotlinModifiers::TAILREC, "tailrec "),
    ] {
        function.modifiers = flag;
        let info = KotlinMemberInfo::Function(Box::new(function.clone()));
        let declared =
            kotlin_metadata_signature(&info, "Owner", &Default::default(), None).unwrap();
        assert_eq!(
            declared.label,
            format!("{modifier}fun <T> ((Int) -> Result).apply(input: T): T?")
        );
        let instantiated = kotlin_metadata_signature(&info, "Owner", &arguments, None).unwrap();
        assert_eq!(
            instantiated.label,
            format!("{modifier}fun ((Int) -> Result).apply(input: String): String?")
        );
        let [(start, end)] = instantiated.parameters.as_slice() else {
            panic!("one value parameter");
        };
        assert_eq!(
            &instantiated.label[*start as usize..*end as usize],
            "input: String"
        );
        assert!(!instantiated.variadic);
    }
}

#[test]
fn metadata_signatures_keep_platform_nullability_only_for_display() {
    use vlie_binary_declarations::kotlin_model::{
        KotlinFunction, KotlinMemberInfo, KotlinModifiers, KotlinType, KotlinTypeParameter,
        KotlinValueParameter, KotlinVariance,
    };
    use vlie_ide_declaration_rendering::render::kotlin_metadata_signature;

    let mut platform = KotlinType::class("foreign.Value");
    let mut upper = platform.clone();
    upper.nullable = true;
    platform.flexible_upper_bound = Some(Box::new(upper));
    let info = KotlinMemberInfo::Function(Box::new(KotlinFunction {
        name: "read".into(),
        visibility: Default::default(),
        modality: Default::default(),
        member_kind: Default::default(),
        modifiers: KotlinModifiers::default(),
        type_parameters: vec![KotlinTypeParameter {
            id: 0,
            name: "in".into(),
            variance: KotlinVariance::Invariant,
            reified: false,
            upper_bounds: vec![platform.clone()],
            annotations: Vec::new(),
        }],
        receiver: None,
        context_receivers: Vec::new(),
        context_parameters: vec![KotlinValueParameter {
            name: "_".into(),
            ty: platform.clone(),
            declares_default: false,
            vararg_element_type: None,
            crossinline: false,
            noinline: false,
            annotations: Vec::new(),
        }],
        value_parameters: vec![KotlinValueParameter {
            name: "value".into(),
            ty: platform.clone(),
            declares_default: false,
            vararg_element_type: None,
            crossinline: false,
            noinline: false,
            annotations: Vec::new(),
        }],
        return_type: platform,
        contract: None,
        jvm_signature: None,
        annotations: Vec::new(),
        hidden_api_since: None,
    }));
    let hover = kotlin_metadata_signature(&info, "Owner", &Default::default(), None).unwrap();
    assert_eq!(
        hover.label,
        "context(_: Value!) fun <`in`: Value!> read(value: Value!): Value!"
    );
    let document =
        kotlin_metadata_signature(&info, "Owner", &Default::default(), Some("p")).unwrap();
    assert_eq!(
        document.label,
        "context(_: foreign.Value) fun <`in`: foreign.Value> read(value: foreign.Value): foreign.Value"
    );
    let [(start, end)] = document.parameters.as_slice() else {
        panic!("one value parameter");
    };
    assert_eq!(
        &document.label[*start as usize..*end as usize],
        "value: foreign.Value"
    );
}

#[test]
fn kotlin_facade_signatures_retain_written_and_inferred_return_types() {
    use vlie_declaration_index::ClassViewKey;
    use vlie_ide_declaration_rendering::render::{
        library_signature, parameters, source_return_type, type_ref_text,
    };
    use vlie_ide_symbol_queries::{DefKind, symbol_at};
    use vlie_salsa::TestDb;

    let source = "package p\nclass Value\nfun <T> identity(value: T): T = value\nfun explicit(value: Int): Int = value\nfun inferred() = Value()\nfun unit() {}\nval text: Value = Value()";
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let view = ClassViewKey::of_file(db.db(), file.file_id(db.db()));
    for (name, written, label) in [
        ("identity", Some("T"), "fun <T> identity(value: T): T"),
        ("explicit", Some("Int"), "fun explicit(value: Int): Int"),
        ("inferred", None, "fun inferred(): Value"),
        ("unit", None, "fun unit(): Unit"),
        ("text", Some("Value"), "val text: Value"),
    ] {
        let at = TextSize::try_from(source.find(name).unwrap() + 1).unwrap();
        let symbol = symbol_at(db.db(), file, at).unwrap();
        let (DefKind::Function(member) | DefKind::Property(member)) = symbol else {
            panic!("expected a facade declaration of {name}");
        };
        let ret = source_return_type(db.db(), view, member).map(|ret| type_ref_text(&ret, true));
        assert_eq!(ret.as_deref(), written, "{name}");
        let actual = library_signature(db.db(), view, &symbol, true).unwrap();
        assert_eq!(actual, label, "{name}");
        if matches!(name, "identity" | "explicit") {
            let params = parameters(db.db(), view, member);
            assert_eq!(params.len(), 1);
            assert_eq!(params[0].0.as_deref(), Some("value"));
        }
    }
}

#[test]
fn body_class_callables_expose_their_written_parameters_and_return_types() {
    use vlie_declaration_index::ClassViewKey;
    use vlie_ide_declaration_rendering::render::{
        parameters, parameters_with_default, source_return_type, type_ref_text, vararg_parameter,
    };
    use vlie_ide_symbol_queries::{DefKind, symbol_at};
    use vlie_salsa::TestDb;

    for (language, source, name, return_type, parameter_types, defaults, vararg) in [
        (
            vlie_core::Language::Java,
            "class Host { void run() { class Local { long gather(int first, int... rest) { return 0; } } } }",
            "gather",
            "long",
            vec!["int", "int[]"],
            vec![false, false],
            Some(1),
        ),
        (
            vlie_core::Language::Java,
            "class Host { void run() { new Host() { boolean inspect(int first) { return false; } }; } }",
            "inspect",
            "boolean",
            vec!["int"],
            vec![false],
            None,
        ),
        (
            vlie_core::Language::Kotlin,
            "class Host { fun run() { class Local { fun gather(first: Int = 0, vararg rest: Int): Long = 1L } } }",
            "gather",
            "Long",
            vec!["Int", "Int"],
            vec![true, false],
            Some(1),
        ),
        (
            vlie_core::Language::Kotlin,
            "class Host { fun run() { val obj = object { fun inspect(first: Int): Boolean = false } } }",
            "inspect",
            "Boolean",
            vec!["Int"],
            vec![false],
            None,
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let at = TextSize::try_from(source.find(name).unwrap() + 1).unwrap();
        let Some(DefKind::Function(member)) = symbol_at(db.db(), file, at) else {
            panic!("missing body class member {name} in {source}");
        };
        assert!(matches!(
            member.owner.origin(db.db()),
            vlie_salsa::DeclOrigin::Local { .. } | vlie_salsa::DeclOrigin::Anonymous { .. }
        ));
        let view = ClassViewKey::of_file(db.db(), file.file_id(db.db()));
        let kotlin = language.is_kotlin();
        let params = parameters(db.db(), view, member);
        assert_eq!(
            params
                .iter()
                .map(|(name, _)| name.as_deref().unwrap())
                .collect::<Vec<_>>(),
            if vararg.is_some() {
                vec!["first", "rest"]
            } else {
                vec!["first"]
            }
        );
        assert_eq!(
            params
                .iter()
                .map(|(_, ty)| type_ref_text(ty, kotlin))
                .collect::<Vec<_>>(),
            parameter_types,
            "{source}"
        );
        assert_eq!(parameters_with_default(db.db(), view, member), defaults);
        assert_eq!(vararg_parameter(db.db(), view, member, kotlin), vararg);
        assert_eq!(
            type_ref_text(&source_return_type(db.db(), view, member).unwrap(), kotlin),
            return_type
        );
    }
}

#[test]
fn kotlin_nonfinal_vararg_is_not_a_java_variadic_parameter() {
    use vlie_declaration_index::ClassViewKey;
    use vlie_ide_declaration_rendering::render::{
        library_signature, member_signature, parameters, parameters_with_default, vararg_parameter,
    };
    use vlie_ide_symbol_queries::{DefKind, symbol_at};
    use vlie_salsa::TestDb;

    let source = "class K { fun sum(vararg values: Int, limit: Int = 1): Int = limit }";
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let at = TextSize::try_from(source.find("sum").unwrap()).unwrap();
    let Some(DefKind::Function(member)) = symbol_at(db.db(), file, at) else {
        panic!("missing function");
    };
    let view = ClassViewKey::of_file(db.db(), file.file_id(db.db()));
    assert_eq!(vararg_parameter(db.db(), view, member, true), Some(0));
    assert_eq!(vararg_parameter(db.db(), view, member, false), None);
    assert_eq!(
        parameters_with_default(db.db(), view, member),
        [false, true]
    );
    let params = parameters(db.db(), view, member);
    let signature =
        member_signature(db.db(), view, member, true, &params, &Default::default()).unwrap();
    assert_eq!(
        signature.label,
        "fun sum(vararg values: Int, limit: Int = TODO()): Int"
    );
    assert!(!signature.variadic);
    assert_eq!(
        library_signature(db.db(), view, &DefKind::Function(member), false).as_deref(),
        Some("int sum(int[] values, int limit)")
    );
}

#[test]
fn kotlin_override_names_replace_only_named_argument_slots() {
    use vlie_binary_declarations::KotlinValueParam;
    use vlie_ide_declaration_rendering::render::take_kotlin_names;

    let ty = TypeRef::Primitive(vlie_item_tree::PrimitiveType::Int);
    let mut params = vec![
        (Some("old".into()), ty.clone()),
        (Some("fallback".into()), ty.clone()),
        (None, ty.clone()),
    ];
    take_kotlin_names(
        &mut params,
        &[
            KotlinValueParam {
                name: "renamed".into(),
                has_default: true,
                is_vararg: false,
            },
            KotlinValueParam {
                name: "".into(),
                has_default: false,
                is_vararg: false,
            },
        ],
    );
    assert_eq!(
        params,
        [
            (Some("renamed".into()), ty.clone()),
            (Some("fallback".into()), ty.clone()),
            (None, ty)
        ]
    );
}

#[test]
fn deeply_nested_callable_metadata_preserves_projections_and_parameter_ranges() {
    use vlie_binary_declarations::kotlin_model::{
        KotlinFunction, KotlinMemberInfo, KotlinType, KotlinTypeProjection, KotlinValueParameter,
        KotlinVariance,
    };
    use vlie_ide_declaration_rendering::render::kotlin_metadata_signature;

    let mut nested = KotlinType::class("p.Value");
    nested.nullable = true;
    let mut expected = "Value?".to_owned();
    for depth in 0..12 {
        let mut container = KotlinType::class("kotlin.collections.List");
        let (variance, prefix) = if depth % 2 == 0 {
            (KotlinVariance::Out, "out ")
        } else {
            (KotlinVariance::Invariant, "")
        };
        container.arguments = vec![KotlinTypeProjection::Type {
            variance,
            ty: nested,
        }];
        nested = container;
        expected = format!("List<{prefix}{expected}>");
    }
    let mut function = KotlinType::class("kotlin.Function1");
    function.arguments = [nested.clone(), KotlinType::class("kotlin.Int")]
        .into_iter()
        .map(|ty| KotlinTypeProjection::Type {
            variance: KotlinVariance::Invariant,
            ty,
        })
        .collect();
    function.nullable = true;
    let member = KotlinMemberInfo::Function(Box::new(KotlinFunction {
        name: "transform".into(),
        visibility: Default::default(),
        modality: Default::default(),
        member_kind: Default::default(),
        modifiers: Default::default(),
        type_parameters: Vec::new(),
        receiver: Some(function),
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        value_parameters: vec![KotlinValueParameter {
            name: "data".into(),
            ty: nested.clone(),
            declares_default: false,
            vararg_element_type: None,
            crossinline: false,
            noinline: false,
            annotations: Vec::new(),
        }],
        return_type: nested,
        contract: None,
        jvm_signature: None,
        annotations: Vec::new(),
        hidden_api_since: None,
    }));
    let signature = kotlin_metadata_signature(&member, "Owner", &Default::default(), None).unwrap();
    assert_eq!(
        signature.label,
        format!("fun (({expected}) -> Int)?.transform(data: {expected}): {expected}")
    );
    let [(start, end)] = signature.parameters.as_slice() else {
        panic!("expected one parameter");
    };
    assert_eq!(
        &signature.label[*start as usize..*end as usize],
        format!("data: {expected}")
    );
}
