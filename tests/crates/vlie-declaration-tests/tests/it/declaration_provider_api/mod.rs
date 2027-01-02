// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What each declaration provider answers, read through the public API.
//!
//! A library class is a stub the test writes. Its archive only lists the
//! class, and the decoded-stub memo serves the stub, so a test can state
//! Kotlin metadata that no class-file writer here produces.

mod bytecode;
mod bytecode_members;
mod bytecode_supertypes;
mod error;
mod kotlin_api;
mod kotlin_builtins;
mod kotlin_builtins_members;
mod kotlin_constants;
mod kotlin_types;
mod member_index;
mod method_type_params;
mod schema;
mod source;
mod source_facade;
mod source_supertypes;
mod type_decl;

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use vlie_binary_declarations::kotlin_model::{
    JvmPropertySignature, KotlinConstructor, KotlinFunction, KotlinMemberInfo, KotlinMemberKind,
    KotlinModality, KotlinModifiers, KotlinProperty, KotlinType, KotlinTypeProjection,
    KotlinValueParameter, KotlinVariance, KotlinVisibility,
};
use vlie_binary_declarations::{
    ClassStub, KotlinClassInfo, MemberKind, MemberSignature, MemberStub, TypeRef as StubRef,
};
use vlie_declaration_index::{TypeDecl, workspace_type_index};
use vlie_declaration_types::SupertypeTypeArg;
use vlie_item_tree::item_tree::{Name, TypeRef, WildcardBound};
use vlie_library_index::ClassLocation;
use vlie_library_index::stub_memo::{Decoded, stub_memo};
use vlie_salsa::{
    ClasspathInput, Compilation, CompilationId, Db, DeclOrigin, FileCompilations, FileId, FqName,
    JarEntry, TestDb, TypeId,
};
use vlie_type_model::Nullability;

/// Writes an archive that lists `stubs` and hands them to the stub memo.
fn jar(dir: &Path, name: &str, stubs: Vec<ClassStub>) -> JarEntry {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = dir.join(name);
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).expect("create archive"));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let entry_of = |stub: &ClassStub| format!("{}.class", stub.fqn.replace('.', "/"));
    for stub in &stubs {
        zip.start_file(entry_of(stub), options).expect("list class");
    }
    // Two tests may list the same classes, and the memo is the process's.
    let unique = format!("unique/{}-{name}", NEXT.fetch_add(1, Ordering::Relaxed));
    zip.start_file(unique, options).expect("list marker");
    zip.write_all(name.as_bytes()).expect("write marker");
    zip.finish().expect("finish archive");
    let hash = *vlie_runtime::hash_archive(&path)
        .expect("hash archive")
        .as_bytes();
    for stub in stubs {
        let entry = entry_of(&stub);
        let decoded = Decoded {
            stub: Arc::new(stub),
            stored: true,
        };
        stub_memo().insert(hash, &entry, decoded);
    }
    JarEntry::new(path, hash)
}

/// A database whose classpath is `archives`, in order, with a Kotlin and a
/// Java file that belong to no compilation.
struct Library {
    db: TestDb,
    kotlin: FileId,
    java: FileId,
    jars: Vec<JarEntry>,
    _dir: tempfile::TempDir,
}

impl Library {
    fn new(archives: Vec<Vec<ClassStub>>) -> Self {
        let dir = tempfile::tempdir().expect("archive directory");
        let jars: Vec<_> = archives
            .into_iter()
            .enumerate()
            .map(|(index, stubs)| jar(dir.path(), &format!("{index}.jar"), stubs))
            .collect();
        let mut db = TestDb::new();
        let (_, kotlin) = db.add_kotlin("");
        let (_, java) = db.add_java("");
        db.seal_workspace();
        let classpath = ClasspathInput::new(db.db(), Arc::from(jars.as_slice()));
        db.db_mut().set_classpath(classpath);
        Self {
            db,
            kotlin,
            java,
            jars,
            _dir: dir,
        }
    }

    fn one(stubs: Vec<ClassStub>) -> Self {
        Self::new(vec![stubs])
    }

    fn db(&self) -> &dyn Db {
        self.db.db()
    }

