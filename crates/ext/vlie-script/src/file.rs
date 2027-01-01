// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A source file as a script reads it.

use crate::api::Me;
use crate::api::{Method, PLAIN, Param, Pass, Type, field, record};
use std::sync::Arc;
use vlie_extension_starlark::Stability;

use allocative::Allocative;
use smol_str::SmolStr;
use starlark::any::ProvidesStaticType;
use starlark::environment::{Methods, MethodsBuilder, MethodsStatic};
use starlark::eval::Evaluator;
use starlark::values::list::AllocList;
use starlark::values::structs::AllocStruct;
use starlark::values::{Heap, NoSerialize, StarlarkValue, Value, ValueLike, starlark_value};
use starlark::{starlark_module, starlark_simple_value};
use vlie_core::FileId;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::MemberId;
use vlie_ide_symbol_queries::document::SyntaxDocument;
use vlie_salsa::{Db as _, SourceFile, VlieDatabase};
use {
    vlie_hir_queries::DefKind, vlie_ide_completion::CompletionKind, vlie_ide_symbol_queries::Symbol,
};

use crate::declaration::{DeclarationValue, language_name};
use crate::diagnostic::{self, DiagnosticValue};
use crate::json;
use crate::key::{Key, kind_name};
use crate::place::{Place, Position};
use crate::run::{Run, refuse};
use crate::snapshot::CodeActionMode;
use crate::syntax::NodeValue;

/// One source file of one run.
#[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
pub(crate) struct FileValue {
    #[allocative(skip)]
    pub(crate) run: Arc<Run>,
    #[allocative(skip)]
    pub(crate) file: FileId,
    /// Staging version of the snapshot that issued this handle (`0` for base).
    pub(crate) snapshot_version: u64,
    /// Its workspace path.
    #[allocative(skip)]
    pub(crate) path: SmolStr,
    #[allocative(skip)]
    pub(crate) language: &'static str,
}
starlark_simple_value!(FileValue);

impl std::fmt::Display for FileValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "<file {}>", self.path)
    }
}

impl FileValue {
    pub(crate) fn new(run: &Arc<Run>, db: &VlieDatabase, file: SourceFile) -> FileValue {
        FileValue {
            snapshot_version: run.handle_version(),
            run: Arc::clone(run),
            file: file.file_id(db),
            path: run.shown_path(file.path(db)).into(),
            language: language_name(file.language(db)),
        }
    }

    /// Resolves this file in `db`, matching by path when a staged overlay
    /// snapshot reassigned `FileId`s or moved/created the file.
    fn resolve_source(&self, db: &VlieDatabase) -> Option<SourceFile> {
        if let Some(file) = db.lookup_file(self.file)
            && self.run.shown_path(file.path(db)) == self.path.as_str()
        {
            return Some(file);
        }
        db.workspace()?
            .files(db)
            .iter()
            .copied()
            .filter(|&id| vlie_salsa::declaring_file(db, id) == id)
            .filter_map(|id| db.lookup_file(id))
            .find(|file| self.run.shown_path(file.path(db)) == self.path.as_str())
    }

    /// The diagnostics of the file's compilation, found and analyzed in one
    /// read.
    fn analyze(&self, fixes: CodeActionMode) -> starlark::Result<Vec<serde_json::Value>> {
        let found = self.run.analyze_selected(fixes, |db, _| {
            let file = self.resolve_source(db)?;
            Some(vec![file.file_id(db)])
        })?;
        found.ok_or_else(|| refuse(format!("{} is gone", self.path)))
    }

    /// Reads the file, which the active snapshot holds unless deleted.
    fn read<R>(&self, query: impl FnOnce(&VlieDatabase, SourceFile) -> R) -> starlark::Result<R> {
        self.run
            .read(|db| self.resolve_source(db).map(|file| query(db, file)))?
            .ok_or_else(|| refuse(format!("{} is gone", self.path)))
    }

