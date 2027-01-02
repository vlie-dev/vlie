// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;

use vlie_extension_abi::*;
use vlie_extension_starlark::{
    Budget, Extension, ExtensionOrigin, ExtensionSource, LoadError, Manifest, ManifestError,
    PluginFailure, Stability, StarlarkHost,
};

use super::support::{
    MANIFEST, annotation, class, field, host_with_sources, load_plugin, plugin, string_type,
};

trait DefaultBudgetMembers {
    fn members(&self, class: &ClassDecl) -> Result<PluginOutput, PluginFailure>;
}

impl DefaultBudgetMembers for Extension {
    fn members(&self, class: &ClassDecl) -> Result<PluginOutput, PluginFailure> {
        match self.members_within(class, Budget::default(), || false) {
            Ok(output) => Ok(output),
            Err(CallError::Failed(failure)) => Err(failure),
            Err(CallError::Cancelled) => panic!("nothing cancels this call"),
        }
    }
}

fn names(members: &[Member]) -> Vec<String> {
    members
        .iter()
        .map(|m| match m {
            Member::Property(p) => format!("property {}", p.name),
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
    let sources = StarlarkHost::bundled_sources();
    let host = host_with_sources(&sources);
    let [lombok] = host.extensions() else {
        panic!("expected one bundled plugin");
    };
    assert_eq!(lombok.id, "lombok");
    assert_eq!(
        lombok.processor.as_deref(),
        Some("lombok.launch.AnnotationProcessorHider$AnnotationProcessor")
    );
    assert_eq!(
        Manifest::parse(&sources[0].manifest)
            .unwrap()
            .version
            .to_string(),
        "1.5.0"
    );
    assert_eq!(lombok.config_files, ["lombok.config"]);
    assert_eq!(lombok.config_import.as_deref(), Some("import"));
    assert_eq!(lombok.helpers, ["lombok.experimental.Helper"]);
    assert_eq!(lombok.sneaky_throws_annotations, ["lombok.SneakyThrows"]);
}

/// A duplicate id cannot replace the first descriptor or its evaluator.
#[test]
fn a_host_refuses_a_second_source_with_the_same_id() {
    let source = ExtensionSource {
        origin: ExtensionOrigin::Bundled,
        manifest: MANIFEST.into(),
        entry: "PLUGIN = plugin(annotations = [\"p.Gen\"], members = lambda cls: [])".into(),
    };
    let mut host = host_with_sources(std::slice::from_ref(&source));
    let first = host.extensions().to_vec();
    let duplicate = ExtensionSource {
        entry: "def members(cls):\n    fail(\"duplicate\")\nPLUGIN = plugin(annotations = [\"p.Gen\"], members = members)".into(),
        ..source
    };
    assert!(
        matches!(host.load_source(&duplicate), Err(LoadError::DuplicateId(id)) if id == "test")
    );
    assert_eq!(host.extensions(), first);
    let cls = class("C", vec![annotation("p.Gen")], Vec::new());
    assert_eq!(
        host.evaluate("test", &cls, &|| false),
        Ok(PluginOutput::default())
    );
}

/// The host conveys runtime failures and unknown ids as ABI variants.
#[test]
fn a_host_returns_typed_failures() {
    let source = ExtensionSource {
        origin: ExtensionOrigin::Bundled,
        manifest: MANIFEST.into(),
        entry: "def members(cls):\n    fail(\"boom\")\nPLUGIN = plugin(annotations = [\"p.Gen\"], members = members)".into(),
    };
    let host = host_with_sources(&[source]);
    let cls = class("C", vec![annotation("p.Gen")], Vec::new());
    assert!(
        matches!(host.evaluate("test", &cls, &|| false), Err(CallError::Failed(PluginFailure::Error(message))) if message.contains("boom"))
    );
    assert_eq!(
        host.evaluate("missing", &cls, &|| false),
        Err(PluginFailure::NotLoaded("missing".into()).into())
    );
    assert_eq!(
        NoExtensions.evaluate("missing", &cls, &|| false),
        Err(PluginFailure::NotLoaded("missing".into()).into())
    );
}

#[test]
fn a_manifest_for_another_api_is_refused_before_its_code_runs() {
    let manifest = MANIFEST.replace(">=1.0, <2.0", ">=3.0");
    let mut host = StarlarkHost::default();
    let result = host.load_source(&ExtensionSource {
        origin: ExtensionOrigin::Bundled,
        manifest: manifest.into(),
        entry: "fail(\"never runs\")".into(),
    });
    assert!(host.extensions().is_empty());
    assert!(matches!(
        result,
        Err(LoadError::Manifest(ManifestError::Api { .. }))
    ));
}

const SCRIPT_MANIFEST: &str = r#"
[extension]
id = "callers"
version = "0.1.0"
api = ">=2.0, <3.0"
script_api = "0.1"
kinds = ["script"]

[script]
entry = "callers.star"
name = "callers"
description = "Lists callers."

[script.args.limit]
type = "int"
default = 5
description = "How many to list."
"#;

/// REQ-0796: a script and a plugin share one manifest format, and each kind
/// brings its own table.
#[test]
fn a_kind_and_its_table_come_together() {
    let script = Manifest::parse(SCRIPT_MANIFEST).unwrap();
    assert!(script.plugin.is_none());
    assert_eq!(script.script_stability(), Stability::Experimental);
    let declared = script.script.unwrap();
    assert_eq!(declared.name, "callers");
    assert_eq!(declared.args.args().len(), 1);
    assert!(matches!(
        load_plugin(SCRIPT_MANIFEST, "PLUGIN = 1"),
        Err(LoadError::NotPlugin)
    ));

    let tables = &SCRIPT_MANIFEST[SCRIPT_MANIFEST.find("[script]").unwrap()..];
    let both = MANIFEST.replace("[\"plugin\"]", "[\"plugin\", \"script\"]") + tables;
    assert!(matches!(
        Manifest::parse(&both),
        Err(ManifestError::Api { needs }) if needs == ">=1.0, <2.0"
    ));
    let both = Manifest::parse(&both.replace(">=1.0, <2.0", ">=1.5, <3.0")).unwrap();
    assert!(both.plugin.is_some() && both.script.is_some());
    assert_eq!(both.script_stability(), Stability::Stable);

    assert!(matches!(
        Manifest::parse(&(MANIFEST.to_owned() + tables)),
        Err(ManifestError::StrayKey { key: "script", .. })
    ));
    for (kinds, table) in [
        ("[\"script\", \"plugin\"]", "plugin"),
        ("[\"plugin\"]", "plugin"),
    ] {
        let manifest = SCRIPT_MANIFEST.replace("[\"script\"]", kinds);
        assert!(
            matches!(
                Manifest::parse(&manifest),
                Err(ManifestError::MissingTable { table: found, .. }) if found == table
            ),
            "kinds: {kinds}"
        );
    }
}

#[test]
fn an_invalid_script_manifest_is_refused() {
    for (from, to) in [
        ("entry = \"callers.star\"", "entry = \"../callers.star\""),
        ("name = \"callers\"", "name = \"All Callers\""),
        (
            "description = \"Lists callers.\"",
            "description = \"a\\nb\"",
        ),
        ("script_api = \"0.1\"", "script_api = \">=0.2\""),
        ("script_api = \"0.1\"", "script_api = \"one\""),
        ("type = \"int\"", "type = \"float\""),
        ("default = 5", "default = \"5\""),
        ("default = 5", "default = 5\nrequired = true"),
        ("[script.args.limit]", "[script.args.\"a b\"]"),
        ("[\"script\"]", "[\"script\", \"transform\"]"),
    ] {
        let manifest = SCRIPT_MANIFEST.replace(from, to);
        assert_ne!(manifest, SCRIPT_MANIFEST, "`{from}` isn't in the manifest");
        assert!(Manifest::parse(&manifest).is_err(), "accepted {to}");
    }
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
    assert!(cls.is_extension_candidate(ext.annotations()));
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
    let ext = load_plugin(MANIFEST, source).unwrap();
    assert_eq!(ext.helpers(), ["p.Helper"]);
    let bad = "PLUGIN = plugin(annotations = [], members = lambda cls: [], \
               helpers = [\"not a name\"])\n";
    assert!(matches!(
        load_plugin(MANIFEST, bad),
        Err(LoadError::NoPlugin(_))
    ));
}

#[test]
fn a_plugin_registers_sneaky_throws_annotations() {
    let source = "PLUGIN = plugin(annotations = [], members = lambda cls: [], \
                  sneaky_throws_annotations = [\"p.Sneaky\"])\n";
    let ext = load_plugin(MANIFEST, source).unwrap();
    assert_eq!(ext.sneaky_throws_annotations(), ["p.Sneaky"]);
    let unset = "PLUGIN = plugin(annotations = [], members = lambda cls: [])\n";
    let ext = load_plugin(MANIFEST, unset).unwrap();
    assert!(ext.sneaky_throws_annotations().is_empty());
    let bad = "PLUGIN = plugin(annotations = [], members = lambda cls: [], \
               sneaky_throws_annotations = [\"not a name\"])\n";
    assert!(matches!(
        load_plugin(MANIFEST, bad),
        Err(LoadError::NoPlugin(_))
    ));
}

#[test]
fn a_class_without_a_trigger_is_no_candidate() {
    let ext = plugin("    return []");
    assert!(
        !class("C", vec![annotation("q.Other")], Vec::new())
            .is_extension_candidate(ext.annotations())
    );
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
        load_plugin(MANIFEST, "X = 1\n"),
        Err(LoadError::NoPlugin(_))
    ));
    assert!(matches!(
        load_plugin(MANIFEST, "def broken(:\n"),
        Err(LoadError::Starlark(_))
    ));
}

