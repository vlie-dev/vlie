// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use std::sync::Arc;
use vlie_extension_starlark::{ExtensionOrigin, ExtensionSource, StarlarkHost};
use vlie_ide_invalidation::declarations::{
    file_declaration_hash, workspace_declaration_fingerprint,
};
use vlie_test_mocks::TestDb;

/// The fingerprint of a workspace of one file at `root`, whose module is
/// named by its directory, as one found by convention is.
fn fingerprint_at(root: &str, text: &str) -> u64 {
    use salsa::Setter as _;
    let mut fixture = TestDb::new();
    let path = format!("{root}/app/src/A.java");
    let (_, file) = fixture.add_file_at(&path, text, vlie_salsa::Language::Java);
    fixture.seal_workspace();
    let db = fixture.db_mut();
    let module = SmolStr::new(format!("{root}/app").as_str());
    let assignments = vlie_salsa::ModuleAssignments::new(
        db,
        [(file, module.clone())].into(),
        [(module, vec![SmolStr::new(format!("{root}/lib").as_str())])].into(),
    );
    assignments
        .set_workspace_roots(db)
        .to([SmolStr::new(root)].into());
    db.set_module_assignments(assignments);
    workspace_declaration_fingerprint(db)
}

/// REQ-6223: two worktrees with one content have one fingerprint, so a
/// list stored by either is current in the other.
#[test]
fn the_fingerprint_does_not_depend_on_where_the_worktree_is() {
    let text = "package p; class A {}";
    let main = fingerprint_at("/w/main", text);
    assert_eq!(main, fingerprint_at("/w/sibling-worktree", text));
    assert_ne!(main, fingerprint_at("/w/main", "package p; class B {}"));
}

#[test]
fn a_body_edit_keeps_the_hash_and_a_signature_edit_changes_it() {
    let (mut db, file) = TestDb::single_java("class A { int f() { return 1; } }");
    let before = file_declaration_hash(db.db(), file);
    db.set_file_text(file, "class A {\n  int f() { return 2 + 3; }\n}");
    assert_eq!(file_declaration_hash(db.db(), file), before);
    db.set_file_text(file, "class A { long f() { return 1; } }");
    assert_ne!(file_declaration_hash(db.db(), file), before);
}

/// A Javadoc `@deprecated` tag deprecates the declaration it documents,
/// so adding or removing one changes the hash, while editing any other
/// comment text, or a tag inside a body, doesn't.
#[test]
fn a_javadoc_deprecation_is_a_declaration() {
    let plain = "class A {\n  /** Old. */\n  void m() { /** @deprecated */ int x; }\n}";
    let (mut db, file) = TestDb::single_java(plain);
    let before = file_declaration_hash(db.db(), file);
    db.set_file_text(
        file,
        "class A {\n  /** Older, reworded. */\n  void m() { /** @deprecated no */ int x; }\n}",
    );
    assert_eq!(file_declaration_hash(db.db(), file), before);
    db.set_file_text(
        file,
        "class A {\n  /** Old.\n   * @deprecated use n */\n  void m() { int x; }\n}",
    );
    let deprecated = file_declaration_hash(db.db(), file);
    assert_ne!(deprecated, before);
    db.set_file_text(file, plain);
    assert_eq!(file_declaration_hash(db.db(), file), before);
}

/// A Kotlin function whose type its expression body gives changes its
/// declarations with the expression.
#[test]
fn a_kotlin_expression_body_is_a_declaration() {
    let (mut db, file) = TestDb::single_kotlin("fun f() = 1");
    let before = file_declaration_hash(db.db(), file);
    db.set_file_text(file, "fun f() = \"one\"");
    assert_ne!(file_declaration_hash(db.db(), file), before);
}

fn test_host(comment: &str) -> Arc<StarlarkHost> {
    let manifest = r#"
[extension]
id = "test"
version = "0.1.0"
api = ">=1.0, <2.0"
kinds = ["plugin"]

[plugin]
entry = "test.star"

[enable]
processor = "p.ManifestType"
"#;
    let entry = format!(
        "# {comment}\nPLUGIN = plugin(annotations = [\"p.Gen\"], members = lambda cls: [])"
    );
    let mut host = StarlarkHost::default();
    host.load_source(&ExtensionSource {
        origin: ExtensionOrigin::Bundled,
        manifest: manifest.into(),
        entry: entry.into(),
    })
    .unwrap();
    Arc::new(host)
}

/// Loading, changing, enabling or disabling an extension makes usages
/// resolved against the previous declarations stale.
#[test]
fn an_extension_changes_the_fingerprint() {
    let (mut db, _) = TestDb::single_java("class A {}");
    let before = workspace_declaration_fingerprint(db.db());
    let mut switch = |comment: &str, enabled: &[&str], disabled: &[&str]| {
        let enable = enabled.iter().copied().map(SmolStr::new).collect();
        let disable = disabled.iter().copied().map(SmolStr::new).collect();
        db.db_mut()
            .set_extension_host(test_host(comment), enable, disable);
        workspace_declaration_fingerprint(db.db())
    };
    let off = switch("one", &[], &[]);
    assert_ne!(off, before);
    let on = switch("one", &["test"], &[]);
    assert_ne!(on, off);
    assert_eq!(switch("one", &["test"], &[]), on);
    assert_ne!(switch("two", &["test"], &[]), on);
    assert_ne!(switch("one", &["test"], &["test"]), on);
    assert_eq!(switch("one", &[], &[]), off);
}

/// Extension sources and configuration can name types without the user
/// spelling them, so their declaration changes reach every usage stamp.
#[test]
fn extension_named_declarations_are_implicit_dependencies() {
    let mut db = TestDb::new();
    let (reader, _) = db.add_java("package reader; class Reader {}");
    let names = ["ManifestType", "ScriptType", "ConfigType", "ImportedType"];
    let named: Vec<_> = names
        .iter()
        .map(|name| db.add_java(&format!("package p; class {name} {{}}")).0)
        .collect();
    let (unrelated, _) = db.add_java("package p; class Unrelated {}");
    db.seal_workspace();
    db.db_mut().set_extension_host(
        test_host("p.ScriptType.member"),
        Default::default(),
        Default::default(),
    );
    let config_file = |name: &str, text: &str| vlie_salsa::ExtensionConfigFile {
        dir: "".into(),
        name: name.into(),
        text: Arc::from(text),
        imports: Box::default(),
    };
    let config = vlie_salsa::ExtensionConfigFiles::new(
        db.db(),
        "".into(),
        Arc::from([config_file("test.config", "p.ConfigType")]),
        Arc::from([config_file("imported.config", "p.ImportedType")]),
    );
    db.db_mut().set_extension_config_files(config);
    let fingerprint =
        |db: &TestDb| vlie_ide_invalidation::dependencies::closure_fingerprint(db.db(), reader);
    let mut before = fingerprint(&db);
    for (file, name) in named.into_iter().zip(names) {
        db.set_file_text(file, &format!("package p; class {name} {{ int field; }}"));
        let after = fingerprint(&db);
        assert_ne!(after, before, "{name}");
        before = after;
    }
    db.set_file_text(unrelated, "package p; class Unrelated { int field; }");
    assert_eq!(fingerprint(&db), before);
}