    /// Answers `query` about the position `location` names in this file.
    fn at<'v, R>(
        &self,
        call: &'static str,
        location: Value<'v>,
        eval: &Evaluator<'v, '_, '_>,
        query: impl FnOnce(&VlieDatabase, SourceFile, rowan::TextSize) -> R,
    ) -> starlark::Result<R> {
        let position = Position::unpack(location, &self.path, self.run.handle_version())?;
        self.run.enter(call, eval)?;
        self.read(|db, file| {
            let offset = position.offset(&self.run, db, file)?;
            Some(query(db, file, offset))
        })?
        .ok_or_else(|| refuse(format!("the location is outside {}", self.path)))
    }

    /// `symbols` with their children, and how many there are in all. The walk
    /// holds its own stack, so nesting can't exhaust the thread's.
    fn outline_entries<'v>(
        &self,
        heap: Heap<'v>,
        db: &VlieDatabase,
        file: SourceFile,
        symbols: &[Symbol],
    ) -> (Vec<Value<'v>>, u64) {
        /// One visit of a symbol: before its children, or after them.
        enum Visit<'a> {
            Open(&'a Symbol),
            Close(&'a Symbol),
        }
        let mut visits: Vec<Visit<'_>> = symbols.iter().rev().map(Visit::Open).collect();
        // The finished entries whose parent is still open, in source order.
        let mut finished: Vec<Value<'v>> = Vec::new();
        let mut count = 0;
        while let Some(visit) = visits.pop() {
            match visit {
                Visit::Open(symbol) => {
                    visits.push(Visit::Close(symbol));
                    visits.extend(symbol.children.iter().rev().map(Visit::Open));
                }
                Visit::Close(symbol) => {
                    count += 1;
                    let children = finished.split_off(finished.len() - symbol.children.len());
                    let place = Place::in_file(&self.run, db, file, symbol.selection_range);
                    finished.push(heap.alloc(AllocStruct([
                        ("name", heap.alloc(symbol.name.as_str())),
                        ("kind", heap.alloc(kind_name(symbol.kind))),
                        ("location", place.alloc(heap)),
                        ("deprecated", Value::new_bool(symbol.deprecated)),
                        ("children", heap.alloc(AllocList(children))),
                    ])));
                }
            }
        }
        (finished, count)
    }
}

/// The declarations `file` writes, in source order: what its outline shows,
/// and the constructors, which it leaves out.
fn declarations(run: &Run, db: &VlieDatabase, file: SourceFile) -> Vec<Key> {
    let mut found = Vec::new();
    for symbol in vlie_ide_symbol_search::workspace_symbols::file_symbols(db, file).iter() {
        let Some(declared) =
            vlie_ide_symbol_queries::symbol_at(db, file, symbol.selection_range.start())
        else {
            continue;
        };
        found.extend(Key::of(db, &declared));
        let DefKind::Type(owner) = declared else {
            continue;
        };
        let decl = vlie_declaration_index::type_decl_in(db, ClassViewKey::POOL, owner);
        for member in decl.members(db).iter() {
            if member.source_location.is_some()
                && matches!(
                    member.kind,
                    vlie_declaration_types::MemberDeclKind::Constructor { .. }
                )
            {
                let constructor = MemberId::new(owner, member.member_index);
                found.extend(Key::of(db, &DefKind::Constructor(constructor)));
            }
        }
    }
    let mut ordered: Vec<_> = found
        .into_iter()
        .map(|key| (key.order(run, db), key))
        .collect();
    ordered.sort_by(|a, b| a.0.cmp(&b.0));
    ordered.dedup_by(|a, b| a.0 == b.0);
    ordered.into_iter().map(|(_, key)| key).collect()
}

fn completion_kind(kind: CompletionKind) -> &'static str {
    match kind {
        CompletionKind::Method => "method",
        CompletionKind::Function => "function",
        CompletionKind::Field => "field",
        CompletionKind::Property => "property",
        CompletionKind::Variable => "variable",
        CompletionKind::Parameter => "parameter",
        CompletionKind::Class => "class",
        CompletionKind::Interface => "interface",
        CompletionKind::TypeAlias => "type_alias",
        CompletionKind::Enum => "enum",
        CompletionKind::EnumMember => "enum_constant",
        CompletionKind::Module => "module",
        CompletionKind::Keyword => "keyword",
        CompletionKind::Snippet => "snippet",
    }
}

#[starlark_value(type = "file")]
impl<'v> StarlarkValue<'v> for FileValue {
    fn get_methods() -> Option<&'static Methods> {
        static METHODS: MethodsStatic = MethodsStatic::new("file", file_methods);
        Some(METHODS.methods())
    }

    fn get_attr(&self, name: &str, heap: Heap<'v>) -> Option<Value<'v>> {
        match name {
            "path" => Some(heap.alloc(self.path.as_str())),
            "language" => Some(heap.alloc(self.language)),
            _ => None,
        }
    }

    fn dir_attr(&self) -> Vec<String> {
        vec!["path".to_owned(), "language".to_owned()]
    }

    fn equals(&self, other: Value<'v>) -> starlark::Result<bool> {
        Ok(other
            .downcast_ref::<FileValue>()
            .is_some_and(|other| other.path == self.path))
    }

    fn write_hash(
        &self,
        hasher: &mut starlark::collections::StarlarkHasher,
    ) -> starlark::Result<()> {
        std::hash::Hash::hash(&self.path, hasher);
        Ok(())
    }
}

