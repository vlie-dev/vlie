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

use smol_str::{SmolStr, format_smolstr};
use vlie_binary_declarations::KotlinClassInfo;
use vlie_binary_declarations::kotlin_model::{
    KotlinFunction, KotlinMemberInfo, KotlinModality, KotlinTypeParameter, KotlinValueParameter,
};
use vlie_extension_abi as api;
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};

use crate::api_model::{
    FileContext, access, api_type, class_decl, item_declaration, member_declaration, modality,
    modifier_names,
};
use vlie_declaration_index::decl_provider::TypeDecl;
use vlie_declaration_index::decl_queries::{ClassViewKey, enclosing_class_type_id, type_decl_in};
use vlie_declaration_index::declaration_resolver::{TypeScope, class_named};
use vlie_declaration_types::{
    DeclKind, MemberDecl, MemberDeclKind, TypeParamDecl, kotlin_metadata_type_ref,
    stub_type_ref_to_def_type_ref,
};
use vlie_item_tree::item_tree::{ClassItem, ClassKind, TypeRef};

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
        let mut declaration = class_decl(class, name, enclosing, &context);
        if source.language(db).is_kotlin() {
            separate_kotlin_superclass(db, tid, source, class, &mut declaration);
        }
        return Some(declaration);
    }
    let decl = type_decl_in(db, view, tid);
    if matches!(decl.kind(db), DeclKind::Error) || decl.is_kotlin_file_facade(db) {
        return None;
    }
    Some(library_class(
        db,
        view,
        tid,
        &decl,
        name.clone(),
        enclosing.to_vec(),
    ))
}

