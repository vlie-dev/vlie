// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A script's arguments: one declaration, and the one check every surface
//! runs an invocation through (REQ-0789, SPC-0330).
//!
//! The manifest's `[script.args.<name>]` tables and a file's `ARGS`
//! dictionary both build an [`ArgSchema`]. The command line gives text and
//! MCP gives JSON; [`ArgSchema::from_text`] and [`ArgSchema::from_json`]
//! check either against the same types and give the same [`ArgValues`].

use smol_str::SmolStr;

/// The longest name an argument may have, which keeps a usage message and a
/// generated schema readable.
const MAX_NAME_CHARS: usize = 64;

/// Words an argument can't be called, because `args.<name>` wouldn't parse.
const RESERVED: &[&str] = &[
    "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif",
    "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda",
    "load", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with", "yield",
];

/// What an argument accepts.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ArgType {
    String,
    Int,
    Bool,
    /// One of the listed words.
    Enum(Box<[SmolStr]>),
    /// Any number of strings.
    List,
    /// A path below the workspace root, `/` separated.
    Path,
    /// A declaration target, which must name one declaration when the
    /// script starts.
    Target,
}

/// A checked text occurrence. Lists accumulate their individual items before
/// becoming an owned argument value.
enum TextValue {
    Scalar(ArgValue),
    ListItem(SmolStr),
}

impl ArgType {
    /// The type a manifest's `type` names, with the `values` it lists.
    ///
    /// # Errors
    ///
    /// Returns why the pair names no type.
    pub fn parse(name: &str, values: Option<Vec<String>>) -> Result<ArgType, ArgTypeError> {
        let ty = match name {
            "string" => ArgType::String,
            "int" => ArgType::Int,
            "bool" => ArgType::Bool,
            "list" => ArgType::List,
            "path" => ArgType::Path,
            "target" => ArgType::Target,
            "enum" => {
                let values: Box<[SmolStr]> = values
                    .unwrap_or_default()
                    .into_iter()
                    .map(SmolStr::from)
                    .collect();
                let mut seen = std::collections::BTreeSet::new();
                let invalid = values
                    .iter()
                    .any(|value| value.is_empty() || !seen.insert(value.as_str()));
                if values.is_empty() || invalid {
                    return Err(ArgTypeError::EnumValues);
                }
                return Ok(ArgType::Enum(values));
            }
            other => return Err(ArgTypeError::Unknown(other.to_owned())),
        };
        match values {
            Some(_) => Err(ArgTypeError::StrayValues),
            None => Ok(ty),
        }
    }

    /// The word a manifest writes for the type.
    pub fn as_str(&self) -> &'static str {
        match self {
            ArgType::String => "string",
            ArgType::Int => "int",
            ArgType::Bool => "bool",
            ArgType::Enum(_) => "enum",
            ArgType::List => "list",
            ArgType::Path => "path",
            ArgType::Target => "target",
        }
    }

    /// What the type accepts, as an error message says it.
    fn expected(&self) -> String {
        match self {
            ArgType::String => "a string".into(),
            ArgType::Int => "a 64-bit integer".into(),
            ArgType::Bool => "`true` or `false`".into(),
            ArgType::Enum(values) => format!("one of `{}`", values.join("`, `")),
            ArgType::List => "a list of strings".into(),
            ArgType::Path => "a relative path inside the workspace".into(),
            ArgType::Target => "a declaration target".into(),
        }
    }

    fn check_word(&self, word: &str) -> Option<ArgValue> {
        let accepted = match self {
            ArgType::String => true,
            ArgType::Enum(values) => values.iter().any(|value| value == word),
            ArgType::Path => is_workspace_path(word),
            ArgType::Target => !word.trim().is_empty(),
            ArgType::Int | ArgType::Bool | ArgType::List => false,
        };
        accepted.then(|| ArgValue::Str(word.into()))
    }

    fn check_text(&self, text: &str) -> Option<TextValue> {
        let value = match self {
            ArgType::Int => text.parse().ok().map(ArgValue::Int),
            ArgType::Bool => text.parse().ok().map(ArgValue::Bool),
            ArgType::List => return Some(TextValue::ListItem(text.into())),
            _ => self.check_word(text),
        };
        value.map(TextValue::Scalar)
    }

    /// The value `json` is for this type, or `None` when it isn't one.
    fn check_json(&self, json: &serde_json::Value) -> Option<ArgValue> {
        match self {
            ArgType::Int => json.as_i64().map(ArgValue::Int),
            ArgType::Bool => json.as_bool().map(ArgValue::Bool),
            ArgType::List => json
                .as_array()?
                .iter()
                .map(|item| item.as_str().map(SmolStr::new))
                .collect::<Option<_>>()
                .map(ArgValue::List),
            _ => self.check_word(json.as_str()?),
        }
    }
}