#[starlark_module]
pub(crate) fn file_methods(builder: &mut MethodsBuilder) {
    /// Every declaration of the file, in source order.
    fn declarations<'v>(
        this: Me<'v, FileValue>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        this.run.enter("file.declarations", eval)?;
        let keys = this.read(|db, file| self::declarations(&this.run, db, file))?;
        this.run.charge_items(keys.len() as u64);
        let heap = eval.heap();
        let values: Vec<Value<'v>> = keys
            .into_iter()
            .map(|key| heap.alloc(DeclarationValue::new(&this.run, key)))
            .collect();
        Ok(heap.alloc(AllocList(values)))
    }

    /// The file's declarations as a tree.
    fn outline<'v>(
        this: Me<'v, FileValue>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        this.run.enter("file.outline", eval)?;
        let heap = eval.heap();
        let (entries, count) = this.read(|db, file| {
            let symbols =
                vlie_ide_symbol_queries::document_symbols(db, &SyntaxDocument::File(file));
            this.outline_entries(heap, db, file, &symbols)
        })?;
        this.run.charge_items(count);
        Ok(heap.alloc(AllocList(entries)))
    }

    /// The file's diagnostics, as `vlie check` reports them.
    fn diagnostics<'v>(
        this: Me<'v, FileValue>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        this.run.enter("file.diagnostics", eval)?;
        let mut found = this.analyze(CodeActionMode::Omit)?;
        // A check of one file also reports its whole compilation, which is
        // no diagnostic of the file.
        found.retain(|d| d["file"] == this.path.as_str());
        this.run.charge_items(found.len() as u64);
        let heap = eval.heap();
        let values: Vec<Value<'v>> = found
            .into_iter()
            .map(|d| heap.alloc(DiagnosticValue::new(d)))
            .collect();
        Ok(heap.alloc(AllocList(values)))
    }

    /// The innermost syntax node at a location.
    fn node_at<'v>(
        this: Me<'v, FileValue>,
        #[starlark(require = pos)] location: Value<'v>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        let node = this.at("file.node_at", location, eval, |db, file, offset| {
            NodeValue::at(&this.run, db, file, offset)
        })?;
        Ok(node.map_or_else(Value::new_none, |node| eval.heap().alloc(node)))
    }

    /// The type of the expression or declaration at a location.
    fn type_at<'v>(
        this: Me<'v, FileValue>,
        #[starlark(require = pos)] location: Value<'v>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        let ty = this.at("file.type_at", location, eval, |db, file, offset| {
            vlie_ide_declaration_rendering::api_types::type_at_offset(db, file, offset)
        })?;
        let heap = eval.heap();
        Ok(ty.map_or_else(Value::new_none, |ty| {
            vlie_extension_starlark::values::type_value(heap, &ty)
        }))
    }

    /// The declarations the name at a location refers to.
    fn resolve<'v>(
        this: Me<'v, FileValue>,
        #[starlark(require = pos)] location: Value<'v>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        let keys: Vec<Key> = this.at("file.resolve", location, eval, |db, file, offset| {
            let mut ordered: Vec<_> =
                vlie_ide_navigation_targets::navigation_ext::definition(db, file, offset)
                    .iter()
                    .filter_map(|destination| Key::to(db, destination))
                    .map(|key| (key.order(&this.run, db), key))
                    .collect();
            ordered.sort_by(|a, b| a.0.cmp(&b.0));
            ordered.dedup_by(|a, b| a.0 == b.0);
            ordered.into_iter().map(|(_, key)| key).collect()
        })?;
        this.run.charge_items(keys.len() as u64);
        let heap = eval.heap();
        let values: Vec<Value<'v>> = keys
            .into_iter()
            .map(|key| heap.alloc(DeclarationValue::new(&this.run, key)))
            .collect();
        Ok(heap.alloc(AllocList(values)))
    }

    /// The completions at a location, best first.
    fn completions<'v>(
        this: Me<'v, FileValue>,
        #[starlark(require = pos)] location: Value<'v>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        let found = this.at("file.completions", location, eval, |db, file, offset| {
            vlie_ide_completion::completion(db, file, offset)
        })?;
        this.run.charge_items(found.items.len() as u64);
        let heap = eval.heap();
        let optional = |text: Option<&str>| text.map_or_else(Value::new_none, |t| heap.alloc(t));
        let items: Vec<Value<'v>> = found
            .items
            .iter()
            .map(|item| {
                heap.alloc(AllocStruct([
                    ("label", heap.alloc(item.label.as_str())),
                    ("kind", heap.alloc(completion_kind(item.kind))),
                    ("detail", optional(item.detail.as_deref())),
                    ("insert", optional(item.insert.as_deref())),
                    ("import_name", optional(item.import.as_deref())),
                    ("deprecated", Value::new_bool(item.deprecated)),
                ]))
            })
            .collect();
        Ok(heap.alloc(AllocStruct([
            ("items", heap.alloc(AllocList(items))),
            ("incomplete", Value::new_bool(found.incomplete)),
        ])))
    }

    /// The `quickfix` code actions of one of the file's diagnostics.
    fn code_actions<'v>(
        this: Me<'v, FileValue>,
        #[starlark(require = pos)] diagnostic: Value<'v>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        let wanted = DiagnosticValue::unpack(diagnostic, &this.path)?;
        this.run.enter("file.code_actions", eval)?;
        if let Some(value) = diagnostic.downcast_ref::<DiagnosticValue>()
            && value.is_complete()
        {
            let fixes = value.object()["codeActions"]
                .as_array()
                .ok_or_else(|| refuse(format!("{} has no such diagnostic", this.path)))?;
            this.run.charge_items(fixes.len() as u64);
            let heap = eval.heap();
            let values: Vec<Value<'v>> = fixes.iter().map(|fix| json::value(heap, fix)).collect();
            return Ok(heap.alloc(AllocList(values)));
        }
        let found = this.analyze(CodeActionMode::Include)?;
        let fixes = found
            .iter()
            .find(|d| diagnostic::Id::of(d).as_ref() == Some(&wanted))
            .and_then(|d| d["codeActions"].as_array())
            .ok_or_else(|| refuse(format!("{} has no such diagnostic", this.path)))?;
        this.run.charge_items(fixes.len() as u64);
        let heap = eval.heap();
        let values: Vec<Value<'v>> = fixes.iter().map(|fix| json::value(heap, fix)).collect();
        Ok(heap.alloc(AllocList(values)))
    }
}

