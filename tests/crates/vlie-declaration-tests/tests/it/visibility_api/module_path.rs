// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_declaration_visibility::module_path::path_modules;
use vlie_salsa::{ClasspathInput, TestDb};

use crate::archive_fixture::{descriptor, jar};

#[test]
fn a_module_path_selects_first_names_and_orders_directory_children() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let children = dir.join("children");
    std::fs::create_dir(&children).unwrap();
    let explicit = |root: &std::path::Path, file, name| {
        jar(
            root,
            file,
            &[
                (
                    "module-info.class",
                    descriptor(name, &["+dependency"], &[("api", &[])]),
                ),
                ("api/Type.class", vec![]),
                ("hidden/Type.class", vec![]),
            ],
        )
    };
    let a = explicit(&children, "a.jar", "same");
    let z = explicit(&children, "z.jar", "same");
    let first = explicit(dir, "first.jar", "first");
    let hidden = explicit(dir, "hidden.jar", "hidden");
    let automatic = jar(&children, "automatic.jar", &[("auto/Type.class", vec![])]);
    let mut fixture = TestDb::new();
    fixture.seal_workspace();
    let entries = [z, hidden, automatic, first.clone(), a];
    let input = ClasspathInput::new(fixture.db(), Arc::from(entries));
    fixture.db_mut().set_classpath(input);
    let db = fixture.db();
    let options = [first.path, children];
    let modules = path_modules(db, &options);
    let names = |modules: Vec<&vlie_declaration_visibility::module_path::PathModule>| {
        modules
            .iter()
            .map(|module| module.name.as_str().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(modules.in_order().collect()),
        ["first", "same", "automatic", "same"]
    );
    assert_eq!(
        names(modules.selected().collect()),
        ["first", "same", "automatic"]
    );
    assert!(std::ptr::eq(
        modules.named("same").unwrap(),
        modules.of_archive(4).unwrap()
    ));
    assert_eq!(modules.of_archive(0).unwrap().name, "same");
    assert!(modules.of_archive(1).is_none());
    assert!(modules.named("hidden").is_none());
    assert!(modules.named("automatic").unwrap().is_automatic());
    assert_eq!(modules.named("same").unwrap().packages, ["api", "hidden"]);
    assert!(!modules.is_empty());
    assert!(path_modules(db, &[]).is_empty());
    assert!(path_modules(db, &[dir.join("absent")]).is_empty());
    assert!(Arc::ptr_eq(&modules, &path_modules(db, &options)));
}
