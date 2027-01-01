// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An item tree's declarations in the extension API's data model.
//!
//! A plugin's class and a script's declaration (SPC-0332) are both made
//! here, so the two describe one declaration alike. [`crate::extensions`]
//! converts what a plugin returns the other way.

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::{SmolStr, format_smolstr};
use vlie_extension_abi as api;
use vlie_salsa::Db;

use vlie_declaration_index::decl_queries::{ClassViewKey, class_copy_named, workspace_type_index};
use vlie_item_tree::item_tree::{
    Annotation, AnnotationArgument, ClassItem, ClassKind, ConstructorItem, FieldItem, FunctionItem,
    ImportItem, Item, ItemTree, MemberItem, Modifiers, Name, Nullability, ParamItem, PrimitiveType,
    TypeParam, TypeRef, Visibility, WildcardBound,
};

/// What a plugin's view of a class needs from its file: the package, the
/// imports, and a way to tell which class a written annotation name means.
pub(crate) struct FileContext<'a> {
    language: vlie_salsa::Language,
    db: &'a dyn Db,
    key: ClassViewKey<'a>,
    package: SmolStr,
    tree: &'a ItemTree,
    imports: Vec<api::ImportDecl>,
    top_level_classes: FxHashSet<&'a str>,
    single_imports: FxHashMap<&'a str, SmolStr>,
}

fn joined(names: &[Name]) -> String {
    names.iter().map(Name::as_str).collect::<Vec<_>>().join(".")
}

impl<'a> FileContext<'a> {
    /// The context of the declarations in `tree`, a workspace file's or a
    /// library document's, read in the view `key` and without configuration
    /// files.
    pub(crate) fn of_tree(
        db: &'a dyn Db,
        key: ClassViewKey<'a>,
        language: vlie_salsa::Language,
        tree: &'a ItemTree,
    ) -> Self {
        let package: SmolStr = tree
            .package
            .as_ref()
            .map(|p| joined(p.segments()).into())
            .unwrap_or_default();
        let imports = tree
            .imports
            .iter()
            .filter_map(|import| match import {
                ImportItem::Named { path, .. } => Some(api::ImportDecl {
                    path: joined(path).into(),
                    is_static: false,
                    star: false,
                }),
                ImportItem::Star { path, .. } => Some(api::ImportDecl {
                    path: joined(path).into(),
                    is_static: false,
                    star: true,
                }),
                ImportItem::StaticNamed { path, member, .. } => Some(api::ImportDecl {
                    path: format!("{}.{member}", joined(path)).into(),
                    is_static: true,
                    star: false,
                }),
                ImportItem::StaticStar { path, .. } => Some(api::ImportDecl {
                    path: joined(path).into(),
                    is_static: true,
                    star: true,
                }),
                ImportItem::Module { .. } => None,
            })
            .collect();
        let mut top_level_classes = FxHashSet::default();
        for item in tree.items.iter() {
            if let Item::Class(c) = item
                && let Some(name) = &c.name
            {
                top_level_classes.insert(name.as_str());
            }
        }
        let mut single_imports = FxHashMap::default();
        for import in tree.imports.iter() {
            if let ImportItem::Named { path, alias } = import
                && let Some(bound) = alias.as_ref().or_else(|| path.last())
            {
                single_imports
                    .entry(bound.as_str())
                    .or_insert_with(|| joined(path).into());
            }
        }
        FileContext {
            language,
            db,
            key,
            package,
            tree,
            imports,
            top_level_classes,
            single_imports,
        }
    }

    /// Whether a class `package.name` exists in the workspace or on the
    /// class path the file reads.
    fn class_exists(&self, package: &str, name: &str) -> bool {
        if !workspace_type_index(self.db)
            .lookup(package, name)
            .is_empty()
        {
            return true;
        }
        if package.is_empty() {
            class_copy_named(self.db, self.key, name).is_some()
        } else {
            class_copy_named(self.db, self.key, &format_smolstr!("{package}.{name}")).is_some()
        }
    }

