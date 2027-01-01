// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One declaration as the extension API's owned data, for a script's host
//! (SPC-0332).
//!
//! A workspace declaration is its item in the file's tree, converted as a
//! plugin's class is. A library declaration has no tree, so its class file
//! gives the same fields: the types come from its signatures or its Kotlin
//! metadata, a parameter without a recorded name is `p0`, and annotations
//! are currently limited to `Deprecated`.

use smol_str::format_smolstr;
use vlie_binary_declarations::kotlin_model::{
    KotlinFunction, KotlinMemberInfo, KotlinValueParameter,
};
use vlie_extension_abi as api;
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};

use crate::api_model::{
    FileContext, access, api_type, class_decl, item_declaration, member_declaration, modality,
    modifier_names,
};
use vlie_declaration_index::decl_provider::TypeDecl;
use vlie_declaration_index::decl_queries::{ClassViewKey, type_decl_in};
use vlie_declaration_types::{DeclKind, MemberDecl, MemberDeclKind};
use vlie_declaration_types::{
    TypeParamDecl, kotlin_metadata_type_ref, stub_type_ref_to_def_type_ref,
};
use vlie_item_tree::TypeRef;

/// The type `tid` declares, as `view` reads its library copy, or `None` for
/// a file facade, a local or anonymous class and a type nothing declares.
pub fn class_declaration(
    db: &dyn Db,
    view: ClassViewKey<'_>,
    tid: TypeId<'_>,
) -> Option<api::ClassDecl> {
    let fqn = tid.fqn(db);
    let (name, enclosing) = fqn.class_path.split_last()?;
    if let Some(source) = source_file(db, tid) {
        let tree = crate::extensions::source_declarations(db, source);
        let class = vlie_declaration_index::class_item_for_fqn(tree, &fqn)?;
        let context = source_context(db, source, tree);
        return Some(class_decl(class, name, enclosing, &context));
    }
    let decl = type_decl_in(db, view, tid);
    if matches!(decl.kind(db), DeclKind::Error) || decl.is_kotlin_file_facade(db) {
        return None;
    }
    Some(library_class(db, view, tid, &decl))
}

/// The member at `index` of `owner` in `view`, or `None` for a member of a
/// class without a declaration of its own.
pub fn declared_member_declaration(
    db: &dyn Db,
    view: ClassViewKey<'_>,
    owner: TypeId<'_>,
    index: u32,
) -> Option<api::Declaration> {
    if let Some(source) = source_file(db, owner) {
        let tree = crate::extensions::source_declarations(db, source);
        let context = source_context(db, source, tree);
        return match vlie_declaration_index::class_item_for_fqn(tree, &owner.fqn(db)) {
            Some(class) => member_declaration(class, index, &context),
            None if vlie_declaration_index::source_facade(db, source) == Some(owner) => {
                item_declaration(index, &context)
            }
            None => None,
        };
    }
    let decl = type_decl_in(db, view, owner);
    let member = decl.member(db, index)?;
    Some(library_member(db, owner, &decl, &member))
}

/// The owned declaration model of a type alias in the selected class view.
pub fn alias_declaration<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    loc: vlie_declaration_index::TypeAliasLoc<'db>,
) -> Option<api::TypeAliasDecl> {
    if let Some((file, alias)) = crate::source_alias_item(db, loc) {
        let source = db.lookup_file(file)?;
        let tree = vlie_item_tree::queries::item_tree(db, source);
        return Some(crate::api_model::type_alias_decl(
            alias,
            &source_context(db, source, tree),
        ));
    }
    let vlie_declaration_index::TypeAliasLoc::Library { facade, index } = loc else {
        return None;
    };
    let decl = type_decl_in(db, view, facade);
    let alias = decl.kotlin_type_aliases().get(index as usize)?;
    let access = crate::api_model::access(crate::type_aliases::kotlin_visibility(alias.visibility));
    Some(api::TypeAliasDecl {
        package: decl
            .kotlin_class_info()
            .and_then(|info| info.package_name.clone())
            .unwrap_or_else(|| facade.fqn(db).package),
        name: alias.name.clone(),
        access,
        modifiers: Vec::new(),
        annotations: alias
            .annotations
            .iter()
            .filter(|annotation| annotation.class == "kotlin.Deprecated")
            .map(|_| api::AnnotationDecl {
                name: "Deprecated".into(),
                qualified_name: Some("kotlin.Deprecated".into()),
                values: Vec::new(),
            })
            .collect(),
        type_params: alias
            .type_parameters
            .iter()
            .map(|p| api::TypeParamDecl {
                name: p.name.clone(),
                bounds: p
                    .upper_bounds
                    .iter()
                    .map(|ty| api_type(&kotlin_metadata_type_ref(ty)))
                    .collect(),
            })
            .collect(),
        aliased: alias
            .underlying_type
            .as_ref()
            .or(alias.expanded_type.as_ref())
            .map_or(api::Type::Other, |ty| {
                api_type(&kotlin_metadata_type_ref(ty))
            }),
    })
}

