// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared helpers of the walk on an inference context, one module for each
//! topic.

mod annotation_names;
mod calls;
mod captures;
mod enclosing_classes;
mod inference_variables;
mod members;
mod operators;
mod signature_scope;
mod type_parameters;
mod types;

use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::FunctionLoc;
use vlie_hir_queries::InnerClass;
use vlie_hir_queries::InnerMember;
use vlie_hir_queries::InnerStep;
use vlie_salsa::Db;
use vlie_salsa::DeclOrigin;
use vlie_salsa::FqName;
use vlie_salsa::Language;
use vlie_salsa::SourceFile;
use vlie_salsa::TestDb;
use vlie_salsa::TypeId;
use vlie_type_model::Nullability;
use vlie_type_model::Type;
use vlie_type_model::TypeArg;
use vlie_type_model::TypeKind;

/// The class `file` declares at `path` in the root package.
fn class<'db>(db: &'db dyn Db, file: SourceFile, path: &[&str]) -> TypeId<'db> {
    let origin = DeclOrigin::Source(file.file_id(db));
    TypeId::new(db, origin, FqName::from_segments("", path))
}

/// A class no source declares, by its name.
fn missing_class<'db>(db: &'db dyn Db, package: &str, name: &str) -> TypeId<'db> {
    let name = FqName::from_segments(package, &[name]);
    TypeId::new(db, DeclOrigin::Error, name)
}

/// The non-null `base<args>`, a class with no generic class around it.
fn applied<'db>(db: &'db dyn Db, base: TypeId<'db>, args: &[TypeArg<'db>]) -> Type<'db> {
    let kind = TypeKind::Applied {
        base,
        args: args.into(),
        outer: None,
    };
    Type::new(db, kind, Nullability::NotNull)
}

/// The type parameter `index` of `owner`, as `nullability` reads it.
fn parameter<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    index: u16,
    nullability: Nullability,
) -> Type<'db> {
    Type::new(db, TypeKind::TypeParam { owner, index }, nullability)
}

/// The body of member `index` of the top-level declaration `item`.
fn member<'db>(db: &'db dyn Db, file: SourceFile, item: u32, index: u32) -> FunctionLoc<'db> {
    FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(item), index)
}

/// The body of member `index` of the class that `path` leads to: a top-level
/// declaration, then the member index of each class inside it.
fn nested_member<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    path: &[u32],
    index: u32,
) -> FunctionLoc<'db> {
    let class = ItemLoc {
        top_level: path[0],
        nesting: path[1..].into(),
    };
    FunctionLoc::of_member(db, file.file_id(db), class, index)
}

/// A sealed workspace of one Kotlin script.
fn script(source: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("build.gradle.kts", source, Language::KotlinScript);
    db.seal_workspace();
    (db, file)
}

/// The body of the first anonymous class's method `index` that `function`
/// declares.
fn anonymous_method<'db>(
    db: &'db dyn Db,
    function: FunctionLoc<'db>,
    index: u32,
) -> FunctionLoc<'db> {
    inner(db, function, InnerClass::Anonymous(0), index)
}

/// The body of the first local class's method `index` that `function`
/// declares.
fn local_method<'db>(db: &'db dyn Db, function: FunctionLoc<'db>, index: u32) -> FunctionLoc<'db> {
    inner(db, function, InnerClass::Local(0), index)
}

/// The body of the second local class's method `index` that `function`
/// declares.
fn second_local_method<'db>(
    db: &'db dyn Db,
    function: FunctionLoc<'db>,
    index: u32,
) -> FunctionLoc<'db> {
    inner(db, function, InnerClass::Local(1), index)
}

fn inner<'db>(
    db: &'db dyn Db,
    function: FunctionLoc<'db>,
    class: InnerClass,
    index: u32,
) -> FunctionLoc<'db> {
    let member = InnerMember::Method(index);
    function.child(db, InnerStep { class, member })
}