    /// The qualified name a written annotation name means, as the file's
    /// declarations and imports give it, or `None` when none does.
    pub(crate) fn qualify(&self, written: &[&str]) -> Option<SmolStr> {
        let (first, rest) = written.split_first()?;
        let base: Option<SmolStr> = if let Some(import) = self.single_imports.get(first) {
            Some(import.clone())
        } else if self.top_level_classes.contains(first)
            || (self.language != vlie_salsa::Language::Java
                && self.class_exists(&self.package, first))
        {
            Some(if self.package.is_empty() {
                SmolStr::new(first)
            } else {
                format_smolstr!("{}.{first}", self.package)
            })
        } else {
            self.imports
                .iter()
                .filter(|i| i.star && !i.is_static)
                .find(|i| self.class_exists(&i.path, first))
                .map(|i| format_smolstr!("{}.{first}", i.path))
        };
        match base {
            Some(base) if rest.is_empty() => Some(base),
            Some(base) => Some(format_smolstr!("{base}.{}", rest.join("."))),
            None if !rest.is_empty() => Some(SmolStr::from(written.join("."))),
            None => None,
        }
    }
}

pub(crate) fn access(visibility: Visibility) -> api::Access {
    match visibility {
        Visibility::Public => api::Access::Public,
        Visibility::Protected => api::Access::Protected,
        Visibility::PackagePrivate => api::Access::Package,
        Visibility::Internal => api::Access::Internal,
        Visibility::Private => api::Access::Private,
    }
}

pub(crate) fn modifier_names(modifiers: Modifiers) -> Vec<SmolStr> {
    [
        (Modifiers::STATIC, "static"),
        (Modifiers::OPEN, "open"),
        (Modifiers::DATA, "data"),
        (Modifiers::INLINE, "inline"),
        (Modifiers::VALUE, "value"),
        (Modifiers::INNER, "inner"),
        (Modifiers::LATEINIT, "lateinit"),
        (Modifiers::CONST, "const"),
        (Modifiers::OPERATOR, "operator"),
        (Modifiers::INFIX, "infix"),
        (Modifiers::SUSPEND, "suspend"),
        (Modifiers::EXPECT, "expect"),
        (Modifiers::ACTUAL, "actual"),
        (Modifiers::FINAL, "final"),
        (Modifiers::ABSTRACT, "abstract"),
        (Modifiers::DEFAULT, "default"),
        (Modifiers::SEALED, "sealed"),
        (Modifiers::NON_SEALED, "non-sealed"),
        (Modifiers::TRANSIENT, "transient"),
        (Modifiers::VOLATILE, "volatile"),
        (Modifiers::NATIVE, "native"),
        (Modifiers::SYNCHRONIZED, "synchronized"),
        (Modifiers::STRICTFP, "strictfp"),
    ]
    .into_iter()
    .filter(|(flag, _)| modifiers.contains(*flag))
    .map(|(_, name)| SmolStr::new(name))
    .collect()
}

fn nullness(n: Nullability) -> api::Nullness {
    match n {
        Nullability::NotNull => api::Nullness::NotNull,
        Nullability::Nullable => api::Nullness::Nullable,
        _ => api::Nullness::Unknown,
    }
}

fn primitive_name(p: PrimitiveType) -> &'static str {
    match p {
        PrimitiveType::Boolean => "boolean",
        PrimitiveType::Byte => "byte",
        PrimitiveType::Short => "short",
        PrimitiveType::Int => "int",
        PrimitiveType::Long => "long",
        PrimitiveType::Float => "float",
        PrimitiveType::Double => "double",
        PrimitiveType::Char => "char",
        PrimitiveType::Void => "void",
    }
}