    fn decl(&self, package: &str, path: &[&str]) -> Arc<TypeDecl> {
        vlie_declaration_index::type_decl(self.db(), class_id(self.db(), package, path))
    }

    /// Puts each file in a compilation of its own that reads the archives
    /// `indices` names.
    fn compile(&mut self, files: &[(FileId, &str, &[usize])]) {
        let compilations = files
            .iter()
            .map(|(_, module, indices)| {
                let archives: Vec<_> = indices.iter().map(|&i| self.jars[i].path.clone()).collect();
                let compilation = Compilation {
                    archives: Some(archives.into()),
                    ..Compilation::default()
                };
                (compilation_id(module), compilation)
            })
            .collect();
        let of_file = files
            .iter()
            .map(|(file, module, _)| (*file, compilation_id(module)))
            .collect::<BTreeMap<_, _>>();
        let input = FileCompilations::new(self.db.db(), of_file, compilations);
        self.db.db_mut().set_file_compilations(input);
    }
}

fn compilation_id(module: &str) -> CompilationId {
    CompilationId {
        module: module.into(),
        name: "main".into(),
    }
}

fn class_id<'db>(db: &'db dyn Db, package: &str, path: &[&str]) -> TypeId<'db> {
    TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments(package, path),
    )
}

/// The declaration a stub gives on its own, without an archive.
fn stub_decl(stub: ClassStub) -> Arc<TypeDecl> {
    let class_path = format!("{}.class", stub.fqn.replace('.', "/")).into();
    Arc::new(TypeDecl::bytecode(
        Arc::new(stub),
        DeclOrigin::Bytecode,
        ClassLocation {
            jar_index: 0,
            class_path,
        },
    ))
}

/// The identity of a top-level workspace class.
fn source_id<'db>(db: &'db dyn Db, package: &str, name: &str) -> TypeId<'db> {
    let index = workspace_type_index(db);
    index
        .types_in_package(package)
        .iter()
        .find(|(declared, _)| declared == name)
        .unwrap_or_else(|| panic!("no class {name} in `{package}`"))
        .1
}

/// The declaration of a top-level workspace class.
fn source_decl(db: &dyn Db, package: &str, name: &str) -> Arc<TypeDecl> {
    vlie_declaration_index::type_decl(db, source_id(db, package, name))
}

fn stub(fqn: &str) -> ClassStub {
    ClassStub::new(fqn.into())
}

/// A class that Kotlin compiled, as `edit` changes its metadata.
fn kotlin_stub(fqn: &str, edit: impl FnOnce(&mut KotlinClassInfo)) -> ClassStub {
    let mut info = KotlinClassInfo {
        container: 1,
        visibility: KotlinVisibility::Public,
        ..KotlinClassInfo::default()
    };
    edit(&mut info);
    ClassStub {
        kotlin_info: Some(info),
        ..stub(fqn)
    }
}

fn kt(name: &str) -> KotlinType {
    KotlinType::class(name)
}

fn kt_nullable(name: &str) -> KotlinType {
    KotlinType {
        nullable: true,
        ..kt(name)
    }
}

fn kt_of(name: &str, arguments: Vec<KotlinTypeProjection>) -> KotlinType {
    KotlinType {
        arguments,
        ..kt(name)
    }
}

fn projected(variance: KotlinVariance, ty: KotlinType) -> KotlinTypeProjection {
    KotlinTypeProjection::Type { variance, ty }
}

fn invariant(ty: KotlinType) -> KotlinTypeProjection {
    projected(KotlinVariance::Invariant, ty)
}

fn kotlin_parameter(name: &str, ty: KotlinType) -> KotlinValueParameter {
    KotlinValueParameter {
        name: name.into(),
        ty,
        vararg_element_type: None,
        declares_default: false,
        crossinline: false,
        noinline: false,
        annotations: Vec::new(),
    }
}

fn kotlin_function(name: &str) -> KotlinFunction {
    KotlinFunction {
        name: name.into(),
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        member_kind: KotlinMemberKind::Declaration,
        modifiers: KotlinModifiers(0),
        type_parameters: Vec::new(),
        receiver: None,
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        value_parameters: Vec::new(),
        return_type: kt("kotlin.Unit"),
        contract: None,
        jvm_signature: None,
        annotations: Vec::new(),
        hidden_api_since: None,
    }
}

