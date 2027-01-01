// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use super::*;
use vlie_binary_declarations::TypeRef;

pub(super) fn member(
    name: &str,
    kind: MemberKind,
    params: Vec<TypeRef>,
    ret: Option<TypeRef>,
) -> MemberStub {
    MemberStub {
        name: name.into(),
        kind,
        signature: vlie_binary_declarations::MemberSignature {
            param_types: params,
            return_type: ret,
            ..Default::default()
        },
        ..Default::default()
    }
}

pub(super) fn stub(fqn: &str, members: Vec<MemberStub>) -> ClassStub {
    ClassStub {
        fqn: fqn.into(),
        members,
        ..Default::default()
    }
}

pub(super) fn document(text: String, language: Language) -> LibraryDocument {
    LibraryDocument {
        archive: "00".into(),
        binary_name: "p/Box".into(),
        language,
        text: text.into(),
        from_source: false,
    }
}

pub(super) fn method(name: &str, params: Vec<TypeRef>, ret: Option<TypeRef>) -> MemberStub {
    member(
        name,
        MemberKind::Method {
            is_static: false,
            is_default: false,
            is_vararg: false,
        },
        params,
        ret,
    )
}

/// ADR-0448: a rendered Java stub parses, and a member's range in it
/// spans that member's declaration.
#[test]
fn a_rendered_java_stub_locates_its_members() {
    let fqn = FqName::new("p".into(), Box::new(["Box".into()]));
    let class = stub(
        "p.Box",
        vec![
            method("size", vec![], Some(TypeRef::simple("int"))),
            method(
                "put",
                vec![TypeRef::simple("java.lang.String"), TypeRef::simple("int")],
                None,
            ),
            member(
                "LIMIT",
                MemberKind::Field {
                    is_static: true,
                    is_volatile: false,
                },
                vec![],
                Some(TypeRef::simple("long")),
            ),
        ],
    );
    let doc = document(render_java(&class, &[]), Language::Java);
    assert!(
        doc.text
            .contains("public void put(String arg0, int arg1) {}"),
        "{}",
        doc.text
    );
    for m in &class.members {
        let (full, focus) =
            locate(&Parsed::of(&doc), &fqn, Some(m)).unwrap_or_else(|| panic!("{}", doc.text));
        assert_eq!(&doc.text[focus], m.name.as_str());
        assert!(full.contains_range(focus));
    }
    let (_, focus) = locate(&Parsed::of(&doc), &fqn, None).unwrap();
    assert_eq!(&doc.text[focus], "Box");
}

/// A rendered stub names a parameter the class file names, and `argN` for
/// one it leaves nameless, which a declaration needs to parse.
#[test]
fn a_rendered_stub_keeps_the_parameter_names_a_class_file_gives() {
    let mut put = method(
        "put",
        vec![TypeRef::simple("java.lang.String"), TypeRef::simple("int")],
        None,
    );
    put.signature.param_names = Box::new([Some("key".into()), None]);
    let class = stub("p.Box", vec![put]);
    let text = render_java(&class, &[]);
    assert!(
        text.contains("public void put(String key, int arg1) {}"),
        "{text}"
    );
}

/// A Kotlin class renders as Kotlin, its property once and without its
/// accessors, and the property is located by name.
#[test]
fn a_rendered_kotlin_stub_shows_properties_without_accessors() {
    let fqn = FqName::new("p".into(), Box::new(["Box".into()]));
    let mut class = stub(
        "p.Box",
        vec![
            member(
                "size",
                MemberKind::Property {
                    is_static: false,
                    is_var: true,
                    is_const: false,
                    is_lateinit: false,
                    getter: Some("getSize".into()),
                    setter: Some("setSize".into()),
                    backing_field: None,
                },
                vec![],
                Some(TypeRef::simple("int")),
            ),
            method("getSize", vec![], Some(TypeRef::simple("int"))),
            method("grow", vec![TypeRef::simple("int")], None),
        ],
    );
    class.kotlin_info = Some(vlie_binary_declarations::KotlinClassInfo::default());
    let doc = document(render_kotlin(&class, &[]), Language::Kotlin);
    assert!(doc.text.contains("var size: Int"), "{}", doc.text);
    assert!(!doc.text.contains("getSize"), "{}", doc.text);
    assert!(doc.text.contains("fun grow(arg0: Int)"), "{}", doc.text);
    let (_, focus) = locate(&Parsed::of(&doc), &fqn, Some(&class.members[0])).unwrap();
    assert_eq!(&doc.text[focus], "size");
}

/// A database whose classpath is the detected JDK's `ct.sym` at release
/// 17, as a project with a build model reads it, or `None` on a machine
/// without one.
fn ct_sym_db(text: &str) -> Option<(vlie_salsa::TestDb, vlie_salsa::SourceFile)> {
    let image = vlie_binary_archives::detect_jdk().path()?.to_path_buf();
    let ct_sym = vlie_library_index::jdk_release_view(&image, 17)?;
    let mut db = vlie_salsa::TestDb::new();
    let (file, _) = db.add_java(text);
    let entry = vlie_salsa::JarEntry::at_release(ct_sym, [7u8; 16], 17);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry]);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    Some((db, file))
}

/// ADR-0448: a JDK class read through `ct.sym`, whose entries are
/// `<releases>/<module>/<path>.sig`, opens as `java/lang/String` with
/// the member's name at its focus, and a nested class opens its
/// top-level class's document, which the `vlie-lib` path finds again.
#[test]
fn a_ct_sym_class_opens_by_its_binary_name() {
    let text = "import java.util.Map;\n\
                class A { String f(Map.Entry<String, String> e) { \
                return String.format(\"%s\", e); } }";
    let Some((db, file)) = ct_sym_db(text) else {
        return;
    };
    let at = |needle: &str| rowan::TextSize::from(text.find(needle).unwrap() as u32);
    let library = |found: Vec<crate::Destination>| match found.into_iter().next() {
        Some(crate::Destination::Library(location)) => location,
        other => panic!("not a library destination: {other:?}"),
    };
    let format = library(vlie_ide_navigation_targets::navigation_ext::definition(db.db(), file, at("format")));
    assert_eq!(format.document.binary_name, "java/lang/String");
    assert_eq!(&format.document.text[format.focus_range], "format");
    let entry = library(vlie_ide_navigation_targets::navigation_ext::definition(db.db(), file, at("Entry")));
    assert_eq!(entry.document.binary_name, "java/util/Map");
    assert_eq!(&entry.document.text[entry.focus_range], "Entry");
    let again = library_document_at(db.db(), &entry.document.path()).unwrap();
    assert_eq!(again.text, entry.document.text);
}

