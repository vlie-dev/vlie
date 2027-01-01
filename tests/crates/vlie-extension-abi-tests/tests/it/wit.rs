// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `wit/vlie-ext.wit` checked against the Rust model (REQ-1432).
//!
//! Both sides are rendered as one line of text per type and compared. The
//! Rust side is read from the crate's model sources, so a new type, field,
//! or case on either side fails the test.
//!
//! The rendering applies the binding's rules: names in kebab case; a struct
//! as a record, a one-field tuple struct as an alias; an enum without
//! payloads as an enum, any other as a variant, whose cases with named
//! fields take a record `<case>-<enum>`; and, because WIT has no recursive
//! types, ids into an arena for the fields that would recurse.

use std::collections::BTreeMap;
use std::path::Path;

use vlie_extension_abi::API_VERSION;
use wit_parser::{Resolve, Type, TypeDefKind, TypeId, TypeOwner, WorldItem};

/// Sources that declare no type a pack sees: the crate root's siblings that
/// hold the host contract and the version rule.
const HOST_SOURCES: &[&str] = &["host.rs", "version.rs"];

/// The WIT types that encode recursion and the import results, with no Rust
/// counterpart.
const ENCODING: &[(&str, &str)] = &[
    (
        "arena",
        "record { types: list<type>, values: list<annotation-value>, members: list<member> }",
    ),
    ("type-id", "alias u32"),
    ("value-id", "alias u32"),
    ("member-id", "alias u32"),
    ("type-answer", "record { arena: arena, root: type-id }"),
    (
        "types-answer",
        "record { arena: arena, roots: list<type-id> }",
    ),
    (
        "annotations-answer",
        "record { arena: arena, annotations: list<annotation-decl> }",
    ),
];

/// The host functions a pack may import. Each is part of the reviewed host
/// surface (REQ-8815).
const IMPORTS: &[&str] = &[
    "annotations: func(declaration: node-id) -> option<annotations-answer>",
    "dependencies: func() -> option<list<dependency>>",
    "resolve-path: func(path: string) -> option<string>",
    "resolve: func(reference: node-id) -> option<string>",
    "supertypes: func(arena: arena, root: type-id) -> option<types-answer>",
    "type-of: func(expression: node-id) -> option<type-answer>",
];

fn wit() -> Resolve {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../wit/vlie-ext.wit");
    let mut resolve = Resolve::default();
    resolve.push_path(&path).expect("wit/vlie-ext.wit parses");
    resolve
}

