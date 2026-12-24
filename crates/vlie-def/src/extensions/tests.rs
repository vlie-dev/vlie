// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use vlie_salsa::{ExtensionOrigin, ExtensionSet, ExtensionSource, TestDb};

use super::*;

fn bundled_sources() -> Arc<[ExtensionSource]> {
    vlie_starlark::BUNDLED
        .iter()
        .map(|b| ExtensionSource {
            origin: ExtensionOrigin::Bundled,
            manifest: Arc::from(b.manifest),
            entry: Arc::from(b.entry),
        })
        .collect()
}

fn set(db: &mut TestDb, sources: Arc<[ExtensionSource]>, enable: &[&str], disable: &[&str]) {
    let enable: BTreeSet<SmolStr> = enable.iter().copied().map(SmolStr::new).collect();
    let disable: BTreeSet<SmolStr> = disable.iter().copied().map(SmolStr::new).collect();
    let set = ExtensionSet::new(db.db(), sources, enable, disable);
    db.db_mut().set_extension_set(set);
}

fn class<'a>(tree: &'a ItemTree, name: &str) -> &'a ClassItem {
    tree.items
        .iter()
        .find_map(|item| match item {
            Item::Class(c) if c.name.as_ref().is_some_and(|n| n.as_str() == name) => Some(c),
            _ => None,
        })
        .unwrap()
}

fn names(class: &ClassItem) -> Vec<String> {
    class
        .members
        .iter()
        .map(|m| match m {
            MemberItem::Method(f) => format!("{}/{}", f.name, f.params.len()),
            MemberItem::Field(f) => format!("field {}", f.name),
            MemberItem::Constructor(c) => format!("<init>/{}", c.params.len()),
            MemberItem::Nested(c) => format!("class {}", c.name.as_ref().unwrap()),
            _ => "other".into(),
        })
        .collect()
}

const GETTER: &str = "package p;\nimport lombok.Getter;\n@Getter\npublic class C {\n    private int count;\n    private boolean on;\n    public void m() {}\n}\n";

#[test]
fn an_enabled_plugin_appends_its_members_after_the_source_members() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java(GETTER);
    set(&mut db, bundled_sources(), &["lombok"], &[]);
    let decls = java_declarations(db.db(), file);
    let c = class(&decls.tree, "C");
    assert_eq!(
        names(c),
        ["field count", "field on", "m/0", "getCount/0", "isOn/0"]
    );
    let MemberItem::Field(count) = &c.members[0] else {
        panic!()
    };
    let getter = decls.synthetic(&ItemLoc::top_level(0), 3).unwrap();
    assert_eq!(getter.extension, "lombok");
    // Go to definition on `getCount()` lands on the field (REQ-1449).
    assert_eq!(getter.cause, count.ast_id);
    let MemberItem::Method(m) = &c.members[3] else {
        panic!()
    };
    assert_eq!(m.ast_id, count.ast_id);
    assert!(decls.synthetic(&ItemLoc::top_level(0), 2).is_none());
}

/// ADR-0862 step 4: a plugin that changes one class of a file copies that
/// class only, so the class it leaves alone stays the item tree's own, and
/// each appended member is found by its class and slot whatever the class's
/// place in the file.
#[test]
fn a_plugin_copies_only_the_class_it_changes() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java(
        "package p;\nimport lombok.Getter;\nclass Plain { int n; }\n@Getter\nclass C {\n    private int count;\n    @Getter static class Inner { private int depth; }\n}\n",
    );
    set(&mut db, bundled_sources(), &["lombok"], &[]);
    let decls = java_declarations(db.db(), file);
    let base = crate::queries::item_tree(db.db(), file);
    let (Item::Class(plain), Item::Class(base_plain)) = (&decls.tree.items[0], &base.items[0])
    else {
        panic!("the first item must be the class `Plain`")
    };
    assert!(Arc::ptr_eq(plain, base_plain));
    let (Item::Class(c), Item::Class(base_c)) = (&decls.tree.items[1], &base.items[1]) else {
        panic!("the second item must be the class `C`")
    };
    assert!(!Arc::ptr_eq(c, base_c));

    let c_getter = decls.synthetic(&ItemLoc::top_level(1), 2).unwrap();
    assert_eq!(c_getter.extension, "lombok");
    let inner_getter = decls
        .synthetic(&ItemLoc::top_level(1).nested(1), 1)
        .unwrap();
    assert_eq!(inner_getter.extension, "lombok");
    assert!(decls.synthetic(&ItemLoc::top_level(0), 1).is_none());
}