#[test]
fn lombok_gives_a_value_builder_class_its_members() {
    let host = host_with_sources(&StarlarkHost::bundled_sources());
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
    let members = host.evaluate("lombok", &cls, &|| false).unwrap().members;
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
    let host = host_with_sources(&StarlarkHost::bundled_sources());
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
        let members = host.evaluate("lombok", cls, &|| false).unwrap().members;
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
    let host = host_with_sources(&StarlarkHost::bundled_sources());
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
        modality: vlie_extension_abi::Modality::Open,
        receiver: None,
        slot: 3,
        annotations: Vec::new(),
        type_params: Vec::new(),
        throws: Vec::new(),
        name: "geta".into(),
        params: Vec::new(),
        returns: Some(Type::Primitive("int".into())),
        access: Access::Public,
        modifiers: Vec::new(),
    });
    let members = host.evaluate("lombok", &cls, &|| false).unwrap().members;
    assert_eq!(names(&members), ["method setA/1", "method getB/0"]);
}

#[test]
fn lombok_required_args_take_final_and_non_null_fields_without_initializer() {
    let host = host_with_sources(&StarlarkHost::bundled_sources());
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
    let members = host.evaluate("lombok", &cls, &|| false).unwrap().members;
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
                modality: None,
                slot: None,
                access: None,
                is_static: None,
                is_final: Some(true),
                ty: None,
                annotations: Vec::new(),
            },
            Fact::Modify {
                modality: None,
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
                modality: None,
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
    let ext = load_plugin(MANIFEST, source).unwrap();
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
        load_plugin(MANIFEST, bad),
        Err(LoadError::NoPlugin(_))
    ));
}

#[test]
fn a_class_a_configuration_file_reaches_is_a_candidate() {
    let ext = plugin("    return [report(cls.config[0].text, error = False)]");
    let mut cls = class("C", Vec::new(), Vec::new());
    assert!(!cls.is_extension_candidate(ext.annotations()));
    cls.config.push(ConfigFile {
        dir: "src".into(),
        text: "a = b".into(),
        imports: Vec::new(),
    });
    assert!(cls.is_extension_candidate(ext.annotations()));
    let out = ext.members(&cls).unwrap();
    assert!(matches!(&out.facts[..], [Fact::Report { message, .. }] if message == "a = b"));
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
            matches!(load_plugin(MANIFEST, &source), Err(LoadError::Starlark(_))),
            "`{name}` must be unbound in a plugin"
        );
    }
}

/// REQ-8812: a plugin cannot pull in a second file, so it cannot read one.
#[test]
fn a_plugin_that_loads_another_file_does_not_load() {
    let source = "load(\"other.star\", \"x\")\n\ndef _members(cls):\n    return []\n\nPLUGIN = plugin(annotations = [\"p.Gen\"], members = _members)\n";
    assert!(matches!(
        load_plugin(MANIFEST, source),
        Err(LoadError::Starlark(_))
    ));
}

/// REQ-8813: a plugin cannot starve other files by recursing without bound.
#[test]
fn a_plugin_that_recurses_without_bound_fails_instead_of_overflowing() {
    let source = "def _loop(n):\n    return _loop(n + 1)\n\ndef _members(cls):\n    return _loop(0)\n\nPLUGIN = plugin(annotations = [\"p.Gen\"], members = _members)\n";
    let ext = load_plugin(MANIFEST, source).expect("the plugin loads");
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
    let ext = load_plugin(MANIFEST, source).unwrap();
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
/// at the same point on every run. The host checks the cancellation probe
/// before starting and the evaluator asks it at each of its checks, so the
/// count of asks is where it stopped: the entry check, the 51 checks through
/// 51,000 ticks, and the one as the call ends, out of the 102 a run of the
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
            (Err(PluginFailure::StepBudget(50_000).into()), 53)
        );
    }
    let (result, checks) = run(200_000);
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(checks, 102);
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

/// REQ-1398, REQ-8813: loading an entry file runs under the tick and heap
/// limits, and an error of its own is told apart from a passed budget.
#[test]
fn an_entry_file_past_a_budget_does_not_load() {
    let load = |top: &str| {
        let source = format!(
            "def _again(n):\n    return _again(n + 1)\n\n{top}\n\ndef _members(cls):\n    return []\n\nPLUGIN = plugin(annotations = [\"p.Gen\"], members = _members)\n"
        );
        load_plugin(MANIFEST, &source)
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
        // Let the pre-start probe pass and cancel at the evaluator's first
        // own probe, inside the comprehension or at the end of the call.
        let probes = std::cell::Cell::new(0);
        assert_eq!(
            ext.members_within(&cls, Budget::default(), || {
                probes.set(probes.get() + 1);
                probes.get() > 1
            }),
            Err(CallError::Cancelled),
            "{body}"
        );
        assert!(probes.get() > 1);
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
    let source = format!(
        "#{}\n",
        "x".repeat(vlie_extension_starlark::manifest::MAX_SOURCE_BYTES)
    );
    assert!(matches!(
        load_plugin(MANIFEST, &source),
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
            load_plugin(MANIFEST, &source),
            Err(LoadError::TooDeep)
        ));
    }
    // Brackets in strings and comments don't count, and a long list of
    // short items is not deep.
    let items = vec!["1"; 5000].join(", ");
    let source = plugin_with(&format!("[{items}] + [\"{}\"]", "[".repeat(500)));
    let source = format!("# {}\n{source}", "(".repeat(500));
    assert!(load_plugin(MANIFEST, &source).is_ok());
}

/// Runs `work` on the smallest stack a thread that loads extensions has,
/// which is `vlie_runtime::depth::MIN_STACK_MIB`.
fn on_the_smallest_analysis_stack(work: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(work)
        .unwrap()
        .join()
        .unwrap();
}

/// REQ-8813: a chain of lambdas, of `elif` branches or of continued lines
/// nests as deep as brackets do, so it is refused before it is parsed.
#[test]
fn nesting_without_brackets_is_refused_before_parsing() {
    let sources = [
        format!("X = {}0\n", "lambda: ".repeat(100_000)),
        format!("X = {}0\n", "lambda a, b = 1: ".repeat(50_000)),
        format!("X = {}1\n", "1 + \\\n".repeat(150_000)),
        format!("X = {}1\r\n", "1 + \\\r\n".repeat(120_000)),
        format!(
            "def f():\n if 1:\n  pass\n{}",
            " elif 1:\n  pass\n".repeat(60_000)
        ),
    ];
    for source in sources {
        assert!(
            matches!(
                vlie_extension_starlark::sandbox::parse("deep.star", &source),
                Err(LoadError::TooDeep)
            ),
            "{}",
            &source[..40]
        );
    }
}

/// REQ-8813: the parser reads the expressions of an f-string before it finds
/// that the dialect has none, so an f-string is refused before it is parsed.
#[test]
fn an_f_string_is_refused_before_parsing() {
    for (prefix, quote) in [("f", "\""), ("fr", "'"), ("f", "\"\"\"")] {
        let source = format!("Y = 1\nX = {prefix}{quote}{{{}", "[".repeat(500_000));
        let Err(LoadError::Starlark(message)) =
            vlie_extension_starlark::sandbox::parse("f.star", &source)
        else {
            panic!("{prefix}{quote} was read");
        };
        assert!(message.contains("f.star:2"), "{message}");
        assert!(message.contains("f-string"), "{message}");
    }
    // An `f` that ends a longer name or precedes no quote starts none.
    let source = "def f(x):\n    return \"a\" if \"f\" else x\nX = f (\"f\")\n";
    assert!(vlie_extension_starlark::sandbox::parse("name.star", source).is_ok());
}

/// REQ-8813: a string that continues past a Windows line end closes where the
/// parser closes it, so it hides nothing of what follows.
#[test]
fn a_continued_string_hides_no_nesting() {
    for quote in ["\"", "'", "\"\"\""] {
        let source = format!("X = {quote}\\\r\n{quote} + {}", "[".repeat(500_000));
        assert!(
            matches!(
                vlie_extension_starlark::sandbox::parse("hidden.star", &source),
                Err(LoadError::TooDeep)
            ),
            "{quote}"
        );
    }
}

