// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Options and parsing for Java change signature.

use std::collections::BTreeMap;
use std::str::FromStr;

use smol_str::{SmolStr, format_smolstr};
use vlie_core::{JavaVersion, Language};
use vlie_item_tree::{TypeRef, Visibility};
use vlie_parse_queries::ParseMode;
use vlie_parse_queries::ast::java::make::{Identifier, NameContext};
use vlie_syntax_kind::SyntaxKind;

use crate::refactor::change_signature::Refusal;

/// Option key for the new method name.
pub const OPT_NAME: &str = "name";
/// Option key for the new return type.
pub const OPT_RETURN_TYPE: &str = "return_type";
/// Option key for the new access modifier.
pub const OPT_ACCESS: &str = "access";
/// Option key for the new parameter list.
pub const OPT_PARAMETERS: &str = "parameters";
/// Option key for the new `throws` clause.
pub const OPT_THROWS: &str = "throws";
/// Option key for keeping the old signature as a delegating overload.
pub const OPT_KEEP_DELEGATING_OVERLOAD: &str = "keep_delegating_overload";
/// Option key for how side-effecting removed arguments are handled.
pub const OPT_KEEP_SIDE_EFFECTS: &str = "keep_side_effects";

/// Declared access level of a Java method or constructor.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AccessModifier {
    /// `private`
    Private,
    /// Package-private (no access keyword).
    Package,
    /// `protected`
    Protected,
    /// `public`
    Public,
}

impl AccessModifier {
    /// The canonical option spelling.
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Private => "private",
            Self::Package => "package",
            Self::Protected => "protected",
            Self::Public => "public",
        }
    }

    /// Converts from HIR/Def [`Visibility`].
    pub(super) fn from_visibility(visibility: Visibility) -> Self {
        match visibility {
            Visibility::Public => Self::Public,
            Visibility::Protected => Self::Protected,
            Visibility::Private => Self::Private,
            Visibility::PackagePrivate | Visibility::Internal => Self::Package,
        }
    }
}

impl FromStr for AccessModifier {
    type Err = Refusal;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim() {
            "public" => Ok(Self::Public),
            "protected" => Ok(Self::Protected),
            "package" | "package-private" | "" => Ok(Self::Package),
            "private" => Ok(Self::Private),
            other => Err(Refusal::InvalidOption(format_smolstr!(
                "unknown access modifier `{other}`"
            ))),
        }
    }
}

/// How a side-effecting argument of a removed parameter is handled.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SideEffectPolicy {
    /// Hoist the expression as a statement before the enclosing statement.
    #[default]
    KeepAsStatement,
    /// Drop the argument even if evaluating it has side effects.
    Drop,
    /// Refuse the refactoring when a removed argument has side effects.
    Refuse,
}

impl FromStr for SideEffectPolicy {
    type Err = Refusal;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim() {
            "true" | "keep" => Ok(Self::KeepAsStatement),
            "false" | "drop" => Ok(Self::Drop),
            "refuse" => Ok(Self::Refuse),
            other => Err(Refusal::InvalidOption(format_smolstr!(
                "unknown side-effect policy `{other}`"
            ))),
        }
    }
}

/// One entry in the requested parameter list.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ParameterChange {
    /// Keep an existing parameter (by 0-based index), optionally retyping or
    /// renaming it, or toggling varargs.
    Existing {
        /// Zero-based index in the original parameter list.
        old_index: usize,
        /// Replacement Java type text (without trailing `...`), or `None` to keep.
        new_type: Option<SmolStr>,
        /// Replacement parameter name, or `None` to keep.
        new_name: Option<SmolStr>,
        /// Replacement vararg state, or `None` to keep.
        is_vararg: Option<bool>,
    },
    /// Add a new parameter with a type, name, and default argument expression.
    Added {
        /// Java type text (without trailing `...`).
        ty: SmolStr,
        /// Parameter name.
        name: SmolStr,
        /// Default argument expression inserted at call sites.
        default_value: SmolStr,
        /// Whether the parameter is variable-arity (`T... name`).
        is_vararg: bool,
    },
}

