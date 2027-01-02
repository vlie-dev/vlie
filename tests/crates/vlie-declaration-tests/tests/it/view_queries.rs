// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;

use vlie_declaration_index::{
    ClassViewKey, companion_type_id, companion_type_id_in, declared_nested_type_id_in,
    enclosing_class_type_id_in, enclosing_instance_class, enclosing_instance_class_in,
    resolve_type_id_in_view, type_decl_in,
};
use vlie_declaration_types::SupertypeTypeArg;
use vlie_salsa::{ClasspathInput, Compilation, CompilationId, FqName, JarEntry, Language};
use vlie_test_mocks::TestDb;

fn utf8_cp(s: &str) -> Vec<u8> {
    let mut e = vec![1u8];
    e.extend((s.len() as u16).to_be_bytes());
    e.extend(s.as_bytes());
    e
}

fn minimal_class_bytes(internal_name: &str, signature: Option<&str>) -> Vec<u8> {
    let mut cp_count: u16 = 5;
    let mut cp = Vec::new();
    cp.extend(utf8_cp(internal_name)); // #1
    cp.extend([7, 0, 1]); // #2 Class internal_name
    cp.extend(utf8_cp("java/lang/Object")); // #3
    cp.extend([7, 0, 3]); // #4 Class java/lang/Object
    let mut attrs = Vec::new();
    let attr_count: u16 = if let Some(sig) = signature {
        let sig_attr_idx = cp_count;
        cp.extend(utf8_cp("Signature"));
        let sig_val_idx = cp_count + 1;
        cp.extend(utf8_cp(sig));
        cp_count += 2;
        attrs.extend(sig_attr_idx.to_be_bytes());
        attrs.extend(2u32.to_be_bytes());
        attrs.extend(sig_val_idx.to_be_bytes());
        1
    } else {
        0
    };
    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65];
    out.extend(cp_count.to_be_bytes());
    out.extend(cp);
    // ACC_PUBLIC | ACC_SUPER, this_class=#2, super_class=#4, 0 interfaces, 0 fields, 0 methods
    out.extend([0, 0x21, 0, 2, 0, 4, 0, 0, 0, 0, 0, 0]);
    out.extend(attr_count.to_be_bytes());
    out.extend(attrs);
    out
}

fn member_class_bytes(
    inner_internal: &str,
    outer_internal: &str,
    inner_simple: &str,
    super_internal: &str,
    inner_access_flags: u16,
    signature: Option<&str>,
) -> Vec<u8> {
    // #1: Utf8 inner_internal
    // #2: Class #1
    // #3: Utf8 super_internal
    // #4: Class #3
    // #5: Utf8 outer_internal
    // #6: Class #5
    // #7: Utf8 inner_simple
    // #8: Utf8 "InnerClasses"
    let mut cp_count: u16 = 9;
    let mut cp = Vec::new();
    cp.extend(utf8_cp(inner_internal));
    cp.extend([7, 0, 1]);
    cp.extend(utf8_cp(super_internal));
    cp.extend([7, 0, 3]);
    cp.extend(utf8_cp(outer_internal));
    cp.extend([7, 0, 5]);
    cp.extend(utf8_cp(inner_simple));
    cp.extend(utf8_cp("InnerClasses"));

    let mut attrs = Vec::new();
    // InnerClasses attribute: name_index=#8, length=10, number_of_classes=1,
    // inner=#2, outer=#6, inner_name=#7, inner_access_flags.
    attrs.extend([0, 8, 0, 0, 0, 10, 0, 1, 0, 2, 0, 6, 0, 7]);
    attrs.extend(inner_access_flags.to_be_bytes());
    let mut attr_count: u16 = 1;

    if let Some(sig) = signature {
        let sig_attr_idx = cp_count;
        cp.extend(utf8_cp("Signature"));
        let sig_val_idx = cp_count + 1;
        cp.extend(utf8_cp(sig));
        cp_count += 2;
        attrs.extend(sig_attr_idx.to_be_bytes());
        attrs.extend(2u32.to_be_bytes());
        attrs.extend(sig_val_idx.to_be_bytes());
        attr_count += 1;
    }

    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65];
    out.extend(cp_count.to_be_bytes());
    out.extend(cp);
    out.extend([0, 0x21, 0, 2, 0, 4, 0, 0, 0, 0, 0, 0]);
    out.extend(attr_count.to_be_bytes());
    out.extend(attrs);
    out
}

