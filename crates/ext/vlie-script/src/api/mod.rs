// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The declarations of the script API, and what is made of them.
//!
//! Each binding declares its names, signatures, types, descriptions, examples
//! and stability in a [`Type`] beside its Rust code. `api()`, the resource
//! `vlie://api`, the published reference and the hints of an error are all
//! made from those declarations, and the host reads a call's stability from
//! them (REQ-0795).

mod describe;
mod hint;
mod receiver;
mod reference;
mod value;

use vlie_extension_starlark::Stability;

pub(crate) use hint::hint;
pub(crate) use receiver::Me;
pub use reference::{reference, resource_text};
pub(crate) use value::globals;

/// The `mode`s of `vlie_eval` that allow a call. Staging calls allow only
/// `dry_run` and `commit`.
const MODES: &[&str] = &["read_only", "dry_run", "commit"];

/// The names `api` accepts beside a type's own.
const ALIASES: &[(&str, &str)] = &[("ws", "workspace"), ("ctx", "workspace")];

/// One value of the script API, or one area of calls.
#[derive(Debug)]
pub(crate) struct Type {
    /// The name `api` accepts and other declarations write.
    pub(crate) name: &'static str,
    /// One line.
    pub(crate) doc: &'static str,
    /// An expression that gives a value of the type, empty for an area of
    /// calls that is no value.
    pub(crate) example: &'static str,
    /// The type whose fields and methods this one has too.
    pub(crate) base: Option<&'static Type>,
    pub(crate) fields: &'static [Field],
    pub(crate) methods: &'static [Method],
}

/// One attribute of a value.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Field {
    pub(crate) name: &'static str,
    /// A type expression, such as `list[TypeRef]` or `Location | None`.
    pub(crate) ty: &'static str,
    pub(crate) doc: &'static str,
    /// Whether a value of the type may lack the attribute.
    pub(crate) optional: bool,
    /// An expression that gives a value of the attribute, empty when reading
    /// it from the type's example does.
    pub(crate) example: &'static str,
}

impl Field {
    /// The field with an example of its own, for one the type's lacks.
    pub(crate) const fn shown_by(mut self, example: &'static str) -> Field {
        self.example = example;
        self
    }
}

/// One call.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Method {
    pub(crate) name: &'static str,
    pub(crate) params: &'static [Param],
    /// A type expression.
    pub(crate) returns: &'static str,
    pub(crate) doc: &'static str,
    /// What makes the call fail.
    pub(crate) errors: &'static [&'static str],
    /// What bounds its answer.
    pub(crate) limits: &'static str,
    pub(crate) stability: Stability,
    pub(crate) example: &'static str,
}

/// How a script may give a parameter.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Pass {
    /// By its place alone.
    Positional,
    /// By its place or its name.
    Either,
    /// By its name alone.
    Named,
}

/// One parameter of a call.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Param {
    pub(crate) name: &'static str,
    /// A type expression.
    pub(crate) ty: &'static str,
    /// The default as a script writes it, `None` for a required parameter.
    pub(crate) default: Option<&'static str>,
    pub(crate) passed: Pass,
    pub(crate) doc: &'static str,
}

/// An attribute every value of its type has.
pub(crate) const fn field(name: &'static str, ty: &'static str, doc: &'static str) -> Field {
    Field {
        name,
        ty,
        doc,
        optional: false,
        example: "",
    }
}

/// An attribute only some values of its type have.
pub(crate) const fn sometimes(name: &'static str, ty: &'static str, doc: &'static str) -> Field {
    Field {
        name,
        ty,
        doc,
        optional: true,
        example: "",
    }
}

/// A type with fields alone.
pub(crate) const fn record(
    name: &'static str,
    doc: &'static str,
    example: &'static str,
    fields: &'static [Field],
) -> Type {
    Type {
        name,
        doc,
        example,
        base: None,
        fields,
        methods: &[],
    }
}

/// The bound of a paged answer, which every paged call takes.
pub(crate) const LIMIT: Param = Param {
    name: "limit",
    ty: "int",
    default: Some("1000"),
    passed: Pass::Named,
    doc: "The most items returned, at least 1; `total` still counts all of them.",
};

/// What bounds a call that answers with a `Page`.
pub(crate) const PAGED: &str = "At most `limit` items, with `total` and `truncated`; 100 ticks, \
                                and one per item returned.";

/// What bounds a call that answers with one value or a plain list.
pub(crate) const PLAIN: &str = "100 ticks, and one per item returned.";

