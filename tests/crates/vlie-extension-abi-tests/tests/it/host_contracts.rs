// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_extension_abi::*;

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

#[test]
fn no_extensions_checks_cancellation_before_not_loaded() {
    let host = NoExtensions;
    assert!(host.extensions().is_empty());
    let cls = empty_class();
    assert_eq!(
        host.evaluate("lombok", &cls, &|| true),
        Err(CallError::Cancelled)
    );
    assert_eq!(
        host.evaluate("lombok", &cls, &|| false),
        Err(CallError::Failed(PluginFailure::NotLoaded("lombok".into())))
    );
}

#[test]
fn qualified_name_candidates_extracts_dotted_tokens() {
    let found: Vec<&str> = qualified_name_candidates("").collect();
    assert!(found.is_empty());
    let found: Vec<&str> = qualified_name_candidates("... .foo. bar").collect();
    assert!(found.is_empty());
    let found: Vec<&str> =
        qualified_name_candidates("lombok.Getter, com.acme.Outer$Inner.f();").collect();
    assert_eq!(found, ["lombok.Getter", "com.acme.Outer$Inner.f"]);
}
