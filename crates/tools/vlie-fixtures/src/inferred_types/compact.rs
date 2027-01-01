// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compact, line-oriented JSON persistence for structural type snapshots.
//! Compiler row and oracle reports retain their separate structural JSON API.

use super::*;
use serde_json::{Value, json};
use std::fmt::Write as _;

fn default_nullability(shape: &SemanticShape) -> TypeNullability {
    match shape {
        SemanticShape::Primitive { .. }
        | SemanticShape::Void
        | SemanticShape::Error
        | SemanticShape::Bottom => TypeNullability::NotNull,
        _ => TypeNullability::Unknown,
    }
}

fn name_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '$')
}

fn primitive_name(name: &str) -> bool {
    matches!(
        name,
        "boolean" | "byte" | "short" | "int" | "long" | "char" | "float" | "double"
    )
}

fn write_name(out: &mut String, name: &str) {
    if !name.is_empty() && name.chars().all(name_character) {
        out.push_str(name);
    } else {
        out.push('`');
        for character in name.chars() {
            if matches!(character, '`' | '\\') {
                out.push('\\');
            }
            out.push(character);
        }
        out.push('`');
    }
}

fn write_list(out: &mut String, types: &[SemanticType]) -> Result<(), String> {
    for (index, ty) in types.iter().enumerate() {
        if index != 0 {
            out.push(',');
        }
        write_type(out, ty)?;
    }
    Ok(())
}

fn write_type(out: &mut String, ty: &SemanticType) -> Result<(), String> {
    match &ty.shape {
        SemanticShape::Nominal {
            name,
            arguments,
            outer,
        } => {
            if name.is_empty() {
                return Err("missing nominal type name".into());
            }
            write_name(out, name);
            if !arguments.is_empty() {
                out.push('<');
                for (index, argument) in arguments.iter().enumerate() {
                    if index != 0 {
                        out.push(',');
                    }
                    match (argument.variance, &argument.ty) {
                        (TypeVariance::Star, None) => out.push('*'),
                        (variance, Some(ty)) if variance != TypeVariance::Star => {
                            match variance {
                                TypeVariance::Out => out.push('+'),
                                TypeVariance::In => out.push('-'),
                                TypeVariance::Invariant => {}
                                TypeVariance::Star => unreachable!(),
                            }
                            write_type(out, ty)?;
                        }
                        _ => return Err("invalid semantic type projection".into()),
                    }
                }
                out.push('>');
            }
            if let Some(outer) = outer {
                out.push('{');
                write_type(out, outer)?;
                out.push('}');
            }
        }
        SemanticShape::Primitive { name } => {
            if !primitive_name(name) {
                return Err("invalid primitive type name".into());
            }
            out.push(':');
            write_name(out, name);
        }
        SemanticShape::Void => out.push_str(":void"),
        SemanticShape::Bottom => out.push_str(":bottom"),
        SemanticShape::Error => out.push_str(":error"),
        SemanticShape::CaptureRef => out.push_str(":ref"),
        SemanticShape::TypeParameter { name } => {
            if name.is_empty() {
                return Err("missing type parameter name".into());
            }
            out.push('\'');
            write_name(out, name);
        }
        SemanticShape::Array { element } => {
            write_type(out, element)?;
            out.push_str("[]");
        }
        SemanticShape::Function {
            parameters,
            result,
            receiver,
            suspend,
        } => {
            out.push_str(if *suspend { "s(" } else { "f(" });
            if let Some(receiver) = receiver {
                write_type(out, receiver)?;
            }
            out.push(';');
            write_list(out, parameters)?;
            out.push(';');
            write_type(out, result)?;
            out.push(')');
        }
        SemanticShape::Intersection { types }
        | SemanticShape::Union { types }
        | SemanticShape::Anonymous { types }
        | SemanticShape::Tuple { types } => {
            let prefix = match ty.shape {
                SemanticShape::Intersection { .. } => "i(",
                SemanticShape::Union { .. } => "u(",
                SemanticShape::Anonymous { .. } => "a(",
                SemanticShape::Tuple { .. } => "t(",
                _ => unreachable!(),
            };
            out.push_str(prefix);
            write_list(out, types)?;
            out.push(')');
        }
        SemanticShape::Flexible { lower, upper } => {
            out.push_str("x(");
            write_type(out, lower)?;
            out.push(',');
            write_type(out, upper)?;
            out.push(')');
        }
        SemanticShape::Captured { lower, upper } => {
            out.push_str("c(");
            if let Some(lower) = lower {
                write_type(out, lower)?;
            }
            out.push(',');
            write_type(out, upper)?;
            out.push(')');
        }
    }
    if ty.nullability != default_nullability(&ty.shape) {
        out.push(match ty.nullability {
            TypeNullability::Unknown => '~',
            TypeNullability::NotNull => '!',
            TypeNullability::Nullable => '?',
        });
    }
    Ok(())
}