/// Every declared type, in the order `api()` lists them.
pub(crate) const TYPES: &[&Type] = &[
    &crate::workspace::WORKSPACE,
    &crate::edits::EDITS,
    &crate::edits::tx::TX,
    &crate::file::FILE,
    &crate::declaration::schema::DECLARATION,
    &crate::syntax::NODE,
    &crate::diagnostic::DIAGNOSTIC,
    &crate::workspace::GLOBAL,
    &crate::arguments::ARG,
    &crate::declaration::schema::CLASS,
    &crate::declaration::schema::METHOD,
    &crate::declaration::schema::CONSTRUCTOR,
    &crate::declaration::schema::FIELD,
    &crate::declaration::schema::PROPERTY,
    &crate::declaration::schema::TYPE_ALIAS,
    &crate::declaration::schema::FUNCTION,
    &crate::declaration::schema::ENUM_CONSTANT,
    &crate::declaration::schema::PARAMETER,
    &crate::declaration::schema::TYPE_PARAMETER,
    &crate::declaration::schema::ANNOTATION,
    &crate::declaration::schema::IMPORT,
    &crate::declaration::schema::LOCAL,
    &crate::declaration::schema::TYPE_REF,
    &crate::place::LOCATION,
    &crate::place::RANGE,
    &crate::place::POSITION_TYPE,
    &crate::syntax::TEXT_RANGE,
    &crate::diagnostic::RELATED,
    &crate::paged::PAGE,
    &crate::declaration::schema::CALL,
    &crate::declaration::schema::REFERENCE,
    &crate::file::OUTLINE_ENTRY,
    &crate::file::COMPLETIONS,
    &crate::file::COMPLETION,
    &crate::file::FIX,
    &crate::workspace::RENAME_PREVIEW,
    &crate::workspace::TEXT_EDIT,
    &crate::workspace::FILE_MOVE,
    &crate::arguments::ARG_SPEC,
];

/// The names a type expression can write that are Starlark's own.
pub(crate) const BUILTINS: &[(&str, &str)] = &[
    ("str", "A Starlark string."),
    ("int", "A Starlark integer."),
    ("float", "A Starlark floating-point number."),
    ("bool", "`True` or `False`."),
    ("None", "The value `None`."),
    ("dict", "A Starlark dictionary."),
    ("list", "A Starlark list."),
    ("struct", "A struct; `dir()` gives the names of its fields."),
    ("tuple", "A Starlark tuple."),
    ("any", "A value of any type."),
];

/// The declared type `name` names, exactly or by an alias, else whatever its
/// case.
pub(crate) fn type_named(name: &str) -> Option<&'static Type> {
    let name = ALIASES
        .iter()
        .find(|(alias, _)| alias.eq_ignore_ascii_case(name))
        .map_or(name, |(_, full)| full);
    let found = TYPES.iter().find(|ty| ty.name == name);
    found
        .or_else(|| TYPES.iter().find(|ty| ty.name.eq_ignore_ascii_case(name)))
        .copied()
}

impl Type {
    /// Its own fields after those it has from its base, each name once.
    pub(crate) fn all_fields(&self) -> Vec<Field> {
        let mut fields: Vec<Field> = self.base.map_or_else(Vec::new, |base| base.fields.to_vec());
        for field in self.fields {
            if !fields.iter().any(|known| known.name == field.name) {
                fields.push(*field);
            }
        }
        fields
    }

    pub(crate) fn all_methods(&self) -> impl Iterator<Item = &'static Method> {
        let base = self.base.map_or(&[] as &[Method], |base| base.methods);
        base.iter().chain(self.methods)
    }

    pub(crate) fn method(&self, name: &str) -> Option<&'static Method> {
        self.all_methods().find(|method| method.name == name)
    }
}

/// The stability of the host call `name` names, `workspace.files`, or `None`
/// for a name that is no call.
pub(crate) fn stability(name: &str) -> Option<Stability> {
    let (owner, method) = name.split_once('.').unwrap_or((GLOBAL_AREA, name));
    Some(type_named(owner)?.method(method)?.stability)
}

