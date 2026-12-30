// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Structural compiler and analyzer type observations at source positions.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod compact;

/// The current compiler type sidecar format.
pub const TYPE_SCHEMA: u32 = 2;
/// File name suffix appended to the source fixture's name.
pub const TYPE_SIDECAR_SUFFIX: &str = ".types.json";
/// Prefix of a JSON observation on the reference compiler helper's output.
pub const TYPE_ROW_PREFIX: &str = "VLIE_TYPE\t";

/// Decode structural compiler records, including javac's attributed array
/// types in fixtures beyond the JVM's 255-dimension limit. Bound the depth of
/// malformed input before using a larger stack for deeply nested valid JSON.
pub fn decode_type_json<T: serde::de::DeserializeOwned + Send>(
    source: &[u8],
) -> Result<T, serde_json::Error> {
    let mut depth = 0usize;
    let mut maximum = 0usize;
    let mut quoted = false;
    let mut escaped = false;
    for &byte in source {
        if quoted {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                quoted = false;
            }
            continue;
        }
        match byte {
            b'"' => quoted = true,
            b'[' | b'{' => {
                depth += 1;
                maximum = maximum.max(depth);
                if maximum > 512 {
                    return Err(serde::de::Error::custom(
                        "compiler type JSON exceeds maximum nesting of 512",
                    ));
                }
            }
            b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    if maximum <= 96 {
        return serde_json::from_slice(source);
    }
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn_scoped(scope, || {
                let mut decoder = serde_json::Deserializer::from_slice(source);
                decoder.disable_recursion_limit();
                let value = T::deserialize(&mut decoder)?;
                decoder.end()?;
                Ok(value)
            })
            .map_err(serde_json::Error::io)?
            .join()
            .map_err(|_| serde::de::Error::custom("deep compiler type JSON decoding failed"))?
    })
}

/// Hash the compiler's inputs and the number of fixture header lines.
/// Unlike a diagnostic verdict, type records address complete source ranges;
/// adding a metadata header shifts those positions. Replacing the verdict
/// line's value does not change the hash or any source line's position.
pub fn fixture_type_hash(source: &[u8]) -> String {
    let source_hash = crate::fixture_source_hash(source);
    let header_lines = crate::FixtureHeaderSplit::parse(source).lines.len();
    let inputs = format!("{source_hash}:{header_lines}");
    crate::ContentHash::of_bytes(inputs.as_bytes()).as_bytes()[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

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

    fn normalize_in_place(&mut self) {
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

/// A type observation emitted directly by a compiler helper. Offsets count
/// UTF-16 units from the beginning of the file that the compiler saw.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompilerTypeRow {
    /// Absolute compiler input path.
    pub path: String,
    /// Inclusive UTF-16 offset.
    pub start: usize,
    /// Exclusive UTF-16 offset.
    pub end: usize,
    /// Optional compiler-decoded start, for non-UTF-8 sources.
    #[serde(default)]
    pub start_position: Option<TypePosition>,
    /// Optional compiler-decoded end, for non-UTF-8 sources.
    #[serde(default)]
    pub end_position: Option<TypePosition>,
    /// Which attributed type is observed.
    pub role: TypeRole,
    /// The attributed type itself.
    #[serde(rename = "type")]
    pub ty: SemanticType,
}

impl CompilerTypeRow {
    /// Convert offsets against the actual compiler input to a logical record.
    pub fn into_record(self, file: String, source: &str) -> Result<TypeRecord, String> {
        self.into_record_at(file, &TypeCoordinates::new(source))
    }

    /// Convert offsets using an index shared by all observations of a file.
    pub fn into_record_at(
        self,
        file: String,
        coordinates: &TypeCoordinates<'_>,
    ) -> Result<TypeRecord, String> {
        if self.start >= self.end {
            return Err(format!(
                "empty or reversed compiler type range in {file}: {}..{}",
                self.start, self.end
            ));
        }
        let start = self
            .start_position
            .or_else(|| coordinates.utf16_position(self.start))
            .ok_or_else(|| format!("invalid compiler type start in {file}: {}", self.start))?;
        let end = self
            .end_position
            .or_else(|| coordinates.utf16_position(self.end))
            .ok_or_else(|| format!("invalid compiler type end in {file}: {}", self.end))?;
        if start >= end || start.line == 0 || start.column == 0 || end.line == 0 || end.column == 0
        {
            return Err(format!(
                "invalid compiler type range in {file}: {start:?}..{end:?}"
            ));
        }
        Ok(TypeRecord {
            range: TypeSourceRange { file, start, end },
            role: self.role,
            ty: self.ty.normalize(),
        })
    }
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

/// A disagreement at one source range and role. Empty sides represent
/// entries absent from one implementation.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TypeDifference {
    /// Source location of the disagreement.
    pub range: TypeSourceRange,
    /// The kind of type compared.
    pub role: TypeRole,
    /// Types observed by the reference compiler.
    pub compiler: Vec<SemanticType>,
    /// Types observed by the analyzer.
    pub vlie: Vec<SemanticType>,
}

impl std::fmt::Display for TypeDifference {
    fn fmt(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            fmt,
            "{}:{}:{}-{}:{} {:?}: compiler {:?}; Vlie {:?}",
            self.range.file,
            self.range.start.line,
            self.range.start.column,
            self.range.end.line,
            self.range.end.column,
            self.role,
            self.compiler,
            self.vlie
        )
    }
}

/// The counts and exact disagreements of one type comparison.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypeComparison {
    /// Number of distinct source-range/role positions in the union.
    pub compared: usize,
    /// Number of equal positions.
    pub equal: usize,
    /// Positions with different or absent observations.
    pub differences: Vec<TypeDifference>,
}