/// A plugin that applies to a class but adds and changes nothing, such as
/// `@Getter` on a class with no field, leaves the class shared with the item
/// tree.
#[test]
fn a_plugin_that_changes_nothing_leaves_its_class_shared() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java("package p;\nimport lombok.Getter;\n@Getter\nclass Empty {}\n");
    set(&mut db, bundled_sources(), &["lombok"], &[]);
    let decls = java_declarations(db.db(), file);
    let base = crate::queries::item_tree(db.db(), file);
    let (Item::Class(empty), Item::Class(base_empty)) = (&decls.tree.items[0], &base.items[0])
    else {
        panic!("the first item must be the class `Empty`")
    };
    assert!(Arc::ptr_eq(empty, base_empty));
}

#[test]
fn a_compilation_without_the_processor_gets_nothing() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java(GETTER);
    set(&mut db, bundled_sources(), &[], &[]);
    let decls = java_declarations(db.db(), file);
    assert_eq!(
        names(class(&decls.tree, "C")),
        ["field count", "field on", "m/0"]
    );
    assert!(Arc::ptr_eq(&decls.tree, item_tree(db.db(), file)));
}

#[test]
fn disable_wins_over_enable() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java(GETTER);
    set(&mut db, bundled_sources(), &["lombok"], &["lombok"]);
    assert_eq!(
        names(class(&java_declarations(db.db(), file).tree, "C")),
        ["field count", "field on", "m/0"]
    );
}

#[test]
fn a_kotlin_file_is_never_extended() {
    let mut db = TestDb::new();
    let (file, _) =
        db.add_kotlin("package p\nimport lombok.Getter\n@Getter class C(val count: Int)\n");
    set(&mut db, bundled_sources(), &["lombok"], &[]);
    assert!(Arc::ptr_eq(
        source_declarations(db.db(), file),
        item_tree(db.db(), file)
    ));
}

#[test]
fn a_nested_value_builder_gets_its_builder_and_getters() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java(
        "package p;\n@lombok.Value\n@lombok.Builder\npublic class Outer {\n    String name;\n    @lombok.Value @lombok.Builder\n    public static class Entry {\n        String name;\n        int major;\n    }\n}\n",
    );
    set(&mut db, bundled_sources(), &["lombok"], &[]);
    let decls = java_declarations(db.db(), file);
    let outer = class(&decls.tree, "Outer");
    let entry = outer
        .members
        .iter()
        .find_map(|m| match m {
            MemberItem::Nested(c) if c.name.as_ref().is_some_and(|n| n.as_str() == "Entry") => {
                Some(c)
            }
            _ => None,
        })
        .unwrap();
    let entry_names = names(entry);
    assert!(
        entry_names.contains(&"getName/0".to_string()),
        "{entry_names:?}"
    );
    assert!(
        entry_names.contains(&"builder/0".to_string()),
        "{entry_names:?}"
    );
    assert!(
        entry_names.contains(&"class EntryBuilder".to_string()),
        "{entry_names:?}"
    );
}

const FAILING: &str = r#"
[extension]
id = "broken"
version = "0.1.0"
api = ">=1.0, <2.0"
kinds = ["plugin"]

[plugin]
entry = "broken.star"

[enable]
always = true
"#;

