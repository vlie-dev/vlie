// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Targeted Round-1 coverage for Kotlin typealias lookup, visibility,
//! qualifier-path collisions, inner-superclass enclosing arguments (source and
//! bytecode), real compiled Kotlin metadata jars, generic DAG sharing, and
//! independent node/argument-clone bounds.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use vlie_declaration_index::resolve_type_id_from;
use vlie_declarations_kotlin::{
    AliasError, ClassifierLookup, ClassifierScope, ExpandedAliasType, ExpandedTypeArg,
    class_and_enclosing, expanded_alias_decl, lookup_kotlin_classifier, type_alias_in_scope,
    type_alias_named,
};
use vlie_item_tree::{Name, TypeRef};
use vlie_name_resolution::{file_import_map, resolve_type_ref_to_id};
use vlie_salsa::{
    ClasspathInput, Compilation, CompilationId, FileCompilations, JarEntry, Language,
};
use vlie_test_mocks::TestDb;
use vlie_type_model::Nullability;

fn named(qualifier: &[&str], name: &str, args: Vec<TypeRef>) -> TypeRef {
    TypeRef::Named {
        qualifier: qualifier.iter().map(|s| Name::new(*s)).collect(),
        name: Name::new(name),
        type_args: args.into_boxed_slice(),
        qualifier_args: Box::default(),
        nullable: Nullability::NotNull,
    }
}

fn find_tool(binary: &str, fallbacks: &[&str]) -> Option<std::path::PathBuf> {
    for candidate in fallbacks {
        let p = Path::new(candidate);
        if p.is_file() {
            return Some(p.to_path_buf());
        }
    }
    if Command::new(binary).arg("-version").output().is_ok() {
        return Some(std::path::PathBuf::from(binary));
    }
    None
}

fn jar_from_dir(classes_dir: &Path, jar_path: &Path) -> JarEntry {
    let file = std::fs::File::create(jar_path).expect("create jar");
    let mut zip = zip::ZipWriter::new(file);
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    fn walk(
        base: &Path,
        cur: &Path,
        zip: &mut zip::ZipWriter<std::fs::File>,
        options: zip::write::SimpleFileOptions,
    ) {
        for entry in std::fs::read_dir(cur).expect("read_dir") {
            let entry = entry.expect("entry");
            let path = entry.path();
            if path.is_dir() {
                walk(base, &path, zip, options);
            } else {
                let rel = path.strip_prefix(base).expect("strip_prefix");
                let name = rel.to_string_lossy().replace('\\', "/");
                zip.start_file(name, options).expect("start_file");
                let bytes = std::fs::read(&path).expect("read class file");
                zip.write_all(&bytes).expect("write class bytes");
            }
        }
    }
    walk(classes_dir, classes_dir, &mut zip, options);
    zip.finish().expect("finish jar");
    let hash = *vlie_runtime::hash_classpath_entry_cached(jar_path)
        .expect("hash archive")
        .as_bytes();
    JarEntry::new(jar_path.to_path_buf(), hash)
}