fn type_text(ty: &SemanticType) -> Result<String, String> {
    let mut out = String::new();
    write_type(&mut out, ty)?;
    Ok(out)
}

struct TypeParser<'a> {
    remaining: &'a str,
}

impl TypeParser<'_> {
    fn take(&mut self, prefix: &str) -> bool {
        if let Some(rest) = self.remaining.strip_prefix(prefix) {
            self.remaining = rest;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, prefix: &str) -> Result<(), String> {
        if self.take(prefix) {
            Ok(())
        } else {
            Err(format!("expected {prefix:?} in type"))
        }
    }

    fn name(&mut self) -> Result<String, String> {
        if self.take("`") {
            let mut out = String::new();
            while let Some(character) = self.remaining.chars().next() {
                self.remaining = &self.remaining[character.len_utf8()..];
                match character {
                    '`' if !out.is_empty() => return Ok(out),
                    '`' => return Err("empty type name".into()),
                    '\\' => {
                        let escaped = self
                            .remaining
                            .chars()
                            .next()
                            .ok_or("incomplete name escape")?;
                        if !matches!(escaped, '`' | '\\') {
                            return Err("invalid name escape".into());
                        }
                        self.remaining = &self.remaining[escaped.len_utf8()..];
                        out.push(escaped);
                    }
                    _ => out.push(character),
                }
            }
            return Err("unterminated type name".into());
        }
        let len = self
            .remaining
            .find(|character| !name_character(character))
            .unwrap_or(self.remaining.len());
        if len == 0 {
            return Err("missing type name".into());
        }
        let result = self.remaining[..len].to_string();
        self.remaining = &self.remaining[len..];
        Ok(result)
    }

    fn with_nullability(&mut self, shape: SemanticShape) -> SemanticType {
        let nullability = if self.take("!") {
            TypeNullability::NotNull
        } else if self.take("?") {
            TypeNullability::Nullable
        } else if self.take("~") {
            TypeNullability::Unknown
        } else {
            default_nullability(&shape)
        };
        SemanticType::new(shape, nullability)
    }

    fn list(&mut self, close: &str, depth: usize) -> Result<Vec<SemanticType>, String> {
        let mut types = Vec::new();
        if self.remaining.starts_with(close) {
            return Ok(types);
        }
        loop {
            types.push(self.ty(depth)?);
            if !self.take(",") {
                break;
            }
        }
        Ok(types)
    }

    fn arguments(&mut self, depth: usize) -> Result<Vec<SemanticArgument>, String> {
        let mut arguments = Vec::new();
        if !self.take("<") {
            return Ok(arguments);
        }
        loop {
            let argument = if self.take("*") {
                SemanticArgument {
                    variance: TypeVariance::Star,
                    ty: None,
                }
            } else {
                let variance = if self.take("+") {
                    TypeVariance::Out
                } else if self.take("-") {
                    TypeVariance::In
                } else {
                    TypeVariance::Invariant
                };
                SemanticArgument {
                    variance,
                    ty: Some(self.ty(depth)?),
                }
            };
            arguments.push(argument);
            if !self.take(",") {
                break;
            }
        }
        self.expect(">")?;
        Ok(arguments)
    }

    fn ty(&mut self, depth: usize) -> Result<SemanticType, String> {
        if depth > 512 {
            return Err("semantic type exceeds maximum nesting of 512".into());
        }
        let next_depth = depth + 1;
        let shape = if self.take(":") {
            match self.name()?.as_str() {
                "void" => SemanticShape::Void,
                "bottom" => SemanticShape::Bottom,
                "error" => SemanticShape::Error,
                "ref" => SemanticShape::CaptureRef,
                name if primitive_name(name) => SemanticShape::Primitive { name: name.into() },
                _ => return Err("invalid primitive type name".into()),
            }
        } else if self.take("'") {
            SemanticShape::TypeParameter { name: self.name()? }
        } else if self.remaining.starts_with("f(") || self.remaining.starts_with("s(") {
            let suspend = self.take("s(");
            if !suspend {
                self.expect("f(")?;
            }
            let receiver = if self.remaining.starts_with(';') {
                None
            } else {
                Some(Box::new(self.ty(next_depth)?))
            };
            self.expect(";")?;
            let parameters = self.list(";", next_depth)?;
            self.expect(";")?;
            let result = Box::new(self.ty(next_depth)?);
            self.expect(")")?;
            SemanticShape::Function {
                parameters,
                result,
                receiver,
                suspend,
            }
        } else if self.remaining.starts_with("x(") || self.remaining.starts_with("c(") {
            let captured = self.take("c(");
            if !captured {
                self.expect("x(")?;
            }
            let lower = if captured && self.remaining.starts_with(',') {
                None
            } else {
                Some(Box::new(self.ty(next_depth)?))
            };
            self.expect(",")?;
            let upper = Box::new(self.ty(next_depth)?);
            self.expect(")")?;
            if captured {
                SemanticShape::Captured { lower, upper }
            } else {
                SemanticShape::Flexible {
                    lower: lower.ok_or("missing flexible lower bound")?,
                    upper,
                }
            }
        } else if let Some(prefix) = ["i(", "u(", "a(", "t("]
            .into_iter()
            .find(|prefix| self.remaining.starts_with(prefix))
        {
            self.expect(prefix)?;
            let types = self.list(")", next_depth)?;
            self.expect(")")?;
            match prefix {
                "i(" => SemanticShape::Intersection { types },
                "u(" => SemanticShape::Union { types },
                "a(" => SemanticShape::Anonymous { types },
                "t(" => SemanticShape::Tuple { types },
                _ => unreachable!(),
            }
        } else {
            let name = self.name()?;
            let arguments = self.arguments(next_depth)?;
            let outer = if self.take("{") {
                let outer = Box::new(self.ty(next_depth)?);
                self.expect("}")?;
                Some(outer)
            } else {
                None
            };
            SemanticShape::Nominal {
                name,
                arguments,
                outer,
            }
        };
        let mut ty = self.with_nullability(shape);
        let mut array_depth = depth;
        while self.take("[]") {
            array_depth += 1;
            if array_depth > 512 {
                return Err("semantic array type exceeds maximum nesting of 512".into());
            }
            ty = self.with_nullability(SemanticShape::Array {
                element: Box::new(ty),
            });
        }
        Ok(ty)
    }
}

