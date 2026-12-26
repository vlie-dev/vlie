// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One declaration as the extension API's owned data, for a script's host
//! (SPC-0332).
//!
//! A workspace declaration is its item in the file's tree, converted as a
//! plugin's class is. A library declaration has no tree, so its class file
//! gives the same fields: the types come from its signatures or its Kotlin
//! metadata, a parameter without a recorded name is `p0`, and the only
//! annotation is `Deprecated`, because the class reader keeps no other.

use smol_str::{SmolStr, format_smolstr};
use vlie_ext_abi as api;
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};
use vlie_stubs::kotlin_model::{KotlinFunction, KotlinMemberInfo, KotlinValueParameter};

use crate::api_model::{
    FileContext, access, api_type, class_decl, item_declaration, member_declaration, modality,
    modifier_names,
};
use crate::decl_provider::{DeclKind, MemberDecl, MemberDeclKind, TypeDecl};
use crate::decl_queries::{ClassViewKey, class_copies, type_decl_in};
use crate::{TypeParamDecl, TypeRef, kotlin_metadata_type_ref, stub_type_ref_to_def_type_ref};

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
        let class = crate::class_item_for_fqn(tree, &fqn)?;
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
        return match crate::class_item_for_fqn(tree, &owner.fqn(db)) {
            Some(class) => member_declaration(class, index, &context),
            None => item_declaration(index, &context),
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
    loc: crate::TypeAliasLoc<'db>,
) -> Option<api::TypeAliasDecl> {
    if let Some((file, alias)) = crate::source_alias_item(db, loc) {
        let source = db.lookup_file(file)?;
        let tree = crate::queries::item_tree(db, source);
        return Some(crate::api_model::type_alias_decl(
            alias,
            &source_context(db, source, tree),
        ));
    }
    let crate::TypeAliasLoc::Library { facade, index } = loc else {
        return None;
    };
    let decl = type_decl_in(db, view, facade);
    let alias = decl.kotlin_type_aliases().get(index as usize)?;
    use vlie_stubs::kotlin_model::KotlinVisibility as V;
    let access = match alias.visibility {
        V::Public => api::Access::Public,
        V::Protected => api::Access::Protected,
        V::Internal => api::Access::Internal,
        V::Private | V::PrivateToThis | V::Local => api::Access::Private,
    };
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
    tree: &'a crate::ItemTree,
) -> FileContext<'a> {
    let view = ClassViewKey::of_file(db, source.file_id(db));
    FileContext::of_tree(db, view, source.language(db), tree)
}

/// The one annotation a class file keeps, named as the language of the class
/// names it.
fn deprecated(
    db: &dyn Db,
    decl: &TypeDecl,
    deprecation: vlie_stubs::Deprecation,
) -> Vec<api::AnnotationDecl> {
    let package = if decl.is_kotlin_class(db) {
        "kotlin"
    } else {
        "java.lang"
    };
    if matches!(deprecation, vlie_stubs::Deprecation::None) {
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

/// The superclass and the interfaces a library class writes, without the
/// roots every class has.
fn supertypes(decl: &TypeDecl, is_interface: bool) -> (Option<TypeRef>, Vec<TypeRef>) {
    let Some(stub) = decl.class_stub() else {
        return (None, Vec::new());
    };
    let superclass = stub
        .superclass
        .as_ref()
        .filter(|ty| {
            !is_interface
                && !matches!(ty, vlie_stubs::TypeRef::Single(name) if name == "java.lang.Object")
        })
        .map(stub_type_ref_to_def_type_ref);
    let interfaces = stub
        .interfaces
        .iter()
        .map(stub_type_ref_to_def_type_ref)
        .collect();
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
        DeclKind::TypeAlias => api::ClassKind::TypeAlias,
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
    out.nested.extend(
        decl.kotlin_type_aliases()
            .iter()
            .enumerate()
            .map(|(slot, alias)| api::NestedDecl {
                slot: slot as u32,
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

/// The member classes of the library class `tid`, in binary-name order,
/// without the anonymous and local classes, whose names start with a digit.
fn nested_classes(db: &dyn Db, view: ClassViewKey<'_>, tid: TypeId<'_>) -> Vec<api::NestedDecl> {
    let (Some(copy), Some(classpath)) = (class_copies(db, tid).first().cloned(), db.classpath())
    else {
        return Vec::new();
    };
    let Some(entry) = classpath.jars(db).get(copy.jar_index as usize) else {
        return Vec::new();
    };
    let fqn = tid.fqn(db);
    let classes = fqn.class_path.join("$");
    let prefix = if fqn.package.is_empty() {
        format!("{classes}$")
    } else {
        format!("{}.{classes}$", fqn.package)
    };
    let index = vlie_stubs::jar_class_index(db, entry.jar_id(db));
    let mut names: Vec<SmolStr> = index
        .iter()
        .filter_map(|(name, _)| name.strip_prefix(prefix.as_str()))
        .filter(|simple| !simple.contains('$') && !simple.starts_with(|c: char| c.is_ascii_digit()))
        .map(SmolStr::new)
        .collect();
    names.sort_unstable();
    names
        .into_iter()
        .zip(0..)
        .filter_map(|(name, slot)| {
            let nested = crate::declared_nested_type_id_in(db, view, tid, &name)?;
            Some(api::NestedDecl {
                slot,
                kind: class_kind(type_decl_in(db, view, nested).kind(db)),
                name,
            })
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
            .map(|(params, _)| type_params(&params))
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
        MemberDeclKind::EnumConstant { .. } => {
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
            let method = api::MethodDecl {
                modality: modality(member.modifiers, api::Modality::Open),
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
                package: owner.fqn(db).package,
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
