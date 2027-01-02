// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the tests of the extension adapter share: values a plugin returns,
//! a database whose plugins return them, and one line of text for each
//! declaration, so a test states a whole declaration in one comparison.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;
use vlie_declaration_index::{ClassViewKey, locate_class_path, navigate_class_item};
use vlie_extension_abi as api;
use vlie_extension_declarations::extensions::{JavaDeclarations, java_declarations};
use vlie_item_tree::item_tree::{
    ClassItem, ClassKind, ItemTree, MemberItem, Modifiers, Name, Nullability, ParamItem,
    PrimitiveType, TypeParam, TypeRef, Visibility, WildcardBound,
};
use vlie_salsa::{
    ClasspathInput, DeclOrigin, FileId, FqName, JarEntry, SourceFile, TestDb, TypeId,
};
use vlie_test_mocks::MockExtensionHost;

/// A list of the queries a database executes, filled while it holds one.
#[derive(Clone, Default)]
pub struct Executed(Arc<Mutex<Option<Vec<String>>>>);

impl Executed {
    /// An empty database that records its queries here.
    pub fn database(&self) -> TestDb {
        TestDb::with_logs(Arc::clone(&self.0))
    }

    /// The queries of `names` that `read` executes, each with how often.
    pub fn during<'a>(&self, names: &[&'a str], read: impl FnOnce()) -> Vec<(&'a str, usize)> {
        *self.0.lock() = Some(Vec::new());
        read();
        let events = self.0.lock().take().unwrap_or_default();
        names
            .iter()
            .filter_map(|&name| {
                let count = events.iter().filter(|event| is_query(event, name)).count();
                (count > 0).then_some((name, count))
            })
            .collect()
    }
}

/// Whether the event `event` is about the query `name`.
fn is_query(event: &str, name: &str) -> bool {
    event.match_indices(name).any(|(at, _)| {
        !event[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_')
            && event[at + name.len()..].starts_with('(')
    })
}

/// A generator of test inputs (SplitMix64), the same for the same seed.
pub struct Draw(pub u64);

impl Draw {
    /// A number below `bound`.
    pub fn below(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % bound as u64) as usize
    }

    pub fn flag(&mut self) -> bool {
        self.below(2) == 0
    }

    pub fn one_of<T: Clone>(&mut self, choices: &[T]) -> T {
        choices[self.below(choices.len())].clone()
    }

    /// Up to `most` values of `draw`.
    pub fn list<T>(&mut self, most: usize, mut draw: impl FnMut(&mut Self) -> T) -> Vec<T> {
        (0..self.below(most + 1)).map(|_| draw(self)).collect()
    }
}

/// A class type written `path`, with no arguments.
pub fn ty(path: &str) -> api::Type {
    generic(path, &[])
}

pub fn generic(path: &str, args: &[api::Type]) -> api::Type {
    api::Type::Class {
        name: path.into(),
        args: args.to_vec(),
        nullable: api::Nullness::Unknown,
    }
}

pub fn prim(name: &str) -> api::Type {
    api::Type::Primitive(name.into())
}

pub fn array(element: api::Type) -> api::Type {
    api::Type::Array {
        element: Box::new(element),
        nullable: api::Nullness::Unknown,
    }
}

pub fn type_param(name: &str, bounds: &[api::Type]) -> api::TypeParamDecl {
    api::TypeParamDecl {
        name: name.into(),
        bounds: bounds.to_vec(),
    }
}

/// An annotation a plugin writes as `name`, without elements.
pub fn annotation(name: &str) -> api::AnnotationDecl {
    api::AnnotationDecl {
        name: name.into(),
        qualified_name: None,
        values: Vec::new(),
    }
}

fn params(types: &[api::Type]) -> Vec<api::ParamOut> {
    types
        .iter()
        .enumerate()
        .map(|(at, ty)| api::ParamOut {
            name: format!("a{at}").into(),
            ty: ty.clone(),
            annotations: Vec::new(),
        })
        .collect()
}

/// A `public void` method with the parameters `a0`, `a1` and so on.
pub fn method(name: &str, types: &[api::Type]) -> api::MethodOut {
    api::MethodOut {
        name: name.into(),
        returns: prim("void"),
        params: params(types),
        access: api::Access::Public,
        is_static: false,
        is_final: false,
        is_abstract: false,
        type_params: Vec::new(),
        annotations: Vec::new(),
        cause: None,
    }
}