fn parse_type(text: &str) -> Result<SemanticType, String> {
    let parse = || {
        let mut parser = TypeParser { remaining: text };
        let ty = parser.ty(0)?;
        if !parser.remaining.is_empty() || type_text(&ty)? != text || ty.clone().normalize() != ty {
            return Err(format!("noncanonical semantic type {text:?}"));
        }
        Ok(ty)
    };
    // Complex type strings use a larger stack for recursive parsing,
    // normalization and validation, just as deeply nested compiler JSON does.
    if text
        .bytes()
        .filter(|byte| matches!(byte, b'(' | b'<' | b'{' | b'['))
        .take(97)
        .count()
        > 96
    {
        std::thread::scope(|scope| {
            std::thread::Builder::new()
                .stack_size(16 * 1024 * 1024)
                .spawn_scoped(scope, parse)
                .map_err(|error| error.to_string())?
                .join()
                .map_err(|_| "deep semantic type decoding failed".to_owned())?
        })
    } else {
        parse()
    }
}

fn range_text(range: &TypeSourceRange) -> String {
    if range.start.line == range.end.line {
        format!(
            "{}:{}-{}",
            range.start.line, range.start.column, range.end.column
        )
    } else {
        format!(
            "{}:{}-{}:{}",
            range.start.line, range.start.column, range.end.line, range.end.column
        )
    }
}