/// ADR-0448: a library supertype has a hierarchy item in its class's
/// document, and the symbol the item carries names the same type and
/// member again; an index past the members names nothing.
#[test]
fn a_library_hierarchy_item_names_its_symbol_again() {
    let text = "class A extends java.util.AbstractList<String> { \
                public String get(int i) { return String.valueOf(i); } \
                public int size() { return 0; } }";
    let Some((db, file)) = ct_sym_db(text) else {
        return;
    };
    let a = vlie_ide_symbol_queries::type_at(db.db(), file, rowan::TextSize::from(6)).unwrap();
    let supers = crate::hierarchy::supertypes(db.db(), a);
    let item = vlie_ide_navigation_targets::navigation_ext::type_item(db.db(), supers[0]).unwrap();
    assert_eq!(item.name, "AbstractList");
    let crate::Destination::Library(location) = &item.target else {
        panic!("not a library item: {item:?}");
    };
    assert_eq!(location.document.binary_name, "java/util/AbstractList");
    let id = location.symbol.as_ref().unwrap();
    assert!(id.resolve(db.db()) == Some(DefKind::Type(supers[0])));
    assert!(id.archive.is_some());

    let at = rowan::TextSize::from(text.find("valueOf").unwrap() as u32);
    let Some(crate::Destination::Library(value_of)) =
        vlie_ide_navigation_targets::navigation_ext::definition(db.db(), file, at).into_iter().next()
    else {
        panic!("String.valueOf has no library destination");
    };
    let id = value_of.symbol.clone().unwrap();
    let symbol = id.resolve(db.db()).unwrap();
    assert_eq!(
        library_location_in(db.db(), vlie_declaration_index::ClassViewKey::POOL, &symbol),
        Some(value_of.clone())
    );
    let gone = crate::symbol::SymbolId {
        key: format!("{}#noSuchMember()", value_of.document.binary_name).into(),
        ..id.clone()
    };
    assert!(gone.resolve(db.db()).is_none());
    let elsewhere = crate::symbol::SymbolId {
        archive: Some("00".into()),
        ..id.clone()
    };
    assert!(elsewhere.resolve(db.db()).is_none());
}

/// SPC-0280: requests on a library document answer from the library: a
/// declared name is its member, with its hover, and a type in the
/// class's header leads to that type's own document.
#[test]
fn a_library_document_answers_from_the_library() {
    let text = "class A { String f() { return String.format(\"%d\", 1); } }";
    let Some((db, file)) = ct_sym_db(text) else {
        return;
    };
    let at = rowan::TextSize::from(text.find("format").unwrap() as u32);
    let Some(crate::Destination::Library(format)) =
        vlie_ide_navigation_targets::navigation_ext::definition(db.db(), file, at).into_iter().next()
    else {
        panic!("String.format has no library destination");
    };
    let document = &format.document;
    let (symbol, range) = library_symbol_at(db.db(), document, format.focus_range.start()).unwrap();
    assert_eq!(range, format.focus_range);
    assert_eq!(
        library_location_in(db.db(), vlie_declaration_index::ClassViewKey::POOL, &symbol),
        Some(format.clone())
    );
    let hover = library_hover(db.db(), document, format.focus_range.start()).unwrap();
    assert!(hover.markdown.contains("format"), "{}", hover.markdown);

    let header = document.text.find("class String").unwrap();
    let comparable = header + document.text[header..].find("Comparable").unwrap();
    let to = library_definition(db.db(), document, rowan::TextSize::from(comparable as u32));
    let Some(crate::Destination::Library(to)) = to.into_iter().next() else {
        panic!("Comparable in String's header leads nowhere");
    };
    assert_eq!(to.document.binary_name, "java/lang/Comparable");
    assert_eq!(&to.document.text[to.focus_range], "Comparable");
}

/// REQ-8607: type definition on a class file's method leads to the
/// class its signature returns, from a workspace call and from the
/// method's declaration in its library document alike.
#[test]
fn a_library_member_leads_to_its_declared_type() {
    let text = "class A { Object f(String s) { return s.subSequence(0, 1); } }";
    let Some((db, file)) = ct_sym_db(text) else {
        return;
    };
    let at = rowan::TextSize::from(text.find("subSequence").unwrap() as u32);
    let Some(crate::Destination::Library(to)) =
        vlie_ide_navigation_targets::navigation_ext::type_definition(db.db(), file, at).into_iter().next()
    else {
        panic!("String.subSequence has no type definition");
    };
    assert_eq!(to.document.binary_name, "java/lang/CharSequence");
    let Some(crate::Destination::Library(method)) =
        vlie_ide_navigation_targets::navigation_ext::definition(db.db(), file, at).into_iter().next()
    else {
        panic!("String.subSequence has no library destination");
    };
    let found = library_type_definition(db.db(), &method.document, method.focus_range.start());
    let Some(crate::Destination::Library(from_library)) = found.into_iter().next() else {
        panic!("subSequence in String's document has no type definition");
    };
    assert_eq!(from_library.document.binary_name, "java/lang/CharSequence");
}

/// A document's path parses back to its archive and binary name, and a
/// path a client made up to climb out of the archive parses to nothing.
#[test]
fn a_document_path_round_trips_and_rejects_traversal() {
    let doc = LibraryDocument {
        archive: "0a1b".into(),
        binary_name: "java/util/Map".into(),
        language: Language::Java,
        text: "".into(),
        from_source: true,
    };
    assert_eq!(
        parse_document_path(&doc.path()),
        Some(("0a1b", "java.util.Map".to_owned()))
    );
    assert_eq!(
        parse_document_path("/0a1b/kotlin/collections/CollectionsKt.kt"),
        Some(("0a1b", "kotlin.collections.CollectionsKt".to_owned()))
    );
    for archive in ["0a1b-17", "0a1b.commonMain", "0a1b-17.web_Main2"] {
        assert_eq!(
            parse_document_path(&format!("{archive}/p/A.kt")),
            Some((archive, "p.A".to_owned())),
            "{archive}"
        );
    }
    for bad in [
        "0a1b/../etc/passwd.java",
        "0a1b./A.java",
        "0a1b.common.Main/A.java",
        "0a1b.web-Main/A.java",
        "0a1b//A.java",
        "zz/A.java",
        "0a1b/A.class",
        "/A.java",
    ] {
        assert_eq!(parse_document_path(bad), None, "{bad}");
    }
}

/// A binary name an archive's class file spells to climb out of the
/// copies' directory has no relative path, and a plain one has its own.
#[test]
fn a_climbing_binary_name_has_no_relative_path() {
    let named = |binary_name: &str| LibraryDocument {
        archive: "0a1b".into(),
        binary_name: binary_name.into(),
        language: Language::Java,
        text: "".into(),
        from_source: false,
    };
    assert_eq!(
        named("java/util/Map").relative_path(),
        Some(PathBuf::from("0a1b/java/util/Map.java"))
    );
    for bad in ["../../evil", "a/../../evil", "/etc/evil", "a\\..\\evil"] {
        assert_eq!(named(bad).relative_path(), None, "{bad}");
    }
}

/// A minimal Java 8 class `name` with a public field `value` of the type
/// `descriptor` names.
fn field_class(name: &str, descriptor: &str) -> Vec<u8> {
    let mut bytes = vec![0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 52, 0, 7];
    for (i, text) in [
        (1, name),
        (3, "java/lang/Object"),
        (5, "value"),
        (6, descriptor),
    ] {
        bytes.push(1);
        bytes.extend_from_slice(&u16::try_from(text.len()).unwrap().to_be_bytes());
        bytes.extend_from_slice(text.as_bytes());
        if i < 5 {
            bytes.extend_from_slice(&[7, 0, i]);
        }
    }
    for word in [0x21_u16, 2, 4, 0, 1, 1, 5, 6, 0, 0, 0] {
        bytes.extend_from_slice(&word.to_be_bytes());
    }
    bytes
}

