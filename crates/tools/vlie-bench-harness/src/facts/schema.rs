// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The facts file's lines, as `tools/javac-oracle/JavacOracle.java` writes them:
//! its header comment is the reference for every field. A line that lacks a
//! field the oracle always writes, or holds one it never writes, is rejected.

use std::collections::BTreeMap;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};

/// A 0-based `[line, character]` position, the character in UTF-16 code units,
/// as LSP counts it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Pos(pub u32, pub u32);

impl Pos {
    /// The 0-based line.
    pub fn line(self) -> u32 {
        self.0
    }

    /// The 0-based UTF-16 column.
    pub fn character(self) -> u32 {
        self.1
    }

    /// The position `n` UTF-16 units further along the same line.
    pub fn shifted(self, n: u32) -> Pos {
        Pos(self.0, self.1 + n)
    }
}

/// An end-exclusive `[startLine, startCharacter, endLine, endCharacter]` range.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Span(pub u32, pub u32, pub u32, pub u32);

impl Span {
    /// Where the range starts.
    pub fn start(self) -> Pos {
        Pos(self.0, self.1)
    }

    /// Where the range ends, exclusive.
    pub fn end(self) -> Pos {
        Pos(self.2, self.3)
    }
}

/// One line of the facts file, tagged by its `k` field.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "snake_case")]
pub enum Fact {
    File(FileFact),
    Decl(Decl),
    Block(Block),
    Comment(Comment),
    Ref(Ref),
    Select(Select),
    Scope(ScopeFact),
    Super(SuperFact),
    Call(Call),
    Import(Import),
    Lit(Lit),
    Tag(Tag),
    Label(Label),
    Diag(Diag),
    Summary(Summary),
}

/// A compiled source file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileFact {
    pub file: String,
    pub module: String,
    pub compilation: String,
    pub lines: u32,
    pub chars: u32,
}

/// A declaration and where its name is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decl {
    pub file: String,
    pub kind: String,
    pub name: String,
    pub owner: String,
    pub sym: String,
    pub name_range: Span,
    pub range: Span,
    pub access: String,
    #[serde(rename = "static")]
    pub is_static: bool,
    pub top: bool,
    /// A variable's type, the inferred one for a `var` local, or a method's
    /// return type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(rename = "type")]
    pub type_text: Option<String>,
    /// A local declared with `var`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[serde(rename = "var")]
    pub is_var: bool,
    /// A method's or constructor's annotations: their types' binary names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<String>,
    /// A method that overrides, implements or hides a method of a supertype,
    /// as javac decides it, so a call to it may resolve to that method once
    /// its own signature changes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub overrides: bool,
    /// The methods a method overrides or implements, in every supertype, as
    /// javac's `Elements.overrides` decides it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overridden: Vec<Overridden>,
}

/// A supertype method a method overrides or implements.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Overridden {
    pub sym: String,
    /// `source`, `jdk` or `classpath`, as a ref's origin: a method of the
    /// JDK or a library keeps its name, so a rename refuses its overrides.
    pub origin: String,
}

/// A statement label and the `break` and `continue` statements naming it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Label {
    pub file: String,
    pub name: String,
    pub name_range: Span,
    /// The label's identifier in each `break` and `continue` naming it.
    pub uses: Vec<Span>,
}

/// A pair of braces around a body or a block whose `}` is on a later line
/// than its `{`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Block {
    pub file: String,
    /// `type`, `method` or `block`.
    pub kind: String,
    /// From the `{` to just after the `}`.
    pub range: Span,
    /// Where the construct the braces belong to starts.
    pub head: Pos,
}

/// A comment, read from the source text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Comment {
    pub file: String,
    pub range: Span,
    /// `line`, `block` or `javadoc`.
    pub kind: String,
    /// The `http://` and `https://` URLs in it, in order.
    pub urls: Vec<String>,
    /// The end of its first plain word, away from `@`, `#`, `{@` and `<`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inside: Option<Pos>,
}

/// An identifier javac resolved to a symbol.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ref {
    pub file: String,
    pub range: Span,
    pub name: String,
    pub sym: String,
    pub target_kind: String,
    pub origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(rename = "class")]
    pub class_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(rename = "type")]
    pub type_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_sym: Option<String>,
    pub qualified: bool,
    pub ctx: String,
}

/// A completion site after `.` or `::`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Select {
    pub file: String,
    pub pos: Pos,
    pub kind: String,
    pub receiver: String,
    pub receiver_kind: String,
    pub name: String,
    pub name_range: Span,
    pub members: Vec<String>,
}

/// The names in scope at a statement's start.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScopeFact {
    pub file: String,
    pub pos: Pos,
    pub locals: Vec<String>,
    pub fields: Vec<String>,
}

/// A named class or interface and its direct supertypes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuperFact {
    pub file: String,
    pub sym: String,
    pub name: String,
    pub kind: String,
    pub name_range: Span,
    pub supers: Vec<String>,
    pub body_end: Pos,
    pub overridable: Vec<String>,
}

/// A method or constructor invocation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    pub file: String,
    pub range: Span,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caller: Option<String>,
    pub callee: String,
    pub callee_kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub callee_file: Option<String>,
    pub name: String,
    pub ctx: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paren: Option<Pos>,
    pub args: Vec<Pos>,
    pub overloads: u32,
}

/// A single-type or static import.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Import {
    pub file: String,
    pub name: String,
    #[serde(rename = "static")]
    pub is_static: bool,
    pub range: Span,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sym: Option<String>,
    /// Each identifier of the imported name that names a type, such as both
    /// `Outer` and `Inner` of `import p.Outer.Inner;`, which a rename of
    /// that type changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub types: Vec<ImportedName>,
}

/// An identifier in an import that names a type.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportedName {
    /// The type's binary name.
    pub sym: String,
    pub range: Span,
}

/// A string literal or text block.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lit {
    pub file: String,
    pub range: Span,
}

/// A block tag in a documentation comment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tag {
    pub file: String,
    pub at: Pos,
    pub name: String,
}

/// An error or warning javac reported.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Diag {
    pub file: String,
    pub line: u32,
    pub col: u32,
    pub kind: String,
    pub key: String,
}

/// The last line: what was compiled and how much javac couldn't resolve.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub project: String,
    pub jdk: String,
    pub files: u64,
    pub errors: u64,
    pub unresolved: u64,
    pub max_unresolved: u64,
    /// The count of each fact kind the project has, of the compilations,
    /// and `scan_failures`.
    #[serde(flatten, deserialize_with = "summary_counts")]
    pub counts: BTreeMap<String, u64>,
}

/// The counts a summary line may hold beside its own fields.
const SUMMARY_COUNTS: &[&str] = &[
    "compilations",
    "file",
    "decl",
    "block",
    "comment",
    "ref",
    "select",
    "scope",
    "super",
    "call",
    "import",
    "lit",
    "tag",
    "label",
    "diag",
    "scan_failures",
];

/// Reads a summary's counts: `compilations`, which the oracle always writes,
/// and no name it never writes.
fn summary_counts<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, u64>, D::Error> {
    let counts = BTreeMap::<String, u64>::deserialize(deserializer)?;
    if let Some(unknown) = counts
        .keys()
        .find(|key| !SUMMARY_COUNTS.contains(&key.as_str()))
    {
        return Err(D::Error::custom(format_args!("unknown field `{unknown}`")));
    }
    if !counts.contains_key("compilations") {
        return Err(D::Error::missing_field("compilations"));
    }
    Ok(counts)
}
