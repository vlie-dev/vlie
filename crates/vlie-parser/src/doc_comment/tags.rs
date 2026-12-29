// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Static table of all standard javac 25 documentation comment tags.
//!
//! Each entry records the tag's form (block, inline, or both), whether it
//! takes content, whether it may repeat in a single comment, and the Java
//! declaration kinds it applies to.

/// A standard documentation comment tag recognized by javac 25.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum StandardTag {
    /// `@author`
    Author,
    /// `{@code}`
    Code,
    /// `@deprecated`
    Deprecated,
    /// `{@docRoot}`
    DocRoot,
    /// `@exception`
    Exception,
    /// `@hidden`
    Hidden,
    /// `{@index}`
    Index,
    /// `{@inheritDoc}`
    InheritDoc,
    /// `{@link}`
    Link,
    /// `{@linkplain}`
    LinkPlain,
    /// `{@literal}`
    Literal,
    /// `@param`
    Param,
    /// `@provides`
    Provides,
    /// `@return` / `{@return}`
    Return,
    /// `@see`
    See,
    /// `@serial`
    Serial,
    /// `@serialData`
    SerialData,
    /// `@serialField`
    SerialField,
    /// `@since`
    Since,
    /// `{@snippet}`
    Snippet,
    /// `@spec`
    Spec,
    /// `{@summary}`
    Summary,
    /// `{@systemProperty}`
    SystemProperty,
    /// `@throws`
    Throws,
    /// `@uses`
    Uses,
    /// `{@value}`
    Value,
    /// `@version`
    Version,
}

impl StandardTag {
    /// Whether this tag preserves leading whitespace after its name
    /// (`{@code}` and `{@literal}`).
    pub(super) fn keeps_white_space(self) -> bool {
        matches!(self, StandardTag::Code | StandardTag::Literal)
    }
}

/// Whether a standard tag may be written as a block tag, an inline tag, or
/// both.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TagForm {
    /// Block tag only (`@tag ...`).
    Block,
    /// Inline tag only (`{@tag ...}`).
    Inline,
    /// Both block and inline forms (`@return` and `{@return}`).
    Both,
}

/// A Java declaration kind that a documentation comment may document.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum DeclarationKind {
    /// A `module` declaration.
    Module = 1 << 0,
    /// A `package` declaration (`package-info.java`).
    Package = 1 << 1,
    /// A `class` declaration.
    Class = 1 << 2,
    /// An `interface` declaration.
    Interface = 1 << 3,
    /// An `enum` declaration.
    Enum = 1 << 4,
    /// A `record` declaration.
    Record = 1 << 5,
    /// An `@interface` annotation type declaration.
    Annotation = 1 << 6,
    /// A field declaration.
    Field = 1 << 7,
    /// An enum constant declaration.
    EnumConstant = 1 << 8,
    /// A method declaration.
    Method = 1 << 9,
    /// A constructor declaration.
    Constructor = 1 << 10,
}

/// A bitset of [`DeclarationKind`] values.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct DeclarationKinds(u16);

impl DeclarationKinds {
    /// The empty set of declaration kinds.
    pub const EMPTY: Self = Self(0);

    /// All type declarations (`class`, `interface`, `enum`, `record`,
    /// `@interface`).
    pub const TYPES: Self = Self(
        DeclarationKind::Class as u16
            | DeclarationKind::Interface as u16
            | DeclarationKind::Enum as u16
            | DeclarationKind::Record as u16
            | DeclarationKind::Annotation as u16,
    );

    /// Modules, packages, and all type declarations.
    pub const MODULE_PACKAGE_TYPES: Self = Self(
        DeclarationKind::Module as u16 | DeclarationKind::Package as u16 | Self::TYPES.0,
    );

    /// Declarations that may have type parameters, value parameters, or
    /// record components (`class`, `interface`, `record`, method,
    /// constructor).
    pub const PARAM_HOLDERS: Self = Self(
        DeclarationKind::Class as u16
            | DeclarationKind::Interface as u16
            | DeclarationKind::Record as u16
            | DeclarationKind::Method as u16
            | DeclarationKind::Constructor as u16,
    );

    /// Methods and constructors.
    pub const EXECUTABLES: Self =
        Self(DeclarationKind::Method as u16 | DeclarationKind::Constructor as u16);

    /// Every Java declaration kind.
    pub const ALL: Self = Self(
        Self::MODULE_PACKAGE_TYPES.0
            | DeclarationKind::Field as u16
            | DeclarationKind::EnumConstant as u16
            | Self::EXECUTABLES.0,
    );