/// Both jars declare p.Box.value at index zero with a different descriptor.
/// A source request selects the compilation copy and an open library
/// document selects its own archive, even for the destination.
#[test]
fn the_member_index_belongs_to_the_selected_archive() {
    use std::collections::BTreeMap;
    use std::io::Write;
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, TestDb};

    let dir = tempfile::tempdir().unwrap();
    let mut entries = Vec::new();
    for (n, descriptor) in [(91, "Lp/First;"), (92, "Lp/Second;")] {
        let path = dir.path().join(format!("{n}.jar"));
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        for name in ["p/Box", "p/First", "p/Second"] {
            zip.start_file(
                format!("{name}.class"),
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            zip.write_all(&field_class(name, descriptor)).unwrap();
        }
        zip.finish().unwrap();
        entries.push(vlie_salsa::JarEntry::new(path, [n; 16]));
    }
    let mut db = TestDb::new();
    let (source, id) = db.add_java("class User {}");
    db.seal_workspace();
    let key = CompilationId {
        module: "app".into(),
        name: "main".into(),
    };
    let compilation = Compilation {
        archives: Some(vec![entries[1].path.clone()].into()),
        depends_on: Vec::new(),
        platform: None,
        patches: Default::default(),
        ..vlie_salsa::Compilation::default()
    };
    let table = FileCompilations::new(
        db.db(),
        BTreeMap::from([(id, key.clone())]),
        BTreeMap::from([(key, compilation)]),
    );
    db.db_mut().set_file_compilations(table);
    let input = vlie_salsa::ClasspathInput::new(db.db(), entries.into());
    db.db_mut().set_classpath(input);
    let db = db.db();
    let doc = library_document(db, 1, "p.Box").unwrap();
    let offset = TextSize::try_from(doc.text.find("value").unwrap()).unwrap();
    let (DefKind::Field(field), _) = library_symbol_at(db, &doc, offset).unwrap() else {
        panic!("field")
    };
    let view = crate::navigation::symbol_view(db, source);
    let target = crate::implementation::declared_type(db, field, || {
        crate::navigation::type_decl(db, view, field.owner)
    })
    .unwrap();
    assert_eq!(target.fqn(db).class_path.last().unwrap(), "Second");
    let found = library_type_definition(db, &doc, offset);
    let [crate::Destination::Library(to)] = found.as_slice() else {
        panic!("expected library type")
    };
    assert_eq!(to.document.binary_name, "p/Second");
    assert_eq!(to.document.archive, doc.archive);
}

/// A class file `name`, `p/Gate`, of major version `major`, extending
/// `java/lang/Object`, with no members.
pub(super) fn class_file(name: &str, major: u16) -> Vec<u8> {
    let mut bytes = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0];
    bytes.extend_from_slice(&major.to_be_bytes());
    bytes.extend_from_slice(&5u16.to_be_bytes());
    for (index, text) in [(2u16, name), (4, "java/lang/Object")] {
        bytes.push(7);
        bytes.extend_from_slice(&index.to_be_bytes());
        bytes.push(1);
        bytes.extend_from_slice(&(text.len() as u16).to_be_bytes());
        bytes.extend_from_slice(text.as_bytes());
    }
    // public super, this #1, super #3, and nothing else.
    for value in [0x21u16, 1, 3, 0, 0, 0, 0] {
        bytes.extend_from_slice(&value.to_be_bytes());
    }
    bytes
}

/// SPC-0280, REQ-9874: a multi-release archive read at release 8 by one
/// compilation and at 17 by another opens each compilation's definition
/// in a document of its own view, whose `vlie-lib` path opens that same
/// document again: one file and hash, two documents, and a class only
/// the release-17 view holds opens there and nowhere else.
#[test]
fn a_multi_release_definition_opens_its_compilations_view() {
    use std::io::Write as _;

    let tmp = tempfile::tempdir().unwrap();
    let jar = tmp.path().join("gate.jar");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes) in [
        (
            "META-INF/MANIFEST.MF",
            b"Manifest-Version: 1.0\r\nMulti-Release: true\r\n".to_vec(),
        ),
        ("p/Gate.class", class_file("p/Gate", 51)),
        (
            "META-INF/versions/16/p/Gate.class",
            class_file("p/Gate", 60),
        ),
        (
            "META-INF/versions/16/p/Only.class",
            class_file("p/Only", 60),
        ),
    ] {
        zip.start_file(name, options).unwrap();
        zip.write_all(&bytes).unwrap();
    }
    zip.finish().unwrap();

    let mut db = vlie_salsa::TestDb::new();
    let old_text = "class A { p.Gate g; }";
    let new_text = "class B { p.Gate g; p.Only o; }";
    let (old, old_id) = db.add_file_at("/w/old/A.java", old_text, Language::Java);
    let (new, new_id) = db.add_file_at("/w/new/B.java", new_text, Language::Java);
    db.seal_workspace();
    let id = |name: &str| vlie_salsa::CompilationId {
        module: name.into(),
        name: "main".into(),
    };
    let compilation = vlie_salsa::Compilation {
        archives: Some(Arc::from([jar.clone()])),
        depends_on: Vec::new(),
        platform: None,
        patches: Arc::default(),
        ..vlie_salsa::Compilation::default()
    };
    let compilations = vlie_salsa::FileCompilations::builder(
        [(old_id, id("old")), (new_id, id("new"))].into(),
        [(id("old"), compilation.clone()), (id("new"), compilation)].into(),
    )
    .jar_releases([(id("old"), 8), (id("new"), 17)].into())
    .new(db.db());
    db.db_mut().set_file_compilations(compilations);
    // The process shares decoded archives by content hash, so this jar's
    // hash is one no other test's archive has.
    let jars: Arc<[vlie_salsa::JarEntry]> = [8, 17]
        .map(|release| vlie_salsa::JarEntry::at_release(jar.clone(), [0x6a; 16], release))
        .into();
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);

    let open = |file, text: &str, needle: &str| {
        let at = rowan::TextSize::from(text.find(needle).unwrap() as u32);
        match vlie_ide_navigation_targets::navigation_ext::definition(db.db(), file, at).into_iter().next() {
            Some(crate::Destination::Library(location)) => location.document,
            other => panic!("{needle} has no library destination: {other:?}"),
        }
    };
    let hash = "6a".repeat(16);
    for (document, archive) in [
        (open(old, old_text, "Gate"), format!("{hash}-8")),
        (open(new, new_text, "Gate"), format!("{hash}-17")),
        (open(new, new_text, "Only"), format!("{hash}-17")),
    ] {
        assert_eq!(document.archive, archive);
        assert_eq!(
            library_document_at(db.db(), &document.path()),
            Some(document)
        );
    }
    assert_eq!(
        library_document_at(db.db(), &format!("{hash}-8/p/Only.java")),
        None
    );
}

