// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;

use crate::api::*;
use crate::{
    Budget, CallError, Extension, LoadError, Manifest, ManifestError, PluginFailure, bundled,
    bundled_named,
};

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

fn names(members: &[Member]) -> Vec<String> {
    members
        .iter()
        .map(|m| match m {
            Member::Method(m) => format!("method {}/{}", m.name, m.params.len()),
            Member::Constructor(c) => format!("constructor/{}", c.params.len()),
            Member::Field(f) => format!("field {}", f.name),
            Member::NestedClass(n) => format!("class {}", n.name),
            Member::EnumConstant(e) => format!("constant {}", e.name),
        })
        .collect()
}

#[test]
fn every_bundled_plugin_loads() {
    let loaded: Vec<&str> = bundled().iter().map(|e| e.name()).collect();
    assert_eq!(loaded, ["lombok"]);
    let lombok = bundled_named("lombok").unwrap();
    assert_eq!(
        lombok.processor(),
        Some("lombok.launch.AnnotationProcessorHider$AnnotationProcessor")
    );
    assert_eq!(lombok.manifest().version.to_string(), "1.5.0");
    assert_eq!(lombok.config_files(), ["lombok.config"]);
    assert_eq!(lombok.manifest().config_import.as_deref(), Some("import"));
    assert_eq!(lombok.helpers(), ["lombok.experimental.Helper"]);
    assert_eq!(lombok.sneaky_throws_annotations(), ["lombok.SneakyThrows"]);
}

#[test]
fn a_manifest_for_another_api_is_refused_before_its_code_runs() {
    let manifest = MANIFEST.replace(">=1.0, <2.0", ">=2.0");
    let result = Extension::from_files(&manifest, "fail(\"never runs\")");
    assert!(matches!(
        result,
        Err(LoadError::Manifest(ManifestError::Api { .. }))
    ));
}

#[test]
fn an_invalid_manifest_is_refused() {
    for (from, to) in [
        ("id = \"test\"", "id = \"Test Ext\""),
        ("version = \"0.1.0\"", "version = \"one\""),
        ("entry = \"test.star\"", "entry = \"../outside.star\""),
        ("entry = \"test.star\"", "entry = \"/abs.star\""),
        ("kinds = [\"plugin\"]", "kinds = [\"checker\"]"),
        ("processor = \"p.Processor\"", "processor = \"p..X\""),
        ("[plugin]", "unknown = 1\n[plugin]"),
        (
            "entry = \"test.star\"",
            "entry = \"test.star\"\nconfig = [\"../x.config\"]",
        ),
        (
            "entry = \"test.star\"",
            "entry = \"test.star\"\nconfig_import = \"im port\"",
        ),
    ] {
        let manifest = MANIFEST.replace(from, to);
        assert!(Manifest::parse(&manifest).is_err(), "accepted {to}");
    }
    assert!(Manifest::parse(MANIFEST).is_ok());
}

#[test]
fn a_plugin_reads_the_class_and_returns_members() {
    let ext =
        plugin("    return [method(\"get\" + f.name, f.type, cause = f.name) for f in cls.fields]");
    let cls = class(
        "C",
        vec![annotation("p.Gen")],
        vec![field("x", string_type(), &[])],
    );
    assert!(ext.applies_to(&cls));
    let members = ext.members(&cls).unwrap().members;
    assert_eq!(
        members,
        vec![Member::Method(MethodOut {
            name: "getx".into(),
            returns: string_type(),
            params: Vec::new(),
            access: Access::Public,
            is_static: false,
            is_final: false,
            is_abstract: false,
            type_params: Vec::new(),
            annotations: Vec::new(),
            cause: Some("x".into()),
        })]
    );
}