fn kotlin_property(name: &str, return_type: KotlinType) -> KotlinProperty {
    KotlinProperty {
        name: name.into(),
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        member_kind: KotlinMemberKind::Declaration,
        modifiers: KotlinModifiers(0),
        type_parameters: Vec::new(),
        receiver: None,
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        return_type,
        getter: None,
        getter_contract: None,
        setter: None,
        setter_parameter: None,
        jvm: JvmPropertySignature::default(),
        annotations: Vec::new(),
        hidden_api_since: None,
    }
}

fn kotlin_constructor(value_parameters: Vec<KotlinValueParameter>) -> KotlinConstructor {
    KotlinConstructor {
        visibility: KotlinVisibility::Public,
        is_secondary: false,
        value_parameters,
        jvm_signature: None,
        annotations: Vec::new(),
        hidden_api_since: None,
    }
}

fn method(name: &str) -> MemberStub {
    MemberStub {
        name: name.into(),
        ..MemberStub::default()
    }
}

fn function_member(function: KotlinFunction) -> MemberStub {
    MemberStub {
        name: function.name.clone(),
        kotlin_info: Some(KotlinMemberInfo::Function(Box::new(function))),
        ..MemberStub::default()
    }
}

fn field(name: &str, ty: StubRef, is_static: bool) -> MemberStub {
    MemberStub {
        name: name.into(),
        kind: MemberKind::Field {
            is_static,
            is_volatile: false,
        },
        signature: MemberSignature {
            return_type: Some(ty),
            ..MemberSignature::default()
        },
        ..MemberStub::default()
    }
}

fn property_member(property: KotlinProperty, backing_field: Option<&str>) -> MemberStub {
    MemberStub {
        name: property.name.clone(),
        kind: property_kind(
            property.modifiers.contains(KotlinModifiers::CONST),
            backing_field,
        ),
        kotlin_info: Some(KotlinMemberInfo::Property(Box::new(property))),
        ..MemberStub::default()
    }
}

fn property_kind(is_const: bool, backing_field: Option<&str>) -> MemberKind {
    MemberKind::Property {
        is_static: false,
        is_var: false,
        is_const,
        is_lateinit: false,
        getter: None,
        setter: None,
        backing_field: backing_field.map(Into::into),
    }
}

/// The index of the member `name` in the order its declaration keeps.
fn member_index(decl: &TypeDecl, db: &dyn Db, name: &str) -> u32 {
    decl.members_by_name(db, &Name::new(name))
        .first()
        .unwrap_or_else(|| panic!("no member {name}"))
        .member_index
}

/// The mark of a type's nullness: `?` holds null, `!` doesn't, and nothing
/// is a platform type.
fn mark(nullable: Nullability) -> &'static str {
    match nullable {
        Nullability::Nullable => "?",
        Nullability::NotNull => "!",
        Nullability::Unknown => "",
    }
}

fn joined<T>(items: &[T], show: impl Fn(&T) -> String) -> String {
    items.iter().map(show).collect::<Vec<_>>().join(", ")
}