/// SPC-0280: each source set of a Kotlin Multiplatform composite metadata
/// archive is a classpath entry of its own, with the archive's path and
/// hash, so a definition opens in the document of the source set that
/// declares it, whose `vlie-lib` path and symbol name it again.
#[test]
fn a_composite_source_set_definition_opens_its_own_document() {
    let jar = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/crates/vlie-binary-library-tests/tests/fixtures/kmplib-metadata-1.0.jar");
    let mut db = vlie_salsa::TestDb::new();
    let text = "import fixture.lib.CommonApi\nimport fixture.lib.WebApi\n\nfun f(a: CommonApi, b: WebApi) {}\n";
    let (file, file_id) = db.add_file_at("/w/common/A.kt", text, Language::Kotlin);
    db.seal_workspace();
    let id = vlie_salsa::CompilationId {
        module: ":app".into(),
        name: "commonMain".into(),
    };
    let source_sets: [SmolStr; 3] = ["webMain".into(), "nonJvmMain".into(), "commonMain".into()];
    let compilation = vlie_salsa::Compilation {
        target_platform: vlie_core::TargetPlatform::Common,
        archives: Some(Arc::from([jar.clone()])),
        kmp_source_sets: Arc::new([(jar.clone(), Arc::from(source_sets.clone()))].into()),
        ..vlie_salsa::Compilation::default()
    };
    let compilations = vlie_salsa::FileCompilations::builder(
        [(file_id, id.clone())].into(),
        [(id, compilation)].into(),
    )
    .new(db.db());
    db.db_mut().set_file_compilations(compilations);
    let jars: Arc<[vlie_salsa::JarEntry]> = source_sets
        .map(|set| vlie_salsa::JarEntry::source_set_of(jar.clone(), [9u8; 16], set))
        .into();
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);

    let hash = "09".repeat(16);
    for (needle, archive) in [
        ("CommonApi,", format!("{hash}.commonMain")),
        ("WebApi)", format!("{hash}.webMain")),
    ] {
        let at = rowan::TextSize::from(text.find(needle).unwrap() as u32);
        let location = match vlie_ide_navigation_targets::navigation_ext::definition(db.db(), file, at).into_iter().next() {
            Some(crate::Destination::Library(location)) => location,
            other => panic!("{needle} has no library destination: {other:?}"),
        };
        assert_eq!(location.document.archive, archive, "{needle}");
        let id = location.symbol.as_ref().unwrap();
        assert_eq!(
            library_document_at(db.db(), &location.document.path()),
            Some(location.document.clone()),
            "{needle}"
        );
        assert_eq!(id.archive.as_deref(), Some(archive.as_str()), "{needle}");
        assert!(id.resolve(db.db()).is_some(), "{needle}");
    }
}

/// The merged classpath index and the class views follow a change to the
/// source sets of a composite metadata archive: swapping the pool's one
/// entry from `commonMain` to `webMain` keeps its path, hash and length,
/// and a compilation that narrows its source sets stops reading the one
/// it drops.
#[test]
fn a_changed_source_set_selection_is_read_again() {
    let jar = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/crates/vlie-binary-library-tests/tests/fixtures/kmplib-metadata-1.0.jar");
    let mut db = vlie_salsa::TestDb::new();
    let text = "import fixture.lib.CommonApi\nimport fixture.lib.WebApi\n\nfun f(a: CommonApi, b: WebApi) {}\n";
    let (file, file_id) = db.add_file_at("/w/common/A.kt", text, Language::Kotlin);
    db.seal_workspace();
    let id = vlie_salsa::CompilationId {
        module: ":app".into(),
        name: "commonMain".into(),
    };
    let reads = |db: &mut vlie_salsa::TestDb, sets: &[&str]| {
        let sets: Arc<[SmolStr]> = sets.iter().map(|s| SmolStr::new(*s)).collect();
        let compilation = vlie_salsa::Compilation {
            target_platform: vlie_core::TargetPlatform::Common,
            archives: Some(Arc::from([jar.clone()])),
            kmp_source_sets: Arc::new([(jar.clone(), sets)].into()),
            ..vlie_salsa::Compilation::default()
        };
        let compilations = vlie_salsa::FileCompilations::builder(
            [(file_id, id.clone())].into(),
            [(id.clone(), compilation)].into(),
        )
        .new(db.db());
        db.db_mut().set_file_compilations(compilations);
    };
    let pool = |db: &mut vlie_salsa::TestDb, sets: &[&str]| {
        let jars: Arc<[vlie_salsa::JarEntry]> = sets
            .iter()
            .map(|set| vlie_salsa::JarEntry::source_set_of(jar.clone(), [9u8; 16], (*set).into()))
            .collect();
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(classpath);
    };
    let opens = |db: &vlie_salsa::TestDb, needle: &str| {
        let at = rowan::TextSize::from(text.find(needle).unwrap() as u32);
        matches!(
            vlie_ide_navigation_targets::navigation_ext::definition(db.db(), file, at).into_iter().next(),
            Some(crate::Destination::Library(_))
        )
    };

    reads(&mut db, &["webMain", "commonMain"]);
    pool(&mut db, &["commonMain"]);
    assert!(opens(&db, "CommonApi,"));
    assert!(!opens(&db, "WebApi)"));

    pool(&mut db, &["webMain"]);
    assert!(opens(&db, "WebApi)"));
    assert!(!opens(&db, "CommonApi,"));

    pool(&mut db, &["webMain", "commonMain"]);
    assert!(opens(&db, "WebApi)"));
    reads(&mut db, &["commonMain"]);
    assert!(!opens(&db, "WebApi)"));
    assert!(opens(&db, "CommonApi,"));
}

/// The names `matching_parameter_names` gives the member `name` of the
/// stub parameter types `params` in the class `text`, joined by commas.
fn matched_names(text: &str, name: &str, params: Vec<TypeRef>) -> Option<String> {
    let doc = document(text.to_owned(), Language::Java);
    let parsed = Parsed::of(&doc);
    let fqn = FqName::new("p".into(), Box::new(["Box".into()]));
    let class = vlie_declaration_index::class_item_for_fqn(&parsed.tree, &fqn).unwrap();
    let member = method(name, params, None);
    let names = parameters::matching_parameter_names(class, &[member], Language::Java);
    names[0].as_ref().map(|names| names.join(","))
}

/// REQ-8706: overloads are told apart by their parameter types, a type
/// variable matching only the variable a class file's `Signature` keeps, and
/// an overload no one declaration fits gets no names rather than another's.
#[test]
fn a_source_overload_is_matched_by_its_parameter_types() {
    let text = "package p;\nclass Box<E> {\n\
        <T> void put(T value) {}\n void put(String text) {}\n\
        static <E> void of(E e1) {}\n static <E> void of(E... elements) {}\n\
        <U> void same(U first) {}\n <V> void same(V second) {}\n}";
    let string = TypeRef::simple("java.lang.String");
    let var = |name: &str| TypeRef::TypeVariable(name.into());
    assert_eq!(
        matched_names(text, "put", vec![var("T")]).as_deref(),
        Some("value")
    );
    assert_eq!(
        matched_names(text, "put", vec![string]).as_deref(),
        Some("text")
    );
    assert_eq!(
        matched_names(text, "of", vec![var("E")]).as_deref(),
        Some("e1")
    );
    assert_eq!(
        matched_names(text, "of", vec![TypeRef::array(var("E"), 1)]).as_deref(),
        Some("elements")
    );
    // A class file without a `Signature` erases `T` to its bound.
    assert_eq!(
        matched_names(text, "put", vec![TypeRef::simple("java.lang.Object")]).as_deref(),
        Some("value")
    );
    // Two declarations fit alike: neither name is known to be right.
    assert_eq!(
        matched_names(text, "same", vec![TypeRef::simple("java.lang.Object")]),
        None
    );
}