#[test]
fn the_wit_types_mirror_the_rust_model() {
    let mut expected = rust_model();
    for (name, shape) in ENCODING {
        let replaced = expected.insert((*name).to_owned(), (*shape).to_owned());
        assert_eq!(
            replaced, None,
            "`{name}` is both a model and an encoding type"
        );
    }
    let actual = wit_types(&wit());

    let mut differences = Vec::new();
    for (name, shape) in &expected {
        match actual.get(name) {
            None => differences.push(format!("WIT lacks `{name}`: {shape}")),
            Some(found) if found != shape => differences.push(format!(
                "`{name}` differs:\n  Rust: {shape}\n  WIT:  {found}"
            )),
            Some(_) => {}
        }
    }
    for name in actual.keys().filter(|name| !expected.contains_key(*name)) {
        differences.push(format!("the Rust model lacks `{name}`"));
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

#[test]
fn the_wit_package_has_the_interface_version() {
    let resolve = wit();
    let names: Vec<String> = resolve
        .packages
        .iter()
        .map(|(_, package)| package.name.to_string())
        .collect();
    assert_eq!(names, [format!("vlie:ext@{API_VERSION}")]);
}

#[test]
fn the_world_imports_the_semantic_functions_and_exports_nothing() {
    let resolve = wit();
    let worlds: Vec<_> = resolve.worlds.iter().map(|(_, world)| world).collect();
    let [world] = worlds.as_slice() else {
        panic!("the package declares one world, not {}", worlds.len());
    };
    assert_eq!(world.name, "pack");
    assert!(world.exports.is_empty());

    let mut interfaces = Vec::new();
    let mut functions = Vec::new();
    for item in world.imports.values() {
        // A function or type written in the world itself would be part of the
        // host surface outside the two interfaces.
        let WorldItem::Interface { id, .. } = item else {
            panic!("`pack` imports interfaces only, not {item:?}");
        };
        let interface = &resolve.interfaces[*id];
        let interface_name = interface.name.as_deref().expect("a named interface");
        interfaces.push(interface_name);
        if interface_name == "types" {
            assert!(
                interface.functions.is_empty(),
                "`types` interface must declare no functions"
            );
        }
        for function in interface.functions.values() {
            assert_eq!(
                interface_name, "semantic",
                "function `{}` belongs to `{interface_name}`, not `semantic`",
                function.name
            );
            let params: Vec<String> = function
                .params
                .iter()
                .map(|param| format!("{}: {}", param.name, type_name(&resolve, param.ty)))
                .collect();
            let result = function
                .result
                .map(|ty| format!(" -> {}", type_name(&resolve, ty)))
                .unwrap_or_default();
            functions.push(format!(
                "{}: func({}){result}",
                function.name,
                params.join(", ")
            ));
        }
    }
    interfaces.sort_unstable();
    assert_eq!(interfaces, ["semantic", "types"]);
    // No interface is declared that the world leaves out.
    assert_eq!(resolve.interfaces.len(), interfaces.len());
    functions.sort();
    assert_eq!(functions, IMPORTS);
}

/// The answer wrapper records declared in `interface semantic`; every other
/// type belongs to `interface types`.
const SEMANTIC_TYPES: &[&str] = &["type-answer", "types-answer", "annotations-answer"];

/// Every type the WIT interfaces declare, by name.
fn wit_types(resolve: &Resolve) -> BTreeMap<String, String> {
    let mut types = BTreeMap::new();
    for (id, def) in resolve.types.iter() {
        let Some(name) = &def.name else {
            continue;
        };
        let TypeOwner::Interface(owner_id) = def.owner else {
            panic!("`{name}` is declared outside an interface");
        };
        // A `use` declares the same name again as an alias of the original.
        if let TypeDefKind::Type(Type::Id(target)) = def.kind
            && resolve.types[target].name.as_ref() == Some(name)
        {
            continue;
        }
        let expected_interface = if SEMANTIC_TYPES.contains(&name.as_str()) {
            "semantic"
        } else {
            "types"
        };
        assert_eq!(
            resolve.interfaces[owner_id].name.as_deref(),
            Some(expected_interface),
            "`{name}` must be declared in `interface {expected_interface}`"
        );
        let replaced = types.insert(name.clone(), shape(resolve, id));
        assert_eq!(replaced, None, "`{name}` is declared twice");
    }
    types
}

fn shape(resolve: &Resolve, id: TypeId) -> String {
    match &resolve.types[id].kind {
        TypeDefKind::Record(record) => braced(
            "record",
            record
                .fields
                .iter()
                .map(|field| format!("{}: {}", field.name, type_name(resolve, field.ty))),
        ),
        TypeDefKind::Enum(cases) => {
            braced("enum", cases.cases.iter().map(|case| case.name.clone()))
        }
        TypeDefKind::Variant(variant) => braced(
            "variant",
            variant.cases.iter().map(|case| match case.ty {
                Some(ty) => format!("{}({})", case.name, type_name(resolve, ty)),
                None => case.name.clone(),
            }),
        ),
        TypeDefKind::Type(target) => format!("alias {}", type_name(resolve, *target)),
        other => panic!("the check has no rendering for {other:?}"),
    }
}

fn type_name(resolve: &Resolve, ty: Type) -> String {
    let id = match ty {
        Type::Bool => return "bool".to_owned(),
        Type::U16 => return "u16".to_owned(),
        Type::U32 => return "u32".to_owned(),
        Type::S8 => return "s8".to_owned(),
        Type::S16 => return "s16".to_owned(),
        Type::S32 => return "s32".to_owned(),
        Type::S64 => return "s64".to_owned(),
        Type::F32 => return "f32".to_owned(),
        Type::F64 => return "f64".to_owned(),
        Type::String => return "string".to_owned(),
        Type::Id(id) => id,
        other => panic!("the check has no rendering for {other:?}"),
    };
    let def = &resolve.types[id];
    if let Some(name) = &def.name {
        return name.clone();
    }
    match &def.kind {
        TypeDefKind::List(item) => format!("list<{}>", type_name(resolve, *item)),
        TypeDefKind::Option(item) => format!("option<{}>", type_name(resolve, *item)),
        TypeDefKind::Tuple(tuple) => {
            let items: Vec<String> = tuple
                .types
                .iter()
                .map(|item| type_name(resolve, *item))
                .collect();
            format!("tuple<{}>", items.join(", "))
        }
        other => panic!("the check has no rendering for {other:?}"),
    }
}

fn braced(kind: &str, items: impl Iterator<Item = String>) -> String {
    format!("{kind} {{ {} }}", items.collect::<Vec<_>>().join(", "))
}

/// Every public struct and enum of the model sources, as its WIT binding.
fn rust_model() -> BTreeMap<String, String> {
    let src =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../crates/ext/vlie-extension-abi/src");
    let mut model = BTreeMap::new();
    for entry in std::fs::read_dir(src).expect("the crate has sources") {
        let path = entry.expect("a directory entry").path();
        let file = path.file_name().and_then(|name| name.to_str());
        if file.is_some_and(|file| HOST_SOURCES.contains(&file)) {
            continue;
        }
        assert!(
            path.is_file(),
            "the check reads no module directory: {path:?}"
        );
        let source = std::fs::read_to_string(&path).expect("a readable source");
        let parsed = syn::parse_file(&source).expect("a Rust source parses");
        for item in parsed.items {
            match item {
                syn::Item::Struct(item) if is_public(&item.vis) => bind_struct(&item, &mut model),
                syn::Item::Enum(item) if is_public(&item.vis) => bind_enum(&item, &mut model),
                // A model type declared any other way would escape the check.
                syn::Item::Union(_) | syn::Item::Type(_) | syn::Item::Mod(_) => {
                    let allowed = match &item {
                        syn::Item::Mod(module) => {
                            module.content.is_none() || is_cfg_test(&module.attrs)
                        }
                        _ => false,
                    };
                    assert!(
                        allowed,
                        "the check has no rendering for an item of {path:?}"
                    );
                }
                _ => {}
            }
        }
    }
    model
}

fn is_cfg_test(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("cfg")
            && attr
                .parse_args::<syn::Ident>()
                .is_ok_and(|ident| ident == "test")
    })
}