fn position(text: &str) -> Result<TypePosition, String> {
    let (line, column) = text
        .split_once(':')
        .ok_or("missing source position column")?;
    Ok(TypePosition {
        line: line.parse().map_err(|_| "invalid line number")?,
        column: column.parse().map_err(|_| "invalid column number")?,
    })
}

fn valid_range(range: &TypeSourceRange) -> bool {
    !range.file.is_empty()
        && range.start.line != 0
        && range.start.column != 0
        && range.end.line != 0
        && range.end.column != 0
        && range.start < range.end
}

fn parse_range(file: String, text: &str) -> Result<TypeSourceRange, String> {
    let (start, end) = text.split_once('-').ok_or("missing source range end")?;
    let start = position(start)?;
    let end = if end.contains(':') {
        position(end)?
    } else {
        TypePosition {
            line: start.line,
            column: end.parse().map_err(|_| "invalid end column")?,
        }
    };
    let range = TypeSourceRange { file, start, end };
    if !valid_range(&range) || range_text(&range) != text {
        return Err(format!("invalid or noncanonical source range {text:?}"));
    }
    Ok(range)
}

fn role_text(role: TypeRole) -> &'static str {
    match role {
        TypeRole::Expression => "e",
        TypeRole::Declaration => "d",
        TypeRole::TypeArguments => "t",
        TypeRole::Signature => "s",
        TypeRole::Expected => "x",
    }
}

fn parse_role(text: &str) -> Result<TypeRole, String> {
    match text {
        "e" => Ok(TypeRole::Expression),
        "d" => Ok(TypeRole::Declaration),
        "t" => Ok(TypeRole::TypeArguments),
        "s" => Ok(TypeRole::Signature),
        "x" => Ok(TypeRole::Expected),
        _ => Err(format!("invalid type role {text:?}")),
    }
}

fn string(value: &Value) -> Result<&str, String> {
    value
        .as_str()
        .ok_or_else(|| "expected a JSON string".into())
}

fn texts(types: &[SemanticType]) -> Result<Vec<String>, String> {
    types.iter().map(type_text).collect()
}

fn parse_types(value: &Value) -> Result<Vec<SemanticType>, String> {
    value
        .as_array()
        .ok_or("expected type text array")?
        .iter()
        .map(|value| parse_type(string(value)?))
        .collect()
}

fn files(snapshot: &TypeSnapshot) -> Vec<String> {
    snapshot
        .records
        .iter()
        .map(|record| record.range.file.clone())
        .chain(
            snapshot
                .known_differences
                .iter()
                .map(|known| known.difference.range.file.clone()),
        )
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn row_prefix(files: &[String], range: &TypeSourceRange, role: TypeRole) -> Vec<Value> {
    let mut row = Vec::new();
    if files.len() > 1 {
        row.push(json!(
            files
                .binary_search(&range.file)
                .expect("record file in dictionary")
        ));
    }
    row.push(json!(range_text(range)));
    row.push(json!(role_text(role)));
    row
}

fn parse_prefix<'a>(
    files: &[String],
    row: &'a [Value],
) -> Result<(TypeSourceRange, TypeRole, &'a [Value]), String> {
    let (file, row) = match files {
        [] => return Err("type row has no logical file".into()),
        [file] => (file.clone(), row),
        files => {
            let (index, row) = row.split_first().ok_or("type row missing file index")?;
            let index = index
                .as_u64()
                .and_then(|index| usize::try_from(index).ok())
                .ok_or("invalid logical file index")?;
            (
                files
                    .get(index)
                    .ok_or("logical file index out of bounds")?
                    .clone(),
                row,
            )
        }
    };
    let [range, role, rest @ ..] = row else {
        return Err("type row missing source range or role".into());
    };
    Ok((
        parse_range(file, string(range)?)?,
        parse_role(string(role)?)?,
        rest,
    ))
}