/// Structured options for [`super::change_signature`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChangeSignatureOptions {
    /// Replacement method name (`None` leaves the name unchanged).
    pub name: Option<SmolStr>,
    /// Replacement Java return type or `"void"` (`None` leaves unchanged).
    pub return_type: Option<SmolStr>,
    /// Replacement access modifier (`None` leaves unchanged).
    pub access: Option<AccessModifier>,
    /// Replacement parameter list (`None` leaves parameters unchanged).
    pub parameters: Option<Vec<ParameterChange>>,
    /// Replacement `throws` list (`None` leaves `throws` unchanged;
    /// `Some(vec![])` removes the `throws` clause).
    pub throws: Option<Vec<SmolStr>>,
    /// Keep the old signature as a delegating overload and leave callers unchanged.
    pub keep_delegating_overload: bool,
    /// Policy for side-effecting arguments of removed parameters.
    pub side_effect_policy: SideEffectPolicy,
}

/// Declarative metadata for one option of `ChangeSignature`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureOptionSpec {
    /// Stable option key.
    pub key: SmolStr,
    /// User-facing prompt label.
    pub label: String,
    /// Default value taken from the current declaration.
    pub default: SmolStr,
}

/// Snapshot of a Java method or constructor's current signature text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CurrentSignature {
    pub is_constructor: bool,
    pub name: SmolStr,
    pub return_type: Option<SmolStr>,
    pub access: AccessModifier,
    pub params: Vec<CurrentParam>,
    pub throws: Vec<SmolStr>,
}

/// One parameter of a [`CurrentSignature`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CurrentParam {
    pub ty: SmolStr,
    pub name: SmolStr,
    pub is_vararg: bool,
}

impl CurrentSignature {
    /// The default `parameters` option string representing this signature.
    pub(super) fn parameters_default(&self) -> SmolStr {
        self.params
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let dots = if p.is_vararg { "..." } else { "" };
                format!("#{i} {}{dots} {}", p.ty, p.name)
            })
            .collect::<Vec<_>>()
            .join(", ")
            .into()
    }

    /// The default `throws` option string.
    pub(super) fn throws_default(&self) -> SmolStr {
        self.throws.join(", ").into()
    }

    /// Declares the option list for this signature.
    pub(super) fn option_specs(&self) -> Vec<SignatureOptionSpec> {
        let mut specs = Vec::new();
        if !self.is_constructor {
            specs.push(SignatureOptionSpec {
                key: SmolStr::new_static(OPT_NAME),
                label: "Method name".to_owned(),
                default: self.name.clone(),
            });
            specs.push(SignatureOptionSpec {
                key: SmolStr::new_static(OPT_RETURN_TYPE),
                label: "Return type".to_owned(),
                default: self
                    .return_type
                    .clone()
                    .unwrap_or_else(|| SmolStr::new_static("void")),
            });
        }
        specs.push(SignatureOptionSpec {
            key: SmolStr::new_static(OPT_ACCESS),
            label: "Access modifier".to_owned(),
            default: SmolStr::new_static(self.access.as_str()),
        });
        specs.push(SignatureOptionSpec {
            key: SmolStr::new_static(OPT_PARAMETERS),
            label: "Parameters".to_owned(),
            default: self.parameters_default(),
        });
        specs.push(SignatureOptionSpec {
            key: SmolStr::new_static(OPT_THROWS),
            label: "Throws clause".to_owned(),
            default: self.throws_default(),
        });
        specs.push(SignatureOptionSpec {
            key: SmolStr::new_static(OPT_KEEP_DELEGATING_OVERLOAD),
            label: "Keep delegating overload".to_owned(),
            default: SmolStr::new_static("false"),
        });
        specs.push(SignatureOptionSpec {
            key: SmolStr::new_static(OPT_KEEP_SIDE_EFFECTS),
            label: "Keep side-effecting removed arguments".to_owned(),
            default: SmolStr::new_static("true"),
        });
        specs
    }
}