fn is_public(vis: &syn::Visibility) -> bool {
    matches!(vis, syn::Visibility::Public(_))
}

fn declare(model: &mut BTreeMap<String, String>, name: &str, shape: String) {
    let replaced = model.insert(name.to_owned(), shape);
    assert_eq!(replaced, None, "two Rust types bind to `{name}`");
}

fn bind_struct(item: &syn::ItemStruct, model: &mut BTreeMap<String, String>) {
    assert!(
        item.generics.params.is_empty(),
        "WIT model struct `{}` cannot have generic parameters",
        item.ident
    );
    let name = kebab(&item.ident.to_string());
    let shape = match &item.fields {
        syn::Fields::Named(fields) => record(&name, fields, true),
        syn::Fields::Unnamed(fields) if fields.unnamed.len() == 1 => {
            assert!(
                is_public(&fields.unnamed[0].vis),
                "WIT model tuple struct `{name}` field must be public"
            );
            format!("alias {}", bind_type(&fields.unnamed[0].ty))
        }
        _ => panic!("the check has no rendering for the struct `{name}`"),
    };
    declare(model, &name, shape);
}

fn record(name: &str, fields: &syn::FieldsNamed, check_vis: bool) -> String {
    braced(
        "record",
        fields.named.iter().map(|field| {
            let ident = field.ident.as_ref().expect("a named field").to_string();
            if check_vis {
                assert!(
                    is_public(&field.vis),
                    "WIT model field `{name}.{ident}` must be public"
                );
            }
            let field_name = kebab(&ident);
            let mut ty = bind_type(&field.ty);
            // The one recursion through a container of the model's own types.
            if name == "nested-class-out" && ty == "list<member>" {
                ty = "list<member-id>".to_owned();
            }
            format!("{field_name}: {ty}")
        }),
    )
}

