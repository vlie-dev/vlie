// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The JVM projection of Kotlin declarations (ADR-0439): the names under
//! which Java code sees each one.
//!
//! Find references on a Kotlin declaration searches every projected name, so
//! a Java call to `getName()` or `FooKt.helper()` is found (REQ-9905). The
//! projection follows the Kotlin compiler's JVM naming rules for source
//! declarations; a library declaration's names come from its `@Metadata`,
//! which records them directly.
//!
//! `internal` members get a module suffix on the JVM (`getName$core`), which
//! Java projection adds when the owning compilation supplies its module name.
//! Navigation and rename read the names computed by Java projection.

use smol_str::{SmolStr, format_smolstr};
use unicode_general_category::{GeneralCategory, get_general_category};

use crate::{Annotation, ClassItem, ClassKind, FunctionItem, Item, ItemTree, PropertyItem};
use crate::{Modifiers, Visibility};

/// What a projected name names on the JVM.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum JvmNameKind {
    /// The file facade class holding a file's top-level declarations.
    FacadeClass,
    /// A property's getter.
    Getter,
    /// A property's setter.
    Setter,
    /// A field Java reads directly: a `@JvmField`, `const` or `lateinit`
    /// property's backing field.
    Field,
    /// A function.
    Method,
    /// The static field holding a companion object, named after it.
    CompanionField,
    /// The static `INSTANCE` field of an object.
    InstanceField,
}

/// One name under which Java sees a Kotlin declaration.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct JvmName {
    /// What the name names.
    pub kind: JvmNameKind,
    /// The name as Java writes it.
    pub name: SmolStr,
    /// Whether Java reaches it statically on the enclosing class, as for a
    /// top-level declaration, `@JvmStatic`, `const` or a companion's field.
    pub is_static: bool,
    /// Whether `@JvmName` or `@file:JvmName` fixed the name, so a rename of
    /// the Kotlin declaration leaves it as written.
    pub pinned: bool,
    /// JVM signature hash and module suffix retained when the source name changes.
    pub suffix: SmolStr,
}

impl JvmName {
    fn new(kind: JvmNameKind, name: impl Into<SmolStr>, is_static: bool, pinned: bool) -> Self {
        JvmName {
            kind,
            name: name.into(),
            is_static,
            pinned,
            suffix: SmolStr::default(),
        }
    }
}

/// Normalize a Kotlin JVM module name using kotlinc's identifier rule.
/// Unicode letters, ASCII digits and underscores survive; other characters
/// become underscores (including non-ASCII digits and combining marks).
pub(super) fn normalize_module_name(module: &str) -> SmolStr {
    module
        .chars()
        .map(|c| {
            if c.is_ascii_digit()
                || c == '_'
                || matches!(
                    get_general_category(c),
                    GeneralCategory::UppercaseLetter
                        | GeneralCategory::LowercaseLetter
                        | GeneralCategory::TitlecaseLetter
                        | GeneralCategory::ModifierLetter
                        | GeneralCategory::OtherLetter
                )
            {
                c
            } else {
                '_'
            }
        })
        .collect::<String>()
        .into()
}

/// Apply the JVM mangling of a member's name. A value-class signature hash
/// precedes the internal module suffix, and an explicit JVM name replaces both.
pub(super) fn mangle(jvm: &mut JvmName, hash: Option<&str>, module: Option<&str>) {
    if jvm.pinned {
        return;
    }
    if let Some(hash) = hash {
        jvm.suffix = format_smolstr!("-{hash}");
    }
    if let Some(module) = module.filter(|m| !m.is_empty()) {
        jvm.suffix = format_smolstr!("{}${module}", jvm.suffix);
    }
    if !jvm.suffix.is_empty() {
        jvm.name = format_smolstr!("{}{}", jvm.name, jvm.suffix);
    }
}

/// The module suffix of a non-top-level internal declaration. Published API
/// members retain their accessible base name, and a missing or empty module
/// yields no suffix.
pub(super) fn internal_module_suffix<'a>(
    module: Option<&'a str>,
    container: Container,
    visibility: Visibility,
    published_api: bool,
) -> Option<&'a str> {
    module.filter(|m| {
        !m.is_empty()
            && container != Container::TopLevel
            && visibility == Visibility::Internal
            && !published_api
    })
}

