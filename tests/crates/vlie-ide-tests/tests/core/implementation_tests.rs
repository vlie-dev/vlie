// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::prelude::*;
use vlie_salsa::TestDb;

use vlie_ide_symbol_queries::implementation::*;

fn at(text: &str, needle: &str, nth: usize) -> TextSize {
    TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
}

fn starts(targets: &[NavTarget]) -> Vec<TextSize> {
    targets.iter().map(|t| t.focus_range.start()).collect()
}

/// REQ-9850, REQ-8608: a class declared in a method body implements the
/// type and its methods.
#[test]
fn implementations_include_local_classes() {
    use vlie_salsa::Language::{Java, Kotlin};
    for (language, text) in [
        (
            Java,
            "interface Shape { void draw(); }\n\
             class User { void f() { class Local implements Shape { public void draw() {} } } }",
        ),
        (
            Kotlin,
            "interface Shape { fun draw() }\n\
             fun f() { class Local : Shape { override fun draw() {} } }\n",
        ),
    ] {
        let mut db = vlie_salsa::TestDb::new();
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        let found = starts(&implementation(db.db(), file, at(text, "Shape", 0)));
        assert_eq!(found, [at(text, "Local", 0)], "{language:?}");
        let found = starts(&implementation(db.db(), file, at(text, "draw", 0)));
        assert_eq!(found, [at(text, "draw", 1)], "{language:?}");

        let shape = vlie_ide_symbol_queries::type_at(db.db(), file, at(text, "Shape", 0)).unwrap();
        let items: Vec<_> = vlie_ide_symbol_queries::subtypes(db.db(), shape)
            .into_iter()
            .filter_map(|t| vlie_ide_navigation_targets::navigation_ext::type_item(db.db(), t))
            .collect();
        assert_eq!(items.len(), 1, "{language:?}");
        assert_eq!(items[0].name, "Local");
        assert!(items[0].symbol.is_none());
        // The item's selection finds the class again, and its supertypes.
        let local =
            vlie_ide_symbol_queries::hierarchy::body_class_at(db.db(), file, at(text, "Local", 0))
                .unwrap();
        assert_eq!(
            vlie_ide_symbol_queries::supertypes(db.db(), local).last(),
            Some(&shape)
        );
    }
}

/// The class file of the abstract class `name`, which extends
/// `superclass`, with `<T> void put(T)` and `<T extends p.S> void get(T)`.
fn generic_class_file(name: &str, superclass: &str) -> Vec<u8> {
    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65, 0, 12];
    let mut utf8 = |text: &str| {
        out.push(1);
        out.extend(u16::try_from(text.len()).unwrap().to_be_bytes());
        out.extend(text.as_bytes());
    };
    for text in [
        "Signature",
        "put",
        "(Ljava/lang/Object;)V",
        "<T:Ljava/lang/Object;>(TT;)V",
        "get",
        "(Lp/S;)V",
        "<T:Lp/S;>(TT;)V",
        name,
        superclass,
    ] {
        utf8(text);
    }
    out.extend([7, 0, 8, 7, 0, 9]);
    // A public abstract class without interfaces and fields.
    out.extend([0x04, 0x21, 0, 10, 0, 11, 0, 0, 0, 0, 0, 2]);
    for method in [2, 5] {
        out.extend([0x04, 0x01, 0, method, 0, method + 1]);
        out.extend([0, 1, 0, 1, 0, 0, 0, 2, 0, method + 2]);
    }
    out.extend([0, 0]);
    out
}

/// The type variables of a library's generic method are read from its
/// class file, so its erasure or a like method overrides it there too.
#[test]
fn a_library_generic_method_is_overridden_by_its_erasure_alone() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("p")).unwrap();
    for (name, superclass) in [("p/Sink", "java/lang/Object"), ("p/Mid", "p/Sink")] {
        let path = dir.path().join(format!("{name}.class"));
        std::fs::write(path, generic_class_file(name, superclass)).unwrap();
    }
    let text = "package p;\nclass S {}\n\
                abstract class B extends Sink { void put(S v) {} void get(S v) {} }\n\
                abstract class C extends Sink { void put(Object v) {} void get(Object v) {} }\n\
                abstract class D extends Sink { <U> void put(U v) {} <U extends S> void get(U v) {} }\n\
                class User { void f(Sink s, Mid m) { s.put(null); s.get(null); m.put(null); } }";
    let mut db = TestDb::new();
    let file = db.add_file_at("src/p/S.java", text, Language::Java).0;
    db.seal_workspace();
    let entry = vlie_salsa::JarEntry::new(dir.path().to_path_buf(), [9; 16]);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry].into());
    db.db_mut().set_classpath(classpath);
    assert_eq!(
        starts(&implementation(db.db(), file, at(text, "put", 3))),
        [at(text, "put", 1), at(text, "put", 2)]
    );
    assert_eq!(
        starts(&implementation(db.db(), file, at(text, "get", 3))),
        [at(text, "get", 0), at(text, "get", 2)]
    );
    let symbol = symbol_at(db.db(), file, at(text, "put", 4)).unwrap();
    let above = overridden(db.db(), symbol_view(db.db(), file), symbol);
    assert_eq!(above.len(), 1, "Mid.put overrides Sink.put");
}