#[test]
fn a_failing_plugin_adds_nothing_and_records_its_failure() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java("package p;\n@q.Gen\npublic class C {\n    int a;\n}\n");
    let sources: Arc<[ExtensionSource]> = Arc::from(vec![ExtensionSource {
        origin: ExtensionOrigin::Bundled,
        manifest: Arc::from(FAILING),
        entry: Arc::from(
            "def _members(cls):\n    fail(\"no\")\n\nPLUGIN = plugin(annotations = [\"q.Gen\"], members = _members)\n",
        ),
    }]);
    set(&mut db, sources, &[], &[]);
    let decls = java_declarations(db.db(), file);
    assert_eq!(names(class(&decls.tree, "C")), ["field a"]);
    let [failure] = decls.failures() else {
        panic!("{:?}", decls.failures());
    };
    assert_eq!(failure.extension, "broken");
    assert_eq!(failure.class_name, "C");
    assert!(failure.message.contains("no"));
}

/// Calls `in_the_loop` once, when a plugin is inside a long loop. Inside one
/// the only events are its cancellation checks, so a long unbroken run of
/// them is that loop and not the query around it.
fn event_in_plugin_loop(
    in_the_loop: impl Fn() + Send + Sync + 'static,
    other: impl Fn(&salsa::EventKind) + Send + Sync + 'static,
) -> TestDb {
    const CHECKS_IN_THE_LOOP: usize = 40;
    let armed = AtomicBool::new(true);
    let checks = AtomicUsize::new(0);
    TestDb::with_event_hook(move |event| {
        if !matches!(event.kind, salsa::EventKind::WillCheckCancellation) {
            checks.store(0, Ordering::Relaxed);
            other(&event.kind);
        } else if checks.fetch_add(1, Ordering::Relaxed) == CHECKS_IN_THE_LOOP
            && armed.swap(false, Ordering::Relaxed)
        {
            in_the_loop();
        }
    })
}

/// A plugin that loops for 80 checks and then adds `made()`.
fn looping_plugin() -> Arc<[ExtensionSource]> {
    always_plugin(
        "    x = [0 for i in range(80000) if False]\n    \
         return [method(\"made\", primitive_type(\"void\"))]",
    )
}

const LOOPED: &str = "package p;\n@q.Gen\npublic class C {}\n";
const EDITED: &str = "package p;\n@q.Gen\npublic class C { int a; }\n";

/// The next revision after a cancelled run calls the plugin again, and holds
/// no failure from the run before.
fn assert_the_plugin_runs_again(db: &mut TestDb, file: vlie_salsa::SourceFile) {
    db.set_file_text(file, EDITED);
    let decls = java_declarations(db.db(), file);
    assert!(decls.failures().is_empty(), "{:?}", decls.failures());
    assert_eq!(names(class(&decls.tree, "C")), ["field a", "made/0"]);
}

/// A local cancellation that arrives while a plugin runs stops the call and
/// unwinds the query, so no `J33058` is memoized (REQ-1402).
#[test]
fn a_cancelled_plugin_call_is_not_memoized_as_a_failure() {
    let token = Arc::new(OnceLock::<salsa::CancellationToken>::new());
    let mut db = event_in_plugin_loop(
        {
            let token = token.clone();
            move || {
                if let Some(token) = token.get() {
                    token.cancel();
                }
            }
        },
        |_| {},
    );
    let (file, _) = db.add_java(LOOPED);
    set(&mut db, looping_plugin(), &[], &[]);
    token
        .set(salsa::Database::cancellation_token(db.db()))
        .expect("set once");

    // Unwind safety: a cancellation is the one unwind Salsa leaves the
    // database usable after, and the next revision is what this checks.
    let cancelled = salsa::Cancelled::catch(AssertUnwindSafe(|| {
        java_declarations(db.db(), file).failures().to_vec()
    }));
    assert!(
        matches!(cancelled, Err(salsa::Cancelled::Local)),
        "{cancelled:?}"
    );
    assert_the_plugin_runs_again(&mut db, file);
}