/// Whether `name` applies to `property`'s getter (`setter == false`) or
/// setter (`setter == true`), via an untargeted property annotation, a
/// `@get:` / `@set:` use-site target, or an annotation directly on the
/// explicit accessor.
pub(crate) fn property_accessor_has(property: &PropertyItem, setter: bool, name: &str) -> bool {
    let target = if setter { "set" } else { "get" };
    property
        .annotations
        .iter()
        .any(|a| a.simple_name_is(name) && (a.use_site.is_none() || a.targets(target)))
        || property
            .accessors
            .iter()
            .find(|a| a.setter == setter)
            .is_some_and(|a| a.annotations.iter().any(|ann| ann.simple_name_is(name)))
}

/// Whether `name` applies to `property`'s backing field via an untargeted
/// property annotation or `@field:`.
pub(crate) fn property_field_has(property: &PropertyItem, name: &str) -> bool {
    property
        .annotations
        .iter()
        .any(|a| a.simple_name_is(name) && (a.use_site.is_none() || a.targets("field")))
}

/// Where a declaration sits, which decides how Java reaches it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Container {
    /// A top-level declaration, a static member of the file facade.
    TopLevel,
    /// A member of a class or interface.
    Class,
    /// A member of an `object`, reached through `INSTANCE`.
    Object,
    /// A member of a companion object, reached through the companion field.
    Companion,
}

/// The JVM facade class simple name for a Kotlin file named `file_name`
/// (`FooKt` for `Foo.kt`, or the name given by `@file:JvmName`), regardless of
/// whether the file currently declares any top-level members.
pub fn file_facade_class_name(file_annotations: &[Annotation], file_name: &str) -> SmolStr {
    if let Some(name) = jvm_name(file_annotations) {
        return name;
    }
    default_facade_class_name(file_name)
}

/// Archived-tree counterpart of [`file_facade_class_name`], reading stored
/// file annotations in place without deserializing the whole item tree.
pub(crate) fn archived_file_facade_class_name(
    file_annotations: &[crate::item_tree::ArchivedAnnotation],
    file_name: &str,
) -> SmolStr {
    if let Some(name) = file_annotations
        .iter()
        .find(|a| {
            a.name.as_str() == "JvmName" && a.use_site.as_ref().is_none_or(|t| t.as_str() == "file")
        })
        .and_then(|a| a.arguments.first())
        .and_then(|arg| arg.string_value.as_ref())
        .map(|s| SmolStr::new(s.as_str()))
    {
        return name;
    }
    default_facade_class_name(file_name)
}

fn default_facade_class_name(file_name: &str) -> SmolStr {
    let stem = file_name.strip_suffix(".kt").unwrap_or(file_name);
    let mut name: String = stem
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if name.starts_with(|c: char| c.is_numeric()) {
        name.insert(0, '_');
    }
    capitalize_ascii(&mut name);
    name.push_str("Kt");
    SmolStr::from(name)
}

/// The facade class of a Kotlin file named `file_name`, such as `FooKt` for
/// `Foo.kt`, or the name `@file:JvmName` gives. `None` when the file has no
/// top-level function or property, because then the compiler emits no facade.
pub fn facade_class(tree: &ItemTree, file_name: &str) -> Option<JvmName> {
    let has_members = tree
        .items
        .iter()
        .any(|item| matches!(item, Item::Function(_) | Item::Property(_)));
    if !has_members {
        return None;
    }
    let explicit = jvm_name(&tree.file_annotations).is_some();
    let name = file_facade_class_name(&tree.file_annotations, file_name);
    Some(JvmName::new(JvmNameKind::FacadeClass, name, true, explicit))
}

