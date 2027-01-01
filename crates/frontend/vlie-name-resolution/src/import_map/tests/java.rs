// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_core::{FileId, Language};
use vlie_item_tree::ImportItem;
use vlie_item_tree::queries::item_tree;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::{Db, DeclOrigin, SourceFile, TestDb};

use super::super::*;

#[test]
fn java_single_type_import_resolves() {
    let mut db = TestDb::new();
    db.add_java("package com.example; public class Foo {}");
    db.add_java("package com.other; import com.example.Foo; class Bar {}");
    db.seal_workspace();

    let sf = db.lookup_file(FileId::new(1)).unwrap();
    let map = file_import_map(db.db(), sf);

    let targets = map
        .explicit
        .get("Foo")
        .expect("Foo should be in explicit map");
    assert!(!targets.is_empty());
    assert!(matches!(targets[0], ImportTarget::Type(_)));
}

/// REQ-9895, REQ-3001: an import map reads where an import is written
/// only to report at it, so on a warm start a file whose imports all
/// resolve builds its map from the stored item tree without parsing,
/// and a file with an unresolved import parses once, to report it.
#[test]
fn a_warm_import_map_parses_only_to_report() {
    const TEXTS: [&str; 3] = [
        "package p; public class A {}",
        "package q; import p.A; class B { A a; }",
        "package r; import p.Gone; class C {}",
    ];
    fn open(db: &mut TestDb) -> Vec<SourceFile> {
        let files = TEXTS.iter().map(|text| db.add_java(text).0).collect();
        db.seal_workspace();
        files
    }
    fn parsed(ran: &[String]) -> bool {
        ran.iter()
            .any(|event| event.contains("diet_cst") || event.contains("full_cst"))
    }

    let dir = tempfile::tempdir().unwrap();
    let indexes = [vlie_item_tree::persist::erased::<vlie_item_tree::persist::ItemTreeIndex>()];
    let store =
        vlie_item_tree::persist::open_workspace_store_in(dir.path(), &dir.path().join("cache"), &indexes)
            .unwrap();
    let mut cold = TestDb::new();
    let files = open(&mut cold);
    vlie_item_tree::persist::persist(cold.db(), &store, &files, &indexes).unwrap();

    let logs = Arc::default();
    let mut warm = TestDb::with_logs(Arc::clone(&logs));
    let files = open(&mut warm);
    assert_eq!(
        vlie_item_tree::persist::load(warm.db_mut(), &store, &files, &indexes),
        3
    );

    *logs.lock() = Some(Vec::new());
    let map = file_import_map(warm.db(), files[1]);
    assert!(map.diagnostics.is_empty(), "{:?}", map.diagnostics);
    assert!(matches!(
        map.explicit.get("A").map(|targets| &targets[..]),
        Some([ImportTarget::Type(_)])
    ));
    drop(map);
    let ran = logs.lock().replace(Vec::new()).unwrap();
    assert!(
        ran.iter().any(|event| event.contains("file_import_map")),
        "the log captures executions: {ran:?}"
    );
    assert!(!parsed(&ran), "a resolving import map parsed: {ran:?}");

    let map = file_import_map(warm.db(), files[2]);
    let [unresolved] = &map.diagnostics[..] else {
        panic!("one unresolved import: {:?}", map.diagnostics);
    };
    assert_eq!(TEXTS[2][unresolved.range].trim_start(), "import p.Gone;");
    let ran = logs.lock().take().unwrap();
    assert!(
        parsed(&ran),
        "a reporting import map read no parse: {ran:?}"
    );

    // Moving the import leaves the declarations equal. The diagnostic
    // still needs to track the new location in this revision.
    let prefix = "/* header */\n";
    let edited = format!("{prefix}{}", TEXTS[2]);
    let expected = unresolved.range + rowan::TextSize::of(prefix);
    drop(map);
    warm.set_file_text(files[2], &edited);
    let map = file_import_map(warm.db(), files[2]);
    assert_eq!(map.diagnostics.len(), 1);
    assert_eq!(map.diagnostics[0].range, expected);
}

