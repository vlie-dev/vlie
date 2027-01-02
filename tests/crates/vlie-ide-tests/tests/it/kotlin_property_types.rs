// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use vlie_ide_declaration_rendering::hover;
use vlie_ide_decorations::inlay_hints::{HintKinds, inlay_hints};
use vlie_salsa::{ClasspathInput, JarEntry};
use vlie_test_mocks::TestDb;

/// REQ-8481: member and top-level properties use their initializer or getter.
#[test]
fn kotlin_properties_get_their_types() {
    let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() else {
        assert!(std::env::var_os("CI").is_none());
        return;
    };
    let mut db = TestDb::new();
    let classpath = ClasspathInput::new(db.db(), vec![JarEntry::new(stdlib, [84; 16])].into());
    db.db_mut().set_classpath(classpath);
    let text = include_str!("../../../../../tests/layers/types/kotlin/ImplicitPropertyTypes.kt");
    let file = db.add_kotlin(text).0;
    db.seal_workspace();

    let offset = TextSize::of(&text[..text.find("a.names.size").unwrap() + "a.names.".len()]);
    let hover = hover(db.db(), file, offset).unwrap();
    assert!(
        hover.markdown.contains("val size: Int"),
        "{}",
        hover.markdown
    );

    let kinds = HintKinds {
        types: true,
        parameter_names: false,
        ..Default::default()
    };
    let range = TextRange::up_to(TextSize::of(text));
    let hints: Vec<_> = inlay_hints(db.db(), file, range, kinds)
        .into_iter()
        .map(|hint| (hint.offset, hint.label()))
        .collect();
    let mut expected: Vec<_> = [
        "names",
        "items",
        "memberDelegate",
        "top",
        "computed",
        "topDelegate",
        "localNames",
        "localDelegate",
        "objectNames",
    ]
    .into_iter()
    .map(|name| {
        let at = text.find(name).unwrap() + name.len();
        (TextSize::of(&text[..at]), ": List<String>".to_owned())
    })
    .collect();
    // The fixture's expression-bodied functions show their return types.
    let getter = expected[1].0;
    expected.extend(
        ["sizes(a: A)", "declaredGetter(a: A)", "objectSize()"].map(|signature| {
            let at = text.find(signature).unwrap() + signature.len();
            (TextSize::of(&text[..at]), ": Int".to_owned())
        }),
    );
    expected.sort_by_key(|(offset, _)| *offset);
    assert_eq!(hints, expected);
    let hint = inlay_hints(db.db(), file, TextRange::empty(getter), kinds);
    assert_eq!(hint.len(), 1);
    assert_eq!(hint[0].label(), ": List<String>");
}

#[test]
fn kotlin_properties_only_hint_a_type_that_can_be_inferred() {
    let mut db = TestDb::new();
    let text = include_str!(
        "../../../../../tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_extension-receiver.kt"
    );
    let file = db.add_kotlin(text).0;
    db.seal_workspace();

    let kinds = HintKinds {
        types: true,
        parameter_names: false,
        ..Default::default()
    };
    let hints = inlay_hints(db.db(), file, TextRange::up_to(TextSize::of(text)), kinds);
    let offset = |name: &str| {
        let at = text.find(name).unwrap() + name.len();
        TextSize::of(&text[..at])
    };
    for property in ["healthy", "concatenated"] {
        assert!(
            hints
                .iter()
                .any(|hint| hint.offset == offset(property) && hint.label() == ": String"),
            "{hints:?}"
        );
    }
    for property in ["recursive", "top"] {
        assert!(
            hints.iter().all(|hint| hint.offset != offset(property)),
            "{hints:?}"
        );
    }
}

#[test]
fn property_hints_follow_initializer_edits() {
    let mut db = TestDb::new();
    let text = "class A { val value = 100 }\nval exposed get() = A().value";
    let file = db.add_kotlin(text).0;
    db.seal_workspace();

    let kinds = HintKinds {
        types: true,
        parameter_names: false,
        ..Default::default()
    };
    let labels = |db: &TestDb, text: &str| {
        inlay_hints(db.db(), file, TextRange::up_to(TextSize::of(text)), kinds)
            .into_iter()
            .map(|hint| hint.label())
            .collect::<Vec<_>>()
    };
    assert_eq!(labels(&db, text), [": Int", ": Int"]);

    // Keep the getter's source range stable to exercise its type dependency.
    let edited = text.replace("100", "\"a\"");
    db.set_file_text(file, &edited);
    assert_eq!(labels(&db, &edited), [": String", ": String"]);
}
