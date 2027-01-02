// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::panic::{AssertUnwindSafe, resume_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use salsa::Setter;
use vlie_extension_abi as api;
use vlie_salsa::{ExtensionConfigFile, ExtensionConfigFiles, TestDb};

use vlie_extension_declarations::api_model::{api_type, class_decl};
use vlie_item_tree::item_tree::{
    ClassItem, ClassKind, Item, ItemTree, MemberItem, Name, Nullability, PrimitiveType, TypeRef,
};
use vlie_item_tree::queries::item_tree;

use vlie_extension_declarations::extensions::config::{file_context, is_within};
use vlie_extension_declarations::extensions::*;

fn class<'a>(tree: &'a ItemTree, name: &str) -> &'a ClassItem {
    tree.items
        .iter()
        .find_map(|item| match item {
            Item::Class(c) if c.name.as_ref().is_some_and(|n| n.as_str() == name) => Some(c),
            _ => None,
        })
        .unwrap()
}

fn extension_info(id: &str, annotations: &[&str]) -> api::ExtensionInfo {
    api::ExtensionInfo {
        id: id.into(),
        content_hash: [1; 32],
        referenced_names: annotations.iter().map(|&name| name.into()).collect(),
        processor: None,
        annotations: annotations.iter().map(|&name| name.into()).collect(),
        local_types: Vec::new(),
        helpers: Vec::new(),
        stripped_elements: Vec::new(),
        sneaky_throws_annotations: Vec::new(),
        config_files: Vec::new(),
        config_import: None,
    }
}

struct StaticHost {
    info: Vec<api::ExtensionInfo>,
    results: Vec<Result<api::PluginOutput, api::CallError>>,
}

impl api::ExtensionHost for StaticHost {
    fn extensions(&self) -> &[api::ExtensionInfo] {
        &self.info
    }

    fn evaluate(
        &self,
        id: &str,
        _class: &api::ClassDecl,
        _cancelled: &dyn Fn() -> bool,
    ) -> Result<api::PluginOutput, api::CallError> {
        let index = self.info.iter().position(|e| e.id == id).unwrap();
        self.results[index].clone()
    }
}

struct CancellingHost {
    info: [api::ExtensionInfo; 1],
    cancelled: AtomicBool,
}

impl api::ExtensionHost for CancellingHost {
    fn extensions(&self) -> &[api::ExtensionInfo] {
        &self.info
    }

    fn evaluate(
        &self,
        _id: &str,
        _class: &api::ClassDecl,
        _cancelled: &dyn Fn() -> bool,
    ) -> Result<api::PluginOutput, api::CallError> {
        if self.cancelled.swap(false, Ordering::Relaxed) {
            resume_unwind(Box::new(salsa::Cancelled::Local));
        }
        Ok(api::PluginOutput::default())
    }
}

/// The host's cancellation interrupts the query and is never recorded as
/// a plugin failure. Retrying evaluates the class again.
#[test]
fn host_cancellation_propagates_through_declarations() {
    let (mut db, file) = TestDb::single_java("@p.Gen class C {}");
    let host = Arc::new(CancellingHost {
        info: [extension_info("cancel", &["p.Gen"])],
        cancelled: AtomicBool::new(true),
    });
    db.db_mut()
        .set_extension_host(host, Default::default(), Default::default());
    let result = salsa::Cancelled::catch(AssertUnwindSafe(|| java_declarations(db.db(), file)));
    assert!(matches!(result, Err(salsa::Cancelled::Local)));
    let declarations = java_declarations(db.db(), file);
    assert!(declarations.failures().is_empty());
    assert!(Arc::ptr_eq(&declarations.tree, item_tree(db.db(), file)));
}