/// The API's form of a type the source writes.
pub(crate) fn api_type(ty: &TypeRef) -> api::Type {
    match ty {
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            nullable,
            ..
        } => {
            let mut path = joined(qualifier);
            if !path.is_empty() {
                path.push('.');
            }
            path.push_str(name.as_str());
            api::Type::Class {
                name: path.into(),
                args: type_args.iter().map(api_type).collect(),
                nullable: nullness(*nullable),
            }
        }
        TypeRef::TypeVariable { name, nullable } => api::Type::Class {
            name: name.as_str().into(),
            args: Vec::new(),
            nullable: nullness(*nullable),
        },
        TypeRef::Array { element, nullable } => api::Type::Array {
            element: Box::new(api_type(element)),
            nullable: nullness(*nullable),
        },
        TypeRef::Primitive(p) => api::Type::Primitive(primitive_name(*p).into()),
        TypeRef::Wildcard { bound } => api::Type::Wildcard {
            bound: bound.as_ref().map(|(direction, t)| {
                let direction = match direction {
                    WildcardBound::Extends => api::WildcardBound::Extends,
                    WildcardBound::Super => api::WildcardBound::Super,
                };
                (direction, Box::new(api_type(t)))
            }),
        },
        TypeRef::Annotated { inner, .. } | TypeRef::DefinitelyNonNull(inner) => api_type(inner),
        TypeRef::Intersection(types) => {
            api::Type::Intersection(types.iter().map(api_type).collect())
        }
        TypeRef::Function {
            receiver,
            params,
            ret,
            suspend,
            nullable,
            context,
        } if context.is_empty() => api::Type::Function {
            receiver: receiver.as_ref().map(|t| Box::new(api_type(t))),
            params: params.iter().map(api_type).collect(),
            ret: Box::new(api_type(ret)),
            suspend: *suspend,
            kind: api::FunctionKind::Function,
            nullable: nullness(*nullable),
        },
        TypeRef::Function { .. } | TypeRef::Error => api::Type::Other,
    }
}

/// The value a plugin reads for one annotation argument.
fn annotation_value(arg: &AnnotationArgument, file: &FileContext<'_>) -> api::AnnotationValue {
    if let Some(elements) = &arg.elements {
        api::AnnotationValue::List(elements.iter().map(|e| annotation_value(e, file)).collect())
    } else if let Some(a) = &arg.annotation {
        api::AnnotationValue::Annotation(Box::new(annotation_decl(a, file)))
    } else if let Some(b) = arg.boolean {
        api::AnnotationValue::Bool(b)
    } else if let Some(s) = &arg.string_value {
        api::AnnotationValue::Str(s.clone())
    } else if let Some(segments) = &arg.class_literal {
        api::AnnotationValue::Class(api::Type::Class {
            name: joined(segments).into(),
            args: Vec::new(),
            nullable: api::Nullness::Unknown,
        })
    } else if let Some(c) = &arg.enum_constant {
        api::AnnotationValue::EnumConstant(c.as_str().into())
    } else {
        api::AnnotationValue::Other
    }
}

pub(crate) fn annotation_decl(a: &Annotation, file: &FileContext<'_>) -> api::AnnotationDecl {
    let mut written: Vec<&str> = a
        .qualifier
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(Name::as_str)
        .collect();
    written.push(a.name.as_str());
    let values = a
        .arguments
        .iter()
        .map(|arg| {
            let key: SmolStr = arg
                .name
                .as_ref()
                .map_or_else(|| SmolStr::new("value"), |n| n.as_str().into());
            (key, annotation_value(arg, file))
        })
        .collect();
    api::AnnotationDecl {
        name: written.join(".").into(),
        qualified_name: file.qualify(&written),
        values,
    }
}

fn annotations(list: &[Annotation], file: &FileContext<'_>) -> Vec<api::AnnotationDecl> {
    list.iter().map(|a| annotation_decl(a, file)).collect()
}

fn param_decl(p: &ParamItem, file: &FileContext<'_>) -> api::ParamDecl {
    api::ParamDecl {
        name: p.name.as_str().into(),
        ty: api_type(&p.type_ref),
        annotations: annotations(&p.annotations, file),
    }
}

fn type_param_decl(tp: &TypeParam) -> api::TypeParamDecl {
    api::TypeParamDecl {
        name: tp.name.as_str().into(),
        bounds: tp.bounds.iter().map(api_type).collect(),
    }
}

pub(crate) fn modality(modifiers: Modifiers, default: api::Modality) -> api::Modality {
    if modifiers.contains(Modifiers::SEALED) {
        api::Modality::Sealed
    } else if modifiers.contains(Modifiers::ABSTRACT) {
        api::Modality::Abstract
    } else if modifiers.contains(Modifiers::FINAL) {
        api::Modality::Final
    } else if modifiers.contains(Modifiers::OPEN) || modifiers.contains(Modifiers::OVERRIDE) {
        api::Modality::Open
    } else {
        default
    }
}