/// A write that waits on a running plugin call stops it: the query unwinds
/// for the pending write, and the written revision calls the plugin again.
#[test]
fn a_pending_write_stops_an_in_flight_plugin_call() {
    let (in_loop, entered) = std::sync::mpsc::channel();
    let flagged = Arc::new(AtomicBool::new(false));
    let mut db = event_in_plugin_loop(
        {
            let flagged = flagged.clone();
            move || {
                // Hold the call here until the writer has set Salsa's flag,
                // so the plugin's next check sees it.
                flagged.store(false, Ordering::SeqCst);
                in_loop.send(()).expect("the test waits for the loop");
                while !flagged.load(Ordering::SeqCst) {
                    std::thread::yield_now();
                }
            }
        },
        move |kind| {
            if matches!(kind, salsa::EventKind::DidSetCancellationFlag) {
                flagged.store(true, Ordering::SeqCst);
            }
        },
    );
    let (file, _) = db.add_java(LOOPED);
    set(&mut db, looping_plugin(), &[], &[]);

    let snapshot = db.db().clone();
    let reader = std::thread::spawn(move || {
        // Unwind safety: the snapshot is dropped with the closure.
        salsa::Cancelled::catch(AssertUnwindSafe(|| {
            java_declarations(&snapshot, file).failures().to_vec()
        }))
    });
    entered
        .recv_timeout(std::time::Duration::from_secs(60))
        .expect("the plugin reaches its loop");
    // Blocks until the reader has unwound and dropped its snapshot.
    assert_the_plugin_runs_again(&mut db, file);
    let cancelled = reader.join().expect("the reader doesn't panic");
    assert!(
        matches!(cancelled, Err(salsa::Cancelled::PendingWrite)),
        "{cancelled:?}"
    );
}

fn always_plugin(body: &str) -> Arc<[ExtensionSource]> {
    let manifest = FAILING.replace(
        "entry = \"broken.star\"",
        "entry = \"broken.star\"\nconfig = [\"gen.config\"]",
    );
    Arc::from(vec![ExtensionSource {
        origin: ExtensionOrigin::Bundled,
        manifest: Arc::from(manifest),
        entry: Arc::from(format!(
            "def _members(cls):\n{body}\n\nPLUGIN = plugin(annotations = [\"q.Gen\"], members = _members)\n"
        )),
    }])
}

#[test]
fn a_plugin_can_restate_a_nullable_array_field_type() {
    let mut db = TestDb::new();
    let (file, _) =
        db.add_java("@q.Gen class C { @javax.annotation.Nullable String[] values = {}; }");
    let body =
        "    return [modify(slot = cls.fields[0].slot, type = cls.fields[0].type, final = True)]";
    set(&mut db, always_plugin(body), &[], &[]);
    let decls = java_declarations(db.db(), file);
    let MemberItem::Field(field) = &class(&decls.tree, "C").members[0] else {
        panic!("expected the original field")
    };
    assert!(matches!(
        field.type_ref,
        TypeRef::Array {
            nullable: vlie_types::Nullability::Nullable,
            ..
        }
    ));
    assert!(field.has_initializer);
    assert!(field.modifiers.contains(Modifiers::FINAL));
    assert!(
        !decls
            .facts_of(&ItemLoc::top_level(0))
            .any(|fact| { matches!(fact, ClassFact::RetypedField { .. }) })
    );
}