/// When a scoped head `a.Outer` collides with a root-qualified inner class
/// `a.Outer<String>.Inner<Int>`, `expand_named` attaches `qualifier_args` to
/// the root-qualified `a.Outer` chosen by lookup, never the colliding `p.a.Outer`.
#[test]
fn qualifier_path_collision_attaches_args_to_selected_root_inner_class() {
    let mut db = TestDb::new();
    db.add_file_at(
        "a/Outer.kt",
        "package a\nclass Outer<T> { inner class Inner<U> }\n",
        Language::Kotlin,
    );
    let (_, file) = db.add_file_at(
        "p/Use.kt",
        r#"package p

class a {
    class Outer<X>
}

typealias PickRoot = a.Outer<String>.Inner<Int>
"#,
        Language::Kotlin,
    );
    db.seal_workspace();

    let root_outer = resolve_type_id_from(db.db(), file, "a", "Outer").expect("a.Outer");
    let loc = type_alias_named(db.db(), file, &named(&[], "PickRoot", vec![])).expect("PickRoot");
    let decl = expanded_alias_decl(db.db(), file, loc).expect("PickRoot expanded");
    match decl.body.as_ref() {
        ExpandedAliasType::Class {
            type_id,
            args,
            outer,
            ..
        } => {
            assert_eq!(type_id.fqn(db.db()).package.as_str(), "a");
            assert_eq!(type_id.fqn(db.db()).class_path.as_ref(), ["Outer", "Inner"]);
            assert_eq!(args.len(), 1);
            let Some(outer_ty) = outer else {
                panic!("expected outer type on a.Outer<String>.Inner<Int>");
            };
            match outer_ty.as_ref() {
                ExpandedAliasType::Class {
                    type_id: outer_id,
                    args: outer_args,
                    ..
                } => {
                    assert_eq!(*outer_id, root_outer);
                    assert_eq!(outer_args.len(), 1);
                    assert!(matches!(
                        &outer_args[0],
                        ExpandedTypeArg::Invariant(arg)
                            if matches!(arg.as_ref(), ExpandedAliasType::Class { type_id, .. }
                                if type_id.fqn(db.db()).class_path.as_ref() == ["String"])
                    ));
                }
                other => panic!("expected outer Class a.Outer<String>, got {other:?}"),
            }
        }
        other => panic!("expected inner Class, got {other:?}"),
    }
}

/// Lifting through a subclass whose `extends` clause specifies explicit
/// enclosing arguments (`Sub extends Outer<String>.Parent<Integer>`) preserves
/// `Outer<String>` for both Java source declarations and compiled bytecode jars.
#[test]
fn inner_superclass_explicit_enclosing_args_from_java_source_and_bytecode_jar() {
    let java_outer = r#"package p;
public class Outer<T> {
    public class Parent<U> {
        public class Child<V> {}
    }
}
"#;
    let java_tags = "package p;\npublic class TagA {}\n";
    let java_tag_b = "package p;\npublic class TagB {}\n";
    let java_tag_c = "package p;\npublic class TagC {}\n";
    let java_sub = r#"package p;
public class Sub extends Outer<TagA>.Parent<TagB> {
    public Sub(Outer<TagA> o) {
        o.super();
    }
}
"#;
    let kt_use = "package p\ntypealias A = Sub.Child<TagC>\n";

    // 1. Java source hierarchy.
    let mut src_db = TestDb::new();
    src_db.add_file_at("p/TagA.java", java_tags, Language::Java);
    src_db.add_file_at("p/TagB.java", java_tag_b, Language::Java);
    src_db.add_file_at("p/TagC.java", java_tag_c, Language::Java);
    src_db.add_file_at("p/Outer.java", java_outer, Language::Java);
    src_db.add_file_at("p/Sub.java", java_sub, Language::Java);
    let (_, kt_file) = src_db.add_file_at("p/Use.kt", kt_use, Language::Kotlin);
    src_db.seal_workspace();
    assert_inner_superclass_enclosing(&src_db, kt_file, "java source");

    // 2. Compiled bytecode JAR hierarchy (if `javac` is available).
    let Some(javac) = find_tool("javac", &[]) else {
        vlie_test_support::lacks("javac", false);
        return;
    };
    let dir = tempfile::tempdir().expect("tempdir");
    let src_dir = dir.path().join("src/p");
    let out_dir = dir.path().join("classes");
    std::fs::create_dir_all(&src_dir).expect("mkdir src");
    std::fs::create_dir_all(&out_dir).expect("mkdir classes");
    std::fs::write(src_dir.join("TagA.java"), java_tags).expect("write TagA.java");
    std::fs::write(src_dir.join("TagB.java"), java_tag_b).expect("write TagB.java");
    std::fs::write(src_dir.join("TagC.java"), java_tag_c).expect("write TagC.java");
    std::fs::write(src_dir.join("Outer.java"), java_outer).expect("write Outer.java");
    std::fs::write(src_dir.join("Sub.java"), java_sub).expect("write Sub.java");
    let status = Command::new(&javac)
        .arg("-d")
        .arg(&out_dir)
        .arg(src_dir.join("TagA.java"))
        .arg(src_dir.join("TagB.java"))
        .arg(src_dir.join("TagC.java"))
        .arg(src_dir.join("Outer.java"))
        .arg(src_dir.join("Sub.java"))
        .status()
        .expect("run javac");
    assert!(status.success(), "javac failed compiling test fixture");
    let jar = jar_from_dir(&out_dir, &dir.path().join("hier.jar"));

    let mut jar_db = TestDb::new();
    let classpath = ClasspathInput::new(jar_db.db(), Arc::from([jar].as_slice()));
    jar_db.db_mut().set_classpath(classpath);
    let (_, kt_jar_file) = jar_db.add_file_at("p/Use.kt", kt_use, Language::Kotlin);
    jar_db.seal_workspace();
    assert_inner_superclass_enclosing(&jar_db, kt_jar_file, "bytecode jar");
}