#[test]
fn java_star_import_goes_to_on_demand() {
    let mut db = TestDb::new();
    db.add_java("package bar; import foo.*; class X {}");
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(0)).unwrap();
    let map = file_import_map(db.db(), sf);
    // User star + java.lang.* implicit
    assert!(map.on_demand.len() >= 2);
}

#[test]
fn empty_star_import_does_not_add_unnamed_package() {
    let mut db = TestDb::new();
    let (sf, file) = db.add_java("package bar; class X {}");
    db.seal_workspace();
    let index = vlie_declaration_index::ScopedTypeIndex::new(db.db(), file);
    let named = star_path(db.db(), Language::Java, &[], &index);
    assert!(matches!(named, StarPath::Missing));
    assert!(named.import(&[]).is_none());

    let map = import_map_with(db.db(), sf, &[ImportItem::Star { path: Box::new([]) }]);
    let has_unnamed = map.on_demand.iter().any(|star| {
        matches!(
            &star.source,
            StarImportSource::Package(pkg) if pkg.segments().is_empty()
        )
    });
    assert!(
        !has_unnamed,
        "an empty star import must not push an unnamed-package on-demand source"
    );
}

#[test]
fn java_implicit_import_appended() {
    let mut db = TestDb::new();
    db.add_java("package a; class B {}");
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(0)).unwrap();
    let map = file_import_map(db.db(), sf);
    let has_java_lang = map.on_demand.iter().any(|s| {
        if let StarImportSource::Package(pkg) = &s.source {
            let segs: Vec<_> = pkg.segments().iter().map(|n| n.as_str()).collect();
            segs == ["java", "lang"]
        } else {
            false
        }
    });
    assert!(
        has_java_lang,
        "java.lang.* must be an implicit import for Java"
    );
}

#[test]
fn unresolved_import_emits_diagnostic() {
    let mut db = TestDb::new();
    db.add_java("package a; import does.not.Exist; class C {}");
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(0)).unwrap();
    let map = file_import_map(db.db(), sf);
    assert!(
        !map.diagnostics.is_empty(),
        "unresolved import should emit a diagnostic"
    );
    assert_eq!(map.diagnostics[0].kind, DiagnosticKind::UnresolvedImport);
}

#[test]
fn nested_type_import_canonical_resolves_without_diagnostic() {
    // `Inner` is declared directly in `Base`; `import p.Base.Inner` is canonical.
    let mut db = TestDb::new();
    db.add_java("package p; public class Base { public static class Inner {} }");
    db.add_java("package q; import p.Base.Inner; class Use {}");
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(1)).unwrap();
    let map = file_import_map(db.db(), sf);
    assert!(
        map.explicit.contains_key("Inner"),
        "nested type Inner should bind"
    );
    assert!(
        !map.diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::ImportRequiresCanonical),
        "a canonical nested import must not emit J03005"
    );
}

#[test]
fn nested_type_import_noncanonical_emits_ej0305() {
    // `Inner` is declared in `Base` but imported through `Derived`, which only
    // inherits it — non-canonical; canonical name is `p.Base.Inner`.
    let mut db = TestDb::new();
    db.add_java("package p; public class Base { public static class Inner {} }");
    db.add_java("package p; public class Derived extends Base {}");
    db.add_java("package q; import p.Derived.Inner; class Use {}");
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(2)).unwrap();
    let map = file_import_map(db.db(), sf);
    let ej0305 = map
        .diagnostics
        .iter()
        .find(|d| d.kind == DiagnosticKind::ImportRequiresCanonical);
    assert!(
        ej0305.is_some(),
        "an inherited nested import must emit J03005, got {:?}",
        map.diagnostics
    );
    // The import still binds (to the canonical type) so uses resolve.
    assert!(map.explicit.contains_key("Inner"));
}

#[test]
fn static_named_import_of_nested_type_member_resolves() {
    let mut db = TestDb::new();
    db.add_java("package p; public class Outer { public interface Inner { int CONST = 1; } }");
    db.add_java("package q; import static p.Outer.Inner.CONST; class Use {}");
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(1)).unwrap();
    let map = file_import_map(db.db(), sf);

    let targets = map
        .explicit
        .get("CONST")
        .expect("CONST should be in explicit map");
    assert!(matches!(targets[0], ImportTarget::Member { .. }));
    assert!(
        !map.diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::UnresolvedImport),
        "must not report an unresolved import, got {:?}",
        map.diagnostics
    );
}

