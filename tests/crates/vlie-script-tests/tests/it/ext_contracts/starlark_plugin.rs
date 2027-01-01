// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;

use vlie_extension_abi::*;
use vlie_extension_starlark::{Extension, LoadError};

const MANIFEST: &str = r#"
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

fn plugin(body: &str) -> Extension {
    let source = format!(
        "def _members(cls):\n{body}\n\nPLUGIN = plugin(annotations = [\"p.Gen\"], members = _members)\n"
    );
    Extension::from_files(MANIFEST, &source).unwrap()
}

fn string_type() -> Type {
    Type::Class {
        name: "String".into(),
        args: Vec::new(),
        nullable: Nullness::Unknown,
    }
}

fn annotation(qualified: &str) -> AnnotationDecl {
    AnnotationDecl {
        name: qualified.rsplit('.').next().unwrap().into(),
        qualified_name: Some(qualified.into()),
        values: Vec::new(),
    }
}

fn field(name: &str, ty: Type, modifiers: &[&str]) -> FieldDecl {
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

fn class(name: &str, annotations: Vec<AnnotationDecl>, mut fields: Vec<FieldDecl>) -> ClassDecl {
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

/// REQ-0756, REQ-0758: granting or revoking workspace trust is CLI-only and
/// never exposed through the Starlark host API or prelude.
#[test]
fn starlark_host_api_exposes_no_trust_grant_or_sync_capability() {
    let grants_or_syncs = |name: &str| {
        let lower = name.to_ascii_lowercase();
        lower.contains("trust") || lower.contains("revoke") || lower.contains("sync")
    };

    // The symbols plugin code can name, with their parameters and members.
    let exposed = vlie_extension_starlark::engine::exposed_symbols().expect("the prelude loads");
    let named = |name: &str| exposed.iter().find(|symbol| symbol.name == name);
    // The list is the real one: it holds the prelude's entry point with the
    // parameters plugins pass it, and the host's own globals.
    assert_eq!(
        named("plugin").map(|symbol| symbol.parameters.as_slice()),
        Some(
            &[
                "annotations",
                "members",
                "local_types",
                "helpers",
                "stripped_elements",
                "sneaky_throws_annotations"
            ]
            .map(String::from)[..]
        )
    );
    assert!(named("report").is_some_and(|symbol| !symbol.parameters.is_empty()));
    assert!(named("struct").is_some() && named("len").is_some());
    for symbol in &exposed {
        for name in std::iter::once(&symbol.name)
            .chain(&symbol.parameters)
            .chain(&symbol.members)
        {
            assert!(
                !grants_or_syncs(name),
                "Starlark host surface must not expose trust or sync through `{}` (`{name}`)",
                symbol.name
            );
        }
    }

    // The value the host passes a plugin: every member reachable from it.
    let walk = plugin(
        "    seen = {}\n    work = [cls]\n    for _ in range(100000):\n        if not work:\n            break\n        value = work.pop()\n        if type(value) == \"struct\":\n            for attr in dir(value):\n                seen[attr] = True\n                work.append(getattr(value, attr))\n        elif type(value) == \"list\" or type(value) == \"tuple\":\n            work.extend(value)\n        elif type(value) == \"dict\":\n            work.extend(value.values())\n    return [report(\",\".join(sorted(seen.keys())), error = False)]",
    );
    let mut cls = class(
        "C",
        vec![annotation("p.Gen")],
        vec![field("name", string_type(), &["final"])],
    );
    cls.config.push(ConfigFile {
        dir: "src".into(),
        text: "a = b".into(),
        imports: Vec::new(),
    });
    let out = walk
        .members_within(&cls, vlie_extension_starlark::Budget::default(), || false)
        .unwrap();
    let [Fact::Report { message, .. }] = &out.facts[..] else {
        panic!("the walk reports the members it saw: {:?}", out.facts);
    };
    let members: Vec<&str> = message.split(',').collect();
    for expected in [
        "annotations",
        "config",
        "fields",
        "methods",
        "text",
        "qualified_name",
    ] {
        assert!(members.contains(&expected), "{members:?}");
    }
    for member in &members {
        assert!(
            !grants_or_syncs(member),
            "the class a plugin is passed must not expose `{member}`"
        );
    }

    // No call grants trust or starts a sync: the entry point takes no such
    // argument, so a plugin that passes one doesn't load, and the names are
    // unbound.
    for argument in ["trust = True", "sync = True", "revoke = \"/tmp\""] {
        let source = format!(
            "def _members(cls):\n    return []\nPLUGIN = plugin(annotations = [\"p.Gen\"], members = _members, {argument})\n"
        );
        assert!(
            matches!(
                Extension::from_files(MANIFEST, &source),
                Err(LoadError::Starlark(_))
            ),
            "`plugin` must reject the argument `{argument}`"
        );
    }
    for call in [
        "trust(\"/tmp\")",
        "trust_workspace(\"/tmp\")",
        "revoke_workspace(\"/tmp\")",
        "sync(trust = True)",
    ] {
        let source = format!(
            "def _members(cls):\n    {call}\n    return []\nPLUGIN = plugin(annotations = [\"p.Gen\"], members = _members)\n"
        );
        assert!(
            matches!(
                Extension::from_files(MANIFEST, &source),
                Err(LoadError::Starlark(_))
            ),
            "Starlark must reject `{call}` as an unbound symbol"
        );
    }
}

const REVIEWED_SYMBOLS: &[&str] = &[
    "False",
    "None",
    "True",
    "abs",
    "add_supertype",
    "all",
    "annotation",
    "any",
    "array_type",
    "bool",
    "bytes",
    "chr",
    "class_type",
    "constructor",
    "delegate",
    "dict",
    "dir",
    "enum_constant",
    "enumerate",
    "extension_methods",
    "fail",
    "field",
    "float",
    "function_type",
    "getattr",
    "hasattr",
    "hash",
    "int",
    "len",
    "list",
    "max",
    "method",
    "min",
    "modify",
    "nested_class",
    "ord",
    "param",
    "plugin",
    "primitive_type",
    "property",
    "range",
    "report",
    "report_uses",
    "repr",
    "reversed",
    "sneaky_throws",
    "sorted",
    "str",
    "struct",
    "synthesize_companion",
    "synthesize_object",
    "synthesize_top_level",
    "tuple",
    "type",
    "type_param",
    "type_var",
    "wildcard_type",
    "zip",
];

/// REQ-8815: every symbol plugin code can name is on this reviewed list, and
/// each is documented, so a new host global fails here until it is reviewed.
#[test]
fn the_exposed_symbols_are_a_reviewed_documented_list() {
    let exposed = vlie_extension_starlark::engine::exposed_symbols().expect("the prelude loads");
    let reviewed: std::collections::BTreeSet<&str> = REVIEWED_SYMBOLS.iter().copied().collect();
    let names: std::collections::BTreeSet<&str> = exposed.iter().map(|s| s.name.as_str()).collect();
    let unreviewed: Vec<_> = names.difference(&reviewed).collect();
    assert!(unreviewed.is_empty(), "unreviewed symbols: {unreviewed:?}");
    for symbol in &exposed {
        let reaches_out = ["build", "exec", "env", "file", "net", "time", "random"]
            .iter()
            .any(|word| symbol.name.to_ascii_lowercase().contains(word));
        assert!(!reaches_out, "`{}` reaches outside the call", symbol.name);
    }
}