/// A Kotlin parameter named with a hard keyword is quoted, so the rendered
/// declaration parses.
#[test]
fn a_rendered_kotlin_stub_quotes_a_keyword_parameter_name() {
    let mut grow = method("grow", vec![TypeRef::simple("int")], None);
    grow.signature.param_names = Box::new([Some("in".into())]);
    let mut class = stub("p.Box", vec![grow]);
    class.kotlin_info = Some(vlie_binary_declarations::KotlinClassInfo::default());
    let text = render_kotlin(&class, &[]);
    assert!(text.contains("fun grow(`in`: Int)"), "{text}");
}

/// A Kotlin declaration of an archive with a source archive goes to the file
/// that declares it, which has another name than its facade, a part of a
/// multi-file facade among them, wherever the source archive puts the file. A
/// file of the same name that declares another package is passed over.
#[test]
fn a_facade_declaration_goes_to_its_attached_source() {
    use std::io::Write as _;

    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/crates/vlie-binary-library-tests/tests/fixtures");
    let source =
        |name: &str| std::fs::read_to_string(fixtures.join("kotlin-callables").join(name)).unwrap();
    let user = "package u\nimport lib.calls.shout\nimport lib.calls.partTwo\n\
                import lib.calls.Names\nimport lib.calls.Box\n";
    let decoy = "package other\nfun String.shout() = this\nclass Box\n";
    for root in ["lib/calls/", "", "commonMain/calls/"] {
        let dir = tempfile::tempdir().unwrap();
        let jar = dir.path().join("callables.jar");
        std::fs::copy(fixtures.join("kotlin-callables.jar"), &jar).unwrap();
        let sources = std::fs::File::create(dir.path().join("callables-sources.jar")).unwrap();
        let mut zip = zip::ZipWriter::new(sources);
        let options = zip::write::SimpleFileOptions::default();
        for (path, text) in [
            ("a/other/Callables.kt".to_owned(), decoy.to_owned()),
            (format!("{root}Callables.kt"), source("Callables.kt")),
            (format!("{root}Parts.kt"), source("Parts.kt")),
            (format!("{root}MoreParts.kt"), source("MoreParts.kt")),
        ] {
            zip.start_file(path, options).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        let mut db = vlie_salsa::TestDb::new();
        let file = db.add_kotlin(user).0;
        db.seal_workspace();
        crate::callables::tests::use_archives(&mut db, [fixtures.join("stdlib-slice.jar"), jar]);
        for (import, declaration) in [
            (
                "lib.calls.shout",
                "fun String.shout(): String = uppercase()",
            ),
            ("lib.calls.partTwo", "fun Int.partTwo(): Int = 2"),
            ("lib.calls.Names", "typealias Names = List<String>"),
            ("lib.calls.Box", "class Box<T>(val item: T) {"),
        ] {
            let at = user.find(import).unwrap() + import.len();
            let targets = vlie_ide_navigation_targets::navigation_ext::definition(db.db(), file, rowan::TextSize::from(at as u32));
            let [crate::Destination::Library(found)] = &targets[..] else {
                panic!("{root}: {import}: {targets:?}");
            };
            assert!(found.document.from_source, "{root}: {import}");
            let declared = &found.document.text[found.full_range];
            assert_eq!(declared.lines().next(), Some(declaration), "{root}");
            // The document's path leads back to the same document, and the
            // declaration in it to the same symbol.
            let again = library_document_at(db.db(), &found.document.path());
            assert_eq!(again.as_ref(), Some(&found.document), "{root}: {import}");
            if let Some(id) = &found.symbol {
                let symbol = library_symbol_at(db.db(), &found.document, found.focus_range.start());
                assert!(
                    symbol.is_some_and(|(symbol, _)| Some(symbol) == id.resolve(db.db())),
                    "{root}: {import}"
                );
            }
        }
    }
}

#[test]
fn annotated_java_overloads_keep_their_erased_types() {
    let source = "package p; class Box { void put(java.lang.@Nullable String text) {} void put(Object @Nullable ... values) {} }";
    assert_eq!(
        matched_names(source, "put", vec![TypeRef::simple("java.lang.String")]).as_deref(),
        Some("text")
    );
    assert_eq!(
        matched_names(
            source,
            "put",
            vec![TypeRef::array(TypeRef::simple("java.lang.Object"), 1)]
        )
        .as_deref(),
        Some("values")
    );
}

/// The same decoded Kotlin declaration is shown in hover, signature help,
/// and a rendered library document, without JVM continuation parameters.
#[test]
fn kotlin_metadata_signatures_are_shared_by_editor_services() {
    use vlie_salsa::{ClasspathInput, JarEntry, TestDb};

    let jar = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/crates/vlie-ide-tests/tests/fixtures/rendered-signatures.jar");
    let mut db = TestDb::new();
    let hash = *vlie_runtime::hash_archive(&jar).unwrap().as_bytes();
    let mut jars = vec![JarEntry::new(jar, hash)];
    if let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() {
        let hash = *vlie_runtime::hash_archive(&stdlib).unwrap().as_bytes();
        jars.push(JarEntry::new(stdlib, hash));
    }
    let classpath = ClasspathInput::new(db.db(), jars.into());
    db.db_mut().set_classpath(classpath);
    let text = "import rendered.Record\nimport rendered.describe\nsuspend fun f(r: Record) { r.count; r.describe(\"x\", 1) }";
    let file = db.add_file_lang(text, Language::Kotlin).0;
    db.seal_workspace();
    let at = |needle: &str| TextSize::from(text.rfind(needle).unwrap() as u32 + 1);
    let property = crate::hover(db.db(), file, at("count")).unwrap();
    assert!(
        property.markdown.contains("var count: Int"),
        "{}",
        property.markdown
    );
    let expected =
        "suspend fun Record.describe(prefix: String = TODO(), vararg values: Int): IntArray";
    let function = crate::hover(db.db(), file, at("describe")).unwrap();
    assert!(
        function.markdown.contains(expected),
        "{}",
        function.markdown
    );
    assert!(
        function.markdown.contains("*rendered*"),
        "{}",
        function.markdown
    );
    let offset = TextSize::from((text.rfind("describe(").unwrap() + "describe(".len()) as u32);
    let help = vlie_ide_signature::signature_help(db.db(), file, offset).unwrap();
    let signature = &help.signatures[help.active_signature];
    assert_eq!(signature.label, expected);
    assert!(signature.variadic);
    let parameters: Vec<_> = signature
        .parameters
        .iter()
        .map(|&(start, end)| &signature.label[start as usize..end as usize])
        .collect();
    assert_eq!(
        parameters,
        ["prefix: String = TODO()", "vararg values: Int"]
    );
    let class_hover = crate::hover(db.db(), file, at("Record")).unwrap();
    assert!(
        class_hover.markdown.contains("data class Record"),
        "{}",
        class_hover.markdown
    );
    let class = library_document(db.db(), 0, "rendered.Record").unwrap();
    assert!(class.text.contains("data class Record"), "{}", class.text);
    assert!(class.text.contains("var count: Int"), "{}", class.text);
    assert!(
        class.text.contains("infix fun add(value: Int): Int"),
        "{}",
        class.text
    );
    assert!(
        class
            .text
            .contains("operator fun plus(other: Record): Record"),
        "{}",
        class.text
    );
    let sealed = library_document(db.db(), 0, "rendered.Choice").unwrap();
    assert!(
        sealed.text.contains("sealed class Choice"),
        "{}",
        sealed.text
    );
    let value = library_document(db.db(), 0, "rendered.Measure").unwrap();
    assert!(value.text.contains("value class Measure"), "{}", value.text);
    let facade = library_document(db.db(), 0, "rendered.RenderedSignaturesKt").unwrap();
    assert!(facade.text.contains(expected), "{}", facade.text);
    assert!(
        facade.text.contains("inline fun <T> identity(value: T): T"),
        "{}",
        facade.text
    );
    assert!(
        facade.text.contains("tailrec fun countdown(n: Int): Int"),
        "{}",
        facade.text
    );
    let name = TextSize::from(facade.text.find("describe(").unwrap() as u32 + 1);
    let hovered = library_hover(db.db(), &facade, name).unwrap();
    assert!(hovered.markdown.contains(expected), "{}", hovered.markdown);
}

#[test]
fn kotlin_facade_overloads_and_function_types_keep_their_source_shape() {
    let jar = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/crates/vlie-ide-tests/tests/fixtures/rendered-signatures.jar");
    let mut db = vlie_salsa::TestDb::new();
    let hash = *vlie_runtime::hash_archive(&jar).unwrap().as_bytes();
    let classpath =
        vlie_salsa::ClasspathInput::new(db.db(), vec![vlie_salsa::JarEntry::new(jar, hash)].into());
    db.db_mut().set_classpath(classpath);
    let kotlin = "import rendered.pick\nfun call(xs: IntArray) = xs.pick()";
    let file = db.add_kotlin(kotlin).0;
    let java = "import rendered.Record; import rendered.RenderedSignaturesKt; class U { void f(Record r) { RenderedSignaturesKt.nonFinal(r, new int[0], \"x\"); } }";
    let java_file = db.add_java(java).0;
    db.seal_workspace();
    let doc = library_document(db.db(), 0, "rendered.RenderedSignaturesKt").unwrap();
    for expected in [
        "val <T> List<T>.tail: Int",
        "fun (suspend () -> Int).runBlock(): Unit",
        "fun takes(block: suspend Record.() -> Unit): Unit",
        "fun IntArray.pick(): Int",
        "fun Array<Int>.pick(): Int",
    ] {
        assert!(doc.text.contains(expected), "{expected}: {}", doc.text);
    }
    for expected in [
        "fun IntArray.pick(): Int",
        "fun Array<Int>.pick(): Int",
        "fun (suspend () -> Int).runBlock(): Unit",
    ] {
        let name = if expected.contains("pick") {
            "pick"
        } else {
            "runBlock"
        };
        let at = doc.text.find(expected).unwrap() + expected.find(name).unwrap();
        let offset = TextSize::from(at as u32 + 1);
        let hover = library_hover(db.db(), &doc, offset).unwrap();
        assert!(hover.markdown.contains(expected), "{}", hover.markdown);
        let definition = library_definition(db.db(), &doc, offset);
        let [crate::Destination::Library(location)] = definition.as_slice() else {
            panic!("{expected}: {definition:?}")
        };
        assert!(
            location.full_range.contains(offset),
            "{expected}: {:?}",
            location.full_range
        );
    }
    let at = TextSize::from(kotlin.rfind("pick").unwrap() as u32 + 1);
    let destinations = vlie_ide_navigation_targets::navigation_ext::definition(db.db(), file, at);
    let [crate::Destination::Library(location)] = destinations.as_slice() else {
        panic!("library destination: {destinations:?}")
    };
    assert!(location.document.text[location.full_range].contains("IntArray.pick"));
    let at = TextSize::from(java.find("nonFinal").unwrap() as u32 + 1);
    let hovered = crate::hover(db.db(), java_file, at).unwrap();
    assert!(hovered.markdown.contains("int[]"), "{}", hovered.markdown);
    assert!(!hovered.markdown.contains("..."), "{}", hovered.markdown);
}

/// The selected overload's range is recovered from Kotlin and annotated Java source.
#[test]
fn library_overloads_match_kotlin_and_annotated_java_parameters() {
    let kotlin = concat!(
        "package p\nclass Box {\n",
        "fun nextBytes(n: Int): Int = 0\n",
        "fun nextBytes(buffer: ByteArray): Int = 0\n",
        "fun put(value: Any) {}\n",
        "fun put(value: Array<String>) {}\n",
        "fun apply(value: (Int) -> String) {}\n",
        "fun apply(value: Int) {}\n}"
    );
    let java = concat!(
        "package p; class Box { void put(String args) {} ",
        "void put(@Nullable Object @Nullable ... args) {} }"
    );
    let fqn = FqName::new("p".into(), Box::new(["Box".into()]));
    let mut doc = document(kotlin.into(), Language::Kotlin);
    doc.from_source = true;
    for (name, ty, header) in [
        ("nextBytes", TypeRef::simple("int"), "nextBytes(n: Int)"),
        (
            "nextBytes",
            TypeRef::array(TypeRef::simple("byte"), 1),
            "nextBytes(buffer: ByteArray)",
        ),
        (
            "put",
            TypeRef::simple("java.lang.Object"),
            "put(value: Any)",
        ),
        (
            "put",
            TypeRef::array(TypeRef::simple("java.lang.String"), 1),
            "put(value: Array<String>)",
        ),
        (
            "apply",
            TypeRef::simple("kotlin.jvm.functions.Function1"),
            "apply(value: (Int) -> String)",
        ),
    ] {
        let (_, focus) = locate(&Parsed::of(&doc), &fqn, Some(&method(name, vec![ty], None)))
            .unwrap_or_else(|| panic!("{header}"));
        assert_eq!(
            usize::from(focus.start()),
            kotlin.find(header).unwrap(),
            "{header}"
        );
    }
    let unmatched = method("nextBytes", vec![TypeRef::simple("long")], None);
    assert!(locate(&Parsed::of(&doc), &fqn, Some(&unmatched)).is_none());
    let doc = document(java.into(), Language::Java);
    let (_, focus) = locate(
        &Parsed::of(&doc),
        &fqn,
        Some(&method(
            "put",
            vec![TypeRef::array(TypeRef::simple("java.lang.Object"), 1)],
            None,
        )),
    )
    .unwrap();
    assert_eq!(
        usize::from(focus.start()),
        java.find("put(@Nullable").unwrap()
    );
}

#[test]
fn a_nested_library_type_alias_has_a_location_and_target() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/crates/vlie-binary-library-tests/tests/fixtures");
    let mut fixture = vlie_salsa::TestDb::new();
    fixture.add_kotlin("package p\nval n = 1\n");
    fixture.seal_workspace();
    crate::callables::tests::use_archives(&mut fixture, [fixtures.join("kotlin-nested-alias.jar")]);
    let db = fixture.db();
    let alias = vlie_ide_navigation_targets::target::resolve_target(db, "lib.aliases.Owner.Text").unwrap();
    let DefKind::TypeAlias(loc) = alias else {
        panic!("expected type alias");
    };
    let model = vlie_extension_declarations::alias_declaration(db, vlie_declaration_index::ClassViewKey::POOL, loc).unwrap();
    assert!(
        model
            .annotations
            .iter()
            .any(|annotation| annotation.name == "Deprecated")
    );
    let location = library_location_in(db, vlie_declaration_index::ClassViewKey::POOL, &alias).unwrap();
    assert_eq!(&location.document.text[location.focus_range], "Text");
    assert!(location.document.text[location.full_range].contains("typealias Text = String"));
    assert!(
        library_symbol_at(db, &location.document, location.focus_range.start())
            .is_some_and(|(symbol, _)| symbol == alias)
    );
    let target = vlie_ide_navigation_targets::target::canonical_target(db, alias).unwrap();
    assert!(vlie_ide_navigation_targets::target::resolve_target(db, &target).ok() == Some(alias));
    let DefKind::TypeAlias(vlie_declaration_index::TypeAliasLoc::Library { facade, .. }) = alias else {
        panic!("expected library alias");
    };
    let owner = vlie_extension_declarations::class_declaration(db, vlie_declaration_index::ClassViewKey::POOL, facade).unwrap();
    assert!(
        owner.nested.iter().any(
            |nested| nested.name == "Text" && nested.kind == vlie_extension_abi::ClassKind::TypeAlias
        )
    );
}