#[test]
fn static_named_import_of_nested_type_resolves_as_type() {
    let mut db = TestDb::new();
    db.add_java("package com.example; public class Outer { public enum Inner { A, B } }");
    db.add_java("package com.other; import static com.example.Outer.Inner; class Bar {}");
    db.seal_workspace();

    let sf = db.lookup_file(FileId::new(1)).unwrap();
    let map = file_import_map(db.db(), sf);

    let targets = map
        .explicit
        .get("Inner")
        .expect("Inner should be in explicit map");
    assert!(!targets.is_empty());
    assert!(matches!(targets[0], ImportTarget::Type(_)));
}

#[test]
fn static_named_import_of_overloaded_member_resolves_every_overload() {
    let mut db = TestDb::new();
    db.add_java(
        "package p; public class Foo { public static void bar(String s) {} \
         public static void bar(int i) {} public void bar() {} }",
    );
    db.add_java("package q; import static p.Foo.bar; class Use {}");
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(1)).unwrap();
    let map = file_import_map(db.db(), sf);

    let targets = map
        .explicit
        .get("bar")
        .expect("bar should be in explicit map");
    let member_indices: Vec<u32> = targets
        .iter()
        .filter_map(|t| match t {
            ImportTarget::Member { member_index, .. } => Some(*member_index),
            _ => None,
        })
        .collect();
    assert_eq!(
        member_indices.len(),
        2,
        "both bar overloads must be imported, got {targets:?}"
    );
    assert!(
        map.diagnostics.is_empty(),
        "importing a name's own overloads together must report nothing, got {:?}",
        map.diagnostics
    );
}

