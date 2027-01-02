// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value as Json, json};
use starlark::environment::Module;
use starlark::values::Value;
use vlie_extension_abi::*;
use vlie_extension_starlark::values::*;

fn assert_fields<'v>(fields: &[&str], get: impl Fn(&str) -> Option<Value<'v>>, expected: Json) {
    let Json::Object(object) = expected else {
        panic!("expected a declaration record");
    };
    assert_eq!(fields.len(), object.len());
    let listed: std::collections::BTreeSet<_> = fields.iter().copied().collect();
    assert_eq!(listed.len(), fields.len());
    assert_eq!(listed, object.keys().map(String::as_str).collect());
    for (name, value) in object {
        assert_eq!(
            get(&name).unwrap().to_json_value().unwrap(),
            value,
            "{name}"
        );
    }
    assert!(get("unknown_field").is_none());
}

fn primitive() -> Type {
    Type::Primitive("int".into())
}

fn primitive_json() -> Json {
    json!({"kind": "primitive", "name": "int"})
}

fn marker() -> AnnotationDecl {
    AnnotationDecl {
        name: "Mark".into(),
        qualified_name: Some("p.Mark".into()),
        values: vec![],
    }
}

fn marker_json() -> Json {
    json!({"name": "Mark", "qualified_name": "p.Mark", "values": {}})
}

fn param() -> ParamDecl {
    ParamDecl {
        name: "arg".into(),
        ty: primitive(),
        annotations: vec![marker()],
    }
}

fn param_json() -> Json {
    json!({"name": "arg", "type": primitive_json(), "annotations": [marker_json()]})
}

fn type_param() -> TypeParamDecl {
    TypeParamDecl {
        name: "T".into(),
        bounds: vec![Type::Other],
    }
}

fn type_param_json() -> Json {
    json!({"name": "T", "bounds": [{"kind": "other"}]})
}

#[test]
fn annotation_projection_handles_every_value_kind() {
    let decl = AnnotationDecl {
        name: "A".into(),
        qualified_name: None,
        values: vec![
            ("bool".into(), AnnotationValue::Bool(true)),
            ("text".into(), AnnotationValue::Str("text".into())),
            (
                "choice".into(),
                AnnotationValue::EnumConstant("BLUE".into()),
            ),
            ("klass".into(), AnnotationValue::Class(primitive())),
            (
                "list".into(),
                AnnotationValue::List(vec![AnnotationValue::Bool(false), AnnotationValue::Other]),
            ),
            (
                "nested".into(),
                AnnotationValue::Annotation(Box::new(marker())),
            ),
            ("other".into(), AnnotationValue::Other),
        ],
    };
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        assert_fields(
            ANNOTATION_FIELDS,
            |name| annotation_field(heap, &decl, name),
            json!({
                "name": "A", "qualified_name": null, "values": {
                    "bool": true, "text": "text", "choice": "BLUE", "klass": primitive_json(), "list": [false, null], "nested": marker_json(), "other": null,
                }
            }),
        );
        assert_fields(
            ANNOTATION_FIELDS,
            |name| annotation_field(heap, &marker(), name),
            marker_json(),
        );
    });
}