fn assert_inner_superclass_enclosing(db: &TestDb, kt_file: vlie_salsa::FileId, label: &str) {
    let loc = type_alias_named(db.db(), kt_file, &named(&[], "A", vec![])).expect("A");
    let decl = expanded_alias_decl(db.db(), kt_file, loc).expect("A expanded");
    let ExpandedAliasType::Class {
        type_id: child_id,
        args: child_args,
        outer: parent_outer,
        ..
    } = decl.body.as_ref()
    else {
        panic!("{label}: expected Child Class, got {:?}", decl.body);
    };
    assert_eq!(
        child_id.fqn(db.db()).class_path.as_ref(),
        ["Outer", "Parent", "Child"],
        "{label}"
    );
    assert_eq!(child_args.len(), 1, "{label}");

    let Some(parent_ty) = parent_outer else {
        panic!("{label}: expected Parent outer type");
    };
    let ExpandedAliasType::Class {
        type_id: parent_id,
        args: parent_args,
        outer: outer_outer,
        ..
    } = parent_ty.as_ref()
    else {
        panic!("{label}: expected Parent Class, got {parent_ty:?}");
    };
    assert_eq!(
        parent_id.fqn(db.db()).class_path.as_ref(),
        ["Outer", "Parent"],
        "{label}"
    );
    assert!(
        matches!(
            parent_args.as_ref(),
            [ExpandedTypeArg::Invariant(arg)]
                if matches!(arg.as_ref(), ExpandedAliasType::Class { type_id, .. }
                    if type_id.fqn(db.db()).class_path.as_ref() == ["TagB"])
        ),
        "{label}: expected Parent<TagB>, got {parent_args:?}"
    );

    let Some(outer_ty) = outer_outer else {
        panic!("{label}: expected Outer<TagA> enclosing Parent<TagB>");
    };
    let ExpandedAliasType::Class {
        type_id: outer_id,
        args: outer_args,
        ..
    } = outer_ty.as_ref()
    else {
        panic!("{label}: expected Outer Class, got {outer_ty:?}");
    };
    assert_eq!(
        outer_id.fqn(db.db()).class_path.as_ref(),
        ["Outer"],
        "{label}"
    );
    assert!(
        matches!(
            outer_args.as_ref(),
            [ExpandedTypeArg::Invariant(arg)]
                if matches!(arg.as_ref(), ExpandedAliasType::Class { type_id, .. }
                    if type_id.fqn(db.db()).class_path.as_ref() == ["TagA"])
        ),
        "{label}: expected Outer<TagA>, got {outer_args:?}"
    );
}