/// A `public` constructor with the parameters `a0`, `a1` and so on.
pub fn constructor(types: &[api::Type]) -> api::ConstructorOut {
    api::ConstructorOut {
        params: params(types),
        access: api::Access::Public,
        annotations: Vec::new(),
        cause: None,
        assigns: None,
        origin: None,
    }
}

/// A `private` field.
pub fn field(name: &str, ty: api::Type) -> api::FieldOut {
    api::FieldOut {
        name: name.into(),
        ty,
        access: api::Access::Private,
        is_static: false,
        is_final: false,
        annotations: Vec::new(),
        cause: None,
        constant: None,
    }
}

/// A `public static` class.
pub fn nested(name: &str, members: Vec<api::Member>) -> api::NestedClassOut {
    api::NestedClassOut {
        name: name.into(),
        kind: api::NestedKind::Class,
        members,
        access: api::Access::Public,
        is_static: true,
        is_final: false,
        is_abstract: false,
        type_params: Vec::new(),
        superclass: None,
        interfaces: Vec::new(),
        annotations: Vec::new(),
        cause: None,
    }
}

pub fn constant(name: &str) -> api::Member {
    api::Member::EnumConstant(api::EnumConstantOut {
        name: name.into(),
        cause: None,
    })
}

/// What a plugin's `modify` changes, nothing by default.
#[derive(Clone, Default)]
pub struct Modify {
    pub slot: Option<u32>,
    pub modality: Option<api::Modality>,
    pub access: Option<api::Access>,
    pub is_static: Option<bool>,
    pub is_final: Option<bool>,
    pub ty: Option<api::Type>,
    pub annotations: Vec<api::AnnotationDecl>,
}

impl From<Modify> for api::Fact {
    fn from(change: Modify) -> Self {
        api::Fact::Modify {
            slot: change.slot,
            modality: change.modality,
            access: change.access,
            is_static: change.is_static,
            is_final: change.is_final,
            ty: change.ty,
            annotations: change.annotations,
        }
    }
}

/// A warning `message` at what the three name.
pub fn report(
    message: &str,
    slot: Option<u32>,
    cause: Option<&str>,
    annotation: Option<&str>,
) -> api::Fact {
    api::Fact::Report {
        message: message.into(),
        cause: cause.map(Into::into),
        error: false,
        slot,
        annotation: annotation.map(Into::into),
    }
}

pub fn members(members: impl IntoIterator<Item = api::Member>) -> api::PluginOutput {
    api::PluginOutput {
        members: members.into_iter().collect(),
        facts: Vec::new(),
    }
}

pub fn facts(facts: impl IntoIterator<Item = api::Fact>) -> api::PluginOutput {
    api::PluginOutput {
        members: Vec::new(),
        facts: facts.into_iter().collect(),
    }
}

/// An extension without a processor that reads the classes with `annotations`.
pub fn extension(id: &str, annotations: &[&str]) -> api::ExtensionInfo {
    api::ExtensionInfo {
        id: id.into(),
        content_hash: [1; 32],
        referenced_names: annotations.iter().map(|&name| name.into()).collect(),
        processor: None,
        annotations: annotations.iter().map(|&name| name.into()).collect(),
        local_types: Vec::new(),
        helpers: Vec::new(),
        stripped_elements: Vec::new(),
        sneaky_throws_annotations: Vec::new(),
        config_files: Vec::new(),
        config_import: None,
    }
}

/// Installs `host` with every extension in its default state.
pub fn install(db: &mut TestDb, host: &Arc<MockExtensionHost>) {
    activate(db, host, &[], &[]);
}

pub fn activate(db: &mut TestDb, host: &Arc<MockExtensionHost>, enable: &[&str], disable: &[&str]) {
    let ids = |list: &[&str]| -> BTreeSet<_> { list.iter().map(|&id| id.into()).collect() };
    db.db_mut()
        .set_extension_host(Arc::clone(host) as _, ids(enable), ids(disable));
}

/// One Java file and the plugins that read its classes annotated `@p.Gen`.
pub struct Plugins {
    pub db: TestDb,
    pub file: SourceFile,
    pub host: Arc<MockExtensionHost>,
}

