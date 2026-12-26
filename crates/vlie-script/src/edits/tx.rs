// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inline and packaged evaluation's transaction facade over the edit set.

use std::path::Path;
use std::sync::Arc;

use allocative::Allocative;
use rowan::{TextRange, TextSize};
use starlark::any::ProvidesStaticType;
use starlark::environment::{Methods, MethodsBuilder, MethodsStatic};
use starlark::eval::Evaluator;
use starlark::values::list_or_tuple::UnpackListOrTuple;
use starlark::values::none::NoneType;
use starlark::values::{NoSerialize, StarlarkValue, Value, starlark_value};
use starlark::{starlark_module, starlark_simple_value};
use vlie_salsa::{Db as _, SourceFile, VlieDatabase};
use vlie_service::file_moves::{FileMove, moved_files};
use vlie_service::transaction::RefactoringTransaction;
use vlie_starlark::Stability;

use super::{EditsValue, method, param, rename_declaration};
use crate::api::{LIMIT, Me, Method, PAGED, Param, Pass, Type};
use crate::declaration::DeclarationValue;
use crate::diagnostic::DiagnosticValue;
use crate::paged::{Limit, Page};
use crate::run::{Run, refuse};

#[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
pub(crate) struct TransactionValue {
    #[allocative(skip)]
    pub(crate) run: Arc<Run>,
}

starlark_simple_value!(TransactionValue);

impl std::fmt::Display for TransactionValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<tx>")
    }
}

#[starlark_value(type = "tx")]
impl<'v> StarlarkValue<'v> for TransactionValue {
    fn get_methods() -> Option<&'static Methods> {
        static METHODS: MethodsStatic = MethodsStatic::new("tx", tx_methods);
        Some(METHODS.methods())
    }
}

impl TransactionValue {
    fn path(&self, path: &str) -> Result<String, String> {
        self.run
            .analysis()
            .transaction_path(self.run.root(), path)
            .map_err(|error| error.to_string())
    }

    fn file(&self, db: &VlieDatabase, path: &str) -> Result<SourceFile, String> {
        let path = self.path(path)?;
        db.workspace()
            .into_iter()
            .flat_map(|workspace| workspace.files(db).iter().copied())
            .filter(|&id| vlie_salsa::declaring_file(db, id) == id)
            .filter_map(|id| db.lookup_file(id))
            .find(|file| file.path(db).as_str() == path)
            .ok_or_else(|| format!("no source file at {path}"))
    }

    fn stage(
        &self,
        name: String,
        query: impl FnOnce(&VlieDatabase) -> Result<RefactoringTransaction, String>,
    ) -> starlark::Result<NoneType> {
        EditsValue {
            run: Arc::clone(&self.run),
        }
        .stage(name, query)?;
        let mut edits = self.run.edits.lock();
        edits.staged_version = edits.staged_version.saturating_add(1);
        Ok(NoneType)
    }

    fn text(
        &self,
        name: &str,
        path: &str,
        start: i32,
        end: i32,
        text: &str,
        lines: bool,
    ) -> starlark::Result<NoneType> {
        self.stage(format!("{name}({path})"), |db| {
            let file = self.file(db, path)?;
            let content = file.content(db);
            let offset = |index: i32| -> Result<u32, String> {
                let index = u32::try_from(index).map_err(|_| "negative offset or line")?;
                if !lines {
                    return Ok(index);
                }
                let index = index.checked_sub(1).ok_or("lines are numbered from one")?;
                let positions = self.run.lines(db, file);
                if index == positions.line_count() {
                    Ok(u32::from(TextSize::of(content.as_ref())))
                } else if index < positions.line_count() {
                    Ok(positions.line_start(index))
                } else {
                    Err("line is outside the file".to_owned())
                }
            };
            let (start, end) = (offset(start)?, offset(end)?);
            if start > end || content.get(start as usize..end as usize).is_none() {
                return Err("invalid UTF-8 byte range".to_owned());
            }
            let mut tx = RefactoringTransaction::new(name);
            if content.get(start as usize..end as usize) != Some(text) {
                tx.edit(
                    db,
                    file.file_id(db),
                    TextRange::new(start.into(), end.into()),
                    text,
                )
                .map_err(|e| e.to_string())?;
            }
            Ok(tx)
        })
    }

