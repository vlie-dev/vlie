// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Edit primitives evaluated against one immutable workspace snapshot.

use std::sync::Arc;

use allocative::Allocative;
use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use starlark::any::ProvidesStaticType;
use starlark::environment::{Methods, MethodsBuilder, MethodsStatic};
use starlark::eval::Evaluator;
use starlark::values::none::NoneType;
use starlark::values::{NoSerialize, StarlarkValue, starlark_value};
use starlark::{starlark_module, starlark_simple_value};
use vlie_core::FileId;
use vlie_ide_edit::imports::ImportBlock;
use vlie_ide_edit::transaction::RefactoringTransaction;
use vlie_ide_rename::file_moves::{FileMove, PackageName, moved_files};
use vlie_salsa::{SourceFile, VlieDatabase};

use crate::api::Me;
use crate::declaration::DeclarationValue;
use crate::file::FileValue;
use crate::place::LocationValue;
use vlie_script_execution::run::{Run, refuse};

pub use vlie_script_execution::{merge, semantic};
pub mod tx;
pub use semantic::SemanticGate;
pub use vlie_script_execution::edit_set::Primitive;
pub use vlie_script_execution::edit_set::finish;

#[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
pub(crate) struct EditsValue {
    #[allocative(skip)]
    pub(crate) run: Arc<Run>,
}
starlark_simple_value!(EditsValue);

impl std::fmt::Display for EditsValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<edits>")
    }
}

#[starlark_value(type = "edits")]
impl<'v> StarlarkValue<'v> for EditsValue {
    fn get_methods() -> Option<&'static Methods> {
        static METHODS: MethodsStatic = MethodsStatic::new("edits", edit_methods);
        Some(METHODS.methods())
    }
}

/// Build the same rename for a preview and for a transform, normalizing
/// compilation-view `FileId`s onto their declaring physical file and grouping
/// and deduplicating edits across views.
pub(crate) fn rename_declaration(
    db: &VlieDatabase,
    declaration: &DeclarationValue,
    new_name: &str,
) -> Result<RefactoringTransaction, String> {
    let symbol = declaration
        .key
        .symbol(db)
        .ok_or("the declaration is gone")?;
    let mut tx = vlie_ide_rename::rename::rename_declaration(db, symbol, new_name)
        .map_err(|e| e.to_string())?;
    tx.file_edits
        .map_files(|file| vlie_salsa::declaring_file(db, file));
    tx.file_edits = merge::group_file_edits(tx.file_edits)
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(|mut edit| {
            edit.edits
                .sort_by_key(|item| (item.range.start(), item.range.end()));
            edit.edits.dedup();
            edit
        })
        .collect();
    for (file, _) in &mut tx.moves {
        *file = vlie_salsa::declaring_file(db, *file);
    }
    tx.moves.sort_unstable();
    tx.moves.dedup();
    Ok(tx)
}

impl EditsValue {
    pub(super) fn stage(
        &self,
        name: String,
        query: impl FnOnce(&VlieDatabase) -> Result<RefactoringTransaction, String>,
    ) -> starlark::Result<NoneType> {
        let transaction = self
            .run
            .read_base(query)?
            .map_err(|reason| refuse(format!("{name}: {reason}")))?;
        let cost = transaction
            .file_edits
            .iter()
            .flat_map(|file| &file.edits)
            .map(|edit| 1 + edit.new_text.len() as u64)
            .sum::<u64>()
            + transaction
                .creates
                .iter()
                .map(|(path, text)| (path.len() + text.len()) as u64)
                .sum::<u64>()
            + transaction.deletes.len() as u64
            + transaction.moves.len() as u64;
        self.run.charge_items(cost);
        self.run.record_primitive(Primitive { name, transaction });
        Ok(NoneType)
    }