#[test]
fn a_member_carries_modifiers_annotations_and_enum_constants() {
    let ext = plugin(
        "    a = cls.annotations[0]\n    return [\
         method(\"m\", primitive_type(\"void\"), final = True, \
         annotations = [a, annotation(\"java.lang.Deprecated\", {\"forRemoval\": True})]), \
         nested_class(\"E\", [enum_constant(\"x\")], kind = \"enum\"), \
         nested_class(\"B\", abstract = True, \
         members = [method(\"b\", type_var(\"T\"), abstract = True)])]",
    );
    let cls = class("C", vec![annotation("p.Gen")], Vec::new());
    let out = ext.members(&cls).unwrap();
    let [
        Member::Method(m),
        Member::NestedClass(e),
        Member::NestedClass(b),
    ] = &out.members[..]
    else {
        panic!("{:?}", out.members);
    };
    assert!(m.is_final && !m.is_abstract);
    assert_eq!(m.annotations.len(), 2);
    assert_eq!(m.annotations[0].name, "Gen");
    assert_eq!(
        m.annotations[1].values,
        [("forRemoval".into(), AnnotationValue::Bool(true))]
    );
    assert_eq!(e.kind, NestedKind::Enum);
    assert_eq!(names(&e.members), ["constant x"]);
    assert!(b.is_abstract);
}

#[test]
fn a_plugin_registers_helpers() {
    let source = "PLUGIN = plugin(annotations = [], members = lambda cls: [], \
                  helpers = [\"p.Helper\"])\n";
    let ext = Extension::from_files(MANIFEST, source).unwrap();
    assert_eq!(ext.helpers(), ["p.Helper"]);
    let bad = "PLUGIN = plugin(annotations = [], members = lambda cls: [], \
               helpers = [\"not a name\"])\n";
    assert!(matches!(
        Extension::from_files(MANIFEST, bad),
        Err(LoadError::NoPlugin(_))
    ));
}

#[test]
fn a_plugin_registers_sneaky_throws_annotations() {
    let source = "PLUGIN = plugin(annotations = [], members = lambda cls: [], \
                  sneaky_throws_annotations = [\"p.Sneaky\"])\n";
    let ext = Extension::from_files(MANIFEST, source).unwrap();
    assert_eq!(ext.sneaky_throws_annotations(), ["p.Sneaky"]);
    let unset = "PLUGIN = plugin(annotations = [], members = lambda cls: [])\n";
    let ext = Extension::from_files(MANIFEST, unset).unwrap();
    assert!(ext.sneaky_throws_annotations().is_empty());
    let bad = "PLUGIN = plugin(annotations = [], members = lambda cls: [], \
               sneaky_throws_annotations = [\"not a name\"])\n";
    assert!(matches!(
        Extension::from_files(MANIFEST, bad),
        Err(LoadError::NoPlugin(_))
    ));
}

#[test]
fn a_class_without_a_trigger_is_no_candidate() {
    let ext = plugin("    return []");
    assert!(!ext.applies_to(&class("C", vec![annotation("q.Other")], Vec::new())));
}

#[test]
fn an_error_fails_the_plugin() {
    let ext = plugin("    fail(\"boom\")");
    let cls = class("C", vec![annotation("p.Gen")], Vec::new());
    assert!(matches!(ext.members(&cls), Err(PluginFailure::Error(m)) if m.contains("boom")));
}

#[test]
fn a_plugin_stops_at_its_tick_budget_the_same_way_each_run() {
    let ext = plugin("    n = 0\n    for i in range(1000000):\n        n += i\n    return []");
    let cls = class("C", vec![annotation("p.Gen")], Vec::new());
    let budget = Budget {
        ticks: 1_000,
        heap_bytes: usize::MAX,
    };
    let first = ext.members_within(&cls, budget, || false);
    assert_eq!(first, Err(PluginFailure::StepBudget(1_000).into()));
    assert_eq!(ext.members_within(&cls, budget, || false), first);
}

#[test]
fn a_plugin_stops_at_its_heap_budget() {
    let ext = plugin(
        "    xs = []\n    for i in range(1000000):\n        xs.append(\"x\" * 100)\n    return []",
    );
    let cls = class("C", vec![annotation("p.Gen")], Vec::new());
    let budget = Budget {
        ticks: u64::MAX,
        heap_bytes: 64 * 1024,
    };
    assert_eq!(
        ext.members_within(&cls, budget, || false),
        Err(PluginFailure::HeapBudget(64 * 1024).into())
    );
}