impl ChangeSignatureOptions {
    /// Parses option answers against `current`.
    ///
    /// # Errors
    /// Returns [`Refusal::InvalidOption`] when any key or value is malformed.
    pub fn from_answers(
        current: &CurrentSignature,
        answers: &BTreeMap<SmolStr, SmolStr>,
    ) -> Result<Self, Refusal> {
        let mut options = Self::default();
        for (key, value) in answers {
            match key.as_str() {
                OPT_NAME => {
                    let trimmed = value.trim();
                    if trimmed.is_empty() {
                        return Err(Refusal::InvalidOption(SmolStr::new_static(
                            "method name must not be empty",
                        )));
                    }
                    if current.is_constructor && trimmed != current.name.as_str() {
                        return Err(Refusal::InvalidOption(SmolStr::new_static(
                            "cannot rename a constructor via change signature",
                        )));
                    }
                    if trimmed != current.name.as_str() {
                        options.name = Some(SmolStr::new(trimmed));
                    }
                }
                OPT_RETURN_TYPE => {
                    let trimmed = value.trim();
                    if current.is_constructor {
                        if !trimmed.is_empty() {
                            return Err(Refusal::InvalidOption(SmolStr::new_static(
                                "a constructor has no return type",
                            )));
                        }
                    } else {
                        if trimmed.is_empty() {
                            return Err(Refusal::InvalidOption(SmolStr::new_static(
                                "return type must not be empty",
                            )));
                        }
                        if current.return_type.as_deref() != Some(trimmed) {
                            options.return_type = Some(SmolStr::new(trimmed));
                        }
                    }
                }
                OPT_ACCESS => {
                    let access = AccessModifier::from_str(value)?;
                    if access != current.access {
                        options.access = Some(access);
                    }
                }
                OPT_PARAMETERS => {
                    let parsed = parse_parameter_list(current, value).map_err(|err| match err {
                        Refusal::InvalidOption(reason) => {
                            Refusal::InvalidOption(format_smolstr!("`{OPT_PARAMETERS}`: {reason}"))
                        }
                        other => other,
                    })?;
                    options.parameters = Some(parsed);
                }
                OPT_THROWS => {
                    let parsed = parse_throws_list(value)?;
                    options.throws = Some(parsed);
                }
                OPT_KEEP_DELEGATING_OVERLOAD => {
                    options.keep_delegating_overload = parse_bool(key, value)?;
                }
                OPT_KEEP_SIDE_EFFECTS => {
                    options.side_effect_policy = SideEffectPolicy::from_str(value)?;
                }
                other => {
                    return Err(Refusal::InvalidOption(format_smolstr!(
                        "unknown option `{other}`"
                    )));
                }
            }
        }
        Ok(options)
    }