/// Why a declaration names no argument type.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ArgTypeError {
    #[error("type `{0}` isn't `string`, `int`, `bool`, `enum`, `list`, `path` or `target`")]
    Unknown(String),
    #[error("an `enum` needs `values`, each different and not empty")]
    EnumValues,
    #[error("only an `enum` takes `values`")]
    StrayValues,
}

/// Whether `path` stays below the directory it is relative to.
fn is_workspace_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains(['\\', ':', '\0'])
        && !path.split('/').any(|segment| segment == "..")
}

/// An argument's checked value.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ArgValue {
    /// A string, enum word, path or target.
    Str(SmolStr),
    Int(i64),
    Bool(bool),
    List(Box<[SmolStr]>),
}

impl ArgValue {
    fn to_json(&self) -> serde_json::Value {
        match self {
            ArgValue::Str(text) => text.as_str().into(),
            ArgValue::Int(number) => (*number).into(),
            ArgValue::Bool(flag) => (*flag).into(),
            ArgValue::List(items) => items.iter().map(SmolStr::as_str).collect(),
        }
    }
}

/// One declared argument.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ArgDecl {
    name: SmolStr,
    ty: ArgType,
    default: Option<ArgValue>,
    description: String,
}

/// Why an argument's declaration is refused.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ArgDeclError {
    #[error("argument `{0}` isn't a name of ASCII letters, digits and `_`")]
    Name(String),
    #[error("argument `{0}`'s description isn't one line of text")]
    Description(SmolStr),
    #[error("argument `{name}`'s default isn't {expected}")]
    Default { name: SmolStr, expected: String },
    #[error("argument `{name}`: {reason}")]
    Type { name: SmolStr, reason: ArgTypeError },
}

/// Whether `text` is one non-empty line.
pub(crate) fn is_one_line(text: &str) -> bool {
    !text.trim().is_empty() && !text.contains(char::is_control)
}

impl ArgDecl {
    /// Declares `name` of type `ty`, required when it has no `default`.
    ///
    /// # Errors
    ///
    /// Returns the part of the declaration that is invalid.
    pub fn new(
        name: &str,
        ty: ArgType,
        default: Option<&serde_json::Value>,
        description: &str,
    ) -> Result<ArgDecl, ArgDeclError> {
        let mut chars = name.chars();
        let valid = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
            && name.len() <= MAX_NAME_CHARS
            && !RESERVED.contains(&name);
        if !valid {
            return Err(ArgDeclError::Name(name.to_owned()));
        }
        let name = SmolStr::new(name);
        if !is_one_line(description) {
            return Err(ArgDeclError::Description(name));
        }
        let default = match default {
            None => None,
            Some(json) => match ty.check_json(json) {
                Some(value) => Some(value),
                None => {
                    return Err(ArgDeclError::Default {
                        name,
                        expected: ty.expected(),
                    });
                }
            },
        };
        Ok(ArgDecl {
            name,
            ty,
            default,
            description: description.to_owned(),
        })
    }

    /// The name the script reads the value by, `args.<name>`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// What it accepts.
    pub fn ty(&self) -> &ArgType {
        &self.ty
    }

    /// The value it has when none is given, `None` for a required argument.
    pub fn default_value(&self) -> Option<&ArgValue> {
        self.default.as_ref()
    }

    /// What it is, in one line.
    pub fn description(&self) -> &str {
        &self.description
    }
}

/// Why an invocation's arguments don't match the script's declaration.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ArgError {
    #[error("the script declares no argument `{name}`; {}", declared(.known))]
    Unknown { name: String, known: Vec<SmolStr> },
    #[error("argument `{name}` is required and must be {expected}")]
    Missing { name: SmolStr, expected: String },
    #[error("argument `{name}` must be {expected}")]
    Invalid { name: SmolStr, expected: String },
    #[error("argument `{0}` is given more than once")]
    Repeated(SmolStr),
}

fn declared(known: &[SmolStr]) -> String {
    if known.is_empty() {
        "it declares none".to_owned()
    } else {
        format!("it declares `{}`", known.join("`, `"))
    }
}

/// Every argument a script declares, in name order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ArgSchema(Box<[ArgDecl]>);

/// The checked values of one invocation, one per declared argument, in name
/// order.
pub type ArgValues = Vec<(SmolStr, ArgValue)>;