fn source_file(db: &dyn Db, tid: TypeId<'_>) -> Option<SourceFile> {
    match tid.origin(db) {
        DeclOrigin::Source(file) => db.lookup_file(file),
        _ => None,
    }
}

fn source_context<'a>(
    db: &'a dyn Db,
    source: SourceFile,
    tree: &'a vlie_item_tree::ItemTree,
) -> FileContext<'a> {
    let view = ClassViewKey::of_file(db, source.file_id(db));
    FileContext::of_tree(db, view, source.language(db), tree)
}

/// The one annotation a class file keeps, named as the language of the class
/// names it.
fn deprecated(
    db: &dyn Db,
    decl: &TypeDecl,
    deprecation: vlie_binary_declarations::Deprecation,
) -> Vec<api::AnnotationDecl> {
    let package = if decl.is_kotlin_class(db) {
        "kotlin"
    } else {
        "java.lang"
    };
    if matches!(deprecation, vlie_binary_declarations::Deprecation::None) {
        return Vec::new();
    }
    vec![api::AnnotationDecl {
        name: "Deprecated".into(),
        qualified_name: Some(format_smolstr!("{package}.Deprecated")),
        values: Vec::new(),
    }]
}

fn type_params(params: &[TypeParamDecl]) -> Vec<api::TypeParamDecl> {
    params
        .iter()
        .map(|p| api::TypeParamDecl {
            name: p.name.as_str().into(),
            bounds: p.bounds.iter().map(api_type).collect(),
        })
        .collect()
}

fn is_root_superclass(ty: &TypeRef) -> bool {
    matches!(
        ty,
        TypeRef::Named { qualifier, name, .. }
            if (name.as_str() == "Object"
                && qualifier.iter().map(vlie_item_tree::Name::as_str).eq(["java", "lang"]))
                || (name.as_str() == "Any"
                    && qualifier.iter().map(vlie_item_tree::Name::as_str).eq(["kotlin"]))
    )
}

/// The superclass and the interfaces a library class or Kotlin builtin writes,
/// without the roots every class has.
fn supertypes(decl: &TypeDecl, is_interface: bool) -> (Option<TypeRef>, Vec<TypeRef>) {
    if let Some(stub) = decl.class_stub() {
        let superclass = stub
            .superclass
            .as_ref()
            .filter(|ty| {
                !is_interface
                    && !matches!(ty, vlie_binary_declarations::TypeRef::Single(name) if name == "java.lang.Object")
            })
            .map(stub_type_ref_to_def_type_ref);
        let interfaces = stub
            .interfaces
            .iter()
            .map(stub_type_ref_to_def_type_ref)
            .collect();
        return (superclass, interfaces);
    }
    let superclass = (!is_interface)
        .then(|| decl.superclass())
        .flatten()
        .filter(|ty| !is_root_superclass(ty));
    let interfaces = decl.interfaces().into_vec();
    (superclass, interfaces)
}

fn class_kind(kind: DeclKind) -> api::ClassKind {
    match kind {
        DeclKind::Interface => api::ClassKind::Interface,
        DeclKind::FunInterface => api::ClassKind::FunInterface,
        DeclKind::Enum => api::ClassKind::Enum,
        DeclKind::Record => api::ClassKind::Record,
        DeclKind::AnnotationDecl => api::ClassKind::Annotation,
        DeclKind::Object => api::ClassKind::Object,
        DeclKind::CompanionObject => api::ClassKind::CompanionObject,
        DeclKind::ValueClass => api::ClassKind::ValueClass,
        DeclKind::Class | DeclKind::Error => api::ClassKind::Class,
    }
}