    /// Encodes these options as an option map compatible with the editor
    /// refactoring option channel, round-tripping through [`Self::from_answers`]
    /// against `current`.
    pub fn to_answers(&self, current: &CurrentSignature) -> BTreeMap<SmolStr, SmolStr> {
        let mut map = BTreeMap::new();
        if let Some(name) = &self.name {
            map.insert(SmolStr::new_static(OPT_NAME), name.clone());
        }
        if let Some(return_type) = &self.return_type {
            map.insert(SmolStr::new_static(OPT_RETURN_TYPE), return_type.clone());
        }
        if let Some(access) = self.access {
            map.insert(
                SmolStr::new_static(OPT_ACCESS),
                SmolStr::new_static(access.as_str()),
            );
        }
        if let Some(parameters) = &self.parameters {
            let encoded = parameters
                .iter()
                .map(|param| match param {
                    ParameterChange::Existing {
                        old_index,
                        new_type,
                        new_name,
                        is_vararg,
                    } => {
                        let orig = current.params.get(*old_index);
                        match (new_type, new_name, is_vararg) {
                            (None, None, None) => format!("#{old_index}"),
                            (None, Some(name), None) => format!("#{old_index} :{name}"),
                            _ => {
                                let ty = new_type
                                    .as_deref()
                                    .or_else(|| orig.map(|o| o.ty.as_str()))
                                    .unwrap_or("Object");
                                let name = new_name
                                    .as_deref()
                                    .or_else(|| orig.map(|o| o.name.as_str()))
                                    .unwrap_or("arg");
                                let vararg =
                                    is_vararg.unwrap_or_else(|| orig.is_some_and(|o| o.is_vararg));
                                let dots = if vararg { "..." } else { "" };
                                format!("#{old_index} {ty}{dots} {name}")
                            }
                        }
                    }
                    ParameterChange::Added {
                        ty,
                        name,
                        default_value,
                        is_vararg,
                    } => {
                        let dots = if *is_vararg { "..." } else { "" };
                        format!("{ty}{dots} {name} = {default_value}")
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            map.insert(SmolStr::new_static(OPT_PARAMETERS), encoded.into());
        }
        if let Some(throws) = &self.throws {
            map.insert(SmolStr::new_static(OPT_THROWS), throws.join(", ").into());
        }
        if self.keep_delegating_overload {
            map.insert(
                SmolStr::new_static(OPT_KEEP_DELEGATING_OVERLOAD),
                SmolStr::new_static("true"),
            );
        }
        match self.side_effect_policy {
            SideEffectPolicy::KeepAsStatement => {}
            SideEffectPolicy::Drop => {
                map.insert(
                    SmolStr::new_static(OPT_KEEP_SIDE_EFFECTS),
                    SmolStr::new_static("drop"),
                );
            }
            SideEffectPolicy::Refuse => {
                map.insert(
                    SmolStr::new_static(OPT_KEEP_SIDE_EFFECTS),
                    SmolStr::new_static("refuse"),
                );
            }
        }
        map
    }
}

fn parse_bool(key: &str, value: &str) -> Result<bool, Refusal> {
    match value.trim() {
        "true" => Ok(true),
        "false" => Ok(false),
        other => Err(Refusal::InvalidOption(format_smolstr!(
            "option `{key}` expects `true` or `false`, got `{other}`"
        ))),
    }
}

/// Whether `<` at `start` in `text` opens a Java generic type argument list
/// (`<String, List<Integer>>`, `<>`) rather than a relational `<` / `<=` or
/// shift `<<` operator.
fn looks_like_generic_angle(text: &str, start: usize) -> bool {
    let bytes = text.as_bytes();
    if bytes.get(start) != Some(&b'<') {
        return false;
    }
    if (start > 0 && bytes[start - 1] == b'<') || matches!(bytes.get(start + 1), Some(b'=' | b'<'))
    {
        return false;
    }
    let mut depth = 0usize;
    let mut paren = 0usize;
    for ch in text[start..].chars() {
        match ch {
            '<' if paren == 0 => depth += 1,
            '>' if paren == 0 => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return true;
                }
            }
            '(' => paren += 1,
            ')' => {
                if paren == 0 {
                    return false;
                }
                paren -= 1;
            }
            // Tokens valid inside Java JLS 4.5.1 TypeArguments (or inside an
            // annotation argument list `@Anno(...)` on a type argument).
            _ if paren > 0 => {}
            'a'..='z'
            | 'A'..='Z'
            | '0'..='9'
            | '_'
            | '$'
            | '.'
            | ','
            | '?'
            | '['
            | ']'
            | '@'
            | ' '
            | '\t'
            | '\r'
            | '\n' => {}
            _ => return false,
        }
    }
    false
}

/// The offsets of `wanted` in `text` outside brackets of any kind and string
/// and character literals.
fn top_level(text: &str, wanted: char) -> Vec<usize> {
    let mut found = Vec::new();
    // The nesting of `<>`, `()`, `[]` and `{}`. Only generic `<...>` increases
    // angle depth; relational `<` / `<=` and shift `<<` leave depth unchanged.
    let mut depth = [0usize; 4];
    let mut chars = text.char_indices();
    while let Some((at, ch)) = chars.next() {
        if ch == '<' {
            if depth[0] > 0 || looks_like_generic_angle(text, at) {
                depth[0] += 1;
            }
        } else if let Some(open) = "([{".find(ch) {
            depth[open + 1] += 1;
        } else if let Some(close) = ">)]}".find(ch) {
            depth[close] = depth[close].saturating_sub(1);
        } else if matches!(ch, '"' | '\'') {
            while let Some((_, inner)) = chars.next() {
                if inner == '\\' {
                    chars.next();
                } else if inner == ch {
                    break;
                }
            }
        } else if ch == wanted && depth == [0; 4] {
            found.push(at);
        }
    }
    found
}

/// Splits `text` on the commas between its entries.
fn split_entries(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    for comma in top_level(text, ',') {
        parts.push(&text[start..comma]);
        start = comma + 1;
    }
    parts.push(&text[start..]);
    parts
}

/// The offset of the `=` before a default, which is no part of a comparison.
fn default_separator(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    top_level(text, '=').into_iter().find(|&at| {
        let previous = at.checked_sub(1).map(|before| bytes[before]);
        !matches!(previous, Some(b'=' | b'!' | b'<' | b'>')) && bytes.get(at + 1) != Some(&b'=')
    })
}

fn parse_throws_list(text: &str) -> Result<Vec<SmolStr>, Refusal> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in split_entries(trimmed) {
        let entry = entry.trim();
        if entry.is_empty() {
            return Err(Refusal::InvalidOption(SmolStr::new_static(
                "empty type in throws clause",
            )));
        }
        out.push(SmolStr::new(entry));
    }
    Ok(out)
}