#[test]
fn a_plugin_changes_modifiers_in_place_and_states_facts() {
    let mut db = TestDb::new();
    let (file, _) =
        db.add_java("package p;\n@q.Gen\npublic class C {\n    int a;\n    void run() {}\n}\n");
    let body = "    return [modify(final = True), \
                modify(slot = cls.fields[0].slot, access = \"private\", final = True), \
                modify(slot = cls.methods[0].slot, static = True), \
                sneaky_throws(cls.methods[0].slot), \
                extension_methods([class_type(\"Ext\")]), \
                delegate(\"a\"), report(\"flagged\", cause = \"a\")]";
    set(&mut db, always_plugin(body), &[], &[]);
    let decls = java_declarations(db.db(), file);
    let c = class(&decls.tree, "C");
    assert!(c.modifiers.contains(Modifiers::FINAL));
    let MemberItem::Field(a) = &c.members[0] else {
        panic!()
    };
    assert_eq!(a.visibility, Visibility::Private);
    assert!(a.modifiers.contains(Modifiers::FINAL));
    let MemberItem::Method(run) = &c.members[1] else {
        panic!()
    };
    // The source member keeps its slot and its declaration (REQ-1470).
    assert!(run.modifiers.contains(Modifiers::STATIC));
    assert_eq!(names(c), ["field a", "run/0"]);
    let facts: Vec<_> = decls.facts_of(&ItemLoc::top_level(0)).collect();
    assert!(matches!(facts[0], ClassFact::SneakyThrows { slot: 1, types } if types.is_empty()));
    assert!(matches!(
        facts[1],
        ClassFact::ExtensionMethods { types, suppress_base_methods: true } if types.len() == 1
    ));
    assert!(matches!(
        facts[2],
        ClassFact::Delegate { field_slot: 0, .. }
    ));
    let [report] = decls.reports() else {
        panic!("{:?}", decls.reports());
    };
    assert_eq!(report.at, a.ast_id);
    assert!(report.error);
}

#[test]
fn an_invalid_fact_leaves_the_class_unchanged() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java("package p;\n@q.Gen\npublic class C {\n    int a;\n}\n");
    set(
        &mut db,
        always_plugin("    return [modify(final = True), sneaky_throws(cls.fields[0].slot)]"),
        &[],
        &[],
    );
    let decls = java_declarations(db.db(), file);
    assert!(!class(&decls.tree, "C").modifiers.contains(Modifiers::FINAL));
    assert_eq!(decls.failures().len(), 1);
    assert!(decls.facts().is_empty());
}