    fn postprocess(&self, paths: &[&str], format: bool) -> starlark::Result<NoneType> {
        let ids = self
            .run
            .read_base(|db| {
                paths
                    .iter()
                    .map(|path| self.file(db, path).map(|file| file.file_id(db)))
                    .collect::<Result<Vec<_>, _>>()
            })?
            .map_err(refuse)?;
        self.run.charge_items(ids.len() as u64);
        let mut edits = self.run.edits.lock();
        if format {
            edits.format.extend(ids);
        } else {
            edits.organize.extend(ids);
        }
        if self.run.is_staging() {
            edits.staged_version = edits.staged_version.saturating_add(1);
        }
        Ok(NoneType)
    }
}

#[starlark_module]
pub(crate) fn tx_methods(builder: &mut MethodsBuilder) {
    /// Replace a half-open byte range.
    fn replace<'v>(
        this: Me<'v, TransactionValue>,
        #[starlark(require = pos)] path: &str,
        #[starlark(require = pos)] start: i32,
        #[starlark(require = pos)] end: i32,
        #[starlark(require = pos)] text: &str,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        this.run.enter("tx.replace", eval)?;
        this.text("replace", path, start, end, text, false)
    }

    /// Replace complete lines, numbered from one, with an exclusive end.
    fn replace_lines<'v>(
        this: Me<'v, TransactionValue>,
        #[starlark(require = pos)] path: &str,
        #[starlark(require = pos)] start: i32,
        #[starlark(require = pos)] end: i32,
        #[starlark(require = pos)] text: &str,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        this.run.enter("tx.replace_lines", eval)?;
        this.text("replace_lines", path, start, end, text, true)
    }

    /// Insert text at a byte offset.
    fn insert<'v>(
        this: Me<'v, TransactionValue>,
        #[starlark(require = pos)] path: &str,
        #[starlark(require = pos)] offset: i32,
        #[starlark(require = pos)] text: &str,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        this.run.enter("tx.insert", eval)?;
        this.text("insert", path, offset, offset, text, false)
    }

    /// Delete a half-open byte range.
    fn delete<'v>(
        this: Me<'v, TransactionValue>,
        #[starlark(require = pos)] path: &str,
        #[starlark(require = pos)] start: i32,
        #[starlark(require = pos)] end: i32,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        this.run.enter("tx.delete", eval)?;
        this.text("delete", path, start, end, "", false)
    }

    /// Create a source file.
    fn create_file<'v>(
        this: Me<'v, TransactionValue>,
        #[starlark(require = pos)] path: &str,
        #[starlark(require = pos)] text: &str,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        this.run.enter("tx.create_file", eval)?;
        this.stage(format!("create_file({path})"), |_| {
            let mut tx = RefactoringTransaction::new("Create file");
            tx.creates.push((this.path(path)?, text.to_owned()));
            Ok(tx)
        })
    }

    /// Delete a source file.
    fn delete_file<'v>(
        this: Me<'v, TransactionValue>,
        #[starlark(require = pos)] path: &str,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        this.run.enter("tx.delete_file", eval)?;
        this.stage(format!("delete_file({path})"), |db| {
            let mut tx = RefactoringTransaction::new("Delete file");
            tx.deletes.push(this.file(db, path)?.file_id(db));
            Ok(tx)
        })
    }

    /// Rename a source file in its directory, updating references by default.
    fn rename_file<'v>(
        this: Me<'v, TransactionValue>,
        #[starlark(require = pos)] path: &str,
        #[starlark(require = pos)] new_name: &str,
        #[starlark(require = named, default = true)] update_references: bool,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        this.run.enter("tx.rename_file", eval)?;
        this.stage(format!("rename_file({path})"), |db| {
            let file = this.file(db, path)?;
            let old = Path::new(file.path(db).as_str());
            let entered = Path::new(new_name);
            let target = if entered.file_name().and_then(|name| name.to_str()) == Some(new_name) {
                old.with_file_name(new_name)
            } else {
                this.path(new_name)?.into()
            };
            if target.parent() != old.parent() || target.extension() != old.extension() {
                return Err("rename_file needs a new filename in the same directory with the same extension".to_owned());
            }
            let name = target.file_name().and_then(|name| name.to_str()).ok_or("invalid filename")?;
            let name = Path::new(name);
            let stem = name
                .file_stem()
                .and_then(|stem| stem.to_str())
                .ok_or("invalid filename")?;
            let mut tx = if update_references {
                moved_files(
                    db,
                    &[FileMove {
                        file,
                        package: None,
                        stem: Some(stem.into()),
                    }],
                    &|id| this.run.analysis().format_options(db, id).imports,
                )
                .map_err(|e| e.to_string())?
            } else {
                RefactoringTransaction::new("Rename file")
            };
            tx.move_file(file.file_id(db), name.to_string_lossy());
            Ok(tx)
        })
    }

    /// Rename the declaration selected by a target and its references.
    fn rename_symbol<'v>(
        this: Me<'v, TransactionValue>,
        #[starlark(require = pos)] target: &str,
        #[starlark(require = pos)] new_name: &str,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        this.run.enter("tx.rename_symbol", eval)?;
        this.stage(format!("rename_symbol({target})"), |db| {
            let keys = crate::key::find(&this.run, db, target)?;
            let [key] = keys.as_slice() else {
                return Err("target must select exactly one declaration".to_owned());
            };
            let declaration = DeclarationValue::on_base(&this.run, key.clone());
            rename_declaration(db, &declaration, new_name)
        })
    }

    /// Apply a unique quick fix identified by its stable identifier.
    fn apply_fix<'v>(
        this: Me<'v, TransactionValue>,
        #[starlark(require = pos)] fix_id: &str,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        this.run.enter("tx.apply_fix", eval)?;
        this.stage(format!("apply_fix({fix_id})"), |db| {
            this.run
                .analysis()
                .transaction_fix(db, fix_id)
                .map_err(|error| error.to_string())
        })
    }

    /// Format selected snapshot files after the staged edits.
    fn format<'v>(
        this: Me<'v, TransactionValue>,
        #[starlark(require = pos)] paths: UnpackListOrTuple<&'v str>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        this.run.enter("tx.format", eval)?;
        this.postprocess(&paths.items, true)
    }

    /// Organize selected snapshot files' imports after the staged edits.
    fn organize_imports<'v>(
        this: Me<'v, TransactionValue>,
        #[starlark(require = pos)] paths: UnpackListOrTuple<&'v str>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        this.run.enter("tx.organize_imports", eval)?;
        this.postprocess(&paths.items, false)
    }

    /// Check diagnostics on the staged workspace state without writing to disk.
    fn check<'v>(
        this: Me<'v, TransactionValue>,
        #[starlark(default = UnpackListOrTuple::default())] paths: UnpackListOrTuple<&'v str>,
        #[starlark(require = named, default = 1000)] limit: i32,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        let limit = Limit::new(limit)?;
        let globs = if paths.items.is_empty() {
            None
        } else {
            Some(crate::workspace::globs(paths.items.iter().copied())?)
        };
        let run = &this.run;
        run.enter("tx.check", eval)?;
        let found = run.check_staged(globs.as_ref())?;
        let total = found.len();
        let heap = eval.heap();
        let page = Page::new(found, total, limit);
        Ok(page.alloc(run, heap, |d| heap.alloc(DiagnosticValue::new_complete(d))))
    }
}

