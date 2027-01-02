// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::DefKind;
use vlie_ide_navigation_targets::target::*;
use vlie_ide_symbol_queries::navigation::def_target;
use vlie_salsa::{Language, VlieDatabase};
use vlie_test_mocks::TestDb;
use {
    vlie_ide_symbol_queries::SymbolKind, vlie_ide_symbol_search::workspace_symbols::LibrarySymbol,
};

#[test]
fn position_targets_follow_cr_and_unicode_boundaries() {
    let source = "α\r😀b\r\nç\nx";
    for (needle, line, column) in [("😀", 2, 1), ("b", 2, 2), ("ç", 3, 1), ("x", 4, 1)] {
        assert_eq!(
            position_offset(source, line, column),
            Some(TextSize::from(source.find(needle).unwrap() as u32)),
            "{needle}"
        );
    }
    assert!(position_offset(source, 2, 3).is_none());
    let mut db = TestDb::new();
    db.add_file_at("p/Box.java", "package p;\rclass Box {}", Language::Java);
    db.add_file_at("p/Other.kt", "package p\rclass Other", Language::Kotlin);
    db.seal_workspace();
    for (position, name) in [("p/Box.java:2:7", "p.Box"), ("p/Other.kt:2:7", "p.Other")] {
        let named = resolve_target(db.db(), name).unwrap();
        assert!(resolve_target(db.db(), position).unwrap() == named);
        assert_eq!(position_target(db.db(), named).as_deref(), Some(position));
    }
}

#[test]
fn java_targets_round_trip_and_disambiguate() {
    let mut db = TestDb::new();
    db.add_file_at("p/Box.java", "package p;\nclass Box { Box(int n) {} int value; void value() {} void put(int n) {} void put(long n) {} class Inner {} }", Language::Java);
    db.seal_workspace();
    let db = db.db();
    assert!(matches!(
        resolve_target(db, "p/Box.java:1:9"),
        Err(TargetError::NotFound)
    ));
    let boxed = resolve_target(db, "p.Box").unwrap();
    assert!(resolve_target(db, "Box").unwrap() == boxed);
    assert!(resolve_target(db, "p/Box.java::Box").unwrap() == boxed);
    assert!(resolve_target(db, "p/Box.java:2:7").unwrap() == boxed);
    let Err(TargetError::Ambiguous(candidates)) = resolve_target(db, "p.Box#put") else {
        panic!("expected both overloads");
    };
    assert_eq!(candidates.len(), 2);
    for candidate in candidates {
        assert!(resolve_target(db, &candidate.target).unwrap() == candidate.declaration);
    }
    assert_ambiguous_round_trip(db, "p.Box#value", 2);
    assert_source_declarations_round_trip(db);
    for target in [
        "p.Box",
        "p.Box#value@field",
        "p.Box#value()",
        "p.Box#<init>(int)",
        "p.Box.Inner",
        "p.Box#put(int)",
        "p.Box#put(long)",
    ] {
        let decl = resolve_target(db, target).unwrap();
        assert!(resolve_target(db, &canonical_target(db, decl).unwrap()).unwrap() == decl);
    }
}

#[test]
fn kotlin_package_and_facade_targets_agree() {
    let mut db = TestDb::new();
    db.add_file_at(
        "k/Users.kt",
        "package k\nfun find() = 1\nval count = 2\nclass Box(val name: String) { fun put() {} }\nfun `top level`() = 1",
        Language::Kotlin,
    );
    db.add_file_at(
        "k/Other.kt",
        "@file:JvmName(\"Custom\")\npackage k\nfun other() = 3\nval extra = 4",
        Language::Kotlin,
    );
    db.seal_workspace();
    let db = db.db();
    assert_source_declarations_round_trip(db);
    for (package, facade) in [
        ("k.find", "k.UsersKt#find"),
        ("k.count", "k.UsersKt#count"),
        ("k.other", "k.Custom#other"),
        ("k.extra", "k.Custom#extra"),
        ("k.Box", "Box"),
        ("k.Box", "k/Users.kt::Box"),
        ("k.top level", "top level"),
        ("k.top level", "k.UsersKt#top level"),
        ("k.find", "k/Users.kt:2:5"),
        ("k.count", "count"),
        ("k.Box#put", "k/Users.kt::put"),
    ] {
        let decl = resolve_target(db, package).unwrap();
        assert!(resolve_target(db, facade).unwrap() == decl);
        assert!(resolve_target(db, &canonical_target(db, decl).unwrap()).unwrap() == decl);
    }
}

