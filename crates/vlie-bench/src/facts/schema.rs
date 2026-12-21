// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The facts file's lines, as `tools/javac-oracle/JavacOracle.java` writes them:
//! its header comment is the reference for every field.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// A 0-based `[line, character]` position, the character in UTF-16 code units,
/// as LSP counts it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct Pos(pub(crate) u32, pub(crate) u32);

impl Pos {
    /// The 0-based line.
    pub(crate) fn line(self) -> u32 {
        self.0
    }

    /// The 0-based UTF-16 column.
    pub(crate) fn character(self) -> u32 {
        self.1
    }

    /// The position `n` UTF-16 units further along the same line.
    pub(crate) fn shifted(self, n: u32) -> Pos {
        Pos(self.0, self.1 + n)
    }
}

/// An end-exclusive `[startLine, startCharacter, endLine, endCharacter]` range.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct Span(
    pub(crate) u32,
    pub(crate) u32,
    pub(crate) u32,
    pub(crate) u32,
);

impl Span {
    /// Where the range starts.
    pub(crate) fn start(self) -> Pos {
        Pos(self.0, self.1)
    }

    /// Where the range ends, exclusive.
    pub(crate) fn end(self) -> Pos {
        Pos(self.2, self.3)
    }
}

/// One line of the facts file, tagged by its `k` field.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "snake_case")]
pub(crate) enum Fact {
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
pub(crate) struct FileFact {
    pub(crate) file: String,
    pub(crate) module: String,
    pub(crate) compilation: String,
    pub(crate) lines: u32,
    pub(crate) chars: u32,
}

/// A declaration and where its name is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Decl {
    pub(crate) file: String,
    pub(crate) kind: String,
    pub(crate) name: String,
    pub(crate) owner: String,
    pub(crate) sym: String,
    pub(crate) name_range: Span,
    pub(crate) range: Span,
    pub(crate) access: String,
    #[serde(rename = "static")]
    pub(crate) is_static: bool,
    pub(crate) top: bool,
    /// A variable's type, the inferred one for a `var` local, or a method's
    /// return type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(rename = "type")]
    pub(crate) type_text: Option<String>,
    /// A local declared with `var`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[serde(rename = "var")]
    pub(crate) is_var: bool,
    /// A method's or constructor's annotations: their types' binary names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) annotations: Vec<String>,
    /// A method that overrides, implements or hides a method of a supertype,
    /// as javac decides it, so a call to it may resolve to that method once
    /// its own signature changes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) overrides: bool,
    /// The methods a method overrides or implements, in every supertype, as
    /// javac's `Elements.overrides` decides it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) overridden: Vec<Overridden>,
}

/// A supertype method a method overrides or implements.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Overridden {
    pub(crate) sym: String,
    /// `source`, `jdk` or `classpath`, as a ref's origin: a method of the
    /// JDK or a library keeps its name, so a rename refuses its overrides.
    pub(crate) origin: String,
}

/// A statement label and the `break` and `continue` statements naming it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Label {
    pub(crate) file: String,
    pub(crate) name: String,
    pub(crate) name_range: Span,
    /// The label's identifier in each `break` and `continue` naming it.
    pub(crate) uses: Vec<Span>,
}

/// A pair of braces around a body or a block whose `}` is on a later line
/// than its `{`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Block {
    pub(crate) file: String,
    /// `type`, `method` or `block`.
    pub(crate) kind: String,
    /// From the `{` to just after the `}`.
    pub(crate) range: Span,
    /// Where the construct the braces belong to starts.
    pub(crate) head: Pos,
}

/// A comment, read from the source text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Comment {
    pub(crate) file: String,
    pub(crate) range: Span,
    /// `line`, `block` or `javadoc`.
    pub(crate) kind: String,
    /// The `http://` and `https://` URLs in it, in order.
    pub(crate) urls: Vec<String>,
    /// The end of its first plain word, away from `@`, `#`, `{@` and `<`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) inside: Option<Pos>,
}

/// An identifier javac resolved to a symbol.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Ref {
    pub(crate) file: String,
    pub(crate) range: Span,
    pub(crate) name: String,
    pub(crate) sym: String,
    pub(crate) target_kind: String,
    pub(crate) origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) target_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(rename = "class")]
    pub(crate) class_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(rename = "type")]
    pub(crate) type_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) type_sym: Option<String>,
    pub(crate) qualified: bool,
    pub(crate) ctx: String,
}

/// A completion site after `.` or `::`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Select {
    pub(crate) file: String,
    pub(crate) pos: Pos,
    pub(crate) kind: String,
    pub(crate) receiver: String,
    pub(crate) receiver_kind: String,
    pub(crate) name: String,
    pub(crate) name_range: Span,
    pub(crate) members: Vec<String>,
}

/// The names in scope at a statement's start.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct ScopeFact {
    pub(crate) file: String,
    pub(crate) pos: Pos,
    pub(crate) locals: Vec<String>,
    pub(crate) fields: Vec<String>,
}

/// A named class or interface and its direct supertypes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct SuperFact {
    pub(crate) file: String,
    pub(crate) sym: String,
    pub(crate) name: String,
    pub(crate) kind: String,
    pub(crate) name_range: Span,
    pub(crate) supers: Vec<String>,
    pub(crate) body_end: Pos,
    pub(crate) overridable: Vec<String>,
}

/// A method or constructor invocation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Call {
    pub(crate) file: String,
    pub(crate) range: Span,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) caller: Option<String>,
    pub(crate) callee: String,
    pub(crate) callee_kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) callee_file: Option<String>,
    pub(crate) name: String,
    pub(crate) ctx: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) paren: Option<Pos>,
    pub(crate) args: Vec<Pos>,
    pub(crate) overloads: u32,
}

/// A single-type or static import.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Import {
    pub(crate) file: String,
    pub(crate) name: String,
    #[serde(rename = "static")]
    pub(crate) is_static: bool,
    pub(crate) range: Span,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) sym: Option<String>,
    /// Each identifier of the imported name that names a type, such as both
    /// `Outer` and `Inner` of `import p.Outer.Inner;`, which a rename of
    /// that type changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) types: Vec<ImportedName>,
}

/// An identifier in an import that names a type.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct ImportedName {
    /// The type's binary name.
    pub(crate) sym: String,
    pub(crate) range: Span,
}

/// A string literal or text block.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Lit {
    pub(crate) file: String,
    pub(crate) range: Span,
}

/// A block tag in a documentation comment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Tag {
    pub(crate) file: String,
    pub(crate) at: Pos,
    pub(crate) name: String,
}

/// An error or warning javac reported.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Diag {
    pub(crate) file: String,
    pub(crate) line: u32,
    pub(crate) col: u32,
    pub(crate) kind: String,
    pub(crate) key: String,
}

/// The last line: what was compiled and how much javac couldn't resolve.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Summary {
    pub(crate) project: String,
    pub(crate) jdk: String,
    pub(crate) files: u64,
    pub(crate) errors: u64,
    pub(crate) unresolved: u64,
    pub(crate) max_unresolved: u64,
    /// The count of each fact kind, and of the compilations.
    #[serde(flatten)]
    pub(crate) counts: BTreeMap<String, u64>,
}