/// A written type as text: `java.util.List<? extends T>`, with [`mark`]s.
fn show(ty: &TypeRef) -> String {
    match ty {
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            qualifier_args,
            nullable,
        } => {
            let angle = |args: &[TypeRef]| {
                if args.is_empty() {
                    String::new()
                } else {
                    format!("<{}>", joined(args, show))
                }
            };
            let mut text = String::new();
            for (index, segment) in qualifier.iter().enumerate() {
                text.push_str(segment.as_str());
                text.push_str(
                    &qualifier_args
                        .get(index)
                        .map_or(String::new(), |a| angle(a)),
                );
                text.push('.');
            }
            format!("{text}{name}{}{}", angle(type_args), mark(*nullable))
        }
        TypeRef::Array { element, nullable } => format!("{}[]{}", show(element), mark(*nullable)),
        TypeRef::Primitive(primitive) => format!("{primitive:?}").to_lowercase(),
        TypeRef::Function {
            context,
            receiver,
            params,
            ret,
            suspend,
            nullable,
        } => format!(
            "{}{}{}({}) -> {}{}",
            if *suspend { "suspend " } else { "" },
            if context.is_empty() {
                String::new()
            } else {
                format!("context({}) ", joined(context, show))
            },
            receiver
                .as_ref()
                .map_or(String::new(), |r| format!("{}.", show(r))),
            joined(params, show),
            show(ret),
            mark(*nullable)
        ),
        TypeRef::Wildcard { bound: None } => "?".to_owned(),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, bound)),
        } => format!("? extends {}", show(bound)),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Super, bound)),
        } => format!("? super {}", show(bound)),
        TypeRef::DefinitelyNonNull(inner) => format!("{} & Any", show(inner)),
        TypeRef::Annotated { inner, .. } => format!("@{}", show(inner)),
        TypeRef::Intersection(parts) => parts.iter().map(show).collect::<Vec<_>>().join(" & "),
        TypeRef::TypeVariable { name, nullable } => format!("'{name}{}", mark(*nullable)),
        TypeRef::Error => "<error>".to_owned(),
    }
}

fn shown(types: &[TypeRef]) -> Vec<String> {
    types.iter().map(show).collect()
}

/// A supertype argument as text. `#0` is the class's own first parameter,
/// `p.Out#0` an enclosing class's, and `p.Out<..>~p.Out.In` an inner class
/// with the enclosing type it is written with.
fn show_arg(db: &dyn Db, arg: &SupertypeTypeArg<'_>) -> String {
    let fqn = |id: &TypeId<'_>| {
        let fqn = id.fqn(db);
        let path = fqn.class_path.join(".");
        if fqn.package.is_empty() {
            path
        } else {
            format!("{}.{path}", fqn.package)
        }
    };
    match arg {
        SupertypeTypeArg::OwnTypeParam(index) => format!("#{index}"),
        SupertypeTypeArg::EnclosingTypeParam { owner, index } => format!("{}#{index}", fqn(owner)),
        SupertypeTypeArg::Concrete(id, arguments, enclosing) => {
            let enclosing = enclosing
                .as_ref()
                .map_or(String::new(), |outer| format!("{}~", show_arg(db, outer)));
            let arguments = if arguments.is_empty() {
                String::new()
            } else {
                format!("<{}>", show_args(db, arguments))
            };
            format!("{enclosing}{}{arguments}", fqn(id))
        }
        SupertypeTypeArg::Array(element) => format!("{}[]", show_arg(db, element)),
        SupertypeTypeArg::Primitive(primitive) => format!("{primitive:?}").to_lowercase(),
        SupertypeTypeArg::Extends(bound) => format!("? extends {}", show_arg(db, bound)),
        SupertypeTypeArg::Super(bound) => format!("? super {}", show_arg(db, bound)),
        SupertypeTypeArg::Wildcard => "?".to_owned(),
        SupertypeTypeArg::Unresolved => "<unresolved>".to_owned(),
        SupertypeTypeArg::Function {
            receiver,
            params,
            ret,
            suspend,
        } => format!(
            "{}{}({}) -> {}",
            if *suspend { "suspend " } else { "" },
            receiver
                .as_ref()
                .map_or(String::new(), |r| format!("{}.", show_arg(db, r))),
            show_args(db, params),
            show_arg(db, ret)
        ),
        SupertypeTypeArg::Stated { nullable, ty } => {
            format!("{}{}", show_arg(db, ty), if *nullable { "?" } else { "!" })
        }
    }
}

fn show_args(db: &dyn Db, args: &[SupertypeTypeArg<'_>]) -> String {
    joined(args, |arg| show_arg(db, arg))
}

/// The dotted name of each class of `ids`.
fn named<'db>(db: &'db dyn Db, ids: impl IntoIterator<Item = TypeId<'db>>) -> Vec<String> {
    ids.into_iter()
        .map(|id| show_arg(db, &SupertypeTypeArg::Concrete(id, Arc::from([]), None)))
        .collect()
}