/// The declaration of `file`.
pub(crate) const FILE: Type = Type {
    name: "file",
    doc: "A source file and what is in it.",
    example: "workspace.file(\"src/p/Shape.java\")",
    base: None,
    fields: &[
        field("path", "str", "Its workspace path."),
        field("language", "str", "`java`, `kotlin` or `kotlin_script`."),
    ],
    methods: &[
        Method {
            name: "declarations",
            params: &[],
            returns: "list[Declaration]",
            doc: "Every declaration of the file, in source order.",
            errors: &[],
            limits: PLAIN,
            stability: Stability::Stable,
            example: "workspace.file(\"src/p/Shape.java\").declarations()",
        },
        Method {
            name: "outline",
            params: &[],
            returns: "list[OutlineEntry]",
            doc: "The file's declarations as a tree.",
            errors: &[],
            limits: PLAIN,
            stability: Stability::Stable,
            example: "workspace.file(\"src/p/Shape.java\").outline()",
        },
        Method {
            name: "diagnostics",
            params: &[],
            returns: "list[Diagnostic]",
            doc: "The file's diagnostics, as `vlie check` reports them.",
            errors: &[],
            limits: PLAIN,
            stability: Stability::Stable,
            example: "workspace.file(\"src/p/Shape.java\").diagnostics()",
        },
        Method {
            name: "node_at",
            params: &[Param {
                name: "location",
                ty: "Location | tuple",
                default: None,
                passed: Pass::Positional,
                doc: "A location in this file, a `(line, column)` pair counted from 1, or the `start` of a diagnostic's range.",
            }],
            returns: "Node | None",
            doc: "The innermost syntax node there.",
            errors: &["a `location` that is in another file or outside this one"],
            limits: PLAIN,
            stability: Stability::Stable,
            example: "workspace.file(\"src/p/Shape.java\").node_at((8, 5))",
        },
        Method {
            name: "type_at",
            params: &[Param {
                name: "location",
                ty: "Location | tuple",
                default: None,
                passed: Pass::Positional,
                doc: "A location in this file, a `(line, column)` pair counted from 1, or the `start` of a diagnostic's range.",
            }],
            returns: "TypeRef | None",
            doc: "The type of the expression or declaration there.",
            errors: &["a `location` that is in another file or outside this one"],
            limits: PLAIN,
            stability: Stability::Stable,
            example: "workspace.file(\"src/p/Shape.java\").type_at((8, 52))",
        },
        Method {
            name: "resolve",
            params: &[Param {
                name: "location",
                ty: "Location | tuple",
                default: None,
                passed: Pass::Positional,
                doc: "A location in this file, a `(line, column)` pair counted from 1, or the `start` of a diagnostic's range.",
            }],
            returns: "list[Declaration]",
            doc: "The declarations the name there refers to.",
            errors: &["a `location` that is in another file or outside this one"],
            limits: PLAIN,
            stability: Stability::Stable,
            example: "workspace.file(\"src/p/Shape.java\").resolve((8, 52))",
        },
        Method {
            name: "completions",
            params: &[Param {
                name: "location",
                ty: "Location | tuple",
                default: None,
                passed: Pass::Positional,
                doc: "A location in this file, a `(line, column)` pair counted from 1, or the `start` of a diagnostic's range.",
            }],
            returns: "Completions",
            doc: "The completions there, best first.",
            errors: &["a `location` that is in another file or outside this one"],
            limits: PLAIN,
            stability: Stability::Experimental,
            example: "workspace.file(\"src/p/Shape.java\").completions((8, 52))",
        },
        Method {
            name: "code_actions",
            params: &[Param {
                name: "diagnostic",
                ty: "Diagnostic",
                default: None,
                passed: Pass::Positional,
                doc: "One of this file's diagnostics.",
            }],
            returns: "list[CodeAction]",
            doc: "The `quickfix` code actions of one of the file's diagnostics.",
            errors: &["the diagnostic is another file's or is gone"],
            limits: PLAIN,
            stability: Stability::Experimental,
            example: "workspace.file(\"src/p/Shape.java\").code_actions(workspace.file(\"src/p/Shape.java\").diagnostics()[0])",
        },
    ],
};