#[test]
fn record_cause_annotations_match_class_annotations_not_synthetic_field() {
    let (mut db, file) = TestDb::single_java("@p.Gen record R(@p.Comp int x) {}");
    let output = api::PluginOutput {
        members: Vec::new(),
        facts: vec![
            api::Fact::Report {
                message: "on record".into(),
                cause: None,
                error: false,
                slot: None,
                annotation: Some("p.Gen".into()),
            },
            api::Fact::Report {
                message: "on component".into(),
                cause: Some("x".into()),
                error: false,
                slot: None,
                annotation: Some("p.Comp".into()),
            },
        ],
    };
    let host = Arc::new(StaticHost {
        info: vec![extension_info("rec", &["p.Gen", "p.Comp"])],
        results: vec![Ok(output)],
    });
    db.db_mut()
        .set_extension_host(host, Default::default(), Default::default());
    let declarations = java_declarations(db.db(), file);
    assert!(
        declarations.failures().is_empty(),
        "unexpected failures: {:?}",
        declarations.failures()
    );
    assert_eq!(declarations.reports().len(), 2);
    assert_eq!(declarations.reports()[0].message, "on record");
    assert_eq!(declarations.reports()[0].annotation, Some(0));
    assert_eq!(declarations.reports()[1].message, "on component");
    assert_eq!(declarations.reports()[1].annotation, Some(0));
}

#[test]
fn nested_class_merge_preserves_distinct_parameter_overloads_and_checks_kind() {
    let (mut db, file) = TestDb::single_java(concat!(
        "@p.Gen class C {\n",
        "    static class Builder {\n",
        "        void foo(int a) {}\n",
        "    }\n",
        "    interface Other {}\n",
        "}\n",
    ));
    let method = |name: &str, param_ty: Option<api::Type>| {
        api::Member::Method(api::MethodOut {
            name: name.into(),
            returns: api::Type::Primitive("void".into()),
            params: param_ty
                .into_iter()
                .map(|ty| api::ParamOut {
                    name: "v".into(),
                    ty,
                    annotations: Vec::new(),
                })
                .collect(),
            access: api::Access::Public,
            is_static: false,
            is_final: false,
            is_abstract: false,
            type_params: Vec::new(),
            annotations: Vec::new(),
            cause: None,
        })
    };
    let output = api::PluginOutput {
        members: vec![
            api::Member::NestedClass(api::NestedClassOut {
                name: "Builder".into(),
                kind: api::NestedKind::Class,
                members: vec![
                    method("foo", Some(api::Type::Primitive("int".into()))),
                    method(
                        "foo",
                        Some(api::Type::Class {
                            name: "String".into(),
                            args: Vec::new(),
                            nullable: api::Nullness::Unknown,
                        }),
                    ),
                ],
                access: api::Access::Public,
                is_static: true,
                is_final: false,
                is_abstract: false,
                type_params: Vec::new(),
                superclass: None,
                interfaces: Vec::new(),
                annotations: Vec::new(),
                cause: None,
            }),
            api::Member::NestedClass(api::NestedClassOut {
                name: "Other".into(),
                kind: api::NestedKind::Class,
                members: vec![method("bar", None)],
                access: api::Access::Public,
                is_static: true,
                is_final: false,
                is_abstract: false,
                type_params: Vec::new(),
                superclass: None,
                interfaces: Vec::new(),
                annotations: Vec::new(),
                cause: None,
            }),
        ],
        facts: Vec::new(),
    };
    let host = Arc::new(StaticHost {
        info: vec![extension_info("merge", &["p.Gen"])],
        results: vec![Ok(output)],
    });
    db.db_mut()
        .set_extension_host(host, Default::default(), Default::default());
    let declarations = java_declarations(db.db(), file);
    assert!(declarations.failures().is_empty());
    let c = class(&declarations.tree, "C");
    let builder = c
        .members
        .iter()
        .find_map(|m| match m {
            MemberItem::Nested(n)
                if n.name
                    .as_ref()
                    .is_some_and(|name| name.as_str() == "Builder") =>
            {
                Some(n)
            }
            _ => None,
        })
        .unwrap();
    let foos: Vec<_> = builder
        .members
        .iter()
        .filter_map(|m| match m {
            MemberItem::Method(f) if f.name.as_str() == "foo" => Some(&f.params[0].type_ref),
            _ => None,
        })
        .collect();
    assert_eq!(foos.len(), 2);
    assert_eq!(foos[0], &TypeRef::Primitive(PrimitiveType::Int));
    assert!(matches!(foos[1], TypeRef::Named { name, .. } if name.as_str() == "String"));

    let other_interface = c
        .members
        .iter()
        .find_map(|m| match m {
            MemberItem::Nested(n)
                if n.kind == ClassKind::Interface
                    && n.name.as_ref().is_some_and(|name| name.as_str() == "Other") =>
            {
                Some(n)
            }
            _ => None,
        })
        .unwrap();
    assert!(
        other_interface.members.is_empty(),
        "class members must not merge into an interface of the same name"
    );
    let other_class = c
        .members
        .iter()
        .find_map(|m| match m {
            MemberItem::Nested(n)
                if n.kind == ClassKind::Class
                    && n.name.as_ref().is_some_and(|name| name.as_str() == "Other") =>
            {
                Some(n)
            }
            _ => None,
        })
        .unwrap();
    assert_eq!(other_class.members.len(), 1);
}