#[test]
fn binary_library_targets_round_trip() {
    let (db, _, _dir) = vlie_ide_tests::test_jar::nameless_box("class User {}", None);
    let db = db.db();
    let Err(TargetError::Ambiguous(candidates)) = resolve_target(db, "p.Box#take") else {
        panic!("expected library overloads");
    };
    assert_eq!(candidates.len(), 2);
    for candidate in candidates {
        assert!(resolve_target(db, &candidate.target).unwrap() == candidate.declaration);
    }
    let constructor = resolve_target(db, "p.Box#<init>").unwrap();
    assert!(resolve_target(db, "<init>").unwrap() == constructor);
    let decl = resolve_target(db, "p.Box#put").unwrap();
    assert!(resolve_target(db, &canonical_target(db, decl).unwrap()).unwrap() == decl);
}

#[test]
fn duplicate_qualified_names_have_independent_file_targets() {
    let mut db = TestDb::new();
    db.add_file_at("one/Box.java", "package p; class Box {}", Language::Java);
    db.add_file_at(
        "two/Box.java",
        "package p; class Box { Box(int n) {} int value; }",
        Language::Java,
    );
    db.seal_workspace();
    let db = db.db();
    let Err(TargetError::Ambiguous(candidates)) = resolve_target(db, "p.Box") else {
        panic!("expected both declarations");
    };
    assert_eq!(candidates.len(), 2);
    assert_eq!(candidates[0].target, "one/Box.java::Box");
    assert_eq!(candidates[1].target, "two/Box.java::Box");
    for candidate in candidates {
        assert!(resolve_target(db, &candidate.target).unwrap() == candidate.declaration);
    }
    assert!(matches!(
        resolve_target(db, "one/Box.java:0:1"),
        Err(TargetError::Invalid)
    ));
    assert!(matches!(
        resolve_target(db, "one/Box.java:999:1"),
        Err(TargetError::NotFound)
    ));
    assert!(matches!(
        resolve_target(db, "missing"),
        Err(TargetError::NotFound)
    ));
}

#[test]
fn source_records_and_extension_properties_have_distinct_targets() {
    let mut db = TestDb::new();
    db.add_file_at(
        "p/Pt.java",
        "package p; record Pt(int x) {}",
        Language::Java,
    );
    db.add_file_at("p/K.kt", "package p\nclass K { fun `with spaces`() {} }\nval Int.tag get() = 1\nval String.tag get() = 2", Language::Kotlin);
    db.seal_workspace();
    let db = db.db();
    assert_source_declarations_round_trip(db);
    let record = resolve_target(db, "p.Pt").unwrap();
    assert!(resolve_target(db, "Pt").unwrap() == record);
    assert!(resolve_target(db, "p/Pt.java::Pt").unwrap() == record);
    let method = resolve_target(db, "p.K#with spaces").unwrap();
    assert!(resolve_target(db, "with spaces").unwrap() == method);
    assert!(resolve_target(db, &canonical_target(db, method).unwrap()).unwrap() == method);
    assert_ambiguous_round_trip(db, "p.tag", 2);
    assert!(matches!(
        resolve_target(db, "p.KKt#tag@property(Int)"),
        Ok(DefKind::Property(_))
    ));
}

