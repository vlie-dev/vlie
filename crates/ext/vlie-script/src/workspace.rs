// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `workspace` value and the calls that need no file or declaration.

use crate::api::Me;
use std::path::PathBuf;
use std::sync::Arc;

use allocative::Allocative;
use globset::GlobSet;
use starlark::any::ProvidesStaticType;
use starlark::environment::{GlobalsBuilder, Methods, MethodsBuilder, MethodsStatic};
use starlark::eval::Evaluator;
use starlark::values::dict::DictRef;
use starlark::values::list_or_tuple::UnpackListOrTuple;
use starlark::values::structs::{AllocStruct, StructRef};
use starlark::values::{Heap, NoSerialize, StarlarkValue, Value, starlark_value};
use starlark::{starlark_module, starlark_simple_value};
use vlie_salsa::{Db as _, SourceFile, VlieDatabase};
use {
    vlie_ide_symbol_queries::SearchScope, vlie_ide_symbol_search::workspace_symbols::FoundSymbol,
};

use crate::declaration::DeclarationValue;
use crate::diagnostic::DiagnosticValue;
use crate::file::FileValue;
use crate::key::{self, Key};
use crate::paged::{Limit, Page, sorted_page};
use crate::place::Place;
use vlie_script_execution::run::{Run, Stop, refuse, stopped};
use vlie_script_execution::snapshot::CodeActionMode;
use vlie_script_execution::selection::{globs, matching_files};

/// The workspace a run reads.
#[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
pub(crate) struct WorkspaceValue {
    #[allocative(skip)]
    pub(crate) run: Arc<Run>,
}
starlark_simple_value!(WorkspaceValue);

impl std::fmt::Display for WorkspaceValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<workspace>")
    }
}

#[starlark_value(type = "workspace")]
impl<'v> StarlarkValue<'v> for WorkspaceValue {
    fn get_methods() -> Option<&'static Methods> {
        static METHODS: MethodsStatic = MethodsStatic::new("workspace", workspace_methods);
        Some(METHODS.methods())
    }

    fn get_attr(&self, name: &str, heap: Heap<'v>) -> Option<Value<'v>> {
        (name == "edits").then(|| {
            heap.alloc(crate::edits::EditsValue {
                run: Arc::clone(&self.run),
            })
        })
    }

    fn dir_attr(&self) -> Vec<String> {
        vec!["edits".to_owned()]
    }
}

fn files(run: &Run, db: &VlieDatabase, globs: &GlobSet) -> Vec<SourceFile> {
    matching_files(run, db, Some(globs))
}