fn library_class(
    db: &dyn Db,
    view: ClassViewKey<'_>,
    tid: TypeId<'_>,
    decl: &TypeDecl,
) -> api::ClassDecl {
    let fqn = tid.fqn(db);
    let kind = class_kind(decl.kind(db));
    let is_interface = matches!(
        kind,
        api::ClassKind::Interface | api::ClassKind::FunInterface | api::ClassKind::Annotation
    );
    let modifiers = decl.modifiers(db);
    let (superclass, interfaces) = supertypes(decl, is_interface);
    let (name, enclosing) = match fqn.class_path.split_last() {
        Some((name, enclosing)) => (name.clone(), enclosing.to_vec()),
        None => Default::default(),
    };
    let mut out = api::ClassDecl {
        name,
        kind,
        modality: modality(modifiers, api::Modality::Open),
        properties: Vec::new(),
        access: access(decl.visibility(db)),
        modifiers: modifier_names(modifiers),
        annotations: deprecated(db, decl, decl.deprecation(db)),
        type_params: type_params(&decl.type_params(db)),
        fields: Vec::new(),
        record_components: Vec::new(),
        constructors: Vec::new(),
        methods: Vec::new(),
        nested: nested_classes(db, view, tid),
        enclosing,
        package: fqn.package,
        imports: Vec::new(),
        superclass: superclass.as_ref().map(api_type),
        interfaces: interfaces.iter().map(api_type).collect(),
        config: Vec::new(),
    };
    let alias_base = out.nested.len() as u32;
    out.nested.extend(
        decl.kotlin_type_aliases()
            .iter()
            .enumerate()
            .map(|(offset, alias)| api::NestedDecl {
                slot: alias_base + offset as u32,
                name: alias.name.clone(),
                kind: api::ClassKind::TypeAlias,
            }),
    );
    if let Some(stub) = decl.class_stub() {
        out.record_components = stub
            .record_components
            .iter()
            .map(|(name, ty)| api::ParamDecl {
                name: name.clone(),
                ty: api_type(&stub_type_ref_to_def_type_ref(ty)),
                annotations: Vec::new(),
            })
            .collect();
    }
    for member in decl.members(db).iter() {
        match library_member(db, tid, decl, member) {
            api::Declaration::Field(f) => out.fields.push(*f),
            api::Declaration::Property(p) => out.properties.push(*p),
            api::Declaration::Method(m) => out.methods.push(*m),
            api::Declaration::Constructor(c) => out.constructors.push(*c),
            api::Declaration::Class(_)
            | api::Declaration::Function(_)
            | api::Declaration::EnumConstant(_)
            | api::Declaration::TypeAlias(_) => {}
        }
    }
    out
}

/// The member classes of the library class `tid` visible in `view`, in
/// sorted name order, without anonymous and local classes, whose names start
/// with a digit.
fn nested_classes(db: &dyn Db, view: ClassViewKey<'_>, tid: TypeId<'_>) -> Vec<api::NestedDecl> {
    vlie_declaration_index::declared_nested_type_names_in(db, view, tid)
        .into_iter()
        .filter(|name| !name.starts_with(|c: char| c.is_ascii_digit()))
        .filter_map(|name| {
            let nested = vlie_declaration_index::declared_nested_type_id_in(db, view, tid, &name)?;
            Some((name, class_kind(type_decl_in(db, view, nested).kind(db))))
        })
        .enumerate()
        .map(|(slot, (name, kind))| api::NestedDecl {
            slot: slot as u32,
            name,
            kind,
        })
        .collect()
}

fn kotlin_params(params: &[KotlinValueParameter]) -> Vec<api::ParamDecl> {
    params
        .iter()
        .map(|p| api::ParamDecl {
            name: p.name.clone(),
            ty: api_type(&kotlin_metadata_type_ref(&p.ty)),
            annotations: Vec::new(),
        })
        .collect()
}

fn library_params(db: &dyn Db, decl: &TypeDecl, index: u32) -> Vec<api::ParamDecl> {
    let names = decl.member_param_names(index);
    decl.member_param_type_refs(db, index)
        .iter()
        .enumerate()
        .map(|(at, ty)| api::ParamDecl {
            name: match names.get(at) {
                Some(Some(name)) => name.clone(),
                _ => format_smolstr!("p{at}"),
            },
            ty: api_type(ty),
            annotations: Vec::new(),
        })
        .collect()
}

