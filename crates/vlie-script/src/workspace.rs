// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `workspace` value and the calls that need no file or declaration.

use std::sync::Arc;

use allocative::Allocative;
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use starlark::any::ProvidesStaticType;
use starlark::environment::{GlobalsBuilder, Methods, MethodsBuilder, MethodsStatic};
use starlark::eval::Evaluator;
use starlark::values::list_or_tuple::UnpackListOrTuple;
use starlark::values::structs::AllocStruct;
use starlark::values::{NoSerialize, StarlarkValue, Value, starlark_value};
use starlark::{starlark_module, starlark_simple_value};
use vlie_salsa::{Db as _, SourceFile, VlieDatabase};
use vlie_service::{Destination, FoundSymbol, SearchScope};

use crate::declaration::DeclarationValue;
use crate::diagnostic::DiagnosticValue;
use crate::file::FileValue;
use crate::key::{self, Key};
use crate::paged::{Limit, Page, sorted_page};
use crate::place::Place;
use crate::run::{Run, refuse};
use crate::snapshot::Fixes;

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
}

/// The globs a script gives, matched against workspace paths. A `*` stays
/// in its directory and `**` crosses them, as in a shell.
fn globs<'a>(patterns: impl IntoIterator<Item = &'a str>) -> starlark::Result<GlobSet> {
    let mut set = GlobSetBuilder::new();
    let invalid = |e: globset::Error| refuse(e.to_string());
    for pattern in patterns {
        let glob = GlobBuilder::new(pattern).literal_separator(true).build();
        set.add(glob.map_err(invalid)?);
    }
    set.build().map_err(invalid)
}

/// The workspace's files `globs` matches, in path order. A file several
/// compilations read is listed once.
fn files(run: &Run, db: &VlieDatabase, globs: &GlobSet) -> Vec<SourceFile> {
    let ids = db
        .workspace()
        .map(|workspace| workspace.files(db).to_vec())
        .unwrap_or_default();
    let mut found: Vec<SourceFile> = ids
        .into_iter()
        .filter(|&id| vlie_salsa::declaring_file(db, id) == id)
        .filter_map(|id| db.lookup_file(id))
        .filter(|file| globs.is_match(run.shown_path(file.path(db))))
        .collect();
    found.sort_by(|a, b| a.path(db).cmp(b.path(db)));
    found
}

#[starlark_module]
fn workspace_methods(builder: &mut MethodsBuilder) {
    /// The source files whose workspace path matches a glob, in path order.
    fn files<'v>(
        this: &WorkspaceValue,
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
        this: &WorkspaceValue,
        #[starlark(require = pos)] path: &str,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        let run = &this.run;
        run.enter("workspace.file", eval)?;
        let found = run.read(|db| {
            let ids = db.workspace()?.files(db).iter().copied();
            ids.filter(|&id| vlie_salsa::declaring_file(db, id) == id)
                .filter_map(|id| db.lookup_file(id))
                .find(|file| run.shown_path(file.path(db)) == path)
                .map(|file| FileValue::new(run, db, file))
        })?;
        Ok(found.map_or_else(Value::new_none, |file| eval.heap().alloc(file)))
    }

    /// The declarations a target selects.
    fn find<'v>(
        this: &WorkspaceValue,
        #[starlark(require = pos)] target: &str,
        #[starlark(require = named, default = 1000)] limit: i32,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        let limit = Limit::new(limit)?;
        let run = &this.run;
        run.enter("workspace.find", eval)?;
        let page = run
            .read(|db| {
                key::find(run, db, target)
                    .map(|keys| sorted_page(keys, limit, |key| key.order(run, db)))
            })?
            .map_err(|reason| refuse(format!("`{target}` {reason}")))?;
        let heap = eval.heap();
        Ok(page.alloc(run, heap, |key| heap.alloc(DeclarationValue::new(run, key))))
    }

    /// The workspace declarations whose names match a query, best first.
    fn symbols<'v>(
        this: &WorkspaceValue,
        #[starlark(require = pos)] query: &str,
        #[starlark(require = named, default = 1000)] limit: i32,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        let limit = Limit::new(limit)?;
        let run = &this.run;
        run.enter("workspace.symbols", eval)?;
        let page = run.read(|db| {
            let found = vlie_service::symbol_matches(db, query, &SearchScope::Workspace);
            let keys: Vec<Key> = found
                .symbols
                .iter()
                .filter_map(|symbol| {
                    let FoundSymbol::Workspace(symbol) = symbol else {
                        return None;
                    };
                    let file = db.lookup_file(symbol.file)?;
                    let start = symbol.selection_range.start();
                    Key::of(db, &vlie_service::symbol_at(db, file, start)?)
                })
                .collect();
            // One the outline lists and no query names isn't a match.
            let unnamed = found.symbols.len() - keys.len();
            Page::new(keys, found.total - unnamed, limit)
        })?;
        let heap = eval.heap();
        Ok(page.alloc(run, heap, |key| heap.alloc(DeclarationValue::new(run, key))))
    }

    /// The diagnostics of the files some globs match.
    fn diagnostics<'v>(
        this: &WorkspaceValue,
        #[starlark(default = UnpackListOrTuple::default())] paths: UnpackListOrTuple<&'v str>,
        #[starlark(require = named, default = 1000)] limit: i32,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        let limit = Limit::new(limit)?;
        let globs = if paths.items.is_empty() {
            globs(["**"])?
        } else {
            globs(paths.items.iter().copied())?
        };
        let run = &this.run;
        run.enter("workspace.diagnostics", eval)?;
        let ids: Vec<_> = run.read(|db| {
            let found = self::files(run, db, &globs);
            let ids = found.iter().map(|file| file.file_id(db)).collect();
            run.analysis().checked(db, ids)
        })?;
        let found = run.analyze(&ids, Fixes::Omit)?;
        let total = found.len();
        let heap = eval.heap();
        let page = Page::new(found, total, limit);
        Ok(page.alloc(run, heap, |d| heap.alloc(DiagnosticValue::new(d))))
    }
}

/// The global functions of the script API.
#[starlark_module]
pub(crate) fn globals(builder: &mut GlobalsBuilder) {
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
        let renamed = run.read(|db| {
            let symbol = declaration
                .key
                .symbol(db)
                .ok_or("the declaration is gone")?;
            let Some(Destination::Workspace(target)) = vlie_service::destination(db, None, &symbol)
            else {
                return Err("a library declaration can't be renamed".to_owned());
            };
            let file = db.lookup_file(target.file).ok_or("the file is gone")?;
            let start = target.focus_range.start();
            let edit =
                vlie_service::rename(db, file, start, new_name).map_err(|e| e.to_string())?;
            let mut edits: Vec<(Place, String)> = Vec::new();
            for file_edit in &edit.file_edits {
                let file = db.lookup_file(file_edit.file).ok_or("the file is gone")?;
                edits.extend(file_edit.edits.iter().map(|edit| {
                    let place = Place::in_file(run, db, file, edit.range);
                    (place, edit.new_text.to_string())
                }));
            }
            edits.sort();
            let mut moves: Vec<(String, String)> = edit
                .moves
                .iter()
                .filter_map(|(file, new_name)| {
                    let file = db.lookup_file(*file)?;
                    Some((run.shown_path(file.path(db)).to_owned(), new_name.clone()))
                })
                .collect();
            moves.sort();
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
