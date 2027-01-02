// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_salsa::{ClasspathInput, SourceFile, TestDb};
use vlie_type_model::Type;

use vlie_ide_symbol_queries::callables::{CallableLookup, kotlin_callables};
use vlie_ide_tests::test_fixtures::{fixture, use_archives};

/// The declared type of the property `name` of `file`.
fn type_of<'db>(db: &'db TestDb, file: SourceFile, name: &str) -> Type<'db> {
    let db = db.db();
    let declared = vlie_item_tree::queries::item_tree(db, file)
        .items
        .iter()
        .find_map(|item| match item {
            vlie_item_tree::Item::Property(p) if p.name.as_str() == name => p.type_ref.as_ref(),
            _ => None,
        })
        .expect("a property with a declared type");
    let imports = vlie_name_resolution::file_import_map(db, file);
    vlie_inference_bodies::resolve_type_ref_with_owner(db, &imports, declared, None)
}

/// An extension is found whichever name of the receiver's class its
/// declaration writes, in source and in an archive, and on the interfaces
/// only the JVM class of a builtin has.
#[test]
fn a_receiver_finds_the_extensions_on_its_jvm_names() {
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry().cloned() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let mut db = TestDb::new();
    let text = "package u\nval ints: IntArray = TODO()\nval names: Array<String> = TODO()\n\
        val number: Int = 1\nval text: String = \"\"\nval list: List<String> = TODO()\n\
        val boxed: java.lang.Integer = TODO()\n\
        fun java.lang.Integer.ofInteger() {}\nfun Int.ofInt() {}\n\
        fun java.io.Serializable.ofSerializable() {}\nfun Cloneable.ofCloneable() {}\n";
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();
    use_archives(
        &mut db,
        [
            fixture("stdlib-slice.jar"),
            fixture("kotlin-renamed-facade.jar"),
        ],
    );
    let mut jars = db.db().classpath().unwrap().jars(db.db()).to_vec();
    jars.push(jdk);
    let classpath = ClasspathInput::new(db.db(), jars.into());
    db.db_mut().set_classpath(classpath);
    for (property, expected) in [
        (
            "ints",
            vec!["ofSerializable", "saved", "ofCloneable", "copied"],
        ),
        (
            "names",
            vec!["ofSerializable", "saved", "ofCloneable", "copied"],
        ),
        ("text", vec!["ofSerializable", "saved"]),
        (
            "number",
            vec![
                "ofInt",
                "ofInteger",
                "plain",
                "wrapped",
                "ofSerializable",
                "saved",
            ],
        ),
        (
            "boxed",
            vec![
                "ofInt",
                "ofInteger",
                "plain",
                "wrapped",
                "ofSerializable",
                "saved",
            ],
        ),
        ("list", vec!["platform"]),
    ] {
        let receiver = type_of(&db, file, property);
        let found: Vec<SmolStr> =
            kotlin_callables(db.db(), file, CallableLookup::Receiver(receiver))
                .into_iter()
                .filter(|c| matches!(&*c.package, "u" | "lib.tools"))
                .map(|c| c.name)
                .filter(|name| name != "present")
                .collect();
        assert_eq!(found, expected, "{property}");
        // One name alone finds the same declaration.
        for name in expected {
            let lookup = CallableLookup::Extension { receiver, name };
            let found = kotlin_callables(db.db(), file, lookup);
            assert_eq!(found.len(), 1, "{property}: {name}");
        }
    }
}