/// An archive at `path` with `entries`, and its classpath entry under its
/// own content's digest.
pub(super) fn jar_of(path: PathBuf, entries: &[(&str, &[u8])]) -> vlie_salsa::JarEntry {
    use std::io::Write as _;

    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (name, bytes) in entries {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
    let hash = vlie_runtime::hash_archive(&path).unwrap();
    vlie_salsa::JarEntry::new(path, *hash.as_bytes())
}

/// A database whose classpath is `entry`.
pub(super) fn archive_db(entry: vlie_salsa::JarEntry) -> vlie_salsa::TestDb {
    let mut db = vlie_salsa::TestDb::new();
    db.add_java("class User {}");
    db.seal_workspace();
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry].into());
    db.db_mut().set_classpath(classpath);
    db
}

/// A document rendered from class files holds every member class, whatever
/// its depth, so each has a location in it, and none of an anonymous class
/// or of one that no source name can spell.
#[test]
fn a_rendered_document_holds_classes_nested_at_any_depth() {
    let dir = tempfile::tempdir().unwrap();
    let names = [
        "p/A", "p/A$B", "p/A$B$C", "p/A$B2", "p/A$1", "p/A$1$D", "p/A$", "p/A$-E",
    ];
    let classes = names.map(|name| (format!("{name}.class"), class_file(name, 52)));
    let entries: Vec<(&str, &[u8])> = classes
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    let db = archive_db(jar_of(dir.path().join("deep.jar"), &entries));
    let document = library_document(db.db(), 0, "p.A").unwrap();
    let headers: Vec<&str> = document
        .text
        .lines()
        .filter(|line| line.contains("class ") && !line.starts_with("//"))
        .collect();
    assert_eq!(
        headers,
        [
            "public class A {",
            "    public static class B {",
            "        public static class C {",
            "    public static class B2 {",
        ],
        "{}",
        document.text
    );
    let deep = type_in_archive(db.db(), 0, "p", &["A".into(), "B".into(), "C".into()]).unwrap();
    let symbol = DefKind::Type(deep);
    let found = library_location_in(db.db(), vlie_declaration_index::ClassViewKey::POOL, &symbol).unwrap();
    assert_eq!(&found.document.text[found.focus_range], "C");
    let at = library_symbol_at(db.db(), &found.document, found.focus_range.start());
    assert!(at.is_some_and(|(there, _)| there == symbol));
}