/// The `(owner simple name, parameter count)` of every member target a
/// name resolves to in `map`'s explicit imports, sorted for comparison.
fn imported_member_shapes(
    db: &dyn Db,
    map: &FileImportMap<'_>,
    name: &str,
) -> Vec<(String, Option<usize>)> {
    let mut shapes: Vec<(String, Option<usize>)> = map
        .explicit
        .get(name)
        .map(|targets| {
            targets
                .iter()
                .filter_map(|t| match t {
                    ImportTarget::Member {
                        owner,
                        member_index,
                    } => {
                        let decl = vlie_declaration_index::type_decl(db, *owner);
                        let simple = owner
                            .fqn(db)
                            .class_path
                            .last()
                            .map(|n| n.to_string())
                            .unwrap_or_default();
                        Some((simple, decl.member_param_count(db, *member_index)))
                    }
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    shapes.sort();
    shapes
}

#[test]
fn single_static_import_brings_in_inherited_overloads() {
    let mut db = TestDb::new();
    db.add_java(
        "package p; public class Base { \
         public static void verifyException(Throwable e, String... m) {} }",
    );
    db.add_java(
        "package p; public class Util extends Base { \
         public static void verifyException(Exception e, Class<?> t, String m) {} }",
    );
    db.add_java("import static p.Util.verifyException; class T {}");
    db.seal_workspace();

    let sf = db.lookup_file(FileId::new(2)).unwrap();
    let map = file_import_map(db.db(), sf);
    assert_eq!(
        imported_member_shapes(db.db(), &map, "verifyException"),
        vec![("Base".to_string(), Some(2)), ("Util".to_string(), Some(3))],
        "a single static import must bring in the owner's own overload \
         and the one it inherits"
    );
}

#[test]
fn single_static_import_keeps_an_override_once() {
    let mut db = TestDb::new();
    db.add_java("package p; public class Base { public static void go(int x) {} }");
    db.add_java("package p; public class Util extends Base { public static void go(int x) {} }");
    db.add_java("import static p.Util.go; class T {}");
    db.seal_workspace();

    let sf = db.lookup_file(FileId::new(2)).unwrap();
    let map = file_import_map(db.db(), sf);
    assert_eq!(
        imported_member_shapes(db.db(), &map, "go"),
        vec![("Util".to_string(), Some(1))],
        "a same-arity supertype declaration is the overridden method, not \
         a second overload"
    );
}

#[test]
fn single_static_import_keeps_a_same_arity_overload_of_another_signature() {
    let mut db = TestDb::new();
    db.add_java("package p; public class Base { public static void check(String s) {} }");
    db.add_java(
        "package p; public class Util extends Base { \
         public static void check(CharSequence s) {} }",
    );
    db.add_java("import static p.Util.check; class T {}");
    db.seal_workspace();

    let sf = db.lookup_file(FileId::new(2)).unwrap();
    let map = file_import_map(db.db(), sf);
    assert_eq!(
        imported_member_shapes(db.db(), &map, "check"),
        vec![("Base".to_string(), Some(1)), ("Util".to_string(), Some(1))],
        "an inherited overload of another signature must be imported beside \
         the owner's own"
    );
}

#[test]
fn single_static_import_resolves_a_purely_inherited_member() {
    let mut db = TestDb::new();
    db.add_java("package p; public class Base { public static String q(String s) { return s; } }");
    db.add_java("package p; public class Util extends Base {}");
    db.add_java("import static p.Util.q; class T {}");
    db.seal_workspace();

    let sf = db.lookup_file(FileId::new(2)).unwrap();
    let map = file_import_map(db.db(), sf);
    assert_eq!(
        imported_member_shapes(db.db(), &map, "q"),
        vec![("Base".to_string(), Some(1))],
        "a static import of a member the named type only inherits must resolve"
    );
}

#[test]
fn static_import_member_index_survives_preceding_nested_type() {
    let mut db = TestDb::new();
    db.add_java(
        "package a; public class Foo { static class Nested {} \
         static int flag; public static int target(int x) { return x; } }",
    );
    db.add_java("package a; import static a.Foo.target; class B {}");
    db.seal_workspace();

    let sf = db.lookup_file(FileId::new(1)).unwrap();
    let map = file_import_map(db.db(), sf);
    let targets = map
        .explicit
        .get("target")
        .expect("target should be in explicit map");
    let ImportTarget::Member {
        owner,
        member_index,
    } = targets[0]
    else {
        panic!("expected ImportTarget::Member, got {:?}", targets[0]);
    };

    let DeclOrigin::Source(file) = owner.origin(db.db()) else {
        panic!("expected a source-origin owner");
    };
    let owner_sf = db.lookup_file(file).unwrap();
    let tree = item_tree(db.db(), owner_sf);
    let vlie_item_tree::Item::Class(cls) = tree
        .items
        .iter()
        .find(|i| {
            matches!(
                i,
                vlie_item_tree::Item::Class(c) if c.name.as_ref().map(|n| n.as_str()) == Some("Foo")
            )
        })
        .expect("Foo class item")
    else {
        unreachable!()
    };
    let member = &cls.members[member_index as usize];
    assert!(
        matches!(member, vlie_item_tree::MemberItem::Method(m) if m.name.as_str() == "target"),
        "member_index {member_index} should resolve to `target`, got {member:?}"
    );
}

#[test]
fn static_star_import_of_nested_type_resolves() {
    let mut db = TestDb::new();
    db.add_java("package p; public class Outer { public interface Inner { int CONST = 1; } }");
    db.add_java("package q; import static p.Outer.Inner.*; class Use {}");
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(1)).unwrap();
    let map = file_import_map(db.db(), sf);

    assert!(
        map.on_demand
            .iter()
            .any(|si| matches!(si.source, StarImportSource::Static(_))),
        "static star import of a nested type should resolve to a type-scoped star import"
    );
}

#[test]
fn plain_star_import_of_a_type_resolves_as_a_type_import_on_demand() {
    let mut db = TestDb::new();
    db.add_java("package p; public class Owner { public interface Inner {} }");
    db.add_java("package q; import p.Owner.*; class Use {}");
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(1)).unwrap();
    let map = file_import_map(db.db(), sf);

    assert!(
        map.on_demand
            .iter()
            .any(|si| matches!(si.source, StarImportSource::Type(_))),
        "a plain star import whose path names a class must resolve to a \
         type-scoped star import, not fall back to Package, got {:?}",
        map.on_demand
            .iter()
            .map(|si| match &si.source {
                StarImportSource::Package(p) => format!("Package({p:?})"),
                StarImportSource::Type(t) => format!("Type({t:?})"),
                StarImportSource::Static(t) => format!("Static({t:?})"),
            })
            .collect::<Vec<_>>()
    );
}

#[test]
fn ambiguous_explicit_import_resolves_to_first_match_without_panicking() {
    let mut db = TestDb::new();
    db.add_java("package com.example; public class Foo {}");
    db.add_java("package com.example; public class Foo {}");
    db.add_java("package other; import com.example.Foo; class Bar {}");
    db.seal_workspace();
    let sf = db.lookup_file(FileId::new(2)).unwrap();
    let map = file_import_map(db.db(), sf);
    let targets = map
        .explicit
        .get("Foo")
        .expect("Foo should be in explicit map");
    assert!(matches!(targets[0], ImportTarget::Type(_)));
    assert!(
        map.diagnostics.is_empty(),
        "ambiguous explicit import should not emit a diagnostic yet (see Gaps)"
    );
}

#[test]
fn java_import_module_resolves_project_transitive_and_visible_names() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/w/mod_core/module-info.java",
        "module com.acme.core { exports com.acme.core.api; \
         exports com.acme.core.secret to com.acme.app; }",
        Language::Java,
    );
    db.add_file_at(
        "/w/mod_core/com/acme/core/api/CoreType.java",
        "package com.acme.core.api; public class CoreType {}",
        Language::Java,
    );
    db.add_file_at(
        "/w/mod_core/com/acme/core/secret/SecretType.java",
        "package com.acme.core.secret; public class SecretType {}",
        Language::Java,
    );
    db.add_file_at(
        "/w/mod_core/com/acme/core/api/PackagePrivate.java",
        "package com.acme.core.api; class PackagePrivate {}",
        Language::Java,
    );
    db.add_file_at(
        "/w/mod_mid/module-info.java",
        "module com.acme.mid { requires transitive com.acme.core; exports com.acme.mid.api; }",
        Language::Java,
    );
    db.add_file_at(
        "/w/mod_mid/com/acme/mid/api/MidType.java",
        "package com.acme.mid.api; public class MidType {}",
        Language::Java,
    );
    db.add_file_at(
        "/w/mod_app/module-info.java",
        "module com.acme.app { requires com.acme.mid; }",
        Language::Java,
    );
    let (app_sf, _) = db.add_file_at(
        "/w/mod_app/com/acme/app/App.java",
        "package com.acme.app;\nimport module com.acme.mid;\nclass App { void f() { } }",
        Language::Java,
    );
    db.seal_workspace();

    let map = file_import_map(db.db(), app_sf);
    let core_ref = vlie_item_tree::TypeRef::named([], Name::new("CoreType"));
    let mid_ref = vlie_item_tree::TypeRef::named([], Name::new("MidType"));
    let secret_ref = vlie_item_tree::TypeRef::named([], Name::new("SecretType"));
    let priv_ref = vlie_item_tree::TypeRef::named([], Name::new("PackagePrivate"));

    assert_eq!(
        crate::resolve_type_ref_to_id(db.db(), &map, &mid_ref).map(|id| id.fqn(db.db()).display()),
        Some("com.acme.mid.api.MidType".to_string())
    );
    assert_eq!(
        crate::resolve_type_ref_to_id(db.db(), &map, &core_ref).map(|id| id.fqn(db.db()).display()),
        Some("com.acme.core.api.CoreType".to_string())
    );
    assert_eq!(
        crate::resolve_type_ref_to_id(db.db(), &map, &secret_ref)
            .map(|id| id.fqn(db.db()).display()),
        Some("com.acme.core.secret.SecretType".to_string())
    );
    assert_eq!(
        crate::resolve_type_ref_to_id(db.db(), &map, &priv_ref),
        None,
        "package-private types in exported packages must not be imported via import module"
    );

    let funcs = vlie_hir_queries::file_functions(db.db(), app_sf);
    let bws = vlie_hir_queries::function_body(db.db(), funcs[0]);
    let visible = vlie_name_completion::visible_names_at(
        db.db(),
        funcs[0],
        bws.scopes.root,
        crate::Namespace::Type,
        None,
        &crate::WrittenFacts,
    );
    let names: Vec<&str> = visible.iter().map(|c| c.name.as_str()).collect();
    assert!(!names.contains(&"PackagePrivate"), "{names:?}");
    assert!(
        names.contains(&"MidType") && names.contains(&"CoreType"),
        "visible_names_at must include module-imported types, got {names:?}"
    );
}