fn library_member(
    db: &dyn Db,
    owner: TypeId<'_>,
    decl: &TypeDecl,
    member: &MemberDecl,
) -> api::Declaration {
    let index = member.member_index;
    let info = decl.kotlin_member(index);
    let annotations = deprecated(db, decl, decl.member_deprecation(db, index));
    let ty = || decl.member_type_ref(db, index).as_ref().map(api_type);
    let throws = || {
        decl.member_throws(db, index)
            .unwrap_or_default()
            .iter()
            .map(api_type)
            .collect()
    };
    let own_type_params = || {
        decl.member_generic_signature(db, index)
            .map(|params| type_params(&params))
            .unwrap_or_default()
    };
    match &member.kind {
        MemberDeclKind::Field { .. } => api::Declaration::Field(Box::new(api::FieldDecl {
            slot: index,
            name: member.name.as_str().into(),
            ty: ty().unwrap_or(api::Type::Other),
            access: access(member.visibility),
            modifiers: modifier_names(member.modifiers),
            annotations,
            has_initializer: decl.member_constant(db, index).is_some(),
        })),
        MemberDeclKind::EnumConstant => {
            api::Declaration::EnumConstant(Box::new(api::EnumConstantDecl {
                slot: index,
                name: member.name.as_str().into(),
                annotations,
            }))
        }
        MemberDeclKind::Property { is_var, .. } => {
            let property = info.and_then(KotlinMemberInfo::property);
            let kotlin = |ty| api_type(&kotlin_metadata_type_ref(ty));
            api::Declaration::Property(Box::new(api::PropertyDecl {
                slot: index,
                name: member.name.as_str().into(),
                ty: property.map(|p| kotlin(&p.return_type)).or_else(ty),
                receiver: property.and_then(|p| p.receiver.as_ref()).map(kotlin),
                access: access(member.visibility),
                modality: modality(member.modifiers, api::Modality::Final),
                modifiers: modifier_names(member.modifiers),
                annotations,
                is_var: *is_var,
                has_initializer: false,
            }))
        }
        MemberDeclKind::Constructor { .. } => {
            let constructor = info.and_then(KotlinMemberInfo::constructor);
            api::Declaration::Constructor(Box::new(api::ConstructorDecl {
                slot: index,
                params: constructor.map_or_else(
                    || library_params(db, decl, index),
                    |c| kotlin_params(&c.value_parameters),
                ),
                access: access(member.visibility),
                annotations,
                type_params: own_type_params(),
                throws: throws(),
            }))
        }
        MemberDeclKind::Method { .. } => {
            let function: Option<&KotlinFunction> = info.and_then(KotlinMemberInfo::function);
            let default_modality = if member.visibility == vlie_item_tree::Visibility::Private {
                api::Modality::Final
            } else {
                api::Modality::Open
            };
            let method = api::MethodDecl {
                modality: modality(member.modifiers, default_modality),
                receiver: function
                    .and_then(|f| f.receiver.as_ref())
                    .map(|ty| api_type(&kotlin_metadata_type_ref(ty))),
                slot: index,
                name: member.name.as_str().into(),
                params: function.map_or_else(
                    || library_params(db, decl, index),
                    |f| kotlin_params(&f.value_parameters),
                ),
                returns: function
                    .map(|f| api_type(&kotlin_metadata_type_ref(&f.return_type)))
                    .or_else(ty)
                    .or_else(|| Some(api::Type::Primitive("void".into()))),
                access: access(member.visibility),
                modifiers: modifier_names(member.modifiers),
                annotations,
                type_params: own_type_params(),
                throws: throws(),
            };
            if !decl.is_kotlin_file_facade(db) {
                return api::Declaration::Method(Box::new(method));
            }
            api::Declaration::Function(Box::new(api::FunctionDecl {
                package: decl
                    .kotlin_class_info()
                    .and_then(|info| info.package_name.clone())
                    .unwrap_or_else(|| owner.fqn(db).package),
                name: method.name,
                params: method.params,
                returns: method.returns,
                receiver: method.receiver,
                access: method.access,
                modifiers: method.modifiers,
                annotations: method.annotations,
                type_params: method.type_params,
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use vlie_salsa::{ClasspathInput, FqName, JarEntry, TestDb};

    use super::*;

    #[test]
    fn missing_non_facade_source_type_returns_none_for_member_declaration() {
        let mut db = TestDb::new();
        let (file, file_id) = db.add_kotlin("package p\nfun topLevel(): Int = 1\nclass Present");
        db.seal_workspace();
        let view = ClassViewKey::of_file(db.db(), file_id);
        let stale = TypeId::new(
            db.db(),
            DeclOrigin::Source(file_id),
            FqName::from_segments("p", &["Deleted"]),
        );
        assert_eq!(declared_member_declaration(db.db(), view, stale, 0), None);

        let facade = vlie_declaration_index::source_facade(db.db(), file).expect("source facade");
        assert!(matches!(
            declared_member_declaration(db.db(), view, facade, 0),
            Some(api::Declaration::Function(f)) if f.name == "topLevel"
        ));
    }

    #[test]
    fn kotlin_builtin_class_declaration_exposes_supertypes() {
        let db = TestDb::new();
        let int_tid = vlie_declaration_index::kotlin_builtin_type_id(db.db(), "Int").unwrap();
        let decl = class_declaration(db.db(), ClassViewKey::POOL, int_tid).unwrap();
        assert!(matches!(
            &decl.superclass,
            Some(api::Type::Class { name, .. }) if name == "kotlin.Number"
        ));
        assert!(
            decl.interfaces.iter().any(
                |ty| matches!(ty, api::Type::Class { name, .. } if name == "kotlin.Comparable")
            )
        );

        let list_tid = vlie_declaration_index::kotlin_builtin_type_id(db.db(), "List").unwrap();
        let list_decl = class_declaration(db.db(), ClassViewKey::POOL, list_tid).unwrap();
        assert!(list_decl.superclass.is_none());
        assert!(list_decl.interfaces.iter().any(|ty| matches!(
            ty,
            api::Type::Class { name, .. } if name == "kotlin.collections.Collection"
        )));
    }

    #[test]
    fn library_nested_classes_follow_view_and_exclude_anonymous() {
        use std::collections::BTreeMap;
        use std::io::Write;

        let fixture_jar = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
            "../../../tests/crates/vlie-binary-library-tests/tests/fixtures/java-fixtures.jar",
        );
        let mut reader = vlie_binary_archives::JarReader::from_path(&fixture_jar).unwrap();
        let box_bytes = reader.read_class_bytes("com/example/Box.class").unwrap();
        let lid_bytes = reader
            .read_class_bytes("com/example/Box$Lid.class")
            .unwrap();
        let seal_bytes = reader
            .read_class_bytes("com/example/Box$Seal.class")
            .unwrap();

        let dir = tempfile::tempdir().unwrap();
        let make_jar = |file_name: &str, entries: &[(&str, &[u8])]| {
            let path = dir.path().join(file_name);
            let file = std::fs::File::create(&path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default();
            for (entry, bytes) in entries {
                writer.start_file(*entry, opts).unwrap();
                writer.write_all(bytes).unwrap();
            }
            writer.finish().unwrap();
            let hash = *vlie_runtime::hash_archive(&path).unwrap().as_bytes();
            JarEntry::new(path, hash)
        };
        let jar0 = make_jar(
            "a.jar",
            &[
                ("com/example/Box.class", &box_bytes),
                ("com/example/Box$Lid.class", &lid_bytes),
                ("com/example/Box$1.class", &lid_bytes),
            ],
        );
        let jar0_path = jar0.path.clone();
        let jar1 = make_jar("b.jar", &[("com/example/Box$Extra.class", &seal_bytes)]);

        let mut db = TestDb::new();
        let (_, file_id) = db.add_java("package com.example; class Reader {}");
        let classpath = ClasspathInput::new(db.db(), Arc::from([jar0, jar1]));
        db.db_mut().set_classpath(classpath);
        db.seal_workspace();

        let comp_id = vlie_salsa::CompilationId {
            module: "m".into(),
            name: "main".into(),
        };
        let comp = vlie_salsa::Compilation {
            archives: Some(Arc::from([jar0_path])),
            ..Default::default()
        };
        let table = vlie_salsa::FileCompilations::new(
            db.db(),
            BTreeMap::from([(file_id, comp_id.clone())]),
            BTreeMap::from([(comp_id, comp)]),
        );
        db.db_mut().set_file_compilations(table);

        let outer = TypeId::new(
            db.db(),
            DeclOrigin::Bytecode,
            FqName::from_segments("com.example", &["Box"]),
        );
        let scoped_view = ClassViewKey::of_file(db.db(), file_id);
        let scoped_decl = class_declaration(db.db(), scoped_view, outer).unwrap();
        let scoped_names: Vec<&str> = scoped_decl.nested.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(scoped_names, ["Lid", "Seal"]);

        let pool_decl = class_declaration(db.db(), ClassViewKey::POOL, outer).unwrap();
        let pool_names: Vec<&str> = pool_decl.nested.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(pool_names, ["Extra", "Lid", "Seal"]);
        let slots: Vec<u32> = pool_decl.nested.iter().map(|n| n.slot).collect();
        assert_eq!(slots, [0, 1, 2]);
    }
}