#[test]
fn a_configuration_edit_reruns_only_the_files_below_it() {
    let logs = Arc::new(parking_lot::Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    let (a, _) = db.add_file_at(
        "src/a/A.java",
        "package a;\nclass A {}\n",
        vlie_salsa::Language::Java,
    );
    let (b, _) = db.add_file_at(
        "src/b/B.java",
        "package b;\nclass B {}\n",
        vlie_salsa::Language::Java,
    );
    set(
        &mut db,
        always_plugin(
            "    return [report(\" | \".join([f.dir + \":\" + f.text for f in cls.config]), error = False)]",
        ),
        &[],
        &[],
    );
    let files = |a_text: &str| -> Arc<[vlie_salsa::ExtensionConfigFile]> {
        Arc::from(vec![
            config_file("src", "gen.config", "root", &[]),
            config_file("src/a", "gen.config", a_text, &[]),
            config_file("src/a", "other.config", "not named", &[]),
        ])
    };
    let input = vlie_salsa::ExtensionConfigFiles::new(
        db.db(),
        SmolStr::new(""),
        files("one"),
        Arc::from([]),
    );
    db.db_mut().set_extension_config_files(input);
    let message = |db: &TestDb, f| java_declarations(db.db(), f).reports()[0].message.clone();
    assert_eq!(message(&db, a), "src/a:one | src:root");
    assert_eq!(message(&db, b), "src:root");
    use salsa::Setter;
    input.set_files(db.db_mut()).to(files("two"));
    *logs.lock() = Some(Vec::new());
    assert_eq!(message(&db, b), "src:root");
    assert_eq!(message(&db, a), "src/a:two | src:root");
    let ran = logs.lock().take().unwrap();
    let reran = ran
        .iter()
        .filter(|e| e.contains("java_declarations"))
        .count();
    assert_eq!(reran, 1, "{ran:?}");
}

fn config_file(
    dir: &str,
    name: &str,
    text: &str,
    imports: &[&str],
) -> vlie_salsa::ExtensionConfigFile {
    vlie_salsa::ExtensionConfigFile {
        dir: dir.into(),
        name: name.into(),
        text: Arc::from(text),
        imports: imports.iter().map(|i| SmolStr::new(*i)).collect(),
    }
}

#[test]
fn a_configuration_file_brings_its_imports_first_and_a_cycle_ends() {
    let mut db = TestDb::new();
    let (a, _) = db.add_file_at(
        "src/a/A.java",
        "package a;\nclass A {}\n",
        vlie_salsa::Language::Java,
    );
    set(
        &mut db,
        always_plugin(
            "    f = cls.config[0]\n    return [report(\" | \".join([i.path + \":\" + i.text for i in f.imports] + [f.text]), error = False)]",
        ),
        &[],
        &[],
    );
    let files: Arc<[_]> = Arc::from(vec![config_file(
        "src/a",
        "gen.config",
        "own",
        &["shared/base.config", "shared/top.config"],
    )]);
    let imported: Arc<[_]> = Arc::from(vec![
        config_file("shared", "base.config", "base", &["shared/deep.config"]),
        config_file("shared", "deep.config", "deep", &["shared/base.config"]),
        config_file("shared", "top.config", "top", &[]),
    ]);
    let input = vlie_salsa::ExtensionConfigFiles::new(db.db(), SmolStr::new(""), files, imported);
    db.db_mut().set_extension_config_files(input);
    let decls = java_declarations(db.db(), a);
    assert_eq!(
        decls.reports()[0].message,
        "shared/deep.config:deep | shared/base.config:base | shared/top.config:top | own"
    );
}

#[test]
fn a_member_keeps_its_modifiers_annotations_and_enum_constants() {
    let mut db = TestDb::new();
    let (file, _) =
        db.add_java("package p;\n@q.Gen\npublic class C {\n    @Deprecated int a;\n}\n");
    let body = "    return [method(\"get\", primitive_type(\"int\"), final = True, \
                annotations = cls.fields[0].annotations), \
                nested_class(\"F\", [enum_constant(\"a\")], kind = \"enum\"), \
                nested_class(\"B\", [method(\"b\", primitive_type(\"int\"), abstract = True)], abstract = True), \
                modify(slot = cls.fields[0].slot, type = class_type(\"java.util.concurrent.atomic.AtomicReference\", [class_type(\"java.lang.Object\")]), \
                annotations = [annotation(\"x.Marker\", {\"value\": \"v\"})])]";
    set(&mut db, always_plugin(body), &[], &[]);
    let decls = java_declarations(db.db(), file);
    assert!(decls.failures().is_empty(), "{:?}", decls.failures());
    let c = class(&decls.tree, "C");
    let MemberItem::Field(a) = &c.members[0] else {
        panic!()
    };
    assert!(matches!(&a.type_ref, TypeRef::Named { name, type_args, .. }
        if name.as_str() == "AtomicReference" && type_args.len() == 1));
    let annotations: Vec<&str> = a.annotations.iter().map(|x| x.name.as_str()).collect();
    assert_eq!(annotations, ["Deprecated", "Marker"]);
    assert_eq!(a.annotations[1].first_string_arg(), Some("v"));
    // A retyped field is a fact by its slot, which no added member shifts.
    let facts: Vec<_> = decls.facts_of(&ItemLoc::top_level(0)).collect();
    assert!(matches!(
        facts[..],
        [ClassFact::RetypedField { field_slot: 0 }]
    ));
    let MemberItem::Method(get) = &c.members[1] else {
        panic!()
    };
    assert!(get.modifiers.contains(Modifiers::FINAL));
    assert!(get.annotations[0].simple_name_is("Deprecated"));
    let MemberItem::Nested(f) = &c.members[2] else {
        panic!()
    };
    assert_eq!(f.kind, ClassKind::Enum);
    // The constant, then the `values()` and `valueOf(String)` every enum has.
    assert!(
        matches!(&f.members[..], [MemberItem::EnumConstant(e), _, _] if e.name.as_str() == "a")
    );
    let MemberItem::Nested(b) = &c.members[3] else {
        panic!()
    };
    assert!(b.modifiers.contains(Modifiers::ABSTRACT));
    assert!(
        matches!(&b.members[..], [MemberItem::Method(m)] if m.modifiers.contains(Modifiers::ABSTRACT))
    );
}

#[test]
fn an_invalid_member_shape_fails_the_plugin() {
    for body in [
        "    return [enum_constant(\"a\")]",
        "    return [modify(slot = cls.methods[0].slot, type = class_type(\"T\"))]",
        "    return [method(\"m\", primitive_type(\"void\"), abstract = True, static = True)]",
        "    return [nested_class(\"E\", kind = \"enum\", abstract = True)]",
        "    return [report(\"m\", slot = cls.methods[0].slot, annotation = \"q.Missing\")]",
        "    return [constructor(assigns = [\"missing\"])]",
        "    return [constructor(assigns = [], origin = \"q.Missing\")]",
        "    return [constructor(origin = \"q.Gen\")]",
    ] {
        let mut db = TestDb::new();
        let (file, _) = db.add_java("package p;\n@q.Gen\npublic class C {\n    void m() {}\n}\n");
        set(&mut db, always_plugin(body), &[], &[]);
        let decls = java_declarations(db.db(), file);
        assert_eq!(decls.failures().len(), 1, "{body}");
    }
}

/// ADR-0694: a plugin constructor's assigned fields and origin annotation
/// reach the member's record, and one that names none records nothing.
#[test]
fn a_plugin_constructor_records_the_fields_it_assigns() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java(
        "package p;\nimport q.Gen;\n@Deprecated @Gen\npublic class C {\n    final int a;\n    int b;\n}\n",
    );
    let body = "    return [constructor(assigns = [\"a\"], origin = \"q.Gen\"), \
                constructor([param(\"x\", primitive_type(\"int\"))])]";
    set(&mut db, always_plugin(body), &[], &[]);
    let decls = java_declarations(db.db(), file);
    assert!(decls.failures().is_empty(), "{:?}", decls.failures());
    let inits: Vec<_> = decls
        .synthetic_members()
        .iter()
        .map(|s| s.constructor_init.clone())
        .collect();
    assert_eq!(
        inits,
        [
            Some(PluginConstructorInit {
                assigns: Box::new(["a".into()]),
                origin: Some(1),
            }),
            None,
        ]
    );
}