#[test]
fn java_star_import_shadows_module_import() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/w/mod_a/module-info.java",
        "module com.acme.a { exports com.acme.a.pkg; }",
        Language::Java,
    );
    db.add_file_at(
        "/w/mod_a/com/acme/a/pkg/Widget.java",
        "package com.acme.a.pkg; public class Widget {}",
        Language::Java,
    );
    db.add_file_at(
        "/w/other/com/other/Widget.java",
        "package com.other; public class Widget {}",
        Language::Java,
    );
    let (use_sf, _) = db.add_file_at(
        "/w/use/Use.java",
        "import com.other.*;\nimport module com.acme.a;\nclass Use {}",
        Language::Java,
    );
    db.seal_workspace();

    let map = file_import_map(db.db(), use_sf);
    let widget_ref = vlie_item_tree::TypeRef::named([], Name::new("Widget"));
    assert_eq!(
        crate::resolve_type_ref_to_id(db.db(), &map, &widget_ref)
            .map(|id| id.fqn(db.db()).display()),
        Some("com.other.Widget".to_string()),
        "type-import-on-demand must shadow module-import-on-demand (JLS 6.4.1)"
    );
}

#[test]
fn owner_scan_steps_are_linear_for_deep_nested_star_import() {
    use std::fmt::Write as _;

    // 20-deep nested Java class `p.C0.C1...C19`.
    let mut decl = String::from("package p;\n");
    for i in 0..20 {
        let _ = writeln!(
            decl,
            "public {}class C{i} {{",
            if i == 0 { "" } else { "static " }
        );
    }
    for _ in 0..20 {
        decl.push_str("}\n");
    }

    // 20-segment unresolved star import: `p`, `C0`..`C17`, `Missing`.
    let k = 20usize;
    let mut nested_path = String::from("p");
    for i in 0..18 {
        let _ = write!(nested_path, ".C{i}");
    }
    nested_path.push_str(".Missing");
    let nested_src = format!("package q;\nimport {nested_path}.*;\nclass Use {{}}");

    let mut pkg_path = String::from("a0");
    for i in 1..k {
        let _ = write!(pkg_path, ".a{i}");
    }
    let pkg_src = format!("package q;\nimport {pkg_path}.*;\nclass Use2 {{}}");

    let mut db = TestDb::new();
    db.add_java(&decl);
    let (nested_sf, _) = db.add_java(&nested_src);
    let (pkg_sf, _) = db.add_java(&pkg_src);
    db.seal_workspace();

    super::super::java::OWNER_SCAN_STEPS.with(|steps| steps.set(0));
    let nested_map = file_import_map(db.db(), nested_sf);
    let nested_steps = super::super::java::OWNER_SCAN_STEPS.with(|steps| steps.get());
    assert!(
        nested_map
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::UnresolvedImport),
        "unresolved nested member star import must emit J03001, got {:?}",
        nested_map.diagnostics
    );
    assert!(
        nested_steps <= 2 * k,
        "owner scan must be strictly linear (<= {}), got {nested_steps} (quadratic would be ~{})",
        2 * k,
        k * (k + 1) / 2
    );

    super::super::java::OWNER_SCAN_STEPS.with(|steps| steps.set(0));
    let pkg_map = file_import_map(db.db(), pkg_sf);
    let pkg_steps = super::super::java::OWNER_SCAN_STEPS.with(|steps| steps.get());
    assert!(
        pkg_map
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::PackageDoesNotExist),
        "unresolved package star import must emit J03002, got {:?}",
        pkg_map.diagnostics
    );
    assert!(
        pkg_steps <= 2 * k,
        "package star owner scan must be strictly linear (<= {}), got {pkg_steps}",
        2 * k
    );
}