/// Unpacks the proposed overlays passed to `workspace.diagnostics`. Each entry
/// must be a dict or struct with string `path` and `text` fields and no others.
fn unpack_overlays(items: &[Value<'_>]) -> Result<Vec<(PathBuf, Arc<str>)>, String> {
    let mut overlays = Vec::with_capacity(items.len());
    for item in items {
        let mut path = None;
        let mut text = None;
        if let Some(dict) = DictRef::from_value(*item) {
            for (key, value) in dict.iter() {
                let Some(key) = key.unpack_str() else {
                    return Err("each overlay must have string `path` and `text` fields".to_owned());
                };
                let Some(value) = value.unpack_str() else {
                    return Err(format!("overlay `{key}` must be a string"));
                };
                match key {
                    "path" => path = Some(value),
                    "text" => text = Some(value),
                    other => {
                        return Err(format!("unknown overlay field `{other}`"));
                    }
                }
            }
        } else if let Some(fields) = StructRef::from_value(*item) {
            for (key, value) in fields.iter() {
                let Some(value) = value.unpack_str() else {
                    return Err(format!("overlay `{}` must be a string", key.as_str()));
                };
                match key.as_str() {
                    "path" => path = Some(value),
                    "text" => text = Some(value),
                    other => {
                        return Err(format!("unknown overlay field `{other}`"));
                    }
                }
            }
        } else {
            return Err(format!(
                "each overlay must be a dict or struct with `path` and `text`, not `{}`",
                item.get_type()
            ));
        }
        let Some(path) = path else {
            return Err("overlay is missing `path`".to_owned());
        };
        let Some(text) = text else {
            return Err("overlay is missing `text`".to_owned());
        };
        overlays.push((PathBuf::from(path), Arc::from(text)));
    }
    Ok(overlays)
}

#[starlark_module]
pub fn workspace_methods(builder: &mut MethodsBuilder) {
    /// The source files whose workspace path matches a glob, in path order.
    fn files<'v>(
        this: Me<'v, WorkspaceValue>,
        #[starlark(default = "**")] glob: &str,
        #[starlark(require = named, default = 1000)] limit: i32,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        let limit = Limit::new(limit)?;
        let globs = globs([glob])?;
        let run = &this.run;
        run.enter("workspace.files", eval)?;
        let page = run.read(|db| {
            let found = self::files(run, db, &globs);
            let total = found.len();
            let values = found
                .into_iter()
                .map(|file| FileValue::new(run, db, file))
                .collect();
            Page::new(values, total, limit)
        })?;
        let heap = eval.heap();
        Ok(page.alloc(run, heap, |file| heap.alloc(file)))
    }

    /// The source file at a workspace path.
    fn file<'v>(
        this: Me<'v, WorkspaceValue>,
        #[starlark(require = pos)] path: &str,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        let run = &this.run;
        run.enter("workspace.file", eval)?;
        let path = run
            .analysis()
            .input_path(path)
            .map_err(|error| refuse(error.to_string()))?;
        let found = run.read(|db| {
            let ids = db.workspace()?.files(db).iter().copied();
            ids.filter(|&id| vlie_salsa::declaring_file(db, id) == id)
                .filter_map(|id| db.lookup_file(id))
                .find(|file| run.shown_path(file.path(db)) == path)
                .filter(|&file| {
                    run.admits(db, file)
                })
                .map(|file| FileValue::new(run, db, file))
        })?;
        Ok(found.map_or_else(Value::new_none, |file| eval.heap().alloc(file)))
    }

    /// The declarations a target selects.
    fn find<'v>(
        this: Me<'v, WorkspaceValue>,
        #[starlark(require = pos)] target: &str,
        #[starlark(require = named, default = 1000)] limit: i32,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        let limit = Limit::new(limit)?;
        let run = &this.run;
        run.enter("workspace.find", eval)?;
        let target = run
            .input_target(target)
            .map_err(|error| refuse(error.to_string()))?;
        let page = run
            .read(|db| {
                key::find(run, db, &target)
                    .map(|keys| sorted_page(keys, limit, |key| key.order(run, db)))
            })?
            .map_err(|reason| refuse(format!("`{target}` {reason}")))?;
        let heap = eval.heap();
        Ok(page.alloc(run, heap, |key| heap.alloc(DeclarationValue::new(run, key))))
    }

    /// The workspace declarations whose names match a query, best first.
    fn symbols<'v>(
        this: Me<'v, WorkspaceValue>,
        #[starlark(require = pos)] query: &str,
        #[starlark(require = named, default = 1000)] limit: i32,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        let limit = Limit::new(limit)?;
        let run = &this.run;
        run.enter("workspace.symbols", eval)?;
        let page = run.read(|db| {
            let found = vlie_ide_symbol_search::workspace_symbols::symbol_matches(
                db,
                query,
                &SearchScope::Workspace,
            );
            let keys: Vec<Key> = found
                .symbols
                .iter()
                .filter_map(|symbol| {
                    let FoundSymbol::Workspace(symbol) = symbol else {
                        return None;
                    };
                    let file = db.lookup_file(symbol.file)?;
                    let start = symbol.selection_range.start();
                    Key::of(db, &vlie_ide_symbol_queries::symbol_at(db, file, start)?)
                })
                .collect();
            // One the outline lists and no query names isn't a match.
            let unnamed = found.symbols.len() - keys.len();
            Page::new(keys, found.total - unnamed, limit)
        })?;
        let heap = eval.heap();
        Ok(page.alloc(run, heap, |key| heap.alloc(DeclarationValue::new(run, key))))
    }

    /// The diagnostics of the files some globs match, optionally over proposed
    /// source overlays checked in a private snapshot.
    fn diagnostics<'v>(
        this: Me<'v, WorkspaceValue>,
        #[starlark(default = UnpackListOrTuple::default())] paths: UnpackListOrTuple<&'v str>,
        #[starlark(require = named, default = UnpackListOrTuple::default())]
        overlays: UnpackListOrTuple<Value<'v>>,
        #[starlark(require = named, default = 1000)] limit: i32,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        let limit = Limit::new(limit)?;
        let has_paths = !paths.items.is_empty();
        let globs = if has_paths {
            globs(paths.items.iter().copied())?
        } else {
            globs(["**"])?
        };
        let run = &this.run;
        run.enter("workspace.diagnostics", eval)?;
        let overlays = match unpack_overlays(&overlays.items) {
            Ok(overlays) => overlays,
            Err(message) => {
                run.stop(Stop::InvalidOverlay(message));
                return Err(stopped());
            }
        };
        if !overlays.is_empty() {
            if run.has_selection() {
                run.stop(Stop::InvalidOverlay(
                    "overlays cannot be used in a packaged transform with applies_to preconditions"
                        .to_owned(),
                ));
                return Err(stopped());
            }
            let matcher = |path: &str| globs.is_match(path);
            let paths_filter: Option<&dyn Fn(&str) -> bool> = has_paths.then_some(&matcher);
            let found = run.analyze_overlays(&overlays, paths_filter)?;
            let total = found.len();
            let heap = eval.heap();
            let page = Page::new(found, total, limit);
            return Ok(page.alloc(run, heap, |d| heap.alloc(DiagnosticValue::new_complete(d))));
        }
        let found = run.analyze_selected(CodeActionMode::Omit, |db, _| {
            let found = self::files(run, db, &globs);
            if found.is_empty() && (has_paths || run.has_selection()) {
                return None;
            }
            let ids = found.iter().map(|file| file.file_id(db)).collect();
            Some(run.analysis().checked(db, ids))
        })?;
        let found = found.unwrap_or_default();
        let total = found.len();
        let heap = eval.heap();
        let page = Page::new(found, total, limit);
        Ok(page.alloc(run, heap, |d| heap.alloc(DiagnosticValue::new(d))))
    }
}