/// REQ-8813: a source nested just under the limit loads without running out
/// of stack, whichever construct nests it.
#[test]
fn a_source_at_the_nesting_limit_loads() {
    // SPC-0330: the sandbox rejects more than 500 nested tokens.
    let depth = 500 - 10;
    let blocks: String = (1..depth)
        .map(|level| format!("{}if 1:\n", " ".repeat(level)))
        .collect();
    let sources = [
        format!("X = {}0\n", "lambda: ".repeat(depth / 2)),
        format!("X = {}{}\n", "[".repeat(depth), "]".repeat(depth)),
        format!("X = {}1\n", "-".repeat(depth)),
        format!("X = {}1\n", "1 + \\\n".repeat(depth / 2)),
        format!(
            "def f():\n if 1:\n  pass\n{}X = f()\n",
            " elif 1:\n  pass\n".repeat(depth)
        ),
        format!("def f():\n{blocks}{}pass\nX = f()\n", " ".repeat(depth)),
    ];
    on_the_smallest_analysis_stack(move || {
        for source in sources {
            let loaded = vlie_extension_starlark::RuleModule::load("limit.star", &source);
            assert!(loaded.is_ok(), "{:?}: {}", loaded.err(), &source[..20]);
        }
    });
}

/// A long file of shallow statements isn't deep, whatever they hold.
#[test]
fn a_long_file_of_shallow_statements_is_not_deep() {
    let functions: String = (0..1000)
        .map(|n| {
            format!(
                "def f{n}(x, key = lambda a, b: a):\n    # elif\n    if x == {n}:\n        \
                 return {{\"a\": lambda x: x, \"b\": lambda: [x, lambda y: y]}}\n\n    \
                 elif x:\n        return x[1:2]\n    else:\n        return 1 + \\\n            2\n"
            )
        })
        .collect();
    let items = vec!["lambda x: x"; 2000].join(", ");
    let source = format!("{functions}X = [{items}]\n");
    assert!(vlie_extension_starlark::sandbox::parse("long.star", &source).is_ok());
}

#[test]
fn kotlin_api_round_trip() {
    let source = r#"
def members(cls):
    p = cls.properties[0]
    t = p.type
    if p.name != "original" or not p.has_initializer or p.modality != "final":
        fail("property view")
    if p.access != "internal" or p.modifiers != ["lateinit"] or not p.mutable:
        fail("property modifiers and visibility")
    if p.annotations[0].qualified_name != "p.Gen" or p.annotations[0].values["value"] != "property":
        fail("property annotation view")
    if cls.methods[0].modality != "abstract" or cls.methods[0].receiver != p.receiver or cls.methods[0].returns != None:
        fail("method view")
    return [
        property("copy", t, access = cls.access, modality = cls.modality,
                 modifiers = cls.modifiers, mutable = p.mutable,
                 receiver = p.receiver, annotations = [annotation("Marker")]),
        add_supertype(class_type("Parent")),
        synthesize_companion([property("value", t)]),
        synthesize_object("Singleton", [property("nested", t)]),
        synthesize_top_level(property("top", t)),
        modify(slot = cls.properties[0].slot, modality = "open", access = "internal", annotations = [annotation("Marker")]),
    ]
PLUGIN = plugin(annotations = ["p.Gen"], members = members)
"#;
    let manifest = MANIFEST.replace(">=1.0, <2.0", ">=2.0, <3.0");
    let ext = load_plugin(&manifest, source).unwrap();
    let mut cls = class("C", vec![], vec![]);
    assert!(!cls.is_extension_candidate(ext.annotations()));
    cls.kind = ClassKind::ValueClass;
    cls.access = Access::Internal;
    cls.modality = Modality::Sealed;
    cls.modifiers = [
        "data", "inline", "value", "inner", "lateinit", "const", "operator", "infix", "suspend",
        "expect", "actual",
    ]
    .map(SmolStr::new)
    .to_vec();
    let ty = Type::Function {
        receiver: Some(Box::new(string_type())),
        params: vec![string_type()],
        ret: Box::new(string_type()),
        suspend: true,
        kind: FunctionKind::Reflective,
        nullable: Nullness::Nullable,
    };
    cls.properties.push(PropertyDecl {
        slot: 7,
        name: "original".into(),
        ty: Some(ty.clone()),
        receiver: Some(string_type()),
        access: Access::Internal,
        modality: Modality::Final,
        modifiers: vec!["lateinit".into()],
        annotations: vec![AnnotationDecl {
            name: "Gen".into(),
            qualified_name: Some("q.Gen".into()),
            values: vec![("value".into(), AnnotationValue::Str("property".into()))],
        }],
        is_var: true,
        has_initializer: true,
    });
    cls.methods.push(MethodDecl {
        slot: 8,
        name: "extension".into(),
        params: vec![],
        returns: None,
        receiver: Some(string_type()),
        modality: Modality::Abstract,
        access: Access::Public,
        modifiers: vec![],
        annotations: vec![],
        type_params: vec![],
        throws: vec![],
    });
    // A similarly named annotation in another package does not select the class.
    assert!(!cls.is_extension_candidate(ext.annotations()));
    cls.properties[0].annotations[0].qualified_name = Some("p.Gen".into());
    // A qualified annotation on a property alone makes the class a candidate.
    assert!(cls.is_extension_candidate(ext.annotations()));
    let out = ext.members(&cls).unwrap();
    let [Member::Property(property)] = &out.members[..] else {
        panic!("expected property")
    };
    assert_eq!(property.name, "copy");
    assert_eq!(property.ty, ty);
    assert_eq!(property.receiver, Some(string_type()));
    assert_eq!(property.annotations[0].name, "Marker");
    assert_eq!(property.access, Access::Internal);
    assert_eq!(property.modality, Modality::Sealed);
    assert_eq!(property.modifiers, cls.modifiers);
    assert!(property.is_var);
    let property = |name: &str| {
        Member::Property(Box::new(PropertyOut {
            name: name.into(),
            ty: ty.clone(),
            receiver: None,
            access: Access::Public,
            modality: Modality::Final,
            modifiers: vec![],
            annotations: vec![],
            is_var: false,
        }))
    };
    assert_eq!(
        out.facts,
        [
            Fact::AddSupertype(Type::Class {
                name: "Parent".into(),
                args: vec![],
                nullable: Nullness::Unknown,
            }),
            Fact::SynthesizeCompanion(vec![property("value")]),
            Fact::SynthesizeObject {
                name: "Singleton".into(),
                members: vec![property("nested")]
            },
            Fact::SynthesizeTopLevel(Box::new(property("top"))),
            Fact::Modify {
                slot: Some(7),
                modality: Some(Modality::Open),
                access: Some(Access::Internal),
                is_static: None,
                is_final: None,
                ty: None,
                annotations: vec![AnnotationDecl {
                    name: "Marker".into(),
                    qualified_name: None,
                    values: vec![],
                }],
            },
        ]
    );
}

#[test]
fn kotlin_class_kinds_and_function_constructor_are_visible() {
    let ext = plugin(
        r#"    return [method("kind_" + cls.kind, function_type([primitive_type("int")], class_type("String"), receiver = class_type("Receiver"), suspend = True))]"#,
    );
    for kind in [
        ClassKind::Object,
        ClassKind::CompanionObject,
        ClassKind::ValueClass,
        ClassKind::FunInterface,
        ClassKind::TypeAlias,
        ClassKind::FileFacade,
    ] {
        let mut cls = class("C", vec![annotation("p.Gen")], vec![]);
        cls.kind = kind;
        let result = ext.members(&cls).unwrap();
        let [Member::Method(method)] = &result.members[..] else {
            panic!("expected method")
        };
        assert_eq!(method.name, format!("kind_{}", kind.as_str()));
        assert_eq!(
            method.returns,
            Type::Function {
                receiver: Some(Box::new(Type::Class {
                    name: "Receiver".into(),
                    args: vec![],
                    nullable: Nullness::Unknown,
                })),
                params: vec![Type::Primitive("int".into())],
                ret: Box::new(string_type()),
                suspend: true,
                kind: FunctionKind::Function,
                nullable: Nullness::Unknown,
            }
        );
    }
}

#[test]
fn kotlin_outputs_validate_names_modifiers_and_shapes() {
    let cls = class("C", vec![annotation("p.Gen")], vec![]);
    let ext = plugin(
        r#"    return [property("default", class_type("String")), synthesize_object("switch"), property("é", class_type("String"))]"#,
    );
    let output = ext.members(&cls).unwrap();
    assert!(
        matches!(&output.members[..], [Member::Property(p), Member::Property(unicode)] if p.name == "default" && unicode.name == "é")
    );
    assert!(matches!(&output.facts[..], [Fact::SynthesizeObject { name, .. }] if name == "switch"));
    for expression in [
        r#"property("when", class_type("String"))"#,
        r#"synthesize_object("class")"#,
        r#"property("x", class_type("String"), modifiers = ["nonsense"])"#,
        r#"add_supertype(primitive_type("int"))"#,
        r#"add_supertype(array_type(class_type("String")))"#,
        r#"add_supertype(class_type("String", nullable = "nullable"))"#,
        r#"add_supertype(wildcard_type())"#,
        r#"add_supertype(struct(kind = "other"))"#,
        r#"synthesize_top_level(constructor())"#,
        r#"synthesize_top_level(enum_constant("X"))"#,
    ] {
        let result = plugin(&format!("    return [{expression}]")).members(&cls);
        assert!(
            matches!(result, Err(PluginFailure::Invalid(_))),
            "{expression}: {result:?}"
        );
    }
}