#[test]
fn class_projection_lists_each_field_and_its_nested_values() {
    let field = FieldDecl {
        slot: 1,
        name: "value".into(),
        ty: primitive(),
        access: Access::Private,
        modifiers: vec!["static".into()],
        annotations: vec![marker()],
        has_initializer: true,
    };
    let property = PropertyDecl {
        slot: 2,
        name: "property".into(),
        ty: None,
        receiver: Some(primitive()),
        access: Access::Internal,
        modality: Modality::Abstract,
        modifiers: vec![],
        annotations: vec![],
        is_var: true,
        has_initializer: false,
    };
    let constructor = ConstructorDecl {
        slot: 3,
        params: vec![param()],
        access: Access::Protected,
        annotations: vec![marker()],
        type_params: vec![type_param()],
        throws: vec![Type::Other],
    };
    let method = MethodDecl {
        modality: Modality::Open,
        receiver: None,
        slot: 4,
        name: "method".into(),
        params: vec![param()],
        returns: Some(primitive()),
        access: Access::Package,
        modifiers: vec!["final".into()],
        annotations: vec![],
        type_params: vec![type_param()],
        throws: vec![],
    };
    let imported = ImportDecl {
        path: "p.Util".into(),
        is_static: true,
        star: false,
    };
    let cls = ClassDecl {
        modality: Modality::Sealed,
        properties: vec![property.clone()],
        name: "Child".into(),
        kind: ClassKind::Record,
        access: Access::Public,
        modifiers: vec!["final".into()],
        annotations: vec![marker()],
        type_params: vec![type_param()],
        fields: vec![field.clone()],
        record_components: vec![param()],
        constructors: vec![constructor.clone()],
        methods: vec![method.clone()],
        nested: vec![NestedDecl {
            slot: 5,
            name: "Inner".into(),
            kind: ClassKind::Interface,
        }],
        enclosing: vec!["Outer".into()],
        package: "p".into(),
        imports: vec![imported.clone()],
        superclass: None,
        interfaces: vec![Type::Other],
        config: vec![ConfigFile {
            dir: "src".into(),
            text: "config".into(),
            imports: vec![ImportedConfig {
                path: "shared".into(),
                text: "shared-config".into(),
            }],
        }],
    };
    let field_json = json!({"slot": 1, "name": "value", "type": primitive_json(), "access": "private", "modifiers": ["static"], "annotations": [marker_json()], "has_initializer": true});
    let property_json = json!({"slot": 2, "name": "property", "type": null, "receiver": primitive_json(), "access": "internal", "modality": "abstract", "modifiers": [], "annotations": [], "mutable": true, "has_initializer": false});
    let constructor_json = json!({"slot": 3, "params": [param_json()], "access": "protected", "annotations": [marker_json()], "type_params": [type_param_json()], "throws": [{"kind": "other"}]});
    let method_json = json!({"slot": 4, "name": "method", "params": [param_json()], "returns": primitive_json(), "modality": "open", "receiver": null, "access": "package", "modifiers": ["final"], "annotations": [], "type_params": [type_param_json()], "throws": []});
    let import_json = json!({"path": "p.Util", "static": true, "star": false});
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        assert_fields(
            FIELD_FIELDS,
            |name| field_field(heap, &field, name),
            field_json.clone(),
        );
        assert_fields(
            PROPERTY_FIELDS,
            |name| property_field(heap, &property, name),
            property_json.clone(),
        );
        assert_fields(
            CONSTRUCTOR_FIELDS,
            |name| constructor_field(heap, &constructor, name),
            constructor_json.clone(),
        );
        assert_fields(
            METHOD_FIELDS,
            |name| method_field(heap, &method, name),
            method_json.clone(),
        );
        assert_fields(
            PARAM_FIELDS,
            |name| param_field(heap, &param(), name),
            param_json(),
        );
        assert_fields(
            TYPE_PARAM_FIELDS,
            |name| type_param_field(heap, &type_param(), name),
            type_param_json(),
        );
        assert_fields(
            IMPORT_FIELDS,
            |name| import_field(heap, &imported, name),
            import_json.clone(),
        );
        assert_fields(
            CLASS_FIELDS,
            |name| class_field(heap, &cls, name),
            json!({
                "modality": "sealed", "properties": [property_json], "name": "Child", "kind": "record", "access": "public", "modifiers": ["final"], "annotations": [marker_json()], "type_params": [type_param_json()], "fields": [field_json], "record_components": [param_json()], "constructors": [constructor_json], "methods": [method_json], "nested": [{"slot": 5, "name": "Inner", "kind": "interface"}], "enclosing": ["Outer"], "package": "p", "imports": [import_json], "superclass": null, "interfaces": [{"kind": "other"}], "config": [{"dir": "src", "text": "config", "imports": [{"path": "shared", "text": "shared-config"}]}],
            }),
        );
        let mut with_parent = cls.clone();
        with_parent.superclass = Some(Type::Other);
        assert_eq!(
            class_field(heap, &with_parent, "superclass")
                .unwrap()
                .to_json_value()
                .unwrap(),
            json!({"kind": "other"})
        );
    });
}

#[test]
fn top_level_values_distinguish_inferred_types_and_unknown_fields() {
    let function = FunctionDecl {
        package: "p".into(),
        name: "get".into(),
        params: vec![param()],
        returns: None,
        receiver: Some(Type::Other),
        access: Access::Internal,
        modifiers: vec!["inline".into()],
        annotations: vec![marker()],
        type_params: vec![type_param()],
    };
    let alias = TypeAliasDecl {
        package: "p".into(),
        name: "Alias".into(),
        access: Access::Public,
        modifiers: vec![],
        annotations: vec![marker()],
        type_params: vec![type_param()],
        aliased: primitive(),
    };
    let constant = EnumConstantDecl {
        slot: u32::MAX,
        name: "BLUE".into(),
        annotations: vec![marker()],
    };
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        assert_fields(
            FUNCTION_FIELDS,
            |name| function_field(heap, &function, name),
            json!({
                "name": "get", "package": "p", "params": [param_json()], "returns": null, "receiver": {"kind": "other"}, "access": "internal", "modifiers": ["inline"], "annotations": [marker_json()], "type_params": [type_param_json()],
            }),
        );
        assert_fields(
            TYPE_ALIAS_FIELDS,
            |name| type_alias_field(heap, &alias, name),
            json!({
                "name": "Alias", "package": "p", "access": "public", "modifiers": [], "annotations": [marker_json()], "type_params": [type_param_json()], "aliased": primitive_json(),
            }),
        );
        assert_fields(
            ENUM_CONSTANT_FIELDS,
            |name| enum_constant_field(heap, &constant, name),
            json!({"slot": u32::MAX, "name": "BLUE", "annotations": [marker_json()]}),
        );
        let mut explicit = function.clone();
        explicit.returns = Some(primitive());
        explicit.receiver = None;
        assert_eq!(
            function_field(heap, &explicit, "returns")
                .unwrap()
                .to_json_value()
                .unwrap(),
            primitive_json()
        );
        assert!(
            function_field(heap, &explicit, "receiver")
                .unwrap()
                .is_none()
        );
    });
}