/// The JVM names of a source property in `container`.
///
/// A private property with default accessors gets none, because the compiler
/// reads its field directly and Java can't see it.
pub fn property(property: &PropertyItem, container: Container) -> Vec<JvmName> {
    let annotations = &property.annotations;
    let is_const = property.modifiers.contains(Modifiers::CONST);
    let is_lateinit = property.modifiers.contains(Modifiers::LATEINIT);
    let jvm_field = property_field_has(property, "JvmField");
    let field_is_static = matches!(container, Container::TopLevel | Container::Object)
        || (container == Container::Companion && (is_const || jvm_field || is_lateinit));

    if is_const || jvm_field {
        return vec![JvmName::new(
            JvmNameKind::Field,
            property.name.as_str(),
            field_is_static || is_const,
            false,
        )];
    }
    if property.visibility == Visibility::Private {
        return Vec::new();
    }

    let getter_static =
        container == Container::TopLevel || property_accessor_has(property, false, "JvmStatic");
    let setter_static =
        container == Container::TopLevel || property_accessor_has(property, true, "JvmStatic");
    let mut names = Vec::new();
    let getter = targeted_jvm_name(annotations, "get").or_else(|| {
        property
            .accessors
            .iter()
            .find(|a| !a.setter)
            .and_then(|a| jvm_name(&a.annotations))
    });
    let pinned = getter.is_some();
    names.push(JvmName::new(
        JvmNameKind::Getter,
        getter.unwrap_or_else(|| getter_name(property.name.as_str()).into()),
        getter_static,
        pinned,
    ));
    if property.is_var && property.setter_visibility != Some(Visibility::Private) {
        let setter = targeted_jvm_name(annotations, "set").or_else(|| {
            property
                .accessors
                .iter()
                .find(|a| a.setter)
                .and_then(|a| jvm_name(&a.annotations))
        });
        let pinned = setter.is_some();
        names.push(JvmName::new(
            JvmNameKind::Setter,
            setter.unwrap_or_else(|| setter_name(property.name.as_str()).into()),
            setter_static,
            pinned,
        ));
    }
    if is_lateinit {
        names.push(JvmName::new(
            JvmNameKind::Field,
            property.name.as_str(),
            field_is_static,
            false,
        ));
    }
    names
}

/// The JVM names of a source function in `container`.
pub fn function(function: &FunctionItem, container: Container) -> Vec<JvmName> {
    if function.visibility == Visibility::Private && container != Container::TopLevel {
        return Vec::new();
    }
    let pinned = jvm_name(&function.annotations);
    let is_static = container == Container::TopLevel
        || function
            .annotations
            .iter()
            .any(|a| a.simple_name_is("JvmStatic"));
    let is_pinned = pinned.is_some();
    vec![JvmName::new(
        JvmNameKind::Method,
        pinned.unwrap_or_else(|| function.name.as_str().into()),
        is_static,
        is_pinned,
    )]
}

/// The JVM names a class declaration adds to its enclosing scope: an
/// object's `INSTANCE` field, and a companion object's field in the outer
/// class.
pub fn class(class: &ClassItem) -> Vec<JvmName> {
    match class.kind {
        ClassKind::Object => vec![JvmName::new(
            JvmNameKind::InstanceField,
            "INSTANCE",
            true,
            false,
        )],
        ClassKind::CompanionObject => {
            let name = class.name.as_ref().map_or("Companion", |n| n.as_str());
            vec![JvmName::new(JvmNameKind::CompanionField, name, true, false)]
        }
        _ => Vec::new(),
    }
}

/// The JVM names of a library property, as its `@Metadata` records them.
pub fn library_property(
    getter: Option<&str>,
    setter: Option<&str>,
    backing_field: Option<&str>,
    is_static: bool,
) -> Vec<JvmName> {
    let mut names = Vec::new();
    if let Some(getter) = getter {
        names.push(JvmName::new(JvmNameKind::Getter, getter, is_static, true));
    }
    if let Some(setter) = setter {
        names.push(JvmName::new(JvmNameKind::Setter, setter, is_static, true));
    }
    if let Some(field) = backing_field {
        names.push(JvmName::new(JvmNameKind::Field, field, is_static, true));
    }
    names
}

/// The getter name the compiler gives property `name`: `isOpen` stays
/// `isOpen`, and any other `name` becomes `getName`.
pub fn getter_name(name: &str) -> String {
    if starts_with_is(name) {
        return name.to_owned();
    }
    let mut capitalized = name.to_owned();
    capitalize_ascii(&mut capitalized);
    format!("get{capitalized}")
}

/// The setter name the compiler gives property `name`: `isOpen` becomes
/// `setOpen`, and any other `name` becomes `setName`.
pub fn setter_name(name: &str) -> String {
    let mut rest = if starts_with_is(name) {
        name[2..].to_owned()
    } else {
        name.to_owned()
    };
    capitalize_ascii(&mut rest);
    format!("set{rest}")
}