fn write_test_jar(dir: &Path, file_name: &str, entries: &[(&str, &[u8])]) -> JarEntry {
    let path = dir.join(file_name);
    let file = std::fs::File::create(&path).expect("create test jar");
    let mut zip = zip::ZipWriter::new(file);
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, bytes) in entries {
        zip.start_file(*name, options).expect("start jar entry");
        zip.write_all(bytes).expect("write jar entry");
    }
    zip.finish().expect("finish test jar");
    let hash = *vlie_runtime::hash_classpath_entry_cached(&path)
        .expect("hash test jar")
        .as_bytes();
    JarEntry::new(path, hash)
}

#[test]
fn companion_type_id_in_reads_view_archive() {
    let Some(stdlib_path) = vlie_binary_archives::detect_kotlin_stdlib() else {
        vlie_test_support::lacks("the Kotlin standard library jar", false);
        return;
    };
    let mut stdlib = zip::ZipArchive::new(std::fs::File::open(&stdlib_path).unwrap()).unwrap();
    let mut result_bytes = Vec::new();
    stdlib
        .by_name("kotlin/Result.class")
        .unwrap()
        .read_to_end(&mut result_bytes)
        .unwrap();
    let mut companion_bytes = Vec::new();
    stdlib
        .by_name("kotlin/Result$Companion.class")
        .unwrap()
        .read_to_end(&mut companion_bytes)
        .unwrap();

    let dir = tempfile::tempdir().unwrap();
    let plain_jar = write_test_jar(
        dir.path(),
        "plain.jar",
        &[(
            "kotlin/Result.class",
            &minimal_class_bytes("kotlin/Result", None),
        )],
    );
    let kotlin_jar = write_test_jar(
        dir.path(),
        "kotlin.jar",
        &[
            ("kotlin/Result.class", &result_bytes),
            ("kotlin/Result$Companion.class", &companion_bytes),
        ],
    );
    let hidden_parent_jar = write_test_jar(
        dir.path(),
        "hidden-parent.jar",
        &[("kotlin/Result$Companion.class", &companion_bytes)],
    );

    let mut db = TestDb::new();
    // Pool order puts `plain_jar` first so `ClassViewKey::POOL` reads the
    // companion-less copy, while `kotlin` reads `kotlin_jar` and
    // `hidden_parent` excludes `kotlin/Result.class` entirely.
    let classpath = ClasspathInput::new(
        db.db(),
        Arc::from([
            plain_jar.clone(),
            kotlin_jar.clone(),
            hidden_parent_jar.clone(),
        ]),
    );
    db.db_mut().set_classpath(classpath);
    let (_, plain_file) = db.add_file_at("/w/plain/Use.kt", "class Use", Language::Kotlin);
    let (_, kotlin_file) = db.add_file_at("/w/kotlin/Use.kt", "class Use", Language::Kotlin);
    let (_, hidden_parent_file) = db.add_file_at("/w/hidden/Use.kt", "class Use", Language::Kotlin);
    db.seal_workspace();

    let id = |m: &str| CompilationId {
        module: m.into(),
        name: "main".into(),
    };
    let compilations = vlie_salsa::FileCompilations::new(
        db.db(),
        BTreeMap::from([
            (plain_file, id("plain")),
            (kotlin_file, id("kotlin")),
            (hidden_parent_file, id("hidden")),
        ]),
        BTreeMap::from([
            (
                id("plain"),
                Compilation {
                    archives: Some(Arc::from([plain_jar.path])),
                    ..Default::default()
                },
            ),
            (
                id("kotlin"),
                Compilation {
                    archives: Some(Arc::from([kotlin_jar.path])),
                    ..Default::default()
                },
            ),
            (
                id("hidden"),
                Compilation {
                    archives: Some(Arc::from([hidden_parent_jar.path])),
                    ..Default::default()
                },
            ),
        ]),
    );
    db.db_mut().set_file_compilations(compilations);

    let db = db.db();
    let plain_view = ClassViewKey::of_file(db, plain_file);
    let kotlin_view = ClassViewKey::of_file(db, kotlin_file);
    let hidden_parent_view = ClassViewKey::of_file(db, hidden_parent_file);
    let result_tid = resolve_type_id_in_view(db, kotlin_view, "kotlin", "Result")
        .expect("kotlin.Result resolves in kotlin view");

    assert_eq!(companion_type_id(db, result_tid), None);
    assert_eq!(companion_type_id_in(db, plain_view, result_tid), None);
    assert_eq!(
        companion_type_id_in(db, hidden_parent_view, result_tid),
        None
    );
    let companion = companion_type_id_in(db, kotlin_view, result_tid)
        .expect("companion resolves in the view whose archive declares it");
    assert_eq!(
        companion.fqn(db),
        FqName::from_segments("kotlin", &["Result", "Companion"])
    );
}