/// `source`, whose class `C` the plugins `one`, `two` and so on read, each
/// with its output.
pub fn plugins(source: &str, outputs: impl IntoIterator<Item = api::PluginOutput>) -> Plugins {
    const IDS: [&str; 3] = ["one", "two", "three"];
    let (mut db, file) = TestDb::single_java(source);
    let outputs: Vec<_> = outputs.into_iter().collect();
    let infos = IDS[..outputs.len()]
        .iter()
        .map(|id| extension(id, &["p.Gen"]))
        .collect();
    let host = Arc::new(MockExtensionHost::new(infos));
    for (id, output) in IDS.into_iter().zip(outputs) {
        host.script(id, "C", Ok(output));
    }
    install(&mut db, &host);
    Plugins { db, file, host }
}

impl Plugins {
    pub fn declarations(&self) -> &JavaDeclarations {
        java_declarations(self.db.db(), self.file)
    }

    /// The class `path` names, its member classes after a dot.
    pub fn class(&self, path: &str) -> &ClassItem {
        class(&self.declarations().tree, path)
    }

    /// The members of the class `path` names.
    pub fn members(&self, path: &str) -> Vec<String> {
        self.class(path).members.iter().map(member_text).collect()
    }

    /// Each failure, as its plugin and message.
    pub fn failures(&self) -> Vec<String> {
        self.declarations()
            .failures()
            .iter()
            .map(|failure| format!("{}: {}", failure.extension, failure.message))
            .collect()
    }
}

/// The class `path` names in `tree`, its member classes after a dot.
pub fn class<'a>(tree: &'a ItemTree, path: &str) -> &'a ClassItem {
    let segments: Vec<_> = path.split('.').map(Into::into).collect();
    locate_class_path(tree, &segments)
        .and_then(|loc| navigate_class_item(tree, &loc))
        .unwrap_or_else(|| panic!("no class {path}"))
}

fn list<T>(
    items: impl IntoIterator<Item = T>,
    text: impl Fn(T) -> String,
    between: &str,
) -> String {
    items
        .into_iter()
        .map(text)
        .collect::<Vec<_>>()
        .join(between)
}

/// `open`, the items and `close`, or nothing when there are none.
fn wrapped<T>(items: &[T], text: impl Fn(&T) -> String, [open, close]: [&str; 2]) -> String {
    if items.is_empty() {
        return String::new();
    }
    format!("{open}{}{close}", list(items, text, ", "))
}

fn dotted(qualifier: &[Name], name: &Name) -> String {
    list(
        qualifier.iter().chain([name]),
        |n| n.as_str().to_owned(),
        ".",
    )
}

/// The Java text of a type of an item tree, `!` after a type that is known
/// not to be null and `?` after one that can be.
pub fn type_text(ty: &TypeRef) -> String {
    let null = |nullable: &Nullability| match nullable {
        Nullability::NotNull => "!",
        Nullability::Nullable => "?",
        _ => "",
    };
    match ty {
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            nullable,
            ..
        } => format!(
            "{}{}{}",
            dotted(qualifier, name),
            wrapped(type_args, type_text, ["<", ">"]),
            null(nullable)
        ),
        TypeRef::Array { element, nullable } => {
            format!("{}[]{}", type_text(element), null(nullable))
        }
        TypeRef::Primitive(primitive) => primitive_text(*primitive).into(),
        TypeRef::Wildcard { bound: None } => "?".into(),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, ty)),
        } => format!("? extends {}", type_text(ty)),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Super, ty)),
        } => format!("? super {}", type_text(ty)),
        TypeRef::Intersection(types) => list(types, type_text, " & "),
        TypeRef::Error => "<error>".into(),
        other => format!("{other:?}"),
    }
}

fn primitive_text(primitive: PrimitiveType) -> &'static str {
    match primitive {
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

fn access_text(visibility: Visibility) -> &'static str {
    match visibility {
        Visibility::Public => "public ",
        Visibility::Protected => "protected ",
        Visibility::PackagePrivate => "",
        Visibility::Internal => "internal ",
        Visibility::Private => "private ",
    }
}

fn modifiers_text(modifiers: Modifiers) -> String {
    [
        (Modifiers::ABSTRACT, "abstract "),
        (Modifiers::STATIC, "static "),
        (Modifiers::FINAL, "final "),
    ]
    .into_iter()
    .filter(|(flag, _)| modifiers.contains(*flag))
    .map(|(_, text)| text)
    .collect()
}

fn params_text(params: &[ParamItem]) -> String {
    format!(
        "({})",
        list(
            params,
            |p| format!(
                "{}{} {}",
                item_annotations_text(&p.annotations),
                type_text(&p.type_ref),
                p.name
            ),
            ", "
        )
    )
}