#[test]
fn transform_manifest_declares_file_preconditions() {
    let source = SCRIPT_MANIFEST
        .replace("script]", "transform]")
        .replace("[script.args", "[transform.args")
        .replace("\"script\"]", "\"transform\"]")
        .replace(
            "[transform]\n",
            "[transform]\napplies_to = [\"com.acme.Clock.now\", \"src/**/*.kt\"]\n",
        );
    let manifest = Manifest::parse(&source).unwrap();
    let transform = manifest.transform.unwrap();
    assert_eq!(
        transform.applies_to.unwrap(),
        [
            vlie_extension_abi::FilePrecondition::Name("com.acme.Clock.now".into()),
            vlie_extension_abi::FilePrecondition::Glob("src/**/*.kt".into()),
        ]
    );
    assert!(manifest.script.is_none());
    assert!(matches!(
        Manifest::parse(&source.replace("[transform]", "[transform]\nunknown = true")),
        Err(ManifestError::Toml(_))
    ));
    let missing = source
        .lines()
        .filter(|line| !line.starts_with("applies_to ="))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(matches!(
        Manifest::parse(&missing),
        Err(ManifestError::MissingPreconditions)
    ));
    let stray = SCRIPT_MANIFEST.replace("[script]", "[script]\napplies_to = []");
    assert!(matches!(
        Manifest::parse(&stray),
        Err(ManifestError::ScriptPreconditions)
    ));
    for (from, to) in [("src/**/*.kt", "src/["), ("com.acme.Clock.now", "com..now")] {
        assert!(
            matches!(Manifest::parse(&source.replace(from, to)), Err(ManifestError::Precondition(value)) if value == to)
        );
    }
    assert!(matches!(
        Manifest::parse(&source.replace(">=2.0, <3.0", ">=1.0, <2.0")),
        Err(ManifestError::Api { .. })
    ));
}

#[test]
fn script_and_transform_share_a_manifest_with_distinct_names() {
    let source = SCRIPT_MANIFEST.replace(
        "kinds = [\"script\"]",
        "kinds = [\"script\", \"transform\"]",
    ) + r#"
[transform]
entry = "transform.star"
name = "transform-callers"
description = "Transforms callers."
applies_to = ["p.Clock.now"]

[transform.args.limit]
type = "int"
default = 5
description = "How many to transform."
"#;
    let manifest = Manifest::parse(&source).unwrap();
    let script = manifest.script.unwrap();
    let transform = manifest.transform.unwrap();
    assert_eq!(script.name, "callers");
    assert!(script.applies_to.is_none());
    assert_eq!(transform.name, "transform-callers");
    assert_eq!(transform.entry, "transform.star");
    assert_eq!(transform.description, "Transforms callers.");
    assert_eq!(transform.args.args().len(), 1);
    assert_eq!(
        transform.applies_to.unwrap(),
        [vlie_extension_abi::FilePrecondition::Name(
            "p.Clock.now".into()
        )]
    );
    assert!(matches!(
        Manifest::parse(&source.replace("transform-callers", "callers")),
        Err(ManifestError::DuplicateScriptName)
    ));
}

#[test]
fn dag_amplification_and_nested_members_are_capped_in_conversion() {
    let cls = class("C", Vec::new(), Vec::new());
    // Shared-reference DAG: 2^30 type nodes in ~30 ticks and tiny heap.
    let dag = plugin(
        r#"
    t = class_type("A")
    for _ in range(30):
        t = class_type("A", [t, t])
    return [field("f", t)]
"#,
    );
    assert!(matches!(dag.members(&cls), Err(PluginFailure::Invalid(_))));

    // Nested members count toward MAX_OUTPUT_ITEMS.
    let nested = plugin(
        r#"
    ms = [field("f" + str(i), primitive_type("int")) for i in range(100)]
    return [nested_class("N" + str(i), members = ms) for i in range(105)]
"#,
    );
    assert!(matches!(
        nested.members(&cls),
        Err(PluginFailure::Invalid(_))
    ));
}

#[test]
fn line_continuations_and_deep_blocks_are_refused_before_parsing() {
    let continued = format!(
        "def m(cls):\n    x = 1{}\n    return []\nPLUGIN = plugin(annotations = [], members = m)\n",
        " + \\\n1".repeat(600)
    );
    assert!(matches!(
        load_plugin(MANIFEST, &continued),
        Err(LoadError::TooDeep)
    ));

    let mut deep_blocks = String::from("def m(cls):\n");
    for depth in 1..=510 {
        deep_blocks.push_str(&" ".repeat(depth));
        deep_blocks.push_str("if True:\n");
    }
    deep_blocks.push_str(&" ".repeat(511));
    deep_blocks.push_str("return []\nPLUGIN = plugin(annotations = [], members = m)\n");
    assert!(matches!(
        load_plugin(MANIFEST, &deep_blocks),
        Err(LoadError::TooDeep)
    ));

    // A triple-quoted string containing two consecutive quotes still parses cleanly.
    let inner_quotes = r#"
S = """he""llo"""
def m(cls):
    return []
PLUGIN = plugin(annotations = [], members = m)
"#;
    assert!(load_plugin(MANIFEST, inner_quotes).is_ok());

    // Many consecutive short continued statements reset at each real newline.
    let mut many_continued = String::from("def m(cls):\n");
    for i in 0..200 {
        many_continued.push_str(&format!("    x{i} = 1 + \\\n        2 + 3\n"));
    }
    many_continued.push_str("    return []\nPLUGIN = plugin(annotations = [], members = m)\n");
    assert!(load_plugin(MANIFEST, &many_continued).is_ok());

    // Deep `elif` chains recurse in the parser and must be refused before parsing.
    let mut deep_elif = String::from("def m(cls):\n    if False:\n        pass\n");
    for _ in 0..510 {
        deep_elif.push_str("    elif False:\n        pass\n");
    }
    deep_elif.push_str("    return []\nPLUGIN = plugin(annotations = [], members = m)\n");
    assert!(matches!(
        load_plugin(MANIFEST, &deep_elif),
        Err(LoadError::TooDeep)
    ));

    // Nested `elif` chain inside an `else:` suite stays on the same recursive
    // `parse_if_body` stack and must be refused when combined depth exceeds limit.
    let mut nested_else_elif = String::from("def m(cls):\n    if False:\n        pass\n");
    for _ in 0..300 {
        nested_else_elif.push_str("    elif False:\n        pass\n");
    }
    nested_else_elif.push_str("    else:\n        if False:\n            pass\n");
    for _ in 0..300 {
        nested_else_elif.push_str("        elif False:\n            pass\n");
    }
    nested_else_elif.push_str("    return []\nPLUGIN = plugin(annotations = [], members = m)\n");
    assert!(matches!(
        load_plugin(MANIFEST, &nested_else_elif),
        Err(LoadError::TooDeep)
    ));

    // Separate short `if`/`elif`/`else` statements reset their chain depth.
    let mut many_ifs = String::from("def m(cls):\n");
    for _ in 0..200 {
        many_ifs.push_str(
            "    if False:\n        pass\n    elif False:\n        pass\n    else:\n        pass\n",
        );
    }
    many_ifs.push_str("    return []\nPLUGIN = plugin(annotations = [], members = m)\n");
    assert!(load_plugin(MANIFEST, &many_ifs).is_ok());

    // Deep `lambda` chains (parameterless, multi-parameter, and recursive
    // lambda defaults `lambda a=lambda: 0, b=...`) are refused before parsing.
    let deep_lambda = format!(
        "F = {}1\ndef m(cls):\n    return []\nPLUGIN = plugin(annotations = [], members = m)\n",
        "lambda: ".repeat(510)
    );
    assert!(matches!(
        load_plugin(MANIFEST, &deep_lambda),
        Err(LoadError::TooDeep)
    ));
    let deep_lambda_params = format!(
        "F = {}1\ndef m(cls):\n    return []\nPLUGIN = plugin(annotations = [], members = m)\n",
        "lambda a, b: ".repeat(510)
    );
    assert!(matches!(
        load_plugin(MANIFEST, &deep_lambda_params),
        Err(LoadError::TooDeep)
    ));
    let deep_lambda_defaults = format!(
        "F = {}0{}\ndef m(cls):\n    return []\nPLUGIN = plugin(annotations = [], members = m)\n",
        "lambda a=lambda: 0, b=".repeat(600),
        ": 0".repeat(600)
    );
    assert!(matches!(
        load_plugin(MANIFEST, &deep_lambda_defaults),
        Err(LoadError::TooDeep)
    ));

    // Many sibling lambdas in a list reset at `,` after `:` and load cleanly.
    let sibling_lambdas = format!(
        "FS = [{}]\ndef m(cls):\n    return []\nPLUGIN = plugin(annotations = [], members = m)\n",
        vec!["lambda a, b: a + b"; 200].join(", ")
    );
    assert!(load_plugin(MANIFEST, &sibling_lambdas).is_ok());
}