/// Compare normalized observations at every range and role from either side.
pub fn compare_types(compiler: &[TypeRecord], vlie: &[TypeRecord]) -> TypeComparison {
    type Site = (TypeSourceRange, TypeRole);
    fn group(records: &[TypeRecord]) -> BTreeMap<Site, BTreeSet<SemanticType>> {
        let mut grouped: BTreeMap<Site, BTreeSet<SemanticType>> = BTreeMap::new();
        for record in records {
            grouped
                .entry((record.range.clone(), record.role))
                .or_default()
                .insert(record.ty.clone().normalize());
        }
        grouped
    }
    let mut compiler = group(compiler);
    let mut vlie = group(vlie);
    let sites: BTreeSet<Site> = compiler.keys().chain(vlie.keys()).cloned().collect();
    let mut result = TypeComparison {
        compared: sites.len(),
        ..TypeComparison::default()
    };
    for (range, role) in sites {
        let key = (range.clone(), role);
        let expected = compiler.remove(&key).unwrap_or_default();
        let actual = vlie.remove(&key).unwrap_or_default();
        if expected == actual {
            result.equal += 1;
        } else {
            result.differences.push(TypeDifference {
                range,
                role,
                compiler: expected.into_iter().collect(),
                vlie: actual.into_iter().collect(),
            });
        }
    }
    result
}

/// A tracked compiler/analyzer disagreement. The exact difference must still
/// exist; removing it is a separate, actionable change to the record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownTypeDifference {
    /// The expected discrepancy, including both sides.
    pub difference: TypeDifference,
    /// Cause of the discrepancy, recorded after investigation.
    pub reason: String,
    /// GitHub issue number tracking that cause.
    pub issue: u32,
}

/// Serialized compiler type record beside a source fixture.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypeSnapshot {
    /// The sidecar schema version.
    pub schema: u32,
    /// Each reference compiler used, with its pinned version.
    pub compilers: BTreeMap<String, String>,
    /// Hash of compiler inputs and source-position-affecting header length.
    pub source_hash: String,
    /// Normalized compiler observations, sorted for stable diffs.
    pub records: Vec<TypeRecord>,
    /// Attribution failures reported by a reference compiler after it has
    /// supplied the observations that remain available. These notes describe
    /// the capture and do not exempt any difference in the comparison.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub capture_notes: BTreeMap<String, Vec<String>>,
    /// Exact, justified and tracked existing type mismatches.
    #[serde(default)]
    pub known_differences: Vec<KnownTypeDifference>,
}