fn type_params_text(params: &[TypeParam]) -> String {
    wrapped(
        params,
        |p| {
            if p.bounds.is_empty() {
                p.name.to_string()
            } else {
                format!("{} extends {}", p.name, list(&p.bounds, type_text, " & "))
            }
        },
        ["<", ">"],
    )
}

fn item_annotations_text(annotations: &[vlie_item_tree::item_tree::Annotation]) -> String {
    annotations
        .iter()
        .map(|a| {
            format!(
                "@{} ",
                dotted(a.qualifier.as_deref().unwrap_or_default(), &a.name)
            )
        })
        .collect()
}

/// A member of an item tree's class as Java writes its declaration, a member
/// class without its members.
pub fn member_text(member: &MemberItem) -> String {
    let spaced = |text: String| if text.is_empty() { text } else { text + " " };
    match member {
        MemberItem::Field(f) => format!(
            "{}{}{}{} {}",
            item_annotations_text(&f.annotations),
            access_text(f.visibility),
            modifiers_text(f.modifiers),
            type_text(&f.type_ref),
            f.name
        ),
        MemberItem::Method(m) => format!(
            "{}{}{}{}{} {}{}",
            item_annotations_text(&m.annotations),
            access_text(m.visibility),
            modifiers_text(m.modifiers),
            spaced(type_params_text(&m.type_params)),
            m.return_type.as_ref().map_or("-".into(), type_text),
            m.name,
            params_text(&m.params)
        ),
        MemberItem::Constructor(c) => format!(
            "{}{}new{}",
            item_annotations_text(&c.annotations),
            access_text(c.visibility),
            params_text(&c.params)
        ),
        MemberItem::EnumConstant(c) => c.name.to_string(),
        MemberItem::Nested(n) => class_text(n),
        other => format!("{other:?}"),
    }
}

/// The header of a class of an item tree as Java writes it.
pub fn class_text(class: &ClassItem) -> String {
    let kind = match class.kind {
        ClassKind::Class => "class",
        ClassKind::Interface => "interface",
        ClassKind::Enum => "enum",
        ClassKind::Record => "record",
        ClassKind::AnnotationDecl => "@interface",
        ClassKind::Object => "object",
        ClassKind::CompanionObject => "companion",
    };
    format!(
        "{}{}{}{kind} {}{}{}{}",
        item_annotations_text(&class.annotations),
        access_text(class.visibility),
        modifiers_text(class.modifiers),
        class.name.as_ref().map_or("-", Name::as_str),
        type_params_text(&class.type_params),
        class
            .superclass
            .as_ref()
            .map_or(String::new(), |ty| format!(" extends {}", type_text(ty))),
        wrapped(&class.interfaces, type_text, [" implements ", ""]),
    )
}

/// The text of a type of the extension model: a Java type, and a function
/// type as `receiver.(parameters)->result`, `suspend` in front.
pub fn api_text(ty: &api::Type) -> String {
    let null = |nullable: &api::Nullness| match nullable {
        api::Nullness::NotNull => "!",
        api::Nullness::Nullable => "?",
        api::Nullness::Unknown => "",
    };
    match ty {
        api::Type::Class {
            name,
            args,
            nullable,
        } => format!(
            "{name}{}{}",
            wrapped(args, api_text, ["<", ">"]),
            null(nullable)
        ),
        api::Type::Primitive(name) => name.to_string(),
        api::Type::Array { element, nullable } => {
            format!("{}[]{}", api_text(element), null(nullable))
        }
        api::Type::Wildcard { bound: None } => "?".into(),
        api::Type::Wildcard {
            bound: Some((direction, ty)),
        } => format!("? {} {}", direction.as_str(), api_text(ty)),
        api::Type::Intersection(types) => list(types, api_text, " & "),
        api::Type::Function {
            receiver,
            params,
            ret,
            suspend,
            kind,
            nullable,
        } => {
            assert_eq!(*kind, api::FunctionKind::Function);
            format!(
                "({}{}({})->{}){}",
                if *suspend { "suspend " } else { "" },
                receiver
                    .as_ref()
                    .map_or(String::new(), |ty| format!("{}.", api_text(ty))),
                list(params, api_text, ", "),
                api_text(ret),
                null(nullable)
            )
        }
        api::Type::Other => "other".into(),
    }
}

fn optional_text(ty: Option<&api::Type>) -> String {
    ty.map_or("-".into(), api_text)
}