fn parse_parameter_list(
    current: &CurrentSignature,
    text: &str,
) -> Result<Vec<ParameterChange>, Refusal> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let mut claimed = vec![false; current.params.len()];
    for raw in split_entries(trimmed) {
        let entry = raw.trim();
        if entry.is_empty() {
            return Err(Refusal::InvalidOption(SmolStr::new_static(
                "empty entry in parameter list",
            )));
        }
        if let Some(rest) = entry.strip_prefix('#') {
            out.push(parse_indexed_param(current, rest, &mut claimed)?);
            continue;
        }
        let entry = entry.strip_prefix('+').map_or(entry, str::trim_start);
        if let Some(eq_idx) = default_separator(entry) {
            let lhs = entry[..eq_idx].trim();
            let default_value = entry[eq_idx + 1..].trim();
            let (ty, is_vararg, name) = split_type_and_name(lhs)?;
            if !is_vararg && default_value.is_empty() {
                return Err(Refusal::InvalidOption(format_smolstr!(
                    "added parameter `{name}` requires a default argument"
                )));
            }
            out.push(ParameterChange::Added {
                ty: SmolStr::new(ty),
                name: SmolStr::new(name),
                default_value: SmolStr::new(default_value),
                is_vararg,
            });
            continue;
        }
        // Natural `<type> <name>` without `#index` or `= default` matches an
        // unclaimed existing parameter by name.
        let (ty, is_vararg, name) = split_type_and_name(entry)?;
        let Some(old_index) = current
            .params
            .iter()
            .enumerate()
            .position(|(i, p)| !claimed[i] && p.name.as_str() == name)
        else {
            return Err(Refusal::InvalidOption(format_smolstr!(
                "new parameter `{name}` requires a default argument (`= <expr>`)"
            )));
        };
        claimed[old_index] = true;
        let orig = &current.params[old_index];
        let new_type = (ty != orig.ty.as_str()).then(|| SmolStr::new(ty));
        let vararg = (is_vararg != orig.is_vararg).then_some(is_vararg);
        out.push(ParameterChange::Existing {
            old_index,
            new_type,
            new_name: None,
            is_vararg: vararg,
        });
    }
    Ok(out)
}

