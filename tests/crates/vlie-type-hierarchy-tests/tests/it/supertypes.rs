// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public unit tests for `vlie_type_hierarchy::supertypes`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rowan::TextSize;
use salsa::Setter as _;
use vlie_core::ContentHash;
use vlie_declaration_index::{
    ClassViewKey, TypeParameterScope, ViewDependence, archives_in, class_copies, class_copy_in,
    class_view_for_walk, classpath_type_id, declared_nested_type_id, hierarchy_copies_differ,
    resolve_type_id, resolve_type_id_in_view,
};
use vlie_hir_queries::{
    anonymous_class_type_id, body_sites, file_functions, function_body, inner_member_item,
    local_class_type_id,
};
use vlie_item_tree::{MemberItem, Name, TypeRef};
use vlie_name_resolution::file_import_map;
use vlie_salsa::{
    ClasspathInput, ClasspathReader, Compilation, CompilationId, Db, DeclOrigin, FileCompilations,
    FqName, JarEntry, PlatformArchive, SourceFile, SourceText, TestDb, TypeId,
};
use vlie_test_mocks::classpath::{
    ACC_ABSTRACT, ACC_INTERFACE, ACC_PUBLIC, ClassFileBuilder, ClassSpec, InnerClassSpec,
    MemoryClasspathReader, install_memory_classpath,
};
use vlie_type_hierarchy::supertypes::{
    SignatureScope, SignatureTypeName, anonymous_class_interface, anonymous_class_superclass,
    anonymous_declaration_supertype, body_class_named, body_class_signature_name,
    body_class_superclass, body_declaration_position, body_scope_name,
    comparison_hierarchy_resolved, declared_nested_type_in, direct_supertypes, hierarchy_resolved,
    is_diamond_anonymous, lexically_enclosing_class, nested_type_in, parameterized_supertypes,
    resolve_body_class_member_type, resolve_direct_supertypes, supertypes_resolved,
    unsettled_diamond, view_matters,
};
use vlie_type_hierarchy::type_resolve::BodyTypeName;
use vlie_type_model::{
    CaptureSite, InferVarFlavour, InferVarId, IntegerConstant, Nullability, PrimitiveType, Type,
    TypeArg, TypeKind,
};

mod body_scopes;
mod compilation_views;
mod direct_and_resolved;
mod generics_and_locals;
mod local_substitution;
mod parameterized;
mod qualified_and_misc;
mod signature_scopes;

/// Build a minimal valid Java 8 class file `name` extending `superclass`
/// (both JVM internal names, e.g. `"lib/Base"`), with no members.
fn class_file(name: &str, superclass: &str) -> Vec<u8> {
    ClassFileBuilder::build(&ClassSpec::new(name).major(52).super_class(superclass))
}

fn class_file_with_signature(name: &str, superclass: &str, signature: &str) -> Vec<u8> {
    ClassFileBuilder::build(
        &ClassSpec::new(name)
            .major(65)
            .super_class(superclass)
            .sig(signature),
    )
}

fn inner_class_file(inner: &str, outer: &str, simple: &str, inner_flags: u16) -> Vec<u8> {
    ClassFileBuilder::build(
        &ClassSpec::new(inner)
            .major(65)
            .inner_classes(&[InnerClassSpec {
                inner,
                outer,
                simple,
                access: inner_flags,
            }]),
    )
}

/// Register `classes` under `/vlie-memory-classpath/<tag>` on `reader` and
/// return its deterministic [`JarEntry`].
fn memory_archive(
    reader: &MemoryClasspathReader,
    tag: &str,
    classes: &[(&str, Vec<u8>)],
) -> JarEntry {
    let path = PathBuf::from(format!("/vlie-memory-classpath/{tag}"));
    reader.add_archive(&path);
    for (name, bytes) in classes {
        reader.add_class(&path, name, bytes.clone());
    }
    reader.jar_entry(path)
}

/// A `main` compilation of `module` that reads `archives`, in order.
fn reading(module: &str, archives: &[&Path]) -> (CompilationId, Compilation) {
    let archives: Vec<PathBuf> = archives.iter().map(|p| p.to_path_buf()).collect();
    (
        CompilationId {
            module: module.into(),
            name: "main".into(),
        },
        Compilation {
            archives: Some(Arc::from(archives)),
            depends_on: Vec::new(),
            platform: None,
            patches: Default::default(),
            ..Compilation::default()
        },
    )
}