    fn import(&self, file: &FileValue, name: &str, add: bool) -> starlark::Result<NoneType> {
        if file.snapshot_version != 0 {
            return Err(refuse(
                "cannot apply ctx.edits to a file handle from a staged snapshot; read files \
                 before staging with tx",
            ));
        }
        let operation = if add { "add_import" } else { "remove_import" };
        self.stage(format!("{operation}({})", file.path), |db| {
            let source = source(db, file.file)?;
            if !ImportBlock::valid_path(name, source.language(db)) {
                return Err(format!("invalid import name `{name}`"));
            }
            let block = ImportBlock::of(db, source);
            let remove: Vec<_> = if add {
                Vec::new()
            } else {
                block
                    .imports()
                    .iter()
                    .enumerate()
                    .filter_map(|(i, import)| (import.path == name).then_some(i))
                    .collect()
            };
            let additions = if add {
                vec![SmolStr::new(name)]
            } else {
                Vec::new()
            };
            let mut tx = RefactoringTransaction::new(operation);
            let layout = self.run.analysis().format_options(db, file.file).imports;
            let content = source.content(db);
            if let Some((range, text)) = block.edit(content, &remove, &additions, layout) {
                let text = merge::match_line_endings(&text, content.contains("\r\n"));
                tx.edit(db, file.file, range, text)
                    .map_err(|e| e.to_string())?;
            }
            Ok(tx)
        })
    }

    fn text(
        &self,
        operation: TextOperation,
        location: &LocationValue,
        text: &str,
    ) -> starlark::Result<NoneType> {
        let place = &location.0;
        if place.snapshot_version() != 0 {
            return Err(refuse(
                "cannot apply ctx.edits using a location from a staged snapshot; read locations \
                 before staging with tx or use tx text edits on original snapshot coordinates",
            ));
        }
        let name = operation.name();
        self.stage(format!("{name}({}:{})", place.path, place.line), |db| {
            let (id, location) = place
                .source()
                .ok_or("location must be in written workspace source")?;
            let file = source(db, id)?;
            let source = file.content(db);
            let located = source
                .get(std::ops::Range::<usize>::from(location))
                .ok_or("location is outside the file")?;
            // Syntax locations can include trivia from the preceding or
            // following line. Insert beside their text, preserving that
            // whitespace and using the line of the text as the anchor.
            let trimmed = located.trim();
            let range = match operation {
                TextOperation::Replace | TextOperation::Delete => location,
                TextOperation::Before if !trimmed.is_empty() => {
                    let leading = located.len() - located.trim_start().len();
                    TextRange::empty(location.start() + TextSize::of(&located[..leading]))
                }
                TextOperation::After if !trimmed.is_empty() => {
                    TextRange::empty(location.start() + TextSize::of(located.trim_end()))
                }
                TextOperation::Before => TextRange::empty(location.start()),
                TextOperation::After => TextRange::empty(location.end()),
            };
            let original = source
                .get(std::ops::Range::<usize>::from(range))
                .ok_or("location is outside the file")?;
            let text = match operation {
                TextOperation::Before | TextOperation::After => indent(source, range.start(), text),
                TextOperation::Replace => merge::match_line_endings(text, source.contains("\r\n")),
                TextOperation::Delete => String::new(),
            };
            let mut tx = RefactoringTransaction::new(name);
            if original != text {
                tx.edit(db, id, range, text).map_err(|e| e.to_string())?;
            }
            Ok(tx)
        })
    }
}

fn source(db: &VlieDatabase, file: FileId) -> Result<SourceFile, String> {
    db.lookup_file(file)
        .ok_or_else(|| "the file is gone".to_owned())
}

#[derive(Copy, Clone)]
enum TextOperation {
    Replace,
    Before,
    After,
    Delete,
}

impl TextOperation {
    fn name(self) -> &'static str {
        match self {
            Self::Replace => "replace",
            Self::Before => "insert_before",
            Self::After => "insert_after",
            Self::Delete => "delete",
        }
    }
}

/// Indent inserted lines to the anchor's line, accounting for whitespace
/// already present on either side of the anchor and preserving CRLF files.
fn indent(source: &str, offset: TextSize, inserted: &str) -> String {
    if inserted.is_empty() {
        return String::new();
    }
    let newline = if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let at = usize::from(offset);
    let line_start = source[..at].rfind('\n').map_or(0, |newline| newline + 1);
    let line = &source[line_start..];
    let indentation = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
    let consumed = (at - line_start).min(indentation.len());
    let mut result = String::new();
    let mut lines = inserted
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .peekable();
    if let Some(first) = lines.next() {
        if !first.is_empty() {
            result.push_str(&indentation[consumed..]);
        }
        result.push_str(first);
    }
    while let Some(line) = lines.next() {
        result.push_str(newline);
        if !line.is_empty() {
            result.push_str(indentation);
            result.push_str(line);
        } else if lines.peek().is_none() {
            // The original suffix retains the indentation after this anchor.
            result.push_str(&indentation[..consumed]);
        }
    }
    result
}