#[test]
fn enclosing_instance_class_in_reads_view_archive() {
    let dir = tempfile::tempdir().unwrap();
    let outer = minimal_class_bytes("p/Outer", None);
    let static_nested = member_class_bytes(
        "p/Outer$Inner",
        "p/Outer",
        "Inner",
        "java/lang/Object",
        0x0009,
        None,
    );
    let non_static_inner = member_class_bytes(
        "p/Outer$Inner",
        "p/Outer",
        "Inner",
        "java/lang/Object",
        0x0001,
        None,
    );

    let static_jar = write_test_jar(
        dir.path(),
        "static.jar",
        &[
            ("p/Outer.class", &outer),
            ("p/Outer$Inner.class", &static_nested),
        ],
    );
    let inner_jar = write_test_jar(
        dir.path(),
        "inner.jar",
        &[
            ("p/Outer.class", &outer),
            ("p/Outer$Inner.class", &non_static_inner),
        ],
    );
    let orphan_jar = write_test_jar(
        dir.path(),
        "orphan.jar",
        &[("p/Outer$Inner.class", &non_static_inner)],
    );
    let outer_only_jar = write_test_jar(dir.path(), "outer-only.jar", &[("p/Outer.class", &outer)]);

    let mut db = TestDb::new();
    // Pool order puts `inner_jar` before `outer_only_jar` (and `static_jar`
    // first) so pool fallback would leak `Outer$Inner` into `outer_only`.
    let classpath = ClasspathInput::new(
        db.db(),
        Arc::from([
            static_jar.clone(),
            inner_jar.clone(),
            orphan_jar.clone(),
            outer_only_jar.clone(),
        ]),
    );
    db.db_mut().set_classpath(classpath);
    let (_, static_file) = db.add_file_at("/w/static/Use.java", "class Use {}", Language::Java);
    let (_, inner_file) = db.add_file_at("/w/inner/Use.java", "class Use {}", Language::Java);
    let (_, orphan_file) = db.add_file_at("/w/orphan/Use.java", "class Use {}", Language::Java);
    let (_, outer_only_file) =
        db.add_file_at("/w/outer-only/Use.java", "class Use {}", Language::Java);
    db.seal_workspace();

    let id = |m: &str| CompilationId {
        module: m.into(),
        name: "main".into(),
    };
    let compilations = vlie_salsa::FileCompilations::new(
        db.db(),
        BTreeMap::from([
            (static_file, id("static")),
            (inner_file, id("inner")),
            (orphan_file, id("orphan")),
            (outer_only_file, id("outer_only")),
        ]),
        BTreeMap::from([
            (
                id("static"),
                Compilation {
                    archives: Some(Arc::from([static_jar.path])),
                    ..Default::default()
                },
            ),
            (
                id("inner"),
                Compilation {
                    archives: Some(Arc::from([inner_jar.path])),
                    ..Default::default()
                },
            ),
            (
                id("orphan"),
                Compilation {
                    archives: Some(Arc::from([orphan_jar.path])),
                    ..Default::default()
                },
            ),
            (
                id("outer_only"),
                Compilation {
                    archives: Some(Arc::from([outer_only_jar.path])),
                    ..Default::default()
                },
            ),
        ]),
    );
    db.db_mut().set_file_compilations(compilations);

    let db = db.db();
    let static_view = ClassViewKey::of_file(db, static_file);
    let inner_view = ClassViewKey::of_file(db, inner_file);
    let orphan_view = ClassViewKey::of_file(db, orphan_file);
    let outer_only_view = ClassViewKey::of_file(db, outer_only_file);
    let outer_tid = resolve_type_id_in_view(db, inner_view, "p", "Outer").unwrap();
    let inner_tid = declared_nested_type_id_in(db, inner_view, outer_tid, "Inner").unwrap();

    assert_eq!(enclosing_instance_class(db, inner_tid), None);
    assert_eq!(
        enclosing_instance_class_in(db, static_view, inner_tid),
        None
    );
    assert_eq!(
        enclosing_instance_class_in(db, inner_view, inner_tid),
        Some(outer_tid)
    );
    assert_eq!(
        enclosing_instance_class_in(db, orphan_view, inner_tid),
        None
    );
    assert_eq!(
        enclosing_instance_class_in(db, outer_only_view, inner_tid),
        None
    );
    assert_eq!(
        enclosing_class_type_id_in(db, outer_only_view, inner_tid),
        None
    );
}