#[test]
fn modify_rejects_conflicting_abstract_and_final_modifiers() {
    let (mut db, file) = TestDb::single_java("@p.Gen abstract class C { abstract void m(); }");
    let class_conflict = api::PluginOutput {
        members: Vec::new(),
        facts: vec![api::Fact::Modify {
            slot: None,
            modality: None,
            access: None,
            is_static: None,
            is_final: Some(true),
            ty: None,
            annotations: Vec::new(),
        }],
    };
    let host = Arc::new(StaticHost {
        info: vec![extension_info("bad-class", &["p.Gen"])],
        results: vec![Ok(class_conflict)],
    });
    db.db_mut()
        .set_extension_host(host, Default::default(), Default::default());
    let declarations = java_declarations(db.db(), file);
    assert_eq!(declarations.failures().len(), 1);
    assert!(declarations.failures()[0].message.contains("abstract"));

    let method_conflict = api::PluginOutput {
        members: Vec::new(),
        facts: vec![api::Fact::Modify {
            slot: Some(0),
            modality: None,
            access: None,
            is_static: Some(true),
            is_final: None,
            ty: None,
            annotations: Vec::new(),
        }],
    };
    let host = Arc::new(StaticHost {
        info: vec![extension_info("bad-method", &["p.Gen"])],
        results: vec![Ok(method_conflict)],
    });
    db.db_mut()
        .set_extension_host(host, Default::default(), Default::default());
    let declarations = java_declarations(db.db(), file);
    assert_eq!(declarations.failures().len(), 1);
    assert!(declarations.failures()[0].message.contains("abstract"));

    // A second extension reverting a retyped field clears `RetypedField`.
    let (mut db, file) = TestDb::single_java("@p.Gen class D { int x = 1; }");
    let retype = api::PluginOutput {
        members: Vec::new(),
        facts: vec![api::Fact::Modify {
            slot: Some(0),
            modality: None,
            access: None,
            is_static: None,
            is_final: None,
            ty: Some(api::Type::Class {
                name: "String".into(),
                args: Vec::new(),
                nullable: api::Nullness::Unknown,
            }),
            annotations: Vec::new(),
        }],
    };
    let revert = api::PluginOutput {
        members: Vec::new(),
        facts: vec![api::Fact::Modify {
            slot: Some(0),
            modality: None,
            access: None,
            is_static: None,
            is_final: None,
            ty: Some(api::Type::Primitive("int".into())),
            annotations: Vec::new(),
        }],
    };
    let host = Arc::new(StaticHost {
        info: vec![
            extension_info("first", &["p.Gen"]),
            extension_info("second", &["p.Gen"]),
        ],
        results: vec![Ok(retype), Ok(revert)],
    });
    db.db_mut()
        .set_extension_host(host, Default::default(), Default::default());
    let declarations = java_declarations(db.db(), file);
    assert!(declarations.failures().is_empty());
    assert!(declarations.facts().is_empty());
}