impl ArgSchema {
    /// The schema of `args`, sorted and deduplicated by name.
    pub fn new(mut args: Vec<ArgDecl>) -> ArgSchema {
        args.sort_by(|a, b| a.name.cmp(&b.name));
        args.dedup_by(|a, b| a.name == b.name);
        ArgSchema(args.into())
    }

    /// The declared arguments, in name order.
    pub fn args(&self) -> &[ArgDecl] {
        &self.0
    }

    fn find_index(&self, name: &str) -> Result<usize, ArgError> {
        self.0
            .binary_search_by(|arg| arg.name.as_str().cmp(name))
            .map_err(|_| ArgError::Unknown {
                name: name.to_owned(),
                known: self.0.iter().map(|arg| arg.name.clone()).collect(),
            })
    }

    /// Checks `name=value` pairs, as the command line gives them. A `list`
    /// argument takes one item from each pair that names it.
    ///
    /// # Errors
    ///
    /// Returns the first argument that doesn't match its declaration.
    pub fn from_text(&self, given: &[(String, String)]) -> Result<ArgValues, ArgError> {
        enum Slot {
            Value(ArgValue),
            List(Vec<SmolStr>),
        }
        let mut slots: Vec<Option<Slot>> = (0..self.0.len()).map(|_| None).collect();
        for (name, text) in given {
            let index = self.find_index(name)?;
            let arg = &self.0[index];
            let value = arg.ty.check_text(text).ok_or_else(|| arg.invalid())?;
            match (&mut slots[index], value) {
                (slot @ None, TextValue::Scalar(value)) => *slot = Some(Slot::Value(value)),
                (slot @ None, TextValue::ListItem(item)) => {
                    *slot = Some(Slot::List(vec![item]));
                }
                (Some(Slot::List(items)), TextValue::ListItem(item)) => items.push(item),
                _ => return Err(ArgError::Repeated(arg.name.clone())),
            }
        }
        let values = slots
            .into_iter()
            .map(|slot| {
                slot.map(|slot| match slot {
                    Slot::Value(value) => value,
                    Slot::List(items) => ArgValue::List(items.into()),
                })
            })
            .collect();
        self.complete(values)
    }

    /// Checks a JSON object of values, as MCP gives them.
    ///
    /// # Errors
    ///
    /// Returns the first argument that doesn't match its declaration.
    pub fn from_json(
        &self,
        given: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<ArgValues, ArgError> {
        let mut slots: Vec<Option<ArgValue>> = vec![None; self.0.len()];
        for (name, json) in given {
            let index = self.find_index(name)?;
            let arg = &self.0[index];
            let value = arg.ty.check_json(json).ok_or_else(|| arg.invalid())?;
            slots[index] = Some(value);
        }
        self.complete(slots)
    }

    /// Fills each argument `slots` leaves out with its default.
    fn complete(&self, slots: Vec<Option<ArgValue>>) -> Result<ArgValues, ArgError> {
        self.0
            .iter()
            .zip(slots)
            .map(|(arg, given)| {
                let value = match given {
                    Some(value) => value,
                    None => arg.default.clone().ok_or_else(|| ArgError::Missing {
                        name: arg.name.clone(),
                        expected: arg.ty.expected(),
                    })?,
                };
                Ok((arg.name.clone(), value))
            })
            .collect()
    }

    /// The JSON Schema of the object [`Self::from_json`] accepts.
    pub fn to_json_schema(&self) -> serde_json::Value {
        let mut properties = serde_json::Map::new();
        for arg in &self.0 {
            let mut property = match &arg.ty {
                ArgType::String => serde_json::json!({"type": "string"}),
                ArgType::Int => serde_json::json!({"type": "integer"}),
                ArgType::Bool => serde_json::json!({"type": "boolean"}),
                ArgType::Enum(values) => {
                    let values: Vec<&str> = values.iter().map(SmolStr::as_str).collect();
                    serde_json::json!({"type": "string", "enum": values})
                }
                ArgType::List => {
                    serde_json::json!({"type": "array", "items": {"type": "string"}})
                }
                ArgType::Path | ArgType::Target => {
                    serde_json::json!({"type": "string", "format": arg.ty.as_str()})
                }
            };
            property["description"] = arg.description.as_str().into();
            if let Some(default) = &arg.default {
                property["default"] = default.to_json();
            }
            properties.insert(arg.name.to_string(), property);
        }
        let required: Vec<&str> = self
            .0
            .iter()
            .filter(|arg| arg.default.is_none())
            .map(|arg| arg.name.as_str())
            .collect();
        serde_json::json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        })
    }
}

impl ArgDecl {
    fn invalid(&self) -> ArgError {
        ArgError::Invalid {
            name: self.name.clone(),
            expected: self.ty.expected(),
        }
    }
}
