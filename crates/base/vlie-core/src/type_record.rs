// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pure structural type-observation records shared between semantic inference,
//! daemon output, and compiler conformance fixtures.

use serde::{Deserialize, Serialize};

/// Nullability in the shared representation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TypeNullability {
    /// A Java type without nullability information.
    #[default]
    Unknown,
    /// A type that excludes null.
    NotNull,
    /// A type that includes null.
    Nullable,
}

/// Use-site variance of a type argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TypeVariance {
    /// An exact type argument.
    Invariant,
    /// An upper-bounded projection.
    Out,
    /// A lower-bounded projection.
    In,
    /// An unbounded projection.
    Star,
}

/// One type argument in a nominal type.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SemanticArgument {
    /// The argument's use-site variance.
    pub variance: TypeVariance,
    /// The projected type, absent only on a star projection.
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub ty: Option<SemanticType>,
}

/// A compiler-independent semantic type, with structural equality and
/// qualified nominal names.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SemanticType {
    /// The structure of the type.
    #[serde(flatten)]
    pub shape: SemanticShape,
    /// Top-level nullability (flexible types retain both bounds).
    #[serde(default)]
    pub nullability: TypeNullability,
}

/// The shape of a semantic type without its outer nullability.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SemanticShape {
    /// A named class or interface and its arguments, in declaration order.
    Nominal {
        /// Qualified name of the declaration.
        name: String,
        /// Its type arguments, before any enclosing type's arguments.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        arguments: Vec<SemanticArgument>,
        /// The enclosing parameterized instance type, when applicable.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outer: Option<Box<SemanticType>>,
    },
    /// A Java primitive value type.
    Primitive {
        /// Lowercase language name, for example `int`.
        name: String,
    },
    /// Java's void type.
    Void,
    /// The uninhabited type, or the null type when nullable.
    Bottom,
    /// An erroneous type retained by compiler recovery.
    Error,
    /// A Java array type.
    Array {
        /// Element type.
        element: Box<SemanticType>,
    },
    /// A callable signature or structural function type.
    Function {
        /// Value parameter types in order.
        #[serde(default)]
        parameters: Vec<SemanticType>,
        /// Return type.
        result: Box<SemanticType>,
        /// Extension receiver type, if present.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        receiver: Option<Box<SemanticType>>,
        /// Whether the function is suspending.
        #[serde(default)]
        suspend: bool,
    },
    /// A declared type parameter.
    TypeParameter {
        /// Name of the declared parameter.
        name: String,
    },
    /// A conjunction of types (including definitely non-null parameters).
    Intersection {
        /// Constituents, compared without ordering.
        types: Vec<SemanticType>,
    },
    /// A disjunction, such as a Java multi-catch type.
    Union {
        /// Alternatives, compared without ordering.
        types: Vec<SemanticType>,
    },
    /// A flexible type that lies between two bounds.
    Flexible {
        /// Lower bound.
        lower: Box<SemanticType>,
        /// Upper bound.
        upper: Box<SemanticType>,
    },
    /// A captured type variable.
    Captured {
        /// Optional lower bound.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lower: Option<Box<SemanticType>>,
        /// Upper bound.
        upper: Box<SemanticType>,
    },
    /// An anonymous type, described through its supertypes.
    Anonymous {
        /// Its supertypes.
        types: Vec<SemanticType>,
    },
    /// Reference to a capture already being written in a recursive bound.
    CaptureRef,
    /// An ordered list of inferred type arguments.
    Tuple {
        /// Elements in declaration order.
        types: Vec<SemanticType>,
    },
}

impl SemanticType {
    /// A type of the given shape and nullability.
    pub fn new(shape: SemanticShape, nullability: TypeNullability) -> Self {
        Self { shape, nullability }
    }

    /// Canonicalize conjunctions and recursively normalize every component.
    pub fn normalize(mut self) -> Self {
        self.normalize_in_place();
        self
    }

