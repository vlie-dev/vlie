// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `workspace` value and the calls that need no file or declaration.

use crate::api::Me;
use crate::api::{LIMIT, Method, PAGED, PLAIN, Param, Pass, Type, field, record};
use std::path::PathBuf;
use std::sync::Arc;
use vlie_extension_starlark::Stability;

use allocative::Allocative;
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use smol_str::SmolStr;
use starlark::any::ProvidesStaticType;
use starlark::environment::{GlobalsBuilder, Methods, MethodsBuilder, MethodsStatic};
use starlark::eval::Evaluator;
use starlark::values::dict::DictRef;
use starlark::values::list_or_tuple::UnpackListOrTuple;
use starlark::values::structs::{AllocStruct, StructRef};
use starlark::values::{Heap, NoSerialize, StarlarkValue, Value, starlark_value};
use starlark::{starlark_module, starlark_simple_value};
use vlie_extension_abi::FilePrecondition;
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
use crate::run::{Run, Stop, refuse, stopped};
use crate::snapshot::CodeActionMode;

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

/// The globs a script gives, matched against workspace paths. A `*` stays
/// in its directory and `**` crosses them, as in a shell.
pub(crate) fn globs<'a>(patterns: impl IntoIterator<Item = &'a str>) -> starlark::Result<GlobSet> {
    let mut set = GlobSetBuilder::new();
    let invalid = |e: globset::Error| refuse(e.to_string());
    for pattern in patterns {
        let glob = GlobBuilder::new(pattern).literal_separator(true).build();
        set.add(glob.map_err(invalid)?);
    }
    set.build().map_err(invalid)
}

/// Preconditions compiled once per run, before selecting source files.
pub(crate) struct Selection {
    names: Vec<SmolStr>,
    paths: GlobSet,
}

impl Selection {
    pub(crate) fn new(entries: &[FilePrecondition]) -> starlark::Result<Self> {
        let mut names = Vec::new();
        let mut patterns = Vec::new();
        for entry in entries {
            match entry {
                FilePrecondition::Name(name) => {
                    names.push(name.rsplit('.').next().unwrap_or(name).into());
                }
                FilePrecondition::Glob(pattern) => patterns.push(pattern.as_str()),
            }
        }
        Ok(Self {
            names,
            paths: globs(patterns)?,
        })
    }

    fn admits(&self, run: &Run, db: &VlieDatabase, file: SourceFile) -> bool {
        self.paths.is_match(run.shown_path(file.path(db)))
            || (!self.names.is_empty()
                && vlie_source_index::word_filter::may_spell(db, file, &self.names))
    }
}