/// The declaration of `OutlineEntry`.
pub(crate) const OUTLINE_ENTRY: Type = record(
    "OutlineEntry",
    "One declaration of a file's outline.",
    "workspace.file(\"src/p/Shape.java\").outline()[0]",
    &[
        field("name", "str", "The declared name."),
        field("kind", "str", "Its kind, as a declaration's `kind`."),
        field("location", "Location", "Where the name is."),
        field("deprecated", "bool", "Whether it is deprecated."),
        field(
            "children",
            "list[OutlineEntry]",
            "The declarations inside it.",
        ),
    ],
);

/// The declaration of `Completions`.
pub(crate) const COMPLETIONS: Type = record(
    "Completions",
    "The answer of `file.completions`.",
    "workspace.file(\"src/p/Shape.java\").completions((8, 52))",
    &[
        field("items", "list[Completion]", "The completions, best first."),
        field("incomplete", "bool", "Whether typing more gives others."),
    ],
);

/// The declaration of `Completion`.
pub(crate) const COMPLETION: Type = record(
    "Completion",
    "One completion.",
    "workspace.file(\"src/p/Shape.java\").completions((8, 52)).items[0]",
    &[
        field("label", "str", "What the editor lists."),
        field("kind", "str", "What it completes to, such as `method`."),
        field("detail", "str | None", "Its signature or type."),
        field(
            "insert",
            "str | None",
            "The text inserted, when it isn't the label.",
        ).shown_by("[c for c in workspace.file(\"src/t/Postfix.kt\").completions((2, 10)).items if c.insert][0].insert"),
        field("import_name", "str | None", "The name it would import.").shown_by("[c for c in workspace.file(\"src/t/Partial.java\").completions((4, 20)).items if c.import_name][0].import_name"),
        field("deprecated", "bool", "Whether it is deprecated."),
    ],
);

/// The declaration of `CodeAction`.
pub(crate) const FIX: Type = record(
    "CodeAction",
    "One `quickfix` code action of a diagnostic.",
    "workspace.file(\"src/p/Shape.java\").code_actions(workspace.file(\"src/p/Shape.java\").diagnostics()[0])[0]",
    &[
        field(
            "id",
            "str",
            "The stable identifier of the code action, such as `add-import:java.util.List`.",
        ),
        field("title", "str", "What it does."),
        field(
            "edit",
            "struct",
            "The LSP `WorkspaceEdit`: UTF-16 text edits by file URI.",
        ),
    ],
);
