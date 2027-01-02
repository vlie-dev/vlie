// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_extension_abi::{Access, ClassDecl, ClassKind, Modality};

pub(super) fn empty_class() -> ClassDecl {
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