const PATH: Param = param("path", "str", "A workspace source path.");
const START: Param = param(
    "start",
    "int",
    "Inclusive start in the original snapshot before staging.",
);
const END: Param = param(
    "end",
    "int",
    "Exclusive end in the original snapshot before staging.",
);
const OFFSET: Param = param(
    "offset",
    "int",
    "A UTF-8 byte offset in the original snapshot before staging.",
);
const TEXT: Param = param("text", "str", "Replacement text.");
const PATHS: Param = param("paths", "list[str]", "Existing snapshot source paths.");
const UPDATE: Param = Param {
    name: "update_references",
    ty: "bool",
    default: Some("True"),
    passed: Pass::Named,
    doc: "Update references to the renamed file.",
};

pub(crate) const TX: Type = Type {
    name: "tx",
    doc: "Transaction staging.",
    example: "tx",
    base: None,
    fields: &[],
    methods: &[
        method(
            "replace",
            &[PATH, START, END, TEXT],
            "Replace a half-open UTF-8 byte range in the original snapshot.",
            "tx.replace('src/p/Shape.java', 0, 0, '// note\\n')",
        ),
        method(
            "replace_lines",
            &[PATH, START, END, TEXT],
            "Replace whole lines (one-based, end exclusive) in the original snapshot.",
            "tx.replace_lines('src/p/Shape.java', 1, 2, 'package p;\\n')",
        ),
        method(
            "insert",
            &[PATH, OFFSET, TEXT],
            "Insert at a UTF-8 byte offset in the original snapshot.",
            "tx.insert('src/p/Shape.java', 0, '// note\\n')",
        ),
        method(
            "delete",
            &[PATH, START, END],
            "Delete a half-open UTF-8 byte range in the original snapshot.",
            "tx.delete('src/p/Shape.java', 0, 0)",
        ),
        method(
            "create_file",
            &[PATH, TEXT],
            "Create a source file.",
            "tx.create_file('New.java', 'class New {}')",
        ),
        method(
            "delete_file",
            &[PATH],
            "Delete a source file.",
            "tx.delete_file('src/p/Shape.java')",
        ),
        method(
            "rename_file",
            &[
                PATH,
                param("new_name", "str", "Name in the same directory."),
                UPDATE,
            ],
            "Rename a file.",
            "tx.rename_file('src/p/Shape.java', 'Form.java')",
        ),
        method(
            "rename_symbol",
            &[
                param("target", "str", "A unique declaration target."),
                param("new_name", "str", "The new name."),
            ],
            "Rename a declaration and its references.",
            "tx.rename_symbol('p.Shape#area', 'surface')",
        ),
        method(
            "apply_fix",
            &[param(
                "fix_id",
                "str",
                "A unique offered quick-fix identifier.",
            )],
            "Apply a quick fix.",
            "tx.apply_fix('fix-it')",
        ),
        method(
            "format",
            &[PATHS],
            "Format the staged text of existing snapshot files.",
            "tx.format(['src/p/Shape.java'])",
        ),
        method(
            "organize_imports",
            &[PATHS],
            "Organize imports in the staged text of existing snapshot files.",
            "tx.organize_imports(['src/p/Shape.java'])",
        ),
        Method {
            name: "check",
            params: &[
                Param {
                    name: "paths",
                    ty: "list[str]",
                    default: Some("[]"),
                    passed: Pass::Either,
                    doc: "Globs of the files to check; empty checks staged files and their dependents in the working set.",
                },
                LIMIT,
            ],
            returns: "Page[Diagnostic]",
            doc: "Check diagnostics on the current staged state in an isolated overlay snapshot.",
            errors: &[
                "a glob is malformed",
                "`limit` is below 1",
                "staged edits conflict or cannot be merged",
            ],
            limits: PAGED,
            stability: Stability::Experimental,
            example: "tx.check(['src/p/Shape.java'])",
        },
    ],
};