#[test]
fn conversion_errors_name_their_field_and_registration_checks_annotations() {
    let cls = class("C", Vec::new(), Vec::new());
    for (expr, expected) in [
        (
            r#"field("f", function_type([], primitive_type("void"), kind = "bogus"))"#,
            "function_kind",
        ),
        (
            r#"field("f", function_type([], primitive_type("void"), nullable = "maybe"))"#,
            "nullable",
        ),
        (
            r#"property("p", class_type("String"), modality = "bogus")"#,
            "modality",
        ),
        (r#"modify(modality = "bogus")"#, "modality"),
        (
            r#"field("f", class_type("String"), annotations = [annotation("p.A", {"bad_key": 42})])"#,
            "bad_key",
        ),
        (
            r#"field("f", class_type("List", [wildcard_type(bound = None, type = 123)]))"#,
            "type",
        ),
    ] {
        let err = plugin(&format!("    return [{expr}]"))
            .members(&cls)
            .unwrap_err();
        match err {
            PluginFailure::Invalid(msg) => {
                assert!(msg.contains(expected), "{expr}: {msg}");
            }
            other => panic!("{expr}: expected Invalid, got {other:?}"),
        }
    }

    let bad_ann = r#"
def m(cls):
    return []
PLUGIN = plugin(annotations = ["not a valid..name"], members = m)
"#;
    assert!(matches!(
        load_plugin(MANIFEST, bad_ann),
        Err(LoadError::NoPlugin(_))
    ));
}

#[test]
fn manifest_rejects_nul_entry_escaping_globs_duplicate_kinds_and_stray_library_versions() {
    assert!(matches!(
        Manifest::parse(&MANIFEST.replace("entry = \"test.star\"", "entry = \"a\\u0000.star\"")),
        Err(ManifestError::Entry(_))
    ));
    assert!(matches!(
        Manifest::parse(
            &MANIFEST.replace("kinds = [\"plugin\"]", "kinds = [\"plugin\", \"plugin\"]")
        ),
        Err(ManifestError::Kinds(_))
    ));
    assert!(matches!(
        Manifest::parse(&format!("{MANIFEST}\nlibrary_versions = \">=1.0\"\n")),
        Err(ManifestError::LibraryVersionsWithoutLibrary)
    ));
    let stray_script_api = Manifest::parse(&MANIFEST.replace(
        "kinds = [\"plugin\"]",
        "kinds = [\"plugin\"]\nscript_api = \">=0.1\"",
    ))
    .unwrap_err();
    assert!(matches!(
        stray_script_api,
        ManifestError::StrayKey {
            key: "script_api",
            ..
        }
    ));
    assert!(
        stray_script_api
            .to_string()
            .contains("kinds don't hold `script` or `transform`"),
        "{stray_script_api}"
    );
    let transform = SCRIPT_MANIFEST
        .replace("script]", "transform]")
        .replace("[script.args", "[transform.args")
        .replace("\"script\"]", "\"transform\"]");
    for bad_glob in ["/etc/passwd", "../a/*.kt", "a\\\\b/*.kt", "a/\\u0000*.kt"] {
        let with_glob = transform.replace(
            "[transform]\n",
            &format!("[transform]\napplies_to = [\"{bad_glob}\"]\n"),
        );
        assert!(
            matches!(
                Manifest::parse(&with_glob),
                Err(ManifestError::Precondition(_))
            ),
            "glob {bad_glob} should fail"
        );
    }
}

#[test]
fn cancellation_precedes_zero_budget_and_concurrent_host_calls_are_deterministic() {
    let cls = class("C", Vec::new(), Vec::new());
    let ext = plugin(r#"    return [field("x", primitive_type("int"))]"#);
    let zero = Budget {
        ticks: 0,
        heap_bytes: 0,
    };
    assert_eq!(
        ext.members_within(&cls, zero, || true),
        Err(vlie_extension_abi::CallError::Cancelled)
    );

    let mut host = StarlarkHost::default();
    host.load_source(&ExtensionSource {
        origin: ExtensionOrigin::Bundled,
        manifest: MANIFEST.into(),
        entry: r#"
def m(cls):
    return [field("x", primitive_type("int")), method("getX", primitive_type("int"))]
PLUGIN = plugin(annotations = [], members = m)
"#
        .into(),
    })
    .unwrap();
    // Duplicate id refuses before evaluating invalid Starlark.
    assert!(matches!(
        host.load_source(&ExtensionSource {
            origin: ExtensionOrigin::Bundled,
            manifest: MANIFEST.into(),
            entry: "not valid starlark {{{".into(),
        }),
        Err(LoadError::DuplicateId(_))
    ));

    let host = std::sync::Arc::new(host);
    let expected = host.evaluate("test", &cls, &|| false).unwrap();
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let host = std::sync::Arc::clone(&host);
                let cls = cls.clone();
                scope.spawn(move || host.evaluate("test", &cls, &|| false).unwrap())
            })
            .collect();
        for handle in handles {
            assert_eq!(handle.join().unwrap(), expected);
        }
    });
}

#[test]
fn facts_round_trip_unsigned_slots_and_reject_out_of_range_slots() {
    let extension = plugin(
        "    slot = cls.fields[0].slot\n    return [modify(slot = slot), sneaky_throws(slot), report(\"m\", slot = slot)]",
    );
    let mut cls = class("C", vec![], vec![field("x", string_type(), &[])]);
    for number in [0, i32::MAX as u32, i32::MAX as u32 + 1, u32::MAX] {
        cls.fields[0].slot = number;
        let output = extension.members(&cls).unwrap();
        let [
            Fact::Modify { slot, .. },
            Fact::SneakyThrows { slot: throws, .. },
            Fact::Report { slot: report, .. },
        ] = &output.facts[..]
        else {
            panic!("expected three slot-bearing facts")
        };
        assert_eq!(
            (*slot, *throws, *report),
            (Some(number), number, Some(number))
        );
    }
    for number in ["-1", "4294967296", "False", "1.5", "\"2\""] {
        for constructor in ["modify(slot = ", "sneaky_throws(", "report(\"m\", slot = "] {
            let ext = plugin(&format!("    return [{constructor}{number})]"));
            assert!(
                matches!(ext.members(&cls), Err(PluginFailure::Invalid(message)) if message.contains("slot")),
                "{constructor}{number}"
            );
        }
    }
}

#[test]
fn every_type_variant_round_trips_through_member_output() {
    let extension = plugin("    return [field(f.name, f.type) for f in cls.fields]");
    let class_ty = |name: &str, args: Vec<Type>, nullable| Type::Class {
        name: name.into(),
        args,
        nullable,
    };
    let int = Type::Primitive("int".into());
    let string = class_ty("java.lang.String", vec![], Nullness::NotNull);
    let mut types = vec![
        int.clone(),
        Type::Other,
        string.clone(),
        Type::Wildcard { bound: None },
        Type::Intersection(vec![
            class_ty("A", vec![], Nullness::Unknown),
            class_ty("B", vec![], Nullness::Unknown),
        ]),
    ];
    for nullable in [Nullness::Unknown, Nullness::Nullable, Nullness::NotNull] {
        types.push(Type::Array {
            element: Box::new(int.clone()),
            nullable,
        });
        for bound in [WildcardBound::Extends, WildcardBound::Super] {
            types.push(class_ty(
                "java.util.List",
                vec![Type::Wildcard {
                    bound: Some((bound, Box::new(string.clone()))),
                }],
                nullable,
            ));
        }
        for kind in [FunctionKind::Function, FunctionKind::Reflective] {
            for suspend in [true, false] {
                for receiver in [None, Some(Box::new(string.clone()))] {
                    types.push(Type::Function {
                        receiver,
                        params: vec![int.clone(), string.clone()],
                        ret: Box::new(int.clone()),
                        suspend,
                        kind,
                        nullable,
                    });
                }
            }
        }
    }
    for name in PRIMITIVES {
        types.push(Type::Primitive((*name).into()));
    }
    let fields = types
        .iter()
        .enumerate()
        .map(|(index, ty)| field(&format!("f{index}"), ty.clone(), &[]))
        .collect();
    let cls = class("C", vec![], fields);
    let output = extension.members(&cls).unwrap();
    let returned: Vec<_> = output
        .members
        .into_iter()
        .map(|member| match member {
            Member::Field(f) => f.ty,
            other => panic!("expected a field: {other:?}"),
        })
        .collect();
    assert_eq!(returned, types);
}