#[starlark_module]
pub fn edit_methods(builder: &mut MethodsBuilder) {
    /// Rename a resolved declaration and all of its uses.
    fn rename<'v>(
        this: Me<'v, EditsValue>,
        #[starlark(require = pos)] declaration: &DeclarationValue,
        #[starlark(require = pos)] new_name: &str,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        this.run.enter("edits.rename", eval)?;
        if declaration.snapshot_version != 0 {
            return Err(refuse(
                "cannot rename a declaration from a staged snapshot with ctx.edits; read \
                 declarations before staging with tx or use tx.rename_symbol",
            ));
        }
        let label = match this
            .run
            .read_base(|db| declaration.key.target(&this.run, db))?
        {
            Some(target) => target,
            None => declaration.described_base()?.name.clone(),
        };
        this.stage(format!("rename({label})"), |db| {
            rename_declaration(db, declaration, new_name)
        })
    }

    /// Change a file's package and update references to its declarations.
    fn move_package<'v>(
        this: Me<'v, EditsValue>,
        #[starlark(require = pos)] file: &FileValue,
        #[starlark(require = pos)] package: &str,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        this.run.enter("edits.move_package", eval)?;
        if file.snapshot_version != 0 {
            return Err(refuse(
                "cannot apply ctx.edits to a file handle from a staged snapshot; read files \
                 before staging with tx",
            ));
        }
        this.stage(format!("move_package({})", file.path), |db| {
            let file = source(db, file.file)?;
            let package = PackageName::for_source(db, file, package).ok_or_else(|| {
                vlie_ide_rename::rename::RenameError::InvalidName(package.into()).to_string()
            })?;
            moved_files(
                db,
                &[FileMove {
                    file,
                    package: Some(package),
                    stem: None,
                }],
                &|id| this.run.analysis().format_options(db, id).imports,
            )
            .map_err(|e| e.to_string())
        })
    }

    /// Add an import in the file's import layout.
    fn add_import<'v>(
        this: Me<'v, EditsValue>,
        #[starlark(require = pos)] file: &FileValue,
        #[starlark(require = pos)] name: &str,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        this.run.enter("edits.add_import", eval)?;
        this.import(file, name, true)
    }

    /// Remove an import by its dotted path.
    fn remove_import<'v>(
        this: Me<'v, EditsValue>,
        #[starlark(require = pos)] file: &FileValue,
        #[starlark(require = pos)] name: &str,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        this.run.enter("edits.remove_import", eval)?;
        this.import(file, name, false)
    }

    /// Replace the text of a host location.
    fn replace<'v>(
        this: Me<'v, EditsValue>,
        #[starlark(require = pos)] location: &LocationValue,
        #[starlark(require = pos)] text: &str,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        this.run.enter("edits.replace", eval)?;
        this.text(TextOperation::Replace, location, text)
    }

    /// Insert text before a host location.
    fn insert_before<'v>(
        this: Me<'v, EditsValue>,
        #[starlark(require = pos)] location: &LocationValue,
        #[starlark(require = pos)] text: &str,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        this.run.enter("edits.insert_before", eval)?;
        this.text(TextOperation::Before, location, text)
    }

    /// Insert text after a host location.
    fn insert_after<'v>(
        this: Me<'v, EditsValue>,
        #[starlark(require = pos)] location: &LocationValue,
        #[starlark(require = pos)] text: &str,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        this.run.enter("edits.insert_after", eval)?;
        this.text(TextOperation::After, location, text)
    }

    /// Delete the text of a host location.
    fn delete<'v>(
        this: Me<'v, EditsValue>,
        #[starlark(require = pos)] location: &LocationValue,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        this.run.enter("edits.delete", eval)?;
        this.text(TextOperation::Delete, location, "")
    }

    /// Request another pass on this pass's output.
    fn next_pass<'v>(
        this: Me<'v, EditsValue>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        this.run.enter("edits.next_pass", eval)?;
        this.run.request_next_pass();
        Ok(NoneType)
    }
}
