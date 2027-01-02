// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_extension_abi::*;
use vlie_extension_starlark::Extension;

pub(super) const MANIFEST: &str = r#"
[extension]
id = "test"
version = "0.1.0"
api = ">=1.0, <2.0"
kinds = ["plugin"]

[plugin]
entry = "test.star"

[enable]
processor = "p.Processor"
"#;

pub(super) fn plugin(body: &str) -> Extension {
    let source = format!(
        "def _members(cls):\n{body}\n\nPLUGIN = plugin(annotations = [\"p.Gen\"], members = _members)\n"
    );
    Extension::from_files(MANIFEST, &source).unwrap()
}

pub(super) fn string_type() -> Type {
    Type::Class {
        name: "String".into(),
        args: Vec::new(),
        nullable: Nullness::Unknown,
    }
}

pub(super) fn annotation(qualified: &str) -> AnnotationDecl {
    AnnotationDecl {
        name: qualified.rsplit('.').next().unwrap().into(),
        qualified_name: Some(qualified.into()),
        values: Vec::new(),
    }
}

pub(super) fn field(name: &str, ty: Type, modifiers: &[&str]) -> FieldDecl {
    FieldDecl {
        slot: 0,
        name: name.into(),
        ty,
        access: Access::Private,
        modifiers: modifiers.iter().copied().map(SmolStr::new).collect(),
        annotations: Vec::new(),
        has_initializer: false,
    }
}

pub(super) fn class(name: &str, annotations: Vec<AnnotationDecl>, mut fields: Vec<FieldDecl>) -> ClassDecl {
    for (slot, f) in fields.iter_mut().enumerate() {
        f.slot = slot as u32;
    }
    ClassDecl {
        modality: vlie_extension_abi::Modality::Open,
        properties: Vec::new(),
        name: name.into(),
        kind: ClassKind::Class,
        access: Access::Public,
        modifiers: Vec::new(),
        annotations,
        type_params: Vec::new(),
        fields,
        record_components: Vec::new(),
        constructors: Vec::new(),
        methods: Vec::new(),
        nested: Vec::new(),
        enclosing: Vec::new(),
        package: "p".into(),
        imports: Vec::new(),
        superclass: None,
        interfaces: Vec::new(),
        config: Vec::new(),
    }
}

