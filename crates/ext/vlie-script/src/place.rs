// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where something is, as a script reads and writes it.

use allocative::Allocative;
use rowan::{TextRange, TextSize};
use smol_str::{SmolStr, format_smolstr};
use starlark::any::ProvidesStaticType;
use starlark::starlark_simple_value;
use starlark::values::list_or_tuple::UnpackListOrTuple;
use starlark::values::structs::StructRef;
use starlark::values::{Heap, NoSerialize, StarlarkValue, Value, ValueLike, starlark_value};
use vlie_core::FileId;
use vlie_ide_declaration_rendering::library::LibraryDocument;
use vlie_ide_symbol_queries::Destination;
use vlie_salsa::{SourceFile, VlieDatabase};

use crate::api::{Type, field, record};
use crate::run::{Run, refuse};

/// A range of a file, its lines and columns counted from 1 in characters as
/// a position target counts them.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Place {
    pub(crate) path: SmolStr,
    pub(crate) line: u32,
    pub(crate) column: u32,
    pub(crate) end_line: u32,
    pub(crate) end_column: u32,
    source: Option<(FileId, TextSize, TextSize)>,
    /// Staging version of the snapshot that issued this location (`0` for base).
    snapshot_version: u64,
}

/// The line and column of `offset` in `text`, counted from 1 in characters.
fn position(lines: &vlie_parse_queries::LineIndex, text: &str, offset: TextSize) -> (u32, u32) {
    let (line, bytes) = lines.line_col(offset.into());
    let start = lines.line_start(line) as usize;
    let column = text
        .get(start..start + bytes as usize)
        .map_or(bytes as usize, |before| before.chars().count());
    (line + 1, u32::try_from(column).unwrap_or(u32::MAX - 1) + 1)
}

impl Place {
    /// `range` of the workspace file `file`.
    pub(crate) fn in_file(
        run: &Run,
        db: &VlieDatabase,
        file: SourceFile,
        range: TextRange,
    ) -> Place {
        let lines = run.lines(db, file);
        let mut place = Place::new(
            run.shown_path(file.path(db)).into(),
            &lines,
            file.content(db),
            range,
        );
        let file = vlie_salsa::declaring_file(db, file.file_id(db));
        place.source = Some((file, range.start(), range.end()));
        place.snapshot_version = run.handle_version();
        place
    }

    /// The exact workspace byte range, if this location is in source.
    pub(crate) fn source(&self) -> Option<(FileId, TextRange)> {
        let (file, start, end) = self.source?;
        Some((file, TextRange::new(start, end)))
    }

    /// Staging version of the snapshot that issued this location (`0` for base).
    pub(crate) fn snapshot_version(&self) -> u64 {
        self.snapshot_version
    }

    fn new(
        path: SmolStr,
        lines: &vlie_parse_queries::LineIndex,
        text: &str,
        range: TextRange,
    ) -> Place {
        let (line, column) = position(lines, text, range.start());
        let (end_line, end_column) = position(lines, text, range.end());
        Place {
            path,
            line,
            column,
            end_line,
            end_column,
            source: None,
            snapshot_version: 0,
        }
    }

    fn in_library(document: &LibraryDocument, range: TextRange) -> Place {
        Place::new(
            format_smolstr!("vlie-lib:///{}", document.path()),
            &vlie_parse_queries::LineIndex::new(&document.text),
            &document.text,
            range,
        )
    }

    /// The declared name at `destination`.
    pub(crate) fn of(run: &Run, db: &VlieDatabase, destination: &Destination) -> Option<Place> {
        match destination {
            Destination::Workspace(target) => {
                let file = db.lookup_file(target.file)?;
                Some(Place::in_file(run, db, file, target.focus_range))
            }
            Destination::Library(library) => {
                Some(Place::in_library(&library.document, library.focus_range))
            }
        }
    }

    pub(crate) fn alloc<'v>(&self, heap: Heap<'v>) -> Value<'v> {
        heap.alloc(LocationValue(self.clone()))
    }
}

/// An immutable location issued by the host in the current evaluator.
#[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
pub(crate) struct LocationValue(#[allocative(skip)] pub(crate) Place);
starlark_simple_value!(LocationValue);

impl std::fmt::Display for LocationValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}:{}", self.0.path, self.0.line, self.0.column)
    }
}

/// Attributes shared by location values and their JSON form.
pub(crate) const LOCATION_FIELDS: &[&str] = &["path", "line", "column", "end_line", "end_column"];

#[starlark_value(type = "Location")]
impl<'v> StarlarkValue<'v> for LocationValue {
    fn get_attr(&self, name: &str, heap: Heap<'v>) -> Option<Value<'v>> {
        Some(match name {
            "path" => heap.alloc(self.0.path.as_str()),
            "line" => heap.alloc(self.0.line),
            "column" => heap.alloc(self.0.column),
            "end_line" => heap.alloc(self.0.end_line),
            "end_column" => heap.alloc(self.0.end_column),
            _ => return None,
        })
    }

    fn dir_attr(&self) -> Vec<String> {
        LOCATION_FIELDS
            .iter()
            .map(|name| (*name).to_owned())
            .collect()
    }

    fn write_hash(
        &self,
        hasher: &mut starlark::collections::StarlarkHasher,
    ) -> starlark::Result<()> {
        std::hash::Hash::hash(&self.0, hasher);
        Ok(())
    }

    fn equals(&self, other: Value<'v>) -> starlark::Result<bool> {
        Ok(other
            .downcast_ref::<Self>()
            .is_some_and(|other| other.0 == self.0))
    }
}

/// A position a script names in one file.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Position {
    /// Line and column from 1, the column in characters.
    Characters(u32, u32),
    /// Line and column from 0, the column in UTF-16 units, as a diagnostic's
    /// range has them.
    Utf16(u32, u32),
}