#[test]
fn cancelled_error_without_cancelled_revision_reports_failure_without_panicking() {
    let (mut db, file) = TestDb::single_java("@p.Gen class C {}");
    let host = Arc::new(StaticHost {
        info: vec![extension_info("cancel-err", &["p.Gen"])],
        results: vec![Err(api::CallError::Cancelled)],
    });
    db.db_mut()
        .set_extension_host(host, Default::default(), Default::default());
    let declarations = java_declarations(db.db(), file);
    assert_eq!(declarations.failures().len(), 1);
    assert_eq!(declarations.failures()[0].extension, "cancel-err");
    assert_eq!(declarations.failures()[0].class_name, "C");
}

#[test]
fn is_within_handles_trailing_slash_and_root() {
    assert!(is_within("/repo", "/repo/"));
    assert!(is_within("/repo/sub", "/repo/"));
    assert!(is_within("/repo/", "/repo"));
    assert!(!is_within("/repo2", "/repo/"));
    assert!(!is_within("/other", "/repo/"));
    assert!(is_within("", "/"));
    assert!(is_within("/", "/"));
    assert!(is_within("/src", "/"));
    assert!(!is_within("src", "/"));
    assert!(is_within("anything", ""));

    let (mut db, file) = TestDb::single_java("class A {}");
    file.set_path(db.db_mut()).to("/A.java".into());
    let config = ExtensionConfigFiles::new(
        db.db(),
        "/".into(),
        Arc::from([ExtensionConfigFile {
            dir: "".into(),
            name: "lombok.config".into(),
            text: Arc::from("config.stopBubbling = true\n"),
            imports: Box::default(),
        }]),
        Arc::from([]),
    );
    db.db_mut().set_extension_config_files(config);
    let found = extension_config(db.db(), file);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].0, "lombok.config");
    assert_eq!(found[0].1.dir, "");
}

#[test]
fn kotlin_declaration_view_preserves_properties_and_object_kinds() {
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(
        "internal open class C {\n    lateinit var callback: suspend String.(Int) -> Unit\n    companion object {}\n    object Nested {}\n}\n",
    );
    let tree = item_tree(db.db(), file);
    let context = file_context(db.db(), file, tree);
    let view = class_decl(class(tree, "C"), "C", &[], &context);
    assert_eq!(view.access, api::Access::Internal);
    assert_eq!(view.modality, api::Modality::Open);
    let [property] = &view.properties[..] else {
        panic!("expected one property");
    };
    assert!(property.is_var);
    assert!(property.modifiers.iter().any(|m| m == "lateinit"));
    assert!(matches!(
        property.ty,
        Some(api::Type::Function {
            receiver: Some(_),
            suspend: true,
            ..
        })
    ));
    assert!(
        view.nested
            .iter()
            .any(|n| n.kind == api::ClassKind::CompanionObject)
    );
    assert!(view.nested.iter().any(|n| n.kind == api::ClassKind::Object));
}

#[test]
fn declaration_view_respects_implicit_modality() {
    let mut db = TestDb::new();
    let (java, _) = db.add_java(
        "sealed interface S permits C {} final class C implements S {} record R(int n) {} enum E { A } enum ES { A {} }",
    );
    let (kotlin, _) = db.add_kotlin(
        "sealed interface S {\n fun abstractMethod(): Int\n fun concreteMethod() = 1\n val abstractProperty: Int\n val concreteProperty: Int get() = 1\n}\nannotation class KAnnotation\n",
    );
    let tree = item_tree(db.db(), java);
    let context = file_context(db.db(), java, tree);
    assert_eq!(
        class_decl(class(tree, "S"), "S", &[], &context).modality,
        api::Modality::Sealed
    );
    assert_eq!(
        class_decl(class(tree, "R"), "R", &[], &context).modality,
        api::Modality::Final
    );
    assert_eq!(
        class_decl(class(tree, "E"), "E", &[], &context).modality,
        api::Modality::Final
    );
    assert_eq!(
        class_decl(class(tree, "ES"), "ES", &[], &context).modality,
        api::Modality::Sealed
    );
    let tree = item_tree(db.db(), kotlin);
    let context = file_context(db.db(), kotlin, tree);
    let view = class_decl(class(tree, "S"), "S", &[], &context);
    assert_eq!(view.modality, api::Modality::Sealed);
    assert_eq!(
        class_decl(class(tree, "KAnnotation"), "KAnnotation", &[], &context).modality,
        api::Modality::Final
    );
    assert_eq!(
        view.methods.iter().map(|m| m.modality).collect::<Vec<_>>(),
        [api::Modality::Abstract, api::Modality::Open]
    );
    assert!(view.methods[0].returns.is_some());
    assert_eq!(view.methods[1].returns, None);
    assert_eq!(
        view.properties
            .iter()
            .map(|p| p.modality)
            .collect::<Vec<_>>(),
        [api::Modality::Abstract, api::Modality::Open]
    );
}