fn class_modality(class: &ClassItem, language: vlie_salsa::Language) -> api::Modality {
    let default = match class.kind {
        ClassKind::AnnotationDecl if language == vlie_salsa::Language::Kotlin => {
            api::Modality::Final
        }
        ClassKind::Interface | ClassKind::AnnotationDecl => api::Modality::Abstract,
        ClassKind::Record | ClassKind::Object | ClassKind::CompanionObject => api::Modality::Final,
        ClassKind::Enum
            if language == vlie_salsa::Language::Java && class.is_implicitly_sealed_enum() =>
        {
            api::Modality::Sealed
        }
        ClassKind::Enum => api::Modality::Final,
        _ if language == vlie_salsa::Language::Java => api::Modality::Open,
        _ => api::Modality::Final,
    };
    modality(class.modifiers, default)
}

fn method_modality(
    method: &FunctionItem,
    owner: ClassKind,
    language: vlie_salsa::Language,
) -> api::Modality {
    let default = if method.visibility == Visibility::Private {
        api::Modality::Final
    } else if matches!(owner, ClassKind::Interface | ClassKind::AnnotationDecl) {
        if method.has_body {
            api::Modality::Open
        } else {
            api::Modality::Abstract
        }
    } else if language == vlie_salsa::Language::Java {
        api::Modality::Open
    } else {
        api::Modality::Final
    };
    modality(method.modifiers, default)
}

fn property_modality(property: &vlie_item_tree::PropertyItem, owner: ClassKind) -> api::Modality {
    let default = if property.visibility == Visibility::Private {
        api::Modality::Final
    } else if owner == ClassKind::Interface {
        if property.accessors.iter().any(|a| a.has_body) {
            api::Modality::Open
        } else {
            api::Modality::Abstract
        }
    } else {
        api::Modality::Final
    };
    modality(property.modifiers, default)
}

pub(crate) fn class_kind(kind: ClassKind, modifiers: Modifiers) -> api::ClassKind {
    match kind {
        ClassKind::Interface if modifiers.contains(Modifiers::FUN) => api::ClassKind::FunInterface,
        ClassKind::Interface => api::ClassKind::Interface,
        ClassKind::Enum => api::ClassKind::Enum,
        ClassKind::Record => api::ClassKind::Record,
        ClassKind::AnnotationDecl => api::ClassKind::Annotation,
        ClassKind::Class if modifiers.contains(Modifiers::VALUE) => api::ClassKind::ValueClass,
        ClassKind::Class => api::ClassKind::Class,
        ClassKind::Object => api::ClassKind::Object,
        ClassKind::CompanionObject => api::ClassKind::CompanionObject,
    }
}

fn field_decl(slot: u32, f: &FieldItem, file: &FileContext<'_>) -> api::FieldDecl {
    api::FieldDecl {
        slot,
        name: f.name.as_str().into(),
        ty: api_type(&f.type_ref),
        access: access(f.visibility),
        modifiers: modifier_names(f.modifiers),
        annotations: annotations(&f.annotations, file),
        has_initializer: f.has_initializer,
    }
}

fn property_decl(
    slot: u32,
    p: &vlie_item_tree::PropertyItem,
    owner: ClassKind,
    file: &FileContext<'_>,
) -> api::PropertyDecl {
    api::PropertyDecl {
        slot,
        name: p.name.as_str().into(),
        ty: p.type_ref.as_ref().map(api_type),
        receiver: p.receiver_type.as_ref().map(api_type),
        access: access(p.visibility),
        modality: property_modality(p, owner),
        modifiers: modifier_names(p.modifiers),
        annotations: annotations(&p.annotations, file),
        is_var: p.is_var,
        has_initializer: p.has_initializer,
    }
}