fn interface_file(name: &str, superinterfaces: &[&str]) -> Vec<u8> {
    ClassFileBuilder::build(
        &ClassSpec::new(name)
            .access(ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)
            .interfaces(superinterfaces),
    )
}

/// Build one multi-release in-memory platform archive at a single path
/// modeling the Java 17 vs Java 21 `java.util.List` hierarchy
/// (`SequencedCollection` inserted in `META-INF/versions/21/`).
fn synthetic_release_platforms(reader: &MemoryClasspathReader) -> (JarEntry, JarEntry) {
    let path = PathBuf::from("/vlie-memory-classpath/jdk-platform.jar");
    reader.add_archive(&path);
    reader.add_entry(
        &path,
        "META-INF/MANIFEST.MF",
        b"Manifest-Version: 1.0\nMulti-Release: true\n".to_vec(),
    );
    let object = ClassFileBuilder::build(&ClassSpec::new("java/lang/Object").no_super());
    let iterable = interface_file("java/lang/Iterable", &[]);
    let collection = interface_file("java/util/Collection", &["java/lang/Iterable"]);
    let array_list = ClassFileBuilder::build(
        &ClassSpec::new("java/util/ArrayList").interfaces(&["java/util/List"]),
    );
    reader.add_class(&path, "java/lang/Object", object);
    reader.add_class(&path, "java/lang/Iterable", iterable);
    reader.add_class(&path, "java/util/Collection", collection);
    reader.add_class(
        &path,
        "java/util/List",
        interface_file("java/util/List", &["java/util/Collection"]),
    );
    reader.add_class(&path, "java/util/ArrayList", array_list);
    reader.add_class(
        &path,
        "META-INF/versions/21/java/util/SequencedCollection",
        interface_file("java/util/SequencedCollection", &["java/util/Collection"]),
    );
    reader.add_class(
        &path,
        "META-INF/versions/21/java/util/List",
        interface_file("java/util/List", &["java/util/SequencedCollection"]),
    );
    let hash = reader.archive_hash(&path);
    (
        JarEntry::at_release(path.clone(), hash, 17),
        JarEntry::at_release(path, hash, 21),
    )
}

fn applied<'db>(db: &'db dyn Db, base: TypeId<'db>, args: Vec<TypeArg<'db>>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: args.into_boxed_slice(),
            outer: None,
        },
        Nullability::NotNull,
    )
}

fn bare<'db>(db: &'db dyn Db, base: TypeId<'db>) -> Type<'db> {
    applied(db, base, Vec::new())
}

fn supertype_names<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    base: TypeId<'db>,
) -> Vec<String> {
    parameterized_supertypes(db, view, bare(db, base))
        .iter()
        .filter_map(|t| match t.kind(db) {
            TypeKind::Applied { base, .. } => {
                let fqn = base.fqn(db);
                if fqn.package.is_empty() {
                    Some(fqn.class_path.join("."))
                } else {
                    Some(format!("{}.{}", fqn.package, fqn.class_path.join(".")))
                }
            }
            _ => None,
        })
        .collect()
}

fn base_supertypes<'db>(db: &'db dyn Db, view: ClassViewKey<'db>) -> Vec<String> {
    let base = classpath_type_id(db, "lib", "Base").expect("Base resolves");
    supertype_names(db, view, base)
}

fn top_level_func<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    predicate: impl Fn(&vlie_hir_queries::Body<'db>) -> bool,
) -> (
    vlie_hir_queries::FunctionLoc<'db>,
    Arc<vlie_hir_queries::BodyWithSourceMap<'db>>,
) {
    file_functions(db, sf)
        .iter()
        .copied()
        .find_map(|f| {
            let bwsm = function_body(db, f);
            predicate(&bwsm.body).then_some((f, bwsm))
        })
        .expect("matching function body")
}

fn find_local<'db>(
    db: &'db dyn Db,
    func: vlie_hir_queries::FunctionLoc<'db>,
    body: &vlie_hir_queries::Body<'db>,
    name: &str,
) -> TypeId<'db> {
    let idx = body
        .local_classes
        .iter()
        .position(|c| c.name.as_str() == name)
        .expect("local class present") as u32;
    local_class_type_id(db, body, func, idx).expect("local class tid")
}

fn find_inner_method<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    method_name: &str,
) -> vlie_hir_queries::FunctionLoc<'db> {
    file_functions(db, sf)
        .iter()
        .copied()
        .find(|&f| {
            inner_member_item(db, f).is_some_and(|m| match m {
                MemberItem::Method(m) => m.name.as_str() == method_name,
                _ => false,
            })
        })
        .expect("inner member method")
}