/// Real `kotlinc`-compiled Kotlin metadata JAR preserves `context(...)`,
/// extension receivers, `suspend`, inner-class `outer`, parameter IDs, and
/// visibility filtering when lowered into `ExpandedAliasType`.
#[test]
fn compiled_kotlin_metadata_jar_lowers_context_receiver_suspend_outer_and_param_ids() {
    let Some(kotlinc) = find_tool(
        "kotlinc",
        &["/home/worker/.local/share/mise/installs/kotlin/2.4.20/kotlinc/bin/kotlinc"],
    ) else {
        vlie_test_support::lacks("kotlinc", false);
        return;
    };
    let dir = tempfile::tempdir().expect("tempdir");
    let kt_src = dir.path().join("Lib.kt");
    let jar_path = dir.path().join("lib.jar");
    std::fs::write(
        &kt_src,
        r#"package klib

class Ctx
class Recv
class Outer<T> {
    inner class Inner<U>
}

typealias CtxSuspendFn<A, R> = suspend context(Ctx) Recv.(A) -> R
typealias InnerAlias<X> = Outer<X>.Inner<Int>?
private typealias HiddenAlias = String
internal typealias ModuleOnlyAlias = String
"#,
    )
    .expect("write Lib.kt");

    let status = Command::new(&kotlinc)
        .arg("-Xcontext-parameters")
        .arg(&kt_src)
        .arg("-d")
        .arg(&jar_path)
        .status()
        .expect("run kotlinc");
    assert!(status.success(), "kotlinc failed compiling metadata jar");

    let hash = *vlie_runtime::hash_classpath_entry_cached(&jar_path)
        .expect("hash jar")
        .as_bytes();
    let lib_jar = JarEntry::new(jar_path, hash);
    let mut jars = vec![lib_jar];
    if let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() {
        jars.push(JarEntry::new(stdlib, [0; 16]));
    }

    let mut db = TestDb::new();
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars.as_slice()));
    db.db_mut().set_classpath(classpath);
    let (_, use_file) = db.add_file_at(
        "use/Use.kt",
        "package use\nimport klib.*\n",
        Language::Kotlin,
    );
    db.seal_workspace();

    // 1. `CtxSuspendFn<A, R>` preserves context, receiver, param, return, suspend.
    let fn_loc = type_alias_named(db.db(), use_file, &named(&[], "CtxSuspendFn", vec![]))
        .expect("CtxSuspendFn");
    let fn_decl = expanded_alias_decl(db.db(), use_file, fn_loc).expect("CtxSuspendFn expanded");
    assert_eq!(fn_decl.type_params.len(), 2);
    match fn_decl.body.as_ref() {
        ExpandedAliasType::Function(func) => {
            assert!(func.suspend, "expected suspend function");
            assert_eq!(func.context.len(), 1, "expected 1 context param");
            assert!(
                matches!(func.context[0].as_ref(), ExpandedAliasType::Class { type_id, .. }
                    if type_id.fqn(db.db()).class_path.as_ref() == ["Ctx"])
            );
            assert!(
                matches!(func.receiver.as_deref(), Some(ExpandedAliasType::Class { type_id, .. })
                    if type_id.fqn(db.db()).class_path.as_ref() == ["Recv"])
            );
            assert_eq!(func.params.len(), 1);
            assert!(matches!(
                func.params[0].as_ref(),
                ExpandedAliasType::AliasParam { index: 0, .. }
            ));
            assert!(matches!(
                func.ret.as_ref(),
                ExpandedAliasType::AliasParam { index: 1, .. }
            ));
        }
        other => panic!("expected Function, got {other:?}"),
    }

    // 2. `InnerAlias<X> = Outer<X>.Inner<Int>?` preserves `outer` + nullable.
    let inner_loc =
        type_alias_named(db.db(), use_file, &named(&[], "InnerAlias", vec![])).expect("InnerAlias");
    let inner_decl =
        expanded_alias_decl(db.db(), use_file, inner_loc).expect("InnerAlias expanded");
    match inner_decl.body.as_ref() {
        ExpandedAliasType::Class {
            type_id,
            outer,
            nullable,
            ..
        } => {
            assert_eq!(type_id.fqn(db.db()).class_path.as_ref(), ["Outer", "Inner"]);
            assert_eq!(*nullable, Nullability::Nullable);
            let Some(outer_ty) = outer else {
                panic!("expected outer Outer<X> on compiled InnerAlias");
            };
            match outer_ty.as_ref() {
                ExpandedAliasType::Class {
                    type_id: o_id,
                    args: o_args,
                    ..
                } => {
                    assert_eq!(o_id.fqn(db.db()).class_path.as_ref(), ["Outer"]);
                    assert!(matches!(
                        o_args.as_ref(),
                        [ExpandedTypeArg::Invariant(arg)]
                            if matches!(arg.as_ref(), ExpandedAliasType::AliasParam { index: 0, .. })
                    ));
                }
                other => panic!("expected outer Class, got {other:?}"),
            }
        }
        other => panic!("expected inner Class, got {other:?}"),
    }

    // 3. Private and non-friend internal library aliases are hidden from consumers.
    assert!(type_alias_named(db.db(), use_file, &named(&[], "HiddenAlias", vec![])).is_none());
    assert!(type_alias_named(db.db(), use_file, &named(&[], "ModuleOnlyAlias", vec![])).is_none());
}

