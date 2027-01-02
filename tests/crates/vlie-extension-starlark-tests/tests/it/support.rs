// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_extension_abi::*;
use vlie_extension_starlark::{Extension, ExtensionSource, LoadError, Manifest, StarlarkHost};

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

pub(super) fn load_plugin(manifest: &str, entry: &str) -> Result<Extension, LoadError> {
    Extension::load(Manifest::parse(manifest)?, entry)
}

pub(super) fn host_with_sources(sources: &[ExtensionSource]) -> StarlarkHost {
    let mut host = StarlarkHost::default();
    for source in sources {
        host.load_source(source).unwrap();
    }
    host
}

pub(super) fn plugin(body: &str) -> Extension {
    let source = format!(
        "def _members(cls):\n{body}\n\nPLUGIN = plugin(annotations = [\"p.Gen\"], members = _members)\n"
    );
    load_plugin(MANIFEST, &source).unwrap()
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

pub(super) fn class(
    name: &str,
    annotations: Vec<AnnotationDecl>,
    mut fields: Vec<FieldDecl>,
) -> ClassDecl {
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

pub(super) struct ExposedSymbol {
    pub name: String,
    pub parameters: Vec<String>,
    pub members: Vec<String>,
}

/// The exact names and documentation of the real sandbox base and the
/// compiled-in prelude. Evaluation tests separately verify that each
/// reviewed name is visible through the production loader.
pub(super) fn sandbox_symbols(include_prelude: bool) -> Vec<ExposedSymbol> {
    use starlark::docs::{DocFunction, DocItem, DocMember};
    use starlark::environment::Module;
    use starlark::eval::Evaluator;
    use vlie_extension_starlark::sandbox;

    fn parameters(function: &DocFunction) -> Vec<String> {
        let params = &function.params;
        params
            .pos_only
            .iter()
            .chain(&params.pos_or_named)
            .chain(&params.args)
            .chain(&params.named_only)
            .chain(&params.kwargs)
            .map(|param| param.name.clone())
            .collect()
    }

    let globals = sandbox::globals_builder().build();
    let prelude = include_prelude.then(|| {
        let source = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../crates/ext/vlie-extension-starlark/src/prelude.star"
        ));
        Module::with_temp_heap(|module| {
            let ast = sandbox::parse("prelude.star", source).unwrap();
            let mut eval = Evaluator::new(&module);
            sandbox::limit(&mut eval, vlie_extension_starlark::Budget::default()).unwrap();
            eval.eval_module(ast, &globals).unwrap();
            drop(eval);
            module.freeze().unwrap()
        })
    });
    let prelude_members = prelude
        .as_ref()
        .map(|module| module.documentation().members)
        .unwrap_or_default();
    let mut symbols: Vec<ExposedSymbol> = globals
        .documentation()
        .members
        .into_iter()
        .chain(prelude_members)
        .map(|(name, item)| {
            let (parameters, members) = match &item {
                DocItem::Member(DocMember::Function(function)) => {
                    (parameters(function), Vec::new())
                }
                DocItem::Member(DocMember::Property(_)) => (Vec::new(), Vec::new()),
                DocItem::Type(ty) => (
                    ty.constructor.as_ref().map(parameters).unwrap_or_default(),
                    ty.members.keys().cloned().collect(),
                ),
                DocItem::Module(module) => (Vec::new(), module.members.keys().cloned().collect()),
            };
            ExposedSymbol {
                name,
                parameters,
                members,
            }
        })
        .collect();
    // Include undocumented globals as well so a newly added capability
    // cannot evade the exact reviewed list via missing documentation.
    let prelude_names: Vec<String> = prelude
        .as_ref()
        .map(|module| {
            module
                .names()
                .map(|name| name.as_str().to_owned())
                .collect()
        })
        .unwrap_or_default();
    let undocumented: Vec<String> = globals
        .names()
        .map(|name| name.as_str().to_owned())
        .chain(prelude_names)
        .filter(|name| !symbols.iter().any(|symbol| symbol.name == *name))
        .collect();
    symbols.extend(undocumented.into_iter().map(|name| ExposedSymbol {
        name,
        parameters: Vec::new(),
        members: Vec::new(),
    }));
    symbols.sort_by(|a, b| a.name.cmp(&b.name));
    symbols.dedup_by(|a, b| a.name == b.name);
    symbols
}