fn validate_snapshot_data(snapshot: &TypeSnapshot) -> Result<(), String> {
    for (index, record) in snapshot.records.iter().enumerate() {
        if !valid_range(&record.range) {
            return Err(format!("record {} has invalid source range", index + 1));
        }
        if index != 0 && snapshot.records[index - 1] >= *record {
            return Err(format!("record {} is duplicate or out of order", index + 1));
        }
    }
    let mut seen = BTreeSet::new();
    for (index, known) in snapshot.known_differences.iter().enumerate() {
        let difference = &known.difference;
        if !valid_range(&difference.range) || known.issue == 0 || known.reason.trim().is_empty() {
            return Err(format!(
                "known difference {} has invalid range, issue or reason",
                index + 1
            ));
        }
        if difference.compiler == difference.vlie
            || !difference.compiler.windows(2).all(|pair| pair[0] < pair[1])
            || !difference.vlie.windows(2).all(|pair| pair[0] < pair[1])
            || !seen.insert((&difference.range, difference.role))
        {
            return Err(format!(
                "known difference {} is duplicate or has invalid type sets",
                index + 1
            ));
        }
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CompactSnapshot {
    schema: u32,
    compilers: BTreeMap<String, String>,
    source_hash: String,
    files: Vec<String>,
    records: Vec<Vec<Value>>,
    #[serde(default)]
    capture_notes: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    known_differences: Vec<Vec<Value>>,
}

impl TypeSnapshot {
    /// Read a schema-2 sidecar. Every compact row and type token must be
    /// well formed; schema-1 data requires the explicit migration method.
    pub fn from_compact_json(source: &[u8]) -> Result<Self, String> {
        let compact: CompactSnapshot =
            serde_json::from_slice(source).map_err(|error| error.to_string())?;
        if compact.schema != TYPE_SCHEMA {
            return Err(format!(
                "type record schema {} is stale (expected {TYPE_SCHEMA})",
                compact.schema
            ));
        }
        if compact.files.iter().any(String::is_empty)
            || !compact.files.windows(2).all(|pair| pair[0] < pair[1])
        {
            return Err("invalid or duplicate logical file names".into());
        }
        let mut records = Vec::with_capacity(compact.records.len());
        for (index, row) in compact.records.iter().enumerate() {
            let parse = || {
                let (range, role, rest) = parse_prefix(&compact.files, row)?;
                let [ty] = rest else {
                    return Err("invalid observation row length".into());
                };
                Ok(TypeRecord {
                    range,
                    role,
                    ty: parse_type(string(ty)?)?,
                })
            };
            records.push(
                parse().map_err(|error: String| format!("observation {}: {error}", index + 1))?,
            );
        }
        let mut known_differences = Vec::with_capacity(compact.known_differences.len());
        for (index, row) in compact.known_differences.iter().enumerate() {
            let parse = || {
                let (range, role, rest) = parse_prefix(&compact.files, row)?;
                let [compiler, vlie, issue, reason] = rest else {
                    return Err("invalid known difference row length".into());
                };
                let issue = issue
                    .as_u64()
                    .and_then(|issue| u32::try_from(issue).ok())
                    .ok_or("invalid tracking issue")?;
                Ok(KnownTypeDifference {
                    difference: TypeDifference {
                        range,
                        role,
                        compiler: parse_types(compiler)?,
                        vlie: parse_types(vlie)?,
                    },
                    issue,
                    reason: string(reason)?.to_string(),
                })
            };
            known_differences.push(
                parse()
                    .map_err(|error: String| format!("known difference {}: {error}", index + 1))?,
            );
        }
        let snapshot = Self {
            schema: compact.schema,
            compilers: compact.compilers,
            source_hash: compact.source_hash,
            records,
            capture_notes: compact.capture_notes,
            known_differences,
        };
        validate_snapshot_data(&snapshot)?;
        if files(&snapshot) != compact.files {
            return Err("unused logical file entry".into());
        }
        Ok(snapshot)
    }

    /// Serialize a schema-2 sidecar with one compact JSON row per line.
    pub fn to_compact_json(&self) -> Result<Vec<u8>, String> {
        if self.schema != TYPE_SCHEMA {
            return Err(format!(
                "type record schema {} is stale (expected {TYPE_SCHEMA})",
                self.schema
            ));
        }
        validate_snapshot_data(self)?;
        let files = files(self);
        let mut out = String::new();
        writeln!(out, "{{\n\"schema\":{},\n\"compilers\":{},\n\"source_hash\":{},\n\"files\":{},\n\"records\":[", self.schema, json!(self.compilers), json!(self.source_hash), json!(files)).expect("write to string");
        for (index, record) in self.records.iter().enumerate() {
            let mut row = row_prefix(&files, &record.range, record.role);
            row.push(json!(type_text(&record.ty)?));
            writeln!(
                out,
                "{}{}",
                json!(row),
                if index + 1 == self.records.len() {
                    ""
                } else {
                    ","
                }
            )
            .expect("write to string");
        }
        out.push(']');
        if !self.capture_notes.is_empty() {
            write!(out, ",\n\"capture_notes\":{}", json!(self.capture_notes))
                .expect("write to string");
        }
        if !self.known_differences.is_empty() {
            out.push_str(",\n\"known_differences\":[\n");
            for (index, known) in self.known_differences.iter().enumerate() {
                let difference = &known.difference;
                let mut row = row_prefix(&files, &difference.range, difference.role);
                row.extend([
                    json!(texts(&difference.compiler)?),
                    json!(texts(&difference.vlie)?),
                    json!(known.issue),
                    json!(known.reason),
                ]);
                writeln!(
                    out,
                    "{}{}",
                    json!(row),
                    if index + 1 == self.known_differences.len() {
                        ""
                    } else {
                        ","
                    }
                )
                .expect("write to string");
            }
            out.push(']');
        }
        out.push_str("\n}\n");
        Ok(out.into_bytes())
    }

    /// Decode the previous schema for a deliberate, compiler-free migration.
    /// The caller validates the fixture hash and compiler pins before writing.
    pub fn from_legacy_json(source: &[u8]) -> Result<Self, String> {
        let mut snapshot: Self = decode_type_json(source).map_err(|error| error.to_string())?;
        if snapshot.schema != 1 {
            return Err(format!(
                "expected legacy type record schema 1, found {}",
                snapshot.schema
            ));
        }
        validate_snapshot_data(&snapshot)?;
        snapshot.schema = TYPE_SCHEMA;
        Ok(snapshot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_records_compact_type_shapes_round_trip() {
        let t = SemanticType::new(
            SemanticShape::TypeParameter { name: "T".into() },
            TypeNullability::Unknown,
        );
        let nominal = SemanticType::new(
            SemanticShape::Nominal {
                name: "pkg.Outer.Inner".into(),
                arguments: vec![
                    SemanticArgument {
                        variance: TypeVariance::Invariant,
                        ty: Some(t.clone()),
                    },
                    SemanticArgument {
                        variance: TypeVariance::Out,
                        ty: Some(t.clone()),
                    },
                    SemanticArgument {
                        variance: TypeVariance::In,
                        ty: Some(t.clone()),
                    },
                    SemanticArgument {
                        variance: TypeVariance::Star,
                        ty: None,
                    },
                ],
                outer: Some(Box::new(SemanticType::new(
                    SemanticShape::Nominal {
                        name: "pkg.Outer".into(),
                        arguments: Vec::new(),
                        outer: None,
                    },
                    TypeNullability::NotNull,
                ))),
            },
            TypeNullability::Nullable,
        );
        assert_eq!(
            parse_type("pkg.Outer.Inner<'T,+'T,-'T,*>{pkg.Outer!}?").unwrap(),
            nominal
        );
        let shapes = vec![
            nominal,
            SemanticType::new(
                SemanticShape::Primitive { name: "int".into() },
                TypeNullability::NotNull,
            ),
            SemanticType::new(SemanticShape::Void, TypeNullability::NotNull),
            SemanticType::new(SemanticShape::Bottom, TypeNullability::Nullable),
            SemanticType::new(SemanticShape::Error, TypeNullability::NotNull),
            SemanticType::new(SemanticShape::CaptureRef, TypeNullability::Unknown),
            SemanticType::new(
                SemanticShape::Array {
                    element: Box::new(t.clone()),
                },
                TypeNullability::Nullable,
            ),
            SemanticType::new(
                SemanticShape::Function {
                    parameters: vec![t.clone()],
                    result: Box::new(t.clone()),
                    receiver: Some(Box::new(t.clone())),
                    suspend: true,
                },
                TypeNullability::NotNull,
            ),
            SemanticType::new(
                SemanticShape::Function {
                    parameters: Vec::new(),
                    result: Box::new(t.clone()),
                    receiver: None,
                    suspend: false,
                },
                TypeNullability::Unknown,
            ),
            SemanticType::new(
                SemanticShape::Intersection {
                    types: vec![t.clone()],
                },
                TypeNullability::NotNull,
            ),
            SemanticType::new(
                SemanticShape::Union {
                    types: vec![t.clone()],
                },
                TypeNullability::Unknown,
            ),
            SemanticType::new(
                SemanticShape::Flexible {
                    lower: Box::new(t.clone()),
                    upper: Box::new(SemanticType {
                        nullability: TypeNullability::Nullable,
                        ..t.clone()
                    }),
                },
                TypeNullability::Unknown,
            ),
            SemanticType::new(
                SemanticShape::Captured {
                    lower: None,
                    upper: Box::new(t.clone()),
                },
                TypeNullability::Unknown,
            ),
            SemanticType::new(
                SemanticShape::Captured {
                    lower: Some(Box::new(t.clone())),
                    upper: Box::new(t.clone()),
                },
                TypeNullability::Nullable,
            ),
            SemanticType::new(
                SemanticShape::Anonymous {
                    types: vec![t.clone()],
                },
                TypeNullability::NotNull,
            ),
            SemanticType::new(
                SemanticShape::Tuple {
                    types: vec![t.clone(), t.clone()],
                },
                TypeNullability::Unknown,
            ),
            SemanticType::new(
                SemanticShape::Nominal {
                    name: "<local>.`类\\Name".into(),
                    arguments: Vec::new(),
                    outer: None,
                },
                TypeNullability::NotNull,
            ),
            t,
        ];
        for ty in shapes {
            let text = type_text(&ty).unwrap();
            assert_eq!(parse_type(&text).unwrap(), ty, "{text}");
        }
        let deep = format!(":int{}", "[]".repeat(256));
        assert_eq!(type_text(&parse_type(&deep).unwrap()).unwrap(), deep);
        for invalid in [
            "T<>",
            "T<*int>",
            "f(;T)",
            ":int!",
            "T??",
            "`unclosed",
            "T{T",
            "x(,T)",
        ] {
            assert!(parse_type(invalid).is_err(), "accepted {invalid}");
        }
    }

    fn sample() -> TypeSnapshot {
        let range = TypeSourceRange {
            file: "A.java".into(),
            start: TypePosition { line: 2, column: 3 },
            end: TypePosition {
                line: 2,
                column: 10,
            },
        };
        let mut snapshot = TypeSnapshot::new(
            BTreeMap::from([("javac".into(), "27.0.1.1".into())]),
            "hash".into(),
            vec![TypeRecord {
                range: range.clone(),
                role: TypeRole::Expression,
                ty: parse_type("java.lang.String").unwrap(),
            }],
        );
        snapshot.capture_notes =
            BTreeMap::from([("javac".into(), vec!["attribution note\ncontinued".into()])]);
        snapshot.known_differences.push(KnownTypeDifference {
            difference: TypeDifference {
                range,
                role: TypeRole::Expression,
                compiler: vec![parse_type("java.lang.String").unwrap()],
                vlie: vec![parse_type("java.lang.Object").unwrap()],
            },
            reason: "different contextual result".into(),
            issue: 99,
        });
        snapshot
    }

    #[test]
    fn type_records_compact_snapshot_exact_and_legacy_migration() {
        let mut snapshot = sample();
        let compact = snapshot.to_compact_json().unwrap();
        let text = std::str::from_utf8(&compact).unwrap();
        assert_eq!(text.matches("A.java").count(), 1);
        assert!(
            text.lines()
                .any(|line| line == r#"["2:3-10","e","java.lang.String"]"#)
        );
        assert_eq!(TypeSnapshot::from_compact_json(&compact).unwrap(), snapshot);
        snapshot.records.push(TypeRecord {
            range: TypeSourceRange {
                file: "B.kt".into(),
                start: TypePosition { line: 3, column: 1 },
                end: TypePosition { line: 4, column: 2 },
            },
            role: TypeRole::Expected,
            ty: parse_type("kotlin.Int!").unwrap(),
        });
        let multi = snapshot.to_compact_json().unwrap();
        assert!(
            std::str::from_utf8(&multi)
                .unwrap()
                .lines()
                .any(|line| line == r#"[1,"3:1-4:2","x","kotlin.Int!"]"#)
        );
        assert_eq!(TypeSnapshot::from_compact_json(&multi).unwrap(), snapshot);
        let mut legacy = snapshot.clone();
        legacy.schema = 1;
        let legacy = serde_json::to_vec(&legacy).unwrap();
        assert!(TypeSnapshot::from_compact_json(&legacy).is_err());
        assert!(TypeSnapshot::from_legacy_json(&multi).is_err());
        assert_eq!(TypeSnapshot::from_legacy_json(&legacy).unwrap(), snapshot);
        assert_eq!(
            TypeSnapshot::from_compact_json(&multi)
                .unwrap()
                .to_compact_json()
                .unwrap(),
            multi
        );
        snapshot.known_differences.clear();
        snapshot.capture_notes.clear();
        let empty = snapshot.to_compact_json().unwrap();
        let text = std::str::from_utf8(&empty).unwrap();
        assert!(!text.contains("known_differences") && !text.contains("capture_notes"));
        assert_eq!(TypeSnapshot::from_compact_json(&empty).unwrap(), snapshot);
    }

    #[test]
    fn type_records_compact_rejects_malformed_rows_and_known_differences() {
        let compact = sample().to_compact_json().unwrap();
        let text = std::str::from_utf8(&compact).unwrap();
        for invalid in [
            text.replace("2:3-10", "2:0-10"),
            text.replace("2:3-10", "2:10-3"),
            text.replace("\"e\"", "\"bad\""),
            text.replace("java.lang.String", "java.lang.String<*>?garbage"),
            text.replace("\"schema\":2", "\"schema\":1"),
            text.replace(
                "\"files\":[\"A.java\"]",
                "\"files\":[\"A.java\",\"B.java\"]",
            ),
            text.replace("different contextual result", ""),
            text.replace(",99,", ",0,"),
            text.replace("java.lang.Object", "java.lang.String"),
        ] {
            assert!(
                TypeSnapshot::from_compact_json(invalid.as_bytes()).is_err(),
                "accepted {invalid}"
            );
        }
    }
}