impl TypeSnapshot {
    /// Create a freshly recorded compiler sidecar.
    pub fn new(
        compilers: BTreeMap<String, String>,
        source_hash: String,
        mut records: Vec<TypeRecord>,
    ) -> Self {
        for record in &mut records {
            record.ty.normalize_in_place();
        }
        records.sort();
        records.dedup();
        Self {
            schema: TYPE_SCHEMA,
            compilers,
            source_hash,
            records,
            capture_notes: BTreeMap::new(),
            known_differences: Vec::new(),
        }
    }

    /// Validate the schema, all compiler versions and fixture inputs.
    pub fn validate(
        &self,
        compilers: &BTreeMap<String, String>,
        source_hash: &str,
    ) -> Result<(), String> {
        if self.schema != TYPE_SCHEMA {
            return Err(format!(
                "type record schema {} is stale (expected {TYPE_SCHEMA})",
                self.schema
            ));
        }
        if &self.compilers != compilers {
            return Err(format!(
                "type record compilers {:?} are stale (expected {compilers:?})",
                self.compilers
            ));
        }
        if self.source_hash != source_hash {
            return Err(format!(
                "type record source hash {} is stale (expected {source_hash})",
                self.source_hash
            ));
        }
        Ok(())
    }

    /// Reports each new disagreement, invalid known record and known
    /// discrepancy that disappeared. No compiler is run here.
    pub fn disagreements(&self, vlie: &[TypeRecord]) -> Vec<String> {
        let comparison = compare_types(&self.records, vlie);
        let mut actual: BTreeSet<TypeDifference> = comparison.differences.into_iter().collect();
        let mut problems = Vec::new();
        let mut seen = BTreeSet::new();
        for known in &self.known_differences {
            if known.reason.trim().is_empty() || known.issue == 0 {
                problems.push(format!(
                    "known type difference needs a reason and issue: {}",
                    known.difference
                ));
            }
            if !seen.insert(&known.difference) {
                problems.push(format!(
                    "duplicate known type difference: {}",
                    known.difference
                ));
            } else if !actual.remove(&known.difference) {
                problems.push(format!(
                    "recorded type difference (#{}) no longer exists: {}",
                    known.issue, known.difference
                ));
            }
        }
        problems.extend(actual.into_iter().map(|difference| difference.to_string()));
        problems
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_records_decode_deep_attributed_array() {
        let mut json =
            String::from(r#"{"kind":"primitive","name":"int","nullability":"not_null"}"#);
        for _ in 0..256 {
            json = format!(r#"{{"kind":"array","element":{json},"nullability":"unknown"}}"#);
        }
        let ty: SemanticType = decode_type_json(json.as_bytes()).expect("deep attributed array");
        let mut element = &ty;
        for _ in 0..256 {
            let SemanticShape::Array {
                element: array_element,
            } = &element.shape
            else {
                panic!("expected one array dimension");
            };
            element = array_element;
        }
        assert!(matches!(&element.shape, SemanticShape::Primitive { name } if name == "int"));
        let malformed = "[".repeat(513) + &"]".repeat(513);
        assert!(decode_type_json::<serde_json::Value>(malformed.as_bytes()).is_err());
    }

    fn record(name: &str, column: u32) -> TypeRecord {
        TypeRecord {
            range: TypeSourceRange {
                file: "Example.kt".into(),
                start: TypePosition { line: 2, column },
                end: TypePosition {
                    line: 2,
                    column: column + 1,
                },
            },
            role: TypeRole::Expression,
            ty: SemanticType::new(
                SemanticShape::Nominal {
                    name: name.into(),
                    arguments: Vec::new(),
                    outer: None,
                },
                TypeNullability::NotNull,
            ),
        }
    }

    #[test]
    fn type_records_compare_mismatches_and_both_missing_sides() {
        let compiler = [
            record("kotlin.Int", 1),
            record("kotlin.String", 3),
            record("kotlin.Int", 5),
        ];
        let vlie = [
            record("kotlin.Int", 1),
            record("kotlin.Boolean", 3),
            record("kotlin.Int", 7),
        ];
        let result = compare_types(&compiler, &vlie);
        assert_eq!(
            (result.compared, result.equal, result.differences.len()),
            (4, 1, 3)
        );
        let difference = result.differences[0].to_string();
        assert!(
            difference.contains("Example.kt:2:3")
                && difference.contains("kotlin.String")
                && difference.contains("kotlin.Boolean")
        );
        assert!(result.differences[1].vlie.is_empty());
        assert!(result.differences[2].compiler.is_empty());
    }

    #[test]
    fn type_records_normalize_intersections_but_preserve_projections() {
        let a = record("example.A", 1).ty;
        let b = record("example.B", 1).ty;
        let left = SemanticType::new(
            SemanticShape::Intersection {
                types: vec![a.clone(), b.clone(), a],
            },
            TypeNullability::NotNull,
        );
        let right = SemanticType::new(
            SemanticShape::Intersection {
                types: vec![b, record("example.A", 1).ty],
            },
            TypeNullability::NotNull,
        );
        assert_eq!(left.clone().normalize(), right.normalize());
        let projected = |variance| {
            SemanticType::new(
                SemanticShape::Nominal {
                    name: "example.Box".into(),
                    arguments: vec![SemanticArgument {
                        variance,
                        ty: Some(left.clone()),
                    }],
                    outer: None,
                },
                TypeNullability::NotNull,
            )
            .normalize()
        };
        assert_ne!(projected(TypeVariance::In), projected(TypeVariance::Out));
        assert_ne!(
            projected(TypeVariance::Out),
            projected(TypeVariance::Invariant)
        );
    }

    #[test]
    fn type_records_hash_stales_on_header_insertion_but_not_verdict_replacement() {
        let source = b"//! verdict: javac 27.0.1.1 accept h=x\nclass A {}\n";
        let shifted = b"//! expect: none\n//! verdict: javac 27.0.1.1 accept h=x\nclass A {}\n";
        let renewed = b"//! verdict: javac 27.0.1.1 accept h=abcdef\nclass A {}\n";
        assert_eq!(
            crate::fixture_source_hash(source),
            crate::fixture_source_hash(shifted)
        );
        assert_ne!(fixture_type_hash(source), fixture_type_hash(shifted));
        assert_eq!(fixture_type_hash(source), fixture_type_hash(renewed));
    }

    #[test]
    fn type_records_stale_and_resolved_differences_fail() {
        let compilers = BTreeMap::from([("kotlinc".into(), "2.5.0".into())]);
        let compiler = vec![record("kotlin.Int", 2)];
        let vlie = vec![record("kotlin.String", 2)];
        let mut snapshot = TypeSnapshot::new(compilers.clone(), "hash".into(), compiler.clone());
        assert!(snapshot.validate(&compilers, "other").is_err());
        assert!(snapshot.validate(&BTreeMap::new(), "hash").is_err());
        assert!(snapshot.validate(&compilers, "hash").is_ok());
        let comparison = compare_types(&compiler, &vlie);
        snapshot.known_differences.push(KnownTypeDifference {
            difference: comparison.differences[0].clone(),
            reason: "inference defect".into(),
            issue: 3698,
        });
        assert!(snapshot.disagreements(&vlie).is_empty());
        assert!(snapshot.disagreements(&compiler)[0].contains("no longer exists"));
    }

    #[test]
    fn type_records_use_utf16_columns_even_after_supplementary_characters() {
        let source = "a𐀀b\r\nc\rd";
        let coordinates = TypeCoordinates::new(source);
        let b = source.find('b').expect("b");
        assert_eq!(
            coordinates.byte_position(b),
            Some(TypePosition { line: 1, column: 4 })
        );
        assert_eq!(coordinates.utf16_position(3), coordinates.byte_position(b));
        let c = source.find('c').expect("c");
        assert_eq!(
            coordinates.byte_position(c),
            Some(TypePosition { line: 2, column: 1 })
        );
        assert_eq!(coordinates.utf16_position(6), coordinates.byte_position(c));
        let d = source.find('d').expect("d");
        assert_eq!(
            coordinates.byte_position(d),
            Some(TypePosition { line: 3, column: 1 })
        );
        assert_eq!(coordinates.utf16_position(8), coordinates.byte_position(d));
    }
}