fn method_decl(
    slot: u32,
    m: &FunctionItem,
    owner: ClassKind,
    file: &FileContext<'_>,
) -> api::MethodDecl {
    api::MethodDecl {
        modality: method_modality(m, owner, file.language),
        receiver: m.receiver_type.as_ref().map(api_type),
        slot,
        name: m.name.as_str().into(),
        params: m.params.iter().map(|p| param_decl(p, file)).collect(),
        returns: m.return_type.as_ref().map(api_type).or_else(|| {
            (file.language == vlie_salsa::Language::Java)
                .then(|| api::Type::Primitive("void".into()))
        }),
        access: access(m.visibility),
        modifiers: modifier_names(m.modifiers),
        annotations: annotations(&m.annotations, file),
        type_params: m.type_params.iter().map(type_param_decl).collect(),
        throws: m.throws.iter().map(api_type).collect(),
    }
}

fn constructor_decl(
    slot: u32,
    c: &ConstructorItem,
    file: &FileContext<'_>,
) -> api::ConstructorDecl {
    api::ConstructorDecl {
        slot,
        params: c.params.iter().map(|p| param_decl(p, file)).collect(),
        access: access(c.visibility),
        annotations: annotations(&c.annotations, file),
        type_params: c.type_params.iter().map(type_param_decl).collect(),
        throws: c.throws.iter().map(api_type).collect(),
    }
}

/// The name a class is reached by: its own, or `Companion` for a companion
/// object without one.
fn class_name(class: &ClassItem) -> Option<&str> {
    class
        .name
        .as_ref()
        .map(Name::as_str)
        .or_else(|| (class.kind == ClassKind::CompanionObject).then_some("Companion"))
}

/// The extension API's view of `class`, nested in `enclosing`.
pub(crate) fn class_decl(
    class: &ClassItem,
    name: &str,
    enclosing: &[SmolStr],
    file: &FileContext<'_>,
) -> api::ClassDecl {
    let mut decl = api::ClassDecl {
        name: name.into(),
        kind: class_kind(class.kind, class.modifiers),
        modality: class_modality(class, file.language),
        properties: Vec::new(),
        access: access(class.visibility),
        modifiers: modifier_names(class.modifiers),
        annotations: annotations(&class.annotations, file),
        type_params: class.type_params.iter().map(type_param_decl).collect(),
        fields: Vec::new(),
        record_components: class
            .record_components
            .iter()
            .map(|c| param_decl(c, file))
            .collect(),
        constructors: Vec::new(),
        methods: Vec::new(),
        nested: Vec::new(),
        enclosing: enclosing.to_vec(),
        package: file.package.clone(),
        imports: file.imports.clone(),
        superclass: class.superclass.as_ref().map(api_type),
        interfaces: class.interfaces.iter().map(api_type).collect(),
        config: Vec::new(),
    };
    for (slot, member) in class.members.iter().enumerate() {
        let slot = slot as u32;
        match member {
            MemberItem::Field(f) => decl.fields.push(field_decl(slot, f, file)),
            MemberItem::Property(p) => {
                decl.properties
                    .push(property_decl(slot, p, class.kind, file));
            }
            MemberItem::Method(m) => decl.methods.push(method_decl(slot, m, class.kind, file)),
            MemberItem::Constructor(c) => {
                decl.constructors.push(constructor_decl(slot, c, file));
            }
            MemberItem::TypeAlias(alias) => decl.nested.push(api::NestedDecl {
                slot,
                name: alias.name.as_str().into(),
                kind: api::ClassKind::TypeAlias,
            }),
            MemberItem::Nested(n) => {
                if let Some(name) = class_name(n) {
                    decl.nested.push(api::NestedDecl {
                        slot,
                        name: name.into(),
                        kind: class_kind(n.kind, n.modifiers),
                    });
                }
            }
            MemberItem::EnumConstant(_) | MemberItem::Initializer(_) => {}
        }
    }
    decl
}

pub(crate) fn type_alias_decl(
    alias: &vlie_item_tree::TypeAliasItem,
    file: &FileContext<'_>,
) -> api::TypeAliasDecl {
    api::TypeAliasDecl {
        package: file.package.clone(),
        name: alias.name.as_str().into(),
        access: access(alias.visibility),
        modifiers: modifier_names(alias.modifiers),
        annotations: annotations(&alias.annotations, file),
        type_params: alias.type_params.iter().map(type_param_decl).collect(),
        aliased: api_type(&alias.aliased_type),
    }
}