/// The global functions of the script API.
#[starlark_module]
pub fn globals(builder: &mut GlobalsBuilder) {
    /// The edits and file moves a rename would make. It applies none. `limit`
    /// bounds each list, and `truncated` says that some are left out, so a
    /// cut preview never reads as the whole rename.
    fn rename_preview<'v>(
        #[starlark(require = pos)] declaration: &DeclarationValue,
        #[starlark(require = pos)] new_name: &str,
        #[starlark(require = named, default = 1000)] limit: i32,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        let limit = Limit::new(limit)?;
        let run = &declaration.run;
        run.enter("rename_preview", eval)?;
        declaration.ensure_fresh()?;
        let renamed = run.read(|db| {
            let edit = crate::edits::rename_declaration(db, declaration, new_name)?;
            let mut edits: Vec<(Place, String)> = Vec::new();
            for file_edit in &edit.file_edits {
                let file = db.lookup_file(file_edit.file).ok_or("the file is gone")?;
                edits.extend(file_edit.edits.iter().map(|edit| {
                    let place = Place::in_file(run, db, file, edit.range);
                    (place, edit.new_text.to_string())
                }));
            }
            edits.sort();
            let moves = collect_preview_moves(run, db, &edit.moves)?;
            Ok((edits, moves))
        })?;
        let (edits, moves) = renamed.map_err(|reason: String| refuse(reason))?;
        let heap = eval.heap();
        let (total_edits, total_moves) = (edits.len(), moves.len());
        let edits = Page::new(edits, total_edits, limit);
        let moves = Page::new(moves, total_moves, limit);
        let truncated = edits.is_truncated() || moves.is_truncated();
        let (edits, _) = edits.alloc_parts(run, heap, |(place, text)| {
            heap.alloc(AllocStruct([
                ("location", place.alloc(heap)),
                ("new_text", heap.alloc(text)),
            ]))
        });
        let (moves, _) = moves.alloc_parts(run, heap, |(path, new_name)| {
            heap.alloc(AllocStruct([
                ("path", heap.alloc(path)),
                ("new_name", heap.alloc(new_name)),
            ]))
        });
        Ok(heap.alloc(AllocStruct([
            ("edits", edits),
            ("total_edits", heap.alloc(total_edits as u64)),
            ("moves", moves),
            ("total_moves", heap.alloc(total_moves as u64)),
            ("truncated", Value::new_bool(truncated)),
        ])))
    }
}

pub fn collect_preview_moves(
    run: &Run,
    db: &VlieDatabase,
    moves: &[(vlie_core::FileId, String)],
) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::with_capacity(moves.len());
    for (file, new_name) in moves {
        let file = db.lookup_file(*file).ok_or("the file is gone")?;
        out.push((run.shown_path(file.path(db)).to_owned(), new_name.clone()));
    }
    out.sort();
    Ok(out)
}