/// Put the superclass of the Kotlin class `tid` in its place. Its item has
/// the supertypes in the order they are written, the first as the
/// superclass, and only what each one names tells an interface from a class.
/// A name that means nothing stands for a class where the declaration can
/// extend one.
fn separate_kotlin_superclass(
    db: &dyn Db,
    tid: TypeId<'_>,
    source: SourceFile,
    class: &ClassItem,
    declaration: &mut api::ClassDecl,
) {
    let enclosing: Vec<_> = std::iter::successors(enclosing_class_type_id(db, tid), |&class| {
        enclosing_class_type_id(db, class)
    })
    .collect();
    let own_names: Vec<&str> = class.type_params.iter().map(|p| p.name.as_str()).collect();
    let scope = TypeScope::for_header(db, source.file_id(db), tid, &enclosing, &own_names);
    let is_class = |ty: &TypeRef| {
        class_named(db, scope, ty).is_none_or(|named| {
            let view = ClassViewKey::of_file(db, source.file_id(db));
            let kind = type_decl_in(db, view, named).kind(db);
            !kind.is_interface_like() && kind != DeclKind::AnnotationDecl
        })
    };
    let may_extend = !matches!(class.kind, ClassKind::Interface | ClassKind::Enum);
    let superclass = class
        .superclass
        .iter()
        .chain(&class.interfaces)
        .position(|ty| may_extend && is_class(ty));
    let mut written = declaration
        .superclass
        .take()
        .into_iter()
        .collect::<Vec<_>>();
    written.append(&mut declaration.interfaces);
    declaration.superclass = superclass.map(|index| written.remove(index));
    declaration.interfaces = written;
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
        type_params: kotlin_type_params(&alias.type_parameters),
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

/// The type parameters a class file's signature declares. It gives a
/// parameter without a bound the bound `Object` (JLS 4.4), which the
/// declaration leaves out.
fn type_params(params: &[TypeParamDecl]) -> Vec<api::TypeParamDecl> {
    params
        .iter()
        .map(|p| api::TypeParamDecl {
            name: p.name.as_str().into(),
            bounds: match &p.bounds[..] {
                [
                    TypeRef::Named {
                        qualifier, name, ..
                    },
                ] if name.as_str() == "Object" && dotted_eq(qualifier, "java.lang") => Vec::new(),
                bounds => bounds.iter().map(api_type).collect(),
            },
        })
        .collect()
}

/// The type parameters Kotlin metadata declares, with Kotlin's bounds.
fn kotlin_type_params(params: &[KotlinTypeParameter]) -> Vec<api::TypeParamDecl> {
    params
        .iter()
        .map(|p| api::TypeParamDecl {
            name: p.name.clone(),
            bounds: p
                .upper_bounds
                .iter()
                .map(|ty| api_type(&kotlin_metadata_type_ref(ty)))
                .collect(),
        })
        .collect()
}

/// Whether `ty` is a superclass its class has by its kind alone. No
/// declaration may write one of these (JLS 8.1.4) but `Object` and `Any`,
/// whose class extends the same with or without it.
fn is_implied_superclass(ty: &TypeRef) -> bool {
    let TypeRef::Named {
        qualifier, name, ..
    } = ty
    else {
        return false;
    };
    match name.as_str() {
        "Object" | "Record" => dotted_eq(qualifier, "java.lang"),
        "Any" => dotted_eq(qualifier, "kotlin"),
        "Enum" => dotted_eq(qualifier, "java.lang") || dotted_eq(qualifier, "kotlin"),
        _ => false,
    }
}

/// The superclass and the interfaces the declaration of a library class or
/// Kotlin builtin writes, `metadata` being a Kotlin class's own facts.
fn supertypes(
    decl: &TypeDecl,
    kind: api::ClassKind,
    metadata: Option<&KotlinClassInfo>,
) -> (Option<api::Type>, Vec<api::Type>) {
    let superclass = decl.superclass().filter(|ty| !is_implied_superclass(ty));
    // An annotation interface extends `Annotation` and writes nothing (JLS 9.6).
    if kind == api::ClassKind::Annotation {
        return (superclass.as_ref().map(api_type), Vec::new());
    }
    let Some(metadata) = metadata else {
        return (
            superclass.as_ref().map(api_type),
            decl.interfaces().iter().map(api_type).collect(),
        );
    };
    // Metadata lists every supertype as Kotlin names it, and the class file
    // tells which one is the superclass.
    let is_superclass = |ty: &TypeRef| {
        matches!(
            (ty, &superclass),
            (
                TypeRef::Named { qualifier, name, .. },
                Some(TypeRef::Named { qualifier: jvm_qualifier, name: jvm_name, .. }),
            ) if name == jvm_name
                && (qualifier == jvm_qualifier
                    || (dotted_eq(qualifier, "kotlin") && dotted_eq(jvm_qualifier, "java.lang")))
        )
    };
    let (superclass, interfaces): (Vec<_>, Vec<_>) = metadata
        .supertypes
        .iter()
        .map(kotlin_metadata_type_ref)
        .filter(|ty| !is_implied_superclass(ty))
        .partition(is_superclass);
    (
        superclass.first().map(api_type),
        interfaces.iter().map(api_type).collect(),
    )
}

/// Whether `qualifier` is the dotted name `path`.
fn dotted_eq(qualifier: &[vlie_item_tree::Name], path: &str) -> bool {
    qualifier
        .iter()
        .map(vlie_item_tree::Name::as_str)
        .eq(path.split('.'))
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

/// The kind of a library class. A class file marks a Java record by its
/// superclass alone, which a Kotlin `@JvmRecord` class has too.
fn library_kind(db: &dyn Db, decl: &TypeDecl) -> api::ClassKind {
    let is_record = || {
        decl.superclass().is_some_and(|ty| {
            ty == TypeRef::named(
                ["java", "lang"].map(vlie_item_tree::Name::new),
                vlie_item_tree::Name::new("Record"),
            )
        })
    };
    match class_kind(decl.kind(db)) {
        api::ClassKind::Class if !decl.is_kotlin_class(db) && is_record() => api::ClassKind::Record,
        kind => kind,
    }
}

/// The modality of a class that states none: a class file marks each that is
/// final or abstract, and a builtin, which has no class file, follows Kotlin.
fn unwritten_modality(decl: &TypeDecl, kind: api::ClassKind) -> api::Modality {
    match kind {
        api::ClassKind::Interface | api::ClassKind::Annotation => api::Modality::Abstract,
        _ if decl.class_stub().is_none() => api::Modality::Final,
        _ => api::Modality::Open,
    }
}

fn library_class(
    db: &dyn Db,
    view: ClassViewKey<'_>,
    tid: TypeId<'_>,
    decl: &TypeDecl,
    name: SmolStr,
    enclosing: Vec<SmolStr>,
) -> api::ClassDecl {
    let kind = library_kind(db, decl);
    let modifiers = decl.modifiers(db);
    // Metadata states a Kotlin class's own modality, type parameters and
    // supertypes: its class file marks an annotation class abstract and
    // names the Java class a Kotlin one maps to.
    let metadata = decl
        .kotlin_class_info()
        .filter(|info| !info.metadata_undecoded);
    let (superclass, interfaces) = supertypes(decl, kind, metadata);
    let mut out = api::ClassDecl {
        name,
        kind,
        modality: metadata.map_or_else(
            || modality(modifiers, unwritten_modality(decl, kind)),
            |info| match info.modality {
                KotlinModality::Final => api::Modality::Final,
                KotlinModality::Open => api::Modality::Open,
                KotlinModality::Abstract => api::Modality::Abstract,
                KotlinModality::Sealed => api::Modality::Sealed,
            },
        ),
        properties: Vec::new(),
        access: access(decl.visibility(db)),
        modifiers: modifier_names(modifiers),
        annotations: deprecated(db, decl, decl.deprecation(db)),
        type_params: metadata.map_or_else(
            || type_params(&decl.type_params(db)),
            |info| kotlin_type_params(&info.type_parameters),
        ),
        fields: Vec::new(),
        record_components: Vec::new(),
        constructors: Vec::new(),
        methods: Vec::new(),
        nested: nested_classes(db, view, tid),
        enclosing,
        package: tid.fqn(db).package,
        imports: Vec::new(),
        superclass,
        interfaces,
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
            Some((name, library_kind(db, &type_decl_in(db, view, nested))))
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
                type_params: function
                    .map_or_else(own_type_params, |f| kotlin_type_params(&f.type_parameters)),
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