fn assert_source_declarations_round_trip(db: &VlieDatabase) {
    for file in files(db) {
        for symbol in vlie_ide_symbol_search::workspace_symbols::file_symbols(db, file).iter() {
            let decl = vlie_ide_symbol_queries::symbol_at(db, file, symbol.selection_range.start())
                .unwrap();
            let target = canonical_target(db, decl).unwrap();
            assert!(resolve_target(db, &target).unwrap() == decl, "{target}");
            if let DefKind::Type(owner) = decl {
                for member in vlie_declaration_index::type_decl_in(db, ClassViewKey::POOL, owner)
                    .members(db)
                    .iter()
                {
                    if member.source_location.is_some() {
                        let decl = vlie_ide_symbol_queries::symbol::member_symbol(owner, member);
                        let target = canonical_target(db, decl).unwrap();
                        assert!(resolve_target(db, &target).unwrap() == decl, "{target}");
                    }
                }
            }
        }
    }
}

fn assert_ambiguous_round_trip(db: &VlieDatabase, query: &str, count: usize) {
    let Err(TargetError::Ambiguous(candidates)) = resolve_target(db, query) else {
        panic!("expected ambiguity for {query}");
    };
    assert_eq!(candidates.len(), count, "{query}");
    for candidate in candidates {
        assert!(
            resolve_target(db, &candidate.target).unwrap() == candidate.declaration,
            "{}",
            candidate.target
        );
    }
}

#[test]
fn library_field_and_record_accessor_targets_round_trip() {
    use std::io::Write as _;
    // Class files compiled with javac -g:none from `package lib; public record
    // Rec(int x) {}` and `package com.sun.x; public class Foo { public int v;
    // public int v() { return v; } public void go() {} }`. Keep the bytes in
    // the fixture so the test needs neither javac nor a repository-external jar.
    let dir = tempfile::tempdir().unwrap();
    let jar = dir.path().join("targets.jar");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
    for (path, hex) in [
        ("lib/Rec.class", "cafebabe0000004500300a000200030700040c000500060100106a6176612f6c616e672f5265636f72640100063c696e6974
3e010003282956090008000907000a0c000b000c0100076c69622f5265630100017801000149120000000e0c000f00100100
08746f537472696e6701001d284c6c69622f5265633b294c6a6176612f6c616e672f537472696e673b12000000120c001300
1401000868617368436f646501000c284c6c69622f5265633b294912000000160c00170018010006657175616c7301001e28
4c6c69622f5265633b4c6a6176612f6c616e672f4f626a6563743b295a01000428492956010004436f64650100104d657468
6f64506172616d657465727301001428294c6a6176612f6c616e672f537472696e673b010003282949010015284c6a617661
2f6c616e672f4f626a6563743b295a0100065265636f7264010010426f6f7473747261704d6574686f647308000b0f010007
0f0600240a002500260700270c0028002901001f6a6176612f6c616e672f72756e74696d652f4f626a6563744d6574686f64
73010009626f6f7473747261700100b1284c6a6176612f6c616e672f696e766f6b652f4d6574686f6448616e646c6573244c
6f6f6b75703b4c6a6176612f6c616e672f537472696e673b4c6a6176612f6c616e672f696e766f6b652f5479706544657363
726970746f723b4c6a6176612f6c616e672f436c6173733b4c6a6176612f6c616e672f537472696e673b5b4c6a6176612f6c
616e672f696e766f6b652f4d6574686f6448616e646c653b294c6a6176612f6c616e672f4f626a6563743b01000c496e6e65
72436c617373657307002c0100256a6176612f6c616e672f696e766f6b652f4d6574686f6448616e646c6573244c6f6f6b75
7007002e01001e6a6176612f6c616e672f696e766f6b652f4d6574686f6448616e646c65730100064c6f6f6b757000310008
0002000000010012000b000c000000050001000500190002001a00000016000200020000000a2ab700012a1bb50007b10000
0000001b0000000501000b00000011000f001c0001001a0000001300010001000000072aba000d0000b00000000000110013
001d0001001a0000001300010001000000072aba00110000ac0000000000110017001e0001001a0000001400020002000000
082a2bba00150000ac000000000001000b001d0001001a0000001100010001000000052ab40007ac000000000003001f0000
00080001000b000c000000200000000c000100230003000800210022002a0000000a0001002b002d002f0019"),
        ("com/sun/x/Foo.class", "cafebabe0000004500100a000200030700040c000500060100106a6176612f6c616e672f4f626a6563740100063c696e6974
3e010003282956090008000907000a0c000b000c01000d636f6d2f73756e2f782f466f6f0100017601000149010004436f64
65010003282949010002676f002100080002000000010001000b000c000000030001000500060001000d0000001100010001
000000052ab70001b1000000000001000b000e0001000d0000001100010001000000052ab40007ac000000000001000f0006
0001000d0000000d0000000100000001b1000000000000"),
    ] {
        let hex: String = hex.split_whitespace().collect();
        let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i+2],16).unwrap()).collect();
        zip.start_file(path, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(&bytes).unwrap();
    }
    zip.finish().unwrap();
    let mut db = TestDb::new();
    let text = "class User { com.sun.x.Foo f; void use() { f.go(); } }";
    db.add_file_at("src/User.java", text, Language::Java);
    db.seal_workspace();
    let cp = vlie_salsa::ClasspathInput::new(
        db.db(),
        vec![vlie_salsa::JarEntry::new(jar, [92; 16])].into(),
    );
    db.db_mut().set_classpath(cp);
    let db = db.db();
    assert_ambiguous_round_trip(db, "lib.Rec#x", 2);
    assert_ambiguous_round_trip(db, "com.sun.x.Foo#v", 2);
    let foo = resolve_target(db, "com.sun.x.Foo").unwrap();
    assert!(resolve_target(db, &canonical_target(db, foo).unwrap()).unwrap() == foo);
    let go = resolve_target(db, "com.sun.x.Foo#go").unwrap();
    assert!(resolve_target(db, &canonical_target(db, go).unwrap()).unwrap() == go);
    for (name, expected) in [("Foo", foo), ("go", go)] {
        let position = format!("src/User.java:1:{}", text.find(name).unwrap() + 1);
        assert!(
            resolve_target(db, &position).unwrap() == expected,
            "{position}"
        );
    }
}