/// ADR-0701: a field's constant reaches its record however deep the nested
/// class the plugin adds it in, here a nested class inside a nested class.
#[test]
fn a_constant_in_a_nested_class_of_a_nested_class_is_recorded() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java("package p;\n@q.Gen\npublic class C {}\n");
    let body = "    return [nested_class(\"Outer\", [nested_class(\"Inner\", \
                [field(\"N\", class_type(\"java.lang.String\"), static = True, final = True, \
                constant = \"n\")], static = True)], static = True)]";
    set(&mut db, always_plugin(body), &[], &[]);
    let decls = java_declarations(db.db(), file);
    assert!(decls.failures().is_empty(), "{:?}", decls.failures());
    let inner = ItemLoc::top_level(0).nested(0).nested(0);
    let record = decls.synthetic(&inner, 0);
    assert_eq!(
        record.and_then(|r| r.constant.clone()),
        Some(Constant::String("n".into())),
        "{:?}",
        decls.synthetic_members()
    );
}

#[test]
fn a_report_names_a_member_annotation() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java(
        "package p;\nimport q.Gen;\npublic class C {\n    @Deprecated @Gen void m() {}\n}\n",
    );
    set(
        &mut db,
        always_plugin(
            "    return [report(\"m\", slot = cls.methods[0].slot, annotation = \"q.Gen\")]",
        ),
        &[],
        &[],
    );
    let decls = java_declarations(db.db(), file);
    let [report] = decls.reports() else {
        panic!("{:?} {:?}", decls.reports(), decls.failures());
    };
    assert_eq!(report.annotation, Some(1));
}