/// Lookup visibility, ambiguity, shadowing, companion precedence, and main/test
/// view isolation in both `lookup_kotlin_classifier` and `resolve_type_ref_to_id`.
#[test]
fn lookup_visibility_ambiguity_shadowing_and_view_isolation() {
    let mut db = TestDb::new();
    // Packages for explicit import conflict, mixed class/alias star conflict,
    // and private member visibility filtering.
    db.add_file_at(
        "a/Defs.kt",
        r#"package a
class Dup
class Mixed
class Outer {
    private class Priv
    protected class Prot
    class Pub
}
"#,
        Language::Kotlin,
    );
    db.add_file_at(
        "b/Defs.kt",
        r#"package b
class Dup
typealias Mixed = Int
class Priv
"#,
        Language::Kotlin,
    );
    db.add_file_at(
        "j/JavaBase.java",
        r#"package j;
public class JavaBase {
    class PkgNested {}
    protected class ProtNested {}
    private class PrivNested {}
}
"#,
        Language::Java,
    );
    let (use_sf, use_file) = db.add_file_at(
        "u/Use.kt",
        r#"package u
import a.Dup
import b.Dup
import a.*
import b.*
import a.Outer.*
import j.JavaBase

open class Super {
    class FromCompOrSuper
    protected class ProtFromSuper
    private class PrivFromSuper
}

class Host : Super() {
    companion object {
        class FromCompOrSuper
    }
    typealias CheckComp = FromCompOrSuper
    typealias CheckProt = ProtFromSuper
    typealias CheckPriv = PrivFromSuper
}

class JavaSub : JavaBase() {
    typealias CheckJavaPkg = PkgNested
    typealias CheckJavaProt = ProtNested
    typealias CheckJavaPriv = PrivNested
}

class OuterGeneric<T> {
    class StaticNested {
        typealias HideOuterParam = T
    }
    inner class InnerNested {
        typealias SeeOuterParam = T
    }
}
"#,
        Language::Kotlin,
    );
    db.seal_workspace();

    let scope = ClassifierScope {
        file: use_file,
        enclosing: &[],
        type_params: &[],
        header: None,
        type_parameters: vlie_declaration_index::TypeParameterScope::Captured,
    };
    let fim = file_import_map(db.db(), use_sf);

    // Explicit import conflict -> Ambiguous and `resolve_type_ref_to_id` returns None.
    assert_eq!(
        lookup_kotlin_classifier(db.db(), scope, &[], &Name::new("Dup")),
        ClassifierLookup::Ambiguous
    );
    assert_eq!(
        resolve_type_ref_to_id(db.db(), &fim, &named(&[], "Dup", vec![])),
        None
    );

    // Mixed class + alias star import conflict -> Ambiguous and `resolve_type_ref_to_id` returns None.
    assert_eq!(
        lookup_kotlin_classifier(db.db(), scope, &[], &Name::new("Mixed")),
        ClassifierLookup::Ambiguous
    );
    assert_eq!(
        resolve_type_ref_to_id(db.db(), &fim, &named(&[], "Mixed", vec![])),
        None
    );

    // `a.Outer.Priv` is private so `import a.Outer.*` ignores it and `b.Priv` wins cleanly.
    let b_priv = resolve_type_id_from(db.db(), use_file, "b", "Priv").expect("b.Priv");
    assert_eq!(
        lookup_kotlin_classifier(db.db(), scope, &[], &Name::new("Priv")).as_class(),
        Some(b_priv)
    );
    // External qualified access to private / Kotlin-protected members is blocked.
    assert_eq!(
        lookup_kotlin_classifier(
            db.db(),
            scope,
            &[Name::new("a"), Name::new("Outer")],
            &Name::new("Priv")
        ),
        ClassifierLookup::Unresolved
    );
    assert_eq!(
        lookup_kotlin_classifier(
            db.db(),
            scope,
            &[Name::new("a"), Name::new("Outer")],
            &Name::new("Prot")
        ),
        ClassifierLookup::Unresolved
    );
    assert!(
        lookup_kotlin_classifier(
            db.db(),
            scope,
            &[Name::new("a"), Name::new("Outer")],
            &Name::new("Pub")
        )
        .as_class()
        .is_some()
    );

    // Companion beats inherited superclass member; protected inherited visible; private hidden.
    let host_id = resolve_type_id_from(db.db(), use_file, "u", "Host").expect("Host");
    let host_enc = class_and_enclosing(db.db(), host_id);
    let comp_loc = type_alias_in_scope(
        db.db(),
        use_file,
        &host_enc,
        &named(&[], "CheckComp", vec![]),
    )
    .expect("CheckComp");
    let comp_decl = expanded_alias_decl(db.db(), use_file, comp_loc).expect("comp_decl");
    assert!(
        matches!(comp_decl.body.as_ref(), ExpandedAliasType::Class { type_id, .. }
            if type_id.fqn(db.db()).class_path.as_ref() == ["Host", "Companion", "FromCompOrSuper"]),
        "companion must win over superclass, got {:?}",
        comp_decl.body
    );

    let prot_loc = type_alias_in_scope(
        db.db(),
        use_file,
        &host_enc,
        &named(&[], "CheckProt", vec![]),
    )
    .expect("CheckProt");
    assert!(matches!(
        expanded_alias_decl(db.db(), use_file, prot_loc)
            .expect("prot_decl")
            .body
            .as_ref(),
        ExpandedAliasType::Class { .. }
    ));

    let priv_loc = type_alias_in_scope(
        db.db(),
        use_file,
        &host_enc,
        &named(&[], "CheckPriv", vec![]),
    )
    .expect("CheckPriv");
    assert_eq!(
        expanded_alias_decl(db.db(), use_file, priv_loc)
            .expect("priv_decl")
            .body
            .error_kind(),
        Some(AliasError::Unresolved)
    );

    // Cross-package Java superclass: `protected` visible, `package-private` and `private` hidden.
    let java_sub = resolve_type_id_from(db.db(), use_file, "u", "JavaSub").expect("JavaSub");
    let jsub_enc = class_and_enclosing(db.db(), java_sub);
    let j_prot = type_alias_in_scope(
        db.db(),
        use_file,
        &jsub_enc,
        &named(&[], "CheckJavaProt", vec![]),
    )
    .expect("CheckJavaProt");
    assert!(matches!(
        expanded_alias_decl(db.db(), use_file, j_prot)
            .expect("j_prot")
            .body
            .as_ref(),
        ExpandedAliasType::Class { .. }
    ));
    for hidden in ["CheckJavaPkg", "CheckJavaPriv"] {
        let loc = type_alias_in_scope(db.db(), use_file, &jsub_enc, &named(&[], hidden, vec![]))
            .unwrap_or_else(|| panic!("{hidden}"));
        assert_eq!(
            expanded_alias_decl(db.db(), use_file, loc)
                .expect(hidden)
                .body
                .error_kind(),
            Some(AliasError::Unresolved),
            "{hidden} must not be visible across packages"
        );
    }

    // Inner vs non-inner outer type-parameter shadowing.
    let outer_gen =
        resolve_type_id_from(db.db(), use_file, "u", "OuterGeneric").expect("OuterGeneric");
    let view = vlie_declaration_index::ClassViewKey::of_file(db.db(), use_file);
    let static_nested = vlie_declaration_index::declared_nested_type_id_in(
        db.db(),
        view,
        outer_gen,
        "StaticNested",
    )
    .expect("StaticNested");
    let inner_nested =
        vlie_declaration_index::declared_nested_type_id_in(db.db(), view, outer_gen, "InnerNested")
            .expect("InnerNested");
    let hide_loc = type_alias_in_scope(
        db.db(),
        use_file,
        &class_and_enclosing(db.db(), static_nested),
        &named(&[], "HideOuterParam", vec![]),
    )
    .expect("HideOuterParam");
    assert_eq!(
        expanded_alias_decl(db.db(), use_file, hide_loc)
            .expect("hide")
            .body
            .error_kind(),
        Some(AliasError::Unresolved)
    );
    let see_loc = type_alias_in_scope(
        db.db(),
        use_file,
        &class_and_enclosing(db.db(), inner_nested),
        &named(&[], "SeeOuterParam", vec![]),
    )
    .expect("SeeOuterParam");
    assert_eq!(
        expanded_alias_decl(db.db(), use_file, see_loc)
            .expect("see")
            .body
            .error_kind(),
        Some(AliasError::Unresolved)
    );
    let inner_enclosing = class_and_enclosing(db.db(), inner_nested);
    let inner_scope = ClassifierScope {
        file: use_file,
        enclosing: &inner_enclosing,
        type_params: &[],
        header: None,
        type_parameters: vlie_declaration_index::TypeParameterScope::Captured,
    };
    assert!(matches!(
        lookup_kotlin_classifier(db.db(), inner_scope, &[], &Name::new("T")),
        ClassifierLookup::EnclosingTypeParam { owner, index: 0 } if owner == outer_gen
    ));
    let static_enclosing = class_and_enclosing(db.db(), static_nested);
    let static_scope = ClassifierScope {
        enclosing: &static_enclosing,
        ..inner_scope
    };
    assert_eq!(
        lookup_kotlin_classifier(db.db(), static_scope, &[], &Name::new("T")),
        ClassifierLookup::Unresolved
    );

    // Main/test compilation view isolation in `resolve_type_ref_to_id`:
    // `test` referencing `MainAlias` resolves to `main`'s `p.Item`, not `test`'s.
    let mut view_db = TestDb::new();
    let (_, main_item_file) =
        view_db.add_file_at("main/Item.kt", "package p\nclass Item\n", Language::Kotlin);
    let (_, main_alias_file) = view_db.add_file_at(
        "main/Aliases.kt",
        "package p\ntypealias MainAlias = Item\n",
        Language::Kotlin,
    );
    let (_, test_item_file) =
        view_db.add_file_at("test/Item.kt", "package p\nclass Item\n", Language::Kotlin);
    let (test_use_sf, test_use_file) =
        view_db.add_file_at("test/Use.kt", "package p\nclass Use\n", Language::Kotlin);
    view_db.seal_workspace();

    let main_id = CompilationId {
        module: "app".into(),
        name: "main".into(),
    };
    let test_id = CompilationId {
        module: "app".into(),
        name: "test".into(),
    };
    let mut files = BTreeMap::new();
    files.insert(main_item_file, main_id.clone());
    files.insert(main_alias_file, main_id.clone());
    files.insert(test_item_file, test_id.clone());
    files.insert(test_use_file, test_id.clone());
    let mut comps = BTreeMap::new();
    comps.insert(main_id.clone(), Compilation::default());
    comps.insert(
        test_id,
        Compilation {
            friend_compilations: vec![main_id],
            ..Compilation::default()
        },
    );
    let fc = FileCompilations::new(view_db.db(), files, comps);
    view_db.db_mut().set_file_compilations(fc);

    let main_item = resolve_type_id_from(view_db.db(), main_item_file, "p", "Item").expect("main");
    let test_item = resolve_type_id_from(view_db.db(), test_item_file, "p", "Item").expect("test");
    assert_ne!(main_item, test_item);

    let test_fim = file_import_map(view_db.db(), test_use_sf);
    assert_eq!(
        resolve_type_ref_to_id(view_db.db(), &test_fim, &named(&[], "MainAlias", vec![])),
        Some(main_item),
        "test view referencing MainAlias must resolve to main's TypeId"
    );
}