/// Rendered Java declares names as Java writes them: a Kotlin keyword is one
/// as it stands, a Java keyword a class file names a parameter with gives
/// way to `argN`, and a member no Java name can spell is left out.
#[test]
fn a_rendered_java_stub_uses_java_names() {
    let mut when = method("when", vec![TypeRef::simple("int")], None);
    when.signature.param_names = Box::new([Some("default".into())]);
    let class = stub(
        "p.Box",
        vec![
            when,
            method("two-words", vec![], None),
            method("fun", vec![], None),
        ],
    );
    let doc = document(render_java(&class, &[]), Language::Java);
    assert!(
        doc.text.contains("public void when(int arg0) {}"),
        "{}",
        doc.text
    );
    assert!(!doc.text.contains("two-words"), "{}", doc.text);
    let fqn = FqName::new("p".into(), Box::new(["Box".into()]));
    for index in [0, 2] {
        let member = &class.members[index];
        let (_, focus) = locate(&Parsed::of(&doc), &fqn, Some(member)).unwrap();
        assert_eq!(&doc.text[focus], member.name.as_str());
    }
}

/// A record without components is a record, and a sealed type names the
/// types it permits.
#[test]
fn a_rendered_java_stub_keeps_records_and_sealed_types() {
    let mut empty = stub("p.Empty", vec![]);
    empty.superclass = Some(TypeRef::simple("java.lang.Record"));
    let text = render_java(&empty, &[]);
    assert!(text.contains("record Empty() {"), "{text}");
    let mut shape = stub("p.Shape", vec![]);
    shape.kind = vlie_binary_declarations::ClassKind::Interface;
    shape.modality = vlie_binary_declarations::Modality::Sealed;
    shape.permitted_subclasses = vec![TypeRef::simple("p.Square"), TypeRef::simple("p.Circle")];
    let text = render_java(&shape, &[]);
    assert!(
        text.contains("public sealed interface Shape permits p.Square, p.Circle {"),
        "{text}"
    );
}

/// Rendered Kotlin quotes a package segment and a class that a keyword
/// names, and declares an enum class's entries, so each is located.
#[test]
fn a_rendered_kotlin_stub_quotes_names_and_declares_entries() {
    let mut class = stub(
        "in.co.object",
        vec![
            member("RED", MemberKind::EnumConstant, vec![], None),
            member("when", MemberKind::EnumConstant, vec![], None),
            method("mix", vec![], None),
        ],
    );
    class.kotlin_info = Some(vlie_binary_declarations::KotlinClassInfo {
        kind: vlie_binary_declarations::KotlinClassKind::EnumClass,
        ..Default::default()
    });
    let doc = document(render_kotlin(&class, &[]), Language::Kotlin);
    assert!(doc.text.contains("package `in`.co\n"), "{}", doc.text);
    assert!(doc.text.contains("enum class `object` {"), "{}", doc.text);
    assert_eq!(Parsed::of(&doc).package(), "in.co");
    let fqn = FqName::new("in.co".into(), Box::new(["object".into()]));
    for (index, written) in [(0, "RED"), (1, "`when`"), (2, "mix")] {
        let (_, focus) = locate(&Parsed::of(&doc), &fqn, Some(&class.members[index]))
            .unwrap_or_else(|| panic!("{written}: {}", doc.text));
        assert_eq!(&doc.text[focus], written);
    }
}

/// A type of another package is written by its qualified name, which a
/// keyword in it would end without backticks.
#[test]
fn a_rendered_kotlin_stub_quotes_a_keyword_in_a_type_name() {
    let mut class = stub(
        "p.Box",
        vec![method("open", vec![TypeRef::simple("in.co.object")], None)],
    );
    class.kotlin_info = Some(vlie_binary_declarations::KotlinClassInfo::default());
    let text = render_kotlin(&class, &[]);
    assert!(text.contains("fun open(arg0: `in`.co.`object`)"), "{text}");
}