#[test]
fn enclosing_type_param_reads_view_archive() {
    let dir = tempfile::tempdir().unwrap();
    let box_class = minimal_class_bytes("p/Box", Some("<E:Ljava/lang/Object;>Ljava/lang/Object;"));
    let outer_t = minimal_class_bytes("p/Outer", Some("<T:Ljava/lang/Object;>Ljava/lang/Object;"));
    let inner_t = member_class_bytes(
        "p/Outer$Inner",
        "p/Outer",
        "Inner",
        "p/Box",
        0x0001,
        Some("Lp/Box<TT;>;"),
    );
    let outer_u = minimal_class_bytes("p/Outer", Some("<U:Ljava/lang/Object;>Ljava/lang/Object;"));
    let inner_u = member_class_bytes(
        "p/Outer$Inner",
        "p/Outer",
        "Inner",
        "p/Box",
        0x0001,
        Some("Lp/Box<TU;>;"),
    );

    let jar_t = write_test_jar(
        dir.path(),
        "jar-t.jar",
        &[
            ("p/Box.class", &box_class),
            ("p/Outer.class", &outer_t),
            ("p/Outer$Inner.class", &inner_t),
        ],
    );
    let jar_u = write_test_jar(
        dir.path(),
        "jar-u.jar",
        &[
            ("p/Box.class", &box_class),
            ("p/Outer.class", &outer_u),
            ("p/Outer$Inner.class", &inner_u),
        ],
    );

    let mut db = TestDb::new();
    // Pool puts `jar_t` first (`Outer<T>`), while `view_u` reads `jar_u` (`Outer<U>`).
    let classpath = ClasspathInput::new(db.db(), Arc::from([jar_t.clone(), jar_u.clone()]));
    db.db_mut().set_classpath(classpath);
    let (_, file_t) = db.add_file_at("/w/t/Use.java", "class Use {}", Language::Java);
    let (_, file_u) = db.add_file_at("/w/u/Use.java", "class Use {}", Language::Java);
    db.seal_workspace();

    let id = |m: &str| CompilationId {
        module: m.into(),
        name: "main".into(),
    };
    let compilations = vlie_salsa::FileCompilations::new(
        db.db(),
        BTreeMap::from([(file_t, id("t")), (file_u, id("u"))]),
        BTreeMap::from([
            (
                id("t"),
                Compilation {
                    archives: Some(Arc::from([jar_t.path])),
                    ..Default::default()
                },
            ),
            (
                id("u"),
                Compilation {
                    archives: Some(Arc::from([jar_u.path])),
                    ..Default::default()
                },
            ),
        ]),
    );
    db.db_mut().set_file_compilations(compilations);

    let db = db.db();
    let view_u = ClassViewKey::of_file(db, file_u);
    let box_tid = resolve_type_id_in_view(db, view_u, "p", "Box").unwrap();
    let outer_tid = resolve_type_id_in_view(db, view_u, "p", "Outer").unwrap();
    let inner_tid = declared_nested_type_id_in(db, view_u, outer_tid, "Inner").unwrap();

    let args = type_decl_in(db, view_u, inner_tid).supertype_type_args(db, box_tid);
    assert_eq!(
        *args,
        [SupertypeTypeArg::EnclosingTypeParam {
            owner: outer_tid,
            index: 0,
        }]
    );
}