/// The text of an annotation value: a string in quotes, a class as Java's
/// class literal, and an enum constant by its name.
pub fn value_text(value: &api::AnnotationValue) -> String {
    match value {
        api::AnnotationValue::Bool(value) => value.to_string(),
        api::AnnotationValue::Str(value) => format!("{value:?}"),
        api::AnnotationValue::EnumConstant(name) => name.to_string(),
        api::AnnotationValue::Class(ty) => format!("{}.class", api_text(ty)),
        api::AnnotationValue::List(values) => format!("{{{}}}", list(values, value_text, ", ")),
        api::AnnotationValue::Annotation(annotation) => annotation_text(annotation),
        api::AnnotationValue::Other => "other".into(),
    }
}

/// `@written:qualified(element = value)`, `?` for a name nothing declares.
pub fn annotation_text(annotation: &api::AnnotationDecl) -> String {
    format!(
        "@{}:{}{}",
        annotation.name,
        annotation.qualified_name.as_deref().unwrap_or("?"),
        wrapped(
            &annotation.values,
            |(key, value)| format!("{key} = {}", value_text(value)),
            ["(", ")"]
        )
    )
}

fn api_params_text(params: &[api::ParamDecl]) -> String {
    format!(
        "({})",
        list(
            params,
            |p| format!("{}{} {}", prefix(&p.annotations), api_text(&p.ty), p.name),
            ", "
        )
    )
}

fn api_type_params_text(params: &[api::TypeParamDecl]) -> String {
    wrapped(
        params,
        |p| {
            if p.bounds.is_empty() {
                p.name.to_string()
            } else {
                format!("{}: {}", p.name, list(&p.bounds, api_text, " & "))
            }
        },
        ["<", ">"],
    )
}

fn prefix(annotations: &[api::AnnotationDecl]) -> String {
    list(annotations, |a| annotation_text(a) + " ", "")
}

fn words(modifiers: &[smol_str::SmolStr]) -> String {
    wrapped(modifiers, ToString::to_string, [" [", "]"])
}

/// The header of a class of the extension model: its annotations, access,
/// modality, kind, package, name, modifiers and supertypes.
pub fn head_text(class: &api::ClassDecl) -> String {
    format!(
        "{}{} {} {} {}/{}{}{}{}",
        prefix(&class.annotations),
        class.access.as_str(),
        class.modality.as_str(),
        class.kind.as_str(),
        class.package,
        list(
            class.enclosing.iter().chain([&class.name]),
            ToString::to_string,
            "."
        ),
        api_type_params_text(&class.type_params),
        words(&class.modifiers),
        list(
            class
                .superclass
                .iter()
                .map(|ty| ("extends", ty))
                .chain(class.interfaces.iter().map(|ty| ("implements", ty))),
            |(word, ty)| format!(" {word} {}", api_text(ty)),
            ""
        )
    )
}

/// One line for a member or top-level declaration of the extension model,
/// its slot first when it has one.
pub fn declaration_text(declaration: &api::Declaration) -> String {
    match declaration {
        api::Declaration::Class(class) => head_text(class),
        api::Declaration::Field(f) => format!(
            "#{} field {}{} {} {}{}{}",
            f.slot,
            prefix(&f.annotations),
            f.access.as_str(),
            api_text(&f.ty),
            f.name,
            if f.has_initializer { " =" } else { "" },
            words(&f.modifiers)
        ),
        api::Declaration::Property(p) => format!(
            "#{} {} {}{} {} {}{}: {}{}{}",
            p.slot,
            if p.is_var { "var" } else { "val" },
            prefix(&p.annotations),
            p.access.as_str(),
            p.modality.as_str(),
            p.receiver
                .as_ref()
                .map_or(String::new(), |ty| api_text(ty) + "."),
            p.name,
            optional_text(p.ty.as_ref()),
            if p.has_initializer { " =" } else { "" },
            words(&p.modifiers)
        ),
        api::Declaration::Method(m) => format!(
            "#{} method {}{} {} {}{}{}{}: {}{}{}",
            m.slot,
            prefix(&m.annotations),
            m.access.as_str(),
            m.modality.as_str(),
            api_type_params_text(&m.type_params),
            m.receiver
                .as_ref()
                .map_or(String::new(), |ty| api_text(ty) + "."),
            m.name,
            api_params_text(&m.params),
            optional_text(m.returns.as_ref()),
            wrapped(&m.throws, api_text, [" throws ", ""]),
            words(&m.modifiers)
        ),
        api::Declaration::Constructor(c) => format!(
            "#{} constructor {}{} {}{}{}",
            c.slot,
            prefix(&c.annotations),
            c.access.as_str(),
            api_type_params_text(&c.type_params),
            api_params_text(&c.params),
            wrapped(&c.throws, api_text, [" throws ", ""])
        ),
        api::Declaration::Function(f) => format!(
            "function {}{} {}/{}{}{}{}: {}{}",
            prefix(&f.annotations),
            f.access.as_str(),
            f.package,
            api_type_params_text(&f.type_params),
            f.receiver
                .as_ref()
                .map_or(String::new(), |ty| api_text(ty) + "."),
            f.name,
            api_params_text(&f.params),
            optional_text(f.returns.as_ref()),
            words(&f.modifiers)
        ),
        api::Declaration::EnumConstant(c) => {
            format!("#{} constant {}{}", c.slot, prefix(&c.annotations), c.name)
        }
        api::Declaration::TypeAlias(a) => alias_text(a),
    }
}