    /// Normalize this semantic type in place.
    pub fn normalize_in_place(&mut self) {
        match &mut self.shape {
            SemanticShape::Nominal {
                arguments, outer, ..
            } => {
                for argument in arguments {
                    if let Some(ty) = &mut argument.ty {
                        ty.normalize_in_place();
                    }
                }
                if let Some(outer) = outer {
                    outer.normalize_in_place();
                }
            }
            SemanticShape::Array { element } => element.normalize_in_place(),
            SemanticShape::Function {
                parameters,
                result,
                receiver,
                ..
            } => {
                for ty in parameters {
                    ty.normalize_in_place();
                }
                result.normalize_in_place();
                if let Some(ty) = receiver {
                    ty.normalize_in_place();
                }
            }
            SemanticShape::Intersection { types }
            | SemanticShape::Union { types }
            | SemanticShape::Anonymous { types } => {
                for ty in types.iter_mut() {
                    ty.normalize_in_place();
                }
                types.sort();
                types.dedup();
            }
            SemanticShape::Tuple { types } => {
                for ty in types {
                    ty.normalize_in_place();
                }
                self.nullability = TypeNullability::Unknown;
            }
            SemanticShape::Flexible { lower, upper } => {
                lower.normalize_in_place();
                upper.normalize_in_place();
                self.nullability = TypeNullability::Unknown;
            }
            SemanticShape::Captured { lower, upper } => {
                if let Some(ty) = lower {
                    ty.normalize_in_place();
                }
                upper.normalize_in_place();
            }
            SemanticShape::Primitive { .. } | SemanticShape::Void | SemanticShape::Error => {
                self.nullability = TypeNullability::NotNull;
            }
            SemanticShape::Bottom
            | SemanticShape::TypeParameter { .. }
            | SemanticShape::CaptureRef => {}
        }
    }
}

/// One-based line and UTF-16 column within one source file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TypePosition {
    /// The line, starting at 1.
    pub line: u32,
    /// The column, starting at 1 and counting UTF-16 code units.
    pub column: u32,
}

/// A half-open source range, independent of the compiler's working directory.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TypeSourceRange {
    /// Logical file name in the project or fixture.
    pub file: String,
    /// Inclusive start.
    pub start: TypePosition,
    /// Exclusive end.
    pub end: TypePosition,
}

/// Kind of type observed at one source range.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TypeRole {
    /// The attributed type of an expression.
    Expression,
    /// Type of a declaration without a written type.
    Declaration,
    /// Type arguments inferred for an invocation or constructor.
    TypeArguments,
    /// Substituted callable signature at the invocation.
    Signature,
    /// Contextual expected type of an expression.
    Expected,
}

/// A normalized type observation belonging to one logical source file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TypeRecord {
    /// Position of the observation.
    pub range: TypeSourceRange,
    /// What type is observed at the position.
    pub role: TypeRole,
    /// The observed semantic type.
    #[serde(rename = "type")]
    pub ty: SemanticType,
}

/// One index for conversion from UTF-8 byte positions and compiler UTF-16
/// offsets into the shared line/column coordinates.
pub struct TypeCoordinates<'a> {
    source: &'a str,
    lines: Vec<(usize, usize)>,
    len_utf16: usize,
}

impl<'a> TypeCoordinates<'a> {
    /// Index the file's line boundaries once, including CRLF line breaks.
    pub fn new(source: &'a str) -> Self {
        let mut lines = vec![(0, 0)];
        let mut utf16 = 0;
        let mut characters = source.char_indices().peekable();
        while let Some((byte, ch)) = characters.next() {
            utf16 += ch.len_utf16();
            if ch == '\n' || (ch == '\r' && characters.peek().is_none_or(|(_, next)| *next != '\n'))
            {
                lines.push((byte + 1, utf16));
            }
        }
        Self {
            source,
            lines,
            len_utf16: utf16,
        }
    }

    /// Convert a byte offset at a UTF-8 character boundary.
    pub fn byte_position(&self, byte: usize) -> Option<TypePosition> {
        if !self.source.is_char_boundary(byte) {
            return None;
        }
        let line = self
            .lines
            .partition_point(|(start, _)| *start <= byte)
            .checked_sub(1)?;
        let (start, _) = self.lines[line];
        let count = self.source[start..byte].encode_utf16().count();
        Some(TypePosition {
            line: u32::try_from(line + 1).ok()?,
            column: u32::try_from(count + 1).ok()?,
        })
    }

    /// Convert a compiler UTF-16 offset.
    pub fn utf16_position(&self, unit: usize) -> Option<TypePosition> {
        if unit > self.len_utf16 {
            return None;
        }
        let line = self
            .lines
            .partition_point(|(_, start)| *start <= unit)
            .checked_sub(1)?;
        let (_, start) = self.lines[line];
        Some(TypePosition {
            line: u32::try_from(line + 1).ok()?,
            column: u32::try_from(unit - start + 1).ok()?,
        })
    }
}