/// A `@file:JvmMultifileClass` facade (`@Metadata(k = 4)`) repeats its parts'
/// static JVM methods without Kotlin member metadata. `classpath_package_members`
/// must yield each top-level overload once from its multi-file part (`k = 5`)
/// and skip the dispatcher class (`k = 4`).
#[test]
fn classpath_package_members_skips_multifile_facade_dispatcher() {
    let jar_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures/kotlin-multifile-overloads.jar");
    let content = std::fs::read(&jar_path).expect("kotlin-multifile-overloads.jar fixture");
    let hash = vlie_core::ContentHash::of_bytes(&content);
    let mut db = TestDb::new();
    let classpath = ClasspathInput::new(
        db.db(),
        Arc::from([JarEntry::new(jar_path, *hash.as_bytes())]),
    );
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();

    let db = db.db();
    let members: Vec<_> = vlie_declaration_index::classpath_package_members(
        db,
        ClassViewKey::POOL,
        "lib.flow",
        "flowOf",
    )
    .collect();
    assert_eq!(
        members.len(),
        2,
        "expected exactly the two flowOf overloads from FlowKt__BuildersKt, got {members:?}"
    );
    for (owner, index) in members {
        let decl = type_decl_in(db, ClassViewKey::POOL, owner);
        assert!(
            decl.kotlin_class_info()
                .is_some_and(|info| info.container == 5),
            "expected multi-file part (k = 5), got {:?}",
            owner.fqn(db)
        );
        assert!(
            decl.kotlin_value_parameter_names(index).is_some(),
            "each returned overload must carry Kotlin parameter metadata"
        );
    }
}

/// Public `const val`s declared across multiple parts of a
/// `@file:JvmMultifileClass` store their JVM `ConstantValue` fields only on the
/// `k = 4` facade class. `classpath_package_members` returns the `k = 5` part
/// property and `kotlin_member_constant` reads the folded value from the
/// facade in the same archive.
#[test]
fn classpath_package_members_folds_multifile_const_vals_from_facade() {
    let jar_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures/kotlin-multifile-overloads.jar");
    let content = std::fs::read(&jar_path).expect("kotlin-multifile-overloads.jar fixture");
    let hash = vlie_core::ContentHash::of_bytes(&content);
    let (mut db, file) = TestDb::single_kotlin("import lib.flow.FIRST\nimport lib.flow.SECOND\n");
    let classpath = ClasspathInput::new(
        db.db(),
        Arc::from([JarEntry::new(jar_path, *hash.as_bytes())]),
    );
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();

    let db = db.db();
    let from = file.file_id(db);
    let view = ClassViewKey::of_file(db, from);
    for (name, expected) in [("FIRST", 7), ("SECOND", 11)] {
        let members: Vec<_> =
            vlie_declaration_index::classpath_package_members(db, view, "lib.flow", name).collect();
        assert_eq!(
            members.len(),
            1,
            "expected one multifile part property for {name}, got {members:?}"
        );
        let (owner, index) = members[0];
        let decl = type_decl_in(db, view, owner);
        assert!(
            decl.kotlin_class_info()
                .is_some_and(|info| info.container == 5),
            "expected multi-file part (k = 5) for {name}, got {:?}",
            owner.fqn(db)
        );
        assert_eq!(
            decl.kotlin_member_constant(db, from, owner, index),
            Some(vlie_type_model::constant::Constant::Int(expected)),
            "expected folded constant {expected} for multifile const val {name}"
        );
    }
}