pub fn alias_text(alias: &api::TypeAliasDecl) -> String {
    format!(
        "alias {}{} {}/{}{} = {}{}",
        prefix(&alias.annotations),
        alias.access.as_str(),
        alias.package,
        alias.name,
        api_type_params_text(&alias.type_params),
        api_text(&alias.aliased),
        words(&alias.modifiers)
    )
}

/// The lines of a class of the extension model: its header, its record
/// components, then its members by kind, each in the order of the model.
pub fn class_lines(class: &api::ClassDecl) -> Vec<String> {
    use api::Declaration as D;
    let mut lines = vec![head_text(class)];
    lines.extend(class.record_components.iter().map(|c| {
        format!(
            "component {}{} {}",
            prefix(&c.annotations),
            api_text(&c.ty),
            c.name
        )
    }));
    let members = class
        .fields
        .iter()
        .map(|f| D::Field(Box::new(f.clone())))
        .chain(
            class
                .properties
                .iter()
                .map(|p| D::Property(Box::new(p.clone()))),
        )
        .chain(
            class
                .constructors
                .iter()
                .map(|c| D::Constructor(Box::new(c.clone()))),
        )
        .chain(class.methods.iter().map(|m| D::Method(Box::new(m.clone()))));
    lines.extend(members.map(|member| declaration_text(&member)));
    lines.extend(
        class
            .nested
            .iter()
            .map(|n| format!("#{} {} {}", n.slot, n.kind.as_str(), n.name)),
    );
    lines
}

/// The identity of the class `path` of `package` that `file` declares.
pub fn source_type<'db>(db: &'db TestDb, file: FileId, package: &str, path: &str) -> TypeId<'db> {
    let path: Vec<&str> = path.split('.').collect();
    TypeId::new(
        db.db(),
        DeclOrigin::Source(file),
        FqName::from_segments(package, &path),
    )
}

/// The identity of the class `path` of `package` on the class path.
pub fn library_type<'db>(db: &'db TestDb, package: &str, path: &str) -> TypeId<'db> {
    let path: Vec<&str> = path.split('.').collect();
    TypeId::new(
        db.db(),
        DeclOrigin::Bytecode,
        FqName::from_segments(package, &path),
    )
}

/// The model of the class `path` of `package` in `file`, as `file` sees it.
pub fn source_class(db: &TestDb, file: FileId, package: &str, path: &str) -> api::ClassDecl {
    vlie_extension_declarations::class_declaration(
        db.db(),
        ClassViewKey::of_file(db.db(), file),
        source_type(db, file, package, path),
    )
    .unwrap_or_else(|| panic!("no class {package}.{path}"))
}

/// The jar built from the sources in `fixtures/library-kinds`.
pub fn library_kinds() -> JarEntry {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/library-kinds.jar");
    jar_entry(path)
}

pub fn jar_entry(path: PathBuf) -> JarEntry {
    let hash = *vlie_runtime::hash_archive(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        .as_bytes();
    JarEntry::new(path, hash)
}

/// A jar `name` in `dir` with `entries`.
pub fn jar(dir: &Path, name: &str, entries: &[(&str, &[u8])]) -> JarEntry {
    let path = dir.join(name);
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (entry, bytes) in entries {
        writer
            .start_file(*entry, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap();
    jar_entry(path)
}

/// Puts `jars` on the class path.
pub fn set_classpath(db: &mut TestDb, jars: Vec<JarEntry>) {
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars));
    db.db_mut().set_classpath(classpath);
}