/// The area of the calls that have no object.
pub(crate) const GLOBAL_AREA: &str = "global";

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use starlark::docs::{DocItem, DocMember, DocParam};
    use starlark::environment::{GlobalsBuilder, Methods, MethodsStatic};
    use starlark::typing::Ty;

    use super::{Method, Pass, TYPES, Type};

    /// Name, type where the binding has one, default and how it is given.
    type Signature = Vec<(String, Option<String>, Option<String>, Pass)>;

    fn declared(method: &Method) -> (String, Signature) {
        let params = method.params.iter().map(|p| {
            // The host unpacks these itself, so the binding has no type for
            // them; `a_parameter_takes_its_declared_type` calls each.
            let checked = match p.ty {
                "any" | "Location | tuple" | "Diagnostic" => None,
                "list[str]" => Some("list[str] | tuple[str, ...]"),
                "list[dict]" => Some("list | tuple"),
                "Declaration" => Some("declaration"),
                other => Some(other),
            };
            let default = p.default.map(str::to_owned);
            (
                p.name.to_owned(),
                checked.map(str::to_owned),
                default,
                p.passed,
            )
        });
        (method.name.to_owned(), params.collect())
    }

    fn bound(name: &str, member: &DocMember) -> Option<(String, Signature)> {
        let DocMember::Function(function) = member else {
            return None;
        };
        let params = &function.params;
        let param = |p: &DocParam, passed| {
            let ty = p.typ.to_string();
            let checked = (ty != "typing.Any").then_some(ty);
            (p.name.clone(), checked, p.default_value.clone(), passed)
        };
        let found = params
            .pos_only
            .iter()
            .map(|p| param(p, Pass::Positional))
            .chain(params.pos_or_named.iter().map(|p| param(p, Pass::Either)))
            .chain(params.named_only.iter().map(|p| param(p, Pass::Named)));
        Some((name.to_owned(), found.collect()))
    }

    fn check(ty: &Type, members: impl IntoIterator<Item = (String, DocMember)>) {
        let found: BTreeSet<(String, Signature)> = members
            .into_iter()
            .filter_map(|(name, member)| bound(&name, &member))
            .collect();
        let listed: BTreeSet<(String, Signature)> = ty.methods.iter().map(declared).collect();
        assert_eq!(found, listed, "{}", ty.name);
    }

    fn methods(methods: &'static Methods) -> Vec<(String, DocMember)> {
        methods
            .documentation(Ty::any())
            .members
            .into_iter()
            .collect()
    }

    fn globals(builder: GlobalsBuilder) -> Vec<(String, DocMember)> {
        let module = builder.build().documentation();
        let members = module.members.into_iter();
        members
            .filter_map(|(name, item)| match item {
                DocItem::Member(member) => Some((name, member)),
                _ => None,
            })
            .collect()
    }

    /// A binding with no declaration, or one that says another signature,
    /// has no description, types or example a script could read.
    #[test]
    fn every_binding_is_declared_with_its_signature() {
        static WORKSPACE: MethodsStatic =
            MethodsStatic::new("workspace", crate::workspace::workspace_methods);
        static FILE: MethodsStatic = MethodsStatic::new("file", crate::file::file_methods);
        static DECLARATION: MethodsStatic = MethodsStatic::new(
            "declaration",
            crate::declaration::methods::declaration_methods,
        );
        check(&crate::workspace::WORKSPACE, methods(WORKSPACE.methods()));
        check(&crate::file::FILE, methods(FILE.methods()));
        static EDITS: MethodsStatic = MethodsStatic::new("edits", crate::edits::edit_methods);
        check(&crate::edits::EDITS, methods(EDITS.methods()));
        static TX: MethodsStatic = MethodsStatic::new("tx", crate::edits::tx::tx_methods);
        check(&crate::edits::tx::TX, methods(TX.methods()));
        check(
            &crate::declaration::schema::DECLARATION,
            methods(DECLARATION.methods()),
        );
        let global = GlobalsBuilder::new()
            .with(crate::workspace::globals)
            .with(super::globals);
        check(&crate::workspace::GLOBAL, globals(global));
        let arg = GlobalsBuilder::new().with(crate::arguments::arg_types);
        check(&crate::arguments::ARG, globals(arg));
    }

    /// Each declaration says all a level of `api` shows of it.
    #[test]
    fn every_declaration_is_complete() {
        for ty in TYPES {
            assert!(!ty.doc.is_empty(), "{}", ty.name);
            let is_area = ty.name == super::GLOBAL_AREA || ty.name == "arg";
            assert!(is_area || !ty.example.is_empty(), "{}", ty.name);
            for field in ty.fields {
                assert!(!field.doc.is_empty(), "{}.{}", ty.name, field.name);
                assert!(!field.ty.is_empty(), "{}.{}", ty.name, field.name);
            }
            for method in ty.methods {
                let at = format!("{}.{}", ty.name, method.name);
                assert!(!method.doc.is_empty(), "{at}");
                assert!(!method.returns.is_empty(), "{at}");
                assert!(!method.limits.is_empty(), "{at}");
                assert!(!method.example.is_empty(), "{at}");
                for param in method.params {
                    assert!(!param.doc.is_empty(), "{at}({})", param.name);
                    assert!(!param.ty.is_empty(), "{at}({})", param.name);
                }
            }
        }
    }
}