    /// Creates a set containing a single [`DeclarationKind`].
    pub const fn of(kind: DeclarationKind) -> Self {
        Self(kind as u16)
    }

    /// Returns the union of `self` and `other`.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Returns whether `self` contains `kind`.
    pub const fn contains(self, kind: DeclarationKind) -> bool {
        (self.0 & (kind as u16)) != 0
    }

    /// Returns whether `self` contains no declaration kinds.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Whether a standard tag accepts or requires content or arguments.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TagContent {
    /// The tag takes no content (javac rejects any content).
    None,
    /// The tag accepts optional content or arguments.
    Optional,
    /// The tag expects content or arguments.
    Required,
}

/// Static specification of a standard javac 25 documentation comment tag.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct TagSpec {
    /// Enumerated identity of the tag.
    pub tag: StandardTag,
    /// Canonical tag name without `@`.
    pub name: &'static str,
    /// Whether the tag is block-only, inline-only, or both.
    pub form: TagForm,
    /// Whether the tag takes no content, optional content, or required
    /// content.
    pub content: TagContent,
    /// Whether the tag may appear more than once in the same comment.
    pub repeats: bool,
    /// Declaration kinds where this tag is permitted.
    pub applies_to: DeclarationKinds,
}

impl TagSpec {
    /// Returns whether this tag is only valid as an inline tag.
    pub const fn is_inline_only(&self) -> bool {
        matches!(self.form, TagForm::Inline)
    }

    /// Returns whether this tag is only valid as a block tag.
    pub const fn is_block_only(&self) -> bool {
        matches!(self.form, TagForm::Block)
    }

    /// Returns whether this tag accepts content (either [`TagContent::Optional`]
    /// or [`TagContent::Required`]).
    pub const fn takes_content(&self) -> bool {
        !matches!(self.content, TagContent::None)
    }

    /// Returns whether this tag may be used on `kind`.
    pub const fn applies_to(&self, kind: DeclarationKind) -> bool {
        self.applies_to.contains(kind)
    }
}

const SERIAL_TARGETS: DeclarationKinds = DeclarationKinds::of(DeclarationKind::Package)
    .union(DeclarationKinds::TYPES)
    .union(DeclarationKinds::of(DeclarationKind::Field));