fn parse_indexed_param(
    current: &CurrentSignature,
    rest: &str,
    claimed: &mut [bool],
) -> Result<ParameterChange, Refusal> {
    let digit_end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    if digit_end == 0 {
        return Err(Refusal::InvalidOption(SmolStr::new_static(
            "expected 0-based parameter index after `#`",
        )));
    }
    let old_index: usize = rest[..digit_end]
        .parse()
        .map_err(|_| Refusal::InvalidOption(SmolStr::new_static("invalid parameter index")))?;
    if old_index >= current.params.len() {
        return Err(Refusal::InvalidOption(format_smolstr!(
            "parameter index #{old_index} out of range"
        )));
    }
    if claimed[old_index] {
        return Err(Refusal::InvalidOption(format_smolstr!(
            "duplicate parameter index #{old_index}"
        )));
    }
    claimed[old_index] = true;
    let tail = rest[digit_end..].trim();
    if tail.is_empty() {
        return Ok(ParameterChange::Existing {
            old_index,
            new_type: None,
            new_name: None,
            is_vararg: None,
        });
    }
    if let Some(renamed) = tail.strip_prefix(':') {
        let renamed = renamed.trim();
        if renamed.is_empty() {
            return Err(Refusal::InvalidOption(SmolStr::new_static(
                "expected parameter name after `:`",
            )));
        }
        let orig = &current.params[old_index];
        let new_name = (renamed != orig.name.as_str()).then(|| SmolStr::new(renamed));
        return Ok(ParameterChange::Existing {
            old_index,
            new_type: None,
            new_name,
            is_vararg: None,
        });
    }
    let orig = &current.params[old_index];
    match split_type_and_name(tail) {
        Ok((ty, is_vararg, name)) => {
            let new_type = (ty != orig.ty.as_str()).then(|| SmolStr::new(ty));
            let new_name = (name != orig.name.as_str()).then(|| SmolStr::new(name));
            let vararg = (is_vararg != orig.is_vararg).then_some(is_vararg);
            Ok(ParameterChange::Existing {
                old_index,
                new_type,
                new_name,
                is_vararg: vararg,
            })
        }
        Err(_) => {
            // Single token after `#index` is a type-only replacement.
            let (ty, is_vararg) = strip_vararg(tail);
            let new_type = (ty != orig.ty.as_str()).then(|| SmolStr::new(ty));
            let vararg = (is_vararg != orig.is_vararg).then_some(is_vararg);
            Ok(ParameterChange::Existing {
                old_index,
                new_type,
                new_name: None,
                is_vararg: vararg,
            })
        }
    }
}

/// Splits `<type>[...] <name>` into `(type, is_vararg, name)`.
fn split_type_and_name(text: &str) -> Result<(&str, bool, &str), Refusal> {
    let text = text.trim();
    let Some(space) = text.rfind(|c: char| c.is_whitespace()) else {
        return Err(Refusal::InvalidOption(format_smolstr!(
            "expected `<type> <name>`, got `{text}`"
        )));
    };
    let name = text[space..].trim();
    let raw_type = text[..space].trim();
    if raw_type.is_empty() || name.is_empty() {
        return Err(Refusal::InvalidOption(format_smolstr!(
            "expected `<type> <name>`, got `{text}`"
        )));
    }
    let (ty, is_vararg) = strip_vararg(raw_type);
    if ty.is_empty() {
        return Err(Refusal::InvalidOption(format_smolstr!(
            "missing type before `...` in `{text}`"
        )));
    }
    Ok((ty, is_vararg, name))
}

fn strip_vararg(text: &str) -> (&str, bool) {
    match text.strip_suffix("...") {
        Some(base) => (base.trim_end(), true),
        None => (text, false),
    }
}

/// Checks that `name` is a valid Java identifier at `release` in `context`.
pub(super) fn check_java_identifier(
    name: &str,
    release: JavaVersion,
    context: NameContext,
) -> Result<Identifier, Refusal> {
    Identifier::new(name, release, context).map_err(|_| {
        Refusal::InvalidOption(format_smolstr!("`{name}` is not a valid Java identifier"))
    })
}

/// Parses a single Java type (excluding `void`) into a [`TypeRef`] and returns
/// its CST node text.
pub(super) fn parse_java_type(
    value: &str,
) -> Option<(TypeRef, vlie_parse_queries::ast::java::Type)> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed == "void" {
        return None;
    }
    let probe = format!("class Probe {{ {trimmed} probe; }}\n");
    let parse =
        vlie_parse_queries::parse_text("Probe.java", &probe, Language::Java, ParseMode::Full);
    if !parse.errors.is_empty() {
        return None;
    }
    let node = parse.cst().descendants().find(|node| {
        matches!(
            node.kind(),
            SyntaxKind::CLASS_TYPE | SyntaxKind::PRIMITIVE_TYPE | SyntaxKind::ARRAY_TYPE
        )
    })?;
    if node.text().to_string().trim() != trimmed {
        return None;
    }
    let ast_ty = vlie_parse_queries::AstNode::cast(node.clone())?;
    let type_ref = vlie_item_tree::java_type_ref(&node);
    Some((type_ref, ast_ty))
}