/// A use of a type parameter named by a Kotlin keyword has the backticks of
/// its declaration. Java's rendering has none, and neither has a plain name.
#[test]
fn a_rendered_stub_quotes_a_type_parameter_where_it_is_used() {
    let of = |name: &str| TypeRef::TypeVariable(name.into());
    let mut class = stub(
        "p.Box",
        vec![method(
            "swap",
            vec![of("object"), of("T")],
            Some(of("object")),
        )],
    );
    class.type_params = ["object", "T"]
        .map(|name| vlie_binary_declarations::TypeParam {
            name: name.into(),
            bounds: vec![],
        })
        .into();
    let java = render_java(&class, &[]);
    assert!(
        java.contains("public object swap(object arg0, T arg1)"),
        "{java}"
    );
    class.kotlin_info = Some(vlie_binary_declarations::KotlinClassInfo::default());
    let kotlin = render_kotlin(&class, &[]);
    assert!(kotlin.contains("class Box<`object`, T>"), "{kotlin}");
    assert!(
        kotlin.contains("fun swap(arg0: `object`, arg1: T): `object`"),
        "{kotlin}"
    );
}

/// The source file named after a class is its document only when it declares
/// the class, as a file the class file names is.
#[test]
fn a_source_file_that_declares_another_class_is_passed_over() {
    let dir = tempfile::tempdir().unwrap();
    let class = vlie_ide_tests::test_jar::nameless_box_class("Boxes.java");
    let entry = jar_of(dir.path().join("box.jar"), &[("p/Box.class", &class)]);
    jar_of(
        dir.path().join("box-sources.jar"),
        &[
            ("p/Box.java", b"package p; class Other {}"),
            (
                "p/Boxes.java",
                vlie_ide_tests::test_jar::BOX_SOURCE.as_bytes(),
            ),
        ],
    );
    let db = archive_db(entry);
    let document = library_document(db.db(), 0, "p.Box").unwrap();
    assert_eq!(&*document.text, vlie_ide_tests::test_jar::BOX_SOURCE);
    let owner = type_in_archive(db.db(), 0, "p", &["Box".into()]).unwrap();
    let view = vlie_declaration_index::ClassViewKey::POOL;
    assert!(library_location_in(db.db(), view, &DefKind::Type(owner)).is_some());
}

/// A source file that isn't UTF-8 is still the class's document, and its
/// comments are still its documentation.
#[test]
fn a_source_file_in_another_encoding_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let class = vlie_ide_tests::test_jar::nameless_box_class("Box.java");
    let entry = jar_of(dir.path().join("box.jar"), &[("p/Box.class", &class)]);
    let mut source = b"package p;\n/** Caf\xe9 box. */\n".to_vec();
    source.extend_from_slice(b"public abstract class Box {}\n");
    jar_of(
        dir.path().join("box-sources.jar"),
        &[("p/Box.java", &source)],
    );
    let db = archive_db(entry);
    let document = library_document(db.db(), 0, "p.Box").unwrap();
    assert!(document.from_source, "{}", document.text);
    let at = TextSize::from(document.text.find("Box {").unwrap() as u32);
    let hover = library_hover(db.db(), &document, at).unwrap();
    assert!(hover.markdown.contains("box."), "{}", hover.markdown);
}

/// The fields of one Java declaration each have their own name in a library
/// source, for a location and for the symbol at it.
#[test]
fn a_later_java_declarator_has_its_own_place() {
    let dir = tempfile::tempdir().unwrap();
    let class = field_class("p/Box", "Lp/First;");
    let entry = jar_of(dir.path().join("box.jar"), &[("p/Box.class", &class)]);
    let source = "package p;\npublic class Box { public First other, value; }\n";
    jar_of(
        dir.path().join("box-sources.jar"),
        &[("p/Box.java", source.as_bytes())],
    );
    let db = archive_db(entry);
    let owner = type_in_archive(db.db(), 0, "p", &["Box".into()]).unwrap();
    let field = DefKind::Field(vlie_hir_queries::MemberId::new(owner, 0));
    let view = vlie_declaration_index::ClassViewKey::POOL;
    let found = library_location_in(db.db(), view, &field).unwrap();
    assert_eq!(&source[found.focus_range], "value");
    let at = |name: &str| TextSize::from(source.find(name).unwrap() as u32);
    let named = library_symbol_at(db.db(), &found.document, at("value"));
    assert!(named.is_some_and(|(symbol, _)| symbol == field));
    assert!(library_symbol_at(db.db(), &found.document, at("other")).is_none());
    let declared = declaration_symbols(db.db(), &found.document);
    assert!(declared.contains(&(field, found.focus_range)));
}

/// The declarations of a facade's document are its top-level functions and
/// properties, in the order the text declares them, as a class's are.
#[test]
fn declaration_symbols_follow_the_text() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/crates/vlie-binary-library-tests/tests/fixtures");
    let jar = fixtures.join("kotlin-callables.jar");
    let hash = vlie_runtime::hash_archive(&jar).unwrap();
    let db = archive_db(vlie_salsa::JarEntry::new(jar, *hash.as_bytes()));
    for (class, name) in [
        ("lib.calls.CallablesKt", "shout"),
        ("lib.calls.Box", "item"),
    ] {
        let document = library_document(db.db(), 0, class).unwrap();
        let declared = declaration_symbols(db.db(), &document);
        assert!(declared.is_sorted_by_key(|(_, range)| range.start()));
        assert!(
            declared
                .iter()
                .any(|(_, range)| &document.text[*range] == name),
            "{class}: {}",
            document.text
        );
        for (symbol, range) in declared {
            let found = library_symbol_at(db.db(), &document, range.start());
            assert!(found.is_some_and(|(there, _)| there == symbol), "{class}");
        }
    }
}

/// The idle flush of the memo budget evicts the parameter names read from
/// source archives.
#[test]
fn a_memo_flush_evicts_source_parameter_names() {
    let logs = Arc::new(parking_lot::Mutex::new(None));
    let dir = tempfile::tempdir().unwrap();
    let boxes = ["p/Box", "p/Case"].map(|name| {
        let class =
            vlie_ide_tests::library_jar::abstract_class(name, "Any.java", &[("put", "(I)V")]);
        (format!("{name}.class"), class)
    });
    let entries: Vec<(&str, &[u8])> = boxes
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    let entry = jar_of(dir.path().join("boxes.jar"), &entries);
    let mut db = vlie_salsa::TestDb::with_logs(logs.clone());
    let edited = db.add_java("class User {}").0;
    db.seal_workspace();
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry].into());
    db.db_mut().set_classpath(classpath);
    let mut read_again = |flush: bool| {
        if flush {
            crate::set_memo_capacity(db.db_mut(), vlie_core::MemoBudget::Flush);
        }
        let read = |db: &vlie_salsa::TestDb, class: &str| {
            source_parameter_names(db.db(), 0, &SmolStr::new(class)).unwrap()
        };
        read(&db, "p/Box.class");
        read(&db, "p/Case.class");
        // Salsa evicts when a revision starts.
        db.set_file_text(
            edited,
            if flush {
                "class User { }"
            } else {
                "class User {  }"
            },
        );
        *logs.lock() = Some(Vec::new());
        read(&db, "p/Box.class");
        let queries = logs.lock().take().unwrap().join("\n");
        queries.contains("source_parameters(")
    };
    assert!(!read_again(false));
    assert!(read_again(true));
}

/// A source file is read no further than the limit, whatever size the
/// archive states.
#[test]
fn an_endless_source_file_is_not_read() {
    assert!(sources::read_source(std::io::repeat(b' ')).is_none());
    assert_eq!(
        sources::read_source(&b"class A {}"[..]).unwrap(),
        "class A {}"
    );
}