/// The property Kotlin reads the Java getter `method` as (REQ-9917), or
/// `None` for a method name that isn't a getter's: `getName` is `name`,
/// `getURL` is `url` and `getHTMLText` is `htmlText`, and `isOpen` stays
/// `isOpen`.
///
/// The prefix must be followed by a character that isn't an ASCII lowercase
/// letter, so `getaway` names no property. After `get`, kotlinc lowercases
/// the leading run of ASCII capitals, all but the last when a lowercase
/// letter follows it, because that capital starts the next word.
pub fn kotlin_property_of_java_getter(method: &str) -> Option<String> {
    if let Some(rest) = accessor_rest(method, "get") {
        return Some(decapitalize_leading_capitals(rest));
    }
    accessor_rest(method, "is").map(|_| method.to_owned())
}

/// The setter Kotlin pairs with the Java getter `method`, `setName` for
/// `getName` and `setOpen` for `isOpen`, or `None` for a method name that
/// isn't a getter's.
pub fn setter_of_java_getter(method: &str) -> Option<String> {
    accessor_rest(method, "get")
        .or_else(|| accessor_rest(method, "is"))
        .map(|rest| format!("set{rest}"))
}

/// The properties a Kotlin assignment can name the Java setter `method` by:
/// `name` for `setName`, whose getter is `getName`, and `isName` where the
/// getter is `isName`. Empty for a method name that isn't a setter's.
pub fn kotlin_properties_of_java_setter(method: &str) -> Vec<String> {
    accessor_rest(method, "set").map_or_else(Vec::new, |rest| {
        vec![decapitalize_leading_capitals(rest), format!("is{rest}")]
    })
}

/// What follows the accessor prefix `prefix` of `method`, when a character
/// that isn't an ASCII lowercase letter starts it.
fn accessor_rest<'a>(method: &'a str, prefix: &str) -> Option<&'a str> {
    method
        .strip_prefix(prefix)
        .filter(|rest| rest.chars().next().is_some_and(|c| !c.is_ascii_lowercase()))
}

/// `name` with its leading run of ASCII capitals lowercased, keeping the
/// last capital of a run a lowercase letter follows: `URL` is `url`, `URLs`
/// is `urLs`, `HTMLText` is `htmlText` and `Name` is `name`.
fn decapitalize_leading_capitals(name: &str) -> String {
    let run = name.bytes().take_while(u8::is_ascii_uppercase).count();
    let lowered = if run > 1 && run < name.len() {
        run - 1
    } else {
        run
    };
    let mut decapitalized = name.to_owned();
    decapitalized[..lowered].make_ascii_lowercase();
    decapitalized
}

/// Whether `name` is an `is` name in the JVM accessor sense: `is` followed by
/// a character that isn't a lowercase letter.
fn starts_with_is(name: &str) -> bool {
    name.strip_prefix("is")
        .and_then(|rest| rest.chars().next())
        .is_some_and(|c| !c.is_ascii_lowercase())
}

fn capitalize_ascii(name: &mut str) {
    if let Some(first) = name.get_mut(..1) {
        first.make_ascii_uppercase();
    }
}

/// The name a `@JvmName` with no use-site target gives.
fn jvm_name(annotations: &[Annotation]) -> Option<SmolStr> {
    annotations
        .iter()
        .find(|a| a.simple_name_is("JvmName") && (a.use_site.is_none() || a.targets("file")))
        .and_then(|a| a.first_string_arg())
        .map(SmolStr::from)
}