/// The workspace's files `globs` matches (or all files when `globs` is `None`),
/// in path order. A file several compilations read is listed once.
pub(crate) fn matching_files(
    run: &Run,
    db: &VlieDatabase,
    globs: Option<&GlobSet>,
) -> Vec<SourceFile> {
    let Some(workspace) = db.workspace() else {
        return Vec::new();
    };
    let mut found: Vec<SourceFile> = workspace
        .files(db)
        .iter()
        .copied()
        .filter(|&id| vlie_salsa::declaring_file(db, id) == id)
        .filter_map(|id| db.lookup_file(id))
        .filter(|file| globs.is_none_or(|globs| globs.is_match(run.shown_path(file.path(db)))))
        .filter(|&file| {
            run.selection
                .as_ref()
                .is_none_or(|selection| selection.admits(run, db, file))
        })
        .collect();
    found.sort_by(|a, b| a.path(db).cmp(b.path(db)));
    found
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
pub(crate) fn workspace_methods(builder: &mut MethodsBuilder) {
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
                    run.selection
                        .as_ref()
                        .is_none_or(|selection| selection.admits(run, db, file))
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
            if run.selection.is_some() {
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
            if found.is_empty() && (has_paths || run.selection.is_some()) {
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

fn collect_preview_moves(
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

/// The declaration of `workspace`.
pub(crate) const WORKSPACE: Type = Type {
    name: "workspace",
    doc: "The workspace: files, declarations, diagnostics; `ws` too.",
    example: "workspace",
    base: None,
    fields: &[field("edits", "edits", "The staged edit set of this run.")],
    methods: &[
        Method {
            name: "files",
            params: &[
                Param {
                    name: "glob",
                    ty: "str",
                    default: Some("\"**\""),
                    passed: Pass::Either,
                    doc: "A glob over workspace paths; `*` stays in its directory and `**` crosses them.",
                },
                LIMIT,
            ],
            returns: "Page[file]",
            doc: "The source files whose workspace path matches, in path order.",
            errors: &["a glob is malformed", "`limit` is below 1"],
            limits: PAGED,
            stability: Stability::Stable,
            example: "workspace.files(\"src/**/*.java\", limit = 10)",
        },
        Method {
            name: "file",
            params: &[Param {
                name: "path",
                ty: "str",
                default: None,
                passed: Pass::Positional,
                doc: "A workspace-relative path or mapped absolute client path.",
            }],
            returns: "file | None",
            doc: "The source file at a workspace path, or `None`.",
            errors: &["the attachment refuses the path"],
            limits: PLAIN,
            stability: Stability::Stable,
            example: "workspace.file(\"src/p/Shape.java\")",
        },
        Method {
            name: "find",
            params: &[
                Param {
                    name: "target",
                    ty: "str",
                    default: None,
                    passed: Pass::Positional,
                    doc: "A name, `Type#member`, `path::name` or `path:line:column`.",
                },
                LIMIT,
            ],
            returns: "Page[Declaration]",
            doc: "The declarations a target selects, in path order.",
            errors: &[
                "the target is malformed",
                "the attachment refuses the target path",
                "`limit` is below 1",
            ],
            limits: PAGED,
            stability: Stability::Stable,
            example: "workspace.find(\"p.Shape#area\")",
        },
        Method {
            name: "symbols",
            params: &[
                Param {
                    name: "query",
                    ty: "str",
                    default: None,
                    passed: Pass::Positional,
                    doc: "Part of a name, matched as an editor's workspace symbol search does.",
                },
                LIMIT,
            ],
            returns: "Page[Declaration]",
            doc: "The declarations whose names match, best first.",
            errors: &["`limit` is below 1"],
            limits: "At most 256 matches; `total` counts all. 100 ticks, and one per item.",
            stability: Stability::Stable,
            example: "workspace.symbols(\"Shape\")",
        },
        Method {
            name: "diagnostics",
            params: &[
                Param {
                    name: "paths",
                    ty: "list[str]",
                    default: Some("[]"),
                    passed: Pass::Either,
                    doc: "Globs of the files to check; none means every file, or with `overlays` the proposed files and their dependents in the working set.",
                },
                Param {
                    name: "overlays",
                    ty: "list[dict]",
                    default: Some("[]"),
                    passed: Pass::Named,
                    doc: "Proposed file texts, each a `{\"path\": str, \"text\": str}` dict or struct, checked against saved files in a private snapshot without writing to disk.",
                },
                LIMIT,
            ],
            returns: "Page[Diagnostic]",
            doc: "The diagnostics of the files the globs match, as `vlie check --format json` prints them, without `codeActions`.",
            errors: &[
                "a glob is malformed",
                "an overlay is malformed, outside the root, not `.java`/`.kt`, over the size limit, or combined with `base`",
                "`limit` is below 1",
            ],
            limits: PAGED,
            stability: Stability::Stable,
            example: "workspace.diagnostics([\"src/**\"])",
        },
    ],
};

/// The declaration of `global`.
pub(crate) const GLOBAL: Type = Type {
    name: "global",
    doc: "The global functions: `api`, `skills` and `rename_preview`.",
    example: "",
    base: None,
    fields: &[],
    methods: &[
        Method {
            name: "rename_preview",
            params: &[
                Param {
                    name: "declaration",
                    ty: "Declaration",
                    default: None,
                    passed: Pass::Positional,
                    doc: "What to rename.",
                },
                Param {
                    name: "new_name",
                    ty: "str",
                    default: None,
                    passed: Pass::Positional,
                    doc: "The new simple name.",
                },
                LIMIT,
            ],
            returns: "RenamePreview",
            doc: "What a rename would change, applying nothing.",
            errors: &[
                "the declaration is a library's",
                "the rename is refused, as for a name that isn't an identifier",
                "`limit` is below 1",
            ],
            limits: "At most `limit` edits and `limit` moves, with their totals.",
            stability: Stability::Experimental,
            example: "rename_preview(workspace.find(\"p.Shape#area\").items[0], \"surface\")",
        },
        Method {
            name: "skills",
            params: &[
                Param {
                    name: "name",
                    ty: "str",
                    default: Some("..."),
                    passed: Pass::Positional,
                    doc: "A skill, reference path or section returned by skills.",
                },
                Param {
                    name: "search",
                    ty: "str",
                    default: Some("..."),
                    passed: Pass::Named,
                    doc: "English keywords or a prompt; search in English even when the user writes in another language.",
                },
            ],
            returns: "dict | list | str",
            doc: "Lists, reads or searches the Agent Skills embedded in the binary.",
            errors: &["unknown name", "both name and search given"],
            limits: "At most five search matches; weak matches retain their scores.",
            stability: Stability::Stable,
            example: "skills()",
        },
        Method {
            name: "api",
            params: &[
                Param {
                    name: "name",
                    ty: "any",
                    default: Some("..."),
                    passed: Pass::Positional,
                    doc: "A name such as `ws.find`, or any other value to describe its type; `api(\"str\")` describes strings.",
                },
                Param {
                    name: "search",
                    ty: "str",
                    default: Some("..."),
                    passed: Pass::Named,
                    doc: "English words or a prompt to rank names and descriptions.",
                },
            ],
            returns: "dict",
            doc: "Describes the script API: `api()` the areas and types, `api(name)` one of them.",
            errors: &["`name` names nothing", "both `name` and `search` are given"],
            limits: "`api()` renders to at most 2,000 characters, an area or search to 6,000, one call, field or type to 3,000.",
            stability: Stability::Stable,
            example: "api(\"ws.find\")",
        },
    ],
};

/// The declaration of `RenamePreview`.
pub(crate) const RENAME_PREVIEW: Type = record(
    "RenamePreview",
    "What `rename_preview` would change.",
    "rename_preview(workspace.find(\"p.Shape#area\").items[0], \"surface\")",
    &[
        field(
            "edits",
            "list[TextEdit]",
            "The text edits, in path and position order.",
        ),
        field("total_edits", "int", "How many edits there are."),
        field(
            "moves",
            "list[FileMove]",
            "The files that would be renamed.",
        )
        .shown_by("rename_preview(workspace.find(\"p.Shape\").items[0], \"Form\").moves"),
        field("total_moves", "int", "How many moves there are."),
        field("truncated", "bool", "Whether `limit` cut either list."),
    ],
);

/// The declaration of `TextEdit`.
pub(crate) const TEXT_EDIT: Type = record(
    "TextEdit",
    "One edit of a rename.",
    "rename_preview(workspace.find(\"p.Shape#area\").items[0], \"surface\").edits[0]",
    &[
        field("location", "Location", "What is replaced."),
        field("new_text", "str", "What replaces it."),
    ],
);

/// The declaration of `FileMove`.
pub(crate) const FILE_MOVE: Type = record(
    "FileMove",
    "One file a rename would rename.",
    "rename_preview(workspace.find(\"p.Shape\").items[0], \"Form\").moves[0]",
    &[
        field("path", "str", "The file's workspace path."),
        field("new_name", "str", "Its new file name."),
    ],
);

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use vlie_core::FileId;
    use vlie_salsa::VlieDatabase;

    use super::collect_preview_moves;
    use crate::limits::Limits;
    use crate::run::Run;
    use crate::snapshot::{Analysis, CodeActionMode, Snapshot};

    struct EmptyAnalysis;
    impl Analysis for EmptyAnalysis {
        fn diagnostics(
            &self,
            _: &VlieDatabase,
            _: &[FileId],
            _: CodeActionMode,
        ) -> Option<Vec<serde_json::Value>> {
            Some(Vec::new())
        }
    }

    #[test]
    fn collect_preview_moves_errors_on_missing_file() {
        let db = VlieDatabase::default();
        let run = Run::new(
            Snapshot {
                db: db.clone(),
                root: "/w".into(),
                analysis: Arc::new(EmptyAnalysis),
                scripts: crate::packaged_scripts(Vec::new),
            },
            vlie_extension_starlark::Stability::Experimental,
            Limits::default(),
            false,
            None,
            None,
        );
        let err = collect_preview_moves(&run, &db, &[(FileId::new(99), "New.java".to_owned())])
            .unwrap_err();
        assert_eq!(err, "the file is gone");
    }
}