#[test]
fn kotlin_library_package_and_multifile_facade_targets_agree() {
    let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() else {
        assert!(std::env::var_os("CI").is_none());
        return;
    };
    let mut db = TestDb::new();
    let cp = vlie_salsa::ClasspathInput::new(
        db.db(),
        vec![vlie_salsa::JarEntry::new(stdlib, [93; 16])].into(),
    );
    db.db_mut().set_classpath(cp);
    db.seal_workspace();
    let db = db.db();
    let one = resolve_target(db, "kotlin.jvm.JvmClassMappingKt#javaPrimitiveType").unwrap();
    assert!(resolve_target(db, &canonical_target(db, one).unwrap()).unwrap() == one);
    assert!(resolve_target(db, "kotlin.jvm.javaPrimitiveType").unwrap() == one);
    let candidates = |query| match resolve_target(db, query) {
        Err(TargetError::Ambiguous(candidates)) => candidates
            .into_iter()
            .map(|candidate| candidate.target)
            .collect::<Vec<_>>(),
        other => panic!("expected ambiguity for {query}: {:?}", other.err()),
    };
    assert_eq!(
        candidates("kotlin.collections.listOf"),
        candidates("kotlin.collections.CollectionsKt#listOf")
    );
    assert_eq!(
        candidates("listOf"),
        candidates("kotlin.collections.CollectionsKt#listOf")
    );
    assert_ambiguous_round_trip(db, "kotlin.collections.ArraysKt___ArraysKt#lastIndex", 9);
    assert_ambiguous_round_trip(db, "kotlin.collections.ArraysKt___ArraysKt#indices", 9);
}

