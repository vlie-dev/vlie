// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inline and packaged evaluation's transaction facade over the edit set.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use allocative::Allocative;
use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use starlark::any::ProvidesStaticType;
use starlark::environment::{Methods, MethodsBuilder, MethodsStatic};
use starlark::eval::Evaluator;
use starlark::values::list_or_tuple::UnpackListOrTuple;
use starlark::values::none::{NoneOr, NoneType};
use starlark::values::{NoSerialize, StarlarkValue, Value, starlark_value};
use starlark::{starlark_module, starlark_simple_value};
use vlie_extension_starlark::Stability;
use vlie_ide_change_signature::refactor_signature::{
    OPT_ACCESS, OPT_KEEP_DELEGATING_OVERLOAD, OPT_KEEP_SIDE_EFFECTS, OPT_NAME, OPT_PARAMETERS,
    OPT_RETURN_TYPE, OPT_THROWS, change_signature_with_answers,
};
use vlie_ide_edit::transaction::{RefactoringTransaction, TransactionError};
use vlie_ide_parameter_edits::change_signature::add_default_parameter;
use vlie_ide_rename::file_moves::{FileMove, moved_files};
use vlie_ide_symbol_queries::Destination;
use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_salsa::{Db as _, SourceFile, VlieDatabase};

use super::{EditsValue, method, param, rename_declaration};
use crate::api::{LIMIT, Me, Method, PAGED, Param, Pass, Type};
use crate::declaration::DeclarationValue;
use crate::diagnostic::DiagnosticValue;
use crate::key::Key;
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
            let text = super::merge::match_line_endings(text, content.contains("\r\n"));
            let mut tx = RefactoringTransaction::new(name);
            if content.get(start as usize..end as usize) != Some(text.as_str()) {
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

    /// Stages what `change` makes of the one function `target` selects, given
    /// the function's file and identity. `wanted` names what `change` accepts,
    /// for the refusal of another declaration.
    fn change_function(
        &self,
        operation: &str,
        target: &str,
        wanted: &str,
        change: impl FnOnce(
            &VlieDatabase,
            SourceFile,
            &SymbolId,
        ) -> Result<RefactoringTransaction, TransactionError>,
    ) -> starlark::Result<NoneType> {
        self.stage(format!("{operation}({target})"), |db| {
            let symbol = self.declaration(db, target)?.symbol(db);
            let symbol = symbol.ok_or("the declaration is gone")?;
            let (Some(Destination::Workspace(place)), Some(id)) = (
                vlie_ide_declaration_rendering::library::destination(db, None, &symbol),
                SymbolId::of(db, &symbol),
            ) else {
                return Err("target is declared outside the workspace".to_owned());
            };
            let file = db.lookup_file(place.file).ok_or("the file is gone")?;
            let mut tx = change(db, file, &id).map_err(|error| match error {
                // The target comes from this same snapshot, so it can't be
                // stale: it is another kind of declaration.
                TransactionError::StaleContent(_) => format!("target must be {wanted}"),
                error => error.to_string(),
            })?;
            // Scripts stage edits to the physical file, identified by its
            // declaring view.
            tx.file_edits
                .map_files(|file| vlie_salsa::declaring_file(db, file));
            Ok(tx)
        })
    }

    /// The one declaration `target` selects.
    fn declaration(&self, db: &VlieDatabase, target: &str) -> Result<Key, String> {
        let target = self
            .run
            .input_target(target)
            .map_err(|error| error.to_string())?;
        match <[Key; 1]>::try_from(crate::key::find(&self.run, db, &target)?) {
            Ok([key]) => Ok(key),
            Err(_) => Err("target must select exactly one declaration".to_owned()),
        }
    }

    fn postprocess(&self, paths: &[&str], format: bool) -> starlark::Result<NoneType> {
        if paths.is_empty() {
            return Ok(NoneType);
        }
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
        edits.content_revision = edits.content_revision.saturating_add(1);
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
            let old = vlie_core::path_from_logical(file.path(db).as_str());
            let entered = Path::new(new_name);
            let is_bare_filename = !new_name.contains(['/', '\\', '\0'])
                && entered.file_name().and_then(|name| name.to_str()) == Some(new_name);
            let candidate = if is_bare_filename {
                let shown_old = this.run.shown_path(file.path(db));
                match shown_old.rsplit_once('/') {
                    Some((dir, _)) if !dir.is_empty() => format!("{dir}/{new_name}"),
                    _ => new_name.to_owned(),
                }
            } else {
                new_name.to_owned()
            };
            let target = vlie_core::path_from_logical(&this.path(&candidate)?);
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
            let key = this.declaration(db, target)?;
            let declaration = DeclarationValue::on_base(&this.run, key);
            rename_declaration(db, &declaration, new_name)
        })
    }

    /// Change the signature of a Java method or constructor, of everything in
    /// its override family, and of every Java and Kotlin call.
    #[expect(
        clippy::too_many_arguments,
        reason = "each argument is an option a script passes by name"
    )]
    fn change_signature<'v>(
        this: Me<'v, TransactionValue>,
        #[starlark(require = pos)] target: &str,
        #[starlark(require = named, default = NoneOr::None)] name: NoneOr<&str>,
        #[starlark(require = named, default = NoneOr::None)] return_type: NoneOr<&str>,
        #[starlark(require = named, default = NoneOr::None)] access: NoneOr<&str>,
        #[starlark(require = named, default = NoneOr::None)] parameters: NoneOr<
            UnpackListOrTuple<&'v str>,
        >,
        #[starlark(require = named, default = NoneOr::None)] throws: NoneOr<
            UnpackListOrTuple<&'v str>,
        >,
        #[starlark(require = named, default = false)] keep_delegating_overload: bool,
        #[starlark(require = named, default = "keep")] side_effects: &str,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        this.run.enter("tx.change_signature", eval)?;
        let joined = |list: NoneOr<UnpackListOrTuple<&str>>| {
            list.into_option().map(|list| list.items.join(", "))
        };
        let overload = keep_delegating_overload.then(|| "true".to_owned());
        let answers: BTreeMap<SmolStr, SmolStr> = [
            (OPT_NAME, name.into_option().map(str::to_owned)),
            (
                OPT_RETURN_TYPE,
                return_type.into_option().map(str::to_owned),
            ),
            (OPT_ACCESS, access.into_option().map(str::to_owned)),
            (OPT_PARAMETERS, joined(parameters)),
            (OPT_THROWS, joined(throws)),
            (OPT_KEEP_DELEGATING_OVERLOAD, overload),
            (OPT_KEEP_SIDE_EFFECTS, Some(side_effects.to_owned())),
        ]
        .into_iter()
        .filter_map(|(key, value)| Some((SmolStr::new_static(key), value?.into())))
        .collect();
        let wanted = "a Java method or constructor";
        this.change_function("change_signature", target, wanted, |db, file, id| {
            let format = this.run.analysis().format_options(db, file.file_id(db));
            change_signature_with_answers(db, file, id, &answers, &format)
        })
    }

    /// Insert a defaulted parameter in a Kotlin function and update the Java
    /// calls that need its value.
    fn add_parameter<'v>(
        this: Me<'v, TransactionValue>,
        #[starlark(require = pos)] target: &str,
        #[starlark(require = pos)] index: i32,
        #[starlark(require = pos)] parameter: &str,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        this.run.enter("tx.add_parameter", eval)?;
        let index = usize::try_from(index)
            .map_err(|_| refuse("add_parameter: `index` is negative".to_owned()))?;
        let wanted = "a function";
        this.change_function("add_parameter", target, wanted, |db, file, id| {
            add_default_parameter(db, file, id, index, parameter)
        })
    }

    /// Apply a unique `quickfix` code action identified by its stable identifier.
    fn apply_code_action<'v>(
        this: Me<'v, TransactionValue>,
        #[starlark(require = pos)] code_action_id: &str,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<NoneType> {
        this.run.enter("tx.apply_code_action", eval)?;
        this.stage(format!("apply_code_action({code_action_id})"), |db| {
            this.run
                .analysis()
                .transaction_code_action(db, code_action_id)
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
        let run = &this.run;
        if !run.is_staging() {
            return Err(refuse(crate::run::READ_ONLY_REFUSAL));
        }
        let limit = Limit::new(limit)?;
        let globs = if paths.items.is_empty() {
            None
        } else {
            Some(crate::workspace::globs(paths.items.iter().copied())?)
        };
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
const TARGET: Param = param("target", "str", "A unique declaration target.");
const PATHS: Param = param("paths", "list[str]", "Existing snapshot source paths.");
/// An option of `tx.change_signature`, which keeps what the declaration has
/// when the script passes none.
const fn option(name: &'static str, ty: &'static str, doc: &'static str) -> Param {
    Param {
        name,
        ty,
        default: Some("None"),
        passed: Pass::Named,
        doc,
    }
}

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
            &[TARGET, param("new_name", "str", "The new name.")],
            "Rename a declaration and its references.",
            "tx.rename_symbol('p.Shape#area', 'surface')",
        ),
        method(
            "change_signature",
            &[
                TARGET,
                option("name", "None | str", "New method name."),
                option("return_type", "None | str", "New return type, or `void`."),
                option(
                    "access",
                    "None | str",
                    "`public`, `protected`, `package` or `private`.",
                ),
                option(
                    "parameters",
                    "None | list[str] | tuple[str, ...]",
                    "The whole new list. `#0` keeps an old parameter by index, `#0 :name` \
                     renames it, `#0 Type name` retypes it, and `Type name = value` adds one \
                     with the argument every call passes. One left out is removed.",
                ),
                option(
                    "throws",
                    "None | list[str] | tuple[str, ...]",
                    "The whole new exception list.",
                ),
                Param {
                    name: "keep_delegating_overload",
                    ty: "bool",
                    default: Some("False"),
                    passed: Pass::Named,
                    doc: "Keep the old signature as an overload and leave its uses alone.",
                },
                Param {
                    name: "side_effects",
                    ty: "str",
                    default: Some("\"keep\""),
                    passed: Pass::Named,
                    doc: "What becomes of a removed argument with side effects: `keep` it as a \
                          statement, `drop` it, or `refuse`.",
                },
            ],
            "Change a Java method or constructor with its overrides and every Java and Kotlin \
             call.",
            "tx.change_signature('p.Shape#area', parameters=['#0', 'int times = 1'])",
        ),
        method(
            "add_parameter",
            &[
                TARGET,
                param("index", "int", "Zero-based position of the new parameter."),
                param(
                    "parameter",
                    "str",
                    "A Kotlin parameter with its type and default value.",
                ),
            ],
            "Add a defaulted parameter to a Kotlin function and update its Java calls.",
            "tx.add_parameter('q.caller', 0, 'side: Int = 1')",
        ),
        method(
            "apply_code_action",
            &[param(
                "code_action_id",
                "str",
                "A unique offered `quickfix` code action identifier.",
            )],
            "Apply a `quickfix` code action.",
            "tx.apply_code_action('fix-it')",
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