#[test]
fn generated_serializer_companion_field_maps_to_type() {
    use smol_str::SmolStr;
    use vlie_declaration_index::{DeclaredMember, declared_member};
    use vlie_item_tree::Name;
    use vlie_salsa::{DeclOrigin, TypeId};

    let mut fixture = TestDb::new();
    fixture.add_file_at(
        "src/kotlinx/serialization/Serialization.kt",
        "package kotlinx.serialization\nannotation class Serializable\ninterface KSerializer<T>",
        Language::Kotlin,
    );
    let (_, java_id) = fixture.add_file_at("src/User.java", "class User {}", Language::Java);
    let (_, file) = fixture.add_file_at(
        "src/R.kt",
        "import kotlinx.serialization.Serializable\n@Serializable class R<T>",
        Language::Kotlin,
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let jvm = ClassViewKey::of_file(db, java_id);
    let owner = TypeId::new(
        db,
        DeclOrigin::Source(file),
        FqName::new("".into(), Box::new([SmolStr::new("R")])),
    );
    let companion = companion_type_id_in(db, jvm.declared(), owner).unwrap();
    let decl = type_decl_in(db, jvm, owner);
    let field = decl.members_by_name(db, &Name::new("Companion"));
    assert_eq!(field.len(), 1);
    assert_eq!(
        declared_member(db, jvm, owner, field.first().unwrap().member_index),
        DeclaredMember::Type(companion),
    );
}

/// ADR-0679: each member Java reads in a Kotlin file's JVM projection
/// maps to the Kotlin declaration it comes from, in the declared view.
#[test]
fn a_projected_member_maps_to_its_kotlin_declaration() {
    use smol_str::SmolStr;
    use vlie_declaration_index::{DeclaredMember, SourceView, declared_member, source_facade};
    use vlie_item_tree::Name;
    use vlie_salsa::{Db, DeclOrigin, TypeId};

    let mut db = TestDb::new();
    let kotlin = "package p\nclass Box {\n  var size: Int = 0\n  \
                  companion object { @JvmField val NAME = \"n\" }\n}\n\
                  object Reg\n@JvmName(\"topIt\") fun top(): Int = 1\n";
    let (kt, kt_id) = db.add_file_at("/w/p/Box.kt", kotlin, Language::Kotlin);
    let (_, java_id) = db.add_file_at("/w/q/User.java", "package q; class User {}", Language::Java);
    db.seal_workspace();
    let db = db.db();
    let jvm = ClassViewKey::of_file(db, java_id);
    assert_eq!(jvm.source_view(), SourceView::Jvm);
    let class = |path: &[&str]| {
        TypeId::new(
            db,
            DeclOrigin::Source(kt_id),
            FqName::new("p".into(), path.iter().map(|s| SmolStr::new(*s)).collect()),
        )
    };
    let (box_, companion, reg) = (
        class(&["Box"]),
        class(&["Box", "Companion"]),
        class(&["Reg"]),
    );
    let facade = source_facade(db, kt).expect("the file has a facade");
    fn mapped<'db>(
        db: &'db dyn Db,
        key: ClassViewKey<'db>,
        owner: TypeId<'db>,
        name: &str,
    ) -> DeclaredMember<'db> {
        let decl = type_decl_in(db, key, owner);
        let members = decl.members_by_name(db, &Name::new(name));
        let member = members
            .first()
            .unwrap_or_else(|| panic!("no member {name}"));
        declared_member(db, key, owner, member.member_index)
    }
    let mapped = |owner, name| mapped(db, jvm, owner, name);
    let member = |owner, index| DeclaredMember::Member { owner, index };
    // A getter keeps its property's slot, and a setter is appended.
    assert_eq!(mapped(box_, "getSize"), member(box_, 0));
    assert_eq!(mapped(box_, "setSize"), member(box_, 0));
    // A companion's `@JvmField` lives on the outer class.
    assert_eq!(mapped(box_, "NAME"), member(companion, 0));
    assert_eq!(mapped(box_, "Companion"), DeclaredMember::Type(companion));
    assert_eq!(mapped(reg, "INSTANCE"), DeclaredMember::Type(reg));
    // A facade member is its top-level item, under its JVM name.
    assert_eq!(mapped(facade, "topIt"), member(facade, 2));
    // The declared view names the facade member as Kotlin does.
    let declared = type_decl_in(db, jvm.declared(), facade);
    assert_eq!(
        declared.member(db, 2).map(|m| m.name.as_str().to_owned()),
        Some("top".to_owned())
    );
    // Any other view's member is its own declaration.
    let pool = ClassViewKey::POOL;
    assert_eq!(declared_member(db, pool, box_, 5), member(box_, 5));
}