#[test]
fn type_conversion_rejects_bad_tags_and_legacy_array_defaults_are_preserved() {
    let cls = class("C", vec![], vec![]);
    let ext = plugin(
        r#"    return [field("x", struct(kind = "array", element = primitive_type("int")))]"#,
    );
    let output = ext.members(&cls).unwrap();
    let [Member::Field(f)] = &output.members[..] else {
        panic!("expected a field")
    };
    assert_eq!(
        f.ty,
        Type::Array {
            element: Box::new(Type::Primitive("int".into())),
            nullable: Nullness::Unknown
        }
    );
    for (expression, message) in [
        ("None", "not a struct"),
        ("struct()", "has no `kind`"),
        ("struct(kind = False)", "kind"),
        (r#"struct(kind = "bad")"#, "type kind `bad`"),
        (r#"primitive_type("Integer")"#, "no primitive type"),
        (r#"class_type("")"#, "dotted Java name"),
        (r#"class_type("p..A")"#, "dotted Java name"),
        (r#"class_type("A", args = None)"#, "args"),
        (r#"class_type("A", nullable = "yes")"#, "nullable"),
        (
            r#"array_type(primitive_type("int"), nullable = "yes")"#,
            "nullable",
        ),
        (r#"wildcard_type("in", class_type("A"))"#, "bound"),
        (r#"wildcard_type("super", None)"#, "not a struct"),
        (r#"struct(kind = "intersection", types = None)"#, "types"),
        (
            r#"function_type([], primitive_type("int"), receiver = False)"#,
            "not a struct",
        ),
        (r#"function_type(None, primitive_type("int"))"#, "params"),
        (r#"function_type([], None)"#, "not a struct"),
        (
            r#"function_type([], primitive_type("int"), suspend = "true")"#,
            "suspend",
        ),
    ] {
        let ext = plugin(&format!("    return [field(\"x\", {expression})]"));
        assert!(
            matches!(ext.members(&cls), Err(PluginFailure::Invalid(error)) if error.contains(message)),
            "{expression}: expected {message}"
        );
    }
}

#[test]
fn constant_conversion_checks_every_numeric_boundary() {
    let cls = class("C", vec![], vec![]);
    let constant = |ty, expression| {
        let ext = plugin(&format!(
            "    return [field(\"x\", primitive_type(\"{ty}\"), static = True, final = True, constant = {expression})]"
        ));
        ext.members(&cls).map(|result| {
            let [Member::Field(field)] = &result.members[..] else {
                panic!("expected a field")
            };
            field.constant.clone().unwrap()
        })
    };
    for (ty, expr, expected) in [
        ("byte", "-128", FieldConstant::Byte(i8::MIN)),
        ("byte", "127", FieldConstant::Byte(i8::MAX)),
        ("short", "-32768", FieldConstant::Short(i16::MIN)),
        ("short", "32767", FieldConstant::Short(i16::MAX)),
        ("char", "0", FieldConstant::Char(u16::MIN)),
        ("char", "65535", FieldConstant::Char(u16::MAX)),
        ("int", "-2147483648", FieldConstant::Int(i32::MIN)),
        ("int", "2147483647", FieldConstant::Int(i32::MAX)),
        (
            "long",
            "-9223372036854775808",
            FieldConstant::Long(i64::MIN),
        ),
        ("long", "9223372036854775807", FieldConstant::Long(i64::MAX)),
        ("boolean", "False", FieldConstant::Boolean(false)),
        ("boolean", "True", FieldConstant::Boolean(true)),
        ("float", "-0.0", FieldConstant::Float(-0.0)),
        ("float", "2", FieldConstant::Float(2.0)),
        (
            "float",
            "3.4028234663852886e38",
            FieldConstant::Float(f32::MAX),
        ),
        (
            "float",
            "float(\"inf\")",
            FieldConstant::Float(f32::INFINITY),
        ),
        ("double", "-0.0", FieldConstant::Double(-0.0)),
        (
            "double",
            "1.7976931348623157e308",
            FieldConstant::Double(f64::MAX),
        ),
        (
            "double",
            "float(\"-inf\")",
            FieldConstant::Double(f64::NEG_INFINITY),
        ),
    ] {
        assert_eq!(constant(ty, expr), Ok(expected), "{ty} {expr}");
    }
    let FieldConstant::Float(nan) = constant("float", "float(\"nan\")").unwrap() else {
        panic!("float")
    };
    assert!(nan.is_nan());
    let FieldConstant::Double(nan) = constant("double", "float(\"nan\")").unwrap() else {
        panic!("double")
    };
    assert!(nan.is_nan());
    for (ty, expr) in [
        ("byte", "-129"),
        ("byte", "128"),
        ("short", "-32769"),
        ("short", "32768"),
        ("char", "-1"),
        ("char", "65536"),
        ("int", "-2147483649"),
        ("int", "2147483648"),
        ("long", "-9223372036854775809"),
        ("long", "9223372036854775808"),
        ("boolean", "0"),
        ("boolean", "1.0"),
        ("float", "3.5e38"),
        ("float", "-3.5e38"),
        ("void", "1"),
    ] {
        assert!(
            matches!(constant(ty, expr), Err(PluginFailure::Invalid(message)) if message.contains("field `x`")),
            "{ty} {expr}"
        );
    }
}

#[test]
fn annotation_values_convert_nested_shapes_and_preserve_order() {
    let cls = class("C", vec![], vec![]);
    let ext = plugin(
        r#"    return [field("x", primitive_type("int"), annotations = [annotation("p.A", {"bool": False, "string": "text", "klass": class_type("p.C"), "list": [True, None, annotation("p.Nested", {"flag": True})], "other": None})])]"#,
    );
    let result = ext.members(&cls).unwrap();
    let [Member::Field(f)] = &result.members[..] else {
        panic!("expected field")
    };
    assert_eq!(
        f.annotations,
        [AnnotationDecl {
            name: "p.A".into(),
            qualified_name: None,
            values: vec![
                ("bool".into(), AnnotationValue::Bool(false)),
                ("string".into(), AnnotationValue::Str("text".into())),
                (
                    "klass".into(),
                    AnnotationValue::Class(Type::Class {
                        name: "p.C".into(),
                        args: vec![],
                        nullable: Nullness::Unknown
                    })
                ),
                (
                    "list".into(),
                    AnnotationValue::List(vec![
                        AnnotationValue::Bool(true),
                        AnnotationValue::Other,
                        AnnotationValue::Annotation(Box::new(AnnotationDecl {
                            name: "p.Nested".into(),
                            qualified_name: None,
                            values: vec![("flag".into(), AnnotationValue::Bool(true))]
                        }))
                    ])
                ),
                ("other".into(), AnnotationValue::Other),
            ],
        }]
    );
    for (expression, message) in [
        (r#"annotation("class")"#, "dotted Java name"),
        (r#"annotation("p.A", [])"#, "values"),
        (r#"annotation("p.A", {"-": True})"#, "element's name"),
        (r#"annotation("p.A", {"item": 1})"#, "element `item`"),
    ] {
        let ext = plugin(&format!(
            "    return [field(\"x\", primitive_type(\"int\"), annotations = [{expression}])]"
        ));
        assert!(
            matches!(ext.members(&cls), Err(PluginFailure::Invalid(error)) if error.contains(message)),
            "{expression}"
        );
    }
}

#[test]
fn fact_conversion_accepts_non_nullable_types_and_report_message_limit() {
    let cls = class("C", vec![], vec![]);
    let ext = plugin(
        r#"    return [report_uses("p.A", "x" * 1000, error = False), report("é" * 500, cause = "f", annotation = "p.A"), add_supertype(function_type([], primitive_type("void"), nullable = "not_null"))]"#,
    );
    let output = ext.members(&cls).unwrap();
    assert_eq!(
        output.facts,
        [
            Fact::ReportUses {
                name: "p.A".into(),
                message: "x".repeat(1000),
                error: false
            },
            Fact::Report {
                message: "é".repeat(500),
                cause: Some("f".into()),
                error: true,
                slot: None,
                annotation: Some("p.A".into())
            },
            Fact::AddSupertype(Type::Function {
                receiver: None,
                params: vec![],
                ret: Box::new(Type::Primitive("void".into())),
                suspend: false,
                kind: FunctionKind::Function,
                nullable: Nullness::NotNull
            }),
        ]
    );
    for (expression, message) in [
        (r#"report_uses("p.A", "x" * 1001)"#, "1000 bytes"),
        (r#"report("é" * 501)"#, "1000 bytes"),
        (r#"report_uses("p..A", "x")"#, "name"),
        (r#"report_uses("p.A", "x", error = 0)"#, "error"),
        (r#"report("x", annotation = "p..A")"#, "annotation"),
        (r#"report("x", cause = "p.a")"#, "cause"),
        (
            r#"add_supertype(class_type("p.A", nullable = "nullable"))"#,
            "non-null",
        ),
        (r#"add_supertype(primitive_type("int"))"#, "non-null"),
        (
            r#"add_supertype(function_type([], primitive_type("void"), nullable = "nullable"))"#,
            "non-null",
        ),
        (r#"synthesize_companion(None)"#, "members"),
        (r#"synthesize_object("object")"#, "Kotlin identifier"),
        (r#"synthesize_object("Good", None)"#, "members"),
        (r#"synthesize_top_level(constructor())"#, "file can hold"),
        (r#"extension_methods(None)"#, "types"),
        (
            r#"extension_methods([], suppress_base_methods = 1)"#,
            "suppress_base_methods",
        ),
        (r#"delegate("class")"#, "field"),
        (r#"delegate("field", excludes = None)"#, "excludes"),
        (r#"modify(access = "open")"#, "access"),
        (r#"modify(static = "yes")"#, "static"),
        (r#"modify(final = 1)"#, "final"),
        (r#"sneaky_throws(0, types = None)"#, "types"),
        (r#"struct(fact = "other")"#, "fact kind"),
    ] {
        let ext = plugin(&format!("    return [{expression}]"));
        assert!(
            matches!(ext.members(&cls), Err(PluginFailure::Invalid(error)) if error.contains(message)),
            "{expression}: expected {message}"
        );
    }
}

#[test]
fn host_descriptor_matches_loaded_manifest_and_registration() {
    let manifest = MANIFEST.replace(
        "[enable]",
        "config = [\"one.conf\"]\nconfig_import = \"import\"\n[enable]",
    );
    let entry = r#"
def members(cls):
    return []
PLUGIN = plugin(annotations = ["p.Gen", "p.Gen"], members = members,
    local_types = {"p.Val": "final", "p.Var": "mutable"}, helpers = ["p.Helper"],
    stripped_elements = ["excluded"], sneaky_throws_annotations = ["p.Throws"])
"#;
    let source = ExtensionSource {
        origin: ExtensionOrigin::Bundled,
        manifest: manifest.clone().into(),
        entry: entry.into(),
    };
    let mut host = host_with_sources(std::slice::from_ref(&source));
    let original = host.extensions()[0].clone();
    assert_eq!(original.id, "test");
    assert_eq!(original.processor.as_deref(), Some("p.Processor"));
    assert_eq!(original.annotations, ["p.Gen", "p.Gen"]);
    assert_eq!(
        original.local_types,
        [
            ("p.Val".into(), LocalKind::Final),
            ("p.Var".into(), LocalKind::Mutable)
        ]
    );
    assert_eq!(original.helpers, ["p.Helper"]);
    assert_eq!(original.stripped_elements, ["excluded"]);
    assert_eq!(original.sneaky_throws_annotations, ["p.Throws"]);
    assert_eq!(original.config_files, ["one.conf"]);
    assert_eq!(original.config_import.as_deref(), Some("import"));
    assert!(
        original
            .referenced_names
            .windows(2)
            .all(|pair| pair[0] < pair[1])
    );
    for name in [
        "p.Gen",
        "p.Processor",
        "p.Helper",
        "p.Val",
        "p.Var",
        "p.Throws",
    ] {
        assert!(
            original
                .referenced_names
                .iter()
                .any(|candidate| candidate == name)
        );
    }
    let same_content = ExtensionSource {
        origin: ExtensionOrigin::Project("dir".into()),
        ..source.clone()
    };
    let project_host = host_with_sources(&[same_content]);
    assert_eq!(project_host.extensions(), std::slice::from_ref(&original));
    let bad = ExtensionSource {
        manifest: manifest.replace("\"test\"", "\"bad\"").into(),
        entry: "PLUGIN = 1".into(),
        ..source.clone()
    };
    assert!(matches!(
        host.load_source(&bad),
        Err(LoadError::NoPlugin(_))
    ));
    assert_eq!(host.extensions(), std::slice::from_ref(&original));
    let changed = ExtensionSource {
        entry: format!("{entry}\n# changed\n").into(),
        ..source.clone()
    };
    let changed_host = host_with_sources(&[changed]);
    assert_ne!(
        changed_host.extensions()[0].content_hash,
        original.content_hash
    );
    let second = ExtensionSource {
        manifest: manifest.replace("\"test\"", "\"second\"").into(),
        ..source
    };
    host.load_source(&second).unwrap();
    assert_eq!(
        host.extensions()
            .iter()
            .map(|info| info.id.as_str())
            .collect::<Vec<_>>(),
        ["test", "second"]
    );
    assert_ne!(host.extensions()[1].content_hash, original.content_hash);
    let cls = class("C", vec![], vec![]);
    assert_eq!(
        host.evaluate("missing", &cls, &|| true),
        Err(CallError::Cancelled)
    );
}

#[test]
fn registration_validates_every_list_and_member_callable_before_calls() {
    for (argument, message) in [
        ("annotations = None", "PLUGIN.annotations"),
        ("annotations = [\"p..A\"]", "PLUGIN.annotations"),
        ("local_types = []", "PLUGIN.local_types"),
        ("local_types = {\"p..A\": \"final\"}", "local type"),
        ("local_types = {\"p.A\": 1}", "kind"),
        ("local_types = {\"p.A\": \"var\"}", "local type kind"),
        ("helpers = None", "PLUGIN.helpers"),
        ("helpers = [\"p..A\"]", "helper annotation"),
        ("stripped_elements = None", "PLUGIN.stripped_elements"),
        ("stripped_elements = [\"p.A\"]", "stripped element"),
        (
            "sneaky_throws_annotations = None",
            "PLUGIN.sneaky_throws_annotations",
        ),
        (
            "sneaky_throws_annotations = [\"p..A\"]",
            "sneaky-throws annotation",
        ),
        ("members = 1", "members"),
    ] {
        let defaults = ["annotations = []", "members = lambda cls: []"];
        let mut arguments: Vec<_> = defaults
            .iter()
            .copied()
            .filter(|default| default.split('=').next() != argument.split('=').next())
            .collect();
        arguments.push(argument);
        let source = format!("PLUGIN = plugin({})", arguments.join(", "));
        assert!(
            matches!(load_plugin(MANIFEST, &source), Err(LoadError::NoPlugin(error)) if error.contains(message)),
            "{argument}"
        );
    }
    for source in [
        "PLUGIN = None",
        "PLUGIN = struct()",
        "PLUGIN = struct(annotations=[])",
    ] {
        assert!(matches!(
            load_plugin(MANIFEST, source),
            Err(LoadError::NoPlugin(_))
        ));
    }
}

#[test]
fn member_conversion_names_invalid_fields_in_every_member_shape() {
    let cls = class("C", vec![], vec![]);
    for (expr, message) in [
        ("1", "not a struct"),
        ("struct()", "has no `member`"),
        (r#"struct(member = "alien")"#, "member kind"),
        (
            r#"method("class", primitive_type("void"))"#,
            "method's name",
        ),
        (
            r#"method("m", primitive_type("void"), params = None)"#,
            "params",
        ),
        (
            r#"method("m", primitive_type("void"), params = [param("class", primitive_type("int"))])"#,
            "param's name",
        ),
        (
            r#"method("m", primitive_type("void"), type_params = [type_param("class")])"#,
            "type param's name",
        ),
        (
            r#"method("m", primitive_type("void"), type_params = [type_param("T", None)])"#,
            "bounds",
        ),
        (
            r#"method("m", primitive_type("void"), static = 1)"#,
            "static",
        ),
        (r#"method("m", primitive_type("void"), final = 1)"#, "final"),
        (
            r#"method("m", primitive_type("void"), abstract = 1)"#,
            "abstract",
        ),
        (r#"constructor(access = "hidden")"#, "access"),
        (r#"constructor(assigns = None, origin = "p..A")"#, "origin"),
        (r#"constructor(assigns = ["class"])"#, "assigned field"),
        (r#"enum_constant("class")"#, "enum constant's name"),
        (r#"nested_class("N", kind = "record")"#, "nested class kind"),
        (r#"nested_class("N", members = None)"#, "members"),
        (r#"nested_class("N", interfaces = None)"#, "interfaces"),
        (r#"nested_class("N", superclass = False)"#, "not a struct"),
        (
            r#"field("f", primitive_type("int"), annotations = None)"#,
            "annotations",
        ),
        (
            r#"field("f", primitive_type("int"), cause = "a.b")"#,
            "cause",
        ),
        (
            r#"property("class", primitive_type("int"))"#,
            "Kotlin identifier",
        ),
        (
            r#"property("p", primitive_type("int"), modifiers = ["bogus"])"#,
            "modifier",
        ),
        (
            r#"property("p", primitive_type("int"), mutable = 1)"#,
            "mutable",
        ),
        (
            r#"property("p", primitive_type("int"), receiver = False)"#,
            "not a struct",
        ),
    ] {
        let extension = plugin(&format!("    return [{expr}]"));
        assert!(
            matches!(extension.members(&cls), Err(PluginFailure::Invalid(error)) if error.contains(message)),
            "{expr}: expected {message}"
        );
    }
    let ext = plugin("    return None");
    assert!(
        matches!(ext.members(&cls), Err(PluginFailure::Invalid(error)) if error.contains("result") && error.contains("not a list"))
    );
}

#[test]
fn conversion_depth_has_a_near_miss_at_the_exact_boundary() {
    let cls = class("C", vec![], vec![]);
    for depth in [32, 33] {
        for (start, step, finish) in [
            (
                "primitive_type(\"int\")",
                "array_type(x)",
                "field(\"f\", x)",
            ),
            (
                "field(\"f\", primitive_type(\"int\"))",
                "nested_class(\"N\", [x])",
                "x",
            ),
        ] {
            let ext = plugin(&format!(
                "    x = {start}\n    for i in range({depth}):\n        x = {step}\n    return [{finish}]"
            ));
            let result = ext.members(&cls);
            if depth == 32 {
                assert!(result.is_ok(), "{step}: {result:?}");
            } else {
                assert!(
                    matches!(result, Err(PluginFailure::Invalid(error)) if error.contains("deeply")),
                    "{step}"
                );
            }
        }
    }
    for depth in [31, 32] {
        let ext = plugin(&format!(
            "    x = True\n    for i in range({depth}):\n        x = [x]\n    return [field(\"f\", primitive_type(\"int\"), annotations = [annotation(\"A\", {{\"value\": x}})])]"
        ));
        let result = ext.members(&cls);
        if depth == 31 {
            assert!(result.is_ok());
        } else {
            assert!(
                matches!(result, Err(PluginFailure::Invalid(error)) if error.contains("deeply"))
            );
        }
    }
}

#[test]
fn output_caps_admit_exact_item_and_node_boundaries() {
    for count in [10_000, 10_001] {
        let ext = plugin(&format!(
            "    item = enum_constant(\"E\")\n    return [item] * {count}"
        ));
        let result = within(&ext, u64::MAX, usize::MAX);
        if count == 10_000 {
            let output = result.unwrap();
            assert_eq!(output.members.len(), count);
            assert!(
                output.members.iter().all(
                    |member| matches!(member, Member::EnumConstant(value) if value.name == "E")
                )
            );
        } else {
            assert!(
                matches!(result, Err(CallError::Failed(PluginFailure::Invalid(message))) if message.contains("10000"))
            );
        }
    }
    for count in [99_998, 99_999] {
        // One node for the field, one for its intersection type, and one
        // for every visit to the shared leaf. Reusing the Starlark object
        // must not evade the expanded Rust output size limit.
        let ext = plugin(&format!(
            "    leaf = struct(kind = \"other\")\n    return [field(\"f\", struct(kind = \"intersection\", types = [leaf] * {count}))]"
        ));
        let result = within(&ext, u64::MAX, usize::MAX);
        if count == 99_998 {
            let output = result.unwrap();
            let [Member::Field(field)] = &output.members[..] else {
                panic!("expected a field")
            };
            let Type::Intersection(types) = &field.ty else {
                panic!("expected intersection")
            };
            assert_eq!(types.len(), count);
            assert!(types.iter().all(|ty| *ty == Type::Other));
        } else {
            assert!(
                matches!(result, Err(CallError::Failed(PluginFailure::Invalid(message))) if message.contains("100000"))
            );
        }
    }
}

#[test]
fn field_constants_require_the_exact_non_generic_string_or_primitive_type() {
    let cls = class("C", vec![], vec![]);
    let extension = plugin(
        r#"    return [field("s", class_type("java.lang.String"), static = True, final = True, constant = "text"), field("plain", array_type(primitive_type("int")), static = True, final = True)]"#,
    );
    let output = extension.members(&cls).unwrap();
    let [Member::Field(string), Member::Field(array)] = &output.members[..] else {
        panic!("expected fields");
    };
    assert_eq!(string.constant, Some(FieldConstant::String("text".into())));
    assert_eq!(array.constant, None);

    for (ty, value) in [
        (
            r#"class_type("java.lang.String", [class_type("T")])"#,
            r#""text""#,
        ),
        (r#"class_type("java.lang.String")"#, "True"),
        (r#"array_type(primitive_type("int"))"#, "1"),
        (r#"struct(kind = "other")"#, "1"),
        (r#"function_type([], primitive_type("int"))"#, "1"),
        (r#"wildcard_type()"#, "1"),
        (r#"struct(kind = "intersection", types = [])"#, "1"),
    ] {
        let source = format!(
            "    return [field(\"x\", {ty}, static = True, final = True, constant = {value})]"
        );
        assert!(
            matches!(plugin(&source).members(&cls), Err(PluginFailure::Invalid(error)) if error.contains("field `x`") && error.contains("doesn't fit")),
            "{source}"
        );
    }
}

#[test]
fn complete_member_payloads_preserve_non_default_options() {
    let cls = class("C", vec![], vec![]);
    let extension = plugin(
        r#"
    t = primitive_type("int")
    a = annotation("p.A")
    tp = type_param("T", [class_type("p.Bound")])
    arg = param("x", t, annotations = [a])
    return [
        constructor(params = [arg], access = "protected", cause = "value",
                    annotations = [a], assigns = ["value"], origin = "p.A"),
        nested_class("Nested", kind = "class", access = "package", static = False,
                     final = True, abstract = False, annotations = [a],
                     type_params = [tp], superclass = class_type("p.Parent"),
                     interfaces = [class_type("p.Other")], cause = "value",
                     members = [method("m", t, params = [arg], annotations = [a],
                                       access = "private", static = True, final = True,
                                       abstract = False, type_params = [tp], cause = "value")]),
        nested_class("I", kind = "interface", abstract = True, interfaces = [class_type("p.Other")]),
        enum_constant("E", cause = "value"),
    ]
"#,
    );
    let output = extension.members(&cls).unwrap();
    let int = Type::Primitive("int".into());
    let class_ty = |name: &str| Type::Class {
        name: name.into(),
        args: vec![],
        nullable: Nullness::Unknown,
    };
    let ann = AnnotationDecl {
        name: "p.A".into(),
        qualified_name: None,
        values: vec![],
    };
    let annotation_list = vec![ann];
    let param_list = vec![ParamOut {
        name: "x".into(),
        ty: int.clone(),
        annotations: annotation_list.clone(),
    }];
    let type_params = vec![TypeParamDecl {
        name: "T".into(),
        bounds: vec![class_ty("p.Bound")],
    }];
    assert_eq!(
        output.members,
        [
            Member::Constructor(ConstructorOut {
                params: param_list.clone(),
                access: Access::Protected,
                annotations: annotation_list.clone(),
                cause: Some("value".into()),
                assigns: Some(vec!["value".into()]),
                origin: Some("p.A".into()),
            }),
            Member::NestedClass(NestedClassOut {
                name: "Nested".into(),
                kind: NestedKind::Class,
                access: Access::Package,
                is_static: false,
                is_final: true,
                is_abstract: false,
                type_params: type_params.clone(),
                superclass: Some(class_ty("p.Parent")),
                interfaces: vec![class_ty("p.Other")],
                annotations: annotation_list.clone(),
                cause: Some("value".into()),
                members: vec![Member::Method(MethodOut {
                    name: "m".into(),
                    returns: int,
                    params: param_list,
                    access: Access::Private,
                    is_static: true,
                    is_final: true,
                    is_abstract: false,
                    type_params,
                    annotations: annotation_list,
                    cause: Some("value".into()),
                })],
            }),
            Member::NestedClass(NestedClassOut {
                name: "I".into(),
                kind: NestedKind::Interface,
                members: vec![],
                access: Access::Public,
                is_static: true,
                is_final: false,
                is_abstract: true,
                type_params: vec![],
                superclass: None,
                interfaces: vec![class_ty("p.Other")],
                annotations: vec![],
                cause: None,
            }),
            Member::EnumConstant(EnumConstantOut {
                name: "E".into(),
                cause: Some("value".into())
            }),
        ]
    );
}

#[test]
fn optional_fact_fields_preserve_legacy_forms_and_nonempty_lists() {
    let cls = class("C", vec![], vec![]);
    let extension = plugin(
        r#"
    t = class_type("p.T")
    return [
        struct(fact = "modify", slot = None, access = None, static = False, final = False, type = None, annotations = []),
        sneaky_throws(7, types = [t]),
        extension_methods([t], suppress_base_methods = False),
        delegate("field", types = [t]),
    ]
"#,
    );
    let t = Type::Class {
        name: "p.T".into(),
        args: vec![],
        nullable: Nullness::Unknown,
    };
    assert_eq!(
        extension.members(&cls).unwrap().facts,
        [
            Fact::Modify {
                modality: None,
                slot: None,
                access: None,
                is_static: Some(false),
                is_final: Some(false),
                ty: None,
                annotations: vec![]
            },
            Fact::SneakyThrows {
                slot: 7,
                types: vec![t.clone()]
            },
            Fact::ExtensionMethods {
                types: vec![t.clone()],
                suppress_base_methods: false
            },
            Fact::Delegate {
                field: "field".into(),
                types: vec![t],
                excludes: vec![]
            },
        ]
    );
    // Missing modality has a backward-compatible default. Other required
    // fields are still mandatory, even when their values may be None.
    let missing = plugin(
        r#"    return [struct(fact = "modify", slot = None, static = False, final = False, type = None, annotations = [])]"#,
    );
    assert!(
        matches!(missing.members(&cls), Err(PluginFailure::Invalid(error)) if error.contains("has no `access`"))
    );
}

#[test]
fn kotlin_identifier_validation_handles_underscores_and_unicode() {
    let cls = class("C", vec![], vec![]);
    for name in ["_a", "α2", "é", "default"] {
        let extension = plugin(&format!(
            "    return [property(\"{name}\", primitive_type(\"int\")), synthesize_object(\"{name}\")]"
        ));
        let output = extension.members(&cls).unwrap();
        assert!(
            matches!(&output.members[..], [Member::Property(property)] if property.name == name)
        );
        assert!(
            matches!(&output.facts[..], [Fact::SynthesizeObject { name: found, .. }] if found == name)
        );
    }
    for name in ["", "_", "__", "2a", "$a", "when", "a-b"] {
        for constructor in [
            format!("property(\"{name}\", primitive_type(\"int\"))"),
            format!("synthesize_object(\"{name}\")"),
        ] {
            let extension = plugin(&format!("    return [{constructor}]"));
            assert!(
                matches!(extension.members(&cls), Err(PluginFailure::Invalid(error)) if error.contains("Kotlin identifier")),
                "{constructor}"
            );
        }
    }
}