const POSITION: &str = "a location, a `(line, column)` pair counted from 1, or the `start` of a \
                        diagnostic's range";

impl Position {
    /// Reads the position `value` names in the file at `path`.
    pub(crate) fn unpack(
        value: Value<'_>,
        path: &str,
        staged_version: u64,
    ) -> starlark::Result<Position> {
        if let Some(location) = value.downcast_ref::<LocationValue>() {
            let place = &location.0;
            if place.source.is_some() && place.snapshot_version != staged_version {
                return Err(refuse(
                    "stale location handle: re-query after staging edits",
                ));
            }
            if place.path != path {
                return Err(refuse(format!(
                    "the location is in {}, not in {path}",
                    place.path
                )));
            }
            return Ok(Position::Characters(place.line, place.column));
        }
        let invalid = || refuse(format!("expected {POSITION}, not `{}`", value.get_type()));
        let number = |value: Value<'_>| value.unpack_i32().and_then(|n| u32::try_from(n).ok());
        if let Some(fields) = StructRef::from_value(value) {
            let field = |name: &str| {
                let found = fields.iter().find(|(field, _)| field.as_str() == name);
                found.map(|(_, value)| value)
            };
            if let Some(path_field) = field("path")
                && !path_field.is_none()
            {
                let Some(other) = path_field.unpack_str() else {
                    return Err(invalid());
                };
                if other != path {
                    return Err(refuse(format!("the location is in {other}, not in {path}")));
                }
            }
            let line = field("line").and_then(number).ok_or_else(invalid)?;
            return match (field("column"), field("character")) {
                (Some(column), _) => Position::characters(line, number(column)),
                (None, Some(character)) => {
                    number(character).map(|character| Position::Utf16(line, character))
                }
                (None, None) => None,
            }
            .ok_or_else(invalid);
        }
        let pair = <UnpackListOrTuple<i32> as starlark::values::UnpackValue>::unpack_value(value)?
            .ok_or_else(invalid)?;
        match pair.items.as_slice() {
            &[line, column] => u32::try_from(line)
                .ok()
                .and_then(|line| Position::characters(line, u32::try_from(column).ok()))
                .ok_or_else(invalid),
            _ => Err(invalid()),
        }
    }

    fn characters(line: u32, column: Option<u32>) -> Option<Position> {
        let column = column.filter(|&column| column > 0 && line > 0)?;
        Some(Position::Characters(line, column))
    }

    /// The offset in `file`, or `None` past its end.
    pub(crate) fn offset(self, run: &Run, db: &VlieDatabase, file: SourceFile) -> Option<TextSize> {
        let lines = run.lines(db, file);
        let text: &str = file.content(db);
        let line = match self {
            Position::Characters(line, _) => line.checked_sub(1)?,
            Position::Utf16(line, _) => line,
        };
        if line >= lines.line_count() {
            return None;
        }
        let start = lines.line_start(line);
        let rest = text.get(start as usize..)?;
        let content = rest.split('\n').next().unwrap_or(rest);
        let content = content.strip_suffix('\r').unwrap_or(content);
        let bytes = match self {
            Position::Utf16(_, column) => lines.from_utf16_col_checked(text, line, column)?,
            Position::Characters(_, column) => {
                let index = (column as usize).checked_sub(1)?;
                let at = content
                    .char_indices()
                    .map(|(at, _)| at)
                    .chain([content.len()])
                    .nth(index)?;
                u32::try_from(at).ok()?
            }
        };
        start.checked_add(bytes).map(TextSize::from)
    }
}

/// The declaration of `Location`.
pub(crate) const LOCATION: Type = record(
    "Location",
    "A host-issued 1-based character range.",
    "workspace.find(\"p.Shape#area\").items[0].location",
    &[
        field(
            "path",
            "str",
            "The workspace path, or `vlie-lib:///...` in a library.",
        ),
        field("line", "int", "The first line."),
        field("column", "int", "The first column, in characters."),
        field("end_line", "int", "The last line."),
        field("end_column", "int", "The column past the end."),
    ],
);

/// The declaration of `Range`.
pub(crate) const RANGE: Type = record(
    "Range",
    "A diagnostic's range.",
    "workspace.diagnostics().items[0].range",
    &[
        field("start", "Position", "The first position."),
        field("end", "Position", "The position past the last."),
    ],
);

/// The declaration of `Position`.
pub(crate) const POSITION_TYPE: Type = record(
    "Position",
    "A position from 0, in UTF-16 units.",
    "workspace.diagnostics().items[0].range.start",
    &[
        field("line", "int", "The line."),
        field("character", "int", "The column."),
    ],
);