#[test]
fn kotlin_declaration_view_preserves_source_kinds_and_modifiers() {
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(
        "value class V(val x: Int)\nfun interface F { fun f(): Int }\ndata class D(val x: Int) {\n inner class Inner\n typealias Alias = String\n inline fun String.extension() = length\n operator fun plus(other: D) = this\n infix fun combine(other: D) = this\n suspend fun run() {}\n companion object { const val N = 1 }\n}\nexpect class E\nactual class A\n",
    );
    let tree = item_tree(db.db(), file);
    let context = file_context(db.db(), file, tree);
    for (name, kind, modifier) in [
        ("V", api::ClassKind::ValueClass, "value"),
        ("F", api::ClassKind::FunInterface, "fun"),
        ("D", api::ClassKind::Class, "data"),
        ("E", api::ClassKind::Class, "expect"),
        ("A", api::ClassKind::Class, "actual"),
    ] {
        let view = class_decl(class(tree, name), name, &[], &context);
        assert_eq!(view.kind, kind);
        if modifier != "fun" {
            assert!(view.modifiers.iter().any(|m| m == modifier));
        }
    }
    let d = class(tree, "D");
    let view = class_decl(d, "D", &[], &context);
    assert!(
        view.nested
            .iter()
            .any(|n| n.kind == api::ClassKind::TypeAlias && n.name == "Alias")
    );
    for (name, modifier) in [
        ("extension", "inline"),
        ("plus", "operator"),
        ("combine", "infix"),
        ("run", "suspend"),
    ] {
        let method = view.methods.iter().find(|m| m.name == name).unwrap();
        assert!(method.modifiers.iter().any(|m| m == modifier));
        if name == "extension" {
            assert!(method.receiver.is_some());
            assert_eq!(method.returns, None);
        }
    }
    let nested = |kind, name: &str| {
        d.members
            .iter()
            .find_map(|member| match member {
                MemberItem::Nested(nested)
                    if nested.kind == kind
                        && nested.name.as_ref().map_or("Companion", Name::as_str) == name =>
                {
                    Some(nested)
                }
                _ => None,
            })
            .unwrap()
    };
    let inner = class_decl(nested(ClassKind::Class, "Inner"), "Inner", &[], &context);
    assert!(inner.modifiers.iter().any(|m| m == "inner"));
    let companion = class_decl(
        nested(ClassKind::CompanionObject, "Companion"),
        "Companion",
        &[],
        &context,
    );
    assert!(
        companion
            .properties
            .iter()
            .any(|p| p.modifiers.iter().any(|m| m == "const"))
    );
}

#[test]
fn context_function_type_is_not_reported_as_a_different_function_type() {
    let ty = TypeRef::Function {
        context: vec![TypeRef::Error].into_boxed_slice(),
        receiver: None,
        params: Box::default(),
        ret: Box::new(TypeRef::Error),
        suspend: false,
        nullable: Nullability::Unknown,
    };
    assert_eq!(api_type(&ty), api::Type::Other);
}

