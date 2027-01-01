// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The declarations of the script API, and what is made of them.
//!
//! Each binding declares its names, signatures, types, descriptions, examples
//! and stability in a [`Type`] beside its Rust code. `api()`, the resource
//! `vlie://api`, the published reference and the hints of an error are all
//! made from those declarations, and the host reads a call's stability from
//! them (REQ-0795).

pub mod describe;
mod hint;
mod receiver;
mod reference;
mod value;

use vlie_extension_starlark::Stability;

pub(crate) use hint::hint;
pub(crate) use receiver::Me;
pub use reference::{reference, resource_text, wrap};
pub use value::globals;

/// The `mode`s of `vlie_eval` that allow a call. Staging calls allow only
/// `dry_run` and `commit`.
const MODES: &[&str] = &["read_only", "dry_run", "commit"];

/// The names `api` accepts beside a type's own.
const ALIASES: &[(&str, &str)] = &[("ws", "workspace"), ("ctx", "workspace")];

/// One value of the script API, or one area of calls.
#[derive(Debug)]
pub struct Type {
    /// The name `api` accepts and other declarations write.
    pub name: &'static str,
    /// One line.
    pub doc: &'static str,
    /// An expression that gives a value of the type, empty for an area of
    /// calls that is no value.
    pub example: &'static str,
    /// The type whose fields and methods this one has too.
    pub base: Option<&'static Type>,
    pub fields: &'static [Field],
    pub methods: &'static [Method],
}

/// One attribute of a value.
#[derive(Copy, Clone, Debug)]
pub struct Field {
    pub name: &'static str,
    /// A type expression, such as `list[TypeRef]` or `Location | None`.
    pub ty: &'static str,
    pub doc: &'static str,
    /// Whether a value of the type may lack the attribute.
    pub optional: bool,
    /// An expression that gives a value of the attribute, empty when reading
    /// it from the type's example does.
    pub example: &'static str,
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
pub struct Method {
    pub name: &'static str,
    pub params: &'static [Param],
    /// A type expression.
    pub returns: &'static str,
    pub doc: &'static str,
    /// What makes the call fail.
    pub errors: &'static [&'static str],
    /// What bounds its answer.
    pub limits: &'static str,
    pub stability: Stability,
    pub example: &'static str,
}

/// How a script may give a parameter.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pass {
    /// By its place alone.
    Positional,
    /// By its place or its name.
    Either,
    /// By its name alone.
    Named,
}

/// One parameter of a call.
#[derive(Copy, Clone, Debug)]
pub struct Param {
    pub name: &'static str,
    /// A type expression.
    pub ty: &'static str,
    /// The default as a script writes it, `None` for a required parameter.
    pub default: Option<&'static str>,
    pub passed: Pass,
    pub doc: &'static str,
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
pub const TYPES: &[&Type] = &[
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
pub const GLOBAL_AREA: &str = "global";