#[test]
fn an_invalid_member_fails_the_plugin() {
    let cls = class("C", vec![annotation("p.Gen")], Vec::new());
    for body in [
        "    return [method(\"not an identifier\", primitive_type(\"void\"))]",
        "    return [method(\"m\", primitive_type(\"strange\"))]",
        "    return [method(\"m\", primitive_type(\"void\"), access = \"friends\")]",
        "    return [1]",
        "    return \"members\"",
    ] {
        let result = plugin(body).members(&cls);
        assert!(
            matches!(result, Err(PluginFailure::Invalid(_))),
            "{body}: {result:?}"
        );
    }
}

#[test]
fn a_static_final_field_carries_its_constant() {
    let ext = plugin(
        "    return [\
         field(\"NAME\", class_type(\"java.lang.String\"), static = True, final = True, constant = \"name\"), \
         field(\"ON\", primitive_type(\"boolean\"), static = True, final = True, constant = True), \
         field(\"SMALL\", primitive_type(\"byte\"), static = True, final = True, constant = -128), \
         field(\"RATE\", primitive_type(\"double\"), static = True, final = True, constant = 2), \
         field(\"PLAIN\", class_type(\"String\"), static = True, final = True)]",
    );
    let cls = class("C", vec![annotation("p.Gen")], Vec::new());
    let constants: Vec<_> = ext
        .members(&cls)
        .unwrap()
        .members
        .into_iter()
        .map(|m| match m {
            Member::Field(f) => (f.name, f.constant),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        constants,
        [
            ("NAME".into(), Some(FieldConstant::String("name".into()))),
            ("ON".into(), Some(FieldConstant::Boolean(true))),
            ("SMALL".into(), Some(FieldConstant::Byte(-128))),
            ("RATE".into(), Some(FieldConstant::Double(2.0))),
            ("PLAIN".into(), None),
        ]
    );
}

#[test]
fn a_constant_the_field_cannot_hold_fails_the_plugin_naming_the_field() {
    let cls = class("C", vec![annotation("p.Gen")], Vec::new());
    for args in [
        "class_type(\"String\"), static = True, constant = \"n\"",
        "class_type(\"String\"), final = True, constant = \"n\"",
        "primitive_type(\"int\"), static = True, final = True, constant = \"n\"",
        "class_type(\"String\"), static = True, final = True, constant = 1",
        "primitive_type(\"byte\"), static = True, final = True, constant = 128",
        "primitive_type(\"int\"), static = True, final = True, constant = True",
        "primitive_type(\"int\"), static = True, final = True, constant = 1.5",
        "primitive_type(\"float\"), static = True, final = True, constant = 1e300",
        "class_type(\"java.util.List\"), static = True, final = True, constant = \"n\"",
        // A simple `String` may name a class that shadows `java.lang.String`.
        "class_type(\"String\"), static = True, final = True, constant = \"n\"",
    ] {
        let body = format!("    return [field(\"N\", {args})]");
        let result = plugin(&body).members(&cls);
        assert!(
            matches!(&result, Err(PluginFailure::Invalid(m)) if m.contains("field `N`")),
            "{args}: {result:?}"
        );
    }
}

#[test]
fn a_file_without_a_plugin_fails_to_load() {
    assert!(matches!(
        Extension::from_files(MANIFEST, "X = 1\n"),
        Err(LoadError::NoPlugin(_))
    ));
    assert!(matches!(
        Extension::from_files(MANIFEST, "def broken(:\n"),
        Err(LoadError::Starlark(_))
    ));
}

#[test]
fn lombok_gives_a_value_builder_class_its_members() {
    let lombok = bundled_named("lombok").unwrap();
    let mut cls = class(
        "Entry",
        vec![annotation("lombok.Value"), annotation("lombok.Builder")],
        vec![
            field("name", string_type(), &[]),
            field("major", Type::Primitive("int".into()), &[]),
            field("active", Type::Primitive("boolean".into()), &[]),
        ],
    );
    cls.modifiers = vec!["static".into()];
    let members = lombok.members(&cls).unwrap().members;
    assert_eq!(
        names(&members),
        [
            "method getName/0",
            "method getMajor/0",
            "method isActive/0",
            "constructor/3",
            "method equals/1",
            "method hashCode/0",
            "method toString/0",
            "class EntryBuilder",
            "method builder/0",
        ]
    );
    let Some(Member::NestedClass(builder)) =
        members.iter().find(|m| matches!(m, Member::NestedClass(_)))
    else {
        panic!("no builder class");
    };
    assert_eq!(
        names(&builder.members),
        [
            "constructor/0",
            "method name/1",
            "method major/1",
            "method active/1",
            "method build/0",
            "method toString/0",
        ]
    );
    let Some(Member::Constructor(all_args)) =
        members.iter().find(|m| matches!(m, Member::Constructor(_)))
    else {
        panic!("no constructor");
    };
    assert_eq!(all_args.access, Access::Package);
}

#[test]
fn lombok_field_name_constants_hold_the_field_names() {
    let lombok = bundled_named("lombok").unwrap();
    let mut cls = class(
        "Names",
        vec![annotation("lombok.experimental.FieldNameConstants")],
        vec![
            field("someField", string_type(), &[]),
            field("fooBar", string_type(), &[]),
            field("foo_bar", string_type(), &[]),
        ],
    );
    let constants = |cls: &ClassDecl| {
        let members = lombok.members(cls).unwrap().members;
        let [Member::NestedClass(fields)] = &members[..] else {
            panic!("{members:?}");
        };
        fields
            .members
            .iter()
            .map(|m| match m {
                Member::Field(f) => (f.name.to_string(), f.constant.clone()),
                other => panic!("{other:?}"),
            })
            .collect::<Vec<_>>()
    };
    let name = |n: &str| Some(FieldConstant::String(n.into()));
    assert_eq!(
        constants(&cls),
        [
            ("someField".into(), name("someField")),
            ("fooBar".into(), name("fooBar")),
            ("foo_bar".into(), name("foo_bar")),
        ]
    );
    // In upper case a constant still holds the field's own name, and two
    // fields with one upper-case name give it once, for the first.
    cls.config.push(ConfigFile {
        dir: "".into(),
        text: "lombok.fieldNameConstants.uppercase = true".into(),
        imports: Vec::new(),
    });
    assert_eq!(
        constants(&cls),
        [
            ("SOME_FIELD".into(), name("someField")),
            ("FOO_BAR".into(), name("fooBar")),
        ]
    );
}

#[test]
fn lombok_skips_a_method_the_class_declares_and_keeps_final_fields_unset() {
    let lombok = bundled_named("lombok").unwrap();
    let mut cls = class(
        "Dup",
        vec![annotation("lombok.Getter"), annotation("lombok.Setter")],
        vec![
            field("a", Type::Primitive("int".into()), &[]),
            field("b", Type::Primitive("int".into()), &["final"]),
            field("c", Type::Primitive("int".into()), &["static"]),
        ],
    );
    cls.methods.push(MethodDecl {
        slot: 3,
        annotations: Vec::new(),
        type_params: Vec::new(),
        throws: Vec::new(),
        name: "geta".into(),
        params: Vec::new(),
        returns: Type::Primitive("int".into()),
        access: Access::Public,
        modifiers: Vec::new(),
    });
    let members = lombok.members(&cls).unwrap().members;
    assert_eq!(names(&members), ["method setA/1", "method getB/0"]);
}

#[test]
fn lombok_required_args_take_final_and_non_null_fields_without_initializer() {
    let lombok = bundled_named("lombok").unwrap();
    let mut initialized = field("a", Type::Primitive("int".into()), &["final"]);
    initialized.has_initializer = true;
    let mut non_null = field("c", string_type(), &[]);
    non_null.annotations.push(annotation("lombok.NonNull"));
    let cls = class(
        "C",
        vec![annotation("lombok.RequiredArgsConstructor")],
        vec![
            initialized,
            field("b", string_type(), &[]),
            non_null,
            field("d", string_type(), &["final"]),
        ],
    );
    let members = lombok.members(&cls).unwrap().members;
    let Some(Member::Constructor(ctor)) = members.first() else {
        panic!("no constructor: {members:?}");
    };
    let params: Vec<&str> = ctor.params.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(params, ["c", "d"]);
}

#[test]
fn a_plugin_returns_facts_beside_members() {
    let ext = plugin(
        "    return [modify(final = True), modify(slot = 0, access = \"private\"), \
         sneaky_throws(0), extension_methods([class_type(\"Ext\")]), \
         delegate(\"x\", excludes = [class_type(\"java.util.Collection\")]), \
         report(\"flagged\", cause = \"x\", error = False), \
         report_uses(\"p.val\", \"used\", error = False), \
         modify(slot = 0, type = class_type(\"Ref\")), \
         method(\"m\", primitive_type(\"void\"))]",
    );
    let cls = class(
        "C",
        vec![annotation("p.Gen")],
        vec![field("x", string_type(), &[])],
    );
    let out = ext.members(&cls).unwrap();
    assert_eq!(names(&out.members), ["method m/0"]);
    assert_eq!(
        out.facts,
        [
            Fact::Modify {
                slot: None,
                access: None,
                is_static: None,
                is_final: Some(true),
                ty: None,
                annotations: Vec::new(),
            },
            Fact::Modify {
                slot: Some(0),
                access: Some(Access::Private),
                is_static: None,
                is_final: None,
                ty: None,
                annotations: Vec::new(),
            },
            Fact::SneakyThrows {
                slot: 0,
                types: Vec::new(),
            },
            Fact::ExtensionMethods {
                types: vec![Type::Class {
                    name: "Ext".into(),
                    args: Vec::new(),
                    nullable: Nullness::Unknown,
                }],
                suppress_base_methods: true,
            },
            Fact::Delegate {
                field: "x".into(),
                types: Vec::new(),
                excludes: vec![Type::Class {
                    name: "java.util.Collection".into(),
                    args: Vec::new(),
                    nullable: Nullness::Unknown,
                }],
            },
            Fact::Report {
                message: "flagged".into(),
                cause: Some("x".into()),
                error: false,
                slot: None,
                annotation: None,
            },
            Fact::ReportUses {
                name: "p.val".into(),
                message: "used".into(),
                error: false,
            },
            Fact::Modify {
                slot: Some(0),
                access: None,
                is_static: None,
                is_final: None,
                ty: Some(Type::Class {
                    name: "Ref".into(),
                    args: Vec::new(),
                    nullable: Nullness::Unknown,
                }),
                annotations: Vec::new(),
            },
        ]
    );
}

#[test]
fn an_invalid_fact_fails_the_plugin() {
    let cls = class("C", vec![annotation("p.Gen")], Vec::new());
    for body in [
        "    return [modify(slot = -1)]",
        "    return [modify(access = \"friends\")]",
        "    return [modify(final = \"yes\")]",
        "    return [sneaky_throws(\"m\")]",
        "    return [delegate(\"not a name\")]",
        "    return [extension_methods([class_type(\"a..b\")])]",
        "    return [report(\"x\" * 2000)]",
        "    return [struct(fact = \"unknown\")]",
        "    return [report_uses(\"a b\", \"m\")]",
        "    return [modify(annotations = [annotation(\"a..b\")])]",
        "    return [nested_class(\"N\", kind = \"record\")]",
        "    return [method(\"m\", primitive_type(\"void\"), annotations = [annotation(\"A\", {\"v\": cls})])]",
    ] {
        let result = plugin(body).members(&cls);
        assert!(
            matches!(result, Err(PluginFailure::Invalid(_))),
            "{body}: {result:?}"
        );
    }
}

#[test]
fn a_plugin_registers_local_types_and_refuses_bad_ones() {
    let source = "PLUGIN = plugin(annotations = [], members = lambda cls: [], \
                  local_types = {\"p.val\": \"final\", \"p.var\": \"mutable\"})\n";
    let ext = Extension::from_files(MANIFEST, source).unwrap();
    assert_eq!(
        ext.local_types(),
        [
            ("p.val".into(), LocalKind::Final),
            ("p.var".into(), LocalKind::Mutable)
        ]
    );
    let bad = "PLUGIN = plugin(annotations = [], members = lambda cls: [], \
               local_types = {\"p.val\": \"constant\"})\n";
    assert!(matches!(
        Extension::from_files(MANIFEST, bad),
        Err(LoadError::NoPlugin(_))
    ));
}

#[test]
fn a_class_a_configuration_file_reaches_is_a_candidate() {
    let ext = plugin("    return [report(cls.config[0].text, error = False)]");
    let mut cls = class("C", Vec::new(), Vec::new());
    assert!(!ext.applies_to(&cls));
    cls.config.push(ConfigFile {
        dir: "src".into(),
        text: "a = b".into(),
        imports: Vec::new(),
    });
    assert!(ext.applies_to(&cls));
    let out = ext.members(&cls).unwrap();
    assert!(matches!(&out.facts[..], [Fact::Report { message, .. }] if message == "a = b"));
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
    let exposed = crate::engine::exposed_symbols().expect("the prelude loads");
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
    let out = walk.members(&cls).unwrap();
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

/// REQ-8810: no name that reaches the file system, network, clock, random
/// numbers, environment, or processes is bound in a plugin.
#[test]
fn a_plugin_names_no_ambient_capability() {
    let ambient = [
        "open",
        "os",
        "sys",
        "io",
        "time",
        "datetime",
        "random",
        "getenv",
        "environ",
        "env",
        "exec",
        "eval",
        "subprocess",
        "socket",
        "http",
        "urllib",
        "read_file",
        "write_file",
        "import",
        "__import__",
    ];
    for name in ambient {
        let source = format!(
            "def _members(cls):\n    return [{name}]\n\nPLUGIN = plugin(annotations = [\"p.Gen\"], members = _members)\n"
        );
        assert!(
            matches!(
                Extension::from_files(MANIFEST, &source),
                Err(LoadError::Starlark(_))
            ),
            "`{name}` must be unbound in a plugin"
        );
    }
}

/// REQ-8812: a plugin cannot pull in a second file, so it cannot read one.
#[test]
fn a_plugin_that_loads_another_file_does_not_load() {
    let source = "load(\"other.star\", \"x\")\n\ndef _members(cls):\n    return []\n\nPLUGIN = plugin(annotations = [\"p.Gen\"], members = _members)\n";
    assert!(matches!(
        Extension::from_files(MANIFEST, source),
        Err(LoadError::Starlark(_))
    ));
}

/// REQ-8813: a plugin cannot starve other files by recursing without bound.
#[test]
fn a_plugin_that_recurses_without_bound_fails_instead_of_overflowing() {
    let source = "def _loop(n):\n    return _loop(n + 1)\n\ndef _members(cls):\n    return _loop(0)\n\nPLUGIN = plugin(annotations = [\"p.Gen\"], members = _members)\n";
    let ext = Extension::from_files(MANIFEST, source).expect("the plugin loads");
    let cls = class("C", vec![annotation("p.Gen")], Vec::new());
    assert!(
        matches!(ext.members(&cls), Err(PluginFailure::Error(m)) if m.contains("stack")),
        "the call-stack limit stops the recursion"
    );
}

/// REQ-8811: a plugin's module globals are frozen once it loads, so one
/// call cannot leave state for the next.
#[test]
fn a_plugin_cannot_keep_state_between_calls() {
    let source = "SEEN = []\n\ndef _members(cls):\n    SEEN.append(cls.name)\n    return []\n\nPLUGIN = plugin(annotations = [\"p.Gen\"], members = _members)\n";
    let ext = Extension::from_files(MANIFEST, source).unwrap();
    let cls = class("A", vec![annotation("p.Gen")], Vec::new());
    for _ in 0..2 {
        assert!(
            matches!(ext.members(&cls), Err(PluginFailure::Error(m)) if m.contains("Immutable"))
        );
    }
}

fn within(ext: &Extension, steps: u64, heap: usize) -> Result<PluginOutput, CallError> {
    let cls = class("C", vec![annotation("p.Gen")], Vec::new());
    ext.members_within(
        &cls,
        Budget {
            ticks: steps,
            heap_bytes: heap,
        },
        || false,
    )
}

/// REQ-8813: a comprehension allocates and loops with no statement to meter.
#[test]
fn a_comprehension_stops_at_the_heap_budget() {
    let ext = plugin("    x = [i for i in range(20000000)]\n    return []");
    assert_eq!(
        within(&ext, u64::MAX, 1024 * 1024),
        Err(PluginFailure::HeapBudget(1024 * 1024).into())
    );
}

/// REQ-8813: a loop that allocates nothing and runs no statement still stops.
#[test]
fn a_comprehension_that_allocates_nothing_stops_at_the_step_budget() {
    let ext = plugin(
        "    x = [0 for i in range(2147483647) for j in range(2147483647) if False]\n    return []",
    );
    assert_eq!(
        within(&ext, 100_000, usize::MAX),
        Err(PluginFailure::StepBudget(100_000).into())
    );
}

/// REQ-1402: a comprehension that allocates nothing stops at the tick budget,
/// at the same point on every run. The evaluator asks the cancellation probe
/// at each of its checks, so the count of asks is where it stopped: the check
/// at 51,000 ticks and the one as the call ends, out of the 101 a run of the
/// whole loop makes.
#[test]
fn a_comprehension_loop_stops_identically_on_repeated_runs() {
    let ext = plugin("    x = [0 for i in range(100000) if False]\n    return []");
    let cls = class("C", vec![annotation("p.Gen")], Vec::new());
    let run = |ticks| {
        let checks = std::cell::Cell::new(0);
        let budget = Budget {
            ticks,
            heap_bytes: usize::MAX,
        };
        let result = ext.members_within(&cls, budget, || {
            checks.set(checks.get() + 1);
            false
        });
        (result, checks.get())
    };
    for _ in 0..3 {
        assert_eq!(
            run(50_000),
            (Err(PluginFailure::StepBudget(50_000).into()), 52)
        );
    }
    let (result, checks) = run(200_000);
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(checks, 101);
}

/// A budget of nothing fails the call before the plugin runs, and names the
/// amount that was asked for.
#[test]
fn a_zero_budget_runs_nothing() {
    let ext = plugin("    fail(\"ran\")");
    assert_eq!(
        within(&ext, 0, usize::MAX),
        Err(PluginFailure::StepBudget(0).into())
    );
    assert_eq!(
        within(&ext, u64::MAX, 0),
        Err(PluginFailure::HeapBudget(0).into())
    );
}

/// The texts a failed call shows the user.
#[test]
fn a_budget_failure_names_its_limit() {
    assert_eq!(
        PluginFailure::StepBudget(82_430).to_string(),
        "it ran more than 82430 ticks"
    );
    assert_eq!(
        PluginFailure::HeapBudget(1024).to_string(),
        "its heap grew past 1024 bytes"
    );
}

/// REQ-1398, REQ-8813: loading an entry file runs under the tick and heap
/// limits, and an error of its own is told apart from a passed budget.
#[test]
fn an_entry_file_past_a_budget_does_not_load() {
    let load = |top: &str| {
        let source = format!(
            "def _again(n):\n    return _again(n + 1)\n\n{top}\n\ndef _members(cls):\n    return []\n\nPLUGIN = plugin(annotations = [\"p.Gen\"], members = _members)\n"
        );
        Extension::from_files(MANIFEST, &source)
    };
    for top in [
        "X = [0 for i in range(2147483647) if False]",
        "X = [0] * 4000000",
    ] {
        let result = load(top);
        assert!(
            matches!(result, Err(LoadError::Budget)),
            "{top}: {result:?}"
        );
    }
    for (top, text) in [("X = _again(0)", "stack"), ("X = fail(\"boom\")", "boom")] {
        let result = load(top);
        assert!(
            matches!(&result, Err(LoadError::Starlark(m)) if m.contains(text)),
            "{top}: {result:?}"
        );
    }
}

/// REQ-1398: one statement that allocates past the heap budget, with no tick
/// inside it, fails the call.
#[test]
fn a_single_statement_past_the_heap_budget_fails() {
    let ext = plugin("    x = [0] * 4000000\n    return []");
    let cls = class("C", vec![annotation("p.Gen")], Vec::new());
    assert_eq!(
        ext.members(&cls),
        Err(PluginFailure::HeapBudget(Budget::default().heap_bytes))
    );
}

/// A cancelled call is not a failure of the plugin, whether the evaluator
/// sees the cancellation inside a loop or as the call ends.
#[test]
fn a_cancelled_call_is_not_a_plugin_failure() {
    let cls = class("C", vec![annotation("p.Gen")], Vec::new());
    for body in [
        "    x = [0 for i in range(2147483647) if False]\n    return []",
        "    return []",
    ] {
        let ext = plugin(body);
        assert_eq!(
            ext.members_within(&cls, Budget::default(), || true),
            Err(CallError::Cancelled),
            "{body}"
        );
    }
}

/// REQ-8813: a plugin that returns more than the output cap is refused.
#[test]
fn a_result_past_the_output_cap_fails_the_plugin() {
    let ext = plugin("    m = field(\"f\", type = \"int\")\n    return [m for i in range(10001)]");
    assert!(
        matches!(within(&ext, u64::MAX, usize::MAX), Err(CallError::Failed(PluginFailure::Invalid(m))) if m.contains("more than"))
    );
}

/// REQ-8813: a heap that grew past the budget before the last check is
/// measured when the call ends.
#[test]
fn a_large_return_value_is_measured_when_the_call_ends() {
    let ext = plugin("    return [report(\"x\" * 100000) for i in range(100)]");
    assert!(matches!(
        within(&ext, u64::MAX, 1024 * 1024),
        Err(CallError::Failed(PluginFailure::HeapBudget(_)))
    ));
}

/// REQ-8813: an entry file of more than `MAX_SOURCE_BYTES` is refused.
#[test]
fn an_entry_file_past_the_size_limit_is_refused() {
    let source = format!("#{}\n", "x".repeat(crate::manifest::MAX_SOURCE_BYTES));
    assert!(matches!(
        Extension::from_files(MANIFEST, &source),
        Err(LoadError::TooLarge)
    ));
}

/// REQ-8813: a deep expression would overflow the native stack in the
/// parser, so the entry file is refused before it is parsed.
#[test]
fn an_entry_file_with_a_deep_expression_is_refused_before_parsing() {
    let plugin_with = |expression: &str| {
        format!(
            "def _members(cls):\n    return {expression}\n\nPLUGIN = plugin(annotations = [\"p.Gen\"], members = _members)\n"
        )
    };
    let nested = plugin_with(&format!("{}{}", "[".repeat(500_000), "]".repeat(500_000)));
    let chain = plugin_with(&format!("[{}]", vec!["1"; 200_000].join(" + ")));
    let wrapped = plugin_with(&format!(
        "[{}1{}]",
        "(".repeat(50),
        " + 1)".repeat(50) + &" + 1".repeat(1000)
    ));
    for source in [nested, chain, wrapped] {
        assert!(matches!(
            Extension::from_files(MANIFEST, &source),
            Err(LoadError::TooDeep)
        ));
    }
    // Brackets in strings and comments don't count, and a long list of
    // short items is not deep.
    let items = vec!["1"; 5000].join(", ");
    let source = plugin_with(&format!("[{items}] + [\"{}\"]", "[".repeat(500)));
    let source = format!("# {}\n{source}", "(".repeat(500));
    assert!(Extension::from_files(MANIFEST, &source).is_ok());
}

const REVIEWED_SYMBOLS: &[&str] = &[
    "False",
    "None",
    "True",
    "abs",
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
    "range",
    "report",
    "report_uses",
    "repr",
    "reversed",
    "sneaky_throws",
    "sorted",
    "str",
    "struct",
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
    let exposed = crate::engine::exposed_symbols().expect("the prelude loads");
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