/// The extension API's view of the member at `slot` of `class`, or `None`
/// for a nested class, which [`class_decl`] describes, and an initializer,
/// which declares nothing.
pub(crate) fn member_declaration(
    class: &ClassItem,
    slot: u32,
    file: &FileContext<'_>,
) -> Option<api::Declaration> {
    Some(match class.members.get(slot as usize)? {
        MemberItem::Field(f) => api::Declaration::Field(Box::new(field_decl(slot, f, file))),
        MemberItem::Property(p) => {
            api::Declaration::Property(Box::new(property_decl(slot, p, class.kind, file)))
        }
        MemberItem::Method(m) => {
            api::Declaration::Method(Box::new(method_decl(slot, m, class.kind, file)))
        }
        MemberItem::Constructor(c) => {
            api::Declaration::Constructor(Box::new(constructor_decl(slot, c, file)))
        }
        MemberItem::EnumConstant(c) => {
            api::Declaration::EnumConstant(Box::new(api::EnumConstantDecl {
                slot,
                name: c.name.as_str().into(),
                annotations: annotations(&c.annotations, file),
            }))
        }
        MemberItem::TypeAlias(alias) => {
            api::Declaration::TypeAlias(Box::new(type_alias_decl(alias, file)))
        }
        MemberItem::Nested(_) | MemberItem::Initializer(_) => return None,
    })
}

/// The extension API's view of a file's top-level item at `slot`, or `None`
/// for a class, which [`class_decl`] describes, and a module.
pub(crate) fn item_declaration(slot: u32, file: &FileContext<'_>) -> Option<api::Declaration> {
    Some(match file.tree.items.get(slot as usize)? {
        Item::Function(f) => api::Declaration::Function(Box::new(api::FunctionDecl {
            package: file.package.clone(),
            name: f.name.as_str().into(),
            params: f.params.iter().map(|p| param_decl(p, file)).collect(),
            returns: f.return_type.as_ref().map(api_type),
            receiver: f.receiver_type.as_ref().map(api_type),
            access: access(f.visibility),
            modifiers: modifier_names(f.modifiers),
            annotations: annotations(&f.annotations, file),
            type_params: f.type_params.iter().map(type_param_decl).collect(),
        })),
        Item::Property(p) => {
            api::Declaration::Property(Box::new(property_decl(slot, p, ClassKind::Object, file)))
        }
        Item::TypeAlias(alias) => {
            api::Declaration::TypeAlias(Box::new(type_alias_decl(alias, file)))
        }
        Item::Class(_) | Item::Module(_) => return None,
    })
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    #[test]
    fn default_package_class_exists_and_qualify_uses_preindexed_scope() {
        let mut db = TestDb::new();
        db.add_kotlin("annotation class DefaultPkgAnn");
        let (file, file_id) = db.add_kotlin(
            "import pkg.ImportedAnn as Aliased\n\
             annotation class LocalAnn\n\
             @DefaultPkgAnn @LocalAnn @Aliased class Sample",
        );
        db.seal_workspace();
        let tree = vlie_item_tree::queries::item_tree(db.db(), file);
        let key = ClassViewKey::of_file(db.db(), file_id);
        let ctx = FileContext::of_tree(db.db(), key, vlie_salsa::Language::Kotlin, tree);

        assert!(ctx.class_exists("", "DefaultPkgAnn"));
        assert!(!ctx.class_exists("", "MissingAnn"));
        assert_eq!(
            ctx.qualify(&["DefaultPkgAnn"]).as_deref(),
            Some("DefaultPkgAnn")
        );
        assert_eq!(ctx.qualify(&["LocalAnn"]).as_deref(), Some("LocalAnn"));
        assert_eq!(
            ctx.qualify(&["Aliased"]).as_deref(),
            Some("pkg.ImportedAnn")
        );
        assert_eq!(
            ctx.qualify(&["Aliased", "Nested"]).as_deref(),
            Some("pkg.ImportedAnn.Nested")
        );
    }
}