#[test]
fn a_plugin_constructor_takes_the_default_constructors_place() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java(
        "package p;\nimport lombok.RequiredArgsConstructor;\n@RequiredArgsConstructor\npublic class C {\n    private final int a;\n}\nclass D {}\n",
    );
    set(&mut db, bundled_sources(), &["lombok"], &[]);
    assert!(!has_default_constructor(
        db.db(),
        file,
        &ItemLoc::top_level(0)
    ));
    assert!(has_default_constructor(
        db.db(),
        file,
        &ItemLoc::top_level(1)
    ));
}

/// REQ-1493, REQ-1492: `@Jacksonized` puts `@JsonDeserialize(builder = ...)`
/// on its class and `@JsonPOJOBuilder(withPrefix = "")` beside the class's
/// Jackson annotations on the builder, and copies a field's onto its setter.
#[test]
fn jacksonized_puts_jacksons_annotations_on_the_class_and_builder() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java(
        "package p;\nimport lombok.Builder;\nimport lombok.extern.jackson.Jacksonized;\nimport com.fasterxml.jackson.annotation.JsonIgnoreProperties;\nimport com.fasterxml.jackson.annotation.JsonProperty;\n@Jacksonized @Builder @JsonIgnoreProperties(ignoreUnknown = true)\npublic class J {\n    @JsonProperty(\"x\") int a;\n}\n",
    );
    set(&mut db, bundled_sources(), &["lombok"], &[]);
    let decls = java_declarations(db.db(), file);
    assert!(decls.failures().is_empty(), "{:?}", decls.failures());
    let j = class(&decls.tree, "J");
    let deserialize = j
        .annotations
        .iter()
        .find(|a| a.simple_name_is("JsonDeserialize"))
        .expect("@JsonDeserialize on the class");
    let builder = deserialize.arguments[0].class_literal.as_deref().unwrap();
    assert_eq!(
        builder.iter().map(Name::as_str).collect::<Vec<_>>(),
        ["J", "JBuilder"]
    );
    let nested = j
        .members
        .iter()
        .find_map(|m| match m {
            MemberItem::Nested(n) if n.name.as_ref().is_some_and(|n| n.as_str() == "JBuilder") => {
                Some(n)
            }
            _ => None,
        })
        .unwrap();
    let names: Vec<&str> = nested.annotations.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["JsonIgnoreProperties", "JsonPOJOBuilder"]);
    let pojo = &nested.annotations[1];
    assert!(pojo.arguments.iter().any(|a| {
        a.name.as_ref().is_some_and(|n| n.as_str() == "withPrefix")
            && a.string_value.as_deref() == Some("")
    }));
    let setter = nested
        .members
        .iter()
        .find_map(|m| match m {
            MemberItem::Method(f) if f.name.as_str() == "a" => Some(f),
            _ => None,
        })
        .unwrap();
    assert!(setter.annotations[0].simple_name_is("JsonProperty"));
    assert!(
        decls
            .reports()
            .iter()
            .any(|r| !r.error && r.message.starts_with("Ambiguous: Jackson2 and Jackson3"))
    );
}

#[test]
fn required_args_leave_out_an_initialized_final_field() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java(
        "package p;\nimport lombok.RequiredArgsConstructor;\n@RequiredArgsConstructor\npublic class C {\n    private final int a = 0;\n    private final String b;\n}\n",
    );
    set(&mut db, bundled_sources(), &["lombok"], &[]);
    let decls = java_declarations(db.db(), file);
    assert_eq!(
        names(class(&decls.tree, "C")),
        ["field a", "field b", "<init>/1"]
    );
}

#[test]
fn kotlin_declaration_view_preserves_properties_and_object_kinds() {
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(
        "internal open class C {\n    lateinit var callback: suspend String.(Int) -> Unit\n    companion object {}\n    object Nested {}\n}\n",
    );
    let tree = item_tree(db.db(), file);
    let context = FileContext::new(db.db(), file, tree);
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
    let context = FileContext::new(db.db(), java, tree);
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
    let context = FileContext::new(db.db(), kotlin, tree);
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
    let context = FileContext::new(db.db(), file, tree);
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