#[test]
fn extension_config_flattens_deep_chain_diamond_and_cycle_iteratively() {
    let (mut db, file) = TestDb::single_java("class A {}");
    file.set_path(db.db_mut()).to("/repo/src/A.java".into());

    // Deep chain of 1,200 imported configs: root -> c0 -> c1 -> ... -> c1199.
    let depth = 1_200usize;
    let mut imported = Vec::with_capacity(depth);
    for i in 0..depth {
        let next = if i + 1 < depth {
            Box::from([smol_str::format_smolstr!("/repo/cfg/c{}.config", i + 1)])
        } else {
            Box::default()
        };
        imported.push(ExtensionConfigFile {
            dir: "/repo/cfg".into(),
            name: smol_str::format_smolstr!("c{i}.config"),
            text: Arc::from(format!("n={i}")),
            imports: next,
        });
    }
    let root_cfg = ExtensionConfigFile {
        dir: "/repo/src".into(),
        name: "lombok.config".into(),
        text: Arc::from("root=1"),
        imports: Box::from([smol_str::SmolStr::new("/repo/cfg/c0.config")]),
    };
    let configs = ExtensionConfigFiles::new(
        db.db(),
        "/repo".into(),
        Arc::from([root_cfg]),
        Arc::from(imported),
    );
    db.db_mut().set_extension_config_files(configs);
    let found = extension_config(db.db(), file);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].1.imports.len(), depth);
    // Post-order: deepest leaf first, c0 last.
    assert_eq!(found[0].1.imports[0].path, "/repo/cfg/c1199.config");
    assert_eq!(found[0].1.imports[depth - 1].path, "/repo/cfg/c0.config");

    // Diamond + cycle ordering:
    // root imports [a, b]; a imports [b, c]; b imports [root, a]; c imports [].
    // Entry-time DFS order: enter a -> enter b -> skip root, skip a -> emit b ->
    // enter c -> emit c -> emit a -> skip b. Result: [b, c, a].
    let diamond_root = ExtensionConfigFile {
        dir: "/repo/src".into(),
        name: "lombok.config".into(),
        text: Arc::from("root"),
        imports: Box::from([
            smol_str::SmolStr::new("/repo/cfg/a.config"),
            smol_str::SmolStr::new("/repo/cfg/b.config"),
        ]),
    };
    let diamond_imported = vec![
        ExtensionConfigFile {
            dir: "/repo/cfg".into(),
            name: "a.config".into(),
            text: Arc::from("a"),
            imports: Box::from([
                smol_str::SmolStr::new("/repo/cfg/b.config"),
                smol_str::SmolStr::new("/repo/cfg/c.config"),
            ]),
        },
        ExtensionConfigFile {
            dir: "/repo/cfg".into(),
            name: "b.config".into(),
            text: Arc::from("b"),
            imports: Box::from([
                smol_str::SmolStr::new("/repo/src/lombok.config"),
                smol_str::SmolStr::new("/repo/cfg/a.config"),
            ]),
        },
        ExtensionConfigFile {
            dir: "/repo/cfg".into(),
            name: "c.config".into(),
            text: Arc::from("c"),
            imports: Box::default(),
        },
    ];
    let configs = ExtensionConfigFiles::new(
        db.db(),
        "/repo".into(),
        Arc::from([diamond_root]),
        Arc::from(diamond_imported),
    );
    db.db_mut().set_extension_config_files(configs);
    let found = extension_config(db.db(), file);
    let order: Vec<&str> = found[0].1.imports.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(
        order,
        vec![
            "/repo/cfg/b.config",
            "/repo/cfg/c.config",
            "/repo/cfg/a.config",
        ]
    );
}