/// The name `@<target>:JvmName` gives an accessor.
fn targeted_jvm_name(annotations: &[Annotation], target: &str) -> Option<SmolStr> {
    annotations
        .iter()
        .find(|a| a.simple_name_is("JvmName") && a.targets(target))
        .and_then(|a| a.first_string_arg())
        .map(SmolStr::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MemberItem, extract_item_tree};
    use vlie_common::{FileId, Language};

    fn tree(source: &str) -> ItemTree {
        use vlie_parser::AstNode;
        let parse = vlie_parser::parse_kotlin(source, vlie_parser::ParseMode::Diet);
        let root = parse.tree().syntax().clone();
        extract_item_tree(FileId::new(0), &root, Language::Kotlin)
    }

    fn names(names: &[JvmName]) -> Vec<&str> {
        names.iter().map(|n| n.name.as_str()).collect()
    }

    fn top_property(tree: &ItemTree, wanted: &str) -> PropertyItem {
        tree.items
            .iter()
            .find_map(|item| match item {
                Item::Property(p) if p.name.as_str() == wanted => Some(p.clone()),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn module_names_follow_kotlinc_normalization() {
        assert_eq!(normalize_module_name("core-lib.é$foo"), "core_lib_é_foo");
        assert_eq!(normalize_module_name("9-é²٢中𐐀́"), "9_é__中𐐀_");
    }

    #[test]
    fn accessor_names_follow_the_compiler_rules() {
        assert_eq!(getter_name("name"), "getName");
        assert_eq!(setter_name("name"), "setName");
        assert_eq!(getter_name("isOpen"), "isOpen");
        assert_eq!(setter_name("isOpen"), "setOpen");
        assert_eq!(getter_name("island"), "getIsland");
        assert_eq!(setter_name("island"), "setIsland");
    }

    /// REQ-9917: the property names kotlinc gives Java getters.
    #[test]
    fn java_getters_read_as_kotlins_property_names() {
        let cases = [
            ("getName", Some("name")),
            ("setName", None),
            ("getX", Some("x")),
            ("getURL", Some("url")),
            ("getURLs", Some("urLs")),
            ("getHTMLText", Some("htmlText")),
            ("get_foo", Some("_foo")),
            ("getÄpfel", Some("Äpfel")),
            ("isOpen", Some("isOpen")),
            ("isOK", Some("isOK")),
            ("getaway", None),
            ("island", None),
            ("get", None),
            ("fetch", None),
        ];
        for (method, property) in cases {
            assert_eq!(
                kotlin_property_of_java_getter(method).as_deref(),
                property,
                "{method}"
            );
        }
    }

    /// REQ-9971: the setter kotlinc pairs with a getter, and the properties
    /// an assignment names it by.
    #[test]
    fn java_setters_pair_with_their_getters() {
        for (getter, setter) in [
            ("getName", Some("setName")),
            ("getURL", Some("setURL")),
            ("isOpen", Some("setOpen")),
            ("setName", None),
            ("island", None),
        ] {
            assert_eq!(setter_of_java_getter(getter).as_deref(), setter, "{getter}");
        }
        assert_eq!(kotlin_properties_of_java_setter("setURL"), ["url", "isURL"]);
        assert_eq!(
            kotlin_properties_of_java_setter("setOpen"),
            ["open", "isOpen"]
        );
        assert!(kotlin_properties_of_java_setter("getName").is_empty());
        assert!(kotlin_properties_of_java_setter("setup").is_empty());
    }

    #[test]
    fn a_file_with_top_level_members_has_a_facade() {
        let plain = tree("package p\nfun helper() {}\n");
        assert_eq!(
            facade_class(&plain, "string-utils.kt").unwrap().name,
            "String_utilsKt"
        );

        let named = tree("@file:JvmName(\"Strings\")\npackage p\nfun helper() {}\n");
        let facade = facade_class(&named, "StringUtils.kt").unwrap();
        assert_eq!((facade.name.as_str(), facade.pinned), ("Strings", true));

        assert!(facade_class(&tree("package p\nclass A\n"), "A.kt").is_none());
    }

    /// REQ-9905: a property is found under its accessor names, and
    /// `@get:JvmName` pins the getter.
    #[test]
    fn a_property_projects_its_accessors() {
        let t = tree(
            "var title: String = \"\"\n\
             @get:JvmName(\"heading\") val caption: String = \"\"\n\
             private val hidden = 1\n\
             const val LIMIT = 3\n",
        );
        assert_eq!(
            names(&property(&top_property(&t, "title"), Container::TopLevel)),
            ["getTitle", "setTitle"]
        );
        let caption = property(&top_property(&t, "caption"), Container::TopLevel);
        assert_eq!(names(&caption), ["heading"]);
        assert!(caption[0].pinned);
        assert!(property(&top_property(&t, "hidden"), Container::TopLevel).is_empty());
        let limit = property(&top_property(&t, "LIMIT"), Container::TopLevel);
        assert_eq!(limit[0].kind, JvmNameKind::Field);
    }

    #[test]
    fn function_projects_as_method_kind() {
        let t = tree("@JvmOverloads fun f(a: Int, b: Int = 1, c: Int = 2) {}\n");
        let Item::Function(f) = &t.items[0] else {
            panic!("expected a function");
        };
        let projected = function(f, Container::TopLevel);
        assert_eq!(projected[0].kind, JvmNameKind::Method);
        assert_eq!(projected[0].name, "f");
        assert!(projected[0].is_static);
    }

    #[test]
    fn empty_module_name_emits_no_suffix_and_digit_facade_gets_underscore() {
        let mut jvm = JvmName::new(JvmNameKind::Method, "foo", false, false);
        mangle(&mut jvm, None, Some(""));
        assert_eq!(jvm.name, "foo");
        assert!(jvm.suffix.is_empty());
        assert_eq!(
            internal_module_suffix(Some(""), Container::Class, Visibility::Internal, false),
            None
        );

        let plain = tree("fun helper() {}\n");
        assert_eq!(facade_class(&plain, "123.kt").unwrap().name, "_123Kt");
        assert_eq!(
            file_facade_class_name(&[], "1foo-bar.kt"),
            "_1foo_barKt"
        );
    }

    #[test]
    fn companion_lateinit_and_use_site_jvm_static_targets() {
        let t = tree(
            "class A { companion object {\n\
                 lateinit var late: String\n\
                 @get:JvmStatic var onlyGet: Int = 1\n\
                 @set:JvmStatic var onlySet: Int = 1\n\
                 var explicitGet: Int = 1\n\
                     @JvmStatic get() = field\n\
             } }\n",
        );
        let Item::Class(outer) = &t.items[0] else {
            panic!("expected a class");
        };
        let companion = outer
            .members
            .iter()
            .find_map(|m| match m {
                MemberItem::Nested(c) if c.kind == ClassKind::CompanionObject => Some(c),
                _ => None,
            })
            .unwrap();
        let prop = |wanted: &str| {
            companion
                .members
                .iter()
                .find_map(|m| match m {
                    MemberItem::Property(p) if p.name.as_str() == wanted => Some(p),
                    _ => None,
                })
                .unwrap()
        };

        let late = property(prop("late"), Container::Companion);
        let late_field = late.iter().find(|n| n.kind == JvmNameKind::Field).unwrap();
        assert!(late_field.is_static);

        let only_get = property(prop("onlyGet"), Container::Companion);
        assert!(
            only_get
                .iter()
                .find(|n| n.kind == JvmNameKind::Getter)
                .unwrap()
                .is_static
        );
        assert!(
            !only_get
                .iter()
                .find(|n| n.kind == JvmNameKind::Setter)
                .unwrap()
                .is_static
        );

        let only_set = property(prop("onlySet"), Container::Companion);
        assert!(
            !only_set
                .iter()
                .find(|n| n.kind == JvmNameKind::Getter)
                .unwrap()
                .is_static
        );
        assert!(
            only_set
                .iter()
                .find(|n| n.kind == JvmNameKind::Setter)
                .unwrap()
                .is_static
        );

        let explicit_get = property(prop("explicitGet"), Container::Companion);
        assert!(
            explicit_get
                .iter()
                .find(|n| n.kind == JvmNameKind::Getter)
                .unwrap()
                .is_static
        );
        assert!(
            !explicit_get
                .iter()
                .find(|n| n.kind == JvmNameKind::Setter)
                .unwrap()
                .is_static
        );
    }

    #[test]
    fn a_companion_member_is_static_only_with_jvm_static() {
        let t =
            tree("class A { companion object { @JvmStatic fun make() = A(); fun plain() = 1 } }\n");
        let Item::Class(outer) = &t.items[0] else {
            panic!("expected a class");
        };
        let companion = outer
            .members
            .iter()
            .find_map(|m| match m {
                MemberItem::Nested(c) if c.kind == ClassKind::CompanionObject => Some(c),
                _ => None,
            })
            .unwrap();
        assert_eq!(names(&class(companion)), ["Companion"]);
        let statics: Vec<bool> = companion
            .members
            .iter()
            .filter_map(|m| match m {
                MemberItem::Method(f) => Some(function(f, Container::Companion)[0].is_static),
                _ => None,
            })
            .collect();
        assert_eq!(statics, [true, false]);
    }
}