/// REQ-2441: the source and JVM views share Kotlin method-parameter
/// owners. This test exercises the linked Kotlin JVM projection provider.
#[test]
fn method_type_param_owner_returns_none_for_missing_or_error_class_and_maps_kotlin_facade() {
    use vlie_declaration_index::{
        classpath_type_id, method_type_param_owner, source_facade, source_method_type_param_owner,
        type_decl,
    };
    use vlie_declaration_types::{ItemLoc, MemberDeclKind};
    use vlie_item_tree::Name;
    use vlie_salsa::{DeclOrigin, TypeId};

    let mut fixture = TestDb::new();
    let (kt_sf, kt_file) = fixture.add_file_at(
        "/w/p/Util.kt",
        "package p\n\
         @JvmName(\"renamed\") fun <T> id(x: T): T = x\n\
         val <T> T.prop: T get() = this\n\
         class Box {\n\
             @JvmName(\"boxRenamed\") fun <T> pick(x: T): T = x\n\
             val <T> T.memberProp: T get() = this\n\
             val plainField: Int = 1\n\
         }\n\
         class Empty\n",
        vlie_salsa::Language::Kotlin,
    );
    let (_, java_file) = fixture.add_file_at(
        "/w/p/Use.java",
        "package p; class Use { int field; }",
        vlie_salsa::Language::Java,
    );
    fixture.seal_workspace();
    let db = fixture.db();

    // Missing or error origins never synthesize a `DeclOrigin::Error` owner.
    let error_class = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("p", &["Missing"]),
    );
    assert!(method_type_param_owner(db, kt_file, error_class, 0).is_none());

    let missing_source = TypeId::new(
        db,
        DeclOrigin::Source(kt_file),
        FqName::from_segments("p", &["NoSuchClass"]),
    );
    assert!(method_type_param_owner(db, kt_file, missing_source, 0).is_none());

    let missing_bytecode = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("p", &["NoSuchBytecode"]),
    );
    assert!(method_type_param_owner(db, kt_file, missing_bytecode, 0).is_none());

    // Known source classes reject out-of-range indices and fields.
    let empty_class = TypeId::new(
        db,
        DeclOrigin::Source(kt_file),
        FqName::from_segments("p", &["Empty"]),
    );
    assert!(method_type_param_owner(db, kt_file, empty_class, 99).is_none());

    let java_use = TypeId::new(
        db,
        DeclOrigin::Source(java_file),
        FqName::from_segments("p", &["Use"]),
    );
    // Member 0 of `Use` is a Java field, not a method/constructor.
    assert!(method_type_param_owner(db, java_file, java_use, 0).is_none());
    assert!(method_type_param_owner(db, java_file, java_use, 5).is_none());

    // A Kotlin source file facade validates top-level item kind and maps
    // `@JvmName` functions and generic properties to their canonical
    // Kotlin source name in both Declared and JVM views.
    let facade = source_facade(db, kt_sf).expect("Util.kt has a facade");
    // Item 2 is `class Box`, not a function/property; item 99 is out of range.
    assert!(method_type_param_owner(db, kt_file, facade, 2).is_none());
    assert!(method_type_param_owner(db, kt_file, facade, 99).is_none());

    let jvm_view = ClassViewKey::of_file(db, java_file);
    let jvm_facade = type_decl_in(db, jvm_view, facade);
    let renamed_idx = jvm_facade
        .members_by_name(db, &Name::new("renamed"))
        .first()
        .expect("UtilKt exposes renamed")
        .member_index;
    let get_prop_idx = jvm_facade
        .members_by_name(db, &Name::new("getProp"))
        .first()
        .expect("UtilKt exposes getProp")
        .member_index;

    let declared_id = method_type_param_owner(db, kt_file, facade, 0)
        .expect("facade id has a declared-view owner");
    let jvm_id = method_type_param_owner(db, java_file, facade, renamed_idx)
        .expect("facade renamed has a jvm-view owner");
    let direct_id = source_method_type_param_owner(db, kt_file, &ItemLoc::top_level(0), 0, "id");
    assert_eq!(declared_id, direct_id);
    assert_eq!(jvm_id, direct_id);
    assert_eq!(jvm_id.fqn(db).class_path.as_ref(), &["id"]);

    let declared_prop = method_type_param_owner(db, kt_file, facade, 1)
        .expect("facade prop has a declared-view owner");
    let jvm_prop = method_type_param_owner(db, java_file, facade, get_prop_idx)
        .expect("facade getProp has a jvm-view owner");
    let direct_prop =
        source_method_type_param_owner(db, kt_file, &ItemLoc::top_level(1), 0, "prop");
    assert_eq!(declared_prop, direct_prop);
    assert_eq!(jvm_prop, direct_prop);
    assert_eq!(jvm_prop.fqn(db).class_path.as_ref(), &["prop"]);

    // Member `@JvmName` function and generic property getter on `Box` also
    // derive canonical Kotlin names across Declared and JVM views.
    let box_tid = TypeId::new(
        db,
        DeclOrigin::Source(kt_file),
        FqName::from_segments("p", &["Box"]),
    );
    let jvm_box = type_decl_in(db, jvm_view, box_tid);
    let box_renamed_idx = jvm_box
        .members_by_name(db, &Name::new("boxRenamed"))
        .first()
        .expect("Box exposes boxRenamed")
        .member_index;
    let box_prop_idx = jvm_box
        .members_by_name(db, &Name::new("getMemberProp"))
        .first()
        .expect("Box exposes getMemberProp")
        .member_index;
    assert_eq!(
        method_type_param_owner(db, java_file, box_tid, box_renamed_idx),
        method_type_param_owner(db, kt_file, box_tid, 0)
    );
    assert_eq!(
        method_type_param_owner(db, java_file, box_tid, box_prop_idx),
        method_type_param_owner(db, kt_file, box_tid, 1)
    );

    // Bytecode validation: reject fields and out-of-range slots when JDK is present.
    if let Some(jdk) = vlie_binary_archives::jdk_jar_entry() {
        let mut bc_fixture = TestDb::new();
        let (_, f) = bc_fixture.add_java("class C {}");
        let cp =
            vlie_salsa::ClasspathInput::new(bc_fixture.db(), Arc::from([jdk.clone()].as_slice()));
        bc_fixture.db_mut().set_classpath(cp);
        bc_fixture.seal_workspace();
        let bdb = bc_fixture.db();
        let system = classpath_type_id(bdb, "java.lang", "System").expect("System on JDK");
        let system_decl = type_decl(bdb, system);
        let out_field = system_decl
            .members(bdb)
            .iter()
            .find(|m| m.name.as_str() == "out" && matches!(m.kind, MemberDeclKind::Field { .. }))
            .expect("System.out field")
            .member_index;
        assert!(method_type_param_owner(bdb, f, system, out_field).is_none());
        assert!(method_type_param_owner(bdb, f, system, 99_999).is_none());
    }
}