#[test]
fn plugin_outputs_prefilter_skips_unannotated_files_and_classes() {
    // 1. Unannotated file does zero file_context and zero class_decl work.
    let (mut db, plain_file) = TestDb::single_java("class A {} class B {} class C {}");
    let host = Arc::new(StaticHost {
        info: vec![extension_info("ext", &["p.Gen"])],
        results: vec![Ok(api::PluginOutput::default())],
    });
    db.db_mut()
        .set_extension_host(host, Default::default(), Default::default());
    reset_prefilter_counters();
    let _ = java_declarations(db.db(), plain_file);
    assert_eq!(prefilter_counters(), (0, 0));

    // 2. One annotated class + 5 unannotated classes does 1 file_context and 1 class_decl.
    let (mut db, mixed_file) = TestDb::single_java(
        "@p.Gen class A {} class B {} class C {} class D {} class E {} class F {}",
    );
    let host = Arc::new(StaticHost {
        info: vec![extension_info("ext", &["p.Gen"])],
        results: vec![Ok(api::PluginOutput::default())],
    });
    db.db_mut()
        .set_extension_host(host, Default::default(), Default::default());
    reset_prefilter_counters();
    let _ = java_declarations(db.db(), mixed_file);
    assert_eq!(prefilter_counters(), (1, 1));

    // 3. File with matching config builds class_decl for all classes.
    let (mut db, cfg_file) = TestDb::single_java("class A {} class B {} class C {} class D {}");
    cfg_file.set_path(db.db_mut()).to("/repo/src/A.java".into());
    let mut info = extension_info("ext", &["p.Gen"]);
    info.config_files = vec!["lombok.config".into()];
    let host = Arc::new(StaticHost {
        info: vec![info],
        results: vec![Ok(api::PluginOutput::default())],
    });
    db.db_mut()
        .set_extension_host(host, Default::default(), Default::default());
    let configs = ExtensionConfigFiles::new(
        db.db(),
        "/repo".into(),
        Arc::from([ExtensionConfigFile {
            dir: "/repo/src".into(),
            name: "lombok.config".into(),
            text: Arc::from("lombok.any = true\n"),
            imports: Box::default(),
        }]),
        Arc::from([]),
    );
    db.db_mut().set_extension_config_files(configs);
    reset_prefilter_counters();
    let _ = java_declarations(db.db(), cfg_file);
    assert_eq!(prefilter_counters(), (1, 4));
}

#[test]
fn default_constructor_detection_is_specific_to_java_classes() {
    use vlie_declaration_types::ItemLoc;
    let (mut java, java_file) =
        TestDb::single_java("class A {} class B { B() {} } interface C {} enum E { X }");
    java.seal_workspace();
    assert!(has_default_constructor(
        java.db(),
        java_file,
        &ItemLoc::top_level(0)
    ));
    for index in [1, 2, 3, 4] {
        assert!(!has_default_constructor(
            java.db(),
            java_file,
            &ItemLoc::top_level(index)
        ));
    }
    let (mut kotlin, kotlin_file) = TestDb::single_kotlin("class A; class B(val x: Int)");
    kotlin.seal_workspace();
    for index in [0, 1] {
        assert!(!has_default_constructor(
            kotlin.db(),
            kotlin_file,
            &ItemLoc::top_level(index)
        ));
    }
}

#[test]
fn plugin_constructors_replace_the_java_default_constructor() {
    use vlie_declaration_types::ItemLoc;
    use vlie_test_mocks::MockExtensionHost;
    let (mut fixture, file) = TestDb::single_java("@p.Gen class C { final int x; }");
    fixture.seal_workspace();
    let loc = ItemLoc::top_level(0);
    assert!(has_default_constructor(fixture.db(), file, &loc));
    let host = Arc::new(MockExtensionHost::new(vec![extension_info(
        "generate",
        &["p.Gen"],
    )]));
    host.script(
        "generate",
        "C",
        Ok(api::PluginOutput {
            members: vec![api::Member::Constructor(api::ConstructorOut {
                params: Vec::new(),
                access: api::Access::Public,
                annotations: Vec::new(),
                cause: None,
                assigns: Some(vec!["x".into()]),
                origin: Some("p.Gen".into()),
            })],
            facts: Vec::new(),
        }),
    );
    fixture
        .db_mut()
        .set_extension_host(host.clone(), Default::default(), Default::default());
    assert!(!has_default_constructor(fixture.db(), file, &loc));
    assert_eq!(
        host.recorded_calls(),
        [("generate".to_owned(), "C".to_owned())]
    );
}
