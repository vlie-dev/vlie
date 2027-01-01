// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Script binding declarations, API introspection, reference rendering and skill discovery.
//!
//! The single static catalog supplies stability, signatures, help, resources
//! and examples to the Starlark host. The binding-signature contract checks
//! every declared binding against its actual Starlark registration (REQ-0795).
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Every binding is declared with its signature, and each declaration is complete. | a pure data structure or algorithm | REQ-0795 | `tests/crates/vlie-script-tests/tests/it/ext_contracts/api_bindings.rs::every_binding_is_declared_with_its_signature` |
//! | `api` reaches every declaration, within its size bounds. | a pure data structure or algorithm | REQ-6231 | `tests/crates/vlie-script-tests/tests/it/api.rs::api_reaches_every_binding_and_type_within_its_bounds` |
//! | Every example runs and gives its declared type. | a pure data structure or algorithm | REQ-6231 | `tests/crates/vlie-script-tests/tests/it/api.rs::every_example_runs_and_gives_its_declared_type` |
//! | `api` handles nested unions, case-insensitive aliases, plain structs, and whole-word offline detection. | a pure data structure or algorithm | REQ-6231 | `tests/crates/vlie-script-tests/tests/it/api.rs::api_handles_nested_unions_case_insensitive_aliases_and_whole_word_offline_check` |
//! | Every declaration is complete. | a pure data structure or algorithm | REQ-0795 | `tests/crates/vlie-script-tests/tests/it/ext_contracts/api_bindings.rs::every_declaration_is_complete` |
//! | Paged script listings preserve bounds and handle past-end entries. | a pure data structure or algorithm | REQ-6231 | `tests/crates/vlie-script-tests/tests/it/ext_contracts/api_paging.rs::script_list_paging_handles_past_end_and_oversized_single_entry` |
//! | Reference wrapping keeps code spans whole. | a pure data structure or algorithm | REQ-6231 | `tests/crates/vlie-script-tests/tests/it/ext_contracts/reference_wrap.rs::a_wrapped_line_keeps_each_code_span_whole` |

pub mod descriptors;
pub mod describe;
mod hint;
mod packaged;
pub mod rank;
mod reference;
pub mod skills;

use vlie_extension_starlark::Stability;

pub use hint::hint;
pub use packaged::{PackagedScriptInfo, PackagedScripts, packaged_scripts};
pub use reference::{reference, resource_text, wrap};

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
    &crate::descriptors::workspace::WORKSPACE,
    &crate::descriptors::edits::EDITS,
    &crate::descriptors::transaction::TX,
    &crate::descriptors::file::FILE,
    &crate::descriptors::declaration::DECLARATION,
    &crate::descriptors::syntax::NODE,
    &crate::descriptors::diagnostic::DIAGNOSTIC,
    &crate::descriptors::workspace::GLOBAL,
    &crate::descriptors::arguments::ARG,
    &crate::descriptors::declaration::CLASS,
    &crate::descriptors::declaration::METHOD,
    &crate::descriptors::declaration::CONSTRUCTOR,
    &crate::descriptors::declaration::FIELD,
    &crate::descriptors::declaration::PROPERTY,
    &crate::descriptors::declaration::TYPE_ALIAS,
    &crate::descriptors::declaration::FUNCTION,
    &crate::descriptors::declaration::ENUM_CONSTANT,
    &crate::descriptors::declaration::PARAMETER,
    &crate::descriptors::declaration::TYPE_PARAMETER,
    &crate::descriptors::declaration::ANNOTATION,
    &crate::descriptors::declaration::IMPORT,
    &crate::descriptors::declaration::LOCAL,
    &crate::descriptors::declaration::TYPE_REF,
    &crate::descriptors::place::LOCATION,
    &crate::descriptors::place::RANGE,
    &crate::descriptors::place::POSITION_TYPE,
    &crate::descriptors::syntax::TEXT_RANGE,
    &crate::descriptors::diagnostic::RELATED,
    &crate::descriptors::paged::PAGE,
    &crate::descriptors::declaration::CALL,
    &crate::descriptors::declaration::REFERENCE,
    &crate::descriptors::file::OUTLINE_ENTRY,
    &crate::descriptors::file::COMPLETIONS,
    &crate::descriptors::file::COMPLETION,
    &crate::descriptors::file::FIX,
    &crate::descriptors::workspace::RENAME_PREVIEW,
    &crate::descriptors::workspace::TEXT_EDIT,
    &crate::descriptors::workspace::FILE_MOVE,
    &crate::descriptors::arguments::ARG_SPEC,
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
pub fn stability(name: &str) -> Option<Stability> {
    let (owner, method) = name.split_once('.').unwrap_or((GLOBAL_AREA, name));
    Some(type_named(owner)?.method(method)?.stability)
}

/// The area of the calls that have no object.
pub const GLOBAL_AREA: &str = "global";