#[test]
fn anonymous_class_targets_round_trip_at_the_opening_keyword() {
    let mut db = TestDb::new();
    db.add_file_at(
        "p/Base.java",
        "package p; class Base {} class Use { Base x = new Base() {}; }",
        Language::Java,
    );
    db.add_file_at(
        "p/Use.kt",
        "package p\nfun make() = object : Base() {}",
        Language::Kotlin,
    );
    db.seal_workspace();
    let db = db.db();
    let DefKind::Type(base) = resolve_target(db, "p.Base").unwrap() else {
        panic!("a class");
    };
    let subtypes = vlie_ide_symbol_queries::hierarchy::subtypes(db, base);
    assert_eq!(subtypes.len(), 2);
    for subtype in subtypes {
        let declaration = DefKind::Type(subtype);
        let target = canonical_target(db, declaration).unwrap();
        assert!(
            resolve_target(db, &target).unwrap() == declaration,
            "{target}"
        );
        let nav = def_target(db, &declaration).unwrap();
        assert!(
            vlie_ide_symbol_queries::navigation::declaration_for_target(db, &nav)
                == Some(declaration)
        );
    }
}

#[test]
fn local_class_targets_round_trip_at_the_name() {
    let mut db = TestDb::new();
    db.add_file_at(
        "p/Base.java",
        "package p; class Base {} class Use { void f() { class Local extends Base {} } }",
        Language::Java,
    );
    db.add_file_at(
        "p/Use.kt",
        "package p\nfun make() { class Local : Base() }",
        Language::Kotlin,
    );
    db.seal_workspace();
    let db = db.db();
    let DefKind::Type(base) = resolve_target(db, "p.Base").unwrap() else {
        panic!("a class");
    };
    let subtypes = vlie_ide_symbol_queries::hierarchy::subtypes(db, base);
    assert_eq!(subtypes.len(), 2);
    for subtype in subtypes {
        let declaration = DefKind::Type(subtype);
        let target = canonical_target(db, declaration).unwrap();
        assert!(
            resolve_target(db, &target).unwrap() == declaration,
            "{target}"
        );
        let nav = def_target(db, &declaration).unwrap();
        assert!(
            vlie_ide_symbol_queries::navigation::declaration_for_target(db, &nav)
                == Some(declaration)
        );
    }
}

#[test]
fn default_package_target_has_no_leading_slash_form() {
    let dir = tempfile::tempdir().unwrap();
    let jar = vlie_ide_tests::library_jar::library_jar(dir.path(), "Solo", &[("run", "()V")]);
    let mut db = TestDb::new();
    db.add_java("class User {}");
    db.seal_workspace();
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![jar].into());
    db.db_mut().set_classpath(classpath);
    let db = db.db();
    let ty = resolve_target(db, "Solo").unwrap();
    let ty_forms = forms(db, ty);
    assert!(
        ty_forms.iter().all(|form| !form.starts_with('/')),
        "{ty_forms:?}"
    );
    assert_eq!(canonical_target(db, ty).unwrap(), "Solo");

    let method = resolve_target(db, "Solo#run").unwrap();
    let method_forms = forms(db, method);
    assert!(
        method_forms.iter().all(|form| !form.starts_with('/')),
        "{method_forms:?}"
    );
    assert_eq!(canonical_target(db, method).unwrap(), "Solo#run");
}

#[test]
fn indexed_declarations_fallback_ignores_workspace_and_is_deterministic() {
    let mut db = TestDb::new();
    db.add_file_at(
        "one/Util.kt",
        "@file:JvmName(\"Util\")\npackage p\nfun helper() = 1\n",
        Language::Kotlin,
    );
    db.add_file_at(
        "two/Util.kt",
        "@file:JvmName(\"Util\")\npackage p\nfun helper() = 2\n",
        Language::Kotlin,
    );
    db.seal_workspace();
    let db = db.db();
    let symbol = LibrarySymbol {
        name: "helper".into(),
        container: "p".into(),
        fqn: "p.helper".into(),
        kind: SymbolKind::Function,
    };
    // Workspace declarations with the same qualified name must not leak into
    // the library-index fallback.
    assert!(library::indexed_declarations(db, &symbol).is_empty());
}