/// Every standard block and inline tag recognized by javac 25, sorted by
/// name.
pub const STANDARD_TAGS: &[TagSpec] = &[
    TagSpec {
        tag: StandardTag::Author,
        name: "author",
        form: TagForm::Block,
        content: TagContent::Required,
        repeats: true,
        applies_to: DeclarationKinds::MODULE_PACKAGE_TYPES,
    },
    TagSpec {
        tag: StandardTag::Code,
        name: "code",
        form: TagForm::Inline,
        content: TagContent::Required,
        repeats: true,
        applies_to: DeclarationKinds::ALL,
    },
    TagSpec {
        tag: StandardTag::Deprecated,
        name: "deprecated",
        form: TagForm::Block,
        content: TagContent::Required,
        repeats: false,
        applies_to: DeclarationKinds::ALL,
    },
    TagSpec {
        tag: StandardTag::DocRoot,
        name: "docRoot",
        form: TagForm::Inline,
        content: TagContent::None,
        repeats: true,
        applies_to: DeclarationKinds::ALL,
    },
    TagSpec {
        tag: StandardTag::Exception,
        name: "exception",
        form: TagForm::Block,
        content: TagContent::Required,
        repeats: true,
        applies_to: DeclarationKinds::EXECUTABLES,
    },
    TagSpec {
        tag: StandardTag::Hidden,
        name: "hidden",
        form: TagForm::Block,
        content: TagContent::Optional,
        repeats: false,
        applies_to: DeclarationKinds::ALL,
    },
    TagSpec {
        tag: StandardTag::Index,
        name: "index",
        form: TagForm::Inline,
        content: TagContent::Required,
        repeats: true,
        applies_to: DeclarationKinds::ALL,
    },
    TagSpec {
        tag: StandardTag::InheritDoc,
        name: "inheritDoc",
        form: TagForm::Inline,
        content: TagContent::Optional,
        repeats: true,
        applies_to: DeclarationKinds::of(DeclarationKind::Method),
    },
    TagSpec {
        tag: StandardTag::Link,
        name: "link",
        form: TagForm::Inline,
        content: TagContent::Required,
        repeats: true,
        applies_to: DeclarationKinds::ALL,
    },
    TagSpec {
        tag: StandardTag::LinkPlain,
        name: "linkplain",
        form: TagForm::Inline,
        content: TagContent::Required,
        repeats: true,
        applies_to: DeclarationKinds::ALL,
    },
    TagSpec {
        tag: StandardTag::Literal,
        name: "literal",
        form: TagForm::Inline,
        content: TagContent::Required,
        repeats: true,
        applies_to: DeclarationKinds::ALL,
    },
    TagSpec {
        tag: StandardTag::Param,
        name: "param",
        form: TagForm::Block,
        content: TagContent::Required,
        repeats: true,
        applies_to: DeclarationKinds::PARAM_HOLDERS,
    },
    TagSpec {
        tag: StandardTag::Provides,
        name: "provides",
        form: TagForm::Block,
        content: TagContent::Required,
        repeats: true,
        applies_to: DeclarationKinds::of(DeclarationKind::Module),
    },
    TagSpec {
        tag: StandardTag::Return,
        name: "return",
        form: TagForm::Both,
        content: TagContent::Required,
        repeats: false,
        applies_to: DeclarationKinds::of(DeclarationKind::Method),
    },
    TagSpec {
        tag: StandardTag::See,
        name: "see",
        form: TagForm::Block,
        content: TagContent::Required,
        repeats: true,
        applies_to: DeclarationKinds::ALL,
    },
    TagSpec {
        tag: StandardTag::Serial,
        name: "serial",
        form: TagForm::Block,
        content: TagContent::Required,
        repeats: false,
        applies_to: SERIAL_TARGETS,
    },
    TagSpec {
        tag: StandardTag::SerialData,
        name: "serialData",
        form: TagForm::Block,
        content: TagContent::Required,
        repeats: false,
        applies_to: DeclarationKinds::of(DeclarationKind::Method),
    },
    TagSpec {
        tag: StandardTag::SerialField,
        name: "serialField",
        form: TagForm::Block,
        content: TagContent::Required,
        repeats: true,
        applies_to: DeclarationKinds::of(DeclarationKind::Field),
    },
    TagSpec {
        tag: StandardTag::Since,
        name: "since",
        form: TagForm::Block,
        content: TagContent::Required,
        repeats: true,
        applies_to: DeclarationKinds::ALL,
    },
    TagSpec {
        tag: StandardTag::Snippet,
        name: "snippet",
        form: TagForm::Inline,
        content: TagContent::Required,
        repeats: true,
        applies_to: DeclarationKinds::ALL,
    },
    TagSpec {
        tag: StandardTag::Spec,
        name: "spec",
        form: TagForm::Block,
        content: TagContent::Required,
        repeats: true,
        applies_to: DeclarationKinds::ALL,
    },
    TagSpec {
        tag: StandardTag::Summary,
        name: "summary",
        form: TagForm::Inline,
        content: TagContent::Required,
        repeats: false,
        applies_to: DeclarationKinds::ALL,
    },
    TagSpec {
        tag: StandardTag::SystemProperty,
        name: "systemProperty",
        form: TagForm::Inline,
        content: TagContent::Required,
        repeats: true,
        applies_to: DeclarationKinds::ALL,
    },
    TagSpec {
        tag: StandardTag::Throws,
        name: "throws",
        form: TagForm::Block,
        content: TagContent::Required,
        repeats: true,
        applies_to: DeclarationKinds::EXECUTABLES,
    },
    TagSpec {
        tag: StandardTag::Uses,
        name: "uses",
        form: TagForm::Block,
        content: TagContent::Required,
        repeats: true,
        applies_to: DeclarationKinds::of(DeclarationKind::Module),
    },
    TagSpec {
        tag: StandardTag::Value,
        name: "value",
        form: TagForm::Inline,
        content: TagContent::Optional,
        repeats: true,
        applies_to: DeclarationKinds::ALL,
    },
    TagSpec {
        tag: StandardTag::Version,
        name: "version",
        form: TagForm::Block,
        content: TagContent::Required,
        repeats: false,
        applies_to: DeclarationKinds::MODULE_PACKAGE_TYPES,
    },
];

/// Looks up a standard javac 25 tag specification by name (without `@`).
pub fn lookup_tag(name: &str) -> Option<&'static TagSpec> {
    STANDARD_TAGS
        .binary_search_by_key(&name, |spec| spec.name)
        .ok()
        .map(|i| &STANDARD_TAGS[i])
}