fn bind_enum(item: &syn::ItemEnum, model: &mut BTreeMap<String, String>) {
    assert!(
        item.generics.params.is_empty(),
        "WIT model enum `{}` cannot have generic parameters",
        item.ident
    );
    let name = kebab(&item.ident.to_string());
    let unit_only = item
        .variants
        .iter()
        .all(|variant| matches!(variant.fields, syn::Fields::Unit));
    let cases: Vec<String> = item
        .variants
        .iter()
        .map(|variant| {
            let case = kebab(&variant.ident.to_string());
            match &variant.fields {
                syn::Fields::Unit => case,
                syn::Fields::Unnamed(fields) if fields.unnamed.len() == 1 => {
                    format!("{case}({})", bind_type(&fields.unnamed[0].ty))
                }
                syn::Fields::Named(fields) => {
                    let payload = format!("{case}-{name}");
                    declare(model, &payload, record(&payload, fields, false));
                    format!("{case}({payload})")
                }
                syn::Fields::Unnamed(_) => {
                    panic!("the check has no rendering for `{name}::{case}`")
                }
            }
        })
        .collect();
    let kind = if unit_only { "enum" } else { "variant" };
    declare(model, &name, braced(kind, cases.into_iter()));
}

fn bind_type(ty: &syn::Type) -> String {
    match ty {
        syn::Type::Tuple(tuple) => {
            let items: Vec<String> = tuple.elems.iter().map(bind_type).collect();
            format!("tuple<{}>", items.join(", "))
        }
        syn::Type::Path(path) => {
            let segment = path.path.segments.last().expect("a type has a name");
            let name = segment.ident.to_string();
            let argument = || match &segment.arguments {
                syn::PathArguments::AngleBracketed(arguments) => {
                    match arguments.args.first().expect("a type argument") {
                        syn::GenericArgument::Type(ty) => ty,
                        _ => panic!("`{name}` takes a type argument"),
                    }
                }
                _ => panic!("`{name}` takes a type argument"),
            };
            match name.as_str() {
                "bool" | "u16" | "u32" | "f32" | "f64" => name,
                "i8" => "s8".to_owned(),
                "i16" => "s16".to_owned(),
                "i32" => "s32".to_owned(),
                "i64" => "s64".to_owned(),
                "String" | "SmolStr" | "str" => "string".to_owned(),
                "Box" | "Arc" => bind_type(argument()),
                "Vec" => format!("list<{}>", bind_type(argument())),
                "Option" => format!("option<{}>", bind_type(argument())),
                "Type" => "type-id".to_owned(),
                "AnnotationValue" => "value-id".to_owned(),
                _ => kebab(&name),
            }
        }
        _ => panic!("the check has no rendering for a field's type"),
    }
}

/// `TypeParamDecl` as `type-param-decl`, `is_var` as `is-var`.
fn kebab(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c == '_' {
            out.push('-');
        } else if c.is_uppercase() {
            if !out.is_empty() {
                out.push('-');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}
